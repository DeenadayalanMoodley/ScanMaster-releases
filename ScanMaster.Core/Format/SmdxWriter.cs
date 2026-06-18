// Writes .smdx archives (ZIP containing document.xml + images/).
// Mirrors document_to_xml() / document_to_string() in dom.py.

using System;
using System.Collections.Generic;
using System.IO;
using System.IO.Compression;
using System.Xml.Linq;
using ScanMaster.Core.Dom;

namespace ScanMaster.Core.Format;

public static class SmdxWriter
{
    private static readonly XNamespace _ns   = Ns.Doc;
    private static readonly XNamespace _ssml = Ns.Ssml;

    // -----------------------------------------------------------------
    // Public entry points
    // -----------------------------------------------------------------

    public static void WriteFile(Document doc, string path)
    {
        using var fs  = new FileStream(path, FileMode.Create, FileAccess.Write);
        WriteStream(doc, fs);
    }

    public static void WriteStream(Document doc, Stream stream)
    {
        using var zip = new ZipArchive(stream, ZipArchiveMode.Create, leaveOpen: true);

        // document.xml
        var xmlEntry = zip.CreateEntry("document.xml", CompressionLevel.Optimal);
        using (var s = xmlEntry.Open())
        {
            var xdoc = new XDocument(
                new XDeclaration("1.0", "utf-8", null),
                BuildDocument(doc));
            xdoc.Save(s);
        }

        // images/
        foreach (var (relativePath, data) in doc.ImageData)
        {
            var imgEntry = zip.CreateEntry(relativePath, CompressionLevel.Optimal);
            using var s  = imgEntry.Open();
            s.Write(data, 0, data.Length);
        }
    }

    // -----------------------------------------------------------------
    // Document → XElement
    // -----------------------------------------------------------------

    private static XElement BuildDocument(Document doc)
    {
        var root = new XElement(_ns + "document",
            new XAttribute(XNamespace.Xmlns + "ssml", Ns.Ssml));

        root.Add(BuildMetadata(doc.Metadata));
        root.Add(BuildPageLayout(doc.PageLayout, "page-layout"));
        root.Add(BuildStyles(doc.Styles));

        foreach (var page in doc.Pages)
            root.Add(BuildPage(page));

        if (doc.Notes.Count > 0)
            root.Add(BuildNotes(doc.Notes));

        return root;
    }

    private static XElement BuildNotes(List<Note> notes)
    {
        var e = new XElement(_ns + "notes");
        foreach (var n in notes)
        {
            var ne = new XElement(_ns + "note",
                Attr("id",   n.Id),
                Attr("kind", n.Kind));
            foreach (var run in n.Runs) ne.Add(BuildRun(run));
            e.Add(ne);
        }
        return e;
    }

    private static XElement BuildMetadata(DocumentMetadata m)
    {
        var e = new XElement(_ns + "metadata");
        AddTextEl(e, "title",       m.Title);
        AddTextEl(e, "author",      m.Author);
        AddTextEl(e, "subject",     m.Subject);
        AddTextEl(e, "keywords",    m.Keywords);
        AddTextEl(e, "description", m.Description);
        AddTextEl(e, "lang",        m.Lang);
        AddTextEl(e, "created-at",  m.CreatedAt.ToString("O"));
        AddTextEl(e, "modified-at", m.ModifiedAt.ToString("O"));
        return e;
    }

    private static XElement BuildPageLayout(PageLayout l, string tag)
    {
        return new XElement(_ns + tag,
            Attr("paper-size",    l.PaperSize),
            Attr("width",         l.Width),
            Attr("height",        l.Height),
            Attr("margin-top",    l.MarginTop),
            Attr("margin-bottom", l.MarginBottom),
            Attr("margin-left",   l.MarginLeft),
            Attr("margin-right",  l.MarginRight),
            l.Landscape ? Attr("landscape", "true") : null,
            Attr("columns",       l.Columns),
            Attr("column-gap",    l.ColumnGap));
    }

