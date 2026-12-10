# ScanMaster security audit, 9 December 2026

Scope: the Rust tree (`rust/`, branch `rust`, workspace version 2.69.0 at the start; another session bumped it to 2.70.0 and edited importers/exporters and `Cargo.lock` while this audit ran, so everything below is the working tree as read between those edits).
Method: read the code, then try to break it. Nothing was edited in the repo. A scratch crate outside the repo (path dependency on `scanmaster-core`, its own target dir) was used to feed crafted and mutated files to the real importers/exporters, with a 1 MB stack (the size of the app's main thread). `cargo audit` was installed into a scratch folder and run against `rust/Cargo.lock`. Nothing touched `F:\ScanMaster`, the real settings database or any key.

How to read the labels: **CONFIRMED** = I reproduced it (run, test, or tool output). **UNVERIFIED** = I only read the code.

The earlier audit in `rust/SCANMASTER_RUST_AUDIT.md` (October, version 2.22.4) is mostly out of date. I re-checked its security findings against current code; section 4 lists what is now fixed.

---

## 1. Ranked findings

| # | Severity | Finding | Status |
|---|---|---|---|
| S1 | Medium | A release build still honours `SCANMASTER_UPDATE_FEED`, which switches off update signature checking | CONFIRMED by reading (no debug-only gate) |
| S2 | Medium | Engine-host named pipe can be squatted or connected to by other processes | UNVERIFIED (read) |
| S3 | Medium | Known advisories in rustls, rustls-webpki, webpki-roots, bundled SQLite and others (`cargo audit`) | CONFIRMED (tool output); exploitability assessed per crate below |
| S4 | Medium | Update version string (`tag_name`) is used in file paths and downloaded to disk before the signature is checked | UNVERIFIED (read) |
| S5 | Low-Medium | DOCX and DAISY export write `javascript:`, `file:`, `ms-msdt:` and UNC links without filtering | CONFIRMED (crafted input) |
| S6 | Medium (availability) | A small crafted EPUB makes the importer burn 47 seconds and build 50,000 pages | CONFIRMED |
| S7 | Low-Medium | A panic in a main-thread menu command aborts the whole program (only five dialog actions are guarded) | UNVERIFIED (read); 40,000 mutated files found no panic in the parsers |
| S8 | Low | Library downloads have no size cap; whole-file reads of opened documents have no size cap | UNVERIFIED (read) |
| S9 | Low | LanguageTool "is it ready" check trusts whatever answers on the port | UNVERIFIED (read) |
| S10 | Low | Hardening gaps: system DLLs loaded by bare name, no `SetDefaultDllDirectories`; predictable temp names; cloud-TTS audio cache in `%TEMP%` for a week; bug-report log goes to a public repo | UNVERIFIED (read) |

---

## 2. Details

### S1. Signature checking can be switched off by an environment variable (Medium)

Where: [update_installer.rs](../rust/scanmaster-app/src/update_installer.rs) `using_test_feed()` (about line 88) and `verify_download()`; [update_checker.rs](../rust/scanmaster-app/src/update_checker.rs) line 28-32.
What: if the environment variable `SCANMASTER_UPDATE_FEED` is non-empty, `verify_download` logs "test feed in use: the update's signature is not checked" and returns without checking anything. The same variable also redirects the release feed. There is no `cfg(debug_assertions)` or feature gate, so it works in the shipped program.
Exploit scenario: any program running as the user (a malicious script, an installer that edits `HKCU\Environment`) sets the variable to a server it controls. At the next "Check for updates" the app offers that server's "update", downloads it and, in installed mode, hands it to the update helper, which launches it. The Windows elevation prompt appears for what looks like the normal ScanMaster setup. In portable mode it replaces the portable copy with no prompt. The signing scheme (which is otherwise well built: Ed25519 over version, file name and SHA-256, re-checked by the helper) is bypassed.
Not reproduced end to end (I did not run the updater against a fake feed because the update helper replaces files); the code path is unconditional.
Fix: compile the test-feed path only in debug builds or behind a cargo feature, or sign the test feed with a throwaway test key and keep verification on. Medium effort: small.

### S2. Engine-host pipe has no ownership or access protection (Medium)

Where: server side [scanmaster-speech-hosts/src/server.rs:158](../rust/scanmaster-speech-hosts/src/server.rs); client side [engine_host.rs](../rust/scanmaster-app/src/engine_host.rs) `with_host` (pipe name `ScanMasterHost-<pid>-<addon>`).
What: `CreateNamedPipeW` is called with no `FILE_FLAG_FIRST_PIPE_INSTANCE`, no security descriptor (default DACL) and no `PIPE_REJECT_REMOTE_CLIENTS`. The name is predictable (the app's process id plus the add-on id).
Scenarios: (a) a local process creates the pipe first. ScanMaster then connects as client and sends the document text it wants spoken (`SPEAK` frames) to the squatter, which can answer with arbitrary audio. (b) another process connects to the real pipe and either blocks it (the server handles one connection at a time) or makes it synthesise speech. The protocol itself only has LIST, OPTIONS, SET and SPEAK, so I found no code execution, but text disclosure and a speech hang are plausible.
Fix: create the pipe with `FILE_FLAG_FIRST_PIPE_INSTANCE | PIPE_REJECT_REMOTE_CLIENTS` and a DACL for the current user only; add a random token to the pipe name and pass it on the command line.

### S3. Dependency advisories (Medium overall)

Run: `cargo audit` with a fresh RustSec database (1,630 advisories) against `rust/Cargo.lock` (619 crates).
Applicable or worth fixing now:
- `rustls 0.23.43` (direct, used for scanner certificate pinning and by ureq): RUSTSEC-2026-0285 (TLS 1.3 messages accepted across encryption levels, medium), 0346, 0348, 0349 (low). Fix: update to 0.23.46 or newer.
- `rustls-webpki 0.103.13`: RUSTSEC-2026-0382 (certificate verification may accept distrusted intermediates). `webpki-roots` and `webpki-root-certs 1.0.9`: RUSTSEC-2026-0381 and 0383 (distrusted emSign intermediates). These affect every HTTPS call the app makes (updates, catalog, AI, library). Fix: update to the patched versions.
- `libsqlite3-sys 0.38.1` (bundled SQLite): RUSTSEC-2026-0459 (medium). The app only opens its own settings database, so exposure is low. Fix: update rusqlite and libsqlite3-sys to 0.39 or newer.
- `serde_json 1.0.151`: RUSTSEC-2026-0649, 0650 (stack overflow when parsing untrusted JSON), 0659. I ran the published stack-overflow payload against the app's JSON importer on a 1 MB stack and the 128-level recursion limit held, so this appears not to apply (the advisory needs the `raw_value` feature, which does not seem to be enabled here). Still update to 1.0.157 or newer: the fix is free.
Reviewed and judged not applicable because ScanMaster never calls the affected API:
- `zip 4.6.1` (direct) and `zip 8.6.0` (through `mathcat`): the critical/high advisories (RUSTSEC-2026-0367, 0368, 0369, 0429, 0546, 0548) are about `ZipArchive::extract` and `ZipStreamReader`. A grep of the whole tree finds no call to either; the code unpacks entry by entry with `enclosed_name()` and size limits. 0545 needs the AES feature, which is not enabled. 0547 (Shrink/Reduce/Implode decoders preallocating the declared size) lists only 8.6.0, which only `mathcat` uses on its own embedded rule archive. Fix when convenient: move to zip 9.
- `zstd-safe 7.3.0` (about a dozen "unsound" advisories): used through `zstd` for the embedded Japanese dictionary and speech hosts, i.e. trusted data. Update to 7.4 anyway.
- Unmaintained: bincode, chrono, instant, paste, rustybuzz, ttf-parser, yaml-rust. Unsound: lru 0.16.4, tokio 1.53.1, rustix 1.1.4. Yanked: chacha20, pin-project-lite, serde and friends 1.0.229. No action beyond routine `cargo update`.
Raw tool output was kept in the scratch folder (not in the repo).
Fix effort: small (one `cargo update` round plus the test suite).

### S4. Update version string is used in file paths before verification (Medium-Low)

Where: [update_checker.rs](../rust/scanmaster-app/src/update_checker.rs) `SimpleVersion::parse` (line 65); [dialogs/update.rs](../rust/scanmaster-app/src/dialogs/update.rs) (`version: info.tag_name.clone()`); [update_installer.rs](../rust/scanmaster-app/src/update_installer.rs) `run_installed` (`ScanMaster-Setup-{version}.exe` in `%TEMP%`) and `run_portable`.
What: `parse` only checks the last dot-separated piece after a `-`, so a tag such as `v9.0.0-a\..\..\x.1` parses as a valid, newer version. The raw tag is then put into a file name under `%TEMP%` and the download is written there before the signature is checked.
Scenario: someone who can edit the GitHub release (the very case signing is for) writes an arbitrary file to a path outside `%TEMP%` that the user can write to. The failed signature check then deletes it, so the window is short, but a file with attacker bytes exists on disk meanwhile.
Fix: accept only `[0-9A-Za-z.\-+]` in the tag, and download into a fresh directory using a fixed file name. Small.

### S5. Hostile hyperlinks survive into DOCX and DAISY exports (Low-Medium)

CONFIRMED with a crafted HTML page (`<a href="javascript:alert(1)">`, `file:///C:/Windows/System32/calc.exe`, `ms-msdt:/id PCWDiagnostic`, `\\evil\share\a`, and a quote-injection attempt) imported and then exported:
- HTML export filters them (`safe_href`, html.rs:638) and escapes the quote one.
- DOCX export writes every one as an external hyperlink relationship; DAISY 3 export writes every one as `href`. EPUB, Markdown, RTF and tagged PDF drop links altogether (see the incomplete-features report).
- Opening a link inside ScanMaster is safe: [hyperlinks.rs](../rust/scanmaster-app/src/hyperlinks.rs) only passes http, https, mailto and tel to ShellExecute.
Scenario: a hostile web page or document converted with ScanMaster and forwarded produces a file with active-looking links. Modern Word asks before following; older tools may not.
Fix: run `safe_href` in the DOCX and DAISY writers. Small.

### S6. EPUB spine amplification (Medium, availability)

CONFIRMED. File: an EPUB whose manifest and spine list the same chapter 2,000 times, the chapter holding 5,000 paragraphs. `read_epub` returned after 47.1 s with 50,000 pages. File size 12 KB. A larger chapter or more references scales the cost multiplicatively; memory was not measured.
Effect on a blind user: the open runs in a worker thread so the window stays alive, but the program is unusable for the duration and may exhaust memory.
Fix: skip a spine entry already imported, cap total blocks/pages (as `limits.rs` already does for bytes and depth). Small.

### S7. No panic containment on the main thread (Low-Medium)

[dialogs/framework.rs](../rust/scanmaster-app/src/dialogs/framework.rs) `guard_action` wraps five dialog actions. The main window procedure and `handle_command` (every menu command, around 300 ids) are not wrapped; a panic in an `extern "system"` callback aborts the process. Recovery copies (`recovery.rs`) limit the loss to the last autosave.
I could not find a crashing input: roughly 40,000 mutated documents (docx, epub, smdx, pdf, html, markdown) and about thirty hand-made hostile files produced zero panics. So this is a missing safety net, not a known crash. Fix: wrap `handle_command` and the long-running message handlers in `catch_unwind`; report through the screen-reader announce path. Small to medium.

### S8. Missing size caps (Low)

- [library.rs](../rust/scanmaster-app/src/library.rs) `download` has a 10-minute timeout but no byte cap, so a malicious OPDS server can fill the disk. (Feed pages are capped at 8 MB.)
- `import_document_from_path` reads whole files with `std::fs::read` (main.rs, around line 5616 onward) with no size check; a multi-gigabyte file is read into memory.
- Update download and the release feed body have no cap either (the signature, once checked, makes the update itself safe).
Fix: cap and fail with a spoken message. Small.

### S9. LanguageTool readiness (Low)

[language_tool_server.rs](../rust/scanmaster-app/src/language_tool_server.rs) `ensure_started`: if the configured port is already served by something else that answers `/v2/languages`, the app uses it and sends document text to it for grammar checking. Same-machine only. Fix: pick a free random port and check that the child process we started is the one listening. Small.

### S10. Hardening notes (Low)

- `LoadLibraryW("msftedit.dll")`, `uxtheme.dll`, `d3d11.dll` by bare name and no `SetDefaultDllDirectories`; the installed copy is under Program Files (admin-writable only) so this matters only for portable copies on user-writable media. Fix: call `SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32 | LOAD_LIBRARY_SEARCH_USER_DIRS)` at startup.
- Temp names built from the process id or a hash of the clock (`random_hex`) in chm.rs, pandoc.rs, ocr_tesseract.rs; per-user `%TEMP%` limits this to same-user attackers.
- Cloud-TTS cache: `%TEMP%\ScanMaster-cloud-tts-cache`, keyed with a non-cryptographic FNV-1a hash of provider, voice and text, kept a week. It holds audio of the text read aloud. Fix: use the app's cache directory, hash with SHA-256, shorten retention.
- Bug report (`bug_report.rs`): the optional log tail goes into a public GitHub issue. User names in paths are redacted; document titles and file names are not. The user chooses whether to include the log.
- Gemini and Google Cloud TTS put the API key in the URL query string (`ai_providers.rs:328, 359`, `cloud_tts.rs:269, 480`). I found no place that logs the URL, but a proxy or error text could. Prefer the `x-goog-api-key` header.
- Portable settings: the AES-GCM key is stored in the same database (documented design); anyone who copies `F:\ScanMaster\...\preferences.db` can read the API keys. Installed copies use DPAPI.
- `sha256_hex_file` (download_verify.rs) reads whole files into memory (models can be gigabytes).

---

## 3. What I tried and found robust (CONFIRMED unless marked)

Crafted files, 1 MB stack, one run each:
- HTML nested 200,000 divs, 200,000 spans, 50,000 nested lists, 20,000 nested tables: parsed in under 0.2 s, no overflow.
- Markdown nested 200,000 block quotes, 5,000 indent levels, 200,000 emphasis markers and brackets: fine (under 0.3 s).
- XML nested 200,000 deep, OPDS nested 100,000 deep: refused with "nested too deeply" (`limits::MAX_XML_DEPTH`).
- Billion-laughs entity document: parsed instantly, no expansion (the parser does not expand DTD entities).
- DOCX: 3,000-deep tables and 300-deep content controls refused cleanly; a 200 MB decompressed `document.xml` (205 KB file) parsed in 0.3 s; a 300 MB one was refused by the per-entry limit (but with a misleading message, see the other report); 400,000 paragraphs 1.2 s.
- EPUB with a manifest path of `../../../../Windows/win.ini`: not read (entries are looked up only inside the archive).
- Zip-slip: every extraction site (`addon_manager`, `update helper swap.rs preflight`, `lfm3_audio`, `phonon_import`) uses `enclosed_name()` and rejects non-normal components; add-ons unpack to a staging folder first.
- PDFs: page-tree cycle, 100,000-deep arrays and dictionaries, a 400 MB FlateDecode stream, 200,000 page references, truncated and garbage files: no panic, no crash, under 1 s.
- WAV with zero rate, zero channels, 4 GB declared size: refused.
- MOBI with a damaged record list: refused.
- Images: an HTML data-URI PNG declaring 60,000 x 60,000 pixels: the importer returned at once (it does not decode pictures; bytes are capped by `MAX_IMPORTED_IMAGE_BYTES` when pictures are resolved, which I read but did not run); HTML `file:` and UNC image sources are not read when opening a page (`resolve_under` confines to the page folder; no network fetch).
- Mutation fuzzing: 8,000 mutated inputs each for docx, epub, smdx, pdf; 3,000 each for html and markdown; zero panics, zero runs over 3 s.

By reading:
- Link opening (`hyperlinks.rs`, `safe_markup::safe_href`): only http, https, mailto, tel; control characters and whitespace stripped before the scheme check; UNC refused.
- Update signing (`update_trust.rs`): Ed25519 over `version + file name + SHA-256`; the helper re-hashes just before use; installed mode refuses non-https; the transactional swap has preflight (`swap.rs`: safe names, size limits, required files) and a rollback journal.
- Add-on and voice downloads: SHA-256 pinned or refused (`download_file`), temp file then rename, catalog signed with the release key (`addon_remote::parse_verified`), and `problem_with` rejects unsafe paths, non-https URLs and unknown categories.
- Scanner TLS (`escl_trust.rs`): certificate pinning on first use (SSH-style) with the handshake signature checked; no blanket "accept any certificate" any more.
- SQL: every query is parameterised; the only `format!` SQL uses table names from internal constants.
- No `unsafe` in `scanmaster-core`; unsafe in the app is Win32/COM, in the Qt host and speech hosts is C-ABI plumbing (not individually audited: roughly 1,560 occurrences in the app crate).
- No secrets in tracked files; `preferences.db`, `scan_master.db` and the logs in the repo root are git-ignored; the signing key lives under the user profile (`scripts/sign-release.ps1`), not the repo.
- Subprocesses (pandoc, hh.exe, ffmpeg, tesseract, java for LanguageTool/EPUBCheck, engine hosts, Docling) are started with argument vectors, not through a shell; the file path is passed as one argument. Tools are found under the install's `tools` folder first.

## 4. October audit findings re-checked and now fixed (CONFIRMED by reading current code unless noted)

Save truncating the only copy (now `safe_write.rs` atomic write, backup failure aborts); save completion applied to the wrong tab (now carries tab id and revision); AI Tasks message collision (now distinct ids 0x8032 / 0x8034); removing one Piper voice deleting all (now per-file); eSCL job location and ADF source (now handled); the no-Qt build (now compiles: `cargo check -p scanmaster-app --no-default-features` succeeded in a scratch target dir, against the working tree at that moment); EPUB images (now packaged); scanner TLS (now pinned); unsigned updates (now signed); archive bombs and deep nesting (`limits.rs`); HTML/CSS injection (`safe_markup.rs`).

## 5. What I could not check

- The Qt shim DLL, the patched Qt accessibility code and the C++ in `native/qt_host`: out of the Rust tree and not built here.
- Third-party binaries shipped in `tools` (pandoc, ffmpeg, tesseract, JRE, LanguageTool, Docling, dtwain): versions and CVEs not assessed.
- `hh.exe -decompile` (CHM): whether it can be made to write outside its output folder on a hostile CHM; I did not test it.
- Real cloud services, real scanners and cameras, and screen-reader behaviour.
- Installer script permissions beyond reading `ScanMaster.iss` (installs to Program Files as admin; per-user install is allowed by dialog).
- Authenticode signing of the shipped executables (the update scheme uses its own Ed25519 key; I did not check whether the exe is Authenticode-signed, which affects the elevation prompt text).
- End-to-end exercise of S1, S2 and S4.
