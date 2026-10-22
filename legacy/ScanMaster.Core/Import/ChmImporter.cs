// CHM (Compiled HTML Help) importer.
// Strategy: decompile the CHM to a temp folder using Windows' built-in hh.exe,
// then parse the .hhc Table-of-Contents file to build the page list and TOC
// hierarchy, importing each HTML page through HtmlImporter — identical in
// treatment to the EPUB importer (spine items + nav structure).
//
// CHM is a Windows-only format; hh.exe ships with every Windows installation.

using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Linq;
using System.Text.RegularExpressions;
using ScanMaster.Core.Dom;
using DomDoc  = ScanMaster.Core.Dom.Document;
using DomPage = ScanMaster.Core.Dom.Page;

namespace ScanMaster.Core.Import;

public class ChmImporter : IImporter
{
    // hh.exe ships with every Windows installation
    private const string HhExePath = @"C:\Windows\hh.exe";

    public DomDoc Import(string path, ImportOptions? options = null, Action<int, int>? progress = null)
    {
        if (!File.Exists(HhExePath))
            throw new InvalidOperationException(
                "Windows Help viewer (hh.exe) was not found. " +
                "Ensure you are running Windows with Windows Help installed.");

        var tempDir = Path.Combine(Path.GetTempPath(), $"sm_chm_{Guid.NewGuid():N}");
        Directory.CreateDirectory(tempDir);
        try
        {
            DecompileChm(path, tempDir);
            return BuildDocument(path, tempDir, progress);
        }
        finally
        {
            // Clean up temp extraction regardless of success or failure
            try { Directory.Delete(tempDir, recursive: true); }
            catch { /* best-effort */ }
        }
    }

    // -------------------------------------------------------------------------
    // Decompile step — runs hh.exe -decompile <outDir> <chmFile>
    // -------------------------------------------------------------------------

    private static void DecompileChm(string chmPath, string outputDir)
    {
        // Files downloaded from the internet carry a Zone.Identifier alternate data
        // stream that Windows sets to "internet zone".  hh.exe checks this stream
        // and silently produces no output for blocked files.  Copying the file to
        // a temp path strips the ADS (File.Copy does not copy alternate streams),
        // unblocking the file for hh.exe without modifying the original.
        var tempChm = Path.Combine(Path.GetTempPath(), $"sm_{Guid.NewGuid():N}.chm");
        File.Copy(chmPath, tempChm, overwrite: true);
        try
        {
            RunHhDecompile(tempChm, outputDir);
        }
        finally
        {
            try { File.Delete(tempChm); } catch { /* best-effort */ }
        }
    }

    private static void RunHhDecompile(string chmPath, string outputDir)
    {
        // Use ArgumentList (not a combined string) so paths containing spaces are
        // passed correctly without manual quoting.
        // Ensure the output dir has no trailing backslash — some hh.exe versions
        // mishandle it when followed by a quoted argument.
        var psi = new ProcessStartInfo(HhExePath)
        {
            UseShellExecute       = false,
            CreateNoWindow        = true,
            RedirectStandardError = true,
        };
        psi.ArgumentList.Add("-decompile");
        psi.ArgumentList.Add(outputDir.TrimEnd(Path.DirectorySeparatorChar,
                                               Path.AltDirectorySeparatorChar));
        psi.ArgumentList.Add(chmPath);

        using var proc = Process.Start(psi)
            ?? throw new InvalidOperationException("Could not start hh.exe");

        // Read stderr asynchronously before WaitForExit to avoid deadlock
        var stderrTask = proc.StandardError.ReadToEndAsync();
        bool exited    = proc.WaitForExit(30_000);   // 30 s should be ample

        if (!exited)
        {
            try { proc.Kill(entireProcessTree: true); } catch { /* best-effort */ }
            throw new TimeoutException("CHM decompile timed out after 30 seconds.");
        }

        // hh.exe sometimes returns a non-zero exit code even on full success,
        // so we only fail if no files appeared in the output directory.
        if (!Directory.GetFiles(outputDir).Any())
        {
            var stderr = stderrTask.GetAwaiter().GetResult();
            throw new InvalidOperationException(
                $"CHM decompile produced no output files. " +
                $"Try right-clicking the file → Properties → Unblock if it was downloaded " +
                $"from the internet.\nhh.exe stderr: {stderr}");
        }
    }

    // -------------------------------------------------------------------------
    // Document builder
    // -------------------------------------------------------------------------

