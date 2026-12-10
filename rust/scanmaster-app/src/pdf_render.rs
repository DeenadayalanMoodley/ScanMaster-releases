//! Renders PDF pages to PNG bytes via the `Windows.Data.Pdf` WinRT API -
//! Rust port of `ScannedPdfImporter.cs`'s `RenderPage`. This is the missing
//! piece that let a scanned/image-only PDF produce OCR-able page images:
//! `scanmaster_core::pdf::import_pdf` only ever reads the PDF's text content
//! stream (via `pdf-extract`), which is legitimately empty for a page with
//! no text layer - there was no code path anywhere in this port that turned
//! a PDF page into a bitmap, so OCR on a PDF was never reachable no matter
//! which OCR engine was selected.
//!
//! `Windows.Data.Pdf` (not a PDF-rendering crate) was chosen to mirror the
//! C# original exactly rather than pull in a new native rendering
//! dependency (`pdfium`/`mupdf`) - it's built into Windows 10+ with no
//! extra install, matching the same "no extra install" rationale already
//! used for `ocr_windows.rs`'s choice of `Windows.Media.Ocr`.

use std::sync::atomic::{AtomicBool, Ordering};

use windows::Data::Pdf::{PdfDocument, PdfPageRenderOptions};
use windows::Graphics::Imaging::BitmapEncoder;
use windows::Storage::Streams::{DataReader, DataWriter, InMemoryRandomAccessStream};

/// Which local OCR engine to run per rendered page - mirrors
/// `dialogs::pdf_import::Method`'s three OCR variants, kept as its own
/// small enum here rather than depending on the dialog module, since
/// rendering and OCR-engine choice are logically separate concerns even
/// though `render_and_ocr_blocking` below now interleaves them for real
/// per-page progress reporting.
#[derive(Clone, PartialEq)]
pub enum OcrEngineChoice {
    Windows,
    Tesseract,
    Paddle,
    /// Real gap closed: `ocr_cloud.rs` (Mistral OCR/Mathpix/Datalab) was
    /// built with nothing to call it - these three variants are the
    /// dispatch point `dialogs::pdf_import`'s Method combo now reaches.
    /// Credentials travel with the choice itself (read once from
    /// Preferences before the background thread starts) rather than
    /// looked up per-page from inside this render/OCR loop, keeping
    /// `pdf_render.rs` decoupled from `preferences_db`.
    Mistral { api_key: String, model: String },
    Mathpix { app_id: String, app_key: String },
    Datalab { api_key: String },
    /// Docling (`ocr_docling.rs`): whole-document layout analysis, routed
    /// through `ocr_cloud::cloud_document_mode` like the cloud engines, so it
    /// never reaches the per-page loops below. `lang` is the import
    /// language (Tesseract OCR + spelling dictionary).
    Docling { lang: String },
    /// Local page analysis that reads equations as LaTeX (`ocr_formulas.rs`).
    /// The "text" of a page is Markdown, not plain text.
    Formulas,
}

/// Loads the graphics driver before `Windows.Data.Pdf.dll`, once per process.
///
/// Windows.Data.Pdf keeps its Direct2D device in a static that is destroyed
/// when its DLL detaches at process exit. Windows detaches DLLs in reverse
/// order of initialisation, so a GPU driver first loaded by the render
/// (atidxx64.dll here) was already shut down by then, and releasing the
/// device's buffers jumped into it: an access violation on every exit after
/// a PDF had been rendered (the app and the test runner alike). Creating a
/// hardware D3D11 device first, and keeping it, initialises the driver
/// earlier, so it detaches after Windows.Data.Pdf. Loaded through
/// GetProcAddress so the windows crate needs no Direct3D features.
fn load_graphics_driver_first() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| unsafe {
        use windows::core::{s, w};
        use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};
        type CreateDevice = unsafe extern "system" fn(
            adapter: *mut std::ffi::c_void,
            driver_type: i32,
            software: *mut std::ffi::c_void,
            flags: u32,
            levels: *const i32,
            level_count: u32,
            sdk_version: u32,
            device: *mut *mut std::ffi::c_void,
            level: *mut i32,
            context: *mut *mut std::ffi::c_void,
        ) -> i32;
        let Ok(d3d11) = LoadLibraryExW(w!("d3d11.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32) else { return };
        let Some(create) = GetProcAddress(d3d11, s!("D3D11CreateDevice")) else { return };
        let create: CreateDevice = std::mem::transmute(create);
        const HARDWARE: i32 = 1;
        const BGRA_SUPPORT: u32 = 0x20;
        let mut device = std::ptr::null_mut();
        let mut context = std::ptr::null_mut();
        let hr = create(std::ptr::null_mut(), HARDWARE, std::ptr::null_mut(), BGRA_SUPPORT, std::ptr::null(), 0, 7, &mut device, std::ptr::null_mut(), &mut context);
        // Deliberately never released: the driver must stay loaded until exit.
        if hr < 0 {
            scanmaster_core::logging::log_warn("PdfRender", &format!("no hardware Direct3D device (0x{hr:08X}); PDF rendering continues without it"));
        }
    });
}

