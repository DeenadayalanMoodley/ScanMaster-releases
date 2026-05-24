---
mode: agent
description: Scan Master word processor — iterative build plan. Attach this file when continuing work on Scan Master so the agent has full context of decisions, conventions, phase structure, and what has already been built.
tools:
  - create_file
  - replace_string_in_file
  - multi_replace_string_in_file
  - read_file
  - run_in_terminal
  - get_errors
  - file_search
  - grep_search
---

# Scan Master Word Processor — Build Plan

## Project Identity
- **Name**: Scan Master
- **Type**: Accessible rich-text word processor, Single Document Interface (SDI)
- **Language**: Python 3.x
- **GUI framework**: wxPython 4.2.x
- **Primary accessibility target**: Windows screen readers (Narrator, NVDA, JAWS) via MSAA/UIA
- **Repository**: Scan Master
- **Project root (git)**: `d:\Projects\Scan Master\`
- **venv**: `d:\Projects\Scan Master\.venv\`

---

## File Structure

```
Scan Master/             <- git root
  LICENSE
  main.py            <- entry point
  requirements.txt
  scan_master.spec       <- PyInstaller spec for portable USB build
  scan_master/
    __init__.py
    app.py           <- wx.App subclass, locale, wx.FileHistory
    editor.py        <- wx.TextCtrl (TE_RICH2 / RICHEDIT50W) wrapper, accessible to screen readers
    ids.py           <- all wx ID constants centralised
    main_frame.py    <- wx.Frame, composes all components; format dispatch open/save
    menubar.py       <- all 8 menus (File, Edit, View, Insert, Format, Tools, Scan, Help)
    statusbar.py     <- custom wx.StatusBar (4 fields)
    toolbar.py       <- Standard + Formatting toolbars
    styles.py        <- StyleRegistry: built-in styles + user-creatable custom styles
    dialogs.py       <- ParagraphDialog, StylesDialog, ScanDialog
    utils/
      __init__.py
      app_paths.py   <- get_app_dir(), get_config_path(), find_tool(); PyInstaller-aware
    formats/
      __init__.py
      document_model.py  <- Scan MasterDocument dataclass; to_xml()/from_xml() via ElementTree
      axf_format.py      <- AXFWriter/AXFReader; ZIP container (.smf) read/write
      rtf_bridge.py      <- RTF helpers for import path
      docx_format.py     <- DOCX import + export (python-docx + Pandoc)
      odt_format.py      <- ODT import + export (odfpy + Pandoc)
      pdf_format.py      <- PDF import text-extract (PyMuPDF), export (reportlab)
      chm_format.py      <- CHM import only (hh.exe -decompile; Windows only)
      image_format.py    <- Image open, embed as \pict RTF (Pillow)
      pandoc_bridge.py   <- Optional Pandoc detection + convert(); uses find_tool("pandoc")
    scan/
      __init__.py
      wia_scanner.py     <- WIA scanning via pywin32/win32com; Windows only
      ocr_handler.py     <- pytesseract OCR wrapper; gracefully disabled; uses find_tool("tesseract")
  docs/
    PRD.md
    plan.prompt.md   <- this file
