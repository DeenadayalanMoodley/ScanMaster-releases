//! Hyperlink dialog (Tier 3 item 21 of `docs/plan-v2.22-phase1-dialogs.md`).
//!
//! Mirrors `legacy/ScanMaster.App/Dialogs/HyperlinkDialog.xaml` — a simple
//! two-field dialog (display text + URL) that inserts a hyperlink at
//! the caret via `richedit_bridge::insert_text_at_caret`.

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

pub(crate) const WINDOW_CLASS_NAME: &str = "ScanMasterHyperlinkDialogClass";
pub(crate) const WINDOW_TITLE: &str = "Insert Hyperlink";

pub(crate) const HL_ID_TEXT_BOX: i32 = 4401;
pub(crate) const HL_ID_URL_BOX: i32 = 4402;
pub(crate) const HL_ID_OK_BTN: i32 = 1; // IDOK
pub(crate) const HL_ID_CLOSE_BTN: i32 = 2; // IDCANCEL

thread_local! {
    static DIALOG: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
    static OWNER_HWND: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
    /// While editing an existing hyperlink: where it is in the text.
    static EDITING: std::cell::Cell<Option<(i32, i32)>> = const { std::cell::Cell::new(None) };
}

/// Insert > Hyperlink (Ctrl+K): on a hyperlink it edits that one, else it
/// inserts a new one - over the selection, if there is one.
pub(crate) fn show_hyperlink_dialog(hwnd_owner: HWND) {
    if let Some(link) = crate::with_active_editor(|e| crate::hyperlinks::at_caret(e)).flatten() {
        open_dialog(hwnd_owner, Some(link));
        return;
    }
    open_dialog(hwnd_owner, None);
}

/// Edit the hyperlink the caret is on: its address or the text shown.
pub(crate) fn show_edit_hyperlink_dialog(hwnd_owner: HWND) {
    let link = crate::with_active_editor(|e| crate::hyperlinks::at_caret(e)).flatten();
    open_dialog(hwnd_owner, link);
}

fn open_dialog(hwnd_owner: HWND, editing: Option<crate::hyperlinks::Link>) {
    OWNER_HWND.with(|cell| *cell.borrow_mut() = Some(hwnd_owner));
    let hwnd = ensure_dialog();
    EDITING.with(|c| c.set(editing.as_ref().map(|l| (l.start, l.end))));
    let (title, text, url) = match &editing {
        Some(link) => {
            let text = crate::with_active_editor(|e| {
                e.text_range(crate::editor_backend::SelectionRange { start: link.start, end: link.end })
            })
            .unwrap_or_default();
            ("Edit Hyperlink", text, link.url.clone())
        }
        None => {
            // Pre-fill with the current selection, if any; a selected
            // address is the address as well as the text.
            let text = crate::with_active_editor(|editor| editor.selected_text()).unwrap_or_default();
            let t = text.trim();
            let url = if !t.contains(char::is_whitespace) && (t.contains("://") || t.starts_with("www.") || t.starts_with("mailto:")) { t.to_string() } else { String::new() };
            ("Insert Hyperlink", text, url)
        }
    };
    set_window_title(hwnd, title);
    set_text(hwnd, HL_ID_TEXT_BOX, &text);
    set_text(hwnd, HL_ID_URL_BOX, &url);
    framework::place_dialog(hwnd);
    unsafe { let _ = ShowWindow(hwnd, SW_SHOW); }
    framework::focus_first_control(hwnd);
}

fn set_window_title(hwnd: HWND, title: &str) {
    let wide = framework::to_wide(title);
    unsafe { let _ = windows::Win32::UI::WindowsAndMessaging::SetWindowTextW(hwnd, PCWSTR(wide.as_ptr())); }
}

pub(crate) fn route_hyperlink_is_dialog_message(msg: &MSG) -> bool {
    DIALOG.with(|cell| {
        cell.borrow().map(|hwnd| unsafe { IsDialogMessageW(hwnd, msg).as_bool() }).unwrap_or(false)
    })
}

fn ensure_dialog() -> HWND {
    DIALOG.with(|cell| {
        if let Some(hwnd) = *cell.borrow() { return hwnd; }
        let instance = framework::module_handle();
        register_hyperlink_class(instance);
        let class_w = framework::to_wide(WINDOW_CLASS_NAME);
        let title_w = framework::to_wide(WINDOW_TITLE);
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_DLGMODALFRAME | WS_EX_CONTROLPARENT,
                PCWSTR(class_w.as_ptr()), PCWSTR(title_w.as_ptr()),
                WS_CAPTION | WS_SYSMENU | WS_POPUPWINDOW | WINDOW_STYLE(0),
                CW_USEDEFAULT, CW_USEDEFAULT, 380, 170,
                OWNER_HWND.with(|c| c.borrow().clone()),
                None, Some(instance), None,
            ).expect("CreateWindowExW(hyperlink) failed")
        };
        create_hyperlink_controls(hwnd, instance);
        *cell.borrow_mut() = Some(hwnd);
        hwnd
    })
}