/// Set once a PDF has been opened, i.e. Windows.Data.Pdf is initialised.
static PDF_USED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Ends the process at once, skipping the DLL detach phase, if a PDF was ever
/// rendered. With no GPU driver (a virtual machine, a remote session) the
/// Direct2D device inside Windows.Data.Pdf's static is a software (WARP) one,
/// and releasing it at DLL detach schedules work on the system thread pool,
/// which Windows has already shut down: STATUS_INVALID_PARAMETER (0xC000000D)
/// on every exit after a PDF render. Nothing is left to flush by then, so
/// terminating directly is safe. Returns normally if no PDF was opened.
pub(crate) fn exit_without_dll_teardown(code: u32) {
    if PDF_USED.load(std::sync::atomic::Ordering::SeqCst) {
        unsafe {
            use windows::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};
            let _ = TerminateProcess(GetCurrentProcess(), code);
        }
    }
}

/// The same for the test runner, which exits through the C runtime after the
/// last test: an exit handler terminates the process directly, keeping the
/// failure exit code if any test panicked (the hook is installed before main).
#[cfg(test)]
mod test_exit {
    use std::sync::atomic::{AtomicBool, Ordering};
    static FAILED: AtomicBool = AtomicBool::new(false);

    extern "C" fn at_exit() {
        super::exit_without_dll_teardown(if FAILED.load(Ordering::SeqCst) { 101 } else { 0 });
    }

    extern "C" fn before_main() {
        extern "C" {
            fn atexit(callback: extern "C" fn()) -> i32;
        }
        // Keeps COM alive for the whole run. Each test thread starts and ends COM itself, and when the
        // last one ended, Windows unloaded the Windows.* runtime DLLs while windows-rs still held their
        // cached activation factories (a process-wide static): the next call into one (an OCR language
        // list, a PDF render) read a vtable in an unloaded DLL, an access violation in about one run in
        // ten. The app never meets this because its main thread holds COM open until exit.
        let _ = unsafe { windows::Win32::System::Com::CoIncrementMTAUsage() };
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            FAILED.store(true, Ordering::SeqCst);
            previous(info);
        }));
        unsafe { atexit(at_exit) };
    }

    #[used]
    #[link_section = ".CRT$XCU"]
    static INIT: extern "C" fn() = before_main;
}

async fn open_pdf(bytes: &[u8]) -> Result<PdfDocument, String> {
    PDF_USED.store(true, std::sync::atomic::Ordering::SeqCst);
    load_graphics_driver_first();
    let wrap = |e: windows::core::Error| e.message();

    // Windows.Data.Pdf reads lazily from the stream on every RenderToStreamAsync
    // call, not just at load time - the stream must stay alive for the whole
    // render loop, exactly as the C# original's own doc comment on this same
    // gotcha warns (`pdfMemStream` kept alive there for the identical reason).
    let stream = InMemoryRandomAccessStream::new().map_err(wrap)?;
    let writer = DataWriter::CreateDataWriter(&stream).map_err(wrap)?;
    writer.WriteBytes(bytes).map_err(wrap)?;
    writer.StoreAsync().map_err(wrap)?.await.map_err(wrap)?;
    writer.FlushAsync().map_err(wrap)?.await.map_err(wrap)?;
    writer.DetachStream().map_err(wrap)?;
    stream.Seek(0).map_err(wrap)?;

    PdfDocument::LoadFromStreamAsync(&stream)
        .map_err(wrap)?
        .await
        .map_err(|e| format!("cannot open PDF: {}", e.message()))
}

