//! Real GDI printing pipeline - backs both `File > Print` and
//! `File > Print Preview`, previously both message-box stubs
//! ("Print preview is not yet available in the Rust port." / "Print
//! dialog accepted. Rendering to printer..." with no actual rendering).
//!
//! Real port of `legacy/ScanMaster.App/Dialogs/PrintPreviewDialog.xaml.cs` +
//! `DocumentPrinter.cs`'s printing half. C# builds a WPF `FlowDocument`,
//! paginates it via `XpsDocument`, and displays/prints through WPF's
//! document pipeline. This native Win32 port has no WPF/XPS equivalent,
//! so it uses the RichEdit control's own real pagination primitive
//! instead: `EM_FORMATRANGE` - the same message Windows' own WordPad
//! uses for printing, sent against the live `RICHEDIT50W` control so
//! Print/Preview render the exact same formatted content the user sees,
//! not a re-derived copy.
//!
//! **Preview technique**: a genuine, standard Win32 pattern (the same
//! one MSDN's own RichEdit print-preview samples use), not invented
//! here. Each page is formatted against the *real default printer's*
//! device context (`hdcTarget`, for correct to-print pagination/line-
//! breaking) while actually drawing (`hdc`) into a small in-memory
//! bitmap through an `MM_ANISOTROPIC` coordinate transform that scales
//! the printer's page dimensions down to a preview-sized DIB. The
//! transform is what makes `EM_FORMATRANGE`'s printer-pixel-space
//! drawing commands land correctly on the much smaller preview bitmap
//! without re-measuring anything.
//!
//! **Real, deliberate simplification vs C#, not hidden**: every page is
//! rendered up front when Print Preview opens, not lazily as the user
//! scrolls - `EM_FORMATRANGE`'s pagination is inherently sequential (page
//! N's start character isn't known until page N-1 has been formatted),
//! and this app's documents are books/chapters, not the huge multi-
//! thousand-page documents where eager rendering would be a real problem.

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleBitmap, CreateCompatibleDC, CreateDCW, DeleteDC, DeleteObject, FillRect,
    GetDeviceCaps, SelectObject, SetMapMode, SetViewportExtEx, SetWindowExtEx, HBRUSH,
    HDC, HGDIOBJ, LOGPIXELSX, MM_ANISOTROPIC, PHYSICALHEIGHT, PHYSICALWIDTH, WHITE_BRUSH,
};
use windows::Win32::UI::Controls::RichEdit::{EM_FORMATRANGE, FORMATRANGE};
use windows::Win32::UI::WindowsAndMessaging::SendMessageW;
use windows::Win32::Storage::Xps::{StartDocW, StartPage, EndPage, EndDoc, DOCINFOW};

// `GlobalFree` is missing from this version of the `windows` crate
// (same class of gap `sapi_slider.rs` already documents for
// `TBM_GETPOS` - a real, still-current kernel32 export the generated
// bindings just don't happen to include). Declared directly rather
// than working around it, since `PRINTDLGW`'s `hDevMode`/`hDevNames`
// genuinely must be freed with this exact API, not any GDI/COM
// equivalent.
extern "system" {
    fn GlobalFree(hmem: *mut core::ffi::c_void) -> *mut core::ffi::c_void;
}

unsafe fn global_free(h: windows::Win32::Foundation::HGLOBAL) {
    unsafe { GlobalFree(h.0); }
}

/// A page's margins, in twips (1/1440 inch) - matches
/// `prefs.page_setup_margin_*`, the same unit `do_page_setup` already
/// persists.
#[derive(Clone, Copy)]
pub(crate) struct MarginsTwips {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

/// One rendered preview page - a real GDI bitmap.
pub(crate) struct PreviewPage {
    pub bitmap: isize,
}

/// Opens the default printer's device context purely for page-geometry
/// measurement (and, in preview mode, as `EM_FORMATRANGE`'s `hdcTarget`
/// so pagination matches what would really print) - no print job is
/// started against it. Returns `None` if there's no default printer
/// configured (a real, honest failure state - not every machine this
/// runs on has one, e.g. the CI/dev sandbox this session's own hardware
/// checks already found had no reachable scanner either).
fn open_default_printer_dc() -> Option<HDC> {
    unsafe {
        let name = default_printer_name()?;
        let dc = CreateDCW(PCWSTR::null(), PCWSTR(name.as_ptr()), None, None);
        if dc.is_invalid() { None } else { Some(dc) }
    }
}

/// The first printer context a process opens on some printers takes
/// close to a minute (measured: 48 s for a network Pantum M6550NW, every
/// call after it 20 ms) - the driver contacts the device - and that froze
/// ScanMaster when Print Preview opened. So the default printer is opened
/// once on a background thread (at startup, and again if the default
/// changes), and Print Preview waits for it without blocking.
static WARMED: std::sync::Mutex<Option<(Vec<u16>, bool)>> = std::sync::Mutex::new(None);

/// Starts warming the current default printer, unless it's warm or warming.
pub(crate) fn warm_up_printer() {
    let Some(name) = default_printer_name() else { return };
    {
        let mut warmed = WARMED.lock().unwrap_or_else(|e| e.into_inner());
        if warmed.as_ref().is_some_and(|(n, _)| *n == name) {
            return;
        }
        *warmed = Some((name.clone(), false));
    }
    std::thread::spawn(move || {
        let started = std::time::Instant::now();
        unsafe {
            let ic = windows::Win32::Graphics::Gdi::CreateICW(PCWSTR::null(), PCWSTR(name.as_ptr()), None, None);
            if !ic.is_invalid() {
                let _ = DeleteDC(ic);
            }
        }
        scanmaster_core::logging::log_info(
            "Printing",
            &format!("Printer {} ready in {:.1}s", String::from_utf16_lossy(&name[..name.len().saturating_sub(1)]), started.elapsed().as_secs_f32()),
        );
        let mut warmed = WARMED.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((n, ready)) = warmed.as_mut() {
            if *n == name {
                *ready = true;
            }
        }
    });
}

/// Whether the default printer can be opened without waiting.
pub(crate) fn printer_ready() -> bool {
    let Some(name) = default_printer_name() else { return true };
    WARMED.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|(n, ready)| *n == name && *ready)
}

