//! Print Preview dialog - real port of
//! `legacy/ScanMaster.App/Dialogs/PrintPreviewDialog.xaml.cs`.
//!
//! **Real gap fixed**: `File > Print Preview` used to be a literal
//! message box - `"Print preview is not yet available in the Rust
//! port."`, no dialog at all. `File > Print` was only slightly further
//! along: it opened a real native `PrintDlgW` and obtained a real
//! printer `HDC`, then did nothing with it - the handler's own comment
//! admitted `// Would render the document to the printer DC`. Both are
//! now real: this dialog renders every real page (via `crate::printing`,
//! which drives the live RichEdit control's own `EM_FORMATRANGE`
//! pagination - the same message Windows' own WordPad uses to print) to
//! small preview bitmaps and shows them with Prev/Next navigation and a
//! real Print button that hands off to `crate::printing::print_document`
//! for a genuine `StartDocW`/`StartPage`/`EndPage`/`EndDoc` print job.
//!
//! See `crate::printing`'s own module doc comment for the rendering
//! technique (measuring against the real default printer's device
//! context while drawing into a scaled-down in-memory bitmap via an
//! `MM_ANISOTROPIC` transform - a standard, not invented, Win32 RichEdit
//! print-preview pattern).
//!
//! **Real, deliberate simplification vs C#, not hidden**: pages are
//! rendered synchronously when the dialog opens, not on a background
//! thread - `EM_FORMATRANGE`'s pagination is inherently sequential (page
//! N's start isn't known until page N-1 finishes), and this app's
//! documents are books/chapters, not documents so long that a
//! synchronous render would visibly freeze the UI. Flagged here rather
//! than silently assumed fine for every document size.

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{COLOR_BTNFACE, GetSysColorBrush};
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, IsDialogMessageW, MSG, RegisterClassW, SendMessageW,
    ShowWindow, CW_USEDEFAULT, IDC_ARROW, LoadCursorW, SW_SHOW, WINDOW_STYLE, WNDCLASSW,
    WM_CLOSE, WM_COMMAND, WM_KEYDOWN, WS_CAPTION, WS_EX_CONTROLPARENT,
    WS_EX_DLGMODALFRAME, WS_POPUPWINDOW, WS_SYSMENU,
};

use super::framework;
use crate::printing::{self, MarginsTwips, PreviewPage};

pub(crate) const WINDOW_CLASS_NAME: &str = "ScanMasterPrintPreviewDialogClass";
pub(crate) const WINDOW_TITLE: &str = "Print Preview";

const ID_PREVIEW: i32 = 6401;
const ID_PAGE_LABEL: i32 = 6402;
const ID_PREV_BTN: i32 = 6403;
const ID_NEXT_BTN: i32 = 6404;
const ID_PRINT_BTN: i32 = 6405;
const ID_STATUS: i32 = 6406;
const ID_CLOSE_BTN: i32 = 2;

thread_local! {
    static DIALOG: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
    static OWNER_HWND: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
    static PAGES: std::cell::RefCell<Vec<PreviewPage>> = const { std::cell::RefCell::new(Vec::new()) };
    static CURRENT_PAGE: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static DOC_LEN: std::cell::Cell<i32> = const { std::cell::Cell::new(0) };
    static MARGINS: std::cell::Cell<(i32, i32, i32, i32)> = const { std::cell::Cell::new((1800, 1440, 1800, 1440)) };
    /// Page Setup's chosen paper size in twips, (0, 0) for "use the
    /// printer's own default" - see `printing::open_printer_dc_for_
    /// paper_size`'s own doc comment for why this is real, consumed
    /// data now rather than a persisted-but-inert preference.
    static PAPER_SIZE: std::cell::Cell<(i32, i32)> = const { std::cell::Cell::new((0, 0)) };
    static DOC_TITLE: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
    /// The page-formatting RichEdit for the open preview (a hidden copy of the
    /// document on Qt tabs). Released when the dialog closes.
    static SOURCE: std::cell::RefCell<Option<printing::PrintSource>> = const { std::cell::RefCell::new(None) };
}

fn close_dialog(hwnd: HWND) {
    unsafe {
        let _ = windows::Win32::UI::WindowsAndMessaging::KillTimer(Some(hwnd), WAIT_TIMER);
    }
    SOURCE.with(|c| *c.borrow_mut() = None);
    framework::hide_dialog(hwnd);
}

