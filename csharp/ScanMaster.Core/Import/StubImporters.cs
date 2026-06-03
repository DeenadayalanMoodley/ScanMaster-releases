// Real implementations now in dedicated files — only ZipImporter remains as a stub.
// SmfImporter    → SmfImporter.cs
// DocxImporter   → DocxImporter.cs
// EpubImporter   → EpubImporter.cs
// RtfImporter    → RtfImporter.cs
// MarkdownImporter → MarkdownImporter.cs
// PdfImporter    → PdfImporter.cs
// PandocImporter → PandocImporter.cs

using System;
using System.Collections.Generic;
using System.IO;
using System.IO.Compression;
using System.Linq;
using ScanMaster.Core.Dom;
using ScanMaster.Core.Format;

namespace ScanMaster.Core.Import;

// -------------------------------------------------------------------------
// ZIP — handles self-describing ZIP formats (EPUB, SMDX, SMF).
// For generic ZIPs containing documents, call GetImportableEntries() and
// let the UI show a picker; extract the chosen entry and import it directly.
// -------------------------------------------------------------------------
public class ZipImporter : IImporter
{
    // All file extensions ImportDispatcher can handle
    public static readonly string[] SupportedExtensions =
    [
        ".smdx", ".smf", ".docx", ".doc", ".epub",
        ".rtf",  ".txt", ".html", ".htm", ".pdf",
        ".md",   ".odt", ".chm",
    ];

    /// <summary>
    /// Returns all entries inside the ZIP whose extension ImportDispatcher supports,
    /// sorted by path. Used by the UI to populate a picker.
    /// </summary>
    public static IReadOnlyList<string> GetImportableEntries(string zipPath)
    {
        using var zip = ZipFile.OpenRead(zipPath);
        return zip.Entries
            .Where(e => SupportedExtensions.Contains(
                Path.GetExtension(e.FullName).ToLowerInvariant()))
            .Select(e => e.FullName)
            .Order()
            .ToList()
            .AsReadOnly();
    }

    public Document Import(string path, ImportOptions? options = null, Action<int, int>? progress = null)
    {
        using var zip = ZipFile.OpenRead(path);

        // EPUB: has META-INF/container.xml
        if (zip.GetEntry("META-INF/container.xml") is not null)
            return new EpubImporter().Import(path, options, progress);

        // SMDX: has document.xml
        if (zip.GetEntry("document.xml") is not null)
            return SmdxReader.ReadFile(path);

        // SMF: has metadata.xml
        if (zip.GetEntry("metadata.xml") is not null)
            return new SmfImporter().Import(path, options, progress);

        throw new NotSupportedException(
            $"Cannot determine format of ZIP archive '{Path.GetFileName(path)}'.");
    }
}