fn default_printer_name() -> Option<Vec<u16>> {
    unsafe {
        let mut buf = [0u16; 260];
        let mut len = buf.len() as u32;
        if !windows::Win32::Graphics::Printing::GetDefaultPrinterW(
            Some(windows::core::PWSTR(buf.as_mut_ptr())),
            &mut len,
        )
        .as_bool()
        {
            return None;
        }
        let name_len = buf.iter().position(|&c| c == 0).unwrap_or(0);
        if name_len == 0 {
            return None;
        }
        Some(buf[..=name_len].to_vec())
    }
}

/// Builds a genuinely custom `DEVMODEW` for the default printer with
/// `dmPaperSize = DMPAPER_USER` and `dmPaperWidth`/`dmPaperLength` set
/// from Page Setup's chosen size (in the driver's own tenths-of-a-
/// millimeter unit), validated through the driver via
/// `DocumentPropertiesW` - the standard Win32 sequence for a custom
/// paper size (`OpenPrinterW` -> `GetPrinterW` for the printer's own
/// current `DEVMODEW` to start from -> mutate -> `DocumentPropertiesW`
/// to let the driver sanity-check/merge it). Returns the validated
/// `DEVMODEW`'s own bytes (copied out of `GetPrinterW`'s buffer, which
/// doesn't outlive this function) - `None` on ANY failure along this
/// chain (no default printer, a driver that rejects arbitrary custom
/// sizes, or one that doesn't support them at all are all real,
/// expected possibilities, not hard errors). Callers fall back to
/// today's existing default-paper-size behavior when this returns
/// `None`.
fn build_custom_devmode_bytes(width_twips: i32, height_twips: i32) -> Option<(Vec<u16>, Vec<u8>)> {
    use windows::Win32::Graphics::Printing::{
        ClosePrinter, DocumentPropertiesW, GetPrinterW, OpenPrinterW, PRINTER_HANDLE,
        PRINTER_INFO_2W,
    };
    use windows::Win32::Graphics::Gdi::{
        DEVMODEW, DM_IN_BUFFER, DM_OUT_BUFFER, DM_PAPERLENGTH, DM_PAPERSIZE, DM_PAPERWIDTH,
    };

    if width_twips <= 0 || height_twips <= 0 {
        return None;
    }

    unsafe {
        let name = default_printer_name()?;

        let mut hprinter = PRINTER_HANDLE::default();
        if OpenPrinterW(PCWSTR(name.as_ptr()), &mut hprinter, None).is_err() {
            return None;
        }

        // First GetPrinterW call (with a zero-size buffer) asks the
        // spooler how many bytes PRINTER_INFO_2 + its embedded DEVMODE
        // actually need - the standard two-call Win32 sizing pattern.
        let mut needed: u32 = 0;
        let _ = GetPrinterW(hprinter, 2, None, &mut needed);
        if needed == 0 {
            let _ = ClosePrinter(hprinter);
            return None;
        }
        let mut buf: Vec<u8> = vec![0; needed as usize];
        let got = GetPrinterW(hprinter, 2, Some(&mut buf), &mut needed).is_ok();
        if !got {
            let _ = ClosePrinter(hprinter);
            return None;
        }
        let pi2 = &mut *(buf.as_mut_ptr() as *mut PRINTER_INFO_2W);
        if pi2.pDevMode.is_null() {
            let _ = ClosePrinter(hprinter);
            return None;
        }

        // Twips -> tenths of a millimeter, the unit DEVMODEW's
        // dmPaperWidth/dmPaperLength use: 1 twip = 1/1440 in = 25.4/1440
        // mm = 254/1440 tenths-of-mm.
        let to_tenths_mm = |twips: i32| (twips as i64 * 254 / 1440) as i16;

        let dm: *mut DEVMODEW = pi2.pDevMode;
        (*dm).dmFields |= DM_PAPERSIZE | DM_PAPERWIDTH | DM_PAPERLENGTH;
        (*dm).Anonymous1.Anonymous1.dmPaperSize = 256; // DMPAPER_USER
        (*dm).Anonymous1.Anonymous1.dmPaperWidth = to_tenths_mm(width_twips);
        (*dm).Anonymous1.Anonymous1.dmPaperLength = to_tenths_mm(height_twips);

        // Let the driver validate/merge the custom size - some drivers
        // reject arbitrary dimensions outright; DocumentPropertiesW's
        // return value (< 0 on failure) is the real signal to give up,
        // not just "did it not crash."
        let ret = DocumentPropertiesW(
            None,
            hprinter,
            PCWSTR(name.as_ptr()),
            Some(dm),
            Some(dm),
            (DM_IN_BUFFER.0 | DM_OUT_BUFFER.0) as u32,
        );
        let _ = ClosePrinter(hprinter);
        if ret < 0 {
            return None;
        }

        let dm_size = (*dm).dmSize as usize + (*dm).dmDriverExtra as usize;
        let dm_bytes = std::slice::from_raw_parts(dm as *const u8, dm_size).to_vec();
        Some((name, dm_bytes))
    }
}

