//! Shared scaffolding for every Win32 dialog built by the ScanMaster Rust
//! rewrite. Lifted out of `main.rs` so each dialog stops open-coding the same
//! `CreateWindowExW` + thread_local + `IsDialogMessageW` boilerplate.
//!
//! Conventions enforced (every dialog follows these — see
//! `plan-v2.22-phase1-dialogs.md` Tier 1 item 1):
//!
//! - `WS_EX_DLGMODALFRAME | WS_EX_CONTROLPARENT` extended style — makes the
//!   dialog behave correctly with `IsDialogMessageW` (Tab/Enter/Escape).
//! - One "Close" / "Cancel" button with `id == IDCANCEL (2)` — the only value
//!   for which `IsDialogMessageW` routes Escape correctly. `find_replace` was
//!   the original test case; see the explicit IDCANCEL comment in its wndproc.
//! - `hbrBackground = GetSysColorBrush(COLOR_BTNFACE)` — a hand-built dialog
//!   without a background brush renders as unpainted/black. Same finding
//!   `main.rs::register_find_replace_class` documents.
//! - Lazily create once, then `ShowWindow(SW_HIDE)` on Close/Escape — never
//!   destroy — so reopening keeps the last search text. Use `LazyDialog`.
//!
//! Per-dialog state structs (control handles, per-session data) live in the
//! dialog's own file with a private `thread_local!` so the wndproc can read
//! them. `LazyDialog` handles only the window handle itself.

use std::cell::OnceCell;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{BST_CHECKED, BST_UNCHECKED};
use windows::Win32::UI::WindowsAndMessaging::{
    BM_GETCHECK, BM_SETCHECK, CreateWindowExW, GetWindowTextW, HMENU, SendMessageW, SetWindowTextW,
    WINDOW_STYLE, WS_BORDER, WS_CHILD, WS_TABSTOP, WS_VISIBLE,
};

/// Convert a `&str` to a null-terminated UTF-16 buffer for Win32 wide APIs.
/// Duplicated from `main.rs::to_wide` (also a 3-line helper) to keep this
/// module self-contained; the two copies are trivial and not worth a
/// `pub(crate)` cross-module dependency for the dialog framework's sake.
/// Runs a dialog action so that a bug in it shows a message instead of
/// aborting the program: window procedures are `extern "system"`, so a panic
/// inside one cannot unwind and would kill ScanMaster with every open
/// document. Returns false when the action panicked.
pub(crate) fn guard_action(hwnd: HWND, what: &str, action: impl FnOnce()) -> bool {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(action)) {
        Ok(()) => true,
        Err(payload) => {
            let detail = payload
                .downcast_ref::<&str>()
                .map(|s| s.to_string())
                .or_else(|| payload.downcast_ref::<String>().cloned())
                .unwrap_or_else(|| "unknown error".to_string());
            let text = format!("{what} hit an unexpected error and was stopped. Your documents are untouched.

{detail}");
            unsafe {
                use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};
                let _ = MessageBoxW(Some(hwnd), PCWSTR(to_wide(&text).as_ptr()), PCWSTR(to_wide("ScanMaster").as_ptr()), MB_OK | MB_ICONERROR);
            }
            false
        }
    }
}

pub(crate) fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Result of `BM_GETCHECK` translated to a real bool. Lifted from
/// `main.rs::is_checked` — every checkbox in every dialog uses this.
pub(crate) fn is_checked(hwnd: HWND) -> bool {
    let state = unsafe { SendMessageW(hwnd, BM_GETCHECK, Some(WPARAM(0)), Some(LPARAM(0))) };
    state.0 as u32 == BST_CHECKED.0 as u32
}

/// Read an `EDIT`/`STATIC` control's text. Lifted from
/// `main.rs::get_control_text`.
pub(crate) fn get_control_text(hwnd: HWND) -> String {
    // Sized to the control's text (was a fixed 512-unit buffer, silently
    // truncating anything longer - e.g. multi-line prompt boxes).
    let len = unsafe { windows::Win32::UI::WindowsAndMessaging::GetWindowTextLengthW(hwnd) }.max(0) as usize;
    let mut buf = vec![0u16; len + 1];
    let got = unsafe { GetWindowTextW(hwnd, &mut buf) }.max(0) as usize;
    String::from_utf16_lossy(&buf[..got.min(len)])
}

/// Write text to a `STATIC`/`EDIT` control. The 512-char buffer in
/// `get_control_text` is a deliberate mirror of the C# app's Find dialog
/// `MaxLength="512"` — search/replacement strings are typed by humans, not
/// pasted, so 512 is plenty.
pub(crate) fn set_control_text(hwnd: HWND, text: &str) {
    let wide = to_wide(text);
    unsafe {
        let _ = SetWindowTextW(hwnd, PCWSTR(wide.as_ptr()));
    }
}

/// Set the keyboard-checked state of a checkbox control.
pub(crate) fn set_checked(hwnd: HWND, on: bool) {
    // Real bug fixed here: BST_UNCHECKED is 0, not 1 - the old `else { 1 }`
    // branch set BST_CHECKED's own value (1) for BOTH true and false, so
    // every `set_checked(hwnd, false)` call in every dialog silently
    // checked the control instead of unchecking it. Confirmed live via
    // Sort Lines: the Ascending/Descending radios both ended up
    // unchecked and the case-sensitivity checkbox ended up checked -
    // the opposite of the requested defaults.
    let cmd = if on { BST_CHECKED.0 as usize } else { BST_UNCHECKED.0 as usize };
    unsafe {
        let _ = SendMessageW(
            hwnd,
            BM_SETCHECK,
            Some(WPARAM(cmd)),
            Some(LPARAM(0)),
        );
    }
}

/// Sets keyboard focus to the first `WS_TABSTOP` child control in `hwnd`.
///
/// **Real, systemic bug fixed here**: every one of this app's ~47 hand-
/// built dialogs (`CreateWindowExW` in a loop, not a real dialog
/// template) called `ShowWindow(hwnd, SW_SHOW)` and nothing else. A real
/// `DialogBoxParam`-based dialog gets its initial control focus for
/// free, via `WM_INITDIALOG`'s default handling - these hand-built
/// windows never receive that message at all, so focus was silently
/// left wherever it happened to be (in practice, the *frame* window
/// itself, or worse, a control in whatever window was focused before the
/// dialog opened - real user report: "focus is not in any proper
/// control, it seems to be in the frame", and Tab navigation not working
/// reliably until switching applications and back, since
/// `IsDialogMessageW`'s Tab handling depends on `GetFocus()` already
/// being *inside* the dialog's own window tree). Call this once, right
/// after `ShowWindow(hwnd, SW_SHOW)`, in every dialog's own show
/// function - matches what `LazyDialog::get_or_create`'s own doc comment
/// already anticipated ("callers compose with `show_dialog` so the
/// focus target can be set in the same step") but which no dialog
/// besides `find_replace.rs` (the one `LazyDialog` caller, which sets
/// focus explicitly itself) ever actually did.
pub(crate) fn focus_first_control(hwnd: HWND) {
    place_dialog(hwnd);
    unsafe {
        use windows::Win32::UI::Input::KeyboardAndMouse::SetFocus;
        use windows::Win32::UI::WindowsAndMessaging::GetNextDlgTabItem;
        if let Ok(first) = GetNextDlgTabItem(hwnd, None, false) {
            let _ = SetFocus(Some(first));
        }
    }
}

const FOCUS_SUBCLASS_ID: usize = 0x464F_4353; // "FOCS"

/// Makes the dialog give focus back to the control that had it whenever it
/// becomes active again - after a message box or another dialog it opened
/// closes, or on Alt+Tab back. Real dialogs (DefDlgProc) do this; these
/// dialogs are plain windows, whose default handling puts focus on the
/// window itself, so the screen reader said just the title and Tab
/// started over (e.g. after "Loaded N models", focus was no longer on the
/// model list). Installed by `place_dialog`; safe to call repeatedly.
pub(crate) fn remember_focus(hwnd: HWND) {
    unsafe {
        let _ = windows::Win32::UI::Shell::SetWindowSubclass(hwnd, Some(focus_subclass_proc), FOCUS_SUBCLASS_ID, 0);
    }
}

