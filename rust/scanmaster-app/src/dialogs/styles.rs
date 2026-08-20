//! Styles dialog (Tier 3 item 19 of `docs/plan-v2.22-phase1-dialogs.md`).
//!
//! Mirrors `ScanMaster.App/Dialogs/StylesDialog.xaml` — style list on
//! the left, style editor on the right (name, based-on, font, size,
//! colour, bold/italic/underline, alignment, spacing, preview).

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

pub(crate) const WINDOW_CLASS_NAME: &str = "ScanMasterStylesDialogClass";
pub(crate) const WINDOW_TITLE: &str = "Styles Manager";

pub(crate) const ST_ID_STYLE_LIST: i32 = 5001;
pub(crate) const ST_ID_NEW_BTN: i32 = 5002;
pub(crate) const ST_ID_DELETE_BTN: i32 = 5003;
pub(crate) const ST_ID_NAME_BOX: i32 = 5011;
pub(crate) const ST_ID_BASED_ON_COMBO: i32 = 5012;
pub(crate) const ST_ID_FONT_COMBO: i32 = 5013;
pub(crate) const ST_ID_SIZE_BOX: i32 = 5014;
pub(crate) const ST_ID_COLOUR_BOX: i32 = 5015;
pub(crate) const ST_ID_BOLD: i32 = 5016;
pub(crate) const ST_ID_ITALIC: i32 = 5017;
pub(crate) const ST_ID_UNDERLINE: i32 = 5018;
pub(crate) const ST_ID_ALIGN_COMBO: i32 = 5019;
pub(crate) const ST_ID_SPACE_BEFORE_BOX: i32 = 5020;
pub(crate) const ST_ID_SPACE_AFTER_BOX: i32 = 5021;
pub(crate) const ST_ID_PREVIEW: i32 = 5022;
pub(crate) const ST_ID_APPLY_BTN: i32 = 5031;
pub(crate) const ST_ID_OK_BTN: i32 = 1;
pub(crate) const ST_ID_CLOSE_BTN: i32 = 2;

thread_local! {
    static DIALOG: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
    static OWNER_HWND: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
}

pub(crate) fn show_styles_dialog(hwnd_owner: HWND) {
    OWNER_HWND.with(|cell| *cell.borrow_mut() = Some(hwnd_owner));
    let hwnd = ensure_dialog();
    populate_styles(hwnd);
    unsafe { let _ = ShowWindow(hwnd, SW_SHOW); }
    framework::focus_first_control(hwnd);
}

pub(crate) fn route_styles_is_dialog_message(msg: &MSG) -> bool {
    DIALOG.with(|cell| {
        cell.borrow().map(|hwnd| unsafe { IsDialogMessageW(hwnd, msg).as_bool() }).unwrap_or(false)
    })
}

fn ensure_dialog() -> HWND {
    DIALOG.with(|cell| {
        if let Some(hwnd) = *cell.borrow() { return hwnd; }
        let instance = framework::module_handle();
        register_styles_class(instance);
        let class_w = framework::to_wide(WINDOW_CLASS_NAME);
        let title_w = framework::to_wide(WINDOW_TITLE);
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_DLGMODALFRAME | WS_EX_CONTROLPARENT,
                PCWSTR(class_w.as_ptr()), PCWSTR(title_w.as_ptr()),
                WS_CAPTION | WS_SYSMENU | WS_POPUPWINDOW | WINDOW_STYLE(0),
                CW_USEDEFAULT, CW_USEDEFAULT, 560, 500,
                OWNER_HWND.with(|c| c.borrow().clone()),
                None, Some(instance), None,
            ).expect("CreateWindowExW(styles) failed")
        };
        create_styles_controls(hwnd, instance);
        *cell.borrow_mut() = Some(hwnd);
        hwnd
    })
}

fn register_styles_class(instance: windows::Win32::Foundation::HINSTANCE) {
    let class_w = framework::to_wide(WINDOW_CLASS_NAME);
    unsafe {
        let wc = WNDCLASSW {
            style: windows::Win32::UI::WindowsAndMessaging::WNDCLASS_STYLES(0),
            lpfnWndProc: Some(styles_wndproc),
            cbClsExtra: 0, cbWndExtra: 0, hInstance: instance.into(),
            hIcon: windows::Win32::UI::WindowsAndMessaging::HICON(std::ptr::null_mut()),
            hCursor: LoadCursorW(None, IDC_ARROW).expect("LoadCursorW"),
            hbrBackground: windows::Win32::Graphics::Gdi::HBRUSH(GetSysColorBrush(COLOR_BTNFACE).0),
            lpszMenuName: PCWSTR::null(), lpszClassName: PCWSTR(class_w.as_ptr()),
        };
        let _ = RegisterClassW(&wc);
    }
}

