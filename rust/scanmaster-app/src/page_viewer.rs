//! The page-image viewer (View > Image Only / Both): a navigation bar
//! (First, Previous, Next and Last page, Go to page, "Two pages" and the
//! page number) over the page's scan, drawn at its true proportions, or two
//! pages side by side. The buttons send the Pages menu's own commands to the
//! main window, so they move the cursor exactly as the menu does.
//!
//! Pictures are decoded once and kept (the viewer is refreshed on every
//! caret move); it repaints only when the page, the two-page setting or its
//! size changes.

use std::cell::{Cell, RefCell};

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, DrawTextW, EndPaint, FillRect, GetSysColorBrush, InvalidateRect, SetBkMode, SetStretchBltMode, SetTextColor, StretchDIBits, BITMAPINFO,
    BITMAPINFOHEADER, BI_RGB, COLOR_APPWORKSPACE, COLOR_BTNFACE, DIB_RGB_COLORS, DT_CENTER, DT_SINGLELINE, DT_VCENTER, HALFTONE, PAINTSTRUCT, SRCCOPY,
    TRANSPARENT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetClientRect, GetParent, LoadCursorW, PostMessageW, RegisterClassW, SendMessageW, BM_SETCHECK, IDC_ARROW,
    WM_COMMAND, WM_PAINT, WM_SIZE, WNDCLASSW, WS_CHILD, WS_CLIPCHILDREN, WS_EX_CLIENTEDGE, WS_TABSTOP,
};

use crate::dialogs::framework;

const CLASS_NAME: &str = "ScanMasterPageViewerClass";
/// Height of the navigation bar.
const BAR_HEIGHT: i32 = 34;
const ID_PAGE_LABEL: i32 = 1;

/// The bar's buttons: (label, command sent to the main window, width).
fn buttons(ids: &Ids) -> [(&'static str, usize, i32); 5] {
    [
        ("First page", ids.first, 74),
        ("Previous page", ids.previous, 92),
        ("Next page", ids.next, 74),
        ("Last page", ids.last, 72),
        ("Go to page…", ids.go_to, 84),
    ]
}

/// The main window's command IDs the bar uses.
#[derive(Clone, Copy)]
pub(crate) struct Ids {
    pub first: usize,
    pub previous: usize,
    pub next: usize,
    pub last: usize,
    pub go_to: usize,
    pub two_pages: usize,
}

/// One decoded page picture, as top-down BGRA.
struct Picture {
    key: String,
    width: i32,
    height: i32,
    bgra: Vec<u8>,
}

/// What the viewer shows: each page's picture key (None = no scan for that
/// page), the first page's number and the page count.
#[derive(Clone, PartialEq, Default)]
pub(crate) struct Showing {
    pub pages: Vec<Option<String>>,
    pub first_number: usize,
    pub page_count: usize,
}

thread_local! {
    static IDS: Cell<Option<Ids>> = const { Cell::new(None) };
    static SHOWING: RefCell<Showing> = RefCell::new(Showing::default());
    static PICTURES: RefCell<Vec<Picture>> = const { RefCell::new(Vec::new()) };
}

pub(crate) fn create(parent: HWND, instance: windows::Win32::Foundation::HINSTANCE, ids: Ids) -> HWND {
    IDS.with(|c| c.set(Some(ids)));
    let class = framework::to_wide(CLASS_NAME);
    unsafe {
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: instance,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            hbrBackground: GetSysColorBrush(COLOR_APPWORKSPACE),
            lpszClassName: PCWSTR(class.as_ptr()),
            ..Default::default()
        };
        let _ = RegisterClassW(&wc);
        // CONTROLPARENT: Tab moves between the bar's buttons.
        let hwnd = CreateWindowExW(
            WS_EX_CLIENTEDGE | windows::Win32::UI::WindowsAndMessaging::WS_EX_CONTROLPARENT,
            PCWSTR(class.as_ptr()),
            PCWSTR(framework::to_wide("Page image").as_ptr()),
            WS_CHILD | WS_CLIPCHILDREN,
            0,
            0,
            0,
            0,
            Some(parent),
            None,
            Some(instance),
            None,
        )
        .expect("CreateWindowExW(page viewer) failed");
        let button = framework::to_wide("BUTTON");
        let static_class = framework::to_wide("STATIC");
        let mut x = 6;
        for (label, id, width) in buttons(&ids) {
            framework::control(hwnd, instance, &button, label, framework::PUSHBUTTON_STYLE, x, 5, width, 24, id as i32);
            x += width + 4;
        }
        framework::control(hwnd, instance, &button, "Two pages", WS_TABSTOP.0 | 0x0002 /* BS_CHECKBOX */, x + 6, 7, 86, 20, ids.two_pages as i32);
        framework::control(hwnd, instance, &static_class, "", 0, x + 98, 9, 160, 18, ID_PAGE_LABEL);
        framework::apply_dialog_font(hwnd);
        hwnd
    }
}