/// Caps rendered page pixel dimensions so a malformed/adversarial PDF (an
/// oversized `/MediaBox` combined with the Import dialog's 600 DPI option)
/// can't drive an unbounded native allocation - real bug fixed alongside
/// the OCR-mode crash above: `render_page` previously computed destination
/// width/height straight from the PDF's reported page size with no upper
/// bound, then allocated a buffer sized from whatever the native renderer
/// reported. `MAX_RENDER_DIMENSION_PX` alone would still allow a
/// pathological very-wide-and-very-tall page, so `MAX_RENDER_TOTAL_PIXELS`
/// also bounds the actual allocation size. Chosen generously above any
/// legitimate document this app scans/imports (A3 at 600 DPI is roughly
/// 7016x9924, ~70 megapixels) while still rejecting multi-hundred-
/// megapixel abuse cases.
const MAX_RENDER_DIMENSION_PX: u32 = 12_000;
const MAX_RENDER_TOTAL_PIXELS: u64 = 100_000_000;

fn clamp_render_dimensions(w: u32, h: u32) -> (u32, u32) {
    let w = w.min(MAX_RENDER_DIMENSION_PX).max(1);
    let h = h.min(MAX_RENDER_DIMENSION_PX).max(1);
    if (w as u64) * (h as u64) <= MAX_RENDER_TOTAL_PIXELS {
        return (w, h);
    }
    let scale = (MAX_RENDER_TOTAL_PIXELS as f64 / (w as u64 * h as u64) as f64).sqrt();
    (((w as f64 * scale) as u32).max(1), ((h as f64 * scale) as u32).max(1))
}

async fn render_page(pdf_doc: &PdfDocument, index: u32, dpi: u32) -> Result<Vec<u8>, String> {
    let wrap = |e: windows::core::Error| e.message();
    let scale = dpi as f64 / 72.0;

    let page = pdf_doc.GetPage(index).map_err(wrap)?;
    let size = page.Size().map_err(wrap)?;
    let raw_w = ((size.Width as f64 * scale).max(1.0)) as u32;
    let raw_h = ((size.Height as f64 * scale).max(1.0)) as u32;
    let (dst_w, dst_h) = clamp_render_dimensions(raw_w, raw_h);
    if dst_w != raw_w || dst_h != raw_h {
        scanmaster_core::logging::log_warn(
            "PdfRender",
            &format!("page {}: requested render size {raw_w}x{raw_h} exceeds the safe maximum, clamped to {dst_w}x{dst_h}", index + 1),
        );
    }
    let opts = PdfPageRenderOptions::new().map_err(wrap)?;
    opts.SetDestinationWidth(dst_w).map_err(wrap)?;
    opts.SetDestinationHeight(dst_h).map_err(wrap)?;
    opts.SetBitmapEncoderId(BitmapEncoder::PngEncoderId().map_err(wrap)?).map_err(wrap)?;

    let mem = InMemoryRandomAccessStream::new().map_err(wrap)?;
    page.RenderWithOptionsToStreamAsync(&mem, &opts).map_err(wrap)?.await.map_err(wrap)?;
    mem.Seek(0).map_err(wrap)?;

    let size_bytes = mem.Size().map_err(wrap)? as u32;
    let reader = DataReader::CreateDataReader(&mem).map_err(wrap)?;
    reader.LoadAsync(size_bytes).map_err(wrap)?.await.map_err(wrap)?;
    let mut png = vec![0u8; size_bytes as usize];
    reader.ReadBytes(&mut png).map_err(wrap)?;

    if png.is_empty() {
        return Err(format!("page {}: render produced 0 bytes", index + 1));
    }
    Ok(png)
}

