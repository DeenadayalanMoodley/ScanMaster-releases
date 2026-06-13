// Imports plain text files. Splits into pages every N lines.
// Mirrors _import_txt() in scan_master/importer.py.

using System;
using System.Collections.Generic;
using System.IO;
using ScanMaster.Core.Dom;

namespace ScanMaster.Core.Import;

public class PlainTextImporter : IImporter
{
    public Document Import(string path, ImportOptions? options = null, Action<int, int>? progress = null)
    {
        options ??= new ImportOptions();
        var lines = File.ReadAllLines(path);
        int lpp   = Math.Max(1, options.LinesPerPage);
        var pages = new List<Page>();

        for (int start = 0, pageNum = 1; start < lines.Length; start += lpp, pageNum++)
        {
            var blocks = new List<Block>();
            for (int i = start; i < Math.Min(start + lpp, lines.Length); i++)
            {
                blocks.Add(new Block
                {
                    BlockKind = BlockType.Paragraph,
                    Style     = "Normal",
                    Runs      = new() { new Run { Text = lines[i] } },
                });
            }
            pages.Add(new Page { Number = pageNum, Blocks = blocks });
            progress?.Invoke(pageNum, (lines.Length + lpp - 1) / lpp);
        }

        if (pages.Count == 0) pages.Add(new Page { Number = 1 });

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
