// Markdown importer using Markdig.
// Converts MD → HTML string, then delegates to HtmlImporter.

using System;
using System.IO;
using Markdig;
using ScanMaster.Core.Dom;

namespace ScanMaster.Core.Import;

public class MarkdownImporter : IImporter
{
    private static readonly MarkdownPipeline _pipeline =
        new MarkdownPipelineBuilder().UseAdvancedExtensions().Build();

    public Document Import(string path, ImportOptions? options = null, Action<int, int>? progress = null)
    {
        var md   = File.ReadAllText(path);
        var html = Markdown.ToHtml(md, _pipeline);
        return HtmlImporter.ImportHtml(html, Path.GetFileNameWithoutExtension(path));
    }

    /// <summary>Parses a Markdown string into a flat list of <see cref="Block"/> records
    /// for embedding into an existing page (e.g. an OCR'd scan with layout-preserve on).
    /// Returns an empty list on parse failure — never throws.</summary>
    public static System.Collections.Generic.List<Block> ParseToBlocks(string md)
    {
        if (string.IsNullOrWhiteSpace(md)) return new System.Collections.Generic.List<Block>();
        try
        {
            var html = Markdown.ToHtml(md, _pipeline);
            var doc  = HtmlImporter.ImportHtml(html);
            var blocks = new System.Collections.Generic.List<Block>();
            foreach (var p in doc.Pages)
                blocks.AddRange(p.Blocks);
            return blocks;
        }
        catch { return new System.Collections.Generic.List<Block>(); }
    }
}
