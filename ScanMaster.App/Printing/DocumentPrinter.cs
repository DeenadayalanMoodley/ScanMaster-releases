// Converts a ScanMaster Document into a WPF FlowDocument and prints it.
// Uses WPF's built-in XpsDocumentWriter / PrintDialog pipeline.
// The FlowDocument → IDocumentPaginatorSource path gives full fidelity:
// headings render with their WPF styles, tables, inline formatting, etc.

using System;
using System.Collections.Generic;
using System.IO;
using System.Printing;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Documents;
using System.Windows.Markup;
using System.Windows.Media;
using System.Windows.Xps.Packaging;
using ScanMaster.Core.Dom;
using DomBlock = ScanMaster.Core.Dom.Block;
using DomRun   = ScanMaster.Core.Dom.Run;

namespace ScanMaster.App.Printing;

public static class DocumentPrinter
{
    // -----------------------------------------------------------------
    // Public entry points
    // -----------------------------------------------------------------

    /// <summary>Show the system Print dialog and print the document.</summary>
    public static void Print(Document doc, string title, ResourceDictionary? styles = null)
    {
        var fd  = BuildFlowDocument(doc, styles);
        var dlg = new System.Windows.Controls.PrintDialog
        {
            // Make the system Print dialog show all standard controls
            // (page range, copies, collate, current selection). Without
            // these the dialog renders a stripped-down view that omits
            // most options — the "doesn't show all the controls every
            // time" report.
            UserPageRangeEnabled = true,
            SelectedPagesEnabled = false,   // FlowDocument printing has no "current page" notion
            CurrentPageEnabled   = false,
            MinPage              = 1,
            MaxPage              = (uint)Math.Max(1, doc.Pages.Count),
            PageRangeSelection   = System.Windows.Controls.PageRangeSelection.AllPages,
        };
        if (dlg.ShowDialog() != true) return;

        // Honour the document's PageLayout: paper size, orientation, and
        // margins. Twips → 96 dpi: 1 twip = 1/15 px (1/1440 in × 96 px/in).
        var layout = doc.PageLayout;
        double w = layout.Width  / 15.0;
        double h = layout.Height / 15.0;
        if (layout.Landscape) (w, h) = (h, w);
        fd.PageWidth  = w;
        fd.PageHeight = h;
        fd.PagePadding = new Thickness(
            layout.MarginLeft   / 15.0,
            layout.MarginTop    / 15.0,
            layout.MarginRight  / 15.0,
            layout.MarginBottom / 15.0);
        fd.ColumnWidth = double.PositiveInfinity;

        var paginator = ((IDocumentPaginatorSource)fd).DocumentPaginator;
        dlg.PrintDocument(paginator, title);
    }

    /// <summary>Returns a FlowDocument suitable for Print Preview.</summary>
    public static FlowDocument BuildFlowDocument(Document doc, ResourceDictionary? styles = null)
    {
        var fd = new FlowDocument
        {
            FontFamily  = new FontFamily("Times New Roman"),
            FontSize    = 12,
            PagePadding = new Thickness(72),    // 1 inch margins (96 dpi)
            ColumnWidth = double.PositiveInfinity,
        };

        bool firstPage = true;
        foreach (var page in doc.Pages)
        {
            if (!firstPage)
            {
                // Page break paragraph
                var pb = new Paragraph();
                pb.BreakPageBefore = true;
                fd.Blocks.Add(pb);
            }
            firstPage = false;

            foreach (var block in page.Blocks)
                AddBlock(fd.Blocks, block, styles);
        }

        return fd;
    }

    // -----------------------------------------------------------------
    // Block → WPF FlowDocument
    // -----------------------------------------------------------------

    private static void AddBlock(BlockCollection target, DomBlock b,
        ResourceDictionary? styles)
    {
        switch (b.BlockKind)
        {
            case BlockType.Heading:
            case BlockType.Paragraph:
            case BlockType.Quote:
            case BlockType.Code:
                target.Add(BuildParagraph(b, styles));
                break;

            case BlockType.List:
                target.Add(BuildList(b, styles));
                break;

            case BlockType.Table when b.TableRows is not null:
                target.Add(BuildTable(b, styles));
                break;

            case BlockType.Break:
                var brk = new Paragraph();
                brk.BreakPageBefore = true;
                target.Add(brk);
                break;
        }
    }