```

---

## Phase 1 — Accessible Shell (complete)

### Goal
Complete, runnable, accessible skeleton. No business logic for spell-check, table insertion, etc. — stubs only.

### Phase 1A — Environment & Project Structure
- [x] `requirements.txt` — wxPython>=4.2.0, pyenchant (future), Pillow (future)
- [x] `scan_master/__init__.py`
- [x] `scan_master/ids.py` — centralised `wx.NewIdRef()` constants; `wx.ID_*` used where available
- [x] `main.py` — instantiates `Scan MasterApp`, calls `MainLoop()`

### Phase 1B — Core UI
- [x] `scan_master/app.py` — `wx.App` subclass; app name, locale, `wx.Config`
- [x] `scan_master/editor.py` — `wx.TextCtrl(wx.TE_RICH2)` wrapper; accessible name = "Document Editor"; full UIA/MSAA via native RICHEDIT50W
- [x] `scan_master/statusbar.py` — `wx.StatusBar`; 4 fields: document status, cursor position, word count, zoom level

### Phase 1C — Menus & Toolbars
- [x] `scan_master/menubar.py` — all 7 menus; `wx.FileHistory` in File > Recent Files
- [x] `scan_master/toolbar.py` — Standard + Formatting toolbars; all buttons have `SetToolShortHelp` + `SetToolLongHelp`

### Phase 1D — Main Frame & Wiring
- [x] `scan_master/main_frame.py` — composes all components; View toggles persisted via `wx.Config`; frame title = `"Scan Master — [filename] *"` on dirty state

### Phase 1E — Documentation
- [x] `docs/PRD.md`
- [x] `docs/plan.prompt.md` (this file)

---

## Menu Specification

### File
New (`Ctrl+N`), Open (`Ctrl+O`), —, Save (`Ctrl+S`), Save As (`Ctrl+Shift+S`), —, Recent Files (submenu, wx.FileHistory, 10 entries), —, Page Setup, Print Preview, Print (`Ctrl+P`), —, Exit (`Alt+F4`)

### Edit
Undo (`Ctrl+Z`), Redo (`Ctrl+Y`), —, Cut (`Ctrl+X`), Copy (`Ctrl+C`), Paste (`Ctrl+V`), Paste Special (`Ctrl+Shift+V`), —, Select All (`Ctrl+A`), —, Find (`Ctrl+F`), Find & Replace (`Ctrl+H`)

### View
Toolbars submenu: Standard (checkitem), Formatting (checkitem); Status Bar (checkitem); —; Draft View, Print View, Web View, Outline View; —; Zoom In (`Ctrl++`), Zoom Out (`Ctrl+-`), Reset Zoom (`Ctrl+0`)

### Insert
Table, —, Tab Stop, Paragraph Break, Page Break, —, Image, Symbol, Hyperlink (`Ctrl+K`), —, Footnote, Endnote, —, Date/Time

### Format
Bold (`Ctrl+B`), Italic (`Ctrl+I`), Underline (`Ctrl+U`), Strikethrough (`Ctrl+Shift+K`), —, Font, Paragraph, Bullets & Numbering, Borders & Shading, —, Styles

### Tools
Spell Check (`F7`), Dictionary Lookup (`Ctrl+Shift+D`), —, Word Count (`Ctrl+Shift+W`), —, Preferences (`Ctrl+,`)

### Scan
Scan Document (`Ctrl+Shift+Q`), —, Scan Settings; menu hidden on non-Windows platforms

### Help
User Manual (`F1`), Quick Start Guide, Keystroke Reference, —, About Scan Master

---

## Toolbar Specification

### Standard Toolbar
[New] [Open] [Save] | [Cut] [Copy] [Paste] | [Select All] | [Undo] [Redo]

### Formatting Toolbar
[Font name combobox] [Font size combobox] | [Bold] [Italic] [Underline] | [Heading 1-6 dropdown] | [Styles dropdown]
- Font name / size use `wx.ToolBar.AddControl(wx.ComboBox(...))`
- All toggle buttons use `wx.ITEM_CHECK`

---

## Accessibility Conventions
- Use `wx.ID_*` standard IDs wherever wx provides them (aids MSAA/UIA role mapping)
- Every toolbar button: `SetToolShortHelp(id, label)` + `SetToolLongHelp(id, description)`
- View checkitems: use `wx.ITEM_CHECK`; checked state announced by screen readers automatically
- Frame title format: `"Scan Master — [filename] *"` (asterisk = unsaved changes)
- **Editor widget: `wx.TextCtrl(wx.TE_RICH2)`** — maps to native RICHEDIT50W which implements `ITextProvider` (UIA) and `IAccessibleText` (MSAA). Screen readers announce characters as typed and track caret position. `wx.richtext.RichTextCtrl` must NOT be used — it is custom-drawn with no UIA/MSAA text-provider implementation.
- Alt key menu activation: handled via `EVT_CHAR_HOOK` + `_on_editor_key_up`; SC_KEYMENU posted on Alt *release* (not key-down) so Alt+key combos work normally
- All dialogs: explicit tab order, every control has a label or `SetName()`

---

## Key Implementation Notes
- **Portability**: `wx.Config(APP_NAME)` replaced with `wx.FileConfig(appName=APP_NAME, localFilename=str(get_config_path()))`; `get_config_path()` returns `app_dir / "scan_master.ini"`; `app_dir` is `Path(sys._MEIPASS).parent` in a PyInstaller bundle, else the git root resolved from `__file__`
- `wx.FileConfig` key prefix: `/Scan Master/`
- Toolbar visibility keys: `/Scan Master/View/StandardToolbar` (bool), `/Scan Master/View/FormattingToolbar` (bool)
- Status bar visibility key: `/Scan Master/View/StatusBar` (bool)
- Recent files: `wx.FileHistory(maxFiles=10)` saved to `wx.FileConfig`
- **Native on-disk format: `.smf`** (ZIP container: `document.rtf` + `metadata.xml` + `styles.xml` + `images/`); RICHEDIT50W loads/saves RTF internally; the `.smf` layer wraps the RTF bytes
- **Legacy `.rtf` open**: `LoadFile` directly into RICHEDIT50W; user offered to save as `.smf` on next Save
- **Format dispatch**: `_open_document(path)` and `_save_document(path)` in `main_frame.py` route by file extension to the correct module in `scan_master/formats/`
- **Pandoc sidecar**: `find_tool("pandoc")` checks `<app_dir>/tools/pandoc.exe` first, then `shutil.which("pandoc")`; placing `pandoc.exe` in `tools/` enables conversions without a system-wide install
- **Tesseract sidecar**: same pattern via `find_tool("tesseract")`; `pytesseract.pytesseract.tesseract_cmd` set to the located path before any OCR call
- **Zoom: `EM_SETZOOM` (0x04E1) via `ctypes.windll.user32.SendMessageW`** — natively supported by RICHEDIT50W. `RichTextCtrl.SetScale()` must not be used (that was for the old RichTextCtrl).
- Font dialog: `wx.FontDialog`; Paragraph dialog: custom `ParagraphDialog` in `scan_master/dialogs.py`; `wx.richtext.RichTextFormattingDialog` is NOT used (requires `RichTextCtrl`)
- Styles storage: `/Scan Master/Styles/` key in `wx.FileConfig` (`scan_master.ini`); stored as JSON string (list of style dicts); built-in styles regenerated at startup
- Bullets: `EM_SETPARAFORMAT` (message 0x0443) with `PARAFORMAT2.wNumbering = PFN_BULLET`; ctypes-only; platform-guarded with `sys.platform == 'win32'`
- **Format menu Bold/Italic/Underline use custom IDs** (`ID_FORMAT_BOLD/ITALIC/UNDERLINE`): `wx.ID_BOLD` etc. are wx stock IDs that RICHEDIT50W intercepts when it has focus, consuming the `WM_COMMAND` before the frame handler runs. Custom IDs bypass this. Toolbar keeps `wx.ID_BOLD` etc. because `EVT_TOOL` is not affected.
- **Format menu check state via `EVT_MENU_OPEN`**: `EVT_UPDATE_UI` for the new custom IDs works, but as belt-and-braces `_on_menu_open` also calls `Check()` directly on stored `wx.MenuItem` refs (`_mi_bold`, `_mi_italic`, `_mi_underline`) every time any menu opens.
- **`is_bold()` / `is_italic()` / `is_underline()` use `EM_GETCHARFORMAT(SCF_SELECTION)`**: the authoritative RICHEDIT50W query; correct at end-of-document, after explicit format toggles, and at any caret position. `GetStyle(insertion_point)` fails silently at end-of-document.
- **`EM_SETCHARFORMAT(SCF_SELECTION)` for no-selection toggle**: `SetDefaultStyle` only updates wx's cache; `EM_SETCHARFORMAT` updates RICHEDIT's internal typing format so the next typed character inherits the toggled style and `EM_GETCHARFORMAT` reflects it immediately.
- **All `SendMessageW` struct pointers use `ctypes.byref()`**: `ctypes.addressof()` returns a plain Python `int`; without `argtypes`, ctypes defaults to `c_int` (32-bit), overflowing any 64-bit address. `byref()` always marshals a correctly-sized pointer.
- Toolbar format sync: `EVT_UPDATE_UI` bound on `MainFrame` for Bold/Italic/Underline toggle buttons; `is_bold()`/`is_italic()`/`is_underline()` use `EM_GETCHARFORMAT(SCF_SELECTION)`
- Paragraph/Style dialogs: `ParagraphDialog` and `StylesDialog` in `scan_master/dialogs.py`
- Save-As file type enforcement: `wx.FileDialog.GetFilterIndex()` determines extension; `.rtf` for index 0, `.txt` for index 1
- Spell check: `pyenchant` — listed in requirements but not wired until Phase 2
- Dirty-flag startup: `wx.CallAfter(_finish_startup)` calls `DiscardEdits()` on first event-loop iteration; `EVT_TEXT` gated by `_doc_ready` flag
- Empty-document close: `_prompt_save_if_dirty` checks `GetValue().strip()`; bypasses save prompt when content is empty
- Alt key handling: `_on_char_hook` (frame-level) tracks `_alt_pending`; `_on_editor_key_up` posts SC_KEYMENU on lone-Alt release; Alt+F4 forwarded to `self.Close()` explicitly

---

## Decisions Log
| Decision | Rationale |
|---|---|
| Single file per module (not split into sub-packages) | Keeps Phase 1 focused; refactor later if needed |
| `.rtf` as native format | RICHEDIT50W natively reads/writes RTF via `LoadFile`/`SaveFile`; no external serialiser needed |
| `wx.TextCtrl(wx.TE_RICH2)` not `wx.richtext.RichTextCtrl` | RICHEDIT50W implements `ITextProvider`/`IAccessibleText`; RichTextCtrl does not — screen readers were blind to the editor |
| `pyenchant` in requirements but not wired | Avoids hard install dep in Phase 1 |
| Zoom via `EM_SETZOOM` (ctypes) | RICHEDIT50W Win32 message; only correct zoom API for this control |
| Draft/Web/Print/Outline views as stubs | Full implementation is Phase 5 |
| Formatting toolbar comboboxes in toolbar (not statusbar) | Standard word processor UX; test with Narrator |
| `wx.ID_BOLD/ITALIC/UNDERLINE` not used as Format menu IDs | Those stock IDs are intercepted by RICHEDIT50W when it has focus; our `EVT_MENU` handler was never reached. Custom IDs (`ID_FORMAT_BOLD` etc.) bypass the interception. Toolbar keeps stock IDs as `EVT_TOOL` is unaffected. |
| `EVT_MENU_OPEN` for Format menu check state | `EVT_UPDATE_UI` for stock IDs is unreliable with a focused TextCtrl on Windows; calling `Check()` directly on stored `wx.MenuItem` refs in `EVT_MENU_OPEN` is guaranteed |
| `EM_GETCHARFORMAT(SCF_SELECTION)` for bold/italic/underline query | `GetStyle(insertion_point)` silently fails at end-of-document; `EM_GETCHARFORMAT` is the authoritative RICHEDIT50W query |
| `EM_SETCHARFORMAT(SCF_SELECTION)` for no-selection toggle | `SetDefaultStyle` only updates wx's cache; `EM_SETCHARFORMAT` updates RICHEDIT's internal typing format immediately |
| `ctypes.byref()` instead of `ctypes.addressof()` for `SendMessageW` struct args | `addressof()` returns a 64-bit int truncated to `c_int` (32-bit) by default; `byref()` is always a correctly-sized pointer |
| Alt+F4 forwarded via `self.Close()` in `_on_char_hook` | RICHEDIT50W consumes WM_SYSKEYDOWN so Windows never sees Alt+F4 without explicit forwarding |
| Dirty flag gated by `_doc_ready` + `wx.CallAfter` | RICHEDIT50W fires EVT_TEXT during its own Win32 init; must discard that before marking document as ready |
| Empty-content check before save prompt | If user types then deletes all text, `IsModified()` is True but there is nothing to save |
| Tables deferred to Phase 3 | RICHEDIT50W does not expose a table API; table support requires raw RTF generation — out of scope for Phase 2 |
| Bullets via `EM_SETPARAFORMAT` / `PARAFORMAT2` | The only correct API for paragraph-level bullet formatting in RICHEDIT50W; `wx.richtext.RichTextAttr` is not used |
| Named styles persisted as JSON in `wx.Config` | Simple, human-readable, requires no extra deps; user styles survive restarts |
| `wx.richtext.RichTextFormattingDialog` replaced | That dialog requires `RichTextCtrl`; Phase 2 uses `wx.FontDialog` + custom `ParagraphDialog` and `StylesDialog` |
| `wx.Config` to `wx.FileConfig` | `wx.Config` defaults to the Windows registry; `wx.FileConfig` with a path relative to the application directory makes the app fully portable with no registry footprint |
| `.smf` ZIP container as native format | RTF is kept as RICHEDIT50W's internal format; wrapping it in a ZIP alongside `metadata.xml` and `styles.xml` gives a document-portable format without needing an external RTF serialiser |
| PyInstaller `--onedir` not `--onefile` | `--onefile` extracts to `%TEMP%` on every launch, making writes occur outside the removable drive; `--onedir` keeps everything in one folder that can live entirely on the USB stick |
| TWAIN excluded; WIA via `pywin32` used instead | The `twain` PyPI package targets Python 2.6/2.7 32-bit and is abandoned; Windows Image Acquisition (WIA) COM API via `pywin32` is the correct Windows 10/11 scanning interface |
| `pychm` excluded; `hh.exe -decompile` used instead | `pychm` has no pre-built Windows wheel and requires compiling `chmlib`; `hh.exe -decompile` is built into Windows and requires no install |
| `fpdf2` excluded | `fpdf2` requires Python 3.10+; `reportlab` is used for PDF export and supports Python 3.9+ |
| All optional dependencies degrade gracefully | Features (DOCX, ODT, PDF, OCR, scanning) show an informative disabled state rather than crashing when their library or tool is absent |

---

## Phase Roadmap

| Phase | Focus |
|---|---|
| 1 — Accessible Shell | (complete) Project structure, menus, toolbars, status bar, accessible editor, file open/save, RTF format |
| 2 — Full Formatting | (complete) Fix broken format handlers; bullets, named styles, toolbar font population, EVT_UPDATE_UI, Save As enforcement; Format menu check state; ctypes byref fix |
| 3 — Rich Content | (complete) Table insertion (custom RTF), image insertion, footnotes/endnotes, hyperlinks, symbols |
| 4 — Core Editing Tools | (complete) Find & Replace (wx.FindReplaceDialog + editor backend), spell check (pyenchant, SpellCheckDialog), Word Count dialog, Preferences dialog with in-app Hunspell dictionary downloader |
| P — Portability Foundation | `wx.Config` to `wx.FileConfig` (`scan_master.ini`); `utils/app_paths.py`; `find_tool()` sidecar; PyInstaller spec; no registry writes |
| 5 — XML Format + Multi-Format + Scanning | Scan MasterDocument model; `.smf` ZIP container; format dispatch; DOCX/ODT/PDF/CHM import + export; image file open; Scan menu + WIA + OCR |
| 6 — Print & Export | Print, Print Preview, Page Setup; HTML export via Pandoc |
| 7 — Document Structure | Outline view, document themes, table of contents |
| 8 — QA & Accessibility Audit | Screen reader testing matrix (Narrator, NVDA, JAWS), WCAG 2.1 AA audit, bug fixes |

---

## Phase 1 Verification Checklist
- [x] `pip install -r requirements.txt` completes in `.venv`
- [x] `python main.py` opens window titled "Scan Master"
- [x] All 7 top-level menus present with correct items and accelerators
- [x] Both toolbars visible; toggleable from View > Toolbars; state persists on relaunch
- [x] Status bar visible; toggleable from View menu; state persists
- [x] Typing in editor works; Bold/Italic/Underline buttons apply formatting to selected text
- [x] File > New clears editor; File > Open shows open dialog; File > Save As shows save dialog
- [x] Windows Narrator reads menu item names, toolbar button tooltips, and announced characters as typed
- [x] Alt pressed and released alone activates the menu bar
- [x] Alt+F4 closes the application without activating the menu bar
- [x] Fresh application launch produces no save prompt on close
- [x] Typing and deleting all text produces no save prompt on close

---

## Phase 2 — Full Formatting (complete)

### Goal
All formatting menu and toolbar handlers work correctly using the native RICHEDIT50W / TE_RICH2 API. Named styles system with user-creatable styles. Bullets via EM_SETPARAFORMAT. Toolbar font controls fully functional with EVT_UPDATE_UI sync. Format menu Bold/Italic/Underline check state correct. ctypes pointer overflow resolved.

### Phase 2A — Fix Bold / Italic / Underline Handlers (`scan_master/main_frame.py`)
- [x] `on_format_bold` — change `editor.ApplyBoldToSelection()` → `editor.apply_bold()`
- [x] `on_format_italic` — change `editor.ApplyItalicToSelection()` → `editor.apply_italic()`
- [x] `on_format_underline` — change `editor.ApplyUnderlineToSelection()` → `editor.apply_underline()`

### Phase 2B — Extend Editor API (`scan_master/editor.py`)
- [x] `apply_strikethrough()` — toggle strikethrough on selection via `wx.TextAttr.SetFontStrikethrough()`
- [x] `apply_font(font: wx.Font)` — apply font family/size/style to selection via `wx.TextAttr`
- [x] `apply_alignment(alignment: int)` — set paragraph alignment (`wx.TEXT_ALIGNMENT_*`)
- [x] `apply_paragraph_spacing(before: int, after: int, line: int)` — set paragraph spacing via `wx.TextAttr`
- [x] `apply_indent(left: int, right: int, first: int)` — set paragraph indent via `wx.TextAttr`
- [x] `apply_bullets()` / `remove_bullets()` — via `EM_SETPARAFORMAT` / `PARAFORMAT2` ctypes
- [x] `has_bullets()` — query current paragraph bullet state via `EM_GETPARAFORMAT`
- [x] `get_char_attr() -> wx.TextAttr` — return `wx.TextAttr` at cursor position

### Phase 2C — Named Styles System (`scan_master/styles.py`)
- [x] `StyleRegistry` class — holds built-in styles + user styles
- [x] Built-in styles: Normal, Heading 1–6, Quote, Code
- [x] User style CRUD: `add_style()`, `update_style()`, `delete_style(name)`
- [x] Persist user styles to `/Scan Master/Styles/` key in `wx.Config` as JSON
- [x] Load styles on `StyleRegistry.__init__`; provide `apply_style(editor, name)` method

### Phase 2D — Toolbar Font Controls (`scan_master/toolbar.py`)
- [x] Populate font-name combobox from `wx.FontEnumerator.GetFacenames()` on toolbar creation
- [x] Sort font names alphabetically; set default to "Arial" or first available

### Phase 2E — Fix Toolbar Font Handlers (`scan_master/main_frame.py`)
- [x] `on_tb_font_name` — read selected name from combobox; call `editor.apply_font(...)` with updated face name
- [x] `on_tb_font_size` — read value from size combobox; call `editor.apply_font(...)` with updated point size
- [x] `on_tb_style` — look up style in `StyleRegistry`; call `style_registry.apply_style(editor, name)`

### Phase 2F — Fix Format Menu Handlers (`scan_master/main_frame.py`)
- [x] `on_format_strikethrough` — call `editor.apply_strikethrough()`
- [x] `on_format_font` — open `wx.FontDialog`; on OK call `editor.apply_font(dlg.GetFontData().GetChosenFont())`
- [x] `on_format_paragraph` — open `ParagraphDialog`; on OK call editor alignment/spacing/indent methods
- [x] `on_format_bullets` — call `editor.apply_bullets()` or `editor.remove_bullets()` based on `has_bullets()`
- [x] `on_format_styles` — open `StylesDialog`

### Phase 2G — New Dialogs (`scan_master/dialogs.py`)
- [x] `ParagraphDialog` — alignment radio buttons, indent spinners, spacing spinners; pre-populated from current paragraph `wx.TextAttr`
- [x] `StylesDialog` — list of all styles; New/Edit/Delete buttons; apply selected style to selection on OK

### Phase 2H — EVT_UPDATE_UI Sync (`scan_master/main_frame.py`)
- [x] Bind `EVT_UPDATE_UI` for Bold toggle: check `editor.is_bold()` (uses `EM_GETCHARFORMAT(SCF_SELECTION)`)
- [x] Bind `EVT_UPDATE_UI` for Italic toggle: check `editor.is_italic()`
- [x] Bind `EVT_UPDATE_UI` for Underline toggle: check `editor.is_underline()`

### Phase 2I — Save As File Type Enforcement (`scan_master/main_frame.py`)
- [x] In `_do_save_as`: after dialog OK, read `dlg.GetFilterIndex()`; enforce `.rtf` for index 0, `.txt` for index 1

### Phase 2J — Documentation & Commit
- [x] Update `docs/plan.prompt.md` Phase 2 checkboxes
- [x] Commit: `feat: Phase 2 - full formatting`
- [ ] Push to origin/main

### Phase 2K — Format Menu Bold/Italic/Underline Bug Fixes
- [x] Add `ID_FORMAT_BOLD`, `ID_FORMAT_ITALIC`, `ID_FORMAT_UNDERLINE` custom IDs to `scan_master/ids.py`; document why stock IDs cannot be used
- [x] Update `scan_master/menubar.py` Format menu to use custom IDs for Bold/Italic/Underline `AppendCheckItem` and `EVT_MENU` bindings; store `frame._mi_bold`, `frame._mi_italic`, `frame._mi_underline` references
- [x] Add `EVT_MENU_OPEN` binding in `scan_master/main_frame.py`; `_on_menu_open` handler calls `Check()` directly on stored `wx.MenuItem` refs
- [x] Add `EVT_UPDATE_UI` bindings for the new custom IDs (toolbar keeps `wx.ID_BOLD` etc.)
- [x] Add `_CHARFORMATW` struct + char-format constants (`_EM_GETCHARFORMAT`, `_EM_SETCHARFORMAT`, `_SCF_SELECTION`, `_CFE_*`, `_CFM_*`) to `__WXMSW__` ctypes block in `scan_master/editor.py`
- [x] Add `is_bold()`, `is_italic()`, `is_underline()` methods using `EM_GETCHARFORMAT(SCF_SELECTION)`
- [x] Add `_get_cf_effects()` helper; fix no-selection path in `_toggle_font_style()` to use `EM_SETCHARFORMAT(SCF_SELECTION)`
- [x] Fix all `SendMessageW` struct pointer arguments: replace `ctypes.addressof()` with `ctypes.byref()` throughout `scan_master/editor.py`
- [x] Commit: `fix: make Format menu Bold/Italic/Underline work correctly`

---

## Phase 2 Verification Checklist
- [x] `python main.py` opens without error; all Phase 1 features still work
- [x] Format > Bold/Italic/Underline apply correct formatting (no `AttributeError`)
- [x] Format > Strikethrough toggles strikethrough on selection
- [x] Format > Font opens `wx.FontDialog`; confirming applies font to selection
- [x] Format > Paragraph opens `ParagraphDialog`; applying changes alignment/indent/spacing
- [x] Format > Bullets & Numbering toggles bullet list via `EM_SETPARAFORMAT`
- [x] Formatting toolbar font-name combobox populated with system fonts on startup
- [x] Selecting font name from toolbar applies font to selection
- [x] Entering font size in toolbar applies size to selection
- [x] Bold/Italic/Underline toolbar buttons reflect cursor formatting (EVT_UPDATE_UI)
- [x] Styles dropdown lists all built-in styles; selecting one applies it to current paragraph
- [x] Format > Styles opens `StylesDialog`; user can create, edit, delete custom styles; changes persist
- [x] File > Save As: RTF filter saves `.rtf`; TXT filter saves `.txt`
- [x] Windows Narrator announces Bold/Italic/Underline button pressed/not-pressed state
- [x] Format > Bold fires `on_format_bold` when editor has focus (custom ID bypasses RICHEDIT50W stock-ID interception)
- [x] Format > Bold menu item shows check mark when cursor is in bold text; no check mark otherwise

---

## Phase 3 — Rich Content (complete)

### Goal
Table insertion via custom RTF generation and EM_STREAMIN. Image insertion via Pillow + `\pict` RTF embedding. Hyperlink insertion via RTF `\field` markup. Footnote and endnote insertion as inline annotations. Symbol picker dialog.

### Phase 3A — Table Insertion (`scan_master/dialogs.py`, `scan_master/main_frame.py`)
- [x] `TableDialog` — rows spinner, columns spinner, header-row checkbox; all controls labelled; logical tab order
- [x] `on_insert_table` in `main_frame.py` — open `TableDialog`; generate RTF table via `_stream_rtf_at_selection`; bold first row when header option is set; plain-text ASCII fallback on non-Windows

### Phase 3B — Image Insertion (`scan_master/editor.py`, `scan_master/main_frame.py`)
- [x] `insert_image(path)` in `Scan MasterEditor` — Pillow open; convert to RGB BMP; embed as RTF `\pict\dibitmap` via `_stream_rtf_at_selection`; gracefully returns False if Pillow not installed
- [x] `_stream_rtf_at_selection(rtf_bytes)` helper — `EM_STREAMIN` with `SFF_SELECTION | SF_RTF`; EDITSTREAM callback pattern; `ctypes.byref()` for struct pointer
- [x] `on_insert_image` in `main_frame.py` — native `wx.FileDialog` for image files; calls `editor.insert_image()`; shows informative error if Pillow absent

### Phase 3C — Hyperlink Insertion (`scan_master/dialogs.py`, `scan_master/main_frame.py`)
- [x] `HyperlinkDialog` — display text field (pre-populated from selection), URL field; logical tab order
- [x] `on_insert_hyperlink` in `main_frame.py` — open `HyperlinkDialog`; insert RTF `\field\fldinst HYPERLINK\fldrslt` via `_stream_rtf_at_selection`; plain-text `display <url>` fallback on non-Windows or on stream failure

### Phase 3D — Footnote & Endnote (`scan_master/dialogs.py`, `scan_master/main_frame.py`)
- [x] `NoteDialog` — shared dialog for both note types; `note_type` arg controls title and label; multi-line text area; logical tab order
- [x] `on_insert_footnote` — open `NoteDialog("Footnote")`; insert `[Footnote: <text>]` at caret
- [x] `on_insert_endnote` — open `NoteDialog("Endnote")`; insert `[Endnote: <text>]` at caret

### Phase 3E — Symbol Picker (`scan_master/dialogs.py`, `scan_master/main_frame.py`)
- [x] `SymbolDialog` — block selector (17 Unicode blocks); character grid (`wx.ListCtrl` report view, 16 chars/row); code-point + Unicode name info label; double-click activates OK
- [x] `on_insert_symbol` — open `SymbolDialog`; write selected character to editor

### Phase 3 Verification Checklist
- [ ] Insert > Table opens `TableDialog`; confirming inserts RTF table with border lines; Narrator announces the dialog controls
- [ ] Header row checkbox: first row renders bold
- [ ] Insert > Image opens file dialog; choosing a PNG/JPG embeds the image inline; informative error shown if Pillow is absent
- [ ] Insert > Hyperlink opens `HyperlinkDialog` pre-populated with selected text; confirming inserts a clickable RTF hyperlink field
- [ ] Insert > Footnote opens `NoteDialog`; text entered appears as `[Footnote: …]` in the document
- [ ] Insert > Endnote opens `NoteDialog`; text entered appears as `[Endnote: …]` in the document
- [ ] Insert > Symbol opens `SymbolDialog`; switching block reloads the grid; selecting a character and clicking OK inserts it; Narrator announces the selected code point and name
- [ ] All new dialogs are keyboard-navigable; no controls without labels

---

## Phase 4 — Core Editing Tools (complete)

### Goal
Fully functional Find & Replace, interactive spell checking via pyenchant,
a proper Word Count dialog, and a multi-page Preferences dialog.

### Phase 4A — Find & Replace backend (`scan_master/editor.py`)
- [x] `find_text(find_str, flags)` — regex-backed search; honours `FR_DOWN`, `FR_MATCHCASE`, `FR_WHOLEWORD`; wraps around; selects and scrolls to match
- [x] `replace_selection(replacement)` — replaces current RICHEDIT50W selection
- [x] `replace_all(find_str, replacement, flags)` — per-match `Replace()` calls from end to start; preserves undo history; returns count

### Phase 4B — Find & Replace dialog (`scan_master/main_frame.py`)
- [x] `_find_data: wx.FindReplaceData` and `_find_dlg: wx.FindReplaceDialog` state on `MainFrame`
- [x] `_show_find_replace(replace_mode)` — opens native `wx.FindReplaceDialog` modeless; raises if already open
- [x] `EVT_FIND` / `EVT_FIND_NEXT` → `_on_find` — calls `editor.find_text()`; informative message on no-match
- [x] `EVT_FIND_REPLACE` → `_on_find_replace` — replaces current match then advances
- [x] `EVT_FIND_REPLACE_ALL` → `_on_find_replace_all` — calls `editor.replace_all()`; reports count
- [x] `EVT_FIND_CLOSE` → `_on_find_close` — destroys dialog, clears reference
- [x] `_on_close` updated to destroy find dialog before frame teardown
- [x] `on_edit_find` and `on_edit_find_replace` stubs replaced

### Phase 4C — Word Count dialog (`scan_master/dialogs.py`, `scan_master/main_frame.py`)
- [x] `WordCountDialog` — modal; shows Words, Characters (with spaces), Characters (without spaces), Lines, Paragraphs; every value has `SetName()` for screen reader announcement
- [x] `on_tools_word_count` stub replaced with `WordCountDialog` open/show/destroy

### Phase 4D — Spell Check dialog (`scan_master/dialogs.py`, `scan_master/main_frame.py`)
- [x] `SpellCheckDialog` — iterates misspelled words from `[A-Za-z']+` tokeniser; Ignore / Ignore All / Add to Dictionary / Change / Change All; suggestions from `enchant.Dict.suggest()`; misspelled word highlighted in editor
- [x] Graceful degradation: informative `wx.MessageBox` when pyenchant is absent or has no installed dictionary
- [x] `on_tools_spell_check` stub replaced; ImportError guard before opening dialog
- [x] `pyenchant>=3.2.0` uncommented in `requirements.txt`

### Phase 4E — Preferences dialog (`scan_master/dialogs.py`, `scan_master/main_frame.py`)
- [x] `PreferencesDialog` — two-page `wx.Notebook`: General (default font via `wx.FontPickerCtrl`, autosave interval spinner) and Spelling (language `wx.ComboBox` populated from `enchant.list_languages()` or built-in fallback)
- [x] Config keys: `Prefs/DefaultFont`, `Prefs/DefaultFontSize`, `Prefs/SpellLang`, `Prefs/AutosaveInterval`
- [x] `save_prefs()` writes all values to `wx.Config` and flushes
- [x] `on_tools_preferences` stub replaced

### Phase 4F — In-app dictionary downloader (`scan_master/dialogs.py`)
- [x] `_DICT_PATHS` class constant — maps 34 language tags to their LibreOffice dictionaries repo path prefixes
- [x] `_BASE_URL` class constant pointing to `https://raw.githubusercontent.com/LibreOffice/dictionaries/master/`
- [x] `_is_lang_installed(lang)` static method — calls `enchant.dict_exists(lang)`; returns `False` on any exception
- [x] `_get_lang_choices()` changed from `@staticmethod` to `@classmethod`; builds list from `_DICT_PATHS.keys()` (all downloadable languages) then merges `enchant.list_languages()` extras; previous `@staticmethod` only returned installed languages so the Download button was always disabled
- [x] `_get_dict_install_dir()` static method — walks the enchant package directory tree (`os.walk(os.path.dirname(enchant.__file__))`) and returns the first directory that contains a `.dic` file; falls back to searching for a `hunspell/` or `myspell/` subdirectory name; avoids `enchant.utils.get_default_base_dirs()` which is absent on pyenchant 3.x
- [x] `_btn_download` — `wx.Button` label `"&Download Dictionary"` with `SetName()` (accessibility A-04); placed right-aligned below the language combo box
- [x] `_update_download_btn()` — enables button when the selected language is not installed and enchant is present; disables with an explanatory tooltip otherwise
- [x] `_on_lang_changed` — bound to both `EVT_COMBOBOX` and `EVT_TEXT`; calls `_update_download_btn()` on every change
- [x] `_on_download_dict` — resolves install dir; looks up URL prefix from `_DICT_PATHS` (falls back to `<prefix>/<lang>` pattern); disables button; shows `wx.ProgressDialog`; downloads `.aff` then `.dic` on a daemon `threading.Thread`
- [x] `_on_download_success` — destroys progress dialog, re-evaluates button state, shows confirmation message
- [x] `_on_download_failed` — destroys progress dialog, removes partial files, re-evaluates button state, shows error message
- [x] Added `import os`, `import threading`, `import urllib.request` to `scan_master/dialogs.py`

## Phase 4 Verification Checklist
- [ ] `python main.py` opens without error; all Phase 1–3 features still work
- [ ] Edit > Find opens native Find dialog; Ctrl+F works; find wraps around; "not found" message shown when no match
- [ ] Edit > Find & Replace opens native dialog in replace mode; Replace replaces current match and advances; Replace All reports count; Ctrl+H works
- [ ] Find dialog raises (not duplicated) when already open; closes cleanly on X button
- [ ] Tools > Word Count opens WordCountDialog; correct counts for words, characters (with/without spaces), lines, paragraphs
- [ ] Tools > Spell Check with pyenchant installed: iterates errors, Ignore/Ignore All/Change/Change All/Add work correctly; completion message shown
- [ ] Tools > Spell Check without pyenchant: informative message shown, no crash
- [ ] Tools > Preferences opens PreferencesDialog with two tabs; OK saves to scan_master.ini; Cancel discards
- [ ] Preferences > Spelling tab: language already installed (e.g. en_US) — Download button is disabled with tooltip "'en_US' is already installed."
- [ ] Preferences > Spelling tab: selecting a language not yet installed — Download button becomes enabled with explanatory tooltip
- [ ] Pressing Download shows a two-step progress dialog; on success, confirmation message displayed and button becomes disabled
- [ ] Network failure during download: progress dialog closed, partial files cleaned up, error message shown, button re-enabled
- [ ] pyenchant absent: Download button disabled with tooltip explaining unavailability
- [ ] Windows Narrator announces all dialog controls in all four new dialogs
- [ ] Keyboard-only: all dialogs fully operable without a mouse

---

## Phase 4 Bugs Resolved

| Bug | Root Cause | Fix |
|---|---|---|
| Download button always disabled regardless of selected language | `_get_lang_choices()` called `enchant.list_languages()` which returns only already-installed languages; every item in the dropdown was installed so `_update_download_btn()` always disabled the button | Changed `_get_lang_choices()` to a `@classmethod` that builds the list from `_DICT_PATHS.keys()` (all 34 downloadable languages) then merges installed extras via `enchant.list_languages()` |
| "Cannot determine the dictionary install directory" error on every download attempt | `_get_dict_install_dir()` called `enchant.utils.get_default_base_dirs()` which does not exist on pyenchant 3.x | Replaced with `os.walk(os.path.dirname(enchant.__file__))` to find the first directory containing a `.dic` file — the `hunspell/` sub-folder that pyenchant ships its bundled dictionaries in |

---

## Phase P — Portability Foundation (planned)

### Goal
Remove all registry and `%APPDATA%` writes. Store all configuration in `scan_master.ini` next to the executable. Provide a `find_tool()` utility for optional external tool sidecar detection. Produce a PyInstaller `--onedir` distributable for USB deployment.

### Phase PA — App Paths Utility (`scan_master/utils/app_paths.py`)
- [ ] `get_app_dir() -> Path` — `Path(sys._MEIPASS).parent` in PyInstaller bundle; else git root resolved from `__file__`
- [ ] `get_config_path() -> Path` — `get_app_dir() / "scan_master.ini"`
- [ ] `find_tool(name: str) -> str | None` — checks `get_app_dir() / "tools" / f"{name}.exe"` (Windows), then `shutil.which(name)`

### Phase PB — wx.Config to wx.FileConfig (`scan_master/main_frame.py`)
- [ ] Replace `self._config = wx.Config(APP_NAME)` with `self._config = wx.FileConfig(appName=APP_NAME, localFilename=str(get_config_path()))`
- [ ] Import `get_config_path` from `scan_master.utils.app_paths`

### Phase PC — PyInstaller Spec (`scan_master.spec`)
- [ ] Create `scan_master.spec` — `--onedir`, `datas` includes `scan_master/`, `--name Scan Master`, `--windowed`
- [ ] Document build command: `pyinstaller scan_master.spec` produces `dist/Scan Master/`

## Phase P Verification Checklist
- [ ] `python main.py` opens without error; all Phase 1 + 2 features intact
- [ ] `scan_master.ini` created in project root on first launch; no registry keys written
- [ ] Window geometry, toolbar visibility, recent files, and styles all restored from `scan_master.ini` on relaunch
- [ ] `pyinstaller scan_master.spec` completes successfully; `dist/Scan Master/Scan Master.exe` launches
- [ ] `scan_master.ini` created in `dist/Scan Master/` on first launch from the bundle
- [ ] Copying `dist/Scan Master/` to a USB drive; `Scan Master.exe` runs on a machine without Python installed

---

## Phase 5 — XML Format + Multi-Format + Scanning (planned)

### Goal
Introduce `.smf` as the native on-disk format. Add a format dispatch layer and import/export modules for DOCX, ODT, PDF, CHM, and image files. Add a Scan menu with WIA scanner and OCR support. Depends on Phase P.

### Phase 5A — Scan MasterDocument Model + AXF Container
- [ ] `scan_master/formats/document_model.py` — `Scan MasterDocument` dataclass (`title`, `author`, `created`, `modified`, `keywords`, `description`); `to_xml() -> str`; `from_xml(xml_str) -> Scan MasterDocument`; uses `xml.etree.ElementTree` (stdlib)
- [ ] `scan_master/formats/axf_format.py` — `AXFWriter.save(doc, rtf_bytes, path)`; `AXFReader.open(path) -> tuple[Scan MasterDocument, bytes]`; ZIP members: `document.rtf`, `metadata.xml`, `styles.xml`, `images/`
- [ ] `scan_master/formats/pandoc_bridge.py` — `is_pandoc_available() -> bool`; `convert(src_path, from_fmt, to_fmt) -> str | None`; uses `find_tool("pandoc")`

### Phase 5B — File Pipeline Refactor (`scan_master/main_frame.py`)
- [ ] `_open_document(path)` — dispatch by extension: `.smf`, `.rtf`, `.docx`, `.odt`, `.pdf`, `.chm`, image exts
- [ ] `_save_document(path)` — dispatch by extension: `.smf`, `.rtf`, `.docx`, `.odt`, `.pdf`, `.txt`
- [ ] Update `wildcard` in `menubar.py` to include all supported formats; prime filter = `*.smf`
- [ ] Update `wx.FileHistory` to handle `.smf` as primary extension

### Phase 5C — DOCX + ODT Import/Export
- [ ] `scan_master/formats/docx_format.py` — `import_docx(path) -> bytes`; `export_docx(rtf_bytes, out_path)`
- [ ] `scan_master/formats/odt_format.py` — `import_odt(path) -> bytes`; `export_odt(rtf_bytes, out_path)`
- [ ] Add `python-docx>=1.0.0` and `odfpy>=1.4.0` to `requirements.txt`

### Phase 5D — PDF Import + Export
- [ ] `scan_master/formats/pdf_format.py` — `import_pdf(path) -> bytes` (PyMuPDF text extract); `export_pdf(rtf_bytes, out_path)` (Pandoc or reportlab)
- [ ] Add `PyMuPDF>=1.24.0` and `reportlab>=4.0.0` to `requirements.txt`

### Phase 5E — CHM Import (Windows only)
- [ ] `scan_master/formats/chm_format.py` — `import_chm(path) -> bytes`; `hh.exe -decompile` subprocess; HTML strip to RTF; `sys.platform == 'win32'` guard

### Phase 5F — Scanning + OCR
- [ ] `scan_master/scan/wia_scanner.py` — `list_devices() -> list[str]`; `acquire(device_id) -> PIL.Image`; `pywin32` WIA COM; Windows-only guard
- [ ] `scan_master/scan/ocr_handler.py` — `is_available() -> bool`; `ocr_image(img) -> str`; `find_tool("tesseract")`; graceful fallback
- [ ] `ScanDialog` in `scan_master/dialogs.py` — device picker + radio "Insert as Image" / "OCR to text" / "Both"; all controls labelled, logical tab order
- [ ] Scan menu in `scan_master/menubar.py`: Scan Document (`Ctrl+Shift+Q`), Scan Settings; hidden on non-Windows
- [ ] `ID_SCAN_DOCUMENT`, `ID_SCAN_SETTINGS` in `scan_master/ids.py`
- [ ] Add `pywin32>=306` and `pytesseract>=0.3.10` to `requirements.txt`

### Phase 5G — Image Format Opening
- [ ] `scan_master/formats/image_format.py` — `import_image(path) -> bytes`; Pillow open; embed as `\pict` RTF hex blob

## Phase 5 Verification Checklist
- [ ] Open `.smf` — loads correctly; save; reopen — content, metadata, and styles intact
- [ ] Open legacy `.rtf` — content loads; save as `.smf` — valid ZIP with `document.rtf` + `metadata.xml`
- [ ] Open `.docx` — text and basic formatting (bold, italic, headings) visible in editor
- [ ] Open `.odt` — text and basic formatting visible in editor
- [ ] Open `.pdf` — text extracted and visible in editor; user informed layout may differ
- [ ] Open `.chm` on Windows — text extracted from content pages and visible
- [ ] Open `.png` / `.jpg` — image inserted inline in document
- [ ] Scan Document (Windows, scanner attached) — ScanDialog lists device; both image and OCR paths work
- [ ] Place `pandoc.exe` in `<app_dir>/tools/` — DOCX export uses it without system PATH entry
- [ ] Scan menu absent from menu bar on non-Windows
- [ ] All new dialogs keyboard-navigable; Narrator announces all ScanDialog controls correctly
- [x] Pressing Ctrl+B with no selection toggles bold typing format; subsequent typed text is bold/not-bold accordingly
- [x] No `OverflowError` / `ctypes.ArgumentError` from `SendMessageW` on 64-bit Windows
