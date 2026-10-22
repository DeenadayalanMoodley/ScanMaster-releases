// Windows OCR engine using WinRT Windows.Media.Ocr.
// Available on Windows 10+ with no extra install.
// Requires net8.0-windows10.0.19041.0 TFM (already set in Core.csproj).

using System;
using System.Collections.Generic;
using System.Drawing;
using System.IO;
using System.Runtime.InteropServices.WindowsRuntime;
using System.Threading;
using System.Threading.Tasks;
using Windows.Globalization;
using Windows.Graphics.Imaging;
using Windows.Media.Ocr;

namespace ScanMaster.Core.Ocr;

public class WindowsOcrEngine : IOcrEngine
{
    public string Name      => "Windows OCR";
    public bool   Available => OcrEngine.IsLanguageSupported(new Language("en"));

    public async Task<OcrResult> RecognizeAsync(byte[] imageBytes, string language = "en",
        CancellationToken ct = default)
    {
        // Select language, fall back to first available
        var lang   = new Language(language);
        var engine = OcrEngine.TryCreateFromLanguage(lang)
                  ?? OcrEngine.TryCreateFromUserProfileLanguages()
                  ?? throw new InvalidOperationException("No OCR language pack available.");

        // Decode image bytes → SoftwareBitmap
        SoftwareBitmap bitmap;
        using (var ms    = new MemoryStream(imageBytes))
        using (var rasMs = ms.AsRandomAccessStream())
        {
            var decoder = await BitmapDecoder.CreateAsync(rasMs).AsTask(ct);
            bitmap = await decoder.GetSoftwareBitmapAsync().AsTask(ct);
        }

        // Ensure correct pixel format
        if (bitmap.BitmapPixelFormat != BitmapPixelFormat.Bgra8 ||
            bitmap.BitmapAlphaMode   != BitmapAlphaMode.Premultiplied)
        {
            bitmap = SoftwareBitmap.Convert(bitmap,
                BitmapPixelFormat.Bgra8, BitmapAlphaMode.Premultiplied);
        }

        var ocrResult = await engine.RecognizeAsync(bitmap).AsTask(ct);

        // Flatten WinRT result into OcrResult
        var words = new List<OcrWord>();
        var sb    = new System.Text.StringBuilder();

        foreach (var ocrLine in ocrResult.Lines)
        {
            foreach (var word in ocrLine.Words)
            {
                var r = word.BoundingRect;
                words.Add(new OcrWord(
                    word.Text,
                    new RectangleF((float)r.X, (float)r.Y, (float)r.Width, (float)r.Height),
                    1f));
                sb.Append(word.Text);
                sb.Append(' ');
            }
            sb.AppendLine();
        }

        return new OcrResult(sb.ToString().TrimEnd(), words.ToArray());
    }
}
