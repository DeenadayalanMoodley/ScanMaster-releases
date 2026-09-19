//! Grammar dialog (Tier 2 item 12 of `docs/plan-v2.22-phase1-dialogs.md`).
//!
//! Wraps `language_tool_server` (the bundled LanguageTool HTTP server) and
//! mirrors `GrammarDialog.xaml.cs`. When the local server is installed and
//! starts successfully, issues are fetched from the real LanguageTool API.
//! When it is not available, the dialog falls back to built-in pattern
//! checks (double spaces, space before punctuation, repeated words) — the
//! same fallback the C# version uses.
//!
//! Behaviour parity with the C# original:
//! - **Check.** POSTs the document text to the LanguageTool `/v2/check`
//!   endpoint with `language=en-US`, parses the JSON `matches` array into
//!   `GrammarIssue` structs (message, context, offset, length, replacement).
//! - **Built-in fallback.** When the server is unreachable, runs the same
//!   simple pattern checks the C# `RunBuiltinChecks` does.
//! - **Issue list selection.** Selecting an issue moves the editor selection
//!   to the issue's offset so the user can see it highlighted.
//! - **Apply fix.** Replaces the issue's text range with the first suggested
//!   replacement, removes the issue from the list, and updates the status.

use std::cell::RefCell;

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

pub(crate) const WINDOW_CLASS_NAME: &str = "ScanMasterGrammarDialogClass";
pub(crate) const WINDOW_TITLE: &str = "Grammar Check";
pub(crate) const GRAM_ID_SERVER_BOX: i32 = 3801;
pub(crate) const GRAM_ID_CHECK_BTN: i32 = 3802;
pub(crate) const GRAM_ID_ISSUE_LIST: i32 = 3803;
pub(crate) const GRAM_ID_STATUS: i32 = 3804;
pub(crate) const GRAM_ID_APPLY_BTN: i32 = 3805;
pub(crate) const GRAM_ID_APPLY_ALL_BTN: i32 = 3806;
pub(crate) const GRAM_ID_CLOSE_BTN: i32 = 2;

/// One grammar issue found by LanguageTool or the built-in checks.
/// Direct port of the C# `GrammarIssue` record.
#[derive(Clone)]
struct GrammarIssue {
    message: String,
    context: String,
    suggestion: String,
    offset: i32,
    length: i32,
    replacement: String,
}

thread_local! {
    static DIALOG: RefCell<Option<HWND>> = const { RefCell::new(None) };
    static OWNER_HWND: RefCell<Option<HWND>> = const { RefCell::new(None) };
    static ISSUES: RefCell<Vec<GrammarIssue>> = const { RefCell::new(Vec::new()) };
}

pub(crate) fn show_grammar_dialog(hwnd_owner: HWND) {
    OWNER_HWND.with(|cell| *cell.borrow_mut() = Some(hwnd_owner));
    let hwnd = ensure_dialog();
    unsafe { let _ = ShowWindow(hwnd, SW_SHOW); }
    framework::focus_first_control(hwnd);
}

pub(crate) fn route_grammar_is_dialog_message(msg: &MSG) -> bool {
    DIALOG.with(|cell| {
        cell.borrow().map(|hwnd| unsafe { IsDialogMessageW(hwnd, msg).as_bool() }).unwrap_or(false)
    })
}

fn ensure_dialog() -> HWND {
    DIALOG.with(|cell| {
        if let Some(hwnd) = *cell.borrow() { return hwnd; }
        let instance = framework::module_handle();
        register_grammar_class(instance);
        let class_w = framework::to_wide(WINDOW_CLASS_NAME);
        let title_w = framework::to_wide(WINDOW_TITLE);
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_DLGMODALFRAME | WS_EX_CONTROLPARENT,
                PCWSTR(class_w.as_ptr()), PCWSTR(title_w.as_ptr()),
                WS_CAPTION | WS_SYSMENU | WS_POPUPWINDOW | WINDOW_STYLE(0),
                CW_USEDEFAULT, CW_USEDEFAULT, 560, 480,
                OWNER_HWND.with(|c| c.borrow().clone()),
                None, Some(instance), None,
            ).expect("CreateWindowExW(grammar) failed")
        };
        create_grammar_controls(hwnd, instance);
        *cell.borrow_mut() = Some(hwnd);
        hwnd
    })
}

