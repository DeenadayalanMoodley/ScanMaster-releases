//! Hyperlinks list (Insert > Hyperlinks List, Ctrl+Shift+F7): every link in
//! the document with the address it goes to - the editor's counterpart of a
//! screen reader's links list, which NVDA cannot build itself for this
//! editor (it is not a browse-mode document). Go to a link, open it, edit it
//! or take it off the text.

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
use crate::hyperlinks::Link;

pub(crate) const WINDOW_CLASS_NAME: &str = "ScanMasterHyperlinksListDialogClass";
pub(crate) const WINDOW_TITLE: &str = "Hyperlinks";

const HLL_ID_LIST: i32 = 5101;
const HLL_ID_GOTO_BTN: i32 = 5102;
const HLL_ID_OPEN_BTN: i32 = 5103;
const HLL_ID_EDIT_BTN: i32 = 5104;
const HLL_ID_REMOVE_BTN: i32 = 5105;
const HLL_ID_CLOSE_BTN: i32 = 2;

thread_local! {
    static DIALOG: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
    static OWNER_HWND: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
    /// The links in list order (the order they come in the text).
    static LISTED: std::cell::RefCell<Vec<Link>> = const { std::cell::RefCell::new(Vec::new()) };
}

pub(crate) fn show_hyperlinks_list_dialog(hwnd_owner: HWND) {
    OWNER_HWND.with(|cell| *cell.borrow_mut() = Some(hwnd_owner));
    let hwnd = ensure_dialog();
    refresh_list(hwnd, 0);
    if LISTED.with(|l| l.borrow().is_empty()) {
        crate::announce_for_screen_reader("There are no hyperlinks in this document".to_string());
    }
    framework::place_dialog(hwnd);
    unsafe { let _ = ShowWindow(hwnd, SW_SHOW); }
    framework::focus_control(hwnd, HLL_ID_LIST);
}

pub(crate) fn route_hyperlinks_list_is_dialog_message(msg: &MSG) -> bool {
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
                CW_USEDEFAULT, CW_USEDEFAULT, 520, 340,
                OWNER_HWND.with(|c| c.borrow().clone()),
                None, Some(instance), None,
            ).expect("CreateWindowExW(hyperlinks list) failed")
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

    framework::control(hwnd, instance, &static_class, "&Hyperlinks:", 0, 12, 10, 200, 18, 0);
    framework::control(hwnd, instance, &listbox_class, "",
        // LBS_NOTIFY: a double-click goes to the link.
        windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0 | 0x0001 /* LBS_NOTIFY */
            | windows::Win32::UI::WindowsAndMessaging::WS_BORDER.0 | 0x200000 /* WS_VSCROLL */,
        12, 30, 480, 220, HLL_ID_LIST);

    framework::control(hwnd, instance, &button_class, "&Go To", framework::PUSHBUTTON_STYLE, 12, 260, 80, 24, HLL_ID_GOTO_BTN);
    framework::control(hwnd, instance, &button_class, "&Open", framework::PUSHBUTTON_STYLE, 100, 260, 80, 24, HLL_ID_OPEN_BTN);
    framework::control(hwnd, instance, &button_class, "&Edit…", framework::PUSHBUTTON_STYLE, 188, 260, 80, 24, HLL_ID_EDIT_BTN);
    framework::control(hwnd, instance, &button_class, "&Remove Link", framework::PUSHBUTTON_STYLE, 276, 260, 100, 24, HLL_ID_REMOVE_BTN);
    framework::control(hwnd, instance, &button_class, "Close", framework::PUSHBUTTON_STYLE, 412, 260, 80, 24, HLL_ID_CLOSE_BTN);
}

