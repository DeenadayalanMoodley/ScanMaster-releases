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
use std::sync::Mutex;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{COLOR_BTNFACE, GetSysColorBrush};
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, IsDialogMessageW, MSG, PostMessageW, RegisterClassW, ShowWindow,
    CW_USEDEFAULT, IDC_ARROW, LoadCursorW, SW_SHOW, WINDOW_STYLE, WNDCLASSW, WM_CLOSE,
    WM_COMMAND, WM_KEYDOWN, WS_CAPTION, WS_EX_CONTROLPARENT, WS_EX_DLGMODALFRAME,
    WS_POPUPWINDOW, WS_SYSMENU,
};

use super::framework;
use crate::language_tool_server::LanguageToolServer;

const GRAM_WM_CHECK_DONE: u32 = 0x8080;

// Kept running for the app's whole lifetime once started (matches C#'s own
// `_ltServer` field on `MainWindow`, reused across repeated Grammar Check
// calls rather than relaunching the JVM every time) - real gap fixed: this
// module (a full, already-tested port of `LanguageToolServer.cs`, subprocess
// management and all) existed with `#![allow(dead_code)]` and a doc comment
// admitting "not wired into any menu/command yet", and nothing anywhere ever
// constructed one. `prefs.grammar_enabled`/`prefs.lt_port` (Preferences >
// Grammar) were themselves saved but never read by anything either - same
// class of bug as the Scanning-tab audit. Wiring both gaps together: `Check`
// now starts the bundled offline engine on `prefs.lt_port` in the
// background when `prefs.grammar_enabled` is on, and only falls back to the
// public API / built-in checks when the bundle truly isn't installed.
//
// Also fixes a real, separate freeze while in here: `do_check` used to call
// `check_with_language_tool` (a blocking `ureq` HTTP round-trip) directly
// from the button's WM_COMMAND handler, on the UI thread - the same
// "synchronous network call on the one UI thread" bug class already fixed
// for File Open/Save and Preferences' AI Refresh Models this session. Now
// backgrounded with the same `thread::spawn` + `Mutex`-backed `PENDING_*` +
// `PostMessage` hand-off pattern used everywhere else in this app.
static LT_SERVER: Mutex<Option<LanguageToolServer>> = Mutex::new(None);
static CHECK_RUNNING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static PENDING_CHECK_RESULT: Mutex<Option<(Vec<GrammarIssue>, String, Option<String>)>> = Mutex::new(None);

/// Kills the bundled LanguageTool JVM subprocess, if one was ever started.
/// Called from the main frame's `WM_DESTROY` - a normal process exit on
/// Windows does NOT kill child processes by itself (no job object ties
/// them together here), so without this a `java.exe` started by `Check`
/// would keep running as an orphan after ScanMaster itself has closed.
pub(crate) fn shutdown_language_tool_server() {
    if let Some(server) = LT_SERVER.lock().unwrap().as_mut() {
        server.shutdown();
    }
}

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
    framework::place_dialog(hwnd);
    unsafe { let _ = ShowWindow(hwnd, SW_SHOW); }
    framework::focus_first_control(hwnd);
    // Start on Check, not on the server address box.
    framework::focus_control(hwnd, GRAM_ID_CHECK_BTN);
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

/// Real gap fixed: `prefs.lt_host` (Preferences > Grammar) was saved but
/// never read anywhere - even in the C# original (confirmed by grep).
/// The bundled offline engine `do_check` starts always binds
/// `127.0.0.1` (see its own doc comment), so `lt_host` can't mean
/// "the bundled engine's address" - the one thing it CAN sensibly mean
/// is "a LanguageTool server I already have running somewhere else",
/// e.g. on another machine on the same LAN. Only takes effect when the
/// user actually changed it away from the field's own "localhost"
/// default (which already means "use the bundled engine" via
/// `prefs.grammar_enabled`) - otherwise this keeps the same public-API
/// default the box has always shown.
fn default_server_url() -> String {
    let Some(db) = crate::preferences_db_for_dialogs() else {
        return "https://api.languagetool.org/v2/check".to_string();
    };
    let host = db.get_setting("prefs.lt_host").unwrap_or_else(|| "localhost".to_string());
    let host = host.trim();
    if host.is_empty() || host.eq_ignore_ascii_case("localhost") || host == "127.0.0.1" {
        return "https://api.languagetool.org/v2/check".to_string();
    }
    let port = db.get_setting_int("prefs.lt_port", 8081);
    format!("http://{host}:{port}/v2/check")
}