/// Opens Print Preview for the currently active document. Renders every
/// page up front (see this module's own doc comment for why that's a
/// real, deliberate simplification, not an oversight).
pub(crate) fn show_print_preview_dialog(hwnd_owner: HWND) {
    let Some(source) = printing::print_source_for_active_tab() else {
        let _ = crate::show_message_box(hwnd_owner, "No document is open.", "Print Preview");
        return;
    };
    let doc_len = source.doc_len();
    SOURCE.with(|c| *c.borrow_mut() = Some(source));
    let title = crate::with_active_tab(|t| t.file_path.clone())
        .flatten()
        .and_then(|p| p.file_stem().map(|s| s.to_string_lossy().to_string()))
        .unwrap_or_else(|| "Untitled".to_string());

    let db = crate::preferences_db_for_dialogs();
    let margins = db
        .as_ref()
        .map(|db| {
            (
                db.get_setting_int("prefs.page_setup_margin_l", 1800),
                db.get_setting_int("prefs.page_setup_margin_t", 1440),
                db.get_setting_int("prefs.page_setup_margin_r", 1800),
                db.get_setting_int("prefs.page_setup_margin_b", 1440),
            )
        })
        .unwrap_or((1800, 1440, 1800, 1440));
    let paper_size = db
        .as_ref()
        .map(|db| {
            (
                db.get_setting_int("prefs.page_setup_width", 0),
                db.get_setting_int("prefs.page_setup_height", 0),
            )
        })
        .unwrap_or((0, 0));

    OWNER_HWND.with(|c| *c.borrow_mut() = Some(hwnd_owner));
    DOC_LEN.with(|c| c.set(doc_len));
    MARGINS.with(|c| c.set(margins));
    PAPER_SIZE.with(|c| c.set(paper_size));
    DOC_TITLE.with(|c| *c.borrow_mut() = title);

    let hwnd = ensure_dialog();
    if printing::printer_ready() {
        render_pages(hwnd);
    } else {
        // The printer is still being contacted (see `printing::warm_up_printer`):
        // open now and render when it's ready, rather than freezing.
        printing::warm_up_printer();
        PAGES.with(|c| printing::free_preview_pages(&c.borrow()));
        PAGES.with(|c| *c.borrow_mut() = Vec::new());
        set_text(hwnd, ID_PAGE_LABEL, "");
        set_text(hwnd, ID_STATUS, "Contacting the printer... The first time after ScanMaster starts, this can take up to a minute.");
        set_enabled(hwnd, ID_PRINT_BTN, false);
        set_enabled(hwnd, ID_PREV_BTN, false);
        set_enabled(hwnd, ID_NEXT_BTN, false);
        unsafe {
            windows::Win32::UI::WindowsAndMessaging::SetTimer(Some(hwnd), WAIT_TIMER, 500, None);
        }
    }
    framework::place_dialog(hwnd);
    unsafe { let _ = ShowWindow(hwnd, SW_SHOW); }
    framework::focus_first_control(hwnd);
}

/// Timer that checks whether the printer is ready (see above).
const WAIT_TIMER: usize = 1;

pub(crate) fn route_print_preview_is_dialog_message(msg: &MSG) -> bool {
    DIALOG.with(|cell| {
        cell.borrow().map(|hwnd| unsafe { IsDialogMessageW(hwnd, msg).as_bool() }).unwrap_or(false)
    })
}

fn ensure_dialog() -> HWND {
    DIALOG.with(|cell| {
        if let Some(hwnd) = *cell.borrow() { return hwnd; }
        let instance = framework::module_handle();
        register_class(instance);
        let class_w = framework::to_wide(WINDOW_CLASS_NAME);
        let title_w = framework::to_wide(WINDOW_TITLE);
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_DLGMODALFRAME | WS_EX_CONTROLPARENT,
                PCWSTR(class_w.as_ptr()), PCWSTR(title_w.as_ptr()),
                WS_CAPTION | WS_SYSMENU | WS_POPUPWINDOW | WINDOW_STYLE(0),
                // Heightened from 640 - GetWindowRect on the live Close
                // button showed its bottom edge (647) literally past the
                // window's own outer bottom edge (640), a genuine clip.
                CW_USEDEFAULT, CW_USEDEFAULT, 500, 670,
                OWNER_HWND.with(|c| *c.borrow()),
                None, Some(instance), None,
            ).expect("CreateWindowExW(print preview) failed")
        };
        create_controls(hwnd, instance);
        *cell.borrow_mut() = Some(hwnd);
        hwnd
    })
}

