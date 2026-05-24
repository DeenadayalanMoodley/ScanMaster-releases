# Scan Master — Product Requirements Document

**Version:** 1.7
**Date:** 2026-05-24
**Status:** Active
**Owner:** Deenadayalan Moodley

### Change History

| Version | Date | Changes |
|---|---|---|
| 1.0 | 2026-04-03 | Initial draft |
| 1.1 | 2026-04-03 | Editor changed to native RICHEDIT50W (see A-11); native format changed to RTF; Alt/F4 and dirty-flag bugs resolved |
| 1.2 | 2026-04-03 | Phase 2 scope: fixed formatting APIs, bullets via EM_SETPARAFORMAT, user-creatable named styles, toolbar font population, file-type enforcement on Save As |
| 1.3 | 2026-04-04 | Phase 2 bugs resolved: Format menu Bold/Italic/Underline now fire correctly; check state syncs on menu open; ctypes pointer overflow fixed |
| 1.4 | 2026-04-04 | Phase P + Phase 5 scope: Scan Master XML native format (.smf), multi-format import/export (DOCX, ODT, PDF, CHM, images), scanning via WIA + OCR, portable distribution (no registry, run from USB) |
| 1.5 | 2026-04-04 | Phase 4 complete; Preferences > Spelling tab enhanced with in-app Hunspell dictionary downloader (LibreOffice dictionaries source, threaded download, auto-disable when already installed) |
| 1.6 | 2026-04-04 | Phase 4 bug fixes: Download button was always disabled (language list only contained installed languages); dictionary install directory lookup crashed on pyenchant 3.x (missing API) |
| 1.7 | 2026-05-24 | Phase DOM + Phase NEXT: native XML DOM format (.smdx ZIP container); scan_master/dom.py; unified importer/exporter; XSLT accessibility templates (screen reader, low vision, dyslexia, high contrast); Speech Rate/Volume/Pitch submenus; Insert > Speech Tags (SSML prosody, voice, emphasis, break, phoneme, say-as, lang, mark); element-based speech styling per profile; WinRT OneCore TTS backend (Windows 10+ neural voices); DOM-aware SSML builder with per-block/per-run language switching; RTF-to-plain bug fix in continuous view; 15 new editor features (bookmarks, notes, change case, sort, date/time, equation, tabs dialog, section/column breaks, comments, clip list, paste plain/special, go to line, insert object stub); Edit > Selection submenu (6 page-selection modes + page marker); Review menu (comments); Format > Borders & Shading; Format > Language; View > Template submenu; PageReorderDialog; BordersShadingDialog; TemplateDialog; WinRT voice tree in Speech Settings |

---

## 1. Purpose

Scan Master is a full-featured, accessible desktop word processor built with Python and wxPython. Its primary goal is to provide a rich-text editing experience that is fully operable by users who rely on assistive technologies (screen readers, keyboard-only navigation), while remaining a capable and familiar tool for all users.

---

## 2. Goals

1. Deliver a complete word processor with rich-text editing, file management, formatting, and document structure tools.
2. Be fully accessible to Windows screen readers (Narrator, NVDA, JAWS) out of the box, with no extra configuration required.
3. Provide a clean, single-document interface that is straightforward to navigate by keyboard alone.
4. Ship as a portable application that runs from removable media (USB drive) with no registry writes, no writes to `%APPDATA%`, and all configuration stored next to the executable.

---

## 3. Non-Goals (Out of Scope for v1)

- Multi-document interface (MDI) or tabbed document interface
- Real-time collaborative editing
- Cloud storage integration
- Mobile or web versions
- Macro/scripting engine
- Built-in grammar checker
- Full DOCX/ODT layout fidelity (text and basic formatting are preserved; complex layouts such as multi-column, tracked changes, and embedded objects may not round-trip perfectly)

---

## 4. Target Users

| Persona | Description |
|---|---|
| Screen reader users | Blind or low-vision users running Narrator, NVDA, or JAWS on Windows. Primary accessibility target. |
| Keyboard-only users | Users who navigate entirely by keyboard due to motor impairments. |
| General desktop users | Sighted users seeking a lightweight, open-source word processor. |

