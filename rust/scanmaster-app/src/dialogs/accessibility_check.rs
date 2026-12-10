//! Review > Check Accessibility: the accessibility checker's dialog.
//!
//! Lists what [`scanmaster_core::accessibility::check`] found for the format
//! the document is going to become, errors first. Choosing a problem shows
//! what it is, how to fix it and which standard it comes from; Go To (or
//! Enter) closes the dialog and puts the cursor on it. Changing the format in
//! the list at the top checks the same document again with that format's
//! rules.

use scanmaster_core::accessibility::{self, Issue, Locate, Target};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{COLOR_BTNFACE, GetSysColorBrush};
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetDlgItem, IsDialogMessageW, LoadCursorW, RegisterClassW, SendMessageW, SetWindowTextW,
    ShowWindow, CB_ADDSTRING, CB_GETCURSEL, CB_SETCURSEL, CW_USEDEFAULT, IDC_ARROW, LB_ADDSTRING, LB_GETCURSEL, LB_RESETCONTENT,
    LB_SETCURSEL, MSG, SW_SHOW, WINDOW_STYLE, WM_CLOSE, WM_COMMAND, WM_KEYDOWN, WNDCLASSW, WS_CAPTION, WS_EX_CONTROLPARENT,
    WS_EX_DLGMODALFRAME, WS_POPUPWINDOW, WS_SYSMENU,
};

use super::framework;

const WINDOW_CLASS_NAME: &str = "ScanMasterAccessibilityCheckDialogClass";
const WINDOW_TITLE: &str = "Accessibility Check";

const ID_TARGET_LABEL: i32 = 6200;
const ID_TARGET_COMBO: i32 = 6201;
const ID_SUMMARY: i32 = 6202;
const ID_LIST: i32 = 6203;
const ID_DETAILS_LABEL: i32 = 6204;
const ID_DETAILS: i32 = 6205;
const ID_GOTO_BTN: i32 = 6206;
const ID_CLOSE_BTN: i32 = 2;

thread_local! {
    static DIALOG: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
    static OWNER_HWND: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
    static ISSUES: std::cell::RefCell<Vec<Issue>> = const { std::cell::RefCell::new(Vec::new()) };
    static DOCUMENT: std::cell::RefCell<Option<scanmaster_core::Document>> = const { std::cell::RefCell::new(None) };
}

/// Shows the checker for `doc`, first with the rules of `target`.
pub(crate) fn show_accessibility_dialog(hwnd_owner: HWND, doc: scanmaster_core::Document, target: Target) {
    OWNER_HWND.with(|c| *c.borrow_mut() = Some(hwnd_owner));
    // A DAISY book with NIMAS details is a NIMAS book.
    let target = if target == Target::Daisy && doc.metadata.nimas != Default::default() { Target::Nimas } else { target };
    DOCUMENT.with(|c| *c.borrow_mut() = Some(doc));
    let hwnd = ensure_dialog();
    unsafe {
        if let Ok(combo) = GetDlgItem(Some(hwnd), ID_TARGET_COMBO) {
            let index = Target::ALL.iter().position(|t| *t == target).unwrap_or(0);
            let _ = SendMessageW(combo, CB_SETCURSEL, Some(WPARAM(index)), Some(LPARAM(0)));
        }
    }
    run_check(hwnd, target);
    framework::place_dialog(hwnd);
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
    }
    framework::focus_control(hwnd, ID_LIST);
}

pub(crate) fn route_accessibility_is_dialog_message(msg: &MSG) -> bool {
    DIALOG.with(|cell| cell.borrow().map(|hwnd| unsafe { IsDialogMessageW(hwnd, msg).as_bool() }).unwrap_or(false))
}

fn selected_target(hwnd: HWND) -> Target {
    let index = unsafe {
        GetDlgItem(Some(hwnd), ID_TARGET_COMBO).map(|c| SendMessageW(c, CB_GETCURSEL, Some(WPARAM(0)), Some(LPARAM(0))).0).unwrap_or(0)
    };
    Target::ALL.get(index.max(0) as usize).copied().unwrap_or(Target::Word)
}

