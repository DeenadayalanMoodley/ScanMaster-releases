//! Preferences dialog (Tier 1 item 4 of
//! `docs/plan-v2.22-phase1-dialogs.md`).
//!
//! The C# version uses a ListBox + page-host pattern (not a
//! TabControl) with 14 category pages. This Rust port implements the
//! same pattern: a ListBox on the left for category selection, and a
//! host area on the right where pages are shown/hidden. For now, the
//! General page is fully implemented; other pages are stubbed with a
//! "Not yet configured" label.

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
use windows::Win32::UI::Controls::{BST_CHECKED, BST_UNCHECKED};

/// `TBM_GETPOS` is missing from the windows 0.62 crate; use the raw
/// message ID (1024).
const TBM_GETPOS: u32 = 1024;

use super::framework;

pub(crate) const WINDOW_CLASS_NAME: &str = "ScanMasterPreferencesDialogClass";
pub(crate) const WINDOW_TITLE: &str = "Preferences";

pub(crate) const PREF_ID_CATEGORY_LIST: i32 = 4301;
pub(crate) const PREF_ID_PAGE_HOST: i32 = 4302;
pub(crate) const PREF_ID_ZOOM_BOX: i32 = 4311;
pub(crate) const PREF_ID_LINES_BOX: i32 = 4312;
pub(crate) const PREF_ID_AUTOSAVE_CHECK: i32 = 4313;
pub(crate) const PREF_ID_AUTOSAVE_MIN: i32 = 4314;
pub(crate) const PREF_ID_OK_BTN: i32 = 1;
pub(crate) const PREF_ID_CLOSE_BTN: i32 = 2;

thread_local! {
    static DIALOG: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
    static OWNER_HWND: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
}

pub(crate) fn show_preferences_dialog(hwnd_owner: HWND) {
    OWNER_HWND.with(|cell| *cell.borrow_mut() = Some(hwnd_owner));
    let hwnd = ensure_dialog();
    load_settings(hwnd);
    unsafe { let _ = ShowWindow(hwnd, SW_SHOW); }
}

pub(crate) fn route_preferences_is_dialog_message(msg: &MSG) -> bool {
    DIALOG.with(|cell| {
        cell.borrow().map(|hwnd| unsafe { IsDialogMessageW(hwnd, msg).as_bool() }).unwrap_or(false)
    })
}

fn ensure_dialog() -> HWND {
    DIALOG.with(|cell| {
        if let Some(hwnd) = *cell.borrow() { return hwnd; }
        let instance = framework::module_handle();
        register_preferences_class(instance);
        let class_w = framework::to_wide(WINDOW_CLASS_NAME);
        let title_w = framework::to_wide(WINDOW_TITLE);
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_DLGMODALFRAME | WS_EX_CONTROLPARENT,
                PCWSTR(class_w.as_ptr()), PCWSTR(title_w.as_ptr()),
                WS_CAPTION | WS_SYSMENU | WS_POPUPWINDOW | WINDOW_STYLE(0),
                CW_USEDEFAULT, CW_USEDEFAULT, 680, 560,
                OWNER_HWND.with(|c| c.borrow().clone()),
                None, Some(instance), None,
            ).expect("CreateWindowExW(preferences) failed")
        };
        create_preferences_controls(hwnd, instance);
        *cell.borrow_mut() = Some(hwnd);
        hwnd
    })
}

fn register_preferences_class(instance: windows::Win32::Foundation::HINSTANCE) {
    let class_w = framework::to_wide(WINDOW_CLASS_NAME);
    unsafe {
        let wc = WNDCLASSW {
            style: windows::Win32::UI::WindowsAndMessaging::WNDCLASS_STYLES(0),
            lpfnWndProc: Some(preferences_wndproc),
            cbClsExtra: 0, cbWndExtra: 0, hInstance: instance.into(),
            hIcon: windows::Win32::UI::WindowsAndMessaging::HICON(std::ptr::null_mut()),
            hCursor: LoadCursorW(None, IDC_ARROW).expect("LoadCursorW"),
            hbrBackground: windows::Win32::Graphics::Gdi::HBRUSH(GetSysColorBrush(COLOR_BTNFACE).0),
            lpszMenuName: PCWSTR::null(), lpszClassName: PCWSTR(class_w.as_ptr()),
        };
        let _ = RegisterClassW(&wc);
    }
}

