# Plan: Phase 1 — Application Shell Dialogs (Rust rewrite)

This plan finishes Phase 1 of the [Rust rewrite feasibility plan](plan-rust-rewrite-feasibility.md)
on top of the already-completed back-end phases (0, 2-7). The back end is real: `spell_checker`,
`sapi5`/`winrt_tts`/`piper_*`/`kokoro_*`/`supertonic_*`, `preferences_db`, `scanner`,
`ocr_*`, `language_tool_server`, `ai_providers`, `clip_store`, `addon_manager`, `pandoc`, `ffmpeg`,
`chm`, `update_checker`, `changelog_fetcher` all build and have at least one passing example test
(see `rust/scanmaster-app/examples/`).

What is **not** real is the dialog layer that the user clicks into from the menu bar. Out of
~53 dialog XAML files in `ScanMaster.App/Dialogs/` (the C# source of truth), only **one** is
implemented in the Rust shell today: Find & Replace (already a real Win32 window with its own
`wndproc`, see `rust/scanmaster-app/src/main.rs:3521` — `find_replace_wndproc`). Every other
menu item with a `…` in its label currently routes into one of two `println!("[scanmaster-app]
menu command {id} not yet implemented")` arms in `main.rs` and does literally nothing else.

This plan turns those placeholders into real dialogs. It is the same scope as the C# app's
Dialogs folder, expressed in native Win32 via `windows-rs`, with two hard constraints from the
parent plan:

- **Native Win32 dialogs, not WebView2/HTML.** The parent plan's "Low-end hardware and footprint
  considerations" section forbids adding WebView2 renderer processes on top of the one already
  needed for the help viewer. Every dialog below is hand-laid via `CreateWindowExW` + standard
  common controls (`SysTreeView32`, `SysListView32`, `SysTabControl32`, `msctls_progress32`,
  `EDIT`/`RichEdit`, `BUTTON`, `COMBOBOX`, etc.).
- **Match C# feature/behavior parity, not just visual parity.** Each dialog is grounded in its
  C# counterpart (the file under `ScanMaster.App/Dialogs/<Name>.xaml.cs`). When C# behavior is
  documented as a deliberate simplification, the Rust port preserves that simplification in its
  own doc comment.

## Critical grounding facts (verified this session, not assumed)

- The Find & Replace dialog in `main.rs:3300-3580` is the **complete template** for every new
  dialog below: `WNDCLASSW` registered up front (`register_*_class`), control layout built with
  `create_fr_control`, `create_*_dialog(hwnd_owner, instance)` returns an `HWND` stored in a
  `thread_local!` (`RefCell<Option<HWND>>`) so the dialog is lazily created once then hidden
  (never destroyed) on Close/Escape — matching every real editor's dialog convention. WM_COMMAND
  dispatch lives in a dedicated `extern "system" fn *_wndproc`. `IsDialogMessageW` is called in
  `message_pump_loop` so Tab/Enter/Escape navigation "just works".
- `richedit_bridge` already exposes every selection-level operation a Phase 1 dialog needs:
  `get_selection_formatting`, `set_selection_font_family`, `set_selection_font_size`,
  `set_selection_language`, `set_selection_paragraph_style_name`, `set_background_color`,
  `set_selection_text_color` (assumed-present based on `set_background_color`'s existence — to
  be confirmed and added if missing), `find_next`/`replace_all`/`replace_selection_if_matches`,
  `insert_image_at_caret`. Phase 1 adds only thin wrapper functions; it does **not** add new
  TOM plumbing.
- Back-end modules that are `#![allow(dead_code)]` today (`spell_checker.rs`, `sapi5.rs`,
  `winrt_tts.rs`, `piper_inference.rs`, `kokoro_inference.rs`, `supertonic_inference.rs`,
  `preferences_db.rs`, `ai_providers.rs`, `language_tool_server.rs`, `clip_store.rs`,
  `addon_manager.rs`, `chm.rs`, `changelog_fetcher.rs`, `pandoc.rs`, `ffmpeg.rs`, `scanner.rs`)
  shed that attribute as their first dialog uses them — a real, observable signal that Phase 1
  is wiring the UI to existing back end, not adding new back end.
- 17 real Hunspell dictionary directories already exist at `tools/dictionaries/<lang>/`
  (cs-CZ through sv-SE). The C# port uses the same directories; the Rust port does too.
- `preferences_db.rs` exposes `get_setting`/`set_setting` plus typed variants
  (`get_setting_int`, `get_setting_bool`), recent files, and keyboard profile CRUD. That is
  enough for the Preferences dialog's General/Appearance/Languages/Spelling/Grammar/OCR/Speech/
  Keyboard/Advanced tabs without a schema change. The C# version's 12-tab Preferences dialog
  maps roughly 1:1 to Rust settings keys.

## Out of scope (called out explicitly so they don't sneak in)

- **Multi-tab document windows.** The shell has `ID_FILE_CLOSE_TAB`/`ID_FILE_NEW`/`ID_FILE_OPEN`
  but only one editor instance. Multi-tab is a separate Phase 1 sub-effort (see parent plan §
  Phase 2). Phase 1 keeps the single-editor model.
- **Page sidebar / Outline panel / Styles pane.** The C# `Views/DocumentView`/`OutlinePanel`/
  `StylesPane` panels are out of Phase 1 scope — they are docking panes with their own model
  plumbing, separate from dialogs. The parent plan calls them out as a "View" sub-effort.
- **Custom in-app dialogs whose C# counterpart is already a placeholder or stub** in the C#
  codebase. If `ScanMaster.App/Dialogs/<Name>.xaml.cs` is empty or contains only
  `InitializeComponent();`, the Rust port is also a placeholder. The list below is filtered to
  dialogs with real behavior.
- **Adding new back-end features.** If a dialog needs a back-end operation the Rust crate does
  not yet have (e.g. `set_selection_text_color` — to verify), Phase 1 adds that **one** thin
  wrapper, not a feature. Anything more is filed under its owning phase.

## Framework (built first; reused by every dialog)

A new module `rust/scanmaster-app/src/dialogs/mod.rs` (with sibling files per-dialog) provides
the scaffold. The Find & Replace code in `main.rs` is migrated into it as the first consumer —
proving the framework before the second dialog uses it.

### `dialogs::framework`

- `pub fn register_window_classes(instance: HINSTANCE)`: registers one `WNDCLASSW` per dialog
  class name (`ScanMasterFontDialogClass`, `ScanMasterSpellCheckDialogClass`, …) plus a single
  shared "control host" class. Called once from `wWinMain`-equivalent before `run_app` builds
  the main window — same place `register_find_replace_class` is called today.
- `pub fn is_dialog_message(hwnd: HWND, msg: &MSG) -> bool`: thin wrapper over
  `IsDialogMessageW` for dialogs the main message pump should treat as modeless. Replaces the
  single-purpose call in `message_pump_loop` for Find & Replace today.
- `pub fn control(parent: HWND, instance: HINSTANCE, class: PCWSTR, text: &str, style: u32,
  x: i32, y: i32, w: i32, h: i32, id: i32) -> HWND`: lifted from `create_fr_control`,
  generalized (the F/R version is `unsafe` because callers are — keep that boundary).
- `pub fn show_or_create<…>(slot: &OnceCell<HWND>, create: impl FnOnce() -> HWND) -> HWND`:
  the lazily-create-then-show pattern every existing dialog uses; replaced wholesale by this
  helper so every dialog stops open-coding `thread_local!` plumbing.
- `pub fn enable_disable(parent: HWND, ids: &[i32], enabled: bool)`: small but used by ~20
  dialogs ("disable the Replace button until the Find box has text").
- `pub fn set_control_text`/`pub fn get_control_text`/`pub fn is_checked`/`pub fn set_checked`:
  lifted from the inline helpers in `find_replace_wndproc` and promoted to the framework so
  dialog code stops being a copy-paste tree.
- `pub fn ok_cancel_buttons(parent, instance, id_ok, id_cancel, x, y)`: standard "OK / Cancel"
  button pair, positioned via the same x/y conventions as the F/R dialog.

### Standard window conventions (every dialog follows these)

- `WS_EX_DLGMODALFRAME | WS_EX_CONTROLPARENT` extended style — same as F/R today; makes the
  dialog behave correctly with `IsDialogMessageW` (Tab/Enter/Escape).
- `hbrBackground = GetSysColorBrush(COLOR_BTNFACE)` — same finding as F/R's own doc comment:
  a hand-built dialog without a background brush renders as unpainted/black.
- One "Close" / "Cancel" button with `id == IDCANCEL (2)` — same deliberate value F/R uses.
  `IsDialogMessageW` only routes Escape correctly when a control with that exact ID exists.
- `hCursor = LoadCursorW(None, IDC_ARROW)` — otherwise the inherited class arrow can be wrong.
- The WM_COMMAND handler reads the `thread_local!` bridge slot (or the dialog's own state
  struct) and dispatches, exactly like `find_replace_wndproc`. State structs that need to be
  visible to the wndproc go in `thread_local! RefCell<…>`, mirroring F/R.

### Menu-label hygiene (one-time mechanical pass)

The plan does **not** rewrite the menu structure; it only changes labels so the menu
honestly reflects what's wired. Every menu item that ends up in the placeholder arm gets its
trailing `…` stripped. Stripped items are listed alongside their dialog in the backlog below
as the "menu label to fix" entry, applied in the same commit as the dialog wiring so each
commit is self-contained.

## Backlog (prioritized)

Items are ordered so each one depends only on framework + already-existing back end. A single
item is one commit on `ScanMaster_ng`; CHANGELOG entries follow the v2.x format.

### Tier 1 — framework + the dialogs the user already complained about (5 items)

These are the items the user called out by name (`Spelling…`, `Speech Settings…`) plus the
framework they require and the closest siblings.

1. **`dialogs::framework` module + migrate Find & Replace out of `main.rs`.** No menu changes.
   Proves the framework on the one dialog that already works; makes the rest of the backlog
   fast.
   - Touches: new file `rust/scanmaster-app/src/dialogs/mod.rs` + 4-5 small sibling files;
     `main.rs` shrinks by ~280 lines (the F/R window class, control creation, `create_*`,
     `*_wndproc` body, `FR_ID_*` constants and `FIND_CONTROLS` thread_local all move out).
   - Verification: `cargo build --release` clean; existing Find & Replace harness assertions
     (`examples/` plus the UIA structural check) still pass; `Edit > Find` / `Edit > Replace`
     still opens the dialog and still finds/replaces correctly in a real RichEdit document.

2. **Tools > Spelling… → real `SpellCheckDialog`.** `spell_checker.rs` (Hunspell via `zspell`,
   already real and `#![allow(dead_code)]`) drives the back end; the dialog mirrors
   `ScanMaster.App/Dialogs/SpellCheckDialog.xaml.cs` (not-found word, suggestions list,
   Ignore / Ignore All / Change / Change All / Add to Dictionary / Replace / Undo / Close;
   status line; live cursor in the editor). Removes the misleading `set_live_spell_check`
   toggle currently masquerading as this menu item.
   - Touches: new file `rust/scanmaster-app/src/dialogs/spell_check.rs` (window class +
     wndproc + controls); `spell_checker.rs` sheds `#![allow(dead_code)]`; one new
     thread_local for the dialog's per-session `_ignored` / `_change_all` sets.
   - Menu label fix: `"&Spelling…"` → unchanged (label was right; handler was wrong).
   - Verification: open a doc containing `"teh cat sat on teh mat"` (already in
     `examples/spell_checker_test.rs`); launch the dialog from the menu; first miss is "teh";
     click "Change" with suggestion "the"; verify the document text is updated and the next
     miss advances. NVDA test: dialog title + every control label + suggestion list
     navigable.

3. **Speech > Speech Settings… → real `SpeechSettingsDialog`.** Tabbed dialog (TabControl)
   mirroring the C# `SpeechSettingsDialog.xaml.cs`: a Voice tab (treeview of SAPI5 voices from
   `sapi5::list_voices` + WinRT voices from `winrt_tts::list_voices`; per-element profiles
   matching the C# `ElementNames`/`PreferredOrder` list — Normal, Heading 1-6, Quote, Code,
   Header, Footer, Caption), a Rate/Volume/Pitch tab (sliders + edit boxes wired to
   `sapi5::set_rate`/`set_volume`/etc.), an Output Device tab (WASAPI devices via
   `wasapi_output::list_devices`), and a Test Speech box.
   - Touches: new `dialogs/speech_settings.rs`; `sapi5.rs` and `winrt_tts.rs` shed
     `#![allow(dead_code)]`; new wrapper `SpeechManager` struct (small, lives in the dialog
     module for now — a real `scanmaster-core` port of the C# `SpeechManager` is a separate
     piece of work filed under Phase 5 cleanup).
   - Menu label fix: `"Speech Se&ttings…"` → unchanged (label was right).
   - Verification: dialog opens; voices list shows the same 320 real SAPI5 tokens the
     `examples/sapi5_test.rs` reports; selecting a voice and clicking "Test" plays it (real
     audio playback — covered by `wasapi_output_test.rs`'s existing assertions, now reached
     from the UI for the first time).

