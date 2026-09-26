//! Language dialog - real port of `LanguageDialog.xaml.cs`. Real gap
//! fixed: `Format > Language` used to hardcode the selection's language to
//! `1033` (English-US) with no picker UI at all. Enumerates every real
//! installed Windows locale via `EnumSystemLocalesEx` (the native
//! equivalent of C#'s `CultureInfo.GetCultures(CultureTypes.AllCultures)`
//! - not a hardcoded list), with the same live filter-as-you-type box.

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Globalization::{
    EnumSystemLocalesEx, GetLocaleInfoEx, LocaleNameToLCID, LOCALE_ALL, LOCALE_SLOCALIZEDDISPLAYNAME,
};
use windows::Win32::Graphics::Gdi::{COLOR_BTNFACE, GetSysColorBrush};
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, IsDialogMessageW, MSG, RegisterClassW, ShowWindow,
    CW_USEDEFAULT, IDC_ARROW, LoadCursorW, SW_SHOW, WINDOW_STYLE, WNDCLASSW, WM_CLOSE,
    WM_COMMAND, WM_KEYDOWN, WS_CAPTION, WS_EX_CONTROLPARENT, WS_EX_DLGMODALFRAME,
    WS_POPUPWINDOW, WS_SYSMENU,
};

use super::framework;

pub(crate) const WINDOW_CLASS_NAME: &str = "ScanMasterLanguageDialogClass";
pub(crate) const WINDOW_TITLE: &str = "Language";

pub(crate) const LG_ID_FILTER: i32 = 5801;
pub(crate) const LG_ID_LIST: i32 = 5802;
pub(crate) const LG_ID_OK_BTN: i32 = 1;
pub(crate) const LG_ID_CLOSE_BTN: i32 = 2;

#[derive(Clone)]
struct LocaleEntry {
    lcid: u32,
    display: String,
}

thread_local! {
    static DIALOG: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
    static OWNER_HWND: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
    static ALL_LOCALES: std::cell::RefCell<Vec<LocaleEntry>> = const { std::cell::RefCell::new(Vec::new()) };
    static SHOWN_LOCALES: std::cell::RefCell<Vec<LocaleEntry>> = const { std::cell::RefCell::new(Vec::new()) };
}

unsafe extern "system" fn locale_enum_proc(name: PCWSTR, _flags: u32, lparam: LPARAM) -> windows::core::BOOL {
    let out = unsafe { &mut *(lparam.0 as *mut Vec<LocaleEntry>) };
    let name_str = unsafe { name.to_string() }.unwrap_or_default();
    if name_str.is_empty() {
        return windows::core::BOOL(1);
    }
    let lcid = unsafe { LocaleNameToLCID(PCWSTR(name.0), 0) };
    if lcid == 0 {
        return windows::core::BOOL(1);
    }
    let mut buf = [0u16; 128];
    let len = unsafe { GetLocaleInfoEx(PCWSTR(name.0), LOCALE_SLOCALIZEDDISPLAYNAME, Some(&mut buf)) };
    let display_name = if len > 0 {
        String::from_utf16_lossy(&buf[..(len as usize).saturating_sub(1)])
    } else {
        name_str.clone()
    };
    out.push(LocaleEntry { lcid, display: format!("{display_name} [{name_str}]") });
    windows::core::BOOL(1)
}

fn enumerate_locales() -> Vec<LocaleEntry> {
    let mut collected: Vec<LocaleEntry> = Vec::new();
    unsafe {
        let _ = EnumSystemLocalesEx(
            Some(locale_enum_proc),
            LOCALE_ALL,
            LPARAM(&mut collected as *mut Vec<LocaleEntry> as isize),
            None,
        );
    }
    collected.sort_by(|a, b| a.display.cmp(&b.display));
    collected
}

pub(crate) fn show_language_dialog(hwnd_owner: HWND) {
    OWNER_HWND.with(|cell| *cell.borrow_mut() = Some(hwnd_owner));
    let hwnd = ensure_dialog();

    if ALL_LOCALES.with(|c| c.borrow().is_empty()) {
        let locales = enumerate_locales();
        ALL_LOCALES.with(|c| *c.borrow_mut() = locales);
    }
    set_text(hwnd, LG_ID_FILTER, "");
    populate_list(hwnd, "");
    framework::place_dialog(hwnd);
    unsafe { let _ = ShowWindow(hwnd, SW_SHOW); }
    framework::focus_first_control(hwnd);
}