fn create_grammar_controls(hwnd: HWND, instance: windows::Win32::Foundation::HINSTANCE) {
    let static_class = framework::to_wide("STATIC");
    let edit_class = framework::to_wide("EDIT");
    let button_class = framework::to_wide("BUTTON");
    let listbox_class = framework::to_wide("LISTBOX");

    framework::control(hwnd, instance, &static_class, "&Server URL:", 0, 12, 10, 80, 18, 0);
    framework::control(hwnd, instance, &edit_class, &default_server_url(), framework::EDIT_STYLE, 96, 8, 360, 22, GRAM_ID_SERVER_BOX);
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
    framework::control(hwnd, instance, &button_class, "Apply A&ll", framework::PUSHBUTTON_STYLE, 120, 380, 100, 24, GRAM_ID_APPLY_ALL_BTN);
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
        GRAM_WM_CHECK_DONE => { on_check_done(hwnd); LRESULT(0) }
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
    if CHECK_RUNNING.swap(true, std::sync::atomic::Ordering::SeqCst) {
        return; // a check is already running
    }
    set_status(hwnd, "Checking grammar...");
    clear_issue_list(hwnd);
    ISSUES.with(|cell| cell.borrow_mut().clear());

    // An AI model checks grammar when one is chosen for it (Tools >
    // Preferences > AI Tasks); it checks the selection if there is one, as
    // a whole book is many paid requests.
    if let Some(db) = crate::preferences_db_for_dialogs().filter(|db| crate::ai_tasks::grammar_uses_ai(db)) {
        match crate::ai_tasks::configured_in(&db, crate::ai_tasks::AiTask::Grammar) {
            Ok(c) => {
                let (base, text) = selection_or_document();
                if text.trim().is_empty() {
                    set_status(hwnd, "No text to check.");
                    CHECK_RUNNING.store(false, std::sync::atomic::Ordering::SeqCst);
                    return;
                }
                let prompt = db.get_setting("prefs.ai_grammar_prompt").filter(|p| !p.trim().is_empty()).unwrap_or_else(|| DEFAULT_AI_GRAMMAR_PROMPT.to_string());
                set_status(hwnd, &format!("Checking grammar with {} ({})...", c.provider_name, c.cfg.model));
                let hwnd_raw = hwnd.0 as usize;
                std::thread::spawn(move || {
                    let (issues, note) = match check_with_ai(&c, &prompt, &text, base) {
                        Ok(issues) => (issues, String::new()),
                        Err(e) => (Vec::new(), format!("The AI grammar check failed: {e}")),
                    };
                    *PENDING_CHECK_RESULT.lock().unwrap() = Some((issues, note, None));
                    unsafe {
                        let _ = PostMessageW(Some(HWND(hwnd_raw as *mut _)), GRAM_WM_CHECK_DONE, WPARAM(0), LPARAM(0));
                    }
                });
            }
            Err(e) => {
                set_status(hwnd, &e);
                CHECK_RUNNING.store(false, std::sync::atomic::Ordering::SeqCst);
                let _ = crate::show_message_box(hwnd, &e, "Grammar");
            }
        }
        return;
    }

    let manual_url = get_text(hwnd, GRAM_ID_SERVER_BOX);
    let text = get_editor_text();
    if text.is_empty() {
        set_status(hwnd, "No text to check.");
        CHECK_RUNNING.store(false, std::sync::atomic::Ordering::SeqCst);
        return;
    }

    let grammar_enabled = crate::preferences_db_for_dialogs()
        .map(|db| db.get_setting_bool("prefs.grammar_enabled", false))
        .unwrap_or(false);
    let lt_port = crate::preferences_db_for_dialogs()
        .map(|db| db.get_setting_int("prefs.lt_port", 8081))
        .unwrap_or(8081) as u16;
    let home_dir = crate::app_paths_for_dialogs().ok().map(|p| p.home_directory);
    let language = languagetool_language(&crate::active_document_language().unwrap_or_default());
    let hwnd_raw = hwnd.0 as usize;

    std::thread::spawn(move || {
        // Prefer the bundled offline engine when the user turned it on and
        // it's actually installed; otherwise fall back to whatever URL is
        // currently in the Server URL box (still user-editable - e.g. a
        // remote LanguageTool server, or the public API it defaults to).
        let bundled_url = if grammar_enabled {
            home_dir.as_ref().and_then(|home| {
                let mut guard = LT_SERVER.lock().unwrap();
                let server = guard.get_or_insert_with(|| LanguageToolServer::new(home));
                server.ensure_started(lt_port).then(|| server.url())
            })
        } else {
            None
        };
        let effective_url = bundled_url.clone().unwrap_or(manual_url);

        let (issues, note) = match check_with_language_tool(&effective_url, &text, &language) {
            Ok(issues) => {
                // Where the text went, when it left this computer.
                let note = destination_note(&effective_url).map(|d| {
                    if issues.is_empty() { format!("No grammar issues found. {d}") } else { format!("Found {} issue(s). {d}", issues.len()) }
                });
                (issues, note)
            }
            Err(e) => (run_builtin_checks(&text), Some(format!("LanguageTool unavailable ({e}). Using built-in checks."))),
        };

        *PENDING_CHECK_RESULT.lock().unwrap() = Some((issues, note.unwrap_or_default(), bundled_url));
        unsafe {
            let _ = PostMessageW(Some(HWND(hwnd_raw as *mut _)), GRAM_WM_CHECK_DONE, WPARAM(0), LPARAM(0));
        }
    });
}

