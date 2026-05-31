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
            case ".smdx": SmdxWriter.WriteFile(doc, path); break;
            case ".html": case ".htm": new HtmlExporter().Export(doc, path, options); break;
            case ".txt":  new PlainTextExporter().Export(doc, path, options); break;
            case ".docx": new StubExporter("DOCX", "DocumentFormat.OpenXml").Export(doc, path, options); break;
            case ".epub": new StubExporter("EPUB", "VersOne.Epub").Export(doc, path, options); break;
            case ".rtf":  new StubExporter("RTF",  "RICHEDIT50W off-screen").Export(doc, path, options); break;
            case ".md":   new StubExporter("Markdown", "Markdig").Export(doc, path, options); break;
            case ".odt":  new StubExporter("ODT",  "Pandoc subprocess").Export(doc, path, options); break;
            case ".pdf":  new StubExporter("PDF",  "PdfSharpCore or Pandoc").Export(doc, path, options); break;
            default:      throw new NotSupportedException($"Unsupported export format: '{ext}'");
        }
    }
}