fn create_styles_controls(hwnd: HWND, instance: windows::Win32::Foundation::HINSTANCE) {
    let static_class = framework::to_wide("STATIC");
    let edit_class = framework::to_wide("EDIT");
    let button_class = framework::to_wide("BUTTON");
    let listbox_class = framework::to_wide("LISTBOX");
    let combobox_class = framework::to_wide("COMBOBOX");

    // Style list (left)
    framework::control(hwnd, instance, &static_class, "&Styles:", 0, 12, 10, 160, 18, 0);
    // Real bug fixed: missing LBS_NOTIFY (0x0001) meant this listbox never
    // sent LBN_SELCHANGE, so the selchange handler below never ran - same
    // class of bug as preferences.rs's category list.
    framework::control(hwnd, instance, &listbox_class, "",
        windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0 | 0x0001 | 0x0080 | windows::Win32::UI::WindowsAndMessaging::WS_BORDER.0 | 0x200000,
        12, 30, 160, 380, ST_ID_STYLE_LIST);
    framework::control(hwnd, instance, &button_class, "_New", framework::PUSHBUTTON_STYLE, 12, 418, 50, 24, ST_ID_NEW_BTN);
    framework::control(hwnd, instance, &button_class, "_Delete", framework::PUSHBUTTON_STYLE, 68, 418, 50, 24, ST_ID_DELETE_BTN);

    // Style editor (right)
    let x = 184;
    framework::control(hwnd, instance, &static_class, "Style _name:", 0, x, 10, 80, 18, 0);
    framework::control(hwnd, instance, &edit_class, "", framework::EDIT_STYLE, x, 30, 200, 22, ST_ID_NAME_BOX);

    framework::control(hwnd, instance, &static_class, "_Based on:", 0, x, 60, 80, 18, 0);
    framework::control(hwnd, instance, &combobox_class, "",
        windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0 | 0x0003 /* CBS_DROPDOWNLIST */,
        x, 80, 200, 200, ST_ID_BASED_ON_COMBO);

    framework::control(hwnd, instance, &static_class, "_Font:", 0, x, 110, 80, 18, 0);
    framework::control(hwnd, instance, &combobox_class, "",
        windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0 | 0x0002 /* CBS_DROPDOWN */,
        x, 130, 200, 200, ST_ID_FONT_COMBO);

    framework::control(hwnd, instance, &static_class, "_Size (pt):", 0, x, 160, 60, 18, 0);
    framework::control(hwnd, instance, &edit_class, "", framework::EDIT_STYLE, x, 180, 60, 22, ST_ID_SIZE_BOX);
    framework::control(hwnd, instance, &static_class, "_Colour:", 0, x + 80, 160, 60, 18, 0);
    framework::control(hwnd, instance, &edit_class, "", framework::EDIT_STYLE, x + 80, 180, 80, 22, ST_ID_COLOUR_BOX);

    framework::control(hwnd, instance, &button_class, "&Bold", framework::CHECKBOX_STYLE, x, 210, 60, 20, ST_ID_BOLD);
    framework::control(hwnd, instance, &button_class, "&Italic", framework::CHECKBOX_STYLE, x + 70, 210, 60, 20, ST_ID_ITALIC);
    framework::control(hwnd, instance, &button_class, "&Underline", framework::CHECKBOX_STYLE, x + 140, 210, 80, 20, ST_ID_UNDERLINE);

    framework::control(hwnd, instance, &static_class, "_Alignment:", 0, x, 240, 80, 18, 0);
    framework::control(hwnd, instance, &combobox_class, "",
        windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0 | 0x0003,
        x, 260, 200, 200, ST_ID_ALIGN_COMBO);
    populate_combo(get_dlg(hwnd, ST_ID_ALIGN_COMBO), &["(inherited)", "Left", "Center", "Right", "Justify"]);

    framework::control(hwnd, instance, &static_class, "Space _before (twips):", 0, x, 290, 120, 18, 0);
    framework::control(hwnd, instance, &edit_class, "", framework::EDIT_STYLE, x, 310, 80, 22, ST_ID_SPACE_BEFORE_BOX);
    framework::control(hwnd, instance, &static_class, "Space _after (twips):", 0, x + 100, 290, 120, 18, 0);
    framework::control(hwnd, instance, &edit_class, "", framework::EDIT_STYLE, x + 100, 310, 80, 22, ST_ID_SPACE_AFTER_BOX);

    // Preview
    framework::control(hwnd, instance, &button_class, "Preview", framework::GROUPBOX_STYLE, x, 340, 340, 60, 0);
    framework::control(hwnd, instance, &static_class, "AaBbCcDdEeFf 123", 0, x + 8, 358, 320, 36, ST_ID_PREVIEW);

    // Bottom buttons
    framework::control(hwnd, instance, &button_class, "&Apply", framework::PUSHBUTTON_STYLE, 300, 418, 70, 24, ST_ID_APPLY_BTN);
    framework::control(hwnd, instance, &button_class, "OK", framework::PUSHBUTTON_STYLE, 378, 418, 60, 24, ST_ID_OK_BTN);
    framework::control(hwnd, instance, &button_class, "Cancel", framework::PUSHBUTTON_STYLE, 446, 418, 60, 24, ST_ID_CLOSE_BTN);
}