fn on_check_done(hwnd: HWND) {
    CHECK_RUNNING.store(false, std::sync::atomic::Ordering::SeqCst);
    let Some((issues, note, bundled_url)) = PENDING_CHECK_RESULT.lock().unwrap().take() else { return };

    if let Some(url) = bundled_url {
        set_text(hwnd, GRAM_ID_SERVER_BOX, &url);
    }

    let count = issues.len();
    ISSUES.with(|cell| *cell.borrow_mut() = issues.clone());
    populate_issue_list(hwnd, &issues);

    if !note.is_empty() {
        set_status(hwnd, &note);
    } else if count == 0 {
        set_status(hwnd, "No grammar issues found.");
    } else {
        set_status(hwnd, &format!("Found {count} issue(s)."));
    }
    // Focus the issues (first one selected) so they're read next; with none,
    // say so (a status line change isn't read out) and stay on Check.
    if count > 0 {
        unsafe {
            if let Ok(list) = windows::Win32::UI::WindowsAndMessaging::GetDlgItem(Some(hwnd), GRAM_ID_ISSUE_LIST) {
                let _ = windows::Win32::UI::WindowsAndMessaging::SendMessageW(list, 0x0186 /* LB_SETCURSEL */, Some(WPARAM(0)), Some(LPARAM(0)));
            }
        }
        on_issue_selected(hwnd);
        framework::focus_control(hwnd, GRAM_ID_ISSUE_LIST);
    } else {
        framework::focus_control(hwnd, GRAM_ID_CHECK_BTN);
        let message = if note.is_empty() { "No grammar issues found.".to_string() } else { note };
        let _ = crate::show_message_box(hwnd, &message, "Grammar");
    }
}

/// The LanguageTool language code for a document's language tag: the document's own
/// language, not always US English. LanguageTool wants a region for English, German,
/// Portuguese and Catalan (`en-US`, not `en`) and can detect the language when there is no
/// tag (`auto`).
fn languagetool_language(tag: &str) -> String {
    let tag = tag.trim().replace('_', "-");
    if tag.is_empty() {
        return "auto".to_string();
    }
    let mut parts = tag.split('-');
    let primary = parts.next().unwrap_or("").to_ascii_lowercase();
    let region = parts.find(|p| p.len() == 2 && p.chars().all(|c| c.is_ascii_alphabetic())).map(str::to_ascii_uppercase);
    match (primary.as_str(), region) {
        ("", _) => "auto".to_string(),
        (p, Some(r)) => format!("{p}-{r}"),
        ("en", None) => "en-US".to_string(),
        ("de", None) => "de-DE".to_string(),
        ("pt", None) => "pt-PT".to_string(),
        ("ca", None) => "ca-ES".to_string(),
        (p, None) => p.to_string(),
    }
}

/// A sentence saying that the text was sent to another computer, or nothing when the
/// checker runs on this one.
fn destination_note(url: &str) -> Option<String> {
    let host = url.split("://").nth(1)?.split(['/', ':']).next()?.to_ascii_lowercase();
    if host == "127.0.0.1" || host == "localhost" || host == "[::1]" {
        return None;
    }
    Some(format!("The text was sent to {host} to be checked."))
}

