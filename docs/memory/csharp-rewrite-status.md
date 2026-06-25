---
name: csharp-rewrite-status
description: "Current status of the C# WPF rewrite of ScanMaster — what's done and what's next"
metadata: 
  node_type: memory
  type: project
  originSessionId: 0d6a045e-51c0-4a71-bb5d-6d3bfbf0de94
---

C# WPF rewrite is underway in `csharp/` subdirectory of the repo.

**Solution:** `csharp/ScanMaster.sln` (.NET 8, net8.0-windows10.0.19041.0)

**Projects:**
- `ScanMaster.Core` — DOM model, SMDX reader/writer, import/export, scanning, speech, OCR, preferences
- `ScanMaster.App` — WPF application, MainWindow, DocumentView, ScanMasterRichTextBox editor widget
- `ScanMaster.Accessibility` — custom AutomationPeer for NVDA heading level announcement
- `ScanMaster.Tests` — xUnit tests (4/4 passing as of 2026-05-31)

**Completed phases (as of 2026-05-31):**

Phase 1 — DOM model + SMDX serialiser:
- `ScanMaster.Core/Dom/DomModel.cs` — Document/Page/Block/Run/Style C# records
- `ScanMaster.Core/Dom/BuiltinStyles.cs` — Heading 1–6, Normal, Quote, Code, etc.
- `ScanMaster.Core/Format/SmdxReader.cs` + `SmdxWriter.cs` — reads/writes .smdx ZIP
- `ScanMaster.Tests/SmdxRoundTripTests.cs` — round-trip tests

Phase 2 — WPF editor widget:
- `ScanMaster.App/Editor/ScanMasterRichTextBox.cs` — FlowDocument-backed editor, LoadPage()/ExtractPage()
- `ScanMaster.App/Themes/DocumentStyles.xaml` — named WPF Style resources for WYSIWYG
- `ScanMaster.Accessibility/ScanMasterRichTextBoxAutomationPeer.cs` — UIA heading level via GetHeadingLevelCore()

Phase 3 — Main window:
- `ScanMaster.App/MainWindow.xaml` + `.cs` — full menu bar (File/Edit/View/Insert/Format/Tools/Scan/Speech/Help), toolbar, status bar, multi-tab, keyboard shortcuts
- `ScanMaster.App/Views/DocumentView.xaml` + `.cs` — image panel + editor, view-mode switching, page navigation

Phase 4 — Import/Export:
- `ScanMaster.Core/Import/ImportDispatcher.cs` — routes by extension
- `ScanMaster.Core/Import/PlainTextImporter.cs` — working
- `ScanMaster.Core/Import/HtmlImporter.cs` — working (H1-H6, p, blockquote, code, lists)
- `ScanMaster.Core/Import/StubImporters.cs` — DOCX/EPUB/RTF/MD/ODT/PDF/ZIP stubs
- `ScanMaster.Core/Export/ExportDispatcher.cs` — routes by extension
- `ScanMaster.Core/Export/HtmlExporter.cs` — working
- `ScanMaster.Core/Export/PlainTextExporter.cs` — working
- `ScanMaster.Core/Export/StubExporter.cs` — DOCX/EPUB/RTF/MD/ODT/PDF stubs

Phase 5 — Platform stubs:
- `ScanMaster.Core/Scanning/` — IScannerDevice, ScannerManager; WIA 1/2/TWAIN stubs
- `ScanMaster.Core/Ocr/` — IOcrEngine, OcrDispatcher; Windows OCR/Tesseract/PaddleOCR stubs
- `ScanMaster.Core/Speech/` — ISpeechEngine, Sapi5Engine (working via System.Speech), WinRtEngine stub
- `ScanMaster.Core/Preferences/PreferencesDb.cs` — SQLite via Microsoft.Data.Sqlite

**Additional completed (2026-05-31):**
- DocxImporter.cs: real OOXML implementation via DocumentFormat.OpenXml
- EpubImporter.cs: real EPUB 2/3 via VersOne.Epub (NuGet added)
- MarkdownImporter.cs: Markdig (NuGet added) → HTML → HtmlImporter
- WindowsOcrEngine.cs: real WinRT Windows.Media.Ocr implementation
- Wia2Scanner.cs: real WIA 2.0 via late-binding COM (no generated interop DLL)
- SAPI5 speech wired to all Speech menu commands
- 11/11 tests passing

