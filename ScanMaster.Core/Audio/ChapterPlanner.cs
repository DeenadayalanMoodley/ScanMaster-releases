// Splits a document into ordered chapters for audio export.
// A new chapter begins at every heading whose level is <= the chosen threshold.
// Content that precedes the first such heading becomes an "Intro" chapter.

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
