// Splits a document into ordered chapters for audio export.
// A new chapter begins at every heading whose level is <= the chosen threshold.
// Content that precedes the first such heading becomes an "Intro" chapter.

using System;
using System.Collections.Generic;
using System.Linq;
using System.Text;
using ScanMaster.Core.Dom;

namespace ScanMaster.Core.Audio;

public static class ChapterPlanner
{
    /// <summary>Groups all document blocks (across pages) into chapters.</summary>
    public static List<AudioChapter> Plan(Document doc, int headingLevel)
    {
        var blocks = doc.Pages.SelectMany(p => p.Blocks).ToList();
        var chapters = new List<AudioChapter>();

        string currentTitle = "Intro";
        var    current      = new List<Block>();

        foreach (var b in blocks)
        {
            bool isChapterHeading = b.BlockKind == BlockType.Heading && b.Level <= headingLevel;
            if (isChapterHeading)
            {
                if (current.Count > 0)
                    chapters.Add(new AudioChapter(currentTitle, current));
                current      = new List<Block>();
                currentTitle = BlockText(b).Trim();
                if (string.IsNullOrWhiteSpace(currentTitle))
                    currentTitle = $"Chapter {chapters.Count + 1}";
            }
            current.Add(b);
        }
        if (current.Count > 0)
            chapters.Add(new AudioChapter(currentTitle, current));

        // No headings at all → one chapter covering the whole document.
        if (chapters.Count == 0)
            chapters.Add(new AudioChapter("Audiobook", blocks));

        return chapters;
    }

    /// <summary>The whole document as a single chapter (SingleFile mode).</summary>
    public static List<AudioChapter> Single(Document doc, string title)
        => new() { new AudioChapter(title, doc.Pages.SelectMany(p => p.Blocks).ToList()) };

    /// <summary>Groups pages into fixed-size chunks, independent of heading
    /// structure — for documents with no (or unreliable) headings, where
    /// <see cref="Plan"/> would otherwise collapse everything into one
    /// chapter covering the whole book.</summary>
    public static List<AudioChapter> PlanByPageCount(Document doc, int pagesPerFile)
    {
        pagesPerFile = Math.Max(1, pagesPerFile);
        var chapters = new List<AudioChapter>();
        for (int i = 0; i < doc.Pages.Count; i += pagesPerFile)
        {
            var pageChunk = doc.Pages.Skip(i).Take(pagesPerFile).ToList();
            var blocks    = pageChunk.SelectMany(p => p.Blocks).ToList();
            int first = i + 1, last = Math.Min(i + pagesPerFile, doc.Pages.Count);
            string title = first == last ? $"Page {first}" : $"Pages {first}-{last}";
            chapters.Add(new AudioChapter(title, blocks));
        }
        return chapters.Count == 0
            ? new List<AudioChapter> { new("Audiobook", doc.Pages.SelectMany(p => p.Blocks).ToList()) }
            : chapters;
    }

    /// <summary>Plain text of a block's runs (skips footnote-reference markers).</summary>
    public static string BlockText(Block b)
    {
        if (b.BlockKind == BlockType.Image)
            return string.IsNullOrWhiteSpace(b.ImageAlt) ? "" : b.ImageAlt!;

        var sb = new StringBuilder();
        foreach (var run in b.Runs)
            if (run.NoteRef is null)        // don't read inline note markers aloud
                sb.Append(run.Text);
        return sb.ToString();
    }
}