---

## 5. Feature Requirements

### 5.1 Document Editing

| ID | Requirement | Priority |
|---|---|---|
| ED-01 | Full rich-text editing via `wx.TextCtrl` with `wx.TE_RICH2` style (native Windows RICHEDIT50W control) | Must Have |
| ED-02 | Character formatting: bold, italic, underline, strikethrough, font family, font size, font colour | Must Have |
| ED-03 | Paragraph formatting: alignment (left, centre, right, justify), indentation, spacing, line height | Must Have |
| ED-04 | Heading styles: Heading 1 through Heading 6, applied via toolbar heading dropdown and Format > Styles | Must Have |
| ED-05 | Named styles system: built-in styles (Normal, Heading 1–6, Quote, Code) plus user-creatable, editable, and deletable custom styles; persisted in `scan_master.ini` (`wx.FileConfig`) as JSON | Must Have |
| ED-06 | Bullets and numbered lists via `EM_SETPARAFORMAT` / `PARAFORMAT2` (Windows-only ctypes; platform-guarded) | Must Have |
| ED-07 | Undo/Redo with unlimited history | Must Have |
| ED-08 | Find and Find & Replace | Must Have |
| ED-09 | Word count (live in status bar; full dialog via Tools menu) | Must Have |
| ED-10 | Table insertion and basic editing (deferred to Phase 3 — RICHEDIT50W does not expose a table API; table support requires custom RTF generation) | Phase 3 |
| ED-11 | Image insertion (inline) | Should Have |
| ED-12 | Hyperlink insertion and activation | Should Have |
| ED-13 | Footnotes and endnotes | Should Have |
| ED-14 | Tab stops | Should Have |
| ED-15 | Symbol/special character insertion | Should Have |
| ED-16 | Date/time insertion (static) | Should Have |

### 5.2 File Management

| ID | Requirement | Priority |
|---|---|---|
| FM-01 | New document (clears editor; prompts to save if dirty) | Must Have |
| FM-02 | Open document via file dialog | Must Have |
| FM-03 | Save document (saves to current path; opens Save As on first save) | Must Have |
| FM-04 | Save As via file dialog | Must Have |
| FM-05 | Native on-disk format: `.smf` (Scan Master XML Format — a ZIP container holding `document.rtf`, `metadata.xml`, `styles.xml`, and an `images/` folder); RICHEDIT50W still uses RTF internally | Must Have |
| FM-06 | Export to / import from plain text `.txt` | Should Have |
| FM-07 | ~~Export to HTML~~ (not supported by RICHEDIT50W `SaveFile`; deferred to Phase 6 via Pandoc) | Deferred |
| FM-08 | Recent files list (10 entries, persisted across sessions) | Must Have |
| FM-09 | Page Setup dialog | Should Have |
| FM-10 | Print dialog | Should Have |
| FM-11 | Print Preview | Should Have |
| FM-12 | Open legacy `.rtf` files (RICHEDIT50W `LoadFile`; offered to save as `.smf` on next Save) | Must Have |
| FM-13 | Import Microsoft Word `.docx` (text and basic formatting via `python-docx`; Pandoc preferred when available) | Should Have |
| FM-14 | Export to Microsoft Word `.docx` (via Pandoc or `python-docx`) | Should Have |
| FM-15 | Import OpenDocument Text `.odt` (via `odfpy`; Pandoc preferred when available) | Should Have |
| FM-16 | Export to OpenDocument Text `.odt` (via Pandoc or `odfpy`) | Should Have |
| FM-17 | Import PDF `.pdf` — text extraction only (via PyMuPDF); layout is not preserved; user is informed of this limitation | Should Have |
| FM-18 | Export to PDF `.pdf` (via Pandoc or `reportlab`) | Should Have |
| FM-19 | Import CHM `.chm` — read-only; text extracted via `hh.exe -decompile` (Windows only) | Should Have |
| FM-20 | Open image files (`.png`, `.jpg`, `.jpeg`, `.bmp`, `.tiff`, `.gif`) — inserts image as inline `\pict` object in document | Should Have |

