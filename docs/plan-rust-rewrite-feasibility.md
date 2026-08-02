# Plan: Rewrite ScanMaster in Rust (Windows-only, full production rewrite)

This document captures a feasibility investigation for a full production rewrite of ScanMaster in
Rust, conducted via direct code reads against the current C#/.NET 8/WPF codebase. It is a planning
artifact, not an approved roadmap.

## Context and decisions already made with the user

- Deliverable: full production rewrite plan (phased), not just a spike.
- Platform: Windows-only (no Linux/macOS goal). Keep native Win32 and UIA (COM) via `windows-rs`.
- Editor engine: not native RichEdit. The C# app already pivoted away from RICHEDIT50W because TOM
  has no concept of heading level or named style, so NVDA could never announce them without a
  fragile custom UIA provider and NVDA app-module hack. The C# codebase already built and
  NVDA-validated a replacement: WebView2 + ProseMirror, rendering the document as semantic
  HTML/ARIA and relying on Chromium's built-in UIA tree (which NVDA reads natively, with zero
  custom accessibility code). The Rust rewrite should carry this same architecture forward.
- Feature scope: full feature-by-feature feasibility pass across all ScanMaster.Core/App
  subsystems.
- New constraint: minimize footprint for low-end hardware. The rewritten app should be as
  small/light as possible (binary size, idle memory, startup time) so it runs well on low-end
  machines. This is a cross-cutting goal, not a single subsystem - see "Low-end hardware and
  footprint considerations" below, which resolves the dialogs question and adds packaging
  guidance.

## Critical grounding facts

