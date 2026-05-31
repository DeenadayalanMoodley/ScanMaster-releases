// EPUB 2/3 importer using VersOne.Epub.
// Mirrors _import_epub() in scan_master/importer.py.
// Each spine item becomes one Page; XHTML content is parsed via HtmlImporter.

using System;
using System.Collections.Generic;
using System.IO;
using System.Text;
using VersOne.Epub;
using ScanMaster.Core.Dom;
using DomDoc  = ScanMaster.Core.Dom.Document;
using DomPage = ScanMaster.Core.Dom.Page;

namespace ScanMaster.Core.Import;

public class EpubImporter : IImporter
{
    public DomDoc Import(string path, ImportOptions? options = null, Action<int, int>? progress = null)
    {
        var book = EpubReader.ReadBook(path);

        var title  = book.Title  ?? Path.GetFileNameWithoutExtension(path);
        var author = string.Join(", ", book.AuthorList ?? new List<string>());

        var pages = new List<DomPage>();
        var spineItems = book.ReadingOrder;
        int total = spineItems.Count;

        for (int i = 0; i < total; i++)
        {
            progress?.Invoke(i + 1, total);
            var item = spineItems[i];

            // Each spine item is XHTML; delegate to HtmlImporter
            string xhtml;
            try { xhtml = item.Content ?? string.Empty; }
            catch { xhtml = string.Empty; }

            var pageDoc = HtmlImporter.ImportHtml(xhtml, title);
            var pageBlocks = pageDoc.Pages.Count > 0
                ? pageDoc.Pages[0].Blocks
                : new System.Collections.Generic.List<Block>();

            pages.Add(new DomPage
            {
                Number = i + 1,
                Blocks = pageBlocks,
            });
        }

        if (pages.Count == 0)
            pages.Add(new DomPage { Number = 1 });

        return new DomDoc
        {
            Metadata = new DocumentMetadata
            {
                Title  = title,
                Author = author,
            },
            Pages = pages,
        };
    }
}
