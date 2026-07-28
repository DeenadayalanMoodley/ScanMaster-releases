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
6. Spike PaddleOCR via the `oar-ocr` crate (ONNX Runtime-based, no custom FFI needed): load a
   staged PP-OCR ONNX model, run detection plus recognition on a sample scanned page, and compare
   text/accuracy against the current Sdcb.PaddleOCR output.
7. Spike DTWAIN integration: link/load the DTWAIN DLL (`dtwain64u.dll`) from Rust via
   `libloading` (following DTWAIN's own official Rust demo/binding file), select a real TWAIN
   source, enumerate capabilities, set resolution/pixel-type, and transfer one page. Since DTWAIN
   already abstracts the ICAP negotiation and DIB acquisition work NTwain does today, this should
   be a straightforward port, not a from-scratch protocol build - confirm this against real
   scanner hardware.
8. Gate: only proceed to Phase 1 and beyond once steps 1-7 pass (or TWAIN is explicitly
   descoped); otherwise re-evaluate the GUI toolkit choice.

### Phase 1: Application shell (depends on the Phase 0 gate)

1. Rust workspace layout mirroring the current solution: `scanmaster-app` (shell/UI),
   `scanmaster-core` (business logic library crate), `scanmaster-launcher`,
   `scanmaster-updatehelper`.
2. Win32 main window, menu bar (with mnemonics/accelerators matching the PRD accessibility
   requirements), toolbar, status bar, and keyboard-only operability parity with the current app
   (F6 panel navigation, Alt-key menu activation, no keyboard traps) - directly re-validate against
   the docs/QA.md checklist.
3. Outline panel and styles pane equivalents (native TreeView/ListView common controls, or
   WebView2 panels reusing ARIA patterns if easier to keep consistent with the editor).

### Phase 2: Document model plus editor (depends on Phase 1; editor JS reuse can start in parallel with Phase 1 per the Phase 0 spike)

1. Port `DomModel.cs` (Document/Page/Block/Run/Style) to Rust structs with serde.
2. Port `SmdxReader`/`SmdxWriter` (.smdx ZIP+XML) using `zip` plus `quick-xml`.
3. Port `ProseMirrorDocMapper.cs` to Rust (a `serde_json` transform), reusing the Phase 13 schema
   decisions verified in C# (node/mark types, header/body/footer landmark design).
4. Port the `ScanMasterProseMirrorEditor.cs` host class to Rust: WebView2 lifecycle, virtual host
   mapping, and the roughly 55 async API surface members (`SelectAsync`,
   `SetSelectionBoldAsync`, etc.) as async Rust functions over `ExecuteScriptAsync`.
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

### Phase 4: OCR and scanning (depends on the Phase 0 PaddleOCR spike; otherwise independent of Phase 3)

1. Tesseract via `leptess`/FFI; Windows OCR via the `windows-rs` WinRT projection.
2. PaddleOCR via the `oar-ocr` crate (ONNX Runtime-based, validated in the Phase 0 spike) - port
   `LanguagePackManager`'s Paddle language list to `oar-ocr`'s model set, and adapt
   `stage-paddle-models.ps1` to stage ONNX model files instead of Sdcb's native Paddle models.
3. WIA1/WIA2 scanning via `windows-rs` COM bindings (plain COM interop, a mechanical port of the
   late-binding property inspection); TWAIN via the DTWAIN library (Apache-2.0, C-ABI, already has
   an official Rust binding via `libloading`); ESCL network scanning via `reqwest` plus
   `mdns-sd`.
4. Image preprocessing (rotate/deskew/contrast) via the `opencv` crate or `image` plus
   `imageproc`.

### Phase 5: Speech/TTS and audio export (independent of Phase 3/4, depends on the Phase 1 shell for UI)

1. SAPI5 and WinRT neural voices via `windows-rs` COM/WinRT bindings.
2. Piper (espeak-ng FFI plus `ort`) and Kokoro/Supertonic (`ort` ONNX Runtime) engines.
3. Audio output/device routing via WASAPI (`windows-rs` or `cpal`), the effects chain, and audio
   export (an `ffmpeg` subprocess or `symphonia`/native encoding).

### Phase 6: Supporting subsystems (mostly independent, parallelizable)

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