/// Puts keyboard focus on the bar (F6): its first enabled button.
pub(crate) fn focus(viewer: HWND) {
    let Some(ids) = IDS.with(Cell::get) else { return };
    for (_, id, _) in buttons(&ids) {
        if let Ok(button) = unsafe { windows::Win32::UI::WindowsAndMessaging::GetDlgItem(Some(viewer), id as i32) } {
            if unsafe { windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled(button).as_bool() } {
                unsafe {
                    let _ = windows::Win32::UI::Input::KeyboardAndMouse::SetFocus(Some(button));
                }
                return;
            }
        }
    }
}

/// Ticks or clears the bar's "Two pages" box.
pub(crate) fn set_two_pages_check(viewer: HWND, on: bool) {
    let Some(ids) = IDS.with(Cell::get) else { return };
    if let Ok(check) = unsafe { windows::Win32::UI::WindowsAndMessaging::GetDlgItem(Some(viewer), ids.two_pages as i32) } {
        unsafe {
            SendMessageW(check, BM_SETCHECK, Some(WPARAM(usize::from(on))), None);
        }
    }
}

/// Shows these pages; repaints only if something changed. `fetch` gives a
/// picture's bytes, asked only for pictures not decoded yet.
pub(crate) fn show(viewer: HWND, showing: Showing, fetch: impl Fn(&str) -> Option<Vec<u8>>) {
    if SHOWING.with(|s| *s.borrow() == showing) {
        return;
    }
    PICTURES.with(|cache| {
        let mut cache = cache.borrow_mut();
        for key in showing.pages.iter().flatten() {
            if cache.iter().any(|p| &p.key == key) {
                continue;
            }
            let Some(bytes) = fetch(key) else { continue };
            if let Ok(img) = image::load_from_memory(&bytes) {
                let rgba = img.to_rgba8();
                let (w, h) = rgba.dimensions();
                let mut bgra = rgba.into_raw();
                for px in bgra.chunks_exact_mut(4) {
                    px.swap(0, 2);
                }
                cache.push(Picture { key: key.clone(), width: w as i32, height: h as i32, bgra });
            }
        }
        // Keep the shown pictures and a few recent ones.
        while cache.len() > 6 {
            match cache.iter().position(|p| !showing.pages.iter().flatten().any(|k| k == &p.key)) {
                Some(i) => {
                    cache.remove(i);
                }
                None => break,
            }
        }
    });
    // "Page 3 of 10" / "Pages 3 and 4 of 10".
    let label = match (showing.page_count, showing.pages.len()) {
        (0, _) => String::new(),
        (n, 2) => format!("Pages {} and {} of {n}", showing.first_number, showing.first_number + 1),
        (n, _) => format!("Page {} of {n}", showing.first_number),
    };
    if let Ok(l) = unsafe { windows::Win32::UI::WindowsAndMessaging::GetDlgItem(Some(viewer), ID_PAGE_LABEL) } {
        framework::set_control_text(l, &label);
    }
    SHOWING.with(|s| *s.borrow_mut() = showing);
    unsafe {
        let _ = InvalidateRect(Some(viewer), None, true);
    }
}