### 5.3 User Interface

| ID | Requirement | Priority |
|---|---|---|
| UI-01 | Single Document Interface (SDI) | Must Have |
| UI-02 | Menu bar with 7 menus: File, Edit, View, Insert, Format, Tools, Help | Must Have |
| UI-03 | Standard toolbar (toggleable): New, Open, Save, Cut, Copy, Paste, Select All, Undo, Redo | Must Have |
| UI-04 | Formatting toolbar (toggleable): Font name combobox (populated from system fonts via `wx.FontEnumerator`), Font size combobox, Bold/Italic/Underline toggle buttons (reflect cursor formatting via `EVT_UPDATE_UI`), Heading level dropdown, Styles dropdown | Must Have |
| UI-05 | Status bar (toggleable): document status, cursor position, word count, zoom level | Must Have |
| UI-06 | View modes: Draft, Print, Web, Outline (stubs in v1; full implementation in later release) | Should Have |
| UI-07 | Zoom In / Zoom Out / Reset Zoom | Should Have |
| UI-08 | Toolbar and status bar visibility persisted across sessions (`wx.FileConfig`, stored in `scan_master.ini` next to executable) | Must Have |
| UI-09 | Frame title reflects filename and dirty state: `"Scan Master — [filename] *"` | Must Have |

### 5.4 Tools

| ID | Requirement | Priority |
|---|---|---|
| TO-01 | Spell check (`F7`) via pyenchant | Should Have |
| TO-02 | Dictionary lookup (`Ctrl+Shift+D`) | Should Have |
| TO-03 | Word count dialog (`Ctrl+Shift+W`) — characters, words, paragraphs, lines | Must Have |
| TO-04 | Preferences dialog (`Ctrl+,`) — font defaults, spell check language, autosave interval | Should Have |
| TO-05 | In-app Hunspell dictionary downloader in Preferences > Spelling tab: language picker shows a Download button; button is disabled when the selected language is already installed (via `enchant.dict_exists()`); clicking downloads `.aff` + `.dic` from the LibreOffice dictionaries GitHub repository on a daemon thread; progress dialog shown during download; partial files cleaned up on failure | Should Have |

### 5.5 Help

| ID | Requirement | Priority |
|---|---|---|
| HE-01 | User Manual (`F1`) — bundled or online | Must Have |
| HE-02 | Quick Start Guide | Must Have |
| HE-03 | Keystroke Reference (full list of keyboard shortcuts) | Must Have |
| HE-04 | About dialog (version, licence, link to repository) | Must Have |

### 5.6 Scanning

| ID | Requirement | Priority |
|---|---|---|
| SC-01 | Scan menu with Scan Document (`Ctrl+Shift+Q`) and Scan Settings items | Should Have |
| SC-02 | Scan Document opens `ScanDialog`; lists connected WIA-compatible devices; user selects a device before acquiring | Should Have |
| SC-03 | Scan output mode: "Insert as Image" (inline `\pict` in editor), "OCR to text" (Tesseract), or "Both" (image followed by OCR text) | Should Have |
| SC-04 | WIA scanning via `pywin32` / `win32com.client` Windows Image Acquisition COM API (Windows only; Scan menu hidden on non-Windows platforms) | Should Have |
| SC-05 | OCR via `pytesseract`; gracefully disabled with an informative message if Tesseract binary is not found on `PATH` or in `<app_dir>/tools/` | Should Have |

### 5.7 Portability

