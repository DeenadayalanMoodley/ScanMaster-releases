# ScanMaster Rust codebase audit and feature status

Audit date: 14 October 2026 (Africa/Johannesburg). Workspace version: 2.22.4. Git revision: `56b94c078a28e86a742cfe8c7a57790332a82fe6`.

Snapshot boundary: the workspace was clean when inspection began. During report assembly, concurrent edits added `Win32_UI_HiDpi` to `scanmaster-app/Cargo.toml` and 57 lines of DPI/menu diagnostics and handling to `scanmaster-app/src/main.rs`. This audit did not make or revert those edits. Findings and compiler line references refer to the earlier inspected/tested snapshot; function names provide stable navigation. Appendix A was generated afterward and therefore shows `main.rs` at 11,280 lines. The added DPI behavior was inspected as a diff but was not included in the completed test runs or certified here.

## 1. Assessment

**The implementation has substantial working core functionality, but it is not ready for an unconditional reliability or security sign-off.** The most urgent issues are asynchronous save state corruption, non-atomic document writes, destructive add-on removal, executable update trust, HTML injection, EPUB image loss, and incomplete scanner protocol handling. A compiler-confirmed message collision breaks AI Tasks model refresh. The advertised build without the Qt feature fails compilation.

The application is considerably more complete than its numerous old “spike”, “not wired”, and “placeholder” comments suggest. Current code connects Qt editing, multiple speech engines, scanning, cloud OCR, document conversion, printing, comments, bookmarks, equations, and image processing. Those comments must not be used as the feature-status authority.

This report makes no code changes. It is the only requested deliverable. Existing tests and build checks were run; their generated build artifacts and disposable test files are not implementation changes.

## 2. Scope, evidence, and limits

### 2.1 Workspace coverage

All five Cargo workspace members, their manifests, the lockfile, Rust source inventory, examples, and integration-test inventory were included. Review combined module/call-path inspection, workspace-wide searches, detailed inspection of higher-risk paths, existing automated tests, and compilation checks. Appendix A enumerates every Rust file so that inventory coverage is explicit.

| Crate | Rust files including examples and tests | Lines | Test annotations | Responsibility |
| --- | ---: | ---: | ---: | --- |
| scanmaster-app | 134 | 74,671 | 301 | Windows application, dialogs, editor adapters, scanner/OCR/TTS integrations |
| scanmaster-core | 60 | 23,713 | 292 | Document model, formats, audio processing, AI payloads, phonemes, update logic |
| scanmaster-launcher | 2 | 284 | 7 | Launch installed application and promote update sidecars |
| scanmaster-qt-host | 5 | 2,689 | 0 | Dynamic Qt C ABI bridge, old UIA spike, manual exercisers |
| scanmaster-updatehelper | 3 | 735 | 10 | File replacement, installer launch, process waits, restart |
| **Total** | **204** | **102,092** | **610** | Entire Rust workspace inventory |

Line counts are physical lines, including comments and tests. Test annotations are an inventory metric, not a coverage percentage.

The native Qt shim, patched Qt accessibility implementation, installer scripts, packaging pipeline, and bundled third-party binaries live outside the Rust source boundary or are supplied as runtime assets. Their behavior cannot be certified by this Rust audit. `target/` is generated output; `scratch_regression/` contains runtime regression assets rather than another Cargo member. Neither is treated as authored Rust implementation.

This is a broad static and automated-test audit, not a claim that every statement in 102,092 lines was individually proven correct. No interactive application session, physical scanner/camera/printer operation, live paid AI request, screen-reader session, exploitation, or production update was performed. No fuzzing, external penetration test, or dependency advisory database scan was completed. Findings below distinguish confirmed source defects from validation gaps and hardening recommendations.

The Markdown accessibility and desktop developer guidance informed the report. The web accessibility skill's required named lead could not run because its configured model was unsupported; a fallback reviewer completed a focused static review of HTML and EPUB exports. That review is not an accessibility conformance certification.

### 2.2 Checks performed

Toolchain: `cargo 1.98.1`, `rustc 1.98.1`, Windows.

| Check | Result | Meaning |
| --- | --- | --- |
| `cargo test --workspace --offline --locked` | Application test result reported 273 passed, 13 failed, 15 ignored | Default-feature application compiled. The runner remained open after reporting the result and was interrupted; do not treat this as a clean whole-workspace test exit. |
| `cargo test -p scanmaster-core -p scanmaster-launcher -p scanmaster-updatehelper -p scanmaster-qt-host --offline --locked` | Passed | Independently completed the non-application crate suites and doc tests. |
| Core unit suite | 285 passed, 0 failed, 7 ignored | Strong evidence for tested document/audio/AI/phoneme logic, not universal format fidelity. |
| Launcher unit and integration suites | 7 passed, 0 failed | Argument forwarding, exit handling, sidecar promotion, launch failures. |
| Update helper unit and integration suites | 10 passed, 0 failed | Tested swap, basic rollback, restart, process-wait behavior. |
| Qt host unit suite | 0 tests | Compilation is not proof of Qt editor or accessibility behavior. Examples were compiled, not interactively exercised. |
| `cargo check --workspace --no-default-features --offline --locked` | Failed with two E0433 errors | RichEdit-only configuration has unguarded Qt references; see F08. |
| `cargo metadata --offline --locked --format-version 1` | Completed | Dependency metadata contradicts the declared Rust 1.75 minimum; see F09. |
| `cargo audit --version` | Tool unavailable | Known dependency vulnerabilities remain unassessed. No assertion of “no CVEs” is justified. |
| Git status/diff before report creation | No source changes shown | Implementation was left unchanged. |

Across the observed application results and independently completed other suites: **575 passed, 13 failed, 22 ignored**. This is a combined count, not a successful single workspace run.

Eleven application failures concern DPAPI-dependent preferences or clips, including legacy-encryption migration assertions. The environment returned `DPAPI encrypt failed ... 0x80070002`. Two failures concern real update-download network tests: socket access was forbidden (`os error 10013`), and a missing-helper test did not reach its expected error because the earlier download failed. These failures do not establish that DPAPI or downloads fail on normal installations. They do establish that the suite is environment-dependent and was not fully green here.

Failed application tests:

- `ai_tasks::tests::tasks_fall_back_to_the_ai_page_and_grammar_to_languagetool`
- `clip_store::tests::a_plaintext_json_file_from_before_encryption_migrates_to_encrypted_on_next_save`
- `clip_store::tests::add_persists_encrypted_and_survives_a_real_reopen`
- `clip_store::tests::dpapi_encrypt_then_decrypt_round_trips_and_the_plaintext_is_absent_from_the_ciphertext`
- `clip_store::tests::remove_and_update_and_search_and_by_category_all_work_on_a_real_store`
- `ocr_proofreader::tests::proofread_page_falls_back_when_ai_enabled_but_no_flags_requested`
- `preferences_db::tests::get_setting_int_and_bool_parse_correctly`
- `preferences_db::tests::keyboard_profiles_get_a_real_default_seeded_on_first_access`
- `preferences_db::tests::legacy_plaintext_settings_are_migrated_on_read`
- `preferences_db::tests::portable_settings_travel_with_the_database`
- `preferences_db::tests::settings_round_trip_through_real_dpapi_encryption`
- `update_installer::tests::download_with_progress_real_small_file_reports_completion_and_writes_real_bytes`
- `update_installer::tests::run_portable_errors_cleanly_when_the_update_helper_is_missing`

## 3. Feature status: yes or no, and when it works

“Yes” below means a real supported implementation exists and available tests or direct source evidence support the **limited behavior stated**. It does not mean every end-to-end scenario passed. “No” means a confirmed defect, absent capability, or lack of the external validation needed to claim that feature works; the evidence column identifies which. “No: unverified” is not an assertion that the feature is broken. No completion dates are invented: each row states the prerequisites or fixes needed.

### 3.1 Documents, formats, editing, and review

