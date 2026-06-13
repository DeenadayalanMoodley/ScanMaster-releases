// Exports a Document to a single HTML5 file.
// Mirrors _export_html() in scan_master/exporter.py.

using System.IO;
using System.Text;
using ScanMaster.Core.Dom;

namespace ScanMaster.Core.Export;

public class HtmlExporter : IExporter
{
    public void Export(Document doc, string path, ExportOptions? options = null)
    {
        var sb = new StringBuilder();
        sb.AppendLine("<!DOCTYPE html>");
        sb.AppendLine("<html lang=\"" + EscAtt(doc.Metadata.Lang) + "\">");
        sb.AppendLine("<head>");
        sb.AppendLine("<meta charset=\"UTF-8\" />");
        sb.AppendLine("<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\" />");
        sb.AppendLine($"<title>{Esc(doc.Metadata.Title)}</title>");
        sb.AppendLine("<style>");
        sb.AppendLine(CssStyles(doc.Styles));
        sb.AppendLine("</style>");
        sb.AppendLine("</head><body>");

        foreach (var page in doc.Pages)
        {
            sb.AppendLine("<!-- page -->");
            foreach (var block in page.Blocks)
                AppendBlock(sb, block);
        }

        sb.AppendLine("</body></html>");
        File.WriteAllText(path, sb.ToString(), Encoding.UTF8);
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
                sb.AppendLine("<hr />");
                break;
            case BlockType.Table when b.TableRows is not null:
                sb.AppendLine("<table border=\"1\">");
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
            default: // Paragraph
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

    private static void AppendRuns(StringBuilder sb, System.Collections.Generic.List<Run> runs)
    {
        foreach (var r in runs)
        {
            var t = Esc(r.Text);
            if (r.Bold)        t = $"<strong>{t}</strong>";
            if (r.Italic)      t = $"<em>{t}</em>";
            if (r.Underline)   t = $"<u>{t}</u>";
            if (r.Strikethrough) t = $"<s>{t}</s>";
            if (r.Superscript) t = $"<sup>{t}</sup>";
            if (r.Subscript)   t = $"<sub>{t}</sub>";
            if (r.Colour is not null)
                t = $"<span style=\"color:{EscAtt(r.Colour)}\">{t}</span>";
            sb.Append(t);
        }
    }

    private static string CssStyles(System.Collections.Generic.Dictionary<string, Style> styles)
    {
        var sb = new StringBuilder();
        sb.AppendLine("body { font-family: 'Times New Roman', serif; font-size: 12pt; margin: 2em; }");
        foreach (var s in styles.Values)
        {
            if (s.Name.StartsWith("Heading ") && int.TryParse(s.Name[8..], out var lvl))
            {
                var size = s.FontSize is not null ? $"font-size:{s.FontSize.Value / 2.0}pt;" : "";
                var face = s.FontFace is not null ? $"font-family:'{s.FontFace}';" : "";
                var bold = s.Bold == true ? "font-weight:bold;" : "";
                var ital = s.Italic == true ? "font-style:italic;" : "";
                sb.AppendLine($"h{lvl} {{ {face}{size}{bold}{ital} }}");
            }
        }
        sb.AppendLine("blockquote { font-style:italic; margin-left:2em; color:#555; }");
        sb.AppendLine("pre { background:#f4f4f4; padding:8px; }");
        return sb.ToString();
    }

    private static string Esc(string s) => System.Web.HttpUtility.HtmlEncode(s);
    private static string EscAtt(string s) => System.Web.HttpUtility.HtmlAttributeEncode(s);
}