/// Opens the default printer's DC using Page Setup's chosen paper size
/// (`build_custom_devmode_bytes`), falling back to
/// `open_default_printer_dc()` (the printer's own current paper size,
/// unchanged from before this feature existed) when `width`/`height`
/// are 0/0 ("Custom" - use the printer's default, matching
/// `PAGESETUPDLGW`'s own semantics) or when the custom size couldn't be
/// built/validated for any reason.
fn open_printer_dc_for_paper_size(width_twips: i32, height_twips: i32) -> Option<HDC> {
    let Some((name, dm_bytes)) = build_custom_devmode_bytes(width_twips, height_twips) else {
        return open_default_printer_dc();
    };
    unsafe {
        let dm = dm_bytes.as_ptr() as *const windows::Win32::Graphics::Gdi::DEVMODEW;
        let dc = CreateDCW(PCWSTR::null(), PCWSTR(name.as_ptr()), None, Some(dm));
        if dc.is_invalid() { open_default_printer_dc() } else { Some(dc) }
    }
}

/// Real page geometry: the full page rect (`rc_page`) and the printable
/// rect after margins (`rc`), in twips, the unit `EM_FORMATRANGE`'s
/// rectangles use. (They used to be in printer pixels, which at 600 dpi
/// squeezed every page into about a third of the paper.)
fn page_geometry(dc: HDC, margins: MarginsTwips) -> (RECT, RECT) {
    unsafe {
        let dpi_x = GetDeviceCaps(Some(dc), LOGPIXELSX).max(96);
        let dpi_y = GetDeviceCaps(Some(dc), windows::Win32::Graphics::Gdi::LOGPIXELSY).max(96);
        let page_w = GetDeviceCaps(Some(dc), PHYSICALWIDTH) * 1440 / dpi_x;
        let page_h = GetDeviceCaps(Some(dc), PHYSICALHEIGHT) * 1440 / dpi_y;
        let rc_page = RECT { left: 0, top: 0, right: page_w, bottom: page_h };
        let rc = RECT {
            left: margins.left,
            top: margins.top,
            right: page_w - margins.right,
            bottom: page_h - margins.bottom,
        };
        (rc_page, rc)
    }
}

/// The page's size in the DC's own pixels (for the preview's mapping).
fn page_pixels(dc: HDC) -> (i32, i32) {
    unsafe { (GetDeviceCaps(Some(dc), PHYSICALWIDTH), GetDeviceCaps(Some(dc), PHYSICALHEIGHT)) }
}

/// Sends one `EM_FORMATRANGE` call and returns the character index where
/// the next page should start (`-1` if the whole range fit on this page
/// - the document is finished).
fn format_one_page(richedit_hwnd: HWND, hdc: HDC, hdc_target: HDC, rc: RECT, rc_page: RECT, char_start: i32) -> i32 {
    let fr = FORMATRANGE {
        hdc,
        hdcTarget: hdc_target,
        rc,
        rcPage: rc_page,
        chrg: windows::Win32::UI::Controls::RichEdit::CHARRANGE { cpMin: char_start, cpMax: -1 },
    };
    unsafe {
        SendMessageW(richedit_hwnd, EM_FORMATRANGE, Some(WPARAM(1)), Some(LPARAM(&fr as *const _ as isize))).0 as i32
    }
}

/// Releases `EM_FORMATRANGE`'s internal cached formatting info - must be
/// called after the last page of a print/preview session, per the
/// message's own documented contract (`wParam = FALSE`).
fn release_format_range(richedit_hwnd: HWND) {
    unsafe {
        let _ = SendMessageW(richedit_hwnd, EM_FORMATRANGE, Some(WPARAM(0)), Some(LPARAM(0)));
    }
}

/// Renders every page of the live document to small preview bitmaps -
/// the real content behind `dialogs::print_preview`. Returns an empty
/// `Vec` if there's no default printer to measure against (the dialog
/// shows a real "no printer configured" message in that case, rather
/// than silently showing nothing). `paper_width_twips`/`_height` are
/// Page Setup's chosen size (0/0 for "use the printer's own default" -
/// see `open_printer_dc_for_paper_size`'s own doc comment).
pub(crate) fn render_preview_pages(source: &PrintSource, margins: MarginsTwips, preview_width: i32, paper_width_twips: i32, paper_height_twips: i32) -> Vec<PreviewPage> {
    if source.qt {
        render_preview_pages_qt(margins, preview_width, paper_width_twips, paper_height_twips, source.headers())
    } else {
        render_preview_pages_richedit(source.hwnd(), source.doc_len(), margins, preview_width, paper_width_twips, paper_height_twips, source.headers())
    }
}