unsafe extern "system" fn focus_subclass_proc(
    hwnd: HWND,
    msg: u32,
    wparam: windows::Win32::Foundation::WPARAM,
    lparam: windows::Win32::Foundation::LPARAM,
    _id: usize,
    _data: usize,
) -> windows::Win32::Foundation::LRESULT {
    use windows::Win32::Foundation::{HANDLE, LRESULT};
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetFocus, IsWindowEnabled, SetFocus};
    use windows::Win32::UI::WindowsAndMessaging::{GetPropW, IsChild, IsWindowVisible, RemovePropW, SetPropW, WM_ACTIVATE, WM_NCDESTROY, WM_SETFOCUS};
    let focus_prop = windows::core::w!("ScanMasterSavedFocus");
    let saved = || -> Option<HWND> {
        let h = HWND(unsafe { GetPropW(hwnd, focus_prop) }.0);
        (!h.0.is_null() && unsafe { IsChild(hwnd, h).as_bool() && IsWindowVisible(h).as_bool() && IsWindowEnabled(h).as_bool() }).then_some(h)
    };
    match msg {
        WM_ACTIVATE if wparam.0 & 0xFFFF == 0 /* WA_INACTIVE */ => {
            let focus = unsafe { GetFocus() };
            if !focus.0.is_null() && unsafe { IsChild(hwnd, focus).as_bool() } {
                let _ = unsafe { SetPropW(hwnd, focus_prop, Some(HANDLE(focus.0))) };
            }
        }
        WM_ACTIVATE => {
            let result = unsafe { windows::Win32::UI::Shell::DefSubclassProc(hwnd, msg, wparam, lparam) };
            if let Some(child) = saved() {
                let _ = unsafe { SetFocus(Some(child)) };
                return LRESULT(0);
            }
            return result;
        }
        WM_SETFOCUS => {
            if let Some(child) = saved() {
                let _ = unsafe { SetFocus(Some(child)) };
                return LRESULT(0);
            }
        }
        // Late contents (voices, file names, messages) are fitted as they arrive.
        0x0113 /* WM_TIMER */ if wparam.0 == FIT_TIMER => {
            if unsafe { IsWindowVisible(hwnd) }.as_bool() {
                fit_contents(hwnd);
                follow_focus(hwnd);
            }
            return LRESULT(0);
        }
        // The window's own scroll bars (a slider's messages carry its handle).
        0x0114 | 0x0115 if lparam.0 == 0 && scrolled_height(hwnd) != 0 => {
            on_scroll(hwnd, msg == 0x0115, (wparam.0 & 0xFFFF) as u32);
            return LRESULT(0);
        }
        0x020A /* WM_MOUSEWHEEL */ if scrolled_height(hwnd) != 0 => {
            let turn = ((wparam.0 >> 16) & 0xFFFF) as u16 as i16 as i32;
            let (x, y) = scroll_offset(hwnd);
            scroll_to(hwnd, x, y - turn * dpi_scale(hwnd, 48) / 120);
            return LRESULT(0);
        }
        0x02E0 /* WM_DPICHANGED */ => {
            let suggested = unsafe { *(lparam.0 as *const windows::Win32::Foundation::RECT) };
            move_to(hwnd, suggested.left, suggested.top, suggested.right - suggested.left, suggested.bottom - suggested.top);
            place_dialog(hwnd);
            return LRESULT(0);
        }
        WM_NCDESTROY => {
            let _ = unsafe { RemovePropW(hwnd, focus_prop) };
            let _ = unsafe { windows::Win32::UI::Shell::RemoveWindowSubclass(hwnd, Some(focus_subclass_proc), FOCUS_SUBCLASS_ID) };
        }
        _ => {}
    }
    unsafe { windows::Win32::UI::Shell::DefSubclassProc(hwnd, msg, wparam, lparam) }
}

/// Whether Windows is in high contrast: custom colours are then left out.
pub(crate) fn high_contrast() -> bool {
    use windows::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
    use windows::Win32::UI::WindowsAndMessaging::{SystemParametersInfoW, SPI_GETHIGHCONTRAST, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS};
    // For the layout check.
    if std::env::var_os("SCANMASTER_TEST_HIGH_CONTRAST").is_some() {
        return true;
    }
    let mut info = HIGHCONTRASTW { cbSize: std::mem::size_of::<HIGHCONTRASTW>() as u32, ..Default::default() };
    let read = unsafe { SystemParametersInfoW(SPI_GETHIGHCONTRAST, info.cbSize, Some(&mut info as *mut _ as *mut _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)) };
    read.is_ok() && info.dwFlags.contains(HCF_HIGHCONTRASTON)
}

/// A percentage from the environment: the layout check (`scripts/layout-check.py`) simulates display
/// scaling and text size with these, without changing anything on the computer.
fn test_percent(name: &str) -> Option<i32> {
    std::env::var(name).ok()?.trim().parse().ok().filter(|p| (50..=400).contains(p))
}

/// How much bigger than normal the user wants text, in percent: Windows' "Text size" setting
/// (Settings > Accessibility), or a larger message font set the older way, whichever is more.
/// Windows applies neither to windows laid out by hand, so the dialogs do it themselves.
pub(crate) fn text_percent() -> i32 {
    static PERCENT: std::sync::OnceLock<i32> = std::sync::OnceLock::new();
    *PERCENT.get_or_init(|| {
        if let Some(p) = test_percent("SCANMASTER_TEST_TEXT_SCALE") {
            return p;
        }
        let mut factor = 100u32;
        let mut size = std::mem::size_of::<u32>() as u32;
        unsafe {
            use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
            let _ = RegGetValueW(
                HKEY_CURRENT_USER,
                windows::core::w!("Software\\Microsoft\\Accessibility"),
                windows::core::w!("TextScaleFactor"),
                RRF_RT_REG_DWORD,
                None,
                Some(&mut factor as *mut _ as *mut _),
                Some(&mut size),
            );
        }
        // The message font at 100% display scaling is normally 12 pixels high (Segoe UI 9 point).
        let font = message_font(96).map_or(100, |f| f.lfHeight.abs() * 100 / 12);
        (factor as i32).max(font).clamp(100, 250)
    })
}

fn message_font(dpi: u32) -> Option<windows::Win32::Graphics::Gdi::LOGFONTW> {
    use windows::Win32::UI::HiDpi::SystemParametersInfoForDpi;
    use windows::Win32::UI::WindowsAndMessaging::{NONCLIENTMETRICSW, SPI_GETNONCLIENTMETRICS};
    let mut metrics = NONCLIENTMETRICSW { cbSize: std::mem::size_of::<NONCLIENTMETRICSW>() as u32, ..Default::default() };
    unsafe { SystemParametersInfoForDpi(SPI_GETNONCLIENTMETRICS.0, metrics.cbSize, Some(&mut metrics as *mut _ as *mut _), 0, dpi).ok()? };
    Some(metrics.lfMessageFont)
}

/// The dots per inch a window's contents are laid out for: its display scaling, enlarged by the
/// user's text size. 96 is a normal screen with normal text.
pub(crate) fn ui_dpi(hwnd: HWND) -> i32 {
    use windows::Win32::UI::HiDpi::GetDpiForWindow;
    let display = match test_percent("SCANMASTER_TEST_DPI") {
        Some(percent) => 96 * percent / 100,
        None => unsafe { GetDpiForWindow(hwnd) }.max(96) as i32,
    };
    display * text_percent() / 100
}

/// Fonts made by `dialog_font`, one per size.
static FONTS: std::sync::Mutex<Vec<(i32, isize)>> = std::sync::Mutex::new(Vec::new());

/// The standard Windows dialog font (the message font, Segoe UI on current Windows) at `dpi` (see
/// `ui_dpi`), created once for each size.
fn dialog_font(dpi: i32) -> windows::Win32::Graphics::Gdi::HFONT {
    use windows::Win32::Graphics::Gdi::{CreateFontIndirectW, HFONT};
    let mut fonts = FONTS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, font)) = fonts.iter().find(|(d, _)| *d == dpi) {
        return HFONT(*font as *mut _);
    }
    let Some(mut face) = message_font(96) else { return HFONT::default() };
    face.lfHeight = -((12 * dpi + 48) / 96);
    face.lfWidth = 0;
    let font = unsafe { CreateFontIndirectW(&face) };
    fonts.push((dpi, font.0 as isize));
    font
}

