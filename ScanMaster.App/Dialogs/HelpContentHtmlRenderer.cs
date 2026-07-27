using System;
using System.Linq;
using System.Net;
using System.Text;
using System.Windows;
using System.Windows.Documents;

namespace ScanMaster.App.Dialogs;

/// <summary>
/// Converts a help topic's existing <see cref="FlowDocument"/> (built by
/// HelpDialog's ~78 <c>Content_*()</c> methods, unchanged by this Phase 11
/// Step 1 port) into an HTML string for display in a WebView2 control.
///
/// Deliberately structural, not a content rewrite: every Content_*() method
/// only ever calls six shared helpers (TitleParagraph, SubheadingParagraph,
/// BodyParagraph, BoldBodyParagraph, MakeBulletList, MakeShortcutList), each
/// producing a small, fixed set of FlowDocument shapes: Paragraph with a
/// locally-set Bold/20pt (title) or Bold/16pt (subheading) style, plain
/// Paragraph, Paragraph with a leading Bold inline, and List with
/// MarkerStyle Disc or None. Recognising those shapes here means all 78
/// topics render as real HTML with zero risk of mistranscribing help text,
/// instead of manually porting every method to a markup format.
/// </summary>
internal static class HelpContentHtmlRenderer
{
    public static string RenderPage(string title, FlowDocument? body)
    {
        var sb = new StringBuilder();
        sb.Append("<h1>").Append(Escape(title)).Append("</h1>\n");
        if (body is not null) AppendBlocks(sb, body.Blocks);
        return WrapPage(title, sb.ToString());
    }

    private static void AppendBlocks(StringBuilder sb, BlockCollection blocks)
    {
        foreach (var block in blocks)
        {
            switch (block)
            {
                case Paragraph p:
                    AppendParagraph(sb, p);
                    break;
                case List list:
                    AppendList(sb, list);
                    break;
                default:
                    // No other block type is produced by any Content_*() helper today;
                    // fall back to plain text rather than silently dropping content.
                    sb.Append("<p>").Append(Escape(new TextRange(block.ContentStart, block.ContentEnd).Text)).Append("</p>\n");
                    break;
            }
        }
    }

    private static void AppendParagraph(StringBuilder sb, Paragraph p)
    {
        // TitleParagraph/SubheadingParagraph locally set FontWeight+FontSize;
        // ReadLocalValue (not the resolved .FontSize/.FontWeight getters) is
        // used so this doesn't depend on WPF property-inheritance behaving a
        // particular way for a FlowDocument that's never attached to a live
        // visual tree.
        bool isBold = p.ReadLocalValue(TextElement.FontWeightProperty) is FontWeight fw && fw == FontWeights.Bold;
        double? size = p.ReadLocalValue(TextElement.FontSizeProperty) as double?;

        string tag = (isBold, size) switch
        {
            (true, 20.0) => "h2", // page's own <h1> is the topic title; content titles nest under it
            (true, 16.0) => "h3",
            _ => "p",
        };

        sb.Append('<').Append(tag).Append('>');
        AppendInlines(sb, p.Inlines);
        sb.Append("</").Append(tag).Append(">\n");
    }

    private static void AppendInlines(StringBuilder sb, InlineCollection inlines)
    {
        foreach (var inline in inlines)
        {
            switch (inline)
            {
                case Bold b:
                    sb.Append("<strong>");
                    AppendInlines(sb, b.Inlines);
                    sb.Append("</strong>");
                    break;
                case Run r:
                    sb.Append(Escape(r.Text));
                    break;
                default:
                    sb.Append(Escape(new TextRange(inline.ContentStart, inline.ContentEnd).Text));
                    break;
            }
        }
    }

    private static void AppendList(StringBuilder sb, List list)
    {
        // MakeBulletList uses MarkerStyle.Disc; MakeShortcutList uses None
        // (each item is "**key** — description"). Both render as a real <ul>
        // -- NVDA announces "list, N items" identically either way, and the
        // shortcut list's bold key + em dash already reads naturally without
        // a <dl>/<dt>/<dd> structure.
        sb.Append("<ul>\n");
        foreach (var item in list.ListItems)
        {
            sb.Append("<li>");
            foreach (var block in item.Blocks)
            {
                if (block is Paragraph p) AppendInlines(sb, p.Inlines);
            }
            sb.Append("</li>\n");
        }
        sb.Append("</ul>\n");
    }

    private static string Escape(string text) => WebUtility.HtmlEncode(text);

    private static string WrapPage(string title, string bodyHtml) => $$"""
        <!DOCTYPE html>
        <html lang="en">
        <head>
        <meta charset="utf-8" />
        <title>{{Escape(title)}}</title>
        <style>
          :root { color-scheme: light dark; }
          body {
            font-family: "Segoe UI", sans-serif;
            font-size: 15px;
            line-height: 1.5;
            margin: 16px 20px 40px;
            color: CanvasText;
            background: Canvas;
          }
          h1 { font-size: 1.6em; margin: 0 0 0.6em; }
          h2 { font-size: 1.25em; margin: 1.2em 0 0.4em; }
          h3 { font-size: 1.05em; margin: 1em 0 0.3em; }
          p { margin: 0 0 0.8em; }
          ul { margin: 0 0 0.8em; padding-left: 1.4em; }
          li { margin: 0 0 0.3em; }
          strong { font-weight: 600; }
        </style>
        </head>
        <body>
        {{bodyHtml}}
        </body>
        </html>
        """;
}
