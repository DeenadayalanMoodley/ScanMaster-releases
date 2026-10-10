//! Heading Structure Check dialog - real port of `HeadingLintDialog.xaml.cs`.
//!
//! Real gap fixed: the old `do_heading_lint` in `main.rs` only detected one
//! of C#'s three issue kinds (skipped levels), explicitly left "empty
//! heading" as a `// skip for now` TODO, and never checked "starts above
//! level 1" at all - and showed results as a single flat `MessageBoxW`
//! string with no way to jump to an issue. This checks all three real
//! issue kinds and shows them in a real listbox with a Go To button,
//! matching C#'s `NativeListView` + `GoToRequested` navigation (using a
//! `LISTBOX`, not a full `SysListView32` grid - matches this codebase's
//! established simpler-dialogs pattern, e.g. `manage_bookmarks.rs`).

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

pub(crate) const WINDOW_CLASS_NAME: &str = "ScanMasterHeadingLintDialogClass";
pub(crate) const WINDOW_TITLE: &str = "Heading Structure Check";

pub(crate) const HL_ID_SUMMARY: i32 = 6100;
pub(crate) const HL_ID_LIST: i32 = 6101;
pub(crate) const HL_ID_GOTO_BTN: i32 = 6102;
pub(crate) const HL_ID_CLOSE_BTN: i32 = 2;

struct HeadingIssue {
    offset: i32,
    label: String,
}

thread_local! {
    static DIALOG: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
    static OWNER_HWND: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
    static ISSUES: std::cell::RefCell<Vec<HeadingIssue>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Real port of C#'s `HeadingStructureLinter.Lint` - checks all three
/// issue kinds: skipped levels, document starting above level 1, and
/// empty headings (heading paragraphs with no non-whitespace text).
fn lint(editor: &dyn crate::editor_backend::EditorBackend) -> Vec<HeadingIssue> {
    use crate::editor_backend::SelectionRange;
    let ranges = editor.paragraph_style_ranges();
    let mut issues = Vec::new();
    let mut last_level: i32 = 0;
    let mut seen_first = false;

    for (start, end, style) in &ranges {
        let Some(level_str) = style.strip_prefix("Heading ") else { continue };
        let Ok(level) = level_str.parse::<i32>() else { continue };

        if !seen_first {
            seen_first = true;
            if level > 1 {
                issues.push(HeadingIssue {
                    offset: *start,
                    label: format!("H{level} at char {start}: document starts above level 1 (first heading should be level 1)"),
                });
            }
        } else if level > last_level + 1 {
            issues.push(HeadingIssue {
                offset: *start,
                label: format!("H{level} at char {start}: level skipped (expected level {} or lower after H{last_level})", last_level + 1),
            });
        }

        let text = editor.text_range(SelectionRange { start: *start, end: *end });
        if text.trim().is_empty() {
            issues.push(HeadingIssue {
                offset: *start,
                label: format!("H{level} at char {start}: empty heading (no text content)"),
            });
        }

        last_level = level;
    }

    issues
}

pub(crate) fn show_heading_lint_dialog(hwnd_owner: HWND) {
    let Some(issues) = crate::with_active_editor(|editor| lint(editor)) else { return };

    OWNER_HWND.with(|cell| *cell.borrow_mut() = Some(hwnd_owner));
    let hwnd = ensure_dialog();
    populate_list(hwnd, issues);
    framework::place_dialog(hwnd);
    unsafe { let _ = ShowWindow(hwnd, SW_SHOW); }
    framework::focus_control(hwnd, HL_ID_LIST);
}

pub(crate) fn route_heading_lint_is_dialog_message(msg: &MSG) -> bool {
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
                CW_USEDEFAULT, CW_USEDEFAULT, 520, 380,
                OWNER_HWND.with(|c| c.borrow().clone()),
                None, Some(instance), None,
            ).expect("CreateWindowExW(heading lint) failed")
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

    // Widened + given a second line - a live screenshot showed the
    // "Heading structure is well-formed..." summary clipped mid-sentence,
    // losing "and the document starts at level 1." entirely at 480x18.
    framework::control(hwnd, instance, &static_class, "", 0, 12, 10, 496, 36, HL_ID_SUMMARY);
    framework::control(hwnd, instance, &listbox_class, "",
        // LBS_NOTIFY: a double-click goes to the heading.
        windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0 | 0x0001 /* LBS_NOTIFY */
            | windows::Win32::UI::WindowsAndMessaging::WS_BORDER.0 | 0x200000 /* WS_VSCROLL */,
        12, 50, 496, 242, HL_ID_LIST);

    framework::control(hwnd, instance, &button_class, "&Go To", framework::PUSHBUTTON_STYLE, 328, 302, 85, 26, HL_ID_GOTO_BTN);
    framework::control(hwnd, instance, &button_class, "Close", framework::PUSHBUTTON_STYLE, 420, 302, 85, 26, HL_ID_CLOSE_BTN);
}

fn populate_list(hwnd: HWND, issues: Vec<HeadingIssue>) {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, LB_RESETCONTENT, LB_ADDSTRING, SetWindowTextW};
        if let Ok(list) = GetDlgItem(Some(hwnd), HL_ID_LIST) {
            let _ = SendMessageW(list, LB_RESETCONTENT, Some(WPARAM(0)), Some(LPARAM(0)));
            for issue in &issues {
                let wide = framework::to_wide(&issue.label);
                let _ = SendMessageW(list, LB_ADDSTRING, Some(WPARAM(0)), Some(LPARAM(wide.as_ptr() as isize)));
            }
            if !issues.is_empty() {
                let _ = SendMessageW(list, windows::Win32::UI::WindowsAndMessaging::LB_SETCURSEL, Some(WPARAM(0)), Some(LPARAM(0)));
            }
        }
        if let Ok(summary) = GetDlgItem(Some(hwnd), HL_ID_SUMMARY) {
            let text = if issues.is_empty() {
                "Heading structure is well-formed - no skipped levels, no empty headings, and the document starts at level 1.".to_string()
            } else {
                format!("Found {} heading issue(s). Choose one and press Enter (or Go To) to move to it; Escape closes.", issues.len())
            };
            let wide = framework::to_wide(&text);
            let _ = SetWindowTextW(summary, PCWSTR(wide.as_ptr()));
        }
    }
    ISSUES.with(|c| *c.borrow_mut() = issues);
}

fn do_goto(hwnd: HWND) {
    let idx = unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, LB_GETCURSEL};
        let Ok(list) = GetDlgItem(Some(hwnd), HL_ID_LIST) else { return };
        let sel = SendMessageW(list, LB_GETCURSEL, Some(WPARAM(0)), Some(LPARAM(0))).0;
        if sel < 0 { return; }
        sel as usize
    };
    let offset = ISSUES.with(|c| c.borrow().get(idx).map(|i| i.offset));
    if let Some(offset) = offset {
        // Close the dialog, then put the cursor on the heading.
        framework::hide_dialog(hwnd);
        crate::with_active_editor(|editor| {
            use crate::editor_backend::SelectionRange;
            editor.set_selection(SelectionRange { start: offset, end: offset });
            editor.focus();
        });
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
                // Escape (IDCANCEL) or Close: just close, the cursor stays put.
                HL_ID_CLOSE_BTN => framework::hide_dialog(hwnd),
                // Enter (IDOK), Go To or a double-click: go to the heading.
                1 /* IDOK */ | HL_ID_GOTO_BTN => do_goto(hwnd),
                HL_ID_LIST if code == 2 /* LBN_DBLCLK */ => do_goto(hwnd),
                _ => {}
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