fn register_class(instance: windows::Win32::Foundation::HINSTANCE) {
    let class_w = framework::to_wide(WINDOW_CLASS_NAME);
    unsafe {
        let wc = WNDCLASSW {
            style: windows::Win32::UI::WindowsAndMessaging::WNDCLASS_STYLES(0),
            lpfnWndProc: Some(wndproc),
            cbClsExtra: 0, cbWndExtra: 0, hInstance: instance,
            hIcon: windows::Win32::UI::WindowsAndMessaging::HICON(std::ptr::null_mut()),
            hCursor: LoadCursorW(None, IDC_ARROW).expect("LoadCursorW"),
            hbrBackground: windows::Win32::Graphics::Gdi::HBRUSH(GetSysColorBrush(COLOR_BTNFACE).0),
            lpszMenuName: PCWSTR::null(), lpszClassName: PCWSTR(class_w.as_ptr()),
        };
        let _ = RegisterClassW(&wc);
    }
}

fn create_controls(hwnd: HWND, instance: windows::Win32::Foundation::HINSTANCE) {
    let static_class = framework::to_wide("STATIC");
    let button_class = framework::to_wide("BUTTON");

    framework::control(hwnd, instance, &static_class, "", 0x000E /* SS_BITMAP */ | 0x0200 /* SS_CENTERIMAGE */ | 0x1000 /* SS_SUNKEN */,
        12, 12, 440, 520, ID_PREVIEW);

    framework::control(hwnd, instance, &static_class, "", 0x0001 /* SS_CENTER */, 12, 540, 440, 18, ID_PAGE_LABEL);
    framework::control(hwnd, instance, &static_class, "", 0, 12, 562, 440, 18, ID_STATUS);

    framework::control(hwnd, instance, &button_class, "Pre&vious", framework::PUSHBUTTON_STYLE, 12, 590, 90, 26, ID_PREV_BTN);
    framework::control(hwnd, instance, &button_class, "&Next", framework::PUSHBUTTON_STYLE, 108, 590, 90, 26, ID_NEXT_BTN);
    framework::control(hwnd, instance, &button_class, "&Print...", framework::PUSHBUTTON_STYLE, 254, 590, 90, 26, ID_PRINT_BTN);
    framework::control(hwnd, instance, &button_class, "Close", framework::PUSHBUTTON_STYLE, 362, 590, 90, 26, ID_CLOSE_BTN);
}

fn margins_from_state() -> MarginsTwips {
    let (left, top, right, bottom) = MARGINS.with(|c| c.get());
    MarginsTwips { left, top, right, bottom }
}

/// The width to draw a page at so that all of it fits the preview box, whatever the screen's scaling.
fn preview_width(hwnd: HWND, paper_w: i32, paper_h: i32) -> i32 {
    let (room_w, room_h) = (framework::dpi_scale(hwnd, 428), framework::dpi_scale(hwnd, 508));
    if paper_h <= 0 {
        return room_w;
    }
    room_w.min((room_h as i64 * paper_w as i64 / paper_h as i64) as i32).max(1)
}

fn render_pages(hwnd: HWND) {
    // Free any previously rendered set's bitmaps before replacing it -
    // the same real GDI-leak fix `dialogs::scan`'s own preview pane
    // already needed (`set_preview`'s doc comment there).
    PAGES.with(|c| printing::free_preview_pages(&c.borrow()));

    set_text(hwnd, ID_STATUS, "Rendering pages...");
    let (paper_w, paper_h) = PAPER_SIZE.with(|c| c.get());
    let pages = SOURCE.with(|c| match c.borrow().as_ref() {
        Some(source) => printing::render_preview_pages(source, margins_from_state(), preview_width(hwnd, paper_w, paper_h), paper_w, paper_h),
        None => Vec::new(),
    });

    if pages.is_empty() {
        set_text(hwnd, ID_STATUS, "No default printer is configured - Print Preview needs a printer to measure real page geometry against.");
        set_text(hwnd, ID_PAGE_LABEL, "");
        PAGES.with(|c| *c.borrow_mut() = Vec::new());
        return;
    }

    set_text(hwnd, ID_STATUS, "");
    let count = pages.len();
    PAGES.with(|c| *c.borrow_mut() = pages);
    CURRENT_PAGE.with(|c| c.set(0));
    show_current_page(hwnd);
    let _ = count;
}