4. **Tools > Preferences… → real `PreferencesDialog`.** 12-tab preferences, mirroring
   `ScanMaster.App/Dialogs/PreferencesDialog.xaml.cs` exactly: General, Appearance, Languages,
   Spelling, Grammar, OCR, Scanning, Speech, Keyboard, Autocorrect, AI, Advanced. Each tab is
   a `SysTabControl32` child with its own group of controls; persistence is `preferences_db`
   `get_setting`/`set_setting` (no schema change needed — the keys already exist for every
   existing setting the C# code reads). `preferences_db.rs` sheds `#![allow(dead_code)]`.
   - Touches: new `dialogs/preferences.rs` (~600 lines, biggest single dialog in the plan);
     `preferences_db.rs` shed of `#![allow(dead_code)]`.
   - Verification: change General → Default Zoom from 100 to 150; close + reopen; verify the
     new value persists (real `preferences_db` round-trip) and that the View > Zoom menu now
     reports "150%" as the normal size.

5. **Help > About ScanMaster… → upgrade from placeholder to real `AboutDialog`.** The
   `show_about_box` function at `main.rs:2995` is currently a one-shot `MessageBoxW`. Replace
   with a real `SysTabControl32` dialog showing: version (read from `Cargo.toml` at build time
   via `env!("CARGO_PKG_VERSION")`), build date, third-party licenses (a small
   `THIRD_PARTY_LICENSES` list embedded at compile time — Rust deps that need attribution are
   enumerated at this commit), NVDA compatibility statement, link to NVDA add-on store.
   - Touches: new `dialogs/about.rs`; `main.rs` removes `show_about_box`.
   - Menu label fix: `"&About ScanMaster…"` → unchanged.

### Tier 2 — dialogs that depend only on already-existing back end (10 items)

Each item here is a single dialog with no new back-end work; the only new code is the Win32
window class + wndproc + control layout, plus the call into an existing module.

6. **Format > Font… → real `FontDialog`.** `FontDialog.xaml.cs` has a clear shape: font face
   list (system fonts, populated via `EnumFontFamiliesEx` via `windows-rs`), size, bold/italic/
   underline/strikethrough/superscript/subscript checkboxes, text color + highlight color,
   preview area (a tiny read-only `RichEdit` control). All inputs map to existing
   `richedit_bridge` methods (`set_selection_font_family`, `set_selection_font_size`,
   `set_selection_bold`, etc.) — no new TOM work.
   - Touches: new `dialogs/font.rs`. May require adding `set_selection_text_color` to
     `richedit_bridge.rs` if not present — verified during this item; if missing, added as a
     one-line wrapper (out-of-scope exception, see top of plan).
   - Menu label fix: `"&Font…"` → unchanged.

7. **Format > Paragraph… → real `ParagraphDialog`.** Mirrors `ParagraphDialog.xaml.cs`:
   alignment group (4 radio buttons), indent group (left/right/first-line edit boxes in
   twips), spacing group (before/after in points, line-spacing combo: single/1.5/double/
   at-least/exactly), preview.
   - Touches: new `dialogs/paragraph.rs`; possibly small additions to `richedit_bridge` for
     paragraph alignment / indent / spacing if not present (same out-of-scope exception rule
     applies).

8. **Tools > Word Count… → upgrade from println to real `WordCountDialog`.**
   `run_word_count` at `main.rs:2859` currently prints `"[scanmaster-app] Tools > Word Count
   -> {n} words, {m} characters"` and exits. Replace with a real dialog: words, characters
   (with and without spaces), lines, paragraphs, pages. Pages/paragraphs come from a real
   count via TOM (`ITextStoryRanges` enumeration or `EM_GETTEXTMODE`-equivalent in
   `richedit_bridge`); if not present, added as a thin wrapper.
   - Touches: new `dialogs/word_count.rs`; `main.rs` removes `run_word_count`.
   - Menu label fix: `"&Word Count…"` → unchanged (label was right).

9. **Help > User Manual / Quick Start / Keyboard Shortcuts / Release Notes → real
   `HelpDialog`.** Treeview (`SysTreeView32`) on the left listing the 78 help topics
   (loaded from `help/scan_master.hhc`), WebView2-rendered HTML on the right (same
   `help/*.html` files the C# app now uses after the v2.21.6 help-viewer rewrite —
   `webview2-com` is already a dependency for this). This is the plan's documented
   "only remaining WebView2 use case" — lazy-initialized on first help open, not at startup.
   - Touches: new `dialogs/help.rs`; new `chm.rs` use site shed of `#![allow(dead_code)]`
     (already real, just not reached).
   - Menu label fix: each of the four labels unchanged.

10. **Tools > Dictionary Lookup… → real `DictionaryDialog`.** WordNet-backed definitions,
    matching `DictionaryDialog.xaml.cs`. Back-end: a new tiny `scanmaster-core` module
    `WordNet` that reads the same WordNet files the C# version reads (file path under
    `tools/dictionaries/wordnet/` — added to repo in this item if not present, otherwise
    used as-is). The dialog: a search edit, results list, definition pane, "Insert into
    document" button.
    - Touches: new `rust/scanmaster-core/src/wordnet.rs` + new `examples/wordnet_test.rs`;
      new `dialogs/dictionary.rs`.

