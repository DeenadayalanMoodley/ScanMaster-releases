# Plan: Unsupported File Guard + Navigation View

## Context

Two issues were reported:

1. **CHM freeze**: Opening a `.chm` file caused ScanMaster to completely freeze. Root cause: `ImportDispatcher` routes `.chm` to `PandocImporter`, which calls `proc.StandardError.ReadToEnd()` **before** `proc.WaitForExit()`. Since `ReadToEnd()` blocks until the stream closes (i.e. until the process exits), and Pandoc does not support CHM as an input format (it may hang or crash), the UI thread blocks indefinitely. The `WaitForExit(60_000)` timeout is never even reached.

2. **Navigation View**: When opening structured documents (especially EPUB), users need a table-of-contents panel that reflects the document's actual hierarchy and navigates to specific locations. The existing **Outline Panel** (right side, Col 4) already has a `TreeView` that scans DOM headings — it just needs to be extended to use EPUB's native TOC and renamed to "Navigation".

---

## Fix 1: Unsupported / Hanging File Guard + CHM Support

### Changes

**`ScanMaster.Core\Import\ImportDispatcher.cs`**
- Replace `.chm` → `PandocImporter("chm")` with `.chm` → `new ChmImporter()`.  
  CHM will be a first-class format (native HTML extraction + TOC) identical in treatment to EPUB.

**`ScanMaster.Core\Import\PandocImporter.cs`** — fix the blocking read bug:
```csharp
private static void RunPandoc(string inputPath, string outputPath)
{
    var psi = new ProcessStartInfo(FindPandoc(),
        $"\"{inputPath}\" -t html5 --no-highlight -o \"{outputPath}\"")
    {
        UseShellExecute       = false,
        RedirectStandardError = true,
        CreateNoWindow        = true,
    };

    using var proc = Process.Start(psi)
        ?? throw new InvalidOperationException("Failed to start Pandoc");

    // Read stderr asynchronously — ReadToEnd() before WaitForExit() deadlocks
    // if the process never exits (Pandoc hangs on unsupported input).
    var stderrTask = proc.StandardError.ReadToEndAsync();
    bool exited    = proc.WaitForExit(60_000);

    if (!exited)
    {
        try { proc.Kill(entireProcessTree: true); } catch { /* best-effort */ }
        throw new TimeoutException("Pandoc did not complete within 60 seconds.");
    }

    var stderr = stderrTask.GetAwaiter().GetResult();
    if (proc.ExitCode != 0)
        throw new InvalidOperationException($"Pandoc exited with code {proc.ExitCode}: {stderr}");
    if (!File.Exists(outputPath))
        throw new InvalidOperationException("Pandoc did not produce output.");
}
```

**`ScanMaster.App\MainWindow.xaml.cs`** — make `OpenFile` async to prevent UI freeze from any slow import:
```csharp
private async Task OpenFileAsync(string path)
{
    AppLogger.Info("Import", "Opening file: {0}", path);
    var ext = Path.GetExtension(path).ToLowerInvariant();

    if (ext == ".pdf") { OpenPdf(path); return; }
    if (ext == ".zip") { OpenZip(path); return; }

    StatusFile.Text = $"Opening {Path.GetFileName(path)}…";
    try
    {
        var dom   = await Task.Run(() => ImportDispatcher.ImportFile(path));
        var model = new DocumentModel(dom, path);
        AddTab(model);
        AddRecentFile(path);
        MaybeShowNavigationPanel(dom);
        AppLogger.Info("Import", "Opened {0} — {1} page(s)", Path.GetFileName(path), dom.Pages.Count);
    }
    catch (Exception ex)
    {
        AppLogger.Error("Import", ex, "Failed to open: {0}", path);
        MessageBox.Show($"Could not open '{Path.GetFileName(path)}':\n{ex.Message}",
            "Open Error", MessageBoxButton.OK, MessageBoxImage.Error);
    }
    finally { StatusFile.Text = "Ready"; }
}
```
Update callers to use `_ = OpenFileAsync(path)` (fire-and-forget, same pattern as existing async void event handlers).

**`ScanMaster.App\MainWindow.xaml`** — remove `.chm` from `OpenFileDialog` filter string (lines ~478–482).

### New File — `ScanMaster.Core\Import\ChmImporter.cs`

CHM (Compiled HTML Help) is Windows' native help format. It embeds HTML pages and a structured TOC (`.hhc` file). Windows ships `hh.exe` which can decompile a CHM to a temp folder in under a second.

