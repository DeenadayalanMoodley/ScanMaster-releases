# Scan Master

**Accessible Scanning & Word Processor for Windows**

Scan Master is a full-featured, accessible desktop word processor and document scanner. The application has been rewritten in C# (.NET 8) with WPF for true WYSIWYG editing and native UIA accessibility. It is designed for users who rely on assistive technologies (screen readers, keyboard-only navigation) and provides WPF FlowDocument editing, WIA/eSCL/TWAIN scanner integration, OCR, and SAPI5/WinRT speech.

---

## Features

### Document Editing
- WPF FlowDocument editor with full UIA Text Pattern 2.0 support for Narrator, NVDA, and JAWS
- Microsoft Word-style screen-reader experience: inline images announce as a graphic with their description (no visible caption), and a paragraph's heading level / style is announced *before* its text
- Continuous (flowing) or paged document views; live line and column position in the status bar
- Complete character and paragraph formatting (bold, italic, underline, strikethrough, font, colour, alignment, indentation, spacing, bullets, numbered lists, superscript, subscript)
- Named styles (Normal, Heading 1-6, Quote, Code) plus user-creatable custom styles via Styles Manager
- Tables, footnotes, endnotes, hyperlinks, inline images, symbols, tab stops
- Borders and shading on paragraphs
- Language assignment per text selection
- Unlimited undo/redo
- Bookmarks, comments with resolve/navigate/manage
- Change case, sort lines, clip list with categories, paste special, date/time insertion, equation symbols
- Insert Object dialog (files, horizontal rules, fields)

### Document Formats
- **Native format:** `.smdx` -- ZIP container with `document.xml` (DOM-based), images, and XSLT templates
- **Legacy format:** `.smf` -- original Scan Master ZIP format (fully supported for read and write)
- **Import:** EPUB, DOCX, DOC (via Pandoc), ODT, RTF, HTML, Markdown, plain text, PDF (text or OCR), CHM, ZIP archives
- **Export/Save As:** SMDX, EPUB 3, DOCX, ODT, HTML5, RTF, Markdown, plain text, PDF

### Scanning and OCR
- WIA scanner integration -- single page, ADF multi-page, manual multi-page, timed countdown
- eSCL (AirPrint Scan / Mopria) -- direct HTTP scanning for network scanners, HTTPS/HTTP fallback
- TWAIN support via NTwain
- Background scanning (non-blocking; main window remains usable during scan)
- Camera capture via Windows MediaCapture API
- OCR engines: **Tesseract** (bundled in `tools/`), **Windows OCR** (WinRT, no install required), **PaddleOCR** (optional)
- OCR Language Manager for Tesseract traineddata files
- Image preprocessing: deskew, despeckle, contrast enhancement, auto-rotate, rotation, watermark removal

### Speech (SAPI5 + WinRT)
- SAPI5 TTS -- reads by character, word, line, sentence, paragraph, page, or all
- WinRT OneCore TTS -- access to modern neural voices (Aria, Jenny, Guy) on Windows 10+
- Speech Rate, Volume, and Pitch submenus (with absolute-set dialogs)
- SSML tag insertion (prosody, voice, emphasis, break, phoneme, say-as, lang, mark)
- Supertonic on-device neural TTS (ONNX) -- private, offline neural voices
- Element-based speech styling -- assign a distinct voice/rate/volume/pitch per document style
- Pronunciation dictionary (global, engine, language, and voice scopes)
- **Save book as audio** -- export the current document to MP3, M4A, M4B, FLAC, WAV, or OGG; split into separate files by heading level or one file with embedded chapter markers; uses per-style profiles or a single chosen voice
- **Batch convert to audio** -- queue many books (any importable format) and convert them all with one set of audio settings

### Tools
- Spell checker with Hunspell dictionaries -- 17 locales bundled, dialog + Word-style red squiggle (UIA spelling-error annotation NVDA reads as "misspelled"), right-click / Apps-key context menu shows suggestions paired with offline WordNet meanings ("word -- meaning")
- Grammar checker -- bundled LanguageTool server with bundled Temurin 17 JRE (offline, no internet), the same engine LibreOffice uses; selecting an issue moves focus to its span in the document, falls back to public LanguageTool / built-in checks if the local server can't start
- AI Assistant -- OpenAI-compatible API with quick actions (summarise, simplify, formalise, expand, translate)
- Clips -- reusable text snippets with categories and search, persistent JSON storage
- Autocorrect with configurable rules
- Dictionary lookup (Merriam-Webster)

