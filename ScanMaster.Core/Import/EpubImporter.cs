// EPUB 2/3 importer using VersOne.Epub.
// Each spine item becomes one Page; XHTML content is parsed via HtmlImporter.
// The EPUB3 navigation document (manifest item with property NAV) is excluded
// from the reading order — it is a navigation aid, not reading content, and
// causes headings to appear twice when the nav <h1> matches the first chapter.
//
// The Navigation View is populated from:
//   EPUB3 — book.Navigation.NavItems (the nav document)
//   EPUB2 — book.Schema.Epub2Ncx.NavMap (the NCX file)
// If neither is available the Navigation panel falls back to scanning headings.

using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Linq;
using VersOne.Epub;
using VersOne.Epub.Schema;
using ScanMaster.Core.Dom;
using ScanMaster.Core.Logging;
using DomDoc  = ScanMaster.Core.Dom.Document;
using DomPage = ScanMaster.Core.Dom.Page;

namespace ScanMaster.Core.Import;

public class EpubImporter : IImporter
{
    private const int MaxBlocksPerPage = 200;

    public DomDoc Import(string path, ImportOptions? options = null, Action<int, int>? progress = null)
    {
        var sw = Stopwatch.StartNew();
        var fi = new FileInfo(path);
        AppLogger.Info("Import", "EpubImporter: reading {0} ({1:N0} bytes)", fi.Name, fi.Length);

        // RELAXED tolerates the common real-world EPUB non-compliance cases
        // (e.g. an EPUB 2 cover <meta> referencing a manifest item ID that
        // doesn't actually exist) that the library's default STRICT mode
        // throws on -- confirmed via a real crash report ("Incorrect EPUB
        // manifest: item with ID = ... referenced in EPUB 2 cover metadata
        // is missing.") opening an otherwise-normal EPUB file.
        var book = EpubReader.ReadBook(path, VersOne.Epub.Options.EpubReaderOptionsPreset.RELAXED);
        AppLogger.Info("Import", "EpubImporter: EpubReader.ReadBook completed in {0}ms", sw.ElapsedMilliseconds);

        var title  = book.Title  ?? Path.GetFileNameWithoutExtension(path);
        var author = string.Join(", ", book.AuthorList ?? new List<string>());

        var navHrefs = GetNavDocumentHrefs(book);

        var imageData  = new Dictionary<string, byte[]>(StringComparer.Ordinal);
        var byBasename = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase);
        try
        {
            foreach (var imgFile in book.Content.Images.Local)
            {
                if (imgFile.Content is not { Length: > 0 }) continue;
                imageData[imgFile.Key] = imgFile.Content;
                byBasename[Path.GetFileName(imgFile.Key)] = imgFile.Key;
            }
        }
        catch { /* non-critical */ }

        var pages      = new List<DomPage>();
        var spineItems = book.ReadingOrder;
        int total      = spineItems.Count;
        int totalBlocks = 0;

        var spinePageMap = new Dictionary<string, int>(StringComparer.OrdinalIgnoreCase);

        for (int i = 0; i < total; i++)
        {
            progress?.Invoke(i + 1, total);
            var item = spineItems[i];

            if (navHrefs.Contains(NormKey(item.FilePath)))
                continue;

            string xhtml;
            try { xhtml = item.Content ?? string.Empty; }
            catch { xhtml = string.Empty; }

            var spSw = Stopwatch.StartNew();
            var pageDoc    = HtmlImporter.ImportHtml(xhtml, title);
            var pageBlocks = pageDoc.Pages.Count > 0
                ? pageDoc.Pages[0].Blocks
                : new List<Block>();

            if (pageBlocks.Count == 0) continue;

            AppLogger.Debug("Import", "EpubImporter: spine {0}/{1} ({2}) — {3} blocks in {4}ms",
                i + 1, total, NormKey(item.FilePath), pageBlocks.Count, spSw.ElapsedMilliseconds);
            totalBlocks += pageBlocks.Count;

            for (int j = 0; j < pageBlocks.Count; j++)
            {
                if (pageBlocks[j].BlockKind != BlockType.Image) continue;
                var resolved = ResolveImageKey(pageBlocks[j].ImagePath, byBasename);
                if (resolved is not null)
                    pageBlocks[j] = pageBlocks[j] with { ImagePath = resolved };
            }

            if (pages.Count > 0)
                pages[^1].Blocks.Add(new Block { BlockKind = BlockType.Break });

            var pageIndex = pages.Count;
            spinePageMap[NormKey(item.FilePath)] = pageIndex;

            if (pageBlocks.Count <= MaxBlocksPerPage)
            {
                pages.Add(new DomPage
                {
                    Number = pageIndex + 1,
                    Blocks = pageBlocks,
                });
            }
            else
            {
                // Split oversized spine items into sub-pages to keep the
                // FlowDocument renderer responsive.
                for (int start = 0; start < pageBlocks.Count; start += MaxBlocksPerPage)
                {
                    int end = Math.Min(start + MaxBlocksPerPage, pageBlocks.Count);
                    var subBlocks = pageBlocks.GetRange(start, end - start);
                    pages.Add(new DomPage
                    {
                        Number = pages.Count + 1,
                        Blocks = subBlocks,
                    });
                }
                AppLogger.Info("Import", "EpubImporter: spine {0} split into {1} sub-pages ({2} blocks)",
                    i + 1, (pageBlocks.Count + MaxBlocksPerPage - 1) / MaxBlocksPerPage, pageBlocks.Count);
            }
        }

        if (pages.Count == 0)
            pages.Add(new DomPage { Number = 1 });

        var toc = ExtractEpubToc(book, spinePageMap);

        AppLogger.Info("Import", "EpubImporter: {0} pages, {1:N0} total blocks in {2}ms",
            pages.Count, totalBlocks, sw.ElapsedMilliseconds);

