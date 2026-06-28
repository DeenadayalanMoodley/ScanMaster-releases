// Slices a Document into smaller Documents according to a SplitStrategy.
// Used by the File ▸ Split and Convert dialog so users can break a long
// book into per-chapter or per-section files in any export format.
//
// Implementation note: each slice keeps the source document's Metadata,
// PageLayout, Styles, ImageData, and Notes intact — we only partition the
// pages/blocks. The output is always Document instances ready for
// ExportDispatcher.ExportFile, so every document format we ship with is
// supported uniformly.

using System;
using System.Collections.Generic;
using System.Linq;
using System.Text.RegularExpressions;
using ScanMaster.Core.Dom;

namespace ScanMaster.Core.Documents;

public enum SplitMode
{
    HeadingLevel,
    SectionBreak,
    Volume,           // top-level structural — treats Heading level 1 as volume marker
    Regex,
    EveryNPages,
    EveryNWords,
}

public sealed record SplitStrategy(
    SplitMode Mode,
    int       HeadingLevel = 1,
    string    Pattern      = "",
    int       PageInterval = 50,
    int       WordInterval = 5000);

/// <summary>A planned slice — what the splitter computed before any output
/// happens. Surface this to the user as a preview so they can confirm
/// before running.</summary>
public sealed record DocumentSlice(
    string   Title,        // proposed file-name stem
    Document Document);    // the sliced Document, ready for ExportDispatcher

public static class DocumentSplitter
{
    public static IReadOnlyList<DocumentSlice> Split(Document source, SplitStrategy strategy)
    {
        return strategy.Mode switch
        {
            SplitMode.HeadingLevel => SplitByHeading(source, strategy.HeadingLevel),
            SplitMode.Volume       => SplitByHeading(source, 1),
            SplitMode.SectionBreak => SplitByBreak(source, "section"),
            SplitMode.Regex        => SplitByRegex(source, strategy.Pattern),
            SplitMode.EveryNPages  => SplitByPageCount(source, Math.Max(1, strategy.PageInterval)),
            SplitMode.EveryNWords  => SplitByWordCount(source, Math.Max(1, strategy.WordInterval)),
            _                      => new[] { Whole(source) },
        };
    }

    // ── Heading / Volume ──────────────────────────────────────────────────────

    private static List<DocumentSlice> SplitByHeading(Document src, int level)
    {
        var slices = new List<DocumentSlice>();
        var currentBlocks = new List<Block>();
        string currentTitle = "Preamble";
        int partNum = 0;

        foreach (var page in src.Pages)
        {
            foreach (var block in page.Blocks)
            {
                if (block.BlockKind == BlockType.Heading && block.Level == level)
                {
                    if (currentBlocks.Count > 0)
                        slices.Add(BuildSlice(src, currentTitle, ++partNum, currentBlocks));
                    currentBlocks = new List<Block> { block };
                    currentTitle = ExtractTitle(block) ?? $"Part {partNum + 1}";
                }
                else
                {
                    currentBlocks.Add(block);
                }
            }
        }
        if (currentBlocks.Count > 0)
            slices.Add(BuildSlice(src, currentTitle, ++partNum, currentBlocks));
        return slices.Count == 0 ? new List<DocumentSlice> { Whole(src) } : slices;
    }

    // ── Section break ────────────────────────────────────────────────────────

    private static List<DocumentSlice> SplitByBreak(Document src, string breakType)
    {
        var slices = new List<DocumentSlice>();
        var currentBlocks = new List<Block>();
        int partNum = 0;

        foreach (var page in src.Pages)
        {
            foreach (var block in page.Blocks)
            {
                if (block.BlockKind == BlockType.Break &&
                    string.Equals(block.BreakType, breakType, StringComparison.OrdinalIgnoreCase))
                {
                    if (currentBlocks.Count > 0)
                        slices.Add(BuildSlice(src, $"Section {partNum + 1}", ++partNum, currentBlocks));
                    currentBlocks = new List<Block>();
                }
                else
                {
                    currentBlocks.Add(block);
                }
            }
        }
        if (currentBlocks.Count > 0)
            slices.Add(BuildSlice(src, $"Section {partNum + 1}", ++partNum, currentBlocks));
        return slices.Count == 0 ? new List<DocumentSlice> { Whole(src) } : slices;
    }

    // ── Regex ────────────────────────────────────────────────────────────────

