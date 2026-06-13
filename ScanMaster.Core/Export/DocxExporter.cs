// DOCX exporter using DocumentFormat.OpenXml.
// Mirrors _export_docx() in scan_master/exporter.py.
// Converts ScanMaster DOM → OOXML WordprocessingDocument.

using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using DocumentFormat.OpenXml;
using DocumentFormat.OpenXml.Packaging;
using DocumentFormat.OpenXml.Wordprocessing;
using ScanMaster.Core.Dom;
using DomDocument = ScanMaster.Core.Dom.Document;
using DomBlock    = ScanMaster.Core.Dom.Block;
using DomRun      = ScanMaster.Core.Dom.Run;
using DomNote     = ScanMaster.Core.Dom.Note;
using DomStyle    = ScanMaster.Core.Dom.Style;
using OxPara   = DocumentFormat.OpenXml.Wordprocessing.Paragraph;
using OxRun    = DocumentFormat.OpenXml.Wordprocessing.Run;
using OxTable  = DocumentFormat.OpenXml.Wordprocessing.Table;
using OxStyle  = DocumentFormat.OpenXml.Wordprocessing.Style;

namespace ScanMaster.Core.Export;

public class DocxExporter : IExporter
{
    // note id → 1-based OOXML id, populated per export. Footnotes and endnotes
    // live in separate parts, so each has its own id space.
    private readonly Dictionary<string, int> _footnoteIds = new();
    private readonly Dictionary<string, int> _endnoteIds  = new();
    private Dictionary<string, DomNote> _notesById = new();

    public void Export(DomDocument doc, string path, ExportOptions? options = null)
    {
        using var pkg = WordprocessingDocument.Create(path, WordprocessingDocumentType.Document);

        // MainDocumentPart
        var mainPart = pkg.AddMainDocumentPart();
        mainPart.Document = new DocumentFormat.OpenXml.Wordprocessing.Document();
        var body = mainPart.Document.AppendChild(new Body());

        // Assign OOXML ids to footnotes/endnotes before emitting the body so
        // in-text reference runs can resolve them.
        AssignNoteIds(doc.Notes);

        // Styles
        AddStyles(pkg, doc.Styles);

        // Document metadata
        pkg.PackageProperties.Title   = doc.Metadata.Title;
        pkg.PackageProperties.Creator = doc.Metadata.Author;

        // Body content — all pages concatenated (DOCX has no page concept beyond page breaks)
        bool firstPage = true;
        foreach (var page in doc.Pages)
        {
            if (!firstPage)
                AppendPageBreak(body);
            firstPage = false;

            foreach (var block in page.Blocks)
                AppendBlock(body, block, pkg, doc.ImageData);
        }

        // Ensure body ends with a paragraph (OOXML requirement)
        if (!(body.LastChild is OxPara))
            body.AppendChild(new OxPara());

        // Footnote / endnote parts (only if any are referenced).
        AddNotesParts(pkg);

        mainPart.Document.Save();
    }

    // -----------------------------------------------------------------
    // Footnotes / endnotes
    // -----------------------------------------------------------------

    private void AssignNoteIds(List<DomNote> notes)
    {
        _notesById = notes.ToDictionary(n => n.Id, n => n);
        int fn = 1, en = 1;
        foreach (var n in notes)
        {
            if (n.Kind == "endnote") _endnoteIds[n.Id]  = en++;
            else                     _footnoteIds[n.Id] = fn++;
        }
    }