11. **Tools > Thesaurus… → real `ThesaurusDialog`.** Same shape as Dictionary, but using
    `zspell`'s thesaurus support (Hunspell `.aff` files already include a `TH` thesaurus
    section — verified in `tools/dictionaries/en-US/index.aff` during this item).
    - Touches: new `dialogs/thesaurus.rs`; small addition to `spell_checker.rs` for
      thesaurus loading.

12. **Tools > Grammar… → real `GrammarDialog`.** Wraps `language_tool_server` (LanguageTool
    subprocess — the Rust port already bundles the server jar and starts it). Mirrors
    `GrammarDialog.xaml.cs` (host/port textboxes, "Test connection" button, Enable checkbox,
    Apply button). `language_tool_server.rs` sheds `#![allow(dead_code)]`.
    - Touches: new `dialogs/grammar.rs`.

13. **Tools > Plugin Manager… → real `PluginManagerDialog`.** Lists addons loaded from
    `addon_manager.rs` (the speech-engine/voice downloader from Phase 6 step 6); mirror
    `PluginManagerDialog.xaml.cs` (listview with name/version/status/description columns;
    Install/Uninstall/Update buttons).
    - Touches: new `dialogs/plugin_manager.rs`; `addon_manager.rs` sheds
      `#![allow(dead_code)]`.