fn render_preview_pages_richedit(richedit_hwnd: HWND, doc_len: i32, margins: MarginsTwips, preview_width: i32, paper_width_twips: i32, paper_height_twips: i32, headers: Option<&Headers>) -> Vec<PreviewPage> {
    let Some(printer_dc) = open_printer_dc_for_paper_size(paper_width_twips, paper_height_twips) else { return Vec::new() };
    let (rc_page, rc) = page_geometry(printer_dc, margins);
    let total = headers.map_or(0, |_| count_pages(richedit_hwnd, printer_dc, rc, rc_page, doc_len));
    let (px_w, px_h) = page_pixels(printer_dc);
    let preview_height = if rc_page.right > 0 {
        (preview_width as i64 * rc_page.bottom as i64 / rc_page.right as i64) as i32
    } else {
        (preview_width * 13 / 10).max(1)
    };

    let mut pages = Vec::new();
    let mut char_start = 0i32;
    loop {
        unsafe {
            let mem_dc = CreateCompatibleDC(Some(printer_dc));
            let bitmap = CreateCompatibleBitmap(printer_dc, preview_width, preview_height);
            let old_bmp = SelectObject(mem_dc, HGDIOBJ(bitmap.0));

            let _ = SetMapMode(mem_dc, MM_ANISOTROPIC);
            // The bitmap stands for the page in printer pixels, which is
            // what EM_FORMATRANGE draws in (it converts from twips itself).
            let _ = SetWindowExtEx(mem_dc, px_w.max(1), px_h.max(1), None);
            let _ = SetViewportExtEx(mem_dc, preview_width, preview_height, None);

            let white = HBRUSH(windows::Win32::Graphics::Gdi::GetStockObject(WHITE_BRUSH).0);
            FillRect(mem_dc, &RECT { left: 0, top: 0, right: px_w, bottom: px_h }, white);

            let next = format_one_page(richedit_hwnd, mem_dc, printer_dc, rc, rc_page, char_start);
            if let Some(h) = headers {
                h.draw(mem_dc, printer_dc, rc_page, rc, pages.len() + 1, total, char_start);
            }
            let _ = SelectObject(mem_dc, old_bmp);
            let _ = DeleteDC(mem_dc);

            pages.push(PreviewPage { bitmap: bitmap.0 as isize });

            if next < 0 || next <= char_start || next >= doc_len {
                break;
            }
            char_start = next;
        }
        if pages.len() >= 2000 {
            // Real defense-in-depth, not expected to trigger for any
            // real document this app edits: if EM_FORMATRANGE somehow
            // never signals completion, stop rather than looping
            // forever eating memory one bitmap at a time.
            break;
        }
    }

    release_format_range(richedit_hwnd);
    unsafe { let _ = DeleteDC(printer_dc); }
    pages
}

/// Frees every bitmap in a rendered preview set - call when the Print
/// Preview dialog is closed/re-rendered so repeated Preview opens don't
/// leak one GDI bitmap per page per open, the same real leak class this
/// session already found and fixed once for `dialogs::scan`'s own
/// preview pane.
pub(crate) fn free_preview_pages(pages: &[PreviewPage]) {
    for page in pages {
        unsafe {
            let _ = DeleteObject(HGDIOBJ(page.bitmap as *mut _));
        }
    }
}

/// Real printing: opens the native Print dialog, then actually renders
/// every page to the chosen printer via `StartDocW`/`StartPage`/
/// `EM_FORMATRANGE`/`EndPage`/`EndDoc` - the step the old stub's own
/// comment admitted was missing ("Would render the document to the
/// printer DC"). Returns `Ok(false)` if the user cancelled the Print
/// dialog (not an error), `Ok(true)` on a real completed print job.
///
/// `paper_width_twips`/`_height` (Page Setup's chosen size, 0/0 for
/// "printer default") are passed as the Print dialog's OWN initial
/// `DEVMODEW` (`pd.hDevMode`) rather than silently overriding whatever
/// the user picks - the standard Windows convention for a document's
/// preferred paper size (the same thing Word/every other app does):
/// the dialog opens already showing the requested size, but the user
/// can still pick something else in the dialog itself, and whatever
/// they actually choose is what gets used to print, not overridden
/// back to Page Setup's suggestion afterward.
unsafe extern "system" fn print_dialog_hook(
    _hwnd: HWND,
    _msg: u32,
    _wparam: windows::Win32::Foundation::WPARAM,
    _lparam: windows::Win32::Foundation::LPARAM,
) -> usize {
    0
}

pub(crate) fn print_document(hwnd_owner: HWND, source: &PrintSource, margins: MarginsTwips, doc_title: &str, paper_width_twips: i32, paper_height_twips: i32) -> Result<bool, String> {
    if source.qt {
        print_document_qt(hwnd_owner, margins, doc_title, paper_width_twips, paper_height_twips, source.headers())
    } else {
        print_document_richedit(hwnd_owner, source.hwnd(), source.doc_len(), margins, doc_title, paper_width_twips, paper_height_twips, source.headers())
    }
}

/// Shows the Print dialog; the printer's device context for what was chosen,
/// or `None` if it was cancelled.
fn choose_printer(hwnd_owner: HWND, paper_width_twips: i32, paper_height_twips: i32) -> Option<HDC> {
    use windows::Win32::UI::Controls::Dialogs::{PrintDlgW, PRINTDLGW, PD_ENABLEPRINTHOOK, PD_RETURNDC};
    use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GHND};
    let init_devmode = build_custom_devmode_bytes(paper_width_twips, paper_height_twips).and_then(|(_, dm_bytes)| unsafe {
        let hmem = GlobalAlloc(GHND, dm_bytes.len()).ok()?;
        let ptr = GlobalLock(hmem);
        if ptr.is_null() {
            global_free(hmem);
            return None;
        }
        std::ptr::copy_nonoverlapping(dm_bytes.as_ptr(), ptr as *mut u8, dm_bytes.len());
        let _ = GlobalUnlock(hmem);
        Some(hmem)
    });
    let mut pd = PRINTDLGW {
        lStructSize: std::mem::size_of::<PRINTDLGW>() as u32,
        hwndOwner: hwnd_owner,
        // The classic dialog (a print hook), not the Windows 11 one that sits
        // on "Connecting" while an unreachable default printer times out.
        Flags: PD_RETURNDC | PD_ENABLEPRINTHOOK,
        lpfnPrintHook: Some(print_dialog_hook),
        nFromPage: 1,
        nToPage: 1,
        nMinPage: 1,
        nMaxPage: 1,
        nCopies: 1,
        hDevMode: init_devmode.unwrap_or_default(),
        ..Default::default()
    };
    let printed = unsafe { PrintDlgW(&mut pd) }.as_bool();
    if !pd.hDevMode.is_invalid() { unsafe { global_free(pd.hDevMode); } }
    if !pd.hDevNames.is_invalid() { unsafe { global_free(windows::Win32::Foundation::HGLOBAL(pd.hDevNames.0)); } }
    (printed && !pd.hDC.is_invalid()).then_some(pd.hDC)
}

