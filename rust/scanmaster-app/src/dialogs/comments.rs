//! Manage Comments dialog - real port of `CommentsDialog.xaml.cs`. Real
//! gap fixed: the whole Review menu (Insert/Next/Previous/Manage Comment)
//! used to be `println!` stubs with no comments feature at all in this
//! Rust port. See `document_tab::Comment`'s own doc comment for the one
//! real, deliberate anchor-representation difference vs. C#.

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{COLOR_BTNFACE, GetSysColorBrush};
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, IsDialogMessageW, MSG, RegisterClassW, ShowWindow,
    CW_USEDEFAULT, IDC_ARROW, LoadCursorW, SW_SHOW, WINDOW_STYLE, WNDCLASSW, WM_CLOSE,
    WM_COMMAND, WM_KEYDOWN, WS_CAPTION, WS_EX_CONTROLPARENT, WS_EX_DLGMODALFRAME,
    WS_POPUPWINDOW, WS_SYSMENU,
};

use super::framework;

pub(crate) const WINDOW_CLASS_NAME: &str = "ScanMasterCommentsDialogClass";
pub(crate) const WINDOW_TITLE: &str = "Manage Comments";

pub(crate) const CM_ID_LIST: i32 = 5501;
pub(crate) const CM_ID_TEXT_BOX: i32 = 5502;
pub(crate) const CM_ID_RESOLVE_BTN: i32 = 5503;
pub(crate) const CM_ID_DELETE_BTN: i32 = 5504;
pub(crate) const CM_ID_UPDATE_BTN: i32 = 5505;
pub(crate) const CM_ID_GOTO_BTN: i32 = 5506;
pub(crate) const CM_ID_CLOSE_BTN: i32 = 2;

thread_local! {
    static DIALOG: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
    static OWNER_HWND: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
}

pub(crate) fn show_comments_dialog(hwnd_owner: HWND) {
    OWNER_HWND.with(|cell| *cell.borrow_mut() = Some(hwnd_owner));
    let hwnd = ensure_dialog();
    refresh_list(hwnd);
    set_text(hwnd, CM_ID_TEXT_BOX, "");
    set_buttons_enabled(hwnd, false);
    unsafe { let _ = ShowWindow(hwnd, SW_SHOW); }
    framework::focus_first_control(hwnd);
}

pub(crate) fn route_comments_is_dialog_message(msg: &MSG) -> bool {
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
                CW_USEDEFAULT, CW_USEDEFAULT, 480, 440,
                OWNER_HWND.with(|c| c.borrow().clone()),
                None, Some(instance), None,
            ).expect("CreateWindowExW(comments) failed")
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

    framework::control(hwnd, instance, &static_class, "&Comments:", 0, 12, 10, 200, 18, 0);
    // Real bug fixed: missing LBS_NOTIFY (0x0001) meant this listbox never
    // sent LBN_SELCHANGE, so on_selection_changed below never ran - same
    // class of bug as preferences.rs's category list.
    framework::control(hwnd, instance, &listbox_class, "",
        windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0 | 0x0001 /* LBS_NOTIFY */
            | windows::Win32::UI::WindowsAndMessaging::WS_BORDER.0 | 0x200000 /* WS_VSCROLL */,
        12, 30, 440, 180, CM_ID_LIST);

    framework::control(hwnd, instance, &static_class, "Comment &text:", 0, 12, 216, 200, 18, 0);
    framework::control(hwnd, instance, &edit_class, "",
        framework::MULTILINE_STYLE,
        12, 236, 440, 60, CM_ID_TEXT_BOX);

    framework::control(hwnd, instance, &button_class, "&Go To", framework::PUSHBUTTON_STYLE, 12, 306, 80, 24, CM_ID_GOTO_BTN);
    framework::control(hwnd, instance, &button_class, "&Update", framework::PUSHBUTTON_STYLE, 100, 306, 80, 24, CM_ID_UPDATE_BTN);
    framework::control(hwnd, instance, &button_class, "&Resolve", framework::PUSHBUTTON_STYLE, 188, 306, 80, 24, CM_ID_RESOLVE_BTN);
    framework::control(hwnd, instance, &button_class, "&Delete", framework::PUSHBUTTON_STYLE, 276, 306, 80, 24, CM_ID_DELETE_BTN);
    framework::control(hwnd, instance, &button_class, "Close", framework::PUSHBUTTON_STYLE, 372, 306, 80, 24, CM_ID_CLOSE_BTN);
}