| Feature | Works? | Evidence and conditions | Fix or improvement needed |
| --- | --- | --- | --- |
| Core document model, built-in styles, serialization | Yes | Core tests passed for model/style/basic serialization behavior. | Preserve the distinction between document JSON and image-inclusive archive formats; `image_data` is skipped in ordinary JSON. |
| SMDX import/export | Yes | Core archive/XML round-trip tests passed, including images. | Add hostile-input limits and malformed XML cases; F15. |
| Plain-text import/export | Yes | Core tests passed; text-only conversion. | Explain formatting loss; extend input encoding support beyond UTF-8 where required. |
| RTF export and Windows RTF import | Yes | Core exporter and application RichEdit import tests ran; basic formatting and tested table/language cases. | Corpus-test fonts, nested tables, notes, and loss reporting. |
| DOCX import/export | Yes | 23 core tests cover selected structures and metadata. | Treat complex Word fidelity as limited; add real-world nested tables, revisions, fields, drawings, and relationship cases. |
| HTML import/export | Yes | Text, selected formatting, images, tables, comments have implementations and core tests. | Not safe for untrusted content until F10–F12; fix language/alternative gaps in F23. |
| Web page ZIP export/open | Yes | ZIP creation and image resolution implemented and tested in core. | Bound archive reads and restrict filesystem references. |
| Markdown import/export | Yes | Core tests passed; parser delegates to HTML importer. | Not a lossless archival format; relative image materialization is absent in the main Markdown import branch. |
| EPUB import | Yes | Core tests passed for selected spine/navigation/image handling. | Expand encoding, non-linear spine, navigation, and malformed container coverage. |
| EPUB image-preserving export | No | Confirmed: chapter writer converts image blocks to paragraph fallback; F13. | Package image bytes, declare manifest entries, emit image elements and alternative text. |
| Basic text EPUB export | Yes | Core tests passed for book structure and selected content. | Fix raw MathML injection and accessibility gaps; validate with a real EPUB validator and readers. |
| PDF text import | Yes | Core tests passed; actual text extraction and metadata parsing. | Text extraction is not layout reconstruction and does not extract imported page images in this path. |
| Full PDF visual/layout fidelity on import | No | Plain extraction cannot preserve all structures/images. | Use tested Docling/cloud/image workflows; add image extraction and layout corpus checks. |
| Tagged PDF export | Yes | Core structural export tests passed; tags, headings, formulas, headers/footers implemented. | Do not equate library checks with full PDF/UA conformance; F24. |
| Guaranteed accessible PDF export | No | Main encoder falls back to untagged PDF after tagged export fails. | Offer a strict accessible-export mode that fails instead of downgrading. |
| ODT import/export | No: unverified | Pandoc subprocess path exists; full format workflows were not exercised. | Validate bundled Pandoc, images, timeouts, and packaging; F21. |
| Legacy DOC import | No: unverified | Code delegates to Pandoc; whether the actual bundled converter accepts legacy binary DOC was not demonstrated. | Exercise real DOC samples; provide a compatible converter or explicit unsupported error if needed. |
| Legacy DOC export | No | Explicit import-only rejection. | Implement a supported converter or retain clear import-only UI. |
| CHM import | No: unverified | Windows `hh.exe` decompile and HTML import exist. | Test real CHM/legacy encoding and constrain extracted resource references. |
| CHM export | No | Explicit import-only rejection. | Implement only if product scope requires it. |
| PowerPoint/Excel import | No: unverified | Office extensions route to external Docling. | Verify supported extensions, bundled tool, sheets/slides reading order and images. |
| PowerPoint/Excel export | No | Explicit import-only rejection. | Add format writers if required. |
| Legacy SMF import | Yes | Main import dispatch exists; limited archive/XML path. | Add representative compatibility samples and bounded reads. |
| Legacy SMF export | No | Explicit import-only rejection. | Use SMDX or implement only if compatibility requires it. |
| DRM-free MOBI/PRC/AZW/AZW3 import | Yes | Five core MOBI tests passed; PalmDOC/MOBI and selected KF8 paths. | F15 limits; expand actual book corpus and encoding coverage. |
| DRM, HUFF/CDIC, KFX, Kindle export | No | Explicitly unsupported paths. | Show exact limitation; DRM-free HUFF/KFX would require new parsers. |
| Default Qt editor | No: unverified | Factory and bridge are wired; shim loads dynamically. No Qt host automated tests. | Verify shipped DLL/Qt versions, real editing, all round trips and accessibility. |
| Existing RichEdit backend | Yes | Application contains tested RichEdit operations; runtime selection exists in default build. | Advanced Qt-only capabilities remain absent; F25. |
| Build without Qt feature | No | Compiler-confirmed E0433 at main.rs:10911 and 10915; F08. | Feature-gate all Qt event references and test this build in CI. |
| New/open/multiple tabs/recent files | Yes | Concrete main-window commands and per-tab state. | Validate asynchronous task identity, save/close/tab-switch scenarios; F01/F03. |
| Reliable Save/Save As/autosave | No | Saves exist but F01–F03 can corrupt state or lose data. | Stable task identity, revision checks, atomic replacement, awaited close flow. |
| Backup-on-save guarantee | No | Backup-copy failure is logged and save still overwrites. | Fail or obtain an explicit override when a required backup cannot be made; F02. |
| Crash recovery for all documents | No | Autosave only handles active, dirty tabs with an existing path. | Separate recovery snapshots for every dirty tab, including unnamed documents; F26. |
| Clipboard, undo/redo, selections | Yes | Native editor operations exist and selected RichEdit tests passed. | Exercise rich clipboard formats, Unicode and both backends. |
| Find/replace and case transforms | Yes | Shared regex/UTF-16 helpers and commands implemented. | Stress zero-width patterns, replacement semantics, surrogate pairs and formatting preservation. |
| Sort lines with arbitrary Unicode | No | Selection positions are UTF-16 but range expansion indexes `Vec<char>`; F16. | Use one position unit and preserve paragraph separators. |
| Font/paragraph/list/styles/tabs/borders dialogs | Yes | Real dialogs and backend setters, rather than menu-only placeholders. | Verify persistence and backend parity; several dialogs have no behavior tests. |
| Real table editing on Qt | No: unverified | Structured Qt path exists; RichEdit default table insertion is a text placeholder. | Test insert/edit/navigation/save and disable unsupported fallback commands; F25. |
| Insert image/equation/object/date/time | Yes | Main commands and model/MathML code exist. | Validate image/OLE limitations, sanitize MathML, and test native visual behavior. |
| Footnotes/endnotes round-trip anchors | No: unverified | Notes exist in model/formats, but default note insertion ignores note ID. | Carry a real anchor through editor load/extract/save; F25. |
| Headers/footers/page setup/TOC | Yes | Document metadata and relevant dialogs/export paths exist. | Verify each format's support and regenerable TOC behavior; avoid blanket fidelity claims. |
| Page and heading navigation | Yes | Continuous-editor page boundary and heading logic, including tests. | Use cached structural indexes for large books. |
| Move/reorder pages without content loss | No | Confirmed plain-text replacement loses rich content; F14. | Move structured fragments, annotations and metadata atomically. |
| Comments/bookmarks/character styles on Qt | No: unverified | Qt mark/range primitives and dialogs exist. | Test editing movement and persistence; RichEdit defaults silently omit these capabilities. |
| Heading lint and word count | Yes | Real structure/count commands. | Add malformed heading levels and large-document tests. |
| Spell check, live marks, autocorrect | Yes | Checker, rule application and selected pure helpers tested. | Requires matching dictionaries; test actual typing, both backends and language switching. |
| Dictionary/thesaurus | Yes | WordNet reader and optional AI fallback implemented. | Require corpus/tool presence; label AI answers and unsupported language behavior. |
| Grammar checking | No: unverified | LanguageTool and AI paths exist. | Validate tool/server lifecycle, chosen language, privacy, and replacements; F21/F27. |
| Clips with dependable persistence | No | Save errors are silently discarded; F17. | Return errors, atomic writes, portable behavior and recovery. |
| Old WebView2/ProseMirror editor path | No | `editor_bridge.rs` is not declared in main; `prosemirror.rs` is not exported by core lib. | Archive/remove legacy code or explicitly restore and test it. |

### 3.2 Scanning, OCR, AI, speech, and deployment

| Feature | Works? | Evidence and conditions | Fix or improvement needed |
| --- | --- | --- | --- |
| WIA enumeration/capability/scan implementation | No: unverified | Current code includes acquisition, despite old enumeration-only comments. | Hardware-test WIA1/WIA2; verify capabilities and blocked-driver behavior. |
| TWAIN/DTWAIN enumeration and scanning | No: unverified | Dedicated STA worker and real FFI acquisition exist. | Validate matching DLL/ABI/devices; handle worker cancellation after timeout; F20. |
| eSCL discovery and capability parsing | Yes | Parser/private-host unit tests passed; mDNS/subnet paths implemented. | Live discovery remains unverified; replace ad hoc URL parsing and secure TLS policy; F18. |
| Standards-compatible eSCL acquisition | No | Location header ignored; `scan1` fallback invents job URL; F06. | Retain HTTP response metadata, validate returned job URL, fix request/cleanup/media handling. |
| ADF/duplex source selection | No | UI ADF loop does not pass source; eSCL derives source from default-false duplex; WIA does not configure feeder; F07. | Separate source from duplex and negotiate capabilities for each protocol. |
| Manual/timed/single scan workflow | No: unverified | Loops/background job implemented; manual mode shares single-page branch. | Real device validation, explicit manual continuation, cancellation and failure reporting. |
| Camera enumeration/photo capture | No: unverified | WinRT capture implementation; no live capture performed. | Validate permissions/device failures; live preview is absent. |
| Scan image corrections | Yes | Current `image_processing.rs` implements 13 option paths; six tests. | Older `scan_image.rs` is a four-operation subset; assess correction quality on real scans. |
| Windows OCR | No: unverified | WinRT engine present; requires installed recognition language and supported image dimensions. | Test actual OCR, language availability and oversized images. |
| Tesseract OCR | No: unverified | CLI and TSV parser paths exist. | Validate bundled executable/traineddata and process failure/cancellation. |
| PaddleOCR supported language paths | No: unverified | Model selection/recognition exists; 11 listed language groups. | Replace always-true availability, verify cache integrity and actual inference; F19. |
| Paddle Chinese/Japanese/Kannada advertised parity | No | Model mapping rejects unsupported IDs. | Add proven model/dictionary pairs or label unsupported. |
| Docling structured PDF/Office import | No: unverified | External conversion and JSON import exist; core JSON tests passed. | Validate tool/model bundle, memory use, cancellation and timeout. |
| Mistral/Mathpix/Datalab cloud OCR | No: unverified | Request/response parsing and whole-document/per-page paths have tests. No live service request was used for this audit. | Real account smoke tests, bounded retries, cancellation and no duplicate billing on fallback. |
| Cloud pacing/retry | Yes | Window calculation and header parsing tested. | Reservation is not atomic across requests; F22. Batch page units can exceed a small allowance. |
| AI providers and structured responses | Yes | Core payload/parser tests and application routing exist. | Live compatibility and billing not certified; capability checks must be model-specific. |
| AI Tasks provider/model assignment | Yes | Settings and dispatch exist. | Model refresh is separately broken; F04. |
| AI Tasks “Refresh models” | No | Compiler-confirmed message collision makes completion arm unreachable. | Allocate distinct message IDs and regression-test dispatch. |
| Upload to AI, image description, language detection, proofreading | No: unverified | Chunking, prompts, image cropping and new-document handling exist. | Validate live providers, partial results, source fidelity, task identity and explicit cloud disclosure. |
| AI account/price lookup | No: unverified | Account requests and price-matching tests exist. | Treat cached catalogue pricing as an estimate; account and provider prices may differ. |
| SAPI speech and tested speech helpers | Yes | SAPI/manager tests ran; native speech path implemented. | Validate selected voices, output devices, reading tracking and COM lifetime under stress. |
| WinRT/Piper/Kokoro/Supertonic reading | No: unverified | All are currently dispatched; old SAPI-only module comment is stale. | Real inference/playback tests with shipped assets; F28. |
| Stop/pause/resume/rate/volume/pitch/navigation | Yes | Implemented command and manager paths; selected helper tests passed. | Exercise full state matrix per engine; approximate neural positions and buffering need validation. |
| Earcons/element speech/effects/presets | Yes | Real settings/DSP/feedback paths; core effect tests passed. | Verify UI mapping, level clipping, accessibility feedback and per-engine effects. |
| WASAPI output/device selection | No: unverified | Shared-mode resampling/output code exists. | Validate mono/stereo/surround/device changes and malformed audio; F28. |
| WAV parsing/rendering and audio split planning | Yes | Core tests passed for selected sample formats, splits and metadata. | Validate zero rates, enormous files and allocation limits; F15/F28. |
| MP3/M4A/M4B/FLAC/OGG export | No: unverified | FFmpeg runner and audio workflow exist. | Test shipped encoders, metadata/chapters, timeout and output replacement. |
| DAISY 2.02/DAISY 3/EPUB media-overlay talking books | Yes | Package generators and seven core tests passed. | External validators/readers, synchronized audio/text and accessibility require end-to-end testing. |
| Batch document/audio and split conversion | Yes | Core splitter tests and real application orchestration. | Verify cancellation, partial outputs, overwrite policy and image preservation for each format. |
| Print/print preview | No: unverified | Current code includes Qt and RichEdit pipelines. No physical printing done. | Validate pagination, headers, scaling, orientation, defaults and printer failures. |
| Installed preferences/DPAPI | No: unverified | Implementation exists; DPAPI-dependent tests failed in this environment. | Run under a normal Windows user profile and expose persistence failures. |
| Portable settings confidentiality against database theft | No | AES key is stored inside the same database; F05. | Optional passphrase/secure storage and explicit portability tradeoff. |
| Add-on install with a valid pinned hash | Yes | Download/verification helpers tested; pinned catalog entries exist. | Bounded extraction, staging, cancellation and installed-file validation. |
| Remove one Piper voice only | No | All voice descriptors share a root that removal recursively deletes; F05A. | Delete only owned files, preserving other voices. |
| Corrupt/partial add-on recovery | No | Installed state is existence-based; extraction writes directly into final directory. | Transactional staging and manifest/hash validation; F19. |
| Update version selection/checking | Yes | Version/feed parsing tests passed. | Full release pagination and proper prerelease parsing are improvements. |
| Trusted, transactional automatic update | No | F29–F31: unauthenticated executable assets, incomplete rollback, insufficient bundle validation. | Verify signatures before launch, stage a validated bundle and perform recoverable swaps. |
| Launcher forwarding/basic restart | Yes | Seven launcher and ten helper tests passed. | Sidecar promotion is destructive on rename failure; F32. |
| Update-helper accessible progress UI | No | Helper uses logs/message boxes, without native live progress dialog. | Add accessible progress/status when product scope requires it. |
| Native UI/screen-reader conformance | No: unverified | RichEdit custom UIA exists; shipping Qt depends on external patched Qt. | NVDA/JAWS/Narrator, keyboard, high contrast, focus and text-pattern testing. |
| Logging/debug/hang diagnosis | Yes | Logger tests and real diagnostic implementation. | Privacy review of dumps and remote error bodies; F27. |
| Declared Rust 1.75 support | No | Direct dependencies require later compilers, up to Rust 1.96 in metadata; F09. | Raise and test the actual minimum or downgrade incompatible dependencies. |

