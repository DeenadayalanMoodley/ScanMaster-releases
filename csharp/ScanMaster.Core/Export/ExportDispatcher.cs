// Routes export calls to the right backend based on file extension.
// Mirrors scan_master/exporter.py's export_document() dispatcher.

using System;
using System.IO;
using ScanMaster.Core.Dom;
using ScanMaster.Core.Format;

namespace ScanMaster.Core.Export;

public static class ExportDispatcher
{
    public static void ExportFile(Document doc, string path, ExportOptions? options = null)
    {
        options ??= new ExportOptions();
        var ext = Path.GetExtension(path).ToLowerInvariant();
        switch (ext)
        {
            case ".smdx":            SmdxWriter.WriteFile(doc, path);                    break;
            case ".html": case ".htm": new HtmlExporter().Export(doc, path, options);   break;
            case ".txt":             new PlainTextExporter().Export(doc, path, options); break;
            case ".md":              new MarkdownExporter().Export(doc, path, options);  break;
            case ".docx":            new DocxExporter().Export(doc, path, options);      break;
            case ".epub":            new EpubExporter().Export(doc, path, options);      break;
            case ".rtf":             new StubExporter("RTF",  "off-screen RICHEDIT50W EM_STREAMOUT").Export(doc, path, options); break;
            case ".odt":             new StubExporter("ODT",  "Pandoc subprocess: pandoc input.smdx -t odt").Export(doc, path, options); break;
            case ".pdf":             new StubExporter("PDF",  "PdfSharpCore layout engine or Pandoc").Export(doc, path, options); break;
            default:                 throw new NotSupportedException($"Unsupported export format: '{ext}'");
        }
    }
}
