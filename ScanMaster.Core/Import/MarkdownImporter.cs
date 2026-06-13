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
}
