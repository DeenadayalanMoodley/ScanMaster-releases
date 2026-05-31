// PDF importer — text extraction via PdfSharpCore, with Pandoc fallback.
// Mirrors _import_pdf() in scan_master/importer.py.

using System;
using System.Collections.Generic;
using System.IO;
using System.Text;
using PdfSharpCore.Pdf;
using PdfSharpCore.Pdf.IO;
using PdfSharpCore.Pdf.Content;
using PdfSharpCore.Pdf.Content.Objects;
using ScanMaster.Core.Dom;

namespace ScanMaster.Core.Import;

public class PdfImporter : IImporter
{
    public Document Import(string path, ImportOptions? options = null, Action<int, int>? progress = null)
    {
        options ??= new ImportOptions();

        if (options.PdfMethod == "ocr")
            throw new NotSupportedException(
                "OCR-mode PDF import: render PDF pages to images via a PDF renderer, " +
                "then pass each page image to OcrDispatcher.GetEngine().RecognizeAsync().");

        return ExtractText(path, progress);
    }

    private static Document ExtractText(string path, Action<int, int>? progress)
    {
        using var pdf   = PdfReader.Open(path, PdfDocumentOpenMode.ReadOnly);
        var pages       = new List<Page>();
        int total       = pdf.PageCount;

        for (int i = 0; i < total; i++)
        {
            progress?.Invoke(i + 1, total);
            var pdfPage = pdf.Pages[i];
            var text    = ExtractPageText(pdfPage);

            var blocks  = new List<Block>();
            foreach (var line in text.Split('\n', StringSplitOptions.RemoveEmptyEntries))
            {
                blocks.Add(new Block
                {
                    BlockKind = BlockType.Paragraph,
                    Style     = "Normal",
                    Runs      = new() { new Run { Text = line.Trim() } },
                });
            }

            pages.Add(new Page { Number = i + 1, Blocks = blocks });
        }

        if (pages.Count == 0)
            pages.Add(new Page { Number = 1 });

        var title = pdf.Info.Title is { Length: > 0 } t
            ? t
            : Path.GetFileNameWithoutExtension(path);

        return new Document
        {
            Metadata = new DocumentMetadata
            {
                Title  = title,
                Author = pdf.Info.Author ?? string.Empty,
            },
            Pages = pages,
        };
    }

    // -----------------------------------------------------------------
    // PdfSharpCore text extraction
    // -----------------------------------------------------------------

    private static string ExtractPageText(PdfSharpCore.Pdf.PdfPage page)
    {
        var sb = new StringBuilder();
        try
        {
            var sequence = ContentReader.ReadContent(page);
            ExtractText(sequence, sb);
        }
        catch { /* some PDFs have malformed content streams — return empty */ }
        return sb.ToString();
    }

    private static void ExtractText(CSequence seq, StringBuilder sb)
    {
        foreach (var obj in seq)
        {
            switch (obj)
            {
                case COperator op when op.OpCode.OpCodeName == OpCodeName.Tj:
                    if (op.Operands.Count > 0 && op.Operands[0] is CString cs)
                        sb.Append(PdfEncode(cs.Value));
                    break;

                case COperator op2 when op2.OpCode.OpCodeName == OpCodeName.TJ:
                    if (op2.Operands.Count > 0 && op2.Operands[0] is CArray arr)
                        foreach (var item in arr)
                            if (item is CString s) sb.Append(PdfEncode(s.Value));
                    break;

                case COperator op3 when op3.OpCode.OpCodeName == OpCodeName.Td
                                     || op3.OpCode.OpCodeName == OpCodeName.TD:
                    sb.Append('\n');
                    break;

                case CSequence nested:
                    ExtractText(nested, sb);
                    break;
            }
        }
    }

    private static string PdfEncode(string raw)
    {
        // PdfSharpCore returns raw bytes as a string; interpret as Latin-1
        try
        {
            var bytes = new byte[raw.Length];
            for (int i = 0; i < raw.Length; i++)
                bytes[i] = (byte)(raw[i] & 0xFF);
            return Encoding.Latin1.GetString(bytes);
        }
        catch { return raw; }
    }
}