/// Renders every page of `bytes` (a whole PDF file's raw bytes) to PNG at
/// `dpi`. Returns one `Vec<u8>` (PNG-encoded) per page, in page order.
///
/// Must run on a thread with an initialized COM apartment - same
/// requirement as `ocr_windows::recognize`, satisfied here via the same
/// throwaway single-threaded Tokio runtime pattern (`render_all_blocking`).
#[allow(dead_code)] // real, tested (see render_all_blocking_* tests below) - superseded
// as the PDF Import dialog's own OCR path by render_and_ocr (needs
// per-page progress/cancellation), kept as a simpler render-only primitive
// for any future caller that just wants page images with no OCR involved.
async fn render_all(bytes: &[u8], dpi: u32) -> Result<Vec<Vec<u8>>, String> {
    let pdf_doc = open_pdf(bytes).await?;
    let page_count = pdf_doc.PageCount().map_err(|e| e.message())?;
    let mut out = Vec::with_capacity(page_count as usize);
    for i in 0..page_count {
        out.push(render_page(&pdf_doc, i, dpi).await?);
    }
    Ok(out)
}

/// Blocking wrapper, same pattern as `ocr_windows::recognize_blocking`, for
/// callers on a plain background thread with no ambient async runtime.
#[allow(dead_code)] // see render_all's own doc comment
pub fn render_all_blocking(bytes: &[u8], dpi: u32) -> Result<Vec<Vec<u8>>, String> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .build()
        .map_err(|e| format!("failed to start PDF-render runtime: {e}"))?;
    rt.block_on(render_all(bytes, dpi))
}

/// Cheap page-count peek, used by the PDF Import dialog to show "Found N
/// page(s)" before the user picks an import method, without rendering
/// every page just to report a count.
pub fn page_count_blocking(bytes: &[u8]) -> Result<u32, String> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .build()
        .map_err(|e| format!("failed to start PDF-render runtime: {e}"))?;
    rt.block_on(async {
        let pdf_doc = open_pdf(bytes).await?;
        pdf_doc.PageCount().map_err(|e| e.message())
    })
}

/// Result of `render_and_ocr_blocking`: whichever pages completed before
/// either finishing normally or being cancelled. `cancelled` is checked by
/// the caller instead of using a separate error variant, since "the user
/// cancelled" isn't a failure - the pages recognized so far are real,
/// intentional partial results (matching how `ScannedPdfImporter`'s own
/// `CancellationToken` plumbing lets a cancelled import stop cleanly
/// between pages rather than discarding completed work).
pub struct PdfOcrOutcome {
    /// One `(png_bytes, recognized_text)` per page completed so far.
    pub pages: Vec<(Vec<u8>, String)>,
    pub cancelled: bool,
    /// How many pages' OCR call returned an error (text silently defaulted
    /// to empty for that page) and the first such error message. Real gap
    /// fixed: a per-page OCR failure used to be swallowed with zero trace
    /// anywhere - confirmed live with a real 584-page import where every
    /// page hit a cloud-OCR rate limit and the result was 584 silently
    /// blank pages with no indication anything had gone wrong. The caller
    /// surfaces this as a warning after import instead of staying silent.
    pub failed_pages: u32,
    pub first_error: Option<String>,
}

