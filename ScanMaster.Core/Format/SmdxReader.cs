// Reads .smdx archives (ZIP containing document.xml + images/).
// XML namespace: https://scanmaster.app/ns/doc/2
// Mirrors document_from_xml() / document_from_string() in dom.py.

using System;
using System.Collections.Generic;
using System.IO;
using System.IO.Compression;
using System.Xml.Linq;
using ScanMaster.Core.Dom;

namespace ScanMaster.Core.Format;

public static class SmdxReader
{
    private static readonly XNamespace _ns   = Ns.Doc;
    private static readonly XNamespace _ssml = Ns.Ssml;

    // -----------------------------------------------------------------
    // Public entry points
    // -----------------------------------------------------------------

    public static Document ReadFile(string path)
    {
        using var zip = ZipFile.OpenRead(path);
        return ReadZip(zip);
    }

    public static Document ReadStream(Stream stream)
    {
        using var zip = new ZipArchive(stream, ZipArchiveMode.Read);
        return ReadZip(zip);
    }

    // -----------------------------------------------------------------
    // ZIP → Document
    // -----------------------------------------------------------------

    private static Document ReadZip(ZipArchive zip)
    {
        var xmlEntry = zip.GetEntry("document.xml")
            ?? throw new InvalidDataException("document.xml not found in .smdx");

        using var xmlStream = xmlEntry.Open();
        var root = XDocument.Load(xmlStream).Root
            ?? throw new InvalidDataException("Empty document.xml");

        var imageData = new Dictionary<string, byte[]>(StringComparer.Ordinal);
        foreach (var entry in zip.Entries)
        {
            if (entry.FullName.StartsWith("images/", StringComparison.Ordinal))
            {
                using var ms = new MemoryStream();
                using var s  = entry.Open();
                s.CopyTo(ms);
                imageData[entry.FullName] = ms.ToArray();
            }
        }

        var doc = ParseDocument(root);
        return doc with { ImageData = imageData };
    }

    // -----------------------------------------------------------------
    // XML → Document
    // -----------------------------------------------------------------

    private static Document ParseDocument(XElement root)
    {
        var meta   = ParseMetadata(root.Element(_ns + "metadata"));
        var layout = ParsePageLayout(root.Element(_ns + "page-layout")) ?? PageLayout.A4;
        var styles = ParseStyles(root.Element(_ns + "styles"));
        var pages  = new List<Page>();

        foreach (var pe in root.Elements(_ns + "page"))
            pages.Add(ParsePage(pe));

        var notes = ParseNotes(root.Element(_ns + "notes"));

        return new Document
        {
            Metadata   = meta,
            PageLayout = layout,
            Styles     = styles,
            Pages      = pages,
            Notes      = notes,
        };
    }

    private static List<Note> ParseNotes(XElement? container)
    {
        var notes = new List<Note>();
        if (container is null) return notes;
        foreach (var ne in container.Elements(_ns + "note"))
        {
            notes.Add(new Note
            {
                Id   = ne.Attribute("id")?.Value   ?? string.Empty,
                Kind = ne.Attribute("kind")?.Value ?? "footnote",
                Runs = ParseRuns(ne),
            });
        }
        return notes;
    }

    private static DocumentMetadata ParseMetadata(XElement? e)
    {
        if (e is null) return new DocumentMetadata();
        return new DocumentMetadata
        {
            Title       = e.Element(_ns + "title")?.Value       ?? string.Empty,
            Author      = e.Element(_ns + "author")?.Value      ?? string.Empty,
            Subject     = e.Element(_ns + "subject")?.Value     ?? string.Empty,
            Keywords    = e.Element(_ns + "keywords")?.Value    ?? string.Empty,
            Description = e.Element(_ns + "description")?.Value ?? string.Empty,
            Lang        = e.Element(_ns + "lang")?.Value        ?? "en",
            CreatedAt   = ParseDateTime(e.Element(_ns + "created-at")?.Value),
            ModifiedAt  = ParseDateTime(e.Element(_ns + "modified-at")?.Value),
        };
    }