pub(crate) fn route_language_is_dialog_message(msg: &MSG) -> bool {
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
                CW_USEDEFAULT, CW_USEDEFAULT, 420, 400,
                OWNER_HWND.with(|c| c.borrow().clone()),
                None, Some(instance), None,
            ).expect("CreateWindowExW(language) failed")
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
    let edit_class = framework::to_wide("EDIT");

    framework::control(hwnd, instance, &static_class, "&Filter:", 0, 12, 10, 60, 18, 0);
    framework::control(hwnd, instance, &edit_class, "", framework::EDIT_STYLE, 76, 8, 320, 22, LG_ID_FILTER);

    // Label just before the list: a screen reader names the list from it.
    framework::control(hwnd, instance, &static_class, "&Languages:", 0, 12, 38, 200, 18, 0);
    framework::control(hwnd, instance, &listbox_class, "",
        windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0
            | windows::Win32::UI::WindowsAndMessaging::WS_BORDER.0 | 0x200000 /* WS_VSCROLL */,
        12, 58, 384, 260, LG_ID_LIST);

    framework::control(hwnd, instance, &button_class, "OK", framework::PUSHBUTTON_STYLE, 216, 326, 85, 26, LG_ID_OK_BTN);
    framework::control(hwnd, instance, &button_class, "Cancel", framework::PUSHBUTTON_STYLE, 311, 326, 85, 26, LG_ID_CLOSE_BTN);
}

fn populate_list(hwnd: HWND, filter: &str) {
    let filter_lower = filter.to_lowercase();
    let matches: Vec<LocaleEntry> = ALL_LOCALES.with(|c| {
        c.borrow()
            .iter()
            .filter(|e| filter_lower.is_empty() || e.display.to_lowercase().contains(&filter_lower))
            .cloned()
            .collect()
    });

    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, LB_RESETCONTENT, LB_ADDSTRING};
        if let Ok(list) = GetDlgItem(Some(hwnd), LG_ID_LIST) {
            let _ = SendMessageW(list, LB_RESETCONTENT, Some(WPARAM(0)), Some(LPARAM(0)));
            for entry in &matches {
                let wide = framework::to_wide(&entry.display);
                let _ = SendMessageW(list, LB_ADDSTRING, Some(WPARAM(0)), Some(LPARAM(wide.as_ptr() as isize)));
            }
        }
    }
    SHOWN_LOCALES.with(|c| *c.borrow_mut() = matches);
}

fn do_ok(hwnd: HWND) {
    let idx = unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, LB_GETCURSEL};
        let Ok(list) = GetDlgItem(Some(hwnd), LG_ID_LIST) else { return };
        let sel = SendMessageW(list, LB_GETCURSEL, Some(WPARAM(0)), Some(LPARAM(0))).0;
        if sel < 0 { return; }
        sel as usize
    };
    let lcid = SHOWN_LOCALES.with(|c| c.borrow().get(idx).map(|e| e.lcid));
    if let Some(lcid) = lcid {
        crate::with_active_editor(|editor| editor.set_selection_language(lcid as i32));
    }
    framework::hide_dialog(hwnd);
}

unsafe extern "system" fn wndproc(
    hwnd: HWND, msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_CLOSE => { framework::hide_dialog(hwnd); LRESULT(0) }
        WM_KEYDOWN if wparam.0 as u16 == VK_ESCAPE.0 as u16 => { framework::hide_dialog(hwnd); LRESULT(0) }
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as i32;
            let code = ((wparam.0 >> 16) & 0xFFFF) as u16;
            match id {
                LG_ID_CLOSE_BTN => framework::hide_dialog(hwnd),
                LG_ID_OK_BTN => do_ok(hwnd),
                LG_ID_FILTER if code == 0x0300 /* EN_CHANGE */ => {
                    let text = get_text(hwnd, LG_ID_FILTER);
                    populate_list(hwnd, &text);
                }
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

fn get_text(hwnd: HWND, id: i32) -> String {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::GetDlgItem;
        if let Ok(child) = GetDlgItem(Some(hwnd), id) {
            return framework::get_control_text(child);
        }
    }
    String::new()
}
