//! The page-image viewer (View > Image Only / Both): the page's scan beside
//! (or instead of) its recognised text.
//!
//! From the top: a navigation bar (First, Previous, Next and Last page, Go
//! to page, Two pages, Fit page, Fit width, Zoom in, Zoom out, Hide
//! picture), a heading ("Page 3 of 10" in large type, a line under it about
//! the picture and the zoom), and the picture on a mat, drawn at its true
//! proportions and as large as the pane allows (or zoomed; the mouse wheel
//! moves around a zoomed picture). In Both view a draggable divider on the
//! viewer's left edge sets how much of the window it takes (the Left and
//! Right arrow keys do the same from the keyboard). The buttons send the
//! menu's own commands to the main window, so they act exactly as the menu
//! does. The heading and the picture are only painted: they are not tab
//! stops and a screen reader is not told about them (the editor's text is
//! what is read); every control has a name.
//!
//! System colours throughout, so High Contrast is followed.
//!
//! Pictures are decoded once and kept (the viewer is refreshed on every
//! caret move); it repaints only when the page, the two-page setting, the
//! zoom or its size changes.

use std::cell::{Cell, RefCell};

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreateFontW, CreatePen, DeleteDC, DeleteObject, DrawTextW, EndPaint, FillRect, GetDC, GetSysColor,
    GetSysColorBrush, InvalidateRect, LineTo, MoveToEx, ReleaseDC, SelectObject, SetBkMode, SetStretchBltMode, SetTextColor, StretchDIBits, BITMAPINFO, BITMAPINFOHEADER,
    BI_RGB, COLOR_APPWORKSPACE, COLOR_BTNFACE, COLOR_BTNSHADOW, COLOR_HIGHLIGHT, COLOR_WINDOW, COLOR_WINDOWTEXT, DIB_RGB_COLORS, DT_CALCRECT, DT_CENTER, DT_END_ELLIPSIS,
    DT_LEFT, DT_SINGLELINE, DT_WORDBREAK, HALFTONE, HDC, HGDIOBJ, PAINTSTRUCT, PS_SOLID, SRCCOPY, TRANSPARENT,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetFocus, ReleaseCapture, SetCapture, VK_END, VK_HOME, VK_LEFT, VK_RIGHT};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetClientRect, GetCursorPos, GetDlgItem, GetParent, GetWindowRect, LoadCursorW, PostMessageW, RegisterClassW, SendMessageW, SetCursor,
    SetWindowPos, ShowWindow, BM_SETCHECK, IDC_ARROW, IDC_SIZEWE, SWP_NOACTIVATE, SWP_NOZORDER, SW_HIDE, SW_SHOW, WM_COMMAND, WM_GETFONT, WM_GETDLGCODE, WM_KEYDOWN,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_PAINT, WM_SETCURSOR, WM_SETFOCUS, WM_KILLFOCUS, WM_SIZE, WNDCLASSW, WS_CHILD, WS_CLIPCHILDREN, WS_EX_CLIENTEDGE,
    WS_TABSTOP, WM_ERASEBKGND, WM_MOUSEHWHEEL,
};

use crate::dialogs::framework;

const CLASS_NAME: &str = "ScanMasterPageViewerClass";
const SPLITTER_CLASS: &str = "ScanMasterPageViewerDividerClass";
/// Height of one row of the navigation bar.
const ROW_HEIGHT: i32 = 29;
/// Width of the divider on the viewer's left edge, at 100% scaling.
const SPLITTER_WIDTH: i32 = 7;
const ID_SPLITTER: i32 = 9001;

/// The viewer's share of the window beside the text in Both view, as a
/// percentage of the width the text and the viewer share.
pub(crate) const DEFAULT_WIDTH_PCT: i32 = 45;
pub(crate) const MIN_WIDTH_PCT: i32 = 20;
pub(crate) const MAX_WIDTH_PCT: i32 = 80;

/// The zoom steps of Zoom in and Zoom out, in percent of the picture's own size.
const ZOOM_STEPS: [i32; 12] = [10, 17, 25, 33, 50, 67, 75, 100, 125, 150, 200, 300];
const ZOOM_MAX: i32 = 400;