## 4. Confirmed bugs and security findings

Severity describes impact and plausible trigger, not proof of exploitation. **High** findings can lose documents, remove unrelated assets, execute untrusted content or compromise update trust. **Medium** findings break a feature or weaken reliability/privacy. **Low** findings primarily affect fidelity, diagnostics or maintenance. A source-confirmed issue is labeled **static**; a reproduced build failure is labeled **build**.

### F01. Background save changes the wrong tab and clears newer edits

**High — static.** Evidence: [save initiation and completion](scanmaster-app/src/main.rs), lines 5348–5440, 5983, 10618–10635.

The save thread captures a document snapshot and file path, but `PENDING_SAVE_DONE` carries no originating tab ID or edit revision. Completion writes to `with_active_tab_mut` and calls `with_active_editor(...mark_clean())`. The progress window does not disable the owner or encode a stable save target.

Trigger: start saving a large document in tab A, switch to B before completion. B can acquire A's cached document, path and label and be marked clean. Alternatively, edit A after the snapshot but before completion: the newer edit can be marked saved despite never reaching disk. The next save or close can overwrite a file or discard unsaved changes.

Fix: carry a stable document/tab ID, generation and edit revision in each save job. Apply completion only to that surviving tab. Mark clean only if its current revision matches the saved snapshot. Keep a “last saved revision” independently from the current document. Test switching, closing, editing and reopening during a slow save.

### F02. Saving truncates the only destination before durable success

**High — static.** Evidence: [document writer](scanmaster-app/src/main.rs), lines 5418–5428.

`std::fs::write` writes directly to the existing file. An I/O error, full disk, process termination or power loss during the write can leave the previously valid document truncated. Optional backup-copy failure is logged but does not stop the overwrite.

Fix: encode first; write a unique sibling temporary file, flush and synchronize it, then use a supported Windows atomic replacement preserving the original on failure. If backup-on-save is a guarantee, abort when the backup fails or obtain an explicit override. Test disk/write/replace failures; preserve a recoverable prior version.

### F03. “Save before close” assumes a synchronous save

**Medium — static.** Evidence: [unsaved changes confirmation](scanmaster-app/src/main.rs), lines 730–760.

After “Yes”, `do_file_save` starts asynchronous work and the caller immediately checks dirty state. Normally the editor is still dirty, so close/exit aborts even though the user chose save. There is no continuation that closes the original tab after successful save. This also affects multi-tab exit sequencing.

Fix: represent close/exit as a pending action awaiting that tab's save result. Continue only after successful persistence and revision validation; preserve Cancel and failure behavior. Test “Yes” on named/unnamed files and all-tab exit.

### F04. AI Tasks model refresh completion is unreachable

**Medium — build and static.** Evidence: [AI Tasks messages](scanmaster-app/src/dialogs/ai_tasks_page.rs), line 24; [account messages](scanmaster-app/src/dialogs/provider_account_section.rs), line 49; [preferences dispatch](scanmaster-app/src/dialogs/preferences.rs), lines 1259 and 1290.

Both `WM_TASK_MODELS_LOADED` and `WM_ACCOUNT_CHECKED` equal `0x8032`. The earlier account handler consumes the message. Rust explicitly warns that the later Tasks arm is unreachable. Its fetched results are not processed, and the disabled refresh button/status can remain stuck.

Fix: centrally allocate distinct custom messages, then test uniqueness and dispatch for every handler on the same HWND. Validate both account checking and task refresh together.

### F05. Portable database encryption does not protect stolen API keys

**Medium — static, documented design limitation.** Evidence: [portable secret storage](scanmaster-app/src/preferences_db.rs), lines 28–31 and 215–230.

Portable AES-GCM stores its decryption key in `portable_secret` within the same database. Anyone who obtains that file can decrypt the settings, including API credentials. Authenticated encryption still provides cryptographic structure, but not confidentiality against someone with the whole portable database. This is a portability choice, not a claim that AES-GCM itself is broken.

Fix: explain the exposure in the product; optionally protect credentials with a user passphrase or OS credential storage and re-entry on a new computer. Use restrictive file permissions and avoid automatically sharing this database as a diagnostic attachment.

### F05A. Removing one Piper voice deletes every installed voice

**High — static.** Evidence: [recursive removal](scanmaster-app/src/addon_manager.rs), lines 55–61; [voice descriptors](scanmaster-core/src/addon_catalog.rs), lines 208–221; [remove action](scanmaster-app/src/dialogs/plugin_manager.rs), lines 417–426.

Every Piper voice uses `root_dir = "speech/piper/voices"`. Removal recursively deletes the entire root rather than the selected descriptor's files. Selecting one voice for removal removes other voices and any user-added files in that shared directory.

Fix: maintain explicit owned-file manifests and delete only the selected voice's `.onnx`/`.onnx.json`. Remove empty directories afterward. Add a regression with two voices and an unrelated user file.

### F06. eSCL acquisition ignores the server's job Location

**High for scanner functionality — static.** Evidence: [eSCL HTTP and jobs](scanmaster-app/src/scan_escl.rs), lines 193–207 and 482–512.

The POST helper returns only body text. `create_scan_job` ignores the response Location header and searches for an XML `JobUUID`, then invents `scan1` if it finds none. A normal header-only job creation response therefore causes GET/DELETE against an unrelated fabricated job URL. The request builder also requires device-level interoperability testing instead of assuming its current `ScanJob/ScanParameters` shape is accepted everywhere.

Fix: retain status and response headers; require the expected successful creation response, resolve its Location safely relative to the scanner origin, and use the returned job URI. Validate request schema/source settings with recorded fixtures and real devices. Use response Content-Type rather than guessing it from the `/NextDocument` URL. Ensure job deletion also runs when image retrieval fails.

### F07. ADF mode does not select the feeder; duplex is conflated with source

**High for scanner functionality — static.** Evidence: [scan job options](scanmaster-app/src/dialogs/scan.rs), lines 655–691; [eSCL options](scanmaster-app/src/scanner.rs), lines 573–585; [WIA acquisition](scanmaster-app/src/scan_wia.rs), lines 375–410.

The scan worker constructs options with only DPI and color, leaving duplex false and no source field. ADF mode simply repeats `scan_page`. eSCL selects `Adf` only when duplex is true, so this UI path selects the platen even in ADF mode. WIA sets resolution/color/brightness/contrast but not feeder/document-handling selection. Repeating a platen scan can collect the same page up to the configured limit.

Fix: add a separate `ScanSource` (platen/feeder), pass mode and duplex from the UI, query source capabilities, and configure protocol-specific feeder/duplex controls. Consume a feeder job until actual end-of-documents. Distinguish empty feeder from transport/device errors.

### F08. The supported no-Qt build does not compile

**Medium — reproduced build failure.** Evidence: [Qt event handler](scanmaster-app/src/main.rs), lines 10911 and 10915; [feature declaration](scanmaster-app/Cargo.toml).

`cargo check --workspace --no-default-features --offline --locked` reports two unresolved `scanmaster_qt_host` references. The dependency is optional, but the event match arm references its enum without a feature guard.

Fix: guard the arm/references with `#[cfg(feature = "qt-editor")]` or dispatch through backend-neutral event constants. CI must compile both feature configurations.

### F09. Declared minimum Rust version is incorrect

**Medium — local dependency metadata.** Evidence: [workspace minimum](Cargo.toml), `rust-version = "1.75"`; [core dependencies](scanmaster-core/Cargo.toml); [application dependencies](scanmaster-app/Cargo.toml); [resolved versions](Cargo.lock).

Resolved direct dependencies require substantially newer Rust: `quick-xml` 0.41.0 declares 1.79, Windows 0.62.2 declares 1.82, `ureq` 3.3.0 declares 1.85, `ort` rc.12 declares 1.88, `krilla` 0.8.2 declares 1.92, and `math-core` 0.8.2 declares 1.96. The lockfile cannot meet the advertised 1.75 minimum. Metadata is not proof that 1.96 is sufficient for the complete build; that version still needs a CI test.

Fix: select and test a truthful minimum, or downgrade dependencies to genuinely support the older compiler. Keep compiler/dependency upgrades and packaging requirements explicit.

### F10. Raw MathML can inject executable HTML into exports

**High — static.** Evidence: [HTML math export/import](scanmaster-core/src/html.rs), lines 349–350, 756–766, 804–825; [EPUB math export](scanmaster-core/src/epub.rs), lines 254–255.

Math strings beginning with `<math` are emitted verbatim. Imported `data-math` can populate this field, and imported math preserves arbitrary descendants/attributes. A payload such as `<math></math><script>alert(1)</script>` passes the prefix test. SMDX/other document input can also supply model fields. Actual script execution depends on the browser/reader policy and was not attempted.

Fix: parse exactly one MathML root, allow only supported MathML elements/attributes, reject event handlers and external resources, and serialize the parsed tree. Share this policy across import, AI-generated math, preview, HTML and EPUB output. Add malicious math corpus tests.

