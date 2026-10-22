// PDF text extraction using PdfPig (UglyToad.PdfPig).
//
// Reading-order strategy
// ──────────────────────
// PdfPig's GetWords() returns words in PDF content-stream order, which may be
// right-to-left, column-by-column, or otherwise non-linear for some generators.
// Instead we work at the Letter level (individual glyphs) so we can sort by
// actual on-page position and reconstruct reading order ourselves:
//
//   1. Collect all Letters on the page.
//   2. Sort globally: baseline-Y descending (top of page first), then X ascending.
//   3. Group letters whose baselines fall within the same horizontal band → lines.
//   4. Within each line letters are already left-to-right from step 2.
//   5. Detect word gaps (X gap > ~half character width) and insert spaces.
//   6. Group lines separated by a large vertical gap → paragraph blocks.

using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Text;
using UglyToad.PdfPig;
using UglyToad.PdfPig.Content;
using ScanMaster.Core.Dom;
using DomPage = ScanMaster.Core.Dom.Page;
using PdfPage = UglyToad.PdfPig.Content.Page;

namespace ScanMaster.Core.Import;

public class PdfImporter : IImporter
{
    public Document Import(string path, ImportOptions? options = null,
        Action<int, int>? progress = null)
    {
        options ??= new ImportOptions();
        return ExtractText(path, progress);
    }

    // ── Top-level extraction ──────────────────────────────────────────────────

    private static Document ExtractText(string path, Action<int, int>? progress)
    {
        using var pdf       = PdfDocument.Open(path);
        var pages           = new List<DomPage>();
        var imageData       = new Dictionary<string, byte[]>();
        int total           = pdf.NumberOfPages;
        string title        = TryGetTitle(pdf, path);
        string author       = TryGetAuthor(pdf);

        for (int i = 0; i < total; i++)
        {
            progress?.Invoke(i + 1, total);
            var pdfPage = pdf.GetPage(i + 1);
            var blocks  = ExtractPageBlocks(pdfPage);

            // Extract embedded images from this PDF page.
            ExtractPageImages(pdfPage, i + 1, blocks, imageData);

            // Page-break separator between pages (not after the last page).
            if (i < total - 1)
                blocks.Add(new Block { BlockKind = BlockType.Break, BreakType = "page" });

            pages.Add(new DomPage { Number = i + 1, Blocks = blocks });
        }

        if (pages.Count == 0)
            pages.Add(new DomPage { Number = 1 });

        return new Document
        {
            Metadata  = new DocumentMetadata { Title = title, Author = author },
            Pages     = pages,
            ImageData = imageData,
        };
    }

    private static void ExtractPageImages(PdfPage page, int pageNum,
        List<Block> blocks, Dictionary<string, byte[]> imageData)
    {
        try
        {
            int imgIdx = 0;
            foreach (var img in page.GetImages())
            {
                try
                {
                    byte[]? pngBytes = null;
                    if (img.TryGetPng(out var png))
                        pngBytes = png;

                    if (pngBytes is null || pngBytes.Length == 0)
                        continue;

                    var key = $"images/page_{pageNum:D4}_img_{imgIdx:D3}.png";
                    imageData[key] = pngBytes;

                    blocks.Add(new Block
                    {
                        BlockKind   = BlockType.Image,
                        ImagePath   = key,
                        ImageAlt    = $"Image {imgIdx + 1} on page {pageNum}",
                        ImageWidth  = img.WidthInSamples,
                        ImageHeight = img.HeightInSamples,
                    });
                    imgIdx++;
                }
                catch { /* skip unreadable images */ }
            }
        }
        catch { /* page has no images or GetImages() not supported */ }
    }

    // ── Page extraction ───────────────────────────────────────────────────────

    private static List<Block> ExtractPageBlocks(PdfPage page)
    {
        var blocks = new List<Block>();
        try
        {
            // Work at letter level for position-accurate reading order.
            var letters = page.Letters
                .Where(l => l != null && !string.IsNullOrEmpty(l.Value))
                .ToList();

            if (letters.Count == 0)
                return EmptyBlocks();

            // Sort: top of page first (Y descending in PDF coords), then left→right.
            letters.Sort((a, b) =>
            {
                double dy = b.StartBaseLine.Y - a.StartBaseLine.Y;
                if (Math.Abs(dy) > 0.5) return dy > 0 ? 1 : -1;
                return a.StartBaseLine.X.CompareTo(b.StartBaseLine.X);
            });

            var textLines = GroupLettersIntoLines(letters);

            // Re-sort each line's letters by X so reading order is always
            // left→right, regardless of Y variation within the line.
            foreach (var line in textLines)
                line.Sort((a, b) => a.StartBaseLine.X.CompareTo(b.StartBaseLine.X));

            var paragraphs = GroupLineIntoParagraphs(textLines);

            foreach (var para in paragraphs)
            {
                var text = string.Join(" ", para.Select(BuildLineText));
                if (!string.IsNullOrWhiteSpace(text))
                    blocks.Add(MakeBlock(text.Trim()));
            }
        }
        catch { /* malformed page — fall through to empty block */ }

        return blocks.Count > 0 ? blocks : EmptyBlocks();
    }