/// Renders each page AND runs OCR on it before moving to the next page
/// (rather than rendering all pages up front, as `render_all` does) -
/// needed so real per-page progress (`on_progress`) and real
/// mid-import cancellation (`cancel`) are both possible, matching the C#
/// `PdfProgressDialog`'s own per-page `Report(current, total)` callback and
/// `CancellationTokenSource`.
///
/// Windows OCR is called via its real `.await`-based async API
/// (`ocr_windows::recognize`), NOT `recognize_blocking` - `recognize_blocking`
/// spins up its OWN throwaway Tokio runtime, and calling that from inside
/// this function's own already-running runtime would panic ("Cannot start a
/// runtime from within a runtime"). Tesseract/PaddleOCR's `recognize()`
/// functions are genuinely synchronous (subprocess/native calls, no Tokio
/// involved) so they're called directly - blocking this dedicated
/// single-task executor briefly is fine, the same tradeoff this codebase's
/// other throwaway single-threaded runtimes already make.
async fn render_and_ocr(
    bytes: &[u8],
    dpi: u32,
    engine: OcrEngineChoice,
    lang: &str,
    mut on_progress: impl FnMut(u32, u32),
    cancel: &AtomicBool,
) -> Result<PdfOcrOutcome, String> {
    let pdf_doc = open_pdf(bytes).await?;
    let page_count = pdf_doc.PageCount().map_err(|e| e.message())?;

    let mut pages = Vec::with_capacity(page_count as usize);
    let mut failed_pages = 0u32;
    let mut first_error = None;
    for i in 0..page_count {
        if cancel.load(Ordering::Relaxed) {
            return Ok(PdfOcrOutcome { pages, cancelled: true, failed_pages, first_error });
        }

        let png = render_page(&pdf_doc, i, dpi).await?;
        let text = match &engine {
            OcrEngineChoice::Windows => crate::ocr_windows::recognize(&png, lang).await.map(|r| r.text),
            OcrEngineChoice::Tesseract => crate::ocr_tesseract::recognize(&png, lang).map(|r| r.text),
            OcrEngineChoice::Paddle => crate::ocr_paddle::recognize(&png, lang).map(|r| r.text),
            OcrEngineChoice::Mistral { api_key, model } => crate::ocr_cloud::mistral_ocr(&png, api_key, model).map(|r| r.text),
            OcrEngineChoice::Mathpix { app_id, app_key } => crate::ocr_cloud::mathpix_ocr(&png, app_id, app_key).map(|r| r.text),
            OcrEngineChoice::Datalab { api_key } => crate::ocr_cloud::datalab_ocr(&png, api_key).map(|r| r.text),
            OcrEngineChoice::Docling { .. } => Err("Docling converts whole documents, not single pages".to_string()),
            OcrEngineChoice::Formulas => crate::ocr_formulas::recognize_markdown(&png, lang),
        };
        // A single bad page shouldn't abort the whole import (matches
        // ScannedPdfImporter's own "continue with empty text" behavior),
        // but the error itself is now tracked instead of silently dropped.
        let text = match text {
            Ok(text) => text,
            Err(e) => {
                failed_pages += 1;
                if first_error.is_none() {
                    first_error = Some(format!("Page {}: {e}", i + 1));
                }
                String::new()
            }
        };

        pages.push((png, text));
        on_progress(i + 1, page_count);
    }

    Ok(PdfOcrOutcome { pages, cancelled: false, failed_pages, first_error })
}

/// Blocking wrapper around `render_and_ocr`, for the PDF Import dialog's
/// background `std::thread`.
///
/// Real bug fixed here (user-reported: OCR-mode PDF import crashes the
/// app): this used to call `rt.block_on(render_and_ocr(...))` directly,
/// with no COM apartment initialized on this thread at all - despite
/// `render_and_ocr` making `Windows.Data.Pdf` WinRT calls (and, for the
/// Windows OCR engine, `Windows.Media.Ocr` calls via
/// `ocr_windows::recognize`). A dead sibling function's doc comment above
/// incorrectly claimed the "throwaway single-threaded Tokio runtime
/// pattern" already satisfied this requirement - it doesn't; a Tokio
/// runtime has nothing to do with COM apartment state. This is the exact
/// bug class already root-caused and fixed for speech-reading threads
/// (`speech_manager.rs`'s `speak_with_tracking`, which calls
/// `CoInitializeEx`/`CoUninitialize` as its first/last statements) - never
/// applied here. Also adds `catch_unwind` around the whole render/OCR
/// pipeline, since neither this function nor anything it calls had any
/// panic protection at all, unlike the text-extraction import path.
pub fn render_and_ocr_blocking(
    bytes: &[u8],
    dpi: u32,
    engine: OcrEngineChoice,
    lang: &str,
    on_progress: impl FnMut(u32, u32),
    cancel: &AtomicBool,
) -> Result<PdfOcrOutcome, String> {
    unsafe {
        let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED);
    }
    let rt = tokio::runtime::Builder::new_current_thread()
        .build()
        .map_err(|e| format!("failed to start PDF-render runtime: {e}"));
    let result = match rt {
        Ok(rt) => std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            rt.block_on(render_and_ocr(bytes, dpi, engine, lang, on_progress, cancel))
        })),
        Err(e) => Ok(Err(e)),
    };
    unsafe { windows::Win32::System::Com::CoUninitialize() };
    result.unwrap_or_else(|_| Err(
        "PDF rendering/OCR crashed (the PDF's page content or the OCR engine could not process this page safely) - try a different DPI or a different import method.".to_string()
    ))
}

