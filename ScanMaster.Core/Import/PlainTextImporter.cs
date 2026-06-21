using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using ScanMaster.Core.Dom;
using ScanMaster.Core.Logging;

namespace ScanMaster.Core.Import;

public class PlainTextImporter : IImporter
{
    public Document Import(string path, ImportOptions? options = null, Action<int, int>? progress = null)
    {
        options ??= new ImportOptions();
        var sw = Stopwatch.StartNew();
        var fi = new FileInfo(path);
        AppLogger.Info("Import", "PlainTextImporter: reading {0} ({1:N0} bytes)", fi.Name, fi.Length);

        var allLines = new List<string>();
        using (var reader = new StreamReader(path))
        {
            string? line;
            while ((line = reader.ReadLine()) is not null)
                allLines.Add(line);
        }

        AppLogger.Info("Import", "PlainTextImporter: {0:N0} lines read in {1}ms",
            allLines.Count, sw.ElapsedMilliseconds);

        int lpp = Math.Max(1, options.LinesPerPage);
        if (allLines.Count > 10_000 && lpp < 200)
            lpp = 200;

        int totalPages = (allLines.Count + lpp - 1) / lpp;
        var pages = new List<Page>(totalPages);

        for (int start = 0, pageNum = 1; start < allLines.Count; start += lpp, pageNum++)
        {
            int end = Math.Min(start + lpp, allLines.Count);
            var blocks = new List<Block>(end - start);
            for (int i = start; i < end; i++)
            {
                blocks.Add(new Block
                {
                    BlockKind = BlockType.Paragraph,
                    Style     = "Normal",
                    Runs      = new() { new Run { Text = allLines[i] } },
                });
            }
            pages.Add(new Page { Number = pageNum, Blocks = blocks });
            progress?.Invoke(pageNum, totalPages);
        }

        if (pages.Count == 0) pages.Add(new Page { Number = 1 });

        AppLogger.Info("Import", "PlainTextImporter: {0:N0} pages built in {1}ms (lpp={2})",
            pages.Count, sw.ElapsedMilliseconds, lpp);

        return new Document
        {
            Metadata = new DocumentMetadata
            {
                Title = Path.GetFileNameWithoutExtension(path),
            },
            Pages = pages,
        };
    }
}