### Accessibility Templates
- Screen Reader -- linearises tables, adds image captions, removes decorative elements
- Low Vision -- large font (18pt+), high contrast, 2x line spacing
- Dyslexia Friendly -- extra letter spacing, pastel background
- High Contrast -- black background, white text

### Keyboard Manager
- Every feature registered by name with a default chord
- User-assignable key bindings, stored in SQLite profiles
- Conflict detection, profile management, per-profile activation

### Portability
- Framework-dependent publish to a single folder
- No registry writes; all configuration in `scan_master.db` next to the executable
- Clips stored in `clips.json` next to the executable

### Security
- eSCL accepts self-signed scanner certificates only on private / link-local / `.local` hosts, over TLS 1.2+
- Downloaded neural models and OCR language packs are integrity-checked (SHA-256) and reject truncated transfers
- CHM import is guarded against Zip-Slip path traversal
- Document hyperlinks open `http`/`https`/`mailto` directly and prompt before any other URI scheme

---

## Requirements

- Windows 10 or Windows 11
- .NET 8 Runtime

---

## Building

```
cd csharp/ScanMaster.App
dotnet publish -c Release -o <output-dir> --self-contained false
```

---

## Tools Directory

Place optional binaries in `tools/` to enable features without a system-wide install:

| Tool | Path | Feature |
|------|------|---------|
| Tesseract | `tools/tesseract/tesseract.exe` | OCR |
| Tesseract Languages | `tools/tesseract/tessdata/*.traineddata` | OCR language packs |
| Pandoc | `tools/pandoc.exe` | DOC/ODT import via Pandoc |
| ffmpeg | `tools/ffmpeg/ffmpeg.exe` | Audio export (MP3/M4A/M4B/FLAC/OGG); run `scripts/download-ffmpeg.ps1` |
| Hunspell dictionaries | `tools/dictionaries/<lang>/<stem>.aff` + `.dic` | Spell check |
| WordNet 3.1 | `tools/wordnet/dict/` | Offline meanings in spell-suggestion menu |
| LanguageTool | `tools/languagetool/languagetool-server.jar` | Offline grammar engine |
| Temurin 17 JRE | `tools/jre/bin/java.exe` | Runs the LanguageTool server |
| TWAIN DSM | `twaindsm.dll` (next to exe) | TWAIN scanner support |

Run `tools-src/fetch-tools.ps1` to download dictionaries, WordNet, LanguageTool, and the JRE into `tools/` (gitignored, ~500 MB).

---

## Project Structure

```
csharp/
  ScanMaster.sln
  ScanMaster.Core/          Core library (DOM, import/export, scanning, OCR, speech, preferences)
    Dom/                    Document object model (Document/Page/Block/Run/Style/Comment)
    Import/                 Format importers (SMDX, DOCX, EPUB, HTML, RTF, MD, PDF, CHM, etc.)
    Export/                 Format exporters (SMDX, DOCX, EPUB, HTML, RTF, MD, PDF, ODT)
    Scanning/               Scanner backends (WIA, eSCL, TWAIN)
    Ocr/                    OCR engines (Windows OCR, Tesseract, PaddleOCR)
    Speech/                 TTS engines (SAPI5, WinRT, Supertonic)
    Audio/                  Audio export (renderers, chapter planner, ffmpeg encoder)
    Clips/                  Reusable text snippets store
    Preferences/            SQLite preferences database
    Spelling/               Hunspell spell checker
    Logging/                Application logger
  ScanMaster.App/           WPF application
    MainWindow.xaml/.cs     Main window with menus, toolbar, status bar, multi-tab
    Views/                  DocumentView, OutlinePanel
    Editor/                 ScanMasterRichTextBox (FlowDocument editor)
    Dialogs/                All dialog windows (30+ dialogs)
    Themes/                 DocumentStyles.xaml (named WPF styles for WYSIWYG)
  ScanMaster.Accessibility/ Custom AutomationPeer for heading level announcement
  ScanMaster.Tests/         xUnit tests
```

---

## Licence

Copyright 2026 Deenadayalan Moodley. All rights reserved.

See [LICENSE](LICENSE) for details.