fn print_document_richedit(hwnd_owner: HWND, richedit_hwnd: HWND, doc_len: i32, margins: MarginsTwips, doc_title: &str, paper_width_twips: i32, paper_height_twips: i32, headers: Option<&Headers>) -> Result<bool, String> {
    use windows::Win32::UI::Controls::Dialogs::{PrintDlgW, PRINTDLGW, PD_ENABLEPRINTHOOK, PD_RETURNDC};
    use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GHND};

    // Pre-populate the dialog's initial DEVMODE with Page Setup's chosen
    // size, if one was set and a custom DEVMODE could be built/validated
    // for it - a real global-memory handle, per PRINTDLGW's documented
    // contract for hDevMode (NOT a plain pointer/Vec, the dialog itself
    // reads/writes through GlobalLock on whatever handle we give it).
    let init_devmode = build_custom_devmode_bytes(paper_width_twips, paper_height_twips)
        .and_then(|(_, dm_bytes)| unsafe {
            let hmem = GlobalAlloc(GHND, dm_bytes.len()).ok()?;
            let ptr = GlobalLock(hmem);
            if ptr.is_null() {
                global_free(hmem);
                return None;
            }
            std::ptr::copy_nonoverlapping(dm_bytes.as_ptr(), ptr as *mut u8, dm_bytes.len());
            let _ = GlobalUnlock(hmem);
            Some(hmem)
        });

    let mut pd = PRINTDLGW {
        lStructSize: std::mem::size_of::<PRINTDLGW>() as u32,
        hwndOwner: hwnd_owner,
        // A print hook makes Windows show the classic Print dialog instead of the
        // Windows 11 "Printing from Win32 application" one, which sits on
        // "Connecting" with Print disabled while an unreachable default printer
        // times out. The classic dialog keeps Print usable.
        Flags: PD_RETURNDC | PD_ENABLEPRINTHOOK,
        lpfnPrintHook: Some(print_dialog_hook),
        nFromPage: 1,
        nToPage: 1,
        nMinPage: 1,
        nMaxPage: 1,
        nCopies: 1,
        hDevMode: init_devmode.unwrap_or_default(),
        ..Default::default()
    };

    let printed = unsafe { PrintDlgW(&mut pd) }.as_bool();
    // PRINTDLGW's own documented contract: the caller owns hDevMode/
    // hDevNames after the call (whether we passed one in or the dialog
    // allocated its own) and must GlobalFree them - a real, separate,
    // pre-existing leak this fixes alongside the paper-size wiring,
    // not introduced by it.
    if !pd.hDevMode.is_invalid() { unsafe { global_free(pd.hDevMode); } }
    if !pd.hDevNames.is_invalid() { unsafe { global_free(windows::Win32::Foundation::HGLOBAL(pd.hDevNames.0)); } }
    if !printed || pd.hDC.is_invalid() {
        return Ok(false);
    }
    let printer_dc = pd.hDC;
    let (rc_page, rc) = page_geometry(printer_dc, margins);
    let total = headers.map_or(0, |_| count_pages(richedit_hwnd, printer_dc, rc, rc_page, doc_len));
    let mut printed = 0usize;

    let title_w: Vec<u16> = doc_title.encode_utf16().chain(std::iter::once(0)).collect();
    let doc_info = DOCINFOW {
        cbSize: std::mem::size_of::<DOCINFOW>() as i32,
        lpszDocName: PCWSTR(title_w.as_ptr()),
        ..Default::default()
    };

    unsafe {
        if StartDocW(printer_dc, &doc_info) <= 0 {
            let _ = DeleteDC(printer_dc);
            return Err("StartDocW failed - the printer may be offline or unreachable".to_string());
        }

        let mut char_start = 0i32;
        loop {
            if StartPage(printer_dc) <= 0 {
                let _ = EndDoc(printer_dc);
                let _ = DeleteDC(printer_dc);
                return Err("StartPage failed".to_string());
            }
            let next = format_one_page(richedit_hwnd, printer_dc, printer_dc, rc, rc_page, char_start);
            printed += 1;
            if let Some(h) = headers {
                h.draw(printer_dc, printer_dc, rc_page, rc, printed, total, char_start);
            }
            if EndPage(printer_dc) <= 0 {
                let _ = EndDoc(printer_dc);
                let _ = DeleteDC(printer_dc);
                return Err("EndPage failed".to_string());
            }
            if next < 0 || next <= char_start || next >= doc_len {
                break;
            }
            char_start = next;
        }

        let _ = EndDoc(printer_dc);
        release_format_range(richedit_hwnd);
        let _ = DeleteDC(printer_dc);
    }
    Ok(true)
}

// ---------------------------------------------------------------------------
// Page-formatter source
//
// Printing and Print Preview lay pages out with a RichEdit control's
// `EM_FORMATRANGE`. The Qt editor has no equivalent, so for a Qt tab the active
// document is loaded into an invisible RichEdit that exists only to format
// pages. It lives on its own hidden parent window so its change notifications
// never reach the main frame.
// ---------------------------------------------------------------------------

pub(crate) struct PrintSource {
    /// The page formatter (RichEdit tabs and headers); `None` when the Qt
    /// editor lays the pages out itself.
    bridge: Option<std::sync::Arc<crate::richedit_bridge::RichEditBridge>>,
    /// Pages come from the Qt editor's own document.
    qt: bool,
    /// The document's headers and footers, if it has any.
    headers: Option<Headers>,
    /// Hidden parent that owns `bridge`'s window when we built the formatter
    /// ourselves (Qt tabs); `None` when reusing a RichEdit tab's own control.
    holder: Option<HWND>,
}

