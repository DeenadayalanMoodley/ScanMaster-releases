# ScanMaster: incomplete and unfinished features, audit of 9 December 2026

Scope: Rust tree (`rust/`, branch `rust`, 2.69.0 at the start; a parallel session moved it to 2.70.0 and was editing importers/exporters while I worked).
Method: nothing from old notes was trusted. Every claim below was checked against the current code, and where possible by running something: a scratch crate outside the repo that calls the real `scanmaster-core` importers/exporters, the bundled `pandoc.exe`, the help builder's `--check`, a Python script that cross-checks every menu command id against the command handler, and a `cargo check` of the no-Qt build into a scratch target directory. The repo was not edited.
Labels: **CONFIRMED** = I proved it by running something or by an unambiguous read. **UNVERIFIED** = needs hardware, accounts or a screen reader that I do not have here.
Severity is judged by the effect on a blind NVDA/JAWS user: High = a common task fails or loses work; Medium = a feature is missing or silently lossy; Low = polish or maintenance.
Size: small = under a day, medium = a few days, large = a week or more.
Security findings are in [audit-security-2026-12.md](audit-security-2026-12.md).

---

## 1. Findings, ranked

### I1. Plain text, HTML and Markdown files that are not UTF-8 cannot be opened (High, small) — CONFIRMED

Where: `import_document_from_path` in [main.rs](../rust/scanmaster-app/src/main.rs) (the `PlainText`, `Html` and `Markdown` arms, around line 5616-5645) uses `std::fs::read_to_string`.
Evidence: I ran exactly that call on two files. `café naïve résumé` saved as Windows-1252 (an ordinary old `.txt`) and a Notepad "Unicode" file (UTF-16 with byte-order mark) both fail with `stream did not contain valid UTF-8`. The user sees "failed to read: stream did not contain valid UTF-8". A web page with a `<meta charset=windows-1252>` fails the same way.
Why it matters: a large share of the plain-text files a blind reader receives (old e-mail exports, DOS-era text, Windows "Unicode" text) are not UTF-8. The format simply will not open, with no hint about why.
Fix: read bytes; honour a UTF-8 or UTF-16 byte-order mark; otherwise try UTF-8 and fall back to the system code page (and read `<meta charset>` for HTML). A small amount of code and a test with the two sample files.

### I2. Importing legacy `.doc` can never work (High-Medium, medium) — CONFIRMED

Where: [pandoc.rs](../rust/scanmaster-app/src/pandoc.rs) `import_via_pandoc`; [installer/ScanMaster.iss:255](../installer/ScanMaster.iss) ("Pandoc - DOC and ODT document import"); the open dialog and the "Supported:" message in main.rs list `.doc`.
Evidence: the bundled `dist\ScanMaster-rust\tools\pandoc.exe` is version 3.9.0.2. `--list-input-formats` has no `doc` (it has `docx`, `odt`, `pptx`, `xlsx`, …). Running the app's exact command on a Word 97 file gives exit code 21: "Unknown input format doc … Pandoc can convert from DOCX, but not from DOC". ODT does work: I made an ODT with pandoc and imported it with the app's command (heading, bold, link and table all arrived).
Effect: `.doc` is offered, installed as a feature, and always fails, with the raw pandoc error text. Old Word files are common.
Fix options: (a) read `.doc` text yourself from the compound-file format (medium; text and basic structure only), (b) route `.doc` through Docling if it can read it (check), (c) at minimum say plainly "Save it as .docx in Word and open that" and stop offering it. Also replace the deprecated `--no-highlight` flag (pandoc 3.9 already warns; use `--syntax-highlighting=none`), small.

### I3. Hyperlinks are silently lost when exporting to EPUB, Markdown, RTF and tagged PDF (Medium, small each) — CONFIRMED

Evidence: imported an HTML page with five links, exported to each format, searched the output. DOCX, HTML and DAISY keep the links. EPUB chapter text has `<p>js file msdt ok quote unc</p>` with no anchors; the Markdown export has the words and no `[text](url)`; `rtf.rs` contains no `HYPERLINK` field code at all; the tagged PDF has no `/URI` link annotations (and so no tagged Link elements). Note: another session was editing the Markdown writer during this audit, so re-run the check after it lands.
Effect: a talking-book or accessible-PDF made from a page loses every link; the user is not told.
Fix: write `<a href>` (through `safe_href`) in the EPUB writer, `[text](url)` in Markdown, a `HYPERLINK` field in RTF, and Link structure elements plus URI actions in the tagged PDF. Small to medium each.