        return new DomDoc
        {
            Metadata        = new DocumentMetadata { Title = title, Author = author },
            Pages           = pages,
            ImageData       = imageData,
            TableOfContents = toc.Count > 0 ? toc : null,
        };
    }

    // Maps an <img src> (possibly a relative path with query/fragment) to an
    // embedded image key by matching on basename. Returns null if no match.
    private static string? ResolveImageKey(string? src, Dictionary<string, string> byBasename)
    {
        if (string.IsNullOrEmpty(src)) return null;
        var clean    = src.Split('#')[0].Split('?')[0];
        var basename = Path.GetFileName(clean);
        return byBasename.TryGetValue(basename, out var key) ? key : null;
    }

    // -------------------------------------------------------------------------
    // TOC extraction
    // -------------------------------------------------------------------------

    /// <summary>
    /// Extracts the EPUB navigation hierarchy into <see cref="TocEntry"/> objects.
    /// Tries EPUB3 nav first (book.Navigation), then EPUB2 NCX (book.Schema.Epub2Ncx).
    /// Returns an empty list on failure — the Navigation panel falls back to heading scan.
    /// </summary>
    private static IReadOnlyList<TocEntry> ExtractEpubToc(
        EpubBook book, Dictionary<string, int> spinePageMap)
    {
        try
        {
            // EPUB3 — book.Navigation is List<EpubNavigationItem> directly
            var navItems = book.Navigation;
            if (navItems is { Count: > 0 })
                return BuildTocFromNavItems(navItems, spinePageMap, 1);

            // EPUB2 — book.Schema.Epub2Ncx.NavMap.Items
            var ncxPoints = book.Schema?.Epub2Ncx?.NavMap?.Items;
            if (ncxPoints is { Count: > 0 })
                return BuildTocFromNcxPoints(ncxPoints, spinePageMap, 1);
        }
        catch { /* non-critical — fall back to heading scan */ }

        return Array.Empty<TocEntry>();
    }

    // EPUB3 nav items → TocEntry list (recursive).
    // EpubNavigationItem has: Title, Link (ContentFilePath + Anchor), NestedItems.
    private static IReadOnlyList<TocEntry> BuildTocFromNavItems(
        IEnumerable<EpubNavigationItem> items,
        Dictionary<string, int>         spinePageMap,
        int                             level)
    {
        var result = new List<TocEntry>();
        foreach (var item in items)
        {
            var t = item.Title ?? string.Empty;
            if (string.IsNullOrWhiteSpace(t)) continue;

            // Link.ContentFilePath is the bare file path; Link.Anchor is the #fragment
            var filePath = NormKey(item.Link?.ContentFilePath);
            var anchor   = item.Link?.Anchor;                        // may be null
            spinePageMap.TryGetValue(filePath, out var pageIndex);   // 0 if not found

            var headingText = !string.IsNullOrEmpty(anchor) ? anchor : t;

            IReadOnlyList<TocEntry>? children = null;
            if (item.NestedItems is { Count: > 0 })
                children = BuildTocFromNavItems(item.NestedItems, spinePageMap, level + 1);

            result.Add(new TocEntry(t, level, pageIndex, headingText, children));
        }
        return result;
    }

    // EPUB2 NCX navigation points → TocEntry list (recursive).
    // Epub2NcxNavigationPoint has: NavigationLabels, Content.Source, ChildNavigationPoints.
    private static IReadOnlyList<TocEntry> BuildTocFromNcxPoints(
        IEnumerable<Epub2NcxNavigationPoint> points,
        Dictionary<string, int>              spinePageMap,
        int                                  level)
    {
        var result = new List<TocEntry>();
        foreach (var pt in points)
        {
            var t = pt.NavigationLabels?.FirstOrDefault()?.Text ?? string.Empty;
            if (string.IsNullOrWhiteSpace(t)) continue;

            // Content.Source may include anchor: "chapter1.xhtml#s001"
            var src     = pt.Content?.Source ?? string.Empty;
            var hashIdx = src.IndexOf('#');
            var fileKey = NormKey(hashIdx >= 0 ? src[..hashIdx] : src);
            var anchor  = hashIdx >= 0 ? src[(hashIdx + 1)..] : null;
            spinePageMap.TryGetValue(fileKey, out var pageIndex);

            var headingText = !string.IsNullOrEmpty(anchor) ? anchor : t;

            IReadOnlyList<TocEntry>? children = null;
            if (pt.ChildNavigationPoints is { Count: > 0 })
                children = BuildTocFromNcxPoints(pt.ChildNavigationPoints, spinePageMap, level + 1);

            result.Add(new TocEntry(t, level, pageIndex, headingText, children));
        }
        return result;
    }

    // -------------------------------------------------------------------------
    // Helpers
    // -------------------------------------------------------------------------

    // Collect the hrefs of all manifest items marked as navigation documents
    // (EPUB3 NAV property) so we can filter them from the reading order.
    private static HashSet<string> GetNavDocumentHrefs(EpubBook book)
    {
        var hrefs = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
        try
        {
            var items = book.Schema?.Package?.Manifest?.Items;
            if (items is null) return hrefs;

            foreach (var item in items)
            {
                if (item.Properties?.Contains(EpubManifestProperty.NAV) == true
                    && item.Href is not null)
                {
                    hrefs.Add(NormKey(item.Href));
                }
            }
        }
        catch { /* non-critical — return empty set */ }
        return hrefs;
    }

    // Normalise a file path/href to a comparable key (basename, lower-case).
    private static string NormKey(string? s)
        => string.IsNullOrEmpty(s) ? string.Empty
           : Path.GetFileName(s).ToLowerInvariant();
}
