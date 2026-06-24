// Scanned-PDF importer: renders each page via Windows.Data.Pdf, then runs OCR.
// Supports Windows OCR, Tesseract and PaddleOCR (stub) engines.
// Falls back to text extraction for pages that already have a text layer.
//
// Requires: net8.0-windows10.0.19041.0 (Windows.Data.Pdf is a WinRT type)

using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Runtime.InteropServices.WindowsRuntime;
using System.Threading;
using Windows.Data.Pdf;
using Windows.Graphics.Imaging;
using Windows.Storage.Streams;
using ScanMaster.Core.Dom;
using ScanMaster.Core.Net;
using ScanMaster.Core.Ocr;

namespace ScanMaster.Core.Import;

public class ScannedPdfImporter : IImporter
{
    private const string DebugArtifactPurpose = "ScannedPdfImporter.DebugArtifacts.v1";

    // ------------------------------------------------------------------
    // IImporter
    // ------------------------------------------------------------------

    public Document Import(string path, ImportOptions? options = null,
        Action<int, int>? progress = null)
        => Import(path, options, progress, onPage: null, ct: default);

    /// <summary>
    /// Overload that fires <paramref name="onPage"/> for every completed page so the
    /// caller can update the UI incrementally without waiting for the full import.
    /// Supports cancellation via <paramref name="ct"/>.
    /// </summary>
    public Document Import(string path, ImportOptions? options,
        Action<int, int>? progress, Action<Page>? onPage, CancellationToken ct = default)
    {
        options ??= new ImportOptions();

        var method = options.PdfMethod;
        if (method == "auto")
            method = DetectMethod(path);

        if (method == "text")
            return new PdfImporter().Import(path, options, progress);

        return ImportWithOcr(path, options, method, progress, onPage, ct);
    }

    // ------------------------------------------------------------------
    // Auto-detect: peek at first page; if < 50 chars assume scanned
    // ------------------------------------------------------------------

    private static string DetectMethod(string path)
    {
        try
        {
            var doc = new PdfImporter().Import(path, new ImportOptions { PdfMethod = "text" });
            var chars = doc.Pages.Sum(p => p.Blocks.Sum(b => b.Runs.Sum(r => r.Text.Length)));
            return chars >= 50 ? "text" : "windows";
        }
        catch { return "windows"; }
    }

    // ------------------------------------------------------------------
    // OCR path — renders each page → bytes → OCR engine → Document
    // ------------------------------------------------------------------