### I4. A too-large archive entry gives a wrong error message (Low, small) — CONFIRMED

A DOCX whose `word/document.xml` expands past the 256 MB per-entry limit (a 300 KB file) is refused with "invalid .docx: word/document.xml not found in .docx". The limit works; the message is misleading ("the part is larger than the limit" would be true). Where: the `limits::read_archive_entry` error is turned into `None` in `docx.rs` (`read_part`, line ~470) and the same pattern in `epub.rs` (~762) and `daisy.rs`.

### I5. PaddleOCR has no Chinese, Japanese or Kannada (Medium, medium) — CONFIRMED by reading

[ocr_paddle.rs:37-47 and 80-85](../rust/scanmaster-app/src/ocr_paddle.rs): `model_set_for` returns "PaddleOCR language '…' is not wired up yet." for those. Eleven other scripts work. Tesseract has the other languages, but Chinese and Japanese readers lose the neural option. The code's own comment explains why (no safely paired model and dictionary). Needs a sourced model pair or a plain statement in the UI and help.

### I6. Help is missing pages for several shipped features (Low-Medium, small) — CONFIRMED by search

The help builder says the committed pages are up to date (`scripts/build-help.py --check`: "Help is up to date."). But searching all 14 help pages finds no mention of: ODT or CHM opening and ODT saving (the "Open" paragraph lists docx, EPUB, HTML, text, RTF, Markdown, PDF, Docling Office and Kindle only), and the LFM3 voice (also no page uses the names "Speak Selection" or "Read selection"; the feature may be documented under another name). Only one page each mentions pronunciation, release notes, the debug output window and Pandoc. Check each against the menus before the next release. (I did not compare every keyboard shortcut in `keyboard_shortcuts.html` against the registry.)

### I7. No localisation (Medium for non-English users, large) — CONFIRMED by absence

Every menu, dialog and spoken message is a Rust string literal. There is no string table, resource file or locale switch anywhere in the app or core crates (searched for gettext, fluent, `.po`, translations, i18n, l10n). Voices and OCR languages are plentiful; the interface is English only. A decision for the owner; the cost is finding and extracting every string.

### I8. Main-thread commands are not protected from panics (Low-Medium, small) — CONFIRMED by reading

See S7 in the security report. 311 menu command ids are handled in one `handle_command`; only five dialog actions use `guard_action`. I found no input that panics (about 40,000 mutated files), so this is a missing net rather than a known fault.

### I9. Qt-only features on the RichEdit fallback (Low, medium) — CONFIRMED by reading

Qt is the default editor. `SCANMASTER_EDITOR=richedit` (the one-release fallback) still builds; on it Insert Table inserts the text `[Table: R rows x C cols]` ([richedit_bridge.rs:1478](../rust/scanmaster-app/src/richedit_bridge.rs) with a `TODO: Port the full ITextRange2::InsertTable`), pictures fall back to a text placeholder, and `required_capability` shows "…need the Qt editor" for Qt-only commands. Fine while it is only a fallback. When RichEdit is removed, delete this code rather than finishing it.

### I10. Stale "not wired" comments mislead audits (Low, small) — CONFIRMED

Several file headers still say things are stubs or unwired when they are working. This is exactly what produced the false "dead feature" reports. Examples: `scan.rs` header says WIA scanning (`wia_transfer`) "is itself still a stub" (it is implemented and saves through `ImageFile.SaveFile`, scan_wia.rs:355); `ocr_windows.rs:34`, `ocr_tesseract.rs:28`, `ocr_paddle.rs:46`, `language_tool_server.rs:11`, `ffmpeg.rs:13`, `preferences_db.rs:14`, `app_paths.rs:9`, `update_installer.rs` ("Not wired into any menu/command yet"); `main.rs` comment blocks at lines 184-560 call whole menus "structural placeholders"; `speech_settings.rs:846` says Japanese and Chinese Kokoro are "not supported yet" (the project notes say they are done; I did not verify). Delete or correct them.

### I11. Smaller items (Low) — CONFIRMED by reading