**Strategy:** Decompile → parse `.hhc` → import HTML pages in TOC order → build `Document` with `TableOfContents`. This mirrors the EPUB importer's spine+nav approach exactly.

```csharp
public class ChmImporter : IImporter
{
    // hh.exe ships with Windows; always present on a Windows machine
    private const string HhExePath = @"C:\Windows\hh.exe";

    public Document Import(string path, ImportOptions? options = null, Action<int, int>? progress = null)
    {
        if (!File.Exists(HhExePath))
            throw new InvalidOperationException(
                "Windows Help viewer (hh.exe) was not found. " +
                "Ensure you are running Windows with Windows Help installed.");

        var tempDir = Path.Combine(Path.GetTempPath(), $"sm_chm_{Guid.NewGuid():N}");
        Directory.CreateDirectory(tempDir);
        try   { return BuildDocument(path, tempDir, progress); }
        finally { try { Directory.Delete(tempDir, true); } catch { /* best-effort */ } }
    }
}
```

**Decompile step:**
```csharp
private static void DecompileChm(string chmPath, string outputDir)
{
    var psi = new ProcessStartInfo(HhExePath,
        $"-decompile \"{outputDir}\" \"{chmPath}\"")
    {
        UseShellExecute       = false,
        CreateNoWindow        = true,
        RedirectStandardError = true,
    };
    using var proc  = Process.Start(psi) ?? throw new InvalidOperationException("Could not start hh.exe");
    var stderrTask  = proc.StandardError.ReadToEndAsync();
    bool exited     = proc.WaitForExit(30_000);
    if (!exited) { try { proc.Kill(true); } catch { } throw new TimeoutException("CHM decompile timed out."); }
    // hh.exe often returns non-zero even on full success; only fail if no output appeared
}
```

**TOC parsing — `.hhc` format:**
The `.hhc` file is HTML-like markup:
```html
<UL>
  <LI><OBJECT type="text/sitemap">
    <param name="Name" value="Overview">
    <param name="Local" value="overview.htm">
  </OBJECT>
  <UL>
    <LI><OBJECT type="text/sitemap">
      <param name="Name" value="Introduction">
      <param name="Local" value="intro.htm#start">
    </OBJECT>
  </UL>
</UL>
```

Parse recursively with `HtmlAgilityPack` (already a transitive dependency):
- Each `<LI>` → one `TocEntry` with `Title` from `Name` param, page file from `Local` param
- Nesting depth → `Level`
- Map unique HTML filenames → page indices (same file referenced from multiple TOC entries shares one page)
- `HeadingText` = anchor fragment from `#anchor` in the `Local` param

**Page import:**
- Collect unique HTML file paths from TOC entries (in TOC order)
- For each file: `HtmlImporter.ImportHtml(File.ReadAllText(filePath), title)` → append page to Document
- If no `.hhc` found: fall back to importing all `*.htm*` files alphabetically

**`BuildDocument()` return:**
```csharp
return new DomDoc
{
    Metadata        = new DocumentMetadata { Title = title },
    Pages           = pages,
    TableOfContents = toc.Count > 0 ? toc : null,
};
```

This gives CHM exactly the same treatment as EPUB: the Navigation panel will show the book's own TOC, clicking a chapter navigates to the right page, the HTML formatting is preserved as-is through `HtmlImporter`.

---

## Fix 2: Navigation View

### Overview

The existing **OutlinePanel** (`Views/OutlinePanel.xaml` + `.cs`) is already the right component — it has a TreeView, builds a heading hierarchy from the DOM, and navigates by page index. The changes are:

1. **Rename** the panel label from "Outline" → "Navigation" and View menu item text likewise.
2. **Add `TocEntry`** to the Document model so importers can attach an explicit TOC.
3. **EPUB**: extract the native TOC and store it in `Document.TableOfContents`.
4. **OutlinePanel**: use `TableOfContents` when available; fall back to heading scan otherwise.
5. **Precision navigation**: store heading text per TocEntry; `DocumentView` gets `ScrollToHeading(string text)` for intra-page scrolling.
6. **Auto-show**: reveal the Navigation panel when opening a document that has an explicit TOC.

### DOM Model — `ScanMaster.Core\Dom\DomModel.cs`

Add a `TocEntry` record and `TableOfContents` property to `Document`:

