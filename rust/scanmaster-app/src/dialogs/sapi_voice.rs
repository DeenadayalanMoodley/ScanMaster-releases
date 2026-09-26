//! SAPI Voice picker - real gap fixed here: `Speech > SAPI Tags > Voice`
//! used to be a free-text `show_input_dialog` prompt ("Enter voice name:")
//! with no validation and no way to know what's actually installed - a typo
//! silently produces a `<voice name="...">` tag SAPI can't resolve. This
//! lists the real, currently-installed voices via `sapi5::list_voices()`
//! (the same enumeration `Sapi5Engine` itself uses), matching the C#
//! `SapiTagDialog`'s `ComboBox` populated from `SpeechSynthesizer.
//! GetInstalledVoices()`.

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

pub(crate) const WINDOW_CLASS_NAME: &str = "ScanMasterSapiVoiceDialogClass";
pub(crate) const WINDOW_TITLE: &str = "Insert SAPI Voice Tag";

pub(crate) const SV_ID_LIST: i32 = 6001;
pub(crate) const SV_ID_OK_BTN: i32 = 1;
pub(crate) const SV_ID_CLOSE_BTN: i32 = 2;

thread_local! {
    static DIALOG: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
    static OWNER_HWND: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
    static VOICES: std::cell::RefCell<Vec<crate::sapi5::VoiceInfo>> = const { std::cell::RefCell::new(Vec::new()) };
}

pub(crate) fn show_sapi_voice_dialog(hwnd_owner: HWND) {
    OWNER_HWND.with(|cell| *cell.borrow_mut() = Some(hwnd_owner));
    let hwnd = ensure_dialog();
    populate_list(hwnd);
    framework::place_dialog(hwnd);
    unsafe { let _ = ShowWindow(hwnd, SW_SHOW); }
    framework::focus_first_control(hwnd);
}

pub(crate) fn route_sapi_voice_is_dialog_message(msg: &MSG) -> bool {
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
                // Heightened from 340 - GetWindowRect on the live OK button
                // showed its bottom edge (349) literally past the window's
                // own outer bottom edge (340), a genuine clip (not just a
                // tight-but-fitting margin).
                CW_USEDEFAULT, CW_USEDEFAULT, 400, 370,
                OWNER_HWND.with(|c| c.borrow().clone()),
                None, Some(instance), None,
            ).expect("CreateWindowExW(sapi voice) failed")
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
    let button_class = framework::to_wide("BUTTON");
    let listbox_class = framework::to_wide("LISTBOX");

    framework::control(hwnd, instance, &static_class, "&Installed voices:", 0, 12, 10, 300, 18, 0);
    framework::control(hwnd, instance, &listbox_class, "",
        windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0
            | windows::Win32::UI::WindowsAndMessaging::WS_BORDER.0 | 0x200000 /* WS_VSCROLL */,
        12, 30, 360, 250, SV_ID_LIST);

    framework::control(hwnd, instance, &button_class, "OK", framework::PUSHBUTTON_STYLE, 202, 292, 80, 26, SV_ID_OK_BTN);
    framework::control(hwnd, instance, &button_class, "Cancel", framework::PUSHBUTTON_STYLE, 292, 292, 80, 26, SV_ID_CLOSE_BTN);
}

fn populate_list(hwnd: HWND) {
    let voices = crate::sapi5::list_voices().unwrap_or_default();
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, LB_RESETCONTENT, LB_ADDSTRING};
        if let Ok(list) = GetDlgItem(Some(hwnd), SV_ID_LIST) {
            let _ = SendMessageW(list, LB_RESETCONTENT, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(0)));
            if voices.is_empty() {
                let wide = framework::to_wide("(no SAPI voices installed)");
                let _ = SendMessageW(list, LB_ADDSTRING, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(wide.as_ptr() as isize)));
            } else {
                for v in &voices {
                    let label = format!("{} ({}, {})", v.name, v.language, v.gender);
                    let wide = framework::to_wide(&label);
                    let _ = SendMessageW(list, LB_ADDSTRING, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(wide.as_ptr() as isize)));
                }
            }
        }
    }
    VOICES.with(|c| *c.borrow_mut() = voices);
}

fn do_ok(hwnd: HWND) {
    let idx = unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, LB_GETCURSEL};
        let Ok(list) = GetDlgItem(Some(hwnd), SV_ID_LIST) else { return };
        let sel = SendMessageW(list, LB_GETCURSEL, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(0))).0;
        if sel < 0 { return; }
        sel as usize
    };
    let name = VOICES.with(|c| c.borrow().get(idx).map(|v| v.name.clone()));
    if let Some(name) = name {
        crate::insert_sapi_tag(&format!("<voice name=\"{name}\">"), "</voice>");
        println!("[scanmaster-app] Speech > SAPI Tags > Voice -> inserted real installed voice \"{name}\"");
    }
    framework::hide_dialog(hwnd);
}

unsafe extern "system" fn wndproc(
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
                SV_ID_CLOSE_BTN => framework::hide_dialog(hwnd),
                SV_ID_OK_BTN => do_ok(hwnd),
                _ => {}
            }
            windows::Win32::Foundation::LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
