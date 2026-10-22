// Heading-structure validator. Scans a document's heading blocks (in page
// order) and reports common accessibility violations that hurt screen-reader
// navigation:
//
//   • LevelSkipped     — H1 → H3 with no H2 in between (or any analogous jump
//                        of more than one level forward).
//   • StartsAboveOne   — first heading in the document is H2 or deeper.
//   • EmptyHeading     — heading block whose runs contain no visible text.
//
// Pure linter — does not edit the document. Designed to back the
// "Review ▸ Check Heading Structure…" dialog. Borrowed from Quill's
// markdown_sections.py.

using System;
using System.Collections.Generic;
using System.Linq;
using ScanMaster.Core.Dom;

namespace ScanMaster.Core.Accessibility;

public enum HeadingIssueKind
{
    LevelSkipped,
    StartsAboveOne,
    EmptyHeading,
}

/// <summary>One violation reported by the linter. Page/block indices let the
/// UI navigate to the offending heading.</summary>
public sealed record HeadingIssue(
    int               PageIndex,
    int               BlockIndex,
    string            Title,
    int               Level,
    int               PreviousLevel,
    HeadingIssueKind  Kind,
    string            Description);

public static class HeadingStructureLinter
{
    /// <summary>Scans the document's headings in reading order and returns the
    /// list of violations. Empty list means the heading structure is well-formed.</summary>
    public static IReadOnlyList<HeadingIssue> Lint(Document dom)
    {
        if (dom is null) throw new ArgumentNullException(nameof(dom));

        var issues = new List<HeadingIssue>();
        int previousLevel = 0;            // 0 = haven't seen a heading yet
        bool sawAnyHeading = false;

        for (int pi = 0; pi < dom.Pages.Count; pi++)
        {
            var page = dom.Pages[pi];
            for (int bi = 0; bi < page.Blocks.Count; bi++)
            {
                var block = page.Blocks[bi];
                if (block.BlockKind != BlockType.Heading) continue;

                var text  = string.Concat(block.Runs.Select(r => r.Text)).Trim();
                var level = Math.Clamp(block.Level, 1, 6);
                var title = string.IsNullOrEmpty(text) ? "(empty heading)" : text;

                // Empty headings — flagged separately. They still participate in
                // the level-skipping check below because some importers emit
                // styled-empty headings as anchors.
                if (string.IsNullOrEmpty(text))
                {
                    issues.Add(new HeadingIssue(
                        PageIndex:     pi,
                        BlockIndex:    bi,
                        Title:         title,
                        Level:         level,
                        PreviousLevel: previousLevel,
                        Kind:          HeadingIssueKind.EmptyHeading,
                        Description:   $"Heading level {level} on page {pi + 1} contains no text. "
                                      + "Screen-reader users will land on it without context."));
                }

                // First-ever heading is deeper than H1 — readers expect a
                // single H1 at the top of the document.
                if (!sawAnyHeading && level > 1)
                {
                    issues.Add(new HeadingIssue(
                        PageIndex:     pi,
                        BlockIndex:    bi,
                        Title:         title,
                        Level:         level,
                        PreviousLevel: 0,
                        Kind:          HeadingIssueKind.StartsAboveOne,
                        Description:   $"Document starts at heading level {level} instead of level 1. "
                                      + "Add a top-level heading or demote this one."));
                }

                // Level jumped down by more than 1 (e.g. H1 → H3).
                if (sawAnyHeading && level > previousLevel + 1)
                {
                    issues.Add(new HeadingIssue(
                        PageIndex:     pi,
                        BlockIndex:    bi,
                        Title:         title,
                        Level:         level,
                        PreviousLevel: previousLevel,
                        Kind:          HeadingIssueKind.LevelSkipped,
                        Description:   $"Skipped from level {previousLevel} to level {level}. "
                                      + $"Insert an intermediate heading (level {previousLevel + 1}) "
                                      + "or promote this one."));
                }

                previousLevel = level;
                sawAnyHeading = true;
            }
        }

        return issues;
    }
}