fn paint(hwnd: HWND) {
    unsafe {
        let mut ps = PAINTSTRUCT::default();
        let dc = BeginPaint(hwnd, &mut ps);
        let mut client = RECT::default();
        let _ = GetClientRect(hwnd, &mut client);
        // The bar's background, then the page area.
        let bar = RECT { left: 0, top: 0, right: client.right, bottom: BAR_HEIGHT };
        FillRect(dc, &bar, GetSysColorBrush(COLOR_BTNFACE));
        let area = RECT { left: 0, top: BAR_HEIGHT, right: client.right, bottom: client.bottom };
        FillRect(dc, &area, GetSysColorBrush(COLOR_APPWORKSPACE));
        let showing = SHOWING.with(|s| s.borrow().clone());
        let n = showing.pages.len().max(1) as i32;
        let margin = 10;
        let slot_w = ((area.right - area.left) - margin * (n + 1)) / n;
        let slot_h = (area.bottom - area.top) - margin * 2;
        if slot_w > 10 && slot_h > 10 {
            SetStretchBltMode(dc, HALFTONE);
            SetBkMode(dc, TRANSPARENT);
            for (i, page) in showing.pages.iter().enumerate() {
                let slot = RECT {
                    left: area.left + margin + i as i32 * (slot_w + margin),
                    top: area.top + margin,
                    right: area.left + margin + i as i32 * (slot_w + margin) + slot_w,
                    bottom: area.top + margin + slot_h,
                };
                let drawn = page.as_ref().is_some_and(|key| {
                    PICTURES.with(|cache| {
                        let cache = cache.borrow();
                        let Some(pic) = cache.iter().find(|p| &p.key == key) else { return false };
                        // Fit, keeping the picture's proportions, centred.
                        let scale = (slot_w as f32 / pic.width as f32).min(slot_h as f32 / pic.height as f32);
                        let (w, h) = ((pic.width as f32 * scale) as i32, (pic.height as f32 * scale) as i32);
                        let (x, y) = (slot.left + (slot_w - w) / 2, slot.top + (slot_h - h) / 2);
                        let info = BITMAPINFO {
                            bmiHeader: BITMAPINFOHEADER {
                                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                                biWidth: pic.width,
                                biHeight: -pic.height,
                                biPlanes: 1,
                                biBitCount: 32,
                                biCompression: BI_RGB.0,
                                ..Default::default()
                            },
                            ..Default::default()
                        };
                        StretchDIBits(dc, x, y, w, h, 0, 0, pic.width, pic.height, Some(pic.bgra.as_ptr() as *const _), &info, DIB_RGB_COLORS, SRCCOPY);
                        true
                    })
                });
                if !drawn {
                    let mut text = framework::to_wide("This page has no scanned image")[..].to_vec();
                    text.pop();
                    let mut r = slot;
                    SetTextColor(dc, windows::Win32::Foundation::COLORREF(0x00FF_FFFF));
                    DrawTextW(dc, &mut text, &mut r, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
                }
            }
        }
        let _ = EndPaint(hwnd, &ps);
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => {
            paint(hwnd);
            LRESULT(0)
        }
        WM_SIZE => {
            unsafe {
                let _ = InvalidateRect(Some(hwnd), None, true);
            }
            LRESULT(0)
        }
        // A button: the main window runs the Pages menu command.
        WM_COMMAND if lparam.0 != 0 => {
            if let Ok(main) = unsafe { GetParent(hwnd) } {
                unsafe {
                    let _ = PostMessageW(Some(main), WM_COMMAND, WPARAM(wparam.0 & 0xFFFF), LPARAM(0));
                }
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}
