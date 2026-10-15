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
            // Positions are UTF-16 units, so the text is looked at in UTF-16 units too.
            let full = editor.text_range(SelectionRange { start: 0, end: doc_len });
            let units: Vec<u16> = full.encode_utf16().collect();
            let (start, end) = expand_to_lines(&units, sel.start.max(0) as usize, sel.end.max(0) as usize);
            (start as i32, end as i32)
        } else {
            (0, doc_len)
        };
        let text = editor.text_range(SelectionRange { start: range_start, end: range_end });
        let (sorted, count) = sort_text(&text, ascending, case_sensitive);
        editor.replace_range(SelectionRange { start: range_start, end: range_end }, &sorted);
        count
    });
    let count: usize = lines_sorted.unwrap_or(0);
    println!("[scanmaster-app] Tools > Sort Lines -> {count} line(s) sorted (ascending={ascending}, case_sensitive={case_sensitive})");
    framework::hide_dialog(hwnd);
}

/// Whether a UTF-16 unit ends a line: CR, LF, or the Unicode line and paragraph separators
/// (the Qt editor's paragraph break is U+2029).
fn is_line_break(unit: u16) -> bool {
    matches!(unit, 0x0D | 0x0A | 0x2028 | 0x2029)
}

/// The UTF-16 range of the whole lines that the selection `start..end` touches.
pub(crate) fn expand_to_lines(units: &[u16], start: usize, end: usize) -> (usize, usize) {
    let mut start = start.min(units.len());
    while start > 0 && !is_line_break(units[start - 1]) {
        start -= 1;
    }
    let mut end = end.min(units.len());
    while end < units.len() && !is_line_break(units[end]) {
        end += 1;
    }
    (start, end)
}

/// `text`'s lines sorted, joined with the kind of line break the text uses (CR+LF counts
/// as one break), and how many lines there were.
pub(crate) fn sort_text(text: &str, ascending: bool, case_sensitive: bool) -> (String, usize) {
    let mut lines: Vec<&str> = Vec::new();
    let mut separator = "\r";
    let mut found_separator = false;
    let mut line_start = 0;
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let mut i = 0;
    while i < chars.len() {
        let (at, c) = chars[i];
        if matches!(c, '\r' | '\n' | '\u{2028}' | '\u{2029}') {
            let width = if c == '\r' && chars.get(i + 1).is_some_and(|(_, next)| *next == '\n') { 2 } else { 1 };
            if !found_separator {
                separator = match (c, width) {
                    ('\r', 2) => "\r\n",
                    ('\r', _) => "\r",
                    ('\n', _) => "\n",
                    ('\u{2028}', _) => "\u{2028}",
                    _ => "\u{2029}",
                };
                found_separator = true;
            }
            lines.push(&text[line_start..at]);
            i += width;
            line_start = chars.get(i).map_or(text.len(), |(next, _)| *next);
        } else {
            i += 1;
        }
    }
    lines.push(&text[line_start..]);
    if case_sensitive {
        lines.sort_unstable();
    } else {
        lines.sort_by_key(|line| line.to_lowercase());
    }
    if !ascending {
        lines.reverse();
    }
    let count = lines.len();
    (lines.join(separator), count)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn units(s: &str) -> Vec<u16> {
        s.encode_utf16().collect()
    }

    /// Real bug this guards against: UTF-16 selection positions were used to index a list of
    /// characters, so an emoji before the selection moved the sorted range.
    #[test]
    fn the_range_follows_utf16_positions_past_an_emoji() {
        let text = "\u{1F600}\u{1F600}x\r\nbanana\r\napple\r\ncherry";
        let u = units(text);
        let at = u.iter().position(|&c| c == b'n' as u16).unwrap();
        let (start, end) = expand_to_lines(&u, at, at + 1);
        assert_eq!(String::from_utf16(&u[start..end]).unwrap(), "banana");
    }

    #[test]
    fn a_selection_over_several_lines_takes_them_whole() {
        let u = units("one\ntwo\nthree\nfour");
        let (s, e) = expand_to_lines(&u, 5, 9);
        assert_eq!(String::from_utf16(&u[s..e]).unwrap(), "two\nthree");
    }

    #[test]
    fn the_paragraph_separator_of_the_qt_editor_ends_a_line() {
        let u = units("b\u{2029}a\u{2029}c");
        assert_eq!(expand_to_lines(&u, 2, 3), (2, 3));
        let (sorted, n) = sort_text("b\u{2029}a\u{2029}c", true, false);
        assert_eq!((sorted.as_str(), n), ("a\u{2029}b\u{2029}c", 3));
    }

    /// Real bug this guards against: CR and LF were split as two breaks, so CRLF text
    /// gained an empty line between every two lines, which sorted to the top.
    #[test]
    fn crlf_is_one_break_and_is_kept() {
        let (sorted, n) = sort_text("pear\r\napple\r\nfig", true, false);
        assert_eq!((sorted.as_str(), n), ("apple\r\nfig\r\npear", 3));
    }

    #[test]
    fn descending_case_sensitive_and_empty_lines() {
        assert_eq!(sort_text("b\nA\na", true, true).0, "A\na\nb");
        assert_eq!(sort_text("a\nc\nb", false, false).0, "c\nb\na");
        let (sorted, n) = sort_text("b\n\na", true, false);
        assert_eq!((sorted.as_str(), n), ("\na\nb", 3), "an empty line is a line and sorts first");
        assert_eq!(sort_text("single", true, false), ("single".to_string(), 1));
    }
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
