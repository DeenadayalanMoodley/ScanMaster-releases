---
mode: agent
description: ArcScan word processor — iterative build plan. Attach this file when continuing work on ArcScan so the agent has full context of decisions, conventions, phase structure, and what has already been built.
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

# ArcScan Word Processor — Build Plan

## Project Identity
- **Name**: ArcScan
- **Type**: Accessible rich-text word processor, Single Document Interface (SDI)
- **Language**: Python 3.x
- **GUI framework**: wxPython 4.2.x
- **Primary accessibility target**: Windows screen readers (Narrator, NVDA, JAWS) via MSAA/UIA
- **Repository**: DeenadayalanMoodley/ArcScan (branch: main)
- **Project root (git)**: `d:\Projects\ArcScan\`
- **venv**: `d:\Projects\ArcScan\.venv\`

---

## File Structure

```
ArcScan/             <- git root
  LICENSE
  main.py            <- entry point
  requirements.txt
  arcscan/
    __init__.py
    app.py           <- wx.App subclass, wx.Config, wx.FileHistory
    editor.py        <- wx.TextCtrl (TE_RICH2 / RICHEDIT50W) wrapper, accessible to screen readers
    ids.py           <- all wx ID constants centralised
    main_frame.py    <- wx.Frame, composes all components
    menubar.py       <- all 7 menus
    statusbar.py     <- custom wx.StatusBar (4 fields)
    toolbar.py       <- Standard + Formatting toolbars
    styles.py        <- StyleRegistry: built-in styles + user-creatable custom styles
    dialogs.py       <- ParagraphDialog, StylesDialog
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
- [x] `arcscan/__init__.py`
- [x] `arcscan/ids.py` — centralised `wx.NewIdRef()` constants; `wx.ID_*` used where available
- [x] `main.py` — instantiates `ArcScanApp`, calls `MainLoop()`

### Phase 1B — Core UI
- [x] `arcscan/app.py` — `wx.App` subclass; app name, locale, `wx.Config`
- [x] `arcscan/editor.py` — `wx.TextCtrl(wx.TE_RICH2)` wrapper; accessible name = "Document Editor"; full UIA/MSAA via native RICHEDIT50W
- [x] `arcscan/statusbar.py` — `wx.StatusBar`; 4 fields: document status, cursor position, word count, zoom level

### Phase 1C — Menus & Toolbars
- [x] `arcscan/menubar.py` — all 7 menus; `wx.FileHistory` in File > Recent Files
- [x] `arcscan/toolbar.py` — Standard + Formatting toolbars; all buttons have `SetToolShortHelp` + `SetToolLongHelp`

### Phase 1D — Main Frame & Wiring
- [x] `arcscan/main_frame.py` — composes all components; View toggles persisted via `wx.Config`; frame title = `"ArcScan — [filename] *"` on dirty state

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

### Help
User Manual (`F1`), Quick Start Guide, Keystroke Reference, —, About ArcScan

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
- Frame title format: `"ArcScan — [filename] *"` (asterisk = unsaved changes)
- **Editor widget: `wx.TextCtrl(wx.TE_RICH2)`** — maps to native RICHEDIT50W which implements `ITextProvider` (UIA) and `IAccessibleText` (MSAA). Screen readers announce characters as typed and track caret position. `wx.richtext.RichTextCtrl` must NOT be used — it is custom-drawn with no UIA/MSAA text-provider implementation.
- Alt key menu activation: handled via `EVT_CHAR_HOOK` + `_on_editor_key_up`; SC_KEYMENU posted on Alt *release* (not key-down) so Alt+key combos work normally
- All dialogs: explicit tab order, every control has a label or `SetName()`

---

