// EPUB 3 exporter.
// Mirrors _export_epub() in scan_master/exporter.py.
// Builds a minimal EPUB 3 container: container.xml, content.opf, toc.ncx,
// nav.xhtml, and one XHTML chapter per page.

using System;
using System.Collections.Generic;
using System.IO;
using System.IO.Compression;
using System.Text;
using ScanMaster.Core.Dom;

namespace ScanMaster.Core.Export;

public class EpubExporter : IExporter
{
    public void Export(Document doc, string path, ExportOptions? options = null)
    {
        using var zip = new ZipArchive(new FileStream(path, FileMode.Create), ZipArchiveMode.Create);

        // mimetype — must be first entry, uncompressed
        var mimeEntry = zip.CreateEntry("mimetype", CompressionLevel.NoCompression);
        WriteText(mimeEntry, "application/epub+zip");

        // META-INF/container.xml
        var containerEntry = zip.CreateEntry("META-INF/container.xml");
        WriteText(containerEntry, """
            <?xml version="1.0" encoding="UTF-8"?>
            <container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container">
              <rootfiles>
                <rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/>
              </rootfiles>
            </container>
            """);

        // One XHTML file per page
        var chapterFiles = new List<string>();
        for (int i = 0; i < doc.Pages.Count; i++)
        {
            var filename = $"chapter{i + 1}.xhtml";
            chapterFiles.Add(filename);
            var chapterEntry = zip.CreateEntry($"OEBPS/{filename}");
            WriteText(chapterEntry, BuildChapter(doc.Pages[i], doc.Metadata.Title, doc.Styles));
        }

        // OEBPS/content.opf
        var opfEntry = zip.CreateEntry("OEBPS/content.opf");
        WriteText(opfEntry, BuildOpf(doc, chapterFiles));

        // OEBPS/nav.xhtml
        var navEntry = zip.CreateEntry("OEBPS/nav.xhtml");
        WriteText(navEntry, BuildNav(doc, chapterFiles));

        // OEBPS/style.css
        var cssEntry = zip.CreateEntry("OEBPS/style.css");
        WriteText(cssEntry, BuildCss(doc.Styles));
    }

    // -----------------------------------------------------------------
    // Chapter XHTML
    // -----------------------------------------------------------------

    private static string BuildChapter(Page page, string bookTitle, Dictionary<string, Style> styles)
    {
        var sb = new StringBuilder();
        sb.AppendLine("<?xml version=\"1.0\" encoding=\"UTF-8\"?>");
        sb.AppendLine("<!DOCTYPE html>");
        sb.AppendLine("<html xmlns=\"http://www.w3.org/1999/xhtml\" xml:lang=\"en\">");
        sb.AppendLine("<head><meta charset=\"UTF-8\"/>");
        sb.AppendLine($"<title>{Esc(bookTitle)} — Page {page.Number}</title>");
        sb.AppendLine("<link rel=\"stylesheet\" type=\"text/css\" href=\"style.css\"/>");
        sb.AppendLine("</head><body>");

        foreach (var block in page.Blocks)
            AppendBlock(sb, block);

        sb.AppendLine("</body></html>");
        return sb.ToString();
    }

    private static void AppendBlock(StringBuilder sb, Block b)
    {
        switch (b.BlockKind)
        {
            case BlockType.Heading:
                var htag = $"h{b.Level}";
                sb.Append($"<{htag}>"); AppendRuns(sb, b.Runs); sb.AppendLine($"</{htag}>");
                break;
            case BlockType.Quote:
                sb.Append("<blockquote>"); AppendRuns(sb, b.Runs); sb.AppendLine("</blockquote>");
                break;
            case BlockType.Code:
                sb.Append("<pre><code>"); AppendRuns(sb, b.Runs); sb.AppendLine("</code></pre>");
                break;
            case BlockType.List:
                var ltag = b.IsOrdered ? "ol" : "ul";
                sb.Append($"<{ltag}><li>"); AppendRuns(sb, b.Runs); sb.AppendLine($"</li></{ltag}>");
                break;
            case BlockType.Break:
                sb.AppendLine("<hr/>");
                break;
            case BlockType.Table when b.TableRows is not null:
                sb.AppendLine("<table>");
                foreach (var row in b.TableRows)
                {
                    sb.Append("<tr>");
                    foreach (var cell in row)
                    {
                        sb.Append("<td>");
                        foreach (var cb in cell) AppendBlock(sb, cb);
                        sb.Append("</td>");
                    }
                    sb.AppendLine("</tr>");
                }
                sb.AppendLine("</table>");
                break;
            default:
                var align = b.Alignment switch
                {
                    "center"  => " style=\"text-align:center\"",
                    "right"   => " style=\"text-align:right\"",
                    "justify" => " style=\"text-align:justify\"",
                    _         => "",
                };
                sb.Append($"<p{align}>"); AppendRuns(sb, b.Runs); sb.AppendLine("</p>");
                break;
        }
    }

