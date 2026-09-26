//! Autocorrect dialog (Tier 2 item 14 of `docs/plan-v2.22-phase1-dialogs.md`).
//! Mirrors `AutocorrectDialog.xaml` — listview of find/replace pairs,
//! add/remove, persistence via `preferences_db`.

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

pub(crate) const WINDOW_CLASS_NAME: &str = "ScanMasterAutocorrectDialogClass";
pub(crate) const WINDOW_TITLE: &str = "Manage AutoCorrect";
pub(crate) const AC_ID_RULE_LIST: i32 = 3901;
pub(crate) const AC_ID_TRIGGER_BOX: i32 = 3902;
pub(crate) const AC_ID_REPLACEMENT_BOX: i32 = 3903;
pub(crate) const AC_ID_ADD_BTN: i32 = 3904;
pub(crate) const AC_ID_DELETE_BTN: i32 = 3905;
pub(crate) const AC_ID_NEW_BTN: i32 = 3906;
pub(crate) const AC_ID_CLOSE_BTN: i32 = 2;

thread_local! {
    static DIALOG: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
    static OWNER_HWND: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
}

pub(crate) fn show_autocorrect_dialog(hwnd_owner: HWND) {
    OWNER_HWND.with(|cell| *cell.borrow_mut() = Some(hwnd_owner));
    let hwnd = ensure_dialog();
    populate_rules(hwnd);
    framework::place_dialog(hwnd);
    unsafe { let _ = ShowWindow(hwnd, SW_SHOW); }
    framework::focus_first_control(hwnd);
}

/// Tools > Add Autocorrect Entry for Word (Ctrl+Space): the dialog with
/// `word` in "Replace" and the cursor in "With", ready to type the
/// replacement and press Add / Update.
pub(crate) fn show_autocorrect_dialog_for_word(hwnd_owner: HWND, word: &str) {
    show_autocorrect_dialog(hwnd_owner);
    let Some(hwnd) = DIALOG.with(|cell| *cell.borrow()) else { return };
    set_text(hwnd, AC_ID_TRIGGER_BOX, word);
    let existing = crate::preferences_db_for_dialogs()
        .and_then(|db| db.get_autocorrect_rules().ok())
        .and_then(|rules| rules.into_iter().find(|(t, _)| t.eq_ignore_ascii_case(word)).map(|(_, r)| r));
    set_text(hwnd, AC_ID_REPLACEMENT_BOX, existing.as_deref().unwrap_or(""));
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::GetDlgItem;
        let target = if word.is_empty() { AC_ID_TRIGGER_BOX } else { AC_ID_REPLACEMENT_BOX };
        if let Ok(edit) = GetDlgItem(Some(hwnd), target) {
            let _ = windows::Win32::UI::Input::KeyboardAndMouse::SetFocus(Some(edit));
            // Select what's there, so typing replaces it.
            let _ = windows::Win32::UI::WindowsAndMessaging::SendMessageW(edit, 0x00B1 /* EM_SETSEL */, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(-1)));
        }
    }
}

pub(crate) fn route_autocorrect_is_dialog_message(msg: &MSG) -> bool {
    DIALOG.with(|cell| {
        cell.borrow().map(|hwnd| unsafe { IsDialogMessageW(hwnd, msg).as_bool() }).unwrap_or(false)
    })
}

fn ensure_dialog() -> HWND {
    DIALOG.with(|cell| {
        if let Some(hwnd) = *cell.borrow() { return hwnd; }
        let instance = framework::module_handle();
        register_autocorrect_class(instance);
        let class_w = framework::to_wide(WINDOW_CLASS_NAME);
        let title_w = framework::to_wide(WINDOW_TITLE);
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_DLGMODALFRAME | WS_EX_CONTROLPARENT,
                PCWSTR(class_w.as_ptr()), PCWSTR(title_w.as_ptr()),
                WS_CAPTION | WS_SYSMENU | WS_POPUPWINDOW | WINDOW_STYLE(0),
                CW_USEDEFAULT, CW_USEDEFAULT, 540, 460,
                OWNER_HWND.with(|c| c.borrow().clone()),
                None, Some(instance), None,
            ).expect("CreateWindowExW(autocorrect) failed")
        };
        create_autocorrect_controls(hwnd, instance);
        *cell.borrow_mut() = Some(hwnd);
        hwnd
    })
}

fn register_autocorrect_class(instance: windows::Win32::Foundation::HINSTANCE) {
    let class_w = framework::to_wide(WINDOW_CLASS_NAME);
    unsafe {
        let wc = WNDCLASSW {
            style: windows::Win32::UI::WindowsAndMessaging::WNDCLASS_STYLES(0),
            lpfnWndProc: Some(autocorrect_wndproc),
            cbClsExtra: 0, cbWndExtra: 0, hInstance: instance.into(),
            hIcon: windows::Win32::UI::WindowsAndMessaging::HICON(std::ptr::null_mut()),
            hCursor: LoadCursorW(None, IDC_ARROW).expect("LoadCursorW"),
            hbrBackground: windows::Win32::Graphics::Gdi::HBRUSH(GetSysColorBrush(COLOR_BTNFACE).0),
            lpszMenuName: PCWSTR::null(), lpszClassName: PCWSTR(class_w.as_ptr()),
        };
        let _ = RegisterClassW(&wc);
    }
}

