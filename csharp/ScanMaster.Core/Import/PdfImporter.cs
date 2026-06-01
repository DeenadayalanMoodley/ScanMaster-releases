// PDF text extraction using PdfPig (UglyToad.PdfPig).
//
// PdfPig properly handles:
//   - Unicode text via ToUnicode CMaps
//   - Type0, Type1, TrueType, CIDFont fonts
//   - Compressed content streams (FlateDecode, LZW, etc.)
//   - Right-to-left and CJK text
//   - Text in forms (XObject streams)
//
// PdfSharpCore's custom Tj/TJ extraction was only able to decode
// Latin-1 literal strings and failed on virtually all modern PDFs.

using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Text;
using UglyToad.PdfPig;
using UglyToad.PdfPig.Content;
using ScanMaster.Core.Dom;
using DomPage  = ScanMaster.Core.Dom.Page;
using PdfPage  = UglyToad.PdfPig.Content.Page;

namespace ScanMaster.Core.Import;

public class PdfImporter : IImporter
{
    public Document Import(string path, ImportOptions? options = null,
        Action<int, int>? progress = null)
    {
        options ??= new ImportOptions();
        return ExtractText(path, progress);
    }

    private static Document ExtractText(string path, Action<int, int>? progress)
    {
        using var pdf = PdfDocument.Open(path);
        var pages     = new List<DomPage>();
        int total     = pdf.NumberOfPages;
        string title  = TryGetTitle(pdf, path);
        string author = TryGetAuthor(pdf);

        for (int i = 0; i < total; i++)
        {
            progress?.Invoke(i + 1, total);

            var pdfPage = pdf.GetPage(i + 1); // PdfPig pages are 1-based
            var blocks  = ExtractPageBlocks(pdfPage);
            pages.Add(new DomPage { Number = i + 1, Blocks = blocks });
        }

        if (pages.Count == 0)
            pages.Add(new DomPage { Number = 1 });

        return new Document
        {
            Metadata = new DocumentMetadata { Title = title, Author = author },
            Pages    = pages,
        };
    }

    // -----------------------------------------------------------------
    // Extract words from a page, group into lines, then into paragraphs.
    // PdfPig gives us each word with its bounding box, so we can
    // reconstruct reading order rather than relying on content-stream order.
    // -----------------------------------------------------------------

    private static List<Block> ExtractPageBlocks(PdfPage page)
    {
        var blocks = new List<Block>();

        try
        {
            // Get all words, sorted top→bottom then left→right.
            var words = page.GetWords()
                .OrderBy(w => -w.BoundingBox.Top)   // descending Y (PDF coords)
                .ThenBy(w => w.BoundingBox.Left)
                .ToList();

            if (words.Count == 0)
                return blocks;

            // Group words into lines by proximity of their vertical midpoints.
            var lines = GroupIntoLines(words);

            // Group lines into paragraphs (large vertical gap = new paragraph).
            var paragraphs = GroupIntoParagraphs(lines);

            foreach (var para in paragraphs)
            {
                var text = string.Join(" ", para.Select(line =>
                    string.Join(" ", line.Select(w => w.Text))));

                if (!string.IsNullOrWhiteSpace(text))
                    blocks.Add(new Block
                    {
                        BlockKind = BlockType.Paragraph,
                        Style     = "Normal",
                        Runs      = new List<Run> { new Run { Text = text.Trim() } },
                    });
            }
        }
        catch { /* malformed page — return empty */ }

        if (blocks.Count == 0)
            blocks.Add(new Block
            {
                BlockKind = BlockType.Paragraph,
                Style     = "Normal",
                Runs      = new List<Run> { new Run { Text = string.Empty } },
            });

        return blocks;
    }

    // Words whose vertical midpoints differ by less than this fraction of
    // the average word height are considered to be on the same line.
    private const double LineTolerance = 0.6;

    private static List<List<Word>> GroupIntoLines(List<Word> words)
    {
        var lines = new List<List<Word>>();
        if (words.Count == 0) return lines;

        double avgHeight = words.Average(w => w.BoundingBox.Height);
        double tolerance = avgHeight * LineTolerance;

        var currentLine = new List<Word> { words[0] };
        double currentMid = words[0].BoundingBox.Top - words[0].BoundingBox.Height / 2;

        foreach (var word in words.Skip(1))
        {
            double mid = word.BoundingBox.Top - word.BoundingBox.Height / 2;
            if (Math.Abs(mid - currentMid) <= tolerance)
            {
                currentLine.Add(word);
            }
            else
            {
                lines.Add(currentLine);
                currentLine = new List<Word> { word };
                currentMid  = mid;
            }
        }
        lines.Add(currentLine);
        return lines;
    }

    // Lines whose vertical gap exceeds this multiple of average line height
    // are treated as a paragraph break.
    private const double ParagraphGap = 1.5;

    private static List<List<List<Word>>> GroupIntoParagraphs(List<List<Word>> lines)
    {
        var paras = new List<List<List<Word>>>();
        if (lines.Count == 0) return paras;

        // Estimate average line height from first line's words.
        double avgLineH = lines[0].Count > 0
            ? lines[0].Average(w => w.BoundingBox.Height)
            : 12;
        double gapThreshold = avgLineH * ParagraphGap;

        var current = new List<List<Word>> { lines[0] };
        double prevBottom = lines[0].Max(w => w.BoundingBox.Bottom);

        foreach (var line in lines.Skip(1))
        {
            double lineTop = line.Max(w => w.BoundingBox.Top);
            double gap     = prevBottom - lineTop; // positive = gap between lines

            if (gap > gapThreshold)
            {
                paras.Add(current);
                current = new List<List<Word>>();
            }
            current.Add(line);
            prevBottom = line.Min(w => w.BoundingBox.Bottom);
        }
        if (current.Count > 0) paras.Add(current);
        return paras;
    }

    // -----------------------------------------------------------------
    // Metadata helpers
    // -----------------------------------------------------------------

    private static string TryGetTitle(PdfDocument pdf, string path)
    {
        try
        {
            var info = pdf.Information;
            if (!string.IsNullOrWhiteSpace(info.Title)) return info.Title;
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