impl PrintSource {
    pub(crate) fn hwnd(&self) -> HWND { self.bridge.as_ref().map(|b| b.hwnd()).unwrap_or_default() }
    pub(crate) fn doc_len(&self) -> i32 { self.bridge.as_ref().map(|b| b.get_document_length()).unwrap_or(0) }
    pub(crate) fn headers(&self) -> Option<&Headers> { self.headers.as_ref() }
}

impl Drop for PrintSource {
    fn drop(&mut self) {
        if let Some(holder) = self.holder {
            unsafe { let _ = windows::Win32::UI::WindowsAndMessaging::DestroyWindow(holder); }
        }
    }
}

/// A page-formatting RichEdit for the active tab's content, or `None` if there
/// is no document.
pub(crate) fn print_source_for_active_tab() -> Option<PrintSource> {
    use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, WS_POPUP};
    use windows::core::w;

    let (mut doc, image_data) = crate::with_active_editor(|e| e.extract_document())?;
    // Headers, footers and page settings live in the tab's own copy.
    if let Some(cached) = crate::with_active_tab(|t| t.document.clone()).flatten() {
        crate::merge_document_metadata(&mut doc, &cached);
    }
    let title = crate::with_active_tab(|t| t.file_path.clone())
        .flatten()
        .and_then(|p| p.file_stem().map(|s| s.to_string_lossy().to_string()));
    let title = if doc.metadata.title.trim().is_empty() { title.unwrap_or_default() } else { doc.metadata.title.clone() };

    if let Some(bridge) = crate::richedit_bridge_clone() {
        let headers = Headers::new(&doc, &title, Some(&bridge));
        return Some(PrintSource { bridge: Some(bridge), qt: false, holder: None, headers });
    }
    // The Qt editor draws its own pages; only the headers need a RichEdit.
    if crate::editor_backend::active_backend_kind() == crate::editor_backend::BackendKind::Qt {
        let headers = Headers::new(&doc, &title, None);
        return Some(PrintSource { bridge: None, qt: true, holder: None, headers });
    }

    let holder = unsafe {
        CreateWindowExW(
            Default::default(), w!("STATIC"), w!(""), WS_POPUP,
            0, 0, 800, 1000, None, None,
            Some(crate::dialogs::framework::module_handle()), None,
        )
    }.ok()?;
    let bridge = match unsafe { crate::richedit_bridge::RichEditBridge::create(holder) } {
        Ok(b) => std::sync::Arc::new(b),
        Err(_) => {
            unsafe { let _ = windows::Win32::UI::WindowsAndMessaging::DestroyWindow(holder); }
            return None;
        }
    };
    bridge.load_pages(&doc.pages, Some(&image_data));
    let headers = Headers::new(&doc, &title, Some(&bridge));
    Some(PrintSource { bridge: Some(bridge), qt: false, holder: Some(holder), headers })
}

// ---------------------------------------------------------------------------
// Qt pages
//
// The Qt editor lays the document out and draws it itself: the same text,
// fonts, sizes, styles, colours, tables and pictures as on screen, at the
// printer's own resolution, a band at a time (a whole page at 600 dpi would be
// over 100 MB). Nothing is rebuilt in another control, so what prints is what
// the editor shows.
// ---------------------------------------------------------------------------

/// A printout laid out by the editor.
struct QtJob {
    /// The printed area's size and place on the page, in device pixels.
    width: i32,
    height: i32,
    left: i32,
    top: i32,
    pages: i32,
}

fn twips_to_px(twips: i32, dpi: i32) -> i32 {
    (twips as i64 * dpi as i64 / 1440) as i32
}

/// Lays the active editor's document out for the page area `rc` (twips).
fn qt_begin(dc: HDC, rc: RECT) -> Option<QtJob> {
    let (dpi_x, dpi_y) = unsafe {
        (GetDeviceCaps(Some(dc), LOGPIXELSX).max(96), GetDeviceCaps(Some(dc), windows::Win32::Graphics::Gdi::LOGPIXELSY).max(96))
    };
    let width = twips_to_px(rc.right - rc.left, dpi_x);
    let height = twips_to_px(rc.bottom - rc.top, dpi_y);
    let pages = crate::with_active_editor(|e| e.print_begin(dpi_x, dpi_y, width, height))?;
    (pages > 0).then(|| QtJob { width, height, left: twips_to_px(rc.left, dpi_x), top: twips_to_px(rc.top, dpi_y), pages })
}

fn qt_end() {
    crate::with_active_editor(|e| e.print_end());
}

/// Draws one printed page's text onto `dc`. `scale` is how much smaller the
/// drawing is than the printer's pixels (the preview's), or `None` for full
/// size, which goes down in bands.
fn qt_draw_page(job: &QtJob, page: i32, dc: HDC, scale: Option<f64>) {
    use windows::Win32::Graphics::Gdi::{StretchDIBits, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, SRCCOPY};
    let draw = |dest_y: i32, dest_h: i32, src_y: i32, src_h: i32, out_w: i32, out_h: i32| {
        let mut buf = vec![0u8; out_w as usize * out_h as usize * 4];
        let ok = crate::with_active_editor(|e| e.print_render(page, src_y, src_h, out_w, out_h, &mut buf)).unwrap_or(false);
        if !ok {
            return;
        }
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: out_w,
                biHeight: -out_h, // top-down
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        unsafe {
            windows::Win32::Graphics::Gdi::SetStretchBltMode(dc, windows::Win32::Graphics::Gdi::HALFTONE);
            StretchDIBits(dc, job.left, job.top + dest_y, job.width, dest_h, 0, 0, out_w, out_h, Some(buf.as_ptr() as *const _), &info, DIB_RGB_COLORS, SRCCOPY);
        }
    };
    match scale {
        Some(f) => {
            let out_w = ((job.width as f64 * f).round() as i32).max(1);
            let out_h = ((job.height as f64 * f).round() as i32).max(1);
            draw(0, job.height, 0, job.height, out_w, out_h);
        }
        None => {
            const BAND: i32 = 256;
            let mut y = 0;
            while y < job.height {
                let h = BAND.min(job.height - y);
                draw(y, h, y, h, job.width, h);
                y += h;
            }
        }
    }
}