fn create_autocorrect_controls(hwnd: HWND, instance: windows::Win32::Foundation::HINSTANCE) {
    let static_class = framework::to_wide("STATIC");
    let edit_class = framework::to_wide("EDIT");
    let button_class = framework::to_wide("BUTTON");
    let listbox_class = framework::to_wide("LISTBOX");

    framework::control(hwnd, instance, &static_class, "Replace:", 0, 12, 10, 60, 18, 0);
    let _trigger_box = framework::control(hwnd, instance, &edit_class, "", framework::EDIT_STYLE, 80, 8, 200, 22, AC_ID_TRIGGER_BOX);
    framework::control(hwnd, instance, &static_class, "With:", 0, 290, 10, 40, 18, 0);
    let _replacement_box = framework::control(hwnd, instance, &edit_class, "", framework::EDIT_STYLE, 340, 8, 180, 22, AC_ID_REPLACEMENT_BOX);

    framework::control(hwnd, instance, &button_class, "&Add / Update", framework::PUSHBUTTON_STYLE, 12, 38, 100, 24, AC_ID_ADD_BTN);
    framework::control(hwnd, instance, &button_class, "&Delete", framework::PUSHBUTTON_STYLE, 120, 38, 80, 24, AC_ID_DELETE_BTN);
    framework::control(hwnd, instance, &button_class, "&New", framework::PUSHBUTTON_STYLE, 210, 38, 80, 24, AC_ID_NEW_BTN);

    framework::control(hwnd, instance, &static_class, "Rules:", 0, 12, 70, 200, 18, 0);
    framework::control(hwnd, instance, &listbox_class, "",
        windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0 | 0x0080 | windows::Win32::UI::WindowsAndMessaging::WS_BORDER.0 | 0x200000,
        12, 90, 516, 320, AC_ID_RULE_LIST);

    framework::control(hwnd, instance, &button_class, "Close", framework::PUSHBUTTON_STYLE, 428, 420, 100, 24, AC_ID_CLOSE_BTN);
}

fn populate_rules(hwnd: HWND) {
    // Clear list
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, LB_RESETCONTENT};
        if let Ok(list) = GetDlgItem(Some(hwnd), AC_ID_RULE_LIST) {
            let _ = SendMessageW(list, LB_RESETCONTENT, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(0)));
        }
    }
    // Load from preferences_db
    if let Some(db) = crate::preferences_db_for_dialogs() {
        if let Ok(rules) = db.get_autocorrect_rules() {
            unsafe {
                use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, LB_ADDSTRING};
                if let Ok(list) = GetDlgItem(Some(hwnd), AC_ID_RULE_LIST) {
                    for (trigger, replacement) in &rules {
                        let display = format!("{trigger} -> {replacement}");
                        let wide = framework::to_wide(&display);
                        let _ = SendMessageW(list, LB_ADDSTRING, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(wide.as_ptr() as isize)));
                    }
                }
            }
        }
    }
}

unsafe extern "system" fn autocorrect_wndproc(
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
                AC_ID_CLOSE_BTN => framework::hide_dialog(hwnd),
                AC_ID_ADD_BTN => {
                    let trigger = get_text(hwnd, AC_ID_TRIGGER_BOX);
                    let replacement = get_text(hwnd, AC_ID_REPLACEMENT_BOX);
                    if !trigger.is_empty() && !replacement.is_empty() {
                        if let Some(db) = crate::preferences_db_for_dialogs() {
                            let _ = db.set_autocorrect_rule(&trigger, &replacement);
                        }
                        populate_rules(hwnd);
                        crate::reload_autocorrect_rules();
                    }
                }
                AC_ID_DELETE_BTN => {
                    // Delete the selected rule
                    let sel_idx = get_list_sel(hwnd, AC_ID_RULE_LIST);
                    if sel_idx >= 0 {
                        // Get the trigger from the selected display string
                        if let Some(display) = get_list_text_at(hwnd, AC_ID_RULE_LIST, sel_idx) {
                            // Display format is "trigger -> replacement"
                            if let Some(trigger) = display.split(" -> ").next() {
                                if let Some(db) = crate::preferences_db_for_dialogs() {
                                    let _ = db.delete_autocorrect_rule(trigger);
                                }
                                populate_rules(hwnd);
                                crate::reload_autocorrect_rules();
                                // Clear the edit boxes
                                set_text(hwnd, AC_ID_TRIGGER_BOX, "");
                                set_text(hwnd, AC_ID_REPLACEMENT_BOX, "");
                            }
                        }
                    }
                }
                AC_ID_NEW_BTN => {
                    set_text(hwnd, AC_ID_TRIGGER_BOX, "");
                    set_text(hwnd, AC_ID_REPLACEMENT_BOX, "");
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

fn get_list_sel(hwnd: HWND, id: i32) -> i32 {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, LB_GETCURSEL};
        if let Ok(list) = GetDlgItem(Some(hwnd), id) {
            return SendMessageW(list, LB_GETCURSEL, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(0))).0 as i32;
        }
    }
    -1
}

fn get_list_text_at(hwnd: HWND, id: i32, index: i32) -> Option<String> {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, LB_GETTEXT};
        if let Ok(list) = GetDlgItem(Some(hwnd), id) {
            // LB_GETTEXT takes no buffer size: size it with LB_GETTEXTLEN (a
            // fixed buffer overran on a long replacement).
            const LB_GETTEXTLEN: u32 = 0x018A;
            let need = SendMessageW(list, LB_GETTEXTLEN, Some(windows::Win32::Foundation::WPARAM(index as usize)), None).0;
            if need < 0 { return None; }
            let mut buf = vec![0u16; need as usize + 1];
            let len = SendMessageW(list, LB_GETTEXT, Some(windows::Win32::Foundation::WPARAM(index as usize)), Some(windows::Win32::Foundation::LPARAM(buf.as_mut_ptr() as isize))).0.clamp(0, need) as usize;
            if len > 0 {
                return Some(String::from_utf16_lossy(&buf[..len]));
            }
        }
    }
    None
}