fn register_grammar_class(instance: windows::Win32::Foundation::HINSTANCE) {
    let class_w = framework::to_wide(WINDOW_CLASS_NAME);
    unsafe {
        let wc = WNDCLASSW {
            style: windows::Win32::UI::WindowsAndMessaging::WNDCLASS_STYLES(0),
            lpfnWndProc: Some(grammar_wndproc),
            cbClsExtra: 0, cbWndExtra: 0, hInstance: instance.into(),
            hIcon: windows::Win32::UI::WindowsAndMessaging::HICON(std::ptr::null_mut()),
            hCursor: LoadCursorW(None, IDC_ARROW).expect("LoadCursorW"),
            hbrBackground: windows::Win32::Graphics::Gdi::HBRUSH(GetSysColorBrush(COLOR_BTNFACE).0),
            lpszMenuName: PCWSTR::null(), lpszClassName: PCWSTR(class_w.as_ptr()),
        };
        let _ = RegisterClassW(&wc);
    }
}

fn create_grammar_controls(hwnd: HWND, instance: windows::Win32::Foundation::HINSTANCE) {
    let static_class = framework::to_wide("STATIC");
    let edit_class = framework::to_wide("EDIT");
    let button_class = framework::to_wide("BUTTON");
    let listbox_class = framework::to_wide("LISTBOX");

    framework::control(hwnd, instance, &static_class, "&Server URL:", 0, 12, 10, 80, 18, 0);
    framework::control(hwnd, instance, &edit_class, "https://api.languagetool.org/v2/check", framework::EDIT_STYLE, 96, 8, 360, 22, GRAM_ID_SERVER_BOX);
    framework::control(hwnd, instance, &button_class, "&Check", framework::PUSHBUTTON_STYLE, 466, 8, 80, 22, GRAM_ID_CHECK_BTN);

    framework::control(hwnd, instance, &static_class, "Issues:", 0, 12, 40, 200, 18, 0);
    // Real, functional bug: `0x0080` was mislabeled LBS_NOTIFY (real value
    // 0x0001; 0x0080 is LBS_USETABSTOPS) - the WM_COMMAND handler below
    // waits for this listbox's LBN_SELCHANGE to call on_issue_selected,
    // but since real LBS_NOTIFY was never actually set, clicking a
    // grammar issue in this list has never fired that notification at
    // all. Found while fixing the same wrong-constant class in
    // symbol.rs/font.rs.
    framework::control(hwnd, instance, &listbox_class, "",
        windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0 | 0x0001 /* LBS_NOTIFY */ | windows::Win32::UI::WindowsAndMessaging::WS_BORDER.0 | 0x200000,
        12, 60, 534, 280, GRAM_ID_ISSUE_LIST);

    framework::control(hwnd, instance, &static_class, "", 0, 12, 350, 534, 18, GRAM_ID_STATUS);
    framework::control(hwnd, instance, &button_class, "&Apply Fix", framework::PUSHBUTTON_STYLE, 12, 380, 100, 24, GRAM_ID_APPLY_BTN);
    framework::control(hwnd, instance, &button_class, "Apply &All", framework::PUSHBUTTON_STYLE, 120, 380, 100, 24, GRAM_ID_APPLY_ALL_BTN);
    framework::control(hwnd, instance, &button_class, "Close", framework::PUSHBUTTON_STYLE, 446, 380, 100, 24, GRAM_ID_CLOSE_BTN);
}

unsafe extern "system" fn grammar_wndproc(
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
                GRAM_ID_CLOSE_BTN => framework::hide_dialog(hwnd),
                GRAM_ID_CHECK_BTN => do_check(hwnd),
                GRAM_ID_APPLY_BTN => do_apply(hwnd),
                GRAM_ID_APPLY_ALL_BTN => do_apply_all(hwnd),
                GRAM_ID_ISSUE_LIST if code == 1 /* LBN_SELCHANGE */ => on_issue_selected(hwnd),
                _ => {}
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

// ---------------------------------------------------------------------------
// Check — calls LanguageTool or falls back to built-in checks
// ---------------------------------------------------------------------------

fn do_check(hwnd: HWND) {
    set_status(hwnd, "Checking grammar...");
    clear_issue_list(hwnd);
    ISSUES.with(|cell| cell.borrow_mut().clear());

    let server_url = get_text(hwnd, GRAM_ID_SERVER_BOX);
    let text = get_editor_text();
    if text.is_empty() {
        set_status(hwnd, "No text to check.");
        return;
    }

    // Try the LanguageTool server first (local or remote).
    let issues = check_with_language_tool(&server_url, &text)
        .unwrap_or_else(|e| {
            set_status(hwnd, &format!("LanguageTool unavailable: {e}. Running built-in checks..."));
            run_builtin_checks(&text)
        });

    let count = issues.len();
    ISSUES.with(|cell| *cell.borrow_mut() = issues.clone());
    populate_issue_list(hwnd, &issues);

    if count == 0 {
        set_status(hwnd, "No grammar issues found.");
    } else {
        set_status(hwnd, &format!("Found {count} issue(s)."));
    }
}

/// POST the text to the LanguageTool `/v2/check` endpoint and parse
/// the JSON response. Direct port of `CheckWithLanguageToolAsync`.
fn check_with_language_tool(server_url: &str, text: &str) -> Result<Vec<GrammarIssue>, String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(std::time::Duration::from_secs(30)))
        .http_status_as_error(false)
        .build()
        .into();

    let body = format!("text={}&language=en-US", url_encode(text));
    let mut response = agent.post(server_url)
        .header("Content-Type", "application/x-www-form-urlencoded")
        .send(&body)
        .map_err(|e| e.to_string())?;

    let status = response.status();
    if !status.is_success() {
        let mut resp_body = String::new();
        let _ = std::io::Read::read_to_string(&mut response.body_mut().as_reader(), &mut resp_body);
        return Err(format!("HTTP {status}: {}", &resp_body[..resp_body.len().min(200)]));
    }

    let mut resp_body = String::new();
    let _ = std::io::Read::read_to_string(&mut response.body_mut().as_reader(), &mut resp_body);
    parse_language_tool_response(&resp_body)
}