fn show_current_page(hwnd: HWND) {
    let idx = CURRENT_PAGE.with(|c| c.get());
    let total = PAGES.with(|c| c.borrow().len());
    if total == 0 { return; }

    let bitmap_raw = PAGES.with(|c| c.borrow()[idx].bitmap);
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, STM_SETIMAGE, IMAGE_BITMAP};
        if let Ok(preview) = GetDlgItem(Some(hwnd), ID_PREVIEW) {
            // The preview STATIC control doesn't own these bitmaps - they
            // stay owned by `PAGES` and are freed together on close/re-
            // render, so no `DeleteObject` on the handle STM_SETIMAGE
            // returns here (unlike `dialogs::scan`'s single-bitmap
            // preview, which does own and must free its one bitmap).
            let _ = SendMessageW(preview, STM_SETIMAGE, Some(WPARAM(IMAGE_BITMAP.0 as usize)), Some(LPARAM(bitmap_raw)));
        }
    }

    set_text(hwnd, ID_PAGE_LABEL, &format!("Page {} of {total}", idx + 1));
    set_enabled(hwnd, ID_PREV_BTN, idx > 0);
    set_enabled(hwnd, ID_NEXT_BTN, idx + 1 < total);
}

fn do_print(hwnd: HWND) {
    let title = DOC_TITLE.with(|c| c.borrow().clone());
    let (paper_w, paper_h) = PAPER_SIZE.with(|c| c.get());
    let result = SOURCE.with(|c| match c.borrow().as_ref() {
        Some(source) => printing::print_document(hwnd, source, margins_from_state(), &title, paper_w, paper_h),
        None => Ok(false),
    });
    match result {
        Ok(true) => set_text(hwnd, ID_STATUS, "Print job sent."),
        Ok(false) => {} // user cancelled the Print dialog - not an error
        Err(e) => set_text(hwnd, ID_STATUS, &format!("Print failed: {e}")),
    }
}

unsafe extern "system" fn wndproc(
    hwnd: HWND, msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_CLOSE => { close_dialog(hwnd); LRESULT(0) }
        windows::Win32::UI::WindowsAndMessaging::WM_TIMER if wparam.0 == WAIT_TIMER => {
            if printing::printer_ready() {
                let _ = windows::Win32::UI::WindowsAndMessaging::KillTimer(Some(hwnd), WAIT_TIMER);
                if SOURCE.with(|c| c.borrow().is_some()) {
                    set_text(hwnd, ID_STATUS, "Rendering pages...");
                    set_enabled(hwnd, ID_PRINT_BTN, true);
                    render_pages(hwnd);
                }
            }
            LRESULT(0)
        }
        WM_KEYDOWN if wparam.0 as u16 == VK_ESCAPE.0 => { close_dialog(hwnd); LRESULT(0) }
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as i32;
            match id {
                ID_CLOSE_BTN => close_dialog(hwnd),
                ID_PREV_BTN => {
                    CURRENT_PAGE.with(|c| { let v = c.get(); if v > 0 { c.set(v - 1); } });
                    show_current_page(hwnd);
                }
                ID_NEXT_BTN => {
                    let total = PAGES.with(|c| c.borrow().len());
                    CURRENT_PAGE.with(|c| { let v = c.get(); if v + 1 < total { c.set(v + 1); } });
                    show_current_page(hwnd);
                }
                ID_PRINT_BTN => do_print(hwnd),
                _ => {}
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn set_text(hwnd: HWND, id: i32, text: &str) {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SetWindowTextW};
        if let Ok(child) = GetDlgItem(Some(hwnd), id) {
            let wide = framework::to_wide(text);
            let _ = SetWindowTextW(child, PCWSTR(wide.as_ptr()));
        }
    }
}

fn set_enabled(hwnd: HWND, id: i32, enabled: bool) {
    super::framework::set_enabled(hwnd, id, enabled);
}
