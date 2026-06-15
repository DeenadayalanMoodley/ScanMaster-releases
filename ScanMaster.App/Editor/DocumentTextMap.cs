// A plain-text snapshot of a FlowDocument plus a mapping from character offsets back
// to TextPointers. Built once and used to (a) send text to the grammar engine and
// (b) translate the engine's offset/length back into a selectable range — using ONE
// routine so the sent text and the mapping can never drift. Invisible screen-reader
// label runs (ImageAltRunTag) are excluded so they aren't grammar-checked and don't
// shift offsets.

using System.Collections.Generic;
using System.Text;
using System.Windows.Documents;

namespace ScanMaster.App.Editor;

public sealed class DocumentTextMap
{
    public string Text { get; }

    // Each segment: contiguous run text starting at output index OutStart, of Length
    // chars, beginning at TextPointer RunStart (a Text-context pointer in that run).
    private readonly List<(int OutStart, TextPointer RunStart, int Length)> _segments;

    private DocumentTextMap(string text, List<(int, TextPointer, int)> segments)
    {
        Text = text;
        _segments = segments;
    }

    public static DocumentTextMap Build(FlowDocument doc, string skipRunTag)
    {
        var sb = new StringBuilder();
        var segs = new List<(int, TextPointer, int)>();
        var pos = doc.ContentStart;
        bool atParagraphStart = true;

        while (pos is not null && pos.CompareTo(doc.ContentEnd) < 0)
        {
            var ctx = pos.GetPointerContext(System.Windows.Documents.LogicalDirection.Forward);
            if (ctx == TextPointerContext.Text)
            {
                var run = pos.Parent as Run;
                bool isLabel = (run?.Tag as string) == skipRunTag;
                var next = pos.GetNextContextPosition(System.Windows.Documents.LogicalDirection.Forward) ?? doc.ContentEnd;
                var chunk = new TextRange(pos, next).Text;
                if (!isLabel && chunk.Length > 0)
                {
                    segs.Add((sb.Length, pos, chunk.Length));
                    sb.Append(chunk);
                    atParagraphStart = false;
                }
                pos = next;
            }
            else
            {
                // Insert a single newline at each new (non-empty) paragraph so words
                // don't run together across paragraph boundaries.
                if (ctx == TextPointerContext.ElementStart && pos.Parent is Paragraph &&
                    !atParagraphStart)
                {
                    sb.Append('\n');
                    atParagraphStart = true;
                }
                pos = pos.GetNextContextPosition(System.Windows.Documents.LogicalDirection.Forward);
            }
        }

        return new DocumentTextMap(sb.ToString(), segs);
    }

    /// <summary>Maps a [offset, offset+length) span in <see cref="Text"/> back to a
    /// document range, or null if it cannot be resolved.</summary>
    public TextRange? Span(int offset, int length)
    {
        var start = Locate(offset);
        var end   = Locate(offset + length);
        return start is not null && end is not null ? new TextRange(start, end) : null;
    }

    private TextPointer? Locate(int offset)
    {
        foreach (var seg in _segments)
        {
            if (offset >= seg.OutStart && offset <= seg.OutStart + seg.Length)
                return seg.RunStart.GetPositionAtOffset(
                    offset - seg.OutStart, System.Windows.Documents.LogicalDirection.Forward);
        }
        return null;
    }
}
