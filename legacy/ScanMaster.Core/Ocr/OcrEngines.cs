// OCR engine implementations.
//
// WindowsOcrEngine  → WindowsOcrEngine.cs  (WinRT)
// TesseractOcrEngine → TesseractOcrEngine.cs (Tesseract NuGet)
// PaddleOcrEngine   → here (Sdcb.PaddleOCR native — no Python required)

using System;
using System.Collections.Concurrent;
using System.Collections.Generic;
using System.Drawing;
using System.Linq;
using System.Threading;
using System.Threading.Tasks;
using OpenCvSharp;
using Sdcb.PaddleInference;
using Sdcb.PaddleOCR;
using Sdcb.PaddleOCR.Models.Online;

namespace ScanMaster.Core.Ocr;

// -------------------------------------------------------------------------
// PaddleOCR — native Sdcb.PaddleOCR implementation (no Python)
// -------------------------------------------------------------------------
public class PaddleOcrEngine : IOcrEngine
{
    // One PaddleOcrAll per language code, kept warm for the process lifetime.
    private static readonly ConcurrentDictionary<string, Lazy<PaddleOcrAll>> _cache = new();

    public string Name      => "PaddleOCR";
    public bool   Available => IsRuntimeAvailable();

    public Task<OcrResult> RecognizeAsync(byte[] imageBytes, string language = "en",
        CancellationToken ct = default)
        => Task.Run(() => RunNative(imageBytes, language), ct);

    private static OcrResult RunNative(byte[] imageBytes, string language)
    {
        var paddle = GetOrCreateInstance(language);
        using var mat    = Mat.ImDecode(imageBytes);
        var       result = paddle.Run(mat);

        var text  = string.Join("\n", result.Regions.Select(r => r.Text));
        var words = result.Regions
            .Select(r =>
            {
                var br = r.Rect.BoundingRect();
                return new OcrWord(r.Text,
                    new RectangleF(br.X, br.Y, br.Width, br.Height),
                    (float)r.Score);
            })
            .ToArray();
        return new OcrResult(text, words);
    }

    private static PaddleOcrAll GetOrCreateInstance(string langCode)
        => _cache.GetOrAdd(langCode, code => new Lazy<PaddleOcrAll>(
            () =>
            {
                var def   = LanguagePackManager.GetPaddleDef(code);
                var sdcb  = def?.Model ?? OnlineFullModels.EnglishV5;
                var model = sdcb.DownloadAsync().GetAwaiter().GetResult();
                return new PaddleOcrAll(model, PaddleDevice.Mkldnn())
                {
                    AllowRotateDetection    = true,
                    Enable180Classification = false,
                };
            },
            LazyThreadSafetyMode.ExecutionAndPublication)).Value;

    private static bool IsRuntimeAvailable()
    {
        try { _ = PaddleDevice.Mkldnn(); return true; }
        catch { return false; }
    }
}

// -------------------------------------------------------------------------
// OCR dispatcher — knows about both local engines (Windows / Tesseract /
// PaddleOCR) and cloud engines (Mistral OCR / Mathpix / Datalab / Doctly /
// Tensorlake). Cloud engines need PreferencesDb to read their credentials,
// so the prefs-aware overload returns those too.
// -------------------------------------------------------------------------
public static class OcrDispatcher
{
    public const string KeyWindows    = "windows";
    public const string KeyTesseract  = "tesseract";
    public const string KeyPaddle     = "paddle";
    public const string KeyMistral    = "mistral-ocr";
    public const string KeyMathpix    = "mathpix";
    public const string KeyDatalab    = "datalab";
    public const string KeyDoctly     = "doctly";
    public const string KeyTensorlake = "tensorlake";
    public const string KeyLlmVision  = "llm-vision";

    private static readonly IOcrEngine[] _localEngines =
    {
        new WindowsOcrEngine(),
        new TesseractOcrEngine(),
        new PaddleOcrEngine(),
    };

    /// <summary>Local engines only (no prefs needed). Kept for back-compat.</summary>
    public static IOcrEngine GetEngine(string preference = "windows")
        => GetEngineCore(preference, prefs: null);

    /// <summary>Returns the requested engine, including cloud engines that need
    /// credentials from <paramref name="prefs"/>. Falls back to the first
    /// available local engine if the requested one is not available.</summary>
    public static IOcrEngine GetEngine(string preference, Preferences.PreferencesDb prefs)
        => GetEngineCore(preference, prefs);

    /// <summary>All engines (local + cloud) for UI enumeration.</summary>
    public static IReadOnlyList<IOcrEngine> AllEngines(Preferences.PreferencesDb? prefs)
    {
        var list = new List<IOcrEngine>(_localEngines);
        if (prefs is not null)
        {
            list.Add(new Cloud.MistralOcrEngine(prefs));
            list.Add(new Cloud.MathpixOcrEngine(prefs));
            list.Add(new Cloud.DatalabOcrEngine(prefs));
            list.Add(new Cloud.DoctlyOcrEngine(prefs));
            list.Add(new Cloud.TensorlakeOcrEngine(prefs));
            list.Add(new Cloud.LlmVisionOcrEngine(prefs));
        }
        return list;
    }

    /// <summary>Creates an engine instance by key without fallback. Returns null
    /// if the key is unknown or prefs is null for a cloud engine.</summary>
    public static IOcrEngine? GetEngineInstance(string key, Preferences.PreferencesDb? prefs)
    {
        return key.ToLowerInvariant() switch
        {
            KeyWindows    => new WindowsOcrEngine(),
            KeyTesseract  => new TesseractOcrEngine(),
            KeyPaddle     => new PaddleOcrEngine(),
            KeyMistral    => prefs is not null ? new Cloud.MistralOcrEngine(prefs) : null,
            KeyMathpix    => prefs is not null ? new Cloud.MathpixOcrEngine(prefs) : null,
            KeyDatalab    => prefs is not null ? new Cloud.DatalabOcrEngine(prefs) : null,
            KeyDoctly     => prefs is not null ? new Cloud.DoctlyOcrEngine(prefs) : null,
            KeyTensorlake => prefs is not null ? new Cloud.TensorlakeOcrEngine(prefs) : null,
            KeyLlmVision  => prefs is not null ? new Cloud.LlmVisionOcrEngine(prefs)  : null,
            _             => null,
        };
    }

    private static IOcrEngine GetEngineCore(string preference, Preferences.PreferencesDb? prefs)
    {
        IOcrEngine? preferred = preference.ToLowerInvariant() switch
        {
            KeyTesseract  => new TesseractOcrEngine(),
            KeyPaddle     => new PaddleOcrEngine(),
            KeyMistral    => prefs is null ? null : new Cloud.MistralOcrEngine(prefs),
            KeyMathpix    => prefs is null ? null : new Cloud.MathpixOcrEngine(prefs),
            KeyDatalab    => prefs is null ? null : new Cloud.DatalabOcrEngine(prefs),
            KeyDoctly     => prefs is null ? null : new Cloud.DoctlyOcrEngine(prefs),
            KeyTensorlake => prefs is null ? null : new Cloud.TensorlakeOcrEngine(prefs),
            KeyLlmVision  => prefs is null ? null : new Cloud.LlmVisionOcrEngine(prefs),
            _             => new WindowsOcrEngine(),
        };
        if (preferred is { Available: true }) return preferred;

        foreach (var eng in _localEngines)
            if (eng.Available) return eng;

        throw new InvalidOperationException("No OCR engine is available.");
    }
}