    private void AddNotesParts(WordprocessingDocument pkg)
    {
        var mainPart = pkg.MainDocumentPart!;

        if (_footnoteIds.Count > 0)
        {
            var part = mainPart.AddNewPart<FootnotesPart>();
            var footnotes = new Footnotes();
            // OOXML requires the separator/continuation-separator special notes.
            footnotes.Append(new Footnote(
                new OxPara(new OxRun(new SeparatorMark())))
                { Type = FootnoteEndnoteValues.Separator, Id = -1 });
            footnotes.Append(new Footnote(
                new OxPara(new OxRun(new ContinuationSeparatorMark())))
                { Type = FootnoteEndnoteValues.ContinuationSeparator, Id = 0 });

            foreach (var (noteId, oxId) in _footnoteIds.OrderBy(kv => kv.Value))
                footnotes.Append(new Footnote(BuildNoteParagraph(_notesById[noteId], isFootnote: true)) { Id = oxId });

            part.Footnotes = footnotes;
            part.Footnotes.Save();
        }

        if (_endnoteIds.Count > 0)
        {
            var part = mainPart.AddNewPart<EndnotesPart>();
            var endnotes = new Endnotes();
            endnotes.Append(new Endnote(
                new OxPara(new OxRun(new SeparatorMark())))
                { Type = FootnoteEndnoteValues.Separator, Id = -1 });
            endnotes.Append(new Endnote(
                new OxPara(new OxRun(new ContinuationSeparatorMark())))
                { Type = FootnoteEndnoteValues.ContinuationSeparator, Id = 0 });

            foreach (var (noteId, oxId) in _endnoteIds.OrderBy(kv => kv.Value))
                endnotes.Append(new Endnote(BuildNoteParagraph(_notesById[noteId], isFootnote: false)) { Id = oxId });

            part.Endnotes = endnotes;
            part.Endnotes.Save();
        }
    }

    // The note body paragraph: opens with the auto-numbered reference mark,
    // then the note text runs.
    private OxPara BuildNoteParagraph(DomNote note, bool isFootnote)
    {
        var para   = new OxPara();
        var markRun = new OxRun(
            new RunProperties(new RunStyle { Val = isFootnote ? "FootnoteReference" : "EndnoteReference" }));
        markRun.AppendChild(isFootnote
            ? (OpenXmlElement)new FootnoteReferenceMark()
            : new EndnoteReferenceMark());
        para.AppendChild(markRun);
        para.AppendChild(new OxRun(new Text(" ") { Space = SpaceProcessingModeValues.Preserve }));
        foreach (var r in note.Runs)
            para.AppendChild(MakeRun(r));
        return para;
    }

    // -----------------------------------------------------------------
    // Styles
    // -----------------------------------------------------------------

    private static void AddStyles(WordprocessingDocument pkg, Dictionary<string, DomStyle> domStyles)
    {
        var stylesPart = pkg.MainDocumentPart!.AddNewPart<StyleDefinitionsPart>();
        stylesPart.Styles = new Styles();

        // Add Normal first (required by OOXML)
        stylesPart.Styles.AppendChild(MakeStyle("Normal", "Normal", null, false, false, "Times New Roman", 24));

        foreach (var (name, s) in domStyles)
        {
            if (name == "Normal") continue;
            var styleId = name.Replace(" ", "");
            var isHeading = name.StartsWith("Heading ") && int.TryParse(name[8..], out _);
            var isChar    = s.StyleType == "character";
            stylesPart.Styles.AppendChild(
                MakeStyle(styleId, name, isChar ? null : "Normal",
                    s.Bold  ?? isHeading,
                    s.Italic ?? false,
                    s.FontFace ?? "Arial",
                    s.FontSize ?? (isHeading ? GetHeadingSize(name) : 24),
                    isChar ? StyleValues.Character : StyleValues.Paragraph,
                    s.LinkedStyle?.Replace(" ", "")));
        }

        stylesPart.Styles.Save();
    }

    private static OxStyle MakeStyle(string styleId, string name, string? basedOn,
        bool bold, bool italic, string font, int halfPts,
        StyleValues? type = null, string? linkedStyleId = null)
    {
        var style = new OxStyle
        {
            Type    = type ?? StyleValues.Paragraph,
            StyleId = styleId,
            CustomStyle = true,
        };
        style.AppendChild(new StyleName { Val = name });
        if (basedOn is not null)
            style.AppendChild(new BasedOn { Val = basedOn });
        if (linkedStyleId is not null)
            style.AppendChild(new LinkedStyle { Val = linkedStyleId });

        var rPr = new StyleRunProperties();
        if (bold)   rPr.AppendChild(new Bold());
        if (italic) rPr.AppendChild(new Italic());
        rPr.AppendChild(new RunFonts { Ascii = font });
        rPr.AppendChild(new FontSize { Val = halfPts.ToString() });
        style.AppendChild(rPr);
        return style;
    }

