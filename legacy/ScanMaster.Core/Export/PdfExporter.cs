// PDF export via PdfSharpCore.
// Produces a paginated PDF from the ScanMaster DOM.
// No external tools required — fully portable.
//
// Layout model
// ─────────────
//   • One PdfPage per DOM Page.
//   • Block → paragraph of text; BlockType.Break(page) → new PDF page.
//   • Headings use proportionally larger bold fonts.
//   • Runs with bold/italic/colour are rendered with matching XFont / XBrush.
//   • Images embedded from Page.ImagePath or Block.ImagePath.
//   • Tables: each cell is visited in reading order, separated by tab stops.
//   • Word-wrapping is implemented manually via XGraphics.MeasureString.
//   • Font sizes in the DOM are in half-points; PDF sizes are in points.

using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using PdfSharpCore.Drawing;
using PdfSharpCore.Drawing.Layout;
using PdfSharpCore.Pdf;
using ScanMaster.Core.Dom;

namespace ScanMaster.Core.Export;

public class PdfExporter : IExporter
{
    // ------------------------------------------------------------------
    // IExporter
    // ------------------------------------------------------------------

    public void Export(Document doc, string path, ExportOptions? options = null)
    {
        var pdf = new PdfDocument();
        pdf.Info.Title   = doc.Metadata.Title;
        pdf.Info.Author  = doc.Metadata.Author;
        pdf.Info.Subject = doc.Metadata.Subject;
        pdf.Info.Creator = "ScanMaster";

        var ctx = new RenderContext(doc);

        foreach (var domPage in doc.Pages)
            RenderPage(pdf, domPage, ctx);

        if (pdf.PageCount == 0)
            pdf.AddPage();   // guarantee at least one page

        pdf.Save(path);
    }

    // ------------------------------------------------------------------
    // Per-page rendering
    // ------------------------------------------------------------------

    private static void RenderPage(PdfDocument pdf, Page domPage, RenderContext ctx)
    {
        var layout = domPage.Layout ?? ctx.Doc.PageLayout;

        // Convert twips to points (1 twip = 1/20 pt). Swap width/height for
        // landscape so the page renders with the user's chosen orientation.
        double pageW  = layout.Width  / 20.0;
        double pageH  = layout.Height / 20.0;
        if (layout.Landscape) (pageW, pageH) = (pageH, pageW);
        double mLeft  = layout.MarginLeft   / 20.0;
        double mRight = layout.MarginRight  / 20.0;
        double mTop   = layout.MarginTop    / 20.0;
        double mBot   = layout.MarginBottom / 20.0;
        double bodyW  = pageW - mLeft - mRight;

        var pdfPage = pdf.AddPage();
        pdfPage.Width  = XUnit.FromPoint(pageW);
        pdfPage.Height = XUnit.FromPoint(pageH);

        using var gfx = XGraphics.FromPdfPage(pdfPage);

        var state = new PageState(mLeft, mTop, mBot, bodyW, pageH, gfx, pdf);

        // Render header blocks
        foreach (var b in domPage.Header)
            state.Y = RenderBlock(b, state, ctx);

        // Draw scanned-page image (if present) at top of body area
        if (domPage.ImagePath is { Length: > 0 } imgPath && File.Exists(imgPath))
        {
            const double maxImgH = 200; // max 200pt for embedded scan thumbnail
            try
            {
                var img  = XImage.FromFile(imgPath);
                double ih = Math.Min(maxImgH, img.PointHeight);
                double iw = img.PointWidth * (ih / img.PointHeight);
                gfx.DrawImage(img, mLeft, state.Y, iw, ih);
                state.Y += ih + 6;
            }
            catch { /* skip unreadable images */ }
        }

        // Render content blocks
        foreach (var b in domPage.Blocks)
        {
            if (b.BlockKind == BlockType.Break && b.BreakType == "page")
            {
                // Insert a new PDF page for explicit page breaks
                RenderPage(pdf, new Page
                {
                    Number = domPage.Number,
                    Layout = domPage.Layout,
                    Blocks = domPage.Blocks
                        .SkipWhile(x => x != b)
                        .Skip(1)
                        .ToList(),
                }, ctx);
                return; // remaining blocks rendered recursively
            }

            state.Y = RenderBlock(b, state, ctx);
        }

        // Render footer blocks
        double footerY = pageH - mBot;
        foreach (var b in domPage.Footer)
            footerY = RenderBlock(b, new PageState(mLeft, footerY, 0, bodyW, pageH, gfx, pdf), ctx);
    }

    // ------------------------------------------------------------------
    // Block rendering — returns the Y position after the block
    // ------------------------------------------------------------------