    private static Document ImportWithOcr(
        string path, ImportOptions options, string method,
        Action<int, int>? progress, Action<Page>? onPage = null,
        CancellationToken ct = default)
    {
        // Open PDF via Windows.Data.Pdf.
        // IMPORTANT: read all bytes into a MemoryStream FIRST and keep it alive for
        // the entire import loop.  PdfDocument holds a lazy reference to the stream
        // and calls it again on every RenderToStreamAsync — if the FileStream is
        // disposed after LoadFromStreamAsync returns, all subsequent renders produce
        // 0 bytes with no exception.
        PdfDocument pdfDoc;
        MemoryStream pdfMemStream;
        try
        {
            var pdfBytes  = File.ReadAllBytes(path);
            pdfMemStream  = new MemoryStream(pdfBytes);
            var ras       = pdfMemStream.AsRandomAccessStream();
            pdfDoc        = PdfDocument.LoadFromStreamAsync(ras).GetAwaiter().GetResult();
        }
        catch (Exception ex)
        {
            throw new InvalidOperationException(
                $"Cannot open PDF '{Path.GetFileName(path)}': {ex.Message}", ex);
        }

        var pages     = new List<Page>();
        var imageData  = new Dictionary<string, byte[]>();
        uint total     = pdfDoc.PageCount;
        int  dpi       = options.Dpi > 0 ? options.Dpi : 300;
        string? firstRenderError = null;
        string? firstOcrError    = null;
        int     page1Bytes       = 0;
        string  firstOcrText     = "(not attempted)";

        var ocrEngine = BuildOcrEngine(method, options);
        if (ocrEngine is null && method != "text")
        {
            var engineName = method == "ocr" ? options.OcrEngine : method;
            throw new InvalidOperationException(
                $"OCR engine '{engineName}' is not available. " +
                $"Install a language pack (Windows OCR) or Tesseract in tools\\tesseract\\.");
        }

        for (uint i = 0; i < total; i++)
        {
            ct.ThrowIfCancellationRequested();
            progress?.Invoke((int)i + 1, (int)total);

            using var pdfPage = pdfDoc.GetPage(i);

            byte[] pngBytes;
            try
            {
                pngBytes = RenderPage(pdfPage, dpi);
                if (pngBytes.Length == 0)
                    throw new InvalidOperationException("Render produced 0 bytes.");
            }
            catch (Exception ex)
            {
                firstRenderError ??= $"Page {i + 1}: {ex.Message}";
                var blank = new Page { Number = (int)i + 1 };
                pages.Add(blank);
                onPage?.Invoke(blank);
                continue;
            }

            // Save first page image and write a partial log immediately after page 1
            // so we have diagnostics even if the import is interrupted mid-way.
            if (i == 0)
            {
                page1Bytes = pngBytes.Length;
                try
                {
                    EncryptedArtifactStore.WriteBytes(
                        Path.Combine(AppPaths.UserDataDirectory, "debug_page_1.png.enc"),
                        pngBytes,
                        DebugArtifactPurpose);
                }
                catch { /* non-fatal */ }
            }

            // Scale the image down for OCR — 1700×2200 (≈150 DPI) is sufficient for
            // accurate recognition and is 4× fewer pixels than a 300 DPI render,
            // making Tesseract 4× faster without meaningful accuracy loss.
            var ocrBytes = ScaleForOcr(pngBytes);

            // OCR the (possibly scaled) image.
            string text = string.Empty;
            if (ocrEngine is not null)
            {
                try
                {
                    var ocrResult = ocrEngine.RecognizeAsync(ocrBytes, options.OcrLang)
                                             .GetAwaiter().GetResult();
                    text = ocrResult.Text ?? string.Empty;

                    if (i == 0)
                        firstOcrText = $"bytes_in={ocrBytes.Length} text_len={text.Length}"
                            + (text.Length > 0 ? $" preview={text[..Math.Min(120, text.Length)]}" : "");
                }
                catch (Exception ex)
                {
                    firstOcrError ??= $"[{ocrEngine.Name}] Page {i + 1}: {ex.GetType().Name}: {ex.Message}";
                    if (i == 0) firstOcrText = $"EXCEPTION: {ex.GetType().Name}: {ex.Message}";
                    text = string.Empty;
                }
            }

            // Write the diagnostic log right after page 1 so it exists even if the
            // import is later interrupted (e.g. ScanMaster closed mid-import).
            if (i == 0)
            {
                try
                {
                    var lines = new[]
                    {
                        $"Timestamp:          {DateTime.Now:O}",
                        $"PDF:                {path}",
                        $"Total pages:        {total}",
                        $"DPI:                {dpi}",
                        $"Engine:             {ocrEngine?.Name ?? "none"}",
                        $"Language:           {options.OcrLang}",
                        $"Page 1 PNG bytes:   {page1Bytes}",
                        $"Page 1 OCR result:  {firstOcrText}",
                        $"First render error: {firstRenderError ?? "none"}",
                        $"First OCR error:    {firstOcrError ?? "none"}",
                        "(log written after page 1 — may not reflect later pages)",
                    };
                    EncryptedArtifactStore.WriteText(
                        Path.Combine(AppPaths.UserDataDirectory, "ocr_debug.log.enc"),
                        string.Join(Environment.NewLine, lines) + Environment.NewLine,
                        DebugArtifactPurpose);
                }
                catch { /* non-fatal */ }
            }

            // Store image in the Document's ImageData dictionary so it can be
            // displayed in the editor and embedded when saving as SMDX.
            var imgKey = $"images/page_{i + 1:D4}.png";
            imageData[imgKey] = pngBytes;

            var blocks = TextToBlocks(text);
            var page = new Page
            {
                Number    = (int)i + 1,
                ImagePath = imgKey,
                Blocks    = blocks,
            };
            pages.Add(page);
            onPage?.Invoke(page);
        }

        // PDF bytes are no longer needed once all pages are rendered.
        pdfMemStream.Dispose();

        // Always write a diagnostic log so we can inspect render and OCR results.
        try
        {
            var logPath = Path.Combine(AppPaths.UserDataDirectory, "ocr_debug.log.enc");
            var lines   = new List<string>
            {
                $"Timestamp:          {DateTime.Now:O}",
                $"PDF:                {path}",
                $"Pages:              {total}",
                $"DPI:                {dpi}",
                $"Engine:             {ocrEngine?.Name ?? "none"}",
                $"Language:           {options.OcrLang}",
                $"Page 1 PNG bytes:   {page1Bytes}",
                $"  (image saved to debug_page_1.png.enc if > 0)",
                $"Page 1 OCR result:  {firstOcrText}",
                $"First render error: {firstRenderError ?? "none"}",
                $"First OCR error:    {firstOcrError ?? "none"}",
            };
            EncryptedArtifactStore.WriteText(
                logPath,
                string.Join(Environment.NewLine, lines) + Environment.NewLine,
                DebugArtifactPurpose);
        }
        catch { /* log write failure is non-fatal */ }

        if (pages.Count == 0)
            pages.Add(new Page { Number = 1 });

        var title = Path.GetFileNameWithoutExtension(path);

        // Surface the first error in the document description so MainWindow
        // can announce it via the status bar live region.
        var desc = firstRenderError is not null
            ? $"Render error — {firstRenderError}"
            : firstOcrError is not null
                ? $"OCR error — {firstOcrError}"
                : string.Empty;

        return new Document
        {
            Metadata  = new DocumentMetadata { Title = title, Description = desc },
            Pages     = pages,
            ImageData = imageData,
        };
    }