### F11. A style font name can terminate the HTML stylesheet

**High — static.** Evidence: [embedded stylesheet](scanmaster-core/src/html.rs), lines 201 and 397.

Heading font names are interpolated directly into CSS inside a `<style>` element. A document-controlled font value containing `</style><script>...</script>` can break out into executable HTML. Ordinary attribute/text escaping elsewhere does not protect raw stylesheet contents.

Fix: serialize CSS values safely and prevent literal HTML-closing syntax in embedded stylesheet text, or move safe validated style declarations to a controlled representation. Test quote, backslash, `<`, control characters and `</style>`.

### F12. Hyperlinks have no consistent safe-protocol policy

**High — static, activation required.** Evidence: [HTML link import/export](scanmaster-core/src/html.rs), lines 696–697 and 378–379; [native link opening](scanmaster-app/src/hyperlinks.rs), lines 29–50.

HTML export escapes attribute syntax but preserves arbitrary imported `href` schemes, including `javascript:`. Native opening accepts any URL containing `://`, forwarding it to `ShellExecuteW`, including `file://` and registered application protocols. Browser script execution or launching local/protocol handlers requires link activation; this is not automatic execution merely on opening a document in the native editor.

Fix: a shared parsed-URL policy for native activation and exports. Allow only product-approved schemes and safe relative/fragment links; reject control-character-obfuscated schemes, dangerous script schemes and unintended local/application handlers. Require a clear user decision for exceptional local links if supported.

### F13. EPUB export loses embedded images and their alternative text

**High for content preservation — static.** Evidence: [EPUB chapter block conversion](scanmaster-core/src/epub.rs), lines 230–244, and `write_epub`.

Image blocks fall into paragraph conversion instead of `<img>` output. The export does not preserve the image block's bytes or alternative text as an image resource. A file can export successfully while losing important charts, scanned pages or illustrations.

Fix: emit packaged image resources with matching manifest entries and relative `src`, preserve alternative text, and warn/fail if bytes cannot be resolved. Test SMDX/DOCX/EPUB image round trips and figures inside tables.

### F14. Moving pages replaces rich content with plain text

**High — static.** Evidence: [page movement/reordering](scanmaster-app/src/page_manager.rs), lines 374–403 and 425–441.

`move_page` reads each page with `text_range` and writes it with `replace_range`. Text cannot carry image bytes, real table structures, inline formatting, equations, link targets, comments, bookmarks or note anchors. The command can preserve visible words while destroying document semantics. General reorder repeats this operation.

Fix: move editor-native structured fragments or reconstruct reordered document pages together with images/annotations/metadata, then reload with a coherent undo transaction. Test a page containing every supported non-text structure.

### F15. Untrusted document and response processing lacks unified resource limits

**High for availability — static; resource-exhaustion risk, no exploit run.** Evidence: [SMDX reads](scanmaster-core/src/smdx.rs), lines 95–125; [DOCX archive reader](scanmaster-core/src/docx.rs), line 468; [EPUB archive reader](scanmaster-core/src/epub.rs), line 694; [MOBI allocation](scanmaster-core/src/mobi.rs), `raw_text`; [XML tree](scanmaster-core/src/xmltree.rs), lines 68–122; [eSCL responses](scanmaster-app/src/scan_escl.rs), lines 178–220.

Archive entries and HTTP bodies are read into expanding buffers without a shared decompressed-byte/page/element budget. MOBI reserves based on a header-controlled text length before checking actual available text. Nested XML/model structures have no enforced depth budget, and later recursive walks/drop can stress the stack. A small compressed or crafted file can trigger very large allocations, prolonged processing, or termination.

Fix: enforce compressed/decompressed totals, per-entry sizes, image dimensions/pixel counts, nesting depth, record/page counts and HTTP response limits before allocation and throughout streaming. Use checked arithmetic and bounded reservations. Fuzz archive/XML/MOBI/MathML/AI JSON parsers under memory/time limits. Lexical ZIP `enclosed_name()` checks are useful, but do not supply these budgets or filesystem reparse-point protection.

### F16. Sort Lines mixes UTF-16 offsets with Unicode scalar indexes

**Medium — static.** Evidence: [Sort Lines range expansion](scanmaster-app/src/dialogs/sort_lines.rs), lines 115–147.

Selections are UTF-16 positions. Expansion indexes a `Vec<char>` using those positions and returns scalar indexes as editor positions. An emoji before the selected lines shifts the boundaries, allowing partial or incorrect text replacement. Separator handling recognizes CR/LF but not Qt's U+2029 paragraph separator; splitting CRLF independently can also introduce empty lines.

Fix: expand ranges in UTF-16 units or convert explicitly using shared helpers. Normalize CRLF as one separator and support both backends' paragraph conventions. Test emoji, supplementary scripts, CRLF and U+2029 with selections and whole-document sorting.

### F17. Clip persistence failures are silent

**Medium — static, environment failures reinforce the gap.** Evidence: [ClipStore mutations and save](scanmaster-app/src/clip_store.rs), lines 63–74 and 114–122.

Mutations update memory and call a `save()` returning no result. Directory, encryption, serialization and file-write errors are silently ignored. Users can believe a clip was saved and lose it on restart. Saving also writes directly to the only store file.

Fix: return a persistence result to the dialog, preserve the previous file with atomic replacement, show an actionable error and retain unsaved in-memory edits for retry/export. Test write-protected storage and unavailable DPAPI.

### F18. eSCL TLS policy is inconsistent and overly broad

**Medium — static.** Evidence: [host/TLS selection](scanmaster-app/src/scan_escl.rs), lines 111–164; [POST path](scanmaster-app/src/scan_escl.rs), lines 193–200.

GET/DELETE disable certificate verification for private/local host strings, while POST uses a different default agent. A self-signed scanner can pass connection checks but fail acquisition. `host_of` uses string splitting and breaks bracketed IPv6. The TLS-disabled agent is configured by the initial host; redirect behavior and destination scope need validation before assuming a redirected public destination is protected. Local/private addressing alone does not authenticate a scanner against a LAN attacker.

Fix: use a real URL parser and one agent policy for all methods. Prefer explicit certificate trust/pinning; make any compatibility exception visible and limited to the intended endpoint. Reject cross-origin redirects/job locations and test IPv6/self-signed/redirect fixtures.

### F19. Add-on and Paddle availability are based on incomplete files

**Medium — static.** Evidence: [add-on status/install/extraction](scanmaster-app/src/addon_manager.rs), lines 41–50, 97–105 and 222–245; [Paddle availability/cache](scanmaster-app/src/ocr_paddle.rs), lines 95–135; [verification policy](scanmaster-core/src/download_verify.rs), lines 56–83.

Add-on status uses `exists()` rather than validated file type/hash. Existing paths are skipped during install. ZIP extraction writes directly into the final tree, so failure can leave an entry point that later looks installed. Paddle always returns available, caches by existence and writes downloaded models without the catalog's pinned verification path. Corrupt files can survive retries. The generic add-on verifier also accepts `NoExpectedHash` silently; this does not mean every built-in catalog file lacks a pin.

Fix: stage complete installations, validate all required files/model initialization and hashes, then publish atomically. Do not mark directories or empty entry points as installed. Require trusted pins for executable/model packages; make exceptions explicit. Share the real installed/portable cache path and streaming hash logic.

### F20. TWAIN timeout leaves the worker acquisition running

**Medium — static.** Evidence: [blocking acquisition/worker](scanmaster-app/src/scan_twain.rs), lines 523–559 and 738–773; [timeout wrapper](scanmaster-app/src/scan_twain.rs), lines 844–862.

`recv_timeout` limits the caller's wait, but it does not cancel the DTWAIN acquisition on the single long-lived worker. A driver that hangs can leave the worker stuck, causing subsequent enumeration/scans to time out too. File cleanup is performed only on successful read, leaving failed acquisition artifacts possible.

Fix: define protocol cancellation/abort and ownership for active jobs. If drivers cannot be interrupted reliably, isolate scanning in a helper process with a Windows Job Object and bounded termination. Always clean temporary scan files. Hardware-test unplug, driver dialog cancellation and blocked transfer.

### F21. External-tool process handling can block or outlive cancellation

**Medium — static.** Evidence: [Pandoc wait/pipe handling](scanmaster-app/src/pandoc.rs), lines 109–145; [CHM decompile](scanmaster-app/src/chm.rs), lines 100–140; [Docling polling](scanmaster-app/src/ocr_docling.rs), conversion loop; [LanguageTool startup](scanmaster-app/src/language_tool_server.rs), lines 47–102.

Pandoc/CHM pipe stderr but wait for process completion before draining it. Large diagnostic output can fill the pipe and block the child; the parent then reports a timeout rather than the actual tool failure. Docling drains stderr but has no comparable hard execution deadline in its polling loop. Killing only the immediate process does not guarantee descendant cleanup. LanguageTool startup may synchronously wait up to 40 seconds.

Fix: one shared subprocess runner with concurrent bounded output collection, deadline/cancel handling, Job Object lifetime ownership and reliable cleanup. Keep startup and conversion off the UI thread. Test noisy/stuck/spawning children using disposable fixtures.

### F22. Cloud rate checking and recording are not one reservation

**Medium — static.** Evidence: [rate state](scanmaster-app/src/provider_rate.rs), lines 132–173; [pacing caller](scanmaster-app/src/ocr_cloud.rs), `pace`.

`wait_needed` and `record` use separate lock acquisitions. Concurrent tasks can both see remaining capacity and send beyond the allowance. Requests larger than the whole allowance are intentionally allowed when the window is empty, so the preference is not a strict cap for multi-page requests. Waiting once also needs re-evaluation if other callers consume capacity.

Fix: central atomic reservation/scheduling per provider, with cancellable waits, retry budget, documented large-batch behavior and checked usage arithmetic. Test concurrent OCR/description/upload callers with a small fake limit.

### F23. HTML export loses accessibility information

**Medium — static.** Evidence: [HTML block rendering](scanmaster-core/src/html.rs), lines 218–239, 272–300; [HTML structure import](scanmaster-core/src/html.rs), lines 977–993 and 1013; [EPUB headings](scanmaster-core/src/epub.rs), line 201.

Quotes/code do not consistently carry language/direction through import/export. Missing image descriptions become `alt=""`, making an undescribed informative image indistinguishable from an intentional decorative image. Heading levels are not constrained to 1–6. Empty table rows can produce `</tbody>` without an opening section. EPUB shares relevant table rendering.

Fix: distinguish decorative and undescribed images in the model; validate headings; use consistent language/direction serialization on every block; produce balanced empty table output. Test mixed-language/RTL quotes, code, tables, captions and informative image warnings. Table column-header semantics already exist; row/merged-header relationships still need validation.

