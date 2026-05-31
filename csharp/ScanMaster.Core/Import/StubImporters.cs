// Real implementations now in dedicated files — only ZipImporter remains as a stub.
// SmfImporter    → SmfImporter.cs
// DocxImporter   → DocxImporter.cs
// EpubImporter   → EpubImporter.cs
// RtfImporter    → RtfImporter.cs
// MarkdownImporter → MarkdownImporter.cs
// PdfImporter    → PdfImporter.cs
// PandocImporter → PandocImporter.cs

using System;
using System.IO;
using System.IO.Compression;
using ScanMaster.Core.Dom;
using ScanMaster.Core.Format;

namespace ScanMaster.Core.Import;

// -------------------------------------------------------------------------
// ZIP — inspect contents and delegate to the right importer
// -------------------------------------------------------------------------
public class ZipImporter : IImporter
{
    public Document Import(string path, ImportOptions? options = null, Action<int, int>? progress = null)
    {
        using var zip = ZipFile.OpenRead(path);

        // EPUB check: has META-INF/container.xml
        if (zip.GetEntry("META-INF/container.xml") is not null)
            return new EpubImporter().Import(path, options, progress);

        // SMDX check: has document.xml with our namespace
        if (zip.GetEntry("document.xml") is not null)
            return SmdxReader.ReadFile(path);

        // SMF check: has metadata.xml + pages/
        if (zip.GetEntry("metadata.xml") is not null)
            return new SmfImporter().Import(path, options, progress);

        // Fallback: try to find any supported file inside the ZIP
        foreach (var entry in zip.Entries)
        {
            var ext = Path.GetExtension(entry.FullName).ToLowerInvariant();
            if (ext is ".html" or ".htm")
            {
                using var sr = new System.IO.StreamReader(entry.Open());
                var html = sr.ReadToEnd();
                return HtmlImporter.ImportHtml(html, Path.GetFileNameWithoutExtension(path));
            }
        }

        throw new NotSupportedException(
            $"Cannot determine format of ZIP archive '{Path.GetFileName(path)}'.");
    }
}
