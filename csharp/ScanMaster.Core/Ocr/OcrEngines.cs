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

// WindowsOcrEngine  → WindowsOcrEngine.cs  (real WinRT implementation)
// TesseractOcrEngine → TesseractOcrEngine.cs (real Tesseract NuGet implementation)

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