/// Minimal URL-encode for form body (text + language only).
fn url_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// Parse the LanguageTool JSON response. Direct port of the C#
/// `CheckWithLanguageToolAsync`'s `JsonDocument.Parse` loop.
fn parse_language_tool_response(body: &str) -> Result<Vec<GrammarIssue>, String> {
    let mut issues = Vec::new();
    let doc: serde_json::Value = serde_json::from_str(body)
        .map_err(|e| format!("invalid JSON: {e}"))?;
    let matches = doc.get("matches").and_then(|m| m.as_array())
        .ok_or("missing 'matches' array")?;
    for m in matches {
        let message = m.get("message").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let offset = m.get("offset").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
        let length = m.get("length").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
        let ctx = m.get("context").and_then(|c| c.get("text")).and_then(|v| v.as_str()).unwrap_or("").to_string();
        let replacement = m.get("replacements")
            .and_then(|r| r.as_array())
            .and_then(|arr| arr.first())
            .and_then(|first| first.get("value"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        issues.push(GrammarIssue {
            message,
            context: ctx,
            suggestion: replacement.clone(),
            offset,
            length,
            replacement,
        });
    }
    Ok(issues)
}

/// Simple built-in checks when LanguageTool is not available.
/// Direct port of `RunBuiltinChecks`.
fn run_builtin_checks(text: &str) -> Vec<GrammarIssue> {
    let mut issues = Vec::new();
    let patterns: &[(&str, &str, &str)] = &[
        ("  ", "Double space detected", " "),
        (" ,", "Space before comma", ","),
        (" .", "Space before period", "."),
        (" ;", "Space before semicolon", ";"),
        ("( ", "Space after opening parenthesis", "("),
        (" )", "Space before closing parenthesis", ")"),
    ];

    for &(pattern, message, fix) in patterns {
        let mut idx = 0;
        while let Some(pos) = text[idx..].find(pattern) {
            let abs = idx + pos;
            let start = abs.saturating_sub(15);
            let end = (abs + pattern.len() + 15).min(text.len());
            let ctx = text[start..end].replace('\n', " ");
            issues.push(GrammarIssue {
                message: message.to_string(),
                context: ctx,
                suggestion: fix.to_string(),
                offset: abs as i32,
                length: pattern.len() as i32,
                replacement: fix.to_string(),
            });
            idx = abs + pattern.len();
        }
    }

    // Check for repeated words ("the the", "is is", etc.)
    let words: Vec<&str> = text.split(' ').filter(|s| !s.is_empty()).collect();
    let mut char_pos = 0;
    for i in 0..words.len().saturating_sub(1) {
        if let Some(pos) = text[char_pos..].find(words[i]) {
            let abs = char_pos + pos;
            if words[i].eq_ignore_ascii_case(words[i + 1]) && words[i].len() > 1 {
                let start = abs.saturating_sub(10);
                let end = (abs + words[i].len() * 2 + 11).min(text.len());
                let ctx = text[start..end].replace('\n', " ");
                issues.push(GrammarIssue {
                    message: format!("Repeated word: \"{}\"", words[i]),
                    context: ctx,
                    suggestion: words[i].to_string(),
                    offset: abs as i32,
                    length: (words[i].len() * 2 + 1) as i32,
                    replacement: words[i].to_string(),
                });
            }
            char_pos = abs + words[i].len();
        }
    }

    issues
}

// ---------------------------------------------------------------------------
// Issue list interaction
// ---------------------------------------------------------------------------

fn on_issue_selected(hwnd: HWND) {
    let sel = get_listbox_sel(hwnd, GRAM_ID_ISSUE_LIST);
    if sel < 0 {
        return;
    }
    let issue = ISSUES.with(|cell| {
        cell.borrow().get(sel as usize).map(|i| (i.offset, i.length))
    });
    if let Some((offset, length)) = issue {
        if let Some(bridge) = crate::richedit_bridge_clone() {
            use crate::editor_backend::{EditorBackend, richedit_adapter::RichEditAdapter, SelectionRange};
            RichEditAdapter(bridge).set_selection(SelectionRange { start: offset, end: offset + length });
        }
    }
}

fn do_apply(hwnd: HWND) {
    let sel = get_listbox_sel(hwnd, GRAM_ID_ISSUE_LIST);
    if sel < 0 {
        return;
    }
    let issue = ISSUES.with(|cell| {
        cell.borrow_mut().get(sel as usize).map(|i| i.clone())
    });
    let Some(issue) = issue else { return };
    if issue.replacement.is_empty() {
        set_status(hwnd, "No replacement available for this issue.");
        return;
    }

    if let Some(bridge) = crate::richedit_bridge_clone() {
        use crate::editor_backend::{EditorBackend, richedit_adapter::RichEditAdapter, SelectionRange};
        RichEditAdapter(bridge).replace_range(
            SelectionRange { start: issue.offset, end: issue.offset + issue.length },
            &issue.replacement,
        );
    }

    ISSUES.with(|cell| cell.borrow_mut().remove(sel as usize));
    rebuild_issue_list(hwnd);

    let remaining = ISSUES.with(|cell| cell.borrow().len());
    set_status(hwnd, &format!("{remaining} issue(s) remaining."));
}

fn do_apply_all(hwnd: HWND) {
    let issues: Vec<GrammarIssue> = ISSUES.with(|cell| {
        cell.borrow().iter().filter(|i| !i.replacement.is_empty()).cloned().collect()
    });
    if issues.is_empty() {
        set_status(hwnd, "No applicable fixes.");
        return;
    }

    let count = issues.len();
    // Apply in reverse offset order so earlier offsets stay valid.
    let mut sorted = issues.clone();
    sorted.sort_by(|a, b| b.offset.cmp(&a.offset));
    if let Some(bridge) = crate::richedit_bridge_clone() {
        use crate::editor_backend::{EditorBackend, richedit_adapter::RichEditAdapter, SelectionRange};
        let editor = RichEditAdapter(bridge);
        for issue in &sorted {
            editor.replace_range(
                SelectionRange { start: issue.offset, end: issue.offset + issue.length },
                &issue.replacement,
            );
        }
    }

    ISSUES.with(|cell| cell.borrow_mut().clear());
    rebuild_issue_list(hwnd);
    set_status(hwnd, &format!("{count} fix(es) applied."));
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn get_editor_text() -> String {
    use crate::editor_backend::{EditorBackend, richedit_adapter::RichEditAdapter, SelectionRange};
    crate::richedit_bridge_clone()
        .map(|b| {
            let e = RichEditAdapter(b);
            let len = e.document_length();
            e.text_range(SelectionRange { start: 0, end: len })
        })
        .unwrap_or_default()
}

fn populate_issue_list(hwnd: HWND, issues: &[GrammarIssue]) {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, LB_RESETCONTENT, LB_ADDSTRING};
        if let Ok(list) = GetDlgItem(Some(hwnd), GRAM_ID_ISSUE_LIST) {
            let _ = SendMessageW(list, LB_RESETCONTENT, Some(WPARAM(0)), Some(LPARAM(0)));
            for issue in issues {
                let display = if issue.replacement.is_empty() {
                    issue.message.clone()
                } else {
                    format!("{} -> \"{}\"", issue.message, issue.replacement)
                };
                let wide = framework::to_wide(&display);
                let _ = SendMessageW(list, LB_ADDSTRING, Some(WPARAM(0)), Some(LPARAM(wide.as_ptr() as isize)));
            }
        }
    }
}

fn rebuild_issue_list(hwnd: HWND) {
    let issues: Vec<GrammarIssue> = ISSUES.with(|cell| cell.borrow().clone());
    populate_issue_list(hwnd, &issues);
}

fn clear_issue_list(hwnd: HWND) {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, LB_RESETCONTENT};
        if let Ok(list) = GetDlgItem(Some(hwnd), GRAM_ID_ISSUE_LIST) {
            let _ = SendMessageW(list, LB_RESETCONTENT, Some(WPARAM(0)), Some(LPARAM(0)));
        }
    }
}

fn get_listbox_sel(hwnd: HWND, id: i32) -> i32 {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, LB_GETCURSEL};
        if let Ok(list) = GetDlgItem(Some(hwnd), id) {
            return SendMessageW(list, LB_GETCURSEL, Some(WPARAM(0)), Some(LPARAM(0))).0 as i32;
        }
    }
    -1
}

fn set_status(hwnd: HWND, text: &str) {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SetWindowTextW};
        if let Ok(child) = GetDlgItem(Some(hwnd), GRAM_ID_STATUS) {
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