    private static XElement BuildStyles(Dictionary<string, Style> styles)
    {
        var e = new XElement(_ns + "styles");
        foreach (var s in styles.Values)
            e.Add(BuildStyle(s));
        return e;
    }

    private static XElement BuildStyle(Style s)
    {
        var e = new XElement(_ns + "style", Attr("name", s.Name));
        if (s.BasedOn     is not null) e.Add(Attr("based-on",    s.BasedOn));
        if (s.StyleType   != "paragraph") e.Add(Attr("style-type", s.StyleType));
        if (s.LinkedStyle is not null) e.Add(Attr("linked-style", s.LinkedStyle));
        if (s.Hidden)                  e.Add(Attr("hidden",      "true"));
        if (!s.QuickStyle)             e.Add(Attr("quick-style", "false"));
        if (s.Bold        is not null) e.Add(Attr("bold",        s.Bold.Value ? "true" : "false"));
        if (s.Italic      is not null) e.Add(Attr("italic",      s.Italic.Value ? "true" : "false"));
        if (s.Underline   is not null) e.Add(Attr("underline",   s.Underline.Value ? "true" : "false"));
        if (s.FontFace    is not null) e.Add(Attr("font-face",   s.FontFace));
        if (s.FontSize    is not null) e.Add(Attr("font-size",   s.FontSize.Value));
        if (s.Colour      is not null) e.Add(Attr("colour",      s.Colour));
        if (s.Alignment   is not null) e.Add(Attr("alignment",   s.Alignment));
        if (s.SpaceBefore is not null) e.Add(Attr("space-before",s.SpaceBefore.Value));
        if (s.SpaceAfter  is not null) e.Add(Attr("space-after", s.SpaceAfter.Value));
        if (s.LineSpacing is not null) e.Add(Attr("line-spacing",s.LineSpacing.Value));
        if (s.IndentLeft  is not null) e.Add(Attr("indent-left", s.IndentLeft.Value));
        if (s.IndentRight is not null) e.Add(Attr("indent-right",s.IndentRight.Value));
        if (s.IndentFirst is not null) e.Add(Attr("indent-first",s.IndentFirst.Value));
        return e;
    }

    private static XElement BuildPage(Page p)
    {
        var e = new XElement(_ns + "page",
            Attr("number", p.Number),
            Attr("number-format", p.NumberFormat));
        if (p.NumberStart is not null) e.Add(Attr("number-start", p.NumberStart.Value));
        if (p.Layout      is not null) e.Add(BuildPageLayout(p.Layout, "page-layout"));
        if (p.ImagePath   is not null) e.Add(Attr("image-path", p.ImagePath));
        if (p.ImageAlt    is not null) e.Add(Attr("image-alt",  p.ImageAlt));
        if (p.Lang        is not null) e.Add(Attr("lang",       p.Lang));
        if (p.Direction   is not null) e.Add(Attr("direction",  p.Direction));

        if (p.Header.Count > 0) e.Add(BuildBlockContainer("header", p.Header));
        if (p.Footer.Count > 0) e.Add(BuildBlockContainer("footer", p.Footer));
        foreach (var b in p.Blocks) e.Add(BuildBlock(b));
        return e;
    }

    private static XElement BuildBlockContainer(string tag, List<Block> blocks)
    {
        var e = new XElement(_ns + tag);
        foreach (var b in blocks) e.Add(BuildBlock(b));
        return e;
    }