14. **Tools > Autocorrect… → real `AutocorrectDialog`.** A simple listview edit dialog:
    find/replace pairs, add/remove, "Enable autocorrect" master checkbox, persistence via
    `preferences_db`. Mirrors `AutocorrectDialog.xaml.cs`.
    - Touches: new `dialogs/autocorrect.rs`.

15. **Tools > AI Assistant… → real `AiAssistantDialog`.** Wraps `ai_providers` (the
    Anthropic/Gemini/OpenAI HTTP clients from Phase 6 step 10). Mirrors
    `AiAssistantDialog.xaml.cs` (provider dropdown, model dropdown, prompt edit, "Send"
    button, response pane, "Insert into document" button).
    - Touches: new `dialogs/ai_assistant.rs`; `ai_providers.rs` sheds
      `#![allow(dead_code)]`.

### Tier 3 — dialogs that need back-end extensions (15 items)

Each item here pairs a dialog with one (or more) back-end additions in
`scanmaster-core`/`scanmaster-app`. The back-end work is filed under the appropriate phase
(2 for document model, 3 for I/O, etc.) but tracked here because the dialog is the user-visible
manifestation of that work.

16. **Format > Tabs… → real `TabsDialog`.** Needs `richedit_bridge` tab-stop get/set; new
    `examples/tabs_test.rs`.