/// The dialog font sized for `hwnd`, for windows that set fonts themselves (the main window's panes).
pub(crate) fn font_for(hwnd: HWND) -> windows::Win32::Graphics::Gdi::HFONT {
    dialog_font(ui_dpi(hwnd))
}

fn class_name(hwnd: HWND) -> String {
    let mut class = [0u16; 64];
    let n = unsafe { windows::Win32::UI::WindowsAndMessaging::GetClassNameW(hwnd, &mut class) };
    String::from_utf16_lossy(&class[..n.max(0) as usize]).to_ascii_lowercase()
}

fn children(hwnd: HWND) -> Vec<HWND> {
    use windows::Win32::UI::WindowsAndMessaging::{GetWindow, GW_CHILD, GW_HWNDNEXT};
    let mut all = Vec::new();
    let mut child = unsafe { GetWindow(hwnd, GW_CHILD) }.ok();
    while let Some(c) = child {
        all.push(c);
        child = unsafe { GetWindow(c, GW_HWNDNEXT) }.ok();
    }
    all
}

/// A child's rectangle in its parent's client coordinates.
fn child_rect(parent: HWND, child: HWND) -> windows::Win32::Foundation::RECT {
    use windows::Win32::Foundation::{POINT, RECT};
    use windows::Win32::Graphics::Gdi::MapWindowPoints;
    let mut r = RECT::default();
    unsafe {
        let _ = windows::Win32::UI::WindowsAndMessaging::GetWindowRect(child, &mut r);
        let mut pts = [POINT { x: r.left, y: r.top }, POINT { x: r.right, y: r.bottom }];
        MapWindowPoints(None, Some(parent), &mut pts);
        RECT { left: pts[0].x, top: pts[0].y, right: pts[1].x, bottom: pts[1].y }
    }
}

fn style_of(hwnd: HWND) -> u32 {
    unsafe { windows::Win32::UI::WindowsAndMessaging::GetWindowLongW(hwnd, windows::Win32::UI::WindowsAndMessaging::GWL_STYLE) as u32 }
}

const WS_VISIBLE_BIT: u32 = 0x1000_0000;

fn send(hwnd: HWND, msg: u32, wparam: usize, lparam: isize) -> isize {
    unsafe { SendMessageW(hwnd, msg, Some(WPARAM(wparam)), Some(LPARAM(lparam))).0 }
}

fn move_to(hwnd: HWND, x: i32, y: i32, w: i32, h: i32) {
    use windows::Win32::UI::WindowsAndMessaging::{SetWindowPos, SWP_NOACTIVATE, SWP_NOZORDER};
    unsafe {
        let _ = SetWindowPos(hwnd, None, x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE);
    }
}

/// Gives every control of a dialog the standard dialog font. Controls made
/// with CreateWindowExW start in the old bold "System" font, which is wider
/// than the layouts were sized for, so labels were cut off ("Operatio").
/// Controls that were given a font of their own keep it.
pub(crate) fn apply_dialog_font(hwnd: HWND) {
    let font = dialog_font(ui_dpi(hwnd));
    if font.0.is_null() {
        return;
    }
    let ours: Vec<isize> = FONTS.lock().unwrap_or_else(|e| e.into_inner()).iter().map(|(_, f)| *f).collect();
    for child in children(hwnd) {
        // Rich-edit boxes are skipped: their text has its own formatting,
        // which WM_SETFONT would replace (and they always report no font).
        if class_name(child).starts_with("richedit") {
            continue;
        }
        let current = send(child, 0x0031 /* WM_GETFONT */, 0, 0);
        if current == 0 || (current != font.0 as isize && ours.contains(&current)) {
            send(child, 0x0030 /* WM_SETFONT */, font.0 as usize, 1);
        }
    }
}

/// Width and height `text` takes in the control's font; wrapped to `width` when one is given.
fn text_size(hwnd: HWND, text: &str, width: Option<i32>, prefix: bool) -> (i32, i32) {
    use windows::Win32::Foundation::RECT;
    use windows::Win32::Graphics::Gdi::{DrawTextW, GetDC, ReleaseDC, SelectObject, DT_CALCRECT, DT_EXPANDTABS, DT_NOPREFIX, DT_SINGLELINE, DT_WORDBREAK, HFONT, HGDIOBJ};
    let mut wide: Vec<u16> = text.encode_utf16().collect();
    if wide.is_empty() {
        return (0, 0);
    }
    let mut flags = DT_CALCRECT | DT_EXPANDTABS;
    flags |= if width.is_some() { DT_WORDBREAK } else { DT_SINGLELINE };
    if !prefix {
        flags |= DT_NOPREFIX;
    }
    let mut rect = RECT { left: 0, top: 0, right: width.unwrap_or(0), bottom: 0 };
    unsafe {
        let dc = GetDC(Some(hwnd));
        let font = HFONT(send(hwnd, 0x0031 /* WM_GETFONT */, 0, 0) as *mut _);
        let old = (!font.0.is_null()).then(|| SelectObject(dc, HGDIOBJ(font.0)));
        DrawTextW(dc, &mut wide, &mut rect, flags);
        if let Some(old) = old {
            SelectObject(dc, old);
        }
        ReleaseDC(Some(hwnd), dc);
    }
    (rect.right - rect.left, rect.bottom - rect.top)
}

/// Every entry of a combo box or list box.
fn entries(hwnd: HWND, count_msg: u32, length_msg: u32, text_msg: u32) -> Vec<String> {
    let count = send(hwnd, count_msg, 0, 0).clamp(0, 3000) as usize;
    (0..count)
        .filter_map(|i| {
            let len = send(hwnd, length_msg, i, 0);
            if !(1..=2000).contains(&len) {
                return None;
            }
            let mut buf = vec![0u16; len as usize + 1];
            let got = send(hwnd, text_msg, i, buf.as_mut_ptr() as isize).clamp(0, len) as usize;
            Some(String::from_utf16_lossy(&buf[..got]))
        })
        .collect()
}

fn widest(hwnd: HWND, items: &[String]) -> i32 {
    // Measuring each of thousands of names is not worth it: the longest ones decide.
    let mut longest: Vec<&String> = items.iter().collect();
    longest.sort_by_key(|s| std::cmp::Reverse(s.chars().count()));
    longest.iter().take(40).map(|s| text_size(hwnd, s, None, false).0).max().unwrap_or(0)
}

/// Whether a visible control of `all` other than `me` lies in `area`.
fn occupied(parent: HWND, all: &[HWND], me: HWND, area: &windows::Win32::Foundation::RECT) -> bool {
    all.iter().any(|&other| {
        if other == me || style_of(other) & WS_VISIBLE_BIT == 0 || (class_name(other) == "button" && style_of(other) & 0xF == 7) {
            return false;
        }
        let r = child_rect(parent, other);
        r.left < area.right && r.right > area.left && r.top < area.bottom && r.bottom > area.top
    })
}