### F24. PDF structural checks do not guarantee usable accessible output

**Medium — static, validation gap.** Evidence: [tagged image alternatives](scanmaster-core/src/tagged_pdf.rs), lines 816–821; [PDF encoder fallback](scanmaster-app/src/main.rs), lines 7562–7585.

Undescribed figures receive generic “Image without a description” text. This supplies a field, not a meaningful alternative. If tagged export fails, the encoder saves an untagged PDF and posts a notice. Current behavior therefore cannot support an unconditional “accessible PDF” promise.

Fix: separate ordinary PDF and strict accessible PDF outputs. Validate alt-text quality/content and flag decorative figures appropriately. Run an external structural validator and screen-reader/manual reading-order, table, formula and RTL checks. Retain the existing warning, but do not silently meet a strict accessible-export request with a downgrade.

### F25. Backend defaults silently omit advanced capabilities

**Medium — static.** Evidence: [backend trait defaults](scanmaster-app/src/editor_backend.rs), lines 1318–1433; [RichEdit table placeholder](scanmaster-app/src/richedit_bridge.rs), lines 1477–1480.

Several default methods return empty/no-op results for character styles, comments, bookmarks, hyperlinks, math and table operations. Table insertion is a text placeholder on RichEdit. Note insertion ignores `note_id`. Unsupported operations are hard to distinguish from successful operations with no content, while dialogs are shared across backends.

Fix: explicit capability reporting, fallible operations, and UI availability tied to those capabilities. Add backend contract tests for load/edit/extract/save of each rich structure. Verify note identity and anchors through all supported persistence formats.

### F26. Autosave is not a crash-recovery system

**Medium — static, functionality gap.** Evidence: [autosave tick](scanmaster-app/src/main.rs), lines 4487–4510.

Autosave only saves the active dirty document if it already has a file path. Background dirty tabs and unnamed documents receive no recovery snapshot. Autosave uses the same direct-overwrite and asynchronous-state paths as ordinary save.

Fix: per-tab recovery snapshots in a managed recovery directory, independent of destructive user-file saves, with startup recovery, revision/generation IDs, retention and explicit privacy controls. Test crash/restart for unnamed and background documents.

### F27. Diagnostic and cloud privacy needs explicit product boundaries

**Medium — static, hardening recommendation.** Evidence: [hang dumps](scanmaster-app/src/hang_watchdog.rs), lines 35–75; [cloud upload](scanmaster-app/src/ai_upload.rs), `run`; [LanguageTool origin policy](scanmaster-app/src/language_tool_server.rs), lines 76–80; [grammar request](scanmaster-app/src/dialogs/grammar.rs), line 373.

Minidumps can contain sensitive process state; logs/provider errors can expose document details. The local LanguageTool server is started with wildcard allowed origin. It may be reachable from arbitrary browser origins depending on the shipped server's actual bind/security policy, which was not verified. Grammar submits a fixed `en-US` language in the inspected local request instead of selecting the document language. Local versus cloud processing also changes when optional AI tasks are enabled.

Fix: label the actual processing destination for each task and fallback; redact/limit logs and review dump contents before sharing. Bind local tools to loopback, constrain allowed origins and verify instance identity/readiness. Respect configured/document language. Treat these as concrete validation requirements, not claims of an observed remote leak.

### F28. Audio parsing and speech quality have unsupported edge cases

**Medium — static.** Evidence: [WinRT WAV playback parser](scanmaster-app/src/speech_manager.rs), lines 1897–1954; [shared WAV reader/resamplers](scanmaster-core/src/audio_export.rs), lines 35–115; [resampler](scanmaster-core/src/audio_resample.rs), lines 16–34; [Kokoro G2P](scanmaster-core/src/kokoro/g2p.rs), lines 1–7.

The private playback parser reads `fmt` fields without requiring a 16-byte `fmt` payload, accepts only 16-bit data, and reads but ignores channel count. Short malformed `fmt` chunks can panic; stereo samples would be treated as mono. Public resamplers do not reject a zero source/destination rate consistently: division/allocation or invalid output is possible for caller-supplied bad rates. Linear interpolation lacks anti-alias filtering for strong downsampling. Kokoro intentionally lacks an unknown-word espeak fallback and uses approximate English POS logic; non-English voice names do not establish supported non-English G2P.

Fix: share a strict validated WAV parser and reject malformed/unsupported formats, zero rates and excessive output sizes. Downmix intentionally before mono playback. Use a suitable resampling filter when needed. Add pronunciation corpus/unknown-word fallback and clearly scope language support.

### F29. Automatic updates execute downloaded assets without independent authenticity checks

**High — static, supply-chain exposure.** Evidence: [update download and execution](scanmaster-app/src/update_installer.rs), lines 48–82, 124–150 and 160–207; [feed override](scanmaster-app/src/update_checker.rs), `releases_url`.

Downloaded installers and the portable bundle's new helper are executed without a pinned authenticated digest, signature verification or Authenticode publisher check in this code. Portable updating extracts and runs the new helper before installing the rest of the bundle. HTTPS and the default GitHub feed provide transport protection, but no independent protection against a compromised release/feed or replacement of staged assets. The test feed environment override can also supply alternate URLs; by itself an environment override is not a remote vulnerability.

Fix: signed update metadata with a pinned verification key; bind version, assets, hashes and channels; verify the complete artifact before extracting/executing any helper. Validate schemes/origins and downgrade policy. Verify installed-mode publisher identity where appropriate. Recheck or use already-open verified handles to reduce replacement races.

### F30. Portable update rollback restores only app/, not the whole installation

**High — static.** Evidence: [swap/rollback](scanmaster-updatehelper/src/main.rs), `do_swap`; [direct extraction](scanmaster-updatehelper/src/main.rs), `extract_zip_preserving_user_data`.

The updater renames `app` to `app.old`, then extracts directly over the installation root. Root launcher/helper/help/tools files may already have changed when a later entry fails. Rollback restores only `app`, leaving a mixed-version installation or corrupted root files. Ignored rollback errors can make messages claiming the previous installation is intact inaccurate.

Fix: extract into a separate staging tree, validate it fully, then commit every owned component under a recovery journal or version-directory/launcher-pointer strategy. Preserve root originals until commit. Report rollback failure distinctly and keep recovery paths/logs.

### F31. Update success does not require a valid launchable replacement

**High — static.** Evidence: [update helper swap/extraction](scanmaster-updatehelper/src/main.rs), `do_swap` and `extract_zip_preserving_user_data`; [manifest parsing](scanmaster-core/src/update_swap.rs), lines 32–48; [staging paths](scanmaster-app/src/update_installer.rs), lines 72–81 and 103–135.

A valid ZIP lacking the expected application executable can extract successfully. `do_swap` then deletes `app.old`; only restart later reveals the missing app. Manifest parsing accepts arbitrary roots/restart/installer paths and narrows a `u64` PID to `u32` without range checking. Fixed version-based temporary executable/manifest names also create avoidable collisions/replacement windows. These manifest concerns matter when staging/manifests can be modified by an attacker; they do not independently confer privileges beyond the helper's token.

Fix: preflight required bundle entries, correct architecture/version/layout and authenticated contents before any rename. Validate/canonicalize the intended installation boundary and restart target; reject unsupported/reparse paths and invalid PIDs. Use unique private staging directories and exclusive file creation. Retain the previous version through successful launch verification.

### F32. Launcher sidecar promotion can delete the original on failure

**Medium — static.** Evidence: [sidecar promotion](scanmaster-launcher/src/main.rs), lines 108–121.

Promotion removes the real file before renaming its `.new` replacement and ignores both results. If deletion succeeds but rename fails, the original is lost. Every root `.new` entry is considered, rather than a validated set of update-owned components.

Fix: atomic file replacement or a reversible backup/rename transaction; validate expected sidecars and report failed promotion without destroying originals. Test rename failure with a preserved original. Coordinate this with transactional updates rather than independently trusting any root sidecar.

### F33. HTML import can read files outside the document's resource directory

**High — static, disclosure requires subsequent export/upload.** Evidence: [main HTML import resolver](scanmaster-app/src/main.rs), lines 5016–5028; [image byte materialization](scanmaster-core/src/html.rs), lines 131–182.

The resolver blocks strings containing `://` but joins any other decoded image source to the document directory and reads it. Absolute Windows paths, traversal paths and UNC-style paths are not constrained to that directory. The loaded bytes are stored in `image_data` without first requiring a valid supported image. A crafted local HTML document can therefore cause unrelated readable local bytes to be incorporated in later document exports or cloud workflows. This is not evidence of automatic network exfiltration on import.

Fix: reject absolute/UNC/device paths and parent escapes by default; canonicalize resources beneath an approved base and handle reparse points. Require valid bounded image data. If external resources are a product feature, request explicit resource-level access and identify what will be exported/uploaded. Test encoded traversal and sensitive non-image references using harmless fixtures.

## 5. Additional improvement opportunities and validation gaps

### 5.1 Architecture and maintainability

- `main.rs` has 11,223 lines and coordinates commands, tab state, async handoffs, speech, layout and callbacks. Extract cohesive document lifecycle/task state modules; avoid splitting solely by line count.
- Replace global single-slot `PENDING_*` payloads and reusable dialog completion state with typed job messages containing task IDs, tab IDs and generations. Quick cancellation sets the shared import-running flag false before a worker necessarily stops; late results affecting a newer operation are a **risk needing targeted reproduction**, not a separately proven defect here.
- Keep one backend capability model and consistent error handling. Empty/no-op trait defaults make unsupported behavior appear successful.
- Remove or archive uncompiled `editor_bridge.rs` and `prosemirror.rs`, and clarify the old Qt UIA spike's role. The shipping Qt factory comments state that accessibility comes from patched Qt; the spike provider is not evidence of full shipping TextPattern support.
- Rewrite old “not wired” comments after verifying current call paths. Consolidate duplicated base64, temp directory, subprocess, hashing and cleanup utilities with explicit contracts.
- Prefer RAII wrappers for GDI/COM/native handles on error paths. Rust memory safety does not protect incorrect external ABI/lifetime/thread-affinity assumptions.
- Cache page/heading/spelling structural indexes. Several navigation/extraction paths scan or clone the full document and can become expensive for large books.

### 5.2 Format fidelity and accessibility