    private static double RenderBlock(Block b, PageState st, RenderContext ctx)
    {
        switch (b.BlockKind)
        {
            case BlockType.Heading:
                return RenderParagraph(b, st, ctx, isHeading: true);

            case BlockType.Code:
                return RenderCode(b, st, ctx);

            case BlockType.Quote:
                return RenderParagraph(b, st, ctx, indentExtra: 36);

            case BlockType.List:
                return RenderList(b, st, ctx);

            case BlockType.Image:
                return RenderInlineImage(b, st);

            case BlockType.Table:
                return RenderTable(b, st, ctx);

            case BlockType.Break:
                return st.Y + 12; // section/column break — vertical gap

            default: // Paragraph
                return RenderParagraph(b, st, ctx);
        }
    }

    // ------------------------------------------------------------------
    // Paragraph rendering
    // ------------------------------------------------------------------

    private static double RenderParagraph(Block b, PageState st, RenderContext ctx,
        bool isHeading = false, double indentExtra = 0)
    {
        double spaceB = b.SpaceBefore / 20.0;
        double spaceA = b.SpaceAfter  / 20.0;
        double indentL = b.IndentLeft / 20.0 + indentExtra;

        double y = st.Y + spaceB;

        // Build a list of (text, XFont, XBrush) for each run
        var segments = BuildSegments(b.Runs, b, isHeading, ctx);
        if (segments.Count == 0)
        {
            // empty paragraph — add a line-height gap
            var blankFont = HeadingFont(isHeading ? b.Level : 0, false, false);
            y += blankFont.Height + spaceA;
            return y;
        }

        // Merge consecutive same-font segments into lines with word wrap
        double x     = st.Left + indentL;
        double lineW = st.Width - indentL;
        var    align = ParseAlignment(b.Alignment);

        y = DrawSegmentLines(st.Gfx, segments, x, y, lineW, align, st);
        return y + spaceA;
    }

    // ------------------------------------------------------------------
    // Code block rendering — monospace, no wrap (truncate)
    // ------------------------------------------------------------------

    private static double RenderCode(Block b, PageState st, RenderContext ctx)
    {
        const double pad = 6;
        var font  = new XFont("Courier New", 9, XFontStyle.Regular);
        var brush = XBrushes.Black;

        // Draw light grey background
        var text     = string.Concat(b.Runs.Select(r => r.Text));
        var lines    = text.Split('\n');
        double lineH = font.Height + 2;
        double boxH  = lines.Length * lineH + pad * 2;

        st.Gfx.DrawRectangle(XBrushes.LightGray,
            st.Left, st.Y, st.Width, boxH);

        double y = st.Y + pad;
        foreach (var line in lines)
        {
            st.Gfx.DrawString(line, font, brush,
                new XRect(st.Left + pad, y, st.Width - pad * 2, lineH),
                XStringFormats.TopLeft);
            y += lineH;
        }

        return st.Y + boxH + 6;
    }

    // ------------------------------------------------------------------
    // List rendering
    // ------------------------------------------------------------------

    private static double RenderList(Block b, PageState st, RenderContext ctx)
    {
        const double bulletW = 18;
        const double indent  = 18;

        var font    = BodyFont(false, false);
        var brush   = XBrushes.Black;
        double lineH = font.Height + 4;
        double y    = st.Y;

        // Simple single-level list
        int itemNum = b.ListStart;
        // Each run group ending with \n is treated as one list item
        var allText = string.Concat(b.Runs.Select(r => r.Text));
        var items   = allText.Split('\n').Where(s => s.Length > 0).ToList();
        if (items.Count == 0) items = new List<string> { allText };

        foreach (var item in items)
        {
            string bullet = b.IsOrdered ? $"{itemNum}." : "•";
            st.Gfx.DrawString(bullet, font, brush,
                new XRect(st.Left, y, bulletW, lineH), XStringFormats.TopLeft);

            var wrapped = WrapText(item, font, st.Gfx, st.Width - indent - bulletW);
            foreach (var wline in wrapped)
            {
                st.Gfx.DrawString(wline, font, brush,
                    new XRect(st.Left + bulletW, y, st.Width - bulletW, lineH),
                    XStringFormats.TopLeft);
                y += lineH;
            }
            if (wrapped.Count == 0) y += lineH;
            itemNum++;
        }

        return y + 2;
    }

    // ------------------------------------------------------------------
    // Inline image block
    // ------------------------------------------------------------------

    private static double RenderInlineImage(Block b, PageState st)
    {
        if (b.ImagePath is not { Length: > 0 } imgPath || !File.Exists(imgPath))
            return st.Y;

        try
        {
            var img  = XImage.FromFile(imgPath);
            double iw = b.ImageWidth.HasValue  ? b.ImageWidth.Value  / 20.0 : img.PointWidth;
            double ih = b.ImageHeight.HasValue ? b.ImageHeight.Value / 20.0 : img.PointHeight;

            // Constrain to body width
            if (iw > st.Width) { ih = ih * st.Width / iw; iw = st.Width; }

            st.Gfx.DrawImage(img, st.Left, st.Y, iw, ih);
            return st.Y + ih + 6;
        }
        catch { return st.Y; }
    }