## Key Implementation Notes
- `wx.Config` key prefix: `/ArcScan/`
- Toolbar visibility keys: `/ArcScan/View/StandardToolbar` (bool), `/ArcScan/View/FormattingToolbar` (bool)
- Status bar visibility key: `/ArcScan/View/StatusBar` (bool)
- Recent files: `wx.FileHistory(maxFiles=10)` saved to `wx.Config`
- **Native file format: `.rtf`** (Rich Text Format); `wx.TextCtrl.LoadFile`/`SaveFile` with the RICHEDIT50W control
- **Zoom: `EM_SETZOOM` (0x04E1) via `ctypes.windll.user32.SendMessageW`** — natively supported by RICHEDIT50W. `RichTextCtrl.SetScale()` must not be used (that was for the old RichTextCtrl).
- Font dialog: `wx.FontDialog`; Paragraph dialog: custom `ParagraphDialog` in `arcscan/dialogs.py`; `wx.richtext.RichTextFormattingDialog` is NOT used (requires `RichTextCtrl`)
- Styles storage: `/ArcScan/Styles/` key in `wx.Config`; stored as JSON string (list of style dicts); built-in styles regenerated at startup
- Bullets: `EM_SETPARAFORMAT` (message 0x0443) with `PARAFORMAT2.wNumbering = PFN_BULLET`; ctypes-only; platform-guarded with `sys.platform == 'win32'`
- **Format menu Bold/Italic/Underline use custom IDs** (`ID_FORMAT_BOLD/ITALIC/UNDERLINE`): `wx.ID_BOLD` etc. are wx stock IDs that RICHEDIT50W intercepts when it has focus, consuming the `WM_COMMAND` before the frame handler runs. Custom IDs bypass this. Toolbar keeps `wx.ID_BOLD` etc. because `EVT_TOOL` is not affected.
- **Format menu check state via `EVT_MENU_OPEN`**: `EVT_UPDATE_UI` for the new custom IDs works, but as belt-and-braces `_on_menu_open` also calls `Check()` directly on stored `wx.MenuItem` refs (`_mi_bold`, `_mi_italic`, `_mi_underline`) every time any menu opens.
- **`is_bold()` / `is_italic()` / `is_underline()` use `EM_GETCHARFORMAT(SCF_SELECTION)`**: the authoritative RICHEDIT50W query; correct at end-of-document, after explicit format toggles, and at any caret position. `GetStyle(insertion_point)` fails silently at end-of-document.
- **`EM_SETCHARFORMAT(SCF_SELECTION)` for no-selection toggle**: `SetDefaultStyle` only updates wx's cache; `EM_SETCHARFORMAT` updates RICHEDIT's internal typing format so the next typed character inherits the toggled style and `EM_GETCHARFORMAT` reflects it immediately.
- **All `SendMessageW` struct pointers use `ctypes.byref()`**: `ctypes.addressof()` returns a plain Python `int`; without `argtypes`, ctypes defaults to `c_int` (32-bit), overflowing any 64-bit address. `byref()` always marshals a correctly-sized pointer.
- Toolbar format sync: `EVT_UPDATE_UI` bound on `MainFrame` for Bold/Italic/Underline toggle buttons; `is_bold()`/`is_italic()`/`is_underline()` use `EM_GETCHARFORMAT(SCF_SELECTION)`
- Paragraph/Style dialogs: `ParagraphDialog` and `StylesDialog` in `arcscan/dialogs.py`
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

---

## Phase Roadmap

| Phase | Focus |
|---|---|
| 1 — Accessible Shell | (complete) Project structure, menus, toolbars, status bar, accessible editor, file open/save, RTF format |
| 2 — Full Formatting | (complete) Fix broken format handlers; bullets, named styles, toolbar font population, EVT_UPDATE_UI, Save As enforcement; Format menu check state; ctypes byref fix |
| 3 — Rich Content | (next) Table insertion (custom RTF), image insertion, footnotes/endnotes, hyperlinks, symbols |
| 4 — Core Editing Tools | Find & Replace dialog, spell check (pyenchant), Word Count dialog, Preferences dialog |
| 5 — Print & Export | Print, Print Preview, Page Setup, export to HTML/TXT/PDF |
| 6 — Document Structure | Outline view, document themes, table of contents |
| 7 — QA & Accessibility Audit | Screen reader testing matrix (Narrator, NVDA, JAWS), WCAG 2.1 AA audit, bug fixes |

---

## Phase 1 Verification Checklist
- [x] `pip install -r requirements.txt` completes in `.venv`
- [x] `python main.py` opens window titled "ArcScan"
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

### Phase 2A — Fix Bold / Italic / Underline Handlers (`arcscan/main_frame.py`)
- [x] `on_format_bold` — change `editor.ApplyBoldToSelection()` → `editor.apply_bold()`
- [x] `on_format_italic` — change `editor.ApplyItalicToSelection()` → `editor.apply_italic()`
- [x] `on_format_underline` — change `editor.ApplyUnderlineToSelection()` → `editor.apply_underline()`

### Phase 2B — Extend Editor API (`arcscan/editor.py`)
- [x] `apply_strikethrough()` — toggle strikethrough on selection via `wx.TextAttr.SetFontStrikethrough()`
- [x] `apply_font(font: wx.Font)` — apply font family/size/style to selection via `wx.TextAttr`
- [x] `apply_alignment(alignment: int)` — set paragraph alignment (`wx.TEXT_ALIGNMENT_*`)
- [x] `apply_paragraph_spacing(before: int, after: int, line: int)` — set paragraph spacing via `wx.TextAttr`
- [x] `apply_indent(left: int, right: int, first: int)` — set paragraph indent via `wx.TextAttr`
- [x] `apply_bullets()` / `remove_bullets()` — via `EM_SETPARAFORMAT` / `PARAFORMAT2` ctypes
- [x] `has_bullets()` — query current paragraph bullet state via `EM_GETPARAFORMAT`
- [x] `get_char_attr() -> wx.TextAttr` — return `wx.TextAttr` at cursor position