    private static DomDoc BuildDocument(string chmPath, string tempDir,
        Action<int, int>? progress)
    {
        var title = Path.GetFileNameWithoutExtension(chmPath);

        // Find the .hhc TOC file (there is usually exactly one)
        var hhcFile = Directory.GetFiles(tempDir, "*.hhc", SearchOption.AllDirectories)
                               .FirstOrDefault();

        // Collect ordered (title, htmlPath, level) from TOC or fallback
        List<TocPageEntry> tocEntries;
        if (hhcFile is not null)
            tocEntries = ParseHhc(hhcFile, tempDir);
        else
            tocEntries = FallbackHtmlList(tempDir);

        // Deduplicate HTML files while preserving TOC order.
        // Multiple TOC entries can reference the same file with different anchors.
        var fileToPageIndex = new Dictionary<string, int>(StringComparer.OrdinalIgnoreCase);
        var pages = new List<DomPage>();
        var total = tocEntries.Count;

        foreach (var e in tocEntries)
        {
            if (string.IsNullOrEmpty(e.FilePath)) continue;
            if (!fileToPageIndex.ContainsKey(e.FilePath))
            {
                progress?.Invoke(pages.Count + 1, Math.Max(total, 1));
                var pageBlocks = ImportHtmlPage(e.FilePath, title);
                if (pageBlocks.Count == 0) continue;

                if (pages.Count > 0)
                    pages[^1].Blocks.Add(new Block { BlockKind = BlockType.Break });

                var pageIndex = pages.Count;
                pages.Add(new DomPage { Number = pageIndex + 1, Blocks = pageBlocks });
                fileToPageIndex[e.FilePath] = pageIndex;
            }
        }

        if (pages.Count == 0)
            pages.Add(new DomPage { Number = 1 });

        // Build TocEntry hierarchy from the flat tocEntries list (which carries level info)
        var toc = BuildTocHierarchy(tocEntries, fileToPageIndex);

        return new DomDoc
        {
            Metadata        = new DocumentMetadata { Title = title },
            Pages           = pages,
            TableOfContents = toc.Count > 0 ? toc : null,
        };
    }

    private static List<Block> ImportHtmlPage(string htmlPath, string title)
    {
        try
        {
            var html = File.ReadAllText(htmlPath, System.Text.Encoding.UTF8);
            var doc  = HtmlImporter.ImportHtml(html, title);
            return doc.Pages.Count > 0 ? doc.Pages[0].Blocks : new List<Block>();
        }
        catch { return new List<Block>(); }
    }

    // -------------------------------------------------------------------------
    // .hhc TOC parser
    // -------------------------------------------------------------------------

    // Represents one entry in the raw linear parse of the .hhc file
    private sealed class TocPageEntry
    {
        public string  Title    { get; init; } = string.Empty;
        public string  FilePath { get; init; } = string.Empty;   // absolute temp-dir path
        public string? Anchor   { get; init; }                   // #fragment if any
        public int     Level    { get; init; } = 1;
    }

    /// <summary>
    /// Parses a CHM .hhc file and returns a flat list of TOC entries in document order.
    /// Level is derived from UL nesting depth.
    /// </summary>
    private static List<TocPageEntry> ParseHhc(string hhcPath, string tempDir)
    {
        string content;
        try   { content = File.ReadAllText(hhcPath, System.Text.Encoding.Default); }
        catch { return new List<TocPageEntry>(); }

        var result = new List<TocPageEntry>();
        int depth  = 0;   // current UL nesting level (1-based when inside first UL)

        // Tokenise: find all <UL>, </UL>, and <OBJECT...>…</OBJECT> blocks
        // Use a simple forward scan rather than full XML parsing (hhc is not valid XML)
        int pos = 0;
        while (pos < content.Length)
        {
            int next = content.IndexOf('<', pos);
            if (next < 0) break;

            // Read the tag name (case-insensitive)
            int tagEnd = content.IndexOfAny(new[] { '>', ' ', '\r', '\n', '\t' }, next + 1);
            if (tagEnd < 0) break;
            var tag = content[(next + 1)..tagEnd].Trim().ToUpperInvariant();

            if (tag == "UL")
            {
                depth++;
                pos = tagEnd + 1;
                continue;
            }
            if (tag == "/UL")
            {
                if (depth > 0) depth--;
                pos = tagEnd + 1;
                continue;
            }

            // <OBJECT type="text/sitemap">…</OBJECT>
            if (tag.StartsWith("OBJECT", StringComparison.Ordinal))
            {
                // Find the closing </OBJECT>
                int closeTag = content.IndexOf("</OBJECT>", next, StringComparison.OrdinalIgnoreCase);
                if (closeTag < 0) { pos = next + 1; continue; }

                var block = content[next..(closeTag + 9)];
                var entry = ParseObjectBlock(block, depth, tempDir);
                if (entry is not null) result.Add(entry);

                pos = closeTag + 9;
                continue;
            }

            pos = tagEnd + 1;
        }

        return result;
    }

    private static readonly Regex ParamRegex = new(
        @"<param\s+name=""(?<name>[^""]+)""\s+value=""(?<value>[^""]*)""\s*/?>",
        RegexOptions.IgnoreCase | RegexOptions.Compiled);