    private static XElement BuildBlock(Block b)
    {
        var tag = b.BlockKind switch
        {
            BlockType.Paragraph => "paragraph",
            BlockType.Heading   => "heading",
            BlockType.List      => "list",
            BlockType.Code      => "code",
            BlockType.Quote     => "quote",
            BlockType.Image     => "image",
            BlockType.Table     => "table",
            BlockType.Break     => "break",
            _                   => "paragraph",
        };

        var e = new XElement(_ns + tag,
            Attr("style",     b.Style),
            Attr("alignment", b.Alignment));

        if (b.Level       > 0)  e.Add(Attr("level",        b.Level));
        if (b.IndentLeft  != 0) e.Add(Attr("indent-left",  b.IndentLeft));
        if (b.IndentRight != 0) e.Add(Attr("indent-right", b.IndentRight));
        if (b.IndentFirst != 0) e.Add(Attr("indent-first", b.IndentFirst));
        if (b.SpaceBefore != 0) e.Add(Attr("space-before", b.SpaceBefore));
        if (b.SpaceAfter  != 0) e.Add(Attr("space-after",  b.SpaceAfter));
        if (b.LineSpacing != 0) e.Add(Attr("line-spacing", b.LineSpacing));
        if (b.Lang        is not null) e.Add(Attr("lang",      b.Lang));
        if (b.Direction   is not null) e.Add(Attr("direction", b.Direction));

        if (b.BlockKind == BlockType.List)
        {
            if (b.IsOrdered)           e.Add(Attr("ordered",    "true"));
            if (b.ListStyle != "bullet") e.Add(Attr("list-style", b.ListStyle));
            if (b.ListStart != 1)      e.Add(Attr("list-start", b.ListStart));
        }

        if (b.BlockKind == BlockType.Image)
        {
            if (b.ImagePath   is not null) e.Add(Attr("image-path",   b.ImagePath));
            if (b.ImageAlt    is not null) e.Add(Attr("image-alt",    b.ImageAlt));
            if (b.ImageWidth  is not null) e.Add(Attr("image-width",  b.ImageWidth.Value));
            if (b.ImageHeight is not null) e.Add(Attr("image-height", b.ImageHeight.Value));
        }

        if (b.BlockKind == BlockType.Break)
            e.Add(Attr("break-type", b.BreakType));

        if (b.BlockKind == BlockType.Table && b.TableRows is not null)
        {
            foreach (var row in b.TableRows)
            {
                var rowEl = new XElement(_ns + "tr");
                foreach (var cell in row)
                {
                    var cellEl = new XElement(_ns + "td");
                    foreach (var cb in cell) cellEl.Add(BuildBlock(cb));
                    rowEl.Add(cellEl);
                }
                e.Add(rowEl);
            }
        }

        foreach (var run in b.Runs) e.Add(BuildRun(run));
        return e;
    }

    private static XElement BuildRun(Run r)
    {
        var e = new XElement(_ns + "run");
        if (r.CharStyle  is not null) e.Add(Attr("char-style", r.CharStyle));
        if (r.NoteRef    is not null) e.Add(Attr("note-ref",   r.NoteRef));
        if (r.Bold)          e.Add(Attr("bold",          "true"));
        if (r.Italic)        e.Add(Attr("italic",        "true"));
        if (r.Underline)     e.Add(Attr("underline",     "true"));
        if (r.Strikethrough) e.Add(Attr("strikethrough", "true"));
        if (r.Superscript)   e.Add(Attr("superscript",   "true"));
        if (r.Subscript)     e.Add(Attr("subscript",     "true"));
        if (r.FontFace   is not null) e.Add(Attr("font-face", r.FontFace));
        if (r.FontSize   is not null) e.Add(Attr("font-size", r.FontSize.Value));
        if (r.Colour     is not null) e.Add(Attr("colour",    r.Colour));
        if (r.Highlight  is not null) e.Add(Attr("highlight", r.Highlight));
        if (r.Lang       is not null) e.Add(Attr("lang",      r.Lang));
        if (r.Direction  is not null) e.Add(Attr("direction", r.Direction));
        if (r.SsmlTag    is not null)
        {
            e.Add(Attr("ssml-tag", r.SsmlTag));
            if (r.SsmlAttrs is not null)
                foreach (var (k, v) in r.SsmlAttrs)
                    e.Add(Attr("ssml-" + k, v));
        }
        e.Add(r.Text);
        return e;
    }

    // -----------------------------------------------------------------
    // Helpers
    // -----------------------------------------------------------------

    private static XAttribute Attr(string name, object value)
        => new(name, value.ToString()!);

    private static void AddTextEl(XElement parent, string localName, string value)
    {
        if (!string.IsNullOrEmpty(value))
            parent.Add(new XElement(_ns + localName, value));
    }
}