    private static int GetHeadingSize(string name) => name switch
    {
        "Heading 1" => 48, "Heading 2" => 36, "Heading 3" => 28,
        "Heading 4" => 26, "Heading 5" => 24, "Heading 6" => 24,
        _           => 24,
    };

    // -----------------------------------------------------------------
    // Block conversion
    // -----------------------------------------------------------------

    private void AppendBlock(Body body, DomBlock block,
        WordprocessingDocument pkg, Dictionary<string, byte[]> imageData)
    {
        switch (block.BlockKind)
        {
            case BlockType.Heading:
            case BlockType.Paragraph:
            case BlockType.Quote:
            case BlockType.Code:
                body.AppendChild(MakeParagraph(block));
                break;

            case BlockType.List:
                body.AppendChild(MakeListParagraph(block));
                break;

            case BlockType.Table when block.TableRows is not null:
                body.AppendChild(MakeTable(block, pkg, imageData));
                break;

            case BlockType.Break:
                AppendPageBreak(body);
                break;

            case BlockType.Image:
                // Image embedding via ImagePart — add text fallback for now
                var imgPara = new OxPara();
                var imgRun  = new OxRun();
                imgRun.AppendChild(new Text($"[Image: {block.ImageAlt ?? block.ImagePath ?? "image"}]"));
                imgPara.AppendChild(imgRun);
                body.AppendChild(imgPara);
                break;
        }
    }

    private OxPara MakeParagraph(DomBlock block)
    {
        var para = new OxPara();
        var pPr  = new ParagraphProperties();

        // Style ID
        var styleId = block.BlockKind == BlockType.Heading
            ? $"Heading{block.Level}"
            : block.Style.Replace(" ", "");
        pPr.AppendChild(new ParagraphStyleId { Val = styleId });

        // Alignment
        if (block.Alignment != "left")
        {
            pPr.AppendChild(new Justification
            {
                Val = block.Alignment switch
                {
                    "center"  => JustificationValues.Center,
                    "right"   => JustificationValues.Right,
                    "justify" => JustificationValues.Both,
                    _         => JustificationValues.Left,
                },
            });
        }

        // Indentation
        if (block.IndentLeft != 0 || block.IndentRight != 0 || block.IndentFirst != 0)
        {
            pPr.AppendChild(new Indentation
            {
                Left      = block.IndentLeft  > 0 ? block.IndentLeft.ToString()  : null,
                Right     = block.IndentRight > 0 ? block.IndentRight.ToString() : null,
                FirstLine = block.IndentFirst > 0 ? block.IndentFirst.ToString() : null,
            });
        }

        // Spacing
        if (block.SpaceBefore != 0 || block.SpaceAfter != 0)
        {
            pPr.AppendChild(new SpacingBetweenLines
            {
                Before = block.SpaceBefore > 0 ? block.SpaceBefore.ToString() : null,
                After  = block.SpaceAfter  > 0 ? block.SpaceAfter.ToString()  : null,
            });
        }

        para.AppendChild(pPr);

        foreach (var domRun in block.Runs)
            para.AppendChild(MakeRun(domRun));

        return para;
    }

    private OxPara MakeListParagraph(DomBlock block)
    {
        var para = new OxPara();
        var pPr  = new ParagraphProperties();
        pPr.AppendChild(new ParagraphStyleId { Val = "ListParagraph" });

        // Numbering
        var numPr = new NumberingProperties();
        numPr.AppendChild(new NumberingLevelReference { Val = 0 });
        numPr.AppendChild(new NumberingId { Val = block.IsOrdered ? 2 : 1 });
        pPr.AppendChild(numPr);
        para.AppendChild(pPr);

        foreach (var run in block.Runs)
            para.AppendChild(MakeRun(run));
        return para;
    }

