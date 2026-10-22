// DOCX importer using DocumentFormat.OpenXml.
// Mirrors _import_docx() in scan_master/importer.py.
// Converts OOXML paragraphs/runs/headings/tables/images → ScanMaster DOM.

using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using DocumentFormat.OpenXml;
using DocumentFormat.OpenXml.Packaging;
using DocumentFormat.OpenXml.Wordprocessing;
using ScanMaster.Core.Dom;
using DomBlock  = ScanMaster.Core.Dom.Block;
using DomRun    = ScanMaster.Core.Dom.Run;
using DomDoc    = ScanMaster.Core.Dom.Document;
using DomStyle  = ScanMaster.Core.Dom.Style;
using DomPage   = ScanMaster.Core.Dom.Page;

namespace ScanMaster.Core.Import;

public class DocxImporter : IImporter
{
    public DomDoc Import(string path, ImportOptions? options = null, Action<int, int>? progress = null)
    {
        using var pkg = WordprocessingDocument.Open(path, isEditable: false);
        var body = pkg.MainDocumentPart?.Document?.Body
            ?? throw new InvalidDataException("DOCX has no body");

        var styles  = BuildStyleMap(pkg.MainDocumentPart?.StyleDefinitionsPart?.Styles);
        var blocks  = new List<DomBlock>();
        var images  = new Dictionary<string, byte[]>(StringComparer.Ordinal);
        int imgIdx  = 0;

        foreach (var child in body.ChildElements)
        {
            switch (child)
            {
                case DocumentFormat.OpenXml.Wordprocessing.Paragraph p:
                    var block = ConvertParagraph(p, pkg.MainDocumentPart!, images, ref imgIdx);
                    if (block is not null) blocks.Add(block);
                    break;

                case DocumentFormat.OpenXml.Wordprocessing.Table t:
                    blocks.Add(ConvertTable(t, pkg.MainDocumentPart!, images, ref imgIdx));
                    break;
            }
        }

        // Merge built-in styles with DOCX heading styles
        var mergedStyles = BuiltinStyles.CreateDefault();
        foreach (var (k, v) in styles) mergedStyles[k] = v;

        var title = pkg.PackageProperties.Title ?? Path.GetFileNameWithoutExtension(path);

        return new DomDoc
        {
            Metadata = new DocumentMetadata
            {
                Title    = title ?? string.Empty,
                Author   = pkg.PackageProperties.Creator ?? string.Empty,
                Subject  = pkg.PackageProperties.Subject ?? string.Empty,
                Keywords = pkg.PackageProperties.Keywords ?? string.Empty,
            },
            Styles    = mergedStyles,
            Pages     = new() { new DomPage { Number = 1, Blocks = blocks } },
            ImageData = images,
        };
    }

    // -----------------------------------------------------------------
    // Paragraph
    // -----------------------------------------------------------------

    private static DomBlock? ConvertParagraph(
        DocumentFormat.OpenXml.Wordprocessing.Paragraph p,
        MainDocumentPart mainPart,
        Dictionary<string, byte[]> images,
        ref int imgIdx)
    {
        var pPr     = p.ParagraphProperties;
        var styleId = pPr?.ParagraphStyleId?.Val?.Value ?? "Normal";
        var kind    = BlockType.Paragraph;
        var level   = 0;

        // Detect heading style
        if (styleId.StartsWith("Heading", StringComparison.OrdinalIgnoreCase))
        {
            var n = styleId.Replace("Heading", "").Replace(" ", "").Trim();
            if (int.TryParse(n, out var h) && h is >= 1 and <= 6)
            {
                kind  = BlockType.Heading;
                level = h;
                styleId = $"Heading {h}";
            }
        }
        else if (styleId == "Quote" || styleId == "BlockText")
        {
            kind    = BlockType.Quote;
            styleId = "Quote";
        }

        // Runs
        var runs = new List<DomRun>();
        foreach (var runEl in p.Elements<DocumentFormat.OpenXml.Wordprocessing.Run>())
        {
            var run = ConvertRun(runEl, mainPart, images, ref imgIdx);
            if (run is not null) runs.Add(run);
        }

        if (runs.Count == 0 && kind == BlockType.Paragraph)
            return null; // skip empty normal paragraphs

        // Alignment
        var alignVal = pPr?.Justification?.Val?.Value;
        var align = alignVal == JustificationValues.Center ? "center"
                  : alignVal == JustificationValues.Right  ? "right"
                  : alignVal == JustificationValues.Both   ? "justify"
                  : "left";

        // Indentation (twips)
        var ind = pPr?.Indentation;

        return new DomBlock
        {
            BlockKind   = kind,
            Style       = styleId,
            Level       = level,
            Alignment   = align,
            IndentLeft  = ParseTwips(ind?.Left?.Value),
            IndentRight = ParseTwips(ind?.Right?.Value),
            IndentFirst = ParseTwips(ind?.FirstLine?.Value),
            SpaceBefore = ParseTwips(pPr?.SpacingBetweenLines?.Before?.Value),
            SpaceAfter  = ParseTwips(pPr?.SpacingBetweenLines?.After?.Value),
            Runs        = runs,
        };
    }

