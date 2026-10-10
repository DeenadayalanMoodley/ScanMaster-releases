//! Manage Comments dialog (Review > Manage Comments): the comments in the
//! order they come in the text. Enter or Go To moves to one, Add puts a new
//! one on the text selected in the document, and Tab reaches every button.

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
pub(crate) const CM_ID_ADD_BTN: i32 = 5507;
pub(crate) const CM_ID_CLOSE_BTN: i32 = 2;

thread_local! {
    static DIALOG: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
    static OWNER_HWND: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
    /// The comment ids in list order (the order they come in the text).
    static LISTED: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

pub(crate) fn show_comments_dialog(hwnd_owner: HWND) {
    OWNER_HWND.with(|cell| *cell.borrow_mut() = Some(hwnd_owner));
    let hwnd = ensure_dialog();
    refresh_list(hwnd, None);
    framework::place_dialog(hwnd);
    unsafe { let _ = ShowWindow(hwnd, SW_SHOW); }
    framework::focus_control(hwnd, CM_ID_LIST);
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
                CW_USEDEFAULT, CW_USEDEFAULT, 560, 400,
                OWNER_HWND.with(|c| c.borrow().clone()),
                None, Some(instance), None,
            ).expect("CreateWindowExW(comments) failed")
        };
        create_controls(hwnd, instance);
        framework::remember_focus(hwnd);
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
    // LBS_NOTIFY for LBN_SELCHANGE (shows the comment) and LBN_DBLCLK (goes to it).
    framework::control(hwnd, instance, &listbox_class, "",
        windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0 | 0x0001 /* LBS_NOTIFY */
            | windows::Win32::UI::WindowsAndMessaging::WS_BORDER.0 | 0x200000 /* WS_VSCROLL */,
        12, 30, 520, 170, CM_ID_LIST);

    framework::control(hwnd, instance, &static_class, "Comment &text:", 0, 12, 208, 200, 18, 0);
    let text_box = framework::control(hwnd, instance, &edit_class, "",
        framework::MULTILINE_STYLE,
        12, 228, 520, 60, CM_ID_TEXT_BOX);
    // Tab moves on to the buttons (a multi-line box would keep it); Enter
    // still starts a new line.
    framework::release_tab_keep_enter(text_box);

    let buttons: [(&str, i32); 7] = [
        ("&Go To", CM_ID_GOTO_BTN), ("&Add...", CM_ID_ADD_BTN), ("&Update", CM_ID_UPDATE_BTN),
        ("&Resolve", CM_ID_RESOLVE_BTN), ("&Delete", CM_ID_DELETE_BTN), ("Close", CM_ID_CLOSE_BTN),
        ("", 0),
    ];
    for (i, (label, id)) in buttons.iter().enumerate().filter(|(_, (_, id))| *id != 0) {
        framework::control(hwnd, instance, &button_class, label, framework::PUSHBUTTON_STYLE, 12 + i as i32 * 87, 300, 80, 26, *id);
    }
}

/// Fills the list (in text order), selecting `select` or else the first.
fn refresh_list(hwnd: HWND, select: Option<&str>) {
    let comments = crate::with_active_tab(|t| t.comments.clone()).unwrap_or_default();
    let mut placed: Vec<(i32, &crate::document_tab::Comment, String)> = comments.iter().map(|c| {
        let (pos, anchor) = match crate::comment_position(&c.id) {
            Some((s, e)) if e > s => (s, crate::with_active_editor(|editor| {
                editor.text_range(crate::editor_backend::SelectionRange { start: s, end: e }).trim().to_string()
            }).unwrap_or_default()),
            Some((s, _)) => (s, c.anchor_text.clone()),
            None => (i32::MAX, c.anchor_text.clone()),
        };
        (pos, c, anchor)
    }).collect();
    placed.sort_by_key(|(pos, _, _)| *pos);
    LISTED.with(|l| *l.borrow_mut() = placed.iter().map(|(_, c, _)| c.id.clone()).collect());
    let shorten = |s: &str, n: usize| if s.chars().count() > n { format!("{}...", s.chars().take(n - 3).collect::<String>()) } else { s.to_string() };
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, LB_RESETCONTENT, LB_ADDSTRING, LB_SETCURSEL};
        let Ok(list) = GetDlgItem(Some(hwnd), CM_ID_LIST) else { return };
        let _ = SendMessageW(list, LB_RESETCONTENT, Some(WPARAM(0)), Some(LPARAM(0)));
        for (_, c, anchor) in &placed {
            let status = if c.resolved { "Resolved" } else { "Open" };
            let on = if anchor.is_empty() { String::new() } else { format!(" (on \"{}\")", shorten(anchor, 40)) };
            let display = format!("{}: {}{on}. {status}", c.author, shorten(&c.text, 60));
            let wide = framework::to_wide(&display);
            let _ = SendMessageW(list, LB_ADDSTRING, Some(WPARAM(0)), Some(LPARAM(wide.as_ptr() as isize)));
        }
        let index = select
            .and_then(|id| placed.iter().position(|(_, c, _)| c.id == id))
            .unwrap_or(0);
        if !placed.is_empty() {
            let _ = SendMessageW(list, LB_SETCURSEL, Some(WPARAM(index)), Some(LPARAM(0)));
        }
    }
    on_selection_changed(hwnd);
}