    // ------------------------------------------------------------------
    // Table rendering — simplified: rows separated by lines
    // ------------------------------------------------------------------

    private static double RenderTable(Block b, PageState st, RenderContext ctx)
    {
        if (b.TableRows is null) return st.Y;

        var font  = BodyFont(false, false);
        var brush = XBrushes.Black;
        double y  = st.Y;

        int rowCount = b.TableRows.Count;
        int colCount = b.TableRows.Count > 0 ? b.TableRows[0].Count : 0;
        if (colCount == 0) return y;

        double cellW  = st.Width / colCount;
        double lineH  = font.Height + 4;
        double cellPad = 3;

        // Draw table border
        st.Gfx.DrawRectangle(XPens.Gray, st.Left, y, st.Width,
            rowCount * (lineH + cellPad * 2));

        for (int ri = 0; ri < b.TableRows.Count; ri++)
        {
            var row = b.TableRows[ri];
            double rowH = lineH + cellPad * 2;

            // Alternating row background
            if (ri == 0)
                st.Gfx.DrawRectangle(new XSolidBrush(XColor.FromArgb(220, 220, 220)),
                    st.Left, y, st.Width, rowH);

            for (int ci = 0; ci < row.Count; ci++)
            {
                var cellBlocks = row[ci];
                var cellText   = string.Concat(
                    cellBlocks.SelectMany(bl => bl.Runs).Select(r => r.Text));
                var cellFont   = ri == 0 ? BodyFont(bold: true, italic: false) : font;

                st.Gfx.DrawString(cellText, cellFont, brush,
                    new XRect(st.Left + ci * cellW + cellPad, y + cellPad,
                        cellW - cellPad * 2, rowH - cellPad * 2),
                    XStringFormats.TopLeft);

                // Vertical cell divider
                if (ci > 0)
                    st.Gfx.DrawLine(XPens.LightGray,
                        st.Left + ci * cellW, y,
                        st.Left + ci * cellW, y + rowH);
            }

            // Horizontal row divider
            st.Gfx.DrawLine(XPens.Gray,
                st.Left, y + rowH, st.Left + st.Width, y + rowH);

            y += rowH;
        }

        return y + 6;
    }

    // ------------------------------------------------------------------
    // Segment building — convert Runs to (text, font, brush) triples
    // ------------------------------------------------------------------

    private record Segment(string Text, XFont Font, XBrush Brush);

    private static List<Segment> BuildSegments(
        List<Run> runs, Block block, bool isHeading, RenderContext ctx)
    {
        var result = new List<Segment>();
        foreach (var run in runs)
        {
            if (string.IsNullOrEmpty(run.Text)) continue;

            bool bold   = run.Bold   || (isHeading && block.Level <= 3);
            bool italic = run.Italic;
            XFont font;

            if (isHeading)
                font = HeadingFont(block.Level, italic, false);
            else if (run.FontFace is { Length: > 0 } face)
                font = new XFont(face, run.FontSize.HasValue ? run.FontSize.Value / 2.0 : 12,
                    FontStyle(bold, italic));
            else
                font = BodyFont(bold, italic);

            XBrush brush = run.Colour is { Length: 7 } hex
                ? new XSolidBrush(ParseHexColour(hex))
                : XBrushes.Black;

            result.Add(new Segment(run.Text, font, brush));
        }
        return result;
    }

    // ------------------------------------------------------------------
    // Multi-segment line drawing with word wrap
    // ------------------------------------------------------------------