/// The bar's buttons: (label, command sent to the main window, width at 100%).
fn buttons(ids: &Ids) -> [(&'static str, usize, i32); 10] {
    [
        ("First page", ids.first, 74),
        ("Previous page", ids.previous, 92),
        ("Next page", ids.next, 74),
        ("Last page", ids.last, 72),
        ("Go to page…", ids.go_to, 84),
        ("Fit page", ids.fit_page, 70),
        ("Fit width", ids.fit_width, 76),
        ("Zoom in", ids.zoom_in, 70),
        ("Zoom out", ids.zoom_out, 78),
        ("Hide picture", ids.hide, 96),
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
    pub fit_page: usize,
    pub fit_width: usize,
    pub zoom_in: usize,
    pub zoom_out: usize,
    /// Back to text only.
    pub hide: usize,
    /// Sent to the main window when the divider was moved; it asks `take_split_request`.
    pub split_changed: usize,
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

/// How the picture is sized.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Zoom {
    /// The whole page, as large as the pane allows.
    FitPage,
    /// The page as wide as the pane allows (the rest is reached by scrolling).
    FitWidth,
    /// A percentage of the picture's own size.
    Percent(i32),
}

/// What the divider asks of the main window.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum SplitRequest {
    /// The viewer should be this many pixels wide (dragged).
    Width(i32),
    /// Move the divider by this many percent of the shared width (arrow keys; positive = wider viewer).
    Step(i32),
    /// Back to the default.
    Reset,
}

thread_local! {
    static IDS: Cell<Option<Ids>> = const { Cell::new(None) };
    static SHOWING: RefCell<Showing> = RefCell::new(Showing::default());
    static PICTURES: RefCell<Vec<Picture>> = const { RefCell::new(Vec::new()) };
    /// Height of the navigation bar, which takes more rows in a narrow pane.
    static BAR: Cell<i32> = const { Cell::new(34) };
    static ZOOM: Cell<Zoom> = const { Cell::new(Zoom::FitPage) };
    /// How far a zoomed picture is scrolled, in pixels.
    static SCROLL: Cell<(i32, i32)> = const { Cell::new((0, 0)) };
    static SPLITTABLE: Cell<bool> = const { Cell::new(false) };
    static SPLIT_REQUEST: Cell<Option<SplitRequest>> = const { Cell::new(None) };
    static DRAGGING: Cell<bool> = const { Cell::new(false) };
}

// ---------------------------------------------------------------------------
// The arithmetic, apart from any window so that it can be tested.
// ---------------------------------------------------------------------------

/// The scale (1.0 = the picture's own size) that `zoom` gives a picture of `pic` pixels in a slot of `slot`.
pub(crate) fn scale_for(zoom: Zoom, pic: (i32, i32), slot: (i32, i32)) -> f32 {
    let (pw, ph) = (pic.0.max(1) as f32, pic.1.max(1) as f32);
    let (sw, sh) = (slot.0.max(1) as f32, slot.1.max(1) as f32);
    match zoom {
        Zoom::FitPage => (sw / pw).min(sh / ph),
        Zoom::FitWidth => sw / pw,
        Zoom::Percent(p) => p as f32 / 100.0,
    }
}

/// The next zoom step above (`up`) or below the percentage `current`; `None` at either end.
pub(crate) fn next_zoom_percent(current: i32, up: bool) -> Option<i32> {
    if up {
        ZOOM_STEPS.iter().copied().find(|&s| s > current).or((current < ZOOM_MAX).then_some(ZOOM_MAX))
    } else if current > ZOOM_MAX - 1 && current > *ZOOM_STEPS.last().unwrap_or(&300) {
        ZOOM_STEPS.last().copied()
    } else {
        ZOOM_STEPS.iter().rev().copied().find(|&s| s < current)
    }
}

/// The largest scroll position of a picture of `size` pixels in `slot`.
pub(crate) fn max_scroll(size: (i32, i32), slot: (i32, i32)) -> (i32, i32) {
    ((size.0 - slot.0).max(0), (size.1 - slot.1).max(0))
}

/// "Page 3 of 10" / "Pages 3 and 4 of 10".
pub(crate) fn heading_text(first_number: usize, shown: usize, page_count: usize) -> String {
    match (page_count, shown) {
        (0, _) => String::new(),
        (n, 2) => format!("Pages {} and {} of {n}", first_number, first_number + 1),
        (n, _) => format!("Page {first_number} of {n}"),
    }
}

/// What the line under the heading says: the picture's size and the zoom, or that there is no picture.
pub(crate) fn detail_text(pictures: &[Option<(i32, i32)>], zoom: Zoom, percent: Option<i32>) -> String {
    let zoom_text = match (zoom, percent) {
        (Zoom::FitPage, Some(p)) => format!("whole page, {p}%"),
        (Zoom::FitWidth, Some(p)) => format!("page width, {p}%"),
        (_, Some(p)) => format!("{p}%"),
        (Zoom::FitPage, None) => "whole page".to_string(),
        (Zoom::FitWidth, None) => "page width".to_string(),
        (Zoom::Percent(p), None) => format!("{p}%"),
    };
    match pictures {
        [Some((w, h))] => format!("Scanned picture, {w} × {h} pixels. Zoom: {zoom_text}."),
        [None] | [] => "This page has no scanned picture.".to_string(),
        _ => {
            if pictures.iter().all(Option::is_none) {
                "These pages have no scanned pictures.".to_string()
            } else {
                format!("Zoom: {zoom_text}.")
            }
        }
    }
}

/// The viewer's width for `available` pixels shared with the text, at `pct` percent (kept within the limits).
pub(crate) fn width_for(available: i32, pct: i32) -> i32 {
    let pct = pct.clamp(MIN_WIDTH_PCT, MAX_WIDTH_PCT);
    (available.max(0) * pct / 100).min(available.max(0))
}

/// The percentage of `available` that a viewer `width` pixels wide is.
pub(crate) fn pct_for(available: i32, width: i32) -> i32 {
    if available <= 0 {
        return DEFAULT_WIDTH_PCT;
    }
    ((width as i64 * 100 + available as i64 / 2) / available as i64).clamp(MIN_WIDTH_PCT as i64, MAX_WIDTH_PCT as i64) as i32
}

// ---------------------------------------------------------------------------
// State the main window reads and sets.
// ---------------------------------------------------------------------------

/// What the divider asked for since this was last called.
pub(crate) fn take_split_request() -> Option<SplitRequest> {
    SPLIT_REQUEST.with(Cell::take)
}

pub(crate) fn zoom() -> Zoom {
    ZOOM.with(Cell::get)
}

/// Sets the zoom (back to the top left of the page) and repaints.
pub(crate) fn set_zoom(viewer: HWND, zoom: Zoom) {
    ZOOM.with(|c| c.set(zoom));
    SCROLL.with(|c| c.set((0, 0)));
    invalidate(viewer);
}

/// The zoom now in force as a percentage for the first picture, for stepping from "fit" to a number.
fn effective_percent(viewer: HWND) -> Option<i32> {
    let geo = geometry(viewer)?;
    let (pic, slot) = geo.first_picture()?;
    Some((scale_for(zoom(), pic, slot) * 100.0).round() as i32)
}

/// Zooms in or out by one step; returns what to announce.
pub(crate) fn zoom_step(viewer: HWND, up: bool) -> String {
    let current = effective_percent(viewer).unwrap_or(100);
    match next_zoom_percent(current, up) {
        Some(p) => {
            set_zoom(viewer, Zoom::Percent(p));
            format!("Picture zoom {p} percent.")
        }
        None => if up { format!("Picture zoom is at its largest, {current} percent.") } else { format!("Picture zoom is at its smallest, {current} percent.") },
    }
}

/// Shows or hides the divider (only Both view has one) and lays the bar out again.
pub(crate) fn set_splittable(viewer: HWND, on: bool) {
    SPLITTABLE.with(|c| c.set(on));
    if let Ok(splitter) = unsafe { GetDlgItem(Some(viewer), ID_SPLITTER) } {
        unsafe {
            let _ = ShowWindow(splitter, if on { SW_SHOW } else { SW_HIDE });
        }
    }
    layout(viewer);
    invalidate(viewer);
}

fn invalidate(viewer: HWND) {
    unsafe {
        let _ = InvalidateRect(Some(viewer), None, false);
    }
}

fn splitter_width(viewer: HWND) -> i32 {
    if SPLITTABLE.with(Cell::get) {
        framework::dpi_scale(viewer, SPLITTER_WIDTH)
    } else {
        0
    }
}

// ---------------------------------------------------------------------------
// Layout
// ---------------------------------------------------------------------------

/// The distance from one row of the bar to the next: the usual one, or less when a narrow and short
/// pane has more rows than it can show at that spacing. Never less than a button's height.
fn row_pitch(rows: i32, pane_height: i32, usual: i32, button: i32) -> i32 {
    usual.min(pane_height / rows.max(1)).max(button)
}

/// Lays the bar's controls out left to right, starting a new row when one no longer fits, so that none
/// is cut off in a narrow pane (rows close up in a short one). They keep their order, so Tab moves
/// through them as before.
fn layout(viewer: HWND) {
    let Some(ids) = IDS.with(Cell::get) else { return };
    let mut client = RECT::default();
    unsafe {
        let _ = GetClientRect(viewer, &mut client);
    }
    let s = |v: i32| framework::dpi_scale(viewer, v);
    let left = splitter_width(viewer);
    let mut items: Vec<(i32, i32, i32, i32)> = Vec::new();
    for (i, &(_, id, width)) in buttons(&ids).iter().enumerate() {
        items.push((id as i32, width, 5, 24));
        // "Two pages" sits after the page buttons, before the zoom buttons.
        if i == 4 {
            items.push((ids.two_pages as i32, 86, 7, 20));
        }
    }
    let (mut x, mut row) = (left + s(6), 0);
    // First which row and column each control takes, then how far apart the rows can be.
    let mut placed = Vec::new();
    for (id, width, y, height) in items {
        let w = s(width);
        if x > left + s(6) && x + w > client.right - s(2) {
            x = left + s(6);
            row += 1;
        }
        placed.push((id, x, row, w.min((client.right - x - s(2)).max(0)), y, height));
        x += w + s(6);
    }
    let pitch = row_pitch(row + 1, client.bottom, s(ROW_HEIGHT), s(24));
    for (id, x, row, w, y, height) in placed {
        // Closed-up rows give up the space above the button first.
        let above = s(y).min((pitch - s(height)).max(0));
        if let Ok(control) = unsafe { GetDlgItem(Some(viewer), id) } {
            unsafe {
                let _ = SetWindowPos(control, None, x, row * pitch + above, w, s(height), SWP_NOZORDER | SWP_NOACTIVATE);
            }
        }
    }
    BAR.with(|c| c.set((row + 1) * pitch + s(5)));
    if let Ok(splitter) = unsafe { GetDlgItem(Some(viewer), ID_SPLITTER) } {
        unsafe {
            let _ = SetWindowPos(splitter, None, 0, 0, left.max(1), client.bottom, SWP_NOZORDER | SWP_NOACTIVATE);
        }
    }
}

pub(crate) fn create(parent: HWND, instance: windows::Win32::Foundation::HINSTANCE, ids: Ids) -> HWND {
    IDS.with(|c| c.set(Some(ids)));
    let class = framework::to_wide(CLASS_NAME);
    let splitter_class = framework::to_wide(SPLITTER_CLASS);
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
        let sc = WNDCLASSW {
            lpfnWndProc: Some(splitter_proc),
            hInstance: instance,
            hCursor: LoadCursorW(None, IDC_SIZEWE).unwrap_or_default(),
            lpszClassName: PCWSTR(splitter_class.as_ptr()),
            ..Default::default()
        };
        let _ = RegisterClassW(&sc);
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
        for (label, id, width) in buttons(&ids) {
            framework::control(hwnd, instance, &button, label, framework::PUSHBUTTON_STYLE, 0, 5, width, 24, id as i32);
        }
        framework::control(hwnd, instance, &button, "Two pages", WS_TABSTOP.0 | 0x0002 /* BS_CHECKBOX */, 0, 7, 86, 20, ids.two_pages as i32);
        // The divider: last, so that Tab reaches it after the buttons. Its name is what a screen reader says.
        let _ = CreateWindowExW(
            Default::default(),
            PCWSTR(splitter_class.as_ptr()),
            PCWSTR(framework::to_wide("Divider between the text and the page picture. Left and Right arrow keys move it, Home restores it.").as_ptr()),
            WS_CHILD | WS_TABSTOP,
            0,
            0,
            0,
            0,
            Some(hwnd),
            Some(windows::Win32::UI::WindowsAndMessaging::HMENU(ID_SPLITTER as *mut _)),
            Some(instance),
            None,
        );
        framework::apply_dialog_font(hwnd);
        layout(hwnd);
        hwnd
    }
}