/// The id of the comment chosen in the list.
fn selected_id(hwnd: HWND) -> Option<String> {
    let index = unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, LB_GETCURSEL};
        let Ok(list) = GetDlgItem(Some(hwnd), CM_ID_LIST) else { return None };
        SendMessageW(list, LB_GETCURSEL, Some(WPARAM(0)), Some(LPARAM(0))).0
    };
    if index < 0 { return None; }
    LISTED.with(|l| l.borrow().get(index as usize).cloned())
}

/// The chosen comment, or a message saying to choose one (the buttons stay
/// enabled so Tab always reaches them).
fn require_selection(hwnd: HWND) -> Option<String> {
    let id = selected_id(hwnd);
    if id.is_none() {
        let empty = LISTED.with(|l| l.borrow().is_empty());
        message(hwnd, if empty { "There are no comments. Use Add to put one on the text selected in the document." } else { "Choose a comment in the list first." }, false);
    }
    id
}

fn message(hwnd: HWND, text: &str, question: bool) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, IDYES, MB_ICONINFORMATION, MB_ICONQUESTION, MB_OK, MB_YESNO};
    let text_w = framework::to_wide(text);
    let title_w = framework::to_wide(WINDOW_TITLE);
    let style = if question { MB_YESNO | MB_ICONQUESTION } else { MB_OK | MB_ICONINFORMATION };
    unsafe { MessageBoxW(Some(hwnd), PCWSTR(text_w.as_ptr()), PCWSTR(title_w.as_ptr()), style) == IDYES }
}

fn on_selection_changed(hwnd: HWND) {
    let comment = selected_id(hwnd)
        .and_then(|id| crate::with_active_tab(|t| t.comments.iter().find(|c| c.id == id).cloned()).flatten());
    set_text(hwnd, CM_ID_TEXT_BOX, comment.as_ref().map(|c| c.text.as_str()).unwrap_or(""));
    set_text(hwnd, CM_ID_RESOLVE_BTN, if comment.is_some_and(|c| c.resolved) { "&Reopen" } else { "&Resolve" });
}

fn go_to(hwnd: HWND) {
    if let Some(id) = require_selection(hwnd) {
        framework::hide_dialog(hwnd);
        crate::go_to_comment(&id, "");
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
                CM_ID_CLOSE_BTN => framework::hide_dialog(hwnd),
                CM_ID_LIST if code == 1 /* LBN_SELCHANGE */ => on_selection_changed(hwnd),
                CM_ID_LIST if code == 2 /* LBN_DBLCLK */ => go_to(hwnd),
                // Enter (on the list): go to the comment.
                1 /* IDOK */ | CM_ID_GOTO_BTN => go_to(hwnd),
                CM_ID_ADD_BTN => {
                    let before: Vec<String> = crate::with_active_tab(|t| t.comments.iter().map(|c| c.id.clone()).collect()).unwrap_or_default();
                    crate::do_comment_insert(hwnd);
                    let added = crate::with_active_tab(|t| t.comments.iter().map(|c| c.id.clone()).find(|id| !before.contains(id))).flatten();
                    refresh_list(hwnd, added.as_deref());
                    framework::focus_control(hwnd, CM_ID_LIST);
                }
                CM_ID_UPDATE_BTN => {
                    if let Some(sel) = require_selection(hwnd) {
                        let new_text = get_text(hwnd, CM_ID_TEXT_BOX).trim().to_string();
                        crate::with_active_tab_mut(|t| {
                            if let Some(c) = t.comments.iter_mut().find(|c| c.id == sel) { c.text = new_text; }
                        });
                        crate::with_active_editor(|editor| editor.mark_dirty());
                        refresh_list(hwnd, Some(&sel));
                        crate::announce_for_screen_reader("Comment updated".to_string());
                    }
                }
                CM_ID_RESOLVE_BTN => {
                    if let Some(sel) = require_selection(hwnd) {
                        let resolved = crate::with_active_tab_mut(|t| {
                            t.comments.iter_mut().find(|c| c.id == sel).map(|c| { c.resolved = !c.resolved; c.resolved })
                        }).flatten().unwrap_or(false);
                        crate::with_active_editor(|editor| editor.mark_dirty());
                        refresh_list(hwnd, Some(&sel));
                        crate::announce_for_screen_reader(if resolved { "Resolved" } else { "Reopened" }.to_string());
                    }
                }
                CM_ID_DELETE_BTN => {
                    if let Some(sel) = require_selection(hwnd) {
                        if message(hwnd, "Delete this comment?", true) {
                            crate::remove_comment_from_text(&sel);
                            crate::with_active_tab_mut(|t| t.comments.retain(|c| c.id != sel));
                            crate::with_active_editor(|editor| editor.mark_dirty());
                            refresh_list(hwnd, None);
                        }
                        framework::focus_control(hwnd, CM_ID_LIST);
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
