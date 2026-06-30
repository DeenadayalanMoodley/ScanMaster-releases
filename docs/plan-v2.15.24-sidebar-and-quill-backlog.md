# Plan — Page Sidebar accessibility + Quill feature backlog

> Target release for Phases 1 + 2: **v2.15.24**. Phases 3–9 are backlog, each
> ships independently in its own version bump.

## Context

The page-list sidebar in the main editor is a WPF `ListBox` with a custom `ItemTemplate` (thumbnail `Image` + label `TextBlock`). NVDA doesn't reliably announce the page number when arrowing through it — the `ListBox` itself has `AutomationProperties.Name="Pages"` but the rows have no per-row accessible name, and the nested `Image` + `TextBlock` template makes UIA traversal ambiguous.

The thumbnail `Image` is bound to `{Binding Thumbnail}` but [`RefreshPageSidebar()`](../ScanMaster.App/MainWindow.xaml.cs) (around line 3809) always passes `Thumbnail = null` — so visually the sidebar is already a label-only list. Migrating to the native Win32 `SysListView32` (the helper built for the batch dialogs in v2.15.22 / v2.15.23) fixes the accessibility issue with no visible regression.

A parallel survey of [Community-Access/quill](https://github.com/Community-Access/quill) (an accessible Python word processor in the same problem space) turned up several features worth borrowing. Per the user's scope decision, those are split into their own backlog phases so each can be picked up independently.

---

## Implementation phases

Each phase is self-contained — pick up any one in a later session, finish it, ship it. Status markers: **TODO** / **IN PROGRESS** / **DONE**.

### Phase 1 — Extend `NativeListView<T>` with selection-change support  *[DONE — v2.15.24]*

**Why first:** Phase 2 depends on it. The helper today only exposes `ItemActivated` (double-click / Enter); the page sidebar needs **navigate-on-arrow-key**, which is the established UX.

**File:** `ScanMaster.App/Controls/NativeListView.cs`

**Add to the class:**

- `public event Action<T?>? SelectionChanged;` wired to `Native.SelectedIndexChanged` (fires the row's data item, or `null` for empty selection).
- `public int SelectedIndex { get; set; }` — getter reads `Native.SelectedIndices`; setter clears + selects.
- Private `_suppressSelectionEvent` flag so the setter can update programmatically without re-firing the navigate handler. Mirrors the `_suppressZoomComboEvent` / `_suppressStyleComboEvent` pattern in MainWindow.
- `public void EnsureVisible(int index)` thin wrapper around `Native.EnsureVisible` so callers can scroll the selected row into view.

**Verification:** Just `dotnet build`. No new dialog uses it yet — Phase 2 exercises it.

---

### Phase 2 — Migrate the main-editor PageSidebar to `NativeListView<T>`  *[DONE — v2.15.24]*

**Note from implementation:** navigation hooks `ItemActivated` (Enter / double-click) rather than `SelectionChanged` — arrow keys let the user hear each page label without yanking the editor around. The `SelectionChanged` event from Phase 1 is still exposed on the helper for future callers but unused by the page sidebar.

**Depends on:** Phase 1.

**XAML** — `ScanMaster.App/MainWindow.xaml` around line 464, inside the existing `<Border x:Name="SidebarBorder">` at line 462:

- Add `xmlns:wfi="clr-namespace:System.Windows.Forms.Integration;assembly=WindowsFormsIntegration"` to the root `<Window>` (currently only present in dialog XAMLs).
- Replace the `<ListBox x:Name="PageSidebar">…</ListBox>` block (lines 464–477) with:

  ```xml
  <wfi:WindowsFormsHost x:Name="PageSidebarHost"
                        AutomationProperties.Name="Pages"/>
  ```

- The thumbnail `Image` + `ItemTemplate` are dropped (already a no-op — `Thumbnail` is always null).

**Code-behind** — `ScanMaster.App/MainWindow.xaml.cs`:

- Add fields:

  ```csharp
  private readonly ObservableCollection<PageSidebarItem> _pageSidebarItems = new();
  private NativeListView<PageSidebarItem>? _pageSidebar;
  ```

- In the constructor, after `InitializeComponent()`:

  ```csharp
  _pageSidebar = new NativeListView<PageSidebarItem>(
      host: PageSidebarHost,
      source: _pageSidebarItems,
      columns: new[] { ("Page", 140) },
      rowText: it => new[] { it.Label ?? "" },
      accessibleName: "Pages");
  _pageSidebar.SelectionChanged += item =>
  {
      if (item is not null && ActiveView is { } view)
          view.NavigateToPage(item.Index);
  };
  ```

- Rewrite `RefreshPageSidebar()` (around line 3809) to mutate `_pageSidebarItems` (Clear + Add) instead of `PageSidebar.Items`. The helper mirrors changes into the native control automatically.
- Replace `PageSidebar.SelectedIndex = …` at line 3824 with `_pageSidebar?.SelectedIndex = …` (the suppression flag prevents re-entry into the navigate handler).
- Grep `MainWindow.xaml.cs` for **other** call sites that set `PageSidebar.SelectedIndex` (e.g. when the document scrolls or `ActiveView.CurrentPageIndex` changes) and apply the same swap.
- Delete the `PageSidebar_SelectionChanged` method (around line 4016) — XAML wiring is gone.
- Remove the `Thumbnail` property from `PageSidebarItem` (around line 5652) — no longer referenced.

**Verification:**

1. Build clean: `dotnet build ScanMaster.App/ScanMaster.App.csproj -c Debug` — 0 errors.
2. Open a multi-page document (EPUB or PDF).
3. Visual: sidebar shows "Page 1", "Page 2", … in a single-column native ListView with the standard Windows column header and Explorer-style row selection.
4. Keyboard + NVDA:
   - Tab to sidebar — NVDA announces "Pages, list, Page 1, 1 of N".
   - Down-arrow — NVDA announces "Page 2" and the editor jumps to page 2.
   - Each subsequent arrow press reads the new page label and navigates the editor.
5. Programmatic sync: scroll the editor via `Ctrl+End` / `Page Down` — sidebar selection follows without echo-firing the navigate handler.
6. Mouse: clicking a row jumps the editor to that page.

---

### Phase 3 — Heading-structure validator  *[DONE — v2.15.29]*

Borrowed from Quill's `quill/core/markdown_sections.py`. New menu item **Review ▸ Check Heading Structure…** scans the active document's heading sequence and reports three classes of accessibility violation:

- **Level skipped** — e.g. H1 → H3 with no H2.
- **Starts above level 1** — first heading in the document is H2 or deeper.
- **Empty heading** — heading block with no visible text.

Dialog uses `NativeListView<HeadingIssue>` (native Win32 SysListView32) for proper screen-reader semantics. Columns: Page / Level / Issue / Title. Enter or double-click on a row jumps the editor to that heading via `GoToPage(pageIndex)`; the dialog stays open so the user can walk through every issue without re-opening it.

**Files added/modified:** [ScanMaster.Core/Accessibility/HeadingStructureLinter.cs](../ScanMaster.Core/Accessibility/HeadingStructureLinter.cs) (new), [ScanMaster.App/Dialogs/HeadingLintDialog.xaml/.cs](../ScanMaster.App/Dialogs/HeadingLintDialog.xaml.cs) (new), `MainWindow.xaml` (Review menu item), `MainWindow.xaml.cs` (`HeadingLintCommand` + `ShowHeadingLint()`).

---

### Phase 4 — Heading-level navigation shortcuts  *[DONE — v2.15.29]*

Surface the existing `NavigateByHeadingLevel(level, direction)` method (already in `MainWindow.xaml.cs`) as direct keyboard shortcuts:

- **Alt+1 … Alt+6** → next heading at that level.
- **Alt+Shift+1 … Alt+Shift+6** → previous heading at that level.

Bare `1–6` as Quill uses isn't viable in our edit mode (would conflict with typing). Plain `Alt+digit` is captured by WPF's `InputBinding` system before menu activation kicks in, so typing digits in the editor is unaffected.

The bindings also surface as a **Pages ▸ Navigate by Heading** submenu so they're discoverable, and 12 named commands (`navigate.heading_{1..6}_{next,prev}`) so Keyboard Manager users can rebind them. No new infrastructure — `NavigateByHeadingLevel` and `PageHasHeading` were already in place from earlier work.

**Files modified:** `MainWindow.xaml.cs` (12 ICommand properties, 12 dictionary registrations, 12 `Cmd(_ => NavigateByHeadingLevel(N, ±1))` initialisers), `MainWindow.xaml` (12 KeyBindings inside `<Window.InputBindings>` + the new Pages submenu).

---

### Phase 5 — Full Quick Nav with mnemonic keys  *[DONE — v2.15.29]*

Browse mode toggled with **Ctrl+Shift+`** (OemTilde) or **View ▸ Browse Mode**. While on:

- The active editor goes read-only (so bare letter keys don't type).
- The View-menu item shows a checkmark.
- A live-region status announcement reads "Browse mode on — H heading, T table, L list, Q quote, G image, 1-6 heading level…" so screen readers confirm the mode change.

Single-letter navigation (Shift+letter for reverse direction):

| Key | Element |
| --- | --- |
| **H** | next/prev heading (any level) |
| **1–6** | next/prev heading at that level |
| **T** | next/prev table |
| **L** | next/prev list |
| **Q** | next/prev quote (blockquote) |
| **G** | next/prev graphic (image) |

**Deferred from Quill's full set:** `A` link, `I` list-item, `P` paragraph, `S` sentence. Hyperlinks aren't first-class in our DOM yet; list-item / sentence granularity needs in-page caret stepping rather than page-by-page jumps; `P` would duplicate Ctrl+PgDn semantically. Pick these up in a later phase if/when the underlying primitives exist.

**Implementation:** single `HandleBrowseModeKey(KeyEventArgs)` hooked at the very top of `MainWindow_PreviewKeyDown` — returns true to short-circuit the rest of the dispatch. Tab-switch hook re-applies the read-only state to the newly-active editor. Navigation reuses `NavigateByHeadingLevel` plus a new generic `NavigateByBlockKind(BlockType, direction, label)` that walks pages with the same O(pages) shape.

**Files modified:** `MainWindow.xaml.cs` (`_browseMode` field, `ToggleBrowseModeCommand`, `ToggleBrowseMode()`, `ApplyBrowseModeToActiveEditor()`, `HandleBrowseModeKey()`, `NavigateByAnyHeading()`, `NavigateByBlockKind()`, `PageHasBlockOfKind()`, hooks in `MainWindow_PreviewKeyDown` and `DocumentTabs_SelectionChanged`), `MainWindow.xaml` (KeyBinding for `Ctrl+Shift+OemTilde` + View-menu item).

---

### Phase 6 *(optional)* — AI thesaurus fallback  *[TODO]*

Borrowed from Quill's `quill/core/ai/thesaurus.py`. When WordNet returns no synonyms for a word/phrase, call the currently configured AI provider with a fixed prompt and parse a JSON response. Reuses existing `IAiProvider` plumbing — no new providers, no new credentials.

**Files likely touched:** `ScanMaster.Core/Ai/AiThesaurus.cs` (new), `ScanMaster.App/Dialogs/ThesaurusDialog.xaml.cs` (call site).

---

### Phase 7 *(optional)* — Spell-check session undo stack + session ignores  *[TODO]*

Borrowed from Quill's `quill/core/spelling/session.py`. Two improvements to the existing Hunspell spell dialog:

- **Undo stack** — every Change / Change All can be reverted while the dialog is still open.
- **Session-scoped ignores** — "Ignore" persists for the F7 session only (current document, current run), not permanently. Permanent additions still go through "Add to dictionary".

Pure UX layer over existing spell flow. No new dependencies.

---

### Phase 8 *(optional)* — Watch-folder automation  *[TODO]*

Background `FileSystemWatcher` on a user-chosen folder; supported file types dropped there are auto-opened (or queued in the recent-files list). Opt-in via a new Preferences ▸ Advanced setting. Quill ships this as a quality-of-life feature for scan workflows.

---

### Phase 9 *(optional, dependent on hardware)* — Kokoro TTS engine  *[TODO]*

Quill does **not** integrate Kokoro — they use [Piper](https://github.com/rhasspy/piper). What's reusable from Quill is their **install pattern** for an on-demand neural TTS model:

- Managed download into `<app-data>\speech\kokoro` on first use.
- Side-car subprocess (or in-process ONNX) with the model file.
- Register alongside SAPI5 / WinRT / Supertonic via the existing speech-engine interface.

Skeleton lives in Quill `quill/core/speech/piper_install.py`. For ScanMaster, the actual engine binding would be ONNX runtime (we already ship `onnxruntime.dll` for Supertonic — keep the version-isolation pattern from the csproj).

This is the biggest of the optional phases; needs its own scoping pass before starting.

---

## Notes for future sessions

- **Phases 1 + 2 are the user's explicit ask** for this iteration. Ship them together; bump v2.15.24.
- **Phases 3–9 are backlog**, individually sized. Each can ship in its own version bump.
- Don't replace ScanMaster's local LanguageTool + Hunspell grammar/spell with Quill's AI-only approach — our stack is more capable. Borrow only the UX patterns (dedup, category filters, session undo).
- Quill is GPL-licensed Python; we're not copying code, only design patterns. Cite Quill in commit messages where the pattern is directly inspired.