/// Puts keyboard focus on the bar (F6): its first enabled button.
pub(crate) fn focus(viewer: HWND) {
    let Some(ids) = IDS.with(Cell::get) else { return };
    for (_, id, _) in buttons(&ids) {
        if let Ok(button) = unsafe { GetDlgItem(Some(viewer), id as i32) } {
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
    if let Ok(check) = unsafe { GetDlgItem(Some(viewer), ids.two_pages as i32) } {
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
    // A new page starts at the top of the picture.
    if SHOWING.with(|s| s.borrow().pages != showing.pages) {
        SCROLL.with(|c| c.set((0, 0)));
    }
    SHOWING.with(|s| *s.borrow_mut() = showing);
    invalidate(viewer);
}

// ---------------------------------------------------------------------------
// Geometry and painting
// ---------------------------------------------------------------------------

/// Where everything goes in the client area.
struct Geometry {
    /// The mat under the pictures.
    area: RECT,
    /// One slot for each page shown.
    slots: Vec<RECT>,
    /// Each slot's picture size (None = no picture) in pixels.
    sizes: Vec<Option<(i32, i32)>>,
    /// The bottom of the heading block (the top of the mat).
    heading_bottom: i32,
}

impl Geometry {
    fn first_picture(&self) -> Option<((i32, i32), (i32, i32))> {
        self.sizes.iter().zip(&self.slots).find_map(|(s, r)| s.map(|p| (p, (r.right - r.left, r.bottom - r.top))))
    }
}

/// The fonts and the heading's text; the heading's height depends on how the lines wrap.
struct Heading {
    line1: String,
    line2: String,
}

fn heading(sizes: &[Option<(i32, i32)>], percent: Option<i32>) -> Heading {
    let showing = SHOWING.with(|s| s.borrow().clone());
    Heading {
        line1: heading_text(showing.first_number, showing.pages.len(), showing.page_count),
        line2: detail_text(sizes, zoom(), percent),
    }
}

fn big_font(viewer: HWND) -> HGDIOBJ {
    let height = -framework::dpi_scale(viewer, 22);
    let name = framework::to_wide("Segoe UI");
    unsafe { HGDIOBJ(CreateFontW(height, 0, 0, 0, 700, 0, 0, 0, Default::default(), Default::default(), Default::default(), Default::default(), 0, PCWSTR(name.as_ptr())).0) }
}

fn small_font(viewer: HWND) -> HGDIOBJ {
    // The bar's own font (the dialog font).
    let first = IDS.with(Cell::get).and_then(|ids| unsafe { GetDlgItem(Some(viewer), ids.first as i32).ok() });
    let font = first.map(|b| unsafe { SendMessageW(b, WM_GETFONT, None, None).0 }).unwrap_or(0);
    HGDIOBJ(font as *mut _)
}

fn picture_sizes(showing: &Showing) -> Vec<Option<(i32, i32)>> {
    PICTURES.with(|cache| {
        let cache = cache.borrow();
        showing.pages.iter().map(|k| k.as_ref().and_then(|key| cache.iter().find(|p| &p.key == key).map(|p| (p.width, p.height)))).collect()
    })
}

/// Measures the text of `text` wrapped to `width`.
fn text_height(dc: HDC, text: &str, width: i32, flags: windows::Win32::Graphics::Gdi::DRAW_TEXT_FORMAT) -> i32 {
    let mut wide: Vec<u16> = text.encode_utf16().collect();
    let mut r = RECT { left: 0, top: 0, right: width.max(1), bottom: 0 };
    unsafe {
        DrawTextW(dc, &mut wide, &mut r, flags | DT_CALCRECT);
    }
    r.bottom - r.top
}

/// The geometry for the viewer's current size and pictures, measured with `dc` (a screen DC when `None`).
fn geometry_with(viewer: HWND, dc: Option<HDC>) -> Option<Geometry> {
    let mut client = RECT::default();
    unsafe {
        GetClientRect(viewer, &mut client).ok()?;
    }
    let own_dc = if dc.is_none() { Some(unsafe { GetDC(Some(viewer)) }) } else { None };
    let dc = dc.or(own_dc)?;
    let s = |v: i32| framework::dpi_scale(viewer, v);
    let showing = SHOWING.with(|s| s.borrow().clone());
    let sizes = picture_sizes(&showing);
    let left = splitter_width(viewer);
    let bar = BAR.with(Cell::get);
    // The heading: two lines, the second wrapping in a narrow pane.
    let width = (client.right - left - s(24)).max(s(40));
    let old_big = unsafe { SelectObject(dc, big_font(viewer)) };
    let h1 = text_height(dc, &heading_text(showing.first_number, showing.pages.len(), showing.page_count), width, DT_SINGLELINE).max(s(26));
    let big = unsafe { SelectObject(dc, old_big) };
    unsafe {
        let _ = DeleteObject(big);
    }
    let old_small = unsafe { SelectObject(dc, small_font(viewer)) };
    let percent = percent_for_first(&sizes, client, left, bar, h1, viewer);
    let h2 = text_height(dc, &detail_text(&sizes, zoom(), percent), width, DT_WORDBREAK);
    unsafe {
        SelectObject(dc, old_small);
    }
    if let Some(d) = own_dc {
        unsafe {
            ReleaseDC(Some(viewer), d);
        }
    }
    let heading_bottom = bar + s(8) + h1 + s(2) + h2 + s(10);
    let area = RECT { left, top: heading_bottom, right: client.right, bottom: client.bottom };
    let margin = s(12);
    let n = showing.pages.len().max(1) as i32;
    let slot_w = ((area.right - area.left) - margin * (n + 1)) / n;
    let slot_h = (area.bottom - area.top) - margin * 2;
    if slot_w <= 10 || slot_h <= 10 {
        return Some(Geometry { area, slots: Vec::new(), sizes: Vec::new(), heading_bottom });
    }
    let slots = (0..n)
        .map(|i| {
            let l = area.left + margin + i * (slot_w + margin);
            RECT { left: l, top: area.top + margin, right: l + slot_w, bottom: area.top + margin + slot_h }
        })
        .collect();
    Some(Geometry { area, slots, sizes: if sizes.is_empty() { vec![None] } else { sizes }, heading_bottom })
}

fn geometry(viewer: HWND) -> Option<Geometry> {
    geometry_with(viewer, None)
}

/// The zoom as a percentage for the first picture, from a rough slot (the heading's own height is
/// only known after this, so the slot is estimated from the first line's height; the heading line
/// that shows it is rounded and only informs).
fn percent_for_first(sizes: &[Option<(i32, i32)>], client: RECT, left: i32, bar: i32, h1: i32, viewer: HWND) -> Option<i32> {
    let pic = sizes.iter().flatten().next().copied()?;
    let s = |v: i32| framework::dpi_scale(viewer, v);
    let n = sizes.len().max(1) as i32;
    let margin = s(12);
    let slot_w = ((client.right - left) - margin * (n + 1)) / n;
    let top = bar + s(8) + h1 + s(2) + s(18) + s(10);
    let slot_h = (client.bottom - top) - margin * 2;
    Some((scale_for(zoom(), pic, (slot_w, slot_h)) * 100.0).round() as i32)
}

fn paint(hwnd: HWND) {
    unsafe {
        let mut ps = PAINTSTRUCT::default();
        let screen = BeginPaint(hwnd, &mut ps);
        let mut client = RECT::default();
        let _ = GetClientRect(hwnd, &mut client);
        // Everything is drawn off screen and copied once, so that resizing does not flicker.
        let dc = CreateCompatibleDC(Some(screen));
        let bitmap = CreateCompatibleBitmap(screen, client.right.max(1), client.bottom.max(1));
        let old_bitmap = SelectObject(dc, HGDIOBJ(bitmap.0));
        draw(hwnd, dc, client);
        let _ = BitBlt(screen, 0, 0, client.right, client.bottom, Some(dc), 0, 0, SRCCOPY);
        SelectObject(dc, old_bitmap);
        let _ = DeleteObject(HGDIOBJ(bitmap.0));
        let _ = DeleteDC(dc);
        let _ = EndPaint(hwnd, &ps);
    }
}

fn draw(hwnd: HWND, dc: HDC, client: RECT) {
    unsafe {
        let s = |v: i32| framework::dpi_scale(hwnd, v);
        // In high contrast, the user's own text and background colours.
        let contrast = framework::high_contrast();
        let left = splitter_width(hwnd);
        let bar_height = BAR.with(Cell::get);
        FillRect(dc, &RECT { left: 0, top: 0, right: client.right, bottom: bar_height }, GetSysColorBrush(COLOR_BTNFACE));
        let Some(geo) = geometry_with(hwnd, Some(dc)) else { return };
        // The heading block, on the window's own background, with a line under it.
        let head = RECT { left, top: bar_height, right: client.right, bottom: geo.heading_bottom };
        FillRect(dc, &head, GetSysColorBrush(COLOR_WINDOW));
        let pen = CreatePen(PS_SOLID, 1, windows::Win32::Foundation::COLORREF(GetSysColor(COLOR_BTNSHADOW)));
        let old_pen = SelectObject(dc, HGDIOBJ(pen.0));
        let _ = MoveToEx(dc, left, geo.heading_bottom - 1, None);
        let _ = LineTo(dc, client.right, geo.heading_bottom - 1);
        SelectObject(dc, old_pen);
        let _ = DeleteObject(HGDIOBJ(pen.0));
        SetBkMode(dc, TRANSPARENT);
        SetTextColor(dc, windows::Win32::Foundation::COLORREF(GetSysColor(COLOR_WINDOWTEXT)));
        let percent = geo.first_picture().map(|(pic, slot)| (scale_for(zoom(), pic, slot) * 100.0).round() as i32);
        let text = heading(&geo.sizes, percent);
        let width = (client.right - left - s(24)).max(s(40));
        let font = big_font(hwnd);
        let old = SelectObject(dc, font);
        let mut l1: Vec<u16> = text.line1.encode_utf16().collect();
        let h1 = text_height(dc, &text.line1, width, DT_SINGLELINE).max(s(26));
        let mut r1 = RECT { left: left + s(12), top: bar_height + s(8), right: left + s(12) + width, bottom: bar_height + s(8) + h1 };
        DrawTextW(dc, &mut l1, &mut r1, DT_LEFT | DT_SINGLELINE | DT_END_ELLIPSIS);
        SelectObject(dc, old);
        let _ = DeleteObject(font);
        let old = SelectObject(dc, small_font(hwnd));
        let mut l2: Vec<u16> = text.line2.encode_utf16().collect();
        let mut r2 = RECT { left: left + s(12), top: r1.bottom + s(2), right: left + s(12) + width, bottom: geo.heading_bottom - s(4) };
        DrawTextW(dc, &mut l2, &mut r2, DT_LEFT | DT_WORDBREAK);
        SelectObject(dc, old);
        // The mat.
        FillRect(dc, &geo.area, GetSysColorBrush(if contrast { COLOR_WINDOW } else { COLOR_APPWORKSPACE }));
        if geo.slots.is_empty() {
            return;
        }
        SetStretchBltMode(dc, HALFTONE);
        let showing = SHOWING.with(|s| s.borrow().clone());
        let (mut sx, mut sy) = SCROLL.with(Cell::get);
        let zoom_now = zoom();
        for (i, slot) in geo.slots.iter().enumerate() {
            let slot_w = slot.right - slot.left;
            let slot_h = slot.bottom - slot.top;
            let drawn = showing.pages.get(i).and_then(Option::as_ref).is_some_and(|key| {
                PICTURES.with(|cache| {
                    let cache = cache.borrow();
                    let Some(pic) = cache.iter().find(|p| &p.key == key) else { return false };
                    let scale = scale_for(zoom_now, (pic.width, pic.height), (slot_w, slot_h));
                    let (w, h) = (((pic.width as f32 * scale) as i32).max(1), ((pic.height as f32 * scale) as i32).max(1));
                    // Smaller than the slot: centred; larger: scrolled, kept within the picture.
                    let (max_x, max_y) = max_scroll((w, h), (slot_w, slot_h));
                    sx = sx.clamp(0, max_x);
                    sy = sy.clamp(0, max_y);
                    let x = if w <= slot_w { slot.left + (slot_w - w) / 2 } else { slot.left - sx };
                    let y = if h <= slot_h { slot.top + (slot_h - h) / 2 } else { slot.top - sy };
                    // The part of the picture inside the slot, as the source rectangle that gives it.
                    let (vx0, vy0) = (x.max(slot.left), y.max(slot.top));
                    let (vx1, vy1) = ((x + w).min(slot.right), (y + h).min(slot.bottom));
                    if vx1 <= vx0 || vy1 <= vy0 {
                        return true;
                    }
                    let src_x = (((vx0 - x) as f32 / scale) as i32).clamp(0, pic.width - 1);
                    let src_y = (((vy0 - y) as f32 / scale) as i32).clamp(0, pic.height - 1);
                    let src_w = (((vx1 - vx0) as f32 / scale).ceil() as i32).clamp(1, pic.width - src_x);
                    let src_h = (((vy1 - vy0) as f32 / scale).ceil() as i32).clamp(1, pic.height - src_y);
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
                    StretchDIBits(dc, vx0, vy0, vx1 - vx0, vy1 - vy0, src_x, src_y, src_w, src_h, Some(pic.bgra.as_ptr() as *const _), &info, DIB_RGB_COLORS, SRCCOPY);
                    // A thin edge, so that a white page does not melt into a light mat.
                    let edge = windows::Win32::Foundation::COLORREF(GetSysColor(if contrast { COLOR_WINDOWTEXT } else { COLOR_BTNSHADOW }));
                    let pen = CreatePen(PS_SOLID, 1, edge);
                    let old = SelectObject(dc, HGDIOBJ(pen.0));
                    if w <= slot_w && h <= slot_h {
                        let _ = MoveToEx(dc, x - 1, y - 1, None);
                        let _ = LineTo(dc, x + w, y - 1);
                        let _ = LineTo(dc, x + w, y + h);
                        let _ = LineTo(dc, x - 1, y + h);
                        let _ = LineTo(dc, x - 1, y - 1);
                    }
                    SelectObject(dc, old);
                    let _ = DeleteObject(HGDIOBJ(pen.0));
                    true
                })
            });
            if !drawn {
                let mut text: Vec<u16> = "This page has no scanned image".encode_utf16().collect();
                let mut r = *slot;
                SetTextColor(dc, windows::Win32::Foundation::COLORREF(if contrast { GetSysColor(COLOR_WINDOWTEXT) } else { 0x00FF_FFFF }));
                let old = SelectObject(dc, small_font(hwnd));
                // Wrapped, and centred from top to bottom.
                let mut needed = *slot;
                DrawTextW(dc, &mut text, &mut needed, DT_CENTER | DT_WORDBREAK | DT_CALCRECT);
                r.top += ((slot.bottom - slot.top) - (needed.bottom - needed.top)).max(0) / 2;
                DrawTextW(dc, &mut text, &mut r, DT_CENTER | DT_WORDBREAK);
                SelectObject(dc, old);
            }
        }
        SCROLL.with(|c| c.set((sx, sy)));
    }
}

// ---------------------------------------------------------------------------
// Window procedures
// ---------------------------------------------------------------------------

/// Scrolls a zoomed picture by whole wheel notches.
fn scroll_by(viewer: HWND, dx: i32, dy: i32) {
    let (x, y) = SCROLL.with(Cell::get);
    SCROLL.with(|c| c.set(((x + dx).max(0), (y + dy).max(0))));
    invalidate(viewer);
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => {
            paint(hwnd);
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_SIZE => {
            layout(hwnd);
            invalidate(hwnd);
            LRESULT(0)
        }
        WM_MOUSEWHEEL | WM_MOUSEHWHEEL => {
            let delta = ((wparam.0 >> 16) & 0xFFFF) as u16 as i16 as i32;
            let notches = delta / 120;
            let step = framework::dpi_scale(hwnd, 60) * notches;
            let shift = unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetKeyState(0x10) } < 0;
            if msg == WM_MOUSEHWHEEL || shift {
                scroll_by(hwnd, if msg == WM_MOUSEHWHEEL { step } else { -step }, 0);
            } else {
                scroll_by(hwnd, 0, -step);
            }
            LRESULT(0)
        }
        // A button: the main window runs the menu command.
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

fn ask_main(viewer: HWND, request: SplitRequest) {
    SPLIT_REQUEST.with(|c| c.set(Some(request)));
    if let (Some(ids), Ok(main)) = (IDS.with(Cell::get), unsafe { GetParent(viewer) }) {
        unsafe {
            let _ = PostMessageW(Some(main), WM_COMMAND, WPARAM(ids.split_changed), LPARAM(0));
        }
    }
}

unsafe extern "system" fn splitter_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            unsafe {
                let dc = BeginPaint(hwnd, &mut ps);
                let mut r = RECT::default();
                let _ = GetClientRect(hwnd, &mut r);
                FillRect(dc, &r, GetSysColorBrush(COLOR_BTNFACE));
                let focused = GetFocus() == hwnd;
                // A grip: a line down the middle; the highlight colour while it has the keyboard.
                let mid = (r.left + r.right) / 2;
                let colour = if focused { COLOR_HIGHLIGHT } else { COLOR_BTNSHADOW };
                let w = if focused { framework::dpi_scale(hwnd, 3) } else { framework::dpi_scale(hwnd, 1).max(1) };
                FillRect(dc, &RECT { left: mid - w / 2, top: r.top, right: mid - w / 2 + w, bottom: r.bottom }, GetSysColorBrush(colour));
                let _ = EndPaint(hwnd, &ps);
            }
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_SETCURSOR => {
            unsafe {
                SetCursor(LoadCursorW(None, IDC_SIZEWE).ok());
            }
            LRESULT(1)
        }
        WM_SETFOCUS | WM_KILLFOCUS => {
            unsafe {
                let _ = InvalidateRect(Some(hwnd), None, true);
            }
            LRESULT(0)
        }
        // Arrow keys are ours (the dialog manager would otherwise move focus with them).
        WM_GETDLGCODE => LRESULT(0x0001 /* DLGC_WANTARROWS */ as isize),
        WM_KEYDOWN => {
            let viewer = unsafe { GetParent(hwnd) }.unwrap_or_default();
            let key = wparam.0 as u16;
            if key == VK_LEFT.0 {
                ask_main(viewer, SplitRequest::Step(2));
            } else if key == VK_RIGHT.0 {
                ask_main(viewer, SplitRequest::Step(-2));
            } else if key == VK_HOME.0 || key == VK_END.0 {
                ask_main(viewer, SplitRequest::Reset);
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            DRAGGING.with(|c| c.set(true));
            unsafe {
                SetCapture(hwnd);
                let _ = windows::Win32::UI::Input::KeyboardAndMouse::SetFocus(Some(hwnd));
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE if DRAGGING.with(Cell::get) => {
            let viewer = unsafe { GetParent(hwnd) }.unwrap_or_default();
            let mut pt = POINT::default();
            let mut rect = RECT::default();
            unsafe {
                let _ = GetCursorPos(&mut pt);
                let _ = GetWindowRect(viewer, &mut rect);
            }
            // The viewer keeps its right edge; its width is the distance from the pointer to it.
            ask_main(viewer, SplitRequest::Width((rect.right - pt.x).max(0)));
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            DRAGGING.with(|c| c.set(false));
            unsafe {
                let _ = ReleaseCapture();
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bar_rows_close_up_only_when_the_pane_is_too_short() {
        // Room to spare: the usual spacing.
        assert_eq!(row_pitch(3, 600, 48, 36), 48);
        // Eleven rows in 470 pixels: closer, so all of them fit.
        assert!(11 * row_pitch(11, 470, 48, 36) <= 470);
        // Never closer than a button is high.
        assert_eq!(row_pitch(11, 100, 48, 36), 36);
    }

    #[test]
    fn fit_page_keeps_the_proportions_and_fills_one_side() {
        // A tall page in a wide pane is limited by the height; a wide one by the width.
        let s = scale_for(Zoom::FitPage, (1700, 2200), (800, 600));
        assert!((s - 600.0 / 2200.0).abs() < 1e-6);
        let s = scale_for(Zoom::FitPage, (2200, 1700), (800, 900));
        assert!((s - 800.0 / 2200.0).abs() < 1e-6);
        // Fit width ignores the height; a percentage is the picture's own size times it.
        assert!((scale_for(Zoom::FitWidth, (1700, 2200), (850, 100)) - 0.5).abs() < 1e-6);
        assert!((scale_for(Zoom::Percent(150), (100, 100), (10, 10)) - 1.5).abs() < 1e-6);
        // A pane with no room, or a picture with no size, does not divide by zero.
        assert!(scale_for(Zoom::FitPage, (0, 0), (0, 0)).is_finite());
    }

    #[test]
    fn zoom_steps_go_up_and_down_and_stop_at_the_ends() {
        assert_eq!(next_zoom_percent(100, true), Some(125));
        assert_eq!(next_zoom_percent(100, false), Some(75));
        assert_eq!(next_zoom_percent(37, true), Some(50));
        assert_eq!(next_zoom_percent(37, false), Some(33));
        assert_eq!(next_zoom_percent(300, true), Some(400));
        assert_eq!(next_zoom_percent(400, true), None);
        assert_eq!(next_zoom_percent(400, false), Some(300));
        assert_eq!(next_zoom_percent(10, false), None);
        // From a fit that is tiny (a small pane) one step still moves.
        assert_eq!(next_zoom_percent(8, true), Some(10));
    }

    #[test]
    fn scrolling_stops_at_the_pictures_edges() {
        assert_eq!(max_scroll((1000, 3000), (800, 600)), (200, 2400));
        assert_eq!(max_scroll((500, 400), (800, 600)), (0, 0));
    }

    #[test]
    fn the_heading_says_which_pages_and_what_is_shown() {
        assert_eq!(heading_text(2, 1, 5), "Page 2 of 5");
        assert_eq!(heading_text(2, 2, 5), "Pages 2 and 3 of 5");
        assert_eq!(heading_text(1, 1, 0), "");
        assert_eq!(detail_text(&[Some((1700, 2200))], Zoom::FitPage, Some(30)), "Scanned picture, 1700 × 2200 pixels. Zoom: whole page, 30%.");
        assert_eq!(detail_text(&[Some((1700, 2200))], Zoom::Percent(150), Some(150)), "Scanned picture, 1700 × 2200 pixels. Zoom: 150%.");
        assert_eq!(detail_text(&[None], Zoom::FitPage, None), "This page has no scanned picture.");
        assert_eq!(detail_text(&[None, None], Zoom::FitPage, None), "These pages have no scanned pictures.");
        assert_eq!(detail_text(&[Some((10, 10)), None], Zoom::FitWidth, Some(40)), "Zoom: page width, 40%.");
    }

    #[test]
    fn the_divider_width_is_kept_within_limits_and_converts_both_ways() {
        assert_eq!(width_for(1000, 45), 450);
        assert_eq!(width_for(1000, 5), 200);
        assert_eq!(width_for(1000, 99), 800);
        assert_eq!(width_for(-5, 45), 0);
        assert_eq!(pct_for(1000, 450), 45);
        assert_eq!(pct_for(1000, 10), MIN_WIDTH_PCT);
        assert_eq!(pct_for(1000, 990), MAX_WIDTH_PCT);
        assert_eq!(pct_for(0, 100), DEFAULT_WIDTH_PCT);
        // Dragging to a width and converting back lands on the same width (within a pixel's rounding).
        let w = width_for(1234, pct_for(1234, 567));
        assert!((w - 567).abs() <= 7);
    }
}
