//! Insert Table dialog.
//!
//! Real gap fixed: this used to be two sequential `show_input_dialog`
//! prompts (main.rs's old `show_table_dialog`) instead of a single
//! combined dialog. Direct port of `legacy/ScanMaster.App/Dialogs/
//! TableDialog.xaml(.cs)` — one window with Rows and Columns fields side
//! by side, OK/Cancel. Matches C#'s own forgiving behavior: an invalid
//! or empty field falls back to 3 (not a cancelled insert) — only the
//! Cancel button/Escape actually cancels the insert.

use windows::core::PCWSTR;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Gdi::{COLOR_BTNFACE, GetSysColorBrush};
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, IsDialogMessageW, MSG, RegisterClassW, ShowWindow,
    CW_USEDEFAULT, IDC_ARROW, LoadCursorW, SW_SHOW, WINDOW_STYLE, WNDCLASSW, WM_CLOSE,
    WM_COMMAND, WM_KEYDOWN, WS_CAPTION, WS_EX_CONTROLPARENT, WS_EX_DLGMODALFRAME,
    WS_POPUPWINDOW, WS_SYSMENU,
};

use super::framework;

pub(crate) const WINDOW_CLASS_NAME: &str = "ScanMasterTableDialogClass";
pub(crate) const WINDOW_TITLE: &str = "Insert Table";

pub(crate) const TBL_ID_ROWS_BOX: i32 = 4701;
pub(crate) const TBL_ID_COLS_BOX: i32 = 4702;
/// "First row is a header row" (the column headers screen readers say).
pub(crate) const TBL_ID_HEADER_CHECK: i32 = 4703;
// id=1 (IDOK) deliberately, not a made-up constant - IsDialogMessageW's
// Enter-key handling hardcodes WM_COMMAND id=1 whenever focus isn't
// already on a button, so this is what actually makes Enter submit the
// dialog (see the real fix + writeup for the same bug in dictionary.rs).
pub(crate) const TBL_ID_OK_BTN: i32 = 1;
pub(crate) const TBL_ID_CANCEL_BTN: i32 = 2; // IDCANCEL

thread_local! {
    static DIALOG: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
    static OWNER_HWND: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
    static RESULT: std::cell::RefCell<Option<(i32, i32, bool)>> = const { std::cell::RefCell::new(None) };
    static DONE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Modal: blocks until OK/Cancel/Escape, returns `Some((rows, cols))` on
/// OK (C#'s own forgiving parse - invalid/empty falls back to 3, this is
/// never `None` just because a field was blank), `None` only on Cancel.
pub(crate) fn show_table_dialog(hwnd_owner: HWND) -> Option<(i32, i32, bool)> {
    OWNER_HWND.with(|cell| *cell.borrow_mut() = Some(hwnd_owner));
    RESULT.with(|c| *c.borrow_mut() = None);
    DONE.with(|c| c.set(false));
    let hwnd = ensure_dialog();
    set_text(hwnd, TBL_ID_ROWS_BOX, "3");
    set_text(hwnd, TBL_ID_COLS_BOX, "3");
    framework::place_dialog(hwnd);
    unsafe { let _ = ShowWindow(hwnd, SW_SHOW); }
    framework::focus_first_control(hwnd);

    unsafe {
        let _ = windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow(hwnd_owner, false);
        let mut msg = MSG::default();
        while windows::Win32::UI::WindowsAndMessaging::GetMessageW(&mut msg, None, 0, 0).as_bool() {
            if msg.hwnd == hwnd || windows::Win32::UI::WindowsAndMessaging::IsChild(hwnd, msg.hwnd).as_bool() {
                if IsDialogMessageW(hwnd, &mut msg).as_bool() {
                    if DONE.with(|c| c.get()) { break; }
                    continue;
                }
            }
            let _ = windows::Win32::UI::WindowsAndMessaging::TranslateMessage(&msg);
            windows::Win32::UI::WindowsAndMessaging::DispatchMessageW(&msg);
            if DONE.with(|c| c.get()) { break; }
        }
        let _ = windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow(hwnd_owner, true);
        let _ = windows::Win32::UI::Input::KeyboardAndMouse::SetFocus(Some(hwnd_owner));
    }
    RESULT.with(|c| c.borrow().clone())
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
                CW_USEDEFAULT, CW_USEDEFAULT, 280, 190,
                OWNER_HWND.with(|c| c.borrow().clone()),
                None, Some(instance), None,
            ).expect("CreateWindowExW(table) failed")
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
            cbClsExtra: 0, cbWndExtra: 0, hInstance: instance.into(),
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
    let edit_class = framework::to_wide("EDIT");
    let button_class = framework::to_wide("BUTTON");

    framework::control(hwnd, instance, &static_class, "&Rows:", 0, 12, 14, 80, 18, 0);
    framework::control(hwnd, instance, &edit_class, "3", framework::EDIT_STYLE, 92, 12, 168, 22, TBL_ID_ROWS_BOX);

    framework::control(hwnd, instance, &static_class, "Co&lumns:", 0, 12, 44, 80, 18, 0);
    framework::control(hwnd, instance, &edit_class, "3", framework::EDIT_STYLE, 92, 44, 168, 22, TBL_ID_COLS_BOX);

    let header = framework::control(hwnd, instance, &button_class, "First row is a &header row", framework::CHECKBOX_STYLE, 12, 76, 248, 20, TBL_ID_HEADER_CHECK);
    unsafe {
        let _ = windows::Win32::UI::WindowsAndMessaging::SendMessageW(header, 0x00F1 /* BM_SETCHECK */, Some(windows::Win32::Foundation::WPARAM(1)), None);
    }
    framework::control(hwnd, instance, &button_class, "&OK", framework::DEFAULT_PUSHBUTTON_STYLE, 92, 110, 80, 24, TBL_ID_OK_BTN);
    framework::control(hwnd, instance, &button_class, "&Cancel", framework::PUSHBUTTON_STYLE, 180, 110, 80, 24, TBL_ID_CANCEL_BTN);
}