    private static DomRun? ConvertRun(
        DocumentFormat.OpenXml.Wordprocessing.Run runEl,
        MainDocumentPart mainPart,
        Dictionary<string, byte[]> images,
        ref int imgIdx)
    {
        var text = string.Concat(runEl.Elements<Text>().Select(t => t.Text));
        if (string.IsNullOrEmpty(text)) return null;

        var rPr = runEl.RunProperties;
        var bold      = rPr?.Bold          is not null;
        var italic    = rPr?.Italic        is not null;
        var underline = rPr?.Underline     is not null;
        var strike    = rPr?.Strike        is not null;
        var sup       = rPr?.VerticalTextAlignment?.Val?.Value == VerticalPositionValues.Superscript;
        var sub       = rPr?.VerticalTextAlignment?.Val?.Value == VerticalPositionValues.Subscript;

        string? face  = rPr?.RunFonts?.Ascii?.Value;
        int?    size  = rPr?.FontSize?.Val is { } fs && int.TryParse(fs.Value, out var s) ? s : null;
        string? color = rPr?.Color?.Val?.Value is { } c && c != "auto" ? "#" + c : null;

        return new DomRun
        {
            Text          = text,
            CharStyle     = rPr?.RunStyle?.Val?.Value,
            Bold          = bold,
            Italic        = italic,
            Underline     = underline,
            Strikethrough = strike,
            Superscript   = sup,
            Subscript     = sub,
            FontFace      = face,
            FontSize      = size,
            Colour        = color,
        };
    }

    // -----------------------------------------------------------------
    // Table
    // -----------------------------------------------------------------

    private static DomBlock ConvertTable(
        DocumentFormat.OpenXml.Wordprocessing.Table table,
        MainDocumentPart mainPart,
        Dictionary<string, byte[]> images,
        ref int imgIdx)
    {
        var rows = new List<List<List<DomBlock>>>();
        foreach (var rowEl in table.Elements<TableRow>())
        {
            var row = new List<List<DomBlock>>();
            foreach (var cellEl in rowEl.Elements<TableCell>())
            {
                var cellBlocks = new List<DomBlock>();
                foreach (var p in cellEl.Elements<DocumentFormat.OpenXml.Wordprocessing.Paragraph>())
                {
                    var b = ConvertParagraph(p, mainPart, images, ref imgIdx);
                    if (b is not null) cellBlocks.Add(b);
                }
                if (cellBlocks.Count == 0)
                    cellBlocks.Add(new DomBlock { BlockKind = BlockType.Paragraph, Style = "Normal" });
                row.Add(cellBlocks);
            }
            if (row.Count > 0) rows.Add(row);
        }
        return new DomBlock { BlockKind = BlockType.Table, TableRows = rows };
    }

    // -----------------------------------------------------------------
    // Style map
    // -----------------------------------------------------------------

    private static Dictionary<string, DomStyle> BuildStyleMap(Styles? stylesEl)
    {
        var map = new Dictionary<string, DomStyle>(StringComparer.OrdinalIgnoreCase);
        if (stylesEl is null) return map;

        // First pass: map style id → friendly name so w:link references resolve.
        var idToName = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase);
        foreach (var style in stylesEl.Elements<DocumentFormat.OpenXml.Wordprocessing.Style>())
        {
            var sid  = style.StyleId?.Value;
            var snm  = style.StyleName?.Val?.Value;
            if (sid is not null && snm is not null) idToName[sid] = snm;
        }

        foreach (var style in stylesEl.Elements<DocumentFormat.OpenXml.Wordprocessing.Style>())
        {
            var id   = style.StyleId?.Value;
            var name = style.StyleName?.Val?.Value;
            if (id is null || name is null) continue;

            var rPr  = style.StyleRunProperties;
            var pPr  = style.StyleParagraphProperties;

            var styleType = style.Type?.Value is { } tv && tv == StyleValues.Character
                ? "character" : "paragraph";
            var linkVal = style.LinkedStyle?.Val?.Value;
            string? linkedName = linkVal is not null && idToName.TryGetValue(linkVal, out var ln) ? ln : null;
            // A paragraph style with a w:link is a linked style in Word's UI.
            if (linkedName is not null && styleType == "paragraph") styleType = "linked";

            map[name] = new DomStyle
            {
                Name        = name,
                StyleType   = styleType,
                LinkedStyle = linkedName,
                Bold      = rPr?.Bold     is not null ? true : null,
                Italic    = rPr?.Italic   is not null ? true : null,
                FontFace  = rPr?.RunFonts?.Ascii?.Value,
                FontSize  = rPr?.FontSize?.Val is { } fs && int.TryParse(fs.Value, out var s) ? s : null,
                Alignment = pPr?.Justification?.Val?.Value is { } av
                    ? (av == JustificationValues.Center ? "center"
                       : av == JustificationValues.Right  ? "right"
                       : av == JustificationValues.Both   ? "justify"
                       : null)
                    : null,
                SpaceBefore = ParseTwips(pPr?.SpacingBetweenLines?.Before?.Value),
                SpaceAfter  = ParseTwips(pPr?.SpacingBetweenLines?.After?.Value),
            };
        }
        return map;
    }

    // -----------------------------------------------------------------
    // Helpers
    // -----------------------------------------------------------------

    private static int ParseTwips(string? v)
        => int.TryParse(v, out var n) ? n : 0;
}