### Phase 2C — Named Styles System (`arcscan/styles.py`)
- [x] `StyleRegistry` class — holds built-in styles + user styles
- [x] Built-in styles: Normal, Heading 1–6, Quote, Code
- [x] User style CRUD: `add_style()`, `update_style()`, `delete_style(name)`
- [x] Persist user styles to `/ArcScan/Styles/` key in `wx.Config` as JSON
- [x] Load styles on `StyleRegistry.__init__`; provide `apply_style(editor, name)` method

### Phase 2D — Toolbar Font Controls (`arcscan/toolbar.py`)
- [x] Populate font-name combobox from `wx.FontEnumerator.GetFacenames()` on toolbar creation
- [x] Sort font names alphabetically; set default to "Arial" or first available

### Phase 2E — Fix Toolbar Font Handlers (`arcscan/main_frame.py`)
- [x] `on_tb_font_name` — read selected name from combobox; call `editor.apply_font(...)` with updated face name
- [x] `on_tb_font_size` — read value from size combobox; call `editor.apply_font(...)` with updated point size
- [x] `on_tb_style` — look up style in `StyleRegistry`; call `style_registry.apply_style(editor, name)`

### Phase 2F — Fix Format Menu Handlers (`arcscan/main_frame.py`)
- [x] `on_format_strikethrough` — call `editor.apply_strikethrough()`
- [x] `on_format_font` — open `wx.FontDialog`; on OK call `editor.apply_font(dlg.GetFontData().GetChosenFont())`
- [x] `on_format_paragraph` — open `ParagraphDialog`; on OK call editor alignment/spacing/indent methods
- [x] `on_format_bullets` — call `editor.apply_bullets()` or `editor.remove_bullets()` based on `has_bullets()`
- [x] `on_format_styles` — open `StylesDialog`

### Phase 2G — New Dialogs (`arcscan/dialogs.py`)
- [x] `ParagraphDialog` — alignment radio buttons, indent spinners, spacing spinners; pre-populated from current paragraph `wx.TextAttr`
- [x] `StylesDialog` — list of all styles; New/Edit/Delete buttons; apply selected style to selection on OK

### Phase 2H — EVT_UPDATE_UI Sync (`arcscan/main_frame.py`)
- [x] Bind `EVT_UPDATE_UI` for Bold toggle: check `editor.is_bold()` (uses `EM_GETCHARFORMAT(SCF_SELECTION)`)
- [x] Bind `EVT_UPDATE_UI` for Italic toggle: check `editor.is_italic()`
- [x] Bind `EVT_UPDATE_UI` for Underline toggle: check `editor.is_underline()`

### Phase 2I — Save As File Type Enforcement (`arcscan/main_frame.py`)
- [x] In `_do_save_as`: after dialog OK, read `dlg.GetFilterIndex()`; enforce `.rtf` for index 0, `.txt` for index 1

### Phase 2J — Documentation & Commit
- [x] Update `docs/plan.prompt.md` Phase 2 checkboxes
- [x] Commit: `feat: Phase 2 - full formatting`
- [ ] Push to origin/main

### Phase 2K — Format Menu Bold/Italic/Underline Bug Fixes
- [x] Add `ID_FORMAT_BOLD`, `ID_FORMAT_ITALIC`, `ID_FORMAT_UNDERLINE` custom IDs to `arcscan/ids.py`; document why stock IDs cannot be used
- [x] Update `arcscan/menubar.py` Format menu to use custom IDs for Bold/Italic/Underline `AppendCheckItem` and `EVT_MENU` bindings; store `frame._mi_bold`, `frame._mi_italic`, `frame._mi_underline` references
- [x] Add `EVT_MENU_OPEN` binding in `arcscan/main_frame.py`; `_on_menu_open` handler calls `Check()` directly on stored `wx.MenuItem` refs
- [x] Add `EVT_UPDATE_UI` bindings for the new custom IDs (toolbar keeps `wx.ID_BOLD` etc.)
- [x] Add `_CHARFORMATW` struct + char-format constants (`_EM_GETCHARFORMAT`, `_EM_SETCHARFORMAT`, `_SCF_SELECTION`, `_CFE_*`, `_CFM_*`) to `__WXMSW__` ctypes block in `arcscan/editor.py`
- [x] Add `is_bold()`, `is_italic()`, `is_underline()` methods using `EM_GETCHARFORMAT(SCF_SELECTION)`
- [x] Add `_get_cf_effects()` helper; fix no-selection path in `_toggle_font_style()` to use `EM_SETCHARFORMAT(SCF_SELECTION)`
- [x] Fix all `SendMessageW` struct pointer arguments: replace `ctypes.addressof()` with `ctypes.byref()` throughout `arcscan/editor.py`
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
- [x] Pressing Ctrl+B with no selection toggles bold typing format; subsequent typed text is bold/not-bold accordingly
- [x] No `OverflowError` / `ctypes.ArgumentError` from `SendMessageW` on 64-bit Windows