**Additional completed (2026-05-31, session 3):**
- DocxExporter.cs: full OOXML export (headings, bold/italic, tables, page breaks)
- EpubExporter.cs: EPUB 3 native (container.xml, OPF, nav.xhtml, chapters, CSS)
- MarkdownExporter.cs: CommonMark with YAML front-matter, tables, all inline styles
- RtfImporter.cs: off-screen RICHEDIT50W via P/Invoke EM_STREAMIN
- SmfImporter.cs: legacy .smf ZIP via RtfImporter per page
- PdfImporter.cs: PdfSharpCore text extraction (Tj/TJ operators)
- PandocImporter.cs: subprocess pandoc -t html5 → HtmlImporter
- ZipImporter.cs: sniffs EPUB/SMDX/SMF/HTML and delegates
- TesseractOcrEngine.cs: Tesseract NuGet v5, word bounding boxes, BCP-47 mapping
- WinRtEngine.cs: Windows.Media.SpeechSynthesis + MediaPlayer playback
- ExportDispatcher wired to all real exporters
- 16/16 tests passing

**Remaining minimal stubs:**
- Wia1Scanner (legacy WIA 1.0) — low priority
- TwainScanner (NTwain) — add when needed
- PaddleOcrEngine (PaddleSharp or Python subprocess) — optional
- RTF exporter (EM_STREAMOUT) — low priority
- ODT exporter (Pandoc subprocess) — low priority
- PDF exporter (layout engine) — future

**Additional completed (2026-05-31, session 4):**
- RtfExporter.cs: RTF 1.6 output with font table, stylesheet, unicode escapes
- OdtExporter.cs: Pandoc subprocess via HTML intermediate
- FindReplaceDialog: modeless, match-case, whole-word, forward/wrap search, ARIA labels
- PreferencesDialog: General/Speech/OCR tabs, persists to PreferencesDb
- MainWindow fully wired: scan (WIA2), OCR (OcrDispatcher), export (ExportDispatcher),
  preferences applied on startup and save, recent files persisted to SQLite

**Additional completed (2026-05-31, session 5) — Phase 7:**
- OutlinePanel.xaml/cs: TreeView of heading blocks; click navigates to page
- GoToLineDialog.xaml/cs: Go to Line dialog (Ctrl+G)
- Insert > Table of Contents: generates indented TOC from all heading blocks
- Accessibility Templates: real implementation — Low Vision, Dyslexia, High Contrast, Screen Reader, Default
- File > Print Preview: wires PrintPreviewDialog via PrintPreviewCommand
- Edit > Paste Plain Text (Ctrl+Shift+V)
- Insert > Hyperlink: inserts WPF Hyperlink inline
- Format > Change Case submenu: UPPERCASE/lowercase/Title/Toggle/Sentence
- Format > Strikethrough toggle
- View > Outline Panel toggle (220px column with splitter)
- View > Continuous toggle
- Speech > Rate submenu (Ctrl+]/[); Speech > Volume submenu; persisted to prefs DB
- Status bar speech rate/volume field
- Format menu: Heading 4/5/6 items added
- 16/16 tests still passing
- C# project is in worktree: D:\Projects\ScanMaster\.claude\worktrees\awesome-dhawan-518d36\csharp\

**Phase 6 — Accessibility regression testing:**
- Run ScanMaster.App and verify NVDA char-by-char navigation in WPF RichTextBox
- Verify heading level announcement (H-key in browse mode)
- Verify table cell Row N / Col N announcement
- JAWS virtual cursor test
- Test all keyboard shortcuts from MainWindow.xaml