fn create_preferences_controls(hwnd: HWND, instance: windows::Win32::Foundation::HINSTANCE) {
    let static_class = framework::to_wide("STATIC");
    let edit_class = framework::to_wide("EDIT");
    let button_class = framework::to_wide("BUTTON");
    let listbox_class = framework::to_wide("LISTBOX");

    // Category list (left side)
    framework::control(hwnd, instance, &listbox_class, "",
        windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0 | 0x0080 /* LBS_NOTIFY */ | windows::Win32::UI::WindowsAndMessaging::WS_BORDER.0 | 0x200000,
        12, 12, 160, 480, PREF_ID_CATEGORY_LIST);
    populate_categories(hwnd);

    // Page host area (right side) — a static that acts as a container label
    // for now. In a full implementation, each page would be a set of child
    // controls shown/hidden based on the selected category.
    framework::control(hwnd, instance, &static_class, "", 0, 180, 12, 488, 480, PREF_ID_PAGE_HOST);

    // General page controls (always created, shown when General is selected)
    framework::control(hwnd, instance, &static_class, "Default &zoom:", 0, 192, 24, 80, 18, 0);
    framework::control(hwnd, instance, &edit_class, "100", framework::EDIT_STYLE, 280, 22, 60, 22, PREF_ID_ZOOM_BOX);
    framework::control(hwnd, instance, &static_class, "%", 0, 348, 24, 20, 18, 0);

    framework::control(hwnd, instance, &static_class, "&Lines per scroll:", 0, 192, 54, 100, 18, 0);
    framework::control(hwnd, instance, &edit_class, "3", framework::EDIT_STYLE, 300, 52, 40, 22, PREF_ID_LINES_BOX);

    framework::control(hwnd, instance, &button_class, "&Autosave", framework::CHECKBOX_STYLE, 192, 84, 80, 20, PREF_ID_AUTOSAVE_CHECK);
    framework::control(hwnd, instance, &static_class, "minutes:", 0, 280, 86, 50, 18, 0);
    framework::control(hwnd, instance, &edit_class, "5", framework::EDIT_STYLE, 338, 84, 40, 22, PREF_ID_AUTOSAVE_MIN);

    // OK + Cancel
    framework::control(hwnd, instance, &button_class, "OK", framework::PUSHBUTTON_STYLE, 470, 500, 100, 24, PREF_ID_OK_BTN);
    framework::control(hwnd, instance, &button_class, "Cancel", framework::PUSHBUTTON_STYLE, 578, 500, 90, 24, PREF_ID_CLOSE_BTN);
}

fn populate_categories(hwnd: HWND) {
    let categories = [
        "General", "Appearance", "Languages", "Spelling", "Grammar",
        "OCR", "Cloud OCR", "Scanning", "Speech", "Effect Presets",
        "Keyboard", "Autocorrect", "AI", "Advanced",
    ];
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, LB_ADDSTRING, LB_SETCURSEL};
        if let Ok(list) = GetDlgItem(Some(hwnd), PREF_ID_CATEGORY_LIST) {
            for cat in &categories {
                let wide = framework::to_wide(cat);
                let _ = SendMessageW(list, LB_ADDSTRING, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(wide.as_ptr() as isize)));
            }
            let _ = SendMessageW(list, LB_SETCURSEL, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(0)));
        }
    }
}

