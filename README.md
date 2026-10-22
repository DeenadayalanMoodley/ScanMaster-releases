# ScanMaster

**The accessible word processor, scanner, reader and audiobook studio for Windows.**

ScanMaster is a desktop application for people who use screen readers and keyboards. It combines a word processor,
a scanner and OCR studio, a reading and listening environment, an audiobook maker, an online library and optional AI
tools, and it works with **NVDA, JAWS and Narrator**. It is written in **Rust**, with a Qt-based editor that exposes
full UI Automation text, table and comment support to screen readers.

The Rust version in [`rust/`](rust) is the only version of ScanMaster. (The earlier Python and C#/WPF versions are
kept in [`legacy/`](legacy) for history only and are no longer developed.)

- **What it does, in detail:** [docs/ScanMaster-Overview.md](docs/ScanMaster-Overview.md)
- **What changed in each release:** [CHANGELOG.md](CHANGELOG.md)
- **User guides (also built into the program, press F1):** [help/](help)
- **Report a bug or suggest a feature:** Help > Report a Bug or Suggest a Feature in the program, or open an issue at
  <https://github.com/DeenadayalanMoodley/ScanMaster-releases/issues>
- **Downloads:** <https://github.com/DeenadayalanMoodley/ScanMaster-releases/releases>

---

## Features at a glance

- **Write:** a full editor with character and paragraph formatting, named styles and headings, tables, footnotes,
  comments, headers and footers, equations (spoken as mathematics and readable in braille), hyperlinks, bookmarks,
  character styles for dialogue, spelling, grammar, dictionary and thesaurus.
- **Scan and OCR:** WIA, eSCL (AirPrint Scan / Mopria) and TWAIN scanners, cameras, scanner discovery, image clean-up,
  and OCR with Tesseract (100+ languages), Windows OCR, PaddleOCR, cloud OCR (Mistral, Mathpix, Datalab), AI vision and
  the optional Docling add-on for structured PDFs, PowerPoint and Excel.
- **Listen:** read aloud by character, word, line, sentence, paragraph, page or document with SAPI 5 / Windows voices,
  online natural voices and on-device neural voices (Piper, Kokoro, Supertonic); a voice, speed, effects and
  left-right pan for every style; a pronunciation dictionary; earcons.
- **Make audiobooks:** MP3, M4A, M4B, FLAC, WAV, OGG, DAISY 2.02 / 3 and EPUB 3 talking books, with chapters, batch
  conversion and stereo placement of voices.
- **AI (optional, your choice of service):** OpenAI, Anthropic, Gemini, Mistral, OpenRouter, Hugging Face, Ollama
  (local and cloud) for an assistant, OCR proofreading, picture descriptions and *Detect Speakers*.
- **Library:** find, preview and download books from Project Gutenberg, the Internet Archive and any OPDS catalogue.
- **Formats:** open and save SMDX (native), DOCX, DOC, ODT, EPUB, PDF (including accessible tagged PDF), RTF, HTML,
  Markdown, plain text, CHM, Kindle formats and more.
- **Accessibility everywhere:** browse mode, heading shortcuts, a heading-structure checker, a Keyboard Manager with
  profiles, accessibility page templates, and keyboard-operable, labelled dialogs.
- **Private and dependable:** offline-first, settings and keys encrypted, signed updates with stable / candidate /
  beta channels, autosave and recovery, installer or portable copy.

---

## Requirements

- Windows 10 (version 2004 or later) or Windows 11, 64-bit.
- 8 GB of memory (16 GB or more recommended for on-device neural voices); no graphics card needed.
- The installer download is about 700 MB (about 2 GB installed); the portable ZIP about 880 MB.

---

## Building from source

Prerequisites: a recent stable Rust toolchain (MSVC target, Rust 1.96 or later), the Windows SDK, Python 3 (for the
help builder), and Inno Setup 7 for the installer. The Qt editor is a native shim in [`native/qt_host`](native/qt_host)
built against a patched Qt 6; the release script stages it and the Qt runtime into the distribution.

```powershell
# From the repository root, in PowerShell (not Git Bash)

# Release build: the launcher, the app, the shim and the tools, laid out under dist\ScanMaster-rust\
.\build-release-rust.ps1            # installed layout
.\build-release-rust.ps1 -Portable  # portable layout (writes portable.marker)

# Day-to-day development
cd rust
cargo build --release -p scanmaster-app
cargo test -p scanmaster-core -p scanmaster-app -p scanmaster-updatehelper -p scanmaster-launcher

# Help pages (regenerates navigation, ids and contents)
python scripts\build-help.py

# Installer
& "C:\Program Files\Inno Setup 7\ISCC.exe" /DDistDir=..\dist\ScanMaster-rust /DMyAppVersion=<version> /DMyAppVersionInfo=<version>.0 installer\ScanMaster.iss
```

Releases are signed so the in-app updater can verify them (`scripts\sign-release.ps1`); see
[docs/](docs) for the release procedure and design notes.

### Tools directory

Optional programs live in `tools/` next to the executable (not checked in): Tesseract and its language data, Pandoc
(DOC and ODT import), ffmpeg (audio export), Hunspell dictionaries, WordNet, LanguageTool with a Java runtime
(offline grammar). `tools-src/fetch-tools.ps1` downloads the ones that can be fetched.

---

## Repository layout

```
rust/                        The ScanMaster workspace
  scanmaster-app/            The application (windows, dialogs, speech, scanning, OCR, AI, library)
  scanmaster-core/           Document model, importers and exporters, audio export, OPDS, talking books, signing
  scanmaster-launcher/       The small launcher at the root of the distribution
  scanmaster-qt-host/        Rust bindings to the Qt editor shim
  scanmaster-updatehelper/   The helper that swaps files when an update is installed
native/qt_host/              The Qt 6 editor shim (C++) and the patch that gives it UI Automation support
help/                        The user guides (HTML) and their builder's inputs
installer/                   Inno Setup installer script
nvda-addon/                  The NVDA add-on
scripts/                     Build, signing and end-to-end test scripts
docs/                        Design notes, requirements and the product overview
legacy/                      Retired C# and Python versions (history only)
```

`legacy/` holds the retired C#, spike and Python versions and their build scripts, for history only (see
[legacy/README.md](legacy/README.md)). Nothing in it is built, tested or released.

---

## Licence

MIT, copyright 2026 Deenadayalan Moodley. See [LICENSE](LICENSE).
