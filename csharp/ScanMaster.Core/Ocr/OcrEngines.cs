// OCR engine implementations.
//
// WindowsOcrEngine  → WindowsOcrEngine.cs  (WinRT)
// TesseractOcrEngine → TesseractOcrEngine.cs (Tesseract NuGet)
// PaddleOcrEngine   → here (Sdcb.PaddleOCR native — no Python required)

using System;
using System.Collections.Concurrent;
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
// OCR dispatcher
// -------------------------------------------------------------------------
public static class OcrDispatcher
{
    private static readonly IOcrEngine[] _engines =
    {
        new WindowsOcrEngine(),
        new TesseractOcrEngine(),
        new PaddleOcrEngine(),
    };

    public static IOcrEngine GetEngine(string preference = "windows")
    {
        var preferred = preference.ToLowerInvariant() switch
        {
            "tesseract" => (IOcrEngine)new TesseractOcrEngine(),
            "paddle"    => new PaddleOcrEngine(),
            _           => new WindowsOcrEngine(),
        };
        if (preferred.Available) return preferred;

        foreach (var eng in _engines)
            if (eng.Available) return eng;

        throw new InvalidOperationException("No OCR engine is available.");
    }
}