fn register_hyperlink_class(instance: windows::Win32::Foundation::HINSTANCE) {
    let class_w = framework::to_wide(WINDOW_CLASS_NAME);
    unsafe {
        let wc = WNDCLASSW {
            style: windows::Win32::UI::WindowsAndMessaging::WNDCLASS_STYLES(0),
            lpfnWndProc: Some(hyperlink_wndproc),
            cbClsExtra: 0, cbWndExtra: 0, hInstance: instance.into(),
            hIcon: windows::Win32::UI::WindowsAndMessaging::HICON(std::ptr::null_mut()),
            hCursor: LoadCursorW(None, IDC_ARROW).expect("LoadCursorW"),
            hbrBackground: windows::Win32::Graphics::Gdi::HBRUSH(GetSysColorBrush(COLOR_BTNFACE).0),
            lpszMenuName: PCWSTR::null(), lpszClassName: PCWSTR(class_w.as_ptr()),
        };
        let _ = RegisterClassW(&wc);
    }
}

fn create_hyperlink_controls(hwnd: HWND, instance: windows::Win32::Foundation::HINSTANCE) {
    let static_class = framework::to_wide("STATIC");
    let edit_class = framework::to_wide("EDIT");
    let button_class = framework::to_wide("BUTTON");

    framework::control(hwnd, instance, &static_class, "&Text:", 0, 12, 14, 60, 18, 0);
    framework::control(hwnd, instance, &edit_class, "", framework::EDIT_STYLE, 80, 12, 280, 22, HL_ID_TEXT_BOX);

    framework::control(hwnd, instance, &static_class, "&URL:", 0, 12, 44, 60, 18, 0);
    framework::control(hwnd, instance, &edit_class, "", framework::EDIT_STYLE, 80, 42, 280, 22, HL_ID_URL_BOX);

    framework::control(hwnd, instance, &button_class, "OK", framework::PUSHBUTTON_STYLE, 200, 80, 75, 24, HL_ID_OK_BTN);
    framework::control(hwnd, instance, &button_class, "Cancel", framework::PUSHBUTTON_STYLE, 285, 80, 75, 24, HL_ID_CLOSE_BTN);
}

unsafe extern "system" fn hyperlink_wndproc(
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
                HL_ID_CLOSE_BTN => framework::hide_dialog(hwnd),
                HL_ID_OK_BTN => {
                    let text = get_text(hwnd, HL_ID_TEXT_BOX);
                    let url = get_text(hwnd, HL_ID_URL_BOX).trim().to_string();
                    if url.is_empty() {
                        // Real gap fixed here: the C# dialog shows a real
                        // MessageBox ("Please enter a URL.") and keeps the
                        // dialog open so the user can fix it - this used to
                        // just silently clear the field with no feedback at
                        // all, which for a screen-reader user is a dead end
                        // (nothing announces why OK didn't work).
                        let _ = unsafe {
                            windows::Win32::UI::WindowsAndMessaging::MessageBoxW(
                                Some(hwnd),
                                PCWSTR(framework::to_wide("Please enter a URL.").as_ptr()),
                                PCWSTR(framework::to_wide("Insert Hyperlink").as_ptr()),
                                windows::Win32::UI::WindowsAndMessaging::MB_OK | windows::Win32::UI::WindowsAndMessaging::MB_ICONWARNING,
                            )
                        };
                        return windows::Win32::Foundation::LRESULT(0);
                    }
                    let display = if text.trim().is_empty() { url.clone() } else { text };
                    let editing = EDITING.with(|c| c.take());
                    framework::hide_dialog(hwnd);
                    crate::with_active_editor(|editor| {
                        // Editing replaces the whole old link; a new one
                        // replaces the selection (if any).
                        if let Some((start, end)) = editing {
                            editor.set_selection(crate::editor_backend::SelectionRange { start, end });
                        }
                        // The text carries the address as a real hyperlink
                        // (the editor draws it blue and underlined). A backend
                        // without hyperlinks inserts it as plain text.
                        editor.insert_link(&url, &display);
                        editor.focus();
                    });
                    crate::update_status_bar();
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