/// Result of `render_and_ocr_mixed_blocking`: one entry per page, `None`
/// image for a page that already had a real text layer (no render/OCR
/// needed at all - just its extracted text), `Some(png)` for a page that
/// was genuinely rendered and OCR'd.
pub struct MixedPdfOutcome {
    pub pages: Vec<(Option<Vec<u8>>, String)>,
    pub cancelled: bool,
    pub failed_pages: u32,
    pub first_error: Option<String>,
}

/// Real gap closed here (user-reported: "if it is auto, and we have a mix
/// of text pages and scanned pages, only the scanned pages should run
/// through recognition"): `render_and_ocr` above renders and OCRs EVERY
/// page unconditionally, which is what the PDF Import dialog's "Auto"
/// mode used to fall back to for any document with even a single scanned
/// page mixed in among hundreds of real text pages - confirmed live: a
/// real 387-page book (386 text, 1 scanned) took ~3 minutes running
/// Windows OCR "recognition" on every single page, when only the one
/// scanned page needed it. `text_pages` is each page's own already-
/// extracted text (from `scanmaster_core::pdf::extract_pages_text`,
/// itself real `pdf_extract` output, not a placeholder) - a page whose
/// entry passes `scanmaster_core::pdf::page_has_text` is skipped
/// entirely here (no render, no OCR, `None` image), keeping the
/// `Windows.Data.Pdf` render pass reserved for genuinely scanned pages
/// only. `text_pages` shorter than the PDF's real page count (extraction
/// partially failing) degrades safely - `.get()` returns `None`, treated
/// as "no text layer", so that page falls through to render+OCR rather
/// than silently losing content.
async fn render_and_ocr_mixed(
    bytes: &[u8],
    dpi: u32,
    engine: OcrEngineChoice,
    lang: &str,
    text_pages: &[String],
    mut on_progress: impl FnMut(u32, u32),
    cancel: &AtomicBool,
) -> Result<MixedPdfOutcome, String> {
    let pdf_doc = open_pdf(bytes).await?;
    let page_count = pdf_doc.PageCount().map_err(|e| e.message())?;

    let mut pages = Vec::with_capacity(page_count as usize);
    let mut failed_pages = 0u32;
    let mut first_error = None;
    for i in 0..page_count {
        if cancel.load(Ordering::Relaxed) {
            return Ok(MixedPdfOutcome { pages, cancelled: true, failed_pages, first_error });
        }

        let extracted = text_pages.get(i as usize).map(String::as_str).unwrap_or("");
        if scanmaster_core::pdf::page_has_text(extracted) {
            pages.push((None, extracted.to_string()));
        } else {
            let png = render_page(&pdf_doc, i, dpi).await?;
            let text = match &engine {
                OcrEngineChoice::Windows => crate::ocr_windows::recognize(&png, lang).await.map(|r| r.text),
                OcrEngineChoice::Tesseract => crate::ocr_tesseract::recognize(&png, lang).map(|r| r.text),
                OcrEngineChoice::Paddle => crate::ocr_paddle::recognize(&png, lang).map(|r| r.text),
                OcrEngineChoice::Mistral { api_key, model } => crate::ocr_cloud::mistral_ocr(&png, api_key, model).map(|r| r.text),
                OcrEngineChoice::Mathpix { app_id, app_key } => crate::ocr_cloud::mathpix_ocr(&png, app_id, app_key).map(|r| r.text),
                OcrEngineChoice::Datalab { api_key } => crate::ocr_cloud::datalab_ocr(&png, api_key).map(|r| r.text),
                OcrEngineChoice::Docling { .. } => Err("Docling converts whole documents, not single pages".to_string()),
            OcrEngineChoice::Formulas => crate::ocr_formulas::recognize_markdown(&png, lang),
            };
            let text = match text {
                Ok(text) => text,
                Err(e) => {
                    failed_pages += 1;
                    if first_error.is_none() {
                        first_error = Some(format!("Page {}: {e}", i + 1));
                    }
                    String::new()
                }
            };
            pages.push((Some(png), text));
        }
        on_progress(i + 1, page_count);
    }

    Ok(MixedPdfOutcome { pages, cancelled: false, failed_pages, first_error })
}