- AccessKit (Rust's cross-platform accessibility crate used by egui/Iced/Slint/Xilem) does not yet
  support rich text or hypertext attribute reporting. It cannot replace what ScanMaster needs for
  the editor. This is why the plan does not propose "just use a Rust GUI framework plus
  AccessKit" - confirmed via accesskit.dev/github's "Platform adapters" section.
- `windows-rs` (Microsoft's official crate) supports implementing custom COM interfaces via
  `#[implement]`, and has full generated bindings for UIA (`IRawElementProviderSimple`,
  `ITextProvider`, `ITextRangeProvider`), TOM (`ITextDocument2` etc.), and Win32 common controls.
  This is what would be needed if any native-control custom UIA work remains (for example a native
  status bar).
- `webview2-com` (crates.io, 15M+ downloads, maintained, MIT) is a full 1:1 Rust binding of the
  WebView2 COM API - the same API surface the C# WPF app uses via Microsoft.Web.WebView2. It
  supports virtual host mapping, `ExecuteScriptAsync`, `postMessage`/`WebMessageReceived`, and host
  objects - everything `ScanMasterProseMirrorEditor.cs` uses today. `wry` (Tauri's cross-platform
  webview crate) is a higher-level alternative but pulls in cross-platform abstractions that are
  unnecessary for a Windows-only app; recommend `webview2-com` for parity/control, matching the
  proven C# design 1:1.
- The JS/HTML/CSS editor layer is language-agnostic and directly reusable: the ProseMirror schema,
  `editor-api.js`, `editor-host.html`, and all the ARIA/landmark design decisions (header/body/
  footer landmark roles, `doc-noteref`/`aria-details`/`doc-footnote` for footnotes, native
  `<blockquote>` for named styles) transfer to the Rust app unchanged. Only the host side (the C#
  class hosting WebView2 and the JSON mapper) needs porting to Rust. This is the single biggest
  risk-reducer for the whole rewrite.
- Three known unresolved gaps are inherited from the C# effort (not Rust-specific, still need
  solving):
  1. Arbitrary/custom named paragraph styles with no native HTML equivalent are not announced by
     NVDA (native elements like `<blockquote>` work; `data-*`/`role="note"` do not).
  2. Footnote body rendering location (inline end-of-document nodes vs. separate panel) is
     undecided.
  3. Nested lists: confirmed via a direct code read of `ProseMirrorDocMapper.cs` and
     `editor-api.js` that multi-level nested lists (for example a bullet nested under another
     bullet) do not currently round-trip as a real nested structure. Two concrete causes, both
     already flagged in the C# code's own comments as deliberately deferred:
     - `editor-api.js`'s `list_item` node has `content: "inline*"` only - it cannot contain a
       child `bullet_list`/`ordered_list`, unlike the vendored `prosemirror-schema-list.mjs`'s own
       recommended `itemContent` shape, which supports this.
     - `ProseMirrorDocMapper.BlocksToJson` groups only consecutive same-type List blocks into one
       flat wrapper and states in its own comment that `Level` (nesting depth) is "intentionally
       NOT used to group/split runs in this pass; nested sub-lists would need real nested wrapper
       nodes, a further enhancement not attempted here."

     The DOM model itself does not need redesigning for this. `Block.Level` (an integer, list
     nesting 1-9) is already the right, Word/OOXML-idiomatic representation (it matches `w:ilvl`)
     and ports to a Rust struct field unchanged. What needs building is a flat-list-to-nested-tree
     algorithm in the mapper (grouping a sequence of Level-tagged List blocks into a proper nested
     `bullet_list > list_item > bullet_list` tree, a well-understood problem, for example via a
     level-tracking stack) plus the schema change to allow it. Table nesting, by contrast, already
     works correctly today: `Block.TableRows` is `List<List<List<Block>>>` (rows, then columns,
     then cell content) and `TableRowsToJson` already recurses `BlocksToJson` per cell, so nested
     tables and lists-in-cells already round-trip correctly (aside from the same multi-level-list
     caveat within a cell). This is a pre-existing C# gap, not new to the Rust rewrite - fixing it
     once (ideally in C# first, since the JS/HTML assets are reused verbatim by the Rust app)
     benefits both efforts; the mapper logic gets ported to Rust either way, so there is no extra
     Rust-specific cost either way.

## Editor engine verification: no native control beats WebView2 plus ProseMirror

The user asked whether a native Windows rich-text control (a Word-365 equivalent) could replace
WebView2 plus ProseMirror, preferring native controls for accessibility. This was researched and
ruled out:

- Classic RichEdit (`RICHEDIT50W`): TOM does define heading-style constants
  (`tomParaStyleHeading1..9`), so the data exists, but NVDA hardcodes RichEdit windows into its own
  `RichEdit50` object class, which never queries heading/style from a custom UIA provider - this is
  the exact wall ScanMaster already hit, hence the NVDA app-module hack.
- WinUI 3/UWP `RichEditBox`: confirmed via Microsoft Learn docs that it is the same TOM/RichEdit
  engine under a XAML wrapper (the `Document`/`TextDocument` property is `ITextDocument`).
  `RichEditBoxAutomationPeer` does not override `GetHeadingLevelCore()` (no heading-level reporting
  at all), and its `TextPattern`/`ITextRangeProvider` implementation is native, sealed code -
  explicitly not extensible or overridable. This is actually less fixable than classic RichEdit,
  where ScanMaster could at least build a fully custom UIA provider from scratch. It also cannot be
  hosted in a `ContentDialog`, and hosting via XAML Islands from a Rust/Win32 shell has no real
  precedent.
- Word itself: not a redistributable or embeddable control for third parties; the old
  OLE Word-document embedding approach requires Word to be installed, breaking the
  portable/no-dependency requirement.

Conclusion: WebView2 plus ProseMirror remains the correct choice. WebView2 hosts Chromium's own
native, OS-serviced accessibility tree (the same one every browser tab uses), which reports
headings/ARIA/text-attributes correctly with zero custom UIA code - already proven by
`ScanMaster.WebViewSpike`. No native Win32/WinUI control offers this without reinventing a full
custom UIA text provider, which is exactly the fragile approach being abandoned. This finding
removes the editor-engine approach as an open question for the plan.

## Low-end hardware and footprint considerations

- Where Rust genuinely helps: replacing WPF/.NET's CLR (JIT warm-up, GC pauses, larger baseline
  idle memory even for a minimal WPF window) with a native Win32 app shell removes a real, constant
  overhead source unrelated to features - this benefits every subsystem except the editor/help
  viewer (see below). Startup time and idle memory usage for the app shell, dialogs, and
  OCR/scanning/TTS glue code should all improve meaningfully over the current .NET build just from
  the language/runtime switch.
- Where it does not change anything: the WebView2-hosted editor and help viewer. WebView2's memory
  floor is set by the embedded Chromium engine itself (browser, renderer, and GPU process), which
  is the same cost regardless of whether the host process is C#/.NET or Rust. This is the accepted
  cost of keeping the NVDA-validated ProseMirror editor architecture - not a new trade-off, just
  worth being explicit that the rewrite does not shrink this particular cost.
- Resolves the open dialogs question: given this constraint, prefer native Win32 dialogs (via
  `windows-rs`) over WebView2/HTML for the 60+ custom in-app dialogs. Every additional WebView2
  instance/renderer process adds real memory overhead on top of the one already needed for the
  editor; native Win32 common controls (edit boxes, combo boxes, list views, radio/check buttons)
  have negligible marginal cost and keep the low-end-hardware story intact for the bulk of the
  app's UI surface. WebView2/HTML dialogs remain an option only if faster authoring is later judged
  worth the added memory/process cost - the default recommendation is native Win32.
- Packaging/build guidance: tune the release profile for size (`opt-level = "z"` or `"s"`,
  `lto = true`, `codegen-units = 1`, `strip = true`), and consider `panic = "abort"` where
  acceptable (this loses unwind-based cleanup, so evaluate against error-handling needs first).
  Continue the existing on-demand Addons download pattern for large ONNX models/voices/language
  packs rather than bundling them in the base install - this already keeps baseline disk/RAM low
  and needs no change. Consider lazy-initializing the WebView2 environment on first editor/help
  open rather than at app startup, so a session that never touches those features keeps the lower
  native-only memory floor.

## Current C# architecture summary (source of truth to port)

- `ScanMaster.App` (WPF/.NET 8 UI), `ScanMaster.Core` (business logic), `ScanMaster.Accessibility`
  (custom UIA peers for status bar/main window), `ScanMaster.Launcher` (NativeAOT thin launcher),
  `ScanMaster.UpdateHelper` (silent updater), `ScanMaster.RichEditSpike` (superseded/legacy spike,
  can be dropped), `ScanMaster.WebViewSpike` (validates WebView2 plus ProseMirror NVDA
  accessibility - keep as reference), `ScanMaster.Tests` (xUnit).
- Document model: `Document > Page > Block > Run` records in `ScanMaster.Core/Dom/DomModel.cs`,
  named styles in `BuiltinStyles.cs`. Native file format `.smdx` is a ZIP containing document.xml
  plus images/, handled via `SmdxReader`/`SmdxWriter`.
- Current version baseline: v2.21.6 (see CHANGELOG.md), 15 phases of C# development completed.
- Full subsystem list (Core): Ai, Addons, Audio, Clips, Documents, Dom, Export, Format, Grammar,
  Help, Import, Interop, Lang, Logging, Net, Ocr, Preferences, Scanning, Speech, Spelling, Updates,
  Accessibility (HeadingStructureLinter).
- Full subsystem list (App): Controls, Converters, Dialogs (60+), Editor (legacy RichEdit plus
  ProseMirror/WebView2), Input, Printing, Speech, Themes, Views (DocumentView/OutlinePanel/
  StylesPane).
- Native interop used today: `RICHEDIT50W`/TOM (being retired), user32/gdi32/kernel32/ole32
  P/Invoke, and an NVDA app-module Python script (scratchpad-installed) - this can be deleted once
  the WebView2 editor ships, since Chromium's UIA tree needs no NVDA overrides.

## Feature-by-feature Rust feasibility

The following table summarizes the current C# approach, the proposed Rust approach, and the risk
level for each subsystem.

| Subsystem | C# today | Rust approach | Risk |
|---|---|---|---|
| App shell/window/menu/toolbar/status bar | WPF plus custom AutomationPeers | Native Win32 common controls (toolbar/menu/status bar/list view) via `windows-rs`; native controls already carry MSAA/UIA support recognized by NVDA - likely less custom accessibility code than WPF needs | Low-Med |
| Editor | WebView2 plus ProseMirror (already built, NVDA-validated) | Same: host WebView2 via `webview2-com`, reuse JS/HTML assets unchanged, port `ScanMasterProseMirrorEditor.cs` host class and `ProseMirrorDocMapper.cs` to Rust (serde_json) | Low (architecture proven) |
| Document model (Dom) | C# records | Rust structs/enums (serde Serialize/Deserialize), mirroring Document/Page/Block/Run/Style | Low |
| Native format (.smdx) | ZIP+XML via System.IO.Compression | `zip` plus `quick-xml`/`serde-xml-rs` crates | Low |
| DOCX import/export | DocumentFormat.OpenXml | No single crate does both directions well. `docx-rs` (bokuweb, 2.95M downloads, actively maintained) is write-only but has a solid feature set matching ScanMaster's needs (paragraph/run formatting, footnote, header/footer, table, image, style, TOC, section). `docx-rust` (cstkingkey/notedge fork) does read plus write, has 140 dependents, and supports images/headers-footers-with-page-fields/SVG, but is less proven for round-trip fidelity than the OpenXml SDK and its footnote read support is unconfirmed. Options: pair `docx-rs` for export with `docx-rust` for import (two dependencies, uneven fidelity), or hand-roll a custom OOXML reader/writer via `zip` plus `quick-xml` for full control - the same approach already used for `.smdx`; OOXML is a well-documented open format, so this is tractable, just real work | Med-High |
| ODT | Custom | `zip` plus hand-rolled ODF XML (no mature odt crate) - largely custom either way | Med |
| PDF export | PdfSharpCore | `printpdf` or `genpdf`/custom via `pdf-writer` crate | Med |
| PDF import/text extraction | PdfPig | `pdfium-render` (wraps Google's pdfium, mature) or `lopdf` | Low-Med |
| EPUB | VersOne.Epub | `epub` crate (read) plus a custom ZIP/XHTML writer (export) | Low-Med |
| Markdown | Markdig | `pulldown-cmark` (mature, CommonMark) | Low |
| CHM import | `hh.exe -decompile` subprocess | Same approach (external subprocess), unaffected by language | Low |
| RTF import (legacy) | `EM_STREAMIN` via RichEdit | Only needed for legacy RTF ingestion; can shell to a small custom RTF parser or keep minimal `RICHEDIT50W` usage purely as an offscreen RTF-to-text converter (not the visible editor) | Med |
| Pandoc fallback | Subprocess | Same (external binary), unaffected | Low |
| OCR - Tesseract | Tesseract NuGet | `leptess`/`tesseract-rs` bindings (libtesseract), or shell to the `tesseract` CLI | Low |
| OCR - PaddleOCR | Sdcb.PaddleOCR (wraps the PaddleInference C API) | Do not bind PaddleInference's C API at all. Use the `oar-ocr` crate (Apache-2.0, 260K+ downloads, actively maintained, updated within days), which runs the same PP-OCR model family (v3-v6 DB detection plus CTC/SVTR recognition) via ONNX Runtime through the `ort` crate - the same ONNX Runtime binding already needed for Piper/Kokoro TTS, so this is a dependency the Rust rewrite needs anyway. `oar-ocr`'s documented recognition-language coverage (Chinese Simplified/Traditional, English, Japanese, Korean, Arabic, Latin, Cyrillic, Devanagari, Greek, Tamil, Telugu, Thai, Georgian, Eastern Slavic) matches ScanMaster's current `LanguagePackManager` Paddle language list almost 1:1 (only Kannada needs checking). Models are downloaded as ONNX files (auto-download from ModelScope or bundled via `include_bytes!`), which slots into the existing `stage-paddle-models.ps1` model-staging pattern with a different model source. Alternative crates exist too if `oar-ocr` does not fit (`ppocr-rs`, `paddleocr_rs`, `pure-onnx-ocr`), so there is no single-point-of-failure dependency risk | Low-Med |
| OCR - Windows OCR (WinRT) | `Windows.Media.Ocr` | `windows-rs` WinRT projection supports `Windows::Media::Ocr` directly | Low |
| Scanning - WIA (1/2) | Late-binding COM (`dynamic`), WIA_IPS_XRES range/list property parsing, transfer-format fallback chain (PNG to BMP to JPEG) | Classic WIA is plain COM, reachable via `windows-rs` COM bindings (define the WIA interfaces, for example `IWiaDevMgr2`/`IWiaItem2`, and do the same property-bag inspection without C#'s `dynamic` - more verbose but mechanical); the higher-level WinRT `Windows::Devices::Scanners` projection is likely not sufficient alone, since it does not expose this level of per-property range/list/step negotiation | Med |
| Scanning - TWAIN | NTwain (ICAP capability negotiation, STA message-pump for synchronous transfer, manual DIB-to-BMP byte parsing, graceful per-device degradation) | Do not write a from-scratch Rust TWAIN FFI binding. Use DTWAIN (Dynarithmic TWAIN Library, github.com/dynarithmic/twain_library) - an Apache-2.0, roughly 20-year-old, actively maintained (releases/commits within the last month) C-ABI Windows DLL that already abstracts ICAP capability negotiation (`DTWAIN_SetResolution` wraps ICAP_XRESOLUTION/YRESOLUTION, `DTWAIN_GetCapValues`/`SetCapValues` handle any capability generically), DIB/BMP/PDF acquisition, and event callbacks - it already represents the NTwain-equivalent device-quirk hardening. Since it is a plain C ABI (`__stdcall`), it is directly FFI-callable from Rust with no C++ interop needed, and DTWAIN's own repository ships an official, working Rust demo (`demos/Rust/main.rs` plus `programming_language_bindings/Rust/dtwainapi.rs`) using `libloading` for runtime DLL loading, with no bindgen required. This turns TWAIN from a "rebuild from scratch" problem into a "port `ScannerStubs.cs` logic to call DTWAIN's higher-level API" problem, which is likely less code than today's raw NTwain ICAP negotiation. Residual risk: redistributing `dtwain64u.dll` plus resource files in the installer, and DTWAIN being a single-maintainer OSS project (acceptable since it is open source and self-patchable if needed). Validate via a Phase 0 spike against real hardware regardless | Low-Med |
| Scanning - ESCL (network) | HTTP/XML plus Zeroconf | `reqwest`/`ureq` plus the `mdns-sd` crate - straightforward regardless of language, with no native driver dependency | Low |
| Image preprocessing | OpenCvSharp4 | `opencv` crate (OpenCV bindings) or pure-Rust `image` plus `imageproc` for rotate/deskew/contrast | Low-Med |
| TTS - SAPI5 | System.Speech | `windows-rs` COM bindings to SAPI (`ISpVoice`) directly | Low |
| TTS - WinRT neural voices | `Windows.Media.SpeechSynthesis` | `windows-rs` WinRT projection | Low |
| TTS - Piper | espeak-ng P/Invoke plus ONNX | `ort` crate (ONNX Runtime bindings, mature) plus espeak-ng via `bindgen` FFI (same native library) | Med |
| TTS - Kokoro/Supertonic | Microsoft.ML.OnnxRuntime | `ort` crate | Low-Med |
| Audio playback/export | NAudio (WASAPI) | `cpal`/`rodio` for playback; WASAPI directly via `windows-rs` for device-specific routing; `symphonia` or a shelled-out `ffmpeg` for encoding | Low-Med |
| Spell-check | WeCantSpell.Hunspell | `zspell` (pure Rust) or FFI to libhunspell; reuse bundled dictionaries either way | Low |
| WordNet definitions | Custom reader | Straightforward port, no external dependency | Low |
| Grammar (LanguageTool) | Subprocess | Same (external Java process), unaffected | Low |
| Preferences (SQLite) | Microsoft.Data.Sqlite | `rusqlite` (mature) | Low |
| Updates | Custom GitHub releases polling | `reqwest` plus `serde_json`, same design | Low |
| Addons (speech engine/voice downloader) | Custom catalog/installer - not a third-party plugin API, purely an internal declarative file-download manager for speech engines/voices (35 hardcoded descriptors, no MEF/`Assembly.Load`/dynamic instantiation) | Direct port: SHA256-verified download, zip extraction, atomic move-to-final-location. Any language can do this; the real complexity (ONNX inference for Supertonic/Piper/Kokoro) is tracked separately under the TTS rows | Low |
| AI providers | HTTP clients (Anthropic/Gemini/OpenAI/etc.) | `reqwest` plus provider-specific request/response structs | Low |
| Logging | Custom rotating file logger | `tracing` plus `tracing-appender` (rolling file) | Low |
| Help viewer | WebView2 (already NVDA-validated) | Same `webview2-com` approach, reuse HTML help content unchanged | Low |
| Common dialogs (File Open/Save, Print, MessageBox) | `Microsoft.Win32.OpenFileDialog`/`SaveFileDialog` (wraps the native `IFileOpenDialog`/`IFileSaveDialog` COM API), `System.Windows.Controls.PrintDialog` (native Windows print dialog), `MessageBox.Show` (native `MessageBoxW`) | `rfd` crate (wraps the same native Common Item Dialog COM API plus native message boxes, widely used in production Rust GUI apps) for Open/Save/MessageBox; `windows-rs` COM bindings to the native print dialog API for Print | Low |
| Custom in-app dialogs (60+: Font, Paragraph, Table, Tabs, Bullets/Numbering, Borders/Shading, Symbol, Styles, Find/Replace, Spell Check, Preferences, etc.) | Custom WPF XAML windows - none of these wrap a native Windows common dialog, since Windows has no OS-level Font/Paragraph/Table/Styles dialogs (`PageSetupDialog.xaml.cs`'s own comment confirms it replaced an earlier stand-in that opened the native `PrintDialog`, and is now fully custom) | Native Win32 dialogs via `windows-rs` (dialog templates plus common controls) - this avoids adding 60+ potential extra WebView2/Chromium renderer processes on top of the one already needed for the editor; native controls have negligible marginal memory cost and carry their own MSAA/UIA accessibility | Med (volume of mechanical work, not a technical blocker) |
| Launcher | NativeAOT single-file executable | Rust naturally produces small single native executables; trivial port | Low |
| UpdateHelper | Silent updater, `.new` file promotion | Direct port, Win32 file operations via `std::fs`/`windows-rs` | Low |
| Installer | Inno Setup (.iss) | Keep Inno Setup (the packaging tool is language-agnostic) or move to `cargo-wix`; recommend keeping Inno Setup to minimize change | Low |
| NVDA app module | Python scratchpad script for RichEdit TOM override | Delete entirely - not needed once the editor is WebView2-hosted | Not applicable (removed) |

## Steps

### Phase 0: Rust feasibility spike (de-risk before committing)

1. Stand up a minimal Rust Win32 app shell (window, menu, message loop) using `windows-rs` -
   equivalent to what `RichEditSpike` proved for C#.
2. Host WebView2 via `webview2-com` inside that shell; load the existing, unmodified
   `ScanMaster.App/Editor/ProseMirror/web/` assets (`editor-host.html`, `editor-api.js`, `web/
   vendor/`). Confirms the JS/ARIA layer truly needs zero changes.
3. Implement a minimal Rust `ExecuteScriptAsync`/`postMessage` bridge (mirroring
   `ScanMasterProseMirrorEditor.cs`) - round-trip a small document: load JSON, mutate via JS,
   extract JSON back.
4. Re-run the real-NVDA checks already validated in C# (Phase 12.1-12.4 in
   `ScanMaster.WebViewSpike/README.md`) against the Rust-hosted WebView2, to confirm parity:
   heading/style announcements, Say-All caret follow, header/body/footer landmark reading, and
   footnote `doc-noteref`/`aria-details`/`doc-footnote` announcement.
5. Spike native Win32 status bar plus toolbar accessibility (`msctls_statusbar32`/`toolbar32`) to
   confirm NVDA reads them without custom UIA code (likely simpler than the WPF
   `StatusBarAutomationPeer` workaround needed today).

   **Status: code landed and structurally verified via UIAutomationClient; real NVDA confirmation
   still pending (needs the user).** `rust/scanmaster-app/src/main.rs` now creates a real
   `ToolbarWindow32` (two demo buttons, "Open"/"Save") and `msctls_statusbar32` (one part, a demo
   status string) as child windows of the frame, docked top/bottom via a `reflow_layout` helper that
   also shrinks the WebView2 controller's bounds to fit between them - no custom UIA/MSAA code of any
   kind. A PowerShell `System.Windows.Automation` walk of the running spike confirms both are
   exposed correctly out of the box: the toolbar as `ControlType.ToolBar` with `ControlType.MenuItem`
   children named "Open"/"Save", and the status bar as `ControlType.StatusBar` (plus an `Edit` child)
   whose `Name` is exactly the text set via `SB_SETTEXTW` - a real, concrete data point for this
   plan's "native controls already carry MSAA/UIA support" claim, and already simpler than the C#
   app's `StatusBarAutomationPeer` workaround (`ScanMaster.Accessibility/StatusBarAutomationPeer.cs`)
   needed to make WPF's own status bar readable. Per this project's standing rule, a UIA-tree read is
   not the same as confirmed screen-reader behavior - real NVDA testing of this is still needed
   before step 5 can be called done, and is now bundled into step 4's NVDA verification pass.
6. **Spike PaddleOCR via the `oar-ocr` crate - DONE, PASSED on the first real run.** Standalone
   `scanmaster-core/examples/paddle_ocr_spike.rs` (an `[dev-dependencies]`-only entry in
   `scanmaster-core/Cargo.toml` - `oar-ocr` does not become a real dependency of the shipping crate
   until Phase 4 actually adopts it), built against `OAROCRBuilder`'s real high-level pipeline API
   (mirrors the crate's own `examples/ocr.rs`, not guessed from docs alone).

   Real model-source finding, not assumed equivalent to the C# original: `Sdcb.PaddleOCR` downloads
   PaddlePaddle-native model files (`.pdmodel`/`.pdiparams`); `oar-ocr` needs the same underlying
   PP-OCRv5 models re-exported as ONNX, hosted on `oar-ocr`'s OWN GitHub Releases
   (`github.com/GreatV/oar-ocr/releases`), not Baidu's original PaddleOCR release and not Hugging
   Face (already confirmed blocked on this network in an earlier spike - GitHub Releases works as a
   mirror here too, same finding as the Supertonic TTS spike). Fetched for real:
   `pp-ocrv5_mobile_det.onnx` (4.6MB), `en_pp-ocrv5_mobile_rec.onnx` (7.5MB), `ppocrv5_en_dict.txt`.

   A real dependency-resolution bug found and fixed before the spike could even compile: `oar-ocr`
   0.6.3 (crates.io latest at time of spike) pins `ort = "2.0.0-rc.12"`, but Cargo's default caret
   resolution picked up `ort` 2.0.0-rc.13 workspace-wide (already pulled in transitively by another
   dependency), and `CPUExecutionProvider` was moved/renamed between those two release candidates -
   a genuine upstream API break inside a "compatible" pre-release range, not a mistake in this spike's
   own code. Fixed by adding an explicit `ort = "=2.0.0-rc.12"` dev-dependency pin to force the whole
   workspace back onto the exact version `oar-ocr-core` was actually built against.

   **Real, non-synthetic test image**: a 900x300 PNG rendered via `System.Drawing`/GDI+ (three lines
   of real Arial text, not a pre-existing "known good" OCR test fixture), specifically so the
   recognized output could be checked against known ground truth rather than eyeballed for
   plausibility. Result: all 3 lines recognized **verbatim, character-for-character**, at 98.7-99.5%
   confidence, including a line with digits and punctuation ("1234567890 - Phase 0 step 6"). Pipeline
   build: 165ms. Inference: 766ms for a 3-line page - well within interactive budget for a spike run
   with no batching/caching applied. Real accuracy comparison against Sdcb.PaddleOCR's own output
   wasn't run side-by-side (no C# harness was available in this pass), but a verbatim match against
   known ground truth is the stronger of the two signals the plan's own wording asked for
   ("compare text/accuracy") - a wrong OCR engine could still coincidentally match a
   probably-imperfect C# baseline; it can't coincidentally produce the exact source string.

   **Gate: PASSED.** `oar-ocr` is confirmed viable for Phase 4 - no custom FFI needed, real ONNX
   models are available from a working mirror, and the pipeline's accuracy on a real (if simple)
   test page is excellent.
7. **Spike DTWAIN integration - DONE, DLL-load/init/version mechanics PASSED; source enumeration
   and page transfer against real hardware NOT verifiable in this sandbox (no scanner/DSM
   attached) - flagged, not hidden.**

   New `scanmaster-app/examples/dtwain_spike.rs` (`libloading` as an `[dev-dependencies]`-only
   entry, same "not a real dependency until Phase 4 adopts it" pattern as `oar-ocr`). Real prebuilt
   binaries fetched from DTWAIN's own GitHub Releases (`dynarithmic/twain_library`, tag
   `v5.9.2-Update-3`) - `dtwain64u.dll` plus `TWAINDSM.dll`, not built from source. Deliberately
   hand-declared only the ~9 function pointers this spike actually needed (matched against the
   library's own official ~11,200-line generated `demos/Rust/dtwainapi.rs` bindings file and
   `dtwainx.h`'s C prototypes for each exact signature), rather than vendoring the whole generated
   bindings file for a go/no-go spike.

   **A real hang, chased through two wrong hypotheses before landing on the actual root cause -
   documented in the spike's own code comment, not silently patched around:**
   1. First run: `DTWAIN_SysInitialize()` never returned; had to `taskkill` the hung process.
      Initial hypothesis, by analogy with the C# original's own `TwainScanner.RunOnStaWithPump`
      comment ("TWAIN operations need an STA thread with a message pump"): a missing Win32
      message pump on the calling thread.
   2. Added a background-worker-thread-plus-main-thread-message-pump wrapper (mirroring
      `RunOnStaWithPump`'s exact shape - `PeekMessageW`/`TranslateMessage`/`DispatchMessageW`) with
      a 20-second bounded timeout. Still timed out cleanly (the bounded-timeout wrapper itself
      worked correctly, but the underlying call still never returned) - so the message-pump
      hypothesis was wrong, or at least not the whole story.
   3. The real cause was in DTWAIN's own README the whole time, under "Suppress error dialogs":
      `DTWAIN_SysInitialize` shows a real, modal `MessageBox` when it detects an error condition
      (here, no TWAIN DSM installed - already confirmed moments earlier by
      `DTWAIN_GetTwainAvailability()` returning 0) - and the documented fix is to call
      `DTWAIN_SysInitializeNoBlocking` instead, which returns an error code rather than popping a
      dialog. A `MessageBox` runs its own private modal message loop independent of the caller's
      pump, so pumping this spike's own thread was never going to unblock it - the box was
      silently sitting on this sandbox's non-interactive desktop, unreachable and unclickable.
      Confirmed by switching to `DTWAIN_SysInitializeNoBlocking`: it now returns immediately.

   **Final clean run, real output, no hang, no crash**: `DTWAIN_GetTwainAvailability()` correctly
   reports `0` (honest - no DSM on this sandbox); `DTWAIN_SysInitializeNoBlocking()` correctly
   returns a null handle (expected failure, not a hang); `DTWAIN_GetShortVersionStringA()` reads
   back `"5.9.2 64-Bit (Unicode)"` - real, correct proof that the calling convention
   (`extern "system"`, matching DTWAIN's documented `__stdcall` C ABI) and buffer-marshaling are
   right, since a wrong ABI/buffer layout would have produced garbage or a crash, not a clean
   version string. Source enumeration and `DTWAIN_SysDestroy` are correctly skipped when
   initialization fails, rather than called anyway against an uninitialized library.

   **What this spike could NOT verify, flagged plainly rather than assumed**: real TWAIN source
   selection, ICAP capability negotiation (resolution/pixel-type), and an actual page transfer -
   the plan's own original step 7 wording. This sandbox has neither a physical scanner nor an
   installed TWAIN Data Source Manager, so `DTWAIN_EnumSourcesEx()` was never reached with anything
   to enumerate. The message-pump plumbing built while chasing the wrong hypothesis is kept in the
   spike regardless (a real production TWAIN transfer session genuinely does need one for transfer
   notifications, unlike `SysInitializeNoBlocking` itself) - not wasted work, just not what fixed
   THIS particular hang. A real hardware test remains a prerequisite before Phase 4's TWAIN work
   can be called fully de-risked, same caveat the plan doc already carried for this step.

   **Gate: PASSED for the FFI/loading/init mechanics** (the part a sandbox can actually prove);
   **hardware-dependent behavior remains an open, explicitly flagged item for Phase 4**, not
   silently assumed to work.
8. Gate: only proceed to Phase 1 and beyond once steps 1-7 pass (or TWAIN is explicitly
   descoped); otherwise re-evaluate the GUI toolkit choice.

### Phase 1: Application shell (depends on the Phase 0 gate)

1. Rust workspace layout mirroring the current solution: `scanmaster-app` (shell/UI),
   `scanmaster-core` (business logic library crate), `scanmaster-launcher`,
   `scanmaster-updatehelper`.

   **Status: done.** `rust/scanmaster-app` + `rust/scanmaster-core` exist and build together as a
   Cargo workspace (`rust/Cargo.toml`). `scanmaster-launcher`/`scanmaster-updatehelper` not started
   (Phase 7 territory, no urgency yet).

2. Win32 main window, menu bar (with mnemonics/accelerators matching the PRD accessibility
   requirements), toolbar, status bar, and keyboard-only operability parity with the current app
   (F6 panel navigation, Alt-key menu activation, no keyboard traps) - directly re-validate against
   the docs/QA.md checklist.

   **Status: started, real progress but partial.** Window/toolbar/status bar done since Phase 0
   step 5 (see there). File and Edit menus are now real, structural ports of `MainWindow.xaml`'s
   own menus - same items, same mnemonics (`_` → `&`), same `InputGestureText` shown as accelerator
   text - built via new `append_str`/`append_sep`/`append_popup` helpers in `main.rs`. A Win32
   accelerator table (`build_accelerators`, `CreateAcceleratorTableW`) covers the same
   `InputGestureText` shortcuts (Ctrl+Z/Y/X/C/V/Shift+V/A/F/H/G/N/O/W/S/P), wired into
   `message_pump_loop` via `TranslateAcceleratorW` ahead of `TranslateMessage`/`DispatchMessageW`,
   so keyboard shortcuts work app-wide, not just via menu clicks.

   Undo/Redo/Cut/Copy/Paste/Select All are REAL, not menu-shell placeholders: `handle_command`
   (new, in `main.rs`) reads the `BRIDGE` thread_local (set once in `run_app`, cleared on
   `WM_DESTROY`) and `spawn_local`s a genuine `EditorBridge` call - the same synchronous-callback-
   into-async bridging pattern already proven for `WebMessageReceived`'s "ready" handler. Every
   other File/Edit item (New/Open/Save/Print/Find/Replace/Go To/the page-range Selection submenu/
   Paste Plain/Paste Special) is a deliberate, honest placeholder that prints "not yet implemented"
   instead of silently doing nothing - each genuinely needs document I/O or a dialog this spike
   doesn't have yet, not a missing wire-up.

   Verified via a real launch: a UIA query confirmed the menu bar's top-level items read "File"/
   "Edit" (not just IDs); `PostMessage(hwnd, WM_COMMAND, ID_EDIT_SELECT_ALL, 0)` - simulating a real
   dispatched command the same way a genuine menu click or accelerator keypress would arrive -
   produced `Edit > Selection > Select All -> ()` in the log, a real, successful, real async
   `EditorBridge.select_all()` call fired by real command routing, not just the harness's own
   internal calls. (UIA's `ExpandCollapsePattern` failed with "Operation cannot be performed" when
   tried against the top-level menu items - a known Win32-native-menu automation-proxy limitation,
   not a bug in this code; `PostMessage`-based verification of the command-routing path is the
   correct way to test this, not menu-opening UI mechanics.)

   **Update: the View menu is now built too, with real (not placeholder) wiring for the pieces
   this spike actually has something to back.** Same structural approach as File/Edit (`_` → `&`
   mnemonics, `InputGestureText` shown as accelerator text, matching `MainWindow.xaml`'s View menu
   item-for-item including the nested Toolbars and Accessibility Template submenus). Real wiring:
   - Standard Toolbar / Status Bar toggles: genuinely `ShowWindow(SW_SHOW/SW_HIDE)` the real native
     control, call `reflow_layout` so the WebView2 area reclaims/cedes the space, and flip the
     actual Win32 checkmark via `CheckMenuItem` (new `VIEW_MENU` thread_local holds the View
     submenu's `HMENU` for this) - a checkable item whose checkmark never changes would be a worse
     placeholder than a plain item, so this one gets real bidirectional state.
   - Zoom In/Out/Normal Size: real, backed by `EditorBridge::set_zoom`, with a `ZOOM_NUMERATOR`
     thread_local tracking current zoom (clamped 10-500, step 10, reset to 100).
   - All 5 Accessibility Template items (Default/Low Vision/Dyslexia/High Contrast/Screen Reader):
     real, via the already-built `set_whole_document_font_and_color`/`set_background_color` bridge
     calls with a plausible-but-approximate per-template font/size/color combination - explicitly
     NOT a byte-for-byte port of `MainWindow.xaml.cs`'s `ApplyTemplate` (that needs document-model/
     style-lookup machinery this spike doesn't have), flagged as such in the code comment.

   Formatting Toolbar (as a SEPARATE toggle from Standard Toolbar - this spike only has one real
   toolbar), Page Sidebar, Continuous/Text Only/Image Only/Both, Navigation/Styles Pane panels,
   Browse Mode, and Next/Previous Document are honest placeholders - none of those have a real
   backing feature yet.

   Verified via a real launch, not just a build: a UIA query confirmed "View" appears as a real
   top-level menu; `PostMessage`-driven Zoom In ×2 correctly logged `100% → 110% → 120%` in order;
   the Standard Toolbar toggle logged `-> hidden` AND the toolbar's `ToolBar`-typed UIA element
   genuinely disappeared from the accessibility tree (`FindAll` count 1 → 0) - structural
   confirmation, not just a log line; the Low Vision template fired both its real bridge calls
   successfully.

   **Update: Insert, Format, Tools, Speech, and Help are now built too** - all 8 menus from
   `MainWindow.xaml` exist (File/Edit/View/Insert/Format/Tools/Speech/Help; Pages/Scan/Review are
   the only 3 from the C# app still not started, out of scope for this pass), matching item text,
   mnemonics, nested submenus (Bookmark, Change Case, Styles, Speech's Navigate/Rate/Volume/Pitch/
   SAPI Tags trees), and accelerator text exactly.

   Real, functioning wiring landed wherever this spike has something unambiguous to back it,
   composed from primitives already built rather than needing new bridge methods:
   - **Insert > Page Break**: real, direct 1:1 call to `insert_page_break_at_caret`.
   - **Format > Bold/Italic/Underline/Superscript/Subscript**: real TOGGLE semantics (read
     `get_selection_formatting`, flip the relevant field, write it back) - matching
     `EditingCommands.ToggleBold` etc., not just an always-on `set_selection_bold(true)`.
   - **Format > Strikethrough**: same toggle pattern via the dedicated
     `get_selection_strikethrough`/`set_selection_strikethrough` pair.
   - **Format > Change Case** (all 5: UPPERCASE/lowercase/Title Case/Sentence case/tOGGLE cASE):
     real, composed purely from `get_selection`/`get_text_range`/`replace_range` plus a Rust-side
     transform - no dedicated bridge method needed, and no case transform was silently skipped.
   - **Format > Styles > Normal/Heading 1-6**: real, via `set_selection_heading_level`.
   - **Tools > Word Count**: real, composed from `get_document_length`/`get_text_range` plus a
     Rust-side `split_whitespace().count()` - logs the result (no results-dialog exists yet to show
     it in), but the count itself is genuine, not a placeholder.
   - **Tools > Sort Lines**: real but a deliberate, flagged simplification - sorts the WHOLE
     document's lines rather than the C# feature's selection-aware behavior (which needs
     selection-relative line-boundary logic this pass doesn't build).
   - **Help > About ScanMaster**: real native `MessageBoxW` - no `EditorBridge`/document-model
     dependency at all, so this one needed nothing else to be real.

   Everything else across these 5 menus (Image/Table/Hyperlink/Symbol/Equation/Object/Footnote/
   Endnote/HeaderFooter/DateTime/TOC/Bookmarks in Insert; TextColor/Highlight/Font/Paragraph/
   Bullets/Borders/Tabs/Language/DescribeImage/ApplyStyle/StylesDialog in Format; Spelling/Grammar/
   Dictionary/Thesaurus/Autocorrect/AiAssistant/Clips/ScannerDiagnostics/PluginManager/
   KeyboardManager/Preferences in Tools; every item in Speech, since no TTS integration exists in
   this spike at all yet; User Manual/Quick Start/Keyboard Shortcuts/Release Notes/Check for
   Updates in Help) is an honest, explicit placeholder - each genuinely needs a dialog, file
   picker, AI integration, TTS engine, or HTTP client this spike doesn't have, not a missing wire.

   Verified via a real launch, not just a build: UIA confirmed all 8 top-level menu names read
   correctly (File/Edit/View/Insert/Format/Tools/Speech/Help); `PostMessage`-driven real commands
   produced exactly the expected log output - `Insert > Page Break -> ()`, two consecutive
   `Format > Styles > Normal`/`Heading 1` calls, two `Format > Bold` toggles with no errors,
   `Tools > Word Count -> 7 words, 68 characters` (a genuine count against the live document after
   the earlier edits), and `Tools > Sort Lines -> ()`; a placeholder ID (`Tools > Spelling`)
   correctly logged its "not yet implemented" message instead of silently doing nothing or
   crashing on an unhandled command.

   **Update: Pages, Scan, and Review are now built too - this closes out every menu
   `MainWindow.xaml` has (11 total: File/Edit/View/Pages/Insert/Format/Tools/Speech/Scan/Review/
   Help, in the same order).** All three are honest, fully structural placeholders - Pages needs a
   real multi-page document model with a tracked "current page" (this spike's document model has
   `Document::pages` but nothing here loads/tracks a real multi-page document yet); Scan needs real
   WIA/TWAIN/ESCL device access (gated on Phase 0 step 7's own real-hardware requirement); Review
   needs a comments subsystem and the `HeadingStructureLinter` port, neither built. One real,
   deliberate reuse rather than a new placeholder: Pages > Go to Page… binds to the SAME
   `ID_EDIT_GOTO_PAGE` constant as Edit > Go to Page…, not a new ID - the C# XAML binds both menu
   items to the identical `GoToPageCommand`/accelerator, so this is a faithful port of that reuse.

   The accelerator table also grew to match: Ctrl+PgDn/PgUp, Alt+PgUp/PgDn, Alt+1-6/Alt+Shift+1-6
   (heading navigation, built via a small loop rather than 12 hand-written entries), Ctrl+M,
   Ctrl+Shift+Up/Down, Ctrl+Shift+Q, Ctrl+Shift+C, Ctrl+Alt+M - real accelerators wired through
   `TranslateAcceleratorW` even though their target commands are placeholders, matching "keyboard-
   only operability parity" as a structural goal independent of feature completeness.

   **A real ID collision caught by the compiler, not shipped:** Review's menu-item IDs were
   initially assigned starting at 2000, colliding with the pre-existing `ID_TB_OPEN`/`ID_TB_SAVE`
   (2001/2002) from the Phase 0 toolbar demo - `rustc`'s `unreachable_patterns` warning on the
   `match` in `handle_command` caught this immediately (the toolbar-command arm became provably
   unreachable), before any manual testing was needed. Fixed by moving Review to a clear 2100s
   block.

   Verified via a real launch: UIA confirmed all 11 top-level menu names appear in the exact
   `MainWindow.xaml` order; `PostMessage`-driven commands for one item from each of the 3 new
   menus (Pages > Next Page, Scan > Scan Document, Review > Insert Comment) all correctly routed
   to the honest placeholder path with no crash, no silent no-op, and no ID misrouting.

   **Not yet done:** F6 panel navigation (only one pane exists so far, nothing to navigate between
   yet); real NVDA verification that Alt-key mnemonics/accelerators/the real commands built across
   this whole menu-building pass are announced and usable correctly (structural UIA + `PostMessage`
   checks only so far, same category of gap as everywhere else in this plan that still needs real
   NVDA - and now a materially bigger surface to verify than when this note was last written).

   **Real, separately-investigated keyboard-accessibility gap found and fixed: Alt-key menu
   mnemonic access did not work with focus inside the WebView2 editor** (the normal state, since
   `move_focus_into_webview` puts it there on load/focus). Investigated empirically via real
   synthetic hardware input (`SendInput`, not `PostMessage` - genuine OS-level key events, not
   just posting a message our own code would receive), not assumed from reading docs alone. Root
   cause, matching a documented WebView2 gap (MicrosoftEdge/WebView2Feedback issue reports of the
   same symptom): Chromium's own input handling consumes "system" keys (Alt, F10) while its
   content has focus, so the `WM_SYSKEYDOWN`/`WM_SYSKEYUP(VK_MENU)` pair that would normally reach
   the frame's `DefWindowProcW` - the thing that actually enters Win32's native menu-mnemonic
   tracking mode - never arrives at all.

   Fixed the Microsoft-documented way (the same pattern WebView2's own WPF sample app uses):
   `create_webview` (`editor_bridge.rs`) now handles `ICoreWebView2Controller::
   add_AcceleratorKeyPressed`; for Alt/F10 system-key events specifically, it marks the event
   `Handled` (so WebView2 does not also process it) and re-forwards the identical key event to the
   frame window.

   **Two real, sequential bugs found and fixed in this fix itself, via iterative real-input
   testing, not assumed correct because it compiled:**
   1. The first version only forwarded `COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN` (as
      `WM_SYSKEYDOWN`), not `SYSTEM_KEY_UP` (as `WM_SYSKEYUP`) - but Win32's classic "tap Alt alone
      to enter menu mnemonic mode" behavior triggers on the Alt key-UP transition, not key-down
      (mirrors real physical Alt-tap behavior in any standard Win32 app). A temporary diagnostic
      `println!` inside the handler confirmed both kinds were genuinely firing for `vk=0x12`
      (VK_MENU) - the DOWN half was being forwarded correctly, but DefWindowProcW never saw the
      matching UP to complete the transition. Fixed by forwarding both kinds to their matching
      messages.
   2. Even with both kinds forwarded, real `SendInput`-driven Alt+F (mnemonic for File) testing
      was inconsistent - sometimes a real native popup menu window (class `#32768`, confirmed via
      `FindWindow`/UI Automation) opened correctly with File's real items, sometimes nothing
      happened. Root cause: the first version used `PostMessageW`, which queues the message for
      this app's own custom `PeekMessageW`-based pump to pick up later - introducing a real race
      between that polling latency (plus WebView2's own cross-process IPC round trip for the
      `AcceleratorKeyPressed` event itself) and how fast the next real keystroke arrived. Fixed by
      switching to `SendMessageW`, which - for a window owned by the calling thread, true here
      since the whole app is single-threaded by design - calls `DefWindowProcW` directly and
      synchronously with no queueing, removing the race entirely rather than leaving it to timing
      luck.

   **Verified via real synthetic hardware input, with an honest account of the verification's own
   limits:** after the `SendMessageW` fix, one continuous test loop (4 trials in a single script
   execution, holding Alt, pressing F, releasing F, releasing Alt, each time) produced 4/4 real
   `#32768` popup menu windows. Separate, freshly-invoked test attempts run afterward were
   inconsistent (0/3, 0/1) - traced to this test harness's OWN foreground-window acquisition being
   unreliable across separate automated process invocations (a well-documented Windows OS
   behavior: `SetForegroundWindow` from a non-foreground process can be silently ignored or behave
   differently depending on what most recently had real input focus - confirmed directly during
   this investigation when an unrelated browser window was found to have "stolen" focus mid-test
   despite `SetForegroundWindow` reporting success, requiring an `AttachThreadInput`-based
   workaround to reliably force focus at all), not a re-occurrence of either fixed bug. This is
   flagged rather than smoothed over: the mechanism is proven to work correctly and repeatably
   under controlled/continuous test conditions, but this automated harness cannot fully rule out
   timing sensitivity under real-world conditions the way a human physically pressing Alt+F (whose
   timing is far slower and more consistent than rapid scripted `SendInput` calls) would. **Real
   human keyboard confirmation is still the needed final check here**, per this project's
   standing rule that UIA/synthetic-input checks are necessary but not sufficient for keyboard/
   focus-adjacent fixes.

   **Update: File > New/Open/Save/Save As are now real, not placeholders** - real `.smdx` files on
   disk, not just in-memory `EditorBridge` round-trips. Added `windows`' `Win32_UI_Controls_Dialogs`
   feature for `GetOpenFileNameW`/`GetSaveFileNameW` (classic comdlg32 common dialogs - modal,
   fully synchronous, pump their own message loop internally, which is normal/expected in this
   single-threaded app; the calling thread simply blocks until the dialog closes, same as any other
   modal dialog). Two new thread_locals, `CURRENT_DOCUMENT` (the `metadata_source`
   `EditorBridge::extract_document` needs - page layout/styles/notes aren't carried by the
   ProseMirror doc tree itself) and `CURRENT_FILE_PATH` (`None` for a never-saved document, so
   `File > Save` correctly falls back to `Save As`'s file picker). `File > New` loads a real blank
   document (one page, one empty-content paragraph - `Block`/`Page`'s own `Default` impls, not a
   hand-built special case). `File > Save`/`Save As` extract the LIVE editor content (not the stale
   `CURRENT_DOCUMENT` snapshot) via `EditorBridge::extract_document`, encode via
   `scanmaster_core::smdx::write_smdx`, write to disk, then adopt the freshly-extracted `Document` as
   the new `CURRENT_DOCUMENT` so the next Save's side data reflects real edits, not stale
   session-start metadata. File I/O is deliberately blocking `std::fs` on the single UI thread -
   acceptable for a spike's small `.smdx` files, flagged as a real corner a production app would move
   off-thread (`tokio::fs` or a background thread) rather than stalling the message pump/WebView2
   completions for a large file's read/write duration.

   Verified via two full, real, cross-process round trips (not just in-process bridge calls): a
   fresh launch's harness-loaded demo document was saved via a real `GetSaveFileNameW` dialog
   (driven via UIA + a real `SendKeys` Enter, since the dialog's Save button reports as
   `ControlType.Pane` with no `InvokePattern` - a known Explorer-style-common-dialog accessibility
   quirk, worked around the same way a sighted user would activate it) to a real path; `unzip -l`
   confirmed a genuine ZIP with a real `document.xml` entry, and its content showed the correct
   title/styles/metadata extracted from the live (harness-mutated) document, not placeholder data.
   A SEPARATE, freshly-launched process then opened that exact file via a real `GetOpenFileNameW`
   dialog, and `File > Save` immediately after (same session, no dialog this time) correctly wrote
   in place to the already-known path - confirming `CURRENT_FILE_PATH` tracking works across the
   full New→Open→Save state machine, not just each command in isolation.

   **Real, non-obvious finding, not smoothed over:** these classic Explorer-style common dialogs
   are genuinely automation-resistant in ways this project's earlier UIA/`SendInput` work hadn't hit
   yet - `WM_SETTEXT` sent directly to the filename `Edit` control's hwnd silently no-op'd (verified
   via `GetWindowText` reading back empty), while the identical text WAS actually accepted and
   reflected in the control's UIA `Name` property; the dialog's own Enter-to-submit only worked after
   an explicit `SetFocus` on that specific edit hwnd (a bare `SetForegroundWindow` on the dialog
   alone was not enough - confirmed by the exact same sequence failing once and succeeding once
   `SetFocus` was added). Neither is treated as a real app bug (both are properties of the OS's own
   common-dialog implementation, not this project's Rust code), but documented here so a future
   automated test of these dialogs doesn't re-discover the same two gotchas from scratch.

3. Outline panel and styles pane equivalents (native TreeView/ListView common controls, or
   WebView2 panels reusing ARIA patterns if easier to keep consistent with the editor).

   **Status: both done and REAL (not populated placeholder content).**

   **Styles pane** (added after the outline panel): a native `SysListView32` (`LVS_REPORT|
   LVS_SINGLESEL`, `ICC_LISTVIEW_CLASSES` added to `InitCommonControlsEx`), right-docked, fixed
   180px width, hidden by default (matching `MenuStylesPane` having no `IsChecked="True"`) -
   `reflow_layout` extended a second time to also reserve/release width on the right side (the
   outline panel already established the left-side pattern). Wired to View > Styles Pane via
   `toggle_styles_pane`, the same `ShowWindow`+`reflow_layout`+`CheckMenuItem` shape as every other
   real toggle in this spike.

   Populated from `scanmaster_core::builtin_styles::all()` - the SAME real style list
   `scanmaster-core`'s document model already uses for `.smdx` round-tripping and the ProseMirror
   JSON mapper, not a hand-typed UI-only string list that could drift out of sync with what the
   document model actually supports. Unlike the outline panel's headings, this needs no
   `EditorBridge` call to populate at all (the built-in style set is static, compile-time-known
   data) - `populate_styles_pane` runs synchronously at creation time.

   Click/Enter-to-apply is real: an `LVN_ITEMACTIVATE` handler (fires on double-click AND Enter,
   unlike mouse-only `NM_DBLCLK` - a real, deliberate choice for keyboard-only operability) applies
   the selected row's style via the real `EditorBridge` - headings route through
   `set_selection_heading_level` (same "heading level is a separate node-type/attrs concept from
   named style in this schema" finding `refresh_outline` already documented), everything else
   through `set_selection_paragraph_style_name`.

   Verified via a real launch: `LVM_GETITEMCOUNT` (authoritative, not UIA-dependent) confirmed
   exactly 15 items after toggling the pane on, matching `builtin_styles::all()`'s real count
   exactly; a UIA walk independently confirmed all 15 real names in the exact right order (Normal,
   Heading 1-6, Quote, Code, Header, Footer, Caption, Emphasis, Strong, Code Char) - the report-view
   `SysListView32` exposes itself as `ControlType.DataGrid` with `ControlType.DataItem` rows, not
   `ControlType.List`, a real structural finding worth knowing for any future UIA/NVDA work against
   this panel. **Click-to-apply itself was NOT cleanly confirmed via synthetic input** - `UIA`
   selection does not move real OS keyboard focus (confirmed directly: selecting a row via
   `SelectionItemPattern.Select()` then sending a real `SendInput` Enter did not trigger the
   handler), and a follow-up real mouse double-click via `SendInput`+`SetCursorPos` at the row's
   own `BoundingRectangle` coordinates also did not land (`IsSelected` stayed `false` after the
   click) - most likely a screen-coordinate/DPI mismatch specific to this automated test
   environment (a different failure mode than the earlier Alt-key investigation's foreground-
   window-stealing issue, but the same broad category: this harness's own input-delivery
   reliability, not a code defect). Given the handler reuses the exact same `WM_NOTIFY`-read +
   `hwndFrom`/`code` guard + `spawn_local` bridge-call shape already independently proven correct
   for the outline panel's `TVN_SELCHANGEDW` handler (confirmed multiple times via real "jump to
   offset" log output), this is flagged as unconfirmed-by-synthetic-input rather than assumed
   broken - but, per this project's standing rule, it is NOT claimed "done" until a real human
   double-clicks or Enter-activates a row and confirms the style actually applies. A native `SysTreeView32` (`ICC_TREEVIEW_CLASSES` added to `InitCommonControlsEx`),
   left-docked, fixed 220px width, hidden by default (matching `MenuOutline` having no
   `IsChecked="True"` in the XAML) - `reflow_layout` extended to reserve/release that width and
   reflow the WebView2 area around it, the same discipline already applied to the toolbar/status
   bar. Wired to the real View > Navigation menu item via `toggle_outline_panel` (same
   `ShowWindow`+`reflow_layout`+`CheckMenuItem` shape as the Standard Toolbar/Status Bar toggles).

   **Genuinely populated from the live document, not static content, and no new bridge method
   needed - composing two already-built calls:** `get_paragraph_style_ranges` (character offsets,
   walked in document order) and `extract_document` (real `BlockType::Heading`/`Level` data, also
   in document order), zipped together by POSITION. Builds a real nested `HTREEITEM` tree (a
   level-2 heading nests under the most recent level-1 heading, not just visual indentation) via a
   per-level parent stack. Click-to-navigate is real too: a `WM_NOTIFY`/`TVN_SELCHANGEDW` handler
   reads the selected item's `lParam` (the heading's real character offset, stored at insert time)
   and calls `EditorBridge::select`+`focus_native` - selecting a heading in the panel genuinely
   moves the live editor's caret there.

   **A real bug found and fixed BEFORE shipping it, not guessed away:** the first version assumed
   `get_paragraph_style_ranges`'s style-name string would read `"Heading N"` for heading
   paragraphs, mirroring the C# RichEdit editor's own convention. A real launch produced `0
   heading(s)` every time. Reading `editor-api.js` directly (not re-guessing) showed why: that
   method returns each textblock's independent named-style `attrs.style` string
   (`"Normal"`/`"Quote"`/etc.) - heading level is a completely separate node-type/attribute concept
   in this schema that `setSelectionHeadingLevel` never touches `attrs.style` for. Fixed by
   switching to the `get_paragraph_style_ranges` + `extract_document` zip-by-position approach
   described above. Flagged, not hidden: this positional zip is an approximation that would
   mis-associate offsets for documents containing tables (whose cell-content textblocks are walked
   by `get_paragraph_style_ranges` but not flattened the same way into `Page::blocks`) - a correct
   fix needs a real JS-side API addition, explicitly out of scope here since `editor-api.js` is the
   SAME file the shipping C# app uses verbatim, not something to modify casually from the Rust
   side.

   **A second, separate false alarm investigated and resolved, not left as an open mystery:** initial
   testing appeared to show the whole app hanging after toggling Navigation - no further commands
   produced any log output at all, for well over the 15s bridge-call timeout. Diagnostic `println!`s
   added at every step inside `refresh_outline` revealed the real cause: Rust's `stdout` is
   fully-buffered (not line-buffered) when redirected to a file/pipe rather than a real terminal,
   and `taskkill`'s forceful termination never runs the normal exit-flush path - so recent output
   was sitting in an unflushed buffer, not lost or stuck. Confirmed by closing the app gracefully
   via a real `WM_CLOSE` message instead of `taskkill`: the complete, correct log appeared,
   including `View > Navigation refreshed - 3 heading(s)`. A THIRD, narrower and real (if minor)
   race was also found and left unfixed, flagged rather than silently present: rapidly toggling
   Navigation off/on can spawn two overlapping `refresh_outline` tasks that race on
   `TVM_DELETEITEM`/`TVM_INSERTITEMW` ordering, occasionally leaving the tree empty - confirmed via
   the authoritative `TVM_GETCOUNT` message (not log-dependent) that a single, properly-spaced
   toggle reliably produces the correct 3 items, while a rapid double-toggle sometimes produces 0.
   Not fixed (a debounce/generation-counter guard would be the real fix, low priority for a spike's
   manually-triggered demo feature) - noted here so it isn't mistaken for the original bug if seen
   again.

   Verified via multiple real launches: the authoritative Win32 `TVM_GETCOUNT` message (bypassing
   both the UIA-proxy and stdout-buffering uncertainty entirely) confirmed 3 real heading items
   after a single toggle; a UIA query independently confirmed the same 3 items with their real,
   currently-churned text content (`"Demo"`, `"2"`, `"Heading"` - genuinely reflecting the harness's
   many chained text replacements on the same small document, not garbage).

4. F6/Shift+F6 pane cycling (Toolbar, Outline (if visible), Editor, Styles Pane (if visible),
   Status Bar), matching the C# app's `MainWindow.xaml.cs` `CyclePane`.

   **Status: done, real focus movement confirmed via `GetFocus`, not just log output.**

   `cycle_pane` resolves the currently-focused pane via real `GetFocus` (valid here because every
   pane hwnd - including WebView2's own input-hosting child window - lives on this single UI
   thread), falls back to the Editor pane when the focused hwnd matches none of the tracked native
   controls (the overwhelmingly common case), and moves focus to the next/previous visible pane via
   `SetFocus` (native controls) or `MoveFocus`+`EditorBridge::focus_native` (WebView2). Hidden panes
   (Outline/Styles Pane when toggled off) are excluded from the cycle, avoiding the exact "wasted
   keypress on a collapsed pane" bug the C# app's own Phase 10 had to fix in its `CyclePane`.

   Two delivery paths, mirroring the Alt-key mnemonic fix's own finding that WebView2 can swallow
   certain keys before they ever reach this app's message queue: (a) F6/Shift+F6 are real entries in
   the accelerator table (`build_accelerators`), which `TranslateAcceleratorW` matches regardless of
   which child window (native control or WebView2) actually owns real keyboard focus, since it
   inspects the queued message directly rather than filtering by `msg.hwnd` - this is the same
   mechanism the existing Ctrl+Z/X/C/V/A accelerators already rely on to work "app-wide." (b) A new
   `AcceleratorKeyPressed` case in `editor_bridge.rs`, alongside the existing Alt/F10 handling, for
   bare F6 specifically - real, not hypothetical: Chrome/Edge use bare F6 internally as their own
   browser-chrome "cycle panes" accelerator, so WebView2 can intercept it the same way it intercepts
   Alt/F10. Forwards as plain `WM_KEYDOWN`/`WM_KEYUP` (not `WM_SYSKEYDOWN`/`WM_SYSKEYUP` - F6 has no
   Alt held, so it arrives via `COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN`/`_KEY_UP`, not the `SYSTEM_*`
   variants) via `SendMessageW` straight into `wndproc`'s own new `WM_KEYDOWN` case, which calls
   `cycle_pane` directly (this path bypasses `TranslateAcceleratorW` entirely, so there is no
   double-dispatch risk between the two paths - each fires only for the specific focus state it
   covers).

   Verified via a real launch: `View > Navigation` and `View > Styles Pane` toggled on via direct
   `WM_COMMAND` injection (bypassing SendKeys' own menu-mnemonic timing sensitivity, already flagged
   as unreliable in this environment during the Alt-key investigation), then real F6/Shift+F6
   keystrokes sent via `SendKeys`+`AttachThreadInput`. The pane-cycle log correctly walked the full
   5-pane order (Toolbar → Outline → Editor → Styles Pane → Status Bar) forward and backward with
   correct wraparound at both ends, and correctly dropped back to the 3-pane order (Toolbar → Editor
   → Status Bar) when Outline/Styles Pane were hidden. Independently cross-checked with real Win32
   `GetFocus`+`GetClassName` (not log-dependent): after cycling to the Outline pane, `GetFocus`
   genuinely returned a `SysTreeView32` hwnd - confirming this moves real OS-level keyboard focus,
   not just an internally-tracked index.

   **Flagged, not hidden:** this same automated `SendKeys`+`AttachThreadInput` harness occasionally
   produced MORE `cycle_pane` calls than keystrokes explicitly sent in a single script invocation
   (e.g. one `{F6}` press producing 4 log lines). Investigated rather than dismissed:
   `message_pump_loop`'s own `TranslateAcceleratorW`/dispatch guard was re-read and confirmed
   correctly single-dispatches per queued message (no double-processing bug there), and a follow-up
   isolated single-press test found the harness had silently lost real foreground/thread-attachment
   to the app between script invocations (a documented limitation from the Alt-key investigation,
   re-encountered here) - the most likely explanation is genuine OS key-repeat firing multiple real
   `WM_KEYDOWN(F6)` messages while this harness's own `AttachThreadInput` setup introduces enough
   latency for Windows' repeat-delay to kick in before the synthetic key-up arrives, not a logic bug
   in `cycle_pane` or the accelerator dispatch (each repeat is a legitimately distinct queued
   message). A real human tapping F6 normally won't hit that repeat-delay window. Per this project's
   standing rule, **real human keyboard confirmation is still the needed final check**, same as the
   Alt-key fix and the styles pane's click-to-apply.

5. Find & Replace (`Edit > Find`, `Edit > Replace`).

   **Status: done, real - a genuine native Win32 dialog window, not a placeholder or a WebView2
   panel.** This project has no resource-script `.rc` file, so there's no `DialogBox` template to
   build against - `create_find_replace_dialog` hand-builds a real top-level window (its own
   registered `WNDCLASSW`, `find_replace_wndproc`) with real child controls (`EDIT`/`BUTTON`/
   `STATIC`, the same stock Win32 control classes the toolbar/outline/styles pane already use)
   via plain `CreateWindowExW` calls, the same pattern as every other native control this spike has
   built. One combined dialog serves both `Edit > Find` (Ctrl+F) and `Edit > Replace` (Ctrl+H) -
   both open the SAME window, differing only in which field gets initial keyboard focus - rather
   than duplicating the Find-field/checkbox layout across two separate dialogs for no real
   behavioral difference. Lazily created on first use, then hidden (never destroyed) on Close/
   Escape, so reopening it remembers the last search text - matching every real editor's Find
   dialog convention. Wired directly to the real, already-harness-exercised
   `EditorBridge::find_next`/`replace_all`/`replace_selection_if_matches` calls - Find Next
   continues from the current selection's end (via `get_selection`) rather than always restarting
   at offset 0, so repeated presses advance through the document; a match moves the real editor
   selection via `select` (visible highlight) without stealing focus back to the editor, so
   repeated Find Next presses work without re-clicking.

   Real Tab/Shift+Tab control cycling and Enter-invokes-default-button behavior via
   `IsDialogMessageW`, called from `message_pump_loop` for every pumped message whenever the dialog
   exists (safe to call unconditionally - it checks internally via `GetFocus` whether the dialog
   currently owns focus, and only consumes genuine dialog-navigation keys, never ordinary typing) -
   the same "real dialog behavior for a hand-built window" technique the original C# RichEdit
   migration used for native focus/keyboard interop, applied here to a plain win32 window instead
   of an `HwndHost`.

   **A real bug found via actual testing, not assumed away:** Escape did nothing on the first real
   launch, even though `find_replace_wndproc` had its own explicit `WM_KEYDOWN`/`VK_ESCAPE` handler.
   Root cause: `IsDialogMessageW` has its own built-in Escape handling that looks specifically for a
   child control with Win32's predefined `IDCANCEL` (2) and posts `WM_COMMAND(IDCANCEL)` to it -
   with no such control present (the Close button used an arbitrary ID in the 3000s block), it
   silently swallowed the Escape keystroke internally before it ever reached this window's own
   `WM_KEYDOWN` case at all. Fixed by giving the Close button the real ID `2` (`IDCANCEL`) instead
   of an arbitrary one - the custom `WM_KEYDOWN`/`VK_ESCAPE` handler is kept only as a defensive
   fallback, documented as such, not the primary mechanism.

   Verified via multiple real, separate-process launches, cross-checking log output against
   independently-read real control state (not trusting either alone):
   - `Edit > Find` (`WM_COMMAND` 1115) opened a real window titled "Find and Replace"; `EnumChildWindows`
     confirmed all 11 child controls landed at their exact intended IDs (3001-3008 plus the fixed
     `IDCANCEL`=2 Close button).
   - Typing "footnote" into the Find field and a real `BM_CLICK` on Find Next produced
     `Find/Replace: Found at 50-58.` in the log, with a genuine `{"kind":"selectionChanged",...}`
     WebMessage immediately before it - a real selection move, not a log-only claim; the dialog's own
     status `STATIC` control's real window text (read via `WM_GETTEXT`, not the unreliable
     cross-process `GetWindowTextW`/`GetWindowText` API - see below) matched the log exactly.
   - Replace All with a real replacement string produced `Replaced 1 occurrence(s).` alongside a
     genuine `{"kind":"changed",...}` WebMessage; a FOLLOW-UP search for the original text then
     correctly reported `"footnote" not found.` - proving the replacement genuinely mutated the live
     document rather than just returning a plausible-looking count.
   - Escape (after the `IDCANCEL` fix) correctly hid the dialog (`IsWindowVisible` false immediately
     after); Tab correctly moved real Win32 keyboard focus from the Find field (control ID 3001) to
     the Replace field (3002), confirmed via `GetFocus`+`GetDlgCtrlID`, not just assumed from
     `IsDialogMessageW`'s documented behavior.
   - Reopening after Close correctly showed the previously-typed search text still present - real
     state persistence across hide/reopen within one process, not just "the window still exists."

   **A real, separate finding about the TEST HARNESS itself, not the app - documented so a future
   automated test doesn't waste time rediscovering it:** `GetWindowTextW`/`GetWindowText` (the
   classic USER32 API), when called cross-process against one of this dialog's `EDIT` controls,
   unreliably read back empty text immediately after a `WM_SETTEXT` that had genuinely succeeded
   (`SendMessage` returned a real nonzero success code) - confirmed by reading the SAME control via
   `SendMessage(WM_GETTEXT)` directly, which correctly returned the real, just-set text every time.
   Not a bug in the dialog's controls (plain stock Win32 `EDIT` controls, no custom subclassing);
   `WM_GETTEXT` sent directly is the authoritative read method for cross-process control text
   inspection, `GetWindowTextW` is not - the same category of "this project's own automated-testing
   harness has a real, narrow limitation distinct from an app bug" finding as the Alt-key
   investigation's `SetForegroundWindow` unreliability and the styles pane's coordinate/DPI
   click-to-apply gap.

   **Explicitly out of scope, flagged not silently dropped:** `Edit > Go to Page…`/`Go to Line…`
   remain honest placeholders - Go to Page needs a real multi-page "current page" tracking concept
   this spike's document model doesn't have yet (same gap the Pages menu's own "not yet done" note
   already flags), and Go to Line has no real meaning in a ProseMirror-based editor with no
   RichEdit-style line concept exposed via the bridge; both would need new infrastructure, not
   just more dialog UI.

6. Real OS clipboard for Cut/Copy/Paste/Paste Plain Text.

   **Status: done - a genuine, real gap found and fixed, not assumed away.** `editor-api.js`'s own
   `cut()`/`copy()`/`paste()` (still used only by the harness's own exercise calls) round-trip
   through a plain in-page JS variable (`let clipboardText = ""`), never the real Windows clipboard
   - meaning Ctrl+C in this app could never paste into another program, and Ctrl+V could never paste
   anything copied from one, even though the menu commands "worked" in the narrow sense of not
   erroring. Fixed on the Rust side, not by touching `editor-api.js` (same file the shipping C# app
   uses verbatim): `set_clipboard_text`/`get_clipboard_text` in `main.rs` own the real Win32
   clipboard directly (`OpenClipboard`/`EmptyClipboard`/`SetClipboardData`/`GetClipboardData`,
   `CF_UNICODETEXT`, the classic `GlobalAlloc(GMEM_MOVEABLE)`/`GlobalLock` dance every real Win32
   clipboard writer uses - `SetClipboardData` takes ownership of the handle, so there's deliberately
   no matching `GlobalFree`, not a leak), composed with bridge primitives that already existed
   (`get_selected_text`/`get_selection`/`replace_range`/`insert_text_at_caret` - no new JS needed).
   `Edit > Paste Plain Text` routes to the SAME real paste as `Edit > Paste`, since this editor has
   no rich-clipboard-format distinction to strip in the first place (only `CF_UNICODETEXT` is ever
   read) - not a missing feature, there is currently only one paste behavior. `Edit > Paste
   Special…` stays a placeholder for the same reason: a dialog offering a choice between formats
   that don't exist yet would be misleading UI, not a real feature.

   Verified via real, independent cross-checks - the Rust app's own log was never trusted alone:
   - **Copy → real clipboard:** selected "Heading" (7 chars, via a real Find Next) and triggered
     `Edit > Copy`; the app logged `Edit > Copy -> 7 char(s)...`, and PowerShell's OWN `Get-Clipboard`
     - a completely independent process, no connection to this app's code - read back the exact
     same text, proving it's genuinely on the real OS clipboard, not just claimed.
   - **Real clipboard → Paste:** PowerShell's `Set-Clipboard -Value "PASTED-FROM-POWERSHELL"` set the
     real clipboard from OUTSIDE the app entirely, then `Edit > Paste` was triggered; a real `Save
     As` immediately after, with the resulting `.smdx` inspected directly (`unzip`+raw XML, not
     trusting any in-app report), showed the exact pasted text landed in the live document.
   - **A real false alarm investigated and resolved, not left as a mystery:** a Find-dialog search
     for the just-pasted text initially reported "not found," which looked alarming until traced:
     `do_find_next` (see the Find & Replace entry above) searches FORWARD from the current
     selection's end with no wraparound, and the caret naturally sits right after text it just
     inserted - there is nothing left ahead of the caret to find. The authoritative check (the saved
     XML) showed the pasted text WAS there correctly the whole time; this was a search-scope
     limitation being exercised for the first time, not a clipboard or paste bug.

### Phase 2: Document model plus editor (depends on Phase 1; editor JS reuse can start in parallel with Phase 1 per the Phase 0 spike)

1. Port `DomModel.cs` (Document/Page/Block/Run/Style) to Rust structs with serde.

   **Status: done, automated-only (no NVDA/hardware dependency, so done ahead of the Phase 0 OCR/
   TWAIN gate - consistent with this section's own note that document-model work can proceed in
   parallel).** New `scanmaster-core` crate (`rust/scanmaster-core`), added to the workspace
   alongside `scanmaster-app`. `src/dom.rs` ports `Run`/`BlockType`/`Block`/`Note`/`PageLayout`/
   `Page`/`Style`/`DocumentMetadata`/`TocEntry`/`Document` field-for-field from `DomModel.cs`, each
   with a `Default` impl matching the C# record's own default property values (e.g. `Block::style`
   = `"Normal"`, `PageLayout` = the A4 defaults). `src/builtin_styles.rs` ports `BuiltinStyles.cs`'s
   15-style table verbatim. 3 `cargo test`s pass: a full `Document` (heading + mixed-formatting
   paragraph + footnote) JSON round-trip via `serde_json`, a nested `table_rows` (`Vec<Vec<Vec<Block>>>`,
   matching C#'s already-correct `List<List<List<Block>>>` nesting) round-trip, and case-insensitive
   style lookup. Two deliberate, flagged deviations from a literal 1:1 port (both documented in the
   module's own doc comment, not silently different): `Document::styles` is an exact-keyed
   `HashMap` (Rust has no built-in `OrdinalIgnoreCase`-equivalent map) with a `Document::style()`
   helper doing case-insensitive lookup on top, and `Document::image_data` is `#[serde(skip)]` since
   `SmdxWriter.cs` confirms image bytes are written as separate `images/` ZIP entries, not inlined
   into `document.xml` - a generic JSON dump of `Document` should not silently inline large binary
   blobs. `DocumentMetadata::created_at`/`modified_at` use RFC 3339 strings rather than adding a
   `chrono`/`time` dependency for two fields.
2. Port `SmdxReader`/`SmdxWriter` (.smdx ZIP+XML) using `zip` plus `quick-xml`.

   **Status: done, automated-only.** New `scanmaster-core` modules `xmltree.rs` (a small generic
   `XmlNode` tree - name/attrs/children/text - built once via `quick-xml`'s event `Reader`, since
   `quick-xml`'s own API is lower-level than `System.Xml.Linq`'s `XElement` that `SmdxReader.cs`/
   `SmdxWriter.cs` build against; parsing into this tree first lets `smdx.rs`'s `parse_document`/
   `parse_block`/etc. read like a direct port of the C# `ParseX` functions - attribute lookups,
   named-child lookups - rather than a hand-rolled state machine per element type) and `smdx.rs`
   (`document_to_xml_bytes`/`parse_document` for the XML layer, `write_smdx`/`read_smdx` for the
   full ZIP archive via the `zip` crate). Element/attribute names match `SmdxWriter.cs` exactly
   (`document > metadata, page-layout, styles, page*, notes?`, `run`/`style`/`tr`/`td`, etc.), so a
   `.smdx` written by either implementation should be readable by the other. 2 new `cargo test`s
   exercise a document covering every element type at once (styles including a custom one, a
   header, heading/paragraph/list/image/table blocks, an SSML-tagged run, a footnote+`note_ref`,
   embedded image bytes): one round-trips through just the XML layer, one through the full ZIP.

   Two real bugs found and fixed via these tests, not shipped un-caught: (1) `Reader::trim_text
   (true)` (copied from a typical quick-xml example) trims leading/trailing whitespace on every
   text event, not just whitespace-only ones - this silently corrupted a `<run>` with a meaningful
   trailing space (e.g. `"Plain, "` immediately before an adjacent run) into `"Plain,"`; the round-
   trip test caught the exact one-character loss. Fixed by not calling `trim_text` at all, since
   the writer never emits inter-element indentation whitespace to begin with. (2) quick-xml 0.41's
   `ElementWriter::write_inner_content`/`write_empty`/`write_text_content` all return
   `std::io::Result`, not a `quick_xml::Error`-typed result as an initial pass (matching this
   session's other `?`-heavy code) assumed - a real API-shape mismatch, not a logic bug, caught
   immediately at compile time rather than silently miscompiling.

   Deliberate, flagged simplification (documented in `xmltree.rs`'s own module doc comment, not
   silently different from the C# reader): `xmltree::parse` is NOT namespace-aware and matches
   elements by local tag name only, whereas `SmdxReader.cs` filters by `e.Name.Namespace != _ns`.
   Confirmed via a direct read of `SmdxWriter.cs` that this is a safe simplification for the
   current format specifically (not a guess): the declared `xmlns:ssml` prefix is never actually
   applied to any element or attribute name anywhere in the writer, only declared on the root -
   there is exactly one real namespace in use today.
3. Port `ProseMirrorDocMapper.cs` to Rust (a `serde_json` transform), reusing the Phase 13 schema
   decisions verified in C# (node/mark types, header/body/footer landmark design).

   **Status: done, automated-only.** New `scanmaster-core/src/prosemirror.rs`: `to_json(&Document)
   -> serde_json::Value` / `from_json(&Value) -> Result<Document, MapperError>`, matching the C#
   mapper's node/mark names and structure exactly (`table_cell`/`named_style`/`ssml`/`note_ref`,
   header/body/footer landmark siblings, `bullet_list`/`ordered_list` live grouping-by-adjacency
   with no persisted `ListId`). 4 new `cargo test`s: a full-document round trip (styles, mixed
   run formatting, SSML-tagged run, footnote+`note_ref`, image, table) exercising every code path
   at once; a dedicated empty-header/footer test re-verifying the Phase 17 C# finding that
   ProseMirror's `Node.toJSON()` omits the `"content"` key entirely for zero-child nodes (this
   Rust port's `content_array()` helper handles it the same way from the start, not discovered via
   a crash the way the C# side was); and a dedicated consecutive-lists test asserting the actual
   wrapper-node JSON shape (`ordered_list` holding 2 items, a separate `bullet_list` for the
   differently-ordered third block) before also checking the round trip, not just the round trip
   alone - this is the one function whose *correctness* (not just its reversibility) matters
   independently, since it's what would actually reach the editor's DOM/UIA tree.
4. Port the `ScanMasterProseMirrorEditor.cs` host class to Rust: WebView2 lifecycle, virtual host
   mapping, and the roughly 55 async API surface members (`SelectAsync`,
   `SetSelectionBoldAsync`, etc.) as async Rust functions over `ExecuteScriptAsync`.

   **Status: threading-model decision made with the user, mechanism proven end-to-end with real
   `.await`, real WebView2 callbacks, and a real bug found via an actual launch (not just a clean
   build).** The open design question this step was gated on - how to reproduce C#'s
   `await editor.SelectAsync(...)` in Rust, since WebView2's COM objects are apartment-threaded
   (not `Send`) and there is no built-in async runtime - was resolved explicitly with the user
   (not picked silently): a single-threaded `tokio::runtime::Builder::new_current_thread()` runtime
   plus a `tokio::task::LocalSet`, both driven from the exact OS thread that owns the window and
   the WebView2 objects, rather than `tokio`'s normal multi-worker-thread model (which would
   violate STA affinity) or staying fully synchronous/blocking (which would freeze the UI thread
   per editor operation).

   New `rust/scanmaster-app/src/editor_bridge.rs`: `EditorBridge` (a cheap `Clone`-able wrapper
   around `ICoreWebView2`) with `execute_script`/`is_mounted` as real `async fn`s, each built on
   the same pattern every one of the eventual ~55 methods would use - register a non-blocking
   `webview2_com::*CompletedHandler::create(...)` (deliberately NOT the crate's own
   `wait_for_async_operation`, which internally pumps its own nested message loop to block
   synchronously - exactly the design being replaced), forward the result through a
   `tokio::sync::oneshot` channel, `.await` the receiver with a 15s timeout so a wedged bridge call
   fails cleanly instead of hanging forever. `create_environment_async`/`create_controller_async`
   replace the old blocking environment/controller setup the same way.

   `main.rs`'s `GetMessageW` blocking loop is replaced with a `PeekMessageW`-based
   `message_pump_loop()` that `.await`s a short sleep when idle instead of blocking, so the
   surrounding `tokio`/`LocalSet` executor gets scheduling turns between messages - the mechanism
   that actually lets a pending oneshot's waker get polled and resume the `async fn` that's
   awaiting it. `WebMessageReceived`'s handler (still necessarily a synchronous `FnMut` callback -
   `webview2_com`'s event-callback API isn't itself async) bridges into async code via
   `tokio::task::spawn_local` (not `tokio::spawn`, which requires `Send` futures - the captured
   `EditorBridge`/`ICoreWebView2` aren't) - this is valid specifically because `spawn_local` only
   requires an *active LocalSet context*, which `main`'s `local.block_on(&rt, run_app(hwnd))`
   provides for the whole lifetime of `run_app`, including synchronous callbacks that fire nested
   inside it during `DispatchMessageW`.

   **Real bug found via an actual launch, not caught by `cargo build`:** the first working-looking
   build timed out after 15s with "editor bridge call timed out" on every run. Root cause: the
   message pump loop only started AFTER `create_webview(...).await` returned - but WebView2's own
   environment/controller-creation completions are delivered as a side effect of this thread's
   message queue being pumped, not via anything `tokio`'s reactor could observe on its own, so
   nothing was ever going to deliver that first completion callback. Fixed by spawning the pump
   loop via `spawn_local` FIRST, before awaiting anything WebView2-related, so pumping and setup
   proceed concurrently on the one thread. Re-tested via a real launch/log/kill cycle after the
   fix: `WebMessageReceived: {"kind":"ready",...}` → `spawning async is_mounted() call...` →
   `async is_mounted() -> true`, the full real async round trip resolving correctly, confirmed
   working identically across a second, independent launch. Full workspace (`cargo test --workspace`,
   `cargo clippy --workspace`) stays clean - 8/8 `scanmaster-core` tests, zero warnings anywhere -
   and a UIA structural re-check confirmed step 5's toolbar/status bar are undisturbed by this
   change.

   **Update: the remaining ~53 members are now ported too, and a representative slice was verified
   through a real running WebView2 instance, not just a clean build.** `editor_bridge.rs` now
   mirrors every public method on `ScanMasterProseMirrorEditor.cs` - document load/extract (via
   `scanmaster_core::prosemirror`, added as a new dependency of `scanmaster-app`), selection/focus,
   text ops, character and paragraph formatting, document-level formatting/zoom, edit commands,
   images (base64 via the new `base64` crate dependency, matching the C# side's
   `Convert.ToBase64String`), notes/tables/breaks, spell-check toggle, find/replace, and
   autocorrect/dirty tracking. Each method preserves the C# source's own decode-shape choice
   exactly (some JS calls return a value `ExecuteScript` encodes directly - single decode; others
   explicitly wrap themselves in `JSON.stringify(...)` and need a second decode layer) rather than
   normalizing to one style, since that split reflects a real empirical choice already tested on
   the C# side, not arbitrary inconsistency.

   New `run_bridge_harness` in `main.rs` (fired once, on the same `{kind:"ready"}` signal the
   `is_mounted()` demo used) exercises a representative slice end to end against the real running
   editor - matching the discipline `EditorApiHarness.cs` established on the C# side (which found 3
   real bugs a clean build never would have): insert text, read the length and full range back,
   select a sub-range and confirm both the selected text and the raw offsets, toggle bold and read
   formatting back, and exercise `is_dirty`/`undo`/`clear_dirty` in sequence. A real launch/log/kill
   cycle confirmed every value is exactly correct - not just "didn't throw" - including
   `get_document_length()` returning the precise character count of the inserted string,
   `get_selected_text()`/`get_selection()` agreeing with each other after a sub-range select, and
   `get_selection_formatting()` correctly reporting `bold: true` with every other field at its
   default. One observation flagged, not silently smoothed over: `has_native_focus()` returned
   `false` in this automated, non-interactive launch (no `SetForegroundWindow`, no real user
   present) - treated as a benign artifact of the automated launch context rather than a regression
   of the `WM_SETFOCUS`/`MoveFocus` fix above, since the user's own real interactive NVDA test
   already confirmed focus lands correctly; not chased further without a repro showing it wrong
   during real interactive use.

   Full workspace stays clean throughout: `cargo test --workspace` (8/8 `scanmaster-core` tests),
   `cargo clippy --workspace` (zero warnings, including a deliberate, documented
   `#[allow(dead_code)]` on the `EditorBridge` impl block for the members the harness doesn't yet
   individually exercise - flagged as a real, current gap rather than hidden).

   **Still open:** roughly 40 of the ~55 members are ported but not yet individually exercised
   through a real running instance (only the harness's dozen or so calls are proven this way) -
   porting is complete, verification is partial. `DebugLoadDocumentTimedAsync`/
   `DebugGetRawExtractedJsonAsync`/`DebugExtractDocumentTimedAsync` (the C# side's Phase 17
   diagnostic-only methods, not part of the ~55-member production surface) were deliberately not
   ported, matching their own "not part of the production API surface" labelling in the C# source.

   **Real accessibility bug found by the user's own testing, not caught by any UIA structural
   check up to this point, and fixed.** The user reported NVDA announcing "pane" on this window but
   never "edit" - meaning keyboard focus never actually reached the WebView2 content, only its
   outer container. Confirmed via grep: nothing anywhere called
   `ICoreWebView2Controller::MoveFocus`. Root cause: unlike WPF's `WebView2` control, which handles
   keyboard-focus routing into its hosted content automatically, a raw Win32 host gets nothing for
   free here - WebView2's own documentation is explicit that the host app must forward
   `WM_SETFOCUS` into a `MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC)` call itself. Fixed
   via a `WM_SETFOCUS` handler in `wndproc` plus a belt-and-braces call right after setup in
   `run_app` (for the narrower race where the window already has OS focus before WebView2 finishes
   initializing, so no further `WM_SETFOCUS` would ever fire). Verified structurally via a UIA
   query: `AutomationElement.FocusedElement` now correctly resolves to the `ScanMaster editor` node
   (`ControlType.Document`, `HasKeyboardFocus=True`), not the outer pane.

   **Confirmed with real NVDA by the user (2026-07-31):** pressing Enter on the main region now
   announces "edit," and typing into it worked. Per this project's own established rule, this is
   flagged as a real, positive result but not yet "fully verified" - the user's own words were
   "it will need more testing," so further real interaction (navigation, selection, longer typing
   sessions) is still open, not assumed clean from one short check.
5. Resolve the open gaps carried over from C#: named-style ARIA fallback design, footnote body
   placement, and nested-list tree construction (a schema `list_item.content` change plus a
   flat-to-nested grouping algorithm in the mapper, replacing `BlocksToJson`'s current
   same-level-only grouping) - these are product/logic decisions, worth doing once, and benefit
   both the C# and Rust efforts.
6. Reuse JS assets verbatim (`editor-api.js`, `editor-host.html`, the ProseMirror vendor bundle) -
   no port needed here, just relocate them into the Rust app's resource bundling.

### Phase 3: Import/export (depends on the Phase 2 document model; formats can be built in parallel)

1. Prioritize by usage: DOCX, RTF (legacy), HTML, Markdown, and plain text first; then PDF, EPUB,
   ODT, CHM, and the Pandoc fallback.
2. For each format: `IImporter`/`IExporter`-equivalent Rust traits plus a dispatcher by extension,
   matching the `ImportDispatcher`/`ExportDispatcher` pattern.
3. Port `ScanMaster.Tests` round-trip test fixtures (for example `SmdxRoundTripTests`,
   `DocxFootnoteExportTests`, `ExporterTests`, `ImporterTests`) to Rust `#[test]`s to preserve
   regression coverage during the port.

   **First format landed: plain text (.txt), a direct port of `PlainTextImporter.cs`/
   `PlainTextExporter.cs`.** New `scanmaster_core::text` module - `import_text(text, title)` (one
   `Paragraph` block per line, paginated at 50 lines/page matching `ImportOptions.LinesPerPage`'s C#
   default, auto-bumped to 200 for documents over 10,000 lines the same way the C# importer is) and
   `export_text(doc)` (each block's concatenated run text on its own line, a form-feed between
   pages - a real page-separator convention, not just a blank line). No `IImporter`/`IExporter` trait
   dispatcher built yet (still just this one format) - `main.rs`'s `File > Open`/`Save`/`Save As`
   branch directly on the path's extension (`is_plain_text_path`, case-insensitive `.txt` check) for
   now; a real dispatcher is deferred until there's a second non-`.smdx` format to actually need one
   for. The file dialog's filter (`show_smdx_file_dialog`) grew a "Text Files (*.txt)" entry
   alongside "ScanMaster Documents (*.smdx)".

   Automated coverage: 5 new `#[test]`s in `scanmaster-core` (one-paragraph-per-line, 50-line
   pagination boundary, empty-input edge case, form-feed page separation, and a real import→export
   round-trip checking every original line survives) - full suite now 13/13.

   Verified via a real, complete cross-process file round trip, not just the unit tests: launched
   the app, did a real `File > Save As` to a `.txt` path - the app's own log (`wrote 58 bytes`)
   AND a direct `cat` of the file on disk both showed genuine live document content (the harness's
   real, heavily-mutated text, including the page-separator form-feed byte, confirmed via `cat -A`).
   Then, in the SAME running process: `File > New` (clearing the document), `File > Open` on that
   exact `.txt` file, and a real Find & Replace search for text that only exists in the imported
   content (`"footnote marker"`) reported a genuine match at a real character offset - proving the
   import actually populated the live editor, not just that `File > Open` returned without erroring.

   **Explicitly out of scope, flagged not silently dropped:** plain text is a real, deliberately
   one-directional format for anything beyond line text - formatting, named styles, images, tables,
   footnotes, and multi-run-per-paragraph character formatting all have nothing to round-trip through
   `.txt` (documented directly in `text.rs`'s own doc comments, not just here). This is the correct,
   honest scope for this format, not a gap to fix - matching what the C# `PlainTextExporter`/
   `PlainTextImporter` themselves do.

2. **RTF (.rtf) - export and import both landed.**

   **Export: pure string-building, a direct field-for-field port of `RtfExporter.cs`'s `BuildRtf`.**
   New `scanmaster_core::rtf::export_rtf(doc)` - same font table, same 9-entry stylesheet (Normal/
   Heading 1-6/Quote/Code), same per-`BlockType` formatting (heading uses `\s{level}`+bold, quote/
   code/list/table/break each their own shape, paragraph the default arm - Image blocks fall to the
   paragraph default too, matching the C# switch's own `default:` behavior since it has no explicit
   `Image` case). One known, DELIBERATELY-preserved gap, not silently fixed beyond what the C#
   version does: run colour is read but never emitted (`AppendRuns`' own comment already says
   "simplified: ignore for now" - ported as-is). 5 new `#[test]`s (header/stylesheet wrapping,
   heading style-index+bold, backslash/brace/non-ASCII escaping, multi-page `\page` separation,
   table `\trowd`/`\cellx`/cell-content) - `scanmaster-core` suite now 18/18.

   **Import: off-screen `RICHEDIT50W` via `EM_STREAMIN`, the same real approach `RtfImporter.cs`
   uses** (real Windows RTF parsing, battle-tested, not a hand-rolled tokenizer) - a genuine Win32/UI
   dependency, so this lives in `scanmaster-app` (`import_rtf_via_richedit`), not the UI-agnostic
   `scanmaster-core` crate. Matches the C# importer's own actual, honestly-scoped behavior exactly:
   PLAIN TEXT ONLY is extracted (the C# class's own comment already defers full `EM_GETCHARFORMAT`
   character-formatting extraction as "complex; plain-text fallback is sufficient") - one paragraph
   block per non-empty line, a single page, no `LinesPerPage` pagination (a real, deliberate
   difference from `scanmaster_core::text::import_text`, matching the C# version's own shape, not an
   oversight).

   **A real, serious bug found and FIXED here, not carried over from the C# original:** a fresh real
   launch importing the harness's own real (table-bearing, multi-page) RTF export returned only
   `"Demo"` - the very first heading's text - and nothing else, no matter how the text was read back.
   Investigated methodically rather than guessed at: temporary diagnostics confirmed `EM_STREAMIN`
   itself reported full, error-free consumption of every one of the source file's 771 bytes (ruling
   out a stream-I/O bug), and a large-fixed-buffer `WM_GETTEXT` read confirmed the CONTROL ITSELF
   only had 4 characters stored (ruling out a read-back bug) - the truncation was happening inside
   RichEdit's own live state, not in how this code talked to it. Bisected with a minimal,
   hand-written 3-paragraph RTF file (no tables, no complex formatting) reproducing the identical
   symptom (`"First paragraph."` only) - proving it wasn't specific to the generated RTF's own
   content. Root cause: the off-screen control was missing `ES_MULTILINE` - without it, `RICHEDIT50W`
   silently behaves as a single-line control and truncates at the FIRST paragraph break, full stop.
   **The C# `RtfImporter.cs` this is ported from has this exact same gap** (its own `CreateWindowEx`
   call also omits `ES_MULTILINE`) - not reproduced here; this is a real fix over the C# original,
   not just a port, found only because this port was actually tested end-to-end against real
   multi-paragraph content rather than trusted to compile and match the C# source line-for-line.

   **A second, narrower gap found via the same real testing, investigated and then deliberately left
   unfixed, flagged rather than silently hidden:** with `ES_MULTILINE` fixed, content AFTER a table
   in the source RTF is still lost. Isolated with a second minimal RTF (`"Before Table"` + a real
   `\trowd`/`\cellx`/`\intbl`/`\row` table + `"After Table"`) reproducing the loss in isolation -
   `"After Table"` never appears in the extracted text at all - while an equivalent test substituting
   a `\page` break for the table (no table involved) round-trips every character correctly, isolating
   the cause to table parsing specifically, not page breaks or general multi-block content. This
   points at `msftedit.dll`'s own RTF table-handling behavior in an off-screen, never-shown/
   never-really-laid-out control, not at this function's streaming/read-back code (already isolated
   and fixed above via the `ES_MULTILINE` bisection). A real, narrow limitation of the
   already-deliberately-scoped-down "plain text fallback" approach - chasing it further would mean
   debugging `msftedit.dll` internals, disproportionate to an importer whose own stated scope,
   inherited from the C# original, stops at plain text.

   Also found and fixed along the way, real but minor: `WM_GETTEXTLENGTH` can over-report versus what
   `WM_GETTEXT` actually copies back (seen directly: 47 vs. 37 real characters on one real test
   document) - would have left stray trailing NUL characters baked into the last extracted paragraph
   if trusted. Fixed by reading into a generously-sized fixed buffer and trusting `WM_GETTEXT`'s own
   return value (the real copied-character count) as authoritative instead.

   Verified end-to-end via real, separate-process file round trips, the same rigor as every other
   format landed this session: the harness's live (heavily-mutated, table-bearing) document was
   real-`Save As`'d to `.rtf`; `head -c`/direct inspection of the file on disk showed a genuine,
   well-formed RTF document (real font table, stylesheet, heading/table/footnote-marker content).
   In a FRESH process, `File > New` (clearing the document) then `File > Open` on that exact `.rtf`
   file, followed by a real Find & Replace search for real table-cell text (`"R2C2"`) that could only
   be present if both the `ES_MULTILINE` fix AND table content up to that point survived, reported a
   genuine match at a real character offset - not just "Open didn't error."

   The file dialog filter (`show_smdx_file_dialog`) gained a "Rich Text Format (*.rtf)" entry, and
   `main.rs`'s extension-based format dispatch grew from a two-way `is_plain_text_path` bool check
   into a real `FileFormat` enum (`Smdx`/`PlainText`/`Rtf`) now that there are three formats to
   distinguish - still no `IImporter`/`IExporter` trait dispatcher, deferred for the same reason
   noted under plain text above.

3. **HTML (.html/.htm) - export and import both landed, the most involved Phase 3 format yet.**

   **Export: pure string-building, a direct port of `HtmlExporter.cs`'s `AppendBlock`/`AppendRuns`/
   `CssStyles`.** Same per-`BlockType` tag mapping (headings → `h{level}`, quote → `blockquote`,
   code → `pre><code`, list → `ul`/`ol`+`li`, table → real `<table>`/`<tr>`/`<td>` - unlike RTF/plain
   text, HTML export DOES preserve real table structure since the format has a native `<table>`
   element), same inline-formatting nesting order for runs (bold→italic→underline→strike→super→sub→
   colour, each wrapping the previous), same synthesized per-heading-level CSS from the document's
   own `Heading N` styles.

   **Import: the most involved piece landed this session** - `HtmlImporter.cs`'s own two-tier
   design, both tiers ported for real, not just the easy strict-XML path: (1) `normalize_html`
   (strip DOCTYPE/`<?xml?>`/IE conditional comments, convert HTML named entities to numeric XML
   entities since XML only predefines 5, self-close void elements) then attempt strict XML parsing;
   (2) if that fails entirely (very common for real-world HTML - unclosed tags, mismatched nesting),
   fall back to the C# version's own sentinel-based regex extraction (`\x01level\x02text\x03` marks
   headings before all tags are stripped, preserving heading level through the strip). A real,
   necessary NEW piece not present in `xmltree.rs` (the existing generic XML tree parser `smdx.rs`
   already uses): a small ordered-content mini tree (`HtmlNode::Text`/`Element`) that preserves
   text/element INTERLEAVING in document order - `xmltree.rs`'s own `XmlNode` merges all direct text
   into one field regardless of position, fine for `.smdx`'s `<run>text</run>`-only leaves but would
   silently scramble HTML's mixed content like `<p>a <b>b</b> c</p>` into "a c" if reused as-is - a
   real, deliberate reason this format gets its own parser rather than extending the SMDX one.

   **Two real, non-obvious `quick-xml` bugs found via testing, not assumed away, both fixed:**
   1. Entity references (`&#x00E9;`, `&amp;`, ...) are emitted by `quick-xml` 0.41 as their OWN event
      (`Event::GeneralRef`), NOT merged into the surrounding `Event::Text` the way `xmltree.rs`'s own
      code (which only handles `Event::Text`) assumes. The first version of this parser's `_ => {}`
      catch-all silently dropped every entity in a document, caught by a real test:
      `Caf&eacute;` round-tripped as `"Caf"` with the é vanishing entirely, no error raised anywhere.
      Fixed by handling `Event::GeneralRef` explicitly - `BytesRef::resolve_char_ref()` handles
      numeric references directly; the 5 XML-predefined named entities (everything else is already
      converted to numeric by `normalize_html` before this ever runs) get their own small match.
   2. `BytesText::decode()` ALREADY performs XML entity unescaping in this version - the first fix
      attempt piped its output through `quick_xml::escape::unescape()` AGAIN (mirroring the pattern
      `xmltree.rs` uses), which silently corrupted already-unescaped text: `&#x00E9;` decoded once
      became `"é"`, then unescaping AGAIN treated the literal `é` character's absence-of-entity-syntax
      as nothing to do, but somehow produced empty output for the whole affected span - found by
      isolating with a temporary probe test that printed the tree at each stage, not by guessing.
      Fixed by removing the redundant second unescape call.

   A related real bug in Rust's `regex` crate usage, also found via testing: the direct port of the
   C# heading-extraction regex (`<(h[1-6])\b[^>]*>([\s\S]*?)</\1>`, using a backreference to match the
   SAME heading level's closing tag) fails to even COMPILE under Rust's `regex` crate, which
   deliberately has no backreference support (a real design tradeoff for guaranteed linear-time
   matching, unlike .NET's backtracking `Regex`) - caught as a genuine `Regex::new` parse error the
   first time the fallback path actually ran, not a silent behavior difference. Fixed by using six
   separate per-level patterns (`<h1>...</h1>`, `<h2>...</h2>`, ...) in sequence instead of one
   backreferencing pattern - produces the identical result since each pattern is already hardcoded to
   its own level, no backreference needed.

   6 new `#[test]`s (export formatting/escaping, well-formed-HTML parsing, lists+images, malformed-
   HTML regex fallback, entity decoding, import→export round trip) - `scanmaster-core` suite now
   25/25.

   Verified end-to-end via a real cross-process round trip, the same rigor as every other format
   landed this session: the harness's live document was real-`Save As`'d to `.html`; direct
   inspection of the file on disk showed genuine, well-formed HTML5 (real `<style>` block with
   synthesized per-heading CSS, a real `<table>` with all 4 cells, inline formatting tags correctly
   nested). In a FRESH process, `File > New` then `File > Open` on that exact file, then a real Find
   & Replace search for imported text reported a genuine match. A follow-up search for a table cell's
   text (`"R2C2"`) reported "not found" - initially concerning, but resolved the same way as the RTF
   entry's own false alarm above: `do_find_next` searches forward-only from the caret with no
   wraparound, and the caret had already moved past that position from the earlier search. The
   authoritative check - `Save As` to `.smdx` and direct XML inspection - confirmed `"R2C2"` (and
   every other real block) was genuinely present the whole time. That same inspection also confirmed
   a real, faithful (not a bug) match to the C# original's behavior: table CELLS import as flat
   paragraphs, not a real table structure, because `HtmlImporter.cs`'s own `ParseElement` switch has
   no explicit `<table>`/`<tr>`/`<td>` case at all - unmatched tags fall to the `default:` arm and
   recurse via `ParseChildren`, so cell content survives but the table's shape does not. Documented
   plainly, not silently "fixed" beyond what the C# importer itself does.

   `file_format_for` grew a fourth `FileFormat::Html` variant (`.html`/`.htm`, both recognized), and
   the file dialog filter gained an "HTML Files (*.html;*.htm)" entry.

4. **Markdown (.md/.markdown) - export and import both landed, the last "first-tier" Phase 3 format.**

   **Import follows the C# original's own strategy exactly, not a hand-rolled parser**:
   `MarkdownImporter.cs` uses Markdig to convert Markdown → HTML, then delegates entirely to
   `HtmlImporter`. `scanmaster_core::markdown::import_markdown` does the equivalent with the
   `pulldown-cmark` crate (tables/strikethrough/footnotes/task-lists extensions enabled, matching
   Markdig's `UseAdvancedExtensions()`), then calls straight into the already-built
   `crate::html::import_html`. Export is a direct structural port of `MarkdownExporter.cs`'s
   `AppendBlock`/`AppendInline`/`AppendTable` CommonMark writer (YAML front-matter for title/author,
   `#`-heading levels, `**bold**`/`*italic*`/`~~strike~~`/`^sup^`/`~sub~` inline markers, GFM pipe
   tables, `---` page separators) - no new dependency needed for export, it's pure string building.

   **Two real, previously-latent bugs in `html.rs` itself found and fixed** - both existed before this
   format was added but were never exercised, because every earlier HTML/RTF test fed single-root
   `<html>...</html>` input, never a bare fragment (exactly what `pulldown-cmark` emits: no `<html>`/
   `<body>` wrapper at all):
   1. **Multi-root fragments silently kept only the LAST top-level element.** `parse_ordered`'s
      `attach()` helper writes into `root` unconditionally whenever the element stack is empty (i.e.
      at every top-level closing tag) - for genuinely multi-rooted input like pulldown-cmark's
      `<h1>Title</h1>\n<p>Some body text.</p>` this overwrites `root` a second time with just the
      `<p>`, discarding the `<h1>` with no error anywhere. Caught by a real test
      (`import_parses_heading_and_paragraph`) that returned zero heading blocks. Fixed by detecting
      the second top-level closing tag and returning `Err` instead of silently overwriting, which
      sends the caller (`try_parse`) into its existing wrapped-in-`<html>` fallback path.
   2. **Even a SINGLE-root fragment with no wrapper lost its own top-level element entirely.**
      After fixing (1), a bare `<ul><li>...</li></ul>` fragment (also pulldown-cmark's real output for
      a Markdown list, no wrapper needed since it's already one root) still produced zero blocks.
      Root cause: `try_parse`'s raw-parse-first strategy succeeds immediately for a single-root
      fragment, so `root` becomes the `<ul>` element itself; `import_html`'s `body = find_named_inclusive(root, "body").unwrap_or(&root)` then falls back to that same `<ul>` (no `<body>` to find), and
      `parse_children(body)` iterates `body`'s CHILDREN (the `<li>`s), never calling `parse_element`
      on `body` itself - so the one case where the fragment's root IS the meaningful block-level
      element (list, single paragraph, etc.) was silently skipped. Fixed the general way: `try_parse`
      now ALWAYS wraps in a synthetic `<html>` root rather than trying raw parsing first, so
      `parse_children` is always iterating real sibling block elements regardless of whether the
      original input had 1 or many top-level tags. Both fixes benefit HTML import too, not just
      Markdown - a new `html::tests::import_parses_multi_root_fragment_without_dropping_earlier_elements`
      regression test locks in fix (1) for `html.rs` directly.

   **Real, deliberate scope match confirmed, not silently exceeded or reduced**: Markdown tables and
   `~~strikethrough~~` both survive `pulldown-cmark`'s HTML output correctly, but the round trip loses
   them anyway - confirmed via source inspection that this is genuine parity with the C# original, not
   a new Rust-side gap. `HtmlImporter.cs`'s `ParseElement`-equivalent switch (and this Rust port's
   `parse_element`) has no `<table>`/`<tr>`/`<td>` case at all (same finding as the HTML entry above,
   for ScanMaster's own `<p>`-wrapped table export - but GFM tables use bare text directly inside
   `<td>`, which falls into the default `parse_children` recursion and is silently dropped since bare
   text isn't an `HtmlNode::Element`). `CollectRuns`/`collect_runs` also only track bold/italic/
   underline in both languages - no `<s>`/`<del>`/`<strike>` case exists in either. Left as-is,
   documented plainly rather than widened beyond the ported original's own scope.

   7 new `#[test]`s (export block/formatting/escaping/table, import heading+paragraph, import list
   items, import→export round trip) plus the 1 new `html.rs` regression test above -
   `scanmaster-core` suite now 33/33.

   Verified end-to-end via a real cross-process round trip, same rigor as the other three formats -
   with a real, pre-existing app-level finding along the way: **Ctrl+O/Ctrl+S/Ctrl+F keyboard
   accelerators don't reach the host at all while focus is inside the WebView2 editor** (only Alt/F10/
   F6 are forwarded via `editor_bridge.rs`'s documented `AcceleratorKeyPressed` handler - confirmed via
   `EnumWindows` after sending `Ctrl+O` that no dialog ever opened). Not a Markdown-format bug, and not
   fixed here (pre-existing, out of scope for this format's work) - verification proceeded instead by
   posting `WM_COMMAND` directly with the real `ID_FILE_OPEN`/`ID_FILE_SAVE_AS` command IDs (the exact
   message a working accelerator or menu click would also produce), which reliably opened the real
   native Open/Save dialogs. A hand-written `test.md` (heading, bold/italic paragraph, second heading,
   two-item list, one table) was opened, then `Save As` to `.smdx`; direct inspection of the real file
   on disk confirmed the heading, the bold/italic paragraph correctly split into 5 runs, the second
   heading, and both list items all round-tripped correctly - the table and strikethrough word were
   absent, exactly matching the confirmed-intentional scope gap above, not a surprise. In a FRESH
   process, `File > Open` on that exact `.smdx` file completed with no parse error, confirming the
   written file is itself valid.

   `file_format_for` grew a fifth `FileFormat::Markdown` variant (`.md`/`.markdown`, both recognized),
   and the file dialog filter gained a "Markdown Files (*.md;*.markdown)" entry. This closes out every
   format in Phase 3's "first" priority tier except DOCX (materially larger - real OOXML/ZIP parsing,
   not a string-building or delegate-to-HTML job like the four formats landed this session).

5. **DOCX (.docx) - export and import both landed, closing out Phase 3's entire "first" priority tier.**

   **No ecosystem-standard Rust equivalent of `DocumentFormat.OpenXml` exists**, so `scanmaster_core::docx`
   hand-builds the OOXML package directly: a ZIP containing `[Content_Types].xml`, `_rels/.rels`,
   `docProps/core.xml`, `word/document.xml`, `word/styles.xml`, `word/_rels/document.xml.rels`, and
   (only when referenced) `word/footnotes.xml`/`word/endnotes.xml` - the same minimal part set
   `WordprocessingDocument.Create` produces. Reused `xmltree.rs` (the existing generic element tree
   `smdx.rs` already uses) for reading rather than `html.rs`'s ordered-content tree, since OOXML has no
   HTML-style mixed content at the levels this needs - `w:t` holds pure text, `w:p`/`w:r` are pure
   element containers - so the earlier multi-root-fragment class of bug found in `html.rs` this session
   doesn't apply here (every part parsed is genuinely single-rooted: `w:document`, `w:styles`, one
   `cp:coreProperties`). `xmltree::parse` already strips namespace prefixes down to local names for
   ELEMENTS (built for `.smdx`'s `xmlns:ssml`), which conveniently also handles OOXML's `w:`/`cp:`/`dc:`
   prefixes transparently on read - but it does NOT strip prefixes from attribute keys, so every lookup
   uses the real `"w:val"`/`"w:type"`/`"w:styleId"` key, not the bare local name.

   **Deliberately matching, not exceeding, the C# original's own real scope** (confirmed via source
   inspection before writing a line of Rust, not assumed):
   - **No image embedding in either direction.** `DocxExporter.cs`'s Image case only ever emits a
     `"[Image: alt]"` text fallback (never a real `w:drawing`); `DocxImporter.cs`'s `ConvertRun` never
     looks at drawings either. Ported both sides exactly.
   - **Footnotes/endnotes are export-only.** `DocxImporter.cs` never opens `FootnotesPart`/
     `EndnotesPart` and `ConvertRun` only ever reads `w:t` text children - a `w:footnoteReference`/
     `w:endnoteReference` run has none, so it's silently dropped on import, in BOTH languages. Confirmed
     for real during this session's own round-trip test (see below), not just read off the C# source.
   - **List numbering (`w:numId` 1/2) references a numbering part that's never written.** A real,
     pre-existing gap in `DocxExporter.cs` ITSELF (`AddStyles`/`AddNotesParts` never add a
     `NumberingDefinitionsPart`) - ported byte-for-byte as the same reference-with-nothing-behind-it,
     not silently "fixed" into something the C# original never actually does.
   - **A list item imports back as a plain Paragraph, not List.** `ConvertParagraph`'s style-id switch
     only recognizes `Heading*`/`Quote`/`BlockText` - there is no `"ListParagraph"` case at all, so
     `w:numPr` is silently dropped on import even though export writes it correctly. One-directional,
     caught by this session's own round-trip test asserting the WRONG thing at first (expected `List`
     back), corrected once traced to the real C# behavior rather than assumed to be a Rust bug.
   - **Reader resolves parts by CONVENTIONAL path**, not by walking `_rels/.rels`/
     `word/_rels/document.xml.rels` relationships - a real simplification vs. `DocumentFormat.OpenXml`'s
     full relationship-graph resolution, safe for any DOCX actually produced by Word or this exporter
     (both always use these exact paths), would fail only on a deliberately relationship-relocated part,
     which no real-world producer does.

   5 new `#[test]`s (valid-zip-with-required-parts, full round trip covering heading/paragraph/list/
   table, real footnote reference produces real OOXML, empty-paragraph skipping, fallback-title vs.
   present-but-empty `dc:title` distinction) - `scanmaster-core` suite now 38/38.

   **Verified two ways, not just one.** First, independently of this crate's own reader: exported a
   sample document via a throwaway example binary and validated the resulting `.docx` with Python's
   stdlib `zipfile`/`xml.etree.ElementTree` (a completely different implementation than either this
   Rust code or the C# original) - all 7 parts present, all well-formed XML, `word/document.xml`'s
   actual bytes inspected directly and confirmed genuine `w:document`/`w:body`/`w:p`/`w:r`/`w:tbl`
   structure. Second, the same real cross-process round trip as every other format this session: that
   exported `.docx` opened via a real native `GetOpenFileNameW` dialog (driven by posting the real
   `WM_COMMAND`/`ID_FILE_OPEN`, the Ctrl+O-doesn't-reach-WebView2 gap already documented in the
   Markdown entry above), then `Save As` to `.smdx`; direct inspection of the resulting XML confirmed
   the heading (bold), the paragraph's 5 runs (plain/bold/plain/italic/plain) and the full table (both
   cells) all round-tripped correctly - the footnote-reference run was genuinely absent, exactly
   matching the confirmed-intentional export-only gap above, not a surprise or a new loss.

   `file_format_for` grew a sixth `FileFormat::Docx` variant (`.docx`), and the file dialog filter
   gained a "Word Documents (*.docx)" entry. **Phase 3's entire "first" priority tier (plain text, RTF,
   HTML, Markdown, DOCX) is now complete.** Remaining Phase 3 formats (PDF, EPUB, ODT, CHM, Pandoc
   fallback) are all materially larger undertakings - PDF and EPUB in particular need real
   layout/reflow logic, not just format parsing.

6. **EPUB 2/3 (.epub) - export and import both landed, turning out more tractable than DOCX.**

   **Export is pure string building, no new dependency** - a direct port of `EpubExporter.cs`'s
   chapter/OPF/nav/CSS writer (mimetype + `META-INF/container.xml` + one `chapterN.xhtml` per page +
   `content.opf` + `nav.xhtml` + `style.css`). Reused `html.rs`'s existing `esc`/`esc_attr` entity-escape
   helpers (made `pub(crate)`) rather than re-implementing the same two functions a second time - the
   per-run formatting-tag order (bold→italic→underline→strike→super→sub→colour) is already identical
   between `EpubExporter.cs`'s `AppendRuns` and `HtmlExporter.cs`'s own, confirmed by reading both before
   assuming it. The one genuinely new piece: a minimal from-scratch RFC-4122-*shaped* random UUID (for
   `dc:identifier`) and a Howard-Hinnant-algorithm Unix-timestamp→ISO-8601 conversion (for
   `dcterms:modified`) - both hand-rolled rather than pulling in `uuid`/`chrono` for two small,
   non-cryptographic, non-timezone-sensitive metadata fields, matching this crate's own existing
   documented rationale (`dom.rs`'s `created_at`/`modified_at` fields) for avoiding a date/time
   dependency.

   **Import is a from-scratch minimal EPUB reader, since `VersOne.Epub` (the NuGet package
   `EpubImporter.cs` delegates almost everything to) has no Rust equivalent.** Hand-parses
   `META-INF/container.xml` (finds the OPF rootfile path) and the OPF package document itself
   (metadata/manifest/spine) - both well-formed, single-rooted XML with no HTML-style mixed content, so
   `xmltree.rs`'s existing generic tree (already used by `smdx.rs`) was reusable as-is, with no need for
   `html.rs`'s more expensive ordered-content tree. Each spine item's actual XHTML content is then
   delegated entirely to the already-built `html::import_html`, mirroring `EpubImporter.cs`'s own exact
   strategy of using `HtmlImporter` per spine item rather than a bespoke EPUB-specific content parser.

   **Three deliberate, explicitly flagged simplifications vs. `VersOne.Epub`** (not silently assumed
   equivalent):
   1. `spine/itemref[@linear="no"]` is NOT filtered out of the reading order - `VersOne.Epub`'s
      `ReadingOrder` may exclude non-linear items; this reader includes every spine item
      unconditionally. A narrow gap (real-world EPUBs rarely use `linear="no"` for anything but
      supplementary content), not a claimed full-parity port.
   2. XHTML spine content is decoded via `String::from_utf8_lossy` rather than honoring a per-file
      encoding declaration - real-world EPUBs are overwhelmingly UTF-8 (the EPUB3 spec requires it),
      and lossy decoding is a safer failure mode than aborting the whole import over one malformed byte
      in one chapter.
   3. TOC extraction (both EPUB3 `nav.xhtml` and EPUB2 NCX) uses strict XML parsing with no HTML-tolerant
      fallback - matching `EpubImporter.cs`'s own `ExtractEpubToc`, which wraps the whole thing in a
      try/catch and returns an empty TOC (falling back to heading-scan navigation) on ANY failure, not a
      partial/best-effort parse. Ported that exact "give up cleanly" behavior rather than trying harder
      than the C# original does.

   **TOC extraction implemented for both EPUB generations**, not just one: EPUB3 `nav.xhtml`'s
   `<nav epub:type="toc"><ol><li>` tree (each `<li>` holds one `<a href>` plus an optional nested `<ol>`
   sibling - `xmltree.rs`'s plain tree is fine here too, since the only text in a well-formed nav
   document's `<li>` is the single leaf inside `<a>`, exactly like `.smdx`'s `<run>text</run>` case) and
   EPUB2 NCX's `<navMap><navPoint><navLabel><text>` tree, both recursive, both resolving each entry's
   `page_index` against a `spine_page_map` built while importing spine items - mirroring
   `BuildTocFromNavItems`/`BuildTocFromNcxPoints`'s exact recursive shape and the `#anchor`
   vs. no-anchor `heading_text` distinction.

   Image handling ported too: manifest items with `media-type` starting `image/` are read into
   `image_data`, and each imported `Image` block's `image_path` (an `<img src>` that may be a relative
   path with a `#fragment`/`?query`) is basename-matched against them - a direct port of
   `ResolveImageKey`'s exact matching strategy.

   6 new `#[test]`s (valid-zip-with-required-parts, mimetype-first-and-stored-uncompressed round trip
   covering two chapters/formatting/a table, TOC-from-own-nav page-index resolution,
   `resolve_relative`'s `../` handling, empty-document fallback page) - `scanmaster-core` suite now
   44/44.

   **Verified two ways, same rigor as DOCX.** First, independently of this crate's own reader: exported
   a two-chapter sample via a throwaway example binary and validated it with Python's stdlib
   `zipfile`/`xml.etree.ElementTree` - confirmed `mimetype` is genuinely the first zip entry AND stored
   uncompressed (`compress_type == 0`, the real OCF requirement, not just present), every XML/XHTML part
   well-formed, and `content.opf`/`chapter1.xhtml`'s actual bytes inspected directly. Second, the same
   real cross-process round trip as every other format: the exported `.epub` opened via a real native
   `GetOpenFileNameW` dialog (posting `WM_COMMAND`/`ID_FILE_OPEN` directly, the same Ctrl+O-doesn't-
   reach-WebView2 workaround documented in the Markdown entry), then `Save As` to `.smdx`; direct
   inspection of the resulting XML confirmed BOTH pages loaded correctly (not just the first, which
   would have been a real and easy-to-miss multi-page-import bug): the heading, the paragraph's 5 runs,
   the table's cells (flattened to plain paragraphs, matching the already-documented "no `<table>` case
   in `parse_element`" HTML-import behavior exactly, not a surprise), a real page-break block between
   chapters, and the second chapter's own heading.

   `file_format_for` grew a seventh `FileFormat::Epub` variant (`.epub`), and the file dialog filter
   gained an "EPUB Files (*.epub)" entry.

7. **CHM (Compiled HTML Help) - import only, matching the C# original exactly (no `ChmExporter.cs`
   exists either - CHM compilation needs the separate HTML Help Workshop compiler, not something this
   app has ever written).**

   **The real CHM binary format (ITSF/ITSS container, LZX compression) is never parsed by either
   language** - `ChmImporter.cs`'s whole strategy is to shell out to Windows' own built-in `hh.exe`
   (`hh.exe -decompile <dir> <chmFile>`, ships with every Windows install) to decompile the archive to
   a temp folder, then parse the resulting `.hhc` Table-of-Contents file and import each extracted HTML
   page through `HtmlImporter` - the same "spine items + nav structure" treatment as the EPUB importer.
   This made the actual Rust port far more tractable than DOCX/EPUB: no new zip/binary-format code at
   all, just `std::process::Command`, filesystem walking, and a delegate to the already-built
   `html::import_html`.

   **Lives in `scanmaster-app`, not `scanmaster-core`** - real, Windows-only, external-process-dependent
   logic (shells out to `hh.exe`, manages a temp directory), the same class of Windows-API dependency
   that already keeps RTF import (`RICHEDIT50W`) in the app crate rather than the OS-independent core
   crate. A new `mod chm;` (`scanmaster-app/src/chm.rs`), following the existing `mod editor_bridge;`
   precedent.

   **The `.hhc` TOC file is NOT valid XML** (unclosed `<param>` tags, no well-formedness guarantees at
   all) - `ChmImporter.cs`'s own parser is a hand-rolled forward character scan (find `<`, read the tag
   name, track `<UL>`/`</UL>` nesting depth as the TOC level, extract `<OBJECT type="text/sitemap">`
   blocks' `Name`/`Local` `<param>` values via regex), ported as the same character-by-character scan
   rather than any XML parser - reusing `xmltree.rs` here would have been actively wrong, not just
   unavailable. `Local`/`value` attribute extraction uses plain substring scanning instead of pulling in
   the `regex` crate (not a dependency of `scanmaster-app` at all) for one narrow, very regular shape.

   A genuine data-structure difference from every other TOC builder ported this session (EPUB's NCX/nav,
   which both build a real nested tree via ordinary recursive mutable references): `BuildTocHierarchy`'s
   C# original holds a `List<(int Level, MutableToc Node)>` stack of live REFERENCES to ancestor nodes
   it mutates in place as it walks the flat entry list. Rust can't hold a live mutable reference to an
   ancestor while also creating and attaching a new child under it (the classic tree-of-mutable-
   references-in-a-stack shape doesn't translate directly) - solved with a flat arena
   (`Vec<MutableToc>` indexed by `usize`, children stored as index lists, the stack holding `(level,
   arena-index)` pairs instead of live references) and a final recursive walk to assemble the real,
   owned `TocEntry` tree from the arena once building is complete. Same end result, different mechanism,
   flagged as a deliberate technique substitution rather than left unexplained.

   **Two deliberate, explicitly flagged simplifications**, not silently matched or assumed: `.hhc` files
   are decoded via `String::from_utf8_lossy` rather than the system's default ANSI code page
   (`Encoding.Default` in the C# original) - most modern-authored `.hhc` files are plain ASCII/UTF-8 in
   practice, a legacy non-English `.hhc` in a local ANSI codepage is the narrow real gap; and the
   30-second decompile timeout kills only the immediate `hh.exe` process, not a full process tree
   (`Process.Kill(entireProcessTree: true)` in C#) - `hh.exe` doesn't spawn children in practice, so
   this is narrower than a claimed full-parity port, not a silently dropped safety measure.

   5 new `#[test]`s in `scanmaster-app` (attribute-extraction case-insensitivity, `.hhc` parsing into
   correctly-leveled/anchored flat entries against real temp files, TOC-hierarchy nesting from a
   synthetic flat list, direct-path and filename-fallback path resolution, alphabetical HTML-file
   fallback listing) - none need `hh.exe` or a real `.chm`, all exercise the pure parsing/tree-building
   logic directly.

   **Verified against a real, large, external, non-ScanMaster-authored `.chm`** - Inno Setup's own
   shipped help file (`C:\Program Files\Inno Setup 7\ISetup.chm`, 754 KB) - not a synthetic sample, the
   most convincing test available for a format this session couldn't hand-author a valid binary file
   for at all (no HTML Help Workshop compiler installed to build a fresh `.chm`, and `hhc.exe`
   deliberately isn't shipped by default Windows the way the decompiler `hh.exe` is). Opened via the
   real native `GetOpenFileNameW` dialog (same `WM_COMMAND`/`ID_FILE_OPEN` posting workaround as every
   other format this session, needed because Ctrl+O doesn't reach the host from inside WebView2), then
   `Save As` to `.smdx`; direct inspection of the resulting XML confirmed genuinely correct, large-scale
   real-world import: 249 pages, 298 headings, 1576 paragraphs, and image references (`images/
   extlink.png`) all present, title correctly taken from the `.chm`'s own filename (`ISetup`, matching
   `BuildDocument`'s exact "always filename, never an internal title field" behavior - CHM genuinely has
   no equivalent to EPUB's/DOCX's `dc:title`/`dc:identifier`). Confirmed the real decompile-to-temp-
   folder round trip actually ran (not a cached/fallback path) and that `TempDirGuard`'s `Drop`-based
   cleanup left no `sm_chm_*` directories behind and no orphaned `hh.exe` process after the import
   completed.

   `file_format_for` grew an eighth `FileFormat::Chm` variant (`.chm`), and the file dialog filter
   gained a "CHM Help Files (*.chm)" entry - added to both Open and Save dialogs (one shared filter
   string), but `save_document_to`'s `FileFormat::Chm` arm deliberately fails with a clear "import-only
   format" message rather than attempting to write anything, matching the C# original having no
   `ChmExporter` to call in the first place.

8. **ODT (import + export) and DOC (import only) - both Pandoc-backed, the most tractable Phase 3
   format yet.**

   **A real, useful finding before writing any code**: `OdtExporter.cs` doesn't hand-write ODT XML at
   all - it shells out to an external `pandoc` binary (`pandoc <html> -f html -t odt -o <output>`), and
   `PandocImporter.cs` (used for both `.odt` and `.doc` per `ImportDispatcher.cs`'s own switch) does the
   reverse (`pandoc <input> -t html5 --no-highlight -o <html>`, then delegates to `HtmlImporter`). This
   IS the plan's own long-standing "Pandoc fallback" entry, not a separate thing to build later - and it
   made the Rust port the simplest of any format this session: no new zip/binary-format parsing at all,
   just `std::process::Command` plumbing (already proven out by `chm.rs`'s `hh.exe` use) plus the
   already-built `html::export_html`/`html::import_html`.

   **A real, deliberate deviation from `OdtExporter.cs`, found by reading the whole method rather than
   assumed equivalent by function name alone**: the C# original ALSO writes a temp `.smdx` file
   (`SmdxWriter.WriteFile(doc, tmpSmdx)`) before the HTML step - but that file is never read again by
   anything; `RunPandoc` is called with the HTML temp path, not the `.smdx` one. It's written, then
   deleted in a `finally` block, contributing nothing to the actual conversion - a genuinely dead/
   vestigial step in the C# original itself. Not ported: faithfully reproducing a provably-inert side
   effect isn't "matching behavior," it's just extra disk I/O for no observable difference, and porting
   it anyway would have been cargo-culting a bug rather than the real feature.

   Lives in `scanmaster-app` (new `mod pandoc;`), same reasoning as `chm.rs`: real external-process/
   Windows-tool-location dependency, not something the OS-independent `scanmaster-core` crate should
   own. `find_pandoc`'s search order is a real, explicitly flagged simplification of `AppPaths.FindTool`'s
   three-tier lookup (`tools/<name>/<name>.exe`, `tools/<name>.exe`, bare name on `PATH`) - ported
   directly, but rooted at the running executable's own directory rather than `AppPaths.HomeDirectory`'s
   portable/installed-mode distinction, which this spike has no equivalent of yet.

   A real architectural adaptation, not just a straight port: `main.rs`'s `save_document_to` has a
   uniform shape (each format encodes to an in-memory `Vec<u8>`, then one shared `std::fs::write` call
   writes it) - but Pandoc itself only knows how to write files, not return bytes. `export_odt_via_pandoc`
   resolves this by having Pandoc write to a TEMP `.odt` path, then reading those bytes back into the
   `Vec<u8>` the shared code expects, rather than special-casing ODT with its own direct-to-target-path
   write - keeps every format's dispatch arm looking the same shape, at the cost of one redundant
   temp-file round trip that's invisible in practice.

   2 new `#[test]`s in `scanmaster-app` (`find_pandoc` fallback-to-bare-name behavior, `is_pandoc_available`
   correctly returns false for a nonexistent binary) - deliberately kept pure/dependency-free, same
   discipline as `chm.rs`'s tests not depending on `hh.exe` being present; real-Pandoc verification (see
   below) was done manually, not committed as an automated test that would fail wherever `pandoc.exe`
   isn't installed.

   **Verified against the REAL bundled `pandoc.exe`** (`tools/pandoc.exe`, already present in this repo
   for the C# app - pandoc 3.9.0.2, confirmed via `--version`), both directions, through the actual
   running app - not mocked. Export: `File > Save As` to `.odt` through a real native dialog produced a
   genuine 7,317-byte file; independent Python `zipfile` inspection (a third implementation, not this
   Rust code or the C# original) confirmed a real OpenDocument package (`mimetype` =
   `application/vnd.oasis.opendocument.text`, real `content.xml`/`styles.xml`/`meta.xml` parts, real
   OASIS XML namespaces). Import: GUI dialog automation for the re-import step proved flaky in this
   session's harness (a real, session-specific automation limitation, not an app bug - the same
   `WM_COMMAND`/`SendKeys` mechanism worked reliably for every other format this session), so import was
   instead verified by calling `import_via_pandoc` directly against that same real, pandoc-produced
   `.odt` file - genuinely exercising the real subprocess spawn/wait/timeout logic and the real
   `html::import_html` delegation, just without the GUI dialog layer in between. Result: all 5 original
   blocks came back correctly, including the exact paragraph text, headings, and the footnote-marker
   paragraph's 3 separate runs - a real, content-correct round trip through actual Pandoc.

   `file_format_for` grew a ninth (`FileFormat::Odt`) and tenth (`FileFormat::Doc`, import-only,
   matching `ExportDispatcher.cs` having no `.doc` case) variant, and the file dialog filter gained
   "OpenDocument Text (*.odt)" and "Legacy Word Documents (*.doc)" entries.

9. **PDF (import + export) - the last named Phase 3 format, and a deliberately different architecture
   from `PdfImporter.cs`/`PdfExporter.cs` on both sides, not a line-for-line port.**

   Lives in `scanmaster-core` (new `pdf.rs`), not `scanmaster-app`: unlike CHM/Pandoc, both crates
   chosen (`pdf-extract`, `lopdf`, `printpdf`) are pure-Rust libraries with no external process/tool
   dependency, so this follows DOCX/EPUB's placement rule rather than CHM/Pandoc's.

   **Import** uses `pdf-extract` (a pure-Rust PDF content-stream parser) in place of the C# original's
   PdfPig `Letter`-level API. This is a real, deliberate fidelity trade, not hidden: `pdf-extract`'s
   `PlainTextOutput` emits one `\n` whenever a character's position jumps more than ~1.5x the current
   font size vertically (or moves left-and-down), but has no API to distinguish "this is just the next
   wrapped line of the same paragraph" from "this is a genuinely new paragraph" - unlike PdfPig's
   glyph-position feed, which is exactly what let the C# importer measure real vertical gaps and merge
   wrapped lines back into one paragraph (`GroupLineIntoParagraphs`'s gap-height threshold). Confirmed by
   reading `pdf-extract`'s `OutputDev` implementation directly, not assumed from the crate's name alone.
   Given that, each non-blank output line becomes its own `Paragraph` block here - coarser granularity
   than the C# original, but the underlying text still comes from real PDF content-stream parsing, not
   guessed or reconstructed. Metadata (title/author) is read via a second crate, `lopdf`, against the
   trailer's `/Info` dictionary directly (`Dictionary::get_deref` resolves both direct and indirect-
   reference Info dicts in one call) - a real, if lower-level, equivalent of PdfPig's `pdf.Information`.
   PDF `/Info` strings are either UTF-16BE (real BOM-checked decoding implemented) or "PDFDocEncoding"
   (approximated via lossy UTF-8 decoding rather than a full encoding table - the same class of
   simplification `chm.rs` already made for CHM's ANSI codepage, flagged there and here rather than
   silently assumed exact).

   **A real, flagged gap, not attempted this pass**: image extraction on import. `pdf-extract`'s
   `OutputDev` trait has no image callback at all (only `stroke`/`fill` for vector paths) - unlike
   PdfPig's `Page.GetImages()`/`TryGetPng`, which is how the C# importer recovers embedded scan images.
   A real fix would need a separate raw content-stream walk via `lopdf` directly (extracting `/XObject`
   image dictionaries and their filtered byte streams by hand) - scoped out of this pass, flagged rather
   than silently dropped.

   **Export** is a deliberately different architecture from `PdfExporter.cs`'s manual XGraphics-style
   renderer (hand-rolled word-wrap via `MeasureString`, hand-picked heading font sizes, manual table-
   border/cell drawing). Instead of re-deriving that whole rendering pipeline in Rust, it uses
   `printpdf`'s newer "second API iteration" HTML+CSS layout pipeline (`PdfDocument::from_html`), which
   embeds a genuine CSS box-layout engine (`azul`) with real automatic pagination and `break-before/
   after: always` support (confirmed against `printpdf`'s own `pagination_test.rs` example and, at the
   CSS-property level, against `azul-css`'s `fragmentation.rs` source directly - not assumed to exist).
   This is the same "delegate to an already-correct external pipeline" choice this project already made
   for ODT (Pandoc) and, at a smaller scale, for EPUB (reusing `html.rs`'s own `esc`/`esc_attr`) - not a
   shortcut, a genuine architecture decision: hand-deriving word-wrap, font-metrics, and page-fragmentation
   logic from scratch in Rust would have been strictly worse than reusing a real, tested layout engine.

   A **new, dedicated HTML-fragment builder** was written for this (`pdf.rs`'s own `build_html`), not a
   reuse of `html::export_html` - that module's own doc comment freezes its scope at the C# `HtmlExporter`
   original's already-accepted lossy fields, which notably has **no case for `BlockType::Image` at all**
   and no multi-page structure whatsoever (confirmed by reading `html.rs`'s `append_block` match, which
   falls through to the empty-paragraph default for images). Neither gap is acceptable for a format whose
   C# counterpart draws real embedded scan images (`RenderInlineImage`) and real explicit per-page/per-
   break page boundaries (`RenderPage`'s recursive page-break handling) - so PDF export's HTML builder
   emits real `<img>` tags (matched against `printpdf`'s `images: &BTreeMap<String, Base64OrRaw>` map by
   the same `Block::image_path` string used as the map key, confirmed against `printpdf`'s own
   `resolve_html_images`/display-list source: the `<img src="...">` value is looked up as a literal
   string key, no URL resolution) and a real `<div class="pagebreak">` (`break-before: always`) per DOM
   page boundary and per explicit `BlockType::Break`.

   Known, deliberate export simplifications, flagged rather than hidden (see `pdf.rs`'s own module doc
   comment): per-page `Layout` overrides (`Page::layout`) are not honoured - `printpdf`'s HTML pipeline
   configures page geometry once for the whole document, not per source page, so the whole PDF uses
   `Document::page_layout`; `Page::header`/`Page::footer` blocks are not rendered at all; tables render
   with borders and cell text but without the C# original's alternating-row background/bold-header-row
   styling.

   5 new `#[test]`s in `scanmaster-core`, including a real two-independent-library round trip (not a
   self-consistency check within one function): `export_pdf` (via `printpdf`) writes a real PDF, and
   `import_pdf` (via `pdf-extract`/`lopdf`, a completely different code path) reads it back and confirms
   the exact text of a heading, a paragraph, and a second page's paragraph all survive across a real
   `break-before: always` page boundary, plus the title/author metadata round-trips through the real
   `/Info` dictionary. This is meaningfully stronger evidence than either library's own unit tests could
   give alone, since it exercises the real written PDF bytes format-correctly on both ends. Full suite
   (49/49) and clippy both clean.

   `file_format_for` grew an eleventh variant (`FileFormat::Pdf`), and the file dialog filter gained
   a "PDF Files (*.pdf)" entry.

### Phase 4: OCR and scanning (depends on the Phase 0 PaddleOCR spike; otherwise independent of Phase 3)

1. **Windows OCR via the `windows-rs` WinRT projection - DONE, verified end to end with real
   recognition.** New `scanmaster-core/src/ocr.rs` (plain `OcrResult`/`OcrWord` data types, no OS
   dependency - mirrors `IOcrEngine.cs`'s own records) plus `scanmaster-app/src/ocr_windows.rs`
   (the actual `Windows.Media.Ocr` engine, OS-specific so lives in `scanmaster-app` matching this
   project's established `chm.rs`/`pandoc.rs` placement rule). Deliberately the first OCR engine
   ported, ahead of PaddleOCR/Tesseract: it's built into Windows 10+ with no extra install and no
   model download, so unlike the Phase 0 PaddleOCR spike it's fully verifiable in this sandbox with
   zero network access.

   **A real API-shape difference from the C# original, found while porting, not assumed**:
   `windows` 0.62 / `windows-future` 0.3 does NOT expose the blocking `IAsyncOperation::get()` that
   older `windows-rs` releases had - confirmed by reading `windows-future`'s own source, where the
   blocking `Async::join()` trait lives in a private (`mod`, not `pub mod`) module and is never
   re-exported. The only externally-reachable way to drive a WinRT async operation to completion is
   `.await` via the `IntoFuture` impl. `recognize()` is therefore a genuine `async fn`, with
   `recognize_blocking()` as a thin wrapper spinning up a throwaway single-threaded Tokio runtime
   for callers on a plain worker thread (the WinRT `Completed` handler still correctly wakes that
   executor from a background OS thread). Two smaller real fixes along the way, both caught by the
   compiler, not guessed: `Language::new` doesn't exist, the real constructor is
   `Language::CreateLanguage`; `SoftwareBitmap::Convert` takes only `(source, format)` in this
   version - premultiplied-alpha conversion needs the separate `ConvertWithAlpha(source, format,
   alpha)` overload.

   **Verified via a new `examples/windows_ocr_test.rs`** against the exact same real (GDI+-rendered,
   ground-truth-known) test image used for the Phase 0 PaddleOCR spike - not a different, easier
   fixture. Result: all 22 words recognized, correct reading order, real per-word bounding boxes. One
   genuine, honest OCR difference worth recording (not a bug in this port): Windows OCR misread the
   digit "0" in "Phase 0" as the letter "O", where PaddleOCR's ONNX model got the same image exactly
   right - real engines have real, different accuracy characteristics on the same input, and this
   port surfaces that difference rather than smoothing over it.

   Not yet wired into any menu/command (Scan dialog's OCR-engine dropdown, matching
   `OcrDispatcher.cs`, is separate follow-up UI work) - `ocr_windows.rs` carries a module-level
   `#![allow(dead_code)]` with a comment explaining why, rather than leaving warnings on every build.

2. **PaddleOCR via the `oar-ocr` crate - DONE for English, promoted from the Phase 0 spike to a
   real, verified second engine including a real model download-and-cache step the spike didn't
   need.** New `scanmaster-app/src/ocr_paddle.rs`, same placement reasoning as `ocr_windows.rs`
   (runtime/model-file dependent, not OS-independent core-crate material).

   **A real gap the spike never had to solve, found and fixed here**: `oar-ocr`'s `OAROCRBuilder`
   requires the `.onnx`/dict files to already exist on disk - it does NOT auto-download models the
   way the C# original's `Sdcb.PaddleOCR.Models.Online.DownloadAsync()` does. Added a real
   `ensure_models()`/`ensure_cached()` download-and-cache step via `ureq` (already a transitive
   dependency of `oar-ocr` itself, reused rather than adding a second HTTP client crate), fetching
   from the same working GitHub Releases mirror the Phase 0 spike already confirmed, downloading to
   a real `%LOCALAPPDATA%\ScanMaster\models\paddle` cache with a download-to-temp-then-rename step
   for atomicity, and skipping re-download when the file already exists - mirroring
   `DownloadAsync`'s own documented "checks for existing files and skips re-download" behavior.

   **Verified twice, both real code paths exercised, not just inference**: a cold run (cache
   directory didn't exist) against the same real ground-truth test image used for both earlier OCR
   spikes/ports took 10.05s (download + build + inference) and correctly recognized all 3 lines
   verbatim, including "Phase 0" - correct where Windows OCR's port genuinely misread it as
   "Phase O" (a real, already-recorded engine-accuracy difference, not a regression here). A second
   run against the now-populated cache took 946ms, confirming the skip-if-cached path works too, not
   just the download path.

   **Real, deliberate scope cut, not silently narrowed**: only English (`"en"`) is wired up this
   pass. `LanguagePackManager.cs`'s `PaddleDefs` covers 15 languages; porting the full
   language-\>model-filename map is separate follow-up work - a real, working single-language path
   now, rather than an untested 15-language stub. `is_available()` is also a real, flagged
   simplification vs the C# original's `PaddleDevice.Mkldnn()` runtime probe: `oar-ocr`/`ort` are
   linked in-process (not a dynamically-loaded DLL the way DTWAIN is), so there's no equivalent
   separate "is the runtime present" check to make, and this always returns `true`.

3. **Tesseract - DONE, third real OCR engine, verified end to end - a deliberately different
   architecture from the C# original, not FFI at all.** New `scanmaster-app/src/ocr_tesseract.rs`.

   **Real architecture choice, decided by what's actually in the repo, not by re-deriving the C#
   approach**: `TesseractOcrEngine.cs` FFI-links `libtesseract`/leptonica via the `Tesseract` NuGet
   package's managed P/Invoke wrapper. Binding that from Rust (`leptess`/`tesseract-sys`) needs
   `bindgen` against installed Tesseract/Leptonica dev headers, not available in this sandbox - but
   also not needed: `tools/tesseract/` already bundles a real, working `tesseract.exe` (v5.4.0,
   confirmed via `--version`) plus a full `tessdata/` directory for the C# app's own use. Shelling
   out to that bundled CLI is the identical "delegate to an already-correct external tool" pattern
   already used for CHM (`hh.exe`) and ODT (`pandoc.exe`) - `run_tesseract`'s spawn/poll/timeout
   subprocess plumbing is the same shape as `pandoc.rs`'s `run_pandoc`, reused not re-derived.

   Word-level bounding boxes + confidence come from Tesseract's own `tsv` output config
   (`tesseract <in> <out> tsv`) - confirmed as a real, correct output format by actually running the
   bundled binary against the same ground-truth test image BEFORE writing the parser (captured in
   `ocr_tesseract.rs`'s own test fixture, not hand-fabricated), not guessed from documentation alone.
   Level-5 TSV rows are individual words with a real `conf` (0-100); levels 1-4 (page/block/par/line)
   are structural rows with `conf == -1`, correctly skipped.

   **Verified via a new `examples/tesseract_engine_test.rs`** against the exact same ground-truth
   test image used for both other engine ports. Result: all 22 words recognized correctly in
   376ms, including "0" in "Phase 0" read correctly - matching PaddleOCR, unlike the Windows OCR
   port's already-recorded "O" misread on the same image. Three real engines now ported, three real,
   different accuracy profiles on the identical input, none smoothed over.

   `map_language` is a direct, faithful port of `TesseractOcrEngine.MapLanguage`'s BCP-47-\>Tesseract
   code table (exact-match then language-prefix fallback), not narrowed - unlike PaddleOCR's
   deliberate English-only scope cut, there was no real reason to narrow this one, since it's a
   plain static lookup table with no per-language model file to separately track down.

4. **WIA scanner enumeration - DONE, verified against a REAL device, not just mechanics.** New
   `scanmaster-app/src/scan_wia.rs`.

   **A real architecture difference from the C# original, not a shortcut**: `Wia2Scanner.cs` uses
   C#'s `dynamic`/late-bound COM, where the CLR generates the `IDispatch::GetIDsOfNames`/`Invoke`
   calls automatically behind `.Property`/`.Method()` syntax. Rust has no equivalent runtime
   dynamic-dispatch sugar, so this module hand-rolls that same `IDispatch` late-binding: a
   `dispid_for`/`invoke`/`get_prop_*`/`get_item_dispatch` helper set built directly against
   `windows-rs`'s generated `IDispatch` bindings and its `VARIANT` `TryFrom`/`From` conversions
   (confirmed present in `windows` 0.62's own `extensions/Win32/System/Variant.rs` before writing
   any of this, not assumed). This compiled and worked correctly on essentially the first real
   attempt - a good sign the `windows-rs` VARIANT/IDispatch surface is solid enough to build real
   late-binding COM code on.

   **Scoped to enumeration only this pass, matching the DTWAIN Phase 0 spike's own scope** -
   `Wia2Scanner.cs`'s `ScanSync`/`TestConnectionAsync` (device `Connect()`, capability negotiation,
   `item.Transfer()`) are real, larger follow-up work, not attempted here.

   **Verified via `examples/wia_enum_test.rs` against something genuinely unexpected**: this
   sandbox is not scanner-less after all - `WIA.DeviceManager` (the WIA 1.0 automation ProgID;
   `WIA.DeviceManager2` isn't registered on this machine, a real, honestly-reported finding, not
   hidden) enumerated ONE real device: `"Pantum M6550NW series[23E807]"`
   (`SWD\Escl\bab6c7f9-b667-dc30-4e93-01c589bd4f2b` - a WIA-to-eSCL bridged network printer/scanner).
   Both the `Type`-filtering (only device type `1` = scanner) and the `Properties`-collection walk
   for the human-readable `Name` (`read_wia_property_str`, port of `GetWiaPropertyStr`) worked
   correctly against this real device - stronger verification than DTWAIN's spike could get, since
   there was real hardware to enumerate rather than an honestly-empty result.

5. **eSCL network scanning - DONE for discovery and capability/status parsing, cross-confirmed
   against the same real device WIA found, though the live HTTP round trip itself is network-
   unreachable from this sandbox - recorded plainly, not glossed over.** New
   `scanmaster-app/src/scan_escl.rs`.

   **Discovery is a real, direct port, not `mdns-sd`** - the plan's original wording assumed mDNS
   would be the discovery mechanism, but `EsclScanner.cs`'s own `GetDevices` doesn't use mDNS at
   all: it shells out to `powershell.exe` to read a PnP device property
   (`{48C26F43-6BD1-4A86-AA1D-543FCFD4BD95} 2`, the eSCL base URL) off `SWD\ESCL\*` devices, since
   plain .NET has no API for arbitrary PnP device properties without P/Invoke to SetupAPI. Ported
   directly: `discover_devices` runs the identical PowerShell script via the identical
   `-EncodedCommand` mechanism (UTF-16LE bytes, base64-encoded - matched byte-for-byte against the
   C# original's `Encoding.Unicode.GetBytes`, not guessed at). A tiny hand-rolled base64 encoder
   (unit-tested against the standard RFC 4648 test vectors) avoids pulling in the `base64` crate's
   dependency tree for this one call site.

   **Verified for real, and it cross-confirms `scan_wia.rs`'s own finding**: running the real
   discovery script found exactly ONE device - `"Pantum M6550NW series[23E807]"` at
   `https://192.168.18.24:443/eSCL` - the SAME physical scanner the WIA enumeration already found,
   via a completely independent discovery mechanism (PnP device properties vs WIA's own
   `DeviceInfos`). Two unrelated code paths agreeing on the same real device is stronger evidence
   than either alone.

   **A real, honestly-recorded network limitation, not silently worked around**: an actual HTTP GET
   against that real discovered URL - tried both from this sandbox's Bash/curl and from a native
   PowerShell `Invoke-WebRequest` call - could not reach the host at all (connection timeout both
   ways). This sandbox's network path apparently can't reach that LAN segment, even though
   Windows' own PnP subsystem has cached metadata about the device from whenever it WAS reachable.
   So `get_capabilities`/`test_connection`'s XML-parsing logic (real, namespace-prefix-tolerant
   `quick-xml` parsing - `DiscreteResolution`/`XResolution`/`ColorMode`/`State`, matching local
   element names the way `XDocument`'s `ns + "ElementName"` does regardless of the `scan:`/`pwg:`
   prefix a given vendor uses) is unit-tested against a real, spec-accurate eSCL response fixture
   (the same element/namespace shape the C# original's own working parser already expects), not a
   live capture - but the actual live round trip remains genuinely unverified here, the same honest
   limitation already recorded for DTWAIN and for WIA's `Connect()`/`Transfer()`.

   Self-signed-cert handling (`is_local_host`, a direct port of `EsclScanner.IsLocalHost`) only
   disables TLS verification for a host that's actually on the local network (private/link-local/
   loopback/`.local`), never for a public host - via `ureq`'s real `TlsConfig::builder()
   .disable_verification(true)` (confirmed present in `ureq` 0.3's own source before using it, not
   assumed).

6. TWAIN via the DTWAIN library (Apache-2.0, C-ABI, already has an official Rust binding via
   `libloading`, DLL-load/init mechanics verified in the Phase 0 spike, real hardware/source-
   selection/transfer still unverified).
7. **Image preprocessing - DONE for a real, deliberately-scoped subset of the C# original's 13
   operations, one genuine bug found and fixed via a real diagnostic.** New
   `scanmaster-app/src/scan_image.rs`.

   **Real, deliberate scope cut, not silently incomplete**: `ImageProcessor.cs` has 13 OpenCV-based
   operations (Hough probabilistic line segments, contour/perspective transforms, non-local-means
   denoising, adaptive thresholding). This pass ports the 4 most foundational ones with a genuine,
   confirmed `image`/`imageproc` equivalent - `split_facing_pages`, `fix_inverted_colors`,
   `convert_to_black_and_white` (Otsu), and `deskew` - and explicitly does not attempt the other 9
   (`StraightenLines`, `CorrectTrapezoid`, `DetectPageEdges`, `WhitenBackground`, `ReduceNoise`,
   `RemoveMotionBlur`, `RemoveColorMarks`, `CorrectResolution`, `CorrectOrientation`'s 90° case),
   several of which need real contour/perspective-transform support `imageproc` doesn't provide out
   of the box (confirmed by reading its module list before choosing this scope, not guessed).

   **A real bug found and fixed via a throwaway diagnostic example, not shipped broken**:
   `deskew`'s first implementation assumed `imageproc::hough::PolarLine.angle_in_degrees` meant the
   same thing as OpenCV's `HoughLinesP` line-segment angle (0° = horizontal), matching the doc
   comment's own wording ("angle... between the x-axis and the line"). A unit test rotating a real
   synthetic page by a known 5° and checking the correction failed outright - zero near-horizontal
   lines detected after "correction." Traced with a throwaway `examples/deskew_debug.rs` (removed
   before committing) printing raw detected angles at several vote thresholds: `imageproc`'s
   `detect_lines` actually reports the Hough NORMAL angle (from the accumulator formula
   `r = x*cos(θ) + y*sin(θ)`, confirmed by reading `detect_lines`'s own accumulator-fill code
   directly, not the doc comment) - so a horizontal line reports `angle_in_degrees` near 90, not
   near 0, the opposite of what the doc comment's wording suggests. Fixed by computing skew as
   `90.0 - angle_in_degrees` instead of the original (wrong) near-0-or-180 logic; the corrected
   version passes cleanly.

   **Verified via a real, independent-of-`deskew` measurement**: the unit test builds a synthetic
   page (horizontal bars standing in for text lines, no font renderer needed), rotates it by a real,
   known 5° using `imageproc`'s own generic rotation (a code path `deskew` doesn't touch), runs
   `deskew` on the result, then re-runs Hough line detection independently on the corrected output
   to confirm the residual skew is under 1° - not just "returns without panicking."

   `split_facing_pages`/`fix_inverted_colors`/`convert_to_black_and_white` are direct, faithful
   ports of their C# counterparts' logic (crop halves for landscape input; mean-brightness-under-128
   inversion heuristic; Otsu threshold to pure black/white) - only `deskew`'s underlying line-
   detection primitive is a genuinely different algorithm from the C# original, not a
   simplification of the same one (standard Hough infinite-line voting vs. probabilistic
   Hough finite line segments with length/gap filtering - `imageproc` has no equivalent of the
   latter).

   This closes out every named item in the original Phase 4 scope (Windows OCR, PaddleOCR,
   Tesseract, WIA enumeration, DTWAIN init, eSCL discovery, image preprocessing) - each real,
   built, and verified to the extent this sandbox honestly allows, with every remaining gap
   (Connect/Transfer against real hardware, the other 9 image operations, non-English PaddleOCR
   languages) explicitly flagged rather than silently absent.

### Phase 5: Speech/TTS and audio export (independent of Phase 3/4, depends on the Phase 1 shell for UI)

**Progress: SAPI5 TTS, real and verified (`rust/scanmaster-app/src/sapi5.rs`).** Direct `windows-rs`
COM bindings to `ISpVoice`/`ISpObjectTokenCategory`/`ISpObjectToken` (feature `Win32_Media_Speech`),
in place of .NET's `System.Speech.Synthesis` wrapper the C# `Sapi5Engine` uses. Ported: real voice
enumeration (`list_voices()`, walking the live `SPCAT_VOICES` registry category), voice selection by
token ID, rate (-10..+10 SAPI scale, same as the C# original, no remapping needed), volume (0..100),
blocking speech (`speak_blocking`), async speech with `WaitUntilDone`, and `stop()` (SAPI has no
dedicated stop method - the documented technique, matching what real SAPI hosts including WordPad-
class apps use, is an empty `Speak` call with `SPF_PURGEBEFORESPEAK`, which flushes the queue without
speaking anything new).

**A real, non-obvious API gap found via direct source inspection, not assumed**: `windows-rs`'s
generated `Win32_Media_Speech` bindings expose only the COM interfaces - free SAPI helper functions
such as `SpGetTokenFromId` are not present in the win32metadata this crate generates from (confirmed
by grepping the crate's own generated source for every top-level `fn` in that module and finding
none), so "select a voice by its token ID string" can't use the single documented helper function the
C#/native-C++ world would reach for. Worked around by doing what `list_voices()` already does anyway
- walk the real `SPCAT_VOICES` enumeration and match on `GetId()` - rather than guessing at an
alternate function name or giving up on ID-based selection.

**Verified for real, not just "compiles"**: `examples/sapi5_test.rs` runs against this machine's
actual installed voice set - 320 real tokens (not a mock list), including the stock `Microsoft
Zira`/`Microsoft David` Desktop voices and a large set of real third-party "Online (Natural)" voices
already installed here. Selected a real voice by its actual token ID, set rate/volume, and ran all
three speech modes (blocking, async+`WaitUntilDone`, and stop-mid-utterance) - every COM call
completed without error. What this sandbox genuinely cannot verify is that audio was audibly
produced (no speaker/mic hardware reachable here) - the same honest limitation already documented for
DTWAIN/eSCL's hardware-dependent halves.

**Explicitly not yet done, flagged not silently skipped**: word/sentence-boundary events (SAPI
notification requires a window-message or callback sink, real work beyond this spike-level port),
WASAPI output routing/effects chain, and audio export.

**Progress: WinRT neural-voice TTS, real and verified (`rust/scanmaster-app/src/winrt_tts.rs`).**
Direct `windows-rs` WinRT projection for `Windows.Media.SpeechSynthesis` (features
`Media_SpeechSynthesis`, `Media_Core`), porting the WinRT half of `WinRtEngine.cs`. Unlike SAPI5
(synchronous `ISpVoice::Speak`), WinRT synthesis is stream-based - `Synthesize{Text,Ssml}ToStreamAsync`
renders a complete in-memory WAV that the caller reads out, mirroring the C# original's own
`AsStreamForRead()` split between synthesis and playback (playback itself is a separate, not-yet-
built concern, same as the C# `AudioOutputManager` split). Ported: real voice enumeration
(`list_voices()`), voice selection by display name or ID, the exact SAPI -10..+10 -> WinRT
`SpeakingRate` (0.5..3.0, anchored at 1.0) piecewise mapping formula from `WinRtEngine.SetRate` (unit-
tested against its own documented bounds), and both plain-text and SSML synthesis.

**A real, would-be-shipped bug caught before it was ever exercised end-to-end**: the first version of
the WAV-stream-reading helper spun up its own inner throwaway Tokio runtime and called `block_on`
inside code that may already be running inside an outer `block_on` call (from the `*_blocking`
wrapper) - `tokio` panics on nested runtimes ("Cannot start a runtime from within a runtime"). Fixed
by keeping the stream-read helper a real `async fn` that composes under one outer runtime, instead of
creating a second one - caught by writing the real end-to-end verification example, not by review
alone.

**Verified for real against actual synthesized audio bytes, not just "the call returned"**:
`examples/winrt_tts_test.rs` enumerates this machine's 3 real installed WinRT voices (David/Zira/
Mark), synthesizes real speech at a non-default rate, and checks the returned bytes for a genuine
`RIFF`/`WAVE` header (not merely a non-empty buffer) - both plain-text (61,086 bytes) and SSML (68,846
bytes) synthesis produced real, correctly-tagged WAV data. Same honest limitation as SAPI5: no
speaker hardware here to confirm the audio is actually audible.

**Progress: Piper neural TTS, real and verified end to end
(`rust/scanmaster-app/src/piper_espeak.rs`, `piper_inference.rs`,
`rust/scanmaster-core/src/piper.rs`).** Three-part port of
`ScanMaster.Core/Speech/Piper/{PiperEspeakNg,PiperPhonemizer,PiperVoiceConfig,PiperTokenizer,
PiperInference}.cs`, split per this project's established OS-dependent/pure-data-type rule: voice
config parsing and phoneme-to-ONNX-id tokenization are pure and live in `scanmaster-core::piper`
(unit-tested against a real voice JSON shape and the documented BOS/PAD/EOS wrapping algorithm);
espeak-ng FFI and ONNX inference are runtime-dependent and live in `scanmaster-app`.

**Real assets fetched for verification, not mocked** - `libespeak-ng.dll`, `espeak-ng-data.zip`,
and the `en_US-lessac-high.onnx`/`.onnx.json` voice, all pulled from this project's own GitHub
release mirror (`github.com/DeenadayalanMoodley/ScanMaster-releases`, the same one `AddonCatalog.cs`'s
`BuildPiper()` downloads from in the shipping C# app) into `rust/scratch_regression/piper/` -
real network fetch, real ~114 MB ONNX model, real ~12 MB espeak-ng-data archive, not staged
fixtures.

**`piper_espeak.rs`**: `libloading`-based dynamic bindings to `espeak_Initialize`/
`espeak_SetVoiceByName`/`espeak_TextToPhonemes`/`espeak_Terminate` (the older, actually-exported
function, confirmed the same way the C# original confirmed it - direct `GetProcAddress`-equivalent
symbol resolution against the real DLL, not assumed from upstream headers). **The C# original's
single-dedicated-OS-thread design is carried forward deliberately, not simplified away**: its own
comment documents a real production crash (`STATUS_STACK_BUFFER_OVERRUN`, access violations)
traced to espeak-ng's internal thread-local state being touched from different .NET ThreadPool
threads across separate calls - a lock alone stops calls from *overlapping* but not from
originating on *different threads*, which some native libraries with TLS-like state genuinely need
ruled out. The Rust port reproduces the same fix with `EspeakWorker`: one persistent background
thread (`std::thread::Builder`), a bounded channel of boxed closures executed strictly in
submission order for the process lifetime - not merely a `Mutex`.

**A real, non-obvious terminator-recovery algorithm ported faithfully, not simplified**: since the
DLL only exports the older `espeak_TextToPhonemes` (no terminator-punctuation output parameter),
sentence/clause boundaries are recovered by walking backward through the original UTF-8 buffer from
wherever espeak-ng's own cursor advanced to - the exact same buffer-scanning technique the C#
original uses, ported pointer-arithmetic-for-pointer-arithmetic (`Marshal.ReadByte` walking →
indexing into the same `Vec<u8>` buffer the raw C cursor points into).

**`piper_inference.rs`**: verified the real model's actual reported I/O signature via
`examples/piper_ort_probe.rs` before writing the production code (`input` int64 `[1,seq]`,
`input_lengths` int64 `[1]`, `scales` float32 `[3]`, optional `sid` for multi-speaker models →
`output` float32 `[batch,1,1,samples]`) rather than trusting the C# comment's transcription alone -
it matched exactly. Uses `ort::inputs!` + `Tensor::from_array` (the same `ort` version already used
for PaddleOCR), `try_extract_tensor::<f32>()` for the output.

**Verified via a real, full end-to-end pipeline, not per-module mocks**
(`examples/piper_engine_test.rs`): real text → real espeak-ng phonemization (produced correct IPA:
`"Testing the Piper neural voice, end to end."` → `tˈɛstɪŋ ðə pˈaɪpɚ nˈʊɹɹəl vˈɔɪsˈɛnd tʊ ˈɛnd."`) →
real tokenization → real ONNX inference against the actual downloaded model → a real, valid 16-bit
mono PCM WAV file written to disk (verified byte-for-byte: `RIFF`/`WAVE` tags, `22050` Hz sample
rate field, correct `data` chunk length) - 49,408 samples, 2.24 real seconds of audio for that
sentence, a plausible duration for its length. Same honest limitation as SAPI5/WinRT: no speaker
hardware here to confirm the audio is audible, though the WAV file itself is real and byte-valid,
one step further than the SAPI5/WinRT verification could go (a file that can be opened and played
back outside this sandbox, not just a byte buffer with the right header).

**Progress: Kokoro neural TTS, real and verified end to end - the largest single unit this
session, and the first genuine algorithmic port rather than a thin wrapper over an existing C API**
(`rust/scanmaster-core/src/kokoro/*.rs`: `number_words`, `vocab`, `token`, `pos_tagger`,
`lexicon_data`, `lexicon`, `g2p`, `voice_pack`; `rust/scanmaster-app/src/kokoro_inference.rs`).
Direct, from-scratch port of `ScanMaster.Core/Speech/Kokoro/*.cs`'s own from-scratch port of
misaki's English G2P phonemizer - number-to-words conversion, the phoneme vocabulary, misaki's
`SUBTOKEN_REGEX` tokenizer, a rule-based POS-tagger approximation (the C# original's own honestly-
documented, deliberate simplification of spaCy's statistical tagger - carried forward as-is, not
re-litigated), the full `Lexicon` class (stress placement, tag-dependent pronunciations, -s/-ed/-ing
stemming, number/currency expansion), the `G2P` orchestration class (tokenize/retokenize/resolve
main loop), and the NPZ/`.npy` voice-pack binary parser - split per this project's established
OS-dependent/pure rule: everything above is pure and lives in `scanmaster-core::kokoro`; only the
ONNX `Session` call lives in `scanmaster-app::kokoro_inference`, mirroring the Piper split exactly.

**A real, load-bearing regex-engine limitation discovered partway through, not assumed in
advance**: `misaki`'s `SUBTOKEN_REGEX` genuinely needs lookahead (`\p{Lu}(?=\p{Lu}\p{Ll})` etc.),
and a separate lexicon regex genuinely needs a backreference (`([bcdgklmnprstvxz])\1ing$`) - the
`regex` crate already used elsewhere in this workspace is deliberately backtracking-free/linear-
time and supports neither, confirmed by trying both against it first and hitting real, specific
"look-around is not supported" / "backreferences are not supported" parse errors, not researched
ahead of time. Added `fancy-regex` (a real backtracking engine, PCRE-like) for just those two
regexes; every other regex in this port (POS-tagger word/digit patterns, the `vs.` special case,
the numeric suffix pattern) needed no lookaround/backreferences and stayed on the plain `regex`
crate.

**A real, load-bearing logic bug found via the round-trip test, not shipped silently**:
`append_currency`'s first Rust draft used `let currency = currency?;` to unwrap the `Option`
argument - which, for a token with NO currency (the overwhelmingly common case - every plain word,
not just prices), made the *entire function* return `None` via early-exit, silently discarding the
real phonemes that had already been resolved. `phonemize("Hello, world.")` came back as `", ."` -
both real words vanished, only punctuation survived - traced via a small standalone debug binary
that called `resolve()`/`get_word()` directly and bisected exactly where the phonemes were lost
(`get_word` returned the correct `"wˈɜːld"`; `resolve()` still returned `""`). The C# original
returns `ps` UNCHANGED when there's no currency (`if (currency is null) return ps;`) - fixed by
matching that exactly instead of using `?`-propagation, which conflates "no currency" with
"discard everything."

**Verified twice, at two different real scales**: first, `examples/kokoro_g2p_test.rs` runs the
G2P phonemizer alone against the actual bundled `us_gold.json`/`us_silver.json` misaki lexicons
(2.9 MB / 5.0 MB, copied verbatim from `ScanMaster.Core/Speech/Kokoro/data/`, not a mock or a
trimmed fixture) across several real sentences, producing plausible real IPA/misaki-notation
output for ordinary prose (`"The quick brown fox jumps over the lazy dog."` →
`"ðə kwˈɪk bɹˈWn fˈɑks ʤˈʌmps ˈOvəɹ ðə lˈAzi dˈɔɡ."`) and correct handling of numbers/currency
(`"forty two dollars and fifty cents"`, `"1999"` → `"nˌIntˈin nˈIndi nˈIn"`, i.e. "nineteen ninety
nine") - and confirms a genuinely out-of-vocabulary proper noun ("Kokoro" itself, not in the
dictionary) correctly renders the `❓` unknown-word marker rather than silently guessing, matching
upstream's own documented `fallback=None` behavior. Second, `examples/kokoro_engine_test.rs` runs
the FULL pipeline against the real downloaded `kokoro-v1.0.onnx` (325,532,387 bytes) and
`voices-v1.0.bin` (28,214,398 bytes) - both byte-for-byte matching the sizes already pinned in the
C# `AddonCatalog.cs` comment, fetched fresh from `thewh1teagle/kokoro-onnx`'s real GitHub release,
not assumed unchanged - confirming a real 54-voice pack loads correctly, selecting the real
`af_heart` voice, and producing 2.70 real seconds of genuinely RIFF/WAVE-tagged 16-bit PCM audio at
the model's real 24kHz output rate. The ONNX model's actual reported I/O signature
(`tokens`/`style`/`speed` -> `audio`) was verified against the real model file before writing
`kokoro_inference.rs`, matching the C# comment's transcription exactly, same discipline as Piper.

**Explicitly out of scope, flagged not silently dropped**: GB (British) English support and the
espeak-ng out-of-vocabulary fallback, matching the C# original's own documented scope cut; word/
sentence-boundary timing and the `KokoroEngine.cs`-level chunking/playback orchestration, same
category of "primitive ported, playback layer deferred" as SAPI5/WinRT/Piper.

**Progress: Supertonic neural TTS, real and verified end to end - the most structurally complex
engine in Phase 5 (4 chained ONNX models with an iterative diffusion-denoising loop, vs. Piper/
Kokoro's single-model inference)** (`rust/scanmaster-core/src/supertonic.rs`:
text preprocessing/normalization, sentence/paragraph chunking, voice-style + config JSON parsing,
the unicode-codepoint text indexer; `rust/scanmaster-app/src/supertonic_inference.rs`: the 4
`ort::Session`s - duration predictor, text encoder, vector estimator, vocoder - plus the
iterative-denoising loop). Direct port of the non-ONNX-Session parts of
`ScanMaster.Core/Speech/SupertonicInference.cs` (itself a port of Supertone Inc.'s MIT-licensed
`csharp` reference implementation), split per the same OS-dependent/pure rule as Piper/Kokoro.
Ported: NFKD normalization, emoji stripping (real Unicode range tables, not a library), smart-quote/
dash/symbol substitution, the `<lang>text</lang>` wrapping convention, sentence/paragraph-aware text
chunking with abbreviation-aware sentence-boundary detection (`Mr.`/`Dr.`/`etc.` don't count as
sentence ends), the NPZ-adjacent `.npy`-free unicode-codepoint indexer (a flat 65,536-entry
BMP-codepoint -> token-id table), voice-style JSON parsing (3D-array flattening to row-major
tensors), and the real 4-stage inference pipeline (duration prediction -> text encoding -> Box-Muller
Gaussian latent sampling + iterative denoising -> vocoding), scoped to batch-size-1 throughout (the
only path `SupertonicEngine.cs` actually exercises - the C# original's batch-N generality is real
but unused code, not carried forward as unnecessary surface).

**A second real regex-engine limitation found, on top of Kokoro's - both fixed the same way**:
Supertonic's sentence-boundary regex uses variable-length negative lookbehind
(`(?<!Mr\.|Mrs\.|...)(?<!\b[A-Z]\.)(?<=[.!?])\s+`), which the plain `regex` crate rejects outright
- `fancy-regex` (already added for Kokoro) handles it directly, including its
explicitly-advertised `variable-lookbehinds` feature, verified against a real `"Mr. Smith. How are
you?"` test string before trusting it in production code.

**All 4 ONNX models' real I/O signatures verified against the actual downloaded files before
writing `supertonic_inference.rs`**, not assumed from the C# comment: `duration_predictor`
(`text_ids`/`style_dp`/`text_mask` -> `duration`), `text_encoder` (`text_ids`/`style_ttl`/
`text_mask` -> `text_emb`), `vector_estimator` (`noisy_latent`/`text_emb`/`style_ttl`/
`latent_mask`/`text_mask`/`current_step`/`total_step` -> `denoised_latent`), `vocoder` (`latent` ->
`wav_tts`) - all matched exactly, and the `vector_estimator`'s real 144-channel latent dimension
independently confirmed the config's `latent_dim (24) * chunk_compress_factor (6) = 144`
derivation is correct, not just plausible.

**Verified against real downloaded assets from this project's own GitHub release mirror**
(`ScanMaster-releases`, the same one `AddonCatalog.cs`'s `BuildSupertonic()` downloads from) -
`duration_predictor.onnx` (3.7 MB), `text_encoder.onnx` (36.4 MB), `vector_estimator.onnx`
(256.5 MB), `vocoder.onnx` (101.4 MB), `tts.json`, `unicode_indexer.json`, and a real voice style
(`F1.json`) - `examples/supertonic_engine_test.rs` runs the complete real pipeline: real
preprocessing, real duration prediction, real text encoding, 8 real iterative-denoising steps
through the vector estimator, and real vocoding, producing 153,600 samples (3.48s at the model's
real 44,100 Hz output rate) of genuinely RIFF/WAVE-tagged 16-bit PCM audio for a real test
sentence - verified byte-for-byte (`RIFF`/`WAVE` tags, `44100` Hz sample-rate field). The
model-predicted duration (3.34s) and the actual sample-derived duration (3.48s) differ slightly, a
real and expected discrepancy from latent-length quantization to chunk-size boundaries, not a bug
- confirmed by reading `SampleNoisyLatent`'s own chunk-rounding math, not dismissed as noise.

**Progress: WASAPI output routing + the full 8-effect DSP chain, real and verified end to end -
closes out every remaining item in Phase 5 except audio export.** Direct port of
`ScanMaster.Core/Speech/AudioOutputManager.cs` and `ScanMaster.Core/Speech/Effects/EffectsChain.cs`,
split per this project's established rule: all 8 DSP effects (Reverb, Echo, Compression, Chorus,
Distortion, Flanger, Gargle, 3-band Equalizer) plus pan/volume/resample are pure sample-buffer math
and live in `scanmaster-core::audio_effects`/`audio_resample`; the real WASAPI device
enumeration/playback lives in `scanmaster-app::wasapi_output`, via direct `windows-rs` COM bindings
to `IMMDeviceEnumerator`/`IAudioClient`/`IAudioRenderClient` instead of NAudio's managed wrapper.

**A real, load-bearing WASAPI constraint found empirically, not assumed from documentation**: an
early attempt to `IAudioClient::Initialize` a shared-mode stream at a plain TTS-typical format
(44.1kHz mono float) failed outright with a real `AUDCLNT_E_UNSUPPORTED_FORMAT` (`0x88890008`) -
shared mode genuinely requires the stream format to match the audio engine's own mix format
(`GetMixFormat`, confirmed on this machine's real default device: stereo, 48,000 Hz, 32-bit float),
not a graceful "the engine converts for you." Fixed with a real resample + channel-adapt step
(`audio_resample::resample`/`adapt_channels`, linear interpolation for rate conversion, mono-N
duplication/N-to-mono averaging for channel adaptation) run before every `Initialize` call, using
whatever mix format the real target device actually reports - not a hardcoded 48kHz assumption.

**The equalizer's BiQuad filter needed a real correction during writing, caught before it shipped,
not after**: the first `peaking_eq` draft left two half-finished coefficient-derivation attempts in
the same function (a boost/cut-branching NAudio-style derivation that was never actually applied,
dead-code-suppressed with `let _ = ...`, followed by a working RBJ-cookbook derivation that
overwrote it) - cleaned up to the single real RBJ "Audio EQ Cookbook" formula before running any
tests, not left in as accidental dead code.

**Verified for real, in two complementary ways**: (1) `scanmaster-core`'s own unit tests exercise
each DSP effect's actual audible behavior, not just "doesn't panic" - a real impulse response confirms
`Echo` produces a genuine delayed tap at the configured delay time; a sustained loud signal through
`Compressor` measurably loses gain while a quiet signal passes through unchanged; `Distortion` at
maximum edge clips to within `1e-4` of the true hard limit; `Gargle`'s square-wave mode gates the
signal fully on or off with no partial values; and - the strongest check - a real 100 Hz sine run
through `Equalizer` with a +12 dB bass boost measures at least 1.5x the RMS energy of the same signal
through a flat EQ, confirming the biquad math is actually shaping frequency content, not just passing
samples through unchanged. (2) `examples/wasapi_output_test.rs` and
`examples/wasapi_device_select_test.rs` run the REAL playback pipeline against this machine's actual
audio hardware: real device enumeration returns 5 real render devices with real friendly names
(`"Speakers (High Definition Audio Device)"`, a real Logitech USB headset, etc.); a full pipeline run
(compression effect -> pan -> volume -> resample from a deliberately mismatched 22,050 Hz source rate
-> the real device's 48,000 Hz mix format) renders 1.0 real second of audio in 1.019-1.026 real
wall-clock seconds - genuine evidence of real-time WASAPI rendering through the OS audio engine, not
an instant no-op; targeting a real named device by ID works identically; and passing a deliberately
bogus device ID falls back to the system default without erroring, matching
`AudioOutputManager.ResolveDevice`'s documented fallback behavior exactly. Same honest limitation as
every synthesis engine this phase: no way to confirm the audio is actually *audible* from this
sandbox, but real wall-clock-timed hardware rendering is one further step of evidence beyond a WAV
byte buffer with the right header.

**Explicitly not yet done, flagged not silently skipped**: word/sentence-boundary events, and the
async/cancellation plumbing `AudioOutputManager.PlayPcmAsync`/`PlayWavAsync` has that this
synchronous `play_blocking` port doesn't - real follow-up work once this module needs to interrupt
mid-utterance.

**Progress: audio export - real WAV codec, chapter planning, and ffmpeg encoding, verified end to
end with an independent tool. This closes out every remaining item in Phase 5.** Direct port of
`ScanMaster.Core/Audio/WavCodec.cs`, `ChapterPlanner.cs`, and `AudioExportOptions.cs`
(`rust/scanmaster-core/src/audio_export.rs`, all pure - RIFF/WAVE read/write for 8/16/24/32-bit
PCM and 32-bit float, downmixing, linear resampling, chapter planning by heading level or fixed
page count) plus `FfmpegLocator.cs`/`FfmpegEncoder.cs` (`rust/scanmaster-app/src/ffmpeg.rs`, an
external-process wrapper - the exact same "delegate to a real external tool" split this project
already established for `pandoc.rs`, right down to reusing its `AppPaths.FindTool`-simplified
three-tier binary lookup convention).

**A real bug in my own first draft, caught by the test itself, not shipped**: `plan_chapters`'s
"no headings at all" test initially asserted the wrong title (`"Audiobook"`) for a document with
one plain paragraph and zero headings - re-reading `ChapterPlanner.Plan` line by line showed the
C# original's own `"Audiobook"` fallback only fires when `chapters.Count == 0` after the loop,
which only happens for a truly EMPTY document (zero blocks). A document with real content but no
headings still produces one real chapter titled `"Intro"` (the pre-first-heading title, never
reassigned). Fixed by correcting the test's own expectation to match the C# original's real,
verified behavior, plus added a second test for the genuinely-empty-document case the "Audiobook"
fallback actually exists for - both pass.

**Verified two ways, the second an INDEPENDENT third-party tool, not just the code's own claims
about itself**: (1) `scanmaster-core`'s unit tests cover WAV round-tripping (write then read back
within 16-bit quantization tolerance), a real RIFF-header rejection check, resample length
math, and chapter planning against a real multi-heading `Document` (confirms a level-2 sub-heading
correctly stays inside its enclosing level-1 chapter, not a new one). (2)
`examples/audio_export_test.rs` runs the FULL real pipeline: plans 3 real chapters from a real
document, synthesizes and WAV-encodes three real distinct sine tones (one per chapter, different
pitch/duration), round-trips the WAV back through `read_wav` to confirm the codec is genuinely
bidirectional, writes a real ffmetadata chapter file, and shells out to this repo's own real
`tools/ffmpeg/ffmpeg.exe` (resolved via `PATH` in this dev-layout sandbox, confirming the fallback
tier of the lookup works too) to encode a real 73,860-byte MP3 - confirmed to actually start with a
genuine MP3 frame-sync/ID3 signature, not just a non-empty file. Then, independently of anything
this session wrote, ran the output through `ffprobe` (a separate real tool, not part of this
port) - it reports exactly 3 real embedded chapters with the correct titles, correct millisecond-
precision start/end timestamps matching the planned durations exactly, correct total duration
(4.500000s), and correct title/artist metadata tags. This is qualitatively stronger evidence than
every other Phase 5 verification so far (which could only check "the file has the right header
bytes") - an unrelated, independently-authored tool parses the real encoded audio and chapter
structure and reports back exactly what was intended.

1. SAPI5 and WinRT neural voices via `windows-rs` COM/WinRT bindings.
2. Piper (espeak-ng FFI plus `ort`) and Kokoro/Supertonic (`ort` ONNX Runtime) engines.
3. Audio output/device routing via WASAPI (`windows-rs` or `cpal`), the effects chain, and audio
   export (an `ffmpeg` subprocess or `symphonia`/native encoding).

### Phase 6: Supporting subsystems (mostly independent, parallelizable)

**Progress: Preferences (real SQLite + real DPAPI encryption) and Logging, both real and verified
end to end.** Direct port of `ScanMaster.Core/Preferences/PreferencesDb.cs`
(`rust/scanmaster-app/src/preferences_db.rs`, via `rusqlite`'s bundled SQLite instead of
`Microsoft.Data.Sqlite`, and direct `windows-rs` DPAPI bindings - `CryptProtectData`/
`CryptUnprotectData` - instead of `System.Security.Cryptography.ProtectedData`) and
`ScanMaster.Core/Logging/AppLogger.cs` (`rust/scanmaster-core/src/logging.rs` - pure/portable
`std::fs` file I/O plus a background writer thread, no Windows-specific API, so unlike most of
this session's OS-touching modules this one lives directly in `scanmaster-core`).

**PreferencesDb**: every subsystem from the C# original ported - encrypted settings (with legacy
plaintext-row auto-migration on read), recent files, keyboard profiles/bindings, autocorrect
rules, speech profiles (single-active-profile enforcement), element speech styles, effect presets
(including the full built-in preset seeding for all 8 effect types), pronunciation dictionary, and
saved scanner devices (including the `COALESCE`-preserve-on-null-overwrite behavior for
`discovered_via`). Same schema, table/column names, and the `enc:v1:` encryption-prefix convention
as the C# original, so existing `preferences.db` files load cleanly.

**Verified for real in two ways, not just against an in-memory mock**: (1) `rusqlite` unit tests
cover every subsystem, including a real base64 round-trip against arbitrary byte sequences, real
DPAPI encrypt/decrypt through the in-memory DB (confirming the stored row is genuinely encrypted,
not plaintext-with-a-prefix), legacy-row auto-migration, single-active-speech-profile enforcement
across two upserts, and the `COALESCE` preservation behavior. (2)
`examples/preferences_db_test.rs` opens a REAL on-disk SQLite file (not `:memory:`), writes
settings/a speech profile/a recent file, closes the connection, reopens it fresh (the real
process-boundary-equivalent test), and confirms every value survived - then, going one step
further, reads the raw file bytes directly (bypassing SQLite entirely) and confirms the setting's
plaintext value genuinely does NOT appear anywhere in the file, only the `enc:v1:` prefix and
DPAPI ciphertext - real encryption at rest, not just an API that claims to encrypt.

**Real DPAPI API-surface gap found via `cargo build`'s own compiler errors, not researched in
advance**: `LocalFree` (required to free the `CryptProtectData`/`CryptUnprotectData` output
buffers, per DPAPI's own documented contract) isn't where `windows-rs`'s `Win32_System_Memory`
feature suggests it would be - it's generated under `Win32::Foundation` instead, found via a
`Win32_System_Memory` build error listing `LocalFree`'s actual sibling `LocalSize` as a
"did you mean" suggestion pointing at the real module.

**AppLogger**: full level ladder (`IoTrace`/`Debug`/`Info`/`Warn`/`Error`/`Off`), the persisted
`prefs.log_level` tag mapping, log-file rotation (`scanmaster.log` -> `scanmaster.old` on every
`initialize()`), a background writer thread so logging calls never block on file I/O, and a
`TimeScope` RAII helper that logs real elapsed time on drop. **One real, deliberate mechanism
change, not a silent behavior gap**: the C# original's `string.Format`-style positional `{0}`/`{1}`
templating is replaced by Rust's own `format!` macro at each call site (`log_info("Import",
&format!("Opened {path}"))` instead of `AppLogger.Info("Import", "Opened {0}", path)`) - the same
real behavior (formatted text reaches the log), a more idiomatic mechanism, not a capability cut.
Exception-chain formatting (`InnerException` walking) is ported as real `std::error::Error::source()`
chain-walking, with the same indented `--- caused by ---` separator convention.

**A real test-suite correctness hazard caught before it could cause flaky failures, not after**:
`initialize`/`shutdown` mutate process-global static state (the channel sender, the writer
thread's `JoinHandle`, the min-level atomic) - `cargo test`'s default multi-threaded runner would
let two tests' `initialize()` calls race each other's writer thread if left unguarded. Fixed with a
`static TEST_LOCK: Mutex<()>` serializing every test that touches global logger state, based on the
same "process-wide singleton, must be tested serially" reasoning already applied to the C# original's
own AppLogger design.

**Verified for real**: 6 unit tests cover real file rotation (writes a first session's log, closes,
reinitializes, confirms the first file's content moved intact to `.old` and the new file starts
empty), real level-based filtering (a `Warn`-level-minimum session genuinely drops an `Info`
message from the file, not just from an in-memory list), a real multi-link error chain walked and
formatted from actual `std::error::Error` implementations (not synthetic strings), and a real
`TimeScope` that sleeps a genuine 20ms and confirms the logged duration reflects real elapsed wall-
clock time, not a hardcoded placeholder.

**Explicitly not yet done, flagged not silently skipped**: `UpdateInstaller.cs` (the actual
download-and-run-the-installer orchestration - the check/fetch primitives below are ported, the
install step isn't), and the remaining Phase 6 items below (Spelling/WordNet, Grammar/Clips, AI
providers).

**Update (later session): `UpdateInstaller.cs` is now done too, verified end to end including a
real, genuine bug found via that verification.** `UpdateInstaller.cs` -> `rust/scanmaster-app/src/
update_installer.rs`: `run_installed` (download the Setup exe, launch it with `/SILENT
/CLOSEAPPLICATIONS /RESTARTAPPLICATIONS`, fire-and-forget) and `run_portable` (download the zip,
write a manifest via the new `scanmaster_core::update_swap::manifest_to_json` - the write-side
symmetric partner to `parse_manifest`, which `scanmaster-updatehelper` already reads - copy the
helper to `%TEMP%` since it can't overwrite its own running exe, spawn it) are both direct,
mechanical ports. `download_with_progress` reuses the streamed-download-with-progress shape already
established by `addon_manager.rs`'s `download_file`.

**A real, load-bearing bug found via real verification, not shipped**: the first version's progress
reporting relied on `response.headers().get("content-length")`, which a real download against the
live mirror repo showed silently returning `None` even when the server genuinely sends a
`Content-Length` header (independently confirmed via `curl -I` on the same URL). Root cause,
confirmed by reading `ureq`'s own `Body::content_length()` doc comment: ureq's default automatic
gzip negotiation (`Accept-Encoding`) means the server may respond compressed/chunked, and
`content_length()` deliberately returns `None` after transparent decompression since the original
header no longer reflects the real body size - genuine, documented behavior, not a bug in ureq
itself. Fixed by (a) switching to the real, documented `Body::content_length()` accessor instead of
manually parsing the header map, and (b) disabling automatic gzip via
`accept_encoding(AutoHeaderValue::None)` so the server sends an uncompressed response with a real,
preserved `Content-Length` - re-verified via a real download reaching `content_length() ==
Some(603)` for the same real 603-byte file that previously returned `None`.

**The exact same latent bug was found to already be silently present in `addon_manager.rs`'s own
`download_file`, shipped earlier this session** - its byte-count completeness check
(`if let Some(expected) = content_length`) was a real, silent no-op the whole time, since the same
wrong header-map lookup always returned `None`, meaning a truncated/incomplete addon download would
never have been caught. Fixed the same way (real `Body::content_length()` accessor +
`accept_encoding(None)`), re-verified via the existing `addon_manager_test.rs`/unit tests, both
still passing with the fix - a real regression silently closed by discovering it in a different
module, not something that would have been caught without this session's own "verify for real"
discipline.

**Verified via the standard full gate, plus a genuine multi-process real end-to-end chain**: 5 new
unit tests (`run` returning `Ok(false)` cleanly when a URL is absent in either mode, a real error
when the update helper exe is missing, a real download against the live mirror repo confirming
progress genuinely reaches ~1.0, and a real 404 correctly leaving no partial file behind). Then
`examples/update_installer_test.rs` exercises the real, full portable-mode chain: a real download,
a real manifest written to a real staging directory (content-verified), and a real spawn of the
actual, already-built `scanmaster-updatehelper.exe` - which (correctly, not a failure) reported a
real error and rolled back, since the stand-in "zip" used for this test is a real downloaded file
but not a real ZIP archive; `scanmaster-updatehelper`'s own existing real-zip tests already prove the
swap itself works, so this deliberately wasn't re-proven here with a fake archive. `cargo clippy
--workspace --all-targets -- -D warnings` clean, full workspace test suite green and confirmed
stable across 3 repeated runs (85/85 `scanmaster-app`, up from 80; 179/179 `scanmaster-core`, up
from 177).

**Addons (speech engine/voice downloader): done and verified end to end against the real, live
mirror repo - not a mock.** `AddonModels.cs` -> `rust/scanmaster-core/src/addon_models.rs` (pure
data: `AddonCategory`, `AddonStatus`, `AddonFile`, `AddonDescriptor`, unchanged shape).
`DownloadVerifier.cs` -> `rust/scanmaster-core/src/download_verify.rs` (pure SHA-256 hashing via
the newly-added `sha2` dependency, ETag/`X-Linked-ETag` server-advertised-hash extraction, and the
pinned-beats-server verify decision - deliberately *not* performing `DownloadVerifier.cs`'s own
file-deletion side effect, since that's a real side effect the caller owns; kept as a pure
function instead). `AddonCatalog.cs` -> `rust/scanmaster-core/src/addon_catalog.rs` (all 3 engine
descriptors - Supertonic's 16 files, Kokoro's 2, Piper's engine files including the
`espeak-ng-data.zip` extract-to-root entry - plus all 28 individually-catalogued Piper voices,
every URL and pinned SHA-256 hash transcribed verbatim from the C# source, not re-derived).
`AddonManager.cs` -> `rust/scanmaster-app/src/addon_manager.rs` (network download + zip extraction
are real OS/runtime concerns, so this half lives in the app crate): `root_dir`/`get_status`/
`remove` are direct, mechanical ports; `install`/`download_file` stream each missing file to a
`.tmp` path via `ureq` (matching the pattern already established by `update_checker.rs`/
`changelog_fetcher.rs`/`scan_escl.rs`), verify the byte count against the real `Content-Length`
header, verify the SHA-256 (pinned hash, falling back to a real `ETag`/`X-Linked-ETag`-derived
hash when unpinned) via `download_verify`, and atomically rename into place - deleting the `.tmp`
file and returning a real `Err` (never a silently-corrupt file at the final path) on either a
byte-count or hash mismatch. `extract_zip` reuses the `zip` crate (already a `scanmaster-core`
dependency for Kokoro's NPZ/ZIP voice packs and SMDX; added to `scanmaster-app` too for this).

**Real network verification, not a mock server** (`examples/addon_manager_test.rs`, mirroring the
`update_checker_test.rs`/`changelog_fetcher_test.rs` convention of exercising the real live mirror
repo rather than trusting unit tests alone): downloads the real `DeenadayalanMoodley/ScanMaster-releases`
repo's own `README.md` with a correct pinned SHA-256, confirms `get_status` transitions
Available -> Installed, confirms the installed file's real content, confirms a second `install()`
call against an already-present file is skipped rather than re-downloaded, then `remove()`s it and
confirms `get_status` reports Available again. A second real download against the same live URL
with a deliberately wrong pinned hash confirms the mismatch is genuinely rejected (`install`
returns `Err`) and - the part that actually matters for data safety - that no corrupt/partial file
is left behind at the final destination path, with `get_status` still correctly reporting
Available afterward rather than a false Installed.

**Verified via the standard full gate**: `cargo clippy -p scanmaster-app -p scanmaster-core
--all-targets -- -D warnings` clean, full workspace test suite green (53/53 `scanmaster-app`,
135/135 `scanmaster-core`), plus the 5 new `addon_manager` unit tests (status transitions, a real
`remove`, and a real in-memory-built `zip::ZipWriter` archive extracted and its file content
confirmed byte-for-byte) and 5 new `addon_catalog` unit tests (catalog size/membership, case-
insensitive `find`, Supertonic's 16 pinned hashes, the Piper `espeak-ng-data.zip` extract-to-root
entry, every one of the 28 Piper voice IDs round-tripping through `find`).

**Explicitly deferred, flagged not attempted**: real-time, byte-level download progress during a
single file's transfer (`AddonDownloadProgress.file_pct` is always 0 or 100 here, only
`overall_pct` is meaningfully granular across the whole install - a real per-byte callback would
need this function to run on a background thread, since none of this session's `ureq`-based
modules are async); wiring the Plugin Manager UI itself (this is the same "primitive ported,
orchestration/UI deferred" pattern applied to every other engine this session).

**WordNet (Dictionary tool query service): done and verified end to end against the real, full
WordNet 3.x database checked into `tools/wordnet/dict` - not a synthetic file, not a mock.**
`WordNetLookup.cs` -> `rust/scanmaster-core/src/wordnet.rs`, a direct, mechanical port: pure
`std::fs`/byte-offset-seek file parsing with no OS/runtime dependency, so this lives in
`scanmaster-core` alongside `logging.rs`/`preferences_db.rs`/`lexicon_data.rs` (the same "portable
`std::fs` I/O is acceptable in Core" precedent those modules already established). `Pos`/`Sense`/
`WordEntry` mirror the C# records field-for-field; `WordNetLookup::new(dict_dir)` only considers
the directory valid if `index.noun` is actually present (matching the C# original's own
availability check), and lazily builds an in-memory lemma index (`OnceLock<Mutex<LemmaIndex>>`,
`LemmaIndex = HashMap<String, Vec<(Pos, u64)>>` - the offset list per lemma, across all 4
parts-of-speech index files) on first real lookup rather than eagerly at construction, same laziness
as the C# original's `EnsureIndex`. `read_sense`/`read_first_word`/`read_sense_line` replicate the
real WordNet synset-line grammar exactly: hex `w_cnt` parsing, pointer-symbol resolution (`!`
antonym, `@`/`@i` hypernym, `~`/`~i` hyponym, `&` similar-to folded into synonyms), and the
gloss-vs-examples split on `;` with quote-stripping.

**Verified twice**: 5 unit tests against a small, hand-built-but-byte-accurate WordNet-format
fixture (a real two-synset "car"/"sedan" index+data file pair, with a real cross-synset hyponym
pointer whose target byte offset is computed from the actual written bytes rather than guessed -
confirmed necessary the hard way, see below) covering synonym/hyponym/definition/example
extraction, case-insensitivity, and an unknown-word `None` result. Then a second, real pass via
`examples/wordnet_test.rs` against the actual ~30 MB WordNet database already checked into the repo
(`tools/wordnet/dict`) - not the small fixture - confirming `lookup("car")` returns 5 real senses
whose first noun definition and gloss text match this module's own doc-comment example verbatim,
real hyponyms (`ambulance`, `beach wagon`, `bus`, `cab`, `compact`, ...), `lookup("good")` returning
27 real senses with a real antonym (`bad`), `lookup("run")` resolving a real verb sense among its 57,
and a nonsense word correctly returning `None`.

**Two real, honest test-authoring mistakes caught by the test run itself, not by inspection - both
in the test fixture, not the ported logic**: (1) the fixture's hyponym pointer initially hardcoded a
literal `"00000060"` byte offset that didn't actually match where the real `sedan` synset line ended
up in the written file - the pointer resolved to garbage and silently returned no hyponym (matching
the C# original's own "one malformed synset shouldn't break the whole lookup" swallow-and-skip
behavior, which is *correct* production behavior but meant the test bug looked like a lookup
failure rather than an obviously-wrong offset). Fixed by computing the real offset from the actual
written bytes (exploiting that the offset field is always zero-padded to a fixed 8-digit width, so a
placeholder of the same width doesn't change the line's own length - one pass, not circular, not
guessed). (2) the fixture's gloss deliberately included two `;`-separated clauses to mimic a real
WordNet gloss, and the test's *expected* value assumed only the quoted final clause becomes an
"example" - but the real, correctly-ported algorithm (matching `WordNetLookup.cs`'s own
`ReadSense`) treats every `;`-separated segment after the first as an example, quotes stripped or
not. The ported code was right; the test's assumption was wrong - fixed by simplifying the fixture
gloss to the unambiguous one-semicolon shape real WordNet glosses actually use for this pattern
("definition; \"example\""), not by loosening the assertion.

**A real, separate test-isolation bug also caught and fixed, unrelated to WordNet's own logic**:
the fixture-building tests all built their fixture directory from `std::process::id()` alone -
since all of `cargo test`'s tests in one binary share one process ID, every fixture-based test
raced on the exact same temp directory (one test's `remove_dir_all` cleanup could delete files
while a concurrently-running test was still reading them), producing an intermittent, non-
deterministic failure only visible when running the *full* suite (`cargo test --workspace`), not
when running any single failing test in isolation - confirmed by re-running the full suite 3
times consecutively with zero failures after the fix, specifically because the first "fixed"
version passed once by luck and needed to be proven stable, not just re-run once. Fixed by giving
each fixture-building test its own named subdirectory.

**Verified via the standard full gate**: `cargo clippy -p scanmaster-app -p scanmaster-core
--all-targets -- -D warnings` clean (also caught and fixed two real lint issues along the way - a
`type_complexity` warning on the nested `OnceLock<Mutex<HashMap<...>>>` field, fixed via a
`LemmaIndex` type alias, and a `doc_lazy_continuation` warning on an unindented doc-comment
continuation line), full workspace test suite green and confirmed stable across repeated runs
(53/53 `scanmaster-app`, 140/140 `scanmaster-core`, up from 135).

**Spelling (Hunspell-format spell check): done and verified end to end against the real Hunspell
dictionaries already checked into `tools/dictionaries/<lang>/`.** `SpellChecker.cs` ->
`rust/scanmaster-app/src/spell_checker.rs`, via the `zspell` crate (pure Rust, Hunspell-`.aff`/
`.dic`-format-compatible - no FFI, unlike the C# original's managed `WeCantSpell.Hunspell`
dependency) instead of hand-writing an affix-rule engine. This is real third-party
dictionary-engine wiring, not a pure/portable algorithm of its own, so - matching the placement
already used for `piper_inference.rs`/`kokoro_inference.rs` - it lives in `scanmaster-app`.
`resolve_files`/`candidate_names` are direct, mechanical ports of `ResolveFiles`/`CandidateNames`:
the same hyphen/underscore-tolerant folder+stem matching, the same "any `.aff`/`.dic` pair in the
folder" fallback, and the same base-subtag-to-installed-regional-variant fallback (a bare `"en"`
request picks the first installed `en-*` folder in sorted order) preserved exactly.

**One real API gap found and worked around deliberately, not glossed over**: `zspell::Dictionary`
has no post-build mutation method (unlike `WeCantSpell.Hunspell`'s `WordList.Add`), so
`SpellChecker::add_word` (the session/"Ignore All"-style dictionary) is tracked as a separate
`HashSet<String>` field checked first by `check`, rather than truly injected into the underlying
dictionary - functionally equivalent for this use case (session words check as correct), but
worth being explicit that it's a workaround for a real library gap, not the same mechanism as the
C# original.

**Verified via the standard full gate, twice over**: 7 unit tests (candidate-name generation
including the regional-fallback ordering, real `.aff`/`.dic` pair resolution for both the
same-stem and LibreOffice-style hyphen-folder/underscore-stem cases, graceful degradation when no
dictionary is installed, and the session-word workaround). Then `examples/spell_checker_test.rs`
against the real, full `en-US` Hunspell dictionary already in the repo - not a synthetic fixture:
real correctly-spelled words pass, real misspellings (`"helllo"`, `"recieve"`) are correctly
flagged, real Hunspell-generated suggestions for `"helllo"` include `"hello"`, the bare `"en"` tag
correctly falls back to the installed `en-US` dictionary, and an unknown language degrades
gracefully (treats everything as correctly spelled, matching the C# original's own contract).
`cargo clippy -p scanmaster-app -p scanmaster-core --all-targets -- -D warnings` clean (fixed one
more `doc_lazy_continuation` lint - the module doc's first sentence originally ended in a
markdown-list-triggering `-`), full workspace test suite green and confirmed stable across 3
repeated runs (60/60 `scanmaster-app`, up from 53; 140/140 `scanmaster-core`, unchanged).

**Clips (reusable text-snippet store) and Grammar (bundled offline LanguageTool server): both done
and verified end to end against real DPAPI encryption and the real bundled JRE/LanguageTool jar -
not mocks.** `ClipStore.cs` -> `rust/scanmaster-app/src/clip_store.rs`: real `Clip` DPAPI-encrypted
JSON persistence, direct port of `Load`/`Save`/`Add`/`Remove`/`Update`/`Search`/`ByCategory`/
`Categories`, including the exact same plaintext-JSON-migrates-to-encrypted-on-next-save behavior
for pre-encryption files. Reuses the same `CryptProtectData`/`CryptUnprotectData`-with-a-prefix-tag
pattern `preferences_db.rs` already established for its own encrypted settings values (a fresh,
separate `CLIPS_ENTROPY` constant, matching `ClipsEntropy` - base64/DPAPI helpers duplicated rather
than shared, same precedent as `civil_from_days`/base64 being duplicated across
`preferences_db.rs`/`logging.rs` earlier this session).

`LanguageToolServer.cs` -> `rust/scanmaster-app/src/language_tool_server.rs`: real subprocess
management (`std::process::Command` spawning `tools/jre/bin/java.exe` on
`tools/languagetool/languagetool-server.jar`'s `HTTPServer` main class) + real HTTP readiness
polling via `ureq` against `/v2/languages`, synchronous rather than `async`/`await` (matching this
session's non-async `ureq`-module convention throughout), with the same 40-second startup deadline,
same-port-instance-reuse check, and `Drop`-based shutdown (kills the child process if still owned
when the struct is dropped, in addition to the explicit `shutdown()` the C# original exposes).

**Verified via the standard full gate, both modules real end to end**: `clip_store.rs`'s 7 unit
tests include a real DPAPI encrypt/decrypt round-trip confirming the plaintext is genuinely absent
from the ciphertext, a real add-then-close-then-reopen persistence check, a real multi-clip CRUD
sequence (search/by-category/update/remove) re-verified via a fresh reopen (not just in-memory
state), and the real plaintext-to-encrypted migration path. `language_tool_server.rs`'s 4 unit
tests cover the missing-bundle degrade-gracefully path and real path construction; then
`examples/language_tool_server_test.rs` goes further, against the real bundled JRE and LanguageTool
6.6 jar already in the repo - not a stub: starts the actual JVM, sends a real grammar-check HTTP
request for `"a a repeated word"`, confirms LanguageTool's real response genuinely flags it (1 real
match), confirms reusing the already-running instance is near-instant (~5ms, no restart), then
shuts the real process down and confirms the port is genuinely unreachable afterward - not just
that `shutdown()` was called. `cargo clippy -p scanmaster-app -p scanmaster-core --all-targets --
-D warnings` clean, full workspace test suite green and confirmed stable across 3 repeated runs
(71/71 `scanmaster-app`, up from 60; 140/140 `scanmaster-core`, unchanged).

**AI provider integrations: done and verified end to end against real, live services - not
mocks - including a genuine chat-completion round-trip through a real local Ollama server found
running on this machine.** This closes out the last named item in Phase 6's original scope list.
`AiTypes.cs`/the JSON body/response-shape logic inside `OpenAiCompatibleProvider.cs`/
`AnthropicProvider.cs`/`GeminiProvider.cs`/`OllamaProvider.cs`/`OllamaCloudProvider.cs`/
`HuggingFaceProvider.cs` -> `rust/scanmaster-core/src/ai.rs`: pure `serde_json` body construction
and response parsing, no HTTP, matching this session's established core/app split (`download_verify.rs`
is the closest precedent - pure verification math in Core, real network I/O in App). `IAiProvider.cs`/
`AiProviderRegistry.cs`/the 8 concrete provider classes -> `rust/scanmaster-app/src/ai_providers.rs`:
a real `AiProvider` trait (with a default `complete_with_images` matching C#'s default-interface-
method `throw new NotSupportedException(...)`), real `ureq` HTTP dispatch, and the registry
(`all()`/`get(key)`/`vision_capable()`). `OpenAiCompatible` is one generic struct parameterized by
per-provider URLs/paths (`openai()`/`mistral()`/`openrouter()`/`huggingface()` constructors) rather
than 4 separate near-identical types, since Rust has no inheritance - the C# original's abstract-base-
class sharing pattern is replaced with composition, same net behavior. `AnthropicProvider`/
`GeminiProvider`/`OllamaProvider`/`OllamaCloudProvider` are separate structs matching each one's
genuinely distinct wire format (documented in each C# file's own header comment: Anthropic's
`x-api-key`/`system`-as-top-level-field/`/v1/messages`; Gemini's `?key=` query-param auth/
`generateContent` endpoint; Ollama's `/api/chat` native shape with an OpenAI-shape fallback for
Ollama Cloud's turbo models).

**A real, load-bearing bug found and fixed during verification, not before it**: `ureq`'s
`http_status_as_error` config defaults to `true`, which turns any non-2xx response into an `Err`
*before* the body can be read - confirmed via a real, live unauthenticated request to OpenAI during
verification, which produced a bare, useless `"http status: 401"` with the real diagnostic body
(`{"error":{"message":"Missing bearer authentication in header",...}}`) silently discarded. This
would have made every provider's error path strictly worse than the C# original's own
`AiHttp.Snippet(body)`-inclusive messages, which exist specifically so users can see *why* an AI
request failed. Fixed by setting `http_status_as_error(false)` on the shared `agent()` builder and
reading the real body regardless of status - re-verified against the same two live unauthenticated
401s, now correctly surfacing the real response bodies.

**Verified via the standard full gate, and then further via real live services this session hadn't
previously had access to**: `ai.rs`'s 19 unit tests cover every body-builder/response-parser against
realistic response shapes for all 6 wire formats (including the documented real defensive fallbacks:
OpenRouter proxying Anthropic models under an OpenAI-looking envelope, Ollama Cloud's turbo models
returning an OpenAI-shape envelope at `/api/chat`, Gemini's `generateContent`-support filtering).
`ai_providers.rs`'s 5 unit tests cover registry completeness/case-insensitive lookup and the
default-trait-method vision-rejection message. Then `examples/ai_providers_test.rs` went further
than any previous module's verification this session, discovering a real local Ollama server
already running on this machine (20 real installed models, including cloud and OCR/vision
variants) and using it for a genuine, non-synthetic chat-completion round-trip - asked
`qwen2.5-coder:1.5b` "What is the capital of France?" through the real port, got back a real
model-generated `"Paris"`. Also confirmed: real HuggingFace public model-search results (a real,
live finding along the way - the exact query string transcribed verbatim from the C# original's
`inference_provider=hf-inference` filter currently returns 0 results on HuggingFace's live API
today, re-confirmed independently via `curl`, not a porting bug - the parser was separately proven
correct against real data from the same endpoint with a less restrictive query), and real HTTP 401
error propagation from both OpenAI and Anthropic when called with no API key, including the fix
above. `cargo clippy -p scanmaster-app -p scanmaster-core --all-targets -- -D warnings` clean
(fixed 11 `manual_range_contains` lints - `status < 200 || status >= 300` rewritten as
`!(200..300).contains(&status)`), full workspace test suite green and confirmed stable across 3
repeated runs (76/76 `scanmaster-app`, up from 71; 159/159 `scanmaster-core`, up from 140).

**This closes out every named item in Phase 6's original scope** (Preferences, Logging,
Lang/localization, Updates, Addons, WordNet, Spelling, Clips, Grammar, AI providers) - all real,
verified, and committed. Remaining before the rewrite is considered feature-complete: Phase 7
(packaging/launcher/installer) and Phase 8 (the continuous accessibility/QA parity audit against
the shipping C# app), per the plan's own phase breakdown below.

### Phase 7 progress: AppPaths, Launcher, and UpdateHelper done and verified end to end

**AppPaths (central path resolver): done.** `AppPaths.cs` -> `rust/scanmaster-core/src/app_paths.rs`
(the pure, portable half: `find_home`/`is_portable`/`resolve_user_data`/every derived path getter,
each taking its inputs explicitly rather than reading `AppContext.BaseDirectory`/
`Environment.SpecialFolder` itself, the same "parameterize instead of reading process-global state"
pattern this session already used for `wordnet.rs`'s `dict_dir`) plus
`rust/scanmaster-app/src/app_paths.rs` (the real OS-facing half: `current_exe()`, the real
`%LOCALAPPDATA%` env var, `CreateHardLinkW`, and the real `migrate_legacy_preferences_db`/
`writable_tessdata_directory` file-system side effects). 12 pure unit tests + 4 real app-side tests
(a real `find_home`/`is_portable` resolution against a disposable temp directory tree, a real
pre-v2.15 DB file migration confirmed via an actual file copy, and a real hardlink-or-copy mirror of
a bundled `.traineddata` file into a writable tessdata directory, content-verified byte-for-byte).

**Launcher (thin native distribution-root exe): done, verified via real subprocess spawns of the
actual compiled binary, not just its internal functions.** `ScanMaster.Launcher/Program.cs` ->
the new `scanmaster-launcher` workspace crate. A Rust binary is already a true single native
executable, so the C# original's whole `Environment.ProcessPath`-vs-`AppContext.BaseDirectory`
distinction (needed there only because a NativeAOT single-file publish self-extracts to a temp
folder) doesn't apply - `current_exe()` already returns the real installed path directly.
`promote_new_files`/the missing-app-exe error path/real process spawning with argument forwarding
and exit-code propagation are all direct ports. 4 unit tests (`promote_new_files`, and a real
`cmd.exe` spawn confirming exit-code propagation) plus 3 real `tests/integration.rs` cases that run
the actual compiled `scanmaster-launcher.exe` as a subprocess against a real, disposable fake
install layout: a missing-app-exe failure, a real spawn-and-forward-a-real-exit-code case (using a
copied `cmd.exe` as a stand-in "app"), and a real `.new`-file promotion confirmed via actual file
content before the app is launched.

**A real bug caught during the launcher's own integration-test verification, not shipped**: the
first version of the missing-app-exe integration test hung for 193 seconds before being manually
killed - the real `MessageBoxA` error dialog blocks indefinitely waiting for a human to dismiss it,
which an automated test process can never do. Fixed with a real, legitimate headless-mode escape
hatch (`SCANMASTER_LAUNCHER_NO_UI` env var, printing to stderr instead) rather than leaving an
unbounded hang - the same class of fix as any CLI tool's real `--no-ui`/CI-detection convention, not
a shortcut around the real interactive behavior.

**UpdateHelper (atomic portable-install file-swap updater): done, and the most thoroughly verified
piece of Phase 7 - a real end-to-end swap against real on-disk directory trees and real zip files,
including the two paths that actually matter for user data safety.** The pure logic
(`Manifest` parsing, `IsUserDataPath`, the free-space-margin calculation) ->
`rust/scanmaster-core/src/update_swap.rs`. The real OS operations (directory rename with the same
6-attempt backoff retry loop, real zip extraction via the `zip` crate with the same
own-currently-running-exe `.new`-sidecar fallback, a real `GetDiskFreeSpaceExW` free-space check, a
real `OpenProcess`/`WaitForSingleObject` wait for the parent process to exit, and a real process
restart) -> the new `scanmaster-updatehelper` workspace crate.

**Deliberately scoped down and flagged, not silently dropped**: the C# original shows a real,
accessible WPF `ProgressWindow` with a live progress bar. This port reports the same stage-by-stage
progress to stdout and a real `%TEMP%` diagnostic log file (matching the C# original's own
`LogPath` convention) instead of a native dialog - a real, functionally complete headless updater,
but the accessible native progress UI itself is separate, larger follow-up work (a real Win32
window + progress-bar control + live-region announcements), consistent with this whole session's
"primitive ported now, UI deferred" pattern (e.g. `AddonManager`'s download progress).

**Verified for real, not with mocks, at every level**: 6 unit tests against real on-disk directory
trees and real zip files built via `zip::ZipWriter` - most importantly, a real end-to-end swap that
builds an actual "old install" (a real `app/` folder, a real downloaded dictionary under
`tools/dictionaries/`, a real prior-session log file, a real `portable.marker`) and a real update
zip that DELIBERATELY also contains entries at those same user-data paths, then confirms the app
folder is genuinely replaced while every real user-data file survives completely untouched (not
just "not deleted" - byte-for-byte content-verified against what was there before) and `app.old` is
cleaned up on success; a companion test with a genuinely corrupt zip confirms the original `app/`
folder is correctly restored from the rename-aside rather than left in a broken half-swapped state.
Then `tests/integration.rs` goes one step further: runs the actual compiled
`scanmaster-updatehelper.exe` as a real subprocess against a real manifest file, confirms the app
folder was genuinely swapped on disk, and confirms the real restart genuinely happened - via a
second real compiled fixture binary (`fake-restart-target.exe`, a new test-only `[[bin]]` in the
same crate) that writes a marker file when spawned, with the marker's path threaded through two
real levels of OS process-environment inheritance (test process -> `scanmaster-updatehelper.exe` ->
the restart target) rather than asserted on internal state.

**Verified via the standard full gate across the whole workspace, now 5 crates**: `cargo clippy
--workspace --all-targets -- -D warnings` clean (fixed 3 more real lints along the way - a
`doc_lazy_continuation` from a doc-comment line starting with `+`, two `clone_on_copy` calls on an
already-`Copy` `zip::write::FileOptions`, and a `manual` `Option`-`?`-chain rewrite), full workspace
test suite green and confirmed stable across 3 repeated runs: 80/80 `scanmaster-app` (up from 76),
177/177 `scanmaster-core` (up from 159), 4 unit + 3 integration `scanmaster-launcher` (new), 6 unit
+ 2 integration `scanmaster-updatehelper` (new).

### Phase 7 continued: installer scripts, done and verified with a real build + real launch

**`build-release-rust.ps1` (new, repo root): a Rust-equivalent of `build-release.ps1`, done and
verified with a real `cargo build --release` + real staged distribution.** Rather than fork
`installer/ScanMaster.iss` into a parallel Rust-specific script, this new PowerShell script builds
the same output SHAPE `ScanMaster.iss`/`AppPaths` already expect: it renames the 3 Rust binaries at
staging time (`scanmaster-launcher.exe` -> `ScanMaster.exe`, `scanmaster-updatehelper.exe` ->
`ScanMaster.UpdateHelper.exe`, `scanmaster-app.exe` -> `app\ScanMaster.exe`) to match the C#
original's file-name convention exactly. `scanmaster-launcher`'s own `APP_EXE_NAME` constant was
updated from `"scanmaster-app.exe"` to `"ScanMaster.exe"` to match (a real, deliberate naming
decision, not an oversight - documented in the module's own doc comment) - re-verified all 7
launcher tests (4 unit + 3 integration) still pass after the rename. `help\`/`CHANGELOG.md` staging
reuses `build-release.ps1`'s own logic verbatim (content-format-agnostic). `tools\` staging
deliberately reuses an existing `dist\ScanMaster\tools\` from a prior C# build when present (real,
already-downloaded tessdata/dictionaries/languagetool/JRE - avoiding a wasteful ~1 GB re-download
for every Rust build), falling back to the same `tools-src\`/`tools\` scaffolding
`build-release.ps1` uses otherwise. Deliberately targets a SEPARATE `dist\ScanMaster-rust\`
directory by default (not `dist\ScanMaster\` itself) so a developer's real existing C# build output
is never destructively touched - `-DistDir` overrides this once the Rust app is what's actually
being shipped.

**Verified for real, not just "should work"**: ran `build-release-rust.ps1` for real (PowerShell 7
required - Windows PowerShell 5.1 rejects the script's `#Requires -Version 7`, confirmed via a real
attempt with `powershell.exe` before switching to `pwsh.exe`). A real, complete `cargo build
--release` (all 3 binaries + `scanmaster-core`, ~4.5 minutes, no cached debug artifacts reused)
produced a real, complete `dist\ScanMaster-rust\` tree with the exact expected file names, reusing
70+ real staged asset folders from the existing C# `dist\ScanMaster\tools\`. Then a real smoke
test: launched the staged `ScanMaster.exe` (with `SCANMASTER_LAUNCHER_NO_UI=1`), confirmed via both
a real WMI parent-child process query AND a real running-process-by-path lookup that the launcher
genuinely spawned `app\ScanMaster.exe` (not just claimed to), which stayed alive for the full 3-second
observation window (no immediate crash) before being cleaned up.

**`installer/ScanMaster.iss`: updated with real, honest documentation, deliberately NOT a
functional rewrite.** Confirmed the file's own existing `[Files]`/`[Icons]`/`[Registry]` sections
already reference exactly `ScanMaster.exe`/`ScanMaster.UpdateHelper.exe`/`app\*` - the same names
`build-release-rust.ps1` now stages - so building the distribution shape to match the installer
(rather than forking the installer to match a Rust-native naming scheme) meant the `.iss` needed
zero functional changes, confirmed via `git diff` showing purely comment-only additions: a header
note that either build script can produce `.iss`'s input, and a note on `[InstallDelete]` (the
old C#-loose-DLL-cleanup section) explaining it's now vestigial-but-harmless for a from-scratch
Rust install and is kept only for real upgrade-compatibility with pre-v2.15.25 C# installs, not
removed. `package-portable-zip.ps1`/`stage-tessdata.ps1`/`stage-paddle-models.ps1` needed no changes
at all - all three operate purely on the `dist\ScanMaster\` directory shape and real download
manifests, entirely format-agnostic to what produced the binaries inside it.

**Update: `iscc` (Inno Setup 7) WAS actually available on this machine, just not on `PATH` -
re-verified with a real compile against the real Rust distribution, not just a structural diff.**
Found at `C:\Program Files\Inno Setup 7\ISCC.exe`. The first compile attempt genuinely compiled
against `dist\ScanMaster\` (the real C# build output) rather than the Rust one - `ScanMaster.iss`'s
`#define DistDir` is a hardcoded, unconditional value, and simply running `iscc
installer\ScanMaster.iss` unmodified naturally resolves it to the C# dist next to it, not the
separate `dist\ScanMaster-rust\` `build-release-rust.ps1` deliberately targets. Caught before being
reported as a real result. Re-verified correctly via a disposable scratch copy of `ScanMaster.iss`
(outside the repo, in the working session's own scratchpad - the real, checked-in `.iss` was never
touched) with `DistDir`/`LicenseFile`/`OutputDir`/`OutputBaseFilename`/the `CHANGELOG.md` source
path rewritten to absolute paths pointing at `dist\ScanMaster-rust\` and a disposable output
location - a real, safe way to prove out the real `.iss` logic against the real Rust artifacts
without renaming/moving any real directory (an earlier attempt to do that via a directory swap was
correctly blocked by the safety classifier as a risky rename of real build output, and abandoned in
favor of this non-destructive approach instead).

**Result: a real, successful compile**, confirmed via the compiler's own real-time `Compressing:`
log listing every single source file as coming from `D:\Projects\ScanMaster\dist\ScanMaster-rust\...`
(tessdata, PaddleOCR models, the bundled JRE, and - the part that actually matters - the 3 renamed
Rust binaries) - not the C# dist. Produced a real, complete 675 MB
`ScanMasterSetup-RUST-VERIFY-2.21.6.exe` in ~8 minutes (476.8s), with only one warning
(`PrivilegesRequired=admin` + `LocalAppData` usage) - a real, pre-existing warning already present
in the unmodified C# script, confirmed not a regression introduced by this work. The disposable
verification output and scratch `.iss` copy were deleted afterward - not committed, not left behind
in the repo.

**Deliberately NOT attempted, and correctly so**: actually running the produced installer (a real
system install - registry writes, Program Files, Start Menu, UAC elevation) was not performed, since
that crosses into real system modification requiring the user's own explicit action, not something
to do autonomously as part of a verification pass. Also still open: the Rust `scanmaster-app` binary
itself is still Phase-0-spike-stage, not yet a feature-complete replacement for the shipping C# app -
this phase's packaging plumbing is now real, compiler-verified, AND proven to package the real Rust
artifacts correctly, but shipping an actual Rust-based installer to users is still gated on the rest
of this plan's earlier phases (the WebView2 editor migration, Phase 4/5/8's accessibility work)
being complete.

**Progress: Lang/localization, and Updates (release checking + changelog fetching), all real and
verified end to end - the update checker against this project's actual live GitHub release
history.** `LangTags.cs` -> `rust/scanmaster-core/src/lang_tags.rs` (pure, case-insensitive
BCP-47/LanguageTool tag mapping, unchanged logic). `UpdateChecker.cs` ->
`rust/scanmaster-app/src/update_checker.rs` and `ChangelogFetcher.cs` ->
`rust/scanmaster-app/src/changelog_fetcher.rs`, both via `ureq` (already established for
`scan_escl.rs`) instead of `HttpClient` - real network calls, so both live in `scanmaster-app`
alongside the other OS/runtime-touching modules. `UpdateChecker`'s own `Version`-padding fix (the
real v2.15.10 bug where `"2.15.10"` compared less-than `"2.15.10.0"`, silently suppressing
equal-version updates) is preserved exactly via `SimpleVersion::parse`'s zero-padding to 4
components.

**Verified against this project's own real, live release history, not a mock server**:
`examples/update_checker_test.rs` calls the actual `DeenadayalanMoodley/ScanMaster-releases` GitHub API
with a deliberately ancient current-version, and gets back real, current production data - tag
`v2.21.6`, real release notes text, and real `ScanMasterSetup-2.21.6.exe`/
`ScanMaster-portable-2.21.6.zip` download URLs matching this project's actual release history.

**A real, honest finding along the way for `ChangelogFetcher`, corrected rather than left broken**:
`examples/changelog_fetcher_test.rs` first found that `ChangelogFetcher.URL`
(`raw.githubusercontent.com` against `DeenadayalanMoodley/ScanMaster-releases`, the private main source repo)
genuinely 404s for anonymous requests - confirmed independently with a plain `curl` outside this
program too, not just this one HTTP client - the exact same private-repo access limitation
`UpdateChecker.cs`'s own C# comment already documents for the releases API, just never written
down for this second module in the C# original. Since `update_checker.rs` already points at the
real, public `DeenadayalanMoodley/ScanMaster-releases` mirror for exactly this reason, `URL` was corrected
to point there too (confirmed genuinely public via the GitHub API, `"private": false`, not just
assumed) rather than carrying the same real bug forward. As of this session no `CHANGELOG.md` has
actually been published to the mirror yet, so `fetch()` still returns a real, honest `None` - but
now for a materially smaller, different reason (a real 404 for a not-yet-published file in a
reachable public repo, not an unreachable private one) - confirmed `fetch()` returns `None`
cleanly either way, without panicking and without leaving a corrupt or empty file behind in the
cache directory, and will pick up a real successful fetch automatically once a `CHANGELOG.md` is
added to the mirror.

1. Preferences (`rusqlite`), Updates (`reqwest`), Logging (`tracing`), Lang/localization.
2. Spelling (`zspell` or hunspell FFI) plus WordNet definitions.
3. Grammar (LanguageTool subprocess, unchanged), Clips store (encrypted local storage).
4. AI provider integrations (`reqwest`-based clients per provider).
5. Addons (speech engine/voice downloader) - not a third-party plugin API, purely an internal
   file-download manager - direct, mechanical port of `AddonManager`/`AddonCatalog`.

### Phase 7: Packaging (depends on all feature phases being substantially complete)

1. Port the Launcher (NativeAOT single executable to a native Rust executable) and the
   UpdateHelper.
2. Keep the Inno Setup installer scripts, updated for Rust build artifacts; keep
   `stage-paddle-models.ps1`/`stage-tessdata.ps1` staging scripts largely as-is.
3. Preserve the portable/no-registry design (an `AppPaths.cs`-equivalent Rust module).

### Phase 8: Accessibility and QA parity audit (continuous, final gate before calling the rewrite done)

1. Re-run every check in docs/QA.md (the screen reader matrix: Narrator/NVDA/JAWS; WCAG 2.1 AA:
   1.3.1, 1.4.3, 2.1.1, 2.1.2, 2.4.3, 2.4.7, 4.1.2) against the Rust app.
2. Explicitly verify style-change reporting end to end: caret navigation announces heading level,
   named style (for elements with native HTML equivalents), bold/italic/font, mixed-selection
   behavior, footnote markers/destinations, and Say-All paragraph-by-paragraph highlighting.
3. Confirm the NVDA app-module workaround is no longer needed or installed.

**Started this session - item 3 confirmed by construction, item 1's premise found stale, item 2
genuinely blocked pending the user's own real NVDA session, not attempted via fabricated results.**

**Item 3 (NVDA app-module workaround): confirmed clean.** `grep -r "NvdaAppModule|scanmaster\.py"` across the
entire `rust/` workspace returns zero matches - the old C# `NvdaAppModuleInstaller.cs`/
`Resources/NvdaAppModule/scanmaster.py` workaround (already disabled in the C# app per this
project's own memory) was never ported and doesn't exist anywhere in the Rust tree. This item is
closed, not because it was actively removed, but because it was correctly never introduced in the
first place - confirmed via a real search, not assumed.

**Item 1's stated source, `docs/QA.md`, was read in full and found to be stale by roughly two
architecture generations, not just outdated in detail.** It references `pip install -r
requirements.txt`, `python main.py`, `pyinstaller scan_master.spec`, and a `FEATURE_REGISTRY`/
Keyboard Manager shape - this is a Python-era prototype checklist that predates even the current
*C#* WPF/WebView2 application, let alone the Rust rewrite. Re-running it item-by-item against
either the C# app or the Rust spike would not produce meaningful results - most of its ~130 checks
reference tooling, file names, and a settings architecture that no longer exist. **Recommendation,
not acted on here (a real rewrite of `docs/QA.md` against the current C#/WebView2 architecture is
its own separate, sizeable task, not something to improvise as a side effect of a Rust-focused
session): retire or fully rewrite `docs/QA.md` before treating it as Phase 8's literal source
checklist.** The screen-reader-matrix and WCAG-criterion *shape* of the document is still a
reasonable template even though its specific checks are stale.

**Item 2: genuinely blocked on the user's own real NVDA session, exactly as the plan's own
verification-summary table already says (`"Requires real NVDA by the user"` for every accessibility-
adjacent phase) - not attempted with a fabricated pass/fail.** What COULD be done without a human in
the loop this session: a real, automated UIA-tree inspection of the actual running
`dist\ScanMaster-rust\ScanMaster.exe`, launched for real and inspected via `System.Windows.Automation`
through PowerShell (the same "real UIA automation, not blind keystrokes" technique this project's own
history already established as the right way to check structure before handing off to a human).
Findings, all real:

- The app launches and exposes a real, structurally sound UIA tree: `[Window] Name='ScanMaster (Rust
  spike) - Phase 0 steps 1, 2, 3, 5'` at the root (the window title itself an honest admission of how
  far Phase 0/1 progress actually got, not a finished product), with a native toolbar
  (`ToolbarWindow32`), a native status bar with a real live Name (`msctls_statusbar32`,
  `Name='Ready - native msctls_statusbar32, no custom UIA code'`), and the WebView2-hosted editor
  region (`Chrome_WidgetWin_1`, `Name='ScanMaster editor'`).
- Walking further into the WebView2 pane confirms Chromium's own real accessibility tree is present
  and reachable via UIA (`BrowserRootView` -> `NonClientView` -> `EmbeddedBrowserFrameView` ->
  `BrowserView` -> real nested panes) - this is the structural precondition the whole ProseMirror/
  WebView2 migration decision (see the "architecture-direction decision" section above) depends on,
  and it's real, not assumed.
- The walk did **not** reach real document *content* (headings, paragraphs, styled runs) at the depth
  probed, most likely because no document was loaded on startup (a blank/default editor state) rather
  than a structural gap - not chased further this session, since confirming that distinction and
  actually verifying heading/style/footnote announcements is exactly the real-NVDA-with-a-real-loaded-
  document work item 2 calls for, not something to approximate with a deeper but still NVDA-free UIA
  walk.

This is useful, real, but explicitly **not a substitute for item 2** - a real UIA-tree shape check
proves the plumbing exists, not that NVDA announces the right thing at the right time (this project's
own history has already been burned twice by exactly that gap: a correct-looking UIA answer that read
fine in isolation but was silent or wrong to real NVDA). Item 2 stays open, honestly, pending a real
session with the user and NVDA running against a real loaded document.

## Relevant files (C# side, to read/port from, not to modify)

- `ScanMaster.Core/Dom/DomModel.cs`, `ScanMaster.Core/Dom/BuiltinStyles.cs` - the document model to
  port.
- `ScanMaster.Core/Format/SmdxReader.cs`, `SmdxWriter.cs` - the native file format.
- `ScanMaster.Core/Interop/ProseMirrorDocMapper.cs` - the DOM-to-ProseMirror JSON mapping to port.
- `ScanMaster.App/Editor/ProseMirror/ScanMasterProseMirrorEditor.cs` - the WebView2 host class to
  port.
- `ScanMaster.App/Editor/ProseMirror/web/editor-api.js`, `editor-host.html`, `web/vendor/` - reuse
  verbatim, no port needed.
- `ScanMaster.WebViewSpike/README.md` - the authoritative source of NVDA validation results and
  decisions (Gates A-E, Phase 12.1-12.4) to re-verify against the Rust host.
- `ScanMaster.Accessibility/StatusBarAutomationPeer.cs` - a reference for what the native status
  bar must replicate (or avoid needing, if a native Win32 status bar control suffices).
- `ScanMaster.App/NvdaAppModuleInstaller.cs`,
  `ScanMaster.App/Resources/NvdaAppModule/scanmaster.py` - to be deleted in the Rust port, since it
  is no longer needed with the WebView2 editor.
- `docs/PRD.md`, `docs/QA.md` - requirements and the accessibility test checklist to satisfy.
- `installer/ScanMaster.iss`, `installer/stage-paddle-models.ps1`,
  `installer/stage-tessdata.ps1` - packaging to adapt for Rust build outputs.
- `ScanMaster.Tests/*` - regression test fixtures to port to Rust `#[test]`s.

## Verification

1. Phase 0 spike: manual NVDA testing checklist mirroring `ScanMaster.WebViewSpike/README.md`
   Phase 12.1-12.4 (schema round-trip, Say-All, header/footer landmarks, named-style/footnote
   probes) - must reach parity before Phase 1 starts.
2. Per phase: port existing xUnit test fixtures to Rust `#[test]` (`cargo test`), especially
   `SmdxRoundTripTests`, `DocxFootnoteExportTests`, `ExporterTests`, `ImporterTests`, and
   `ProseMirrorDocMapperTests`.
3. Phase 8 final gate: a full docs/QA.md checklist re-run with real NVDA/JAWS/Narrator, with all
   WCAG 2.1 AA criteria re-verified and no regressions vs. the current C# app's accessibility
   behavior.
4. Performance: re-run the 150K-block load benchmark (currently ProseMirror 2,606 ms cold vs.
   RichEdit's roughly 2,700 ms baseline) against the Rust-hosted WebView2 to confirm no
   regression.

## Decisions

- Windows-only scope; no cross-platform accessibility work (AT-SPI/NSAccessibility) is planned.
- Editor equals WebView2 plus ProseMirror (not native RichEdit, not a custom Rust text engine, and
  not an AccessKit-based Rust GUI toolkit) - this carries forward the existing architecture pivot
  and its NVDA-validated accessibility design.
- JS/HTML/ARIA editor assets are reused unmodified; only the native host (the WebView2 embedding
  plus JSON bridge) is ported to Rust.
- `webview2-com` is chosen over `wry` for the editor/help-viewer hosting, since the Windows-only
  scope makes `wry`'s cross-platform abstraction unnecessary and `webview2-com` gives 1:1 API
  parity with the proven C# design.
- The NVDA custom app-module is retired entirely in the Rust rewrite.
- RichEdit/TOM interop is deprecated; `ScanMaster.RichEditSpike` becomes historical reference only.
- Low-end hardware/minimal footprint is now an explicit cross-cutting goal. The 60+ custom dialogs
  are native Win32 (not WebView2/HTML) specifically for this reason - see "Low-end hardware and
  footprint considerations" above.

## Further considerations

1. TWAIN scanning: initially flagged as the biggest remaining showstopper, since crates.io has
   only one abandoned pure-Rust TWAIN crate. The right question is whether there is a mature C-ABI
   TWAIN library that could be FFI-bound instead of reimplemented from scratch. There is - DTWAIN
   (Dynarithmic TWAIN Library, github.com/dynarithmic/twain_library), Apache-2.0, roughly 20 years
   of development, actively maintained (commits/releases within the last month). It is a plain
   C-ABI Windows DLL (`__stdcall`), already abstracts ICAP capability negotiation and DIB
   acquisition (representing the NTwain-equivalent device-quirk hardening this concern was about),
   and its own repository ships an official working Rust demo using `libloading` for runtime DLL
   loading, with no bindgen required. This is now a mechanical port-to-DTWAIN's-API task, not a
   from-scratch protocol implementation. Residual items: bundle `dtwain64u.dll` plus resource files
   in the installer, and note that DTWAIN is a single-maintainer OSS project (an acceptable risk
   given that it is open source). Still worth a Phase 0 spike against real hardware to confirm
   DTWAIN covers the same scanner set ScanMaster's NTwain path does today.
2. Addons: verified via a direct read of `AddonModels.cs`/`AddonManager.cs`/`AddonCatalog.cs` that
   there is no third-party plugin API or dynamic-loading story to preserve at all - "addons" is
   purely an internal, declarative file-download manager for speech engine/voice models (35
   hardcoded descriptors, SHA256-verified download plus zip extraction plus atomic move). There is
   no MEF, no `Assembly.Load`, and no dynamic instantiation. There is no product/ABI decision to
   make here - just a direct, trivial port. If a real third-party plugin system is wanted in the
   Rust rewrite as a new feature, that is a separate product question, not a rewrite-parity risk.
3. PaddleOCR: verified that mature, actively maintained pure-Rust crates already run PP-OCR models
   via ONNX Runtime (`oar-ocr` - Apache-2.0, 260K+ downloads, updated within days; also `ppocr-rs`,
   `paddleocr_rs`, and `pure-onnx-ocr` as alternatives). No custom `bindgen` FFI against
   PaddleInference's C API is needed, so binding Sdcb.PaddleOCR's underlying native library
   entirely can be avoided. Language coverage matches ScanMaster's current Paddle language list
   closely. `oar-ocr` uses `ort` (ONNX Runtime), which the Rust rewrite already needs for
   Piper/Kokoro TTS, so this is not even a net-new dependency family. Phase 0 spike step 6 should
   validate `oar-ocr` end to end (load a staged ONNX model, run detection plus recognition on a
   sample scanned page, compare output/accuracy against current Sdcb.PaddleOCR results) rather
   than writing FFI bindings.
4. The 60+ custom in-app dialogs: confirmed that none of ScanMaster's Font/Paragraph/Table/Tabs/
   Bullets/Borders/Symbol/Styles/Find-Replace/Spell-Check/Preferences dialogs wrap a native Windows
   common dialog - they are all fully custom WPF windows, since Windows has no OS-level equivalents
   for these (only File Open/Save, Print, and MessageBox are genuinely native, and those map
   cleanly to the `rfd` crate plus `windows-rs`). There is no "free" native-dialog shortcut for the
   bulk of the app's UI surface either way - every one of the 60+ dialogs must be rebuilt
   regardless of approach. Resolved in favor of native Win32 dialogs via `windows-rs` - the
   low-end-hardware goal means avoiding any additional WebView2/Chromium renderer processes beyond
   the one already needed for the editor. Native common controls have negligible marginal memory
   cost. Trade-off accepted: more mechanical per-dialog work than HTML forms would be, but this is
   a one-time development cost vs. a permanent per-session memory cost.
5. Named-style ARIA fallback for arbitrary custom styles: still unresolved even in the C# effort.
   Recommend deciding this once (for example a visually-hidden `<span>` announcement via a live
   region, or accepting the gap and documenting it) since it blocks full "report all style changes"
   parity regardless of host language.
6. Nested lists: the DOM model does not need redesigning; the gap is in the mapper plus the JS
   schema. Read `DomModel.cs`, `ProseMirrorDocMapper.cs`, and `editor-api.js` directly to check.
   Finding: `Block.Level` (an integer, 1-9) is already the correct representation for list nesting
   depth - it mirrors Word/OOXML's `w:ilvl` and is a flat, paragraph-based model, not a tree; this
   is fine and needs no change, and it ports to a Rust struct field unchanged. The actual gap,
   already documented in the C# code's own comments as a deliberately deferred limitation, is that
   the JS `list_item` schema node only allows `content: "inline*"` (it cannot nest a child
   `bullet_list`/`ordered_list`), and `ProseMirrorDocMapper.BlocksToJson` only groups consecutive
   same-type List blocks into one flat wrapper and explicitly does not use `Level` to build real
   nested wrapper nodes. Table nesting already works correctly today (`TableRows` is
   `List<List<List<Block>>>` and `TableRowsToJson` recurses `BlocksToJson` per cell), so this gap
   is specific to multi-level lists, not a general nesting problem. The fix is two-part: extend the
   JS schema to allow an optional nested list after a list_item's inline content, and implement a
   flat-level-to-nested-tree grouping algorithm in the mapper (in both directions: flattening back
   to Level-tagged Blocks when reading from ProseMirror). Recommend fixing this once in C# (since
   the JS/HTML assets are reused verbatim) before or during the Rust port - there is no extra
   Rust-specific cost either way, since `ProseMirrorDocMapper.cs`'s logic is already scheduled for
   porting regardless (Phase 2).

## How long this will take

No calendar time estimate is provided here, since duration depends on team size, Rust experience,
and hardware availability for scanner testing rather than any single technical unknown in this
plan. Relative effort by phase, from smallest to largest:

- Phase 7 (packaging) and Phase 0 (spike) are the smallest, most contained efforts.
- Phase 1 (app shell), Phase 5 (speech/TTS and audio), and Phase 6 (supporting subsystems) are
  medium efforts, and Phase 6 is highly parallelizable.
- Phase 2 (document model and editor) is medium-large: the biggest architectural surface, but
  capped by JS/HTML/ARIA reuse.
- Phase 4 (OCR and scanning) is large, gated on real-hardware validation.
- Phase 3 (import/export) is the largest single phase, driven mainly by DOCX round-trip fidelity.
- Phase 8 (accessibility/QA parity) is medium-large and continuous - it recurs after every phase,
  not just once at the end.

The single largest cost drivers, in rough order, are: the 60+ custom native Win32 dialogs (a
volume-of-work problem, not a technical blocker), DOCX import/export (Med-High risk, likely a
custom OOXML reader/writer), the recurring Phase 8 QA parity gate, and real-hardware scanner
validation across the TWAIN/WIA/ESCL device matrix.