    private static PageLayout? ParsePageLayout(XElement? e)
    {
        if (e is null) return null;
        return new PageLayout
        {
            PaperSize    = e.Attribute("paper-size")?.Value    ?? "A4",
            Width        = IntAttr(e, "width",         11906),
            Height       = IntAttr(e, "height",        16838),
            MarginTop    = IntAttr(e, "margin-top",    1440),
            MarginBottom = IntAttr(e, "margin-bottom", 1440),
            MarginLeft   = IntAttr(e, "margin-left",   1800),
            MarginRight  = IntAttr(e, "margin-right",  1800),
            Landscape    = BoolAttr(e, "landscape"),
            Columns      = IntAttr(e, "columns",  1),
            ColumnGap    = IntAttr(e, "column-gap", 720),
        };
    }

    private static Dictionary<string, Style> ParseStyles(XElement? e)
    {
        var dict = BuiltinStyles.CreateDefault();
        if (e is null) return dict;

        foreach (var se in e.Elements(_ns + "style"))
        {
            var name = se.Attribute("name")?.Value;
            if (string.IsNullOrEmpty(name)) continue;
            dict[name] = new Style
            {
                Name        = name,
                BasedOn     = se.Attribute("based-on")?.Value,
                StyleType   = se.Attribute("style-type")?.Value ?? "paragraph",
                LinkedStyle = se.Attribute("linked-style")?.Value,
                Hidden      = BoolAttr(se, "hidden"),
                QuickStyle  = se.Attribute("quick-style")?.Value != "false",
                Bold        = NullBool(se, "bold"),
                Italic      = NullBool(se, "italic"),
                Underline   = NullBool(se, "underline"),
                FontFace    = se.Attribute("font-face")?.Value,
                FontSize    = NullInt(se, "font-size"),
                Colour      = se.Attribute("colour")?.Value,
                Alignment   = se.Attribute("alignment")?.Value,
                SpaceBefore = NullInt(se, "space-before"),
                SpaceAfter  = NullInt(se, "space-after"),
                LineSpacing = NullInt(se, "line-spacing"),
                IndentLeft  = NullInt(se, "indent-left"),
                IndentRight = NullInt(se, "indent-right"),
                IndentFirst = NullInt(se, "indent-first"),
            };
        }
        return dict;
    }

    private static Page ParsePage(XElement e)
    {
        return new Page
        {
            Number       = IntAttr(e, "number", 1),
            NumberFormat = e.Attribute("number-format")?.Value ?? "arabic",
            NumberStart  = NullInt(e, "number-start"),
            Layout       = ParsePageLayout(e.Element(_ns + "page-layout")),
            ImagePath    = e.Attribute("image-path")?.Value,
            ImageAlt     = e.Attribute("image-alt")?.Value,
            Lang         = e.Attribute("lang")?.Value,
            Direction    = e.Attribute("direction")?.Value,
            Header       = ParseBlocks(e.Element(_ns + "header")),
            Footer       = ParseBlocks(e.Element(_ns + "footer")),
            Blocks       = ParseBlocks(e),
        };
    }

    private static List<Block> ParseBlocks(XElement? container)
    {
        if (container is null) return new List<Block>();
        var blocks = new List<Block>();
        foreach (var be in container.Elements())
        {
            if (be.Name.Namespace != _ns) continue;
            var block = ParseBlock(be);
            if (block is not null) blocks.Add(block);
        }
        return blocks;
    }