    // ── Letter → line grouping ────────────────────────────────────────────────
    //
    // Letters arrive sorted top→bottom (Y desc).  Within a line, Y values are
    // close but not identical, so letters from the same visual row may be
    // interleaved by the global sort.  After grouping we re-sort each line by X.
    // Tolerance is relative to the tallest glyph seen so far on the current
    // line, so mixed-size text (e.g. ® superscript beside a title) stays together.

    private const double LineToleranceFactor = 0.55;

    private static List<List<Letter>> GroupLettersIntoLines(List<Letter> letters)
    {
        var lines   = new List<List<Letter>>();
        var current = new List<Letter> { letters[0] };
        double runningY  = letters[0].StartBaseLine.Y;
        double maxHeight = GlyphHeight(letters[0]);

        foreach (var letter in letters.Skip(1))
        {
            double tolerance = Math.Max(maxHeight, GlyphHeight(letter)) * LineToleranceFactor;

            if (Math.Abs(letter.StartBaseLine.Y - runningY) <= tolerance)
            {
                current.Add(letter);
                // Keep running average so the anchor drifts with subscripts/superscripts.
                runningY = current.Average(l => l.StartBaseLine.Y);
                double h = GlyphHeight(letter);
                if (h > maxHeight) maxHeight = h;
            }
            else
            {
                lines.Add(current);
                current    = new List<Letter> { letter };
                runningY   = letter.StartBaseLine.Y;
                maxHeight  = GlyphHeight(letter);
            }
        }
        lines.Add(current);
        return lines;
    }

    private static double GlyphHeight(Letter l)
    {
        // FontSize is the most reliable height proxy when GlyphRectangle is degenerate.
        double h = l.FontSize;
        try
        {
            double rh = l.GlyphRectangle.Height;
            if (rh > 0) h = rh;
        }
        catch { }
        return h > 0 ? h : 10.0;
    }

    // ── Line → paragraph grouping ─────────────────────────────────────────────
    //
    // A gap greater than ~1.4× the current line's character height signals a
    // new paragraph. Using the current line's height (not a page-wide average)
    // handles pages that mix large headings and small body text.

    private const double ParagraphGapFactor = 1.4;

    private static List<List<List<Letter>>> GroupLineIntoParagraphs(List<List<Letter>> lines)
    {
        var paras   = new List<List<List<Letter>>>();
        if (lines.Count == 0) return paras;

        var current    = new List<List<Letter>> { lines[0] };
        double prevBottom = LineBottom(lines[0]);

        foreach (var line in lines.Skip(1))
        {
            double lineH     = lines.Count > 0 ? LineMaxHeight(line) : 10.0;
            double threshold = lineH * ParagraphGapFactor;
            double lineTop   = LineTop(line);
            double gap       = prevBottom - lineTop;

            if (gap > threshold)
            {
                paras.Add(current);
                current = new List<List<Letter>>();
            }
            current.Add(line);
            prevBottom = LineBottom(line);
        }

        if (current.Count > 0) paras.Add(current);
        return paras;
    }

    private static double LineTop(List<Letter> line)
        => line.Max(l => l.StartBaseLine.Y);

    private static double LineBottom(List<Letter> line)
        => line.Min(l => l.StartBaseLine.Y - GlyphHeight(l));

    private static double LineMaxHeight(List<Letter> line)
        => line.Max(GlyphHeight);

    // ── Text reconstruction ───────────────────────────────────────────────────
    //
    // Insert a space between consecutive letters whenever the horizontal gap
    // between them exceeds ~40% of the average character width on this line.
    // This handles proportional fonts better than a fixed pixel threshold.

    private static string BuildLineText(List<Letter> line)
    {
        if (line.Count == 0) return string.Empty;

        double avgWidth = line.Average(l => Math.Max(l.Width, 1.0));
        double spaceThreshold = avgWidth * 0.4;

        var sb = new StringBuilder();
        sb.Append(line[0].Value);

        for (int i = 1; i < line.Count; i++)
        {
            double gap = line[i].StartBaseLine.X
                       - (line[i - 1].StartBaseLine.X + line[i - 1].Width);

            if (gap > spaceThreshold)
                sb.Append(' ');

            sb.Append(line[i].Value);
        }

        return sb.ToString();
    }

    // ── Helpers ───────────────────────────────────────────────────────────────

    private static Block MakeBlock(string text) => new()
    {
        BlockKind = BlockType.Paragraph,
        Style     = "Normal",
        Runs      = new List<Run> { new() { Text = text } },
    };

    private static List<Block> EmptyBlocks() =>
        new() { MakeBlock(string.Empty) };

    // ── Metadata ──────────────────────────────────────────────────────────────

    private static string TryGetTitle(PdfDocument pdf, string path)
    {
        try
        {
            var t = pdf.Information.Title;
            if (!string.IsNullOrWhiteSpace(t)) return t;
        }
        catch { }
        return Path.GetFileNameWithoutExtension(path);
    }

    private static string TryGetAuthor(PdfDocument pdf)
    {
        try { return pdf.Information.Author ?? string.Empty; }
        catch { return string.Empty; }
    }
}
