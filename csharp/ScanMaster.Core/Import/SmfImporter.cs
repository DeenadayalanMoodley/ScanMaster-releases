// Legacy .smf importer.
// .smf = ZIP archive containing pages/page_N.rtf + metadata.xml
// Mirrors _import_smf() in scan_master/importer.py.

using System;
using System.Collections.Generic;
using System.IO;
using System.IO.Compression;
using System.Text;
using System.Xml.Linq;
using ScanMaster.Core.Dom;

namespace ScanMaster.Core.Import;

public class SmfImporter : IImporter
{
    public Document Import(string path, ImportOptions? options = null, Action<int, int>? progress = null)
    {
        using var zip = ZipFile.OpenRead(path);
        var meta      = ReadMetadata(zip);

        // Find all page RTF files, sorted by page number
        var pageEntries = new SortedDictionary<int, ZipArchiveEntry>();
        foreach (var entry in zip.Entries)
        {
            if (entry.FullName.StartsWith("pages/", StringComparison.OrdinalIgnoreCase) &&
                entry.Name.EndsWith(".rtf", StringComparison.OrdinalIgnoreCase))
            {
                var name = Path.GetFileNameWithoutExtension(entry.Name);
                // Expect names like page_1, page_2, ...
                var idx = name.LastIndexOf('_');
                if (idx >= 0 && int.TryParse(name[(idx + 1)..], out var num))
                    pageEntries[num] = entry;
            }
        }

        var pages = new List<Page>();
        int total = pageEntries.Count;
        int i     = 0;

        foreach (var (pageNum, entry) in pageEntries)
        {
            progress?.Invoke(++i, total);
            string rtf;
            using (var sr = new StreamReader(entry.Open(), Encoding.Default))
                rtf = sr.ReadToEnd();

            // Delegate to RtfImporter for text extraction
            var rtfDoc    = RtfImporter.ImportRtf(rtf, string.Empty);
            var rtfBlocks = rtfDoc.Pages.Count > 0 ? rtfDoc.Pages[0].Blocks : new List<Block>();

            pages.Add(new Page { Number = pageNum, Blocks = rtfBlocks });
        }

        if (pages.Count == 0)
            pages.Add(new Page { Number = 1 });

        return new Document { Metadata = meta, Pages = pages };
    }

    private static DocumentMetadata ReadMetadata(ZipArchive zip)
    {
        var metaEntry = zip.GetEntry("metadata.xml");
        if (metaEntry is null) return new DocumentMetadata();

        try
        {
            using var stream = metaEntry.Open();
            var xdoc  = XDocument.Load(stream);
            var root  = xdoc.Root;
            if (root is null) return new DocumentMetadata();

            return new DocumentMetadata
            {
                Title    = root.Element("title")?.Value  ?? string.Empty,
                Author   = root.Element("author")?.Value ?? string.Empty,
                Subject  = root.Element("subject")?.Value ?? string.Empty,
                Keywords = root.Element("keywords")?.Value ?? string.Empty,
            };
        }
        catch { return new DocumentMetadata(); }
    }
}
