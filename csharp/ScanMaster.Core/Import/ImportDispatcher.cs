// Routes import calls to the right backend based on file extension.
// Mirrors scan_master/importer.py's import_file() dispatcher.

using System;
using System.IO;
using ScanMaster.Core.Dom;
using ScanMaster.Core.Format;

namespace ScanMaster.Core.Import;

public static class ImportDispatcher
{
    public static Document ImportFile(string path,
        ImportOptions? options = null,
        Action<int, int>? progress = null)
    {
        options ??= new ImportOptions();
        var ext = Path.GetExtension(path).ToLowerInvariant();
        return ext switch
        {
            ".smdx" => SmdxReader.ReadFile(path),
            ".smf"  => new SmfImporter().Import(path, options, progress),
            ".docx" => new DocxImporter().Import(path, options, progress),
            ".epub" => new EpubImporter().Import(path, options, progress),
            ".html" or ".htm" => new HtmlImporter().Import(path, options, progress),
            ".txt"  => new PlainTextImporter().Import(path, options, progress),
            ".rtf"  => new RtfImporter().Import(path, options, progress),
            ".md"   => new MarkdownImporter().Import(path, options, progress),
            ".odt"  => new PandocImporter("odt").Import(path, options, progress),
            ".doc"  => new PandocImporter("doc").Import(path, options, progress),
            ".chm"  => new PandocImporter("chm").Import(path, options, progress),
            ".pdf"  => new PdfImporter().Import(path, options, progress),
            ".zip"  => new ZipImporter().Import(path, options, progress),
            _       => throw new NotSupportedException($"Unsupported import format: '{ext}'"),
        };
    }
}