    private static double DrawSegmentLines(
        XGraphics gfx, List<Segment> segs,
        double x, double y, double lineW, XStringAlignment align,
        PageState st)
    {
        // Simple approach: concatenate all text, determine dominant font, wrap, draw
        // For mixed-font runs, draw each segment on its own portion of the line.
        // Full implementation: word-wrap across the whole line budget.

        // Build one flat list of words with their segment index
        var wordList = new List<(string Word, int SegIdx)>();
        for (int si = 0; si < segs.Count; si++)
        {
            var words = segs[si].Text.Replace("\r", "").Split(' ');
            foreach (var w in words)
                wordList.Add((w, si));
        }

        double curY  = y;
        int    wi    = 0;
        double lineH = segs.Max(s => s.Font.Height) + 3;

        while (wi < wordList.Count)
        {
            // Build a line of words that fits within lineW
            var    lineWords  = new List<(string Word, int SegIdx)>();
            double lineUsed   = 0;
            bool   first      = true;

            while (wi < wordList.Count)
            {
                var (word, si) = wordList[wi];
                if (string.IsNullOrEmpty(word)) { wi++; continue; }

                var font      = segs[si].Font;
                var measured  = gfx.MeasureString((first ? "" : " ") + word, font);
                double wordW  = measured.Width;

                if (!first && lineUsed + wordW > lineW && lineWords.Count > 0)
                    break; // start new line

                lineWords.Add((word, si));
                lineUsed += wordW + (first ? 0 : gfx.MeasureString(" ", font).Width);
                first = false;
                wi++;
            }

            if (lineWords.Count == 0) { wi++; continue; }

            // Draw the line
            double cx = x;
            if (align == XStringAlignment.Center)
                cx = x + (lineW - lineUsed) / 2;
            else if (align == XStringAlignment.Far)
                cx = x + lineW - lineUsed;

            // Check page overflow — just continue on same page (no auto page-break for now)
            if (curY + lineH > st.PageH - st.MarginBot)
                curY = st.MarginTop; // restart at top (simple approach)

            bool firstWord = true;
            foreach (var (word, si) in lineWords)
            {
                string token = (firstWord ? "" : " ") + word;
                var seg = segs[si];
                gfx.DrawString(token, seg.Font, seg.Brush,
                    new XPoint(cx, curY + seg.Font.Height));
                cx += gfx.MeasureString(token, seg.Font).Width;
                firstWord = false;
            }

            curY += lineH;
        }

        return curY;
    }

    // ------------------------------------------------------------------
    // Word-wrap helper — returns a list of lines
    // ------------------------------------------------------------------

    private static List<string> WrapText(string text, XFont font, XGraphics gfx, double maxW)
    {
        var lines   = new List<string>();
        var words   = text.Split(' ');
        var current = new System.Text.StringBuilder();

        foreach (var word in words)
        {
            var candidate = current.Length > 0 ? current + " " + word : word;
            if (gfx.MeasureString(candidate, font).Width > maxW && current.Length > 0)
            {
                lines.Add(current.ToString());
                current.Clear();
                current.Append(word);
            }
            else
            {
                if (current.Length > 0) current.Append(' ');
                current.Append(word);
            }
        }
        if (current.Length > 0) lines.Add(current.ToString());
        return lines;
    }

    // ------------------------------------------------------------------
    // Font / colour helpers
    // ------------------------------------------------------------------

    private static XFont HeadingFont(int level, bool italic, bool underline)
    {
        double size = level switch
        {
            1 => 22,
            2 => 18,
            3 => 14,
            4 => 13,
            5 => 12,
            _ => 11,
        };
        var style = level <= 3 ? XFontStyle.Bold : XFontStyle.Regular;
        if (italic) style |= XFontStyle.Italic;
        return new XFont("Arial", size, style);
    }

    private static XFont BodyFont(bool bold, bool italic)
    {
        var style = FontStyle(bold, italic);
        return new XFont("Times New Roman", 12, style);
    }

    private static XFontStyle FontStyle(bool bold, bool italic) =>
        (bold, italic) switch
        {
            (true,  true)  => XFontStyle.BoldItalic,
            (true,  false) => XFontStyle.Bold,
            (false, true)  => XFontStyle.Italic,
            _              => XFontStyle.Regular,
        };

    private static XStringAlignment ParseAlignment(string align) => align switch
    {
        "center"  => XStringAlignment.Center,
        "right"   => XStringAlignment.Far,
        "justify" => XStringAlignment.Near, // no full-justify in XGraphics
        _         => XStringAlignment.Near,
    };

    private static XColor ParseHexColour(string hex)
    {
        try
        {
            int r = Convert.ToInt32(hex[1..3], 16);
            int g = Convert.ToInt32(hex[3..5], 16);
            int b = Convert.ToInt32(hex[5..7], 16);
            return XColor.FromArgb(r, g, b);
        }
        catch { return XColors.Black; }
    }

    // ------------------------------------------------------------------
    // Helper records
    // ------------------------------------------------------------------

    private class RenderContext
    {
        public Document Doc { get; }
        public RenderContext(Document doc) => Doc = doc;
    }

    private class PageState
    {
        public double Left      { get; }
        public double Width     { get; }
        public double PageH     { get; }
        public double MarginTop { get; }
        public double MarginBot { get; }
        public XGraphics Gfx   { get; }
        public PdfDocument Pdf  { get; }
        public double Y         { get; set; }

        public PageState(double left, double top, double marginBot,
            double width, double pageH, XGraphics gfx, PdfDocument pdf)
        {
            Left      = left;
            Y         = top;
            MarginTop = top;
            MarginBot = marginBot;
            Width     = width;
            PageH     = pageH;
            Gfx       = gfx;
            Pdf       = pdf;
        }
    }
}