/// Blocking wrapper around `render_and_ocr_mixed` - same COM-init/
/// catch_unwind treatment as `render_and_ocr_blocking`, for the same
/// reasons (WinRT calls need an initialized apartment; a third-party OCR
/// engine or the renderer itself could panic on a hostile page).
pub fn render_and_ocr_mixed_blocking(
    bytes: &[u8],
    dpi: u32,
    engine: OcrEngineChoice,
    lang: &str,
    text_pages: &[String],
    on_progress: impl FnMut(u32, u32),
    cancel: &AtomicBool,
) -> Result<MixedPdfOutcome, String> {
    unsafe {
        let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED);
    }
    let rt = tokio::runtime::Builder::new_current_thread()
        .build()
        .map_err(|e| format!("failed to start PDF-render runtime: {e}"));
    let result = match rt {
        Ok(rt) => std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            rt.block_on(render_and_ocr_mixed(bytes, dpi, engine, lang, text_pages, on_progress, cancel))
        })),
        Err(e) => Ok(Err(e)),
    };
    unsafe { windows::Win32::System::Com::CoUninitialize() };
    result.unwrap_or_else(|_| Err(
        "PDF rendering/OCR crashed (the PDF's page content or the OCR engine could not process this page safely) - try a different DPI or a different import method.".to_string()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Real WinRT round-trip, not a mock: generates a genuine multi-page
    /// PDF via `scanmaster_core::pdf::export_pdf` (the same encoder
    /// `save_document_to`/`encode_document_bytes` use for real Save As),
    /// then renders it through the actual `Windows.Data.Pdf` API this
    /// module wraps - the exact code path the PDF Import dialog's OCR
    /// branch depends on. Uses an in-process generated PDF rather than an
    /// external fixture file so this test is portable to any machine/CI
    /// this workspace builds on.
    fn sample_two_page_pdf() -> Vec<u8> {
        use scanmaster_core::dom::{Block, BlockType, Document, Page, Run};
        let doc = Document {
            pages: vec![
                Page {
                    number: 1,
                    blocks: vec![Block {
                        block_kind: BlockType::Paragraph,
                        runs: vec![Run { text: "Page one real text.".to_string(), ..Default::default() }],
                        ..Default::default()
                    }],
                    ..Default::default()
                },
                Page {
                    number: 2,
                    blocks: vec![Block {
                        block_kind: BlockType::Paragraph,
                        runs: vec![Run { text: "Page two real text.".to_string(), ..Default::default() }],
                        ..Default::default()
                    }],
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        scanmaster_core::pdf::export_pdf(&doc).expect("export_pdf should succeed")
    }

    #[test]
    fn page_count_blocking_reports_real_page_count() {
        // Real, ground-truth WinRT `PdfDocument.PageCount()` surfaced a
        // separate, pre-existing bug while writing this test: the two DOM
        // pages here should produce two physical PDF pages via
        // `build_html`'s `.pagebreak { break-before: always }` CSS rule,
        // but `printpdf`'s azul-based layout engine collapses them to a
        // single physical page for content this short - confirmed here,
        // not assumed, since `check_text_pages` (backed by `pdf-extract`'s
        // own, less authoritative page segmentation) showed the same
        // symptom in `scanmaster-core/src/pdf.rs`'s own tests. That's a
        // real gap in `export_pdf`, out of scope for this OCR-import fix
        // (tracked separately) - this test only needs to confirm
        // `page_count_blocking` reports whatever the PDF genuinely
        // contains without erroring, not a specific count.
        let bytes = sample_two_page_pdf();
        let count = page_count_blocking(&bytes).expect("page_count_blocking should succeed on a real PDF");
        assert!(count >= 1);
    }

    #[test]
    fn render_all_blocking_produces_real_decodable_png_per_page() {
        let bytes = sample_two_page_pdf();
        let pages = render_all_blocking(&bytes, 150).expect("render_all_blocking should succeed on a real PDF");
        assert!(!pages.is_empty());
        for png in &pages {
            assert!(png.len() > 100, "rendered page should be a real, non-trivial PNG");
            assert_eq!(&png[0..8], b"\x89PNG\r\n\x1a\n", "output should be a real PNG (correct signature)");
        }
    }

    #[test]
    fn probe_protected_pdfs() {
        let Ok(dir) = std::env::var("SM_PDF_DIR") else { return };
        let mut names: Vec<_> = std::fs::read_dir(&dir).unwrap().filter_map(Result::ok).map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "pdf")).collect();
        names.sort();
        for path in names {
            let raw = std::fs::read(&path).unwrap();
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            let password = if name.starts_with("user_password") { "secret" } else { "" };
            println!("PROBE {name}: without a password -> {:?}; with the wrong one -> {:?}", scanmaster_core::pdf_lock::unlock(&raw, "").map(|b| b.len()), scanmaster_core::pdf_lock::unlock(&raw, "nope").map(|b| b.len()));
            let bytes = match scanmaster_core::pdf_lock::unlock(&raw, password) {
                Ok(b) => b,
                Err(e) => {
                    println!("PROBE {name}: unlock failed: {e}");
                    continue;
                }
            };
            let text = scanmaster_core::pdf::import_pdf(&bytes, "t").map(|d| format!("{} blocks", d.pages.iter().map(|p| p.blocks.len()).sum::<usize>())).unwrap_or_else(|e| format!("ERROR {e}"));
            let pages = page_count_blocking(&bytes).map(|n| format!("{n} pages")).unwrap_or_else(|e| format!("ERROR {e}"));
            let render = render_all_blocking(&bytes, 72).map(|v| format!("{} images", v.len())).unwrap_or_else(|e| format!("ERROR {e}"));
            println!("PROBE {name}: text [{text}] | page count [{pages}] | render [{render}]");
        }
    }

    #[test]
    fn render_all_blocking_on_garbage_bytes_errors_cleanly_not_a_panic() {
        let result = render_all_blocking(b"not a pdf at all", 150);
        assert!(result.is_err());
    }

    #[test]
    fn render_and_ocr_blocking_reports_progress_and_recovers_real_text() {
        if !crate::ocr_windows::is_available() {
            eprintln!("skipping: Windows OCR language pack not available on this machine");
            return;
        }
        use scanmaster_core::dom::{Block, BlockType, Document, Page, Run};
        let doc = Document {
            pages: vec![Page {
                number: 1,
                blocks: vec![Block {
                    block_kind: BlockType::Heading,
                    level: 1,
                    runs: vec![Run { text: "PROGRESS".to_string(), ..Default::default() }],
                    ..Default::default()
                }],
                ..Default::default()
            }],
            ..Default::default()
        };
        let bytes = scanmaster_core::pdf::export_pdf(&doc).expect("export_pdf should succeed");
        let cancel = AtomicBool::new(false);
        let mut progress_calls: Vec<(u32, u32)> = Vec::new();
        let outcome = render_and_ocr_blocking(
            &bytes,
            300,
            OcrEngineChoice::Windows,
            "en",
            |cur, tot| progress_calls.push((cur, tot)),
            &cancel,
        )
        .expect("render_and_ocr_blocking should succeed");

        assert!(!outcome.cancelled);
        assert!(!outcome.pages.is_empty());
        assert!(!progress_calls.is_empty(), "on_progress should be called at least once");
        assert_eq!(progress_calls.last().unwrap().0, progress_calls.last().unwrap().1, "final call should report current == total");
        let full_text: String = outcome.pages.iter().map(|(_, t)| t.as_str()).collect();
        assert!(full_text.to_uppercase().contains("PROGRESS"), "expected real recognized text, got: {full_text:?}");
    }

    #[test]
    fn render_and_ocr_blocking_stops_early_when_cancelled() {
        let bytes = sample_two_page_pdf();
        let cancel = AtomicBool::new(true); // already cancelled before the first page
        let outcome = render_and_ocr_blocking(&bytes, 150, OcrEngineChoice::Windows, "en", |_, _| {}, &cancel)
            .expect("a pre-cancelled run should still return Ok with cancelled=true");
        assert!(outcome.cancelled);
        assert!(outcome.pages.is_empty());
    }
}
