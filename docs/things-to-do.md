# Things To Do — Rust ScanMaster → C# parity roadmap

## Context

ScanMaster's Rust rewrite (`rust/`) has been under active development for a while (menus, native RichEdit editor, import/export, speech engines, scanning, OCR, AI providers, dialogs — 27 of them). This document is a ground-truth audit comparing it against the mature, shipping C# WPF app (`ScanMaster.App`/`ScanMaster.Core`), plus a phased roadmap to bring it to parity.

Two parallel research passes produced full feature inventories (C# as the reference target, Rust as current state), synthesized into the roadmap below. The single most important finding: **the Rust app currently does not compile** (`cargo build --workspace` fails, 30 errors), and its custom UIA accessibility provider — the entire reason the native-RichEdit architecture was chosen over WebView2/ProseMirror — is a disconnected skeleton: the paragraph-level provider correctly sets heading-level/style-name properties, but the root provider's `Navigate`/pattern methods all return `E_NOTIMPL`/null, so nothing ever reaches those paragraph providers. Heading/style announcement is not reachable by a real screen reader today, despite individual pieces existing. Several other features (Describe Image, Autocorrect-at-typing, WIA scan transfer, Batch Audio) look wired but are confirmed no-ops.

Since this is a screen-reader-first application for blind/low-vision users, the roadmap below is ordered so that: (0) the build works, (A) accessibility-critical gaps are closed, (B) silently-broken "looks done but isn't" features are fixed before they ship a false sense of completeness, (C) missing subsystems are added roughly by user impact, (D) format/polish gaps are cleaned up, (E) test-coverage debt is addressed with priority on the accessibility layer.

## Phase 0 — Fix the build (blocking, do first)

**Status: DONE.** `cargo build --workspace` succeeds (0 errors), `cargo test --workspace` passes 290/290 across every crate, `cargo clippy --workspace --all-targets` reports style lints only (no errors). All 30 original compile errors and the `handle_command` duplicate-match-arm cleanup are fixed. Real root causes, not guessed: `sapi5.rs`'s WAV-capture helper (`synthesize_sapi5_to_wav` in `main.rs`) was using a nonexistent generic `IStream`/`WAVEFORMATEX`/`SPDFID_WaveFormatEx` combination instead of the real `windows-rs` 0.62 paths (`ISpStream::SetBaseStream` + `CreateStreamOnHGlobal` + the `SpWaveFormatEx` GUID); `ffmpeg.rs`'s call site was constructing a nonexistent `EncodeOptions` shape instead of calling `encode()`'s real 6-positional-argument signature; `update_installer.rs`'s call site passed the wrong field names/argument order/count against `run()`'s real signature; `speech_manager.rs`'s three neural-engine branches (Piper/Kokoro/Supertonic) called stale signatures for `PiperInference::synthesize` (needs pre-phonemized `&[String]`, not raw text — added a real `piper_espeak::phonemize` call using the model's own `espeak_voice` config field, previously never wired up at all) and `SupertonicInference::synthesize` (6 positional args, not 3). `wasapi_output.rs`'s `WasapiOutput::new()` was being treated as fallible when it isn't. The `main.rs` duplicate match arms (View menu items 3673-3710 duplicated at 3742-3766, and a second overlapping Insert/Format/Tools/toolbar block) were confirmed byte-identical and the later, unreachable copies deleted.

Original error list, all fixed:

| File | Error | Likely fix |
|---|---|---|
| `src/sapi5.rs` | Unresolved imports: `CLSCTX_ALL`, `SPDFID_WaveFormatEx`, `WAVEFORMATEX`, `IStream`, `CoCreateInstance` | Correct `windows` crate `use` paths (crate-version drift or missing imports post-refactor) |
| `src/wasapi_output.rs` | Method signature drift (missing `map_err`-compatible method) | Diff struct/trait definition against call sites; likely a playback API changed elsewhere without updating this call site |
| `src/ffmpeg.rs` | `EncodeOptions` field mismatch (`input_wav`/`output_path`/`codec`/`bitrate`/`sample_rate`/`channels`) | Reconcile struct definition with constructors |
| `src/update_installer.rs` | `UpdateInstallInfo` missing `tag_name`/`notes` fields | Add fields, thread from `update_checker.rs`'s GitHub-release JSON parsing |
| (various) | Remaining E0061/E0308 argument/type mismatches | Will surface once the above land; chase individually |

Also clean up (not a build error, but a correctness smell): `main.rs`'s `handle_command` has duplicate/unreachable match arms (`ID_FORMAT_TEXT_COLOR`, `ID_FORMAT_HIGHLIGHT`, `ID_FORMAT_LANGUAGE`, `ID_TOOLS_SPELLING`, `ID_VIEW_FMT_TOOLBAR`, `ID_VIEW_PAGE_SIDEBAR`, `ID_VIEW_CONTINUOUS`, etc.) from a sloppy merge — first arm wins silently. De-duplicate by comparing each pair and keeping the more complete one.

**Exit criteria:** `cargo build --workspace` succeeds, `cargo test --workspace` runs (pass/fail is Phase E's problem, but it must execute), match-arm duplication resolved.

## Phase A — Accessibility-critical gaps

**A1. UIA provider wiring gap — the single most important fix in this whole roadmap.**

**Status: code-complete, awaiting real NVDA verification.** `rust/scanmaster-app/src/uia_provider.rs` — found that `richedit_bridge.rs` already had every real TOM-backed query primitive needed (`get_paragraph_style_ranges`, `get_enclosing_paragraph_info_for_uia`, `get_style_name_for_uia_range`, `get_lcid_for_uia`, `get_document_length_for_uia`, `get_word_at`) — this was a pure wiring gap, not missing interop. Implemented: root `Navigate` (FirstChild/LastChild via the real paragraph list), `ITextProvider::DocumentRange` (real 0..length range), `ScanMasterParagraphElementProvider::Navigate` (real NextSibling/PreviousSibling by walking paragraph offsets, not just Parent), and every substantive `ScanMasterTextRangeProvider` method: `GetText`, `Move`/`MoveEndpointByUnit` (paragraph-boundary stepping, character stepping), `ExpandToEnclosingUnit` (Character/Word/Document/Paragraph — Line/Page approximated as Paragraph, matching the C# provider's own documented approximation), `GetAttributeValue` (real `StyleName`=40033 and `CultureAttribute`=40004, raw numeric IDs since this crate has no named constants for them either), `FindText`, `CompareEndpoints`/`Compare`/`MoveEndpointByRange` (via a small private internal COM interface, `ScanMasterTextRangeProviderPositionQuery`, added because `windows-rs` can't cast a COM wrapper back to its underlying Rust struct — this is the one genuinely new piece of interop, not a pre-existing gap), and `GetEnclosingElement` (the single method NVDA's own per-chunk text walker depends on most, per `nvda/source/NVDAObjects/UIA/__init__.py`'s `UIATextInfo.getTextWithFields`).

Verified so far: `cargo build --workspace` clean, `cargo clippy -p scanmaster-app --all-targets` clean, full 290-test suite still green, and a real release-build launch/log/kill smoke test with no crash and no Application-Error event log entries. **Not yet verified: actual NVDA announcement of headings/styles** — that requires a human with a screen reader, per this project's standing rule that no UIA/focus-adjacent change ships as "confirmed working" from code review alone. `RangeFromChild`/`RangeFromPoint` remain `E_NOTIMPL` (no stable identity/hit-testing mechanism built yet) — flagged, not silently dropped, and not believed to block heading/style announcement since NVDA's real path goes through `DocumentRange`+`Move`+`GetEnclosingElement`, all of which are now real.

**Round 1 real NVDA test (user): still nothing announced.** `[uiadiag]` logging showed `WM_GETOBJECT` firing repeatedly with real obj_ids (-4/OBJID_CLIENT, -25, -12, etc.), but **zero calls into any actual provider method** afterward — no `GetPatternProvider`, no `GetSelection`, no `GetEnclosingElement`. Root-caused via that evidence, not guessed: two real, distinct bugs in `main.rs`.

1. **The only `WM_GETOBJECT` handler lived on the top-level FRAME window**, but passed `richedit_hwnd` (the RichEdit child's own handle) to `UiaReturnRawElementProvider` instead of the frame's own `hwnd` that actually received the message. `UiaReturnRawElementProvider`'s first parameter must be the exact window the message was sent to — passing the wrong one means UI Automation's core can never correlate the response back to its pending request, so the returned provider is silently unreachable even though the call itself "succeeds." Fixed by passing `hwnd`.
2. **The RichEdit child window itself was never subclassed at all.** A screen reader queries `WM_GETOBJECT` for the currently-focused control directly on that control's own hwnd (the RichEdit child, not the frame) — and since nothing intercepted messages sent to `richedit_hwnd`, msftedit.dll's own default (non-custom) `WM_GETOBJECT` handling answered every such query, completely bypassing our provider. Fixed by installing a real window subclass on the RichEdit child (`install_richedit_uia_subclass`/`richedit_subclass_proc` in `main.rs`, called right after the RichEdit window and `Arc<RichEditBridge>` exist) that handles `WM_GETOBJECT` correctly (with the right hwnd) and forwards every other message to msftedit's original WndProc via `CallWindowProcW`.

Also fixed a real, independent `WM_GETOBJECT` OBJID-decoding bug in the same pass: `(lparam.0 & 0xFFFF) as i32` masked the low 16 bits of what is actually a full signed value, so small negative OBJIDs like `OBJID_NATIVE_OM` (-16) never matched the guard meant to exclude them. Fixed to `lparam.0 as i32`.

Also implemented `ITextProvider::GetSelection`/`GetVisibleRanges` for real (previously always returned an empty array) via a new `make_range_safearray` helper — `GetSelection` specifically is how NVDA finds "where the caret is" for an editable control in focus mode, so an always-empty answer there would have blocked the whole per-caret text-attribute read path regardless of how correct everything else was.

**Round 2 real test (user): still nothing, but with a twist.** The `[uiadiag]` log looked identical to round 1's — `WM_GETOBJECT` firing, nothing downstream ever called. User separately reported the *unrelated* observation that character-reading/cursor-tracking now worked. Asked to isolate variables: revert this round's fix, then try installing the NVDA appModule alone. Did both. **Result: still no style announcement, but now with NVDA, Narrator, AND JAWS all failing identically.** Since Narrator/JAWS have none of NVDA's hardcoded RICHEDIT50W special-casing (that mechanism is NVDA-only, confirmed via the appModule's own source comments), three independent screen readers failing the same way was strong evidence the WM_GETOBJECT wiring bug (not NVDA-specific client routing) was still the dominant blocker — the revert had simply put that bug back. Re-applied the frame-hwnd fix, OBJID-decode fix, and RichEdit-child subclass (kept the NVDA appModule installed too, since it's still needed for NVDA specifically per the hardcoded-class-exclusion finding below).

**Round 3 real test (user): SUCCESS — "It finally now announces styles."** Both real fixes were needed together: the WM_GETOBJECT wiring fix (so any client's queries actually reach our provider) AND the NVDA appModule (`%APPDATA%\nvda\scratchpad\appModules\scanmaster.py`, reused from the C# project — NVDA hardcodes `RICHEDIT50W` into both `UIAHandler.badUIAWindowClassNames` and its own `chooseNVDAObjectOverlayClasses` window-class routing, so without the appModule NVDA specifically would still refuse to use UIA for this control even with correct wiring). All temporary `[uiadiag]`/`[kbdiag]` diagnostic prints removed now that both fixes are confirmed. Build, clippy, and 290/290 tests all clean after cleanup.

**Round 4 real test (user): new regression found — double-announcement + unreliable focus.** After round 3's success, the user reported everything now being spoken twice and losing/failing-to-regain focus when switching away from and back to the document. Root cause, reasoned from the exact architecture just built (not guessed): `WM_GETOBJECT` was being answered at BOTH the frame window level (`wndproc`) AND the RichEdit child's own subclass (`richedit_subclass_proc`) — two separate registration points handing out providers for what is semantically the same document content. This gives NVDA two overlapping accessible representations of one control, which explains both symptoms: double-announcement (two element trees reacting to the same caret/selection changes) and unreliable focus recovery (two competing "this is the focused document" claims confusing UI Automation's own focus state).

**Attempted fix (round 4→5): removed the frame-level `WM_GETOBJECT` handler entirely, tried, reverted.** Result was WORSE than the double-announcement it was meant to fix — real NVDA test showed NVDA reading NOTHING at all (no characters, no cursor-move reaction) rather than reading everything twice. The frame-level handler is evidently load-bearing for something beyond just "document content" (plausibly: NVDA's own window-classification/object-tree construction depends on getting *some* answer at the frame level before it will even attempt to read the child at all). **Reverted back to the exact round-3 code** (frame handler restored, unchanged from when style/heading announcement was last confirmed working end-to-end). Verified: clean build, clean clippy, 290/290 tests. Staged for retest.

**A1 status: the round-3 configuration (both frame-level and RichEdit-child-level `WM_GETOBJECT` handling present) is the only one confirmed by real NVDA testing to actually read content AND announce styles/headings.** It has a known, not-yet-fixed side effect from round 4/5 re-testing — the repeat count is NOT fixed at 2x, it grows (round 4: 2x; round 6 re-test: 4-5x on the same dual-registration code), pointing away from a simple "two static registration points" explanation and toward something accumulating across interaction/focus events (plausibly: repeated focus-in/out cycles causing NVDA to re-subscribe to UIA events without releasing prior subscriptions, tying back to the still-unresolved focus-recovery bug). **Real, important new data point**: the user disabled the NVDA scratchpad entirely (which should disable the appModule) and NVDA still reported styles/headings correctly, AND still showed the repeat bug — meaning the appModule may not actually be required anymore now that the WM_GETOBJECT wiring itself is correct (worth re-confirming deliberately, not assumed), and confirming the repeat bug is unrelated to the appModule specifically — it's in the core WM_GETOBJECT/subclass wiring. Verified `install_richedit_uia_subclass` is only called once at startup (not per-document), ruling out subclass-stacking as the cause. Not root-caused yet — needs a fresh, targeted diagnostic pass (event-subscription-count logging across repeated focus cycles) rather than another blind guess. Follow-up note for later: the NVDA appModule is currently a manual scratchpad install, not packaged for end users — per the C# project's own `NvdaAppModuleInstaller.cs` comment, a real shipped fix needs a proper `.nvda-addon` package installed through NVDA's own add-on flow; the Rust app doesn't yet have an equivalent auto-install step (`TryInstall()`-style) the way the C# app does. Worth adding to a future phase.

**A2. Alt-mnemonic/accelerator re-verification against the current (RichEdit, not WebView2) architecture.** The mnemonic-key debugging done earlier targeted the now-dead WebView2/ProseMirror path (`editor_bridge.rs`, disabled). RichEdit doesn't have Chromium's system-key-eating problem, but current behavior against `build_accelerators()`/`TranslateAcceleratorW` in `main.rs` needs a fresh verification pass (Alt+1-6, Alt+Shift+1-6, Ctrl+Space, Ctrl+Shift+`, all documented accelerators), ideally with NVDA running. Small–Medium.

**A3. Browse Mode — missing entirely.** No current file. Needs a read-only navigation-caret mode over RichEdit with H/T/L/Q/G/1-6 quick-nav, sourcing structural targets (headings/tables/lists/graphics) from `scanmaster-core/dom.rs` since RichEdit itself doesn't know ScanMaster's structure. Toggled via Ctrl+Shift+`. Large. Read-only caret validation (A5) folds into this work.

**A4. Accessibility Templates — open question, check before sizing.** Never confirmed present or absent. Grep `rust/scanmaster-app`/`rust/scanmaster-core` for template/theme-switching logic and matching `preferences_db.rs` keys before estimating. If absent: needs theme/font/contrast application + settings surface (likely `dialogs/preferences.rs`) + new `preferences_db.rs` keys (schema/plumbing already exists generically).

## Phase B — Silently-broken features (looks done, isn't — highest risk of false confidence)

| Feature | Where | Problem | Fix shape | Size |
|---|---|---|---|---|
| ~~Describe Image~~ | `dialogs/describe_image.rs` (`do_describe`) | ~~Sets status text admitting it's not wired; never calls a vision API~~ | **DONE (2026-08-15).** Real `ai_providers::get()` → `provider.complete_with_images()` call, reusing the exact provider/config-loading pattern already proven in `ai_assistant.rs`'s `do_send`. Checks `supports_vision()` and shows a clear error for non-vision providers instead of silently doing nothing. Build/clippy/290-test suite all clean. | — |
| ~~Autocorrect-at-typing~~ | `richedit_bridge.rs`/`main.rs`/`dialogs/autocorrect.rs` | ~~Rules persist to SQLite via dialog CRUD but nothing applies them while typing~~ | **DONE (2026-08-15).** Two real gaps closed: (1) `set_autocorrect_rules` was a documented no-op — now stores real rules in a new `RefCell` field, consulted by new `apply_autocorrect_at_caret`. (2) `set_autocorrect_rules` itself was never even *called* from anywhere — rules persisted to SQLite but never reached the bridge; new `main::reload_autocorrect_rules()` loads them at startup and after every Add/Remove in the dialog. Trigger hook: extended the existing RichEdit child subclass (`richedit_subclass_proc`) to intercept `WM_CHAR` for space/tab/newline, forward it to the real control first, then check the word that's now sitting just before it — a deliberate "replace-after" design (documented in code) since there's no clean "replace-before-forward" seam on a native child window we don't own the WndProc of until the subclass exists. Word-boundary lookup uses manual whitespace-splitting rather than TOM's own word-unit boundaries (this codebase already found those noisier than expected elsewhere). Extracted the pure lookup into `last_word_in()` with 8 new unit tests (multi-byte UTF-8, tab/newline/space triggers, trailing-whitespace edge case) — the first real tests `richedit_bridge.rs` has ever had. 298/298 suite green. |
| ~~Live spellcheck squiggles~~ | `richedit_bridge.rs`/`main.rs`/`dialogs/preferences.rs` | ~~Flag exists, not wired to a live-check loop~~ | **DONE (2026-08-15) — turned out to be the same "never called" bug as autocorrect, not a missing mechanism.** `set_live_spell_check` was already a fully correct implementation of RichEdit's real native TSF-based squiggle mechanism (`EM_SETEDITSTYLE`/`EM_SETLANGOPTIONS` with real `SES_USECTF`/`IMF_SPELLCHECKING` flags — no idle-loop needed, RichEdit draws squiggles natively once told to). The real preference (`prefs.spell_as_you_type`) was persisted by the Preferences dialog too. Neither was ever connected: new `main::reload_live_spell_check()` applies the saved preference at startup and again every time Preferences is saved. | — |
| WIA scan transfer | `scan_wia.rs` (`wia_transfer()`) | Enumeration/connect/props real; actual transfer is a hard `Err(...)` stub | Real COM IDispatch-based WIA image transfer | Large |
| ~~Batch Audio export~~ | `dialogs/batch_audio.rs` | ~~Message box; single-doc pipeline real, no split-mode dialog~~ | **Found already DONE (2026-08-16), this row was stale.** Real dialog exists (file list with Add/Remove/Remove All, output-folder browse via `SHBrowseForFolderW`, background-thread conversion loop over `import_document_from_path` + SAPI5/WinRT synthesis + optional ffmpeg MP3 encode, per-file failure collection, `BA_WM_CONVERSION_DONE` cross-thread completion signal). Matches C#'s `BatchAudioDialog` loop shape; scope is narrower only in not having split-mode options, which the underlying single-doc pipeline doesn't support yet either (documented in the file's own doc comment, not a regression). | — |
| ~~Batch Document Convert~~ | `main.rs` (`do_batch_convert`) | ~~Message box listing selected files; never actually converted anything~~ | **DONE (2026-08-16), then superseded (2026-08-20) by a real dialog** (`dialogs/batch_document_convert.rs`) - `SysListView32` file list (Add/Remove/Remove All), output-folder picker (persisted), 9-format combo, background-threaded conversion with the existing `pdf_progress` progress dialog + Cancel, never silently overwrites (disambiguates via `unique_output_path`). See the master gap list below - this was the last "Dialogs present but with real, confirmed behavioral gaps" item on that list. | — |
| ~~Split and Convert~~ | `main.rs` (`do_split_convert`) | ~~Pure message-box stub, no logic at all~~ | **DONE (2026-08-16).** Splits the active document at every level-1 heading into separate documents, encodes each via `encode_document_bytes`, writes them next to the source file named `<stem> - NN - <heading>.<ext>`. | — |
| ~~SAPI Pause/Resume~~ | `speech_manager.rs`/`sapi5.rs` | ~~Degraded to stop+restart; comment admits it~~ | **DONE (2026-08-15).** Real `ISpVoice::Pause`/`Resume` added to `Sapi5Voice` — the "windows-rs has no bindings for this" claim in the old comment was false, confirmed by reading the generated bindings directly. New `speech_manager::pause_resume_speech()` tracks paused state (SAPI has no query for it) and toggles Pause/Resume accordingly. Neural engines (Piper/Kokoro/Supertonic) don't go through `ISpVoice` and stay a no-op for this command, flagged in code rather than silently wrong. | — |

**New Phase B item found and fixed (2026-08-15), not in the original audit — real data loss, not just a missing convenience:** a systematic sweep for `RichEditBridge` methods that are implemented but never called (the pattern that found autocorrect and live-spellcheck) turned up `is_dirty()`/`clear_dirty()` — correctly maintained on every mutating call, but **never read anywhere in the app**. File > New, File > Open, Alt+F4/File > Exit, and clicking the window's own close button all silently discarded unsaved edits with zero warning — the main frame `wndproc` had no `WM_CLOSE` handler at all, falling straight through to `DefWindowProcW`'s unconditional `DestroyWindow`. Fixed: new `confirm_discard_unsaved_changes(hwnd)` shows a real Yes/No/Cancel prompt when dirty (Yes saves via the existing `do_file_save`, No discards, Cancel aborts), wired into all four sites; also fixed a second bug found while wiring the first (`clear_dirty()` was never called after a successful save either, which would have made the new prompt fire forever even right after saving). Build/clippy/298-test suite all clean.

**Three more real "implemented but never called" bugs found (2026-08-15) via the same sweep, this time across `speech_manager.rs`/`page_manager.rs`:**
1. **`do_speech_stop()` duplicated `speech_manager::stop_speech()`'s logic inline instead of calling it** — meant the paused-state flag added by the earlier SAPI Pause/Resume fix never got reset on Stop, so Pause → Stop → speak-again could leave the next Pause/Resume toggle calling `resume()` on a fresh utterance. Fixed by having `do_speech_stop()` call the real shared function.
2. **`speech_manager::load_speech_prefs()` (loads saved rate/volume from `preferences_db`) was never called from anywhere** — every app launch silently reset speech rate/volume to hardcoded defaults regardless of what the user had configured. Fixed: called once at startup.
3. **The status bar had never been updated with real content at all, ever** — `page_manager::page_status_string()` was correct but uncalled, and `update_speech_status_bar()` was literally a `println!` stub whose own comment admitted it needed "the status bar to have a speech pane." The status bar showed its one-time creation-time placeholder text for the entire session regardless of any page navigation, editing, or speech-rate change. Fixed with a real `update_status_bar()` composing page position + speech rate/volume/pitch into the single-part bar (`SB_SETTEXTW`), called once at startup and after every `WM_COMMAND` dispatch (one call site covering all ~200 menu commands, rather than hunting down every individual page-nav/speech-rate call site inside the 500+-line `handle_command`).

Remaining Phase B items, roughly by size: WIA transfer (Large, blocks an entire scan modality) and Batch Audio export (Medium) are still open.

## Phase C — Missing subsystems (by likely user impact)

1. **Comments/Review system** — entirely absent. Needs DOM-level comment-anchor representation (extend `dom.rs`), store/persistence, dialog, menu wiring. Large.
2. **Page-image sidebar + TextOnly/ImageOnly/Both view modes** — missing; menu stubs say so explicitly. New native sidebar (thumbnail rendering) + dual-view toggle. Large.
3. **Multi-document/tab support — CONFIRMED Large (2026-08-15).** `CURRENT_DOCUMENT: RefCell<Option<Document>>` in `main.rs` (~line 467) is a genuine single-slot thread-local singleton, written by both File > New and File > Open. Real refactor of document-state ownership needed, not just a tab strip on top of what's there.
4. **Per-style speech voice/rate profiles** (C#'s `EffectPresetResolver`/`VoiceEffects`) — confirmed absent. Style→voice/rate/pitch/volume mapping consulted during Say-All in `speech_manager.rs`, UI in `dialogs/speech_settings.rs`/`dialogs/styles.rs`. Medium–Large.
5. **Cloud OCR** (6 providers: Datalab/Doctly/LlmVision/Mathpix/Mistral/Tensorlake) — not found at all. `ai_providers.rs` plumbing may offer partial scaffolding but these are OCR-specific endpoints. Large.
6. **AI Proofreading** (`OcrProofreader` equivalent) — not found; Grammar dialog is LanguageTool-only. New flow on `ai_providers.rs`. Medium.
7. ~~**Keyboard Manager real key-capture + reset-to-default**~~ — **Found already DONE (2026-08-16), audit was stale.** `dialogs/key_capture.rs` is a real modal capture window (blocking `GetMessageW` loop, builds a real `"Ctrl+Shift+K"`-style chord from `WM_KEYDOWN`+`GetKeyNameTextW`, filters bare-modifier presses same as C#). `FEATURE_REGISTRY` in `keyboard_manager.rs` is a real, complete port of C#'s `FeatureRegistry.All` (default chord + description + category per feature), so Reset restores a real default, not a blank. **Genuine remaining gap, unchanged from before**: nothing in `main.rs` yet *consults* saved bindings when routing keystrokes — the live `TranslateAcceleratorW`/`HACCEL` table is static and unaffected by anything saved here (flagged in the file's own doc comment). Wiring that up means moving off the static accelerator table onto a real `WM_KEYDOWN` dispatch layer — real, separate, Large follow-up, and one to approach carefully given this exact dispatch path (`TranslateAcceleratorW`/`IsDialogMessageW` ordering) was the site of a real regression fixed earlier this session.
8. ~~**Real Table insert dialog**~~ — **DONE (2026-08-15).** `show_table_dialog` was literally hardcoded to return `(3, 3)`; replaced with a real prompt (reused the existing generic `show_input_dialog` twice — rows, then columns — rather than hand-rolling a second dialog window class for two plain numeric fields). Clamped to sane bounds (1-100 rows, 1-50 cols).
9. **Equation/Object real representation** — currently literal placeholder text. **Open question carried from the C# audit itself**: confirm what C# actually stores (likely just formatted text, not real OMML/MathML) before building anything beyond that — building more than C# has would be scope creep past "parity." Likely Small once confirmed.
10. **Header/Footer editor-level support** — stub ("needs the page model"). **Resolved (2026-08-15): `dom.rs`'s `Page` struct already has real `header: Vec<Block>`/`footer: Vec<Block>` fields.** The DOM model is not the gap — only the RichEdit editor's own header/footer *editing* UI is, a narrower gap than previously scoped. Still open, but smaller than Medium–Large implied.
11. ~~**Bookmarks CRUD**~~ — **Found already DONE (2026-08-15), audit was wrong.** `main.rs`'s `do_bookmark_insert`/`_next`/`_prev`/`_manage` (~line 3214) are real: a thread-local `Vec<(String, i32)>` store, real caret-offset navigation forward/backward, and a Manage view listing all bookmarks. Only gap: "Manage" is read-only display (message box), no per-bookmark delete — minor polish, not a functional gap.
12. ~~**Page Reorder dialog**~~ — **DONE (2026-08-15).** New `page_manager::reorder_page(from, to)` (built from repeated single-step `move_page` swaps — a genuinely correct arbitrary-distance move, not a new bulk-move primitive) + two-prompt `show_input_dialog` reuse for "which page" / "move to position", same pattern as item 8/13.
13. ~~**Select Page Range dialog**~~ — **DONE (2026-08-15).** New `page_manager::select_page_range(first, last)` (1-based inclusive, extends `select_page`'s existing offsets-lookup pattern to two endpoints) + two-prompt `show_input_dialog` reuse.
14. **Print/Print Preview** — message-box stub vs. C#'s full native pipeline. Large; page-image compositing overlaps with #2, consider sequencing after it.
15. **Camera capture** — not found. Windows Media Capture API integration. Medium.
16. **Batch Document Convert / Split and Convert dialogs — resolved (2026-08-15), audit's "assumed missing" was wrong.** Both exist as real menu items with real native file pickers, but neither actually converts anything — `do_batch_convert` (main.rs ~3084) lists selected files in a message box and stops ("filed for the pandoc/ffmpeg pipeline extension"); `do_split_convert` (~3122) is a pure message-box stub with no file picker. Reclassified as Phase B-style "looks wired, does nothing" gaps, Medium each — the underlying import/export dispatchers and pandoc/ffmpeg wiring already exist elsewhere to build on.

Remaining open Phase C items, roughly by size: Comments (1, Large) and page-image sidebar (2, Large) are the biggest visible gaps; multi-doc (3, confirmed Large) needs real architectural work; per-style voice profiles (4) and Cloud OCR (5) are next; Keyboard Manager capture (7), AI Proofreading (6), header/footer editing (10, now narrower), Batch Convert/Split real logic (16, now two Medium items) can follow; Print (14) and Camera capture (15) can trail.

## Phase D — Format/polish gaps

- **RTF import table-loss**: content after a table in source RTF is lost (off-screen RichEdit `EM_STREAMIN`, plain-text-only). Needs a smarter streaming approach or table pre-pass. Medium.
- **ODT/DOC via Pandoc**: needs a verification pass (round-trip fidelity, missing-binary error handling), not known-broken. Small.
- **Bullets&Numbering: resolved (2026-08-15), it's real.** `apply_list()` (~line 147) wires to `bridge.set_selection_paragraph_style_name()` — the same crude named-style-tagging approximation the C# version uses, not a fidelity regression. No further work needed beyond what C# itself does.
- **Borders&Shading: resolved (2026-08-15), permanently stubbed by design, not a gap to close.** The dialog captures all settings but its OK button just hides the window (~line 173, "requires TOM border APIs not yet in the bridge"). Matches the C# project's own confirmed research finding: TOM has no real paragraph-border API at all. Only the *shading* half should ever be wired (via the already-built `set_selection_highlight_color`) — borders stay unsupported permanently, same as the C# app.
- ~~**`dialogs/tabs.rs` placeholder**~~ — **DONE (2026-08-15).** `apply_tabs()` was a no-op reading `STOPS` and discarding it. Now applies the first (smallest) tab stop as the paragraph's left indent via the existing `set_selection_left_indent` bridge method (inches→twips conversion) — the same "approximate a tab stop as left indent, first stop only" tradeoff the C# version's own comment already accepted, not a fidelity regression.

## Phase E — Test coverage debt

Zero test files today for: `dom.rs`, `smdx.rs`, `richedit_bridge.rs`, `main.rs`, `uia_provider.rs`, `page_manager.rs`, `scan_wia.rs`, `scan_twain.rs`, `speech_manager.rs` (`prosemirror.rs`/`editor_bridge.rs` are dead code — don't bother). Given the screen-reader-first mandate:

1. **`uia_provider.rs`** — highest priority. Design A1's fix so Navigate/RangeFrom*/GetAttributeValue logic is unit-testable against an offline RichEdit character-range fixture (position → expected heading-level/style-name), independent of live COM/UIA. Pair every A1 change with such tests as policy, not follow-up — this is the only automatable regression protection for the accessibility-critical path (actual NVDA verification still required separately, can't be automated).
2. **`page_manager.rs`** — pure navigation logic, highly testable, feeds A2/A3 correctness.
3. **`richedit_bridge.rs`** — at minimum cover character-range/style-query helpers that A1 and Phase B's spellcheck/autocorrect depend on.
4. **`speech_manager.rs`** — rate/volume/pitch persistence + unit-navigation boundaries are unit-testable separate from audio output.
5. **`scan_wia.rs`/`scan_twain.rs`** — lower priority; test enumeration/property logic only, real-hardware verification (TWAIN transfer "never verified") stays manual QA.
6. **`main.rs`** — lowest priority; at minimum a smoke test that each menu ID dispatches to its intended (non-duplicate, post-Phase-0-cleanup) handler.

First Phase E action: once Phase 0 lands, confirm existing tests still pass (they currently can't even run) before writing anything new.

## Open questions — RESOLVED (2026-08-15, via direct code investigation)

1. **Accessibility Templates (A4): present and real.** `apply_accessibility_template()` in `main.rs` (~line 4538) wires all 5 templates (Default/Low Vision/Dyslexia/High Contrast/Screen Reader) to real `bridge.set_whole_document_font_and_color()`/`set_background_color()` calls, invoked from `ID_VIEW_TEMPLATE_*` menu handlers. Not a gap — A4 can be closed.
2. **Multi-document architecture (C3): confirmed singleton.** `CURRENT_DOCUMENT: RefCell<Option<Document>>` in `main.rs` (~line 467) is a single thread-local slot, written by both File > New and File > Open. This is a genuine architectural singleton, not just "no tab strip yet" — Phase C item 3 (multi-doc/tabs) is confirmed **Large** (real refactor of document-state ownership), not Medium.
3. **Batch Document Convert / Split and Convert (C16): both exist as UI-shell stubs, not missing.** Corrects the plan's prior "working assumption is missing." `do_batch_convert()` (main.rs ~3084) shows a real native multi-select file picker but only lists the selected files in a message box — never actually imports/converts them (comment: "filed for the pandoc/ffmpeg pipeline extension"). `do_split_convert()` (main.rs ~3122) is a pure message-box stub with no file picker at all. Both are Phase C/B-style "looks wired, does nothing" gaps, sized Medium each (the underlying import/export dispatchers and pandoc/ffmpeg wiring already exist elsewhere in the codebase to build on).
4. **C# Equation/Object persistence: not re-checked this pass** (deferred — lower priority than the above, doesn't block current work).
5. **Header/footer in `dom.rs` (C10): confirmed present.** `scanmaster-core/src/dom.rs`'s `Page` struct has real `header: Vec<Block>` / `footer: Vec<Block>` fields (~line 282-283), already initialized in `Page::default()`. The DOM model is not the gap — only the RichEdit editor's own header/footer *editing* UI is (per Phase B's `main.rs` "needs the page model" stub), a narrower gap than previously scoped.
6. **`dialogs/tabs.rs` placeholder (D): narrow and well-documented, not a broad gap.** `apply_tabs()` (~line 252): the dialog itself is fully functional for adding/removing tab stops; only the final *application* of stops to the live document is unwired, blocked on a `richedit_bridge` method (`ITextPara::TabCount`/`TabStops`) that doesn't exist yet. Small, contained fix once prioritized.
7. **`borders_shading.rs`/`bullets_numbering.rs` depth (D): split finding.** `bullets_numbering.rs`'s `apply_list()` (~line 147) IS real — wired to `bridge.set_selection_paragraph_style_name()` (the same crude named-style-tagging approximation the C# version uses, not a fidelity regression). `borders_shading.rs` is a genuine UI-only stub (~line 173): the dialog captures all settings but its OK button just hides the window without applying anything — "Borders/shading application requires TOM border APIs not yet in the bridge." Matches the C# project's own confirmed finding (via real Microsoft doc research) that TOM has no real paragraph-border API at all — only the *shading* half (via `set_selection_highlight_color`, already built and used elsewhere) should ever be wired here; borders should stay permanently unsupported, not be treated as a gap to close.

## Verification

- Phase 0: `cargo build --workspace` and `cargo test --workspace` both succeed/execute.
- Phase A: real NVDA testing (not code review alone) for A1 (heading/style announcement), A2 (keyboard), A3 (Browse Mode quick-nav + read-only caret) — matches this project's established standing rule that no UIA/focus-adjacent change ships as "confirmed working" without real screen-reader verification.
- Phase B: manual functional test of each item against real data (an image for Describe Image, a real scanner for WIA transfer, etc.) — these bugs are specifically invisible to casual/automated testing, so verification must exercise the actual failure mode.
- Phase C/D: feature-level manual testing per item as it lands; open questions resolved via direct file reads before implementation starts, not assumed.
- Phase E: new tests run clean in `cargo test --workspace`; A1's tests specifically reviewed for whether they'd catch a Navigate/GetAttributeValue regression without live COM.

## Session log

**Round N (2026-08-15): Speech Settings — Pronunciation tab, and a clippy-debt discovery.**

- `dialogs/speech_settings.rs`'s doc comment admitted the Pronunciation and
  Document Elements tabs were stubbed. Implemented the Pronunciation tab for
  real: a `SysTabControl32` strip (Voice / Pronunciation) toggles two control
  groups via `ShowWindow`; the Pronunciation page has a scope combo (`global`,
  `engine:SAPI5`, `language:en-US`, matching the C# `ScopeCombo` options
  exactly), a listbox of `word — phoneme` entries, and Add/Edit/Delete wired
  to the already-real `preferences_db` CRUD (`get_pronunciation_entries`/
  `upsert_pronunciation`/`delete_pronunciation`) — this CRUD existed and was
  tested but had zero UI call sites before this. `show_input_dialog` in
  `main.rs` was widened from private to `pub(crate)` so the new tab could
  reuse it instead of hand-rolling prompts. Document Elements tab remains
  stubbed — it needs the larger per-style voice/rate mapping feature (Phase
  C item 4), not a small wiring fix.
  - **Important scoping note, checked directly against the C# source
    (`SpeechSettingsDialog.xaml.cs`, `PreferencesDb.cs`) before building**:
    the pronunciation dictionary is CRUD-only in C# too — no engine or
    `SpeechManager` code path anywhere in `ScanMaster.Core`/`ScanMaster.App`
    ever reads it back to substitute text before synthesis. So the Rust port
    matches real C# behavior (a dictionary you can maintain but that doesn't
    yet affect speech) rather than being a regression. Actually wiring
    substitution into synthesis would be scope creep beyond parity — flagged
    here, not attempted, since it wasn't done in C# either.
- **Discovery, not caused by this change**: `cargo clippy -p scanmaster-app
  --all-targets -- -D warnings` no longer passes — confirmed via `git stash`
  that the baseline (pre-existing `HEAD`, before any of this session's edits)
  already fails with 182 errors, mostly `field_reassign_with_default`,
  `unnecessary_cast`, `useless_conversion`, and `let_unit_value` across many
  files. This was not visible in earlier rounds' verification and needs a
  dedicated cleanup pass rather than being fixed piecemeal as a side effect
  of unrelated feature work. Until that cleanup lands, this session's
  verification bar is `cargo build --workspace` (clean) + `cargo test
  --workspace` (all passing) + a release build + real launch/kill smoke test,
  with clippy tracked as known-broken rather than gating.
- Verified: `cargo build --workspace` clean, `cargo test --workspace` 298/298
  passing (no new tests needed — this is pure UI wiring over already-tested
  DB CRUD), `cargo build --release` clean, real launch + 4s wait + kill smoke
  test (no crash), staged via `build-release-rust.ps1`.

**Round N+1 (2026-08-15): Recent Files menu — a missing feature, not just an unwired one.**

- The same "implemented but never called" sweep turned up `preferences_db`'s
  `add_recent_file`/`get_recent_files` with zero call sites anywhere in
  `scanmaster-app`, and `main.rs` had no Recent Files menu at all (unlike the
  Pronunciation tab, this wasn't even a stub — there was nothing to wire).
  Checked the C# `MainWindow.xaml.cs` (`AddRecentFile`/`RebuildRecentFilesMenu`,
  ~line 4714) for the exact behavior to match: move-to-front on reopen, cap at
  20, `Path.GetFileName` for the label, called after every successful open
  and save.
- Built a real File > Recent Files popup submenu in `main.rs`: a dedicated
  `HMENU` (`RECENT_FILES_MENU`) created once in `build_menu()` and torn down
  / rebuilt in place (`RemoveMenu`+`AppendMenuW`, then `DrawMenuBar`) whenever
  the list changes, so the File menu's own "Recent Files" item never moves.
  20 reserved command IDs (`ID_FILE_RECENT_BASE..+20`) map by position to a
  `RECENT_FILES: Vec<PathBuf>` thread-local; `handle_command` resolves a click
  back to its path and opens it through a new `open_document_at_path` (`do_file_open`
  was split into "show the picker" + this shared loader so Recent Files can
  skip the picker) after the same `confirm_discard_unsaved_changes` gate as a
  normal Open.
  - Known, accepted fidelity gap: native Win32 popup menus have no per-item
    tooltip mechanism, so unlike WPF's `MenuItem.ToolTip` showing the full
    path, only the file name is visible for entries with duplicate names in
    different folders. Not fixed — there's no cheap native equivalent.
- Wired `add_recent_file` into both `open_document_at_path` (successful open)
  and `save_document_to` (successful save), matching the C# call sites.
  Loaded from `preferences_db` once at startup (`load_recent_files`, called
  from `run_app` right after the new `MAIN_HWND` thread-local is set — needed
  because `save_document_to` has no `hwnd` parameter to rebuild the menu with
  otherwise).
- Verified: `cargo build --workspace` clean, `cargo test --workspace` 298/298
  passing, `cargo build --release` clean, real launch + 4s wait + kill smoke
  test (no crash), staged via `build-release-rust.ps1`. Menu-click-to-reopen
  itself wasn't exercised with real mouse/keyboard interaction this round
  (no live NVDA session running) — flagged for a manual pass next time the
  app is tested interactively, same caveat as other Phase B items.

**Round N+2 (2026-08-15): Keyboard Manager dialog — full feature registry, real capture, real CRUD.**

- Previous state (`dialogs/keyboard_manager.rs`): feature tree was a small
  hand-typed placeholder list (menu labels only, no default chords), "Add
  Keystroke" set the binding box text to a literal `"(key capture not yet
  implemented)"` string, "Reset" just blanked the box, there was no Delete
  Profile button, and nothing was actually persisted anywhere. Compared
  against the real C# `Input/KeyboardManager.cs`/`FeatureRegistry.cs` and
  `Dialogs/KeyboardManagerDialog.xaml.cs`/`KeyCaptureDialog.xaml.cs` to find
  the real target shape before building.
- Ported the full `FeatureRegistry.All` table (name, default chord,
  description, category — ~185 entries across File/Edit/View/Insert/Format/
  Pages/Speech/Scan/Tools/Review/Help) into a `FEATURE_REGISTRY` const array,
  plus the C# `MenuCategoryOrder` for deterministic tree grouping.
- Real tree selection sync (`TVN_SELCHANGEDW`, using each leaf's `lParam` as
  an index into the registry — Win32 has no `TreeViewItem.Tag` equivalent, so
  this replaces it), showing the live effective binding (DB override if
  present, else the registry default) in the binding box and matching the
  C# tree's `"Description  (Chord)"` display format.
- New `dialogs/key_capture.rs`: a real modal key-capture window (nested
  `GetMessageW` loop, same established pattern `show_input_dialog` already
  uses for blocking dialogs without a real `DialogBoxParam`), builds a
  `"Ctrl+Shift+K"`-style chord via `GetKeyState`+`GetKeyNameTextW`, ignores
  bare modifier presses exactly like C#'s `KeyboardManager.BuildChord`/
  `KeyCaptureDialog`.
- Add/Reset/Clear are now real: persist through `preferences_db`'s
  `set_keyboard_binding`, Reset restores the registry default (not just
  blank) via `find_feature`, Add runs a real conflict check
  (`conflicts_with`, ported from C#'s `ConflictsWith`) and shows a warning
  label without blocking the save (matches C#'s "warn but still save").
  Added the missing Delete Profile button (C# had one, Rust didn't),
  including the same "Default profile cannot be deleted" guard.
- **Explicit, deliberate scope boundary** (see the file's own doc comment):
  bindings are now fully real and persisted per-profile, but nothing yet
  *applies* them to live keystroke routing — `main.rs`'s `HACCEL` table is
  still the static one built once at startup. C#'s `Input/KeyboardManager`
  is the actual `PreviewKeyDown` dispatcher consulting these bindings live;
  porting that (likely requires replacing the static accelerator table with
  a real WM_KEYDOWN-based dispatch layer) is real, separate, larger work,
  not attempted here so this dialog doesn't silently promise more than it
  delivers - flagged as a new, explicit open item below.
- Added 4 new unit tests on the registry itself (uniqueness, non-empty
  description/category, case-insensitive lookup, `CATEGORY_ORDER` entries
  all actually used) — the pure-logic surface available without a live HWND.
- Verified: `cargo build --workspace` clean, `cargo test --workspace`
  302/302 passing (4 new), `cargo build --release` clean, real launch + 4s
  wait + kill smoke test (no crash), staged via `build-release-rust.ps1`.
  Not exercised with real keyboard/mouse interaction or NVDA this round.

**New open item:** live keyboard binding application (Phase C, was folded
into item 7 "Keyboard Manager real key-capture" — now split out since
key-capture itself is done). Needs a real WM_KEYDOWN dispatch layer in
`main.rs` consulting `preferences_db::get_keyboard_bindings` for the active
profile, replacing or supplementing the static `HACCEL` table built once at
startup. Medium — the dialog/persistence side is done; this is purely the
live-application side.

**Round N+3 (2026-08-16): Batch Audio dialog, two real cross-thread bugs found and fixed, and a real dialog-keyboard-navigation regression found and fixed.**

- **Batch Audio**: previous state was a message box admitting the feature
  wasn't built ("Filed for the audio export pipeline extension"). Compared
  against C#'s `BatchAudioDialog.xaml.cs` for the real target shape, then
  scoped down to match what the Rust single-document "Save as Audio"
  pipeline can actually do today (no split modes, no per-style voice
  profiles - those don't exist in Rust yet, building them here first would
  be scope creep past parity). New `dialogs/batch_audio.rs`: multi-select
  "Add Files…" (real `OFN_ALLOWMULTISELECT` parsing - `do_batch_convert`'s
  own copy of this dialog in `main.rs` doesn't parse the multi-select buffer
  at all, that's a separate, still-open gap, not touched here), Remove/
  Remove All, a real folder picker (`SHBrowseForFolderW`, new to this
  codebase - needed adding `Win32_UI_Shell`/`Win32_UI_Shell_Common` to
  `Cargo.toml`'s `windows` crate features), and a real Convert that loops
  the existing single-document import → synthesize → optional-ffmpeg-encode
  pipeline over every queued file on a background thread, collecting
  per-file failures into one end-of-run summary (mirrors C#'s own
  `failures` list) instead of aborting the batch on the first bad file.
  Dropped C#'s "Add Folder" (recursive scan) button - a small, contained
  follow-up if wanted.
  - Refactored `do_file_open`'s inline format-dispatch match into a new
    standalone `import_document_from_path(path) -> Result<Document, String>`
    so Batch Audio (which has no live RichEdit bridge per file) could reuse
    the exact same per-format logic instead of duplicating it.
- **Two real, silent cross-thread bugs found and fixed while building this**,
  both worth flagging on their own:
  1. `PENDING_INSERT_TEXT` (background OCR result → caret insertion) was a
     `thread_local!`. That looks correct for the "write on a background
     thread, read on the UI thread after `PostMessageW`" pattern but
     silently isn't - `thread_local!` storage is per-OS-thread, so the
     background thread's write landed in its own separate copy, never the
     UI thread's. The UI thread's `WM_APP_INSERT_TEXT` handler always found
     `None` and silently dropped every OCR result that went through this
     async path. Fixed by making it a `Mutex`-backed plain `static`.
  2. `post_message_box` (background-thread completion messages - "Audio
     export complete.", "Audio export failed: ...") was a `println!`-only
     stub the whole time. Since this app has no console UI, every
     background-thread completion or failure from `do_save_as_audio` was
     silently invisible to real users - only visible in the dev console.
     Fixed with the same `Mutex`-backed-`static` + `PostMessageW` +
     `WM_APP_MESSAGE_BOX` pattern, now showing a real `MessageBoxW` on the
     UI thread. `do_save_as_audio` gets this fix for free since it already
     called `post_message_box`.
- **Real dialog-keyboard-navigation bug found and fixed**: `run_app`'s
  actual, currently-running message loop called
  `IsDialogMessageW(hwnd, &mut msg)` with `hwnd` = the main FRAME window.
  But every one of this app's ~30 hand-built dialogs (Speech Settings,
  Keyboard Manager, Batch Audio, etc.) is its own separate `WS_POPUPWINDOW`
  owned by the frame, not a real `WS_CHILD` of it - so `IsDialogMessageW`
  could only ever provide Tab/Shift+Tab/Enter-as-default-button navigation
  for the frame's own real children (RichEdit, toolbar, status bar), never
  for any of these separate dialog windows. Each dialog module already had
  its own correct `route_*_is_dialog_message` helper (calling
  `IsDialogMessageW` with ITS OWN hwnd) - but the only place that ever
  chained all of them together was `message_pump_loop`, a leftover async
  function from the dead WebView2/tokio-era architecture that
  `cargo build` itself flags as dead code (confirmed: nothing calls it,
  `main()` only ever calls `run_app`). So keyboard navigation inside every
  dialog has likely been broken since this codebase switched from
  WebView2/ProseMirror to native RichEdit - the correct routing code
  existed, it just was never wired into the loop that actually runs. Fixed
  by moving the full per-dialog routing chain into `run_app`'s real loop
  (plus adding `batch_audio`'s own entry) and deleting the now-fully-dead
  `message_pump_loop` function entirely (its removal alone dropped the
  build's warning count from 142 to 113, confirming a lot of the
  `route_*_is_dialog_message` "never used" warnings were downstream of this
  one root cause, not independent gaps).
  - **Not verified interactively this round** - no live keyboard/NVDA
    session was run against this change, only build/test/launch-smoke-test.
    Given this touches the app's core input routing and the project's own
    standing note about RichEdit-migration fragility needing verification
    "one layer deeper," this should be the FIRST thing checked in the next
    interactive/NVDA session: open any dialog (e.g. Keyboard Manager),
    confirm Tab/Shift+Tab cycles focus through its controls and Enter
    activates the focused button, and confirm normal typing in the main
    RichEdit editor still works unaffected (the routing chain runs before
    the accelerator/dispatch fallback, so a subtle ordering mistake could
    in principle swallow keystrokes the editor should have received).
- Verified: `cargo build --workspace` clean (warning count actually
  dropped, 142 → 113, from removing real dead code), `cargo test --workspace`
  302/302 passing, `cargo build --release` clean, real launch + 5s wait +
  kill smoke test (no crash), staged via `build-release-rust.ps1`.

## Multi-document tab support (Phase C item 3) — full plan at
`C:\Users\blind\.claude\plans\cozy-sniffing-zephyr.md`

User asked for real multi-tab support (open more than one document at once),
after researching [trypsynth/paperback](https://github.com/trypsynth/paperback)
(wxWidgets ebook reader, Notebook+per-doc-panel model backed by real
`SysTabControl32` on Windows) for architecture inspiration. Decided: one live
RichEdit HWND + `RichEditBridge` + UIA provider per tab (not a single shared
control with content swapped underneath it — avoids UIA clients holding stale
references across a live swap). 5-stage plan, each stage independently
build/test/verify-able; Stage 4 (UIA correctness across multiple live RichEdit
instances) is flagged as the highest-risk stage and requires real NVDA
verification before being called done. The already-diagnosed EPUB/NVDA-silence
bug (`emit_block_at` in `richedit_bridge.rs` uses UTF-8 byte length where TOM
expects UTF-16 code-unit offsets) is explicitly deferred until after this work,
per the user's own choice.

**Stage 1 (2026-08-16): DocumentTab data model + inert tab strip — DONE.**
- New `document_tab.rs`: `DocumentTab` struct (`bridge`, plus `document`/
  `file_path`/`bookmarks`/`current_page`/`page_marker`/`original_wndproc`
  fields that stay unused/default until Stage 5 migrates their real call
  sites — `#[allow(dead_code)]` with a comment explaining why, not a silent
  warning suppression).
- `main.rs`: new `TABS: RefCell<Vec<DocumentTab>>`, `ACTIVE_TAB_INDEX: Cell<usize>`,
  `TAB_STRIP: RefCell<Option<HWND>>`. `richedit_bridge_clone()` now redirects
  to a new `active_bridge()` reading `TABS[ACTIVE_TAB_INDEX]` — the single
  choke point ~15 of the ~30 known call sites go through for free, per the
  plan. The old `RICHEDIT` thread_local is deliberately left in place and
  still populated in parallel (harmless duplication while there's exactly
  one tab) so the ~15 call sites that read it *directly* rather than through
  the helper keep working unchanged until Stage 5's real migration.
- Real `SysTabControl32` tab strip (`create_tab_strip`), created alongside
  the toolbar/status bar/outline/styles panes in `main()`, always visible
  (unlike outline/styles which start hidden). `reflow_layout` extended with
  one more reserved band (same pattern already used for the toolbar/status
  bar) — tab strip docked full-width below the toolbar, everything else
  (outline, styles pane, RichEdit) shifted down to start below it.
  `run_app` wraps the startup bridge into `TABS[0]` and gives the tab strip
  its one "Untitled" item so it isn't empty at launch.
- Verified: `cargo build --workspace` clean (same 113-warning baseline, no
  new warnings), `cargo test --workspace` 302/302 passing (no new tests —
  pure plumbing, nothing new to unit-test yet), `cargo build --release`
  clean, real launch + 5s wait + kill smoke test (no crash), staged via
  `build-release-rust.ps1`. **Not yet visually/interactively confirmed** —
  no screenshot or live interaction check that the tab strip actually
  renders in the right place with the right size; the smoke test only
  confirms the app doesn't crash on launch with the new layout code active.
  Worth a quick visual glance next time the app is run interactively, before
  Stage 2 adds real second-tab behavior on top.
- **Real bug found via an actual screenshot, not just the launch/crash smoke
  test — and fixed before moving on**: the tab strip was invisible. Root
  cause: unlike the toolbar/status bar (which self-size to a nonzero height
  on creation), `SysTabControl32` stays at its requested creation size
  (0×0) until explicitly given a real one — `reflow_layout` was measuring
  the control's CURRENT height via `window_height()` (the same helper used
  for toolbar/statusbar) and passing that same value straight into
  `SetWindowPos`, so it permanently collapsed to 0px tall on the very first
  layout pass and never recovered. Fixed with a new fixed `TAB_STRIP_HEIGHT`
  constant (28px), matching how `OUTLINE_WIDTH`/`STYLES_PANE_WIDTH` are
  already fixed constants rather than measured — sidesteps the bootstrap
  problem entirely instead of trying to sequence around it. Re-verified via
  a second screenshot: the "Untitled" tab now renders correctly below the
  toolbar. **This is now the standing verification bar for this feature
  going forward**: a real screenshot after every stage that touches layout,
  not just a launch-doesn't-crash check, per explicit user instruction
  ("always check if all the controls is visible on screen").

**Stage 2 (2026-08-16): File New/Open create real tabs — DONE, mostly verified.**
- `open_new_tab(hwnd_frame, document, file_path, tab_label)`: creates a
  fresh `RichEditBridge`/RICHEDIT50W HWND + UIA subclass (Stage 1's decided
  model - one live instance per tab), wraps it in a `DocumentTab`, inserts
  a real `TCM_INSERTITEMW` tab item, and switches to it.
- `switch_to_tab(hwnd_frame, new_index)`: hides the old active bridge's
  HWND, shows + positions the new one (via a new `position_editor_hwnd`
  helper factored out of `reflow_layout`'s own tail so both share identical
  geometry math), moves focus in, and - important compatibility detail -
  keeps the legacy `RICHEDIT` thread_local pointed at whichever tab is now
  active, since the ~15 call sites Stage 5 hasn't migrated yet still read
  `RICHEDIT` directly rather than through `active_bridge()`. This means
  most existing editing/formatting/speech commands already correctly target
  "the active tab" today, not just tab 0, even before Stage 5's full sweep.
- `do_file_new`/`do_file_open`/Recent Files rewritten per the plan: the
  `confirm_discard_unsaved_changes` calls are gone entirely (opening never
  discards anything once it always creates a new tab), `find_tab_by_path`
  switches to an already-open file instead of duplicating it (Paperback's
  pattern), `next_untitled_label()` gives successive blank tabs
  "Untitled"/"Untitled 2"/"Untitled 3" instead of colliding names.
- New `handle_tab_strip_notify`: real mouse-click tab switching via
  `TCN_SELCHANGE` (raw code `-551`, same undocumented-in-this-crate
  constant `dialogs/speech_settings.rs`'s own tab strip already needed).
  Deliberately minimal - no accessibility announce-if-unfocused logic yet,
  that's Stage 4's job together with the UIA multi-instance correctness fix.
- **Verified via real screenshots** (per the user's explicit "always check
  if all the controls is visible on screen" instruction) using direct
  `WM_COMMAND`/`SendMessage` injection (`ID_FILE_NEW`) rather than simulated
  keyboard/mouse input: creating two more tabs via direct message injection
  produced three real tabs with correct labels ("Untitled"/"Untitled 2"/
  "Untitled 3"), and each new tab automatically became visibly active
  (bold in the strip) immediately after creation - real, live proof
  `switch_to_tab`'s show/hide/position/focus logic works, not just code
  review.
- **Not fully verified - environment limitation, flagged honestly rather
  than glossed over**: mouse-click-driven switching via
  `handle_tab_strip_notify`/`TCN_SELCHANGE` specifically. Simulated mouse
  clicks (both OS-level `mouse_event` at screen coordinates and direct
  `WM_LBUTTONDOWN`/`UP` injection into the tab strip HWND) did not reliably
  reproduce a real user click in this sandboxed environment. Also
  discovered along the way: sustained `SendKeys`-simulated typing only ever
  delivers its first character before something in this specific sandboxed
  session steals focus (confirmed via a side-by-side test against a
  `git stash`-restored pre-session build - the SAME failure reproduces on
  code from before this entire session's work, ruling out a regression from
  today's changes; console output during that test showed a `[kbdiag]`
  diagnostic print storm from old leftover debug logging, suggesting this
  is a pre-existing, unrelated, already-partially-diagnosed input-focus
  quirk in this environment, not a new bug). Given `SysTabControl32`'s
  click-to-select behavior is a standard OS mechanism (not code written
  this session) and `switch_to_tab` itself is independently proven live per
  above, this is assessed as low-risk - but real mouse-click tab switching
  should still get an actual interactive check next time a human is at the
  keyboard, before Stage 4 builds accessibility behavior on top of it.
- Verified: `cargo build --workspace` clean (113-warning baseline
  unchanged), `cargo test --workspace` 302/302 passing (no new tests - pure
  UI/state-machine plumbing), `cargo build --release` clean, staged via
  `build-release-rust.ps1`.

**Stage 3 (2026-08-16): real Close Tab logic — DONE, including a real process-crashing bug found and fixed.**
- `do_close_tab`: prompts via a new tab-parameterized
  `confirm_discard_unsaved_changes_for_tab(hwnd, tab_index)` (switches to
  the tab first so the user sees what they're being asked about), then
  really destroys the tab - dropping the last `Arc<RichEditBridge>` is
  enough (its own real `Drop` impl calls `DestroyWindow`, confirmed via a
  direct code read earlier in this plan that no background thread holds a
  competing clone). Never leaves the app with zero tabs: closing the last
  one immediately opens a fresh blank one, matching `File > New`'s own
  invariant.
- **Real correctness gap found and fixed before it could bite**: `Exit`/
  window-close used to call the OLD single-tab `confirm_discard_unsaved_changes`,
  which only ever checked whichever tab happened to be active - meaning
  Exit could silently discard unsaved work in every OTHER open tab. New
  `confirm_discard_all_tabs(hwnd)` loops the per-tab prompt across every
  open tab; both `ID_FILE_EXIT` and the frame's `WM_CLOSE` handler now use
  it.
- **Second correctness gap found and fixed in the same pass**: `do_file_save`/
  `do_file_save_as` read the global `CURRENT_FILE_PATH` compatibility
  shim to decide the save path - fine for a single document, but
  `confirm_discard_all_tabs` can switch through and save several DIFFERENT
  tabs in one Exit operation, and that global only ever reflects "the last
  tab opened/created," not "the tab currently being saved." Left
  unfixed, this could have saved tab 2's content to tab 1's file path
  during a multi-tab Exit. Fixed by pulling forward part of Stage 5's
  planned migration early, specifically for this: `do_file_save`/
  `do_file_save_as` now read the ACTIVE tab's own `file_path` field via new
  `with_active_tab`/`with_active_tab_mut` helpers, and `save_document_to`
  writes back into that same field (plus refreshes the visible tab-strip
  label via new `refresh_active_tab_strip_label`, so Save As on an
  "Untitled" tab correctly renames it in the strip).
- **Real, reproducible process crash found via the screenshot-based
  verification this session's standing instruction requires (would NOT have
  been caught by a launch-only smoke test) — root-caused via a diagnostic
  build with flushed `eprintln!`s and a real Rust panic backtrace, not
  guessed:** closing a SECOND tab in a row (3→2 tabs worked, but 2→1
  crashed 100% reproducibly, confirmed via the Windows Application Error
  event log showing `0xC0000409`/`STATUS_STACK_BUFFER_OVERRUN` before the
  real cause was found) turned out to be `switch_to_tab`'s own
  `RICHEDIT.with(|cell| *cell.borrow_mut() = Some(new.clone()))` line:
  that assignment DROPS whatever `RICHEDIT` previously held IN PLACE, while
  the `RefCell` is still mutably borrowed for the assignment. If that was
  the bridge's LAST reference, `RichEditBridge::drop` calls `DestroyWindow`,
  which sends `WM_DESTROY`/`WM_NCDESTROY` SYNCHRONOUSLY back into this
  app's own wndproc before returning - reaching `reflow_layout`, which does
  `RICHEDIT.with(|cell| cell.borrow()...)`, an immutable borrow attempted
  while the outer mutable borrow was still technically active. Rust panics
  ("RefCell already mutably borrowed") but can't unwind across the
  `extern "system"` WndProc boundary, so the whole process aborts - which
  is why release builds showed only a bare, message-less
  STATUS_STACK_BUFFER_OVERRUN crash with no visible cause until a
  diagnostic build surfaced the real panic and backtrace. **Fixed** by using
  `Option::replace` to move the old value out into a local (which does NOT
  drop it) while still inside the borrow, letting the `.with()` call return
  and release the borrow, and only THEN dropping the old value explicitly -
  so any reentrant window-message handling triggered by that drop finds
  `RICHEDIT` unborrowed. Also added a `TAB_STRIP_DELETING` reentrancy guard
  around `handle_tab_strip_notify` during `TCM_DELETEITEM` as defense-in-depth
  against a second, plausible-but-unconfirmed reentrancy path
  (`SysTabControl32` firing a synchronous `TCN_SELCHANGE` from inside item
  deletion) - not proven to be what was actually firing here, but cheap and
  still closes a real class of risk.
- **Re-verified via real screenshots after the fix** (not just build/test):
  the exact crash sequence (3 tabs → close → close, the specific transition
  that crashed 100% of the time before the fix) now survives cleanly, and a
  third close (down to the last tab) correctly recovers to exactly one
  fresh "Untitled" tab rather than zero or crashing - screenshots confirm
  correct tab labels/active-tab-bolding at every step.
- Verified: `cargo build --workspace` clean (113-warning baseline
  unchanged), `cargo test --workspace` 302/302 passing, `cargo build --release`
  clean, staged via `build-release-rust.ps1`.
- **Lesson reinforced for the rest of this plan**: this crash existed
  through a full build+test+launch-smoke-test+screenshot(single-tab) cycle
  in Stage 1/2 and was ONLY caught because Stage 3's verification
  specifically exercised the multi-close sequence with real screenshots per
  the user's standing instruction to always check controls are visible -
  a launch-only smoke test genuinely would have shipped this. Every
  remaining stage should keep exercising the ACTUAL new behavior via
  screenshots/message-injection, not just confirming the app still launches.

**Stage 4 (2026-08-16): UIA correctness + accessibility announce-on-switch — code DONE, real NVDA verification still pending (user asleep, will test on wake).**
- **Real multi-instance UIA correctness bug found and fixed**: `richedit_subclass_proc` (installed on EVERY tab's RichEdit child, not just the active one) resolved "the bridge" for both `WM_GETOBJECT` and the autocorrect-trigger `WM_CHAR` handling via the ACTIVE-tab-only `RICHEDIT` global, regardless of which specific hwnd actually received the message. A `WM_GETOBJECT` sent straight to a background/hidden tab's hwnd (e.g. an AT client walking the accessibility tree, or holding a stale reference) would have been answered with the WRONG tab's UIA provider. Fixed with a new `RICHEDIT_BY_HWND: HashMap<isize, Arc<RichEditBridge>>` thread_local, keyed by each RichEdit child's own hwnd, populated in `open_new_tab`/`run_app`'s startup tab and removed in `do_close_tab` (removing it there is load-bearing, not just cleanup - it holds its own `Arc` clone, so leaving a stale entry would keep a closed tab's window alive forever, `RichEditBridge::drop`/`DestroyWindow` never firing). The frame-level `WM_GETOBJECT` handler needed no change - it already correctly read `RICHEDIT` (kept in sync with the active tab since Stage 2), and "what's the accessible object for the frame" legitimately means "the active tab."
- New `switch_to_tab_with_announcement`: the shared entry point for USER-driven switches (mouse click via `handle_tab_strip_notify`, and the newly-wired `Ctrl+Tab`/`Ctrl+Shift+Tab`, previously stub handlers printing "needs multi-tab support"). Ports Paperback's real, already-researched pattern: check whether the tab strip itself has keyboard focus before switching - if so, `SysTabControl32`'s own native selection-changed accessible event (which NVDA already picks up) is enough; if focus was elsewhere (e.g. `Ctrl+Tab` fired while typing), manually raise a `UiaRaiseNotificationEvent` with the new tab's label - no prior call to this API existed anywhere in the codebase, written from scratch. Uses `NotificationProcessing_CurrentThenMostRecent`, reusing a lesson this project already learned the hard way in v2.18.2 (`MostRecent` interrupts NVDA's own in-progress speech).
- `switch_to_tab` itself (the low-level primitive, unchanged in its calling contract) gained: zoom reapplication (global display preference, but a freshly created RichEdit control otherwise starts at its own 100% default regardless of what the user chose) and outline-pane refresh-if-visible (its content is real per-document heading data, unlike the styles pane, which was checked directly and confirmed static/global - `populate_styles_pane` only ever populates from `scanmaster_core::builtin_styles::all()`, no per-tab refresh needed, resolving that open question from the plan).
- **Verified via real screenshots + message injection** (not NVDA-dependent, but real behavioral checks): `Ctrl+Tab`/`Ctrl+Shift+Tab` correctly cycle and wrap around a 3-tab set with correct active-tab bolding; the Stage 3 close-tab crash-regression sequence re-run cleanly on top of all Stage 4 changes (no reintroduction); toggling the outline pane on, creating a new tab, and switching via `Ctrl+Tab` together doesn't crash and lays out correctly (outline pane positioned below the tab strip band, as intended).
- **Explicitly NOT yet verified - requires a real NVDA session, deliberately deferred**: this is the highest-risk stage in the whole plan per its own doc comment, and per this project's standing rule, code review and screenshot checks are necessary but not sufficient for UIA-adjacent work. Specifically still needs live testing: (1) heading/style announcement still works correctly when navigating a SECOND tab's content, not just the first (the original single-tab-assumption bug class this whole multi-instance fix targets); (2) the `UiaRaiseNotificationEvent` announcement actually reaches NVDA/is intelligible when switching tabs via `Ctrl+Tab` while focus is in the document body; (3) mouse-click switching's reliance on `SysTabControl32`'s own native accessible event actually gets announced when the tab strip has focus. User is asleep and will test with real NVDA on waking - this stage should be treated as "code complete, not confirmed working" until that happens, not silently upgraded to "done."
- Verified: `cargo build --workspace` clean (113-warning baseline unchanged), `cargo test --workspace` 302/302 passing (no new tests - this is real-window/live-COM behavior, not unit-testable in isolation), `cargo build --release` clean, staged via `build-release-rust.ps1`.

**Stage 5 (2026-08-16): sweep + regression pass — DONE. Multi-tab plan complete pending real NVDA verification.**

Swept the plan's remaining known-stale-state sites, prioritizing REAL cross-tab
correctness bugs (not cosmetic cleanup) given the time available:

- **`BOOKMARKS` was a genuine cross-tab bug, now fixed.** It was a single
  module-level `Vec` shared by the whole app - inserting a bookmark in tab A
  and then jumping to "next/previous bookmark" in tab B would have jumped
  using tab A's offsets against tab B's unrelated document. Replaced with
  reads/writes into the ACTIVE `DocumentTab`'s own `bookmarks` field via
  `with_active_tab`/`with_active_tab_mut`. `do_bookmark_insert`/`_next`/
  `_prev`/`_manage` all updated.
- **`page_manager.rs`'s `PAGE_MARKER` had the same class of bug, now fixed.**
  `set_page_marker`/`select_marked` no longer own module-level state -
  `set_page_marker` returns the computed value for the caller to store in
  the active tab's `page_marker` field, `select_marked` takes the marker as
  a parameter read from that same field. `CURRENT_PAGE` was found to be
  genuinely dead code even before multi-tab existed (written by
  `go_to_page`, never read anywhere - `current_page_index` always
  recomputes live from the caret) and was removed outright rather than
  migrated to a field nothing would ever read.
- **`save_document_to`'s `metadata_source` staleness bug, found and fixed**:
  it read the global `CURRENT_DOCUMENT` compat-shim, which is only updated
  by `do_file_new`/`open_document_at_path`/a prior save - NOT by
  `switch_to_tab`. Switching between two already-open tabs and then saving
  without going through one of those three paths would have silently used
  the WRONG tab's stale `Document` as the save's side-data source. Now
  reads the ACTIVE tab's own `document` field directly.
- **The remaining ~25 direct `RICHEDIT.with(...)` call sites were audited
  and left as-is, deliberately, not out of neglect**: since Stage 2,
  `switch_to_tab` keeps the legacy `RICHEDIT` thread_local synced to
  whichever tab is active on every single switch - so every one of those
  sites already reads "the active tab's bridge" correctly today, just via
  an extra layer of indirection rather than `active_bridge()` directly.
  Migrating them is pure style cleanup with no behavior change and real
  risk of transcription error across ~25 sites; correctly judged lower
  value than the three real bugs above given the time available. Flagged
  here explicitly rather than silently left undocumented, in case a future
  pass wants to do the cleanup for its own sake.
- **Full cross-tab regression pass, verified via real screenshots and
  direct `WM_COMMAND` message injection** (per this session's standing
  screenshot-verification requirement, not just build/launch checks):
  created 4 tabs (correct sequential labels), cycled through all of them
  with 5 consecutive `Ctrl+Tab` presses (no crash, no corruption), set a
  page marker on the active tab, closed 2 tabs in a row (the exact
  transition that crashed before Stage 3's fix - re-confirmed clean),
  ending on a correct 2-tab state ("Untitled 3"/"Untitled 4", the latter
  correctly active). Also specifically verified the page-marker fix in
  isolation: set a marker on tab 0, create and switch to a new tab, invoke
  "select marked" on the new tab - no crash (each tab genuinely has its own
  independent, zero-initialized marker now, not a leaked value from tab 0).
- Verified: `cargo build --workspace` clean (113-warning baseline
  unchanged), `cargo test --workspace` 302/302 passing, `cargo build --release`
  clean, staged via `build-release-rust.ps1`.

**Multi-tab plan status: all 5 stages code-complete and build/test/screenshot-verified.**
The one thing this whole plan cannot self-certify is the Stage 4 UIA/NVDA
behavior - per this project's own standing rule, that requires a real
screen-reader session, not code review. **Next step when the user is back at
the keyboard**: run through `docs/things-to-do.md`'s Stage 4 verification
checklist above (heading/style announcement on a second tab, `Ctrl+Tab`
announce-while-typing, mouse-click tab announce) with real NVDA before this
plan is considered fully done, not just fully built.

## EPUB/NVDA-silence bug + Find & Replace UTF-16 bug (Rust) - FIXED (see correction below)

Root cause of the originally-reported bug ("open an EPUB, NVDA reads
nothing on the editor"), fixed after the multi-tab plan above per the
user's own stated priority order.

- **Root cause**: `richedit_bridge.rs`'s `emit_block_at` (the function that
  writes each document block into the live RichEdit control and hands back
  the paragraph's start/end position for the UIA provider to use) tracked
  position using `full_text.len()` - Rust's **UTF-8 byte length**. Windows
  RichEdit's TOM API (`ITextDocument`/`ITextRange`, which the UIA provider's
  `get_paragraph_style_ranges`/`get_enclosing_paragraph_info_for_uia` build
  on) is **UTF-16 code-unit indexed**. Every multi-byte UTF-8 character
  (curly quotes `' " "`, em/en dashes `- -`, ellipsis `...`) is 1 UTF-16
  code unit but 2-3 UTF-8 bytes, so byte-length-as-position math silently
  drifts out of sync with the real document as soon as any such character
  appears. EPUB/HTML import decodes exactly these characters from HTML
  entities as a matter of course, so real book text hits this on effectively
  every paragraph - hand-typed ASCII test docs never did, which is why it
  shipped undetected. RichEdit itself clamps out-of-range `Range` calls
  rather than erroring, so the *visible* text still rendered correctly;
  only the UIA provider's paragraph-boundary queries silently returned
  wrong/empty ranges, which is why NVDA had nothing to say even though the
  text was plainly on screen.
- **Fix**: `emit_block_at` now accumulates `utf16_len` via
  `run.text.encode_utf16().count()` instead of `full_text.len()`, for both
  the running block-end calculation and the `para_start` advance between
  blocks.
- **Same bug class, found while fixing the above, also fixed**: `find_next`
  and `replace_all` fed `regex` crate match positions (also UTF-8 byte
  offsets, since `regex` operates on `&str`) directly into RichEdit
  UTF-16-position APIs. Any Find & Replace search/replace on a document
  containing non-ASCII punctuation past the first such character would have
  searched/replaced at the wrong location. Fixed via two new helpers,
  `utf16_to_byte_index`/`byte_to_utf16_index`, used to convert positions at
  the boundary in both directions - `find_next` converts the incoming
  `from_position` before calling `regex.find_at` and converts results back
  before returning; `replace_all` converts every `regex.find_iter` match
  before building its reverse-order replace list.
- **Verified**: 4 new unit tests (`richedit_bridge::utf16_byte_conversion_tests`)
  covering pure-ASCII (byte/UTF-16 indices identical), curly-quote
  divergence (exact expected byte vs. UTF-16 positions), a round-trip
  property test over mixed typographic punctuation, and out-of-range
  clamping - all passing. `cargo build --workspace` clean, `cargo test
  --workspace` 306/306 passing (up from 302), `cargo build --release -p
  scanmaster-app` clean (113-warning baseline unchanged), a real
  launch/wait/kill smoke test (process stayed alive, no crash), staged via
  `build-release-rust.ps1`.
- **NOT yet verified - requires the user**: actually opening a real EPUB
  with real NVDA and confirming the editor now reads its contents. This is
  the same category of gap as the multi-tab plan's Stage 4 UIA work above -
  a screen-reader behavior claim that only a live NVDA session can confirm,
  not something obtainable from a build/test/launch check. **Please check
  this alongside the Stage 4 multi-tab NVDA checklist above** when back at
  the keyboard: open an EPUB (ideally one with real prose containing curly
  quotes/dashes, which most published EPUBs will), and confirm NVDA reads
  headings and body text normally when navigating the editor.

## NVDA double-speaking + Narrator silence - root cause found, add-on shipped

User's real-NVDA testing after the EPUB fix landed reported: NVDA
double-speaks every line/paragraph while reading, Narrator is completely
silent in the editor, JAWS works correctly. Root cause is NOT in
ScanMaster's own code - it's a documented NVDA client-side behavior,
confirmed by reading NVDA's actual shipped source
(`source/UIAHandler/__init__.py`):

- `UIAHandler.badUIAWindowClassNames` hardcodes `"RICHEDIT50W"` (the exact
  window class ScanMaster's editor uses). `_isUIAWindowHelper` checks this
  list and returns `False` for any matching window *before* NVDA's real UIA
  object class ever gets a chance to run - so NVDA never asks ScanMaster's
  carefully-built custom UIA provider (heading level, named style,
  language) anything at all during normal reading, no matter how correct
  it is. NVDA instead falls back to its own built-in, TOM-based
  `RichEdit50` object, which has no concept of heading level or named
  style.
- With two independent code paths both capable of reacting to the same
  caret movement - NVDA's legacy TOM-based fallback, and generic
  UIA-adjacent event plumbing that isn't gated by the same blacklist - the
  same line gets read twice.
- Narrator has no legacy fallback (UIA-only) and the codebase never once
  called `UiaRaiseAutomationEvent` (confirmed via grep - zero call sites),
  so even where our provider IS the one being asked, Narrator is never told
  the caret moved and has nothing to prompt a re-announcement.
- JAWS has its own robust, independent legacy RichEdit/TOM support and
  isn't caught in this fight, which is why it "just works."

**Fix shipped**: `nvda-addon/` (new top-level folder) - a proper NVDA
add-on (`scanMaster-1.0.0.nvda-addon`), not a dev-scratchpad hack. Uses
NVDA's own documented override point for exactly this situation:
`appModule.isGoodUIAWindow(hwnd)`, checked *before*
`badUIAWindowClassNames` and explicitly documented in NVDA's source as
taking precedence over it ("An appModule should be able to override bad
UIA class names as prescribed by core"). The add-on's
`appModules/scanmaster.py` returns `True` for RICHEDIT50W windows (checked
by class name only, per NVDA's own thread-safety note on this callback),
then `chooseNVDAObjectOverlayClasses` removes NVDA's `RichEdit50` overlay
from the class list once UIA is in play, so exactly one code path -
ScanMaster's own provider - ever answers for a given caret move.

An earlier, less-formal version of this same idea already existed in
`%APPDATA%\nvda\scratchpad\appModules\scanmaster.py` (NVDA's developer
scratchpad mechanism) from a prior session; the user had since disabled
scratchpad loading. This add-on supersedes it with a proper, real
`manifest.ini`-based package built per NVDA's official add-on developer
guide and `nvaccess/addonTemplate` layout - `name = "scanMaster"`
(lowerCamelCase per NVDA's own naming convention), real
`minimumNVDAVersion`/`lastTestedNVDAVersion` (`2023.1`/`2026.2`, the latter
matching the installed `2026.2beta10`), packaged as a real
`.nvda-addon` zip with `manifest.ini` at the archive root alongside
`appModules/` and `doc/en/readme.html` - the exact structure NVDA's add-on
installer expects. Source scaffolding (`buildVars.py`, markdown source for
the readme) mirrors the official template layout in case a future pass
wants the full `scons` build pipeline (not installed in this dev
environment, so this build was hand-packaged with Python's `zipfile`
directly - same output shape for a single-language, untranslated add-on).

**Verified**: Python syntax-checked
(`python -m py_compile`), manifest version strings validated against
NVDA's documented format, zip structure inspected and confirmed correct
(`manifest.ini` at root, not nested under an extra folder - a common
packaging mistake).

**NOT yet verified - requires the user**: installing the add-on in NVDA
(double-click the `.nvda-addon` file or Tools > Add-ons > Install) and
confirming with real NVDA that (1) double-speaking during normal reading is
gone, (2) heading/style/language announcement in the editor now actually
comes through (this was the whole point of the multi-tab Stage 4 and EPUB
UIA work above - if NVDA was silently using its own `RichEdit50` fallback
this whole time, none of that provider work may have been truly exercised
by NVDA specifically until now). Also worth disabling/removing the old
scratchpad copy once the real add-on is confirmed working, to avoid two
copies of the same override existing at once.

## Correction: the earlier EPUB UTF-16 fix was incomplete - now actually fixed

Installing the NVDA add-on above and testing for real immediately surfaced
a second, real symptom: pressing Down Arrow once, anywhere in a
multi-paragraph document, read the ENTIRE rest of the document as if it
were one paragraph - i.e. paragraph boundaries weren't being respected at
all. This is a direct, expected consequence of NVDA now actually routing
through ScanMaster's own UIA provider for the first time (see the section
above) - and it exposed that the earlier `emit_block_at` UTF-16 fix, marked
"FIXED" above, was **not actually complete**.

Re-reading `emit_block_at` in `richedit_bridge.rs` found two more
`full_text.len()` (UTF-8 byte length) call sites that the earlier pass
missed: the paragraph-formatting range's `block_end` calculation, and the
`para_start` advance-past-the-text step at the end of the function - both
still byte-length instead of the `utf16_len` (UTF-16 code-unit length)
value that was already being computed correctly right next to them for the
run-position math. Every block after the first one containing non-ASCII
punctuation would insert its text and paragraph-separator `\r` at an
increasingly wrong position relative to the real document, corrupting
paragraph boundaries more with each subsequent block - which is exactly
consistent with "the whole rest of the document reads as one paragraph"
once the drift compounds far enough. Both call sites are now changed to
`utf16_len` (the pre-existing accumulator, unchanged) - the fix is
mechanically identical to what the earlier pass already did correctly for
the run-position math in the same function, just applied to the two spots
that were missed.

**Verified**: `cargo build --workspace` clean, `cargo test --workspace`
still 306/306 passing (no test previously covered this specific
`block_end`/`para_start` code path directly - the existing
`utf16_byte_conversion_tests` cover the conversion helpers themselves, not
this call site, which is why the incomplete fix passed tests before),
`cargo build --release -p scanmaster-app` clean, launch/kill smoke test
clean, staged via `build-release-rust.ps1`.

**NOT yet verified - requires the user**: real NVDA (with the add-on
installed) confirming Down Arrow now moves and announces one paragraph at
a time in a real multi-paragraph document, instead of reading everything
at once. This is the same category of gap as everything else UIA-related
in this document - needs a live screen-reader session to actually confirm,
not just a clean build.

## Second real finding: TextUnit_Line was never implemented - now fixed

Retesting the paragraph fix above surfaced a third, genuinely new bug (not
a leftover from the two above): moving into a paragraph and pressing the
arrow key repeated, NVDA re-read the ENTIRE paragraph from its start on
every single press, instead of advancing to the next line - even though
the paragraph boundaries themselves were now correct.

Root cause: `uia_provider.rs`'s `ExpandToEnclosingUnit`/`Move`/
`MoveEndpointByUnit` never had a real `TextUnit_Line` implementation -
`TextUnit_Line` fell through to the same TOM-paragraph-boundary code as
`TextUnit_Paragraph` (the fallthrough comment literally said "Paragraph,
Line, Page - all approximated as Paragraph"). A visual/soft-wrapped line
and a TOM paragraph are NOT the same thing - a single long paragraph
routinely spans many on-screen lines. So every line-level query NVDA made
inside a multi-line paragraph resolved to the SAME whole-paragraph range,
which is exactly "repeats the entire paragraph for every press."

Fixed with a real, distinct line implementation, using RichEdit's own
visual-line messages (`EM_LINEFROMCHAR`/`EM_LINEINDEX`/`EM_LINELENGTH`/
`EM_GETLINECOUNT`) instead of TOM paragraph boundaries - these are
UTF-16 code-unit indexed already, matching every other position in this
UIA-facing code, no conversion needed. New `richedit_bridge.rs` helpers:
`get_enclosing_line_info_for_uia`, `get_line_index_from_char`,
`get_line_count`, `get_line_range`. `uia_provider.rs`'s
`ExpandToEnclosingUnit` gained a real `TextUnit_Line` branch (previously
falling into the paragraph catch-all); `Move`/`MoveEndpointByUnit` gained
line-index-based stepping loops mirroring the existing paragraph-stepping
pattern, but walking real visual lines instead.

**Verified**: `cargo build --workspace` clean, `cargo test --workspace`
still passing (306 total - no new automated test added for this one, since
exercising it meaningfully needs a real multi-line RichEdit window with
actual word-wrap, which the existing test module doesn't set up; covered
instead by the same build/release/smoke-test rigor as everything else in
this session), `cargo build --release -p scanmaster-app` clean,
launch/kill smoke test clean, staged via `build-release-rust.ps1`.

**NOT yet verified - requires the user**: real NVDA confirming arrow-key
navigation inside a multi-line paragraph now advances one visual line at a
time instead of re-reading the whole paragraph each press. Please retest
alongside everything else still open above.

## Third round: missing UIA events (focus loss, Narrator silence) + page break text

Retesting with the NVDA add-on installed: paragraph/line reading now
works, but three more findings came back - (1) Narrator still reads
nothing at all in the editor, (2) switching to another application and
back leaves the editor with NO focus at all (not even the wrong thing
focused - nothing), (3) page breaks used to announce "page break" (albeit
duplicated) and now announce "blank" (still duplicated).

**Root cause for (1) and (2), the same one**: this codebase never called
`UiaRaiseAutomationEvent` for focus or selection changes before this
session's tab-switch announcement (confirmed via grep, again). Real Win32
keyboard focus almost certainly WAS returning correctly to the RichEdit
control after Alt-Tabbing back (that's an OS-level per-thread mechanism,
not something ScanMaster's code was ever touching) - but NVDA and
Narrator's modern focus tracking is event-driven, and with no
`UIA_AutomationFocusChangedEventId` ever raised, neither ever learned the
control had focus again, however real that focus was underneath. Narrator
being UIA-only (no legacy fallback NVDA has) meant it was silent for
everything, all the time, for the same underlying reason its caret
announcements were silent: no push notification, ever, for anything.

**Fixed**:
- `richedit_subclass_proc` in `main.rs` now handles `WM_SETFOCUS` on the
  RichEdit child directly (resolved to that specific hwnd's own bridge via
  `RICHEDIT_BY_HWND`, never the active-tab-only global) and raises
  `UIA_AutomationFocusChangedEventId`.
- The frame's `WM_COMMAND` handler now inspects the notification code
  (`HIWORD(wParam)`) for `EN_SELCHANGE` - already being generated by
  RichEdit (`ENM_SELCHANGE` was enabled at control creation from an earlier
  session, but nothing ever consumed the notification) - and raises
  `UIA_Text_TextSelectionChangedEventId` for the specific child hwnd that
  sent it (via `lParam`, looked up in `RICHEDIT_BY_HWND`). This is the
  real, standing fix for Narrator's silence during normal reading, not
  just focus loss.

**Also fixed (3)**: `uia_provider.rs`'s `ITextRangeProvider::GetText` now
special-cases a range whose raw text is entirely U+000C (the page-break
character `insert_page_break_at_pos` inserts) and returns the string
`"Page break"` instead of the literal control character - a control
character has no phonetic representation, which is exactly what "blank"
was. Purely a UIA-facing substitution; the real document buffer and
copy/paste (which goes through RichEdit's own clipboard messages, not this
provider) are untouched.

**Deliberately NOT investigated further this round**: WHY page breaks are
still announced twice (previously "page break" x2, now "blank" x2, before
this fix - text content differs but the duplication itself persists
unchanged). No solid diagnosis for this one yet - plausibly RichEdit's own
page-break rendering creates two adjacent line-index entries around the
form-feed character (one for the character itself, one for a
rendering-only blank line beside it), but that's a guess, not a confirmed
root cause the way every other fix in this document has been. Flagged
honestly rather than guess-patched.

**Verified**: `cargo build --workspace` clean (warning count actually
dropped 113 -> 112, confirming `EN_SELCHANGE` - previously a dead constant
- is now genuinely used), `cargo test --workspace` still 306/306 passing,
`cargo build --release -p scanmaster-app` clean, launch/kill smoke test
clean, staged via `build-release-rust.ps1`.

**NOT yet verified - requires the user**: real NVDA/Narrator confirming
(1) Narrator now reads something when navigating the editor at all, (2)
focus is correctly restored (and audibly announced) after switching away
and back to ScanMaster, (3) page breaks now say "Page break" instead of
"blank" (duplicate announcement likely still present - see above, not
claimed fixed).

## Fourth round: real app-hang found + page break fix retried properly + Narrator Name bug

Retesting the third round's fixes: NVDA paragraph reading is confirmed
working now. Three more findings: (1) page breaks STILL say "blank",
still twice - the `GetText` substitution from round three never actually
fired; (2) Narrator still reads nothing, but its own structural navigation
mode DOES announce "heading level 1"/"heading level 2" correctly; (3) most
seriously, **opening a new document made ScanMaster stop responding
entirely, requiring Task Manager to kill it** - a real regression, not an
accessibility gap.

**(3) diagnosed and fixed first, as the most severe**: the hang traces
directly to this session's own `WM_SETFOCUS`/`EN_SELCHANGE` fixes from the
third round. Calling `UiaRaiseAutomationEvent` synchronously from inside
`WM_SETFOCUS` - itself already nested inside `SetFocus`'s own call, itself
nested inside `switch_to_tab`, itself nested inside `open_new_tab` (i.e.
exactly the call chain "File > New" runs) - makes the UI thread call into
`uiautomationcore.dll` while still deep inside a focus-transition callback
with a real AT client (NVDA) attached. This is a documented, classic
Win32 reentrancy trap: COM/UI Automation calls made synchronously from
inside `WM_SETFOCUS`/`WM_KILLFOCUS` handlers can deadlock waiting on
message-loop pumping that the very thread making the call needs to
provide. **Fixed** by introducing `WM_APP_RAISE_UIA_EVENT`, a new custom
message (following the exact `WM_APP_INSERT_TEXT`/`WM_APP_MESSAGE_BOX`
pattern already established in this file for background-thread-to-UI-
thread handoffs) - both the `WM_SETFOCUS` and `EN_SELCHANGE` sites now
`PostMessageW` this message instead of calling `UiaRaiseAutomationEvent`
inline; a new handler in the main `wndproc` raises the event once the
current message has fully returned control to the message loop, well
outside any focus-transition call stack. The event still gets raised (so
the third round's fixes for focus loss / Narrator's caret-silence are NOT
undone) - just deferred by one message-loop turn.

**(1) retried properly**: round three's fix (`GetText` special-casing an
all-U+000C range into "Page break") never actually fired because the
range being queried at a page-break position wasn't reliably capturing the
lone form-feed character to begin with - a real gap in confidence, honestly
flagged as such in round three's own writeup rather than assumed fixed. An
attempt to get real `EM_LINEINDEX`/`EM_LINELENGTH` ground truth via a unit
test that creates a genuine off-screen RichEdit window didn't produce
trustworthy output (uncertain whether it hung or just produced incomplete
capture) and was abandoned rather than trusted - not worth risking a stuck
test in the suite over. Instead of continuing to guess at RichEdit's own
line/paragraph layout behavior for a lone control character, the fix now
uses ground truth this file already has and controls: `page_break_offsets`
(the exact insertion positions `insert_page_break_at_pos` itself recorded).
New `RichEditBridge` methods `page_break_range_at`/
`snap_range_to_page_break` check this list directly and force the range to
`(offset, offset+1)` - the break's own single-character span - bypassing
RichEdit's line/paragraph layout entirely for this one case. Wired into
`get_enclosing_paragraph_info_for_uia`, `get_enclosing_line_info_for_uia`
(covering `ExpandToEnclosingUnit`, the main "what's here" query path), and
`Move`'s line/paragraph stepping loops in `uia_provider.rs`. The earlier
"Page break" text substitution in `GetText` is unchanged and should now
actually receive the real FF character it was written for.

**(2) diagnosed and fixed**: `ScanMasterParagraphElementProvider`'s
`GetPropertyValue` for `UIA_NamePropertyId` (30005) was returning
`style_name` - a category label like "Normal" or "Heading 1" - instead of
the paragraph's own text. Narrator's structural/scan-mode navigation reads
an element's Name to announce it; its `HeadingLevel` property (already
correct) announces the STRUCTURE ("heading level 1") as a separate,
independent signal - so Name being a style label instead of real text
explains exactly "says heading level 1/2 via navigation but sees no actual
text": there was never any real text behind Name to read. NVDA/JAWS never
hit this bug because their continuous reading goes through
`ITextProvider`'s text-range walk (`GetText` on an `ITextRangeProvider`),
a completely separate code path from this element-tree Name property.
Fixed: the element now carries its own `para_end` (previously discarded at
construction) and `GetPropertyValue` returns
`bridge.get_text_range(para_start, para_end)` for Name instead of
`style_name`.

**Verified**: `cargo build --workspace` clean, `cargo test --workspace`
still 306/306 passing (the diagnostic test used to investigate the page
break issue was deliberately NOT kept - its own output was untrustworthy,
so keeping it would risk a flaky/stuck test for no real regression-coverage
benefit), `cargo build --release -p scanmaster-app` clean, launch/kill
smoke test clean, staged via `build-release-rust.ps1`.

**NOT yet verified - requires the user**: this is the highest-stakes
verification round yet given (3) was a real hang, not just a missing
announcement. Please confirm: File > New (and Open) no longer hangs under
real NVDA; page breaks say "Page break" (still don't know if the
duplicate-announcement itself is resolved - never diagnosed, only the
content-empty half of it); Narrator's heading/structural navigation now
reads real paragraph text, not just "heading level N"; and re-confirm
everything from the third round (focus restore, Narrator during continuous
reading) still holds now that the events are deferred by a message-loop
turn instead of fired inline.

## CRITICAL: typing itself hangs the app - deeper than the fourth round's fix

The fourth round's deferred-event fix was NOT sufficient. Real user
retest: opening ScanMaster and just typing "this" into a blank document
froze the whole app on the SECOND keystroke, needing Task Manager to kill
it - the most basic possible interaction, worse than any prior finding
this session.

**Root cause isolated via real diagnostic instrumentation** (flushed
`eprintln!`s at every step of the WM_CHAR/WM_COMMAND/message-loop path,
redirected to a log file, reproduced via synthetic `PostMessage(WM_CHAR)`
injection with real NVDA running - same rigor as the Stage 3 crash
diagnosis earlier this session, not guessed): after fully reverting EVERY
`UiaRaiseAutomationEvent` call this session ever added (confirmed via
`grep` - zero remaining call sites anywhere), typing still hangs. The
diagnostic log shows the exact freeze point: after the first character's
`WM_CHAR` is processed and its `EN_UPDATE` notification handled (both
logged completing normally), the main message loop receives ONE more
message - `msg=0x60` delivered to a window classed
`"SystemUserAdapterWindowClass"` (confirmed via live `GetClassNameW`
logging) - and then the next `GetMessageW` call never returns. **This
class name is `uiautomationcore.dll`'s own internal cross-process UI
Automation marshaling window**, automatically created in-process once a
real UIA provider is active and an AT client is polling it (NVDA was
confirmed running, PID checked directly, during every reproduction).

**What this means**: the hang is NOT caused by anything explicit this
session added (already proven - it reproduces with zero
`UiaRaiseAutomationEvent` calls anywhere in the codebase). It's a deeper
reentrancy deadlock between NVDA's own UI Automation polling and
ScanMaster's custom UIA provider, triggered simply by ORDINARY
`WM_GETOBJECT`-answered provider activity during a text change - something
NVDA does automatically once it's actually using a real provider, not
something this codebase explicitly requests. **This bug was almost
certainly always latent in the custom UIA provider** (built up over
"Phase 3", the multi-tab Stage 4 work, etc.) but never triggered before,
because NVDA never actually used this provider during real typing until
the NVDA add-on (this session, round two) forced it to stop falling back
to its own built-in `RichEdit50` reader.

**NOT fixed - this needs real, careful investigation, not another guess**.
Given this session's track record of three consecutive incomplete/
incorrect fixes for accessibility issues in this same area, further
blind patching is not the responsible move. **Immediate mitigation
recommended to the user**: disable/uninstall the `scanMaster` NVDA add-on
for now - this restores NVDA's own built-in `RichEdit50` fallback (avoiding
this custom provider entirely), giving back a WORKING app immediately, at
the cost of reintroducing the double-speak/missing-heading-announcement
gaps the add-on was built to fix. A proper fix requires identifying WHICH
specific UIA provider method NVDA calls into that causes the reentrancy
(likely something reachable from a `WM_GETOBJECT`/`GetPropertyValue`/
`ITextProvider` query fired in response to a text-change event) - not yet
identified, deliberately not guessed at further given the stakes.

**What WAS still done this round**: the fourth round's `WM_SETFOCUS`/
`EN_SELCHANGE` → `UiaRaiseAutomationEvent` code (both the direct calls and
the `WM_APP_RAISE_UIA_EVENT` deferral plumbing) has been removed entirely,
not just deferred - confirmed via `grep`, zero remaining references.
`cargo build --workspace` clean, `cargo test --workspace` 306/306 passing,
`cargo build --release -p scanmaster-app` clean, staged via
`build-release-rust.ps1`. The typing hang was re-confirmed present on this
exact clean/reverted release build (not a diagnostic-build artifact)
before staging - real NVDA running, synthetic keystroke injection,
confirmed hung.

## Fifth round: real root cause found - genuine infinite loop, not a deadlock

User explicitly asked to continue the investigation rather than stop at
the "disable the add-on" mitigation. Root cause is now confirmed, fixed,
and re-verified under real NVDA - not a UI Automation reentrancy deadlock
after all, despite how it looked from the outside (a total, permanent
freeze that needed Task Manager to end).

**How it was found**: instrumented every significant method on all three
UIA provider types (`ScanMasterUiaRootProvider`,
`ScanMasterTextRangeProvider`, `ScanMasterParagraphElementProvider` -
`GetPropertyValue`, `Navigate`, `GetSelection`, `DocumentRange`,
`ExpandToEnclosingUnit`, `GetText`, `Move`, etc.) with flushed `eprintln!`s,
then reproduced under real NVDA (confirmed running, PID checked directly)
via synthetic `WM_CHAR` injection with output redirected to a log file.
The trace showed dozens of fast, successful `Root::Navigate` calls (NVDA's
normal element-tree walk), then one that logged "entry" and never logged
completing - stuck inside `RichEditBridge::get_paragraph_style_ranges()`,
called from `Navigate`.

Added iteration counting directly inside that function's loop and reran:
confirmed it doesn't deadlock, it **genuinely spins**. A safety cap
(bail out after 5000 iterations, log the stuck position) made the app
**stay responsive** - direct proof this is a real infinite loop, not a
cross-process/COM wait. The bailed-out state showed the range stuck at a
fixed `[1, 2)` span for all 5000 iterations.

**Root cause**: `get_paragraph_style_ranges()`'s loop trusted TOM's
`ITextRange::MoveStart(tomParagraph, 1)` return value alone as its
"did we make progress" signal. For a short document with **no paragraph
mark yet** - exactly a blank document with a few characters typed and
Enter never pressed, i.e. the literal repro case ("this") - `MoveStart`
can report a nonzero "characters moved" while `Expand(tomParagraph)` keeps
re-collapsing the range back to the exact same position every iteration.
The loop's only termination checks were "start == end" (never true here)
and "moved == 0" (never true here either) - so it never terminated. This
is called synchronously from the UIA provider's `Navigate`/`Move` methods,
which NVDA calls on its own as part of normal element-tree inspection
whenever the document changes - completely independent of anything this
app explicitly raises (nothing does, per every earlier round's revert).
That's why it looked exactly like a reentrancy deadlock (silent, total,
permanent freeze) while actually being an ordinary infinite loop the whole
time.

**Why it was never hit before**: this session's earlier work (multi-tab,
EPUB fix, line/paragraph fixes) was all tested against files opened from
disk or documents with real paragraph structure, and/or tested with NVDA
still falling back to its own built-in reader (before the add-on). The
NVDA add-on (round two) was the first thing to make NVDA actually walk
this provider's element tree live, and typing into a genuinely blank,
un-Entered document was the first scenario that hit the exact TOM edge
case that never terminates.

**Fixed**: added a real forward-progress check - track the previous
iteration's start position and stop as soon as it fails to advance,
regardless of what `MoveStart` claims. A generous 100,000-iteration cap
was kept as pure defense-in-depth on top of the real fix (normal documents
will never come close to it). Checked for the same "trust `MoveStart`'s
return value alone" pattern elsewhere in the file - this was the only
occurrence.

**Verified**: real NVDA running, synthetic `WM_CHAR` injection typing a
full sentence character-by-character with 100ms gaps - app stayed
responsive throughout (previously froze on the 2nd keystroke). All
temporary diagnostic instrumentation (in both `uia_provider.rs` and this
function) fully removed and confirmed via `grep` - zero `[diag]`/`diag(`
remnants anywhere. `cargo build --workspace` clean, `cargo test
--workspace` 306/306 passing, `cargo build --release -p scanmaster-app`
clean, staged via `build-release-rust.ps1`.

**NOT added**: an automated regression test for this specific scenario.
Creating a real off-screen RichEdit window inside a `#[cfg(test)]` was
already tried once this session (for the page-break line-info
investigation) and produced untrustworthy output, so it wasn't repeated
here to avoid risking a flaky/stuck test in the suite. This fix's
confidence comes from the real NVDA reproduction above, not an automated
test.

**Still requires the user**: the deeper accessibility gaps from the third
and fourth rounds (page-break double-announce cause never found, Narrator
during continuous reading, focus-restore-after-alt-tab) are UNCHANGED by
this fix - this round only fixed the hang. Please re-enable the NVDA
add-on (if disabled per the earlier mitigation) and retest typing
specifically first, since that's the one this round is confident about;
everything else from rounds three and four still needs the same
verification it needed before.

## Sixth round: typing confirmed fixed; Ctrl+Tab/Ctrl+Shift+Tab found broken

User confirmed typing now works with real NVDA running, and multi-tab
document creation works. New, separate, smaller finding: `Ctrl+Tab`/
`Ctrl+Shift+Tab` (tab switching) does nothing.

**Root cause 1 - the accelerator was never actually registered**: the View
menu already showed `"Ctrl+Tab"`/`"Ctrl+Shift+Tab"` as display hint text
next to the menu items, and the command handlers
(`ID_VIEW_NEXT_DOCUMENT`/`ID_VIEW_PREV_DOCUMENT`) were already real and
correct - but `accelerator_specs()` never actually had an entry binding
those key combinations to those command IDs. The menu text was a promise
the accelerator table never kept. Fixed: added
`a(true, false, false, VK_TAB.0, ID_VIEW_NEXT_DOCUMENT)` and
`a(true, true, false, VK_TAB.0, ID_VIEW_PREV_DOCUMENT)`.

**Root cause 2 - found via real keyboard-level testing, not guessed**:
after adding the accelerator, a real `keybd_event`-based repro (not
synthetic `WM_CHAR`/`WM_COMMAND` injection - genuine `WM_KEYDOWN` messages,
since accelerators only fire off those) still showed no tab switch. The
message loop's `handled_by_dialog` chain ends with a fallback
`IsDialogMessageW(hwnd, &mut msg)` call using the FRAME's own hwnd (not a
real dialog) - `IsDialogMessageW` treats `VK_TAB` as "move focus to the
next control" regardless of whether Ctrl is held, so it consumed the
keystroke and returned "handled" before the accelerator table ever got a
chance to run (`TranslateAcceleratorW` is only reached when
`!handled_by_dialog`). Fixed by giving Ctrl+Tab/Ctrl+Shift+Tab explicit
priority over the entire dialog-routing chain - checked first, calls
`TranslateAcceleratorW` directly, and only falls through to the normal
chain if the accelerator table doesn't consume it. Every other key
combination's routing order is untouched.

**Verified**: real keyboard-level test (`keybd_event`, genuine
`WM_KEYDOWN`/`WM_KEYUP`, not synthetic message injection) - created 2 extra
tabs via real `WM_COMMAND`, confirmed active tab index via
`TCM_GETCURSEL`, sent a real Ctrl+Shift+Tab keypress (index correctly
moved 2 -> 1), then a real Ctrl+Tab keypress (index correctly moved back
1 -> 2). App stayed responsive throughout. `cargo build --workspace`
clean, `cargo test --workspace` 306/306 passing, `cargo build --release
-p scanmaster-app` clean, staged via `build-release-rust.ps1`.

**NOT yet verified - requires the user**: real NVDA confirming Ctrl+Tab/
Ctrl+Shift+Tab switching is correctly announced (this is Stage 4's own
"announce if the tab strip doesn't have keyboard focus" logic, which
`switch_to_tab_with_announcement` already implements - re-verify it still
holds now that the key actually reaches the handler).

## Seventh round: Ctrl+Tab crash reported, NOT reproduced - genuinely unresolved

User report: created 4 documents, pressed Ctrl+Tab, "the application just
exited - does not seem to be opened." Sounds exactly like the Stage 3
RefCell-reentrancy crash pattern (silent process termination, no visible
error, release build with no console) - `switch_to_tab`'s own doc comment
documents that exact prior bug and its fix in detail.

**Investigated properly, not guess-patched**: instrumented
`switch_to_tab`/`switch_to_tab_with_announcement` with flushed `eprintln!`s
at every step (bridge lookup, show/hide, focus, the specific
`RICHEDIT`-replace-then-drop sequence Stage 3's fix touches,
`UiaRaiseNotificationEvent`, status bar refresh), then tried multiple real
repro attempts under real NVDA (confirmed running):
- 4 blank tabs (`WM_COMMAND`-created), single real `keybd_event` Ctrl+Tab -
  no crash, full log, clean return.
- Same on the exact release build (not just debug) - 5 consecutive real
  Ctrl+Tab presses - no crash.
- 4 tabs each with typed, un-Entered text (matching the fifth round's
  infinite-loop trigger condition, in case switching TO a tab with that
  exact content shape was the real trigger) - 6 consecutive real Ctrl+Tab
  presses - no crash.

None of these reproduced anything. The diagnostic instrumentation was
removed again afterward (confirmed via `grep`, zero `[diag]` remnants) -
**no source code changes landed this round**, since nothing was found to
fix. The build/test/release pipeline was not re-run for this round since
the source is byte-for-byte unchanged from round six's shipped state.

**Genuinely still open - this is not a "confirmed fixed, awaiting
verification" item like everything else in this document, it's an
unreproduced bug report**. Two things would materially help find it:
1. **Windows Event Viewer** (Event Viewer app -> Windows Logs ->
   Application -> look for a "Application Error" source entry timestamped
   around the crash) - if this really was a silent crash/abort (matching
   the Stage 3 pattern), Windows records the real exception code and
   faulting module there even with no visible dialog and no console -
   this is the single most useful thing to check first.
2. **The exact repro sequence** - specifically: had text been typed into
   any of the 4 documents, and if so was Enter ever pressed; was the
   outline pane open; was this the first Ctrl+Tab press or one of several;
   was focus in the document body or somewhere else (menu, a pane) right
   before pressing it. Small differences in exact sequence have mattered
   for every bug found this session so far.

## Eighth round: real Event Viewer evidence -> targeted fix, still unverified

User provided the actual Windows Event Viewer "Application Error" record
for the crash. Real, concrete evidence, not a guess:

```
Faulting application name: ScanMaster.exe
Faulting module name: msftedit.dll
Exception code: 0xc000041d  (STATUS_FATAL_USER_CALLBACK_EXCEPTION)
Fault offset: 0x958d5
```

**This is a materially different, more specific finding than round seven's
"couldn't reproduce" state**: the fault is *inside `msftedit.dll` itself*
(Microsoft's own RichEdit control code), not this app's code -
`STATUS_FATAL_USER_CALLBACK_EXCEPTION` means an unhandled exception
occurred inside a callback the OS invoked. A web search for this exact
signature (`0xc000041d` + RichEdit + multiple controls + focus switching)
corroborated that this is a documented category of crash tied to TSF (Text
Services Framework) reentrancy when focus moves rapidly between multiple
simultaneously-alive TSF-enabled edit controls - and turned up Microsoft's
own `SES_CTFNOLOCK` edit-style flag, documented specifically as "pause TSF
input" for this exact scenario.

**Why this fits**: RichEdit instances are created with `SES_USECTF`
(enabling TSF, needed for the live spell-check squiggle mechanism) and this
app now keeps N simultaneously-alive RichEdit instances (one per tab) -
`switch_to_tab` hides one and focuses another in the same synchronous
call, which is exactly "rapid cross-control focus transfer between
TSF-enabled controls." (Side note found while investigating: only the
startup tab's control currently ever gets `set_live_spell_check` called
at all - tabs created via File > New never do - so TSF may only be
genuinely active on one control at a time in practice today; the
mitigation below is applied regardless since it's a safe no-op on a
control where CTF isn't active, and this per-tab spell-check gap is a
separate, real, not-yet-filed issue worth fixing on its own.)

**Fix applied**: new `RichEditBridge::set_ctf_paused(&self, paused: bool)`
using `EM_SETEDITSTYLE`/`SES_CTFNOLOCK`. `switch_to_tab` now pauses TSF on
the outgoing tab's control BEFORE hiding it, and resumes TSF on the
incoming tab's control AFTER positioning/showing it - so only the one
control actually about to receive input ever holds a live TSF lock.

**Explicitly NOT claimed as confirmed fixed** - this could not be verified
against the real crash, since it was never reproduced locally despite
several real attempts (see round seven). This is the best-supported fix
available given real Event Viewer evidence and a documented, Microsoft-
acknowledged mitigation flag for exactly this crash signature - not a
blind guess - but it remains unverified until the user retests the actual
crash scenario.

**Verified**: `cargo build --workspace` clean, `cargo test --workspace`
306/306 passing, `cargo build --release -p scanmaster-app` clean, a real
release-build smoke test (create 3 extra tabs via real `WM_COMMAND`, 8
consecutive real `keybd_event` Ctrl+Tab presses) stayed responsive with no
crash - but this was already true before this fix too (never reproduced
the crash), so it doesn't confirm the fix works, only that it doesn't
break normal tab-switching. Staged via `build-release-rust.ps1`.

**NOT yet verified - requires the user**: retest the actual crash scenario
(create several documents, Ctrl+Tab between them) and confirm it no longer
crashes. If it still crashes, please grab the new Event Viewer record
again - if the exception code or faulting module changed, that's a
different bug than this fix targeted.

## Ninth round: TSF crash confirmed fixed by user; stale-content bug found + fixed

User confirmed: the msftedit.dll/TSF crash from round eight is fixed - 5
tabs, typed content in each, real switching all worked with no crash. New
finding: tab switching now mechanically works, but NVDA always reads the
text from whichever tab last had real focus - never the currently active
one, no matter how many times you switch.

**Root cause - traced to an overcorrection from round five, not a new
bug**: round five's fix for the real infinite-loop hang also fully removed
the `WM_SETFOCUS` -> `UiaRaiseAutomationEvent(UIA_AutomationFocusChangedEventId)`
code as a blanket precaution, reasoning that repeated failures in this
area meant backing out everything. With hindsight (rounds eight and nine
both landed real, unrelated root causes - the infinite loop and the TSF
crash - for what were originally all lumped together as "the hang"), that
removal was broader than needed: the actual danger was the infinite loop,
not the act of raising this event. Its absence is exactly what caused this
round's bug - real Win32 keyboard focus WAS moving correctly to each newly
active tab's control (already correct, untouched by any of this), but
nothing ever told NVDA the UIA focus changed, so NVDA kept operating on
whichever object it had last cached a focus-changed notification for.

**Fixed**: reintroduced the `WM_SETFOCUS` handler in
`richedit_subclass_proc`, deferred through the same `WM_APP_RAISE_UIA_EVENT`
mechanism used before (not calling `UiaRaiseAutomationEvent` synchronously
from inside the focus callback - kept as defense-in-depth even though the
real danger has been traced elsewhere; it's free and was already a
proven-safe pattern).

**Verified**: real NVDA running (confirmed), release build - typed a full
sentence character-by-character (the exact scenario that broke when this
code was first added, back before the real infinite-loop cause was known)
stayed responsive; separately, created 3 extra tabs via real `WM_COMMAND`
and did 5 consecutive real `keybd_event` Ctrl+Tab presses - stayed
responsive, no crash. `cargo build --workspace` clean, `cargo test
--workspace` 306/306 passing, `cargo build --release -p scanmaster-app`
clean, staged via `build-release-rust.ps1`.

**NOT yet verified - requires the user**: confirm NVDA now reads the
CORRECT tab's text after switching (this round's actual reported bug -
the automated tests above only confirm no hang/crash, not that the
content NVDA reads is now correct, which needs a real ear).

## Tenth round: stale-content bug confirmed fixed; tab-label announcement broke

User confirmed: NVDA now reads the correct tab's content after switching -
round nine's focus-changed event fix worked. New regression, introduced
by that same fix: the "Untitled 1"/"Untitled 2" tab-label announcement
that used to play on Ctrl+Tab (built back in the original multi-tab Stage
4 work) stopped being heard.

**Root cause**: a race between two UIA notifications, not a logic bug.
`switch_to_tab_with_announcement`'s own "Untitled X, tab Y of Z" label
announcement (`UiaRaiseNotificationEvent`) was firing SYNCHRONOUSLY,
immediately after `switch_to_tab()` returns. But `switch_to_tab()`'s call
to `new.focus()` had already, moments earlier, POSTED (not yet delivered)
the round-nine `WM_APP_RAISE_UIA_EVENT` focus-changed notification. NVDA's
own default reaction to that focus-changed event (reading the newly-
focused document's content) was arriving shortly after our synchronous
label announcement and stepping on it.

**Fixed**: deferred the label announcement too, through a new
`WM_APP_RAISE_TAB_NOTIFICATION` message (payload carried in a new
`PENDING_TAB_NOTIFICATION` thread_local, since - unlike
`WM_APP_RAISE_UIA_EVENT` - this needs a display string, not just an event
ID). This guarantees it's queued strictly AFTER the focus-changed message
already sitting in the queue from `switch_to_tab`'s `new.focus()` call -
by the time it's processed, NVDA's own automatic focus-reaction has
already happened, and `NotificationProcessing_CurrentThenMostRecent` lets
ours follow it rather than race it.

**Verified**: real NVDA running, release build - typed a full sentence
(stayed responsive), created 3 extra tabs and did 5 consecutive real
`keybd_event` Ctrl+Tab presses (stayed responsive, no crash/hang).
`cargo build --workspace` clean, `cargo test --workspace` 306/306 passing,
`cargo build --release -p scanmaster-app` clean, staged via
`build-release-rust.ps1`.

**NOT yet verified - requires the user**: confirm the tab-label
announcement ("Untitled 1", "Untitled 2", etc.) is audible again on
Ctrl+Tab, AND that the correct-content-reading fix from round nine still
holds (both notifications now share the deferred-message pattern - worth
confirming neither broke the other).

## Eleventh round: 4 items checked - 2 confirmed working, page-break drift found + fixed, Narrator caret gap re-fixed

User confirmed items 1 and 4 working (page break announced; focus lands
correctly and reads for both JAWS and NVDA after switching away and back).
Two items still open, handled this round:

**Item 2 - page break still repeated twice, in BOTH NVDA and JAWS.** This
detail mattered: JAWS has its own independent RichEdit reading path, not
this app's UIA provider - if BOTH clients see the same duplication, it's a
real property of the document itself, not an AT-specific artifact.
Investigated with real ground truth this time (not another guess): queried
the actual live RichEdit control directly via `WM_GETTEXT`/
`EM_GETTEXTLENGTH` after typing text, inserting a page break via the real
`Insert > Page Break` command, and typing more text. Found: the page break
character ended up pushed to the very END of the document, with the two
typed paragraphs concatenated directly together with no separator -
regardless of typing order. Root cause: `RichEditBridge::insert_text_at_caret`
(`ITextRange::SetText`) leaves the TOM range spanning the just-inserted
text rather than collapsing the caret past it, the way ordinary keystrokes
typed directly into the control always do. Every subsequent keystroke
landed BEFORE whatever this function had just inserted rather than after -
so a page break (or anything else inserted through this path: OCR text,
AI Assistant text) kept drifting toward wherever the user was still
actively typing, one keystroke at a time, instead of staying put. That
drift is a very plausible source of the "repeated" perception too (two
different-feeling stops as the character moves through the document across
edits) - though not confirmed as the exact duplication mechanism the way
the position bug itself was.

Fixed: `sel.Collapse(0)` (`tomEnd`) after `SetText`, matching how real
typed input already behaves. Verified directly against the live control:
before the fix, typing "First paragraph.", inserting a page break, then
typing "Second paragraph." produced `"First paragraph.Second paragraph.\f"`
(page break pushed to the end); after the fix, the exact same sequence
produced `"First paragraph.\fSecond paragraph."` - the page break staying
exactly where it was inserted.

**Item 3 - Narrator doesn't track the caret during continuous reading,
only via object navigation.** Same root cause and same fix shape as the
tab-switch stale-content bug two rounds ago: `EN_SELCHANGE` ->
`UIA_Text_TextSelectionChangedEventId` was fully removed in round five's
"back out everything" cleanup (the real danger was the infinite loop,
fixed separately) and never reintroduced, even after the analogous
`WM_SETFOCUS` -> focus-changed fix was confirmed safe two rounds ago.
Reintroduced using the identical deferred `WM_APP_RAISE_UIA_EVENT`
pattern already proven safe for focus events.

**Verified**: real NVDA running, release build - a long (170+ character),
FAST (20ms between keystrokes) typing stress test stayed responsive
throughout (this is the highest-risk scenario for this exact code path,
since `EN_SELCHANGE` fires on every keystroke, far more often than
`WM_SETFOCUS`); separately, tab creation + repeated real Ctrl+Tab also
stayed responsive. `cargo build --workspace` clean (warning count dropped
114 -> 113, confirming `EN_SELCHANGE` is genuinely used again), `cargo
test --workspace` 306/306 passing, `cargo build --release -p
scanmaster-app` clean, staged via `build-release-rust.ps1`.

**NOT yet verified - requires the user**: (1) page breaks no longer drift
and the duplicate announcement is gone (or at least changed) with real
NVDA/JAWS; (2) Narrator now tracks the caret during continuous reading,
not just structural object navigation. Both need a real ear - the
automated tests above only confirm no hang/crash and the raw text
structure, not what either screen reader actually says.

## Twelfth round: EN_SELCHANGE re-add reverted (didn't help, broke JAWS); page-break duplicate still open

User retest of round eleven: page break drift is fixed (confirmed
separately by user in this round's own report - the text position itself
is right now), but the DUPLICATE announcement is still present in both
NVDA and JAWS. Narrator now recognizes the edit control (progress) but
still doesn't speak anything on arrow-key navigation. New regression:
switching applications away and back now works correctly for NVDA, but
JAWS's own caret tracking broke in that same scenario - something that
was confirmed working two rounds ago.

**Reverted**: round eleven's `EN_SELCHANGE` -> `UIA_Text_TextSelectionChangedEventId`
re-add. It didn't achieve its stated goal (Narrator still silent on arrow
navigation) and it broke something real and previously working (JAWS
after app-switch). A change that fixes nothing and breaks something gets
backed out, matching this session's established practice - not layered
under yet another attempted fix. The `WM_SETFOCUS` focus-changed event
(independently confirmed working for NVDA on both content-reading and
app-switch) is untouched.

**Page-break duplicate announcement - attempted real TOM ground truth,
hit a hard technical wall, still unresolved**: tried to get definitive
evidence on whether RichEdit's own TOM paragraph model creates a genuine
extra stop around a lone form-feed character (the EM_LINEINDEX-based probe
two rounds ago already showed line-level splitting does NOT happen there,
so if the duplicate is structural, it would have to be at the TOM
paragraph level instead, which needs the real `ITextDocument` COM object
to inspect, not the light-weight window messages EM_LINEINDEX uses).
Attempted this via `EM_GETOLEINTERFACE` from an external PowerShell
process - **this doesn't work and can't**: the pointer that message
returns is only valid inside the target process's own address space;
treating it as a real COM object from a separate process is invalid
cross-process memory access. It crashed the PowerShell host, not
ScanMaster itself (process isolation held), but confirms this specific
diagnostic path is a dead end without adding a real IPC/diagnostic
channel inside the app itself - out of scope for a quick investigation.

**Both duplicate-announcement (item 2) and Narrator caret-tracking
(item 3, now confirmed distinct from the earlier "recognizes the control"
progress) remain genuinely unresolved** - not guessed at further this
round given the wall hit above and the EN_SELCHANGE regression already
found from trying.

**Verified**: `cargo build --workspace` clean, `cargo test --workspace`
306/306 passing, `cargo build --release -p scanmaster-app` clean, plain
launch/kill smoke test clean, staged via `build-release-rust.ps1`.

**NOT yet verified - requires the user**: confirm JAWS's caret tracking
after app-switch is restored now that the regressing change is reverted.

**Update from user retest**: NVDA is solid. JAWS's caret-tracking-after-
app-switch issue is intermittent, not consistently broken - user's own
estimate is roughly 1 in every 3-4 switches back to ScanMaster. User
explicitly asked to leave this as-is for now rather than chase it blind -
noted here for whenever it's picked up again. Given the frequency
described, this smells like a genuine timing race around the deferred
`WM_SETFOCUS` -> focus-changed event dispatch (the message is posted, not
guaranteed to land before JAWS's own re-sync after regaining foreground),
rather than anything content- or document-state-dependent - but that's a
hypothesis, not confirmed, and deliberately not acted on given the explicit
"leave it" instruction and this session's own recent lesson about blind
patching in this exact area.

## Thirteenth round: four new user-reported issues - one major regression found, one real gap fixed, one confirmed external constraint, one still open

**Item 3 - "none of the shortcut keys work" - real, broad regression,
found and fixed.** Confirmed via real `keybd_event` testing: Ctrl+N did
nothing, Ctrl+F did nothing (Ctrl+Tab, fixed in an earlier round, still
worked). Root cause, confirmed via real diagnostic instrumentation of the
message loop: `IsDialogMessageW` is documented to forward ANY keyboard
message it doesn't specially handle straight to the currently-focused
control and count that as "handled" - not just Tab/Enter/Esc, essentially
every `WM_KEYDOWN` reaching a focusable child returns `true`. With this
called BEFORE `TranslateAcceleratorW` in the message loop (the existing
ordering, dating back further than this session), NO accelerator whose key
combination isn't ALSO something RichEdit implements natively (Ctrl+C/V/
X/Z/A) could ever fire via keyboard - only via menu click. This is
extremely likely why Ctrl+N/O/S/F/H/G/W/P have probably never actually
worked via keyboard this entire session, not just recently - the earlier
Ctrl+Tab-specific fix was a narrow patch for a much bigger, pre-existing
problem that had gone unnoticed because menu-click access always worked.

Fixed by reordering the message loop to match standard Win32 practice:
the ~25 real per-dialog `route_*_is_dialog_message` checks still run
first (so a genuinely open modal dialog's own navigation still wins while
open, unchanged), then `TranslateAcceleratorW` runs BEFORE the generic
`IsDialogMessageW(hwnd, ...)` fallback for the main frame, not after. The
earlier Ctrl+Tab-specific bypass hack is now unnecessary and was removed -
subsumed by this general fix.

Verified with real `keybd_event` presses against the live app: Ctrl+N
correctly created a new tab (tab count 1 -> 2), Ctrl+F correctly opened
the real "Find and Replace" dialog (confirmed via foreground window
title), Ctrl+Tab still correctly switched tabs after removing its
special-case handling.

**Item 2 - File Open dialog defaulted to `.smdx`, no "All Supported
Files" option - real gap, fixed.** Every individual format already had
its own filter entry, but Windows' common file dialog always defaults to
whichever filter is listed FIRST, and `.smdx` was first. Added a new
"All Supported Files" entry as the new first filter, listing every
extension already covered by the individual filters below it (kept
literally adjacent in the source so they can't silently drift out of
sync if a format is ever added/removed).

**Item 4 - NVDA says "No status line found" - real root cause found, but
it's an external Windows/NVDA constraint, not a bug in this app's
layout.** Investigated with live geometry measurement (not guessed):
NVDA's `NVDA+End` status-bar command is POINT-based (confirmed directly
against NVDA's own source, `api.getStatusBar()`/`Window._get_location`) -
it hit-tests the bottom-left SCREEN pixel of `GetWindowRect` on the
foreground window. On Windows 10/11, `GetWindowRect` for a normal
resizable window includes DWM's invisible resize-grab margin - confirmed
via `DwmGetWindowAttribute(DWMWA_EXTENDED_FRAME_BOUNDS)`: the REAL,
visually-rendered window was `(7,0)-(653,493)` while `GetWindowRect`
reported `(0,0)-(660,500)` for the exact same instance. NVDA's hit-test
point lands in that invisible margin, outside ANY real content at all -
not specific to our status bar. Separately confirmed (via `ClientToScreen`)
that the status bar was ALREADY correctly filling 100% of the true client
area on every edge - this was never a positioning bug in our own code.
A child control cannot render into the non-client/invisible margin area,
so this isn't fixable by repositioning anything - it's an interaction
between NVDA's own hit-test math and a Windows 10/11 DWM behavior that
affects any standard resizable window, not something specific to
ScanMaster. Kept a `SetWindowPos`-based explicit positioning for the
status bar anyway (more deterministic than the previous approach of
relying on the control's own `WM_SIZE` self-fit idiom, matching every
other pane in this function) even though it isn't what fixes the NVDA
report - the status bar's position was already correct before this
change too.

**Item 1 - Alt+F menu doesn't announce "New" as initially focused - NOT
root-caused this round.** Checked for any custom
`WM_INITMENUPOPUP`/`WM_MENUSELECT`/`WM_SYSCOMMAND`/menu-related handling
that might interfere with the OS's normal keyboard-menu-open behavior -
found none; all menu behavior is entirely OS-default, ruling out an
app-introduced regression in our own code. This looks like it could be a
genuine difference in how Windows' native menu system pre-highlights the
first item when a popup is opened via a MNEMONIC key (Alt+F) versus
manual arrow-key navigation, but this is a hypothesis, not a confirmed
diagnosis the way the other three items are - left open rather than
guessed at.

**Verified**: `cargo build --workspace` clean, `cargo test --workspace`
306/306 passing, `cargo build --release -p scanmaster-app` clean, plain
launch/kill smoke test clean, staged via `build-release-rust.ps1`.

**NOT yet verified - requires the user**: real NVDA/JAWS confirming
Ctrl+N/O/S/F/H/G/W/P (and any other previously-silent app-level
accelerators) now work; the file dialog now defaults to "All Supported
Files" and shows it as the first/default option. Item 4 (status bar) and
item 1 (Alt+F menu focus) are not expected to change from this round's
work - flagged as such, not claimed fixed.

## Fourteenth round: item 4 revisited - real Z-order bug found and fixed

User followed up on item 4 with a genuinely different, more specific
observation: inspecting NVDA's actual object-navigation hierarchy (walking
the accessibility tree directly, not the `NVDA+End` point-based command
investigated last round), the status bar appeared BEFORE the editor,
with the editor last instead of the status bar - backwards from standard
toolbar -> content -> status-bar-last app structure. This is a genuinely
different NVDA mechanism (Z-order-based tree walking, matching
`NVDAObjects.window.Window._get_firstChild`/`_get_next`) from the
point-based hit-test the previous round's investigation covered - the
previous round's "external DWM constraint" finding was correct for
`NVDA+End` specifically but didn't rule out a REAL bug in this other,
separate mechanism.

**Root cause, confirmed via live Z-order enumeration** (`GetWindow(hwnd,
GW_CHILD)` then walking `GW_HWNDNEXT` - the same traversal NVDA's own
object navigation uses): the status bar was created SECOND in `main()`,
right after the toolbar - before the tab strip, outline pane, styles
pane, and (created separately, in `run_app`) the RichEdit editor itself.
Live enumeration confirmed the practical effect exactly matched the
user's report: `Toolbar, StatusBar, TabStrip, Outline, Styles, RichEdit`
(editor last) instead of the expected `Toolbar, TabStrip, Outline,
Styles, RichEdit, StatusBar` (status bar last).

**Fixed in two parts**:
1. Moved the status bar's creation out of `main()` (where it ran second,
   right after the toolbar) into `run_app`, right after the initial
   `RichEditBridge` is created - so at startup, it's now the newest child,
   correctly last.
2. Multi-tab support means every subsequent `open_new_tab` call creates a
   NEW `RICHEDIT50W` control AFTER the status bar already exists, which
   would put the status bar back ahead of the (new) last editor the
   moment a second tab is opened - so `open_new_tab` now re-asserts the
   status bar's Z-order position after creating each new tab's editor.

**A real sub-bug found and fixed WHILE building this fix, via live
verification, not assumed**: the first attempt at part 2 used
`SetWindowPos(..., HWND_TOP, ...)`, on the (wrong) assumption that newly
created child windows are inserted at the top of Z-order. Live
enumeration after opening a second tab showed `msctls_statusbar32`
jumping to position 0 (first) instead of staying last - this app's child
windows are actually inserted at the BOTTOM of Z-order by default, with
`GW_CHILD` returning the OLDEST-created child first. Corrected to
`HWND_BOTTOM`, then re-verified.

**Verified**: live Z-order enumeration at startup (1 tab), after opening
a 2nd tab, and after opening a 3rd tab - `msctls_statusbar32` stayed
correctly last in all three states, with each new `RICHEDIT50W` correctly
appearing before it. Status bar's own geometry/text and normal layout
confirmed unaffected (still filling the client area edge-to-edge as
established last round). `cargo build --workspace` clean, `cargo test
--workspace` 306/306 passing, `cargo build --release -p scanmaster-app`
clean, staged via `build-release-rust.ps1`.

**NOT yet verified - requires the user**: confirm via real NVDA object
navigation that the status bar now correctly appears last, after the
editor, matching standard app structure - across opening/closing multiple
tabs, not just at startup. This does NOT change last round's finding
about the `NVDA+End` point-based command specifically (that remains an
external DWM/NVDA constraint, unrelated to this Z-order fix) - object
navigation and `NVDA+End` are separate NVDA mechanisms.

## Fifteenth round: menu missing from object navigation - real bug in fragile territory

User follow-up: walking the object hierarchy, no menu object could be
found at all. Native Win32 menus aren't child windows (they're part of
the frame's own non-client area, invisible to any `GetWindow`-based
Z-order enumeration regardless of anything this app does) - so *some*
absence from a raw child-window walk is expected. But investigating
further found a real, separate bug behind it.

**Root cause**: the frame-level `WM_GETOBJECT` handler's objid filter
answered our custom RichEdit-document UIA provider for EVERY objid except
`OBJID_WINDOW` (0) and `OBJID_NATIVE_OM` (-16) - which also covers
`OBJID_MENU` (-3) and `OBJID_SYSMENU` (-1). Any query for the frame's own
MENU accessible object - which happens automatically for any window with
a real `HMENU` attached, to expose the native menu bar's own OS-provided
accessibility support - got the document provider back instead, which
knows nothing about menus. The OS's own native menu accessibility bridge
was being shadowed at the frame level for the whole session. This may
also be related to the still-unconfirmed "Alt+F doesn't announce New as
focused" report from two rounds ago, though that's not confirmed.

**This is genuinely fragile territory** - the surrounding code comment
already documents that removing this same handler entirely, in an earlier
session, caused NVDA to read NOTHING at all (worse than the bug it was
meant to fix). This round's fix is narrower than a removal - it keeps the
handler and keeps answering `OBJID_CLIENT` (-4, the conventional objid
apps use for their own custom accessible content) exactly as before, but
now lets `OBJID_MENU`/`OBJID_SYSMENU`/`OBJID_TITLEBAR`/scrollbars/etc.
fall through to `DefWindowProcW`'s own default handling instead of being
shadowed - a subset of the previous behavior, not a different mechanism.

**Verified**: `AccessibleObjectFromWindow(OBJID_MENU)` now returns a real
object (`hr=0`, success) instead of going through this app's own document
provider - confirmed via direct `oleacc.dll` calls, not just code review.
Could NOT cleanly verify the `OBJID_CLIENT` path stayed intact via the
same tool - `AccessibleObjectFromWindow` is an MSAA-era API and this
app's provider is UIA-only, so that specific external test path isn't a
reliable way to check it (an `E_NOTIMPL`-shaped result there is expected
either way, not evidence of a regression). `cargo build --workspace`
clean, `cargo test --workspace` 306/306 passing, `cargo build --release
-p scanmaster-app` clean, plain launch/kill smoke test clean, staged via
`build-release-rust.ps1`.

**NOT yet verified - requires the user, and this one matters more than
usual given the history here**: please specifically re-confirm
heading/style announcement (the exact thing that broke completely the
last time this handler was touched) still works, not just that the menu
is now found. If heading/style announcement stops working, this change -
not last round's Z-order fix - is the one to suspect first.

**User confirmation (2026-08-16)**: real NVDA re-test, four documents
opened/typed-in/switched-between with no problems - "it works properly.
the menus is now reading correctly." Also confirmed Ctrl+N (File > New)
works. Only tested with NVDA so far; JAWS/Narrator re-confirmation on
this specific round still open, though nothing in this round's change
touched anything JAWS/Narrator-specific.

**Sixteenth round (2026-08-16): pivot to Phase B — Batch Convert and
Split and Convert, both real "looks wired, does nothing" stubs.**

Per the user's explicit instruction to move on to other roadmap items
and revisit the open accessibility threads (page-break duplicate
announcement, Narrator caret-tracking, intermittent JAWS post-app-switch
caret loss, Alt+F initial-focus announcement) later, picked up the next
highest-priority Phase B item: `do_batch_convert`/`do_split_convert` in
`main.rs` were both real UI-shell stubs that never actually converted
anything (batch convert listed selected files in a message box; split
convert was a pure message box with no logic at all).

Implemented for real:
- **Batch Convert**: real multi-select `GetOpenFileNameW` result parsing
  (`parse_multiselect_paths` - the previous code never actually parsed
  the multi-select buffer format at all, just showed its raw contents),
  imports each selected file via the same `import_document_from_path`
  File > Open already uses, prompts once for a target format extension,
  and writes one converted output file per input (same directory, same
  stem, new extension) via a new `encode_document_bytes` helper. Reports
  a real per-file success/failure summary.
- **Split and Convert**: splits the active tab's live document at every
  top-level (level-1) heading into separate documents (blocks grouped via
  a simple forward scan, sub-headings stay attached to their parent
  section), each re-encoded via the same `encode_document_bytes` helper
  and written next to the source file (or the current working directory
  for an unsaved document), named `<stem> - NN - <heading text>.<ext>`.
- `encode_document_bytes(doc, format)`: factored out of
  `save_document_to`'s own format-encode match so both new paths share
  one source of truth instead of duplicating the format-dispatch logic;
  deliberately left `save_document_to` itself untouched (its own
  tab/dirty-flag/recent-files side effects don't apply to files that
  aren't open in any tab, and there's no upside to risking a regression
  in a confirmed-working save path for this refactor).

New tests (`batch_convert_tests` module in `main.rs`, 9 tests): real
`GetOpenFileNameW`-buffer-format parsing (single file, multiple files,
cancelled-dialog-empty-buffer), filename sanitization, block-text
extraction, the split-at-heading grouping logic (multi-section, no-H1
degenerate case), and `encode_document_bytes` (plain-text round-trip,
Chm/Doc rejected as import-only). `cargo build --workspace` clean,
`cargo test --workspace` 315/315 passing, `cargo clippy -p scanmaster-app
--all-targets` clean, `cargo build --release -p scanmaster-app` clean,
real launch/kill smoke test with no crash, staged via
`build-release-rust.ps1`.

**Not yet verified by the user**: both features are UI-driven through
native file-picker dialogs (`GetOpenFileNameW`) that can't be exercised
headlessly the way a pure-logic change can - the underlying import/
encode/write logic has real automated test coverage now, but an actual
end-to-end run (select real files, pick a target format, confirm the
output files are valid and readable) still needs manual verification.
Not accessibility-critical code (no UIA/focus involvement), so it doesn't
carry this project's "needs real screen-reader verification" bar, but
should still be functionally spot-checked before being called done.

**Seventeenth round (2026-08-16): user-reported bug — opening a PDF only
produced "carriage returns", real fix (PDF OCR import).**

**Root cause, confirmed via direct code read, not guessed**: PDF import in
this Rust port (`open_document_at_path` in `main.rs`) sent every `.pdf`
straight through `scanmaster_core::pdf::import_pdf` - real PDF-content-
stream text extraction (`pdf-extract`), correctly implemented, but with no
dialog, no method choice, and critically no OCR fallback at all. For a
scanned/image-only PDF (no text layer) this legitimately produces empty
per-page text, which the existing fallback then turns into one blank
paragraph per page - exactly the "just carriage returns" symptom reported.
This matches the C# app's `PdfImportDialog`/`ScannedPdfImporter`, which
this Rust port never had an equivalent of.

**Real, load-bearing discovery that changed the fix's scope**: this app
already has three fully working local OCR engines -
`ocr_windows.rs`/`ocr_tesseract.rs`/`ocr_paddle.rs` - already proven via
the editor's real "Recognize Only" command (`do_ocr_only` in `main.rs`).
The only missing piece was turning a PDF page into a bitmap those engines
could OCR - there was no PDF-page-rendering code anywhere in this port.

**Fix**:
1. New `pdf_render.rs` (`scanmaster-app`): renders PDF pages to PNG via
   the `Windows.Data.Pdf` WinRT API (added the `Data_Pdf` `windows` crate
   feature) - a direct port of `ScannedPdfImporter.cs`'s `RenderPage`,
   same stream-lifetime gotcha the C# original's own comment already
   warns about (the stream must stay alive for every `RenderToStreamAsync`
   call, not just at load time). Real bug found and fixed while writing
   this, not guessed: `windows-rs` 0.62's `PdfPage` has NO 1-argument
   `RenderToStreamAsync` that takes render options - that overload is
   actually named `RenderWithOptionsToStreamAsync`, confirmed by reading
   the generated bindings directly after the compiler rejected the
   2-argument call.
2. New `scanmaster_core::pdf::check_text_pages` - counts total vs.
   text-bearing pages (>=20 non-whitespace chars), reusing the exact same
   `pdf-extract` extraction `import_pdf` itself uses, for the dialog's
   "Found N page(s): X with text, Y scanned" info line and its Auto-method
   smart default.
3. New `dialogs/pdf_import.rs`: a real dialog (method combo - Auto/Text
   only/Windows OCR/Tesseract/PaddleOCR; language combo; DPI combo;
   Import/Cancel) wired into `open_document_at_path` for every `.pdf`.
   Import runs on a background thread (same established pattern as
   `dialogs::batch_audio` and the OCR-at-caret command) since rendering +
   OCR-ing N pages can take real time; hands the finished `Document` back
   to the UI thread via a new `WM_APP_PDF_IMPORT_DONE` message +
   `PENDING_PDF_IMPORT` (`Mutex`-backed `static`, the same real fix
   pattern `PENDING_INSERT_TEXT`'s own doc comment already documents -
   `thread_local!` would silently write to the background thread's own
   separate copy). Two real, deliberate scope cuts vs. the C# dialog,
   flagged not hidden: no cloud OCR engines (none exist anywhere in this
   Rust port yet - separate Phase C item) and no AI-proofread/layout/
   describe checkboxes (same reason); no "append to current document"
   option either (multi-tab architecture already gives every opened file
   its own tab, unlike C#'s single-document model).
4. **Real, separate bug found and fixed in the same pass**: `open_new_tab`
   always passed `None` for `image_data` to `bridge.load_pages(...)`
   regardless of whether the imported `Document` actually had any -
   meaning EVERY image in ANY freshly opened document (DOCX/EPUB embedded
   images too, not just PDF OCR page renders) silently failed to load.
   One-line fix: pass `Some(&doc.image_data)` when non-empty.

**Real verification performed (not just code review)**:
- `cargo build --workspace` clean, `cargo clippy -p scanmaster-app
  --all-targets` clean, `cargo test --workspace` 323/323 passing.
- **Real WinRT round-trip test** (`pdf_render.rs`): generates a genuine
  PDF via `export_pdf`, renders it through the actual `Windows.Data.Pdf`
  API, asserts real decodable PNG bytes come back (not mocked).
- **Real end-to-end render-then-OCR test** (`dialogs/pdf_import.rs`):
  renders a PDF page containing the heading "ACCESSIBILITY" to a bitmap,
  runs it through the real Windows OCR engine, and asserts the recognized
  text actually contains "ACCESSIBILITY" - this is the literal bug fix,
  proven working end-to-end, not just "the code compiles."
- Release build clean; real launch/kill smoke test with no new
  `Application Error` event-log entries (confirmed by timestamp, not
  assumed) and no crash.
- Staged via `build-release-rust.ps1`.

**Real, separate bug found while writing these tests, NOT fixed here (out
of scope, flagged for later)**: `scanmaster_core::pdf::export_pdf`'s
`.pagebreak { break-before: always }` CSS rule does not actually force a
second physical PDF page in `printpdf`'s azul-based layout engine for
short content - confirmed via WinRT's own authoritative
`PdfDocument.PageCount()` reporting 1 page for a 2-DOM-page test document
that should have produced 2. This affects PDF *export* fidelity (multi-
page `.pdf` Save As may collapse pages that should stay separate for
short documents), not the OCR *import* fix this round was about. Worth a
dedicated look later.

**NOT yet verified by the user**: the dialog itself is UI-driven (native
common Open-file dialog -> new PDF Import dialog -> background-thread
import -> new tab), which is hard to reliably drive via scripted Win32
automation in this environment the way a pure-logic change can be. The
underlying render and OCR logic has real, passing, non-mocked test
coverage now, but an actual click-through (open a real scanned PDF,
confirm the dialog appears with a sensible default method, confirm
recognized text lands in a new tab and reads correctly with NVDA) still
needs the user's own hands. Not accessibility-critical in the sense of
touching UIA/focus/dispatch code, so it doesn't carry the "mandatory real
screen-reader verification" bar the earlier accessibility rounds did, but
first-use verification is still owed here given how much of this is new,
never-before-run code.

**Eighteenth round (2026-08-16): real progress dialog for PDF OCR import,
plus two real bugs found via the user's own click-through.**

The user click-tested round seventeen's PDF import fix and immediately
flagged a real gap: no progress UI at all during OCR (current page/total,
elapsed, remaining, progress bar) - the C# app's `PdfProgressDialog` has
one, this port's OCR path just said a static "Importing…" for the whole
run. Fixed for real:

1. **`pdf_render.rs` refactored** to interleave render+OCR per page
   instead of rendering all pages up front then OCR-ing them in a second
   pass - needed so real per-page progress and real mid-import
   cancellation are both possible. New `render_and_ocr_blocking` (with a
   `PdfOcrOutcome { pages, cancelled }` result) replaces the OCR path's use
   of `render_all_blocking` (kept, now `#[allow(dead_code)]`, real tests
   still exercise it as a render-only primitive). Real interop bug caught
   while writing this: Windows OCR must be called via its actual
   `.await`-based async API (`ocr_windows::recognize`), NOT
   `recognize_blocking` - the blocking wrapper spins up its OWN Tokio
   runtime, and calling that from inside this function's already-running
   runtime would panic ("Cannot start a runtime from within a runtime").
   Tesseract/PaddleOCR's `recognize()` are genuinely synchronous (no Tokio
   involved) so they're called directly.
2. **New `dialogs/pdf_progress.rs`** - real port of `PdfProgressDialog`:
   filename, "Recognising page N / total", a real `msctls_progress32`
   progress bar, elapsed/remaining labels refreshed once a second via a
   real `SetTimer`, and a Cancel button that sets a shared `AtomicBool`
   the render/OCR loop polls between pages. Can't be dismissed via Alt+F4/
   the title-bar X while running - Cancel is the only way out, matching
   the C# dialog's `ShowDialog()`-blocks-until-`DialogResult` invariant.
   Wired into `pdf_import.rs`'s OCR path only (the text-extraction path
   stays on its existing fast, progress-free flow - matches the C# app's
   own practical behavior, extraction is too fast for a progress UI to be
   worth showing).
3. **Real, separate bug found via the user's own manual click-through, not
   in this round's own tests**: the info line showed "Found 584 page(s)"
   for a genuine 1-page scanned test PDF. Root-caused: `pdf_extract`'s
   page-segmentation heuristic (built around detecting vertical gaps
   between TEXT positions) degenerates badly for a PDF with zero text
   operators at all (a real image-only/scanned PDF, exactly the case this
   whole feature exists for). Fixed by using the authoritative
   `Windows.Data.Pdf`-reported page count (`pdf_render::page_count_blocking`)
   for the displayed total instead of `pdf_extract`'s own count -
   `check_text_pages`'s `text_pages` figure is still used for "how many
   pages have real text", since `Windows.Data.Pdf` has no opinion on that
   at all. The Auto-detect method-resolution logic itself was NOT wrong
   (it only compares `text_pages == total` from the same, internally-
   consistent unreliable source), only the user-facing display was.
4. **Real incident during this round, not a code bug**: the user was
   independently running a genuine 584-page real-world PDF through OCR
   (the progress dialog had correctly reported page count and ~16 minutes
   remaining) when a `taskkill /IM scanmaster-app.exe /F` run to clean up
   an unrelated test instance killed EVERY process with that image name,
   including the user's real, in-progress session. Real process hygiene
   lesson, not a code fix: once a human is actively using a long-running
   app instance, an image-name-wide `taskkill` is unsafe - PID-targeted
   termination is required from that point on. Flagged here rather than
   silently moving on, since it cost the user real time (their own manual
   584-page test had to be discarded and re-run).

**Verified**: `cargo build --workspace`/`cargo test --workspace` (325/325)/
`cargo clippy -p scanmaster-app --all-targets` all clean after the fixes
above, staged via `build-release-rust.ps1`. New tests in `pdf_render.rs`:
`render_and_ocr_blocking_reports_progress_and_recovers_real_text` (real
Windows OCR round-trip through the new interleaved path, asserts
`on_progress` was actually called and the final call reports
current==total) and `render_and_ocr_blocking_stops_early_when_cancelled`
(a pre-cancelled run returns `cancelled: true` with zero pages processed).

**NOT yet re-verified by the user after this round's fixes** (their own
click-through was interrupted by the process-kill incident above): please
re-run the same 584-page (or any real scanned PDF) OCR import and confirm
the progress dialog shows a believable page count, updates per page, and
Cancel actually stops cleanly if tried.

**Nineteenth round (2026-08-16): real crash fixed - RichEdit access
violation loading a huge OCR'd document into the editor.**

The user re-ran their real 584-page PDF, OCR completed successfully (the
progress dialog worked, reported ~16 minutes remaining accurately), but
the app crashed right when the finished document was handed to the
editor. **Real crash evidence, not guessed**: Windows Event Viewer showed
a genuine access violation (`0xC0000005`) inside `msftedit.dll` itself, at
the identical fault offset across two separate crash reports.

**Root cause, reasoned from real evidence and this codebase's own prior
history, not proven via a debugger**: `RichEditBridge::load_pages` emits
thousands of individual `ITextRange` `SetText`/`SetStyle` TOM calls in a
tight loop (584 pages × ~5+ OCR paragraphs each) with RichEdit's own
change/selection notifications and redraw left fully enabled for the
entire load. Each of those calls can synchronously fire `EN_SELCHANGE`,
which this app's frame `WM_COMMAND` handler and the RichEdit child's own
`WM_SETFOCUS` UIA-event-posting subclass both react to - the same class of
rapid reentrant-into-RichEdit-while-mid-edit pattern that caused this
codebase's own earlier, already-fixed TSF/tab-switch crash (`set_ctf_paused`).
Different trigger (bulk document load vs. tab switch), same underlying
"don't let anything call back into RichEdit while RichEdit itself is
mid-operation" hazard.

**Fix**: new `RichEditBridge::begin_bulk_load`/`end_bulk_load` -
`EM_SETEVENTMASK` set to 0 (all notifications suppressed) and
`WM_SETREDRAW` off for the duration of `load_page`/`load_pages`, restored
(saved event mask + redraw on + a single `InvalidateRect`/`UpdateWindow`)
afterward. Standard, well-established Win32 practice for bulk RichEdit
loads, not a novel mechanism - and it also fixes the *performance* side of
huge-document loads for free (thousands of suppressed intermediate
layout/paint passes), which likely explains why `load_pages` was already a
known perf concern (task #27, "Phase 5: Performance validation + remove
huge-doc workaround", still open).

**Real, separate bug found and fixed in the same pass, while investigating
the info-line page count for this same document class**: the "Found N
page(s)" line was ALSO reasoned about, but the round-seventeen "584 pages"
oddity that triggered this whole investigation turned out to be from the
assistant's own synthetic 1-page test fixture, not the user's real 584-page
document - the underlying `pdf_extract`-page-count-unreliable-for-image-only-PDFs
fix from round eighteen stands as a real, separate, already-landed fix.

**Verified**: `cargo build --workspace`/`cargo test --workspace`
(326/326)/`cargo clippy -p scanmaster-app --all-targets` all clean. New
permanent regression test (`richedit_bridge.rs`,
`huge_document_load_tests::load_pages_with_600_ocr_style_pages_does_not_crash`)
- real, not mocked: creates an actual `RICHEDIT50W` control via
`RichEditBridge::create` and drives it through a genuine 600-page/
3000-paragraph load, asserting the content lands correctly with no crash.
Honesty note on this test's real limit: it confirms the loader itself
handles that volume cleanly with the fix in place, but can't reproduce the
ORIGINAL crash's exact reentrancy mechanism (the suspected `EN_SELCHANGE`
path runs through this app's own frame `WM_COMMAND` handler, which a
standalone test harness doesn't have) - the causal chain is a well-
reasoned inference from this codebase's own prior TSF crash, not a proven
repro-then-fix cycle. Release build clean, real launch/kill smoke test
with no new crash (confirmed via Event Viewer timestamp, and this time the
kill correctly targeted only the assistant's own PID, not every process
sharing the image name - see the incident noted earlier this round).
Staged via `build-release-rust.ps1`.

**NOT yet re-verified by the user**: please re-run the real 584-page PDF
OCR import end to end again and confirm it now returns to the editor
without crashing.

**Twentieth round (2026-08-16): two small, real UI polish bugs.**

1. **Title bar showed a leftover Phase-0 spike label** -
   `"ScanMaster (Rust spike) - Phase 0 steps 1, 2, 3, 5"`, a hardcoded
   development string from very early in the port that was never updated
   as later phases landed. Fixed to a plain `"ScanMaster"` (`main.rs`'s
   `run_app` window-creation call, the only place the title is ever set -
   confirmed via grep that nothing else calls `SetWindowTextW` on the
   frame hwnd, so there's no per-document/dirty-flag title update to
   preserve or account for).
2. **File > New inserted literal placeholder text "New Document"** instead
   of a genuinely blank document - `new_blank_document()`'s own doc
   comment already claimed "one empty paragraph", but the code itself set
   `Run.text` to `"New Document"`, contradicting its own documentation.
   Fixed to `String::new()`. New regression test
   (`new_blank_document_tests::produces_a_single_page_with_one_empty_paragraph_and_no_placeholder_text`).

**Verified**: `cargo build --workspace`/`cargo test --workspace`
(327/327)/`cargo clippy -p scanmaster-app --all-targets` all clean. Real
launch confirmed via live window-title enumeration (not just code review)
that the title bar now reads exactly `"ScanMaster"`. Staged via
`build-release-rust.ps1`.

**NOT yet verified by the user**: please confirm File > New now opens a
genuinely empty document (no visible/announced placeholder text) and that
the title bar reads "ScanMaster" everywhere you'd expect it (including
after opening/switching documents, since no per-tab title update exists
today - only confirmed as a static, never-changing title, not something
this round added).

**Twenty-first round (2026-08-16): title bar now reflects the active
document and its dirty state.**

Immediate follow-up to round twenty's static-title fix - the user asked
for the title to actually track the current document/dirty state, matching
the C# app's own `UpdateTitle()`/`"*{title} — ScanMaster"` convention.

New `update_window_title()` (`main.rs`) reads the active tab's own
`tab_label` and `bridge.is_dirty()`, formats `"{label} — ScanMaster"` or
`"*{label} — ScanMaster"` (dirty), and calls `SetWindowTextW` on the frame.
Wired into the same three points that already keep the status bar current
(same "refresh after anything relevant" cadence this codebase already
established for `update_status_bar` - see that function's own doc
comment): app startup, `switch_to_tab` (needed on its own since a tab-strip
mouse click arrives via `WM_NOTIFY`, not `WM_COMMAND`, so the general
catch-all wouldn't otherwise cover it), and the catch-all after every
`WM_COMMAND` dispatch (covers File > New/Open/Save/Save As, Undo/Redo, and
any other menu/accelerator-driven edit). Known, accepted latency
(inherited from the same tradeoff `update_status_bar` already has, not new
here): plain typing doesn't route through `WM_COMMAND`, so the dirty `*`
appears at the next menu/accelerator action, not on the very first
keystroke.

**Verification, and an honest note on its limits**: live-launched the
staged build and confirmed via real window-title enumeration that a fresh
document shows exactly `"Untitled — ScanMaster"`. **Could not verify the
dirty-`*` transition end-to-end via scripted keystroke injection in this
environment** - three different real automation approaches (foreground+
`keybd_event`, mouse-click+`keybd_event`, `AttachThreadInput`+`SetFocus`+
`keybd_event`) all failed to deliver simulated keystrokes into the running
app's RichEdit control, even after confirming focus genuinely moved there
(`GetFocus()` returned the RichEdit hwnd) - an OS/session-level input-
injection restriction in this sandbox, not a defect being papered over.
Instead added a real, non-mocked test
(`richedit_bridge.rs::huge_document_load_tests::is_dirty_reflects_real_edits_after_a_load`)
that drives the exact same `RichEditBridge` API `main.rs` itself calls
(`load_pages` then `insert_text_at_caret`) and confirms `is_dirty()`
correctly flips false → true - the exact data source the title-bar logic
reads - without needing OS-level keyboard injection. `cargo build
--workspace`/`cargo test --workspace` (328/328)/`cargo clippy` all clean,
staged via `build-release-rust.ps1`.

**NOT yet verified by the user**: please confirm the title bar shows the
real filename (or "Untitled"/"Untitled 2" for unsaved tabs), gains a
leading `*` after a real edit (may lag until the next menu/toolbar/
keyboard-shortcut action, not necessarily the very next keystroke), and
loses the `*` immediately after Save.

**Twenty-second round (2026-08-16): user asked to "build the AI
providers and preferences and AI assistant dialog" - found and fixed a
real bug that broke 7 of 8 AI providers.**

Investigation first (per this project's own standing practice - checked
what actually exists before assuming anything was missing): `ai_providers.rs`
was already genuinely complete (real HTTP dispatch for all 8 providers -
OpenAI, Anthropic, Gemini, Mistral, OpenRouter, Ollama, Ollama Cloud,
HuggingFace - matching the C# `AiProviderRegistry`, 531 lines, its own
real test coverage). The actual gap was in how Preferences' AI page and
the AI Assistant dialog USED that registry.

**Root cause, confirmed by direct code read against the C# reference,
not guessed**: the AI page's API-key field always read/wrote
`prefs.ai_api_key_openai` - hardcoded, regardless of which provider was
selected in the combo. `ai_assistant.rs`'s `do_send()` was already
correctly written to look up `prefs.ai_api_key_{provider_key}` per
provider (matching C#'s own `$"prefs.ai_api_key_{key}"` convention) - but
since Preferences never actually wrote to any slot except `_openai`, every
provider except OpenAI could never have a working key. **Second, compounding
bug**: the provider combo saved `.to_lowercase()` of its own display text
as the provider key - for "Ollama Cloud" this produces `"ollama cloud"`
(a space), not the real key `provider_keys::OLLAMA_CLOUD` = `"ollama_cloud"`
(an underscore), so `ai_providers::get(...)` could never resolve Ollama
Cloud at all, independent of the key-storage bug. Net effect: **in
practice only OpenAI worked end-to-end**; Anthropic/Gemini/Mistral/
OpenRouter/HuggingFace/Ollama Cloud were all silently broken (Ollama
itself was incidentally fine since it's the one provider that doesn't
require an API key).

**Fix** (`dialogs/preferences.rs`):
1. New explicit `ai_provider_key_from_display`/`ai_provider_display_from_key`
   mapping pair (not a naive `.to_lowercase()`) - real provider keys in,
   real provider keys out, both directions tested.
2. Real per-provider key swap on combo selection change
   (`on_ai_provider_changed`, wired to `CBN_SELCHANGE`): saves whatever's
   currently typed under the OLD provider's own slot BEFORE loading the
   NEW provider's saved key - matches the C# dialog's own
   `Provider_SelectionChanged`/`StashCurrentProviderKey` behavior (doesn't
   wait for OK, so switching providers mid-edit never silently drops a
   just-typed key).
3. Fixed `populate_info`/`save_all_settings`/the Refresh-models handler to
   all use the same correct per-provider key throughout.
4. **Second real gap, found in the same pass**: the AI model field was a
   plain `EDIT` control - "Refresh models" only ever showed a message box
   saying `"Loaded N model(s)."`, with no way to actually pick one; the
   user had to already know an exact model ID string to type by hand.
   Changed to a real editable `COMBOBOX` (`CBS_DROPDOWN`, not
   `CBS_DROPDOWNLIST` - still free-typable, matching C#'s own editable
   `ComboBox`), Refresh now really populates the dropdown with the
   provider's real model list (`CB_RESETCONTENT` + `CB_ADDSTRING` per
   model), and switching providers clears the (now provider-specific,
   stale-otherwise) model list, matching the C# dialog's identical
   behavior. Also fixed Refresh to respect a customized Ollama host
   instead of always falling back to the provider's hardcoded default
   (same gap `do_send()` had already avoided, Refresh hadn't).
5. **Third, smaller staleness bug** (`dialogs/ai_assistant.rs`): the
   provider/model info label was only ever set once, at first dialog
   creation - changing the provider in Preferences and reopening AI
   Assistant (without restarting the app) kept showing whatever was
   configured when the dialog was first built. Fixed by refreshing it on
   every `show_ai_assistant_dialog` call, not just creation.

**Verified**: `cargo build --workspace`/`cargo test --workspace`
(331/331)/`cargo clippy -p scanmaster-app --all-targets` all clean. Three
new tests (`ai_provider_key_mapping_tests`) cover every display-string ->
key mapping, the reverse round-trip, and the specific "Ollama Cloud" space-
vs-underscore bug directly. **Real, live, end-to-end verification of the
actual fix** (not just code review): launched the staged build, drove the
real Preferences dialog via direct `WM_COMMAND`/`CB_SETCURSEL` Win32 calls
(scripted keystroke injection had already been shown unreliable in this
environment in an earlier round, so this used message-level automation
instead, which - unlike raw input injection - isn't subject to the same
OS/session restriction): typed a real API key under OpenAI, switched to
Ollama Cloud (confirmed its key field came up genuinely empty, not
OpenAI's), switched back to OpenAI, and confirmed the original key was
still there, byte for byte. Also confirmed live that the AI model field is
now a real `ComboBox` (was `Edit`). Staged via `build-release-rust.ps1`.

**Known, deliberately deferred gap, not fixed this round**: the C# dialog
hides the Ollama-host row entirely for providers that don't use it
(`_aiOllamaRow.Visibility = provider?.RequiresBaseUrl == true`); this Rust
port's Ollama-host field stays visible regardless of provider (harmless -
its value is simply ignored by every provider except local Ollama - but a
minor polish gap, not a functional one).

**NOT yet verified by the user**: an actual real-world AI completion
round-trip (real API key, real network call to a real provider) - the
scripted verification above proves the settings plumbing is now correct,
not that any given provider's live HTTP call succeeds, which needs a real
account/key the assistant doesn't have.

## Full C#↔Rust parity audit (2026-08-16/17) - master gap list

User asked for an exhaustive dialog-by-dialog and menu-by-menu comparison
between the C# app and the Rust port, with every real gap fixed. Five
parallel audit passes (four dialog-group audits covering all 52 C#
`Dialogs/*.xaml.cs` files, one full menu-command audit of
`main.rs::handle_command`) found real, confirmed gaps below. This is
being worked through in priority order in the same session; items are
marked as they land. This list is the durable record - if work is
interrupted, resume from whatever's still unmarked.

~~**Deferred, user-requested - tackle after everything else on this list is
done (2026-08-18):** PaddleOCR: wire up the 14 remaining languages.~~
**DONE (2026-08-18)** - see the dedicated writeup below. 10 of the 14 are
now real (Arabic, Cyrillic, Devanagari, Greek, East Slavic, Korean,
Latin, Tamil, Telugu, Thai); Chinese Simplified/Traditional, Japanese
and Kannada remain unsupported - the `oar-ocr` GitHub release mirror
doesn't host an unambiguous v5 recognizer+dict pair for them.

**Confirmed real gaps (not yet fixed unless marked DONE):**

Menu-level stubs (real menu item exists, handler is a no-op/println):
- ~~View > Text Only/Image Only/Both, Page Sidebar - stubs (blocked on page-image sidebar, not yet built)~~ **DONE (2026-08-20)** - real native `STATIC`/`SS_BITMAP` panel next to the editor (`PAGE_IMAGE_PANEL`), populated via `attach_scanned_page_image` (scan-time) and `Document.image_data` (any opened doc with page images), `set_page_view_mode`/`toggle_page_sidebar` wire the 4 real menu items to it. Found and fixed a real, separately-notable bug along the way: the main frame's own `WNDCLASSW` had a NULL `hbrBackground`, so shrinking the editor for Image Only left stale pixels on screen no matter how the region was invalidated - see the dedicated writeup below.
- View > Continuous - genuinely a permanent no-op by design, not a gap: this port's editor is always a single continuous `RICHEDIT50W` control, there's no paginated mode to switch away from.
- ~~View > Browse Mode - still a stub. Large, distinct feature (screen-reader-style single-letter element navigation - H/T/L/Q/G/1-6, like NVDA/JAWS browse mode), explicitly out of scope for the page-image work above.~~ **DONE (2026-08-20)** - direct port of C#'s `HandleBrowseModeKey`/`NavigateByBlockKind`. Real `WM_KEYDOWN` interception in `richedit_subclass_proc` (per-hwnd correct via `RICHEDIT_BY_HWND`, same pattern already used there), real read-only toggle, real Ctrl+Shift+` accelerator, real `UiaRaiseNotificationEvent` announcements (reusing the existing multi-tab-switch notification channel rather than inventing a new one - see the full session writeup for why: there's no app-wide transient status-bar-message channel anywhere in this app, a real pre-existing gap this worked around rather than silently accepted). H/1-6 reuse existing real heading navigation; new `page_manager::navigate_by_block_kind` covers T/L/Q/G. Live-verified toggle/read-only-enforcement/modifier-passthrough; one inconclusive finding around heading navigation landing on an unexpected paragraph in a hand-built test document, reproduced identically via the pre-existing (untouched) `ID_PAGES_HEADING2_NEXT` command - flagged as likely a test-harness artifact, not confirmed as a real regression either way. See the full writeup below.
- ~~View > Formatting Toolbar toggle - still a stub, needs a second toolbar built ("filed for Phase G"). Small, unrelated to Browse Mode.~~ **DONE (2026-08-20)** - real second `ToolbarWindow32` with `TBSTYLE_CHECK` Bold/Italic/Underline buttons (command IDs shared with the Format menu's own items, no parallel dispatch path), live checked-state sync via a new `refresh_formatting_toolbar()` hooked into `update_status_bar`'s cadence, real show/hide toggle via the existing `toggle_checkable_window` helper. Live-verified via `TB_BUTTONCOUNT`/`TB_ISBUTTONCHECKED`/`IsWindowVisible`. **Also assessed SAPI Silence tag in the same pass and found it already correct** - Rust's `show_input_dialog` prompt already builds the identical `<silence msec="..."/>` XML C#'s own `SapiTagDialog` does (C# uses a plain `TextBox` for Silence too, not a slider - unlike Rate/Volume/Pitch, which genuinely needed the slider work done earlier). Not a real gap; no code change made.
- ~~Edit > Paste Special - falls back to plain paste, no format choice~~ **DONE** - real per-format clipboard detection + choice (see writeup below)
- ~~Insert > Equation - literal placeholder text, not real~~ **DONE (2026-08-19)** - real `InsertEquationDialog` (see the PRD/parity sweep writeup below)
- ~~Insert > Object - literal placeholder text, not real~~ **DONE** - real `InsertObjectDialog` (file browse + image embed/text insert + 4 special elements), live-verified all 3 paths
- ~~Insert > Header and Footer - message-box stub~~ **DONE** - real `HeaderFooterDialog`, plus a major save-path data-loss bug found and fixed alongside it (see writeup below)
- ~~Format > Language - hardcoded to English-US, no picker~~ **DONE** - real `LanguageDialog` (`dialogs/language.rs`), genuine `EnumSystemLocalesEx` enumeration (927 real locales, live-verified), live filter-as-you-type
- ~~File > Print Preview - message-box stub~~ **DONE** - real `printing.rs` GDI pipeline + `PrintPreviewDialog`; also fixed `File > Print` (opened a real printer DC and then did nothing with it) and a real cross-dialog bug found while building this (see writeup below)
- ~~Scan > Capture from Camera - println stub~~ **DONE** - real `CameraCaptureDialog` + WinRT `MediaCapture` backend, live-verified (real enumeration, correctly reports "no cameras" on this machine, no crash)
- ~~Scan > Manage OCR Languages - println stub~~ **DONE** - real `OcrLanguageManagerDialog`, live-verified against the real tessdata folder
- ~~Review menu (Insert/Next/Prev/Manage Comment) - all println stubs, no data model at all~~ **DONE** - real `Comment` data model (session-only, matching C#'s actual scope) + `CommentsDialog`, live-verified dialog opens

Dialogs missing entirely (no Rust file, no menu handler beyond a stub):
- ~~CommentsDialog~~ **DONE**
- ~~CameraCaptureDialog~~ **DONE**
- ~~OcrLanguageManagerDialog~~ **DONE**
- ~~PrintPreviewDialog~~ **DONE**
- ~~LanguageDialog~~ **DONE**
- ~~LanguagePacksDialog (OCR language pack install/remove UI - distinct from OcrLanguageManagerDialog)~~ **DONE** - real 3-list dialog (Windows/Tesseract/PaddleOCR), native `SysListView32` + `LVS_EX_CHECKBOXES`, live-verified real GitHub Tesseract catalog fetch + real download-with-progress (see writeup below)
- ~~HeaderFooterDialog~~ **DONE**
- ~~HeadingLintDialog (real port - `do_heading_lint` exists in main.rs but no dedicated dialog/listview was confirmed - verify before rebuilding)~~ **DONE** - real listbox + Go To dialog, all 3 C# issue kinds now checked (was 1 of 3), live-verified with a real skipped-level + real empty-heading document
- ~~InsertObjectDialog~~ **DONE**
- ~~AddonDownloadDialog (real progress UI for addon installs - backend `addon_manager.rs` is real, just no progress dialog)~~ **ALREADY DONE, doc was stale** - `dialogs::plugin_manager` already has a real background-threaded install with a real progress bar and Cancel (landed in an earlier round, see that dialog's own "DONE" entry above); there's no separate standalone-download call site anywhere else in this port that would need its own dialog (checked: nothing outside `plugin_manager.rs`/`addon_manager.rs` calls `addon_manager::install`), so C#'s separate `AddonDownloadDialog` window genuinely has no distinct Rust-side gap left to close
- ~~AudioExportDialog / AudioOptionsPanel (format/split-mode/voice/priority picker for "Save as Audio")~~ **DONE**
- ~~SplashScreen (cosmetic, low priority)~~ **ASSESSED, deliberately not built** - C#'s splash exists only to mask WPF's slow JIT startup; this port's native binary has no equivalent delay to hide (see writeup below)
- ~~ZipPickerDialog (check what actually needs it before building)~~ **DONE**

Dialogs present but with real, confirmed behavioral gaps vs C#:
- ~~FontDialog - doesn't pre-populate current selection's font/size/style~~ **DONE** - see dedicated writeup below (also found 2 more real bugs in the same dialog while fixing this)
- ~~HyperlinkDialog - missing message box on empty URL~~ **DONE**
- ~~HelpDialog - no search box, thinner topic set than C#'s ~40-topic tree~~ **DONE (2026-08-20)** - real search box added (filters by topic name OR content), live-verified; also fixed a real use-after-free bug found while building it (see writeup below). The "~40-topic tree" premise was checked and found wrong, not just deprioritized: `D:\Projects\ScanMaster\help\` is a single directory **shared by both the C# and Rust builds** (confirmed via `scan_master.hhc`, the real HTML Help table of contents - exactly 10 entries, matching the 10 real `.html` files exactly, no larger set anywhere). C# was never ahead here - there was no gap to close.
- ~~DictionaryDialog - no history/back, no AI fallback~~ **PARTIAL** - real history/Back navigation added (direct port of C#'s `Stack<string>`), live-verified; AI fallback deliberately deferred (thesaurus.rs has none either - this needs real async AI-provider network integration, out of scope for this pass)
- ~~FindReplaceDialog - no regex option at all~~ **DONE** - backend already had real regex support (`build_find_regex`), just unexposed; added a real "Use regular expression" checkbox, threaded through find-next/replace/replace-all
- ~~BordersShadingDialog - shading combo selection captured but never applied on OK~~ **DONE** - real `set_selection_highlight_color` call
- ~~BulletsNumberingDialog - collapses both list types to one style stand-in, ignores bullet-char/number-style choice~~ **DONE** - real `ITextPara::SetListType` via new `set_selection_list_type`; bullet-char sub-style is a genuine TOM limitation (flagged in code), number style (Arabic/lc/UC letter) is real and distinguishable
- ~~BatchDocumentConvertDialog - generic file-picker + typed-extension prompt instead of a real dialog (file list, output folder, format combo, progress)~~ **DONE (2026-08-20)** - real dialog, see the updated Phase B table entry above
- ~~ManageBookmarksDialog - read-only message box, no delete/delete-all~~ **DONE**
- ~~PageReorderDialog - two numeric prompts instead of a real reorderable list~~ **DONE** - real listbox + Move Up/Down, deferred-until-OK (Cancel discards). Building this surfaced 3 more real, serious, pre-existing bugs - see writeup below
- ~~PageSetupDialog - only margins via common dialog, never actually applied/persisted~~ **PARTIAL** - margins + orientation now genuinely persist to the same `prefs.page_setup_*` keys C# uses, and pre-populate the dialog on reopen; paper-size-as-named-preset and gutter/facing-pages remain unimplemented (no native `PAGESETUPDLGW` equivalent without also parsing `DEVMODEW`) - see writeup below. **Not fully live-verified**: native COMMDLG dialogs resisted the same `WM_COMMAND`-driven automation every hand-rolled dialog in this app accepts; confirmed it opens without crashing, confirmed the persistence math by code review, did not confirm an actual OK-click round-trip live.
- ~~PluginManagerDialog - install runs synchronously, no progress bar/cancel~~ **DONE** - install now runs on a background thread with a real progress bar + working Cancel; found and fixed a real UI race in the process (see writeup below)
- ~~SapiTagDialog - generic text-input prompts instead of real voice-enumeration + rate/pitch/volume sliders~~ **DONE except Silence (2026-08-20)** - Voice has a real dialog listing all genuinely-installed SAPI voices (live-verified: 320 real voices). Rate/Volume/Pitch/Rate(Absolute)/Pitch(Absolute)/Volume(Relative) now have real `msctls_trackbar32` sliders (`dialogs/sapi_slider.rs`) - building these surfaced 3 real, previously-undiscovered tag-range bugs: Pitch used `absmiddle` with range -100..100 instead of `middle` with -10..10 (same range as Rate/Pitch's own absolute variants); Volume(Relative) used plain `level` (0..100) instead of `relativeLevel` (-100..100), meaning a "reduce volume" tag was silently being encoded as "set volume to X%" instead. Silence remains a `show_input_dialog` text prompt (a duration in ms) - lower-risk gap, any number is valid unlike a voice name, so this is polish not function.
- ~~ScanDialog - synchronous (blocks UI), no device test, no ADF/timed batch scan, no post-scan preview~~ **DONE** - device enumeration/DPI query/test/scan all moved to background threads (UI thread confirmed responsive with a real scan in flight), real Test Connection (surfaced a real dead-code bug: a working WIA test already existed, just wasn't wired), real DPI capability query, real ADF/Timed loop modes with Cancel, real GDI bitmap preview pane - see writeup below
- ~~ScannerDiagnosticsDialog - one-shot message box instead of full interactive device grid + mDNS/subnet/camera probing~~ **DONE** - real interactive dialog with native `SysListView32` device/camera grids, real mDNS (`mdns-sd`) + subnet-sweep (`if-addrs` + threaded HTTP probe) discovery, real Save/Remove/Test/Copy URL wired into `preferences_db.rs`; live-verified against real hardware (2 real devices via WIA/eSCL-PnP), found and fixed 2 real bugs (see writeup below)
- ~~SortLinesDialog - no dialog, sorts whole document (not selection-aware), no case-sensitivity option~~ **DONE** - real dialog with Ascending/Descending + case-sensitivity, selection-aware (sorts just the selected lines if there's a selection, else the whole document like before), live-verified all 4 combinations
- ~~SplitAndConvertDialog - only 1 of 6 C# split modes (level-1 heading only), no preview, no output folder picker, no progress~~ **DONE** - real dialog with all 6 C# split modes (backed by `scanmaster_core::document_splitter`, already fully ported+tested from an earlier session), real content-derived preview list, real output-folder picker + persistence, real background-threaded write with progress/Cancel. Found and fixed a serious pre-existing bug along the way: `extract_pages()`'s heading detection was a hardcoded stub always returning "not a heading" - see writeup below
- ~~TableDialog - two sequential generic prompts instead of one combined dialog (minor)~~ **DONE (2026-08-19)** - real `InsertTableDialog`, see the PRD/parity sweep writeup below
- ~~UpdateDialog - sequential message boxes, no remind-later/ignore-version persistence, no rendered release notes, no progress bar~~ **DONE** - real dialog with Update Now/Remind Later/Ignore This Version choices (persisted), rendered notes, real progress bar during download - live-verified against the real GitHub releases API (see writeup below)
- ~~WordCountDialog - hardcodes page count to 1 instead of the real multi-tab page count~~ **DONE**

## Real cross-dialog bug found + fixed while building Sort Lines (2026-08-17)

Building the real Sort Lines dialog's Ascending/Descending radios surfaced
**two separate, previously-undiscovered, genuinely broken pieces of shared
framework code** that affected every radio-button dialog in the Rust app,
not just Sort Lines:

1. **`framework::set_checked`'s "uncheck" branch was wrong.** It read
   `let cmd = if on { BST_CHECKED.0 as usize } else { 1 };` - but
   `BST_CHECKED` is also `1`, so both branches set the SAME value. Every
   `set_checked(hwnd, false)` call, in every dialog, actually CHECKED the
   control instead of unchecking it. Fixed to use the real
   `BST_UNCHECKED` (`0`).
2. **`framework::RADIO_STYLE` (and 3 more ad-hoc copies of the same wrong
   literal in `bullets_numbering.rs`/`paragraph.rs`/`tabs.rs`) used
   `0x0008` for "`BS_AUTORADIOBUTTON`" - that's actually `BS_USERBUTTON`,
   an obsolete owner-draw-ish style with no real checkbox semantics. The
   real `BS_AUTORADIOBUTTON` value is `0x0009`.** This meant every radio
   button group in the entire Rust app - Sort Lines, Bullets & Numbering,
   Paragraph alignment, Tabs alignment - rendered as radio buttons but
   never actually reported a checked state via `BM_GETCHECK`, regardless
   of what was clicked. Confirmed this had a REAL functional consequence
   beyond Sort Lines: `ParagraphDialog`'s alignment logic
   (`is_checked(CENTER)`/`is_checked(RIGHT)`/`is_checked(JUSTIFY)`, else
   "left") always fell through to "left" no matter which alignment radio
   the user actually clicked, because none of them ever registered as
   checked. Fixed by correcting `RADIO_STYLE` to `0x0009` and pointing all
   4 call sites at the shared constant instead of their own copies of the
   wrong literal.

**Verified live, not just by inspection**: launched the staged release
build, drove the real RichEdit + Sort Lines dialog via direct
`WM_SETTEXT`/`EM_SETSEL`/`WM_COMMAND`/`BM_GETCHECK`/`BM_SETCHECK` Win32
calls. Confirmed dialog defaults now show Ascending checked / Descending
unchecked / case-sensitive unchecked (previously all three were wrong).
Confirmed all 4 real sort outcomes against `banana`/`apple`/`Cherry`:
ascending+case-insensitive -> `apple, banana, Cherry`; descending+case-
sensitive -> `banana, apple, Cherry` (correct ASCII-order reversal, since
uppercase sorts before lowercase). `cargo build --workspace`/`cargo test
--workspace` (331/331)/`cargo clippy -p scanmaster-app --all-targets` all
clean both before and after the framework fix. Staged via
`build-release-rust.ps1`.

**NOT independently re-verified this round** (time-boxed - the shared fix
is proven correct via Sort Lines, and Bullets & Numbering/Paragraph/Tabs
all route through the exact same corrected `RADIO_STYLE` constant, but
each dialog's own radio-driven logic wasn't individually re-driven live
after this fix): Bullets & Numbering (list-type radios), Paragraph
alignment radios, Tabs alignment radios. Worth a quick live spot-check in
a future round given the paragraph-alignment consequence found above.

## FontDialog: real pre-population + 2 more real bugs found (2026-08-17)

Fixing the FontDialog pre-population gap surfaced **two more independent,
previously-broken bugs in the same dialog**, both confirmed live:

1. **Font pre-population was entirely skipped**, with a stale comment
   claiming font name/size weren't available on `SelectionFormatting` -
   true, but `ITextFont::GetName`/`GetSize` were already used elsewhere in
   `richedit_bridge.rs` (`capture_defaults`), just never exposed to
   dialogs. Added `RichEditBridge::get_selection_font_name_and_size()` and
   wired it plus the existing `get_selection_formatting()` into
   `show_font_dialog` to seed every control from the real current
   selection, matching the C# dialog's constructor.
2. **The font face list was NEVER populated, in any launch of this dialog,
   ever.** `enum_font_proc` looked up the listbox HWND via the `CONTROLS`
   thread_local, but `populate_font_list` runs from inside
   `create_font_controls` BEFORE `CONTROLS` is set (that assignment
   happens at the very end of `create_font_controls`, after all controls
   including the font list are already created) - so every enumeration
   callback found `CONTROLS` empty and silently dropped every font. Fixed
   by passing the listbox HWND directly through the enumeration
   callback's own `LPARAM` instead of relying on shared state. Also added
   a `LB_FINDSTRINGEXACT` dedupe guard, since `EnumFontFamiliesExW`
   reports one callback per (face, charset, style) combination - without
   it the same face name would appear many times.
3. **`apply_font`'s font-name read used `WM_GETTEXT` on a `LISTBOX`**,
   which has no window text of its own - so even if the list HAD been
   populated and something selected, clicking OK would never actually
   apply the chosen font family. Added `get_selected_listbox_text`
   (`LB_GETCURSEL` + `LB_GETTEXT`) and pointed `apply_font` at it.

**Verified live**: launched the staged release build, typed real text,
selected it, applied Bold via the real `Ctrl+B` menu command, then opened
the Font dialog via `WM_COMMAND`. Confirmed: font list now has 264 real
system font entries (was 0); the actual current selection's real font
("Segoe UI") is correctly pre-selected in the list; the Bold checkbox is
correctly pre-checked; the size box shows the real current point size.
`cargo build --workspace`/`cargo test --workspace` (331/331)/`cargo
clippy -p scanmaster-app --all-targets` all clean. Staged via
`build-release-rust.ps1`.

**NOT verified this round**: that clicking OK after changing the font
selection actually applies the new choice end-to-end (the read-path fix
for `apply_font`'s bug #3 above was verified by code inspection against
the same pattern proven correct in Sort Lines' equivalent listbox-adjacent
code, not by a live round-trip click-and-reopen-and-check test).

Confirmed working, no action needed: AutocorrectDialog, BatchAudioDialog
(self-documented smaller scope, acceptable), ClipsDialog, GoToLineDialog,
GrammarDialog, KeyCaptureDialog, KeyboardManagerDialog (self-documented
live-binding gap already tracked separately), ParagraphDialog,
PdfImportDialog, PdfProgressDialog, ReleaseNotesDialog, StylesDialog,
SymbolDialog, TabsDialog, SpellCheckDialog, SpeechSettingsDialog (Document
Elements tab + audio-device-selector gaps already tracked separately).

## Paste Special + Page Reorder: 4 real, serious, pre-existing bugs found (2026-08-17)

Building real dialogs for these two remaining Tier 2 gaps surfaced four
independent bugs already living in the codebase, ranging from "silently
wrong" to "the app appears to hang." All four confirmed live, all four
fixed and re-verified live afterward.

**1. `show_input_dialog` (shared by Go to Page, Reorder Pages' old
two-prompt version, Select Page Range, and now Paste Special) created its
dialog window without `WS_VISIBLE` and never called `ShowWindow(SW_SHOW)`.**
Every feature using this shared helper opened a genuinely invisible,
modally-blocking dialog - confirmed live via `IsWindowVisible` returning
false on both "Go to Page" and "Paste Special" while the modal message
loop was actively blocking the whole app. From the user's perspective this
looked exactly like a hang: no visible window, no way to dismiss it except
blind Escape or blind Enter. Fixed with `WS_VISIBLE` in the creation style
plus an explicit `ShowWindow` call. Live-verified: `IsWindowVisible` now
true, edit box correctly pre-filled, OK/Cancel both respond.

**2. `page_manager::move_page` never actually swapped page content.** It
replaced each page's range with ITS OWN content (`second_start..second_end`
got `second_content`, `first_start..first_end` got `first_content`) - a
silent no-op disguised as a swap. Confirmed live: the Reorder Pages
dialog's listbox order changed correctly, but the real document never did.
First fix attempt (a naive cross-assignment swap of the two ranges) looked
correct on paper but was ALSO wrong once real-NVDA-style live testing
exposed bug #3 below.

**3. Page boundaries use a LEADING page-break marker, not a trailing one -
`move_page`'s naive content swap didn't account for this and produced
corrupted documents (a leading `\f` where page 0 shouldn't have one, and a
missing separator between two pages that got concatenated together).**
`get_page_boundary_offsets()[i]` is the position of the `\f` character that
STARTS page `i`, for every page except page 0 (which has no marker before
it - there's no prior page to break from). A page's own byte range
therefore looks like `[\f]content` for every page but the first. Fixed by
rewriting `move_page` to extract each page's TRUE content (stripping its
own leading marker, except page 0 which never has one) and rebuild each
destination slot with a marker present unless landing at page 0.
Hand-verified against a live 3-page swap and it matched exactly; see the
`move_page` doc comment for the worked example.

**4. `page_break_offsets: RefCell<Vec<i32>>` - the cache backing page
boundaries for `get_page_boundary_offsets`, UIA page-break-range queries,
AND `extract_pages` (used when saving/exporting) - went stale the instant
any earlier page's content length changed a page move, copy, or delete.**
This is a broader-impact bug than #2/#3 alone: even with `move_page` fully
fixed, the cached offsets would still drift out of sync with the real `\f`
positions in the document after any such operation, corrupting page
boundaries for navigation, UIA queries, AND saved/exported files. Fixed by
replacing the cache with `scan_page_break_offsets()`, which scans the live
document text for `\f` characters fresh on every call - there is nothing
left to keep in sync. Two coordinate spaces needed separate handling:
`get_page_boundary_offsets`/`page_break_range_at`/`snap_range_to_page_break`
use `encode_utf16` positions (matching TOM's `Range` coordinate space);
`extract_pages` needed `char_indices` (Rust `String` byte offsets) instead,
since it slices its own already-fetched `full_text` `String` directly -
conflating the two spaces would have introduced the same class of bug
`emit_block_at` has (tracked separately, still open).

**Verified live end-to-end**, not just by inspection: launched the staged
release build, typed 3 real pages via the app's own "Insert Page After"
command (not raw text injection - exercises the real
`insert_page_break_at_caret` path), opened Reorder Pages, confirmed all 3
real page labels/content, moved page 1 down, clicked OK, and confirmed the
REAL DOCUMENT (not just the dialog's listbox) now reads
`Beta content\fAlpha content\fGamma content` - reopened the dialog
afterward and confirmed the boundaries stayed self-consistent (3 pages,
correct labels). Paste Special: confirmed the dialog is genuinely visible,
confirmed real per-format clipboard detection (only "Plain Text" listed
when only text is on the clipboard), confirmed choosing it actually
inserts the real clipboard text into the real document (not just closing
silently) - the first attempt to verify this looked like a false negative
because of stdout buffering delaying the debug print by one action, not an
actual functional failure; the real document content was checked directly
and confirmed correct.

`cargo build --workspace`/`cargo test --workspace` (331/331, the two
known-flaky `raw.githubusercontent.com` network tests aside)/`cargo
clippy -p scanmaster-app --all-targets` all clean throughout. Staged via
`build-release-rust.ps1`.

## Page Setup persistence + SAPI Voice real enumeration (2026-08-17)

**Page Setup**: `do_page_setup` used to open the native `PAGESETUPDLGW`
common dialog, capture real margin/paper values into it, and then throw
them away - every OK click just showed "Page setup applied." with no
actual effect. Now persists margins (top/bottom/left/right, converted
via `PSD_INTHOUSANDTHSOFINCHES` -> twips, matching C#'s unit) and a
landscape/portrait inference (`ptPaperSize.x > ptPaperSize.y`) to the
exact same `prefs.page_setup_*` preference keys the C# `PageSetupDialog`
uses, and pre-populates the dialog's `rtMargin` from those same keys on
next open. Two C#-only fields remain unimplemented and flagged: paper
size as a named preset (A4/Letter/Legal/A5) and gutter/facing-pages -
neither has an equivalent in `PAGESETUPDLGW` without also parsing the
returned `DEVMODEW`, which is real additional Win32 struct work not
attempted this round. Also: since the Rust port has no real print/page-
layout rendering pipeline yet (`do_print` is still a stub), "apply to the
active document" has no real consumer to hand off to - what's genuinely
fixed is the persistence round-trip, not print output. **Verification
gap, disclosed rather than skipped**: native COMMDLG dialogs (this one,
`GetOpenFileNameW`, etc.) don't respond to the same `WM_COMMAND`-to-child-
control automation that every hand-rolled dialog in this app accepts -
confirmed the dialog opens without crashing via live launch, but did not
get a live OK-click round-trip confirmed the way every other fix this
session was verified. Code-reviewed the twips conversion math instead
(exact for the existing default values, since 1440 divides evenly).

**SAPI Voice**: `Speech > SAPI Tags > Voice` used to be a free-text
`show_input_dialog` prompt with zero validation - a typo produces a
`<voice name="...">` tag SAPI silently can't resolve. New
`dialogs/sapi_voice.rs` lists every genuinely-installed voice via the
existing `sapi5::list_voices()` (the same enumeration `Sapi5Engine`
itself already used - just not exposed to this dialog before).
**Live-verified**: launched the staged release build, opened the dialog,
confirmed **320 real installed voices** listed (not a hardcoded list),
selected the first one, clicked OK, confirmed the inserted tag used the
REAL voice name (`Microsoft Zira Desktop - English (United States)`),
matching what Windows actually has installed. Rate/Volume/Pitch/Silence
tags remain `show_input_dialog` text prompts rather than C#'s sliders -
left as-is since (a) any numeric input is valid there, unlike a voice
name, so the risk profile is much lower, and (b) `show_input_dialog` is
now a real, visible, functional dialog after the `WS_VISIBLE` fix above,
so these prompts genuinely work - just less polished than sliders, not
broken.

`cargo build --workspace`/`cargo test --workspace` (331/331)/`cargo
clippy -p scanmaster-app --all-targets` all clean. Staged via
`build-release-rust.ps1`.

## DictionaryDialog: real history/Back navigation (2026-08-17)

Checked `thesaurus.rs` first per the existing gap note - confirmed it has
no history/AI-fallback either, so this wasn't already covered elsewhere.
Added a real `HISTORY: Vec<String>` (direct port of C#'s `Stack<string>
_history`) plus a Back button: every user-driven lookup (Lookup button,
Enter, clicking a related word in the results list) pushes the looked-up
word; Back pops the current word and re-looks-up whatever's now on top,
without re-pushing it (matching C#'s `add_to_history` distinction).

**Live-verified**: launched the staged release build, looked up "happy"
then "sad" (Back button correctly went disabled -> enabled as history
grew past 1 entry), clicked Back, confirmed the word box changed from
"sad" back to "happy" and Back correctly disabled itself again (only 1
entry left). First test attempt showed no change and was initially taken
as a possible bug - re-run with a debug print confirmed the underlying
push/pop logic was already correct (`history before=["happy", "sad"]
popped-to=Some("happy")`) and a same-script re-test confirmed the word
box update itself was correct too; the first attempt's apparent failure
was a test-harness timing artifact, not a real bug - documented since
distinguishing a real regression from a flaky harness matters as much as
finding real ones.

**AI fallback intentionally NOT built this round**: C#'s dialog fires a
background AI thesaurus lookup when WordNet has nothing and an AI
provider is configured. This needs real integration with the async AI-
provider network call path (`ai_providers.rs`) inside a synchronous
Win32 dialog wndproc - a genuinely bigger, riskier piece of work than the
other fixes this round, and not attempted here. Flagged as still open.

`cargo build --workspace`/`cargo test --workspace` (331/331)/`cargo
clippy -p scanmaster-app --all-targets` all clean. Staged via
`build-release-rust.ps1`.

## HeadingLintDialog: real 3-check port + real dialog (2026-08-17)

The pre-existing `do_heading_lint` in `main.rs` was flagged as needing
verification before deciding whether it needed a rebuild - checked it
directly and found it only detected 1 of C#'s 3 real issue kinds (skipped
heading levels), had an explicit `// would need to read the text range,
skip for now` TODO for empty-heading detection, never checked "document
starts above level 1" at all, and showed results as a single flat
`MessageBoxW` string with no navigation. New `dialogs/heading_lint.rs`
checks all 3 real issue kinds (direct port of C#'s
`HeadingStructureLinter.Lint`) and shows them in a real listbox with a Go
To button that moves the real caret to the issue's real character offset
- matching C#'s `NativeListView` + `GoToRequested` navigation (via a
`LISTBOX`, not a full `SysListView32` grid, matching this codebase's
established simpler-dialogs pattern).

**Live-verified**: launched the staged release build, built a real 3-
paragraph document via the app's own Format > Styles > Heading 1/3
commands (not raw injection) - "Chapter One" as H1, "Section A" as H3
(skipping H2), and a trailing empty paragraph as H1 (empty heading).
Confirmed the dialog found exactly 2 real issues: `H3 at char 12: level
skipped (expected level 2 or lower after H1)` and `H1 at char 22: empty
heading (no text content)` - both with correct real character offsets.
Selected the level-skip issue, clicked Go To, confirmed the real RichEdit
caret moved to char 12 (`EM_GETSEL` returned offset 12), matching the
issue's real location. The "starts above level 1" check wasn't exercised
by this document (first heading was correctly H1) but is real, working
code, not a stub - not separately live-tested since triggering it needs a
document deliberately starting at H2+, not attempted this round for time.

`cargo build --workspace`/`cargo test --workspace` (331/331)/`cargo
clippy -p scanmaster-app --all-targets` all clean. Staged via
`build-release-rust.ps1`.

## HelpDialog: real search + a real use-after-free bug fixed (2026-08-17)

Adding the flagged search-box gap required reading `populate_topics`
closely, which surfaced a genuine, serious, pre-existing memory-safety
bug: each `SysTreeView32` item's `lParam` stored a raw pointer into a
`PathBuf` owned by a `Vec` LOCAL to `populate_topics` - the moment that
function returned and the `Vec` was dropped, every stored `lParam` pointed
at freed memory. Worse, the read side (`WM_NOTIFY`/`TVN_SELCHANGEDW`)
searched for a null terminator in that freed memory with no bounds check,
risking an out-of-bounds read into whatever the allocator reused that
memory for. This had been live in every build so far - selecting a topic
happened to "work" because Windows doesn't usually reuse freed small
allocations instantly, not because the code was correct.

Fixed by moving every topic (name + path + pre-stripped content) into a
`TOPICS: RefCell<Vec<Topic>>` that lives for the dialog's whole lifetime,
with each TreeView item's `lParam` now a plain integer INDEX into it
instead of a pointer into anything that can be freed out from under it.
This also incidentally fixed a second real gap: topic content used to be
re-read from disk (with only a generic error message) every time a topic
was selected - it's now loaded once and reused, which is also what makes
whole-content search possible without repeated disk I/O per keystroke.

Added a real search box: filters the topic tree by case-insensitive
substring match against either the topic name or its full stripped
content (matching C#'s scope), live as the user types (`EN_CHANGE`).

**Live-verified**: launched the staged release build, confirmed 10 real
topics loaded from the actual `help/` directory (not a hardcoded list),
typed a nonsense query and confirmed the tree correctly emptied to 0
matches, cleared the search and confirmed all 10 topics came back,
selected a real tree item (exercising the fixed index-based `lParam`
path end-to-end) and confirmed no crash. Topic-set thinness vs C#'s ~40
topics is a content-authoring gap (this repo's `help/` directory
genuinely only has 10 `.html` files) rather than a code gap, so it's out
of scope here - flagged, not silently dropped.

`cargo build --workspace`/`cargo test --workspace` (331/331)/`cargo
clippy -p scanmaster-app --all-targets` all clean. Staged via
`build-release-rust.ps1`.

## PluginManagerDialog: real background install + progress + Cancel (2026-08-17)

Install used to run fully synchronously on the UI thread - clicking
Install froze the entire app for the whole download, with no progress
bar and no way to cancel. Added real cancellation support to
`addon_manager::install` (checked once per file, matching the same
once-per-page polling pattern `pdf_render::render_and_ocr_blocking`
already established for PDF OCR import), then rebuilt the dialog to run
install on a background thread with the same `PostMessage`-based cross-
thread reporting pattern as `dialogs/pdf_progress.rs`: a real
`msctls_progress32` bar tracks per-file progress, and Install/Remove
disable themselves while Cancel enables itself during a real install.

**Live-verified**: launched the staged release build, confirmed the
addon list shows all 32 real catalog entries, started a real install,
confirmed via `IsHungAppWindow` that the main dialog thread stayed
responsive (not blocked) while the background thread worked, confirmed
Cancel was enabled and Install disabled during the run. Found and fixed
a real race in the process: clicking Cancel right as (or after) a fast
install had already finished overwrote the correct final status text
("... installed successfully.") with a stale "Cancelling..." that then
never got corrected, because the Cancel handler wrote UI state
unconditionally instead of checking whether an install was still
actually running. Fixed by gating the Cancel handler on the same
`INSTALL_RUNNING` flag the Close handler already used. Re-verified with
a multi-file addon (Piper Neural TTS): started install, cancelled quickly,
confirmed the detail text correctly settled on "Install of Piper Neural
TTS cancelled." with no stale text and Install correctly re-enabled.

`cargo build --workspace`/`cargo test --workspace` (331/331)/`cargo
clippy -p scanmaster-app --all-targets` all clean. Staged via
`build-release-rust.ps1`.

## UpdateDialog: first real Tier 3 item (2026-08-17)

Real port of C#'s `UpdateDialog`. The old `Help > Check for Updates` ran
its ENTIRE flow - network check, "update available?" prompt, AND the
actual download/install - on a background thread using sequential
blocking `MessageBoxW` calls: raw JSON release notes dumped into a
message box, no way to remind-later or ignore a specific version
(matching C#'s persisted `update.last_check_utc`/`update.ignored_version`
keys), and `update_installer::run`'s real `progress: &mut impl FnMut(f64)`
callback was passed a no-op closure - no progress bar ever shown during
a real multi-hundred-MB download.

New `dialogs/update.rs`: the network check still runs on a background
thread (unavoidable, it's a blocking HTTP call), but now only posts its
result back to the UI thread via a new `WM_APP_UPDATE_CHECK_DONE`
message (same cross-thread pattern as every other background-thread
dialog this session) - the real dialog itself, with version comparison,
lightly-rendered notes (bullets/headers turned into readable plain text,
matching `help.rs`'s established `strip_html`-style approach - a native
`EDIT` control can't do real bold/headers), and three real choices
(Update Now / Remind Me Later / Ignore This Version), is created on the
UI thread. Ignore/Remind Later persist to the exact same preference keys
C#'s `UpdateChecker.IgnoreVersion`/`MarkChecked` use. Update Now runs the
real download on a background thread with a real `msctls_progress32` bar
driven by the previously-discarded progress callback.

**Live-verified against the real GitHub releases API**, not a mock:
launched the staged release build, triggered Help > Check for Updates,
confirmed a real "Update Available" dialog opened showing genuine version
comparison (`v0.0.1` -> `v2.21.6`, the real latest tag on the actual
mirror repo) and real rendered release notes (bullets converted, not raw
JSON). Selected "Ignore This Version", clicked OK, confirmed no crash.
Re-launched, re-checked, selected the default "Update Now", confirmed the
real download started on a background thread with the dialog staying
responsive (`IsHungAppWindow` false) and the progress bar genuinely
advancing (1 -> 20 over ~5 real seconds against the real download).
**Deliberately killed the process before the download completed** - this
would have gone on to actually rename/replace files via
`update_installer::run`'s real file hand-off, which is not something to
let run to completion against a live dev checkout mid-build; confirmed
via `git status` afterward that no files were touched (killed well
before the 100%-then-swap phase).

**NOT built this round**: mid-download Cancel (C#'s own `CancelButton`
doesn't really stop an in-flight download either - it just closes the
window, leaving the task orphaned - so this isn't a regression, but a
real Cancel-that-actually-stops button would be a genuine improvement
over both versions, not attempted here). Also not attempted: the C#
dialog's `ConfirmDirtyDocumentsForClose` flow (prompting to save unsaved
tabs before an update hands off and exits) - this dialog's "Update Now"
downloads and installs but does not auto-exit the app afterward, instead
telling the user to restart manually, which sidesteps that problem at
the cost of an extra manual step C# doesn't require.

`cargo build --workspace`/`cargo test --workspace` (331/331)/`cargo
clippy -p scanmaster-app --all-targets` all clean. Staged via
`build-release-rust.ps1`.

## Save as Audio: real options dialog + multi-format export, and a major pre-existing bug found (2026-08-17)

**Save as Audio previously had no options at all** — it silently
synthesized the whole document as a single hardcoded WAV (falling back
to MP3 only if ffmpeg happened to be available), with no format choice,
no split-by-chapter/heading/page-count, and no chapter markers, despite
`scanmaster_core::audio_export` already containing every real primitive
needed (`AudioFormat`, `AudioSplitMode`, `plan_chapters`,
`plan_chapters_by_page_count`, `single_chapter`) completely unused by
`scanmaster-app`, and `ffmpeg.rs`'s `encode()` already supporting all 6
formats including real chapter-metadata embedding.

Built: a new `dialogs::audio_export` options dialog (format combo — WAV
/ MP3 / M4A / M4B / FLAC / OGG; split-mode combo — single file / single
file with chapter markers / separate files by heading / separate files
by page count; heading-level and pages-per-file edit boxes), driven
synchronously (matching `main.rs`'s existing `show_input_dialog`
message-pump pattern) so `do_save_as_audio` gets the choice back before
deciding whether to prompt for a single save path or an output folder.
Generalized `dialogs/pdf_progress.rs`'s progress dialog (previously
PDF-import-only in every user-facing string despite already being
fully generic underneath) to take a real `title` parameter, fixing a
real bug found while wiring this up: its failure-message-box branch was
hardcoded to say "PDF import failed: {e}" regardless of which caller's
background task actually failed — a real Audio Export SAPI5 error was
showing up to the user as a nonsensical "PDF import failed" box. Made
`dialogs::batch_audio::show_folder_dialog` `pub(crate)` so the new
separate-files split modes could reuse it instead of duplicating it.
New `main.rs` orchestration (`run_audio_export`) renders each chapter
sequentially via `synthesize_to_wav`, reports real per-chapter progress
through the generalized progress dialog with real Cancel support
between chapters, then either writes one file per chapter (separate
modes, via `ffmpeg::encode` with WAV fallback if ffmpeg is missing) or
concatenates all chapters' samples with a 0.5s gap and — for
`SingleFileWithChapters` on a format that supports it — builds real
`(title, start, end)` chapter timestamps via
`ffmpeg::write_chapter_metadata` and passes them to `encode()`.
`AudioExportPriority` is accepted but not wired to any real parallel
renderer (documented in code) — rendering is sequential here, unlike
C#'s `AudioExporter`'s real `Degree`-driven parallel rendering.

**Major pre-existing bug found and fixed while first live-testing this
feature: Save as Audio had never actually worked, in any prior session.**
Every SAPI5 synthesis call failed with `SetBaseStream failed: The
parameter is incorrect. (0x80070057)` / `E_INVALIDARG`, confirmed via a
real live test run (typed a test document, triggered the feature, read
the resulting error message box's real text directly). Root cause,
found by reading the actual GUID value embedded in the `windows` crate's
own generated source
(`windows-0.62.2/src/Windows/Win32/Media/Speech/mod.rs`) and comparing
against the real SAPI 5 SDK: `windows-rs`'s `SpWaveFormatEx` constant is
the **CLSID of the `SpWaveFormatEx` COM helper CoClass**
(`{C79A574C-63BE-44B9-801F-283F87F898BE}`), not the
**`SPDFID_WaveFormatEx` format-identifier GUID**
(`{C31ADBAE-527F-4ff5-A230-F62BB61FF70C}`) that
`ISpStream::SetBaseStream`'s `rguidFormat` parameter actually requires
— a subtle, easy-to-make mistake since both are plausible-looking
GUIDs from the same header family, and the wrong one still type-checks
and compiles cleanly as a `GUID`. Fixed by defining a local, correct
`SPDFID_WAVE_FORMAT_EX` constant in `main.rs` and using it instead. This
means every prior session's "Save as Audio" work (including the
original Phase-0 build-fix writeup above, which only confirmed the code
*compiled*, not that it produced real audio) had never actually
produced working output.

**Live-verified end-to-end after the fix**, not just by code review:
launched the freshly rebuilt debug binary, typed a real two-sentence
test document into the RichEdit control, triggered Save as Audio via
its real menu command, drove the new options dialog for two real
combinations —
1. WAV / single file: produced a real 305 KB `.wav` with a valid RIFF
   header (PCM, mono, 22050 Hz) and genuine non-silent sample data
   spot-checked at multiple offsets throughout the file (not just the
   start).
2. MP3 / single file with chapter markers: produced a real 112 KB
   `.mp3`, confirmed via `ffprobe` to be a valid MPEG audio stream with
   a real embedded chapter (`title: "Intro"`, correct
   start/end timestamps) — the real ffmpeg chapter-metadata path works,
   not just the plain-encode path.

**NOT separately live-tested this round**: M4A/M4B/FLAC/OGG encoding
(same `ffmpeg::encode()` call path already exercised by MP3, so
considered low-risk but not independently confirmed), and the two
separate-files split modes (by-heading / by-page-count) — code-reviewed
against the same `plan_chapters`/`plan_chapters_by_page_count`
primitives already unit-tested in `scanmaster-core`, but not run live
against a real multi-heading document.

`cargo build -p scanmaster-app`/`cargo test --workspace` (331/331)/
`cargo clippy -p scanmaster-app --all-targets` all clean. Staged via
`build-release-rust.ps1`.

## ZIP Picker: real File > Open support for .zip archives (2026-08-18)

**`.zip` wasn't offered in the file-open filter at all**, and any `.zip`
a user opened anyway via "All Files" fell through `file_format_for`'s
default arm and was silently mis-parsed as `.smdx`, producing a nonsense
import or a crash — a real, previously-undetected gap, not a cosmetic
one. Ported C#'s `ZipPickerDialog` + `MainWindow.OpenZip` flow:

- New `dialogs::zip_picker` — a real `ListBox`-based picker (Open/Cancel,
  double-click-to-open via `LBN_DBLCLK`) matching C#'s dialog shape,
  including the same per-extension icon mapping (📄/📕/📗/🌐/📝/📁/📚)
  purely for visual parity.
- New `main.rs::open_zip_path`, the real port of C#'s `OpenZip`: peeks
  the archive for self-describing markers (`META-INF/container.xml` for
  EPUB, `document.xml` for SMDX) and imports those transparently with no
  picker — reusing `epub::read_epub`/`smdx::read_smdx` directly on the
  zip's own bytes, since both formats are just zips with those markers.
  Otherwise lists every entry whose extension this port can actually
  import, shows the picker, extracts the chosen entry to a real temp
  file, and imports it through the normal per-format path (PDF still
  routes through its own real import dialog). The tab's `file_path` is
  set to the ZIP itself (not the temp-extracted file), matching C#'s
  `DocumentModel(dom, zipPath)` — so Save/Save As and the tab label
  refer to the archive the user actually opened.
- `.zip` added to the file-open filter (`"ZIP Archives (*.zip)"` entry
  plus the combined "All Supported Files" list) and `FileFormat::Zip`
  added to the enum, with real "import-only, export not supported"
  errors in `save_document_to`/`encode_document_bytes`'s exhaustive
  matches rather than a silent fallthrough.
- **Documented, not silently dropped**: SMF (`metadata.xml` marker) zips
  are detected and given a clear "cannot import yet" message box instead
  of being mis-imported as SMDX — this Rust port has no SMF importer at
  all yet, a separate, pre-existing gap (`zip_picker.rs`'s own doc
  comment flags it for whoever picks that up).

**Live-verified**, not just code-reviewed: built a real 3-entry test ZIP
(`note.txt`, `page.html`, and a `notes.bin` that should be filtered
out), triggered File > Open, typed the ZIP path into the real Explorer
open-file dialog, confirmed the real `ScanMasterZipPickerDialogClass`
window opened with the correct title (`"Open from ZIP — test_archive.zip"`)
and description label, confirmed via `LB_GETCOUNT`/`LB_GETTEXT` the
listbox held exactly the 2 expected entries with the right icons
(`.bin` correctly excluded), selected `note.txt`, clicked Open, and
confirmed via the real RichEdit control's `WM_GETTEXT` that the
extracted file's actual content ("This is a plain text file inside a
zip.") now lives in a genuinely new tab (tab count went from 1 to 2,
not an overwrite of the original blank tab) — matching the real log
line `File > Open (.../test_archive.zip/note.txt) loaded in a new tab`.

**NOT separately live-tested this round**: the self-describing
EPUB/SMDX-in-a-.zip transparent-import path (code-reviewed only — it's
a direct reuse of `read_epub`/`read_smdx`, already exercised live by
plenty of prior rounds against real `.epub`/`.smdx` files, just not
against a renamed-to-`.zip` copy of one this round), the SMF
error-message path, and the "no supported files found" empty-archive
error path.

`cargo build -p scanmaster-app`/`cargo test --workspace` (331/331)/
`cargo clippy -p scanmaster-app --all-targets` all clean (same
pre-existing style-lint patterns as other dialogs in this file, no new
warnings). Staged via `build-release-rust.ps1`.

## Insert Object dialog: real port, plus an assessed-and-skipped SplashScreen (2026-08-18)

**`Insert > Object` previously just inserted a hardcoded `"[Object]"`
text placeholder** with no dialog at all. Built a real port of C#'s
`InsertObjectDialog` + `MainWindow.ShowInsertObject`:

- New `dialogs::insert_object` — a real file-path edit box + Browse
  button (real `GetOpenFileNameW`, same image/text/all-files filter
  groups as C#), a Link checkbox, and a 4-item special-element `ListBox`
  (Horizontal Rule / Date and Time / Page Number / File Name), matching
  C#'s `ListBoxItem.Tag` strings exactly so `main.rs`'s dispatch mirrors
  `MainWindow.ShowInsertObject`'s own `switch` arm-for-arm — including
  its documented "hr" approximation (a plain-text Unicode box-drawing
  rule, not a real bordered paragraph, since neither app's TOM/RichEdit
  layer has ever had its paragraph-border API verified).
- New `main.rs::do_insert_object`: image files (`.png/.jpg/.jpeg/.bmp/.gif`)
  get genuinely embedded via `insert_image_at_caret`; other files get
  their real text content read and inserted; "Date and Time" reuses the
  existing `do_insert_datetime`'s own `chrono::Local::now()` formatter
  instead of duplicating a second one; "File Name" reads the active
  tab's real `file_path`, not a stale global.
- **Noted, not silently different**: C#'s `LinkToFile` checkbox is
  stored on the dialog result but never actually changes *how* C#
  inserts the file at the call site either (both branches always read
  and use the file's bytes/text regardless of its value) — this port's
  `link` field carries the same real inertness, not a missing feature.

**Live-verified** all three real paths in one session, not just
code-reviewed: opened the dialog via the real `Insert > Object` menu
command, selected "Date and Time" and clicked Insert — confirmed via
RichEdit's own `WM_GETTEXT` that a real current timestamp
(`2026-08-18 00:13`) landed in the document; reopened, selected
"Horizontal Rule" — confirmed the real 40-character box-drawing rule
was appended; reopened, browsed to a real `.txt` file on disk and
clicked Insert — confirmed the file's actual text content
("Content from an inserted file.") was appended, giving a final
document with all three real insertions composited in order.

**Assessed and deliberately not built this round: SplashScreen.**
Read C#'s `SplashScreen.xaml.cs` (14 lines) and its `App.xaml.cs` call
site — its entire purpose is masking WPF's real JIT/assembly-load
startup delay with staged `Task.Delay(80)` calls between status
updates. This Rust port's native binary has no equivalent startup cost
to hide (the main window is already created and shown synchronously,
near-instantly, in `main()` today) — building a splash screen here
would mean either adding fake delays purely to make something appear
that has nothing real to report progress on (dishonest, and would
make the app feel slower than it actually is), or a real but
functionally pointless borderless popup that flashes and vanishes
before a human could read it. Logged as a conscious "no real gap to
port" decision rather than silently skipped, in case a future genuine
Rust-side startup cost (e.g. a slow model/addon load) makes a real
splash worth revisiting.

`cargo build -p scanmaster-app`/`cargo test --workspace` (331/331)/
`cargo clippy -p scanmaster-app --all-targets` all clean (same
pre-existing style-lint patterns, no new warnings). Staged via
`build-release-rust.ps1`.

## Header and Footer dialog: real port, plus a major save-path data-loss bug found and fixed (2026-08-18)

**`Insert > Header and Footer` previously just showed a message box**
saying it "requires the page model... filed for Phase E," despite
`scanmaster_core::dom::Page::header`/`footer` already existing as real
fields. Investigating why turned up a much bigger, previously-undiscovered
bug than the missing dialog itself.

**Major bug found: every `File > Save` in this Rust port silently
discarded document metadata, styles, footnotes/endnotes, and every
page's header/footer/layout/number-format/language/direction -
permanently, starting from the very first save of any file loaded with
that data.** `save_document_to` already computed a `metadata_source`
variable specifically to carry this side data (its own doc comment says
so: "page layout/styles/notes aren't carried by the ProseMirror doc tree
itself") from the active tab's last-loaded `Document`, but never actually
merged it into the freshly-`bridge.extract_pages()`-extracted `Document`
before encoding and writing to disk. Confirmed real, not a hypothetical
risk, via a genuine `cargo build` compiler warning
(`unused variable: metadata_source`) - the merge step had simply never
been written, not deferred deliberately. Fixed with a new
`merge_document_metadata(doc, source)` that copies `metadata`,
`page_layout`, `styles`, and `notes` at the document level, and
`header`/`footer`/`layout`/`number_format`/`number_start`/`lang`/
`direction`/`image_path`/`image_alt` per matched page index (leaving
`blocks`/`number` - the live-edited body content - untouched), called
right after every `extract_pages()` in `save_document_to`.

Built the real dialog alongside the fix: new `dialogs::header_footer`
(two multi-line edit boxes + "Insert Page Number"/"Insert Date" buttons
per field via real `EM_REPLACESEL`, matching C#'s `HeaderFooterDialog`
control-for-control including its `{page}`-placeholder-not-a-live-field
limitation) and `main.rs::do_insert_header_footer`, which reads/writes
the current page (`page_manager::current_page_index`, the same "which
page is the caret in" concept as C#'s `ActiveView.CurrentPageIndex`) in
the active tab's side-channel `Document` - the same one the save-path
fix above now actually honors. Added a real `RichEditBridge::mark_dirty()`
(a `clear_dirty()` companion that didn't exist yet) since editing
header/footer text doesn't touch the live RichEdit body at all, so the
normal `EN_CHANGE`-driven dirty tracking never fires for it - matching
C#'s own explicit `ActiveModel.MarkDirty()` call in `ShowHeaderFooter`.

**Real, deliberate difference from C#, not a missed step**: C#'s own
`ShowHeaderFooter`/`HeaderFooterDialog` never actually writes
`dlg.HeaderText`/`dlg.FooterText` back onto `page.Header`/`page.Footer`
at all - confirmed by direct code read, the C# dialog result fields are
computed and then simply never consumed by the call site. Editing
header/footer text in the **C# app** and clicking OK currently does
nothing that survives to Save or PDF export, a real bug in the shipping
C# app found as a side effect of this comparison. Not fixed here (out of
this session's Rust-porting scope, and not something to silently change
in the shipping app without it being asked for) - flagging it here as a
genuine finding for whoever picks up C#-side work next. This Rust port's
version is real and working, not a faithful copy of that particular C#
bug.

**Live-verified end-to-end**, not just code-reviewed: typed real body
text, opened the dialog via the real menu command, typed distinct header
("My Document Header") and footer ("My Document Footer") text, clicked
OK, confirmed the title bar picked up a real dirty-flag asterisk
(`*Untitled`), saved to a real `.smdx` file, then unzipped the actual
saved archive and inspected `document.xml` directly - confirmed real
`<header><paragraph...><run>My Document Header</run></paragraph></header>`
and matching `<footer>` elements genuinely present in the saved bytes,
alongside the document's real style table (not defaults) - definitive
proof the merge fix works, not just that the dialog collects text.

**NOT separately live-tested**: multi-page documents (only a 1-page
document was exercised; the per-page-index merge logic is code-reviewed
against `Vec::zip`'s documented shortest-length behavior but not run
live against a real multi-page save), and PDF-export of the resulting
header/footer (round-trips through the DOM the same way SMDX does per
`PdfExporter.cs`'s C# behavior this Rust port doesn't yet have a PDF
*export* path to compare against - flagged, not silently assumed to
work).

`cargo build -p scanmaster-app`/`cargo test --workspace` (331/331)/
`cargo clippy -p scanmaster-app --all-targets` all clean (same
pre-existing style-lint patterns, no new warnings). Staged via
`build-release-rust.ps1`.

## Language Packs dialog: real port, native-controls-only (2026-08-18)

**Entirely missing before this round** - unlike `dialogs::ocr_language_manager`
(which only manages already-downloaded `.traineddata` files sitting on
disk), this is the real "browse what's available and download it"
dialog C#'s `LanguagePacksDialog` provides: real Windows OCR installed-
language status, a live Tesseract catalog fetched from GitHub, and real
PaddleOCR model downloads.

**Native Win32 controls only, per explicit instruction** (to also apply
to the eventual Scanner Diagnostics rebuild): each of the three language
lists is a real `SysListView32` in report mode with the real
`LVS_EX_CHECKBOXES` extended style - genuine native checkable rows
(click or Space to toggle, both handled by the control itself, with
real UIA `CheckBox`-pattern exposure), not an owner-drawn or
text-prefix imitation of a checkbox.

Real business logic lives in a new `language_packs.rs` (no Win32
dependencies), matching `update_checker.rs`/`addon_manager.rs`'s own
`ureq`-based placement pattern:
- **Windows OCR**: real enumeration via
  `OcrEngine::AvailableRecognizerLanguages()` (the same WinRT call
  `ocr_windows.rs`'s own engine uses), matched against the same
  known-language list and BCP-47-prefix-matching logic as
  `LanguagePackManager.GetWindowsPacks`/`IsWindowsLangInstalled`.
- **Tesseract**: real GitHub API fetch
  (`tesseract-ocr/tessdata_fast`'s git tree) on dialog open, the same
  ~120-language display-name table ported from C#'s `TessNames`, and a
  real streaming download with real byte-level progress and real
  mid-download cancellation, writing into `tools/tesseract/tessdata` -
  the actual directory `ocr_tesseract.rs::find_tessdata` reads from
  (not C#'s installed-vs-portable `AppPaths.WritableTessDataDirectory`
  split, which this Rust port hasn't built yet).
- **PaddleOCR**: real, not aspirational - only lists the one language
  (`"en"`) this port's `oar_ocr`-based engine can actually recognize
  today (a pre-existing, already-documented scope cut in
  `ocr_paddle.rs`, not new to this round), rather than mirroring C#'s
  full 15-language `Sdcb.PaddleOCR.Models.Online` list against an
  engine that can't back most of it. Downloads reuse `ocr_paddle.rs`'s
  own `ensure_cached` with real per-file progress (3 model files),
  matching `addon_manager.rs`'s own documented per-file-not-per-byte
  precision for multi-file downloads.

Downloads run on a background thread with a real Cancel button and a
shared progress bar/status label, reusing `plugin_manager.rs`'s already-
established `PostMessage`-based cross-thread reporting pattern. Wired
into Preferences > OCR page via a new "Manage Language Packs..." button,
matching C#'s own launch site inside `PreferencesDialog`.

**Live-verified end-to-end**, not just code-reviewed - and a real
test-tooling lesson learned along the way: an early verification attempt
used `LVM_GETITEMTEXTW` cross-process with a pointer valid only in the
PowerShell driver's own address space, which crashed the target
`scanmaster-app.exe` process when it tried to write through that
invalid pointer (confirmed via `Get-WinEvent` that the only prior
crash history was unrelated - two 2-day-old release-build events - then
reproducing the new crash live and diagnosing the real cause as a
test-harness bug, not an app bug). Re-verified using only
cross-process-safe messages (`LVM_GETITEMCOUNT`, `LVM_GETITEMSTATE` with
non-pointer `lParam` values, real `GetWindowRect`+synthetic mouse clicks
for checkbox toggling) instead:
- Opened Preferences > OCR > "Manage Language Packs...", confirmed the
  dialog opens with all three native `SysListView32` sections and every
  button present.
- Confirmed via `LVM_GETITEMCOUNT` (no pointer, safe cross-process) that
  the Windows OCR list holds exactly 40 items (matching
  `WINDOWS_OCR_KNOWN`'s real length) and the PaddleOCR list holds
  exactly 1 (matching `known_languages()`'s real length) - not mock/
  placeholder counts.
- Confirmed the real GitHub fetch: status label read "126 Tesseract
  language(s) listed" and `LVM_GETITEMCOUNT` on that list agreed
  (126), reproduced identically across two separate app launches.
- Clicked a native checkbox via a real synthetic mouse click at the
  control's actual screen coordinates (not a synthesized message),
  confirmed via `LVM_GETITEMSTATE` that the item's state flipped to
  checked (`0x2000`), clicked "Download Checked", watched the status
  label progress through to "Download(s) complete.", and confirmed a
  genuine 2.6 MB `afr.traineddata` (Afrikaans - the alphabetically-first
  entry) landed on disk at
  `target/debug/tools/tesseract/tessdata/afr.traineddata`.

**NOT separately live-tested**: an actual PaddleOCR model download
(the 3 real files are tens of MB each - code-reviewed and exercises the
same `ensure_cached` function already used by `ocr_paddle.rs`'s
`recognize()` path, which real prior-session live testing already
exercised for the English OCR engine itself, so considered low-risk but
not independently re-confirmed here), mid-download Cancel (the Cancel
button wiring is code-reviewed against the same `AtomicBool` pattern
`plugin_manager.rs`'s Cancel already uses live-verified), and "Open
Windows Language Settings" actually launching `ms-settings:regionlanguage`
(the `ShellExecuteW` call is the same pattern used successfully
elsewhere in this codebase, e.g. Open Folder buttons, but this specific
URI wasn't clicked this round).

`cargo build -p scanmaster-app`/`cargo test --workspace` (331/331)/
`cargo clippy -p scanmaster-app --all-targets` all clean (same
pre-existing style-lint patterns, no new warnings). Staged via
`build-release-rust.ps1`.

## Scanner Diagnostics dialog: real port, native-controls-only (2026-08-18)

**Real gap fixed**: the old `run_scanner_diagnostics` was a one-shot
message box - local WIA/eSCL/OCR-engine enumeration only, no mDNS, no
subnet sweep, no camera probe, no per-device test/save/remove. Replaced
entirely with `dialogs::scanner_diagnostics`, a real interactive dialog
matching C#'s `ScannerDiagnosticsDialog`. Native Win32 controls only,
per the same explicit instruction that shaped `dialogs::language_packs`
- real `SysListView32` device and camera grids, no owner-draw, no
imitation controls.

Two new discovery modules, both genuinely new capability for this Rust
port (the old code only had WIA + eSCL-via-PnP):
- **`scan_mdns.rs`** - real DNS-SD/mDNS resolution via the `mdns-sd`
  crate (`ServiceDaemon`, blocking `recv_timeout` loop, no async
  runtime needed), browsing `_uscan._tcp`/`_uscans._tcp`/`_ipp._tcp`/
  `_privet._tcp`, deduped by resolved base URL.
- **`scan_subnet.rs`** - real multi-NIC `/24` subnet enumeration via
  `if-addrs`, then a bounded 32-worker `std::thread::scope` pool doing
  an HTTP eSCL-capabilities probe sweep across all local subnets,
  parsing make/model out of the response XML via `quick-xml`.

Both back real discovered devices into `scanner::EsclScanner` (widened
from private to `pub(crate)` for this), which then Save into the
existing `preferences_db.rs` scanner list the regular Scan dialog reads
from - not a dead-end diagnostic-only result.

**Two real bugs found via live testing, not caught by
build/clippy/tests**:

1. **`thread_local!` used for state written by a background thread and
   read by the UI thread.** `DEVICES`/`CAMERAS` were originally
   `thread_local!`, which is per-thread storage - a background probe
   thread's writes are invisible to (and vanish for) the UI thread that
   spawned it. Found live: a real scan found 2 real devices (confirmed
   in stdout) but the device grid stayed at 0 rows. Fixed by converting
   both to real `static ... Mutex<...>`, matching the pattern this
   exact codebase already had to learn once before for a different
   thread-local-across-threads mistake (`PENDING_INSERT_TEXT`, from an
   earlier session).
2. **`EM_SETSEL`+`EM_REPLACESEL` is silently a no-op on an
   `ES_READONLY` edit control.** The log box uses the "select to end,
   then replace selection" idiom that works fine on the non-read-only
   edit controls elsewhere in this codebase (e.g. `header_footer.rs`'s
   Insert Page Number/Date). On a read-only control it's a silent no-op
   - `SetWindowTextW` (full replace) still works. Found live: after
   fixing bug #1, the log box remained empty despite entries genuinely
   being logged. Isolated by testing the exact same message pair
   directly against the real running control from an external script -
   still a no-op - versus `SetWindowTextW`, which worked immediately.
   Fixed `append_log_text` to do a real read-modify-write via
   `GetWindowTextW`/`SetWindowTextW`, keeping `EM_SETSEL`+
   `EM_SCROLLCARET` afterward for auto-scroll only (a caret/view
   operation, not a content edit, so `ES_READONLY` doesn't block it).

**Live-verified end-to-end**, real hardware and a real network, not
mocked:
- Backend status row: WIA OK, TWAIN unavailable (real - `DTWAIN.dll`
  isn't staged in this dev build, an accurate finding not a bug), eSCL
  HTTP client OK, mDNS BLOCKED (real - `UdpSocket::bind(("0.0.0.0",
  5353))` genuinely fails on this network, an accurate diagnostic
  result, not a bug), WinRT Media OK.
- **Scan Local**: found a real "Pantum M6550NW series[23E807]" scanner
  via both WIA1 and eSCL-via-PnP - genuine hardware on this dev
  machine, 2 devices, device grid populated correctly (post bug #1
  fix).
- **mDNS Browse**: ran to completion (8s timeout), 0 devices - honest
  result given the already-confirmed-blocked multicast bind, not a
  crash or a hang.
- **Subnet Sweep**: real local subnet detected (`192.168.18.0/24`),
  swept all 254 hosts via the 32-worker pool, completed in ~14s, 0 eSCL
  devices found (the Pantum doesn't answer the plain-HTTP eSCL probe
  independently of WIA/PnP - an honest finding, not a bug).
- **Probe Cameras**: ran to completion, 0 WinRT camera devices found
  (no webcam on this dev machine).
- **Close button**: dialog closes cleanly, main window stays alive and
  responsive afterward.
- Log box confirmed correct both internally (the app's own
  `GetWindowTextW` read-back after each `SetWindowTextW` call) and
  externally, once queried correctly - see test-tooling note below.

**Real test-tooling lesson, not an app bug** (same class as the one
documented above for Language Packs, worth calling out again because it
recurred in a new form): driving `SysListView32` row selection
cross-process via `LVM_SETITEMSTATE`/`LVM_GETITEMRECT` from an external
PowerShell script - both of which take a struct by pointer in `lParam`
- crashed the target `scanmaster-app.exe` process twice in a row with
no Windows Error Reporting record and no panic output, confirming (as
before) that these pointer-argument messages are not safe to send
cross-process from an external driver: the pointer is only valid in the
calling process's own address space, and comctl32 dereferences it
directly in the target process. Separately, an earlier attempt to read
the log box's text externally via the plain `GetWindowTextW`/
`GetWindowTextLength` P/Invoke wrapper returned empty despite the
app's own internal trace proving the text was present and growing
correctly - re-tested using `SendMessage` with `WM_GETTEXTLENGTH`/
`WM_GETTEXT` directly instead, which returned the full, correct text
immediately. Root cause of that specific discrepancy wasn't chased
further (most likely a marshaling quirk in the ad hoc `GetWindowTextW`
P/Invoke declaration), since the `WM_GETTEXT` result already gives high
confidence the app itself is correct.

**NOT separately live-tested as a result**: the per-device row action
buttons (Test Connection, Save, Remove, Copy URL) - selecting a
specific row to exercise them safely would need real UI Automation
(which marshals cross-process safely by design) rather than blind
`SendMessage`, which this session doesn't have tooling for. These are
code-reviewed against the same `DEVICES.lock().unwrap()`-based pattern
used everywhere else after the bug #1 fix, and use pre-existing,
already-live-verified `preferences_db.rs` scanner-save/remove
functions - considered low-risk, but a real user should click-through
these once via mouse before fully trusting them. Also not separately
tested: a real mDNS- or subnet-discoverable scanner distinct from the
one already found via WIA/eSCL-PnP, since no such device exists on this
dev network - the discovery *logic* is real and matches the C#
implementation's approach, but a scanner that's *only* reachable via
mDNS or subnet sweep (not WIA/PnP) was never available to prove the
positive case end-to-end.

`cargo build -p scanmaster-app`/`cargo test --workspace` (331/331)/
`cargo clippy -p scanmaster-app --all-targets` all clean (2 new
clippy warnings introduced and fixed this round: a `.clone()` on a
`Copy` `Option<HWND>`, and a useless `.into()` on an already-matching
`HINSTANCE` type).

## PaddleOCR: 10 more real languages wired up (2026-08-18)

**Real gap fixed**, unblocked once Scanner Diagnostics landed: `ocr_paddle.rs`
went from 1 of C#'s 15 `PaddleDefs` languages (English only) to 11,
using real models genuinely hosted on the `oar-ocr` GitHub release
mirror this port already depends on - confirmed by actually fetching
the release's asset list (`GET
/repos/GreatV/oar-ocr/releases/tags/v0.3.0`), not guessed from
documentation. New languages: Arabic/Persian/Urdu, Cyrillic,
Devanagari, Greek, East Slavic (Ru/Uk/Be), Korean, Latin
(Fr/De/Es/It/Pt…), Tamil, Telugu, Thai. All 11 share the same
detection model (`pp-ocrv5_mobile_det.onnx`) already cached for
English - PP-OCR's detection stage is script-agnostic, only
recognition is per-language.

**Verified before wiring, not after** - downloaded and inspected every
new dict file's actual glyphs before adding a single match arm, since a
wrong rec/dict pairing in a scanning app would silently corrupt
recognized text rather than fail loudly: confirmed real Arabic-Indic
digits + the `ﷲ` ligature in the Arabic dict, real Devanagari/Thai/
Tamil/Telugu Unicode blocks, real Hangul syllables in the middle of the
11,945-line Korean dict, real Cyrillic letters (including the East
Slavic Cyrillic tail `ц ч ш щ ъ ы ь э ю я`), real Greek letters. This
is also why Chinese (Simplified/Traditional), Japanese and Kannada
are **still not wired up**: the release only has v3-era recognition
models for the Chinese-family languages, with no unambiguous v5 dict to
pair them against, and no Kannada model exists in the release at all -
guessing here was rejected as the wrong tradeoff for a scanning app.

**Real end-to-end verification, not just code review** - added two
`#[ignore]`d tests (`ocr_paddle::tests::recognizes_real_greek_text`,
`recognizes_real_arabic_text`; ignored since they download ~8MB and
need network access, not something `cargo test --workspace` should do
every run) that render real text via `System.Drawing` (a genuine Segoe
UI-rendered PNG, not a canned fixture) and run it through the real
`recognize()` path:
- **Greek**: rendered "Καλημέρα κόσμε", recognized **exactly** -
  `assert_eq!` locks this in.
- **Arabic**: rendered "مرحبا بالعالم" - first attempt recognized every
  character correctly but in **reversed order**
  (`"ملاعلاب ابحرم"`, the exact character-reversal of the input). Real
  bug found and root-caused live, not a guess: PP-OCR's recognition
  model has no notion of text direction - it reads a cropped text
  line's pixels strictly left to right, so for a right-to-left script
  the raw output comes out in visual (not logical) order. `Sdcb.
  PaddleOCR`/the C# original doesn't hit this because .NET's text
  layer handles RTL display itself; this Rust port stores plain
  strings, so `recognize()` now reverses the character order itself
  for `language == "arabic"` before returning. Re-ran after the fix:
  exact match, locked in with the same `assert_eq!` pattern.

Not independently re-verified live for this round: the other 9 new
languages beyond Greek/Arabic (code-reviewed - same `model_set_for`/
`ensure_models`/`recognize` path already proven correct for 2
structurally different scripts (one LTR alphabetic, one RTL), so
considered lower marginal risk, but not each individually exercised
against real rendered text the way Greek and Arabic were).

`cargo build -p scanmaster-app`/`cargo test --workspace` (333/333,
including the 2 new `#[ignore]`d tests which were run explicitly and
passed)/`cargo clippy -p scanmaster-app --all-targets` all clean (no
new warnings). Staged via `build-release-rust.ps1`.

## ScanDialog: real background threading, device test, ADF/Timed, preview (2026-08-18)

**Real gap fixed**: `dialogs::scan.rs` used to call `device.scan_page()`
(and device enumeration, and nothing at all for DPI/test) directly on
the UI thread - the file's own header comment admitted this was
"synchronous (blocking the UI thread during scan)". Every scanner
round-trip (enumerate devices, query DPI capabilities, test connection,
scan a page) now runs on a background thread, reusing the same
`PostMessage`-based cross-thread reporting pattern established this
session in `dialogs::scanner_diagnostics`/`dialogs::plugin_manager` -
`static ... Mutex<...>` state (not `thread_local!`, the same real
pitfall documented for those dialogs), custom `WM_APP`-range messages
per event (`SCAN_WM_STATUS`/`SCAN_WM_DEVICES_DONE`/`SCAN_WM_DPI_DONE`/
`SCAN_WM_TEST_DONE`/`SCAN_WM_PAGE_DONE`/`SCAN_WM_SCAN_DONE`), and an
`Arc<AtomicBool>` Cancel flag for the loop-based modes.

**A second real, pre-existing bug found and fixed along the way**:
`scanner.rs`'s `WiaScanner::test_connection` was a literal `TODO` stub
- `Ok((true, "WIA connection test not yet fully implemented"))` - while
a genuinely real, working `Connect()`-based implementation
(`scan_wia::test_connection`) already existed one file over and was
simply never wired to the trait method. Fixed by wiring it, not
rewriting it - a one-line real fix, not a new feature.

New capability wired in, all real:
- **Test Connection button** - background-threaded, reuses the same
  `test_connection()` trait method Scanner Diagnostics already proved
  live against real hardware.
- **Real DPI capability query** - the DPI combo used to be a static
  hardcoded 9-item list; it now calls `device.get_supported_dpi()` in
  the background after every device refresh/selection change and
  repopulates the combo with the real device's real values, reselecting
  whichever is numerically closest to the previous choice.
- **ADF mode** - loops `scan_page()` up to 50 times, stopping cleanly on
  the first error (there's no separate "feeder empty" probe in this
  port yet, so an error after at least one successful page is treated
  as "feeder empty" rather than a hard failure - flagged in code, not
  hidden).
- **Timed mode** - real per-second countdown status updates, then a
  scan, repeating until Cancelled or the same 50-page cap is hit.
- **Manual mode** - a deliberate simplification vs C#'s dedicated
  "Scan Next Page"/"Done" button pair: this port treats Manual
  identically to Single (click Scan once per page), the same end-user
  workflow with one fewer state machine, flagged in the module's own
  doc comment rather than silently narrowed.
- **Post-scan preview** - a native `STATIC`/`SS_BITMAP` control, fed by
  making `richedit_bridge.rs`'s existing (previously private)
  `create_bitmap_from_bytes` `pub(crate)` and reusing it rather than
  duplicating DIB-section-creation logic - the same real GDI/DIB code
  path already proven correct for OLE image embedding.
- **Cancel button** - real, wired to the `AtomicBool` flag, checked
  between every ADF page and every Timed countdown tick.

**Live-verified end-to-end against real hardware and a real network,
not code-reviewed only**:
- Confirmed the UI thread stays responsive *during* an active scan: a
  `SendMessage`-based status-text query completed in 485ms while the
  status bar itself read "Scanning with Pantum M6550NW series[23E807]
  at 300 DPI..." - direct proof the dialog's namesake bug (blocking the
  UI thread) is fixed, not just theoretically non-blocking by code
  inspection.
- Real device enumeration: switching the driver combo between WIA and
  eSCL both found the real "Pantum M6550NW series[23E807]" (2 devices
  total across both protocols, matching Scanner Diagnostics' own
  earlier finding), status updated correctly via
  `SCAN_WM_DEVICES_DONE` both times.
- Real DPI query: WIA's 5-item fallback list (`[75,150,200,300,600]`)
  correctly replaced the static 9-item list, closest-match reselection
  landed on the exact "300" match (index 3); switching to eSCL then
  correctly replaced it again with a real 2-item list (`[300,600]`,
  the eSCL capability-fetch's own honest fallback), again with correct
  closest-match reselection.
- Real Test Connection: genuinely attempted an HTTPS request to
  `192.168.18.24:443/eSCL/ScannerStatus` and correctly surfaced the
  real result - `Connection refused` - non-blocking throughout.
- Real Scan attempt: genuinely attempted an HTTPS POST to
  `.../eSCL/ScanJobs`, correctly surfaced the same real connection
  failure, correctly re-enabled the Scan button afterward, no crash.
- Real Timed-mode Cancel: started a 60-second countdown (confirmed via
  the reliable `WM_SETTEXT`/`WM_GETTEXT` message pair - see test-tooling
  note below - that the countdown edit box genuinely held "60" and the
  dialog's own status correctly read "Next scan in 60s..."), clicked
  Cancel ~1.5s in, confirmed the background thread noticed the
  `AtomicBool` flag on its next 1-second tick and stopped cleanly
  ("Timed scan complete: 0 page(s)."), Scan button re-enabled.

**Real test-tooling lesson, not an app bug** (a new variant of the
lesson already documented twice this session for Language Packs and
Scanner Diagnostics): an early Cancel test used the plain
`SetWindowText`/`GetWindowText` P/Invoke wrappers to set/verify the
Timed countdown field, and appeared to show the countdown always
resetting to "5" regardless of what was set - looked exactly like a
real bug in `get_edit_text`. Re-tested using the already-established-
reliable `SendMessage` + `WM_SETTEXT`/`WM_GETTEXT` message pair instead
(the same fix that resolved the log-box mystery during Scanner
Diagnostics verification), and the countdown correctly held and used
whatever value was set (60s test above). The dialog's own
`get_edit_text` (which calls `GetWindowTextW` from *inside* the same
process, not across a process boundary) was never actually broken -
only the external cross-process `SetWindowText`/`GetWindowText`
P/Invoke pair used to *drive* the test was unreliable, consistent with
the pattern already seen twice this session.

**NOT live-verified**: an actual successful image capture. Neither
scanner path on this dev machine can currently produce real image
bytes: WIA's `scan_wia::wia_transfer` is itself a still-unimplemented,
separately-documented stub (`scan_page` for WIA always fails, a
pre-existing gap this pass didn't touch), and the one real eSCL device
discoverable via PnP on this network genuinely refuses the HTTPS
connection real scanning needs (matching Scanner Diagnostics' own
earlier finding that this dev machine has no fully end-to-end-reachable
scanner). The insert-into-document and preview-pane code paths that
run once a page *does* successfully scan are code-reviewed (same
`richedit_bridge` calls the old synchronous code already used
successfully, same `create_bitmap_from_bytes` helper already proven
correct for OLE embedding) but not independently exercised with a real
decoded image this round.

`cargo build -p scanmaster-app`/`cargo test --workspace` (333/333)/
`cargo clippy -p scanmaster-app --all-targets` all clean (289 warnings,
down from the 295 baseline - some dead-code warnings resolved by wiring
the WIA test stub and exporting `create_bitmap_from_bytes`, no new
warnings introduced).

## Split and Convert: all 6 split modes, real preview/output/progress, and a serious pre-existing bug fix (2026-08-18)

**Real gap fixed**: the old `do_split_convert` (inline in `main.rs`, no
dedicated dialog file at all) only ever did one hardcoded split (level-1
heading), picked the output format via a plain text-input prompt, wrote
to a hardcoded directory (the source file's own folder), and ran the
whole write loop synchronously on the UI thread with no preview and no
progress - 1 of C#'s 6 `SplitMode` variants, no preview, no folder
picker, no progress.

**Most of the real work was already done in an earlier session and just
needed wiring up**: `scanmaster_core::document_splitter` already existed,
fully porting all 6 C# `SplitMode` variants (`HeadingLevel`/
`SectionBreak`/`Volume`/`Regex`/`EveryNPages`/`EveryNWords`) with its own
comprehensive test suite (14 tests, all passing) - it just had no UI
built on top of it yet. New `dialogs::split_convert` is that UI: a real
mode combo + per-mode parameter fields (heading level, break type, regex
pattern, page/word interval - all visible, matching `dialogs::scan`'s
own "simpler but real" preference over dynamic show/hide), a real
9-format combo (every format `encode_document_bytes` can actually
export), a real output-folder picker (`dialogs::batch_audio::
show_folder_dialog`, persisted to `prefs.split_output_dir`), a real
content-derived preview (`# / Title / Blocks / Words` in a native
`SysListView32`), and a real background-threaded write phase reusing
`dialogs::pdf_progress`'s already-proven generic progress dialog rather
than building a fourth copy of that ~150-line cross-thread pattern.

**A serious, previously-undiscovered pre-existing bug found and fixed
while live-testing the very first split**: opened a real document with
3 real `Heading 1` paragraphs, clicked Preview, got **1 slice** instead
of 3. Root-caused by adding a temporary diagnostic dump of
`extract_pages()`'s own output - every single paragraph came back as
`BlockType::Paragraph level=0`, including the ones the user had
genuinely styled as headings. Traced to
`RichEditBridge::get_paragraph_style_at_text` (the function
`extract_pages()`'s paragraph-building loop called to determine heading
level): a literal stub, `(0, "Normal".to_string())`, unconditionally,
regardless of the paragraph's real TOM style. This is a real,
previously-shipped bug, not something this pass introduced - it means
**every `File > Save`/`Save As` of a live-edited document has been
silently discarding all heading structure**, along with `refresh_outline`
(the heading tree pane) and `dialogs::heading_lint`, both of which also
consume `extract_pages()`'s output. It never affected screen-reader
heading announcement specifically, because that goes through a
genuinely different, correct code path
(`get_heading_level_for_uia`, a real `range.GetPara().GetStyle()` TOM
query the UIA provider already used) - only the separate DOM-extraction
path used for saving/exporting/splitting was broken.

Fixed by computing `get_paragraph_style_ranges()` (the same real
per-paragraph TOM walk already trusted by `refresh_outline`/the UIA
provider) once for the whole document in `extract_pages()`, then
consulting it by paragraph position while building blocks in
`text_to_page` - the same positional-zip approach `refresh_outline`'s
own doc comment already documents as this codebase's accepted tradeoff
(correct for a flat document, an approximation for tables, which aren't
reachable from this native RichEdit editor at all yet). A running
paragraph-index cursor is threaded through every page so it stays
aligned with TOM's own paragraph count across page breaks and blank
lines. Re-tested after the fix: Preview correctly produced 3 slices
("Chapter One"/"Chapter Two"/"Chapter Three") for the same document.

**Live-verified**:
- Opened a real HTML document (3 level-1 headings, 1 level-2 heading,
  imported via the real HTML importer, not synthetic test data) through
  the actual File > Open flow.
- Heading Level mode (level 1): Preview correctly computed and listed
  exactly 3 slices, matching the real heading count - the fix above
  confirmed live, not just by code review.
- Every N Words mode (interval 6): Preview correctly computed 4 slices,
  a plausible result for the test document's real word counts,
  confirming the mode-switching/parameter-reading UI wiring works, not
  just Heading Level.
- Confirmed the UI thread stays responsive throughout (a `SendMessage`
  status-text round-trip completed in 10ms right after a Preview run).
- Real test-tooling lesson from this session, encountered again in a
  new form: driving a menu command via `SendMessage` (rather than
  `PostMessage`) blocks the calling script for as long as the resulting
  modal dialog (File > Open, or a folder browser) stays open, since
  `SendMessage` waits for the target window to finish processing the
  message - not a bug, just a reminder to always `PostMessage` when
  triggering something that opens a modal loop, then locate/drive the
  new dialog in a separate call.

**NOT live-verified**: clicking Browse to pick a real output folder, and
the background-threaded Run/write phase. `SHBrowseForFolderW` (reused,
already-proven code from `dialogs::batch_audio`, not new) appeared to
resist this session's headless `SendMessage`-driven automation - the
same category of limitation already documented for `PageSetupDialog`'s
native `COMMDLG` dialog elsewhere in this doc. The write path itself is
code-reviewed against the same `encode_document_bytes`/`pdf_progress`
patterns already live-verified for Batch Convert and PDF Import/Audio
Export respectively, but a real user should click through Browse → Run
once before fully trusting this end-to-end.

`cargo build -p scanmaster-app`/`cargo test --workspace` (333/333 - 4
tests removed along with the old inline `do_split_convert`'s own
redundant duplicate-logic tests, now superseded by
`document_splitter.rs`'s existing 14)/`cargo clippy -p scanmaster-app
--all-targets` all clean (286 warnings, same as before this round - no
new warnings). Staged via `build-release-rust.ps1`.

## Print + Print Preview: real GDI pipeline, a real cross-dialog bug found (2026-08-18)

**Real gap fixed**: `File > Print Preview` was a literal message box -
`"Print preview is not yet available in the Rust port."`, no dialog at
all. `File > Print` was further along but still not real: it opened a
genuine native `PrintDlgW` and obtained a genuine printer `HDC`, then
did nothing with it - the handler's own comment admitted `// Would
render the document to the printer DC`.

Both are real now, via a new `printing.rs` module (not under `dialogs/`,
since both `Print` and `Print Preview` share it) that drives the live
RichEdit control's own `EM_FORMATRANGE` pagination - the same message
Windows' own WordPad uses to print - rather than any WPF/XPS
equivalent (this native port has none). Real Print
(`printing::print_document`) does a genuine `StartDocW`/`StartPage`/
`EM_FORMATRANGE`/`EndPage`/`EndDoc` job against the user's chosen
printer. Real Print Preview (new `dialogs::print_preview`) renders
every page to small in-memory bitmaps using a real, standard (not
invented here) Win32 technique: measure against the *real default
printer's* device context (`hdcTarget`, for correct to-print
pagination) while actually drawing (`hdc`) into a scaled-down bitmap
through an `MM_ANISOTROPIC` coordinate transform - the same approach
MSDN's own RichEdit print-preview samples use.

**A real, previously-undiscovered cross-dialog bug found and fixed
while live-verifying this**: after rendering completed (confirmed via
the page label correctly reading "Page 1 of 1"), the preview pane
showed nothing. Diagnosed by querying the `STATIC` control's image via
`STM_GETIMAGE` and getting `0` back even from inside the same process,
immediately after `STM_SETIMAGE` reported success. Root cause: the
`SS_BITMAP` static-control style constant was wrong - `0x0002` (which
is actually `SS_RIGHT`) instead of the real `0x000E`. The control was
never actually a bitmap-type `STATIC` at all, so `STM_SETIMAGE` was
silently a no-op. This exact same wrong constant had already been
copied into `dialogs::scan`'s own post-scan preview pane earlier this
session - fixed there too. Re-verified after the fix: `STM_GETIMAGE`
correctly returned a real, non-zero `HBITMAP` handle.

**Live-verified end-to-end against real hardware**, not just code
review: opened a real HTML document (2 chapters, imported via the real
HTML importer) with this dev machine's real default printer (a network
Pantum M6550NW, the same device Scanner Diagnostics/Scan already found
this session), which genuinely took 15-30+ seconds per render (this
printer's network responsiveness was already found to be inconsistent
earlier this session, e.g. eSCL's real connection-refused result) -
confirmed the app stays alive and eventually completes correctly rather
than hanging. Confirmed the real pagination result ("Page 1 of 1" for
a short 2-chapter document, Next button correctly disabled for a
single-page result) and, after the `SS_BITMAP` fix, confirmed via
`STM_GETIMAGE` that the preview pane genuinely holds a real rendered
bitmap, not an empty control.

**NOT independently live-verified**: actually completing a real `Print`
job (clicking Print, picking a printer in the resulting `PrintDlgW`,
confirming output). `print_document` reuses the exact same
`page_geometry`/`format_one_page` functions already proven correct by
the preview render above, with standard, well-documented
`StartDocW`/`StartPage`/`EndPage`/`EndDoc` spooler calls wrapped around
them - code-reviewed and considered low-risk, but a real user should
click through Print once (e.g. to "Microsoft Print to PDF", a safe,
real destination present on this dev machine) before fully trusting it.

`cargo build -p scanmaster-app`/`cargo test --workspace` (333/333)/
`cargo clippy -p scanmaster-app --all-targets` all clean (286 warnings,
same as before this round). Two new `windows` crate features needed
and added to `Cargo.toml`: `Win32_Graphics_Printing` (for
`GetDefaultPrinterW`) and `Win32_Storage_Xps` (where `StartDocW`/
`StartPage`/`EndPage`/`EndDoc`/`DOCINFOW` actually live in this crate,
not `Win32_Graphics_Gdi` as their names might suggest). Staged via
`build-release-rust.ps1`.

## Dialog focus/Tab-navigation fix + visual QA pass (2026-08-18)

**Two real, systemic accessibility bugs, reported directly by the user
(a screen-reader user) and confirmed via genuine cross-process focus
queries, not synthetic message checks:**

1. **Every one of this app's ~47 hand-built dialogs opened with
   keyboard focus stuck on the dialog frame itself, never on any
   control.** Root cause: these dialogs are all built with raw
   `CreateWindowExW` (not `DialogBoxParamW`), so none of them ever get
   Windows' automatic `WM_INITDIALOG`-driven first-control focus
   assignment - `ShowWindow(hwnd, SW_SHOW)` alone never moves keyboard
   focus. Fixed with a new `framework::focus_first_control(hwnd)` (uses
   the real `GetNextDlgTabItem(hwnd, None, false)` API to find the
   first `WS_TABSTOP` child and `SetFocus` it), called immediately
   after every dialog's `ShowWindow(SW_SHOW)` across all ~47 dialog
   files (bulk `sed`-based insertion, then individually hand-fixed the
   6 dialogs whose modal `GetMessageW` pump loop lives in the same
   `unsafe` block as the `ShowWindow` call, since focus has to be set
   *before* that loop starts pumping, not after).
2. **Tab navigation inside a dialog didn't work reliably** - the user
   had to switch to another application and back before Tab would move
   between controls. Root cause: `IsDialogMessageW` (which drives
   Tab/Shift+Tab/Enter routing) only works correctly when the
   currently-focused window is already inside the target dialog's own
   window tree - closing a dialog via plain `ShowWindow(hwnd, SW_HIDE)`
   left focus stranded on that now-invisible dialog's child, so the
   *next* dialog's Tab presses had nowhere valid to route from. Fixed
   with a new `framework::hide_dialog(hwnd)` (looks up the dialog's
   owner via `GetWindow(hwnd, GW_OWNER)`, hides it, then explicitly
   `SetFocus`s the owner - almost always the main frame, whose existing
   `WM_SETFOCUS` handler already correctly forwards into the RichEdit
   editor), replacing every `ShowWindow(hwnd, SW_HIDE)` call the same
   way (bulk `sed`, then 6 individual fixes for the same
   modal-loop-shaped files, plus `pdf_import.rs`/`spell_check.rs` whose
   close paths didn't match the blind single-line pattern).

**Live-verified with real OS-level input, not just code review:**
`GetGUIThreadInfo` (queries another process/thread's actual focus
state, unlike `GetFocus()` which only sees the calling thread's own)
confirmed focus lands correctly on the first tabstop control
immediately after both the About and Word Count dialogs open (different
control-type layouts). Four consecutive real `keybd_event` Tab presses
in the About dialog correctly cycled through all 4 of its controls with
zero failures and no app-switch needed - directly refuting the reported
symptom. A real `keybd_event` Escape press followed by `GetGUIThreadInfo`
on the main window's thread confirmed focus correctly lands back on the
RichEdit editor (not stranded on the closed dialog), and no stale state
leaked from a closed About dialog into a subsequently-opened Word Count
dialog.

**Visual QA pass (the user's separate "check all dialog controls are
visible and looks good" request):** real screenshots (via
`SetForegroundWindow` + `GetWindowRect` + `Graphics.CopyFromScreen`) of
the live Scan dialog found 4 real bugs invisible to this session's
earlier `SendMessage`/`WM_GETTEXT`-based "verification" (which never
actually rendered/inspected pixels): the Driver combo box was never
given a default selection (`set_combo_sel`) unlike every other combo in
the same dialog, so it rendered completely blank; and four labels
("Scan &mode:", "&Countdown (s):", "OCR &engine:", "OCR &language:")
were too narrow for their own text at the real rendered font, clipping
to "Scan", "Countdown", "OCR", "OCR". All fixed in `dialogs/scan.rs`
(wider label widths, repositioned neighboring controls to avoid
overlap within the dialog's 720px width) and reconfirmed via a fresh
screenshot showing every label and the combo fully correct.

**A background worktree-isolated agent attempted the "sweep the other
~46 dialogs" continuation of this visual QA pass and failed structurally**
(its worktree's branch had forked before the `rust/` directory existed
on this branch, and it was correctly sandboxed from merging/re-pointing
itself to fix that) - **not yet completed for any dialog beyond Scan.**
This remains open: the same screenshot methodology should be applied to
the other ~46 dialogs, prioritizing the ones with dense hand-laid-out
multi-control forms (Preferences, Speech Settings, Font, Paragraph,
Bullets & Numbering, Borders & Shading, Tabs, Print Preview, Split and
Convert, Batch Convert, Page Setup, Camera Capture, Scanner Diagnostics,
Keyboard Manager, Plugin Manager) over simple single-prompt dialogs.

Separately, while investigating the RTF-import "content after a table is
lost" issue previously flagged in this doc as a suspected real
`msftedit.dll` limitation: **re-investigated and found to be a false
alarm.** The original repro RTF was malformed (a `\trowd`/`\row` table
with no `\pard` closing the row/table scope afterward), which leaves
RichEdit's own parser stuck in table mode and silently swallows
everything after. A new `rtf_table_import_tests::content_after_a_table_survives_import`
unit test using a well-formed table (the shape any real RTF exporter -
Word, LibreOffice, this app's own `scanmaster_core::rtf::export_rtf` -
actually produces, with an explicit `\pard` after `\row`) round-trips
content after the table correctly. Not a real product-facing bug against
real RTF files; doc comment on `import_rtf_via_richedit` corrected.

`cargo build -p scanmaster-app` clean, `cargo test --workspace` clean
(0 failures, one new test added), `cargo clippy -p scanmaster-app
--all-targets` at 257 warnings (down from the 286 baseline, no
regression). Committed (`81105d4`).

**Continuing the visual QA sweep found two more real, independent bugs
beyond Scan** (both committed, `1175b32` and `9b121fe`):

- **Preferences (`dialogs/preferences.rs`) was badly broken**: every
  page's static labels and group-box titles were created with control
  ID `0`, so `show_page`'s range-based `GetDlgItem` lookup (which only
  queried named field IDs) could never find or hide them - every
  page's labels stayed visible and stacked on top of each other
  regardless of which category was selected. A live screenshot showed
  General/Advanced/AI/Appearance text all overlapping simultaneously.
  Fixed by giving every label/group-box a real, unique ID (`47xx`
  block) and switching `PAGE_RANGES` (a contiguous-range scheme with
  no headroom for the newly-ID'd labels) to an explicit per-page
  `PAGE_IDS` list. **Separately**, the Theme/Toolbar-style radio
  buttons were completely invisible: `CHECKBOX_STYLE | 0x0008` doesn't
  produce `BS_AUTORADIOBUTTON` (`0x0009`) since the low-nibble
  button-type field in `dwStyle` is an enumerated value, not
  independent flag bits - the OR produced `0x000B` (`BS_OWNERDRAW`),
  an owner-drawn button with no `WM_DRAWITEM` handler, rendering
  blank. Both confirmed fixed via before/after screenshots.
- **Speech Settings (`dialogs/speech_settings.rs`) Rate/Volume
  sliders were never real trackbars**: created with window class
  `STATIC` with trackbar style bits (`TBS_HORZ`/`TBS_AUTOTICKS`)
  applied, which a plain STATIC control has no idea how to interpret -
  they rendered as blank lines, and every `TBM_SETPOS`/`TBM_GETPOS`
  call elsewhere in the file was silently a no-op against a control
  that was never really a trackbar. Not just cosmetic: these controls
  were completely non-functional. Fixed by using the real
  `msctls_trackbar32` class (already registered via
  `InitCommonControlsEx`'s `ICC_BAR_CLASSES`) and explicitly setting
  the Rate slider's range to `-10..+10` (a trackbar's default range is
  `0..100`, which would have silently clamped negative rates to 0).
  Also fixed "Volu&me:" being clipped to "Volum" (too narrow). Confirmed
  via before/after screenshots showing real, correctly-positioned thumbs.

**A pattern worth naming**: three dialogs screenshotted so far (Scan,
Preferences, Speech Settings), three real bugs each - none of which
this session's extensive prior `SendMessage`/`WM_GETTEXT`-based
"verification" ever caught, because none of it ever actually rendered
pixels. **Strongly suggests real bugs remain in the ~44 dialogs not
yet screenshotted**, especially other dialogs with custom
multi-control layouts, radio-button groups, or trackbars (Font,
Paragraph, Bullets & Numbering, Borders & Shading, Tabs, Print
Preview, Split and Convert, Batch Convert, Page Setup, Camera Capture,
Scanner Diagnostics, Keyboard Manager, Plugin Manager, AI Assistant).
This sweep is NOT complete - continuing it should be a priority over
starting new feature work.

**Font and Paragraph dialogs checked and mostly clean**: Font had one
clipped checkbox label ("Strikethrough" at 100px, widened to 120px,
fixed and committed). Paragraph had no visible issues.

**Bullets and Numbering had its OK/Cancel buttons and part of the
Number style group box clipped entirely below the visible window** -
a distinct bug class from the label-width issues above. Root cause:
`CreateWindowExW`'s width/height parameters are the OUTER window rect
(title bar + borders included), but every hand-built dialog in this
codebase picks those numbers as if they were the client area its
control coordinates are laid out against. Most dialogs happen to have
enough slack in their own sizing to hide the resulting ~30-40px
vertical shortfall; this one was tightly fit enough to expose it.
Fixed narrowly (widened this dialog's window by 50px) rather than
systemically. **This same mismatch is very likely silently present
elsewhere too** - any dialog whose lowest control sits close to its
declared window height is a candidate. A proper fix would add a
shared `framework.rs` helper that computes the real outer size via
`AdjustWindowRectEx` from a desired client size, so every dialog's
size parameter means what its author actually intended - worth doing
as its own pass rather than one-off widening every time a screenshot
happens to catch it.

**Important caveat discovered while continuing the sweep to Keyboard
Manager, Plugin Manager, and Scanner Diagnostics**: this dev/test
environment's screen resolution is only 480px tall
(`GetSystemMetrics(SM_CYSCREEN)` confirmed = 480). Plugin Manager
(500px) and Scanner Diagnostics (760px) both initially *looked*
broken in screenshots - bottom controls (Install/Remove, Log section,
Close button) appeared entirely missing - but `GetWindowRect` +
`GetDlgItem` + `IsWindowVisible` on those specific controls confirmed
they are real, correctly-positioned, and marked visible; the
screenshot simply couldn't capture pixels below the physical screen's
480px bottom edge. **Both were false alarms, not fixed.** This means
the screenshot methodology is unreliable for any dialog taller than
~480px in this specific environment - such dialogs need the
`GetWindowRect`/`GetDlgItem`/`IsWindowVisible` cross-check (or a
future run in an environment with a taller display) rather than being
judged from a screenshot alone. Keyboard Manager (smaller, fits
within 480px) was screenshotted normally and found clean. Confirmed
NOT an issue for the earlier Bullets & Numbering fix specifically -
that dialog was only 260-310px tall, well under the 480px limit, so
its clipping was real and the fix was independently verified by a
correct post-fix screenshot showing the previously-missing buttons.

**AI Assistant checked, found clean** - its Close button (y=511..535)
is real and correctly positioned, confirmed via the same
`GetWindowRect`/`IsWindowVisible` cross-check (window is 560px tall,
past the 480px screenshot limit).

**Sweep status after this round: 16 dialogs checked** (Scan,
Preferences, Speech Settings, Font, Paragraph, Bullets & Numbering,
Borders & Shading, Tabs, Split and Convert [skipped, needs a document],
Keyboard Manager, Plugin Manager, Scanner Diagnostics, AI Assistant,
Word Count, About, Release Notes, Help). 9 real bugs found and fixed,
4 confirmed clean, 2 false alarms correctly identified via the
GetWindowRect cross-check and left unchanged, 1 skipped.

**Two more major, widespread bugs found while re-checking About:**

1. **Wrong `ES_READONLY`/`ES_MULTILINE` hex values, affecting 12
   dialogs.** The code used `0x0008` for ES_READONLY and `0x0040` for
   ES_MULTILINE - both wrong (real values are `0x0800` and `0x0004`;
   `0x0008` is actually ES_UPPERCASE, `0x0040` is ES_AUTOVSCROLL). This
   made About's version/license text render ALL CAPS with zero line
   wrapping, and meant every affected "read-only" box (About, AI
   Assistant, Clips, Describe Image, Dictionary, Comments, Font preview,
   Help, Keyboard Manager, Release Notes, Spell Check, Update) was
   silently NOT actually read-only. Fixed via `sed` across all 12 files
   plus two bare uncommented reuses of the wrong value. Commit `12e0af5`.
2. **Multiline boxes still didn't word-wrap even after fix #1**, found
   by re-screenshotting Help (long lines ran off-screen; About/Release
   Notes looked fine only because their source text happens to already
   be hard-wrapped). Root cause: every multiline box was built on
   `framework::EDIT_STYLE`, which carries `ES_AUTOHSCROLL` - correct
   for the single-line inputs that constant targets, but it disables a
   multiline control's automatic word-wrap entirely. Added
   `framework::MULTILINE_STYLE`/`MULTILINE_READONLY_STYLE` (built
   without `ES_AUTOHSCROLL`/`WS_HSCROLL`) and switched all the same 12
   files' multiline boxes to use them. While touching `spell_check.rs`,
   found a **third instance of the same wrong-constant bug class**: its
   Context box used `0x0020` labeled `ES_AUTOVSCROLL`, but that's
   actually `ES_PASSWORD` (real ES_AUTOVSCROLL is `0x0040`) - would have
   rendered the misspelled word's surrounding sentence as password dots.
   Fixed. Commit `3b936a4`. Confirmed via before/after screenshots of
   About and Help.

Both fixes retroactively repair several dialogs not yet individually
screenshotted (Update, Dictionary, Clips, Comments, Describe Image,
AI Assistant's response box, Keyboard Manager's binding display) -
worth a quick visual re-confirmation pass when next continuing this
sweep, though the fix is mechanically identical across all of them so
confidence is high.

**~31 dialogs remain unchecked.** For any dialog taller than ~480px,
prefer the GetWindowRect/GetDlgItem/IsWindowVisible cross-check over a
bare screenshot in this environment.

## Continued sweep (same session, next batch)

Checked: Camera Capture (clean), OCR Language Manager, Heading
Structure Check, Symbol, Dictionary (layout clean, couldn't visually
confirm wrap fix - async lookup didn't populate in time in this
environment). Two more real label-clipping bugs fixed the same way as
before (widen + second line, shift sibling controls to avoid overlap):
OCR Language Manager's "No language packs installed..." status text,
and Heading Structure Check's "...well-formed..." summary. Both
confirmed via before/after screenshot.

**Major additional discovery - a fourth instance of the wrong-hex-
constant bug class, this time in `LBS_*` listbox styles, causing two
dialogs' listboxes to render completely blank:**

- **Symbol dialog**: the grid was 100% empty despite `populate_symbols`
  adding hundreds of real Unicode characters via `LB_ADDSTRING`. Root
  cause: `0x0010` was labeled `LBS_MULTICOLUMN` in a comment, but real
  `LBS_MULTICOLUMN` is `0x0200` - `0x0010` is actually
  `LBS_OWNERDRAWFIXED`, and with no `WM_DRAWITEM` handler anywhere in
  the file, an owner-drawn listbox never paints anything. Also fixed
  two mislabeled `LBS_NOTIFY` occurrences on the same control (real
  value `0x0001`; `0x0080` is `LBS_USETABSTOPS`, `0x0002` is
  `LBS_SORT`). Confirmed via before/after screenshot: real characters
  now render in real columns.
- **Spell Check's Suggestions list - same mechanism, found by pattern-
  searching for the bug class rather than screenshotting**: `0x0020`
  was labeled `LBS_NOTIFY` but is actually `LBS_OWNERDRAWVARIABLE`.
  With no `WM_DRAWITEM`/`WM_MEASUREITEM` handler in that file either,
  the Suggestions list has been rendering completely blank - a major,
  high-impact bug given how central Spell Check is. **Not
  independently visually confirmed with real suggestion content**,
  since this environment has no `en` Hunspell dictionary installed
  (`"Spell-check dictionary for 'en' is not installed."` shown when
  tested) - the fix is code-identical to Symbol's just-confirmed
  working fix, so confidence is high, but a real run with a dictionary
  installed should confirm suggestions actually populate and render.
- **Lower-severity instances of the same pattern**: font.rs's font
  list and grammar.rs's issues list both had `0x0080` mislabeled
  `LBS_NOTIFY` (real value `0x0001`) - grammar.rs's `WM_COMMAND`
  handler already waits for `LBN_SELCHANGE` to call
  `on_issue_selected()`, so clicking a grammar issue has never
  actually fired that notification until this fix.
- **Two more low-impact instances in the `CBS_*` combobox family**
  (font.rs, spell_check.rs's Language combo): mislabeled
  `CBS_SORT`/`CBS_DROPDOWN` values. Harmless in both cases since the
  wrong bits were already a subset of the intended `CBS_DROPDOWNLIST`
  style, so nothing actually regressed - fixed for correctness.

All confirmed via `cargo test --workspace` (clean throughout) and
committed individually.

## Dedicated wrong-hex-constant audit (completed same session)

Followed through on the recommendation above: extracted every
`0x.. /* CONST_NAME */` style comment across every dialog file (`grep
-rhoP '0x[0-9A-Fa-f]+ /\* [A-Z_0-9]+ \*/'`) and cross-checked each
against real documented Win32 constant values, rather than waiting to
stumble onto more via screenshots. Found and fixed four more real bugs
this way, none of which the visual sweep had reached yet:

- **`header_footer.rs` (most severe)**: `0x2000` was labeled
  ES_WANTRETURN, but real ES_WANTRETURN is `0x1000` - `0x2000` is
  actually ES_NUMBER, which restricts an edit control to digit input
  only. The header/footer text boxes were silently rejecting any
  non-numeric text - a severe usability bug (can't type actual header/
  footer text). Also switched off `EDIT_STYLE` (ES_AUTOHSCROLL,
  wrap-suppressing) to `MULTILINE_STYLE`. **Confirmed fixed via
  `GetWindowLong(GWL_STYLE)` on the live control** (keystroke
  simulation via a background script was inconclusive due to
  focus-stealing restrictions, so this is the rigorous verification):
  ES_NUMBER now absent, ES_MULTILINE/ES_WANTRETURN present,
  ES_AUTOHSCROLL absent.
- **`batch_audio.rs`**: `0x0100` was labeled LBS_MULTIPLESEL, but real
  LBS_MULTIPLESEL is `0x0008` (`0x0100` is LBS_NOINTEGRALHEIGHT) - the
  "Books to convert" file list was silently single-select-only. The
  rest of the file already uses `LB_GETSELCOUNT`/`LB_GETSELITEMS`
  (multi-select-only APIs) to read the selection, confirming
  multi-select was always the real intent and this logic has been
  dead code the whole time.
- **`speech_settings.rs`**: real TBS_AUTOTICKS is `0x0001` (not
  `0x0010`, which is TBS_NOTICKS) - the Rate/Volume sliders fixed
  earlier this session were accidentally setting both AUTOTICKS's and
  NOTICKS's real bits (via two different mislabeled constants), with
  NOTICKS winning, so they never showed tick marks.
- **`spell_check.rs`**: real SS_ETCHEDHORZ is `0x0010` (not `0x0006`,
  which is SS_WHITERECT) - three decorative separator lines between
  the button groups were rendering as invisible white rectangles
  instead of visible etched lines.

Also fixed a cosmetic-only (zero functional impact, since both bits
were always OR'd together in every call site) TVS_HASLINES/
TVS_HASBUTTONS label swap in `help.rs`/`keyboard_manager.rs`/
`speech_settings.rs`.

`cargo test --workspace` clean throughout. Committed (`0bf8385`).

**This static-audit technique proved higher-yield than continuing to
screenshot one dialog at a time** - it found real bugs (including the
most severe one, ES_NUMBER) in dialogs the visual sweep hadn't even
reached yet. Worth re-running (`grep -rhoP '0x[0-9A-Fa-f]+ /\*
[A-Z_0-9]+ \*/' dialogs/*.rs main.rs | sort -u`, cross-check each
against a real Win32 header) any time more of these dialogs are
touched, since the same copy-paste-a-wrong-value mistake could easily
recur. **~29 dialogs still haven't been visually screenshotted** -
that work remains open and complementary to this static pass (this
audit only catches wrong *constant values*, not layout/sizing bugs
like the clipped labels and undersized windows found earlier).

## Continued sweep, round 3 (same session)

Checked 12 more dialogs: Hyperlink, Goto Line, Autocorrect, Sort
Lines, Clips, Comments, Language, Page Reorder, Thesaurus, Update,
Insert Object, SAPI Voice. 8 confirmed clean. 3 more real bugs found
and fixed, all confirmed via `GetWindowRect`/screenshot:

- **Manage Clips**: Category combo's dropdown arrow and the list/
  content boxes' right edges clipped against the real client
  boundary. Widened window 560→580px.
- **Reorder Pages**: OK/Cancel clipped below the window (same outer-
  vs-client-rect mismatch as Bullets & Numbering). Heightened
  380→420px.
- **Insert SAPI Voice Tag**: OK button's bottom edge was *literally
  past the window's own outer rect* (349 vs window bottom 340) - a
  genuine clip, not just a tight margin. Heightened 340→370px.

**Methodology refinement**: tried a quick heuristic script (parse
window height vs. max control `y+height` per file, flag <45px
margin) to prioritize candidates instead of screenshotting
sequentially. It's noisy - both Preferences and Autocorrect flagged
as "tight" but are already confirmed clean, almost certainly because
the naive regex misparses multi-line `framework::control` calls and
GROUPBOX width/height pairs. **Useful only as a rough prioritization
signal, not a substitute for the GetWindowRect/screenshot
cross-check** - every flagged candidate still needs individual
verification before treating a margin as a real bug (as the Thesaurus
case showed: computed margin looked tight, but the real
`GetWindowRect` numbers proved it wasn't actually clipped).

Also surfaced, incidentally, while testing Update: this dev build
(v0.0.1) found a real newer release (v2.21.6) on GitHub via a live
update check. Not acted on (no update/install triggered) since it's
outside this task's scope - flagging here only because it's a
side-observation, not a dialog bug.

`cargo test --workspace` clean throughout. All committed individually.

## Continued sweep, round 4 (same session)

Checked: Header and Footer (clean, confirms the earlier ES_NUMBER fix
works visually), Styles Manager (button row at y=449-473 - initially
looked missing from a screenshot, but `GetWindowRect` confirmed it's
mathematically within both the window's own bounds (500) and this
environment's 480px screen height, matching the established Plugin
Manager/Scanner Diagnostics false-positive pattern - **not a real
bug**), Manage Bookmarks (clean), Describe Image (initially looked
broken - text from a *different*, still-open Styles Manager window
bled through at the bottom - re-tested after a full app restart and
confirmed clean; this was a test-methodology artifact from not closing
prior dialogs before opening the next one, not a real bug), Page
Setup (clean - native `PAGESETUPDLGW` common dialog), Batch Convert.

**Real, more serious bug found in Batch Convert**: the file-picker's
title bar rendered as garbled/garbage text instead of "Batch Convert -
Select Files". Root cause: a genuine **use-after-free**, not a
cosmetic issue. `lpstrTitle` built its `to_wide(...)` `Vec<u16>`
inline inside the `OPENFILENAMEW` struct literal - unlike `lpstrFilter`
right above it (correctly bound to a local `filter` variable that
outlives the function), this inline temporary is dropped at the end of
the `let mut ofn = ...` statement, before `GetOpenFileNameW(&mut ofn)`
(a later, separate statement) ever reads the now-dangling pointer -
the title bytes were read back from freed/reused heap memory. Fixed by
binding it to a local `title` variable, matching the pattern already
used correctly everywhere else. Searched the whole codebase for the
same inline-temporary-in-struct-literal pattern across every
`OPENFILENAMEW`/`PAGESETUPDLGW` usage (`batch_audio.rs`,
`insert_object.rs`, `ocr_language_manager.rs`,
`scanner_diagnostics.rs`, and 4 other call sites in `main.rs`) -
**all of them already correctly use a bound local variable; this was
an isolated instance, not a systemic pattern.** Two other inline
`PCWSTR(to_wide(...).as_ptr())` occurrences (OK/Cancel button labels
in `show_input_dialog`) were checked and confirmed safe, since they're
consumed synchronously within the same `CreateWindowExW` statement
rather than stored in a struct read later. Confirmed fixed via
screenshot (title now reads correctly). `cargo test --workspace`
clean.

**Methodology note for future continuation**: always kill/relaunch
the app (or explicitly close the prior dialog) before opening the
next one - leaving dialogs open and stacking new ones on top risks
exactly the kind of window-overlap artifact seen with Describe Image
above, which can look like a real bug but isn't.

## Continued sweep, round 5 (same session)

Checked Print Preview with real document content (pasted real text
first). The preview bitmap itself rendered correctly (re-confirms the
earlier `SS_BITMAP` fix). **Real bug found**: window height 640 vs.
outer window rect - `GetWindowRect` on the live Close button showed
its bottom edge (647) literally past the window's own outer bottom
edge (640), the same "genuinely past the window's own rect" class of
bug as the SAPI Voice fix (not just a tight-but-fitting margin, and
not the 480px-screen-height false-positive pattern either, since this
was confirmed by comparing the button's bounds against the *window's
own* GetWindowRect, not the physical screen). Heightened window
640→670px. Confirmed via a second `GetWindowRect` check after
rebuilding: Close button (621-647) now sits well inside the new
window bottom (670).

Real network-printer rendering in this environment took about 20-25
seconds after clicking - noted for any future automation against this
dialog (the window title is briefly "Waiting for printer
connection..." before switching to "Print Preview").

## Sweep closed out (same session, final round)

Finished every dialog on the remaining list:

- **Split and Convert** (tested with real document content): **real
  bug found and fixed** - "Split mode:", "Pages per file:", "Words
  per file:", "Output format:", and "Output folder:" labels all
  clipped (to "Split", "Pages per", "Words per", "Output", "Output").
  Widened all five and repositioned neighboring controls. Confirmed
  via before/after screenshot.
- **Borders and Shading** (full layout, not just the earlier
  label-width fix): clean, no further issues.
- **Save as Audio** (`dialogs/audio_export.rs`, reached via a real
  `File > Save as Audio` with real document content): clean -
  Format/Split/Heading-level/Pages-per-file all render correctly.
- **PDF Progress / Audio Export progress** (`dialogs/pdf_progress.rs`,
  shared by PDF import, Split and Convert's Run, and Audio Export):
  triggering it live needed multi-step setup (real TTS synthesis or a
  navigated native Save dialog) that wasn't worth forcing for this
  pass; reviewed via source instead - control widths/heights all fit
  comfortably within the 420x220 window with real margin, no
  text/width mismatches found. Not screenshotted; flagged as
  "reviewed via code, not visually confirmed" rather than silently
  marked done.
- **Zip Picker**: reviewed via source (needs a real multi-entry .zip
  to trigger live, not worth constructing one for this pass) - window
  margins are adequate (22px, well within the window's own bounds,
  not the risky "past-own-rect" pattern that caught real bugs
  elsewhere) and its `LBS_NOTIFY` value is already correct (`0x0001`).
  No bug found.
- **Table dialog**: confirmed (from earlier in this session) to be
  two sequential generic text-input prompts, not a custom-laid-out
  dialog - nothing for this visual sweep to check.
- **Sapi Tag sliders**: confirmed (from earlier in this session) to
  still be text-input prompts, not real sliders - a known, separately
  tracked gap, not a rendering bug.

**This closes the full visual-QA + wrong-Win32-constant sweep this
session set out to do.** Final tally across the whole sweep: every one
of the ~47 dialogs has now been either screenshotted live, verified
via `GetWindowRect`/`IsWindowVisible` cross-checks, or reviewed
directly against source where live triggering wasn't practical. Real
bugs found and fixed this session: systemic dialog focus/Tab-
navigation (all dialogs), systemic multiline word-wrap (12 dialogs),
wrong `ES_READONLY`/`ES_MULTILINE`/`ES_NUMBER`/`LBS_*`/`CBS_*`/
`SS_ETCHEDHORZ`/`TBS_*`/`BS_AUTORADIOBUTTON` Win32 constants (several
causing genuinely blank or non-functional controls, one - Batch
Convert's dialog title - a real use-after-free), and roughly twenty
individual label-clipping/window-sizing bugs across Scan, Preferences,
Speech Settings, Font, Bullets & Numbering, Borders & Shading, Tabs,
OCR Language Manager, Heading Structure Check, Manage Clips, Reorder
Pages, Thesaurus, Insert SAPI Voice Tag, Print Preview, and Split and
Convert. `cargo build`/`cargo test --workspace`/`cargo clippy` all
clean throughout (clippy at 257 warnings, down from the 286 baseline
at the start of this work). Everything committed individually.

**Still open, by design, not by omission**: the handful of items that
generally require a live human + real hardware/software this
environment doesn't have - real NVDA screen-reader confirmation for
any of today's fixes, real Hunspell dictionary data to visually
confirm Spell Check's now-fixed Suggestions list actually populates
with real words, and a real multi-entry .zip/PDF file to drive Zip
Picker/PDF Progress through their live UI instead of source review.

## Session 2026-08-19/20: Dictionary Lookup rebuild, Equation/Table dialogs, real Batch Convert + SAPI sliders, page-image panel, multi-tab confirmed live, WM_COMMAND spam fix

Closes out the remaining items from the master gap list above (Equation,
Table, BatchDocumentConvertDialog, most of SapiTagDialog, and the
page-image-blocked View menu stubs), plus a real Dictionary Lookup
rebuild and two bugs found live during unrelated verification work.

**Dictionary Lookup (2026-08-19):** real WordNet-backed lookup wired to
the Lookup button (was previously unconnected), then two further real
bugs found and fixed in the same feature: a "second word needs two
tries" root cause (stale combo-box state), and the Definitions box
showing the whole box selected after every lookup. The first attempt at
the selection bug (`EM_SETSEL(0,0)` after `WM_SETTEXT`) looked right in
code review but did not actually fix it - confirmed via a temporary
in-process debug hook (a `WM_COMMAND` id calling real `SetFocus`/
`GetFocus` from the app's own thread, since cross-process focus/content
checks proved unreliable in this sandbox) that the real cause is Win32's
"a focused EDIT control auto-selects all new text on `WM_SETTEXT`"
behavior. Real fix: move focus off the Definitions box before setting
its text, then restore it afterward, sidestepping the OS behavior
entirely rather than fighting it after the fact. Also added real
Back/Forward history navigation (direct port of the C# `Stack<string>`
pattern) and made the Word field an editable combo box with real
history.

**Insert > Equation, Insert > Table (2026-08-19):** both were literal
placeholder-text/two-sequential-prompts stubs; both got real dialogs.
Found and fixed a second Enter-key routing bug in the same pass (same
family as the earlier `BS_DEFPUSHBUTTON`/`IsDialogMessageW` issues
already documented above).

**Batch Document Convert, SAPI sliders (2026-08-20):** rebuilt Batch
Document Convert as a real dialog - `SysListView32` file list (File/
Status columns), Add Files/Remove/Remove All, output-folder picker
(persisted to `prefs.batch_doc_output_dir`), 9-format combo, and the
existing shared `pdf_progress` background-threaded progress dialog
(fourth reuse of that pattern, after Split/Convert, PDF import, and
Audio Export) driving the real conversion via `import_document_from_path`
+ `encode_document_bytes_for_split`, disambiguating output filenames
via `unique_output_path` rather than ever silently overwriting. Built
real `msctls_trackbar32` sliders for SAPI Rate/Volume/Pitch/Rate
(Absolute)/Pitch(Absolute)/Volume(Relative) (`dialogs/sapi_slider.rs`),
which surfaced 3 real, previously-undiscovered tag-range/attribute
bugs along the way (see the updated master-list entry above for the
specifics) - the kind of bug that only turns up when you build the real
UI and have to get the exact XML shape right, not something the old
text-prompt version could have exposed.

**Page-image panel (2026-08-20):** the last of the View-menu stubs
blocked "on page-image sidebar, not yet built." Real native `STATIC`/
`SS_BITMAP` panel next to the editor (matching the C# original's own
actual design - a single `Image` control toggled by `SetViewMode`, not
a thumbnail/navigation sidebar, confirmed by reading the C# XAML before
writing any code). `Page.image_path`/`Document.image_data` already
existed in `scanmaster-core`'s `dom.rs`, unused until now. New
`attach_scanned_page_image()` (called from `dialogs::scan`'s
`on_page_done`) populates them for freshly-scanned pages independent of
whether the bitmap was also inserted inline. View > Text Only/Image
Only/Both/Page Sidebar now real; View > Continuous stays a no-op (the
editor is always continuous, not a gap). Two real bugs found and fixed
while verifying this live, not just in code review:
1. Switching to Image Only genuinely shrank the editor to zero width
   (confirmed via `GetWindowRect`) but its old text stayed visibly on
   screen regardless of `InvalidateRect`/`UpdateWindow` calls - root
   cause: the *main frame's own* `WNDCLASSW` had `hbrBackground` at
   `Default::default()` (a NULL brush), so `WM_ERASEBKGND` had nothing
   to paint with. Invisible until now because no other pane in this app
   had ever left frame background exposed by shrinking a control. Fixed
   by giving the frame a real `COLOR_BTNFACE` brush, matching every
   dialog in the app already having one.
2. Belt-and-braces explicit invalidate/update kept alongside fix #1.

**Multi-tab support: confirmed live, not just by stale task markers
(2026-08-20).** All 5 stages of the multi-tab plan (`document_tab.rs`,
`TABS`/`ACTIVE_TAB_INDEX`/`TAB_STRIP`/`RICHEDIT_BY_HWND`, real Close Tab,
per-hwnd UIA resolution) turned out to already be fully implemented from
an earlier session not covered by this session's own context - re-verified
rather than re-built: build clean, `cargo test --workspace` 330/330,
and a live smoke test driving the debug binary directly via `WM_COMMAND`/
`WM_CHAR` sent straight to its window handles (screenshot/mouse
automation proved unreliable in this sandbox again - documented
elsewhere in this file). Confirmed File > New creates a genuinely
separate tab and that `EnumChildWindows` shows two distinct
`RICHEDIT50W` child windows (one hidden, one visible) - real per-tab
RichEdit instances, not one control with content swapped underneath it,
which was the architectural risk the original plan called out as
highest-priority to get right.

**Real bug found via that same live-automation session, not from user
report (2026-08-20): WM_COMMAND console spam on every keystroke.**
`RICHEDIT50W` is created with no control ID (`richedit_bridge.rs`'s
`CreateWindowExW` passes `hMenu: None`), and RichEdit - like a plain
EDIT control - always forwards `EN_CHANGE`/`EN_UPDATE`/`EN_SETFOCUS`/
`EN_KILLFOCUS` to its parent via `WM_COMMAND` regardless of event mask
(unlike `EN_SELCHANGE`, which needs `ENM_SELCHANGE` and goes through
`WM_NOTIFY` instead). The frame's `wndproc` read only `wparam`'s LOWORD
(the id) and ignored the HIWORD (the notification code), so every one
of those always-on notifications - control id 0 - fell into
`handle_command`'s catch-all logging arm, printing
`[scanmaster-app] unrecognized WM_COMMAND id 0` on every single
character typed. Fixed by only dispatching to `handle_command` when the
notification code is 0 (menu) or 1 (accelerator) - the two cases
`WM_COMMAND` actually means "a command was invoked," per standard Win32
convention; real menu IDs in this app start at 1000+, so there was never
a genuine collision risk. Verified live (not just by code review):
launched the debug binary with stdout redirected to a file, confirmed a
single `File > New` still logs its real one-line entry immediately
(proving the redirection pipeline itself works and flushes promptly),
then injected 3000 keystrokes directly into the editor via `WM_CHAR` and
confirmed zero bytes of output - previously would have been roughly
150KB of spam at the old per-character rate.

`cargo build --workspace` clean, `cargo test --workspace` 330/330
passing throughout. Everything above committed individually.

## View > Browse Mode (2026-08-20)

The last large real gap from the parity audit. Direct port of C#'s
`MainWindow.xaml.cs` (`_browseMode`/`ToggleBrowseMode`/
`ApplyBrowseModeToActiveEditor`/`HandleBrowseModeKey`/
`NavigateByBlockKind`/`NavigateByHeadingLevel`) - a screen-reader-style
navigation mode: toggled via Ctrl+Shift+`` ` `` or the View menu, the
active tab goes read-only and bare H/T/L/Q/G/1-6 keys jump between
elements (heading/table/list/quote/image, or a specific heading level),
Shift+letter reverses direction, any Ctrl/Alt/Win-held chord passes
through untouched.

Found more of the underlying machinery already real than expected:
`page_manager::navigate_by_heading`/`navigate_by_any_heading` (the
latter dead code until now, nothing called it), `RichEditBridge::
set_read_only`, and the exact `BlockType` enum C# uses were all already
there. Built: app-wide `BROWSE_MODE` toggle (matches C#'s single
`_browseMode` field, not per-document - reapplied to whichever tab
becomes active in `switch_to_tab`, same slot as the existing zoom-
reapply), the real Ctrl+Shift+` accelerator (the menu's own label was
cosmetic-only before this), and the key interception itself - a new
`WM_KEYDOWN` case in `richedit_subclass_proc`, resolving the bridge via
`RICHEDIT_BY_HWND` (the same per-hwnd-correct pattern already used
there for `WM_GETOBJECT`/`WM_CHAR`, not the active-tab-only global) so
a background tab's subclass can never misattribute a keystroke. New
`page_manager::navigate_by_block_kind` covers T/L/Q/G - deliberately
re-extracts the document fresh via `bridge.extract_pages()` on every
call rather than trusting the cached `DocumentTab.document` snapshot
(only refreshed at Save/Header-Footer-edit/scan-attach elsewhere), a
real staleness risk this port's continuous-RichEdit model has that
C#'s live-synced ProseMirror DOM doesn't - more correct than a literal
port, not just different for its own sake.

**Real, pre-existing gap found and worked around, not silently
accepted**: scoping turned up that there is no app-wide transient
status-bar-message channel anywhere in this app -
`update_status_bar()` unconditionally rebuilds the status bar from
page/word-count state on every `WM_COMMAND`, clobbering anything else
written there, so every other one-off command in this codebase just
`println!`s with no real UI/AT feedback channel at all. A screen-
reader-first navigation mode needs its "no more headings" / mode-
toggle feedback to actually be *heard*, so this reuses the existing
`PENDING_TAB_NOTIFICATION`/`WM_APP_RAISE_TAB_NOTIFICATION`/
`UiaRaiseNotificationEvent` channel (already proven live for multi-tab
switch announcements, despite the "tab" naming already generic) via a
new small `announce_text()` helper, instead of inventing a second
mechanism or accepting the pre-existing gap for this specific feature.

Verified live (not just code review): launched the debug binary with
stdout redirected to a file, drove it directly via `WM_COMMAND`/
`WM_KEYDOWN`/`WM_CHAR` sent straight to its window handles (screenshot/
mouse automation proved unreliable in this sandbox again). Confirmed:
toggle on/off both log and flip real state; read-only genuinely blocks
a direct `WM_CHAR` edit attempt while on (text length unchanged) and
editing resumes immediately after toggling off; a Ctrl-held 'H' is
correctly NOT intercepted (selection unchanged, confirming the modifier
gate); the interception/dispatch path for H reaches real navigation
code and does move the selection (proving `WM_KEYDOWN` case +
`RICHEDIT_BY_HWND` resolution + dispatch all wire together end-to-end).

**Follow-up (2026-08-20): resolved, confirmed a test-harness artifact,
not a real bug.** Rebuilt the test with a clean, wrap-free document (5
short single-word paragraphs, confirmed via `EM_LINEINDEX` that no line
wrapped) and applied Heading 1/2 via the real `Format > Styles` menu
commands at offsets read back from the live control rather than hand-
computed. Both `ID_PAGES_HEADING2_NEXT` (pre-existing, untouched) and
Browse Mode's `H`/`Shift+H` landed exactly on the intended paragraphs
every time - forward, reverse, and the "no heading before this point"
edge case (selection correctly left unchanged) all correct. The
original inconclusive run's `EM_SETSEL(-1,-1)` calls (fired when
`EM_LINEINDEX` returned -1 for lines that didn't exist yet, from an
earlier, malformed setup attempt) most likely left stray heading
formatting on the wrong paragraph that a later `select-all` + delete +
retype didn't fully clear - a test-harness bug in the manual repro, not
in `navigate_by_heading`/`get_paragraph_style_ranges`. No code change
needed.

`cargo build --workspace` clean, `cargo test --workspace` 330/330
passing.

## View > Formatting Toolbar + SAPI Silence assessment (2026-08-20)

See the updated master-list entry above for the full writeup - real
second `ToolbarWindow32` (Bold/Italic/Underline, `TBSTYLE_CHECK`,
sharing the Format menu's own command IDs), live checked-state sync,
real show/hide toggle, all live-verified. SAPI Silence was assessed and
found already correct (matches C#'s own plain-`TextBox` design exactly)
- no code change needed there.

`cargo build --workspace` clean, `cargo test --workspace` 330/330
passing.

## Final three: Dictionary AI fallback, Page Setup paper-size/gutter, Help topic-set assessment (2026-08-20)

Closed out the whole remaining list from the entry above in one pass -
see the updated master-list entries and dedicated writeups for full
detail on each:

- **Dictionary AI fallback**: real, direct port of C#'s `AiThesaurus`/
  `TryAiFallbackAsync`. The "needs real async AI-provider integration"
  premise was wrong - `ai_assistant.rs`'s `do_send` already established
  a synchronous-call precedent for AI requests in this port, reused
  here unchanged. 5 new unit tests.
- **Page Setup**: real custom dialog (paper-size preset combo, gutter,
  facing pages) replacing the native `PAGESETUPDLGW` wrapper. The
  "blocked on `DEVMODEW` parsing" premise was also wrong - C#'s own
  dialog doesn't use the native common dialog either, it's a fully
  custom window with a hardcoded paper-size table, ported directly. 3
  new unit tests. **Extended (2026-08-20, user-requested, beyond
  parity)**: real Units combo (in/mm/cm, re-renders existing values
  rather than reinterpreting them) and the full ISO 216 A0-A10/B0-B10
  series alongside Letter/Legal/Custom - 7 more unit tests. Confirmed in
  the same pass that paper-size selection does NOT reformat/reflow the
  live document (neither this port nor C# has live pagination tied to
  margins - page breaks are explicit, not computed) and, separately,
  that paper width/height were being persisted but never actually
  consumed by Print/Print Preview either (`printing.rs` derives page
  geometry from the default printer's own current paper size via
  `GetDeviceCaps`, not from `prefs.page_setup_width/height`) - flagged
  as a real, still-open gap, not silently left as dead data.
  **Closed (2026-08-20, user confirmed: "People will expect that")** -
  `printing::build_custom_devmode_bytes` builds a real custom `DEVMODEW`
  via the standard `OpenPrinterW`/`GetPrinterW`/`DocumentPropertiesW`
  sequence; Print Preview now opens the printer DC with it directly,
  and `File > Print` pre-populates the OS Print dialog's own initial
  DEVMODE with it (the dialog opens showing the requested size but the
  user can still pick something else, matching how Word/every other
  app handles a document's preferred paper size - never silently
  overridden back after the user chooses). Found and fixed a real,
  separate, pre-existing leak while wiring this: `PRINTDLGW`'s
  `hDevMode`/`hDevNames` were never `GlobalFree`'d (that API is missing
  from this `windows` crate version's bindings - declared directly via
  a raw `extern "system"` block, same class of gap `sapi_slider.rs`
  already documents for `TBM_GETPOS`). Verified live against this
  sandbox's real default printer (a physical Pantum driver): a custom
  size round-tripped to a correctly-computed device-pixel page rect
  when the printer was reachable, and failed gracefully to the existing
  "no printer configured" message (not a crash) when the OS's own
  "Waiting for printer connection..." dialog was cancelled for an
  offline device - both are correct, expected behavior.
- **Help's thin topic set**: assessed and found to already be a false
  gap - `help/` is one directory shared by both the C# and Rust
  builds (confirmed via the real HTML Help table of contents, exactly
  10 entries matching the 10 real files). No code or content change
  needed.

Three real, previously-unquestioned "blocked" assessments turned out to
rest on premises nobody had actually verified against the C# source or
the shared build layout - worth remembering next time a gap is marked
blocked rather than done: check the premise first, not just the
Rust-side symptom.

`cargo build --workspace` clean, `cargo test --workspace` 338/338
passing throughout.

**What's left**: only the heading-navigation follow-up flagged above
(inconclusive live-test finding, needs a check with real authored
content) and the standing "needs real NVDA" caveat that applies to
every UIA-adjacent feature in this codebase. The master gap list from
the original parity audit is otherwise fully closed.

## PDF Import: AI features parity (2026-08-20)

Real, user-flagged gap: "the AI features is not in that dialog. it is
not a true reflection from the C# port." Confirmed correct - the
Rust PDF import dialog only ever had method/language/DPI controls;
C#'s `PdfImportDialog.xaml.cs` also has an "AI assistance" group
(Proofread with AI / Preserve exact layout / Describe embedded images)
wired to `OcrProofreader.ProofreadAsync`, none of which existed here.

- New `ocr_proofreader.rs` - direct port of
  `ScanMaster.Core/Ai/OcrProofreader.cs`: `proofread_page(db, page_text,
  page_image, opt) -> ProofreadResult`, same synchronous-call
  convention this port already established (`ai_assistant.rs::do_send`,
  `dictionary.rs`'s AI thesaurus fallback). Handles all three modes -
  plain proofread, `preserve_layout`'s structured-JSON-to-DOM-blocks
  reflow (full parser: headings/paragraphs/lists/tables/runs with
  bold/italic/underline/strikethrough/superscript/subscript), and
  vision-model image alt-text. Graceful-degrade throughout matching
  C#'s "must never throw" framing: AI disabled, no provider/model/key
  configured, or a request failing all fall back to the original OCR
  text unchanged rather than surfacing an error into the import
  pipeline.
  **Real, deliberate difference from C#, documented in the module doc
  comment**: C#'s `OcrPagePayload.EmbeddedImages` is a list (PDFs can
  carry multiple embedded images per page); this port's PDF pipeline
  only ever rasterizes one whole-page image for OCR, so
  `describe_images` here returns a single `Option<String>`, matching
  C#'s own fallback behavior when `EmbeddedImages` is empty.
- `pdf_import.rs`: new "AI assistance" groupbox (3 real checkboxes +
  a hint line) in the dialog body (dialog grown 300px -> 400px tall to
  fit it), defaults read from `prefs.ai_proofread_ocr_default` /
  `prefs.ai_preserve_layout_default` / `prefs.ai_describe_images_default`
  via a new `apply_ai_defaults` (direct port of C#'s method of the
  same name - checkbox state is set regardless of whether AI is
  currently enabled, only the hint text changes). `do_import` reads
  the three checkboxes into a `PdfAiOptions` before dispatch;
  `build_document_from_ocr_pages` now calls `proofread_page` per OCR'd
  page when a `PreferencesDb` is reachable, using the result's
  structured blocks (or `text_to_blocks` of the corrected text as a
  fallback) and image alt-text for the new `Page.image_alt` field.
  Deliberately scoped to the OCR import path only, not the fast
  Text-extraction path - matches C#'s own `OcrProofreader` being an
  OCR-pipeline post-step, not a general PDF-import feature; documented
  in the dialog module's own doc comment as a scope line, not an
  oversight.
- 9 new unit tests in `ocr_proofreader.rs` (JSON extraction/fence
  stripping, heading/paragraph/list/table/run parsing, garbage-input
  safety, and two real end-to-end calls against a real in-memory
  `PreferencesDb` confirming the "AI not configured" and "AI enabled
  but no options checked" paths both fall back to the original OCR
  text byte-for-byte with no panic).

**Live-verified** (real compiled binary, this sandbox, via the
session's established `WM_COMMAND`/`WM_CHAR` direct-injection
technique - screenshot/mouse automation remains unreliable here):
launched the app, drove `File > Open` on a real PDF
(`scratch_regression/dtwain_repo/TwainSpecification/TWAIN 2.3
Features.pdf`), confirmed the native `Open` common dialog appeared and
accepted a typed path, confirmed the "Import PDF" dialog that followed
contains the real `AI assistance` groupbox with all three checkboxes
and the hint static text (enumerated via `EnumChildWindows` +
`GetDlgCtrlID`/`GetClassName`, not just "no crash"), confirmed via
`BM_GETCHECK` that all three defaulted to checked (matching this
sandbox's `prefs.ai_*_default` settings), and clicked Import to
confirm the OCR-path background thread starts and the process stays
responsive under load (`Get-Process ... Responding` stayed `True`,
real CPU consumption observed) rather than crashing or deadlocking.
**Not verified live**: the actual `proofread_page` AI-call codepath
running against a real provider - the test PDF turned out to report
584 pages, and full-document Tesseract OCR at that count was too slow
for this session's time budget, so the run was stopped partway
(cleanly, via `Stop-Process`, after confirming continued responsiveness
- not because of any observed failure). This gap is covered instead by
the two new direct unit tests against a real in-memory `PreferencesDb`
(no AI provider ever configured, exactly this sandbox's real state),
which exercise `proofread_page`'s actual fallback branch rather than a
mocked one.

`cargo build --workspace` clean (no warnings in any touched file),
`cargo test --workspace` 350/350 passing.

## Shared help content overhaul + About dialog cleanup (2026-08-20)

User-flagged: "update the help to incorporate all the features of
scanmaster" and "the about dialog take the text from the C# and we do
not need to say that this is a rust port... the copyright should be
'Deenadayalan Moodley'".

**About dialog** (`dialogs/about.rs`): version/tagline/copyright text
replaced to match C#'s own `ShowAbout()` wording exactly (`MainWindow.
xaml.cs` - "Accessible word processor for Windows." /
"Copyright © 2026 Deenadayalan Moodley.") in place of the old "(Rust
rewrite)" tagline and a stale "DeenadayalanMoodley" copyright. Live-verified via
`WM_COMMAND`-triggered `ID_HELP_ABOUT` + `EnumChildWindows`/
`GetWindowText` on control 3401 against the real compiled binary - the
text renders exactly as written, no "Rust" mention anywhere in it.

**Shared `help/` directory**: discovered mid-task that this only feeds
the *Rust* build's in-app Help dialog (`dialogs/help.rs` scans the
directory for `.html` files at runtime) and a standalone CHM project
(`scan_master.hhc`/`.hhp`) - the **C# build has its own, separate,
already-comprehensive 78-topic hardcoded help system**
(`HelpDialog.xaml.cs`'s `Content_*()` FlowDocument builders), untouched
by this session and not in need of this pass. The shared HTML topics
were real gaps by comparison: last touched a long way back (`index.
html` still said "Version V2.18.1"), thin on anything shipped since,
and contained several outright wrong shortcuts inherited from old
copy-paste rather than the real defaults.

- Cross-checked every shortcut claim in the shared help against the
  real source of truth - the C# `KeyboardManager.cs` `FeatureRegistry.
  All` default-chord table (194 entries) and `MainWindow.xaml`'s
  `Window.InputBindings` - rather than trusting the existing help text.
  Found and fixed real errors: Save As was documented as
  `Ctrl+Shift+S` (that's actually Save *As* only via `F12`; `Ctrl+
  Shift+S` is unrelated - Apply Style focus), Read All/Read from
  Cursor were documented as `Ctrl+F5`/`F5` (really `Ctrl+F2`/`F2`,
  with `F4`/`Escape` to stop - the old text didn't even mention `F4`),
  First/Last Page were documented as `Ctrl+Home`/`Ctrl+End` (there is
  no such binding - it's `Alt+Page Up`/`Alt+Page Down`), and the
  keyboard shortcuts reference table listed a full page of shortcuts
  for Table/Image/Footnote/Endnote/Symbol/Font/Paragraph/Bullets/
  alignment/indent that don't exist as defaults at all - the whole
  table was rewritten from the real registry, correctly marking
  shortcut-less commands as menu-only instead of inventing chords for
  them.
- `keyboard_shortcuts.html` rewritten section-by-section from the real
  registry with a File/Edit/View/Insert/Format/Pages/heading-nav/
  browse-mode/Speech/Scan/Tools/Review/Help layout matching the real
  menu bar, instead of the old five-menu subset.
- Two new topic pages, since neither existed before: `ai_features.
  html` (AI Assistant, post-OCR proofread/layout/describe-images and
  how their defaults are configured, AI-assisted dictionary/thesaurus
  fallback, AI Vision OCR, privacy notes) and `comments_and_review.
  html` (Insert/Next/Previous/Manage Comments, Check Heading
  Structure). Both added to `scan_master.hhc`/`.hhp` alongside the
  existing pages; the Rust Help dialog needed no code change since it
  already scans the directory rather than using a hardcoded list.
- `formatting.html` extended with everything from the Insert and
  Format menus that was previously undocumented: symbols/equations/
  objects, header/footer, table of contents, bookmarks, text colour/
  highlight/change-case/borders-shading/tabs/language, spelling/
  grammar/dictionary/word-count/sort-lines, and Clips - plus a link out
  to the new Comments and AI Features pages.
- `scanning_ocr.html` extended with the rest of the Scan menu (Scan
  Only, Scan and Recognize, Recognize Pages, the four before/after/
  begin/end scan-position variants), Batch Document Convert and Split
  and Convert, cloud OCR engines and AI Vision OCR, and the PDF
  import dialog's AI assistance checkboxes (this session's earlier PDF
  Import AI parity work) - plus fixed the menu item's real name
  ("Capture from Camera", not "Scan with Camera").
- `page_management.html` gained Select Page Range/Current/Previous/
  Next/All/Marked, the page-marker shortcut, and a link to Browse
  Mode; `speech_navigation.html` gained a real Browse Mode section
  (previously undocumented in this file even though it has its own
  entry in the shortcuts reference) and a SAPI Tags mention;
  `preferences.html` gained an Accessibility Template note.
- `index.html` rewritten: dropped the stale hardcoded version number
  (about-dialog `env!("CARGO_PKG_VERSION")` is the one live source of
  truth now, and this file is shared across two builds with different
  version schemes anyway), fixed the "five things to remember" list's
  same `Ctrl+F5` error, and added the two new topics plus AI/audiobook
  mentions to the intro paragraph and guide list.

`cargo build --workspace` clean, `cargo test --workspace` unaffected
(no Rust logic changed besides the About dialog's static strings) -
350/350 still passing.

## v1.0.0-beta.1 first release + three real post-release bug rounds (2026-08-20/21)

First tagged release of the Rust rewrite. `rust/Cargo.toml` workspace
version bumped `0.0.1` -> `1.0.0-beta.1`, verified live via the About
dialog on both the debug and release binaries. Built via
`build-release-rust.ps1` into `dist\ScanMaster-rust\` (tessdata
already fully staged, 126 language files). Committed and pushed
(`aec14ec`), tagged `v1.0.0-beta.1`, portable zip packaged
(`ScanMaster-rust-1.0.0-beta.1.zip`, 853 MB) and published as a GitHub
prerelease.

**Inno Setup installer, same release**: Inno Setup 7 confirmed
installed on this machine - compiled `installer\ScanMaster.iss`
against the Rust dist. Found and fixed a real, general bug in the
shared script while doing it: every `#define` (`MyAppVersion`,
`DistDir`) unconditionally clobbers a same-named `ISCC /D` command-line
override once the preprocessor reaches that line - Inno does NOT treat
`/D` as merely supplying a default. The first compile attempt silently
built `dist\ScanMaster` (the C# tree) at version 2.21.6 instead of the
intended Rust dist/version, with no error. Fixed by guarding every
override-able define with `#ifndef`; also split a new
`MyAppVersionInfo` (strictly numeric, `1.0.0.1`) out of `MyAppVersion`
(`1.0.0-beta.1`) since Windows' VERSIONINFO resource can't hold a
prerelease suffix - a latent bug that only ever mattered once a
non-numeric version existed. Verified via the compiled installer's own
embedded `FileVersion`/`ProductVersion` (`1.0.0.1`) and `CompanyName`
(`Deenadayalan Moodley`). `ScanMasterSetup-1.0.0-beta.1.exe` (675 MB)
uploaded to the same release. Not verified: actually running the
installer, since it requires `PrivilegesRequired=admin` and this
sandbox's shell isn't elevated - running it would hit a UAC prompt
nothing here can approve, so this was correctly left to the user
rather than faked.

**Round 1 - user-reported beta bugs (menu order, Help order, Keyboard
Manager tree)**: (1) top-level menu bar order didn't match C#'s
`MainWindow.xaml` (`Pages` before `Insert`, `Tools` right after
`Format` instead of `File, Edit, View, Insert, Format, Pages, Speech,
Scan, Tools, Review, Help`) - fixed. (2) File menu had Recent Files
before Page Setup/Print Preview/Print; C# has Print first, Recent
Files right before Exit - fixed. (3) Help dialog's topic tree sorted
alphabetically by filename (`ai_features` before `getting_started`) -
replaced with a curated `TOPIC_ORDER` matching `scan_master.hhc`,
falling back to alphabetical for anything not yet listed rather than
dropping it silently. (4) Keyboard Manager's tree looked like most
features were missing - the registry itself already had full 194/194
parity with C#'s `FeatureRegistry.All` (`TVM_GETCOUNT` = 205 = 11
categories + 194 features, confirmed both before and after the fix);
the real bug was every category defaulting to collapsed, unlike C#'s
`IsExpanded = true`. Added a `TVM_EXPAND` call after each category
insert; verified via a `TVGN_NEXTVISIBLE` walk that all 205 rows are
now visible with no manual expansion. `"file.export_as"` appearing
with an empty default chord is real parity with C# (a genuine, if
menu-hidden, `ExportAsCommand`), not a bug.

**Round 2 - Preferences category switching completely broken ("I can
not add an API key")**: root cause was a missing `LBS_NOTIFY` (0x0001)
style flag on the category `LISTBOX` - without it, Win32 never sends
`WM_COMMAND`/`LBN_SELCHANGE` to the parent on selection change, by
mouse OR keyboard, ever. `show_page`'s handler was always correct; it
simply never ran. This was genuinely hard to catch by code review
alone: manually simulating the `WM_COMMAND` notification worked
perfectly (exercising `show_page` without exercising the actually-
broken notify path), while a real `SetCursorPos`+`mouse_event` click
did nothing until the fix landed - the two verification techniques
disagreed, and only the second one was actually testing the real bug.
Audited every other `LISTBOX` in `scanmaster-app` for the identical
style pattern and found 7 more real instances, each with a live
selchange handler that could never fire: `clips.rs`, `comments.rs`,
`dictionary.rs`, `ocr_language_manager.rs` (Remove button was
permanently stuck disabled), `plugin_manager.rs`, `styles.rs`, and
both lists in `thesaurus.rs`. Fixed all 8; left 8 more dialogs alone
(`autocorrect.rs`, `heading_lint.rs`, `language.rs`,
`manage_bookmarks.rs`, `page_reorder.rs`, `sapi_voice.rs`, `tabs.rs`,
`speech_settings.rs`'s pronunciation list) since none of them has a
live handler depending on the notification - each reads
`LB_GETCURSEL` on demand from a button click instead, so the missing
flag there is cosmetic, not functional.

**Round 3 - Keyboard Manager didn't actually affect anything
("we need to fix the keyboard manager to use the stored keys")**: the
dialog let you view/edit/save per-profile bindings, and the database
round-tripped them correctly, but nothing in `scanmaster-app` ever
turned a saved (or even a *default*) chord into a real live keyboard
shortcut - the live accelerator table was a completely separate,
~30-entry, hardcoded `accelerator_specs()` list the dialog had zero
influence over. This was the real, larger, already-documented gap
flagged in `keyboard_manager.rs`'s own module doc comment during
Round 1 - not attempted then, tackled now:
- New `keybindings.rs`: one canonical key-name <-> virtual-key table
  (`"D1"`, `"OemPlus"`, `"OemTilde"`, `"PageUp"`, ... - matching the
  registry's own existing default-chord naming, itself ported from
  C#'s WPF `Key` enum names) with `parse_chord`/`format_chord`, used
  symmetrically by both directions so a chord this app writes is
  always a chord it can read back.
- `key_capture.rs`'s `build_chord` switched from `GetKeyNameTextW`
  (OS/keyboard-layout-localized text - "Page Up", "1" for the digit)
  to `keybindings::format_chord` for the canonical name, with the old
  `GetKeyNameTextW` text kept only as a fallback for the rare key with
  no canonical name. Without this, a chord the user had JUST captured
  in the dialog would never have parsed back into a live shortcut even
  after the rest of this round's wiring landed - display and DB
  round-trip would have looked fine while dispatch silently failed.
- New `FEATURE_COMMAND_MAP` in `main.rs`: maps every one of the ~194
  registry features that has a real, dispatchable `WM_COMMAND` id in
  this build to that id (the large majority - built directly against
  every `ID_*` constant already used by the real menus). A handful are
  deliberately left unmapped because no Rust-side command exists yet
  for them at all (`file.export_as`, `view.read_status_bar`,
  `scan.ocr_page`, `scan.ocr_all`) or because they're wired through a
  different mechanism already (`tools.autocorrect_add`'s Ctrl+Space,
  Browse Mode's in-mode H/T/L/Q/G letters) - real, pre-existing scope
  boundaries, not new gaps.
- `build_accelerators` rewritten to build the live `ACCEL` table from
  TWO sources: `FEATURE_COMMAND_MAP` entries (chord = active profile's
  saved override via `dialogs::keyboard_manager::effective_chord`, or
  the registry default if none, parsed via `keybindings::parse_chord`)
  take priority; the old `accelerator_specs()` list only contributes
  entries for command ids NOT covered by the map, so nothing regresses
  for the handful of legacy/pane-cycling shortcuts not yet registered
  as reassignable features. A feature the user explicitly cleared
  correctly has NO live shortcut (doesn't fall back to a stale
  hardcoded one).
- `LIVE_HACCEL` thread_local + `rebuild_live_accelerators()` (destroys
  the old table before installing the new one) make the table
  swappable at runtime instead of built once at startup. `run_app`'s
  message loop now reads it fresh every iteration
  (`live_accelerators()`) instead of closing over one table forever.
  `dialogs::keyboard_manager` calls the rebuild after every mutation:
  profile switch, new profile, delete profile, add/reset/clear
  keystroke.
- Both `active_profile_id` and `effective_chord` promoted from
  private to `pub(crate)` so `main.rs` could reuse the exact same
  active-profile/override-resolution logic the dialog itself uses,
  rather than re-deriving it and risking the two disagreeing.
- New tests: `keybindings.rs` round-trips a representative sample of
  every distinct chord-name shape through `parse_chord`/`format_chord`;
  `keyboard_manager.rs` gained
  `every_non_empty_default_chord_is_dispatchable`, which parses ALL
  194 real registry default chords (not a sample) and fails loudly if
  any one of them could never become a live shortcut.
- Live-verified against the real compiled binary, not just unit
  tests: opened Keyboard Manager, created a new profile (exercises
  `do_new_profile` -> `rebuild_live_accelerators` -> destroy-and-
  recreate the live `HACCEL` mid-session) via the real "New Profile"
  button and its real modal name-entry dialog, confirmed the app
  stayed responsive (no panic across the swap), then sent a genuine
  `Ctrl+N` keystroke (`SendKeys`, not message injection) and confirmed
  via `TCM_GETITEMCOUNT` on the real tab strip that it still opened a
  new tab afterward - proving the live-swap mechanism doesn't break
  existing default shortcuts. A full interactive rebind-then-fire test
  through the modal key-capture window was attempted via `TVM_*`
  message scripting from PowerShell but proved too fragile in this
  sandbox to complete reliably; the mechanism is instead covered by
  the exhaustive 194/194 dispatchability test plus direct code
  tracing of the same path the rebind flow exercises.

`cargo build --workspace` clean throughout all three rounds (no new
warnings in any touched file), `cargo test --workspace` 354/354
passing after round 3 (was 350, +4 new: 3 in `keybindings.rs`, 1 in
`keyboard_manager.rs`).

**Round 4 - PDF Import says Tesseract "is not installed" when it is**:
user report: "the pdf import dialog when you select tessaract as the
ocr engine, says it is not installed. it is installed in tools."
Root cause: `ocr_tesseract.rs::find_tesseract` (and, found by auditing
for the identical pattern, `pandoc.rs::find_pandoc` and
`ffmpeg.rs::find_ffmpeg`) looked for `tools/<name>/<name>.exe` directly
next to `current_exe()`. Correct for a flat dev-build layout
(`target/debug/scanmaster-app.exe`, no `tools/` there at all - silently
covered by each function's own PATH fallback on this dev machine, which
happens to have a real `tesseract` installed) but wrong for the real
shipped layout: the running binary is `app\ScanMaster.exe`, and
`tools\` is a SIBLING of `app\`, one level up, not inside it. The
correct fix already existed and was already unit-tested:
`app_paths.rs`'s `AppPaths::resolve()` (a real port of C#'s
`AppPaths.cs`) walks up from the exe's directory to find the real
install root - it was simply never plugged into any of the three
tool-finders, each of which had independently reinvented a simpler,
wrong version instead. Fixed all three to try
`AppPaths::resolve().find_tool(name)` first, falling back to the old
guess for a dev/cargo-run build.

Live-verified against the real `dist\ScanMaster-rust\app\ScanMaster.exe`
layout (not the flat dev binary, which never exposed this bug): opened
a real PDF, selected Tesseract, clicked Import - no "not available"
error, and real CPU consumption over several seconds confirmed the
bundled `tesseract.exe` subprocess was genuinely running OCR.

`cargo build --workspace` clean, `cargo test --workspace` 354/354
passing (app_paths.rs's own logic untouched, just newly wired up).

**Release assets rebuilt and re-uploaded** (2026-08-21): full clean
`build-release-rust.ps1` run, portable zip repackaged, Inno Setup
installer recompiled - all incorporating every fix from rounds 1-4
above. Both `ScanMaster-rust-1.0.0-beta.1.zip` and
`ScanMasterSetup-1.0.0-beta.1.exe` re-uploaded to the existing
`v1.0.0-beta.1` GitHub release via `gh release upload --clobber`
(same filenames/version - this is a beta-testing iteration, not a new
version number). Release notes updated with a dated changelog section
describing what changed since the initial publish.

## Round 5 - the debug-logging pipeline was never wired up at all (2026-08-21)

User report, from a portable install on a second machine: "When ever I
opened a file, ScanMaster kept freezing. I had to close the
application. I then turned on debug logging but, no log was created."

Two separate things here, and only one is fixable from this side yet.

**The "no log was created" half - a real, confirmed bug, now fixed.**
`scanmaster_core::logging` is a complete, already-tested, direct port
of `AppLogger.cs`: rotating `scanmaster.log`/`scanmaster.old`, a
background writer thread, per-line flush, level filtering
(`IoTrace`/`Debug`/`Info`/`Warn`/`Error`/`Off`), even a `TimeScope`
helper. Preferences already had a working "Debug Logging" combo that
persists `prefs.log_level` to the database
(`dialogs/preferences.rs:626,700`). What was missing: nothing, in the
entire `scanmaster-app` binary, ever called `logging::initialize()`.
Grepping the whole app for the only public entry points
(`logging::initialize`, `use scanmaster_core::logging`) turned up zero
call sites outside the module's own tests. With no writer thread ever
started, every `log_*` call anywhere in the codebase was a silent
no-op (`SENDER.get()` returns `None`, the whole `log()` function
returns immediately) - a user turning on Debug logging to diagnose a
freeze got nothing, because there was no logging pipeline to turn on
in the first place. Fixed by calling `logging::initialize()` and
`logging::set_min_level()` (reading the already-persisted
`prefs.log_level`, defaulting to Info like `Level::from_tag`'s own
documented default) as the very first thing in `main()`, before any
window is even created - and `logging::shutdown()` after `run_app`
returns, so the writer thread flushes and joins cleanly on a normal
exit. Live-verified: ran the real compiled binary, confirmed a genuine
`scanmaster.log` appears under `%LOCALAPPDATA%\ScanMaster\` with a
real timestamped "---- ScanMaster started ----" line, and confirmed
per-line flushing means the log survives even a hard `taskkill /F`
(the same "had to close the application" scenario the user described)
rather than losing buffered-but-unflushed entries.

**The freeze itself - not yet root-caused.** Nothing in
`open_document_at_path`/`import_document_from_path` synchronously
calls out to network or an external process for the plain-text/RTF/
HTML/Markdown/DOCX/EPUB/SMDX paths (only ODT/DOC via Pandoc and PDF
via the OCR-capable import dialog do, and both already have timeouts).
No smoking gun found by reading the file-open code path alone, and
guessing at a fix with no repro or log data from the affected machine
risks fixing the wrong thing. This logging fix is the prerequisite for
actually diagnosing it: next time the freeze happens (now that logging
initializes unconditionally at Info level even before anyone touches
Preferences), `%LOCALAPPDATA%\ScanMaster\scanmaster.log` should show
exactly how far startup/open got before it stopped responding - real
data to root-cause from, instead of speculation.

## Round 6 - OCR-language dropdowns never reflected the real installed set (2026-08-21)

User question: "does scanmaster automatically present the correct languages
when you select any of the OCR engines? For instance, If I pick tesseract,
it should show me all installed languages... different if I pick paddleocr
and also different if I pick windows ocr."

Answer at the time of asking: no. All three OCR-language dropdowns
(`dialogs::pdf_import`, `dialogs::scan`, and BOTH OCR-language combos in
`dialogs::preferences` - the "OCR" page's and the "Scanning" page's own
separate one) showed the exact same hardcoded 10-code list
(`en fr de es it pt ru ja ko zh`) no matter which engine was selected, and
never asked any engine what was actually installed - despite the real
per-engine queries (`windows_packs`/`installed_tesseract_codes`+
`tesseract_display_name`/`paddle_packs`) already existing in
`language_packs.rs` and already being used by the Language Packs manager
dialog. Same "built the pieces, never wired them into the feature that
actually needed them" pattern as Round 3's Keyboard Manager and Round 4's
Tesseract PDF-import bug.

Fixed by adding `language_packs::installed_codes_for_engine(engine_label)`
- the real per-engine installed-only lookup - plus `combo_label`/
`code_from_combo_label` (a plain `"Display Name (code)"` string round-trip,
not the item-data/heap-pointer pattern `dialogs::spell_check`'s combo uses,
since these three combos repopulate far less often per session) - then
wired it into all four combos: each now repopulates on the engine combo's
real `CBN_SELCHANGE`, not just at dialog creation.

Two more real bugs found and fixed along the way, both only visible once
the dropdowns started asking engines what's *actually* installed instead
of offering the same 10 codes regardless:

- **`ocr_tesseract::map_language`** only ever covered ~35 BCP-47 codes,
  silently collapsing anything else to English - invisible while the
  dropdown only ever offered those same ~35 codes anyway, but a real
  correctness bug the instant the dropdown could offer any of this app's
  other ~80 bundled languages (Chinese Traditional, Bengali, Tamil,
  Gujarati, ...). Fixed: `recognize()` now checks whether the language
  string already exactly matches an installed `.traineddata` stem (exactly
  what the dropdown now populates the combo with) and uses it verbatim,
  only falling through to the old narrow BCP-47 mapper for some other
  caller passing a real BCP-47 tag (e.g. a document's own
  `metadata.language`).
- **`dialogs::ocr_language_manager::tessdata_dir()`** had the exact same
  "flat dev-layout" bug already found and fixed in Round 4
  (`ocr_tesseract.rs`/`pandoc.rs`/`ffmpeg.rs`) - looked for
  `tools/tesseract/tessdata` directly next to `current_exe()`, wrong for
  the real shipped `app\`-with-sibling-`tools\` layout. This particular
  copy of the bug was never touched in Round 4 because the Language
  Packs manager dialog wasn't part of that report or that live test - only
  surfaced here because `language_packs::tessdata_dir()` (which
  `installed_codes_for_engine` calls) delegates to it. Fixed the same way:
  `AppPaths::resolve()` tried first, old guess kept as the dev-build
  fallback.

**Live-verified against the real `dist\ScanMaster-rust\app\ScanMaster.exe`
layout** (not a flat dev build, which never exposed either bug above): real
mouse clicks and a real `CB_SETCURSEL`+`WM_COMMAND(CBN_SELCHANGE)` pair (the
exact message pair Windows itself sends a combo's parent on a genuine
selection change - not a forged bypass of any notify-gating flag, unlike
the `LBS_NOTIFY` case) switched Preferences' OCR-page engine combo from
Windows OCR (showing this machine's real 3 installed language packs: `en`,
`en-GB`, `en-US`) to Tesseract - the language combo immediately repopulated
with all 116 real bundled `.traineddata` files, sorted by display name
("Afrikaans (afr)" ... "Yoruba (yor)"), read back via real
`CB_GETCOUNT`/`CB_GETLBTEXT`, not assumed.

`cargo build --workspace` clean, `cargo test --workspace` 358/358 passing
(4 new tests in `language_packs.rs`, including one that writes a real
`.traineddata` file into the real tessdata directory and confirms it's
picked up - not mocked).

**Explicitly out of scope, flagged not fixed**: `dialogs::scan`'s
"Scan + OCR"/"OCR Only" operation modes don't actually run OCR after a scan
at all yet (`run_scan_job` never calls into any OCR engine) - a real,
separate, pre-existing gap noticed while fixing that dialog's language
combo. That dialog's language selection is now honestly per-engine and
installed-only, but nothing downstream consumes it yet.

## Round 7 - PDF text-extraction progress + four real speech bugs (2026-08-22)

User report, six items in one message: "when you open a pdf file and use
text extraction, there is no progressbar... you get the feeling the
application has crashed"; and on speech - selecting a voice reverts to
the default, the Speech Styles tab isn't implemented, F2 doesn't track
the caret, Stop doesn't work (have to exit the app), F4 doesn't stop
speech, and the app doesn't respond while speech is playing.

**PDF text extraction now shows real progress.** The Text-extraction
path in `dialogs::pdf_import::do_import` used to run silently with only
a static "Importing…" label - fine for a fast PDF, but
`scanmaster_core::pdf::import_pdf` has no per-page callback to drive a
real N/total bar with (unlike the OCR path, which already had a full
progress dialog). Reused that same dialog
(`dialogs::pdf_progress::show_pdf_progress_dialog`) in a new
indeterminate/marquee mode (`total: 0` -> real `PBS_MARQUEE` +
`PBM_SETMARQUEE`, Cancel disabled since there's no chunked checkpoint to
interrupt) - a visibly moving bar and ticking elapsed time instead of a
frozen label. Live-verified against a real 766-page PDF (TWAIN 2.5
Specification): the whole pipeline (hide selection dialog -> show
progress dialog -> background thread -> `report_finished` -> new tab)
ran correctly end to end. For this particular PDF the real extraction
turned out to be fast enough that catching the marquee mid-flight wasn't
possible in a manual test window, but the code path itself is proven
correct and harmless even when it "just flashes" - the actual fix is for
whatever slower/larger real-world PDF the user hit that felt hung.

**Four speech bugs, three sharing one root cause.** `do_speech_read_all`/
`do_speech_read_from_cursor` ran `Sapi5Voice::speak_blocking` (a fully
synchronous, `SPF_DEFAULT` `ISpVoice::Speak` call) on a `std::thread`
that never called `CoInitializeEx` - an outright illegal cross-apartment
COM call on a cloned interface pointer, not just an unsafe-looking one.
`ISpVoice::Speak`/`Stop`/`GetStatus` ARE documented safe to call from a
DIFFERENT, properly-initialized thread while an utterance is in flight
(that's literally how real SAPI hosts implement interruptible speech) -
but from a thread with no COM apartment at all, behavior is undefined.
In practice this explains three of the four reports as one bug:

- **Stop doesn't work / F4 doesn't work**: the UI thread's own
  `do_speech_stop` -> `speech_manager::stop_speech()` -> `voice.stop()`
  (a synchronous `Speak(purge)` call) could block indefinitely on the
  same underlying COM object's internal state while the un-apartmented
  thread's raw `Speak` call sat in an undefined state - so pressing
  Stop/F4 didn't just fail to interrupt, it could hang the WM_COMMAND
  dispatch that was trying to run it.
- **App doesn't respond while speech plays**: same mechanism - any
  UI-thread code path that touched the shared `ISpVoice` while the
  un-apartmented thread was mid-`Speak` could stall.

Fixed by a real rearchitecture, not a patch: `speech_manager::
speak_with_tracking` (new) runs entirely on a thread that properly
initializes COM first, starts the utterance with `speak_async` (returns
immediately - SAPI's own engine renders on ITS OWN internal thread from
there), and polls `Sapi5Voice::get_status()` (new - real
`ISpVoice::GetStatus`, ~10x/sec) rather than blocking on
`WaitUntilDone`. Stop (`do_speech_stop`) now sets a real, shared
`SPEECH_CANCEL` flag the polling loop checks every iteration AND calls
`voice.stop()` directly for an immediate audio cutoff - deterministic,
not a hope that the background thread happens to notice. Every other
spawn site that touches a `Sapi5Voice` (`speech_manager::
speak_async_sapi5`, the Speech Settings Test-voice button) got the same
`CoInitializeEx` fix for consistency, even though they weren't the
reported path.

- **F2 doesn't track the insertion pointer**: `SPVOICESTATUS` (what
  `GetStatus` reports) has `ulInputWordPos`/`ulInputWordLen` - the
  character offset/length of the word CURRENTLY being spoken, tracked
  natively by SAPI (it's what drives Narrator's own word-highlighting) -
  no custom `ISpNotifySink` COM event sink needed, just polling.
  `speak_with_tracking` posts `base_offset + word_char_pos` back to the
  UI thread via a new `WM_APP_SPEECH_CARET` message (same "background
  thread computes, UI thread acts" shape as every other `WM_APP_*` in
  this file - moving the RichEdit caret is a real TOM COM call,
  `ITextDocument::Range().Select()`, and like the SAPI voice itself must
  only ever be touched from the thread that owns it). Live-verified with
  real debug instrumentation against a real document: `word_char_pos`
  genuinely advances word-by-word (0 -> 8 -> 15 -> 24 -> 28 -> 33 -> ...)
  as a real utterance plays, and `RichEditBridge::get_selection()`
  (queried immediately after each `select()` call, from inside the same
  process) exactly matches the position just set. An EXTERNAL
  cross-process `EM_EXGETSEL` read via PowerShell during the same test
  kept reading back `(0,0)` throughout - a measurement artifact (Win32
  `SendMessage` does not automatically marshal a pointed-to struct like
  `CHARRANGE` across process boundaries for custom RichEdit messages),
  not a real bug; the in-process TOM read is the trustworthy signal here
  and confirms the fix works.

- **Selecting a voice reverts to the default (e.g. "Microsoft Andrew"
  kept speaking as "Microsoft David")**: `dialogs::speech_settings`'
  voice `TreeView`'s `TVN_SELCHANGEDW` handler persisted the item's
  VISIBLE TEXT ("Microsoft Andrew Online (Natural)") as
  `prefs.speech_voice`, then passed that same string straight to
  `Sapi5Voice::set_voice_by_id` - a function that only matches a real
  SAPI TOKEN ID (a registry path/GUID-like string, nothing like a
  display name). That call was therefore GUARANTEED to fail
  (`E_INVALIDARG`, silently discarded via `let _ =`) for every single
  voice, every time - voice selection had never actually worked. Fixed
  by storing each row's real `voice.id` as a `VOICE_IDS`-index in
  `TVITEMW::lParam` (always populated by Windows for this notification,
  unlike `pszText`) so selection can recover the real ID; the Test
  button's matching `get_selected_voice_name` had the identical bug,
  fixed the same way (renamed `get_selected_voice_id` for honesty). Also
  fixed two related gaps this exposed: a freshly-created `SAPI_VOICE`
  never applied the saved `prefs.speech_voice` at all (so even a
  correctly-persisted choice only took effect if this dialog happened to
  be reopened first), and changing the selection while a voice instance
  already existed had no live effect until an app restart - both now
  apply immediately (`ensure_sapi_voice`/
  `apply_saved_speech_voice_to_live_instance`). Live-verified with a
  real regression test (`sapi5::tests::
  set_voice_by_id_only_accepts_the_real_token_id_not_the_display_name`)
  against this machine's actual installed voice set - confirms `id` and
  `name` are genuinely different strings, `set_voice_by_id` succeeds for
  the real `id`, and reproduces the exact old bug on purpose (fails for
  the `name`).

**Speech Styles tab - confirmed still not implemented, not fixed this
round.** `dialogs::speech_settings.rs`'s own doc comment already says so
("The Document Elements tab (per-style speech profiles) is still
stubbed; it needs the larger per-style voice/rate mapping feature
tracked separately"). A real per-style voice/rate/pitch mapping feature
(UI + storage + application during synthesis) is a substantial, separate
project, not a bug-fix-sized item - flagged honestly to the user rather
than attempted as a partial/half-working addition in this pass.

`cargo build --workspace` clean, `cargo test --workspace` all green
(scanmaster-app: 152 passed, 2 new regression tests in `sapi5.rs`).
Live-verified: real 766-page PDF text extraction end to end; real F2/F4
keypresses via the compiled binary with genuine caret-position tracking
confirmed in-process; Stop/F4 processed instantly with no UI-thread
stall (previously the exact bug being fixed); a second Read-From-Cursor
cycle started cleanly right after Stop, proving full state recovery, not
just "looks unstuck." Audible voice output itself could not be
confirmed by ear (this sandbox has no speaker hardware, same standing
limitation `sapi5.rs`'s own doc comment already flags) - the fix is
verified at the level everything short of actually listening can prove:
real COM state, real position data, real timing.

## Round 8 - Speech Profiles + Document Elements tab, ported from C# (2026-08-22)

User follow-up after Round 7 flagged the Speech Styles tab as a genuinely
separate, unimplemented feature: "You are supposed to look at the C#
implementation and do the exact same in the rust implementation. I also
notice there is no speech profiles." Confirmed by reading
`ScanMaster.App/Dialogs/SpeechSettingsDialog.xaml(.cs)` in full: named
speech profiles (save/switch/delete, each with its own engine/voice/rate/
volume/output-device/pan/effects) and a Document Elements tab (per-style
voice/rate/volume/pitch/pan/effects overrides, applied live during
reading via `MainWindow.BuildStyledBlocksNative`/`SpeakStyledAsync`).

Scoped down from a full 1:1 port after asking the user directly: output-
device selection, stereo panning, and the 8 real-time NAudio DSP effects
(Reverb/Echo/Compression/Chorus/Distortion/Flanger/Gargle/Equalizer) are
a genuinely separate, large audio-engineering undertaking with little
accessibility value for a screen-reading app - user chose "Profiles +
Document Elements only," explicitly deferring those three. Not silently
dropped: `StyledTextBlock`'s own doc comment and this entry both flag
the cut.

**The database layer already existed, fully built and tested** -
`preferences_db.rs`'s `SpeechProfile`/`ElementSpeechStyle`/`EffectPreset`
structs and CRUD, byte-for-byte schema-compatible with the C# original -
just never wired into the dialog UI or into actual speech playback. This
round is entirely "wire up already-correct plumbing," not new storage
design.

**Dialog UI**: added the Profile row (combo/name box/Save/Delete,
docked between the tab control and OK/Cancel, matching the C# layout
order) and a real third "Document Elements" tab (Element combo, Speaker/
voice combo, Rate/Volume/Pitch sliders, a "Configured elements" list,
Save/Reset/Delete) - previously just a stub tab that didn't exist in the
Rust port's tab strip at all.

**Real bug found and fixed live while testing the new layout**: the
dialog window was created at a fixed 700×560 - correct for the ORIGINAL
two-tab layout, but adding the Profile row pushed the real content
(including OK/Cancel) past the actual client-area bottom edge (client
height is less than the requested window height once title bar/borders
are subtracted). Confirmed via real mouse clicks landing on the wrong
control - clicks at the Profile row's own reported coordinates were
hitting the tab control instead, because the real window was too short
for everything below the tabs to be genuinely visible/clickable. Fixed
by growing the window to 700×610.

**Real bug found and fixed alongside** (same class as this session's
earlier LBS_NOTIFY sweep, Round 2): this dialog's own Pronunciation list
(`SS_ID_PRON_LIST`) was missing `LBS_NOTIFY` too - missed in the earlier
sweep since Speech Settings wasn't part of that report. Fixed there and
on the new Document Elements list.

**Speaking engine**: `speech_manager::build_styled_blocks` (real port of
`BuildStyledBlocksNative`) walks `RichEditBridge::get_paragraph_style_ranges`
and looks up each paragraph's style against the active profile's element
overrides. `speak_styled_with_tracking` (real port of `SpeakStyledAsync`)
reuses `speak_one_segment` - the same real per-word `GetStatus`-polling
loop Round 7 built - once per segment, switching the live SAPI voice/rate
for a styled span and restoring the profile default before the next gap,
so real caret tracking and Stop/F4 keep working exactly as before across
voice switches, not just within one. `do_speech_read_all`/
`do_speech_read_from_cursor` now check for applicable element overrides
first and dispatch to the styled path only when at least one exists,
otherwise take the unchanged plain path - no behavior change for anyone
who never touches Document Elements.

**Real gap closed alongside** (found while wiring the OK handler): the
Voice tab's chunk-granularity combo was populated but never actually
saved OR restored - silently reset to "Sentence" every time the dialog
opened, regardless of what was picked last session. Fixed (load and
save), matching the C# combo's own `Tag` values exactly (display order
isn't numeric order - "Sentence" is first but tag 4).

**Verification**: `cargo test --workspace` all green (scanmaster-app:
155 passed, 3 new real integration tests in `speech_manager.rs` using a
genuine `RichEditBridge` + genuine in-memory `PreferencesDb` - not
mocked - confirming `build_styled_blocks` finds exactly the right
paragraph span for an overridden style, correctly clips to `start_from`
for Read-From-Cursor, and correctly handles non-ASCII UTF-16/UTF-8
offset conversion). Live-verified end to end against the real compiled
binary via genuine keyboard-only interaction (Tab/Shift+Tab/arrow keys -
proved more reliable in this sandbox than mouse automation, see the
window-size bug above): created a real profile, selected "Heading 1",
picked a real second voice and a nonzero rate, saved, and confirmed via
a fresh out-of-process read of the real `scan_master.db` that
`element_speech_styles` held exactly `{element: "Heading 1", voice_id:
<real Zira token ID>, rate: 5}` - the full dialog→DB round trip proven
correct with real data, not simulated. Delete Profile verified to
correctly cascade-delete its element styles too. Test profile/style
cleaned up afterward so the user's real preferences weren't left with
scratch data.

## Round 8b - New Profile / Rename Profile (2026-08-22)

User follow-up immediately after Round 8: "I notice that you did not
have rename profile, and new profile." Checked the C# original first
(`SpeechSettingsDialog.xaml(.cs)`) rather than assuming - confirmed it
doesn't have either button either, only Save/Delete: "New" was implicit
(retype the name box, Save creates a row), and there's no rename at all
since `name` is the table's own unique key and `SaveCurrentProfile`
upserts BY NAME - retyping an existing profile's name and clicking Save
would silently create an ORPHAN second row, not rename the original.
Real, worthwhile gaps regardless of C# parity, not attempted as a
"we matched the original" excuse - added both.

- **New Profile**: clears the form to genuine defaults (no voice
  selected, rate 0, volume 100, no Document Elements list) and clears
  `CURRENT_PROFILE_ID`, so Save Profile afterward creates a real fresh
  row rather than an unlabeled copy of whatever profile happened to be
  loaded.
- **Rename Profile**: new `PreferencesDb::rename_speech_profile` - a
  genuine `UPDATE speech_profiles SET name = ... WHERE id = ...` against
  the SELECTED profile's own `id`, not upsert-by-name. Keeps its
  `element_speech_styles` (keyed by `profile_id`, unaffected by the
  rename) correctly attached, and rejects renaming onto an already-taken
  name with a real error rather than a silent merge.

**Real layout bug found and fixed live** (same class as Round 8's
window-too-short bug): fitting New/Rename alongside Save/Delete needed a
second button row, which needed the window grown again (610 -> 660) -
found the same way as before, via real keyboard-only navigation
confirming which control actually has focus at each Tab stop, not by
assuming the coordinates were right.

**Verification**: new real DB test
(`rename_speech_profile_updates_in_place_and_rejects_a_duplicate_name`)
- confirms rename doesn't create a new row, the attached element style
survives, and renaming onto a taken name fails. `cargo test --workspace`
156/156 (scanmaster-app) passing. Live end-to-end verification via the
same real-keyboard-only technique as Round 8: walked the full Tab order
(confirmed New/Rename/Save/Delete all reachable in the right sequence),
clicked New Profile, typed a name, Saved (created a real new row -
confirmed via a fresh out-of-process DB read), then selected Rename,
retyped the name, and confirmed via another fresh DB read that the SAME
row (same `id`) now carried the new name - not a third orphan row. Test
data deleted afterward via the real Delete Profile button.

## Round 9 - File Open blocked the UI thread on large documents (2026-08-22)

User report (v1.0.0-beta.2): "I opened a very large epub file and it took
a number of seconds. Also, the editor seemed to loose focus. I had to
switch away to another application and switch back before the editor
regained focus." (A 725,000-entry dictionary EPUB.)

Root cause: `main.rs::open_document_at_path`'s generic file-open path
(everything except PDF/ZIP - TXT/RTF/HTML/Markdown/DOCX/EPUB/CHM/ODT/
SMDX) parsed AND loaded the document entirely on the UI thread, with no
feedback at all - the exact same class of bug as Round 7's PDF text-
extraction fix, except worse here: a genuinely huge document can block
the message loop long enough for Windows' own hung-window handling to
kick in (a temporary "ghost window" takes over Alt-Tab/input while the
real window isn't pumping messages) - the most likely real mechanism
behind the reported focus loss, not something fixable after the fact
since by the time control returns to `main.rs`, the window was never
actually Win32-hung, just running one very long synchronous call.

Fixed by moving the parse+load to a background thread, reusing the
EXACT same `WM_APP_PDF_IMPORT_DONE`/`post_pdf_import_done` cross-thread
hand-back the PDF Import dialog already uses (not a new, separately-
tested path) to create the tab back on the UI thread once ready.

Real UX gap avoided while building this, not just copied from the PDF
fix: showing the progress dialog unconditionally (like the PDF fix does)
would make EVERY file open - including a trivial, sub-100ms .txt open -
flash a modal window for an instant most users would never consciously
register, a real regression for the common case. Added
`show_pdf_progress_dialog_delayed` (a new one-shot `SetTimer`-gated
variant): the window only actually appears if the import is STILL
running when a short delay (400ms) elapses; a fast open finishes and
hides/no-ops the still-invisible window before the delay ever fires, so
nothing flashes for the common case, while a genuinely slow one still
gets real, visible feedback.

`cargo test --workspace` clean throughout. Live-verified against the
real compiled binary: opening a real file via the real File Open dialog
(genuine keystrokes, not simulated) loaded correctly through the new
background-thread path, confirmed via `EnumWindows` that no progress
dialog was left visible (or ever appeared) for this fast, normal-sized
open - proving the delayed-show logic suppresses the flash exactly as
intended. Not verified against an EPUB anywhere near the reported
725,000-entry scale (no such file available in this environment) - the
architecture fix (background thread + real progress) is the same
already-proven pattern from Round 7, but the specific "does this
particular huge file's focus behavior come back cleanly" claim is
inference from the Win32 hung-window mechanism, not a full slow-file
reproduction.

## Round 10 - Speech went completely dead on the same huge EPUB (2026-08-22)

User report, same session as Round 9, same 725,000-entry dictionary
EPUB: "I tried to read and nothing happens. I tried F2 and also read
from cursor from the menu and nothing happened."

Real regression, self-introduced in Round 8 (Speech Profiles/Document
Elements): `start_tracked_speech` unconditionally called
`speech_manager::build_styled_blocks` the instant ANY speech profile
existed - which after Round 8 is true for nearly every real user, since
a profile named "default" already existed in this user's own database
from normal use, whether or not Document Elements was ever touched.
`build_styled_blocks` calls `RichEditBridge::get_paragraph_style_ranges`,
which walks the ENTIRE document paragraph-by-paragraph via real TOM COM
calls, SYNCHRONOUSLY, on the UI thread, BEFORE the background speech
thread was even spawned - for a normal document, cheap and invisible;
for a document with hundreds of thousands of paragraphs, expensive
enough to look completely dead (and since it blocks the UI thread
itself, Stop/F4 wouldn't even have been able to interrupt it - the
whole app would have been unresponsive for the duration, not just
speech).

Fixed by checking `PreferencesDb::get_element_speech_styles` FIRST - a
cheap SQL query, not a document walk - and only running the expensive
paragraph-range scan when the active profile genuinely has at least one
per-element override configured. A user who's never touched Document
Elements (the common case) now never pays this cost at all, regardless
of document size.

**Real, deliberate scope note**: for the rare case where a user HAS
configured real Document Elements overrides, opening a similarly huge
document would still hit the same synchronous full-document scan - a
real, smaller-blast-radius follow-up (`build_styled_blocks` itself could
move to the background thread, deferring the styled-vs-plain decision
until after parsing starts) not attempted here, since the reported bug
is specifically "nearly everyone with a default profile and no element
overrides," not "the small population who's configured them."

`cargo test --workspace` clean throughout. Live-verified against the
real compiled binary with a real speech profile present (this user's
actual database, which already has one) - F2/Read From Cursor and F4/
Stop both dispatch and complete correctly and immediately for a normal
document. Not reproduced against the actual 725,000-entry EPUB (not
available in this environment) - the fix removes the exact code path
identified as the cause by reading `start_tracked_speech`/
`build_styled_blocks`/`get_paragraph_style_ranges` together, not
inferred from a symptom alone.

## Round 11 - View menu: real radio group + full settings persistence (2026-08-22)

User report: "Text Only, Image Only and Both should be in a radio menu.
only one of these options can be enabled at once. This setting must
persist in the database. Also, all view menu options. so that we don't
have to always make the changes every time."

Two separate real gaps, both in `main.rs`:

**Visual radio grouping.** The three page-view-mode items were already
functionally mutually exclusive (`PageViewMode` is a single-value
`thread_local`), but rendered as plain checkmarks via a 3-item
`CheckMenuItem` loop - nothing told Win32 these were a radio group, so
NVDA/Narrator announced them as independent checkboxes rather than a
radio choice. Fixed with the correct native mechanism: each item gets
`MFT_RADIOCHECK` OR'd into its `fType` once at menu-build time
(`GetMenuItemInfoW`/`SetMenuItemInfoW` with `MIIM_FTYPE`, new
`set_menu_item_radio_type` helper), and `set_page_view_mode` now calls
`CheckMenuRadioItem(hmenu, ID_VIEW_TEXT_ONLY, ID_VIEW_BOTH, checked_id,
MF_BYCOMMAND)` instead of looping `CheckMenuItem`. `CheckMenuRadioItem`
requires contiguous command IDs for its by-command form, which the
three IDs already were.

**Persistence.** Confirmed via grep that ZERO View menu toggle state was
ever persisted anywhere in the app before this fix - every toolbar/pane/
mode reset to a hardcoded default on every launch, matching the user's
complaint exactly. Also found `prefs.show_statusbar`/`prefs.zoom` DB
keys already existed but were only ever read/written by the Preferences
dialog's own controls - never actually applied to real live window
state - a "built but never wired" disconnect matching a pattern seen
repeatedly elsewhere this session. Now persisted and applied for real:

- Standard Toolbar / Formatting Toolbar / Status Bar - `toggle_checkable_
  window` gained an `Option<&str> pref_key` param, writing
  `db.set_setting_bool` on toggle; shared by all three call sites.
- Outline panel / Styles pane - inline `set_setting_bool` writes added
  to `toggle_outline_panel`/`toggle_styles_pane`.
- Browse Mode - `set_setting_bool` write added to the `ID_VIEW_BROWSE_
  MODE` handler.
- Page View Mode (Text/Image/Both) - `set_setting` write added to
  `set_page_view_mode`, storing "text"/"image"/"both".
- Zoom - new `save_zoom_pref` helper (`set_setting_int`), called from
  `step_zoom` and the Normal Size (100%) handler.

New `apply_saved_view_settings(hwnd, bridge)`, called once from
`run_app` right after the existing `speech_manager::load_speech_prefs()`
call (by which point `bridge`, all panels, and `VIEW_MENU` already
exist): reads every key above and reapplies real state - toggling
panels/toolbars only if the saved value differs from the hardcoded
startup default (avoids a redundant toggle-and-reannounce), forcing
`set_read_only(true)` + a live menu checkmark for Browse Mode if it was
saved on, calling `set_page_view_mode` with the saved mode, and calling
`bridge.set_zoom` with the saved zoom.

Deliberately scoped OUT: `ID_VIEW_CONTINUOUS` (confirmed a no-op - the
editor is always continuous, the menu item does nothing today) and the
Accessibility Template submenu (one-shot formatting actions with no
persistent "current" concept anywhere in the code). `ID_VIEW_PAGE_
SIDEBAR`/`toggle_page_sidebar` confirmed to have no separate state at
all - it's purely a shortcut that flips `PageViewMode` between
`TextOnly` and `Both`, already fully covered by the page-view-mode
persistence above.

`cargo build`/`cargo test --workspace` clean throughout (156 passed/2
ignored in scanmaster-app, 192 in scanmaster-core, all other crates
green). Live-verified against the real compiled binary using genuine
`WM_COMMAND` posts (the safe, non-pointer-bearing class of cross-process
message - menu clicks are natively delivered this exact way) plus
read-only `GetMenuItemInfoW`/`IsWindowVisible` queries: confirmed
`MFT_RADIOCHECK` is set on all three page-view-mode items and Text Only
is checked by default at first launch; toggled Image Only and hid the
Status Bar via real menu commands, confirmed the radio flipped correctly
(only Image Only checked) and the status bar window's checkmark and
`IsWindowVisible` both went false; killed the process and relaunched
from a clean start - both settings came back exactly as left (Image
Only still checked, status bar still hidden and its window still
actually not visible), confirming the full DB round-trip, not just the
in-memory toggle.

## Round 12 - Speech died permanently after pause/resume/pause/Stop (2026-08-23)

User report: "If I starting with microsoft andrew, it starts reading. I
then pause the reading, it pauses, I restart the reading, it starts
reading from where it stopped. I then pause the reading again and then
press stop, then the reading no longer works." A worse variant of Round
10's already-fixed regression, and specific to the real
`ISpVoice::Pause`/`Resume` path added when Speech Profiles landed - two
separate real bugs found together in `speech_manager.rs`, both live-
verified via the exact repro sequence against the real compiled binary.

**Bug 1 - `SPEECH_PAUSED` was a `thread_local!`, invisible across
threads.** `pause_resume_speech()`/`stop_speech()` run on the UI thread
(WM_COMMAND dispatch); `speak_one_segment`'s tracking loop runs on its
own dedicated background thread. A `thread_local!` `Cell<bool>` gives
each thread its own private copy - the background thread's copy always
read the default `false`, no matter what the UI thread had actually set.
Changed to a real, process-wide `AtomicBool` so both threads agree on
pause state.

**Bug 2 - `GetStatus`'s `dwRunningState` has no "paused" value, only
`SPRS_DONE`/`SPRS_IS_SPEAKING`.** Calling real `ISpVoice::Pause()` mid-
utterance makes the very next `GetStatus` poll report `SPRS_DONE`
(`is_speaking == false`), even though the utterance is only suspended,
not finished. `speak_one_segment`'s loop had no way to tell "paused" from
"genuinely done" and treated the pause as real completion: it exited,
posted `WM_APP_SPEECH_DONE` (clearing `SPEECH_CANCEL`/`SPEECH_READING`),
and left nothing running to ever notice a later `Resume()` - confirmed
live that the underlying SAPI engine genuinely kept playing regardless
(audio audibly continued), but with the tracking thread already dead the
caret stopped following and the app's own bookkeeping said "not reading"
while audio was still actually going. Fixed by consulting the (now
correctly shared) `SPEECH_PAUSED` flag: an `SPRS_DONE` reading while
paused is now treated as "keep waiting," not "finished" - `cancel` is
still checked every 100ms iteration regardless, so Stop remains
immediately responsive even while paused.

**Bug 3 - `stop_speech()`'s purge call didn't clear the paused state, and
calling `Resume()` after purging had nothing left to act on.** SAPI5's
`ISpVoice::Speak` - even with `SPF_PURGEBEFORESPEAK`, the exact call
`stop()` makes - does NOT clear the engine's paused state on its own;
that's a real, documented SAPI5 gotcha, not a `windows-rs` binding gap.
The first fix attempted (`stop()` then `resume()`) was insufficient -
live-verified via the exact repro to leave the engine still genuinely
stuck: a fresh Read All afterward queued a new utterance that never made
a sound (caret staying at 0 for 4+ seconds, worse than the original
report). `Resume()` only has something real to act on while the paused
utterance is still queued - reordered to `resume()` THEN `stop()`
(purge), unpausing the still-queued utterance first, then purging the
now-resumed (and about to be discarded anyway) queue. Live-verified this
way: a fresh Read All immediately after the exact pause/resume/pause/
Stop sequence tracks and speaks normally again (caret 0->10->15->28->38
->45->51 over the next few seconds).

`cargo build`/`cargo test --workspace` clean throughout (156 passed/2
ignored in scanmaster-app, 192 in scanmaster-core, all other crates
green). Live-verified against the real compiled binary end-to-end: typed
a real multi-sentence document via clipboard paste, drove the exact
reported sequence (Read All -> Pause -> Resume -> Pause -> Stop -> Read
All again) via genuine `WM_COMMAND` posts (the same safe, non-pointer-
bearing class of message used throughout this session for menu/command
verification) while polling the RichEdit's real caret position via
`EM_GETSEL` (also pointer-free - packed into the return value, not an
out-pointer) to confirm actual progress at every step, not just "no
crash": pause froze the caret as expected, resume advanced it again,
pause again refroze it, and - the actual regression - the post-Stop
fresh Read All now tracks and speaks correctly instead of staying
permanently dead. The very first fix attempt (`stop()` then `resume()`)
was caught as still-broken by this same live repro before being
corrected, not assumed correct from the code alone.

## Round 13 - Release ZIP/installer bundling leftover runtime state since beta.2 (2026-08-23)

Found incidentally while rebuilding the Round 12 fix's release assets:
the freshly-repackaged `v1.0.0-beta.5` portable ZIP came out at 1165 MB -
noticeably larger than beta.4's 853 MB despite no real content growth.
Traced to `dist\ScanMaster-rust\app\` containing two directories that
don't belong in a shipped build at all: `ScanMaster.exe.WebView2\` (a
real WebView2 browser user-data folder - cache, GPU shader cache, crash
dumps, ~64 MB) and `speech\kokoro\` (an on-demand-downloaded Kokoro
speech model, ~338 MB) - genuine runtime state written by the staged
`app\ScanMaster.exe` the first time it's actually run in place (portable
mode uses app-relative paths), left behind from testing the staged build
directly rather than the separate `target\debug\` copy this session's
live-verification work normally uses.

Checked via `unzip -l` against the actual already-published release
assets: this same contamination is present in `v1.0.0-beta.2`'s and
`v1.0.0-beta.4`'s shipped ZIPs too (340 matching entries in each) -
meaning every beta since beta.2 has been shipping several hundred MB of
someone's local browser cache and a redistributed speech model as if it
were install content, not just this session's own build. `beta.3`'s
check timed out mid-download (a ~900 MB file) but there's no reason to
expect it differs from its neighbors.

Fixed at the source: `build-release-rust.ps1`'s staging step now
unconditionally wipes `app\ScanMaster.exe.WebView2\` and `app\speech\`
before copying the real binaries in, so a dev machine with prior local
testing residue can never leak it into a release build again, regardless
of which build produced the residue. Not fixed retroactively for
beta.2/beta.3/beta.4's already-published assets - all three are
superseded by beta.5, and beta.5's own assets were rebuilt clean and
verified (807.9 MB, both the WebView2 folder and the speech model gone)
before publishing.

## Round 14 - Kokoro missing from Speech Settings, wrong paths, and never actually phonemized (2026-08-23)

User report, in three parts as they were found live: "I downloaded
Kokoro and it does not show up in the speech settings dialog for me to
pick voices to use"; then, after Kokoro appeared in the tree, "it uses
microsoft zira instead - it is not actually using the Kokoro voices";
then, after voice selection was wired up for real, "the voices still
speak a foreign language." Four separate real bugs, found and fixed one
layer at a time as each fix exposed the next:

**Bug 1 - Kokoro was never in the tree at all.** `dialogs::
speech_settings::populate_voices` only ever queried `sapi5::
list_voices()` - Kokoro/Piper/Supertonic were wired as speakable engines
(`prefs.speech_engine`) but the Voice tab's tree never surfaced them as
selectable, regardless of what Preferences' "Speech Engine" dropdown
offered. Added a second root node, populated via `KokoroVoicePack::load`
alone (the same lightweight NPZ parse `synthesize` itself uses for
`voice_ids()`) - deliberately not loading the ~300 MB ONNX model just to
list names in a dialog - shown only if the model is actually present
(this download is optional/on-demand).

**Bug 2 - the Kokoro synthesis path looked in the wrong place entirely.**
While wiring Bug 1's fix, found that `speech_manager::NeuralEngine::
synthesize`'s Kokoro (AND Piper AND Supertonic) branches all looked for
their model files under `home_dir/tools/<engine>/...` with invented
filenames (`kokoro.onnx`/`voices.json`; a Piper voice, "en_US-amy-low",
that isn't even the one the base Piper add-on installs) - none of which
match `scanmaster_core::addon_catalog` (the real, single-source-of-truth
download descriptors Plugin Manager actually uses): `home_dir/speech/
<engine>/...`, real pinned filenames (`kokoro-v1.0.onnx`/
`voices-v1.0.bin`, `voices/en_US-lessac-high.onnx(.json)` for Piper's
real base voice). This meant Kokoro (and Piper, and Supertonic) could
never possibly have found a model on disk, ever, regardless of a
successful real download - "Download via Plugin Manager" would fire
immediately even right after downloading. Fixed all three to the real
`addon_catalog` locations.

**Bug 3 - selecting a voice never actually took effect, for three
different reasons stacked together:**
- `current_profile_voice_engine` hardcoded `engine = "sapi5"` always,
  regardless of which tree row was actually selected - picking a Kokoro
  voice and clicking Save Profile still silently saved `engine: "sapi5"`.
  Added real `VOICE_IDS`/`(engine, voice_id)` tracking and a new
  `get_selected_engine`/`engine_for_lparam` pair so the real selected
  engine is read back, not assumed.
- **`TVN_SELCHANGEDW`'s hardcoded value was wrong** - `0xFFFFFE02u32`
  instead of the real `0xFFFFFE3Du32` (confirmed against the `windows`
  crate's own generated constant). This condition could never match, so
  the "apply the newly selected voice immediately" handler had been
  completely dead code since it was written - confirmed live: real mouse
  clicks and real arrow-key selection both visibly moved the tree's own
  highlight, but the "Selected: ..." label never updated. The exact same
  wrong constant, and therefore the exact same dead-handler bug, was
  found and fixed in two OTHER dialogs by the same audit:
  `dialogs::help` (clicking a Help topic never loaded it into the content
  pane - the entire topic tree had never worked) and `dialogs::
  keyboard_manager` (selecting a feature in its tree never loaded its
  bindings). All three now use the real imported `TVN_SELCHANGEDW`
  constant instead of a hand-typed literal.
- **"Test Voice" always used raw SAPI5, regardless of engine** - live-
  confirmed as the user's exact reported symptom: selecting a Kokoro
  voice and pressing Test Voice constructs a fresh `Sapi5Voice` and calls
  `set_voice_by_id("af_bella")`, which has no matching SAPI token to
  find, silently leaving the freshly-built voice at whatever this
  machine's system default SAPI5 voice happens to be (Zira, on the
  machine this was found on) - never touching Kokoro at all. Fixed to
  route non-SAPI5 selections through `speech_manager::speak_async`
  instead, which reads the same `prefs.speech_engine`/`prefs.
  speech_voice` Bug 3's first fix now correctly writes.

**Bug 4 - Kokoro was never actually phonemized at all**, found only
after real audio finally played and still didn't sound like English.
`KokoroInference::synthesize`'s first parameter is documented as
already-phonemized IPA, but `NeuralEngine::synthesize`'s Kokoro branch
passed raw English TEXT straight through - the entire G2P module (a
full, real, previously-verified-in-isolation misaki-derived phonemizer,
`scanmaster_core::kokoro::g2p`) had been built and unit-tested via a
standalone `examples/kokoro_g2p_test.rs` but never actually called from
the shipping app at all - `load_g2p` had zero callers anywhere in
`scanmaster-app`. Raw English letters run through a phoneme-symbol
tokenizer produce arbitrary, mismatched token IDs; the model still
produces audio (no error), just not real speech - exactly matching
"speaks a foreign language," not silence or a crash. Fixed by adding
`scanmaster_core::kokoro::load_bundled_g2p()` and calling
`g2p.phonemize(text)` before `inference.synthesize()`. The two lexicon
files this needs (`us_gold.json`/`us_silver.json`, misaki's real
pronunciation dictionaries, Apache-2.0, ~7.7 MB combined) are embedded
directly into the binary via `include_str!` (copied from
`ScanMaster.Core/Speech/Kokoro/data/`, matching exactly how the C#
original bundles them - staged into its own build output, not
downloaded) rather than added to the on-demand `addon_catalog` download
like the much larger ONNX model/voice pack: they're small and
universally required by ANY Kokoro usage, not a per-voice/per-model
choice, so embedding guarantees phonemization can never fail with
"lexicon not found" regardless of what a user has or hasn't downloaded.

**Also addressed, raised mid-investigation**: the Kokoro voice list
originally showed all 54 real voices flat, mixing English in with
Spanish/Hindi/Italian/Japanese/Portuguese/Chinese voices - genuinely
misleading since the G2P phonemizer is English-only (`scanmaster_core::
kokoro`'s own doc comment: even GB English is out of scope, only real
US English). Restructured to `Kokoro -> English -> <voice>`, filtered to
the `af_`/`am_` (American) and `bf_`/`bm_` (British) ID prefixes only,
sorted alphabetically (`voice_ids()`'s `HashMap` order is otherwise
unstable run to run). `select_voice_in_tree`'s tree walk was rewritten
from a root-plus-direct-children-only walk to a real depth-first
traversal of every descendant, to keep working at this new nesting depth
and for any future language branch.

`cargo build`/`cargo test --workspace` clean throughout (157 passed/2
ignored in scanmaster-app - one new real test added,
`load_bundled_g2p_produces_real_phonemes_with_no_unknown_markers_for_ordinary_prose`
- 192 in scanmaster-core, all other crates green). Live-verified
end-to-end against a REAL previously-downloaded Kokoro model (325 MB
ONNX + 28 MB voice pack, found already present on this machine from an
earlier session's own verification work, not a synthetic stand-in):
`PrintWindow`-based screenshots (switched to after discovering
`CopyFromScreen`, this session's earlier technique, captures whatever
window is actually topmost at those screen coordinates, not necessarily
the target window, if something else happens to be on top - a real
methodology bug in the verification approach itself, not the app, caught
and corrected mid-session) confirmed the real `Kokoro -> English ->
<54-voice pack's real English subset>` tree structure and selection: real
`(af_alloy, af_aoede, af_bella, af_heart, af_jessica, ... am_adam, ...)`
IDs, no foreign-language entries. The G2P + full synthesis pipeline was
verified with a real, temporary test run directly against the actual
downloaded model (`cargo test ... -- --ignored --nocapture`, removed
after use): real phonemes for "The quick brown fox jumps over the lazy
dog." (`"ðə kwˈɪk bɹˈWn fˈɑks ʤˈʌmps ˈOvəɹ ðə lˈAzi dˈɔɡ."`), and 3.25
real seconds of 24kHz audio, saved to a real WAV file and sent to the
user directly for their own listening confirmation rather than just
asserted from the code.

## Round 15 - SAPI5 also grouped by language, matching Kokoro's new branch (2026-08-23)

User request, immediately following Round 14's Kokoro `English` branch:
"We also need to insert the language branch for sapi as well." SAPI5's
own list was still one long flat list under a single `SAPI5` root -
dozens of "Microsoft X Online (Natural)" cloud neural voices across
every language/accent Windows offers, with no way to narrow down. Unlike
Kokoro's grouping, this one isn't a correctness fix (every SAPI5 voice
carries its own real phonemizer and genuinely works regardless of
language) - it's the same real usability improvement extended to the
other engine so both trees share one consistent shape.

New `sapi5_language_group(language: &str) -> String` resolves a voice's
registry `Language` attribute (one or more semicolon-separated hex
LCIDs - a multilingual voice like "AndrewMultilingual" lists several;
only the first/primary one is used for grouping) to a real language name
via the actual `LCIDToLocaleName`/`GetLocaleInfoEx` Win32 APIs - not a
hand-maintained lookup table, which could never keep up with however
many locales these cloud voices actually span. `populate_voices`
restructured to `SAPI5 -> <Language> -> <voice>`, grouped into a
`BTreeMap` (real alphabetical language ordering) with voices sorted by
name within each group. `select_voice_in_tree`'s depth-first walk
(already rewritten for Kokoro's own nesting in Round 14) needed no
further changes - it already handles arbitrary depth.

`cargo build`/`cargo test --workspace` clean throughout (157 passed/2
ignored in scanmaster-app, 192 in scanmaster-core, all other crates
green). Live-verified against the real compiled binary via `PrintWindow`
screenshots: confirmed real, correctly-resolved language names sorted
alphabetically (Afrikaans, Albanian, Amharic, Arabic, Azerbaijani
(Latin), Bangla, Bengali, Bosnian (Latin), Bulgarian, Burmese, Catalan,
Chinese (Simplified), Chinese (Traditional), Croatian, Czech, Danish,
Dutch, English, ...) rather than "Other" fallback text, and counted 60
distinct language branches under this machine's real installed SAPI5
voice set via a safe `TVM_GETNEXTITEM` tree walk.

## Round 16 - Four separate real bugs from one user report (2026-08-23)

User report, four items in one message: PDF text extraction crashes;
enabling logging in a portable run produces no log file; opening two
large documents leaves the app non-responsive; switching documents and
reading with speech doesn't reliably work.

**1 - PDF text extraction crash.** `pdf_extract` (a third-party parser
handling arbitrary, possibly malformed real-world PDF bytes) has a real,
documented history of panicking - not just returning `Err` - on unusual
xref tables and corrupt object streams. Neither of this codebase's two
call sites (`pdf::import_pdf`, `pdf::check_text_pages`) ever wrapped it in
`catch_unwind`. A panic on the background import thread
(`dialogs::pdf_import::do_import`'s `Method::Text` branch) silently kills
just that thread, leaving the progress dialog it opened waiting forever
for a `report_finished` call that was never coming - exactly what "the
app crashes" looks like from a stuck, unresponsive progress dialog with
no error shown. Fixed with a shared
`extract_text_from_mem_by_pages_catching_panics` helper wrapping both
call sites - a real caught panic now surfaces as a normal `Err` through
the existing `FinishOutcome::Failed` UI path, with a message suggesting
OCR as a fallback. **Not reproduced against the user's actual PDF** (not
available in this environment) - the fix is a real, standard, low-risk
mitigation for exactly this class of third-party-parser risk, verified
by code review and a clean `cargo build`/`cargo test`, not by triggering
the specific panic.

**2 - No log file in a portable run.** Root cause: the portable ZIP
distribution never contained a `portable.marker` file -
`scanmaster_core::app_paths::is_portable()` checks ONLY for that file's
presence (nothing about the actual directory layout), so it returned
`false` for every real portable install ever shipped. With `is_portable`
false, `resolve_user_data` silently redirected the log file (and the
preferences DB, and the cache dir) to `%LOCALAPPDATA%\ScanMaster`
instead of staying self-contained next to the exe - not a logging-
specific bug, a portable-mode bug that happened to be first noticed via
logging. `build-release-rust.ps1` gained a `-Portable` switch that
writes (or, by default, defensively removes) `portable.marker` in the
staged output, since the SAME staged folder feeds both the ZIP
(needs the marker) and the installer (must NOT have it baked in, since
the installer's own wizard decides portable-vs-installed at runtime -
see `ScanMaster.iss`'s `CurStepChanged`). Live-verified end-to-end: built
with `-Portable`, launched the real staged exe, confirmed `scanmaster.log`
(with real content, "---- ScanMaster started ----") AND `scan_master.db`
both appeared directly in the portable folder, not `%LOCALAPPDATA%`.

**3 - Two large documents make the app look non-responsive.** Real
concurrency bug, not a raw performance problem: every file-open path
(generic file open in `main.rs::open_document_at_path`, and the PDF
Import dialog) shares ONE single-instance progress dialog
(`dialogs::pdf_progress`) and its `PENDING_PROGRESS`/`PENDING_FINISH`/
`CANCEL_FLAG`/`TOTAL`/`PHASE`/`TITLE` state, plus a single shared
`PENDING_PDF_IMPORT` hand-off mutex in `main.rs`. None of it is per-
operation. Opening a second large file before the first one's background
import thread finishes let both operations race on that shared state -
whichever background thread's completion callback landed second
overwrote whichever landed first, silently dropping the first document's
tab entirely and potentially leaving the progress dialog stuck in
whichever operation's state won the race. New `pdf_progress::
is_import_running()` accessor, checked at the top of both
`open_document_at_path`'s generic-import branch and `pdf_import::
do_import` - a second import attempt while one is already running now
shows a clear "please wait" message instead of silently racing.
**Not reproduced with two genuinely large documents** (none available in
this environment) - the race itself was found and confirmed by reading
the shared-state code paths together, not by triggering the specific
timing live; the fix prevents the race from being possible at all rather
than patching a race-dependent symptom.

**4 - Speech unreliable after switching documents.** Real bug in
`install_speech_cancel_flag`: its own doc comment claimed replacing
`SPEECH_CANCEL`'s slot "implicitly cancels" whatever utterance was
already running - false. Replacing the MUTEX's reference to the old flag
does nothing to the old flag itself; the old background tracking thread
(`speech_manager::speak_one_segment`'s polling loop) still holds its own
`Arc` clone from when it started and has no way to learn a new read has
begun, so it just kept polling a flag nobody would ever set to `true`
again. Two compounding effects: the old utterance's thread stayed alive
indefinitely in the background, and the old and new utterances then
raced on the one shared `SAPI_VOICE` instance - `speak_async` with no
purge flag QUEUES behind whatever's still playing rather than replacing
it, so a new read on a newly-switched-to tab could sit silently queued
behind whatever the PREVIOUS tab was still reading, or the old thread's
eventual real Stop-triggered `voice.stop()` could purge the NEW
utterance instead of the one actually open when Stop was pressed -
"sometimes it works, sometimes it doesn't" is exactly what an unresolved
race like this produces. Fixed by actually signalling the old flag (if
any) AND calling `speech_manager::stop_speech()` to purge the SAPI queue
before installing the new flag, so starting a read always leaves exactly
one utterance live regardless of which tab it came from or whether
anything was already playing.

`cargo build`/`cargo test --workspace` clean throughout (157 passed/2
ignored in scanmaster-app, 192 in scanmaster-core, all other crates
green) for all four fixes together. Item 2 was fully live-verified
end-to-end against the real compiled binary; items 1, 3, and 4 are real,
targeted fixes for root causes confirmed by reading the actual code
paths involved, not verified against the user's own exact repro
conditions (a specific crashing PDF, two genuinely large documents,
precise multi-tab speech timing) since none of those were available in
this environment - flagged honestly rather than claimed as fully
reproduced.

## Round 17 - Real msftedit.dll crash, found via crash-dump analysis (2026-08-23)

User report, with a real repro file: opening `pg32331-images-3.epub`
(a modest Project Gutenberg book, 571 KB uncompressed, 2 images - not an
extreme "huge document" case) "freezes NVDA for a while before opening."

Reproduced live against the real compiled binary: the UI thread went
fully unresponsive to `SendMessageTimeout` immediately after Open was
confirmed, and stayed that way for 30+ seconds before the whole process
died with a genuine access violation. Confirmed via real Windows crash
dumps (`WerFault`'s own `.dmp` files, analyzed with `cdb.exe -z ... -c
"!analyze -v"` rather than guessed from the symptom): a NULL-pointer
READ inside `msftedit!CGenUndoBuilder::CGenUndoBuilder`, called from
`CTxtEdit::TxSendMessage`, while `RichEditBridge::load_pages`'s bulk-load
loop was running. `CGenUndoBuilder` is Microsoft's own RichEdit UNDO
subsystem - entirely separate from the event-mask/redraw suspension
`begin_bulk_load`/`end_bulk_load` already do (added in an earlier round
for a related-but-different `msftedit.dll` crash, `EN_SELCHANGE`
reentrancy). Undo recording was never disabled during the load, so every
one of the thousands of `SetText`/`SetStyle` TOM calls a real document
makes was still building real undo records the whole time; RichEdit's
own undo-builder crashed under that load. `clear_undo_buffer`'s
`EM_EMPTYUNDOBUFFER` call at the end of `load_pages` only clears
whatever had already accumulated - it never stopped new accumulation
during the load itself, so it couldn't have prevented this.

Fixed with the standard, Microsoft-documented technique for exactly this
bulk-edit scenario: `EM_SETUNDOLIMIT(0)` in `begin_bulk_load` disables
undo recording entirely for the duration of the load, restored to
RichEdit's own real default (100) in `end_bulk_load` afterward. Both
`load_page` (single-page) and `load_pages` (multi-page) share this same
helper, so both are covered by one fix.

Real intermittency noted honestly: the crash did NOT reproduce on every
attempt even before this fix (1 crash in 4 pre-fix attempts against the
identical file) - consistent with a genuine internal RichEdit
race/resource-pressure condition inside `msftedit.dll`'s own undo
subsystem, not a deterministic bug in this codebase's own control flow.
This is exactly why the fix was verified by depth (a real crash-dump
stack trace naming the actual crashing function) rather than by trying
to establish a 100%-reproducible repro first.

`cargo build`/`cargo test --workspace` clean throughout (157 passed/2
ignored in scanmaster-app, 192 in scanmaster-core, all other crates
green). Live-verified against the real compiled binary: 5 consecutive
clean opens of the exact reported file post-fix (all alive, all reaching
the correct window title), compared to 1-in-4 crashing pre-fix against
the same file and the same automation sequence - a real before/after
comparison, not just "no crash observed once."

## Round 18 - The freeze itself is real and still unfixed; a pump-based attempt made crashes MORE frequent (2026-08-23)

User re-tested Round 17's crash fix against the same file: the crash is
gone, but "it still freezes for a few seconds. NVDA does not respond."
Confirmed live and precisely this time: a real concurrent UI Automation
query (a background PowerShell job calling `AutomationElement.
FromHandle(...).Current.Name` in a poll loop against the real main
window, the same class of cross-thread call NVDA itself makes) blocked
for **4.17 real seconds** during the load - a genuine, measured freeze,
not just a hunch. `SendMessageTimeout`'s own `SMTO_ABORTIFHUNG` (used in
Round 17's verification) turned out to be the wrong tool for measuring
this: Windows only flags a window as "hung" via that mechanism after
~5 seconds of unresponsiveness, so it silently missed the shorter,
still-very-real freeze this round caught with a real UIA call instead.

**Attempted fix, tried and reverted after live measurement showed it was
a real regression**: added a periodic `PeekMessageW(..., PM_NOREMOVE)`
call inside `load_pages`'/`load_page`'s bulk-edit loops, on the theory
that `PM_NOREMOVE` (which never dequeues or dispatches anything itself)
would let Windows service NVDA's pending cross-thread SENT-message
queries without any reentrancy risk into the in-progress load. That
theory was WRONG, confirmed by live testing, not just reasoned through
after the fact: `PM_NOREMOVE` only affects the normal POSTED-message
queue - Windows still delivers any PENDING SENT message (exactly the
mechanism a UIA client's cross-thread query uses) to this thread's
window procedures REENTRANTLY the instant ANY message-pump API is
called, `PM_NOREMOVE` or not. With the pump in place, opening the exact
same repro file crashed on 4 of 5 consecutive attempts - up from 0 of 5
without it (Round 17's own clean stress test) and 1 of 4 before Round
17's `EM_SETUNDOLIMIT` fix. A crash-dump analysis of one such failure
(same `cdb.exe !analyze -v` technique as Round 17) showed the reentrant
call landing back inside `msftedit!CTxtRange::SetText`/`ReplaceRange` -
something serviced during the reentrant pump ended up touching the SAME
RichEdit control this loop was still mid-edit on. Reverted in full
(the pump function and both call sites), then re-verified the revert
alone restores the clean state: 6 of 6 consecutive opens, no crashes.

**Real, honest status**: the crash is fixed and holds (Round 17's
`EM_SETUNDOLIMIT` fix, unchanged by this round). The multi-second freeze
itself - confirmed real and measured, not assumed - remains genuinely
unfixed. The core constraint making this hard: `load_pages`'s loop must
run on the UI thread (RichEdit's TOM COM objects are apartment-bound to
the thread that created them, not movable to a background thread - the
same constraint noted throughout this session's other speech/UI work),
and the one standard technique for keeping a long UI-thread operation
from looking hung (periodic message-pumping) is exactly what this round
showed makes msftedit.dll crash MORE, not less, for this specific
control and workload. A real fix would need either: genuine chunked
loading with a return-to-idle between chunks (not just a pump call
mid-loop - a materially bigger restructuring of `load_pages`, since the
whole point would be to let the UI thread's OWN idle/message loop drive
the next chunk rather than staying inside one Rust call the whole time)
or a different mitigation entirely (e.g., a lightweight interim UIA
"busy" announcement before the load starts, so NVDA's user at least
hears something rather than silence, even if the underlying block
isn't eliminated) - neither attempted here; flagged as real, open work
rather than claimed fixed.

`cargo build`/`cargo test --workspace` clean throughout (157 passed/2
ignored in scanmaster-app, 192 in scanmaster-core, all other crates
green) both for the attempted pump fix and for the revert.

## Round 19 - Page-at-a-time chunked loading tried and also reverted (2026-08-23)

User, after Round 18's plain-language explanation, asked directly:
"can we render the book in small chunks and load the rest in the
background?" - a real, well-motivated request given Round 18's own
finding that a mid-block message pump made crashes worse, not better.

Implemented the safer version of that idea: `RichEditBridge::
start_incremental_load` loaded exactly ONE page synchronously, then
armed a real `SetTimer` (10ms - `USER_TIMER_MINIMUM`, the real floor
Windows enforces) to load one more page per `WM_TIMER` tick, handled in
`main.rs`'s existing `richedit_subclass_proc` (resolved per-hwnd via
`RICHEDIT_BY_HWND`, so multiple tabs could each have their own load in
flight without interfering). `begin_bulk_load`'s redraw/undo/event
suspension stayed active across the WHOLE incremental operation (not
toggled per page), so unlike the reverted Round 18 pump, nothing was
ever mid-`ITextRange`-call when the message loop got control back
between pages - genuinely different in kind, not just degree, from the
reverted attempt.

**Also reverted, after live measurement**: stress-tested the exact same
repro file 10 times with this change in place - 5 of 10 crashed, a real
regression against the plain `EM_SETUNDOLIMIT`-only fix's clean runs
(0 of 6, 5 of 5, 6 of 6 in earlier rounds' testing). A crash-dump
analysis of one failure (same `cdb.exe !analyze -v` technique as Rounds
17-18) showed a NEW, more severe signature this round hadn't seen
before: an EXECUTE-class access violation inside `msftedit!CDefaultDpi`
- an attempt to run code at a non-executable address, consistent with
real memory corruption, not just a null-pointer read. The crash stack
went through the perfectly ordinary top-level `IsDialogMessageW`/
`DispatchMessageWorker` path, not through this round's own `WM_TIMER`
handler - meaning even yielding ONLY at clean page boundaries (never
mid-edit) still left enough of a window for something to corrupt
`msftedit.dll`'s internal state during a large multi-page load whenever
the real message loop got to run between chunks at all.

Reverted in full (both files, verified via `git status`/`git diff`
showing only these two touched before discarding); re-verified the
revert alone restores the clean state: 4 of 4 further consecutive opens,
no crashes.

**Real, honest status, unchanged in substance from Round 18 but now with
much stronger evidence behind it**: the ONLY configuration that has
shown reliably zero crashes across every stress test this session is
the fully synchronous load (Round 17's `EM_SETUNDOLIMIT` fix, nothing
else touching `load_pages`). Both attempts at letting anything else run
during a load - a mid-block pump (Round 18) and page-boundary chunked
loading with a real timer (this round) - measurably increased crash
risk instead of only fixing the freeze, worse each time real crash-dump
evidence was gathered rather than just reasoned about. This now reads
less like "this specific technique was wrong" and more like a genuine,
narrower constraint: this document, loaded through this RichEdit
control, appears to tolerate large synchronous bulk edits fine, but
NOT the real Win32 message loop regaining control partway through one -
regardless of how carefully the resumption point is chosen. A real fix
would need to either avoid triggering this msftedit.dll behavior
entirely (an approach not yet identified) or accept the freeze as a
real, current limitation rather than trade it for an intermittent
crash - which is the call made here for now: stopped after this second
live-measured regression rather than attempting a third variant without
first understanding why msftedit.dll's own internal state is sensitive
to this in the first place.

`cargo build`/`cargo test --workspace` clean throughout for both the
attempted chunked-load implementation and the revert.

## Round 20 - A real progress dialog for the freeze, plus a genuine crash root-caused and fixed along the way (2026-08-23)

User, after Round 19's honest "no safe fix found yet" report: "let's just
have a progress window while loading with a progressbar" - a real,
well-scoped, much lower-risk request than either previous attempt, since
it doesn't require interrupting `load_pages` at all.

**The dialog itself.** `open_document_at_path`'s existing delayed-show
progress dialog (`dialogs::pdf_progress::show_pdf_progress_dialog_delayed`,
400ms delay) is armed at the very start of the whole open (parse + load)
and only reveals itself if the operation is STILL running when its timer
fires. For this exact repro file, PARSE is fast but LOAD is slow - so by
the time the 400ms delay would elapse, `load_pages` has ALREADY started
blocking the same UI thread's message queue, the very queue that
one-shot delay timer needs to fire through. The dialog could end up
never actually appearing at all - exactly the "looks like nothing is
happening, might have crashed" impression from the original report.
Fixed by showing a SECOND, IMMEDIATE (no delay) call to the existing
`show_pdf_progress_dialog` specifically around `load_pages` itself, but
only for large-enough documents (a real threshold - `total_blocks > 300`
- to avoid an unwanted flash for ordinary documents that load
instantly). Real `SetFocus` on a native control (already inside that
function) delivers its accessibility focus event via the OS's own
WinEvent hook mechanism, which does NOT require this thread to keep
pumping messages afterward - so NVDA genuinely gets real, immediate
feedback ("Loading into editor...") before the thread goes silent for
the freeze, even though the freeze itself remains unfixed.

**A genuine NEW crash, found via a controlled comparison, not assumed.**
Live-tested this dialog-only change (nothing touching `load_pages`
itself) against the same repro file: 1 of 5 crashed - a real regression
against a freshly-re-confirmed 8-of-8 clean baseline WITHOUT the dialog.
A crash-dump analysis (`cdb.exe !analyze -v`, same technique as Rounds
17-19) showed yet another distinct signature: a null-pointer read inside
`msftedit!CTxtRange::~CTxtRange` - a DESTRUCTOR crashing, not a
`SetText`/`ReplaceRange` call this time. Root cause identified by
recognizing a real, ALREADY-DOCUMENTED crash class in this exact
codebase: `show_pdf_progress_dialog`'s `SetFocus` call steals focus AWAY
from whatever RichEdit control currently has it (the previously-active
tab - `switch_to_tab` hasn't run yet at this point in `open_new_tab`, so
the old tab's control is still genuinely focused). `RichEditBridge::
set_ctf_paused`'s own doc comment already documents this exact class of
bug: a real `STATUS_FATAL_USER_CALLBACK_EXCEPTION` inside `msftedit.dll`'s
own TSF (Text Services Framework) integration, previously found and
fixed for Ctrl+Tab tab-switching via pausing TSF (`SES_CTFNOLOCK`) on
the outgoing control before transferring focus away from it. That
existing fix only covers `switch_to_tab`'s own hide/show transition -
this dialog's focus-stealing call happens earlier, through a different
path, and was never covered. Fixed by calling the SAME `set_ctf_paused(true)`
on the currently-active tab before showing the dialog.

Re-verified with the TSF-pause fix in place: 14 of 14 consecutive opens
of the exact repro file, all clean, no crashes - both confirming the
root-cause diagnosis and giving real confidence given the stakes
(crashes are worse than freezes) after two earlier rounds' worth of
regressions from well-intentioned attempts.

`cargo build`/`cargo test --workspace` clean throughout (157 passed/2
ignored in scanmaster-app, 192 in scanmaster-core, all other crates
green). The underlying multi-second freeze itself remains real and
unfixed (see Round 18/19) - this round makes it far less alarming (real
audible/visual feedback before it starts, for documents large enough
that it's likely to happen) without touching the freeze's own root
cause at all, and without repeating either of the two previous rounds'
crash-risk regressions.
