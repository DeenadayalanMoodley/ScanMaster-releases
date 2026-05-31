// OCR engine implementations.
//
// WindowsOcrEngine
//   Uses Windows.Media.Ocr WinRT API — available on Windows 10+ with no extra install.
//   API surface: Windows.Media.Ocr.OcrEngine.TryCreateFromLanguage()
//   Available via 'Microsoft.Windows.SDK.Contracts' or natively on net8.0-windows.
//
// TesseractOcrEngine
//   Uses 'Tesseract' NuGet package (wraps the Tesseract C API).
//   Requires tessdata/ language files and the Tesseract binary (already bundled in tools/).
//
// PaddleOcrEngine
//   Option A: 'PaddleSharp' NuGet (https://github.com/sdcb/PaddleSharp)
//   Option B: Python subprocess: `python -m paddleocr --image_dir <path>`
//   Optional — only enabled when PaddleOCR is installed.

using System;
using System.Threading;
using System.Threading.Tasks;

namespace ScanMaster.Core.Ocr;

// -------------------------------------------------------------------------
// Windows OCR (WinRT)
// -------------------------------------------------------------------------
public class WindowsOcrEngine : IOcrEngine
{
    public string Name      => "Windows OCR";
    public bool   Available => OperatingSystem.IsWindowsVersionAtLeast(10);

    public Task<OcrResult> RecognizeAsync(byte[] imageBytes, string language = "en",
        CancellationToken ct = default)
    {
        // TODO: implement using Windows.Media.Ocr
        // var stream = imageBytes.AsBuffer().AsStream().AsRandomAccessStream();
        // var bmp    = await BitmapDecoder.CreateAsync(stream);
        // var engine = OcrEngine.TryCreateFromLanguage(new Language(language))
        //              ?? OcrEngine.TryCreateFromUserProfileLanguages();
        // var result = await engine.RecognizeAsync(await bmp.GetSoftwareBitmapAsync());
        // return new OcrResult(result.Text, result.Lines.SelectMany(l => l.Words)
        //     .Select(w => new OcrWord(w.Text, new RectangleF(...), 1f)).ToArray());
        throw new NotImplementedException(
            "Windows OCR: implement via Windows.Media.Ocr WinRT API.");
    }
}

// -------------------------------------------------------------------------
// Tesseract OCR
// -------------------------------------------------------------------------
public class TesseractOcrEngine : IOcrEngine
{
    private readonly string _tessDataPath;
    public string Name      => "Tesseract";
    public bool   Available => System.IO.Directory.Exists(_tessDataPath);

    public TesseractOcrEngine(string tessDataPath = @"tools\tesseract\tessdata")
        => _tessDataPath = tessDataPath;

    public Task<OcrResult> RecognizeAsync(byte[] imageBytes, string language = "en",
        CancellationToken ct = default)
    {
        // TODO: implement using Tesseract NuGet package
        // using var engine = new TesseractEngine(_tessDataPath, language, EngineMode.Default);
        // using var ms  = new System.IO.MemoryStream(imageBytes);
        // using var pix = Pix.LoadFromMemory(imageBytes);
        // using var page = engine.Process(pix);
        // return new OcrResult(page.GetText(), Array.Empty<OcrWord>());
        throw new NotImplementedException(
            "Tesseract OCR: add 'Tesseract' NuGet package and tessdata/ language files.");
    }
}

// -------------------------------------------------------------------------
// PaddleOCR
// -------------------------------------------------------------------------
public class PaddleOcrEngine : IOcrEngine
{
    public string Name      => "PaddleOCR";
    public bool   Available => IsPaddleInstalled();

    public Task<OcrResult> RecognizeAsync(byte[] imageBytes, string language = "en",
        CancellationToken ct = default)
    {
        // Option A: PaddleSharp NuGet
        // Option B: Python subprocess
        //   var tmpImg = Path.GetTempFileName() + ".png";
        //   File.WriteAllBytes(tmpImg, imageBytes);
        //   var psi = new ProcessStartInfo("python",
        //       $"-m paddleocr --image_dir {tmpImg} --use_angle_cls true --lang {language}");
        //   ...
        throw new NotImplementedException(
            "PaddleOCR: add 'PaddleSharp' NuGet or implement Python subprocess call.");
    }

    private static bool IsPaddleInstalled()
    {
        try
        {
            var psi = new System.Diagnostics.ProcessStartInfo("python", "-c \"import paddleocr\"")
            {
                RedirectStandardOutput = true,
                UseShellExecute = false,
                CreateNoWindow  = true,
            };
            using var p = System.Diagnostics.Process.Start(psi);
            p?.WaitForExit(2000);
            return p?.ExitCode == 0;
        }
        catch { return false; }
    }
}

// -------------------------------------------------------------------------
// OCR dispatcher — selects best available engine based on user preference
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

        // Fall back in order: Windows → Tesseract → PaddleOCR
        foreach (var eng in _engines)
            if (eng.Available) return eng;

        throw new InvalidOperationException("No OCR engine is available.");
    }
}