    private static Paragraph BuildParagraph(DomBlock b, ResourceDictionary? styles)
    {
        var para = new Paragraph();

        // Apply named style
        var styleName = b.BlockKind == BlockType.Heading ? $"Heading {b.Level}" : b.Style;
        if (styles?.Contains(styleName) == true && styles[styleName] is System.Windows.Style s)
            para.Style = s;

        para.TextAlignment = b.Alignment switch
        {
            "center"  => TextAlignment.Center,
            "right"   => TextAlignment.Right,
            "justify" => TextAlignment.Justify,
            _         => TextAlignment.Left,
        };

        if (b.IndentLeft  > 0) para.Margin = new Thickness(b.IndentLeft / 15.0, 0, 0, 0);
        if (b.SpaceBefore > 0) para.Margin = new Thickness(para.Margin.Left, b.SpaceBefore / 15.0, para.Margin.Right, para.Margin.Bottom);
        if (b.SpaceAfter  > 0) para.Margin = new Thickness(para.Margin.Left, para.Margin.Top, para.Margin.Right, b.SpaceAfter / 15.0);

        foreach (var run in b.Runs)
            para.Inlines.Add(BuildRun(run));

        return para;
    }

    private static System.Windows.Documents.Run BuildRun(DomRun r)
    {
        var wr = new System.Windows.Documents.Run(r.Text);
        if (r.Bold)        wr.FontWeight = FontWeights.Bold;
        if (r.Italic)      wr.FontStyle  = FontStyles.Italic;
        if (r.Superscript) wr.BaselineAlignment = BaselineAlignment.Superscript;
        if (r.Subscript)   wr.BaselineAlignment = BaselineAlignment.Subscript;

        var dec = new TextDecorationCollection();
        if (r.Underline)     dec.Add(TextDecorations.Underline[0]);
        if (r.Strikethrough) dec.Add(TextDecorations.Strikethrough[0]);
        if (dec.Count > 0)   wr.TextDecorations = dec;

        if (r.FontFace is not null) wr.FontFamily = new FontFamily(r.FontFace);
        if (r.FontSize is not null) wr.FontSize   = r.FontSize.Value / 2.0;
        if (r.Colour is not null)
        {
            try { wr.Foreground = new SolidColorBrush((Color)ColorConverter.ConvertFromString(r.Colour)); }
            catch { }
        }
        return wr;
    }

    private static List BuildList(DomBlock b, ResourceDictionary? styles)
    {
        var list = new List
        {
            MarkerStyle = b.IsOrdered ? TextMarkerStyle.Decimal : TextMarkerStyle.Disc,
        };
        var para = BuildParagraph(b, styles);
        list.ListItems.Add(new ListItem(para));
        return list;
    }

    private static Table BuildTable(DomBlock b, ResourceDictionary? styles)
    {
        var table = new Table();
        int cols  = b.TableRows!.Count > 0 ? b.TableRows[0].Count : 0;
        for (int c = 0; c < cols; c++)
            table.Columns.Add(new TableColumn());

        var rg = new TableRowGroup();
        table.RowGroups.Add(rg);

        foreach (var rowData in b.TableRows!)
        {
            var row = new TableRow();
            rg.Rows.Add(row);
            foreach (var cellBlocks in rowData)
            {
                var cell = new TableCell
                {
                    BorderBrush     = Brushes.Gray,
                    BorderThickness = new Thickness(0.5),
                    Padding         = new Thickness(4),
                };
                foreach (var cb in cellBlocks)
                    AddBlock(cell.Blocks, cb, styles);
                if (cell.Blocks.Count == 0)
                    cell.Blocks.Add(new Paragraph());
                row.Cells.Add(cell);
            }
        }
        return table;
    }
}