| ID | Requirement | Priority |
|---|---|---|
| PO-01 | Application writes no data to the Windows registry; all configuration is stored in `scan_master.ini` in the same directory as the executable | Must Have |
| PO-02 | Application writes no data to `%APPDATA%`, `%LOCALAPPDATA%`, or `~/.config`; the entire application directory is self-contained | Must Have |
| PO-03 | Application can be packaged with PyInstaller `--onedir` into a self-contained `dist/Scan Master/` folder that runs from a USB drive on any Windows 10/11 machine | Should Have |
| PO-04 | Optional external tools (Pandoc, Tesseract) are detected in `<app_dir>/tools/` first, then on system `PATH`; placing the binaries in `tools/` is sufficient to enable the feature without a system-wide install | Should Have |

---

## 6. Accessibility Requirements

These requirements are non-negotiable and apply to every UI component.

| ID | Requirement |
|---|---|
| A-01 | All toolbar buttons must have a short help string (`SetToolShortHelp`) and a long help string (`SetToolLongHelp`) that screen readers can announce. |
| A-02 | All menu items must have keyboard mnemonics (`&File`, `&Edit`, etc.) and accelerators where applicable. |
| A-03 | View toggle menu items (toolbars, status bar) must use `wx.ITEM_CHECK` so checked/unchecked state is exposed to assistive technologies. |
| A-04 | Every dialog must have a logical tab order and every control must have an explicit label or `SetName()`. |
| A-05 | Frame title must update whenever the active document changes or its dirty state changes. |
| A-06 | Standard `wx.ID_*` IDs must be used for all standard actions (New, Open, Save, Cut, Copy, Paste, Undo, Redo, etc.) to enable correct role/name mapping via MSAA/UIA. |
| A-07 | The application must not use colour alone to convey status information. |
| A-08 | Focus must never be lost or trapped in the application (except intentional modal dialogs). |
| A-09 | All file dialogs must be native OS dialogs (wx.FileDialog) to benefit from platform accessibility. |
| A-10 | The application must operate fully without a pointing device — every feature must be reachable by keyboard. |
| A-11 | The editor widget **must** use `wx.TextCtrl` with `wx.TE_RICH2`. This maps to the native Windows RICHEDIT50W control, which implements `ITextProvider` (UIA) and `IAccessibleText` (MSAA). `wx.richtext.RichTextCtrl` must **not** be used: it is a fully custom-drawn control with no UIA/MSAA text-provider implementation, so screen readers cannot announce typed characters or track the caret. |
| A-12 | Status bar field contents must be readable by screen readers navigating the window. |
| A-13 | Alt pressed and released alone must activate the menu bar (standard Windows behaviour). Alt+key combinations (e.g. Alt+F4) must not trigger menu activation. |
| A-14 | The dirty flag must not be set on application startup. The save prompt must only appear if the document contains actual text content. If the user types and then deletes all content, the application must close without prompting. |

---

## 7. Technical Requirements

| ID | Requirement |
|---|---|
| TR-01 | Python 3.9 or later |
| TR-02 | wxPython 4.2.0 or later |
| TR-03 | pyenchant (optional at runtime; spell check features gracefully disabled if not installed) |
| TR-04 | Pillow (optional at runtime; image insertion gracefully disabled if not installed) |
| TR-05 | Application must run on Windows 10/11; Linux and macOS support is a stretch goal |
| TR-06 | No compiled extensions required beyond wxPython itself |
| TR-07 | Configuration stored via `wx.FileConfig` in `scan_master.ini` next to the executable; no registry writes; portable across machines |
| TR-08 | Native on-disk format is `.smf` (ZIP container: `document.rtf` + `metadata.xml` + `styles.xml` + `images/`); legacy `.rtf` files can be opened and are up-converted to `.smf` on Save |
| TR-09 | `python-docx` (optional at runtime; DOCX import/export gracefully disabled if not installed) |
| TR-10 | `odfpy` (optional at runtime; ODT import/export gracefully disabled if not installed) |
| TR-11 | `PyMuPDF` — AGPL licence; acceptable for open-source distribution (optional at runtime; PDF import gracefully disabled if not installed) |
| TR-12 | `reportlab` (optional at runtime; PDF export gracefully disabled if not installed) |
| TR-13 | `pypandoc` (optional at runtime; Pandoc binary must be separately installed or placed in `<app_dir>/tools/pandoc.exe`; preferred conversion engine when available) |
| TR-14 | `pywin32` (optional at runtime; required for WIA scanning; gracefully disabled if not installed or not on Windows) |
| TR-15 | `pytesseract` (optional at runtime; requires Tesseract binary installed separately or placed in `<app_dir>/tools/`; OCR gracefully disabled if not found) |

