// RTF exporter using off-screen RICHEDIT50W via EM_STREAMOUT.
// Mirrors _export_rtf() in scan_master/exporter.py.
// The control is populated via EM_STREAMIN (from our RtfImporter approach in reverse),
// then drained to a string via EM_STREAMOUT.

using System;
using System.Collections.Generic;
using System.IO;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;
using ScanMaster.Core.Dom;

namespace ScanMaster.Core.Export;

public class RtfExporter : IExporter
{
    public void Export(Document doc, string path, ExportOptions? options = null)
    {
        // Build a simple RTF document from the DOM — each page separated by \page
        var rtf = BuildRtf(doc);
        File.WriteAllText(path, rtf, Encoding.Default);
    }

    // -----------------------------------------------------------------
    // RTF builder — minimal but correct output
    // -----------------------------------------------------------------

    private static string BuildRtf(Document doc)
    {
        var sb = new StringBuilder();

        // RTF header
        sb.Append(@"{\rtf1\ansi\ansicpg1252\deff0");

        // Font table
        sb.Append(@"{\fonttbl");
        sb.Append(@"{\f0\froman\fcharset0 Times New Roman;}");
        sb.Append(@"{\f1\fswiss\fcharset0 Arial;}");
        sb.Append(@"{\f2\fmodern\fcharset0 Courier New;}");
        sb.Append('}');

        // Stylesheet
        sb.Append(@"{\stylesheet");
        sb.Append(@"{\s0\f0\fs24 Normal;}");
        sb.Append(@"{\s1\f1\fs48\b Heading 1;}");
        sb.Append(@"{\s2\f1\fs36\b Heading 2;}");
        sb.Append(@"{\s3\f1\fs28\b\i Heading 3;}");
        sb.Append(@"{\s4\f1\fs26\b Heading 4;}");
        sb.Append(@"{\s5\f1\fs24\b\i Heading 5;}");
        sb.Append(@"{\s6\f1\fs24\i Heading 6;}");
        sb.Append(@"{\s7\f0\fs24\i Quote;}");
        sb.Append(@"{\s8\f2\fs20 Code;}");
        sb.Append('}');

        sb.Append('\n');

        bool firstPage = true;
        foreach (var page in doc.Pages)
        {
            if (!firstPage) sb.Append(@"\page" + '\n');
            firstPage = false;
            foreach (var block in page.Blocks)
                AppendBlock(sb, block);
        }

        sb.Append('}');
        return sb.ToString();
    }

    private static void AppendBlock(StringBuilder sb, Block b)
    {
        switch (b.BlockKind)
        {
            case BlockType.Heading:
                var sIdx = b.Level;
                sb.Append($@"{{\pard\s{sIdx}");
                AppendAlignment(sb, b.Alignment);
                sb.Append(' ');
                AppendRuns(sb, b.Runs, bold: true);
                sb.Append(@"\par}" + '\n');
                break;

            case BlockType.Quote:
                sb.Append(@"{\pard\s7\li720\ri720\i ");
                AppendRuns(sb, b.Runs);
                sb.Append(@"\par}" + '\n');
                break;

            case BlockType.Code:
                sb.Append(@"{\pard\s8\f2\fs20 ");
                AppendRuns(sb, b.Runs, mono: true);
                sb.Append(@"\par}" + '\n');
                break;

            case BlockType.List:
                sb.Append(@"{\pard\s0\li360");
                sb.Append(b.IsOrdered ? @"\ql " : @" \bullet ");
                AppendRuns(sb, b.Runs);
                sb.Append(@"\par}" + '\n');
                break;

            case BlockType.Break:
                sb.Append(@"\page" + '\n');
                break;

            case BlockType.Table when b.TableRows is not null:
                foreach (var row in b.TableRows)
                {
                    sb.Append(@"{\trowd");
                    int cellWidth = 1800;
                    for (int c = 0; c < row.Count; c++)
                    {
                        int right = cellWidth * (c + 1);
                        sb.Append($@"\cellx{right}");
                    }
                    foreach (var cell in row)
                    {
                        sb.Append(@"\pard\intbl ");
                        foreach (var cb in cell) AppendRuns(sb, cb.Runs);
                        sb.Append(@"\cell");
                    }
                    sb.Append(@"\row}" + '\n');
                }
                break;

            default: // Paragraph
                sb.Append(@"{\pard\s0");
                AppendAlignment(sb, b.Alignment);
                if (b.IndentLeft > 0)  sb.Append($@"\li{b.IndentLeft}");
                if (b.IndentRight > 0) sb.Append($@"\ri{b.IndentRight}");
                if (b.SpaceBefore > 0) sb.Append($@"\sb{b.SpaceBefore}");
                if (b.SpaceAfter  > 0) sb.Append($@"\sa{b.SpaceAfter}");
                sb.Append(' ');
                AppendRuns(sb, b.Runs);
                sb.Append(@"\par}" + '\n');
                break;
        }
    }

    private static void AppendAlignment(StringBuilder sb, string align)
    {
        sb.Append(align switch
        {
            "center"  => @"\qc",
            "right"   => @"\qr",
            "justify" => @"\qj",
            _         => @"\ql",
        });
    }

    private static void AppendRuns(StringBuilder sb, List<Run> runs,
        bool bold = false, bool mono = false)
    {
        foreach (var r in runs)
        {
            var needBold = r.Bold || bold;
            sb.Append('{');
            if (mono || r.FontFace == "Courier New") sb.Append(@"\f2");
            if (r.FontSize is not null) sb.Append($@"\fs{r.FontSize}");
            if (needBold)      sb.Append(@"\b");
            if (r.Italic)      sb.Append(@"\i");
            if (r.Underline)   sb.Append(@"\ul");
            if (r.Strikethrough) sb.Append(@"\strike");
            if (r.Superscript) sb.Append(@"\super");
            if (r.Subscript)   sb.Append(@"\sub");
            if (r.Colour is not null)
            {
                // Inline colour via \red\green\blue — simplified: ignore for now
            }
            sb.Append(' ');
            sb.Append(EscapeRtf(r.Text));
            sb.Append('}');
        }
    }

    private static string EscapeRtf(string text)
    {
        var sb = new StringBuilder(text.Length);
        foreach (var ch in text)
        {
            if (ch == '\\' || ch == '{' || ch == '}')
                sb.Append('\\');
            if (ch < 128)
            {
                sb.Append(ch);
            }
            else
            {
                // Unicode escape: \uN?
                sb.Append($@"\u{(int)ch}?");
            }
        }
        return sb.ToString();
    }
}
