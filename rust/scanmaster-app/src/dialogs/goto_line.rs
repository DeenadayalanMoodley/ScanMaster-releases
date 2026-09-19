//! Go to Line dialog (Tier 3 item 28 of `docs/plan-v2.22-phase1-dialogs.md`).
//!
//! Mirrors `ScanMaster.App/Dialogs/GoToLineDialog.xaml` — a simple
//! one-field dialog that moves the caret to the given line number.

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

pub(crate) const WINDOW_CLASS_NAME: &str = "ScanMasterGoToLineDialogClass";
pub(crate) const WINDOW_TITLE: &str = "Go to Line";

pub(crate) const GTL_ID_LINE_BOX: i32 = 4601;
pub(crate) const GTL_ID_GO_BTN: i32 = 4602;
pub(crate) const GTL_ID_CLOSE_BTN: i32 = 2; // IDCANCEL

thread_local! {
    static DIALOG: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
    static OWNER_HWND: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
}

pub(crate) fn show_goto_line_dialog(hwnd_owner: HWND) {
    OWNER_HWND.with(|cell| *cell.borrow_mut() = Some(hwnd_owner));
    let hwnd = ensure_dialog();
    set_text(hwnd, GTL_ID_LINE_BOX, "1");
    unsafe { let _ = ShowWindow(hwnd, SW_SHOW); }
    framework::focus_first_control(hwnd);
}

pub(crate) fn route_goto_line_is_dialog_message(msg: &MSG) -> bool {
    DIALOG.with(|cell| {
        cell.borrow().map(|hwnd| unsafe { IsDialogMessageW(hwnd, msg).as_bool() }).unwrap_or(false)
    })
}

fn ensure_dialog() -> HWND {
    DIALOG.with(|cell| {
        if let Some(hwnd) = *cell.borrow() { return hwnd; }
        let instance = framework::module_handle();
        register_goto_line_class(instance);
        let class_w = framework::to_wide(WINDOW_CLASS_NAME);
        let title_w = framework::to_wide(WINDOW_TITLE);
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_DLGMODALFRAME | WS_EX_CONTROLPARENT,
                PCWSTR(class_w.as_ptr()), PCWSTR(title_w.as_ptr()),
                WS_CAPTION | WS_SYSMENU | WS_POPUPWINDOW | WINDOW_STYLE(0),
                CW_USEDEFAULT, CW_USEDEFAULT, 280, 120,
                OWNER_HWND.with(|c| c.borrow().clone()),
                None, Some(instance), None,
            ).expect("CreateWindowExW(goto line) failed")
        };
        create_goto_line_controls(hwnd, instance);
        *cell.borrow_mut() = Some(hwnd);
        hwnd
    })
}

fn register_goto_line_class(instance: windows::Win32::Foundation::HINSTANCE) {
    let class_w = framework::to_wide(WINDOW_CLASS_NAME);
    unsafe {
        let wc = WNDCLASSW {
            style: windows::Win32::UI::WindowsAndMessaging::WNDCLASS_STYLES(0),
            lpfnWndProc: Some(goto_line_wndproc),
            cbClsExtra: 0, cbWndExtra: 0, hInstance: instance.into(),
            hIcon: windows::Win32::UI::WindowsAndMessaging::HICON(std::ptr::null_mut()),
            hCursor: LoadCursorW(None, IDC_ARROW).expect("LoadCursorW"),
            hbrBackground: windows::Win32::Graphics::Gdi::HBRUSH(GetSysColorBrush(COLOR_BTNFACE).0),
            lpszMenuName: PCWSTR::null(), lpszClassName: PCWSTR(class_w.as_ptr()),
        };
        let _ = RegisterClassW(&wc);
    }
}

fn create_goto_line_controls(hwnd: HWND, instance: windows::Win32::Foundation::HINSTANCE) {
    let static_class = framework::to_wide("STATIC");
    let edit_class = framework::to_wide("EDIT");
    let button_class = framework::to_wide("BUTTON");

    framework::control(hwnd, instance, &static_class, "&Line number:", 0, 12, 14, 80, 18, 0);
    framework::control(hwnd, instance, &edit_class, "1", framework::EDIT_STYLE, 100, 12, 120, 22, GTL_ID_LINE_BOX);

    framework::control(hwnd, instance, &button_class, "&Go", framework::PUSHBUTTON_STYLE, 120, 48, 70, 24, GTL_ID_GO_BTN);
    framework::control(hwnd, instance, &button_class, "&Cancel", framework::PUSHBUTTON_STYLE, 198, 48, 70, 24, GTL_ID_CLOSE_BTN);
}

unsafe extern "system" fn goto_line_wndproc(
    hwnd: HWND, msg: u32,
    wparam: windows::Win32::Foundation::WPARAM,
    lparam: windows::Win32::Foundation::LPARAM,
) -> windows::Win32::Foundation::LRESULT {
    match msg {
        WM_CLOSE => { framework::hide_dialog(hwnd); windows::Win32::Foundation::LRESULT(0) }
        WM_KEYDOWN if wparam.0 as u16 == VK_ESCAPE.0 as u16 => { framework::hide_dialog(hwnd); windows::Win32::Foundation::LRESULT(0) }
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as i32;
            match id {
                GTL_ID_CLOSE_BTN => framework::hide_dialog(hwnd),
                GTL_ID_GO_BTN => {
                    let text = get_text(hwnd, GTL_ID_LINE_BOX);
                    if let Ok(n) = text.trim().parse::<i32>() {
                        if n >= 1 {
                            if let Some(bridge) = crate::richedit_bridge_clone() {
                                use crate::editor_backend::{EditorBackend, richedit_adapter::RichEditAdapter, SelectionRange};
                                let editor = RichEditAdapter(bridge);
                                // Move caret to the start of the nth line.
                                // Paragraph separator is \r (matches both
                                // RichEdit convention and the Qt shim's
                                // getTextRange normalisation).
                                let len = editor.document_length();
                                let full = editor.text_range(SelectionRange { start: 0, end: len });
                                let mut offset = 0i32;
                                let mut current_line = 1i32;
                                for ch in full.chars() {
                                    if current_line == n {
                                        break;
                                    }
                                    if ch == '\r' {
                                        current_line += 1;
                                    }
                                    offset += 1;
                                }
                                if current_line == n {
                                    editor.set_selection(SelectionRange { start: offset, end: offset });
                                    editor.focus();
                                }
                            }
                            framework::hide_dialog(hwnd);
                        }
                    }
                }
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