---

## 8. Constraints

- Developed by a single developer; keep architecture simple and maintainable
- No paid third-party libraries (PyMuPDF AGPL is acceptable for open-source distribution)
- Must work with the system Python installation + a venv; no conda or nix required
- Application must be portable: no registry writes, no writes outside the application directory; all optional features degrade gracefully when their dependencies are absent
- PyInstaller `--onedir` is the packaging target for USB distribution; `--onefile` must not be used (extracts to `%TEMP%` on every launch)

---

## 15. Bugs Resolved (Phase 4)

| Bug | Root Cause | Fix |
|---|---|---|
| Download button in Preferences > Spelling always disabled regardless of language chosen | `_get_lang_choices()` called `enchant.list_languages()`, which returns only already-installed languages; every entry in the dropdown was installed so `_update_download_btn()` always disabled the button | `_get_lang_choices()` changed to a `@classmethod` that seeds the list from `_DICT_PATHS.keys()` (all 34 downloadable languages) then merges any extras from `enchant.list_languages()` |
| "Cannot determine the dictionary install directory" error when attempting any download | `_get_dict_install_dir()` called `enchant.utils.get_default_base_dirs()`, which does not exist on pyenchant 3.x | Replaced with `os.walk(os.path.dirname(enchant.__file__))` to locate the first directory already containing `.dic` files — the `hunspell/` sub-folder that pyenchant ships its bundled dictionaries in |

---

## 13. Bugs Resolved (Phase 2)

| Bug | Root Cause | Fix |
|---|---|---|
| Format > Bold/Italic/Underline did not fire when editor had focus | `wx.ID_BOLD/ITALIC/UNDERLINE` are wxWidgets stock IDs; when those IDs appear in a menu command and a `wx.TextCtrl` (RICHEDIT50W) has focus, wx routes the `WM_COMMAND` to the focused child first which intercepts and consumes the event | Replaced with custom IDs (`ID_FORMAT_BOLD/ITALIC/UNDERLINE` in `ids.py`); stock IDs are kept only for the toolbar where `EVT_TOOL` bypasses this routing |
| Format menu Bold/Italic/Underline items never showed a check mark | `EVT_UPDATE_UI` for `wx.ID_BOLD` etc. is intercepted by RICHEDIT50W before the frame handler runs; `GetStyle()` at end-of-document also silently fails | Added `EVT_MENU_OPEN` handler that calls `Check()` directly on stored `wx.MenuItem` references just before the menu draws; added `is_bold()`/`is_italic()`/`is_underline()` methods using `EM_GETCHARFORMAT(SCF_SELECTION)` |
| `is_bold()` / `_get_cf_effects()` crashed with `OverflowError` | `ctypes.addressof()` returns a 64-bit integer; with no `argtypes` declared, ctypes treated it as `c_int` (32-bit), overflowing any address above ~2 GB on 64-bit Windows | Replaced all `ctypes.addressof(struct)` arguments to `SendMessageW` with `ctypes.byref(struct)`, which ctypes always marshals as a correctly-sized pointer |
| Toggle bold/italic/underline with no selection did nothing | `_toggle_font_style()` had an early `return` when `start == end` | No-selection path now sends `EM_SETCHARFORMAT(SCF_SELECTION)` so RICHEDIT's internal typing format is updated and the next typed character inherits the new style |

---

## 9. Phase Roadmap