```csharp
/// <summary>Table-of-contents entry — populated by importers that have explicit TOC data.</summary>
public record TocEntry(
    string                    Title,
    int                       Level,
    int                       PageIndex,
    string?                   HeadingText  = null,   // first-line text for intra-page scroll
    IReadOnlyList<TocEntry>?  Children     = null
);

// Inside Document record — add:
public IReadOnlyList<TocEntry>? TableOfContents { get; init; }
```

### EPUB TOC Extraction — `ScanMaster.Core\Import\EpubImporter.cs`

After building `pages`, map EPUB3 nav items (or EPUB2 NCX) to page indices:

```csharp
// Build a map from spine item filename → page index (matches how pages were built)
var spinePageMap = new Dictionary<string, int>(StringComparer.OrdinalIgnoreCase);
int pageCounter  = 0;
for (int i = 0; i < spineItems.Count; i++)
{
    if (navHrefs.Contains(NormKey(spineItems[i].FilePath))) continue;
    // only count spine items that produced pages (same condition as page builder)
    spinePageMap[NormKey(spineItems[i].FilePath)] = pageCounter++;
}

var toc = ExtractEpubToc(book, spinePageMap);

return new DomDoc
{
    Metadata         = new DocumentMetadata { Title = title, Author = author },
    Pages            = pages,
    TableOfContents  = toc.Count > 0 ? toc : null,
};
```

`ExtractEpubToc()` reads `book.Navigation?.NavItems` (EPUB3) or `book.Schema.Epub2Ncx?.NavigationMap` (EPUB2):
- For each nav item: parse `Link?.Url` to extract the filename and optional `#anchor`
- Look up filename in `spinePageMap` → `pageIndex`
- `HeadingText` = the anchor fragment (stripped of `#`) or the nav item title
- Recurse into `NestedItems`/`ChildNavigationPoints`
- Return `IReadOnlyList<TocEntry>`

### OutlinePanel — `ScanMaster.App\Views\OutlinePanel.xaml`

Change the header label:
```xml
<TextBlock Text="Navigation" FontWeight="Bold" Margin="6,4"
           AutomationProperties.Name="Navigation panel heading" />
```

### OutlinePanel — `ScanMaster.App\Views\OutlinePanel.xaml.cs`

**New dictionary** to hold heading text alongside page index:
```csharp
private readonly Dictionary<TreeViewItem, (int PageIndex, string? HeadingText)> _navMap = new();
// (replaces the existing _pageMap dictionary)
```

**`Refresh()`** — choose path based on `TableOfContents`:
```csharp
public void Refresh(Document? dom)
{
    OutlineTree.Items.Clear();
    _navMap.Clear();
    if (dom is null || dom.Pages.Count == 0) { OutlineTree.Items.Add(MakeEmpty()); return; }

    var roots = dom.TableOfContents is { Count: > 0 }
        ? BuildTocTree(dom.TableOfContents)   // EPUB / explicit TOC
        : BuildTree(dom);                      // heading scan fallback (existing logic, updated to use _navMap)

    if (roots.Count == 0) { OutlineTree.Items.Add(MakeEmpty()); return; }
    foreach (var item in roots) OutlineTree.Items.Add(item);
}
```

**`BuildTocTree()`** — recursively create `TreeViewItem` from `TocEntry`:
```csharp
private List<TreeViewItem> BuildTocTree(IReadOnlyList<TocEntry> entries)
{
    var result = new List<TreeViewItem>();
    foreach (var entry in entries)
    {
        var item = MakeItem(entry.Title, entry.Level, entry.PageIndex, entry.HeadingText);
        if (entry.Children?.Count > 0)
            foreach (var child in BuildTocTree(entry.Children))
                item.Items.Add(child);
        result.Add(item);
    }
    return result;
}
```

**`MakeItem()`** — updated signature adds `headingText`:
```csharp
private TreeViewItem MakeItem(string text, int level, int pageIndex, string? headingText = null)
{
    // ... (existing visual styling unchanged)
    _navMap[item] = (pageIndex, headingText);
    return item;
}
```

**Navigation** — use `_navMap` instead of `_pageMap`:
```csharp
private void OutlineTree_SelectedItemChanged(...)
{
    if (e.NewValue is TreeViewItem tvi && _navMap.TryGetValue(tvi, out var nav))
    {
        _docView?.NavigateToPage(nav.PageIndex);
        if (nav.HeadingText is not null)
            _docView?.ScrollToHeading(nav.HeadingText);
    }
}
// Same pattern for KeyDown handler
```