- Publish a per-format preservation matrix for images, tables, notes, comments, bookmarks, styles, language/direction, equations, header/footer and page layout. Conversion success alone does not imply those survived.
- Use SMDX as the native archive when its full fidelity matters; ordinary model JSON intentionally omits image bytes. Validate SMDX writer/reader metadata against legacy producer samples.
- Add corpus comparison of text, structure, image bytes and annotations before/after actual editor load/extract, not only writer-to-reader round trips. Two mutually incomplete components can pass a round trip test.
- Run keyboard-only and screen-reader tests for every dialog and editor action, especially delayed progress, cancel, tab switching, focus restoration, table/math navigation and initial launch. Check high contrast and text scaling alongside dark mode.
- Validate exported HTML/EPUB/PDF/talking books using external validators and real assistive reading software. Do not derive a conformance statement from internal tags or generic placeholder alternatives.

### 5.3 Security and dependency hygiene

- Run a current RustSec dependency scan in a suitable environment and review native Qt/ONNX/DTWAIN/Tesseract/FFmpeg/Pandoc/Java/Docling components separately. This audit did not establish whether resolved dependencies have current advisories.
- Produce a release SBOM, exact runtime binary hashes and publisher provenance. Broad semver ranges can resolve newer versions than those written in Cargo.toml; the lockfile is the effective release graph.
- Check actual redistributed model/voice/tool licenses and attribution against their source artifacts. Catalog descriptions are not a license compliance review; no legal conclusion is made here.
- Centralize untrusted input validation, filesystem resource access, safe hyperlinks, MathML policy and output-size budgets. Avoid launching packaged binaries solely because a downloaded file exists.
- Restrict DLL/tool search to intended absolute installation paths where possible, then verify packaged dependency resolution. Explicit shim paths help, but dependent-DLL search order still needs packaging validation.

### 5.4 Test quality and release confidence

- Keep deterministic parser/UI-message tests independent of network, hardware, saved user credentials and DPAPI. Put real environment integrations in opt-in suites with clearly reported prerequisites.
- Do not consider failure of a real download a successful verification of a later missing-helper branch. Use a local deterministic HTTP fixture for that path.
- Treat unreachable match arms as CI failures. The AI Tasks bug was already visible to the compiler.
- Add regression tests for F01–F04, F05A, F06–F08, F10–F17 and F29–F33 before fixes land. Failure-path tests should assert preservation of original files and annotations, not merely that an error was returned.
- Add backend contract tests and shipped-package smoke tests. Qt currently has zero unit tests; UI-heavy dialogs and native device integrations have little direct automated behavior coverage.
- Explicitly run ignored integration tests only with disposable data and documented prerequisites. No ignored test was enabled during this audit.

## 6. Recommended order of work

| Priority | Work | Acceptance criterion |
| --- | --- | --- |
| P0 | F01/F02: save identity, edit revisions, durable replacement | Slow save + tab switch/edit/close never changes another tab or loses unsaved state; injected I/O failures preserve originals. |
| P0 | F05A/F14/F13: destructive voice removal, page movement, EPUB images | Remove one voice preserves others; page reorder preserves rich structures; EPUB image round trip preserves bytes/alternatives. |
| P0 | F10/F11/F12/F33: untrusted document boundaries | Hostile MathML/CSS/URLs/resource paths are rejected or safely serialized without unintended reads or active content. |
| P0 | F29/F30/F31/F32: update trust and recovery | Only authenticated, complete bundles execute; failure at every stage leaves a launchable prior installation. |
| P1 | F04/F08/F09: message collision, build variants, truthful minimum | Tasks refresh dispatches correctly; both feature builds and tested minimum compiler pass CI. |
| P1 | F06/F07/F18/F20: scanner protocols and lifecycle | Recorded protocol fixtures pass; at least one real WIA/TWAIN/eSCL scanner passes source, ADF, timeout and cancel tests. |
| P1 | F15/F17/F19/F21/F22/F28: limits and integration reliability | Malformed/oversized inputs fail within budgets; persistence and tool failures are surfaced; concurrency obeys provider policy. |
| P2 | F03/F23–F27: lifecycle, recovery, accessibility, privacy | Save-before-close continues reliably; recovery covers unnamed/background tabs; documented accessibility tests pass. |
| P2 | Packaging/corpus/maintenance work | Release smoke tests, validators, SBOM and realistic format matrix are reviewable and repeatable. |

No dependable delivery estimate can be inferred from source alone. Finish each priority with its acceptance checks; hardware, provider access and the external Qt/native packaging work determine the remaining validation effort.

## Appendix A. Rust file inventory and review traceability

The following inventory includes every `.rs` file in the five workspace members, with physical lines and `#[test]` annotations. **Inventory inclusion is not a claim of exhaustive per-file semantic verification.** Files referenced in findings received focused inspection; other files contributed to module/call-path, pattern, build and existing-test coverage. Generated `target/` output and non-Rust runtime assets are excluded. Relative to the initial totals in section 2.1, concurrent edits add 57 lines to the application and overall totals: 74,728 and 102,149 respectively. File and test annotation counts are unchanged.


### scanmaster-app