| Phase | Deliverables |
|---|---|
| 1 — Accessible Shell (done) | Project structure, all menus, two toolbars, status bar, native RICHEDIT50W editor, file open/save, RTF format, PRD, plan prompt |
| 2 — Full Formatting (done) | Fix all broken format handlers; bold/italic/underline/strikethrough/font/paragraph via TE_RICH2 API; bullets via EM_SETPARAFORMAT; named styles with user-creatable styles; toolbar font population; EVT_UPDATE_UI sync; file-type enforcement on Save As; Format menu check state via EVT_MENU_OPEN; ctypes byref fix |
| 3 — Rich Content (done) | Table insertion (custom RTF), image insertion, footnotes/endnotes, hyperlinks, symbols |
| 4 — Core Editing Tools (done) | Find & Replace dialog, spell check (pyenchant), word count dialog, Preferences dialog with in-app dictionary downloader |
| P — Portability Foundation (done) | `wx.Config` to `wx.FileConfig` (`scan_master.ini`); `utils/app_paths.py`; `find_tool()` sidecar pattern; PyInstaller spec; no registry writes |
| 5 — XML Format + Multi-Format + Scanning (done) | Scan MasterDocument model; `.smf` ZIP container (native format); format dispatch layer; DOCX/ODT/PDF/CHM import and export; image file opening; Scan menu + WIA scanning + OCR (pytesseract) |
| SCAN-2 — Advanced Scanning (done) | Background scanning threads, timed countdown scan, OcrRunnerDialog, PdfImportDialog, PageSelectionPanel with marker, Windows OCR (WinRT), image preprocessing pipeline, regex in text dialogs |
| SCAN-3 — Scanner Diagnostics + Continuous View (done) | WIA HRESULT friendly errors, continuous document view, cursor-at-page-start fix, splash screen, copyright update |
| DOM — Native XML + Speech + Import/Export (done) | scan_master/dom.py DOM; .smdx ZIP container; unified importer/exporter; XSLT templates; Speech Rate/Volume/Pitch; Insert > Speech Tags (SSML); element speech styles; WinRT TTS backend; DOM SSML builder; multi-lingual document support; Format Language; View Template |
| NEXT — 15 Editor Features (done) | Bookmarks, Notes, Change Case, Sort, Date & Time, Equation, Object, Tabs dialog, Section/Column breaks, Comments (Review menu), Clip List, Paste Plain/Special, Go to Line, Edit > Selection submenu, page marker |
| 6 — Print & Export | Print, Print Preview, Page Setup; HTML export via Pandoc |
| 7 — Document Structure | Outline view, document themes, table of contents |
| 8 — QA & Accessibility Audit | Screen reader testing matrix (Narrator, NVDA, JAWS), WCAG 2.1 AA audit, bug fixes |

---

## 10. Acceptance Criteria (Phase 1)

1. `pip install -r requirements.txt` completes without error.
2. `python main.py` opens a window correctly titled "Scan Master".
3. All 7 top-level menus are present and fully populated with correct items and accelerators.
4. Both toolbars are visible on launch and can be independently toggled from View > Toolbars; state persists across restarts.
5. Status bar is visible on launch and can be toggled from View menu; state persists.
6. Typing in the editor works; Bold, Italic, and Underline toolbar buttons apply formatting to selected text.
7. File > New prompts to save if the document contains text, then clears the editor.
8. File > Open and File > Save As present native file dialogs and load/save RTF documents correctly.
9. Windows Narrator announces menu item names and toolbar button names correctly, and announces characters as they are typed.
10. No keyboard focus is ever lost from the application window during normal operation.
11. Pressing Alt alone activates the menu bar; Alt+F4 closes the application without activating the menu bar.
12. Closing the application on an empty new document does not prompt to save.
13. Closing the application after typing and deleting all text does not prompt to save.

---

## 11. Bugs Resolved (v1.0 → v1.1)