/// POST the text to the LanguageTool `/v2/check` endpoint and parse
/// the JSON response. Direct port of `CheckWithLanguageToolAsync`.
fn check_with_language_tool(server_url: &str, text: &str, language: &str) -> Result<Vec<GrammarIssue>, String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(std::time::Duration::from_secs(30)))
        .http_status_as_error(false)
        .build()
        .into();

    let body = format!("text={}&language={}", url_encode(text), url_encode(language));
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
        crate::with_active_editor(|editor| {
            use crate::editor_backend::SelectionRange;
            editor.set_selection(SelectionRange { start: offset, end: offset + length });
        });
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

    crate::with_active_editor(|editor| {
        use crate::editor_backend::SelectionRange;
        editor.replace_range(
            SelectionRange { start: issue.offset, end: issue.offset + issue.length },
            &issue.replacement,
        );
    });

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
    crate::with_active_editor(|editor| {
        use crate::editor_backend::SelectionRange;
        for issue in &sorted {
            editor.replace_range(
                SelectionRange { start: issue.offset, end: issue.offset + issue.length },
                &issue.replacement,
            );
        }
    });

    ISSUES.with(|cell| cell.borrow_mut().clear());
    rebuild_issue_list(hwnd);
    set_status(hwnd, &format!("{count} fix(es) applied."));
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

/// Instructions for the AI grammar check (editable in Preferences > AI).
pub(crate) const DEFAULT_AI_GRAMMAR_PROMPT: &str = "You are a careful proofreader. Find grammar, spelling, punctuation and word-usage errors in the text. \
Do not rewrite for style and do not change the meaning. Reply with JSON only, in this form: \
{\"issues\":[{\"original\":\"the wrong words, copied exactly from the text\",\"replacement\":\"the corrected words\",\"message\":\"a short explanation\"}]}. \
Keep each original short (a few words) and exactly as it appears in the text. If there are no errors reply {\"issues\":[]}.";

/// The selected text and where it starts (UTF-16), or the whole document.
fn selection_or_document() -> (i32, String) {
    crate::with_active_editor(|editor| {
        let sel = editor.selection();
        let (start, end) = (sel.start.min(sel.end), sel.start.max(sel.end));
        if end > start {
            (start, editor.text_range(crate::editor_backend::SelectionRange { start, end }))
        } else {
            (0, editor.text_range(crate::editor_backend::SelectionRange { start: 0, end: editor.document_length() }))
        }
    })
    .unwrap_or_default()
}

/// Checks `text` (starting at UTF-16 offset `base` in the document) with
/// the AI model, a few paragraphs per request. Each error the model names
/// is found in the text to get its position; ones it can't find are left
/// out.
fn check_with_ai(c: &crate::ai_describe::Configured, prompt: &str, text: &str, base: i32) -> Result<Vec<GrammarIssue>, String> {
    let provider = crate::ai_providers::get(&c.provider_key).ok_or("provider not recognised")?;
    let mut issues = Vec::new();
    for (chunk_start, chunk) in ai_chunks(text, 3000) {
        let req = scanmaster_core::ai::AiCompletionRequest {
            system_prompt: prompt.to_string(),
            user_prompt: chunk.to_string(),
            temperature: 0.0,
            max_tokens: 4096,
        };
        let reply = provider.complete(&req, &c.cfg).map_err(|e| e.to_string())?;
        let chunk_base = base + text[..chunk_start].encode_utf16().count() as i32;
        issues.extend(ai_issues_in(chunk, &reply, chunk_base));
    }
    Ok(issues)
}

/// `text` in pieces of about `max` bytes, split at line ends, as (byte
/// offset, piece).
fn ai_chunks(text: &str, max: usize) -> Vec<(usize, &str)> {
    let mut out = Vec::new();
    let mut start = 0;
    while start < text.len() {
        let mut end = (start + max).min(text.len());
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        if end < text.len() {
            if let Some(nl) = text[start..end].rfind(['\n', '\r']) {
                if nl > 0 {
                    end = start + nl + 1;
                }
            }
        }
        out.push((start, &text[start..end]));
        start = end;
    }
    out
}

