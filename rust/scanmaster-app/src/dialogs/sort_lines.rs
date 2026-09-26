//! Sort Lines dialog - real port of `SortLinesDialog.xaml.cs`.
//!
//! Real gap fixed: `Tools > Sort Lines` used to silently sort the WHOLE
//! document, ascending, case-sensitive, with no dialog at all. This now
//! shows the real Ascending/Descending + case-sensitivity choices (matching
//! the C# dialog's two properties) and is selection-aware: if there's a
//! non-empty selection, only the lines touching it are sorted (matching the
//! `SortLinesCommand` behavior in `MainWindow.xaml.cs`); otherwise the whole
//! document is sorted, same as before.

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

pub(crate) const WINDOW_CLASS_NAME: &str = "ScanMasterSortLinesDialogClass";
pub(crate) const WINDOW_TITLE: &str = "Sort Lines";

pub(crate) const SL_ID_ASC: i32 = 4901;
pub(crate) const SL_ID_DESC: i32 = 4902;
pub(crate) const SL_ID_CASE_CHECK: i32 = 4903;
pub(crate) const SL_ID_SORT_BTN: i32 = 1;
pub(crate) const SL_ID_CLOSE_BTN: i32 = 2;

thread_local! {
    static DIALOG: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
    static OWNER_HWND: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
}

pub(crate) fn show_sort_lines_dialog(hwnd_owner: HWND) {
    OWNER_HWND.with(|cell| *cell.borrow_mut() = Some(hwnd_owner));
    let hwnd = ensure_dialog();
    set_checked(hwnd, SL_ID_ASC, true);
    set_checked(hwnd, SL_ID_DESC, false);
    set_checked(hwnd, SL_ID_CASE_CHECK, false);
    framework::place_dialog(hwnd);
    unsafe { let _ = ShowWindow(hwnd, SW_SHOW); }
    framework::focus_first_control(hwnd);
}

pub(crate) fn route_sort_lines_is_dialog_message(msg: &MSG) -> bool {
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
                CW_USEDEFAULT, CW_USEDEFAULT, 300, 190,
                OWNER_HWND.with(|c| c.borrow().clone()),
                None, Some(instance), None,
            ).expect("CreateWindowExW(sort lines) failed")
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
    let button_class = framework::to_wide("BUTTON");
    let radio_style = framework::RADIO_STYLE;

    framework::control(hwnd, instance, &button_class, "Sort order", framework::GROUPBOX_STYLE, 12, 10, 260, 80, 0);
    framework::control(hwnd, instance, &button_class, "&Ascending (A to Z)", radio_style, 24, 30, 220, 20, SL_ID_ASC);
    framework::control(hwnd, instance, &button_class, "&Descending (Z to A)", radio_style, 24, 54, 220, 20, SL_ID_DESC);

    framework::control(hwnd, instance, &button_class, "&Case-sensitive", framework::CHECKBOX_STYLE, 24, 96, 220, 20, SL_ID_CASE_CHECK);

    framework::control(hwnd, instance, &button_class, "&Sort", framework::PUSHBUTTON_STYLE, 122, 130, 70, 26, SL_ID_SORT_BTN);
    framework::control(hwnd, instance, &button_class, "Cancel", framework::PUSHBUTTON_STYLE, 198, 130, 70, 26, SL_ID_CLOSE_BTN);
}

/// Sorts either the selected lines (if there's a non-empty selection
/// spanning at least part of a line) or the whole document, matching the
/// C# `SortLinesCommand` behavior in `MainWindow.xaml.cs`.
fn do_sort(hwnd: HWND) {
    let ascending = is_checked_id(hwnd, SL_ID_ASC);
    let case_sensitive = is_checked_id(hwnd, SL_ID_CASE_CHECK);
    let lines_sorted = crate::with_active_editor(|editor| {
        use crate::editor_backend::SelectionRange;
        let sel = editor.selection();
        let doc_len = editor.document_length();
        let (range_start, range_end) = if sel.start != sel.end {
            let full = editor.text_range(SelectionRange { start: 0, end: doc_len });
            let chars: Vec<char> = full.chars().collect();
            let mut start = sel.start.max(0) as usize;
            while start > 0 && chars.get(start - 1).map(|c| *c != '\r' && *c != '\n').unwrap_or(false) {
                start -= 1;
            }
            let mut end = (sel.end as usize).min(chars.len());
            while end < chars.len() && chars.get(end).map(|c| *c != '\r' && *c != '\n').unwrap_or(false) {
                end += 1;
            }
            (start as i32, end as i32)
        } else {
            (0, doc_len)
        };
        let text = editor.text_range(SelectionRange { start: range_start, end: range_end });
        let mut lines: Vec<&str> = text.split(['\r', '\n']).collect();
        if case_sensitive {
            lines.sort_unstable();
        } else {
            lines.sort_by(|a, b| a.to_lowercase().cmp(&b.to_lowercase()));
        }
        if !ascending {
            lines.reverse();
        }
        let count = lines.len();
        let sorted = lines.join("\r");
        editor.replace_range(SelectionRange { start: range_start, end: range_end }, &sorted);
        count
    });
    let count: usize = lines_sorted.unwrap_or(0);
    println!("[scanmaster-app] Tools > Sort Lines -> {count} line(s) sorted (ascending={ascending}, case_sensitive={case_sensitive})");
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
                SL_ID_CLOSE_BTN => framework::hide_dialog(hwnd),
                SL_ID_SORT_BTN => do_sort(hwnd),
                _ => {}
            }
            windows::Win32::Foundation::LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn is_checked_id(hwnd: HWND, id: i32) -> bool {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::GetDlgItem;
        if let Ok(child) = GetDlgItem(Some(hwnd), id) {
            return framework::is_checked(child);
        }
    }
    false
}

fn set_checked(hwnd: HWND, id: i32, on: bool) {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::GetDlgItem;
        if let Ok(child) = GetDlgItem(Some(hwnd), id) {
            framework::set_checked(child, on);
        }
    }
}