| Bug | Root Cause | Fix |
|---|---|---|
| Screen readers did not announce typed characters | `wx.richtext.RichTextCtrl` is custom-drawn and does not implement `ITextProvider` (UIA) or `IAccessibleText` (MSAA) | Replaced with `wx.TextCtrl(style=wx.TE_RICH2)`, which maps to the native RICHEDIT50W control with full UIA/MSAA text-provider support |
| Alt key did not activate the menu bar | RICHEDIT50W with `wx.WANTS_CHARS` consumed `WM_SYSKEYDOWN` before the frame's `DefWindowProc` could post `WM_SYSCOMMAND SC_KEYMENU` | `EVT_CHAR_HOOK` on the frame tracks lone-Alt state; `WM_SYSCOMMAND SC_KEYMENU` is posted to the frame HWND via `ctypes` on Alt *release* only |
| Alt+F4 activated the menu bar instead of closing | The previous Alt fix posted SC_KEYMENU on key-down, before F4 was seen | Alt+F4 is intercepted explicitly in `_on_char_hook` and forwards to `self.Close()`; lone-Alt activation moved to key-up |
| Save prompt appeared on a fresh empty document | RICHEDIT50W fires `EVT_TEXT` during its own Win32 initialisation, setting the modification flag before the user touches anything | `wx.CallAfter(_finish_startup)` calls `DiscardEdits()` on the first event-loop iteration; `EVT_TEXT` is ignored until `_doc_ready = True` |
| Save prompt appeared after typing and deleting all text | `IsModified()` remained `True` even when the document was empty | `_prompt_save_if_dirty` checks `GetValue().strip()`; an empty document skips the prompt and calls `DiscardEdits()` |

---

## 12. Acceptance Criteria (Phase 2)

1. `python main.py` opens without error; all Phase 1 features remain working.
2. Format > Bold, Italic, and Underline apply correct formatting to selected text using the TE_RICH2 API (no `AttributeError`).
3. Format > Strikethrough toggles strikethrough on the selected text.
4. Format > Font opens `wx.FontDialog`; confirming the dialog applies font family, size, style, and colour to the selection.
5. Format > Paragraph opens `ParagraphDialog`; applying settings modifies alignment, indentation, and spacing of the selected paragraph(s).
6. Format > Bullets & Numbering toggles a bulleted list via `EM_SETPARAFORMAT` / `PARAFORMAT2`; the bullet character appears in the editor.
7. The formatting toolbar font-name combobox is populated with system fonts on startup.
8. Selecting a font name from the toolbar combobox applies that font to the selection.
9. Entering a font size in the toolbar size combobox applies that size to the selection.
10. The Bold, Italic, and Underline toolbar toggle buttons reflect the formatting of the character at the cursor (via `EVT_UPDATE_UI`). The Format menu Bold/Italic/Underline items show a check mark that reflects the current cursor formatting (via `EVT_MENU_OPEN` calling `Check()` directly on the stored `wx.MenuItem` references).
11. The Styles dropdown on the formatting toolbar lists all built-in styles; selecting one applies it to the current paragraph.
12. Format > Styles opens `StylesDialog`; the user can create a new style, edit an existing custom style, and delete a custom style; custom styles persist across application restarts.
13. File > Save As: selecting `Rich Text Format (*.rtf)` always saves with a `.rtf` extension; selecting `Plain Text (*.txt)` always saves with a `.txt` extension (enforced via `GetFilterIndex`).
14. Windows Narrator correctly announces Bold, Italic, and Underline button pressed/not-pressed state when toggled.

---

## 14. Acceptance Criteria (Phase P — Portability)

1. `python main.py` opens without error; all Phase 1 and Phase 2 features remain working.
2. `scan_master.ini` is created in the project root directory on first launch; no registry keys are written.
3. Window geometry, toolbar visibility, status bar visibility, recent files list, and named styles all restore correctly from `scan_master.ini` on application relaunch.
4. Deleting `scan_master.ini` and relaunching produces a clean default state without error.
5. `pyinstaller scan_master.spec` completes without error and produces `dist/ScanMaster/ScanMaster.exe`.
6. `Scan Master.exe` launches correctly from `dist/Scan Master/`; `scan_master.ini` is created in that same folder on first run.
7. Copying `dist/Scan Master/` in its entirety to a USB drive and running `Scan Master.exe` from the USB works correctly on a Windows 10/11 machine without Python installed.