- Clips: save errors are thrown away (`clip_store.rs:121`, `let _ = write_atomically(...)`), so a failed write to the clips file is silent.
- `import_html` took about 36 ms for a 400-byte page in the mutation test (300 imports in 10.7 s). The cause was not found (most regexes are cached; one per-heading regex at html.rs:1657 is built per call). It matters for converting thousands of small pages (CHM, batch conversion). UNVERIFIED cause.
- The CHM importer, Docling, Pandoc and EPUBCheck all depend on tools in `tools\`; on a portable copy missing them the messages mention paths rather than the fix. Not exercised.

---

## 2. What I checked and found complete

Command handling (CONFIRMED by script):
- All 311 command ids defined in main.rs were cross-checked against `handle_command` and its `..=` ranges: every id is handled except `ID_FILE_RECENT_EMPTY` (the grey "no recent files" line) and `ID_SEP` (separators). No arm is an empty block, and the only `println!` arms are the Browse Mode and "already continuous" notices. The final catch-all prints "unrecognized WM_COMMAND id", which nothing reaches today.
- The keyboard registry maps command names to those same ids ("table.sort" and so on), so a shortcut cannot point at nothing.
- Table commands (about 90 ids) are dispatched through ranges to `do_table_command` and friends; the table family has its own audit and tests.

Preferences (CONFIRMED by script plus reads): I listed every settings key written by `dialogs/preferences.rs` and checked that something else reads it. All have a reader except the ones that read through a variable instead of the literal, which I then traced: speech highlight word/sentence/paragraph and colours are read in main.rs:1072-1074; math speech style, verbosity and braille code are read in `math_speech.rs:83`. So the previously reported "dead" speech highlight, effect, device and math settings are wired. One key, `prefs.speech_live_preview`, appears only in its own dialog file (speech_settings.rs); I did not trace it further.

Formats and tools (CONFIRMED by run unless noted):
- Core importers parse DOCX, EPUB, SMDX, PDF text, HTML, Markdown, MOBI, WAV, OPDS and Docling JSON without panic on valid, hostile and mutated input (see the security report).
- ODT import through bundled pandoc: works (test file round-trips).
- EPUB export packages images (`package_images`, read).
- Help builder, links and headings: up to date.
- No-Qt build: `cargo check -p scanmaster-app --no-default-features` finished cleanly (the October audit's F08 is fixed).
- Update signing, add-on catalog signing, pinned downloads, transactional swap: present and consistent (read).
- Scanning: eSCL now follows the scanner's `Location` header (`resolve_job_location`), keeps the source (platen or feeder) separate from duplex (`ScanSource`), WIA selects the feeder (`scan_wia.rs:393`), TWAIN loads `dtwain64u.dll` from the install's `tools\dtwain`. All of this is code I read; none of it ran against hardware.
- Library (OPDS): feed parsing, safe file names (`safe_name`), fixed extensions, sign-in sent only to the library's own host, http with a password refused.
- Crash recovery: `recovery.rs` keeps a copy of every dirty document (named or not) and offers it next start.
- Atomic saves with a backup: `safe_write.rs` used for save, save as, and the recovery copies.

## 3. Could not check (UNVERIFIED)

- Everything needing hardware: WIA/TWAIN/eSCL scanners, cameras, printers, audio devices.
- Everything needing an account or key: cloud OCR (Mistral, Mathpix, Datalab), cloud TTS, AI providers, Bookshare and other custom OPDS libraries, GitHub bug filing.
- Screen-reader behaviour of any dialog (NVDA/JAWS/Narrator) and the Qt accessibility patch.
- Whether each shortcut in the help matches the registry; whether every Preferences control is announced with a label.
- Installer and portable-zip differences (read `ScanMaster.iss` only; no installer was built or run).
- The full `cargo test` suite: another session was editing the tree, so a failing test would not be attributable. I did not run it.
- Kokoro Chinese and Japanese, Docling Auto mode, language packs download, engine hosts for Piper/Supertonic/Phonon/Neural Voices/LFM3 beyond reading the host launcher and pipe code.

## 4. Top ten, in the order I would fix them

1. I1 non-UTF-8 text/HTML/Markdown will not open (small, High).
2. I2 `.doc` import cannot work (medium, High-Medium).
3. I3 hyperlinks lost in EPUB, Markdown, RTF, tagged PDF (small each, Medium).
4. Security S1, update signature bypass through an environment variable (small).
5. Security S3, dependency updates, one `cargo update` round (small).
6. Security S6, EPUB spine amplification (small).
7. Security S2, engine-host pipe protection (small).
8. I8/S7, wrap `handle_command` in `catch_unwind` (small).
9. I4, honest "too large" message (small), and I6 help gaps (small).
10. I5 PaddleOCR languages (medium) and I7 localisation (a decision, large).