/// Makes long entries and long messages readable on screen: a drop-down list opens as wide as its
/// longest entry (and the box itself widens into free space), a list gets a sideways scroll bar, and a
/// message too long for its line wraps onto free space below. Contents arrive and change after a dialog
/// is shown, so this runs again from the dialog's timer; nothing a screen reader uses changes.
fn fit_contents(hwnd: HWND) {
    use windows::Win32::Foundation::RECT;
    use windows::Win32::UI::WindowsAndMessaging::{GetClientRect, SetWindowLongW, SetWindowPos, GWL_STYLE, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER};
    const WS_HSCROLL: u32 = 0x0010_0000;
    let all = children(hwnd);
    let mut client = RECT::default();
    unsafe {
        let _ = GetClientRect(hwnd, &mut client);
    }
    for &child in &all {
        let style = style_of(child);
        if style & WS_VISIBLE_BIT == 0 {
            continue;
        }
        let r = child_rect(hwnd, child);
        let (width, height) = (r.right - r.left, r.bottom - r.top);
        match class_name(child).as_str() {
            "combobox" => {
                let items = entries(child, 0x146 /* CB_GETCOUNT */, 0x149, 0x148);
                if items.is_empty() {
                    continue;
                }
                let need = widest(child, &items) + dpi_scale(hwnd, 30);
                if need <= width {
                    continue;
                }
                send(child, 0x160 /* CB_SETDROPPEDWIDTH */, need as usize, 0);
                // Widen the box itself up to the next control on its row, or the dialog's edge.
                let limit = all
                    .iter()
                    .filter(|&&o| o != child && style_of(o) & WS_VISIBLE_BIT != 0)
                    .map(|&o| child_rect(hwnd, o))
                    .filter(|o| o.top < r.bottom && o.bottom > r.top && o.left >= r.right)
                    .map(|o| o.left - dpi_scale(hwnd, 6))
                    .min()
                    .unwrap_or(client.right - dpi_scale(hwnd, 10));
                let wider = need.min(limit - r.left);
                if wider > width {
                    // A combo box's height, when set, is that of its opened list.
                    let mut dropped = RECT::default();
                    send(child, 0x152 /* CB_GETDROPPEDCONTROLRECT */, 0, &mut dropped as *mut _ as isize);
                    move_to(child, r.left, r.top, wider, (dropped.bottom - dropped.top).max(height));
                }
            }
            "listbox" if style & (0x0200 /* LBS_MULTICOLUMN */ | 0x0030 /* owner drawn */) == 0 => {
                let items = entries(child, 0x18B /* LB_GETCOUNT */, 0x18A, 0x189);
                // The room is inside the borders and any vertical scroll bar.
                let need = widest(child, &items) + dpi_scale(hwnd, 5);
                if need <= client_of(child).right {
                    continue;
                }
                if style & WS_HSCROLL == 0 {
                    unsafe {
                        SetWindowLongW(child, GWL_STYLE, (style | WS_HSCROLL) as i32);
                        let _ = SetWindowPos(child, None, 0, 0, 0, 0, SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
                    }
                }
                if send(child, 0x193 /* LB_GETHORIZONTALEXTENT */, 0, 0) != need as isize {
                    send(child, 0x194 /* LB_SETHORIZONTALEXTENT */, need as usize, 0);
                }
            }
            "static" if matches!(style & 0x1F, 0..=2) && style & 0xC000 == 0 => {
                let text = get_control_text(child);
                if text.trim().is_empty() {
                    continue;
                }
                let (_, need) = text_size(child, &text, Some(width), style & 0x80 == 0);
                if need > height + 2 {
                    let below = RECT { left: r.left, top: r.bottom, right: r.right, bottom: r.top + need };
                    if !occupied(hwnd, &all, child, &below) {
                        move_to(child, r.left, r.top, width, need);
                    }
                }
            }
            _ => {}
        }
    }
}

/// Widens every one-line label, check box, radio button and push button
/// whose text doesn't fit (measured in its own font), and moves the controls
/// after it on the same row along, keeping their gap. Layouts are sized in
/// fixed pixels and a few were just too tight ("Operatio" for "Operation").
/// Controls are created row by row, label first, so the controls moved are
/// that row's own (Preferences keeps all its pages in one place; another
/// page's controls are never touched). Already-fitting controls are left
/// alone, so running it on every show changes nothing more.
pub(crate) fn fit_text_controls(hwnd: HWND) {
    use windows::Win32::Foundation::{POINT, RECT, SIZE};
    use windows::Win32::Graphics::Gdi::{GetDC, GetTextExtentPoint32W, MapWindowPoints, ReleaseDC, SelectObject, HFONT, HGDIOBJ};
    use windows::Win32::UI::WindowsAndMessaging::{
        GetClassNameW, GetWindow, GetWindowLongW, GetWindowRect, GetWindowTextLengthW, GetWindowTextW, SendMessageW, SetWindowPos, GWL_STYLE, GW_CHILD, GW_HWNDNEXT,
        SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, WM_GETFONT,
    };
    struct Ctl {
        hwnd: HWND,
        rect: RECT,
        /// Room the text needs beyond what it has (0 when it fits).
        short: i32,
    }
    unsafe {
        // The dialog's direct children in creation order, with their rects.
        let mut ctls: Vec<Ctl> = Vec::new();
        let mut child = GetWindow(hwnd, GW_CHILD).ok();
        while let Some(c) = child {
            let mut r = RECT::default();
            if GetWindowRect(c, &mut r).is_ok() {
                let mut pts = [POINT { x: r.left, y: r.top }, POINT { x: r.right, y: r.bottom }];
                MapWindowPoints(None, Some(hwnd), &mut pts);
                let rect = RECT { left: pts[0].x, top: pts[0].y, right: pts[1].x, bottom: pts[1].y };
                ctls.push(Ctl { hwnd: c, rect, short: 0 });
            }
            child = GetWindow(c, GW_HWNDNEXT).ok();
        }
        // How much room each text control lacks.
        for ctl in &mut ctls {
            let mut class = [0u16; 32];
            let n = GetClassNameW(ctl.hwnd, &mut class);
            let class = String::from_utf16_lossy(&class[..n.max(0) as usize]).to_ascii_lowercase();
            let style = GetWindowLongW(ctl.hwnd, GWL_STYLE) as u32;
            let width = ctl.rect.right - ctl.rect.left;
            let height = ctl.rect.bottom - ctl.rect.top;
            let padding = match class.as_str() {
                // One-line text statics (left, centre, right, simple, no-wrap).
                "static" if matches!(style & 0x1F, 0 | 1 | 2 | 11 | 12) && height <= dpi_scale(hwnd, 28) => 2,
                "button" => match style & 0xF {
                    2..=6 | 9 => dpi_scale(hwnd, 22), // check box / radio button
                    0 | 1 => dpi_scale(hwnd, 14),     // push button
                    _ => continue,   // group box and others
                },
                _ => continue,
            };
            let len = GetWindowTextLengthW(ctl.hwnd);
            if len <= 0 {
                continue;
            }
            let mut buf = vec![0u16; len as usize + 1];
            let got = GetWindowTextW(ctl.hwnd, &mut buf);
            // The text as drawn: "&&" is a literal "&", a single "&" marks the
            // access key; a menu-style tab starts a shortcut hint.
            let raw = String::from_utf16_lossy(&buf[..got.max(0) as usize]);
            let text: String = raw.split('\t').next().unwrap_or("").replace("&&", "\u{1}").replace('&', "").replace('\u{1}', "&");
            let wide: Vec<u16> = text.encode_utf16().collect();
            let dc = GetDC(Some(ctl.hwnd));
            let font = HFONT(SendMessageW(ctl.hwnd, WM_GETFONT, None, None).0 as *mut _);
            let old = (!font.0.is_null()).then(|| SelectObject(dc, HGDIOBJ(font.0)));
            let mut size = SIZE::default();
            let _ = GetTextExtentPoint32W(dc, &wide, &mut size);
            if let Some(old) = old {
                SelectObject(dc, old);
            }
            ReleaseDC(Some(ctl.hwnd), dc);
            ctl.short = (size.cx + padding - width).max(0);
        }
        // Widen, and move the same row's later controls along.
        for i in 0..ctls.len() {
            let short = ctls[i].short;
            if short == 0 {
                continue;
            }
            let old_right = ctls[i].rect.right;
            ctls[i].rect.right += short;
            let r = ctls[i].rect;
            let _ = SetWindowPos(ctls[i].hwnd, None, 0, 0, r.right - r.left, r.bottom - r.top, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
            let mut reference_right = r.right;
            let mut reference_old_right = old_right;
            for j in i + 1..ctls.len() {
                let s = ctls[j].rect;
                // The next row (or another page's controls) starts: stop.
                if s.top >= r.bottom || s.bottom <= r.top {
                    break;
                }
                if s.left < reference_old_right - 4 {
                    continue; // not to the right of it
                }
                let gap = (s.left - reference_old_right).max(4);
                let shift = reference_right + gap - s.left;
                if shift <= 0 {
                    break;
                }
                reference_old_right = s.right;
                ctls[j].rect.left += shift;
                ctls[j].rect.right += shift;
                reference_right = ctls[j].rect.right;
                let _ = SetWindowPos(ctls[j].hwnd, None, ctls[j].rect.left, ctls[j].rect.top, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
            }
        }
    }
}

/// The screen area a window may use: its monitor without the taskbar.
pub(crate) fn work_area(anchor: HWND) -> windows::Win32::Foundation::RECT {
    use windows::Win32::Foundation::RECT;
    use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST};
    // For the layout check: pretend the screen has this size.
    if let Ok(size) = std::env::var("SCANMASTER_TEST_WORKAREA") {
        if let Some((w, h)) = size.split_once('x') {
            if let (Ok(w), Ok(h)) = (w.trim().parse(), h.trim().parse()) {
                return RECT { left: 0, top: 0, right: w, bottom: h };
            }
        }
    }
    let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
    if unsafe { GetMonitorInfoW(MonitorFromWindow(anchor, MONITOR_DEFAULTTONEAREST), &mut mi) }.as_bool() {
        mi.rcWork
    } else {
        RECT { left: 0, top: 0, right: 1024, bottom: 728 }
    }
}

const FIT_TIMER: usize = 0x534D_4C59; // "SMLY"

fn prop(hwnd: HWND, name: PCWSTR) -> isize {
    unsafe { windows::Win32::UI::WindowsAndMessaging::GetPropW(hwnd, name).0 as isize }
}

fn set_prop(hwnd: HWND, name: PCWSTR, value: isize) {
    unsafe {
        let _ = windows::Win32::UI::WindowsAndMessaging::SetPropW(hwnd, name, Some(windows::Win32::Foundation::HANDLE(value as *mut _)));
    }
}

/// Moves and resizes the controls of a dialog laid out for another scaling (it was made on one
/// monitor and is now on another, or the scaling was changed while ScanMaster ran).
fn rescale(hwnd: HWND, from: i32, to: i32) {
    use windows::Win32::Foundation::RECT;
    let scale = |v: i32| ((v as i64 * to as i64 + from as i64 / 2) / from as i64) as i32;
    for child in children(hwnd) {
        let r = child_rect(hwnd, child);
        let mut height = r.bottom - r.top;
        if class_name(child) == "combobox" {
            let mut dropped = RECT::default();
            send(child, 0x152 /* CB_GETDROPPEDCONTROLRECT */, 0, &mut dropped as *mut _ as isize);
            height = (dropped.bottom - dropped.top).max(height);
        }
        move_to(child, scale(r.left), scale(r.top), scale(r.right - r.left), scale(height));
    }
    scale_columns(hwnd, from, to);
}

/// List view column widths are written for 100% scaling, like the rest of a layout.
fn scale_columns(hwnd: HWND, from: i32, to: i32) {
    for child in children(hwnd) {
        if class_name(child) != "syslistview32" {
            continue;
        }
        for column in 0..32usize {
            let width = send(child, 0x101D /* LVM_GETCOLUMNWIDTH */, column, 0);
            if width <= 0 {
                break;
            }
            send(child, 0x101E /* LVM_SETCOLUMNWIDTH */, column, (width as i64 * to as i64 / from as i64) as isize);
        }
    }
}

/// How far the contents of a scrolled dialog are moved.
fn scroll_offset(hwnd: HWND) -> (i32, i32) {
    (prop(hwnd, windows::core::w!("ScanMasterScrollX")) as i32, prop(hwnd, windows::core::w!("ScanMasterScrollY")) as i32)
}

/// Not zero while a dialog has scroll bars because it is bigger than the screen.
fn scrolled_height(hwnd: HWND) -> i32 {
    prop(hwnd, windows::core::w!("ScanMasterContentH")) as i32
}

fn client_of(hwnd: HWND) -> windows::Win32::Foundation::RECT {
    let mut client = windows::Win32::Foundation::RECT::default();
    unsafe {
        let _ = windows::Win32::UI::WindowsAndMessaging::GetClientRect(hwnd, &mut client);
    }
    client
}

/// Scrolls a dialog that is bigger than the screen so that (`x`, `y`) of its contents is at the top left.
fn scroll_to(hwnd: HWND, x: i32, y: i32) {
    use windows::Win32::Graphics::Gdi::InvalidateRect;
    use windows::Win32::UI::Controls::SetScrollInfo;
    use windows::Win32::UI::WindowsAndMessaging::{SetWindowPos, SB_HORZ, SB_VERT, SCROLLINFO, SIF_POS, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER};
    let client = client_of(hwnd);
    let x = x.min(prop(hwnd, windows::core::w!("ScanMasterContentW")) as i32 - client.right).max(0);
    let y = y.min(scrolled_height(hwnd) - client.bottom).max(0);
    let (old_x, old_y) = scroll_offset(hwnd);
    if (x, y) == (old_x, old_y) {
        return;
    }
    for child in children(hwnd) {
        let r = child_rect(hwnd, child);
        unsafe {
            let _ = SetWindowPos(child, None, r.left + old_x - x, r.top + old_y - y, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
        }
    }
    set_prop(hwnd, windows::core::w!("ScanMasterScrollX"), x as isize);
    set_prop(hwnd, windows::core::w!("ScanMasterScrollY"), y as isize);
    for (bar, pos) in [(SB_HORZ, x), (SB_VERT, y)] {
        let info = SCROLLINFO { cbSize: std::mem::size_of::<SCROLLINFO>() as u32, fMask: SIF_POS, nPos: pos, ..Default::default() };
        unsafe {
            SetScrollInfo(hwnd, bar, &info, true);
        }
    }
    unsafe {
        let _ = InvalidateRect(Some(hwnd), None, true);
    }
}

/// Brings the control with keyboard focus into view in a scrolled dialog, once each time focus moves.
fn follow_focus(hwnd: HWND) {
    use windows::Win32::UI::Input::KeyboardAndMouse::GetFocus;
    use windows::Win32::UI::WindowsAndMessaging::IsChild;
    if scrolled_height(hwnd) == 0 {
        return;
    }
    let focus = unsafe { GetFocus() };
    if focus.0.is_null() || focus.0 as isize == prop(hwnd, windows::core::w!("ScanMasterLastFocus")) || !unsafe { IsChild(hwnd, focus) }.as_bool() {
        return;
    }
    set_prop(hwnd, windows::core::w!("ScanMasterLastFocus"), focus.0 as isize);
    let r = child_rect(hwnd, focus);
    let client = client_of(hwnd);
    let (x, y) = scroll_offset(hwnd);
    let margin = dpi_scale(hwnd, 24);
    // How far to move so that the control is inside: none if it already is.
    let step = |near: i32, far: i32, room: i32| {
        if near < 0 {
            near - margin
        } else if far > room {
            (far - room + margin).min(near)
        } else {
            0
        }
    };
    scroll_to(hwnd, x + step(r.left, r.right, client.right), y + step(r.top, r.bottom, client.bottom));
}

/// A click on, or drag of, a scrolled dialog's own scroll bar.
fn on_scroll(hwnd: HWND, vertical: bool, code: u32) {
    use windows::Win32::UI::WindowsAndMessaging::{GetScrollInfo, SB_HORZ, SB_VERT, SCROLLINFO, SIF_TRACKPOS};
    let client = client_of(hwnd);
    let (x, y) = scroll_offset(hwnd);
    let (at, page) = if vertical { (y, client.bottom) } else { (x, client.right) };
    let line = dpi_scale(hwnd, 32);
    let to = match code {
        0 => at - line,
        1 => at + line,
        2 => at - page,
        3 => at + page,
        4 | 5 => {
            let mut info = SCROLLINFO { cbSize: std::mem::size_of::<SCROLLINFO>() as u32, fMask: SIF_TRACKPOS, ..Default::default() };
            let _ = unsafe { GetScrollInfo(hwnd, if vertical { SB_VERT } else { SB_HORZ }, &mut info) };
            info.nTrackPos
        }
        6 => 0,
        7 => i32::MAX / 2,
        _ => return,
    };
    if vertical {
        scroll_to(hwnd, x, to);
    } else {
        scroll_to(hwnd, to, y);
    }
}

/// Gives a dialog scroll bars for contents of the size (`w`, `h`), or takes them away (`None`).
fn set_scroll_bars(hwnd: HWND, content: Option<(i32, i32)>) {
    use windows::Win32::UI::WindowsAndMessaging::{
        SetWindowLongW, SetWindowPos, GWL_STYLE, SB_HORZ, SB_VERT, SCROLLINFO, SIF_PAGE, SIF_POS, SIF_RANGE, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE,
        SWP_NOSIZE, SWP_NOZORDER,
    };
    use windows::Win32::UI::Controls::SetScrollInfo;
    const WS_VSCROLL: u32 = 0x0020_0000;
    const WS_HSCROLL: u32 = 0x0010_0000;
    let (w, h) = content.unwrap_or((0, 0));
    set_prop(hwnd, windows::core::w!("ScanMasterContentW"), w as isize);
    set_prop(hwnd, windows::core::w!("ScanMasterContentH"), h as isize);
    set_prop(hwnd, windows::core::w!("ScanMasterLastFocus"), 0);
    let reframe = |style: u32| unsafe {
        SetWindowLongW(hwnd, GWL_STYLE, style as i32);
        let _ = SetWindowPos(hwnd, None, 0, 0, 0, 0, SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
    };
    let style = style_of(hwnd);
    let mut wanted = style & !(WS_VSCROLL | WS_HSCROLL);
    if content.is_none() {
        if wanted != style {
            reframe(wanted);
        }
        return;
    }
    let client = client_of(hwnd);
    if h > client.bottom {
        wanted |= WS_VSCROLL;
    }
    if w > client.right {
        wanted |= WS_HSCROLL;
    }
    reframe(wanted);
    // One scroll bar takes room, which can leave the other side short as well.
    let client = client_of(hwnd);
    if h > client.bottom {
        wanted |= WS_VSCROLL;
    }
    if w > client.right {
        wanted |= WS_HSCROLL;
    }
    if wanted != style_of(hwnd) {
        reframe(wanted);
    }
    let client = client_of(hwnd);
    for (bar, total, page) in [(SB_HORZ, w, client.right), (SB_VERT, h, client.bottom)] {
        let info = SCROLLINFO {
            cbSize: std::mem::size_of::<SCROLLINFO>() as u32,
            fMask: SIF_RANGE | SIF_PAGE | SIF_POS,
            nMin: 0,
            nMax: (total - 1).max(0),
            nPage: page.max(0) as u32,
            ..Default::default()
        };
        unsafe {
            SetScrollInfo(hwnd, bar, &info, true);
        }
    }
}

/// Makes a dialog fully visible when it's shown: lays it out for the screen's
/// scaling and the user's text size, grows the window until its client area
/// holds every control with a margin (the fixed sizes chosen in code left
/// bottom rows clipped - e.g. Preferences' OK/Cancel - because the title bar
/// and borders take different room on different systems), then centres it over
/// its owner and keeps it inside the screen's work area. A dialog bigger than
/// the screen gets scroll bars, which follow keyboard focus.
/// Dialogs used to open at the screen's top-left corner (CW_USEDEFAULT means
/// 0,0 for a popup window). Called by `focus_first_control`.
pub(crate) fn place_dialog(hwnd: HWND) {
    use windows::Win32::Foundation::RECT;
    use windows::Win32::UI::WindowsAndMessaging::{GetWindow, GetWindowRect, IsIconic, SetTimer, GW_OWNER};
    remember_focus(hwnd);
    // Back to the unscrolled layout before anything is measured.
    scroll_to(hwnd, 0, 0);
    set_scroll_bars(hwnd, None);
    let dpi = ui_dpi(hwnd);
    let laid_out = prop(hwnd, windows::core::w!("ScanMasterLaidOutDpi")) as i32;
    if laid_out == 0 {
        if dpi != 96 {
            scale_columns(hwnd, 96, dpi);
        }
    } else if laid_out != dpi {
        rescale(hwnd, laid_out, dpi);
    }
    set_prop(hwnd, windows::core::w!("ScanMasterLaidOutDpi"), dpi as isize);
    let margin = dpi_scale(hwnd, 12);
    apply_dialog_font(hwnd);
    fit_text_controls(hwnd);
    fit_contents(hwnd);
    unsafe {
        let _ = SetTimer(Some(hwnd), FIT_TIMER, 300, None);
    }
    // Bottom-right of the furthest control, in client coordinates.
    let (mut need_w, mut need_h) = (0, 0);
    for c in children(hwnd) {
        let r = child_rect(hwnd, c);
        // A combo box's height includes its closed drop-down list.
        let bottom = if class_name(c) == "combobox" { r.top + dpi_scale(hwnd, 24) } else { r.bottom };
        need_w = need_w.max(r.right);
        need_h = need_h.max(bottom);
    }
    let client = client_of(hwnd);
    let mut window = RECT::default();
    if unsafe { GetWindowRect(hwnd, &mut window) }.is_err() {
        return;
    }
    let mut width = window.right - window.left + (need_w + margin - client.right).max(0);
    let mut height = window.bottom - window.top + (need_h + margin - client.bottom).max(0);

    // Centre over the owner (or keep the current place), within the work area.
    let owner = unsafe { GetWindow(hwnd, GW_OWNER) }.ok();
    let anchor = owner.unwrap_or(hwnd);
    let mut orect = RECT::default();
    let _ = unsafe { GetWindowRect(anchor, &mut orect) };
    let work = work_area(anchor);
    // A minimised owner is nowhere useful: centre on the screen instead.
    if unsafe { IsIconic(anchor) }.as_bool() {
        orect = work;
    }
    let (work_w, work_h) = (work.right - work.left, work.bottom - work.top);
    if height > work_h {
        width += unsafe { windows::Win32::UI::WindowsAndMessaging::GetSystemMetrics(windows::Win32::UI::WindowsAndMessaging::SM_CXVSCROLL) };
    }
    let too_big = width > work_w || height > work_h;
    width = width.min(work_w);
    height = height.min(work_h);
    let mut x = if owner.is_some() { orect.left + (orect.right - orect.left - width) / 2 } else { window.left };
    let mut y = if owner.is_some() { orect.top + (orect.bottom - orect.top - height) / 2 } else { window.top };
    x = x.min(work.right - width).max(work.left);
    y = y.min(work.bottom - height).max(work.top);
    move_to(hwnd, x, y, width, height);
    if too_big {
        set_scroll_bars(hwnd, Some((need_w + margin, need_h + margin)));
    }
}

/// Hides `hwnd` (`ShowWindow(SW_HIDE)`, matching this app's own "never
/// destroy, just hide" dialog convention) and restores keyboard focus to
/// its owner window.
///
/// **The other half of the same systemic focus bug `focus_first_control`
/// fixes.** None of this app's ~47 dialogs ever moved focus anywhere on
/// close - `ShowWindow(hwnd, SW_HIDE)` alone does NOT clear or redirect
/// keyboard focus in Win32; whatever control inside the dialog last had
/// focus keeps "having" it even after its window is hidden. The next
/// keystroke (including Tab) had nowhere valid to go, matching the real
/// user report that Tab stopped working reliably after closing a dialog,
/// until switching to another application and back forced Windows to
/// reassign focus on reactivation. Fixed by calling `GetWindow(hwnd,
/// GW_OWNER)` - real for every dialog here, since they're all created
/// with the frame as their owner - and `SetFocus`-ing it; the main
/// frame's own existing `WM_SETFOCUS` handler (already real, already
/// used for menu-close focus restoration) then forwards focus into the
/// RichEdit editor exactly the way it already does for every other
/// "give focus back to the frame" case, so this reuses proven code
/// rather than adding new focus-forwarding logic.
pub(crate) fn hide_dialog(hwnd: HWND) {
    unsafe {
        use windows::Win32::UI::Input::KeyboardAndMouse::SetFocus;
        use windows::Win32::UI::WindowsAndMessaging::{ShowWindow, SW_HIDE, GetWindow, GW_OWNER};
        let owner = GetWindow(hwnd, GW_OWNER).ok();
        let _ = ShowWindow(hwnd, SW_HIDE);
        if let Some(owner) = owner {
            let _ = SetFocus(Some(owner));
        }
    }
}

/// Lazily create a dialog on first use, then hide (never destroy) on
/// subsequent Close/Escape events. The same shape every real editor's Find
/// dialog uses — reopening preserves the user's last search text, focus
/// state, and window position.
///
/// `create` is called exactly once across the application's lifetime. It
/// must register its `WNDCLASSW` first (one class per dialog file), create
/// the top-level window via `CreateWindowExW`, populate the per-dialog
/// state struct (the dialog's own file owns its `thread_local!`), and
/// return the dialog's `HWND`.
pub(crate) struct LazyDialog {
    cell: OnceCell<HWND>,
    create: Box<dyn Fn() -> HWND>,
}

impl LazyDialog {
    /// Build a new `LazyDialog`. `create` is the one-shot factory (must
    /// register the window class, create the window, populate state).
    pub(crate) fn new(create: impl Fn() -> HWND + 'static) -> Self {
        Self { cell: OnceCell::new(), create: Box::new(create) }
    }

    /// Get the dialog's `HWND`, creating it on first call. Does NOT show
    /// the window — callers compose with `show_dialog` so the focus target
    /// can be set in the same step.
    pub(crate) fn get_or_create(&self) -> HWND {
        *self.cell.get_or_init(|| (self.create)())
    }

    /// Get the `HWND` if the dialog has already been created (e.g. inside
    /// `IsDialogMessageW` dispatch, where the message pump must not create
    /// a window that isn't already visible).
    pub(crate) fn get(&self) -> Option<HWND> {
        self.cell.get().copied()
    }

    /// Hide the dialog (used by `WM_CLOSE`, `WM_KEYDOWN(VK_ESCAPE)`, and
    /// the IDCANCEL command).
    pub(crate) fn hide(&self) {
        if let Some(hwnd) = self.cell.get() {
            unsafe {
                use windows::Win32::UI::WindowsAndMessaging::{ShowWindow, SW_HIDE};
                let _ = ShowWindow(*hwnd, SW_HIDE);
            }
        }
    }
}

/// `value`, a size or position written for 100% scaling (96 DPI), at the scaling and text size of the
/// window `hwnd` (150% on a 144 DPI screen). Dialog layouts are written in 96 DPI pixels; their text is
/// not, so on a scaled screen an unscaled layout cut the text off.
pub(crate) fn dpi_scale(hwnd: HWND, value: i32) -> i32 {
    if value == i32::MIN {
        return value; // CW_USEDEFAULT
    }
    let dpi = ui_dpi(hwnd) as i64;
    ((value as i64 * dpi + if value >= 0 { 48 } else { -48 }) / 96) as i32
}

/// Build a child control (EDIT, BUTTON, STATIC, COMBOBOX) as a child of
/// the given parent. Lifted verbatim from `main.rs::create_fr_control` —
/// the parameter list is identical so every existing call site is a
/// drop-in for `framework::control` once their `crate::create_fr_control`
/// symbol is renamed.
///
/// `id` is the child-window control ID (stored in the `HMENU` slot, the
/// same way every Win32 dialog author does it — there's no separate ID
/// allocator in the standard controls).
#[allow(clippy::too_many_arguments)]
pub(crate) fn control(
    parent: HWND,
    instance: windows::Win32::Foundation::HINSTANCE,
    class_name: &[u16],
    text: &str,
    style_bits: u32,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    id: i32,
) -> HWND {
    let text_wide = to_wide(text);
    let hwnd = unsafe {
        CreateWindowExW(
            Default::default(),
            PCWSTR(class_name.as_ptr()),
            PCWSTR(text_wide.as_ptr()),
            WS_CHILD | WS_VISIBLE | WINDOW_STYLE(style_bits),
            dpi_scale(parent, x),
            dpi_scale(parent, y),
            dpi_scale(parent, w),
            dpi_scale(parent, h),
            Some(parent),
            Some(HMENU(id as *mut _)),
            Some(instance),
            None,
        )
        .expect("CreateWindowExW(dialog control) failed")
    };
    // Real bug fixed here: a multiline EDIT control's default WndProc
    // answers WM_GETDLGCODE with DLGC_WANTTAB set (Win32's documented
    // behavior - multiline edits normally want literal Tab characters
    // for text indenting), so IsDialogMessageW never gets a chance to
    // move focus off it and Tab appears "trapped." Read-only display-only
    // boxes (previews/logs/content panes built via MULTILINE_READONLY_
    // STYLE) never need that indent behavior, so strip DLGC_WANTTAB for
    // exactly this combination - editable multiline boxes are left alone
    // since real text entry there may legitimately want Tab.
    let is_edit_class = class_name == to_wide("EDIT").as_slice();
    let is_readonly_multiline = style_bits & 0x0004 /* ES_MULTILINE */ != 0
        && style_bits & 0x0800 /* ES_READONLY */ != 0;
    if is_edit_class && is_readonly_multiline {
        disable_tab_capture(hwnd);
    }
    hwnd
}

std::thread_local! {
    static TAB_CAPTURE_ORIG_PROC: std::cell::RefCell<std::collections::HashMap<isize, isize>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
}

/// Subclasses a multiline `EDIT` control so its `WM_GETDLGCODE` answer no
/// longer includes `DLGC_WANTTAB` — see the call site in [`control`]
/// (applied automatically there for every read-only multiline box) for
/// why this is needed. Also `pub(crate)` so an individual dialog can
/// apply it to a specific EDITABLE multiline box that, unlike the
/// general default, genuinely should let Tab move focus out instead of
/// inserting a tab character - e.g. `ai_assistant.rs`'s Prompt box,
/// matching the C# original's explicit `AcceptsTab="False"` on that one
/// control (`AiAssistantDialog.xaml`'s `PromptBox`). Every other message
/// passes through to the real edit control unchanged via
/// `CallWindowProcW`.
pub(crate) fn disable_tab_capture(hwnd: HWND) {
    use windows::Win32::UI::WindowsAndMessaging::{GWLP_WNDPROC, SetWindowLongPtrW};
    unsafe {
        let previous = SetWindowLongPtrW(hwnd, GWLP_WNDPROC, tab_capture_subclass_proc as *const () as usize as isize);
        TAB_CAPTURE_ORIG_PROC.with(|m| m.borrow_mut().insert(hwnd.0 as isize, previous));
    }
}

/// Like [`disable_tab_capture`], for an editable multiline box where Enter
/// starts a new line: Tab and Shift+Tab move to the next and previous
/// controls, every other key (Enter included) stays with the box.
pub(crate) fn release_tab_keep_enter(hwnd: HWND) {
    KEEP_ENTER.with(|k| k.borrow_mut().insert(hwnd.0 as isize));
    disable_tab_capture(hwnd);
}

std::thread_local! {
    static KEEP_ENTER: std::cell::RefCell<std::collections::HashSet<isize>> = std::cell::RefCell::new(std::collections::HashSet::new());
}

extern "system" fn tab_capture_subclass_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> windows::Win32::Foundation::LRESULT {
    use windows::Win32::UI::WindowsAndMessaging::{CallWindowProcW, WM_GETDLGCODE, WNDPROC};
    let Some(previous) = TAB_CAPTURE_ORIG_PROC.with(|m| m.borrow().get(&(hwnd.0 as isize)).copied()) else {
        return unsafe { windows::Win32::UI::WindowsAndMessaging::DefWindowProcW(hwnd, msg, wparam, lparam) };
    };
    let previous_proc: WNDPROC = unsafe { std::mem::transmute::<isize, WNDPROC>(previous) };
    if msg == WM_GETDLGCODE {
        let result = unsafe { CallWindowProcW(previous_proc, hwnd, msg, wparam, lparam) };
        // A box that keeps Enter for new lines gives up only Tab: lparam is
        // the key message being asked about (null when not asking about one).
        if KEEP_ENTER.with(|k| k.borrow().contains(&(hwnd.0 as isize))) {
            let key = lparam.0 as *const windows::Win32::UI::WindowsAndMessaging::MSG;
            let is_tab = !key.is_null()
                && unsafe { (*key).message == windows::Win32::UI::WindowsAndMessaging::WM_KEYDOWN && (*key).wParam.0 == 0x09 };
            return windows::Win32::Foundation::LRESULT(if is_tab { result.0 & !0x0006 } else { result.0 & !0x0002 });
        }
        // DLGC_WANTTAB = 0x0002, DLGC_WANTALLKEYS = 0x0004.
        return windows::Win32::Foundation::LRESULT(result.0 & !0x0006);
    }
    unsafe { CallWindowProcW(previous_proc, hwnd, msg, wparam, lparam) }
}

/// Resolve the module handle for the current process — used as the
/// `HINSTANCE` argument to `control`/`CreateWindowExW`. Lifted from
/// `show_find_replace_dialog` so every dialog uses the same lookup pattern.
pub(crate) fn module_handle() -> windows::Win32::Foundation::HINSTANCE {
    unsafe {
        GetModuleHandleW(None)
            .expect("GetModuleHandleW failed")
            .into()
    }
}

/// Convenience: combined `EDIT` style (tab-stop, single-line autohscroll,
/// thin border) every text input in every dialog uses. Mirrors the
/// `edit_style` value `main.rs::create_find_replace_dialog` built inline.
pub(crate) const EDIT_STYLE: u32 =
    WS_TABSTOP.0 | 0x0080 /* ES_AUTOHSCROLL */ | WS_BORDER.0;

/// Style for multiline text boxes that should word-wrap (prompt/preview/
/// content boxes, read-only or not) - deliberately NOT built from
/// `EDIT_STYLE`, since `ES_AUTOHSCROLL` (correct for the single-line
/// inputs `EDIT_STYLE` targets) suppresses a multiline `EDIT` control's
/// automatic word-wrap entirely, forcing every line to run off the right
/// edge until scrolled. Found via a live screenshot of the Help dialog's
/// topic content box - long unwrapped paragraphs ran off-screen - while
/// the same bug was invisible in About's license text and Release Notes'
/// bundled changelog purely because both of those source texts happen to
/// already be hard-wrapped at the file level, not because the control was
/// actually wrapping anything.
pub(crate) const MULTILINE_STYLE: u32 =
    WS_TABSTOP.0 | 0x0004 /* ES_MULTILINE */ | WS_BORDER.0 | 0x200000 /* WS_VSCROLL */;

/// [`MULTILINE_STYLE`] plus `ES_READONLY`, for display-only multiline
/// boxes (previews, content panes, logs).
pub(crate) const MULTILINE_READONLY_STYLE: u32 = MULTILINE_STYLE | 0x0800 /* ES_READONLY */;

/// Convenience: combined `BUTTON` checkbox style (`BS_AUTOCHECKBOX` +
/// tab-stop). Mirrors the `check_style` value in
/// `main.rs::create_find_replace_dialog`.
pub(crate) const CHECKBOX_STYLE: u32 = WS_TABSTOP.0 | 0x0003; // BS_AUTOCHECKBOX

/// Convenience: combined `BUTTON` push-button style (`BS_PUSHBUTTON` +
/// tab-stop). Mirrors the `button_style` value in
/// `main.rs::create_find_replace_dialog`.
///
/// Real bug fixed here: `BS_PUSHBUTTON` is `0x0000`, not `0x0001` -
/// `0x0001` is `BS_DEFPUSHBUTTON`. Every button built through this shared
/// helper (OK *and* Cancel, in nearly every dialog in the app) was
/// therefore marked `BS_DEFPUSHBUTTON`. With two-or-more sibling
/// `BS_DEFPUSHBUTTON` buttons in the same window, `IsDialogMessageW`'s
/// internal default-button-toggling logic gets confused switching
/// between them, which is what caused Tab to stop cycling once it
/// reached the last button instead of wrapping back to the first
/// control (reported live: Insert Comment dialog, Tab -> Cancel -> Tab
/// trapped).
pub(crate) const PUSHBUTTON_STYLE: u32 = WS_TABSTOP.0; // BS_PUSHBUTTON (0x0000)

/// [`PUSHBUTTON_STYLE`] plus `BS_DEFPUSHBUTTON`, for the ONE primary/
/// submit button in a dialog (e.g. "Lookup", "OK") that should draw with
/// the bold default-button border and respond to Enter pressed anywhere
/// else in the dialog via `IsDialogMessageW`'s default-button lookup. Use
/// on at most one button per dialog - see the `PUSHBUTTON_STYLE` doc
/// comment for why two default-style siblings breaks Tab navigation.
pub(crate) const DEFAULT_PUSHBUTTON_STYLE: u32 = WS_TABSTOP.0 | 0x0001; // BS_DEFPUSHBUTTON

/// Convenience: `BS_GROUPBOX` style for visual grouping of radio buttons
/// / checkboxes. Not tab-stoppable (the group box itself is non-interactive).
pub(crate) const GROUPBOX_STYLE: u32 = 0x0007; // BS_GROUPBOX

/// Convenience: `BS_AUTORADIOBUTTON` style. Use `WS_GROUP` on the first
/// radio in a group to start a new group so arrow-key navigation wraps
/// within the group.
///
/// Real bug fixed here: this was `0x0008`, which is `BS_USERBUTTON` (an
/// owner-draw-ish legacy style with no real checkbox semantics), not
/// `BS_AUTORADIOBUTTON` (`0x0009`). Every dialog using this constant, plus
/// every dialog that copy-pasted the same wrong `| 0x0008` literal instead
/// of using this constant, had radio buttons that displayed but never
/// actually reported a checked state via `BM_GETCHECK` - confirmed live via
/// Sort Lines, where `BM_SETCHECK`+`BM_GETCHECK` round-tripped to 0
/// regardless of what was set.
pub(crate) const RADIO_STYLE: u32 = WS_TABSTOP.0 | 0x0009; // BS_AUTORADIOBUTTON

/// Enable or disable a set of child controls by ID. Used by ~20 dialogs
/// ("disable the Replace button until the Find box has text"). Direct
/// port of the pattern the plan calls out in `dialogs::framework`.
pub(crate) fn enable_disable(parent: HWND, ids: &[i32], enabled: bool) {
    for &id in ids {
        set_enabled(parent, id, enabled);
    }
}

/// Enables or disables the control `id` of `parent` (see `enable_control`).
pub(crate) fn set_enabled(parent: HWND, id: i32, enabled: bool) {
    unsafe {
        if let Ok(child) = windows::Win32::UI::WindowsAndMessaging::GetDlgItem(Some(parent), id) {
            enable_control(child, enabled);
        }
    }
}

/// Enables or disables a control. Disabling the control that has keyboard
/// focus (typically the button just pressed, e.g. Refresh while it works)
/// first moves focus to the next control in tab order: Windows otherwise
/// leaves focus on nothing, so the screen reader goes silent, Tab does
/// nothing, and a message box shown afterwards "restores" focus to
/// nowhere. Every dialog disables through here.
pub(crate) fn enable_control(child: HWND, enabled: bool) {
    unsafe {
        use windows::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, GetFocus, SetFocus};
        use windows::Win32::UI::WindowsAndMessaging::{GetAncestor, GetNextDlgTabItem, IsChild, GA_ROOT};
        if !enabled {
            let focus = GetFocus();
            if !focus.0.is_null() && (focus == child || IsChild(child, focus).as_bool()) {
                let root = GetAncestor(child, GA_ROOT);
                if let Ok(next) = GetNextDlgTabItem(root, Some(child), false) {
                    if next != child {
                        let _ = SetFocus(Some(next));
                    }
                }
            }
        }
        let _ = EnableWindow(child, enabled);
    }
}

/// Puts keyboard focus on control `id` of `dialog` (e.g. the list that a
/// Refresh just filled), selecting an edit box's text so typing replaces it.
pub(crate) fn focus_control(dialog: HWND, id: i32) {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, WM_NEXTDLGCTL};
        if let Ok(child) = GetDlgItem(Some(dialog), id) {
            // WM_NEXTDLGCTL (not a bare SetFocus) keeps the dialog's default
            // button and edit-text selection behaving as for Tab.
            let _ = SendMessageW(dialog, WM_NEXTDLGCTL, Some(windows::Win32::Foundation::WPARAM(child.0 as usize)), Some(windows::Win32::Foundation::LPARAM(1)));
            if windows::Win32::UI::Input::KeyboardAndMouse::GetFocus() != child {
                let _ = windows::Win32::UI::Input::KeyboardAndMouse::SetFocus(Some(child));
            }
        }
    }
}

/// Standard "OK / Cancel" button pair, positioned via the same x/y
/// conventions as the F/R dialog. `id_ok` is typically `IDOK (1)` and
/// `id_cancel` is `IDCANCEL (2)` so `IsDialogMessageW` routes Enter and
/// Escape correctly.
pub(crate) fn ok_cancel_buttons(
    parent: HWND,
    instance: windows::Win32::Foundation::HINSTANCE,
    id_ok: i32,
    id_cancel: i32,
    x_ok: i32,
    x_cancel: i32,
    y: i32,
) -> (HWND, HWND) {
    let button_class = to_wide("BUTTON");
    let ok_btn = control(parent, instance, &button_class, "OK", PUSHBUTTON_STYLE, x_ok, y, 100, 24, id_ok);
    let cancel_btn = control(parent, instance, &button_class, "Cancel", PUSHBUTTON_STYLE, x_cancel, y, 100, 24, id_cancel);
    (ok_btn, cancel_btn)
}
#[cfg(test)]
mod dialog_font_tests {
    #[test]
    fn the_standard_dialog_font_is_created() {
        assert!(!super::dialog_font(96).0.is_null(), "no dialog font");
        assert_ne!(super::dialog_font(96).0, super::dialog_font(144).0, "scaled screens need a bigger font");
    }
}