/// The issues in the model's JSON `reply` about `chunk`, placed in the
/// document (`base` = the chunk's UTF-16 offset).
fn ai_issues_in(chunk: &str, reply: &str, base: i32) -> Vec<GrammarIssue> {
    let json = crate::ocr_proofreader::extract_json(reply);
    let Ok(value) = serde_json::from_str::<serde_json::Value>(&json) else { return Vec::new() };
    let list = value.get("issues").and_then(|v| v.as_array()).cloned().or_else(|| value.as_array().cloned()).unwrap_or_default();
    let mut out = Vec::new();
    let mut from = 0usize;
    for item in list {
        let field = |k: &str| item.get(k).and_then(|v| v.as_str()).unwrap_or("").to_string();
        let (original, replacement, message) = (field("original"), field("replacement"), field("message"));
        if original.is_empty() || original == replacement {
            continue;
        }
        // In order where the model kept it, else anywhere.
        let Some(at) = chunk[from..].find(&original).map(|i| i + from).or_else(|| chunk.find(&original)) else { continue };
        from = at + original.len();
        let ctx_start = chunk[..at].char_indices().rev().nth(20).map_or(0, |(i, _)| i);
        let ctx_end = chunk[from..].char_indices().nth(20).map_or(chunk.len(), |(i, _)| from + i);
        out.push(GrammarIssue {
            message: if message.is_empty() { format!("Change to \"{replacement}\"") } else { message },
            context: chunk[ctx_start..ctx_end].replace(['\r', '\n'], " "),
            suggestion: replacement.clone(),
            offset: base + chunk[..at].encode_utf16().count() as i32,
            length: original.encode_utf16().count() as i32,
            replacement,
        });
    }
    out
}

fn get_editor_text() -> String {
    crate::with_active_editor(|editor| {
        use crate::editor_backend::SelectionRange;
        let len = editor.document_length();
        editor.text_range(SelectionRange { start: 0, end: len })
    }).unwrap_or_default()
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

fn set_text(hwnd: HWND, id: i32, text: &str) {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SetWindowTextW};
        if let Ok(child) = GetDlgItem(Some(hwnd), id) {
            let wide = framework::to_wide(text);
            let _ = SetWindowTextW(child, PCWSTR(wide.as_ptr()));
        }
    }
}
#[cfg(test)]
mod ai_grammar_tests {
    use super::*;

    /// The model's findings land on the right text, in UTF-16 positions,
    /// including after non-ASCII text; ones it made up are dropped.
    #[test]
    fn ai_findings_are_placed_in_the_document() {
        let chunk = "Café owners was happy. They goes home.\r\nThe end.";
        let reply = r#"```json
{"issues":[
 {"original":"owners was","replacement":"owners were","message":"Subject-verb agreement"},
 {"original":"They goes","replacement":"They go","message":""},
 {"original":"not in the text","replacement":"x","message":"made up"}
]}
```"#;
        let issues = ai_issues_in(chunk, reply, 100);
        assert_eq!(issues.len(), 2);
        assert_eq!((issues[0].offset, issues[0].length), (105, 10)); // "Café " is 5 UTF-16 units
        assert_eq!(issues[0].replacement, "owners were");
        assert_eq!(issues[1].offset, 100 + chunk[..chunk.find("They").unwrap()].encode_utf16().count() as i32);
        assert_eq!(issues[1].message, "Change to \"They go\"");
    }

    #[test]
    fn ai_chunks_split_at_line_ends_and_cover_the_text() {
        let text = "one line\nsecond line here\nthird\n".repeat(50);
        let chunks = ai_chunks(&text, 100);
        assert!(chunks.len() > 10);
        assert_eq!(chunks.iter().map(|(_, c)| *c).collect::<String>(), text);
        assert!(chunks[..chunks.len() - 1].iter().all(|(_, c)| c.ends_with('\n')));
    }
}

#[cfg(test)]
mod language_and_destination_tests {
    use super::*;

    #[test]
    fn the_checker_gets_the_documents_own_language() {
        assert_eq!(languagetool_language("en-US"), "en-US");
        assert_eq!(languagetool_language("en-GB"), "en-GB");
        assert_eq!(languagetool_language("en"), "en-US");
        assert_eq!(languagetool_language("de"), "de-DE");
        assert_eq!(languagetool_language("fr"), "fr");
        assert_eq!(languagetool_language("pt_BR"), "pt-BR");
        assert_eq!(languagetool_language("zh-Hans-CN"), "zh-CN");
        assert_eq!(languagetool_language(""), "auto");
        assert_eq!(languagetool_language("  "), "auto");
    }

    #[test]
    fn text_sent_off_this_computer_is_said_to_be() {
        assert_eq!(destination_note("http://127.0.0.1:8081/v2/check"), None);
        assert_eq!(destination_note("http://localhost:8081/v2/check"), None);
        assert!(destination_note("https://api.languagetool.org/v2/check").unwrap().contains("api.languagetool.org"));
        assert!(destination_note("http://192.168.1.20:8081/v2/check").unwrap().contains("192.168.1.20"));
    }
}
