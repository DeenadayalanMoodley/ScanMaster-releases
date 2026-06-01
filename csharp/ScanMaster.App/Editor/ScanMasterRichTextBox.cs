// WPF RichTextBox subclass that renders a ScanMaster Page DOM as a FlowDocument.
//
// Accessibility rationale
// -----------------------
// WPF RichTextBox implements ITextProvider (UIA Text Pattern 2.0), so NVDA and JAWS
// can navigate character-by-character, read selections, and track the caret.
// Heading levels are exposed via a custom AutomationPeer in ScanMaster.Accessibility.
//
// WYSIWYG
// -------
// Named styles (Heading 1, Quote, Code, etc.) are applied as Paragraph.Style from
// DocumentStyles.xaml ResourceDictionary.  WPF renders the styles visually, so
// what the user sees matches the document structure — no RTF bridge required.

using System;
using System.Collections.Generic;
using System.Linq;
using System.Windows;
using System.Windows.Automation;
using System.Windows.Automation.Peers;
using System.Windows.Controls;
using System.Windows.Documents;
using System.Windows.Media;
using ScanMaster.Accessibility;
using ScanMaster.Core.Dom;
using Dom = ScanMaster.Core.Dom;

namespace ScanMaster.App.Editor;

public class ScanMasterRichTextBox : RichTextBox, IHeadingLevelHost
{
    // Tag attached to Paragraph so AutomationPeer can read heading level
    internal static readonly DependencyProperty HeadingLevelProperty =
        DependencyProperty.RegisterAttached(
            "HeadingLevel",
            typeof(int),
            typeof(ScanMasterRichTextBox),
            new PropertyMetadata(0));

    // Tag for style name (for round-trip extraction)
    internal static readonly DependencyProperty StyleNameProperty =
        DependencyProperty.RegisterAttached(
            "StyleName",
            typeof(string),
            typeof(ScanMasterRichTextBox),
            new PropertyMetadata(string.Empty));

    private ResourceDictionary? _docStyles;

    // IHeadingLevelHost — called by ScanMasterRichTextBoxAutomationPeer
    public int GetParagraphHeadingLevel()
        => CaretPosition?.Paragraph is { } p
            ? (int)p.GetValue(HeadingLevelProperty)
            : 0;

    // Supply our custom peer to WPF's automation infrastructure
    protected override AutomationPeer OnCreateAutomationPeer()
        => new ScanMasterRichTextBoxAutomationPeer(this);

    public ScanMasterRichTextBox()
    {
        AutomationProperties.SetName(this, "Document Editor");
        IsUndoEnabled = true;
        UndoLimit     = -1;
        AcceptsReturn = true;
        VerticalScrollBarVisibility = ScrollBarVisibility.Auto;
    }

    // PreviewKeyDown tunnels from Window → this control, so it fires before
    // any parent's (TabControl, Window) key handling.
    protected override void OnPreviewKeyDown(System.Windows.Input.KeyEventArgs e)
    {
        if (e.Key == System.Windows.Input.Key.Tab && !IsReadOnly)
        {
            // Insert a tab character at the caret position.
            CaretPosition.InsertTextInRun("\t");
            e.Handled = true; // prevent focus-navigation
            return;
        }
        base.OnPreviewKeyDown(e);
    }

    // -----------------------------------------------------------------
    // Style resources
    // -----------------------------------------------------------------

    public void SetDocumentStyles(ResourceDictionary styles) => _docStyles = styles;

    private System.Windows.Style? GetParagraphStyle(string name)
        => _docStyles?.Contains(name) == true
            ? _docStyles[name] as System.Windows.Style
            : null;

    // -----------------------------------------------------------------
    // Load a Page DOM into the editor
    // -----------------------------------------------------------------

    public void LoadPage(Dom.Page page, Dictionary<string, Dom.Style> styles)
    {
        var fd = new FlowDocument();
        fd.FontFamily  = new FontFamily("Times New Roman");
        fd.FontSize    = 12;

        foreach (var block in page.Blocks)
            AddBlock(fd.Blocks, block);

        Document = fd;
        // Move caret to the first actual text position, not the structural
        // ContentStart which sits before the first <Paragraph> tag.
        // Without this, arrow-key navigation lands on structural symbols and
        // NVDA reads silence even though the document has content.
        var firstTextPos = Document.ContentStart
            .GetInsertionPosition(LogicalDirection.Forward);
        if (firstTextPos is not null)
            CaretPosition = firstTextPos;
    }

    // -----------------------------------------------------------------
    // Extract the current FlowDocument back into a Page DOM
    // -----------------------------------------------------------------