| File | Lines | Test annotations |
| --- | ---: | ---: |
| [scanmaster-app/src/addon_manager.rs](scanmaster-app/src/addon_manager.rs) | 332 | 5 |
| [scanmaster-app/src/ai_describe.rs](scanmaster-app/src/ai_describe.rs) | 200 | 2 |
| [scanmaster-app/src/ai_model_caps.rs](scanmaster-app/src/ai_model_caps.rs) | 215 | 4 |
| [scanmaster-app/src/ai_providers.rs](scanmaster-app/src/ai_providers.rs) | 667 | 6 |
| [scanmaster-app/src/ai_tasks.rs](scanmaster-app/src/ai_tasks.rs) | 188 | 1 |
| [scanmaster-app/src/ai_upload.rs](scanmaster-app/src/ai_upload.rs) | 675 | 4 |
| [scanmaster-app/src/app_paths.rs](scanmaster-app/src/app_paths.rs) | 277 | 4 |
| [scanmaster-app/src/audio_export_runner.rs](scanmaster-app/src/audio_export_runner.rs) | 1175 | 3 |
| [scanmaster-app/src/camera_capture.rs](scanmaster-app/src/camera_capture.rs) | 155 | 1 |
| [scanmaster-app/src/changelog_fetcher.rs](scanmaster-app/src/changelog_fetcher.rs) | 143 | 4 |
| [scanmaster-app/src/char_styles.rs](scanmaster-app/src/char_styles.rs) | 119 | 0 |
| [scanmaster-app/src/chm.rs](scanmaster-app/src/chm.rs) | 793 | 7 |
| [scanmaster-app/src/clip_store.rs](scanmaster-app/src/clip_store.rs) | 323 | 7 |
| [scanmaster-app/src/comment_feedback.rs](scanmaster-app/src/comment_feedback.rs) | 214 | 1 |
| [scanmaster-app/src/dark_mode.rs](scanmaster-app/src/dark_mode.rs) | 206 | 0 |
| [scanmaster-app/src/debug_console.rs](scanmaster-app/src/debug_console.rs) | 229 | 0 |
| [scanmaster-app/src/dialogs/about.rs](scanmaster-app/src/dialogs/about.rs) | 254 | 0 |
| [scanmaster-app/src/dialogs/ai_assistant.rs](scanmaster-app/src/dialogs/ai_assistant.rs) | 408 | 0 |
| [scanmaster-app/src/dialogs/ai_tasks_page.rs](scanmaster-app/src/dialogs/ai_tasks_page.rs) | 384 | 0 |
| [scanmaster-app/src/dialogs/ai_upload.rs](scanmaster-app/src/dialogs/ai_upload.rs) | 521 | 0 |
| [scanmaster-app/src/dialogs/audio_export.rs](scanmaster-app/src/dialogs/audio_export.rs) | 714 | 0 |
| [scanmaster-app/src/dialogs/autocorrect.rs](scanmaster-app/src/dialogs/autocorrect.rs) | 259 | 0 |
| [scanmaster-app/src/dialogs/batch_audio.rs](scanmaster-app/src/dialogs/batch_audio.rs) | 587 | 0 |
| [scanmaster-app/src/dialogs/batch_document_convert.rs](scanmaster-app/src/dialogs/batch_document_convert.rs) | 515 | 0 |
| [scanmaster-app/src/dialogs/borders_shading.rs](scanmaster-app/src/dialogs/borders_shading.rs) | 223 | 0 |
| [scanmaster-app/src/dialogs/bullets_numbering.rs](scanmaster-app/src/dialogs/bullets_numbering.rs) | 206 | 0 |
| [scanmaster-app/src/dialogs/camera_capture.rs](scanmaster-app/src/dialogs/camera_capture.rs) | 307 | 0 |
| [scanmaster-app/src/dialogs/clips.rs](scanmaster-app/src/dialogs/clips.rs) | 349 | 0 |
| [scanmaster-app/src/dialogs/comments.rs](scanmaster-app/src/dialogs/comments.rs) | 286 | 0 |
| [scanmaster-app/src/dialogs/describe_all_images.rs](scanmaster-app/src/dialogs/describe_all_images.rs) | 414 | 0 |
| [scanmaster-app/src/dialogs/describe_image.rs](scanmaster-app/src/dialogs/describe_image.rs) | 384 | 1 |
| [scanmaster-app/src/dialogs/detect_language.rs](scanmaster-app/src/dialogs/detect_language.rs) | 503 | 1 |
| [scanmaster-app/src/dialogs/dictionary.rs](scanmaster-app/src/dialogs/dictionary.rs) | 717 | 5 |
| [scanmaster-app/src/dialogs/document_properties.rs](scanmaster-app/src/dialogs/document_properties.rs) | 350 | 1 |
| [scanmaster-app/src/dialogs/earcons_page.rs](scanmaster-app/src/dialogs/earcons_page.rs) | 391 | 0 |
| [scanmaster-app/src/dialogs/effect_presets_page.rs](scanmaster-app/src/dialogs/effect_presets_page.rs) | 408 | 0 |
| [scanmaster-app/src/dialogs/equation.rs](scanmaster-app/src/dialogs/equation.rs) | 210 | 0 |
| [scanmaster-app/src/dialogs/find_replace_constants.rs](scanmaster-app/src/dialogs/find_replace_constants.rs) | 48 | 0 |
| [scanmaster-app/src/dialogs/find_replace.rs](scanmaster-app/src/dialogs/find_replace.rs) | 437 | 0 |
| [scanmaster-app/src/dialogs/font.rs](scanmaster-app/src/dialogs/font.rs) | 354 | 0 |
| [scanmaster-app/src/dialogs/framework.rs](scanmaster-app/src/dialogs/framework.rs) | 767 | 1 |
| [scanmaster-app/src/dialogs/goto_line.rs](scanmaster-app/src/dialogs/goto_line.rs) | 165 | 0 |
| [scanmaster-app/src/dialogs/grammar.rs](scanmaster-app/src/dialogs/grammar.rs) | 781 | 2 |
| [scanmaster-app/src/dialogs/header_footer.rs](scanmaster-app/src/dialogs/header_footer.rs) | 533 | 1 |
| [scanmaster-app/src/dialogs/heading_lint.rs](scanmaster-app/src/dialogs/heading_lint.rs) | 232 | 0 |
| [scanmaster-app/src/dialogs/help.rs](scanmaster-app/src/dialogs/help.rs) | 138 | 3 |
| [scanmaster-app/src/dialogs/hyperlink.rs](scanmaster-app/src/dialogs/hyperlink.rs) | 220 | 0 |
| [scanmaster-app/src/dialogs/hyperlinks_list.rs](scanmaster-app/src/dialogs/hyperlinks_list.rs) | 218 | 0 |
| [scanmaster-app/src/dialogs/insert_object.rs](scanmaster-app/src/dialogs/insert_object.rs) | 261 | 0 |
| [scanmaster-app/src/dialogs/key_capture.rs](scanmaster-app/src/dialogs/key_capture.rs) | 181 | 1 |
| [scanmaster-app/src/dialogs/keyboard_manager.rs](scanmaster-app/src/dialogs/keyboard_manager.rs) | 924 | 6 |
| [scanmaster-app/src/dialogs/language_packs.rs](scanmaster-app/src/dialogs/language_packs.rs) | 565 | 0 |
| [scanmaster-app/src/dialogs/language.rs](scanmaster-app/src/dialogs/language.rs) | 242 | 0 |
| [scanmaster-app/src/dialogs/manage_bookmarks.rs](scanmaster-app/src/dialogs/manage_bookmarks.rs) | 202 | 0 |
| [scanmaster-app/src/dialogs/mod.rs](scanmaster-app/src/dialogs/mod.rs) | 81 | 0 |
| [scanmaster-app/src/dialogs/ocr_language_manager.rs](scanmaster-app/src/dialogs/ocr_language_manager.rs) | 336 | 0 |
| [scanmaster-app/src/dialogs/output_device.rs](scanmaster-app/src/dialogs/output_device.rs) | 56 | 0 |
| [scanmaster-app/src/dialogs/page_reorder.rs](scanmaster-app/src/dialogs/page_reorder.rs) | 246 | 0 |
| [scanmaster-app/src/dialogs/page_setup.rs](scanmaster-app/src/dialogs/page_setup.rs) | 466 | 6 |
| [scanmaster-app/src/dialogs/paragraph.rs](scanmaster-app/src/dialogs/paragraph.rs) | 181 | 0 |
| [scanmaster-app/src/dialogs/pdf_import.rs](scanmaster-app/src/dialogs/pdf_import.rs) | 1344 | 11 |
| [scanmaster-app/src/dialogs/pdf_progress.rs](scanmaster-app/src/dialogs/pdf_progress.rs) | 628 | 0 |
| [scanmaster-app/src/dialogs/plugin_manager.rs](scanmaster-app/src/dialogs/plugin_manager.rs) | 481 | 0 |
| [scanmaster-app/src/dialogs/preferences.rs](scanmaster-app/src/dialogs/preferences.rs) | 1603 | 3 |
| [scanmaster-app/src/dialogs/print_preview.rs](scanmaster-app/src/dialogs/print_preview.rs) | 338 | 0 |
| [scanmaster-app/src/dialogs/provider_account_section.rs](scanmaster-app/src/dialogs/provider_account_section.rs) | 388 | 0 |
| [scanmaster-app/src/dialogs/release_notes.rs](scanmaster-app/src/dialogs/release_notes.rs) | 170 | 0 |
| [scanmaster-app/src/dialogs/sapi_slider.rs](scanmaster-app/src/dialogs/sapi_slider.rs) | 278 | 2 |
| [scanmaster-app/src/dialogs/sapi_voice.rs](scanmaster-app/src/dialogs/sapi_voice.rs) | 165 | 0 |
| [scanmaster-app/src/dialogs/scan.rs](scanmaster-app/src/dialogs/scan.rs) | 1091 | 0 |
| [scanmaster-app/src/dialogs/scanner_diagnostics.rs](scanmaster-app/src/dialogs/scanner_diagnostics.rs) | 755 | 0 |
| [scanmaster-app/src/dialogs/sort_lines.rs](scanmaster-app/src/dialogs/sort_lines.rs) | 191 | 0 |
| [scanmaster-app/src/dialogs/speech_settings.rs](scanmaster-app/src/dialogs/speech_settings.rs) | 1912 | 0 |
| [scanmaster-app/src/dialogs/spell_check_constants.rs](scanmaster-app/src/dialogs/spell_check_constants.rs) | 70 | 0 |
| [scanmaster-app/src/dialogs/spell_check_logic.rs](scanmaster-app/src/dialogs/spell_check_logic.rs) | 64 | 0 |
| [scanmaster-app/src/dialogs/spell_check.rs](scanmaster-app/src/dialogs/spell_check.rs) | 1258 | 1 |
| [scanmaster-app/src/dialogs/split_convert.rs](scanmaster-app/src/dialogs/split_convert.rs) | 568 | 0 |
| [scanmaster-app/src/dialogs/styles.rs](scanmaster-app/src/dialogs/styles.rs) | 512 | 0 |
| [scanmaster-app/src/dialogs/symbol.rs](scanmaster-app/src/dialogs/symbol.rs) | 256 | 0 |
| [scanmaster-app/src/dialogs/table.rs](scanmaster-app/src/dialogs/table.rs) | 195 | 0 |
| [scanmaster-app/src/dialogs/tabs.rs](scanmaster-app/src/dialogs/tabs.rs) | 273 | 0 |
| [scanmaster-app/src/dialogs/thesaurus.rs](scanmaster-app/src/dialogs/thesaurus.rs) | 289 | 0 |
| [scanmaster-app/src/dialogs/update.rs](scanmaster-app/src/dialogs/update.rs) | 416 | 0 |
| [scanmaster-app/src/dialogs/voice_effects.rs](scanmaster-app/src/dialogs/voice_effects.rs) | 236 | 0 |
| [scanmaster-app/src/dialogs/word_count.rs](scanmaster-app/src/dialogs/word_count.rs) | 163 | 0 |
| [scanmaster-app/src/dialogs/zip_picker.rs](scanmaster-app/src/dialogs/zip_picker.rs) | 232 | 0 |
| [scanmaster-app/src/document_tab.rs](scanmaster-app/src/document_tab.rs) | 129 | 0 |
| [scanmaster-app/src/earcons.rs](scanmaster-app/src/earcons.rs) | 853 | 5 |
| [scanmaster-app/src/editor_backend.rs](scanmaster-app/src/editor_backend.rs) | 2129 | 6 |
| [scanmaster-app/src/editor_bridge.rs](scanmaster-app/src/editor_bridge.rs) | 899 | 0 |
| [scanmaster-app/src/effect_presets.rs](scanmaster-app/src/effect_presets.rs) | 241 | 1 |
| [scanmaster-app/src/ffmpeg.rs](scanmaster-app/src/ffmpeg.rs) | 283 | 3 |
| [scanmaster-app/src/hang_watchdog.rs](scanmaster-app/src/hang_watchdog.rs) | 105 | 0 |
| [scanmaster-app/src/hyperlinks.rs](scanmaster-app/src/hyperlinks.rs) | 81 | 0 |
| [scanmaster-app/src/image_processing.rs](scanmaster-app/src/image_processing.rs) | 646 | 6 |
| [scanmaster-app/src/keybindings.rs](scanmaster-app/src/keybindings.rs) | 191 | 4 |
| [scanmaster-app/src/kokoro_inference.rs](scanmaster-app/src/kokoro_inference.rs) | 82 | 0 |
| [scanmaster-app/src/language_packs.rs](scanmaster-app/src/language_packs.rs) | 417 | 4 |
| [scanmaster-app/src/language_tool_server.rs](scanmaster-app/src/language_tool_server.rs) | 165 | 4 |
| [scanmaster-app/src/main.rs](scanmaster-app/src/main.rs) | 11280 | 13 |
| [scanmaster-app/src/math_speech.rs](scanmaster-app/src/math_speech.rs) | 206 | 2 |
| [scanmaster-app/src/ocr_cloud.rs](scanmaster-app/src/ocr_cloud.rs) | 1249 | 22 |
| [scanmaster-app/src/ocr_docling.rs](scanmaster-app/src/ocr_docling.rs) | 233 | 2 |
| [scanmaster-app/src/ocr_paddle.rs](scanmaster-app/src/ocr_paddle.rs) | 288 | 2 |
| [scanmaster-app/src/ocr_proofreader.rs](scanmaster-app/src/ocr_proofreader.rs) | 498 | 9 |
| [scanmaster-app/src/ocr_tesseract.rs](scanmaster-app/src/ocr_tesseract.rs) | 468 | 2 |
| [scanmaster-app/src/ocr_windows.rs](scanmaster-app/src/ocr_windows.rs) | 120 | 0 |
| [scanmaster-app/src/page_manager.rs](scanmaster-app/src/page_manager.rs) | 503 | 2 |
| [scanmaster-app/src/page_viewer.rs](scanmaster-app/src/page_viewer.rs) | 279 | 0 |
| [scanmaster-app/src/pandoc.rs](scanmaster-app/src/pandoc.rs) | 218 | 2 |
| [scanmaster-app/src/pdf_render.rs](scanmaster-app/src/pdf_render.rs) | 639 | 5 |
| [scanmaster-app/src/piper_espeak.rs](scanmaster-app/src/piper_espeak.rs) | 285 | 1 |
| [scanmaster-app/src/piper_inference.rs](scanmaster-app/src/piper_inference.rs) | 92 | 0 |
| [scanmaster-app/src/preferences_db.rs](scanmaster-app/src/preferences_db.rs) | 1906 | 17 |
| [scanmaster-app/src/printing.rs](scanmaster-app/src/printing.rs) | 957 | 0 |
| [scanmaster-app/src/provider_account.rs](scanmaster-app/src/provider_account.rs) | 656 | 6 |
| [scanmaster-app/src/provider_rate.rs](scanmaster-app/src/provider_rate.rs) | 206 | 3 |
| [scanmaster-app/src/richedit_bridge.rs](scanmaster-app/src/richedit_bridge.rs) | 3334 | 20 |
| [scanmaster-app/src/sapi5.rs](scanmaster-app/src/sapi5.rs) | 513 | 5 |
| [scanmaster-app/src/scan_escl.rs](scanmaster-app/src/scan_escl.rs) | 605 | 4 |
| [scanmaster-app/src/scan_image.rs](scanmaster-app/src/scan_image.rs) | 250 | 4 |
| [scanmaster-app/src/scan_mdns.rs](scanmaster-app/src/scan_mdns.rs) | 101 | 0 |
| [scanmaster-app/src/scan_subnet.rs](scanmaster-app/src/scan_subnet.rs) | 145 | 0 |
| [scanmaster-app/src/scan_twain.rs](scanmaster-app/src/scan_twain.rs) | 862 | 0 |
| [scanmaster-app/src/scan_wia.rs](scanmaster-app/src/scan_wia.rs) | 504 | 1 |
| [scanmaster-app/src/scanner.rs](scanmaster-app/src/scanner.rs) | 715 | 4 |
| [scanmaster-app/src/speech_manager.rs](scanmaster-app/src/speech_manager.rs) | 2951 | 19 |
| [scanmaster-app/src/spell_checker.rs](scanmaster-app/src/spell_checker.rs) | 395 | 9 |
| [scanmaster-app/src/supertonic_inference.rs](scanmaster-app/src/supertonic_inference.rs) | 229 | 0 |
| [scanmaster-app/src/uia_provider.rs](scanmaster-app/src/uia_provider.rs) | 690 | 0 |
| [scanmaster-app/src/update_checker.rs](scanmaster-app/src/update_checker.rs) | 436 | 14 |
| [scanmaster-app/src/update_installer.rs](scanmaster-app/src/update_installer.rs) | 270 | 5 |
| [scanmaster-app/src/wasapi_output.rs](scanmaster-app/src/wasapi_output.rs) | 437 | 0 |
| [scanmaster-app/src/winrt_tts.rs](scanmaster-app/src/winrt_tts.rs) | 176 | 1 |

