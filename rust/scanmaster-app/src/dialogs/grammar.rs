//! Grammar dialog (Tier 2 item 12 of `docs/plan-v2.22-phase1-dialogs.md`).
//! Wraps `language_tool_server`. Mirrors `GrammarDialog.xaml`.

use windows::core::PCWSTR;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Gdi::{COLOR_BTNFACE, GetSysColorBrush};
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, IsDialogMessageW, MSG, RegisterClassW, ShowWindow,
    CW_USEDEFAULT, IDC_ARROW, LoadCursorW, SW_HIDE, SW_SHOW, WINDOW_STYLE, WNDCLASSW, WM_CLOSE,
    WM_COMMAND, WM_KEYDOWN, WS_CAPTION, WS_EX_CONTROLPARENT, WS_EX_DLGMODALFRAME,
    WS_POPUPWINDOW, WS_SYSMENU,
};

use super::framework;

pub(crate) const WINDOW_CLASS_NAME: &str = "ScanMasterGrammarDialogClass";
pub(crate) const WINDOW_TITLE: &str = "Grammar Check";
pub(crate) const GRAM_ID_SERVER_BOX: i32 = 3801;
pub(crate) const GRAM_ID_CHECK_BTN: i32 = 3802;
pub(crate) const GRAM_ID_ISSUE_LIST: i32 = 3803;
pub(crate) const GRAM_ID_STATUS: i32 = 3804;
pub(crate) const GRAM_ID_APPLY_BTN: i32 = 3805;
pub(crate) const GRAM_ID_CLOSE_BTN: i32 = 2;

thread_local! {
    static DIALOG: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
    static OWNER_HWND: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
}

pub(crate) fn show_grammar_dialog(hwnd_owner: HWND) {
    OWNER_HWND.with(|cell| *cell.borrow_mut() = Some(hwnd_owner));
    let hwnd = ensure_dialog();
    unsafe { let _ = ShowWindow(hwnd, SW_SHOW); }
}

pub(crate) fn route_grammar_is_dialog_message(msg: &MSG) -> bool {
    DIALOG.with(|cell| {
        cell.borrow().map(|hwnd| unsafe { IsDialogMessageW(hwnd, msg).as_bool() }).unwrap_or(false)
    })
}

fn ensure_dialog() -> HWND {
    DIALOG.with(|cell| {
        if let Some(hwnd) = *cell.borrow() { return hwnd; }
        let instance = framework::module_handle();
        register_grammar_class(instance);
        let class_w = framework::to_wide(WINDOW_CLASS_NAME);
        let title_w = framework::to_wide(WINDOW_TITLE);
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_DLGMODALFRAME | WS_EX_CONTROLPARENT,
                PCWSTR(class_w.as_ptr()), PCWSTR(title_w.as_ptr()),
                WS_CAPTION | WS_SYSMENU | WS_POPUPWINDOW | WINDOW_STYLE(0),
                CW_USEDEFAULT, CW_USEDEFAULT, 560, 480,
                OWNER_HWND.with(|c| c.borrow().clone()),
                None, Some(instance), None,
            ).expect("CreateWindowExW(grammar) failed")
        };
        create_grammar_controls(hwnd, instance);
        *cell.borrow_mut() = Some(hwnd);
        hwnd
    })
}

fn register_grammar_class(instance: windows::Win32::Foundation::HINSTANCE) {
    let class_w = framework::to_wide(WINDOW_CLASS_NAME);
    unsafe {
        let wc = WNDCLASSW {
            style: windows::Win32::UI::WindowsAndMessaging::WNDCLASS_STYLES(0),
            lpfnWndProc: Some(grammar_wndproc),
            cbClsExtra: 0, cbWndExtra: 0, hInstance: instance.into(),
            hIcon: windows::Win32::UI::WindowsAndMessaging::HICON(std::ptr::null_mut()),
            hCursor: LoadCursorW(None, IDC_ARROW).expect("LoadCursorW"),
            hbrBackground: windows::Win32::Graphics::Gdi::HBRUSH(GetSysColorBrush(COLOR_BTNFACE).0),
            lpszMenuName: PCWSTR::null(), lpszClassName: PCWSTR(class_w.as_ptr()),
        };
        let _ = RegisterClassW(&wc);
    }
}

fn create_grammar_controls(hwnd: HWND, instance: windows::Win32::Foundation::HINSTANCE) {
    let static_class = framework::to_wide("STATIC");
    let edit_class = framework::to_wide("EDIT");
    let button_class = framework::to_wide("BUTTON");
    let listbox_class = framework::to_wide("LISTBOX");

    framework::control(hwnd, instance, &static_class, "&Server URL:", 0, 12, 10, 80, 18, 0);
    framework::control(hwnd, instance, &edit_class, "https://api.languagetool.org/v2/check", framework::EDIT_STYLE, 96, 8, 360, 22, GRAM_ID_SERVER_BOX);
    framework::control(hwnd, instance, &button_class, "&Check", framework::PUSHBUTTON_STYLE, 466, 8, 80, 22, GRAM_ID_CHECK_BTN);

    framework::control(hwnd, instance, &static_class, "Issues:", 0, 12, 40, 200, 18, 0);
    framework::control(hwnd, instance, &listbox_class, "",
        windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0 | 0x0080 /* LBS_NOTIFY */ | windows::Win32::UI::WindowsAndMessaging::WS_BORDER.0 | 0x200000,
        12, 60, 534, 280, GRAM_ID_ISSUE_LIST);

    framework::control(hwnd, instance, &static_class, "", 0, 12, 350, 534, 18, GRAM_ID_STATUS);
    framework::control(hwnd, instance, &button_class, "&Apply Fix", framework::PUSHBUTTON_STYLE, 12, 380, 100, 24, GRAM_ID_APPLY_BTN);
    framework::control(hwnd, instance, &button_class, "Close", framework::PUSHBUTTON_STYLE, 446, 380, 100, 24, GRAM_ID_CLOSE_BTN);
}

unsafe extern "system" fn grammar_wndproc(
    hwnd: HWND, msg: u32,
    wparam: windows::Win32::Foundation::WPARAM,
    lparam: windows::Win32::Foundation::LPARAM,
) -> windows::Win32::Foundation::LRESULT {
    match msg {
        WM_CLOSE => { unsafe { let _ = ShowWindow(hwnd, SW_HIDE); } windows::Win32::Foundation::LRESULT(0) }
        WM_KEYDOWN if wparam.0 as u16 == VK_ESCAPE.0 as u16 => { unsafe { let _ = ShowWindow(hwnd, SW_HIDE); } windows::Win32::Foundation::LRESULT(0) }
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as i32;
            match id {
                GRAM_ID_CLOSE_BTN => unsafe { let _ = ShowWindow(hwnd, SW_HIDE); },
                GRAM_ID_CHECK_BTN => {
                    // TODO: call language_tool_server when wired
                    set_status(hwnd, "Grammar check not yet wired to the LanguageTool server.");
                }
                _ => {}
            }
            windows::Win32::Foundation::LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn set_status(hwnd: HWND, text: &str) {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SetWindowTextW};
        if let Ok(child) = GetDlgItem(Some(hwnd), GRAM_ID_STATUS) {
            let wide = framework::to_wide(text);
            let _ = SetWindowTextW(child, PCWSTR(wide.as_ptr()));
        }
    }
}