fn render_preview_pages_qt(margins: MarginsTwips, preview_width: i32, paper_width_twips: i32, paper_height_twips: i32, headers: Option<&Headers>) -> Vec<PreviewPage> {
    let Some(printer_dc) = open_printer_dc_for_paper_size(paper_width_twips, paper_height_twips) else { return Vec::new() };
    let (rc_page, rc) = page_geometry(printer_dc, margins);
    let (px_w, px_h) = page_pixels(printer_dc);
    let Some(job) = qt_begin(printer_dc, rc) else {
        unsafe { let _ = DeleteDC(printer_dc); }
        return Vec::new();
    };
    let total = job.pages as usize;
    let preview_height = if px_w > 0 { (preview_width as i64 * px_h as i64 / px_w as i64) as i32 } else { (preview_width * 13 / 10).max(1) };
    let scale = preview_width as f64 / px_w.max(1) as f64;

    let mut pages = Vec::new();
    for page in 0..job.pages.min(2000) {
        unsafe {
            let mem_dc = CreateCompatibleDC(Some(printer_dc));
            let bitmap = CreateCompatibleBitmap(printer_dc, preview_width, preview_height);
            let old_bmp = SelectObject(mem_dc, HGDIOBJ(bitmap.0));
            let _ = SetMapMode(mem_dc, MM_ANISOTROPIC);
            let _ = SetWindowExtEx(mem_dc, px_w.max(1), px_h.max(1), None);
            let _ = SetViewportExtEx(mem_dc, preview_width, preview_height, None);
            let white = HBRUSH(windows::Win32::Graphics::Gdi::GetStockObject(WHITE_BRUSH).0);
            FillRect(mem_dc, &RECT { left: 0, top: 0, right: px_w, bottom: px_h }, white);

            qt_draw_page(&job, page, mem_dc, Some(scale));
            if let Some(h) = headers {
                let dom = crate::with_active_editor(|e| e.print_page_dom(page)).unwrap_or(0).max(0) as usize;
                h.draw_page(mem_dc, printer_dc, rc_page, rc, dom, page as usize + 1, total);
            }
            let _ = SelectObject(mem_dc, old_bmp);
            let _ = DeleteDC(mem_dc);
            pages.push(PreviewPage { bitmap: bitmap.0 as isize });
        }
    }
    qt_end();
    unsafe { let _ = DeleteDC(printer_dc); }
    pages
}

fn print_document_qt(hwnd_owner: HWND, margins: MarginsTwips, doc_title: &str, paper_width_twips: i32, paper_height_twips: i32, headers: Option<&Headers>) -> Result<bool, String> {
    use windows::Win32::Graphics::Gdi::{PHYSICALOFFSETX, PHYSICALOFFSETY, SetViewportOrgEx};
    let Some(printer_dc) = choose_printer(hwnd_owner, paper_width_twips, paper_height_twips) else { return Ok(false) };
    let (rc_page, rc) = page_geometry(printer_dc, margins);
    let Some(job) = qt_begin(printer_dc, rc) else {
        unsafe { let _ = DeleteDC(printer_dc); }
        return Err("There is nothing to print.".to_string());
    };
    let total = job.pages as usize;
    let (off_x, off_y) = unsafe { (GetDeviceCaps(Some(printer_dc), PHYSICALOFFSETX), GetDeviceCaps(Some(printer_dc), PHYSICALOFFSETY)) };

    let title_w: Vec<u16> = doc_title.encode_utf16().chain(std::iter::once(0)).collect();
    let doc_info = DOCINFOW { cbSize: std::mem::size_of::<DOCINFOW>() as i32, lpszDocName: PCWSTR(title_w.as_ptr()), ..Default::default() };
    let fail = |message: &str| {
        qt_end();
        unsafe { let _ = EndDoc(printer_dc); let _ = DeleteDC(printer_dc); }
        Err(message.to_string())
    };
    unsafe {
        if StartDocW(printer_dc, &doc_info) <= 0 {
            qt_end();
            let _ = DeleteDC(printer_dc);
            return Err("StartDocW failed - the printer may be offline or unreachable".to_string());
        }
        for page in 0..job.pages {
            if StartPage(printer_dc) <= 0 {
                return fail("StartPage failed");
            }
            // Coordinates are from the page's corner, not the printable area's.
            let _ = SetViewportOrgEx(printer_dc, -off_x, -off_y, None);
            qt_draw_page(&job, page, printer_dc, None);
            if let Some(h) = headers {
                let dom = crate::with_active_editor(|e| e.print_page_dom(page)).unwrap_or(0).max(0) as usize;
                h.draw_page(printer_dc, printer_dc, rc_page, rc, dom, page as usize + 1, total);
            }
            if EndPage(printer_dc) <= 0 {
                return fail("EndPage failed");
            }
        }
        let _ = EndDoc(printer_dc);
    }
    qt_end();
    unsafe { let _ = DeleteDC(printer_dc); }
    Ok(true)
}