fn refresh_list(hwnd: HWND) {
    let comments = crate::with_active_tab(|t| t.comments.clone()).unwrap_or_default();
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, LB_RESETCONTENT, LB_ADDSTRING};
        let Ok(list) = GetDlgItem(Some(hwnd), CM_ID_LIST) else { return };
        let _ = SendMessageW(list, LB_RESETCONTENT, Some(WPARAM(0)), Some(LPARAM(0)));
        for c in &comments {
            let status = if c.resolved { "Resolved" } else { "Open" };
            let snippet = if c.text.chars().count() > 60 {
                format!("{}...", c.text.chars().take(57).collect::<String>())
            } else {
                c.text.clone()
            };
            let display = format!("[{status}] {} — {snippet}", c.author);
            let wide = framework::to_wide(&display);
            let _ = SendMessageW(list, LB_ADDSTRING, Some(WPARAM(0)), Some(LPARAM(wide.as_ptr() as isize)));
        }
    }
}

fn selected_index(hwnd: HWND) -> Option<usize> {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, LB_GETCURSEL};
        let Ok(list) = GetDlgItem(Some(hwnd), CM_ID_LIST) else { return None };
        let sel = SendMessageW(list, LB_GETCURSEL, Some(WPARAM(0)), Some(LPARAM(0))).0;
        if sel < 0 { None } else { Some(sel as usize) }
    }
}

fn set_buttons_enabled(hwnd: HWND, enabled: bool) {
    for id in [CM_ID_GOTO_BTN, CM_ID_UPDATE_BTN, CM_ID_RESOLVE_BTN, CM_ID_DELETE_BTN] {
        unsafe {
            use windows::Win32::UI::WindowsAndMessaging::GetDlgItem;
            use windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
            if let Ok(child) = GetDlgItem(Some(hwnd), id) {
                let _ = EnableWindow(child, enabled);
            }
        }
    }
}

fn on_selection_changed(hwnd: HWND) {
    let idx = selected_index(hwnd);
    set_buttons_enabled(hwnd, idx.is_some());
    let text = idx
        .and_then(|i| crate::with_active_tab(|t| t.comments.get(i).map(|c| c.text.clone())).flatten())
        .unwrap_or_default();
    set_text(hwnd, CM_ID_TEXT_BOX, &text);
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
                CM_ID_CLOSE_BTN => framework::hide_dialog(hwnd),
                CM_ID_LIST if code == 1 /* LBN_SELCHANGE */ => on_selection_changed(hwnd),
                CM_ID_GOTO_BTN => {
                    if let Some(idx) = selected_index(hwnd) {
                        let offset = crate::with_active_tab(|t| t.comments.get(idx).map(|c| c.caret_offset)).flatten();
                        if let (Some(offset), Some(bridge)) = (offset, crate::richedit_bridge_clone()) {
                            use crate::editor_backend::{EditorBackend, richedit_adapter::RichEditAdapter, SelectionRange};
                            let editor = RichEditAdapter(bridge);
                            editor.set_selection(SelectionRange { start: offset, end: offset });
                            editor.focus();
                        }
                    }
                }
                CM_ID_UPDATE_BTN => {
                    if let Some(idx) = selected_index(hwnd) {
                        let new_text = get_text(hwnd, CM_ID_TEXT_BOX);
                        crate::with_active_tab_mut(|t| {
                            if let Some(c) = t.comments.get_mut(idx) { c.text = new_text; }
                        });
                        refresh_list(hwnd);
                    }
                }
                CM_ID_RESOLVE_BTN => {
                    if let Some(idx) = selected_index(hwnd) {
                        crate::with_active_tab_mut(|t| {
                            if let Some(c) = t.comments.get_mut(idx) { c.resolved = true; }
                        });
                        refresh_list(hwnd);
                    }
                }
                CM_ID_DELETE_BTN => {
                    if let Some(idx) = selected_index(hwnd) {
                        let confirm = unsafe {
                            windows::Win32::UI::WindowsAndMessaging::MessageBoxW(
                                Some(hwnd),
                                PCWSTR(framework::to_wide("Delete this comment?").as_ptr()),
                                PCWSTR(framework::to_wide("Confirm").as_ptr()),
                                windows::Win32::UI::WindowsAndMessaging::MB_YESNO | windows::Win32::UI::WindowsAndMessaging::MB_ICONQUESTION,
                            )
                        };
                        if confirm == windows::Win32::UI::WindowsAndMessaging::IDYES {
                            crate::with_active_tab_mut(|t| { if idx < t.comments.len() { t.comments.remove(idx); } });
                            refresh_list(hwnd);
                            set_text(hwnd, CM_ID_TEXT_BOX, "");
                            set_buttons_enabled(hwnd, false);
                        }
                    }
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