### scanmaster-core

| File | Lines | Test annotations |
| --- | ---: | ---: |
| [scanmaster-core/examples/doc_stats.rs](scanmaster-core/examples/doc_stats.rs) | 47 | 0 |
| [scanmaster-core/examples/format_roundtrip_check.rs](scanmaster-core/examples/format_roundtrip_check.rs) | 167 | 0 |
| [scanmaster-core/examples/kokoro_g2p_test.rs](scanmaster-core/examples/kokoro_g2p_test.rs) | 47 | 0 |
| [scanmaster-core/examples/make_ocr_test_pdf_multipage.rs](scanmaster-core/examples/make_ocr_test_pdf_multipage.rs) | 39 | 0 |
| [scanmaster-core/examples/make_ocr_test_pdf.rs](scanmaster-core/examples/make_ocr_test_pdf.rs) | 28 | 0 |
| [scanmaster-core/examples/make_paged_sample.rs](scanmaster-core/examples/make_paged_sample.rs) | 34 | 0 |
| [scanmaster-core/examples/paddle_ocr_spike.rs](scanmaster-core/examples/paddle_ocr_spike.rs) | 68 | 0 |
| [scanmaster-core/examples/pdf_export_size_probe.rs](scanmaster-core/examples/pdf_export_size_probe.rs) | 72 | 0 |
| [scanmaster-core/examples/pdf_real_file_check.rs](scanmaster-core/examples/pdf_real_file_check.rs) | 30 | 0 |
| [scanmaster-core/examples/pdf_split_check.rs](scanmaster-core/examples/pdf_split_check.rs) | 46 | 0 |
| [scanmaster-core/examples/pdf_struct_dump.rs](scanmaster-core/examples/pdf_struct_dump.rs) | 105 | 0 |
| [scanmaster-core/examples/tagged_pdf_check.rs](scanmaster-core/examples/tagged_pdf_check.rs) | 28 | 0 |
| [scanmaster-core/examples/wordnet_test.rs](scanmaster-core/examples/wordnet_test.rs) | 41 | 0 |
| [scanmaster-core/src/addon_catalog.rs](scanmaster-core/src/addon_catalog.rs) | 280 | 6 |
| [scanmaster-core/src/addon_models.rs](scanmaster-core/src/addon_models.rs) | 59 | 0 |
| [scanmaster-core/src/ai_structure.rs](scanmaster-core/src/ai_structure.rs) | 425 | 5 |
| [scanmaster-core/src/ai.rs](scanmaster-core/src/ai.rs) | 600 | 22 |
| [scanmaster-core/src/app_paths.rs](scanmaster-core/src/app_paths.rs) | 247 | 12 |
| [scanmaster-core/src/audio_effects.rs](scanmaster-core/src/audio_effects.rs) | 792 | 7 |
| [scanmaster-core/src/audio_export.rs](scanmaster-core/src/audio_export.rs) | 619 | 13 |
| [scanmaster-core/src/audio_resample.rs](scanmaster-core/src/audio_resample.rs) | 174 | 9 |
| [scanmaster-core/src/builtin_styles.rs](scanmaster-core/src/builtin_styles.rs) | 144 | 2 |
| [scanmaster-core/src/docling_json.rs](scanmaster-core/src/docling_json.rs) | 606 | 7 |
| [scanmaster-core/src/document_splitter.rs](scanmaster-core/src/document_splitter.rs) | 795 | 14 |
| [scanmaster-core/src/docx.rs](scanmaster-core/src/docx.rs) | 2305 | 23 |
| [scanmaster-core/src/dom.rs](scanmaster-core/src/dom.rs) | 783 | 4 |
| [scanmaster-core/src/download_verify.rs](scanmaster-core/src/download_verify.rs) | 163 | 10 |
| [scanmaster-core/src/epub.rs](scanmaster-core/src/epub.rs) | 898 | 7 |
| [scanmaster-core/src/html.rs](scanmaster-core/src/html.rs) | 1930 | 19 |
| [scanmaster-core/src/image_classes.rs](scanmaster-core/src/image_classes.rs) | 220 | 4 |
| [scanmaster-core/src/kokoro/g2p.rs](scanmaster-core/src/kokoro/g2p.rs) | 437 | 2 |
| [scanmaster-core/src/kokoro/lexicon_data.rs](scanmaster-core/src/kokoro/lexicon_data.rs) | 64 | 1 |
| [scanmaster-core/src/kokoro/lexicon.rs](scanmaster-core/src/kokoro/lexicon.rs) | 696 | 7 |
| [scanmaster-core/src/kokoro/mod.rs](scanmaster-core/src/kokoro/mod.rs) | 72 | 0 |
| [scanmaster-core/src/kokoro/number_words.rs](scanmaster-core/src/kokoro/number_words.rs) | 138 | 3 |
| [scanmaster-core/src/kokoro/pos_tagger.rs](scanmaster-core/src/kokoro/pos_tagger.rs) | 139 | 3 |
| [scanmaster-core/src/kokoro/token.rs](scanmaster-core/src/kokoro/token.rs) | 105 | 3 |
| [scanmaster-core/src/kokoro/vocab.rs](scanmaster-core/src/kokoro/vocab.rs) | 52 | 1 |
| [scanmaster-core/src/kokoro/voice_pack.rs](scanmaster-core/src/kokoro/voice_pack.rs) | 156 | 1 |
| [scanmaster-core/src/lang_tags.rs](scanmaster-core/src/lang_tags.rs) | 119 | 5 |
| [scanmaster-core/src/lib.rs](scanmaster-core/src/lib.rs) | 302 | 5 |
| [scanmaster-core/src/logging.rs](scanmaster-core/src/logging.rs) | 413 | 6 |
| [scanmaster-core/src/markdown.rs](scanmaster-core/src/markdown.rs) | 537 | 9 |
| [scanmaster-core/src/math.rs](scanmaster-core/src/math.rs) | 915 | 7 |
| [scanmaster-core/src/mobi.rs](scanmaster-core/src/mobi.rs) | 569 | 5 |
| [scanmaster-core/src/ocr.rs](scanmaster-core/src/ocr.rs) | 28 | 0 |
| [scanmaster-core/src/pdf.rs](scanmaster-core/src/pdf.rs) | 1007 | 13 |
| [scanmaster-core/src/piper.rs](scanmaster-core/src/piper.rs) | 168 | 4 |
| [scanmaster-core/src/prosemirror.rs](scanmaster-core/src/prosemirror.rs) | 739 | 0 |
| [scanmaster-core/src/rtf.rs](scanmaster-core/src/rtf.rs) | 500 | 6 |
| [scanmaster-core/src/sapi_xml.rs](scanmaster-core/src/sapi_xml.rs) | 198 | 3 |
| [scanmaster-core/src/smdx.rs](scanmaster-core/src/smdx.rs) | 892 | 3 |
| [scanmaster-core/src/speech.rs](scanmaster-core/src/speech.rs) | 18 | 0 |
| [scanmaster-core/src/supertonic.rs](scanmaster-core/src/supertonic.rs) | 381 | 9 |
| [scanmaster-core/src/tagged_pdf.rs](scanmaster-core/src/tagged_pdf.rs) | 1389 | 4 |
| [scanmaster-core/src/talking_book.rs](scanmaster-core/src/talking_book.rs) | 969 | 7 |
| [scanmaster-core/src/text.rs](scanmaster-core/src/text.rs) | 141 | 5 |
| [scanmaster-core/src/update_swap.rs](scanmaster-core/src/update_swap.rs) | 193 | 9 |
| [scanmaster-core/src/wordnet.rs](scanmaster-core/src/wordnet.rs) | 389 | 5 |
| [scanmaster-core/src/xmltree.rs](scanmaster-core/src/xmltree.rs) | 195 | 2 |

### scanmaster-launcher

| File | Lines | Test annotations |
| --- | ---: | ---: |
| [scanmaster-launcher/src/main.rs](scanmaster-launcher/src/main.rs) | 199 | 4 |
| [scanmaster-launcher/tests/integration.rs](scanmaster-launcher/tests/integration.rs) | 85 | 3 |

### scanmaster-qt-host

| File | Lines | Test annotations |
| --- | ---: | ---: |
| [scanmaster-qt-host/build.rs](scanmaster-qt-host/build.rs) | 26 | 0 |
| [scanmaster-qt-host/examples/editor_exerciser.rs](scanmaster-qt-host/examples/editor_exerciser.rs) | 648 | 0 |
| [scanmaster-qt-host/examples/spike_gate1.rs](scanmaster-qt-host/examples/spike_gate1.rs) | 311 | 0 |
| [scanmaster-qt-host/src/lib.rs](scanmaster-qt-host/src/lib.rs) | 1424 | 0 |
| [scanmaster-qt-host/src/qt_uia.rs](scanmaster-qt-host/src/qt_uia.rs) | 280 | 0 |

### scanmaster-updatehelper

| File | Lines | Test annotations |
| --- | ---: | ---: |
| [scanmaster-updatehelper/src/main.rs](scanmaster-updatehelper/src/main.rs) | 597 | 7 |
| [scanmaster-updatehelper/src/test_fixtures/fake_restart_target.rs](scanmaster-updatehelper/src/test_fixtures/fake_restart_target.rs) | 11 | 0 |
| [scanmaster-updatehelper/tests/integration.rs](scanmaster-updatehelper/tests/integration.rs) | 127 | 3 |