fn populate_styles(hwnd: HWND) {
    // Populate the style list with built-in styles from scanmaster-core
    let styles = scanmaster_core::builtin_styles::all();
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, LB_RESETCONTENT, LB_ADDSTRING};
        if let Ok(list) = GetDlgItem(Some(hwnd), ST_ID_STYLE_LIST) {
            let _ = SendMessageW(list, LB_RESETCONTENT, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(0)));
            for s in &styles {
                let wide = framework::to_wide(&s.name);
                let _ = SendMessageW(list, LB_ADDSTRING, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(wide.as_ptr() as isize)));
            }
        }
        // Populate Based On combo with the same list
        if let Ok(combo) = GetDlgItem(Some(hwnd), ST_ID_BASED_ON_COMBO) {
            let _ = SendMessageW(combo, windows::Win32::UI::WindowsAndMessaging::CB_RESETCONTENT, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(0)));
            let wide = framework::to_wide("(none)");
            let _ = SendMessageW(combo, windows::Win32::UI::WindowsAndMessaging::CB_ADDSTRING, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(wide.as_ptr() as isize)));
            for s in &styles {
                let wide = framework::to_wide(&s.name);
                let _ = SendMessageW(combo, windows::Win32::UI::WindowsAndMessaging::CB_ADDSTRING, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(wide.as_ptr() as isize)));
            }
        }
    }
}

fn populate_combo(combo: HWND, items: &[&str]) {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{SendMessageW, CB_ADDSTRING};
        for item in items {
            let wide = framework::to_wide(item);
            let _ = SendMessageW(combo, CB_ADDSTRING, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(wide.as_ptr() as isize)));
        }
    }
}

fn get_dlg(hwnd: HWND, id: i32) -> HWND {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::GetDlgItem;
        GetDlgItem(Some(hwnd), id).unwrap_or(HWND(std::ptr::null_mut()))
    }
}

unsafe extern "system" fn styles_wndproc(
    hwnd: HWND, msg: u32,
    wparam: windows::Win32::Foundation::WPARAM,
    lparam: windows::Win32::Foundation::LPARAM,
) -> windows::Win32::Foundation::LRESULT {
    match msg {
        WM_CLOSE => { framework::hide_dialog(hwnd); windows::Win32::Foundation::LRESULT(0) }
        WM_KEYDOWN if wparam.0 as u16 == VK_ESCAPE.0 as u16 => { framework::hide_dialog(hwnd); windows::Win32::Foundation::LRESULT(0) }
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as i32;
            let code = ((wparam.0 >> 16) & 0xFFFF) as u16;
            match id {
                ST_ID_CLOSE_BTN => framework::hide_dialog(hwnd),
                ST_ID_OK_BTN => { apply_style(hwnd); framework::hide_dialog(hwnd); }
                ST_ID_APPLY_BTN => { apply_style(hwnd); }
                ST_ID_STYLE_LIST if code == 1 /* LBN_SELCHANGE */ => {
                    // Load the selected style's properties into the editor
                    let style_name = get_selected_list_text(hwnd, ST_ID_STYLE_LIST);
                    if !style_name.is_empty() {
                        set_text(hwnd, ST_ID_NAME_BOX, &style_name);
                    }
                }
                _ => {}
            }
            windows::Win32::Foundation::LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn apply_style(hwnd: HWND) {
    let style_name = get_selected_list_text(hwnd, ST_ID_STYLE_LIST);
    if style_name.is_empty() { return; }
    if let Some(bridge) = crate::richedit_bridge_clone() {
        // Apply the selected style to the current selection
        bridge.set_selection_paragraph_style_name(&style_name);
    }
}

fn get_selected_list_text(hwnd: HWND, id: i32) -> String {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, LB_GETCURSEL, LB_GETTEXT};
        if let Ok(list) = GetDlgItem(Some(hwnd), id) {
            let sel = SendMessageW(list, LB_GETCURSEL, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(0))).0 as i32;
            if sel >= 0 {
                let mut buf = [0u16; 256];
                let len = SendMessageW(list, LB_GETTEXT, Some(windows::Win32::Foundation::WPARAM(sel as usize)), Some(windows::Win32::Foundation::LPARAM(buf.as_mut_ptr() as isize))).0 as usize;
                return String::from_utf16_lossy(&buf[..len]);
            }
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