fn run_check(hwnd: HWND, target: Target) {
    let issues = DOCUMENT.with(|c| c.borrow().as_ref().map(|d| accessibility::check(d, target))).unwrap_or_default();
    unsafe {
        if let Ok(list) = GetDlgItem(Some(hwnd), ID_LIST) {
            let _ = SendMessageW(list, LB_RESETCONTENT, Some(WPARAM(0)), Some(LPARAM(0)));
            for issue in &issues {
                let wide = framework::to_wide(&format!("{}: {}", issue.severity.label(), issue.message));
                let _ = SendMessageW(list, LB_ADDSTRING, Some(WPARAM(0)), Some(LPARAM(wide.as_ptr() as isize)));
            }
            if !issues.is_empty() {
                let _ = SendMessageW(list, LB_SETCURSEL, Some(WPARAM(0)), Some(LPARAM(0)));
            }
        }
        if let Ok(summary) = GetDlgItem(Some(hwnd), ID_SUMMARY) {
            let text = if issues.is_empty() {
                "No accessibility problems found.".to_string()
            } else {
                format!("Found {}. Choose one for details; press Enter or Go To to move to it, Escape to close.", accessibility::summary(&issues))
            };
            let wide = framework::to_wide(&text);
            let _ = SetWindowTextW(summary, PCWSTR(wide.as_ptr()));
        }
    }
    ISSUES.with(|c| *c.borrow_mut() = issues);
    show_details(hwnd);
}

fn show_details(hwnd: HWND) {
    let index = unsafe { GetDlgItem(Some(hwnd), ID_LIST).map(|l| SendMessageW(l, LB_GETCURSEL, Some(WPARAM(0)), Some(LPARAM(0))).0).unwrap_or(-1) };
    let text = ISSUES.with(|c| {
        let issues = c.borrow();
        match usize::try_from(index).ok().and_then(|i| issues.get(i)) {
            Some(i) => format!(
                "{}: {}\r\n\r\n{}\r\n\r\nHow to fix it: {}\r\n\r\nFrom: {}",
                i.severity.label(),
                i.rule.title,
                i.message,
                i.rule.fix,
                i.rule.standards
            ),
            None => "Nothing to show.".to_string(),
        }
    });
    unsafe {
        if let Ok(details) = GetDlgItem(Some(hwnd), ID_DETAILS) {
            let wide = framework::to_wide(&text);
            let _ = SetWindowTextW(details, PCWSTR(wide.as_ptr()));
        }
    }
}

fn ensure_dialog() -> HWND {
    DIALOG.with(|cell| {
        if let Some(hwnd) = *cell.borrow() {
            return hwnd;
        }
        let instance = framework::module_handle();
        register_class(instance);
        let class_w = framework::to_wide(WINDOW_CLASS_NAME);
        let title_w = framework::to_wide(WINDOW_TITLE);
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_DLGMODALFRAME | WS_EX_CONTROLPARENT,
                PCWSTR(class_w.as_ptr()),
                PCWSTR(title_w.as_ptr()),
                WS_CAPTION | WS_SYSMENU | WS_POPUPWINDOW | WINDOW_STYLE(0),
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                600,
                520,
                OWNER_HWND.with(|c| *c.borrow()),
                None,
                Some(instance),
                None,
            )
            .expect("CreateWindowExW(accessibility check) failed")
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
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: instance.into(),
            hIcon: windows::Win32::UI::WindowsAndMessaging::HICON(std::ptr::null_mut()),
            hCursor: LoadCursorW(None, IDC_ARROW).expect("LoadCursorW"),
            hbrBackground: windows::Win32::Graphics::Gdi::HBRUSH(GetSysColorBrush(COLOR_BTNFACE).0),
            lpszMenuName: PCWSTR::null(),
            lpszClassName: PCWSTR(class_w.as_ptr()),
        };
        let _ = RegisterClassW(&wc);
    }
}

fn create_controls(hwnd: HWND, instance: windows::Win32::Foundation::HINSTANCE) {
    let static_class = framework::to_wide("STATIC");
    let button_class = framework::to_wide("BUTTON");
    let listbox_class = framework::to_wide("LISTBOX");
    let combobox_class = framework::to_wide("COMBOBOX");
    let edit_class = framework::to_wide("EDIT");
    // Created in tab order, each label just before what it names.
    framework::control(hwnd, instance, &static_class, "Check &for:", 0, 12, 14, 70, 18, ID_TARGET_LABEL);
    let combo = framework::control(
        hwnd,
        instance,
        &combobox_class,
        "",
        windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0 | 0x0003, // CBS_DROPDOWNLIST
        86,
        10,
        494,
        200,
        ID_TARGET_COMBO,
    );
    for t in Target::ALL {
        let wide = framework::to_wide(t.label());
        unsafe {
            let _ = SendMessageW(combo, CB_ADDSTRING, Some(WPARAM(0)), Some(LPARAM(wide.as_ptr() as isize)));
        }
    }
    framework::control(hwnd, instance, &static_class, "", 0, 12, 42, 568, 36, ID_SUMMARY);
    framework::control(
        hwnd,
        instance,
        &listbox_class,
        "",
        windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0
            | 0x0001 /* LBS_NOTIFY */
            | windows::Win32::UI::WindowsAndMessaging::WS_BORDER.0
            | 0x200000, /* WS_VSCROLL */
        12,
        80,
        568,
        200,
        ID_LIST,
    );
    framework::control(hwnd, instance, &static_class, "&Details:", 0, 12, 288, 568, 18, ID_DETAILS_LABEL);
    framework::control(hwnd, instance, &edit_class, "", framework::MULTILINE_READONLY_STYLE, 12, 308, 568, 140, ID_DETAILS);
    framework::control(hwnd, instance, &button_class, "&Go To", framework::PUSHBUTTON_STYLE, 400, 458, 85, 26, ID_GOTO_BTN);
    framework::control(hwnd, instance, &button_class, "Close", framework::PUSHBUTTON_STYLE, 495, 458, 85, 26, ID_CLOSE_BTN);
}