    // ------------------------------------------------------------------
    // Render a single PDF page to PNG bytes
    // ------------------------------------------------------------------

    private static byte[] RenderPage(PdfPage page, int dpi)
    {
        double scale = dpi / 72.0;
        var opts = new PdfPageRenderOptions
        {
            DestinationWidth  = (uint)Math.Max(1, page.Size.Width  * scale),
            DestinationHeight = (uint)Math.Max(1, page.Size.Height * scale),
            // Force PNG output so both Tesseract (Leptonica) and Windows OCR
            // receive a standard format they can reliably decode.  The default
            // BMP output from RenderToStreamAsync can be in a raw/non-standard
            // variant that Leptonica silently fails to load.
            BitmapEncoderId   = Windows.Graphics.Imaging.BitmapEncoder.PngEncoderId,
        };

        var mem = new InMemoryRandomAccessStream();
        page.RenderToStreamAsync(mem, opts).GetAwaiter().GetResult();
        mem.Seek(0);

        using var reader = new DataReader(mem);
        uint size = (uint)mem.Size;
        reader.LoadAsync(size).GetAwaiter().GetResult();
        var bytes = new byte[size];
        reader.ReadBytes(bytes);
        return bytes;
    }

    // ------------------------------------------------------------------
    // Scale an image down to OCR-friendly dimensions
    // ------------------------------------------------------------------

    // Max pixels for OCR. At 150 DPI an A4 page is ~1240×1754 px;
    // we allow a little headroom with 1700×2200.
    private const int OcrMaxWidth  = 1700;
    private const int OcrMaxHeight = 2200;

    private static byte[] ScaleForOcr(byte[] pngBytes)
    {
        try
        {
            // Decode the PNG to get its dimensions.
            using var inStream = new InMemoryRandomAccessStream();
            using (var writer = new DataWriter(inStream))
            {
                writer.WriteBytes(pngBytes);
                writer.StoreAsync().GetAwaiter().GetResult();
                writer.DetachStream();
            }
            inStream.Seek(0);

            var decoder = BitmapDecoder.CreateAsync(inStream).GetAwaiter().GetResult();
            uint w = decoder.PixelWidth;
            uint h = decoder.PixelHeight;

            // Already within bounds — return unchanged.
            if (w <= OcrMaxWidth && h <= OcrMaxHeight)
                return pngBytes;

            // Compute uniform scale factor.
            double scale = Math.Min((double)OcrMaxWidth / w, (double)OcrMaxHeight / h);
            uint newW = Math.Max(1, (uint)(w * scale));
            uint newH = Math.Max(1, (uint)(h * scale));

            // Transcode with resize.
            using var outStream = new InMemoryRandomAccessStream();
            var encoder = BitmapEncoder.CreateForTranscodingAsync(outStream, decoder)
                                       .GetAwaiter().GetResult();
            encoder.BitmapTransform.ScaledWidth       = newW;
            encoder.BitmapTransform.ScaledHeight      = newH;
            encoder.BitmapTransform.InterpolationMode = BitmapInterpolationMode.Fant;
            encoder.FlushAsync().GetAwaiter().GetResult();

            outStream.Seek(0);
            using var reader = new DataReader(outStream);
            uint size = (uint)outStream.Size;
            reader.LoadAsync(size).GetAwaiter().GetResult();
            var scaled = new byte[size];
            reader.ReadBytes(scaled);
            return scaled;
        }
        catch
        {
            // If scaling fails for any reason, pass the original bytes to OCR.
            return pngBytes;
        }
    }

