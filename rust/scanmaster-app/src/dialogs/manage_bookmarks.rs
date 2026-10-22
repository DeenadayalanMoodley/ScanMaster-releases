//! Manage Bookmarks dialog - real fix for a confirmed parity gap:
//! `main.rs`'s old `do_bookmark_manage` was a read-only `MessageBoxW` dump
//! of bookmark names, with no way to delete one - unlike
//! `legacy/ScanMaster.App/Dialogs/ManageBookmarksDialog.xaml.cs`, which has a real
//! bound list, per-item Delete, and Delete All (with confirmation).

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

pub(crate) const WINDOW_CLASS_NAME: &str = "ScanMasterManageBookmarksDialogClass";
pub(crate) const WINDOW_TITLE: &str = "Manage Bookmarks";

pub(crate) const MB_ID_LIST: i32 = 5001;
pub(crate) const MB_ID_DELETE_BTN: i32 = 5002;
pub(crate) const MB_ID_DELETE_ALL_BTN: i32 = 5003;
pub(crate) const MB_ID_GOTO_BTN: i32 = 5004;
pub(crate) const MB_ID_CLOSE_BTN: i32 = 2;

thread_local! {
    static DIALOG: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
    static OWNER_HWND: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
}

pub(crate) fn show_manage_bookmarks_dialog(hwnd_owner: HWND) {
    OWNER_HWND.with(|cell| *cell.borrow_mut() = Some(hwnd_owner));
    let hwnd = ensure_dialog();
    refresh_list(hwnd);
    framework::place_dialog(hwnd);
    unsafe { let _ = ShowWindow(hwnd, SW_SHOW); }
    framework::focus_control(hwnd, MB_ID_LIST);
}

pub(crate) fn route_manage_bookmarks_is_dialog_message(msg: &MSG) -> bool {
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
                CW_USEDEFAULT, CW_USEDEFAULT, 420, 340,
                OWNER_HWND.with(|c| c.borrow().clone()),
                None, Some(instance), None,
            ).expect("CreateWindowExW(manage bookmarks) failed")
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

    framework::control(hwnd, instance, &static_class, "&Bookmarks:", 0, 12, 10, 200, 18, 0);
    framework::control(hwnd, instance, &listbox_class, "",
        // LBS_NOTIFY: a double-click goes to the bookmark.
        windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0 | 0x0001 /* LBS_NOTIFY */
            | windows::Win32::UI::WindowsAndMessaging::WS_BORDER.0 | 0x200000 /* WS_VSCROLL */,
        12, 30, 380, 220, MB_ID_LIST);

    framework::control(hwnd, instance, &button_class, "&Go To", framework::PUSHBUTTON_STYLE, 12, 260, 80, 24, MB_ID_GOTO_BTN);
    framework::control(hwnd, instance, &button_class, "&Delete", framework::PUSHBUTTON_STYLE, 100, 260, 80, 24, MB_ID_DELETE_BTN);
    framework::control(hwnd, instance, &button_class, "Delete &All", framework::PUSHBUTTON_STYLE, 188, 260, 90, 24, MB_ID_DELETE_ALL_BTN);
    framework::control(hwnd, instance, &button_class, "Close", framework::PUSHBUTTON_STYLE, 312, 260, 80, 24, MB_ID_CLOSE_BTN);
}

thread_local! {
    /// The bookmark names in list order (the order they come in the text).
    static LISTED: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Fills the list in text order, each bookmark with the text it is at, and
/// selects the first.
fn refresh_list(hwnd: HWND) {
    let bookmarks = crate::bookmark_list();
    LISTED.with(|l| *l.borrow_mut() = bookmarks.iter().map(|(n, _)| n.clone()).collect());
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, LB_RESETCONTENT, LB_ADDSTRING, LB_SETCURSEL};
        let Ok(list) = GetDlgItem(Some(hwnd), MB_ID_LIST) else { return };
        let _ = SendMessageW(list, LB_RESETCONTENT, Some(WPARAM(0)), Some(LPARAM(0)));
        for (name, at) in &bookmarks {
            let context = crate::with_active_editor(|editor| {
                let end = (*at + 40).min(editor.document_length());
                editor.text_range(crate::editor_backend::SelectionRange { start: *at, end })
            }).unwrap_or_default();
            let context: String = context.split(['\r', '\n', '\u{2029}']).next().unwrap_or("").trim().to_string();
            let display = if context.is_empty() { name.clone() } else { format!("{name}: {context}") };
            let wide = framework::to_wide(&display);
            let _ = SendMessageW(list, LB_ADDSTRING, Some(WPARAM(0)), Some(LPARAM(wide.as_ptr() as isize)));
        }
        if !bookmarks.is_empty() {
            let _ = SendMessageW(list, LB_SETCURSEL, Some(WPARAM(0)), Some(LPARAM(0)));
        }
    }
}

/// The name of the bookmark chosen in the list.
fn selected_name(hwnd: HWND) -> Option<String> {
    let index = unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, LB_GETCURSEL};
        let Ok(list) = GetDlgItem(Some(hwnd), MB_ID_LIST) else { return None };
        SendMessageW(list, LB_GETCURSEL, Some(WPARAM(0)), Some(LPARAM(0))).0
    };
    if index < 0 { return None; }
    LISTED.with(|l| l.borrow().get(index as usize).cloned())
}

fn go_to(hwnd: HWND) {
    if let Some(name) = selected_name(hwnd) {
        framework::hide_dialog(hwnd);
        crate::go_to_bookmark(&name, "");
    }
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
                MB_ID_CLOSE_BTN => framework::hide_dialog(hwnd),
                // Enter (IDOK), Go To or a double-click: go to the bookmark.
                1 | MB_ID_GOTO_BTN => go_to(hwnd),
                MB_ID_LIST if code == 2 /* LBN_DBLCLK */ => go_to(hwnd),
                MB_ID_DELETE_BTN => {
                    if let Some(name) = selected_name(hwnd) {
                        crate::remove_bookmark(&name);
                        refresh_list(hwnd);
                        crate::announce_for_screen_reader(format!("Bookmark {name} deleted"));
                    }
                }
                MB_ID_DELETE_ALL_BTN => {
                    let has_any = !crate::bookmark_list().is_empty();
                    if has_any {
                        let confirm = unsafe {
                            windows::Win32::UI::WindowsAndMessaging::MessageBoxW(
                                Some(hwnd),
                                PCWSTR(framework::to_wide("Delete all bookmarks?").as_ptr()),
                                PCWSTR(framework::to_wide("Confirm").as_ptr()),
                                windows::Win32::UI::WindowsAndMessaging::MB_YESNO | windows::Win32::UI::WindowsAndMessaging::MB_ICONQUESTION,
                            )
                        };
                        if confirm == windows::Win32::UI::WindowsAndMessaging::IDYES {
                            for (name, _) in crate::bookmark_list() {
                                crate::remove_bookmark(&name);
                            }
                            refresh_list(hwnd);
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