17. **Format > Bullets & Numbering… → real `BulletsNumberingDialog`.** Needs
    `richedit_bridge` list-level get/set (already partially present via paragraph-style work).
18. **Format > Borders & Shading… → real `BordersShadingDialog`.** Needs
    `richedit_bridge` border get/set.
19. **Format > Styles… / Apply Style… → real `StylesDialog`.** Needs `richedit_bridge`
    named-style get/set (already partially present via `set_selection_paragraph_style_name`).
20. **Format > Describe Image… → real `DescribeImageDialog`.** Needs `ai_providers` for
    image-description prompt + the existing image embed path.
21. **Insert > Hyperlink… → real `HyperlinkDialog`.** Needs `richedit_bridge` hyperlink
    insert.
22. **Insert > Symbol… → real `SymbolDialog`.** Needs `richedit_bridge` symbol insert.
23. **Insert > Equation / Object / Endnote / Header & Footer / Table of Contents → real
    dialogs.** Each needs its own back-end hook; tracked individually because each is a
    distinct C# XAML and a distinct scope.
24. **File > Batch Document Convert… / Split and Convert… → real dialogs.** Needs the
    `pandoc` + `ffmpeg` glue (both back-end modules already real).
25. **File > Page Setup… / Print Preview… / Print… → real dialogs.** Page Setup and Print
    can use the native Windows print dialog (`windows-rs` COM to the Common Print Dialog API,
    same code path `rfd` uses); Print Preview is a hand-laid preview window.
