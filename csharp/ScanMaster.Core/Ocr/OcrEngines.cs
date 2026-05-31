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
//   Invokes PaddleOCR via a Python subprocess.
//   Requires: Python + paddleocr installed (`pip install paddleocr`).
//   Optional — only enabled when the above are present.

using System;
using System.Diagnostics;
using System.IO;
using System.Threading;
using System.Threading.Tasks;

namespace ScanMaster.Core.Ocr;

// WindowsOcrEngine  → WindowsOcrEngine.cs  (real WinRT implementation)
// TesseractOcrEngine → TesseractOcrEngine.cs (real Tesseract NuGet implementation)

// -------------------------------------------------------------------------
// PaddleOCR — Python subprocess implementation
// -------------------------------------------------------------------------
public class PaddleOcrEngine : IOcrEngine
{
    public string Name      => "PaddleOCR";
    public bool   Available => IsPaddleInstalled();

    public Task<OcrResult> RecognizeAsync(byte[] imageBytes, string language = "en",
        CancellationToken ct = default)
        => Task.Run(() => RunPaddleOcr(imageBytes, language), ct);

    // ------------------------------------------------------------------
    // Internal: write image to temp file, call Python helper, parse stdout
    // ------------------------------------------------------------------

    private static OcrResult RunPaddleOcr(byte[] imageBytes, string language)
    {
        var tmpImg = Path.Combine(Path.GetTempPath(), $"sm_paddle_{Guid.NewGuid():N}.png");
        try
        {
            File.WriteAllBytes(tmpImg, imageBytes);

            // Use shipped helper script from tools\paddleocr\; fall back to temp copy.
            var scriptPath = File.Exists(AppPaths.PaddleHelperScript)
                ? AppPaths.PaddleHelperScript
                : EnsureHelperScript();
            var paddleLang = MapLanguage(language);

            // Use bundled portable Python from tools\paddleocr\python.exe if present.
            var psi = new ProcessStartInfo(AppPaths.PaddlePython,
                $"\"{scriptPath}\" \"{tmpImg}\" \"{paddleLang}\"")
            {
                RedirectStandardOutput = true,
                RedirectStandardError  = true,
                UseShellExecute        = false,
                CreateNoWindow         = true,
            };

            using var proc = Process.Start(psi)
                ?? throw new InvalidOperationException("Could not start Python process.");

            var stdout = proc.StandardOutput.ReadToEnd();
            proc.WaitForExit(120_000); // 2-minute timeout per page

            return new OcrResult(stdout.Trim(), Array.Empty<OcrWord>());
        }
        finally
        {
            try { File.Delete(tmpImg); } catch { }
        }
    }

    // Writes a small helper script to %TEMP% the first time it is needed.
    private static string EnsureHelperScript()
    {
        var path = Path.Combine(Path.GetTempPath(), "sm_paddle_ocr_helper.py");
        if (!File.Exists(path))
            File.WriteAllText(path, HelperScript);
        return path;
    }

    private const string HelperScript =
        "import sys\n" +
        "from paddleocr import PaddleOCR\n" +
        "img = sys.argv[1]\n" +
        "lang = sys.argv[2] if len(sys.argv) > 2 else 'en'\n" +
        "ocr = PaddleOCR(use_angle_cls=True, lang=lang, show_log=False)\n" +
        "result = ocr(img)\n" +
        "if result:\n" +
        "    for page in result:\n" +
        "        for item in (page or []):\n" +
        "            if item and len(item) > 1 and item[1]:\n" +
        "                print(item[1][0])\n";

    // Maps BCP-47 language codes to PaddleOCR language identifiers.
    private static string MapLanguage(string bcp47) =>
        bcp47.Split('-')[0].ToLowerInvariant() switch
        {
            "zh" or "zho" => "ch",
            "ja" or "jpn" => "japan",
            "ko" or "kor" => "korean",
            "fr" or "fra" => "french",
            "de" or "deu" => "german",
            "es" or "spa" => "es",
            "pt" or "por" => "pt",
            "ru" or "rus" => "ru",
            "ar" or "ara" => "ar",
            _             => "en",
        };

    private static bool IsPaddleInstalled()
    {
        try
        {
            // Accept either the bundled portable Python or the system Python.
            var python = AppPaths.PaddlePython;
            var psi = new ProcessStartInfo(python, "-c \"import paddleocr\"")
            {
                RedirectStandardOutput = true,
                RedirectStandardError  = true,
                UseShellExecute        = false,
                CreateNoWindow         = true,
            };
            using var p = Process.Start(psi);
            p?.WaitForExit(5000);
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