    private static List<DocumentSlice> SplitByRegex(Document src, string pattern)
    {
        if (string.IsNullOrWhiteSpace(pattern))
            return new List<DocumentSlice> { Whole(src) };

        Regex re;
        try { re = new Regex(pattern, RegexOptions.CultureInvariant); }
        catch { return new List<DocumentSlice> { Whole(src) }; }

        var slices = new List<DocumentSlice>();
        var currentBlocks = new List<Block>();
        string currentTitle = "Preamble";
        int partNum = 0;

        foreach (var page in src.Pages)
        {
            foreach (var block in page.Blocks)
            {
                var text = BlockText(block);
                if (text.Length > 0 && re.IsMatch(text))
                {
                    if (currentBlocks.Count > 0)
                        slices.Add(BuildSlice(src, currentTitle, ++partNum, currentBlocks));
                    currentBlocks = new List<Block> { block };
                    currentTitle = TrimTitle(text);
                }
                else
                {
                    currentBlocks.Add(block);
                }
            }
        }
        if (currentBlocks.Count > 0)
            slices.Add(BuildSlice(src, currentTitle, ++partNum, currentBlocks));
        return slices.Count == 0 ? new List<DocumentSlice> { Whole(src) } : slices;
    }

    // ── Page count ───────────────────────────────────────────────────────────

    private static List<DocumentSlice> SplitByPageCount(Document src, int interval)
    {
        var slices = new List<DocumentSlice>();
        int partNum = 0;
        for (int i = 0; i < src.Pages.Count; i += interval)
        {
            var chunk = src.Pages.Skip(i).Take(interval).ToList();
            partNum++;
            slices.Add(new DocumentSlice(
                $"Part {partNum}",
                src with { Pages = RenumberPages(chunk) }));
        }
        return slices.Count == 0 ? new List<DocumentSlice> { Whole(src) } : slices;
    }

    // ── Word count ───────────────────────────────────────────────────────────

    private static List<DocumentSlice> SplitByWordCount(Document src, int interval)
    {
        var slices = new List<DocumentSlice>();
        var currentBlocks = new List<Block>();
        int currentWords = 0;
        int partNum = 0;

        foreach (var page in src.Pages)
        {
            foreach (var block in page.Blocks)
            {
                currentBlocks.Add(block);
                currentWords += CountWords(BlockText(block));
                if (currentWords >= interval)
                {
                    slices.Add(BuildSlice(src, $"Part {partNum + 1}", ++partNum, currentBlocks));
                    currentBlocks = new List<Block>();
                    currentWords = 0;
                }
            }
        }
        if (currentBlocks.Count > 0)
            slices.Add(BuildSlice(src, $"Part {partNum + 1}", ++partNum, currentBlocks));
        return slices.Count == 0 ? new List<DocumentSlice> { Whole(src) } : slices;
    }

    // ── Helpers ──────────────────────────────────────────────────────────────

    private static DocumentSlice BuildSlice(Document src, string title, int partNum, List<Block> blocks)
    {
        // One slice = one Page containing all the chunked blocks. This keeps
        // the output simple and round-trips cleanly into every exporter.
        var newPage = new Page
        {
            Number    = 1,
            Lang      = src.Metadata.Lang,
            Direction = "ltr",
            Blocks    = blocks,
        };
        var sliced = src with
        {
            Metadata = src.Metadata with { Title = title },
            Pages    = new List<Page> { newPage },
        };
        return new DocumentSlice(title, sliced);
    }

    private static DocumentSlice Whole(Document src)
        => new(src.Metadata.Title.Length > 0 ? src.Metadata.Title : "document", src);

    private static List<Page> RenumberPages(List<Page> pages)
    {
        for (int i = 0; i < pages.Count; i++)
            pages[i] = pages[i] with { Number = i + 1 };
        return pages;
    }

    private static string? ExtractTitle(Block heading)
    {
        var text = BlockText(heading).Trim();
        return string.IsNullOrEmpty(text) ? null : TrimTitle(text);
    }

    private static string TrimTitle(string raw)
    {
        var oneLine = raw.Replace('\n', ' ').Replace('\r', ' ').Trim();
        return oneLine.Length <= 80 ? oneLine : oneLine.Substring(0, 77) + "…";
    }

    private static string BlockText(Block b) => string.Concat(b.Runs.Select(r => r.Text));

    private static int CountWords(string text)
    {
        int count = 0;
        bool inWord = false;
        foreach (var c in text)
        {
            bool isSpace = char.IsWhiteSpace(c);
            if (!isSpace && !inWord) { count++; inWord = true; }
            else if (isSpace) inWord = false;
        }
        return count;
    }
}