    private static void AppendRuns(StringBuilder sb, List<Run> runs)
    {
        foreach (var r in runs)
        {
            var t = Esc(r.Text);
            if (r.Bold)          t = $"<strong>{t}</strong>";
            if (r.Italic)        t = $"<em>{t}</em>";
            if (r.Underline)     t = $"<u>{t}</u>";
            if (r.Strikethrough) t = $"<s>{t}</s>";
            if (r.Superscript)   t = $"<sup>{t}</sup>";
            if (r.Subscript)     t = $"<sub>{t}</sub>";
            if (r.Colour is not null)
                t = $"<span style=\"color:{EscAtt(r.Colour)}\">{t}</span>";
            sb.Append(t);
        }
    }

    // -----------------------------------------------------------------
    // OPF manifest
    // -----------------------------------------------------------------

    private static string BuildOpf(Document doc, List<string> chapters)
    {
        var uid  = Guid.NewGuid().ToString();
        var sb   = new StringBuilder();
        sb.AppendLine("<?xml version=\"1.0\" encoding=\"UTF-8\"?>");
        sb.AppendLine("<package xmlns=\"http://www.idpf.org/2007/opf\" version=\"3.0\" unique-identifier=\"uid\">");
        sb.AppendLine("<metadata xmlns:dc=\"http://purl.org/dc/elements/1.1/\">");
        sb.AppendLine($"  <dc:identifier id=\"uid\">{uid}</dc:identifier>");
        sb.AppendLine($"  <dc:title>{Esc(doc.Metadata.Title)}</dc:title>");
        sb.AppendLine($"  <dc:creator>{Esc(doc.Metadata.Author)}</dc:creator>");
        sb.AppendLine($"  <dc:language>{Esc(doc.Metadata.Lang)}</dc:language>");
        sb.AppendLine($"  <meta property=\"dcterms:modified\">{DateTime.UtcNow:yyyy-MM-ddTHH:mm:ssZ}</meta>");
        sb.AppendLine("</metadata>");
        sb.AppendLine("<manifest>");
        sb.AppendLine("  <item id=\"nav\" href=\"nav.xhtml\" media-type=\"application/xhtml+xml\" properties=\"nav\"/>");
        sb.AppendLine("  <item id=\"css\" href=\"style.css\"  media-type=\"text/css\"/>");
        for (int i = 0; i < chapters.Count; i++)
            sb.AppendLine($"  <item id=\"c{i + 1}\" href=\"{chapters[i]}\" media-type=\"application/xhtml+xml\"/>");
        sb.AppendLine("</manifest>");
        sb.AppendLine("<spine>");
        for (int i = 0; i < chapters.Count; i++)
            sb.AppendLine($"  <itemref idref=\"c{i + 1}\"/>");
        sb.AppendLine("</spine>");
        sb.AppendLine("</package>");
        return sb.ToString();
    }

    // -----------------------------------------------------------------
    // Navigation document
    // -----------------------------------------------------------------

    private static string BuildNav(Document doc, List<string> chapters)
    {
        var sb = new StringBuilder();
        sb.AppendLine("<?xml version=\"1.0\" encoding=\"UTF-8\"?>");
        sb.AppendLine("<html xmlns=\"http://www.w3.org/1999/xhtml\" xmlns:epub=\"http://www.idpf.org/2007/ops\">");
        sb.AppendLine("<head><title>Navigation</title></head><body>");
        sb.AppendLine("<nav epub:type=\"toc\" id=\"toc\"><h1>Table of Contents</h1><ol>");
        for (int i = 0; i < chapters.Count; i++)
            sb.AppendLine($"  <li><a href=\"{chapters[i]}\">Page {i + 1}</a></li>");
        sb.AppendLine("</ol></nav></body></html>");
        return sb.ToString();
    }

    // -----------------------------------------------------------------
    // CSS
    // -----------------------------------------------------------------

    private static string BuildCss(Dictionary<string, Style> styles)
    {
        var sb = new StringBuilder();
        sb.AppendLine("body { font-family: serif; font-size: 1em; margin: 1em; }");
        sb.AppendLine("h1 { font-size: 2em; font-weight: bold; margin: 0.67em 0; }");
        sb.AppendLine("h2 { font-size: 1.5em; font-weight: bold; margin: 0.75em 0; }");
        sb.AppendLine("h3 { font-size: 1.17em; font-weight: bold; margin: 0.83em 0; }");
        sb.AppendLine("h4,h5,h6 { font-size: 1em; font-weight: bold; margin: 1em 0; }");
        sb.AppendLine("blockquote { font-style: italic; margin-left: 2em; color: #555; }");
        sb.AppendLine("pre { font-family: monospace; background: #f4f4f4; padding: 0.5em; }");
        sb.AppendLine("table { border-collapse: collapse; width: 100%; }");
        sb.AppendLine("td, th { border: 1px solid #ccc; padding: 0.25em; }");
        return sb.ToString();
    }

    // -----------------------------------------------------------------
    // Helpers
    // -----------------------------------------------------------------

    private static void WriteText(ZipArchiveEntry entry, string text)
    {
        using var writer = new StreamWriter(entry.Open(), Encoding.UTF8);
        writer.Write(text);
    }

    private static string Esc(string s)    => System.Web.HttpUtility.HtmlEncode(s);
    private static string EscAtt(string s) => System.Web.HttpUtility.HtmlAttributeEncode(s);
}