fn do_ok(hwnd: HWND) {
    let rows_text = get_text(hwnd, TBL_ID_ROWS_BOX);
    let cols_text = get_text(hwnd, TBL_ID_COLS_BOX);
    let rows = rows_text.trim().parse::<i32>().ok().filter(|&r| r > 0).unwrap_or(3);
    let cols = cols_text.trim().parse::<i32>().ok().filter(|&c| c > 0).unwrap_or(3);
    let header = unsafe { windows::Win32::UI::WindowsAndMessaging::GetDlgItem(Some(hwnd), TBL_ID_HEADER_CHECK) }
        .map(framework::is_checked)
        .unwrap_or(true);
    RESULT.with(|c| *c.borrow_mut() = Some((rows, cols, header)));
    DONE.with(|c| c.set(true));
    unsafe { let _ = ShowWindow(hwnd, windows::Win32::UI::WindowsAndMessaging::SW_HIDE); }
}

fn do_cancel(hwnd: HWND) {
    RESULT.with(|c| *c.borrow_mut() = None);
    DONE.with(|c| c.set(true));
    unsafe { let _ = ShowWindow(hwnd, windows::Win32::UI::WindowsAndMessaging::SW_HIDE); }
}

unsafe extern "system" fn wndproc(
    hwnd: HWND, msg: u32,
    wparam: windows::Win32::Foundation::WPARAM,
    lparam: windows::Win32::Foundation::LPARAM,
) -> windows::Win32::Foundation::LRESULT {
    match msg {
        WM_CLOSE => { do_cancel(hwnd); windows::Win32::Foundation::LRESULT(0) }
        WM_KEYDOWN if wparam.0 as u16 == VK_ESCAPE.0 as u16 => { do_cancel(hwnd); windows::Win32::Foundation::LRESULT(0) }
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as i32;
            match id {
                TBL_ID_OK_BTN => do_ok(hwnd),
                TBL_ID_CANCEL_BTN => do_cancel(hwnd),
                _ => {}
            }
            windows::Win32::Foundation::LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn get_text(hwnd: HWND, id: i32) -> String {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::GetDlgItem;
        if let Ok(child) = GetDlgItem(Some(hwnd), id) {
            return framework::get_control_text(child);
        }
    }
    String::new()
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