26. **Tools > Manage Clips… / Insert Clip → real dialogs.** Needs `clip_store.rs`
    (already real).
27. **Tools > Keyboard Manager… → real `KeyboardManagerDialog`.** Needs the keyboard
    profile CRUD from `preferences_db` (already exposed).
28. **Edit > Go to Page… / Go to Line… → real dialogs.** Needs `richedit_bridge` page/line
    navigation (page is currently a TODO — the C# version uses character-offset + style-run
    counting; a real Rust port needs that machinery).
29. **Edit > Paste Special… → real dialog.** Needs `richedit_bridge` paste-with-format
    enumeration.
30. **Edit > Select Current/Previous/Next Page / Select Page Range / Select All Pages /
    Select Marked → real handlers (some are dialog-free, others dialog).** Each calls
    `richedit_bridge` selection primitives.

### Tier 4 — dialogs deferred to Phase 2/3 of the parent plan

These depend on multi-tab document windows, the full page model, comments, bookmarks, or
other Phase 2 work. Listed here for completeness; they are **not** part of this plan.

- Camera Capture dialog (needs `scan_image` camera plumbing — Phase 4).
- Comments dialog + Insert/Next/Previous/Manage Comment (needs the comments data model —
  Phase 2).
- Manage Bookmarks dialog + Insert/Next/Previous Bookmark (same).
- Header & Footer dialog (needs the page-model — Phase 2).
- Page Reorder dialog (needs the page-model — Phase 2).
- PdfImport / PdfProgress dialogs (need PDF import pipeline — Phase 3).
- OcrLanguageManager dialog (needs the OCR language pack plumbing from Phase 6 step 2
  finished; already partly there).
