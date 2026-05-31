// OCR engine abstraction.
// Three concrete engines mirror scan_master/ocr_utils.py:
//   WindowsOcrEngine  — WinRT Windows.Media.Ocr (built-in, no install)
//   TesseractOcrEngine — Tesseract via 'Tesseract' NuGet
//   PaddleOcrEngine   — PaddleOCR via PaddleSharp NuGet or Python subprocess

using System.Threading;
using System.Threading.Tasks;

namespace ScanMaster.Core.Ocr;

public record OcrResult(string Text, OcrWord[] Words);
public record OcrWord(string Text, System.Drawing.RectangleF Bounds, float Confidence);

public interface IOcrEngine
{
    string Name      { get; }
    bool   Available { get; }

    Task<OcrResult> RecognizeAsync(byte[] imageBytes, string language = "en",
        CancellationToken ct = default);
}
