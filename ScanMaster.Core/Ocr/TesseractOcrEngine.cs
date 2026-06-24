// Tesseract OCR engine using the 'Tesseract' NuGet package (v5.x).
// Wraps the native Tesseract C API via managed P/Invoke.
// Requires tessdata/ language files (already bundled in tools/tesseract/tessdata/).

using System;
using System.Collections.Generic;
using System.Drawing;
using System.IO;
using System.Linq;
using System.Threading;
using System.Threading.Tasks;
using Tesseract;

namespace ScanMaster.Core.Ocr;

public class TesseractOcrEngine : IOcrEngine
{
    private readonly string _tessDataPath;

    public string Name      => "Tesseract";
    public bool   Available => Directory.Exists(_tessDataPath);

    public static IReadOnlyList<string> ListLanguages()
    {
        // Use the writable mirror in installed mode so we see both bundled +
        // user-downloaded packs at once. In portable mode it's the same folder
        // as TessDataDirectory.
        var tessdata = AppPaths.WritableTessDataDirectory;
        if (!Directory.Exists(tessdata)) return new[] { "en" };
        return Directory.GetFiles(tessdata, "*.traineddata")
            .Select(f => Path.GetFileNameWithoutExtension(f))
            .OrderBy(l => l)
            .ToList();
    }

    public TesseractOcrEngine(string? tessDataPath = null)
    {
        // WritableTessDataDirectory mirrors bundled traineddata files into a
        // user-writable folder on first access in installed mode; using it as
        // the engine's data path lets newly-downloaded packs load without a
        // UAC-elevated copy into Program Files.
        _tessDataPath = tessDataPath
            ?? AppPaths.WritableTessDataDirectory;
    }

    public Task<OcrResult> RecognizeAsync(byte[] imageBytes, string language = "en",
        CancellationToken ct = default)
    {
        return Task.Run(() => RecognizeSync(imageBytes, language), ct);
    }

    private OcrResult RecognizeSync(byte[] imageBytes, string language)
    {
        // Map BCP-47 language code to Tesseract language code
        var lang = MapLanguage(language);

        using var engine = new TesseractEngine(_tessDataPath, lang, EngineMode.Default);
        using var pix    = Pix.LoadFromMemory(imageBytes);
        using var page   = engine.Process(pix);

        var text = page.GetText() ?? string.Empty;

        // Extract word-level bounding boxes
        var words = new List<OcrWord>();
        using var iter = page.GetIterator();
        iter.Begin();
        do
        {
            if (iter.TryGetBoundingBox(PageIteratorLevel.Word, out var rect))
            {
                var wordText = iter.GetText(PageIteratorLevel.Word) ?? string.Empty;
                var conf     = iter.GetConfidence(PageIteratorLevel.Word) / 100f;
                words.Add(new OcrWord(
                    wordText,
                    new RectangleF(rect.X1, rect.Y1, rect.Width, rect.Height),
                    conf));
            }
        } while (iter.Next(PageIteratorLevel.Word));

        return new OcrResult(text.TrimEnd(), words.ToArray());
    }

    private static string MapLanguage(string bcp47)
    {
        // Common BCP-47 → Tesseract language code mappings
        var map = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase)
        {
            ["en"] = "eng", ["en-US"] = "eng", ["en-GB"] = "eng",
            ["af"] = "afr", ["sq"] = "sqi", ["ar"] = "ara",
            ["zh"] = "chi_sim", ["zh-CN"] = "chi_sim", ["zh-TW"] = "chi_tra",
            ["hr"] = "hrv", ["cs"] = "ces", ["da"] = "dan",
            ["nl"] = "nld", ["fi"] = "fin", ["fr"] = "fra",
            ["de"] = "deu", ["el"] = "ell", ["he"] = "heb",
            ["hu"] = "hun", ["id"] = "ind", ["it"] = "ita",
            ["ja"] = "jpn", ["ko"] = "kor", ["ms"] = "msa",
            ["nb"] = "nor", ["pl"] = "pol", ["pt"] = "por",
            ["ro"] = "ron", ["ru"] = "rus", ["sk"] = "slk",
            ["sl"] = "slv", ["es"] = "spa", ["sv"] = "swe",
            ["tl"] = "tgl", ["th"] = "tha", ["tr"] = "tur",
            ["uk"] = "ukr", ["vi"] = "vie",
        };
        // Try exact match, then language-only prefix
        if (map.TryGetValue(bcp47, out var code)) return code;
        var prefix = bcp47.Split('-')[0];
        return map.TryGetValue(prefix, out code) ? code : "eng";
    }
}