    private OxRun MakeRun(DomRun r)
    {
        // Footnote / endnote in-text marker → OOXML auto-numbered reference.
        if (!string.IsNullOrEmpty(r.NoteRef))
        {
            if (_footnoteIds.TryGetValue(r.NoteRef, out var fnId))
            {
                var refRun = new OxRun(new RunProperties(new RunStyle { Val = "FootnoteReference" }));
                refRun.AppendChild(new FootnoteReference { Id = fnId });
                return refRun;
            }
            if (_endnoteIds.TryGetValue(r.NoteRef, out var enId))
            {
                var refRun = new OxRun(new RunProperties(new RunStyle { Val = "EndnoteReference" }));
                refRun.AppendChild(new EndnoteReference { Id = enId });
                return refRun;
            }
        }

        var run = new OxRun();
        var rPr = new RunProperties();

        // Character / linked style reference (must precede other run properties).
        if (!string.IsNullOrEmpty(r.CharStyle))
            rPr.AppendChild(new RunStyle { Val = r.CharStyle.Replace(" ", "") });

        if (r.Bold)          rPr.AppendChild(new Bold());
        if (r.Italic)        rPr.AppendChild(new Italic());
        if (r.Underline)     rPr.AppendChild(new Underline { Val = UnderlineValues.Single });
        if (r.Strikethrough) rPr.AppendChild(new Strike());
        if (r.Superscript)   rPr.AppendChild(new VerticalTextAlignment { Val = VerticalPositionValues.Superscript });
        if (r.Subscript)     rPr.AppendChild(new VerticalTextAlignment { Val = VerticalPositionValues.Subscript });

        if (r.FontFace is not null) rPr.AppendChild(new RunFonts { Ascii = r.FontFace });
        if (r.FontSize is not null) rPr.AppendChild(new FontSize { Val = r.FontSize.Value.ToString() });

        if (r.Colour is not null)
            rPr.AppendChild(new Color { Val = r.Colour.TrimStart('#') });

        if (rPr.HasChildren) run.AppendChild(rPr);

        run.AppendChild(new Text(r.Text) { Space = SpaceProcessingModeValues.Preserve });
        return run;
    }

    private OxTable MakeTable(DomBlock block,
        WordprocessingDocument pkg, Dictionary<string, byte[]> imageData)
    {
        var table  = new OxTable();
        var tProps = new TableProperties();
        tProps.AppendChild(new TableBorders(
            new TopBorder    { Val = BorderValues.Single, Size = 4 },
            new BottomBorder { Val = BorderValues.Single, Size = 4 },
            new LeftBorder   { Val = BorderValues.Single, Size = 4 },
            new RightBorder  { Val = BorderValues.Single, Size = 4 },
            new InsideHorizontalBorder { Val = BorderValues.Single, Size = 4 },
            new InsideVerticalBorder   { Val = BorderValues.Single, Size = 4 }));
        table.AppendChild(tProps);

        foreach (var rowData in block.TableRows!)
        {
            var row = new TableRow();
            foreach (var cellBlocks in rowData)
            {
                var cell    = new TableCell();
                var cellPPr = new TableCellProperties();
                cellPPr.AppendChild(new TableCellWidth { Type = TableWidthUnitValues.Auto });
                cell.AppendChild(cellPPr);

                foreach (var cb in cellBlocks)
                    cell.AppendChild(MakeParagraph(cb));

                if (!cellBlocks.Any())
                    cell.AppendChild(new OxPara());

                row.AppendChild(cell);
            }
            table.AppendChild(row);
        }
        return table;
    }

    private static void AppendPageBreak(Body body)
    {
        var para  = new OxPara();
        var run   = new OxRun();
        var props = new RunProperties();
        props.AppendChild(new LastRenderedPageBreak());
        run.AppendChild(props);
        run.AppendChild(new Break { Type = BreakValues.Page });
        para.AppendChild(run);
        body.AppendChild(para);
    }
}
