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
- **Project root (git)**: `d:\Projects\ArcScan\ArcScan\`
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
  docs/
    PRD.md
    plan.prompt.md   <- this file
```

---

## Phase 1 — Accessible Shell (current phase)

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
- Font/paragraph dialogs: `wx.FontDialog` / `wx.richtext.RichTextFormattingDialog` (to be wired in Phase 2)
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
| `docs/plan.prompt.md` uses `.prompt.md` YAML frontmatter | Invocable directly in Copilot Chat as agent prompt |
| Alt+F4 forwarded via `self.Close()` in `_on_char_hook` | RICHEDIT50W consumes WM_SYSKEYDOWN so Windows never sees Alt+F4 without explicit forwarding |
| Dirty flag gated by `_doc_ready` + `wx.CallAfter` | RICHEDIT50W fires EVT_TEXT during its own Win32 init; must discard that before marking document as ready |
| Empty-content check before save prompt | If user types then deletes all text, `IsModified()` is True but there is nothing to save |

---

## Phase Roadmap (future)

| Phase | Focus |
|---|---|
| 2 | Spell check (pyenchant), Find & Replace dialog, Word Count dialog, Preferences dialog |
| 3 | Table insertion, image insertion, footnotes/endnotes |
| 4 | Print/Print Preview, Page Setup, export to DOCX/ODT/PDF |
| 5 | Outline view, styles system, document themes |
| 6 | Full accessibility audit + screen reader testing matrix (Narrator, NVDA, JAWS) |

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