    private static Block? ParseBlock(XElement e)
    {
        var localName = e.Name.LocalName;
        var kind = localName switch
        {
            "paragraph" => BlockType.Paragraph,
            "heading"   => BlockType.Heading,
            "list"      => BlockType.List,
            "code"      => BlockType.Code,
            "quote"     => BlockType.Quote,
            "image"     => BlockType.Image,
            "table"     => BlockType.Table,
            "break"     => BlockType.Break,
            _           => (BlockType?)null,
        };
        if (kind is null) return null;

        List<List<List<Block>>>? tableRows = null;
        if (kind == BlockType.Table)
        {
            tableRows = new();
            foreach (var rowEl in e.Elements(_ns + "tr"))
            {
                var row = new List<List<Block>>();
                foreach (var cellEl in rowEl.Elements(_ns + "td"))
                    row.Add(ParseBlocks(cellEl));
                tableRows.Add(row);
            }
        }

        return new Block
        {
            BlockKind   = kind.Value,
            Style       = e.Attribute("style")?.Value       ?? "Normal",
            Level       = IntAttr(e, "level", 1),
            Alignment   = e.Attribute("alignment")?.Value   ?? "left",
            IndentLeft  = IntAttr(e, "indent-left",  0),
            IndentRight = IntAttr(e, "indent-right", 0),
            IndentFirst = IntAttr(e, "indent-first", 0),
            SpaceBefore = IntAttr(e, "space-before", 0),
            SpaceAfter  = IntAttr(e, "space-after",  0),
            LineSpacing = IntAttr(e, "line-spacing",  0),
            IsOrdered   = BoolAttr(e, "ordered"),
            ListStyle   = e.Attribute("list-style")?.Value  ?? "bullet",
            ListStart   = IntAttr(e, "list-start", 1),
            Lang        = e.Attribute("lang")?.Value,
            Direction   = e.Attribute("direction")?.Value,
            ImagePath   = e.Attribute("image-path")?.Value,
            ImageAlt    = e.Attribute("image-alt")?.Value,
            ImageWidth  = NullInt(e, "image-width"),
            ImageHeight = NullInt(e, "image-height"),
            BreakType   = e.Attribute("break-type")?.Value  ?? "page",
            TableRows   = tableRows,
            Runs        = ParseRuns(e),
        };
    }

    private static List<Run> ParseRuns(XElement blockEl)
    {
        var runs = new List<Run>();
        foreach (var re in blockEl.Elements(_ns + "run"))
            runs.Add(ParseRun(re));
        return runs;
    }

    private static Run ParseRun(XElement e)
    {
        Dictionary<string, string>? ssmlAttrs = null;
        var ssmlTag = e.Attribute("ssml-tag")?.Value;
        if (ssmlTag is not null)
        {
            ssmlAttrs = new Dictionary<string, string>(StringComparer.Ordinal);
            foreach (var attr in e.Attributes())
            {
                if (attr.Name.LocalName.StartsWith("ssml-", StringComparison.Ordinal)
                    && attr.Name.LocalName != "ssml-tag")
                {
                    ssmlAttrs[attr.Name.LocalName["ssml-".Length..]] = attr.Value;
                }
            }
        }

        return new Run
        {
            Text          = e.Value,
            CharStyle     = e.Attribute("char-style")?.Value,
            NoteRef       = e.Attribute("note-ref")?.Value,
            Bold          = BoolAttr(e, "bold"),
            Italic        = BoolAttr(e, "italic"),
            Underline     = BoolAttr(e, "underline"),
            Strikethrough = BoolAttr(e, "strikethrough"),
            Superscript   = BoolAttr(e, "superscript"),
            Subscript     = BoolAttr(e, "subscript"),
            FontFace      = e.Attribute("font-face")?.Value,
            FontSize      = NullInt(e, "font-size"),
            Colour        = e.Attribute("colour")?.Value,
            Highlight     = e.Attribute("highlight")?.Value,
            Lang          = e.Attribute("lang")?.Value,
            Direction     = e.Attribute("direction")?.Value,
            SsmlTag       = ssmlTag,
            SsmlAttrs     = ssmlAttrs,
        };
    }

    // -----------------------------------------------------------------
    // Attribute helpers
    // -----------------------------------------------------------------

    private static int IntAttr(XElement e, string name, int fallback = 0)
        => int.TryParse(e.Attribute(name)?.Value, out var v) ? v : fallback;

    private static int? NullInt(XElement e, string name)
        => int.TryParse(e.Attribute(name)?.Value, out var v) ? v : null;

    private static bool BoolAttr(XElement e, string name)
        => string.Equals(e.Attribute(name)?.Value, "true", StringComparison.OrdinalIgnoreCase);

    private static bool? NullBool(XElement e, string name)
    {
        var v = e.Attribute(name)?.Value;
        if (v is null) return null;
        return string.Equals(v, "true", StringComparison.OrdinalIgnoreCase);
    }

    private static DateTime ParseDateTime(string? s)
        => DateTime.TryParse(s, null, System.Globalization.DateTimeStyles.RoundtripKind, out var dt)
            ? dt : DateTime.UtcNow;
}