    private static TocPageEntry? ParseObjectBlock(string block, int depth, string tempDir)
    {
        string? name  = null;
        string? local = null;

        foreach (Match m in ParamRegex.Matches(block))
        {
            var pName  = m.Groups["name"].Value.Trim();
            var pValue = m.Groups["value"].Value.Trim();
            if (pName.Equals("Name",  StringComparison.OrdinalIgnoreCase)) name  = pValue;
            if (pName.Equals("Local", StringComparison.OrdinalIgnoreCase)) local = pValue;
        }

        if (string.IsNullOrEmpty(name) || string.IsNullOrEmpty(local))
            return null;

        // Split anchor from the file reference (e.g. "page.htm#section1")
        string fileRef;
        string? anchor = null;
        var hashIdx = local.IndexOf('#');
        if (hashIdx >= 0)
        {
            fileRef = local[..hashIdx];
            anchor  = local[(hashIdx + 1)..];
        }
        else
        {
            fileRef = local;
        }

        // Resolve the file path within the extraction directory
        var fullPath = ResolveHtmlPath(fileRef, tempDir);

        return new TocPageEntry
        {
            Title    = name,
            FilePath = fullPath ?? string.Empty,
            Anchor   = string.IsNullOrEmpty(anchor) ? null : anchor,
            Level    = Math.Max(1, depth),
        };
    }

    /// <summary>
    /// Tries to locate the extracted HTML file for a given href.
    /// CHM hrefs may start with '/' or contain backslashes; we normalise and
    /// search in the temp directory.
    /// </summary>
    private static string? ResolveHtmlPath(string href, string tempDir)
    {
        if (string.IsNullOrEmpty(href)) return null;

        // Normalise separators and strip leading '/'
        var rel = href.Replace('/', Path.DirectorySeparatorChar)
                      .TrimStart(Path.DirectorySeparatorChar);

        // Direct relative path — guard against Zip-Slip ('..' segments that would
        // resolve outside tempDir into the rest of the filesystem).
        var direct = Path.GetFullPath(Path.Combine(tempDir, rel));
        if (IsUnder(tempDir, direct) && File.Exists(direct)) return direct;

        // Search by filename only (some CHMs use absolute paths in hrefs)
        var fileName = Path.GetFileName(rel);
        var found    = Directory.GetFiles(tempDir, fileName, SearchOption.AllDirectories)
                                .FirstOrDefault();
        return found;
    }

    // True when fullPath is the root directory or lives inside it. Used to reject
    // archive hrefs that try to escape the extraction directory via '..'.
    private static bool IsUnder(string root, string fullPath)
    {
        var rootFull = Path.GetFullPath(root)
                           .TrimEnd(Path.DirectorySeparatorChar) + Path.DirectorySeparatorChar;
        return fullPath.StartsWith(rootFull, StringComparison.OrdinalIgnoreCase);
    }

    // -------------------------------------------------------------------------
    // Fallback — no .hhc found, import all HTML files alphabetically
    // -------------------------------------------------------------------------

    private static List<TocPageEntry> FallbackHtmlList(string tempDir)
        => Directory.GetFiles(tempDir, "*.htm*", SearchOption.AllDirectories)
                    .OrderBy(f => f, StringComparer.OrdinalIgnoreCase)
                    .Select((f, _) => new TocPageEntry
                    {
                        Title    = Path.GetFileNameWithoutExtension(f),
                        FilePath = f,
                        Level    = 1,
                    })
                    .ToList();

    // -------------------------------------------------------------------------
    // Build TocEntry hierarchy from the flat list
    // -------------------------------------------------------------------------

    // Mutable helper so we can attach children before sealing into TocEntry
    private sealed class MutableToc
    {
        public string             Title       { get; init; } = string.Empty;
        public int                Level       { get; init; } = 1;
        public int                PageIndex   { get; init; }
        public string?            HeadingText { get; init; }
        public List<MutableToc>   Children    { get; }       = new();

        public TocEntry ToTocEntry() =>
            new(Title, Level, PageIndex, HeadingText,
                Children.Count > 0
                    ? Children.Select(c => c.ToTocEntry()).ToList()
                    : null);
    }

    private static IReadOnlyList<TocEntry> BuildTocHierarchy(
        List<TocPageEntry>      entries,
        Dictionary<string, int> fileToPageIndex)
    {
        var roots = new List<MutableToc>();
        // Stack of (level, node) for ancestors of the current entry
        var stack = new List<(int Level, MutableToc Node)>();

        foreach (var e in entries)
        {
            if (string.IsNullOrEmpty(e.FilePath)) continue;
            if (!fileToPageIndex.TryGetValue(e.FilePath, out var pageIdx)) continue;

            var node = new MutableToc
            {
                Title       = e.Title,
                Level       = e.Level,
                PageIndex   = pageIdx,
                HeadingText = !string.IsNullOrEmpty(e.Anchor) ? e.Anchor : e.Title,
            };

            // Pop stack until we find a parent with a strictly lower level
            while (stack.Count > 0 && stack[^1].Level >= e.Level)
                stack.RemoveAt(stack.Count - 1);

            if (stack.Count == 0)
                roots.Add(node);
            else
                stack[^1].Node.Children.Add(node);

            stack.Add((e.Level, node));
        }

        return roots.Select(r => r.ToTocEntry()).ToList();
    }
}
