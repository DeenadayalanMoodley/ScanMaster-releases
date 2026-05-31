// High-level document wrapper that owns a DOM Document, tracks dirty state,
// and provides a path-binding for save/load.  Mirrors scan_master/document.py.

using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using ScanMaster.Core.Dom;
using ScanMaster.Core.Format;

namespace ScanMaster.Core;

public class DocumentModel
{
    public Document Dom { get; private set; }
    public string?  FilePath { get; private set; }
    public bool     IsDirty  { get; private set; }
    public string   Title    => Dom.Metadata.Title.Length > 0 ? Dom.Metadata.Title : "Untitled";

    private static int _untitledSeq = 0;

    public DocumentModel()
    {
        Dom = new Document
        {
            Metadata = new DocumentMetadata
            {
                Title = $"Untitled {++_untitledSeq}",
                Lang  = "en",
            },
            Pages = new() { new Page { Number = 1 } },
        };
    }

    public DocumentModel(Document dom, string? filePath = null)
    {
        Dom      = dom;
        FilePath = filePath;
    }

    public void MarkDirty()  => IsDirty = true;
    public void MarkClean()  => IsDirty = false;

    public void ReplaceDocument(Document dom)
    {
        Dom     = dom;
        IsDirty = false;
    }

    // -----------------------------------------------------------------
    // Page management
    // -----------------------------------------------------------------

    private static Page BlankPage(int number) => new() { Number = number };

    private void ApplyPageOp(Func<List<Page>, List<Page>> op)
    {
        var pages = op(new List<Page>(Dom.Pages));
        // Renumber pages sequentially
        for (int i = 0; i < pages.Count; i++)
            pages[i] = pages[i] with { Number = i + 1 };
        Dom     = Dom with { Pages = pages };
        IsDirty = true;
    }

    public void AppendPage(Page page)
    {
        var pages = new List<Page>(Dom.Pages);
        pages.Add(page with { Number = pages.Count + 1 });
        Dom     = Dom with { Pages = pages };
        IsDirty = true;
    }

    public void InsertPageAfter(int index)
        => ApplyPageOp(pages =>
        {
            pages.Insert(Math.Min(index + 1, pages.Count), BlankPage(0));
            return pages;
        });

    public void InsertPageBefore(int index)
        => ApplyPageOp(pages =>
        {
            pages.Insert(Math.Max(0, index), BlankPage(0));
            return pages;
        });

    public void DeletePage(int index)
        => ApplyPageOp(pages =>
        {
            if (pages.Count <= 1) { pages[0] = BlankPage(1); return pages; }
            pages.RemoveAt(index);
            return pages;
        });

    public void CopyPage(int index)
        => ApplyPageOp(pages =>
        {
            var copy = pages[index] with { Number = 0 };
            pages.Insert(index + 1, copy);
            return pages;
        });

    public void MovePageUp(int index)
        => ApplyPageOp(pages =>
        {
            if (index <= 0) return pages;
            (pages[index - 1], pages[index]) = (pages[index], pages[index - 1]);
            return pages;
        });

    public void MovePageDown(int index)
        => ApplyPageOp(pages =>
        {
            if (index >= pages.Count - 1) return pages;
            (pages[index], pages[index + 1]) = (pages[index + 1], pages[index]);
            return pages;
        });

    public void ReorderPages(IEnumerable<int> newOrder)
        => ApplyPageOp(pages =>
        {
            var old = pages.ToList();
            return newOrder.Select(i => old[i]).ToList();
        });

    // -----------------------------------------------------------------
    // Save
    // -----------------------------------------------------------------

    public void Save(string path)
    {
        var ext = Path.GetExtension(path).ToLowerInvariant();
        if (ext == ".smdx")
        {
            // Update modified timestamp before saving
            var updated = Dom with
            {
                Metadata = Dom.Metadata with { ModifiedAt = DateTime.UtcNow },
            };
            SmdxWriter.WriteFile(updated, path);
            Dom      = updated;
            FilePath = path;
            IsDirty  = false;
        }
        else
        {
            throw new NotSupportedException($"Export format '{ext}' not yet implemented. Use File > Export As.");
        }
    }

    // -----------------------------------------------------------------
    // Load
    // -----------------------------------------------------------------

    public static DocumentModel Load(string path)
    {
        var ext = Path.GetExtension(path).ToLowerInvariant();
        Document dom = ext switch
        {
            ".smdx" => SmdxReader.ReadFile(path),
            _       => throw new NotSupportedException($"Import from '{ext}' not yet implemented."),
        };
        return new DocumentModel(dom, path);
    }
}