**Additional completed (2026-05-31, session 6):**
- PdfExporter.cs: full PdfSharpCore layout engine (headings, body, code blocks, tables, images, word-wrap) — no external tools needed
- DocumentModel: InsertPageAfter/Before, CopyPage, DeletePage, MovePageUp/Down, ReorderPages
- Pages menu: all page management commands with keyboard shortcuts
- PageReorderDialog, InputDialog, SortLinesDialog, ManageBookmarksDialog
- Tools > Sort Lines (ascending/descending, case-sensitive)
- Insert > Bookmark (Insert, Next/Prev Ctrl+F2/Shift+F2, Manage) stored in PreferencesDb
- build.ps1: restore→test→publish self-contained win-x64 to dist/ScanMaster/
- SelfContained.pubxml publish profile; app.manifest (PerMonitorV2 DPI, asInvoker)
- ScanMaster.App.csproj: version 2.5.0, product metadata
- 16/16 tests passing

**Remaining stubs (acceptable for v1):**
- StylesDialogCommand: shows "coming soon" — full styles CRUD is future work
- CameraCommand: shows "coming soon" — needs webcam capture (future)
- GrammarCommand: requires LanguageTool server (future)

**How to apply:** When continuing the rewrite, check this file to know where to pick up. The C# project is in the `awesome-dhawan-518d36` worktree, NOT the `beautiful-benz-ec7fbc` worktree.

---

**Update 2026-06-13 — repo cleanup + release v2.8.0:**
- Python implementation deleted; C# solution promoted to repo ROOT on `main` (`ScanMaster.sln` at top level).
  No more `csharp/` subdir.
- Audit backlog implemented (release v2.8.0):
  - Footnotes/endnotes are now REAL: `Note` record + `Document.Notes` + `Run.NoteRef` (DomModel.cs);
    SMDX read/write; editor superscript marker with UIA name+tooltip; DOCX → OOXML FootnotesPart/EndnotesPart.
  - Insert Equation inserts a real plain-text/LaTeX expression (no longer reuses symbol picker).
  - Preferences→Languages tab: default document language + writing direction, persisted and applied in NewDocument().
  - Security: eSCL cert-accept scoped to private/link-local/.local + TLS1.2+; downloads SHA-256/truncation-verified
    via `ScanMaster.Core/Net/DownloadVerifier.cs`; CHM Zip-Slip guard; hyperlink scheme allow-list; Pandoc ArgumentList.
  - Accessibility: dialog field labels/UIA names (AiAssistant, Grammar, Comments, Clips, Camera, InsertObject,
    Styles, BordersShading, OcrLanguageManager, Input); SymbolDialog grid → keyboard-navigable ListBox; sidebar
    thumbnail names.
- 20/20 tests pass. Version bumped 2.7.0 → 2.8.0; tagged `v2.8.0`.
- Future work: footnote WYSIWYG note-pane in the page editor; populate pinned download-hash table.

---

**Update 2026-06-24 — release V2.15.8:**
- Version bump: `ScanMaster.App` and `ScanMaster.UpdateHelper` project metadata moved to 2.15.8.
- Security hardening shipped in mainline:
  - `PreferencesDb` settings encrypted at rest (DPAPI CurrentUser) with transparent legacy plaintext migration.
  - `ClipStore` persistence encrypted at rest with transparent legacy plaintext migration.
  - OCR debug artifacts written as encrypted files (`ocr_debug.log.enc`, `debug_page_1.png.enc`).
  - Debug logging privacy tightened to avoid raw document-content snippets.
- Added regression tests for encrypted settings/clips/artifact store; test suite passing.

---

**Update 2026-06-25 — release V2.15.9:**
- Version bump: `ScanMaster.App`, `ScanMaster.UpdateHelper`, and installer metadata moved to 2.15.9.
- Portable updater reliability hardening:
  - `ScanMaster.UpdateHelper` publish switched to self-contained single-file.
  - Build scripts updated to publish helper self-contained so packaged artifacts are runtime-independent.
- Speech reliability fixes merged:
  - Active speech profile now persists from Speech Settings confirmation.
  - `prefs.speech_sapi_rate` and `prefs.speech_rate` compatibility handled and synchronized.
  - Restart speech paths now use immediate stop to avoid delayed reset races.
- Added speech regression tests for profile activation and SAPI-rate compatibility; test suite passing.