    public Dom.Page ExtractPage(int pageNumber = 1)
    {
        var blocks = new List<Dom.Block>();
        foreach (var fb in Document.Blocks)
            ExtractBlock(fb, blocks);
        return new Dom.Page { Number = pageNumber, Blocks = blocks };
    }

    // =================================================================
    // FlowDocument construction helpers
    // =================================================================

    private void AddBlock(BlockCollection target, Dom.Block b)
    {
        switch (b.BlockKind)
        {
            case Dom.BlockType.Paragraph:
            case Dom.BlockType.Heading:
            case Dom.BlockType.Quote:
            case Dom.BlockType.Code:
                target.Add(BuildParagraph(b));
                break;

            case Dom.BlockType.List:
                target.Add(BuildList(b));
                break;

            case Dom.BlockType.Table:
                target.Add(BuildTable(b));
                break;

            case Dom.BlockType.Image:
                target.Add(BuildImageBlock(b));
                break;

            case Dom.BlockType.Break:
                target.Add(BuildPageBreak());
                break;
        }
    }

    private Paragraph BuildParagraph(Dom.Block b)
    {
        var para = new Paragraph();

        // Apply named WPF style for WYSIWYG rendering
        var styleName = b.BlockKind == Dom.BlockType.Heading
            ? $"Heading {b.Level}"
            : b.Style;

        var wpfStyle = GetParagraphStyle(styleName) ?? GetParagraphStyle("Normal");
        if (wpfStyle is not null) para.Style = wpfStyle;

        // Store metadata for AutomationPeer and round-trip
        para.SetValue(StyleNameProperty, b.Style);
        if (b.BlockKind == Dom.BlockType.Heading)
            para.SetValue(HeadingLevelProperty, b.Level);

        // Apply explicit paragraph formatting (overrides style defaults)
        para.TextAlignment = b.Alignment switch
        {
            "right"   => TextAlignment.Right,
            "center"  => TextAlignment.Center,
            "justify" => TextAlignment.Justify,
            _         => TextAlignment.Left,
        };

        if (b.IndentLeft  > 0) para.Margin = new Thickness(TwipsToWpf(b.IndentLeft), para.Margin.Top, TwipsToWpf(b.IndentRight), para.Margin.Bottom);
        if (b.SpaceBefore > 0) para.Margin = new Thickness(para.Margin.Left, TwipsToWpf(b.SpaceBefore), para.Margin.Right, para.Margin.Bottom);
        if (b.SpaceAfter  > 0) para.Margin = new Thickness(para.Margin.Left, para.Margin.Top, para.Margin.Right, TwipsToWpf(b.SpaceAfter));

        // Add inline runs
        foreach (var run in b.Runs)
            para.Inlines.Add(BuildRun(run));

        return para;
    }

    private static System.Windows.Documents.Run BuildRun(Dom.Run r)
    {
        var wpfRun = new System.Windows.Documents.Run(r.Text);

        if (r.Bold)        wpfRun.FontWeight   = FontWeights.Bold;
        if (r.Italic)      wpfRun.FontStyle     = FontStyles.Italic;
        if (r.Superscript) wpfRun.BaselineAlignment = BaselineAlignment.Superscript;
        if (r.Subscript)   wpfRun.BaselineAlignment = BaselineAlignment.Subscript;

        var decorations = new TextDecorationCollection();
        if (r.Underline)     decorations.Add(TextDecorations.Underline[0]);
        if (r.Strikethrough) decorations.Add(TextDecorations.Strikethrough[0]);
        if (decorations.Count > 0) wpfRun.TextDecorations = decorations;

        if (r.FontFace is not null) wpfRun.FontFamily = new FontFamily(r.FontFace);
        if (r.FontSize is not null) wpfRun.FontSize   = r.FontSize.Value / 2.0; // half-points → WPF points

        if (r.Colour    is not null) wpfRun.Foreground = ParseBrush(r.Colour);
        if (r.Highlight is not null) wpfRun.Background = ParseBrush(r.Highlight);

        return wpfRun;
    }

    private List BuildList(Dom.Block b)
    {
        var list = new List
        {
            MarkerStyle = b.IsOrdered
                ? TextMarkerStyle.Decimal
                : TextMarkerStyle.Disc,
        };

        var para = BuildParagraph(b);
        var item = new ListItem(para);
        list.ListItems.Add(item);
        return list;
    }

    private Table BuildTable(Dom.Block b)
    {
        var table = new Table();
        if (b.TableRows is null) return table;

        int cols = b.TableRows.Count > 0 ? b.TableRows[0].Count : 0;
        for (int c = 0; c < cols; c++)
            table.Columns.Add(new TableColumn());

        var rowGroup = new TableRowGroup();
        table.RowGroups.Add(rowGroup);

        foreach (var rowData in b.TableRows)
        {
            var tableRow = new TableRow();
            rowGroup.Rows.Add(tableRow);
            foreach (var cellBlocks in rowData)
            {
                var cell = new TableCell();
                tableRow.Cells.Add(cell);
                foreach (var cb in cellBlocks)
                    AddBlock(cell.Blocks, cb);
            }
        }
        return table;
    }

