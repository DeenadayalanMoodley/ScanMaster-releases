// Imports HTML files. Parses headings, paragraphs, bold, italic, lists.
// Mirrors _import_html() in scan_master/importer.py.

using System;
using System.Collections.Generic;
using System.IO;
using System.Text.RegularExpressions;
using System.Web;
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
        // Normalize old/CHM HTML so XDocument can parse it as XML
        var cleaned = NormalizeHtml(html);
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
            // Use LocalName comparison so EPUB XHTML (xmlns="http://www.w3.org/1999/xhtml")
            // is handled correctly — Descendants("body") would miss namespace-qualified elements.
            var body = xdoc.Descendants()
                           .FirstOrDefault(e => e.Name.LocalName == "body")
                       ?? xdoc.Root;
            if (body != null) ParseChildren(body, blocks);
        }
        else
        {
            // XML parsing failed even after normalization — HTML is too malformed
            // (unquoted attributes, bare < in text, missing end tags, etc.).
            // Fall back to a regex-based extractor that produces readable text.
            blocks.AddRange(ExtractBlocksByRegex(cleaned));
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
                // A paragraph may wrap one or more images (common in EPUB) — emit
                // those as image blocks first, then the paragraph's text (if any).
                foreach (var imgEl in el.Descendants().Where(IsImg))
                    blocks.Add(MakeImageBlock(imgEl));
                var runs = new List<Run>();
                CollectRuns(el, runs, false, false, false);
                if (runs.Count > 0)
                    blocks.Add(new Block { BlockKind = BlockType.Paragraph, Style = "Normal", Runs = runs });
                break;

            case "img":
                blocks.Add(MakeImageBlock(el));
                break;

            case "figcaption":
                var capRuns = new List<Run>();
                CollectRuns(el, capRuns, false, false, false);
                if (capRuns.Count > 0)
                    blocks.Add(new Block { BlockKind = BlockType.Paragraph, Style = "Normal", Runs = capRuns });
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

            // Non-content elements — skip entirely.
            case "head":
            case "title":
            case "meta":
            case "link":
            case "style":
            case "script":
            case "noscript":
            // Navigation elements (EPUB toc, breadcrumbs, etc.) are never reading content.
            case "nav":
                break;

            default:
                // Recurse into div, section, article, nav, main, etc.
                ParseChildren(el, blocks);
                break;
        }
    }

    private static bool IsImg(XElement e)
        => e.Name.LocalName.Equals("img", StringComparison.OrdinalIgnoreCase);

    // Builds an image block from an <img> element. ImagePath holds the raw src
    // (resolved to embedded image data later by the EPUB/HTML importer); ImageAlt
    // holds the alt text so the editor can render an accessible caption.
    private static Block MakeImageBlock(XElement imgEl)
    {
        string Attr(string name) => imgEl.Attributes()
            .FirstOrDefault(a => a.Name.LocalName.Equals(name, StringComparison.OrdinalIgnoreCase))?.Value ?? "";
        return new Block
        {
            BlockKind = BlockType.Image,
            ImagePath = Attr("src"),
            ImageAlt  = Attr("alt"),
        };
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

    // -------------------------------------------------------------------------
    // Regex-based fallback — used when XDocument.Parse fails entirely
    // -------------------------------------------------------------------------

    // Sentinel used to round-trip heading level through the text pipeline.
    // \x01 = heading-start  \x02 = separator  \x03 = heading-end
    private static readonly Regex HeadingTagRegex = new(
        @"<(h[1-6])\b[^>]*>([\s\S]*?)</\1>",
        RegexOptions.IgnoreCase | RegexOptions.Compiled);

    private static readonly Regex BlockEndTagRegex = new(
        @"</(?:p|div|li|td|th|dt|dd|blockquote|pre|tr)\b[^>]*>|<br\s*/?>",
        RegexOptions.IgnoreCase | RegexOptions.Compiled);

    private static readonly Regex AnyTagRegex = new(
        @"<[^>]+>",
        RegexOptions.Compiled);

    private static readonly Regex WhitespaceRegex = new(
        @"\s+",
        RegexOptions.Compiled);

    /// <summary>
    /// Extracts readable blocks from HTML that is too malformed for XDocument.
    /// Headings (h1-h6) are preserved; everything else becomes paragraphs.
    /// </summary>
    private static IEnumerable<Block> ExtractBlocksByRegex(string html)
    {
        // Remove non-content sections
        html = Regex.Replace(html,
            @"<(?:script|style|head)\b[^>]*>[\s\S]*?</(?:script|style|head)>",
            "", RegexOptions.IgnoreCase);

        // Mark headings with sentinels before stripping all tags
        html = HeadingTagRegex.Replace(html, m =>
        {
            var level   = m.Groups[1].Value[1] - '0';   // h1→1 … h6→6
            var inner   = AnyTagRegex.Replace(m.Groups[2].Value, "");
            var decoded = HttpUtility.HtmlDecode(inner).Trim();
            return $"\x01{level}\x02{decoded}\x03\n";
        });

        // Turn block-closing tags into line breaks so paragraph structure survives
        html = BlockEndTagRegex.Replace(html, "\n");

        // Strip all remaining tags and decode entities
        html = AnyTagRegex.Replace(html, " ");
        html = HttpUtility.HtmlDecode(html);

        foreach (var line in html.Split('\n'))
        {
            var text = WhitespaceRegex.Replace(line, " ").Trim();
            if (string.IsNullOrWhiteSpace(text)) continue;

            // Detect sentinel-marked headings
            if (text.Length >= 4 && text[0] == '\x01' && text[2] == '\x02')
            {
                var level  = text[1] - '0';
                var htext  = text[3..].TrimEnd('\x03').Trim();
                if (!string.IsNullOrEmpty(htext))
                    yield return new Block
                    {
                        BlockKind = BlockType.Heading,
                        Level     = Math.Clamp(level, 1, 6),
                        Style     = $"Heading {level}",
                        Runs      = new() { new Run { Text = htext } },
                    };
            }
            else
            {
                yield return new Block
                {
                    BlockKind = BlockType.Paragraph,
                    Style     = "Normal",
                    Runs      = new() { new Run { Text = text } },
                };
            }
        }
    }

    // Void elements — must be self-closed in XML but are written as <br> in HTML 4 / CHM.
    private static readonly Regex VoidElementRegex = new(
        @"<(area|base|basefont|br|col|frame|hr|img|input|isindex|link|meta|param|embed|source|track|wbr)(\b[^>]*?)(?<!/)>",
        RegexOptions.IgnoreCase | RegexOptions.Compiled);

    // IE conditional comments are not valid XML — strip them.
    private static readonly Regex IeConditionalRegex = new(
        @"<!--\[if[^\]]*\]>.*?<!\[endif\]-->",
        RegexOptions.IgnoreCase | RegexOptions.Singleline | RegexOptions.Compiled);

    // XML / HTML processing instructions that conflict with XDocument parsing.
    private static readonly Regex XmlDeclRegex = new(
        @"<\?xml[^?]*\?>",
        RegexOptions.IgnoreCase | RegexOptions.Compiled);

    // HTML named entities (other than the 5 built into XML).
    private static readonly Regex NamedEntityRegex = new(
        @"&([A-Za-z][A-Za-z0-9]*);",
        RegexOptions.Compiled);

    /// <summary>
    /// Converts old / CHM-style HTML 4 into something XDocument can parse as XML.
    /// Handles: DOCTYPE, XML declarations, IE conditional comments, HTML named entities,
    /// and void elements that are not self-closed.
    /// </summary>
    private static string NormalizeHtml(string html)
    {
        // 1. Strip DOCTYPE declaration
        var idx = html.IndexOf("<!DOCTYPE", StringComparison.OrdinalIgnoreCase);
        if (idx >= 0) { var end = html.IndexOf('>', idx); if (end >= 0) html = html[(end + 1)..]; }

        // 2. Strip <?xml ...?> declarations (charset may differ from UTF-8 causing confusion)
        html = XmlDeclRegex.Replace(html, "");

        // 3. Strip IE conditional comments (<!--[if IE]>...<![endif]-->)
        html = IeConditionalRegex.Replace(html, "");

        // 4. Convert HTML named entities → numeric XML entities.
        //    XML only has 5 predefined named entities; everything else must be numeric.
        //    HttpUtility.HtmlDecode handles all 253 HTML4 named entities.
        html = NamedEntityRegex.Replace(html, m =>
        {
            var name = m.Groups[1].Value;
            if (name is "amp" or "lt" or "gt" or "quot" or "apos") return m.Value;
            var decoded = HttpUtility.HtmlDecode(m.Value);
            // If HttpUtility recognised it, emit numeric entity; otherwise leave as-is.
            return decoded != m.Value && decoded.Length > 0
                ? string.Concat(decoded.Select(c => $"&#x{(int)c:X4};"))
                : m.Value;
        });

        // 5. Self-close void HTML elements: <br> → <br/>  <img src="x"> → <img src="x"/>
        html = VoidElementRegex.Replace(html, m => m.Value[..^1] + "/>");

        return html;
    }
}
