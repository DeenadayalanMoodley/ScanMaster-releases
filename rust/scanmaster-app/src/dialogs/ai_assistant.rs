//! AI Assistant dialog (Tier 2 item 15 of `docs/plan-v2.22-phase1-dialogs.md`).
//! Wraps `ai_providers`. Mirrors `AiAssistantDialog.xaml`.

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

pub(crate) const WINDOW_CLASS_NAME: &str = "ScanMasterAiAssistantDialogClass";
pub(crate) const WINDOW_TITLE: &str = "AI Assistant";
pub(crate) const AI_ID_PROMPT_BOX: i32 = 4001;
pub(crate) const AI_ID_SEND_BTN: i32 = 4002;
pub(crate) const AI_ID_RESPONSE_BOX: i32 = 4003;
pub(crate) const AI_ID_STATUS: i32 = 4004;
pub(crate) const AI_ID_INSERT_BTN: i32 = 4005;
pub(crate) const AI_ID_CLOSE_BTN: i32 = 2;

thread_local! {
    static DIALOG: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
    static OWNER_HWND: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
}

pub(crate) fn show_ai_assistant_dialog(hwnd_owner: HWND) {
    OWNER_HWND.with(|cell| *cell.borrow_mut() = Some(hwnd_owner));
    let hwnd = ensure_dialog();
    unsafe { let _ = ShowWindow(hwnd, SW_SHOW); }
}

pub(crate) fn route_ai_assistant_is_dialog_message(msg: &MSG) -> bool {
    DIALOG.with(|cell| {
        cell.borrow().map(|hwnd| unsafe { IsDialogMessageW(hwnd, msg).as_bool() }).unwrap_or(false)
    })
}

fn ensure_dialog() -> HWND {
    DIALOG.with(|cell| {
        if let Some(hwnd) = *cell.borrow() { return hwnd; }
        let instance = framework::module_handle();
        register_ai_class(instance);
        let class_w = framework::to_wide(WINDOW_CLASS_NAME);
        let title_w = framework::to_wide(WINDOW_TITLE);
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_DLGMODALFRAME | WS_EX_CONTROLPARENT,
                PCWSTR(class_w.as_ptr()), PCWSTR(title_w.as_ptr()),
                WS_CAPTION | WS_SYSMENU | WS_POPUPWINDOW | WINDOW_STYLE(0),
                CW_USEDEFAULT, CW_USEDEFAULT, 540, 560,
                OWNER_HWND.with(|c| c.borrow().clone()),
                None, Some(instance), None,
            ).expect("CreateWindowExW(ai assistant) failed")
        };
        create_ai_controls(hwnd, instance);
        *cell.borrow_mut() = Some(hwnd);
        hwnd
    })
}

fn register_ai_class(instance: windows::Win32::Foundation::HINSTANCE) {
    let class_w = framework::to_wide(WINDOW_CLASS_NAME);
    unsafe {
        let wc = WNDCLASSW {
            style: windows::Win32::UI::WindowsAndMessaging::WNDCLASS_STYLES(0),
            lpfnWndProc: Some(ai_wndproc),
            cbClsExtra: 0, cbWndExtra: 0, hInstance: instance.into(),
            hIcon: windows::Win32::UI::WindowsAndMessaging::HICON(std::ptr::null_mut()),
            hCursor: LoadCursorW(None, IDC_ARROW).expect("LoadCursorW"),
            hbrBackground: windows::Win32::Graphics::Gdi::HBRUSH(GetSysColorBrush(COLOR_BTNFACE).0),
            lpszMenuName: PCWSTR::null(), lpszClassName: PCWSTR(class_w.as_ptr()),
        };
        let _ = RegisterClassW(&wc);
    }
}

fn create_ai_controls(hwnd: HWND, instance: windows::Win32::Foundation::HINSTANCE) {
    let static_class = framework::to_wide("STATIC");
    let edit_class = framework::to_wide("EDIT");
    let button_class = framework::to_wide("BUTTON");

    // Provider info
    framework::control(hwnd, instance, &static_class, "AI Assistant", 0, 12, 10, 516, 18, 0);

    // Prompt
    framework::control(hwnd, instance, &static_class, "&Prompt:", 0, 12, 40, 60, 18, 0);
    framework::control(hwnd, instance, &edit_class, "",
        framework::EDIT_STYLE | 0x0040 /* ES_MULTILINE */ | 0x200000 | 0x100000,
        12, 60, 516, 120, AI_ID_PROMPT_BOX);

    framework::control(hwnd, instance, &button_class, "&Send", framework::PUSHBUTTON_STYLE, 12, 190, 80, 24, AI_ID_SEND_BTN);
    framework::control(hwnd, instance, &button_class, "&Clear", framework::PUSHBUTTON_STYLE, 100, 190, 80, 24, 4006);

    // Response
    framework::control(hwnd, instance, &static_class, "Response:", 0, 12, 224, 60, 18, 0);
    framework::control(hwnd, instance, &edit_class, "",
        framework::EDIT_STYLE | 0x0008 /* ES_READONLY */ | 0x0040 | 0x200000 | 0x100000,
        12, 244, 516, 200, AI_ID_RESPONSE_BOX);

    // Status
    framework::control(hwnd, instance, &static_class, "", 0, 12, 450, 516, 18, AI_ID_STATUS);

    // Buttons
    framework::control(hwnd, instance, &button_class, "&Insert at Cursor", framework::PUSHBUTTON_STYLE, 12, 480, 120, 24, AI_ID_INSERT_BTN);
    framework::control(hwnd, instance, &button_class, "Close", framework::PUSHBUTTON_STYLE, 428, 480, 100, 24, AI_ID_CLOSE_BTN);
}

unsafe extern "system" fn ai_wndproc(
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
                AI_ID_CLOSE_BTN => unsafe { let _ = ShowWindow(hwnd, SW_HIDE); },
                AI_ID_SEND_BTN => {
                    set_status(hwnd, "AI providers not yet wired. Configure in Preferences > AI.");
                }
                AI_ID_INSERT_BTN => {
                    // TODO: insert response at cursor
                }
                4006 => {
                    // Clear
                    set_text(hwnd, AI_ID_PROMPT_BOX, "");
                    set_text(hwnd, AI_ID_RESPONSE_BOX, "");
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
        if let Ok(child) = GetDlgItem(Some(hwnd), AI_ID_STATUS) {
            let wide = framework::to_wide(text);
            let _ = SetWindowTextW(child, PCWSTR(wide.as_ptr()));
        }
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