/// Fills the list in text order - the words, then where each goes - and
/// selects item `select` (clamped).
fn refresh_list(hwnd: HWND, select: usize) {
    let links = crate::with_active_editor(|editor| {
        let mut links: Vec<Link> = editor.link_ranges().into_iter().map(|(start, end, url)| Link { start, end, url }).collect();
        links.sort_by_key(|l| l.start);
        let shown: Vec<String> = links
            .iter()
            .map(|l| {
                let text = editor.text_range(crate::editor_backend::SelectionRange { start: l.start, end: l.end.min(l.start + 80) });
                let text = text.split(['\r', '\n', '\u{2029}']).next().unwrap_or("").trim().to_string();
                if text.is_empty() { l.url.clone() } else { format!("{text} - {}", l.url) }
            })
            .collect();
        (links, shown)
    })
    .unwrap_or_default();
    let (links, shown) = links;
    LISTED.with(|l| *l.borrow_mut() = links);
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, LB_ADDSTRING, LB_RESETCONTENT, LB_SETCURSEL};
        let Ok(list) = GetDlgItem(Some(hwnd), HLL_ID_LIST) else { return };
        let _ = SendMessageW(list, LB_RESETCONTENT, Some(WPARAM(0)), Some(LPARAM(0)));
        for display in &shown {
            let wide = framework::to_wide(display);
            let _ = SendMessageW(list, LB_ADDSTRING, Some(WPARAM(0)), Some(LPARAM(wide.as_ptr() as isize)));
        }
        if !shown.is_empty() {
            let _ = SendMessageW(list, LB_SETCURSEL, Some(WPARAM(select.min(shown.len() - 1))), Some(LPARAM(0)));
        }
    }
}

fn selected_index(hwnd: HWND) -> Option<usize> {
    let index = unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, LB_GETCURSEL};
        let Ok(list) = GetDlgItem(Some(hwnd), HLL_ID_LIST) else { return None };
        SendMessageW(list, LB_GETCURSEL, Some(WPARAM(0)), Some(LPARAM(0))).0
    };
    (index >= 0).then_some(index as usize)
}

fn selected(hwnd: HWND) -> Option<Link> {
    let index = selected_index(hwnd)?;
    LISTED.with(|l| l.borrow().get(index).cloned())
}

/// Puts the caret at the start of `link` in the editor.
fn move_caret_to(link: &Link) {
    crate::with_active_editor(|e| {
        e.set_selection(crate::editor_backend::SelectionRange { start: link.start, end: link.start });
        e.focus();
    });
    crate::update_status_bar();
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_CLOSE => { framework::hide_dialog(hwnd); LRESULT(0) }
        WM_KEYDOWN if wparam.0 as u16 == VK_ESCAPE.0 as u16 => { framework::hide_dialog(hwnd); LRESULT(0) }
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as i32;
            let code = ((wparam.0 >> 16) & 0xFFFF) as u16;
            match id {
                HLL_ID_CLOSE_BTN => framework::hide_dialog(hwnd),
                // Enter (IDOK), Go To or a double-click: go to the link.
                1 | HLL_ID_GOTO_BTN => {
                    if let Some(link) = selected(hwnd) {
                        framework::hide_dialog(hwnd);
                        move_caret_to(&link);
                    }
                }
                HLL_ID_LIST if code == 2 /* LBN_DBLCLK */ => {
                    if let Some(link) = selected(hwnd) {
                        framework::hide_dialog(hwnd);
                        move_caret_to(&link);
                    }
                }
                HLL_ID_OPEN_BTN => {
                    if let Some(link) = selected(hwnd) {
                        crate::hyperlinks::open(&link.url);
                    }
                }
                HLL_ID_EDIT_BTN => {
                    if let Some(link) = selected(hwnd) {
                        framework::hide_dialog(hwnd);
                        move_caret_to(&link);
                        let owner = OWNER_HWND.with(|c| *c.borrow()).unwrap_or(hwnd);
                        super::hyperlink::show_edit_hyperlink_dialog(owner);
                    }
                }
                HLL_ID_REMOVE_BTN => {
                    if let (Some(index), Some(link)) = (selected_index(hwnd), selected(hwnd)) {
                        crate::with_active_editor(|e| crate::hyperlinks::remove(e, &link));
                        refresh_list(hwnd, index);
                        crate::announce_for_screen_reader("Hyperlink removed".to_string());
                    }
                }
                _ => {}
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