    // ------------------------------------------------------------------
    // Build the requested OCR engine
    // ------------------------------------------------------------------

    private static IOcrEngine? BuildOcrEngine(string method, ImportOptions opts)
    {
        try
        {
            // If method is "ocr", use the engine from options; otherwise use method as the engine key
            var engineKey = method == "ocr" ? opts.OcrEngine : method;

            // For cloud OCR engines, pass PreferencesDb to GetEngine
            if (opts.PreferencesDb is not null &&
                engineKey is "mistral-ocr" or "mathpix" or "datalab" or "doctly" or "tensorlake")
            {
                return OcrDispatcher.GetEngine(engineKey, opts.PreferencesDb);
            }

            return OcrDispatcher.GetEngine(engineKey);
        }
        catch { return null; }
    }

    // ------------------------------------------------------------------
    // Convert raw OCR text to Block list
    // Each OCR line becomes its own paragraph so screen readers can
    // navigate line-by-line with arrow keys.  Blank lines are dropped.
    // ------------------------------------------------------------------

    private static List<Block> TextToBlocks(string text)
    {
        var blocks = new List<Block>();
        if (string.IsNullOrWhiteSpace(text))
        {
            blocks.Add(new Block
            {
                BlockKind = BlockType.Paragraph,
                Style     = "Normal",
                Runs      = new List<Run> { new Run { Text = string.Empty } },
            });
            return blocks;
        }

        // Split on every newline so each OCR line becomes its own paragraph.
        // This gives NVDA/JAWS short, navigable units instead of one enormous
        // run containing an entire page of text joined with spaces.
        var lines = text.Split(new[] { "\r\n", "\r", "\n" },
            StringSplitOptions.None);

        foreach (var line in lines)
        {
            var lineText = line.Trim();
            if (string.IsNullOrEmpty(lineText)) continue;
            blocks.Add(new Block
            {
                BlockKind = BlockType.Paragraph,
                Style     = "Normal",
                Runs      = new List<Run> { new Run { Text = lineText } },
            });
        }

        if (blocks.Count == 0)
            blocks.Add(new Block
            {
                BlockKind = BlockType.Paragraph,
                Style     = "Normal",
                Runs      = new List<Run> { new Run { Text = text.Trim() } },
            });

        return blocks;
    }

    // ------------------------------------------------------------------
    // Helper: count text characters using PdfPig (replaces PdfSharpCore
    // which could not decode fonts and returned empty for most PDFs)
    // ------------------------------------------------------------------

    public static (int TotalPages, int TextPages) CheckText(string path)
    {
        try
        {
            using var pdf  = UglyToad.PdfPig.PdfDocument.Open(path);
            int total      = pdf.NumberOfPages;
            int textPages  = 0;
            // Peek at up to 10 pages to keep the check fast.
            int sampleSize = Math.Min(total, 10);
            for (int i = 1; i <= sampleSize; i++)
            {
                var page  = pdf.GetPage(i);
                var words = page.GetWords().Take(5).ToList();
                if (words.Sum(w => w.Text.Length) >= 20) textPages++;
            }
            // Scale up the textPage count proportionally for the full document.
            if (sampleSize < total)
                textPages = (int)Math.Round((double)textPages / sampleSize * total);
            return (total, textPages);
        }
        catch { return (0, 0); }
    }
}