### DocumentView — `ScanMaster.App\Views\DocumentView.xaml.cs`

Add `ScrollToHeading(string text)` — after page navigation, search the FlowDocument for a paragraph with matching text and bring it into view:

```csharp
/// <summary>
/// Scrolls the editor to the first paragraph whose plain text matches <paramref name="headingText"/>.
/// Called after NavigateToPage so the page content is already loaded.
/// </summary>
public void ScrollToHeading(string headingText)
{
    if (string.IsNullOrWhiteSpace(headingText)) return;
    var fd = DocEditor.Document;
    foreach (System.Windows.Documents.Block block in fd.Blocks)
    {
        if (block is System.Windows.Documents.Paragraph para)
        {
            var text = new System.Windows.Documents.TextRange(
                           para.ContentStart, para.ContentEnd).Text.Trim();
            if (string.Equals(text, headingText.Trim(),
                    StringComparison.OrdinalIgnoreCase))
            {
                para.BringIntoView();
                DocEditor.CaretPosition = para.ContentStart;
                return;
            }
        }
    }
}
```

### MainWindow — label and auto-show

**`MainWindow.xaml`** — View menu item:
```xml
<!-- Change from: -->
<MenuItem Header="Outlin_e Panel" ... />
<!-- To: -->
<MenuItem Header="_Navigation" ... />
```

**`MainWindow.xaml.cs`** — `MenuOutline_Click` → `MenuNavigation_Click` (rename handler); add helper:
```csharp
private void MaybeShowNavigationPanel(Document dom)
{
    // Auto-show for EPUB (has explicit TOC) or any doc with headings
    bool hasStructure = dom.TableOfContents is { Count: > 0 }
        || dom.Pages.Any(p => p.Blocks.Any(b => b.BlockKind == BlockType.Heading));
    if (!hasStructure) return;
    if (MenuOutline.IsChecked) return;   // already visible
    MenuOutline.IsChecked = true;
    MainGrid.ColumnDefinitions[4].Width = new GridLength(220);
    OutlineSplitter.IsEnabled = true;
    RefreshOutlinePanel();
}
```

---

## Files Changed

| File | Change |
|------|--------|
| `ScanMaster.Core\Import\ImportDispatcher.cs` | Route `.chm` → `new ChmImporter()` |
| `ScanMaster.Core\Import\ChmImporter.cs` | **New** — decompile via `hh.exe`, parse `.hhc`, import HTML pages |
| `ScanMaster.Core\Import\PandocImporter.cs` | Fix deadlock: async stderr read + kill on timeout |
| `ScanMaster.Core\Dom\DomModel.cs` | Add `TocEntry` record + `TableOfContents` to `Document` |
| `ScanMaster.Core\Import\EpubImporter.cs` | Extract EPUB3/EPUB2 TOC into `TableOfContents` |
| `ScanMaster.App\MainWindow.xaml` | Remove `.chm` from filter; rename "Outline Panel" → "Navigation" menu item |
| `ScanMaster.App\MainWindow.xaml.cs` | Make `OpenFile` async; add `MaybeShowNavigationPanel()` |
| `ScanMaster.App\Views\OutlinePanel.xaml` | Header text "Outline" → "Navigation" |
| `ScanMaster.App\Views\OutlinePanel.xaml.cs` | `_navMap`, `BuildTocTree()`, updated `Refresh()` and nav handlers |
| `ScanMaster.App\Views\DocumentView.xaml.cs` | Add `ScrollToHeading(string)` |

---

## Verification

1. **Build**: `dotnet build ScanMaster.App.csproj -c Release` — 0 errors.
2. **CHM import**: Open a `.chm` file → imports cleanly; Navigation panel auto-appears with the help book's TOC; chapters navigate correctly; app never freezes.
3. **Pandoc timeout**: Test with a format Pandoc cannot process quickly → should timeout after 60 s with error dialog, not freeze.
4. **EPUB Navigation**: Open an EPUB → Navigation panel auto-appears on the right; tree shows chapters from the book's own TOC (not just heading scan); clicking a chapter navigates to that page.
5. **DOCX Navigation**: Open a Word document with Heading styles → Navigation panel shows the heading hierarchy; selecting navigates to correct page.
6. **ScrollToHeading**: Open an EPUB in continuous view → click a chapter → editor scrolls to that heading text.
7. **No-TOC document**: Open a plain `.txt` file → Navigation panel does NOT auto-appear (no headings, no TOC).
