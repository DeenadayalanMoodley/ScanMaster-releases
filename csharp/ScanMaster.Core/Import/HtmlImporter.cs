// Imports HTML files. Parses headings, paragraphs, bold, italic, lists.
// Mirrors _import_html() in scan_master/importer.py.

using System;
using System.Collections.Generic;
using System.IO;
using System.Xml.Linq;
using ScanMaster.Core.Dom;

namespace ScanMaster.Core.Import;

public class HtmlImporter : IImporter
{
    public Document Import(string path, ImportOptions? options = null, Action<int, int>? progress = null)
    {
        var html = File.ReadAllText(path);
        return ImportHtml(html, Path.GetFileNameWithoutExtension(path));
    }

    public static Document ImportHtml(string html, string title = "")
    {
        // Strip doctype and fix common HTML so XDocument can parse it
        var cleaned = StripDoctype(html);
        XDocument? xdoc = null;
        try { xdoc = XDocument.Parse(cleaned); }
        catch
        {
            // Fallback: wrap in a root element
            try { xdoc = XDocument.Parse($"<html>{cleaned}</html>"); }
            catch { xdoc = null; }
        }

        var blocks = new List<Block>();
        if (xdoc != null)
        {
            var body = xdoc.Descendants("body").FirstOrDefault() ?? xdoc.Root;
            if (body != null) ParseChildren(body, blocks);
        }
        else
        {
            blocks.Add(new Block
            {
                BlockKind = BlockType.Paragraph,
                Style     = "Normal",
                Runs      = new() { new Run { Text = "(HTML parse failed — raw content)" } },
            });
        }

        return new Document
        {
            Metadata = new DocumentMetadata { Title = title },
            Pages    = new() { new Page { Number = 1, Blocks = blocks } },
        };
    }

    private static void ParseChildren(XElement parent, List<Block> blocks)
    {
        foreach (var node in parent.Nodes())
        {
            if (node is XElement el)
                ParseElement(el, blocks);
        }
    }

    private static void ParseElement(XElement el, List<Block> blocks)
    {
        var tag = el.Name.LocalName.ToLowerInvariant();
        switch (tag)
        {
            case "h1": case "h2": case "h3": case "h4": case "h5": case "h6":
                var lvl = int.Parse(tag[1..]);
                blocks.Add(new Block
                {
                    BlockKind = BlockType.Heading,
                    Level     = lvl,
                    Style     = $"Heading {lvl}",
                    Runs      = new() { new Run { Text = el.Value } },
                });
                break;

            case "p":
                var runs = new List<Run>();
                CollectRuns(el, runs, false, false, false);
                if (runs.Count > 0)
                    blocks.Add(new Block { BlockKind = BlockType.Paragraph, Style = "Normal", Runs = runs });
                break;

            case "blockquote":
                blocks.Add(new Block
                {
                    BlockKind = BlockType.Quote,
                    Style     = "Quote",
                    Runs      = new() { new Run { Text = el.Value } },
                });
                break;

            case "pre": case "code":
                blocks.Add(new Block
                {
                    BlockKind = BlockType.Code,
                    Style     = "Code",
                    Runs      = new() { new Run { Text = el.Value } },
                });
                break;

            case "ul": case "ol":
                foreach (var li in el.Elements("li"))
                {
                    blocks.Add(new Block
                    {
                        BlockKind = BlockType.List,
                        IsOrdered = tag == "ol",
                        Style     = "Normal",
                        Runs      = new() { new Run { Text = li.Value } },
                    });
                }
                break;

            case "br":
                break;

            default:
                // Recurse into div, section, article, main, etc.
                ParseChildren(el, blocks);
                break;
        }
    }

    private static void CollectRuns(XElement el, List<Run> runs, bool bold, bool italic, bool underline)
    {
        foreach (var node in el.Nodes())
        {
            if (node is XText text)
            {
                if (!string.IsNullOrEmpty(text.Value))
                    runs.Add(new Run { Text = text.Value, Bold = bold, Italic = italic, Underline = underline });
            }
            else if (node is XElement child)
            {
                var tag = child.Name.LocalName.ToLowerInvariant();
                var b = bold   || tag is "b" or "strong";
                var i = italic || tag is "i" or "em";
                var u = underline || tag == "u";
                CollectRuns(child, runs, b, i, u);
            }
        }
    }

    private static string StripDoctype(string html)
    {
        var idx = html.IndexOf("<!DOCTYPE", StringComparison.OrdinalIgnoreCase);
        if (idx >= 0)
        {
            var end = html.IndexOf('>', idx);
            if (end >= 0) html = html[(end + 1)..];
        }
        return html;
    }
}