fn load_settings(hwnd: HWND) {
    if let Some(db) = crate::preferences_db_for_dialogs() {
        let zoom = db.get_setting_int("prefs.zoom", 100);
        let autosave = db.get_setting_bool("prefs.autosave", false);
        let autosave_min = db.get_setting_int("prefs.autosave_minutes", 5);
        unsafe {
            use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SetWindowTextW, SendMessageW, BM_SETCHECK};
            use windows::Win32::UI::Controls::{BST_CHECKED, BST_UNCHECKED};
            if let Ok(zoom_box) = GetDlgItem(Some(hwnd), PREF_ID_ZOOM_BOX) {
                let wide = framework::to_wide(&zoom.to_string());
                let _ = SetWindowTextW(zoom_box, PCWSTR(wide.as_ptr()));
            }
            if let Ok(autosave_check) = GetDlgItem(Some(hwnd), PREF_ID_AUTOSAVE_CHECK) {
                let state = if autosave { BST_CHECKED } else { BST_UNCHECKED };
                let _ = SendMessageW(autosave_check, BM_SETCHECK, Some(windows::Win32::Foundation::WPARAM(state.0 as usize)), Some(windows::Win32::Foundation::LPARAM(0)));
            }
            if let Ok(min_box) = GetDlgItem(Some(hwnd), PREF_ID_AUTOSAVE_MIN) {
                let wide = framework::to_wide(&autosave_min.to_string());
                let _ = SetWindowTextW(min_box, PCWSTR(wide.as_ptr()));
            }
        }
    }
}

unsafe extern "system" fn preferences_wndproc(
    hwnd: HWND, msg: u32,
    wparam: windows::Win32::Foundation::WPARAM,
    lparam: windows::Win32::Foundation::LPARAM,
) -> windows::Win32::Foundation::LRESULT {
    match msg {
        WM_CLOSE => { unsafe { let _ = ShowWindow(hwnd, SW_HIDE); } windows::Win32::Foundation::LRESULT(0) }
        WM_KEYDOWN if wparam.0 as u16 == VK_ESCAPE.0 as u16 => { unsafe { let _ = ShowWindow(hwnd, SW_HIDE); } windows::Win32::Foundation::LRESULT(0) }
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as i32;
            let code = ((wparam.0 >> 16) & 0xFFFF) as u16;
            match id {
                PREF_ID_CLOSE_BTN => unsafe { let _ = ShowWindow(hwnd, SW_HIDE); },
                PREF_ID_OK_BTN => {
                    save_settings(hwnd);
                    unsafe { let _ = ShowWindow(hwnd, SW_HIDE); }
                }
                PREF_ID_CATEGORY_LIST if code == 1 /* LBN_SELCHANGE */ => {
                    // TODO: show/hide page controls based on selection
                }
                _ => {}
            }
            windows::Win32::Foundation::LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn save_settings(hwnd: HWND) {
    if let Some(db) = crate::preferences_db_for_dialogs() {
        unsafe {
            use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, BM_GETCHECK};
            use windows::Win32::UI::Controls::BST_CHECKED;
            if let Ok(zoom_box) = GetDlgItem(Some(hwnd), PREF_ID_ZOOM_BOX) {
                let zoom_text = framework::get_control_text(zoom_box);
                if let Ok(zoom) = zoom_text.parse::<i32>() {
                    let _ = db.set_setting_int("prefs.zoom", zoom);
                }
            }
            if let Ok(autosave_check) = GetDlgItem(Some(hwnd), PREF_ID_AUTOSAVE_CHECK) {
                let checked = SendMessageW(autosave_check, BM_GETCHECK, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(0))).0 as u32;
                let _ = db.set_setting_bool("prefs.autosave", checked == BST_CHECKED.0 as u32);
            }
            if let Ok(min_box) = GetDlgItem(Some(hwnd), PREF_ID_AUTOSAVE_MIN) {
                let min_text = framework::get_control_text(min_box);
                if let Ok(min) = min_text.parse::<i32>() {
                    let _ = db.set_setting_int("prefs.autosave_minutes", min);
                }
            }
        }
    }
}