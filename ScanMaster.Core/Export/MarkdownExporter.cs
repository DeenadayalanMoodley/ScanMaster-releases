// Markdown exporter — converts ScanMaster DOM to CommonMark Markdown.

using System.IO;
using System.Text;
using ScanMaster.Core.Dom;

namespace ScanMaster.Core.Export;

public class MarkdownExporter : IExporter
{
    public void Export(Document doc, string path, ExportOptions? options = null)
    {
        var sb = new StringBuilder();

        // YAML front-matter
        if (!string.IsNullOrWhiteSpace(doc.Metadata.Title))
        {
            sb.AppendLine("---");
            sb.AppendLine($"title: \"{doc.Metadata.Title.Replace("\"", "\\\"")}\"");
            if (!string.IsNullOrWhiteSpace(doc.Metadata.Author))
                sb.AppendLine($"author: \"{doc.Metadata.Author.Replace("\"", "\\\"")}\"");
            sb.AppendLine("---");
            sb.AppendLine();
        }

        bool first = true;
        foreach (var page in doc.Pages)
        {
            if (!first) { sb.AppendLine(); sb.AppendLine("---"); sb.AppendLine(); }
            first = false;
            foreach (var block in page.Blocks)
                AppendBlock(sb, block);
        }

        File.WriteAllText(path, sb.ToString(), Encoding.UTF8);
    }

    private static void AppendBlock(StringBuilder sb, Block b)
    {
        switch (b.BlockKind)
        {
            case BlockType.Heading:
                sb.Append(new string('#', b.Level));
                sb.Append(' ');
                AppendInline(sb, b.Runs);
                sb.AppendLine();
                sb.AppendLine();
                break;

            case BlockType.Quote:
                sb.Append("> ");
                AppendInline(sb, b.Runs);
                sb.AppendLine();
                sb.AppendLine();
                break;

            case BlockType.Code:
                sb.AppendLine("```");
                foreach (var r in b.Runs) sb.Append(r.Text);
                sb.AppendLine();
                sb.AppendLine("```");
                sb.AppendLine();
                break;

            case BlockType.List:
                var bullet = b.IsOrdered ? "1." : "-";
                sb.Append($"{bullet} ");
                AppendInline(sb, b.Runs);
                sb.AppendLine();
                break;

            case BlockType.Break:
                sb.AppendLine();
                sb.AppendLine("---");
                sb.AppendLine();
                break;

            case BlockType.Table when b.TableRows is not null:
                AppendTable(sb, b);
                break;

            default:
                AppendInline(sb, b.Runs);
                sb.AppendLine();
                sb.AppendLine();
                break;
        }
    }

    private static void AppendInline(StringBuilder sb, System.Collections.Generic.List<Run> runs)
    {
        foreach (var r in runs)
        {
            var t = r.Text
                .Replace("\\", "\\\\")
                .Replace("`", "\\`")
                .Replace("*", "\\*")
                .Replace("_", "\\_");
            if (r.Bold && r.Italic) t = $"***{t}***";
            else if (r.Bold)        t = $"**{t}**";
            else if (r.Italic)      t = $"*{t}*";
            if (r.Strikethrough)    t = $"~~{t}~~";
            if (r.Superscript)      t = $"^{t}^";
            if (r.Subscript)        t = $"~{t}~";
            sb.Append(t);
        }
    }

    private static void AppendTable(StringBuilder sb, Block b)
    {
        if (b.TableRows is null || b.TableRows.Count == 0) return;
        int cols = b.TableRows[0].Count;

        // Header row (first data row) + separator
        AppendTableRow(sb, b.TableRows[0]);
        sb.Append('|');
        for (int c = 0; c < cols; c++) sb.Append(" --- |");
        sb.AppendLine();

        // Data rows
        for (int r = 1; r < b.TableRows.Count; r++)
            AppendTableRow(sb, b.TableRows[r]);

        sb.AppendLine();
    }

    private static void AppendTableRow(StringBuilder sb, System.Collections.Generic.List<System.Collections.Generic.List<Block>> cells)
    {
        sb.Append('|');
        foreach (var cell in cells)
        {
            var cellText = new StringBuilder();
            foreach (var cb in cell)
                AppendInline(cellText, cb.Runs);
            sb.Append(' ');
            sb.Append(cellText.ToString().Replace("|", "\\|").Replace("\n", " "));
            sb.Append(" |");
        }
        sb.AppendLine();
    }
}