/// Where in the editor's text `locate` is, if it can be found.
fn offset_of(editor: &dyn crate::editor_backend::EditorBackend, locate: &Locate) -> Option<i32> {
    match locate {
        Locate::Document => None,
        Locate::Image(n) => editor.elements()?.into_iter().filter(|e| e.1 == 3).nth(*n).map(|e| e.0),
        Locate::Table(n) => {
            let mut groups: Vec<i32> = Vec::new();
            let mut starts: Vec<i32> = Vec::new();
            for (start, kind, group) in editor.elements()? {
                if kind == 2 && !groups.contains(&group) {
                    groups.push(group);
                    starts.push(start);
                }
            }
            starts.get(*n).copied()
        }
        Locate::Text { snippet, nth } => {
            let text = editor.plain_text();
            let mut starts = vec![0usize];
            for (i, c) in text.char_indices() {
                if matches!(c, '\n' | '\r' | '\u{2028}' | '\u{2029}') {
                    starts.push(i + c.len_utf8());
                }
            }
            let hits: Vec<usize> =
                starts.into_iter().filter(|&s| text[s..].trim_start_matches([' ', '\t']).starts_with(snippet.as_str())).collect();
            let at = hits.get(*nth).or_else(|| hits.first()).copied()?;
            Some(crate::editor_backend::byte_to_utf16_index(&text, at) as i32)
        }
    }
}

fn do_goto(hwnd: HWND) {
    let index = unsafe {
        let Ok(list) = GetDlgItem(Some(hwnd), ID_LIST) else { return };
        let sel = SendMessageW(list, LB_GETCURSEL, Some(WPARAM(0)), Some(LPARAM(0))).0;
        if sel < 0 {
            return;
        }
        sel as usize
    };
    let locate = ISSUES.with(|c| c.borrow().get(index).map(|i| i.locate.clone()));
    let Some(locate) = locate else { return };
    if locate == Locate::Document {
        set_summary(hwnd, "This problem is about the whole document, so there is nowhere to go to. Its details say how to fix it.");
        return;
    }
    let offset = crate::with_active_editor(|editor| offset_of(editor, &locate)).flatten();
    match offset {
        Some(offset) => {
            framework::hide_dialog(hwnd);
            crate::with_active_editor(|editor| {
                use crate::editor_backend::SelectionRange;
                editor.set_selection(SelectionRange { start: offset, end: offset });
                editor.focus();
            });
        }
        None => set_summary(hwnd, "Could not find that place in the text; it may have been edited since the check. Check again from Review > Check Accessibility."),
    }
}

fn set_summary(hwnd: HWND, text: &str) {
    unsafe {
        if let Ok(summary) = GetDlgItem(Some(hwnd), ID_SUMMARY) {
            let wide = framework::to_wide(text);
            let _ = SetWindowTextW(summary, PCWSTR(wide.as_ptr()));
        }
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_CLOSE => {
            framework::hide_dialog(hwnd);
            LRESULT(0)
        }
        WM_KEYDOWN if wparam.0 as u16 == VK_ESCAPE.0 => {
            framework::hide_dialog(hwnd);
            LRESULT(0)
        }
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as i32;
            let code = ((wparam.0 >> 16) & 0xFFFF) as u16;
            match id {
                ID_CLOSE_BTN => framework::hide_dialog(hwnd),
                1 /* IDOK */ | ID_GOTO_BTN => do_goto(hwnd),
                ID_LIST if code == 2 /* LBN_DBLCLK */ => do_goto(hwnd),
                ID_LIST if code == 1 /* LBN_SELCHANGE */ => show_details(hwnd),
                ID_TARGET_COMBO if code == 1 /* CBN_SELCHANGE */ => run_check(hwnd, selected_target(hwnd)),
                _ => {}
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
