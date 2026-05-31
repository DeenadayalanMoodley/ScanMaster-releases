// High-level document wrapper that owns a DOM Document, tracks dirty state,
// and provides a path-binding for save/load.  Mirrors scan_master/document.py.

using System;
using System.IO;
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