    private BlockUIContainer BuildImageBlock(Dom.Block b)
    {
        var img = new System.Windows.Controls.Image
        {
            Stretch = Stretch.Uniform,
            MaxWidth  = b.ImageWidth  ?? 400,
            MaxHeight = b.ImageHeight ?? 300,
        };
        AutomationProperties.SetName(img, b.ImageAlt ?? string.Empty);
        return new BlockUIContainer(img);
    }

    private static Paragraph BuildPageBreak()
    {
        var para = new Paragraph();
        para.BreakPageBefore = true;
        return para;
    }

    // =================================================================
    // FlowDocument → DOM extraction
    // =================================================================

    private static void ExtractBlock(System.Windows.Documents.Block fb, List<Dom.Block> target)
    {
        switch (fb)
        {
            case Paragraph p:
                target.Add(ExtractParagraph(p));
                break;
            case List l:
                foreach (var item in l.ListItems)
                    foreach (var lb in item.Blocks)
                        if (lb is Paragraph lp) target.Add(ExtractParagraph(lp));
                break;
            case Table t:
                target.Add(ExtractTable(t));
                break;
        }
    }

    private static Dom.Block ExtractParagraph(Paragraph p)
    {
        var styleName   = p.GetValue(StyleNameProperty) as string ?? "Normal";
        var headingLevel = (int)p.GetValue(HeadingLevelProperty);

        var runs = new List<Dom.Run>();
        foreach (var inline in p.Inlines)
        {
            if (inline is System.Windows.Documents.Run r) runs.Add(ExtractRun(r));
        }

        return new Dom.Block
        {
            BlockKind = headingLevel > 0 ? Dom.BlockType.Heading : Dom.BlockType.Paragraph,
            Style     = styleName,
            Level     = headingLevel > 0 ? headingLevel : 1,
            Alignment = p.TextAlignment switch
            {
                TextAlignment.Right   => "right",
                TextAlignment.Center  => "center",
                TextAlignment.Justify => "justify",
                _                     => "left",
            },
            Runs = runs,
        };
    }

    private static Dom.Run ExtractRun(System.Windows.Documents.Run r)
    {
        return new Dom.Run
        {
            Text          = r.Text,
            Bold          = r.FontWeight == FontWeights.Bold,
            Italic        = r.FontStyle  == FontStyles.Italic,
            Underline     = r.TextDecorations?.Contains(TextDecorations.Underline[0]) ?? false,
            Strikethrough = r.TextDecorations?.Contains(TextDecorations.Strikethrough[0]) ?? false,
            Superscript   = r.BaselineAlignment == BaselineAlignment.Superscript,
            Subscript     = r.BaselineAlignment == BaselineAlignment.Subscript,
            FontFace      = r.FontFamily?.ToString(),
            FontSize      = r.FontSize > 0 ? (int)(r.FontSize * 2) : null,
            Colour        = BrushToHex(r.Foreground),
            Highlight     = BrushToHex(r.Background),
        };
    }

    private static Dom.Block ExtractTable(Table t)
    {
        var rows = new List<List<List<Dom.Block>>>();
        foreach (var rg in t.RowGroups)
        {
            foreach (var row in rg.Rows)
            {
                var rowData = new List<List<Dom.Block>>();
                foreach (var cell in row.Cells)
                {
                    var cellBlocks = new List<Dom.Block>();
                    foreach (var fb in cell.Blocks)
                        ExtractBlock(fb, cellBlocks);
                    rowData.Add(cellBlocks);
                }
                rows.Add(rowData);
            }
        }
        return new Dom.Block { BlockKind = Dom.BlockType.Table, TableRows = rows };
    }

    // =================================================================
    // Utility
    // =================================================================

    private static double TwipsToWpf(int twips) => twips / 15.0; // 1440 twips/inch; WPF DIP ≈ 96/inch → 1440/96=15

    private static SolidColorBrush ParseBrush(string hex)
    {
        try { return new SolidColorBrush((Color)ColorConverter.ConvertFromString(hex)); }
        catch { return Brushes.Black; }
    }

    private static string? BrushToHex(Brush? brush)
    {
        if (brush is SolidColorBrush scb)
        {
            var c = scb.Color;
            return $"#{c.R:X2}{c.G:X2}{c.B:X2}";
        }
        return null;
    }
}