/// Counts the printed pages (for {PAGES}): a measuring pass, nothing drawn.
fn count_pages(richedit_hwnd: HWND, dc: HDC, rc: RECT, rc_page: RECT, doc_len: i32) -> usize {
    let mut count = 0;
    let mut char_start = 0i32;
    loop {
        let fr = FORMATRANGE {
            hdc: dc,
            hdcTarget: dc,
            rc,
            rcPage: rc_page,
            chrg: windows::Win32::UI::Controls::RichEdit::CHARRANGE { cpMin: char_start, cpMax: -1 },
        };
        let next = unsafe { SendMessageW(richedit_hwnd, EM_FORMATRANGE, Some(WPARAM(0)), Some(LPARAM(&fr as *const _ as isize))).0 as i32 };
        count += 1;
        if next < 0 || next <= char_start || next >= doc_len || count >= 2000 {
            break;
        }
        char_start = next;
    }
    release_format_range(richedit_hwnd);
    count
}

/// Headers and footers for a print job: which one each printed page gets
/// (`Document::header_footer_for`), with its fields filled in, laid out
/// with its own formatting by a hidden RichEdit of its own.
pub(crate) struct Headers {
    doc: scanmaster_core::Document,
    /// Where each document page starts in the page formatter.
    page_starts: Vec<i32>,
    title: String,
    date: String,
    bridge: std::sync::Arc<crate::richedit_bridge::RichEditBridge>,
    holder: HWND,
}

impl Drop for Headers {
    fn drop(&mut self) {
        unsafe { let _ = windows::Win32::UI::WindowsAndMessaging::DestroyWindow(self.holder); }
    }
}

impl Headers {
    /// `None` when the document has no headers or footers at all.
    fn new(doc: &scanmaster_core::Document, title: &str, body: Option<&crate::richedit_bridge::RichEditBridge>) -> Option<Self> {
        use windows::core::w;
        use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, WS_POPUP};
        if !doc.has_headers_footers() {
            return None;
        }
        // Each document page starts after a form feed (`load_pages`).
        let text = body.map(|b| b.get_text_range(0, b.get_document_length())).unwrap_or_default();
        let mut page_starts = vec![0];
        for (i, unit) in text.encode_utf16().enumerate() {
            if unit == 0x0C {
                page_starts.push(i as i32 + 1);
            }
        }
        let holder = unsafe {
            CreateWindowExW(Default::default(), w!("STATIC"), w!(""), WS_POPUP, 0, 0, 800, 400, None, None, Some(crate::dialogs::framework::module_handle()), None)
        }
        .ok()?;
        let bridge = match unsafe { crate::richedit_bridge::RichEditBridge::create(holder) } {
            Ok(b) => std::sync::Arc::new(b),
            Err(_) => {
                unsafe { let _ = windows::Win32::UI::WindowsAndMessaging::DestroyWindow(holder); }
                return None;
            }
        };
        Some(Self {
            doc: doc.clone(),
            page_starts,
            title: title.to_string(),
            date: chrono::Local::now().format("%-d %B %Y").to_string(),
            bridge,
            holder,
        })
    }

    /// Draws printed page `printed`'s header and footer (`total` pages in
    /// all; the page's text starts at `char_start`).
    fn draw(&self, dc: HDC, target: HDC, rc_page: RECT, rc_body: RECT, printed: usize, total: usize, char_start: i32) {
        let page_index = self.page_starts.partition_point(|&s| s <= char_start).saturating_sub(1);
        self.draw_page(dc, target, rc_page, rc_body, page_index, printed, total);
    }

    /// The same, for the document page `page_index` the printed page is in.
    fn draw_page(&self, dc: HDC, target: HDC, rc_page: RECT, rc_body: RECT, page_index: usize, printed: usize, total: usize) {
        let (header, footer) = self.doc.header_footer_for(page_index, printed);
        // Everything here is in twips, like `EM_FORMATRANGE`'s rectangles.
        let hf = &self.doc.header_footer;
        if !header.is_empty() {
            let top = hf.header_distance.max(0);
            let bottom = if rc_body.top > top + 200 { rc_body.top } else { top + 1440 };
            let rect = RECT { left: rc_body.left, top, right: rc_body.right, bottom };
            self.render(header, dc, target, rect, rc_page, printed, total, false);
        }
        if !footer.is_empty() {
            let bottom = rc_page.bottom - hf.footer_distance.max(0);
            let top = if rc_body.bottom < bottom - 200 { rc_body.bottom } else { bottom - 1440 };
            let rect = RECT { left: rc_body.left, top, right: rc_body.right, bottom };
            self.render(footer, dc, target, rect, rc_page, printed, total, true);
        }
    }

    /// Lays `blocks` out in `rect`: from its top, or, for a footer, so it
    /// ends at its bottom.
    #[allow(clippy::too_many_arguments)]
    fn render(&self, blocks: &[scanmaster_core::Block], dc: HDC, target: HDC, rect: RECT, rc_page: RECT, printed: usize, total: usize, from_bottom: bool) {
        let filled = scanmaster_core::fill_header_fields(blocks, printed, total, &self.date, &self.title);
        let page = scanmaster_core::Page { blocks: filled, ..Default::default() };
        self.bridge.load_pages(std::slice::from_ref(&page), None);
        let hwnd = self.bridge.hwnd();
        let mut rect = rect;
        if from_bottom {
            // Measure first: RichEdit sets `rc.bottom` to where the text ends.
            let mut fr = FORMATRANGE {
                hdc: dc,
                hdcTarget: target,
                rc: rect,
                rcPage: rc_page,
                chrg: windows::Win32::UI::Controls::RichEdit::CHARRANGE { cpMin: 0, cpMax: -1 },
            };
            unsafe {
                SendMessageW(hwnd, EM_FORMATRANGE, Some(WPARAM(0)), Some(LPARAM(&mut fr as *mut _ as isize)));
            }
            release_format_range(hwnd);
            let height = fr.rc.bottom - rect.top;
            if height > 0 && height < rect.bottom - rect.top {
                rect.top = rect.bottom - height;
            }
        }
        format_one_page(hwnd, dc, target, rect, rc_page, 0);
        release_format_range(hwnd);
    }
}