- LanguagePacks dialog (same).
- Batch Audio dialog (needs the Phase 5 audio export plumbing finished — `ffmpeg` glue).
- Heading Lint dialog (needs the heading-lint subsystem from
  `ScanMaster.Core/Accessibility/HeadingStructureLinter.cs` — a small port).

## Phasing (commit cadence)

Each item above is one commit. The order is:

- Commits 1-5: Tier 1 (framework + 4 dialogs the user specifically asked about).
- Commits 6-15: Tier 2 (dialogs that need no back-end).
- Commits 16-30: Tier 3, each commit containing the back-end extension + the dialog that
  surfaces it.
- After commit 30, re-run the v2.19.1 NVDA validation against the new dialogs (each one is
  UIA-structurally checked via `System.Windows.Automation` in CI per the plan's standing
  rule; real NVDA testing is the user's responsibility per that rule too).

## Risk and what could go wrong

- **`main.rs` size.** Today it is 3,772 lines. Tier 1 alone shrinks it by ~280 (F/R
  migrates out) but adds ~600 lines for the Preferences dialog. Net: still under 4,200
  lines, but `main.rs` should be split into `main.rs` + `shell.rs` + `menu.rs` +
  `accelerators.rs` before Tier 3 starts, to keep the shell file from becoming a 6,000-line
  monstrosity. Tracked as a Tier 1 housekeeping commit (no behavior change; one commit
  between items 5 and 6).
- **NVDA dialog testing.** The plan's standing rule is "UIA tree is not screen-reader
  behavior." Every new dialog gets a UIA structural check (added to the `examples/` suite
  during the same commit), but real NVDA confirmation is the user's call. The first batch
  to receive full NVDA confirmation is Tier 1's Spelling + Speech Settings dialogs, since
  those are the ones the user already complained about — confirming they actually work
  for NVDA before sinking further effort is the highest-value early validation.
- **`richedit_bridge` gaps.** Items 6, 7, 16-23 each depend on a selection-level operation
  existing. The current `richedit_bridge.rs` has most of what Tier 1 needs (`set_selection_*`
  for font family/size/bold/italic/underline) but `set_selection_text_color` is to be
  verified at item 6. If missing, it's a 10-line addition (TOM `ITextFont::SetForeColor`).
  Worst-case, three Tier 3 items require a slightly larger TOM addition; if that happens,
  each is called out explicitly in its commit message and the `richedit_bridge` change is
  kept minimal (one method per commit, no refactors).

## Verification at the end of the plan

After commit 30:

- Every menu item in `main.rs` routes to a real handler (no `"not yet implemented"` println
  arms — Tier 4 items keep their placeholder arms and have their `…` stripped from the menu
  label).
- The list of "not yet implemented" handlers shrinks from ~80 today to ~15 (the Tier 4
  items), each with a doc comment pointing at the owning phase.
- `cargo build --release` is clean on the same Windows toolchain that builds the current
  C# release (`build-release-rust.ps1`).
- All `examples/*_test.rs` pass (the ones added in Tier 2/3 plus the existing
  `spell_checker_test.rs`, `sapi5_test.rs`, `preferences_db_test.rs`, `language_tool_server_
  test.rs`, `ai_providers_test.rs`, `addon_manager_test.rs`, `chm.rs` use site, etc.).
- `rust/scanmaster-app/examples/` now contains real UIA structural checks for every new
  dialog window class, ensuring the dialogs ship with NVDA-readable control trees.
- The Rust installer's `Output/` directory produces a working portable build that launches
  `scanmaster-launcher.exe` → `scanmaster-app.exe`, opens a document, and exercises one
  dialog from each tier end-to-end. This is the same e2e harness
  `docs/plan-rust-rewrite-feasibility.md` calls out for Phase 7; it now extends to dialogs.
