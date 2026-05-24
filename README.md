# Scan Master

**Accessible Scanning & Word Processor for Windows**

Scan Master is a full-featured, accessible desktop word processor and document scanner built with Python and wxPython. It is designed for users who rely on assistive technologies (screen readers, keyboard-only navigation) and provides native Windows RICHEDIT50W editing, WIA scanner integration, OCR, and SAPI5/WinRT speech.

---

## Features

### Document Editing
- Native RICHEDIT50W editor — full UIA/MSAA/ITextProvider support for Narrator, NVDA, and JAWS
- Complete character and paragraph formatting (bold, italic, underline, strikethrough, font, colour, alignment, indentation, spacing, bullets, numbered lists, superscript, subscript)
- Named styles (Normal, Heading 1–6, Quote, Code) plus user-creatable custom styles
- Tables, footnotes, endnotes, hyperlinks, inline images, symbols, tab stops
- Unlimited undo/redo
- Bookmarks, annotations, comments (Review menu)
- Change case, sort lines, clip list, paste special, date/time insertion, equation symbols

### Document Formats
- **Native format:** `.smdx` — ZIP container with `document.xml` (DOM-based), images, and XSLT templates
- **Legacy format:** `.smf` — original Scan Master ZIP format (fully supported for read and write)
- **Import:** EPUB, DOCX (faithful layout), ODT, RTF, HTML, Markdown, plain text, PDF (text or OCR), CHM, ZIP archives
- **Export:** ASDX, AXF, EPUB 3, DOCX, ODT, HTML5, RTF, Markdown, plain text, PDF

### Scanning and OCR
- WIA scanner integration — single page, ADF multi-page, manual multi-page, timed countdown
- Background scanning (non-blocking; main window remains usable during scan)
- OCR engines: **Tesseract** (bundled in `tools/`), **Windows OCR** (WinRT, no install required), **PaddleOCR** (when installed from source)
- Image preprocessing: deskew, despeckle, contrast enhancement, auto-rotate, rotation, watermark removal

### Speech (SAPI5 + WinRT)
- SAPI5 TTS — reads by character, word, line, sentence, paragraph, page, or all
- WinRT OneCore TTS — access to modern neural voices (Aria, Jenny, Guy) on Windows 10+
- Speech Rate, Volume, and Pitch submenus (with absolute-set dialogs)
- SSML tag insertion (prosody, voice, emphasis, break, phoneme, say-as, lang, mark)
- Element-based speech styling — assign a distinct voice/rate/volume/pitch per document style (Heading 1, Heading 2, Body Text, etc.)
- Pronunciation dictionary (global, engine, language, and voice scopes)
- Multi-lingual SSML generation with per-run language switching

### Accessibility Templates
- Screen Reader — linearises tables, adds image captions, removes decorative elements
- Low Vision — large font (18pt+), high contrast, 2× line spacing
- Dyslexia Friendly — extra letter spacing, pastel background
- High Contrast — black background, white text

### Keyboard Manager
- Every feature registered by name with a default chord
- User-assignable key bindings, stored in SQLite profiles
- Conflict detection, profile management, per-profile activation

### Portability
- Runs from USB drive with no Python installation required
- No registry writes; all configuration in `preferences.db` next to the executable
- `python build.py` produces a self-contained `dist/Scan Master/` folder with bundled Tesseract

---

## Requirements

- Windows 10 or Windows 11
- Python 3.9+
- wxPython 4.2+

Install dependencies:

```
pip install -r requirements.txt
```

Run from source:

```
python main.py
```

---

## Building a Portable Executable

```
python build.py
```

Output: `dist/Scan Master/Scan Master.exe` (27 MB EXE + bundled tools)

> PaddleOCR and PyTorch are excluded from the bundle (they crash PyInstaller's analysis);
> Tesseract (bundled) and Windows OCR (WinRT, built-in) provide full OCR coverage in the exe.

---

## Tools Directory

Place optional binaries in `tools/` to enable features without a system-wide install:

| Tool | Path | Feature |
|------|------|---------|
| Tesseract | `tools/tesseract/tesseract.exe` | OCR |
| Pandoc | `tools/pandoc.exe` | DOCX/ODT/MD/PDF import/export |

---

## Project Structure

```
scan_master/
  app.py              Scan Master wx.App entry point
  main_frame.py       MainFrame (menus, handlers, multi-tab)
  document.py         Scan MasterDocument model (pages, images, RTF)
  document_view.py    DocumentView per-tab widget
  dom.py              XML DOM (Document > Page > Block > Run)
  editor.py           Scan MasterEditor (RICHEDIT50W wrapper)
  speech_engine.py    SAPI5 + WinRT TTS engines
  importer.py         Unified import dispatcher
  exporter.py         Unified export dispatcher
  dialogs.py          All dialogs
  menubar.py          Menu/toolbar construction
  ids.py              wx ID constants
  keyboard_manager.py Feature registry and key dispatch
  db.py               SQLite database layer
  ocr_utils.py        Tesseract / Windows OCR / PaddleOCR
  scan_utils.py       WIA scanner + camera capture
  styles.py           Named style registry
  templates/          Built-in XSLT accessibility stylesheets
  splash.py           Startup splash screen
docs/
  PRD.md              Product Requirements Document
  QA.md               QA checklist and screen reader test matrix
help/
  *.html              Bundled HTML help files
tools/
  tesseract/          Bundled Tesseract binary and tessdata
main.py               Entry point
build.py              PyInstaller build helper
scan_master.spec          PyInstaller spec
requirements.txt      Python dependencies
```

---

## Licence

Copyright © 2026 Deenadayalan Moodley. All rights reserved.

See [LICENSE](LICENSE) for details.
