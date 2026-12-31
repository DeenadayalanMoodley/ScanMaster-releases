//! Insert > View Equation as Web Content (a JAWS trial).
//!
//! A window that shows only the equation under the cursor as real MathML in a web page (WebView2), so that a
//! screen reader with a web virtual cursor (JAWS) can read it and open its own Math Viewer on it. Word's
//! equations reach JAWS through a UI Automation property that JAWS did not take from the editor, so this goes
//! through the web instead.
//!
//! The window runs on a thread of its own, with its own message loop, so the editor, its caret and its key
//! handling are not touched; when the window closes the document window is brought back to the front and
//! Windows gives the focus back to what had it (the editor, at the same place).
//!
//! The page has no scripts, no network (a content security policy of `default-src 'none'`, and every
//! navigation after the first is cancelled), no context menu and no developer tools. The MathML comes from a
//! document, so it is rebuilt from a list of allowed elements and attributes (`sanitize_mathml`) and
//! everything else is dropped; text is escaped.
//!
//! WebView2 takes the keys that are pressed inside it, so Escape is caught in its accelerator-key event, before
//! the page sees it, and closes the window.

use std::sync::atomic::{AtomicIsize, Ordering};

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetClientRect, GetMessageW, LoadCursorW, MessageBoxW, PostMessageW,
    PostQuitMessage, RegisterClassW, SetForegroundWindow, ShowWindow, TranslateMessage, CW_USEDEFAULT, IDC_ARROW, MB_ICONINFORMATION, MB_OK, MSG,
    SW_SHOW, WM_CLOSE, WM_DESTROY, WM_KEYDOWN, WM_SIZE, WM_SYSKEYDOWN, WNDCLASSW, WS_OVERLAPPEDWINDOW,
};

use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{
    AcceleratorKeyPressedEventHandler, CreateCoreWebView2ControllerCompletedHandler, CreateCoreWebView2EnvironmentCompletedHandler,
    NavigationCompletedEventHandler, NavigationStartingEventHandler, NewWindowRequestedEventHandler,
};

use super::framework;

const WINDOW_CLASS_NAME: &str = "ScanMasterEquationWebClass";
const WINDOW_TITLE: &str = "Equation (web view)";

/// The open window, if any (0 when there is none).
static OPEN_WINDOW: AtomicIsize = AtomicIsize::new(0);
/// Set from the moment a window is asked for until its thread has finished: at most one window per program, however
/// often (and from however many threads) it is asked for, and whatever the window is doing (starting, showing, closing, failing).
static BUSY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// How many windows were started (for the tests, and the log).
static STARTED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
/// When windows were started in the last minute, and when the last request that was refused for being too many was told so.
static HISTORY: std::sync::Mutex<(Vec<std::time::Instant>, Option<std::time::Instant>)> = std::sync::Mutex::new((Vec::new(), None));
/// When the last window ended (its thread finished).
static LAST_END: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);
/// At most this many windows in a minute, and no new one within this long of the last request (a held key repeats).
const MAX_PER_MINUTE: usize = 6;
const MIN_GAP: std::time::Duration = std::time::Duration::from_millis(1500);
/// Tests only: show nothing and take no focus.
static HIDDEN_FOR_TEST: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Releases `BUSY` when the window's thread ends, however it ends (an error or a panic included).
struct BusyGuard;
impl Drop for BusyGuard {
    fn drop(&mut self) {
        OPEN_WINDOW.store(0, Ordering::SeqCst);
        *LAST_END.lock().unwrap_or_else(|e| e.into_inner()) = Some(std::time::Instant::now());
        BUSY.store(false, Ordering::SeqCst);
        scanmaster_core::logging::log_info("EquationWeb", "window thread ended");
    }
}

// ---------------------------------------------------------------------------------------------------------
// The page.

const ALLOWED_ELEMENTS: &[&str] = &[
    "math", "mi", "mn", "mo", "mtext", "mspace", "ms", "mrow", "mfrac", "msqrt", "mroot", "mstyle", "mpadded", "mphantom", "mfenced", "menclose", "msub",
    "msup", "msubsup", "munder", "mover", "munderover", "mmultiscripts", "mprescripts", "none", "mtable", "mtr", "mtd", "mlabeledtr", "semantics",
];
const ALLOWED_ATTRIBUTES: &[&str] = &[
    "display", "mathvariant", "fence", "separator", "stretchy", "symmetric", "form", "lspace", "rspace", "linethickness", "columnalign", "rowalign",
    "open", "close", "separators", "accent", "accentunder", "notation", "scriptlevel", "displaystyle", "minsize", "maxsize", "movablelimits", "largeop",
    "columnspan", "rowspan",
];
/// Subtrees that are dropped whole.
const DROPPED_ELEMENTS: &[&str] = &["annotation", "annotation-xml", "script", "style", "iframe", "object", "embed", "foreignobject"];

fn escape(text: &str, out: &mut String) {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c if (c as u32) < 0x20 && !matches!(c, '\t' | '\n' | '\r') => {}
            c => out.push(c),
        }
    }
}

fn decode_entities(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let after = &rest[amp + 1..];
        let Some(semi) = after.find(';').filter(|&s| s <= 10) else {
            rest = after;
            continue;
        };
        let name = &after[..semi];
        let ch = match name {
            "lt" => Some('<'),
            "gt" => Some('>'),
            "amp" => Some('&'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            n if n.starts_with("#x") || n.starts_with("#X") => u32::from_str_radix(&n[2..], 16).ok().and_then(char::from_u32),
            n if n.starts_with('#') => n[1..].parse::<u32>().ok().and_then(char::from_u32),
            _ => None, // an entity we do not know is dropped
        };
        if let Some(c) = ch {
            out.push(c);
        }
        rest = &after[semi + 1..];
    }
    out.push_str(rest);
    out
}

/// Rebuilds `mathml` from the allowed elements and attributes only (the document it came from is not trusted).
/// Returns the `<math>` element, or `None` when nothing allowed is left.
pub(crate) fn sanitize_mathml(mathml: &str) -> Option<String> {
    let bytes = mathml.as_bytes();
    let mut out = String::new();
    let mut stack: Vec<&'static str> = Vec::new();
    let mut skip_depth = 0usize; // inside a dropped subtree: how many elements deep
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != b'<' {
            let end = mathml[i..].find('<').map_or(bytes.len(), |p| i + p);
            if skip_depth == 0 && !stack.is_empty() {
                escape(&decode_entities(&mathml[i..end]), &mut out);
            }
            i = end;
            continue;
        }
        let rest = &mathml[i..];
        // Comments, CDATA, processing instructions and declarations are never kept.
        if rest.starts_with("<!--") {
            i += rest.find("-->").map_or(rest.len(), |p| p + 3);
            continue;
        }
        if rest.starts_with("<![CDATA[") {
            let end = rest.find("]]>").map_or(rest.len(), |p| p);
            if skip_depth == 0 && !stack.is_empty() {
                escape(&rest[9..end.max(9)], &mut out);
            }
            i += (end + 3).min(rest.len());
            continue;
        }
        if rest.starts_with("<?") || rest.starts_with("<!") {
            i += rest.find('>').map_or(rest.len(), |p| p + 1);
            continue;
        }
        // A tag: find its end, outside quotes.
        let mut j = 1;
        let mut quote = 0u8;
        while j < rest.len() {
            let b = rest.as_bytes()[j];
            if quote != 0 {
                if b == quote {
                    quote = 0;
                }
            } else if b == b'"' || b == b'\'' {
                quote = b;
            } else if b == b'>' {
                break;
            }
            j += 1;
        }
        let tag = &rest[1..j.min(rest.len())];
        i += (j + 1).min(rest.len());
        let closing = tag.starts_with('/');
        let self_closing = tag.ends_with('/');
        let body = tag.trim_start_matches('/').trim_end_matches('/');
        let name_end = body.find(|c: char| c.is_whitespace()).unwrap_or(body.len());
        let full_name = &body[..name_end];
        let name = full_name.rsplit(':').next().unwrap_or("").to_ascii_lowercase();
        let allowed = ALLOWED_ELEMENTS.iter().find(|a| **a == name).copied();
        if closing {
            if skip_depth > 0 {
                skip_depth -= 1;
            } else if let Some(open) = stack.last().copied() {
                if allowed == Some(open) {
                    stack.pop();
                    out.push_str("</");
                    out.push_str(open);
                    out.push('>');
                }
            }
            continue;
        }
        if skip_depth > 0 {
            if !self_closing {
                skip_depth += 1;
            }
            continue;
        }
        let Some(element) = allowed.filter(|e| !stack.is_empty() || *e == "math") else {
            // Not allowed here (or not in a <math>): this element and everything in it is dropped.
            let _ = DROPPED_ELEMENTS; // (the same, whatever the element: unknown ones are dropped too)
            if !self_closing {
                skip_depth = 1;
            }
            continue;
        };
        out.push('<');
        out.push_str(element);
        for (attribute, value) in attributes(&body[name_end..]) {
            let attribute = attribute.rsplit(':').next().unwrap_or("").to_ascii_lowercase();
            if !ALLOWED_ATTRIBUTES.contains(&attribute.as_str()) || attribute.starts_with("on") {
                continue;
            }
            let value = decode_entities(&value);
            if value.chars().count() > 40 || value.chars().any(|c| c.is_control()) {
                continue;
            }
            out.push(' ');
            out.push_str(&attribute);
            out.push_str("=\"");
            escape(&value, &mut out);
            out.push('"');
        }
        out.push('>');
        if self_closing {
            out.push_str("</");
            out.push_str(element);
            out.push('>');
        } else {
            stack.push(element);
        }
        if element == "math" && stack.len() == 1 && self_closing {
            break;
        }
    }
    while let Some(open) = stack.pop() {
        out.push_str("</");
        out.push_str(open);
        out.push('>');
    }
    out.starts_with("<math").then_some(out)
}

/// The `name="value"` pairs of a tag's attributes.
fn attributes(text: &str) -> Vec<(String, String)> {
    let mut found = Vec::new();
    let mut rest = text.trim_start();
    while !rest.is_empty() {
        let Some(eq) = rest.find('=') else { break };
        let name = rest[..eq].trim().to_string();
        let after = rest[eq + 1..].trim_start();
        let Some(q) = after.chars().next().filter(|c| *c == '"' || *c == '\'') else { break };
        let Some(end) = after[1..].find(q) else { break };
        found.push((name, after[1..1 + end].to_string()));
        rest = after[end + 2..].trim_start();
    }
    found
}

/// The page: a title, a short heading, the equation as MathML, and its spoken form as plain text.
pub(crate) fn page_html(mathml: &str, spoken: &str) -> String {
    let mut spoken_escaped = String::new();
    escape(spoken, &mut spoken_escaped);
    let equation = match sanitize_mathml(mathml) {
        Some(m) => match m.strip_prefix("<math>") {
            Some(rest) => format!("<math display=\"block\">{rest}"),
            None => m,
        },
        None => "<p>This equation cannot be shown.</p>".to_string(),
    };
    format!(
        "<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n\
         <meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; style-src 'unsafe-inline'\">\n\
         <title>Equation from ScanMaster</title>\n\
         <style>body{{font-family:Segoe UI,Arial,sans-serif;margin:24px;font-size:20px;}} math{{font-size:2em;}}</style>\n\
         </head>\n<body>\n<main>\n<h1>Equation</h1>\n<p>The equation at the cursor in ScanMaster. Press Escape to close this window and go back to your document.</p>\n\
         {equation}\n<h2>Spoken form</h2>\n<p>{spoken_escaped}</p>\n</main>\n</body>\n</html>\n"
    )
}

// ---------------------------------------------------------------------------------------------------------
// The window.

/// Shows `mathml` in a window of its own. `owner` is the document window, brought back when this one closes.
pub(crate) fn show_equation_web(owner: HWND, mathml: &str) {
    use std::sync::atomic::Ordering::SeqCst;
    scanmaster_core::logging::log_info("EquationWeb", "requested (Insert > View Equation as Web Content, or Alt+Shift+V)");
    // One window at a time, decided by one atomic step, so that nothing that asks (a held key, a screen reader activating
    // the menu item over and over, two threads) can start a second one while the first is starting, showing or closing.
    if BUSY.compare_exchange(false, true, SeqCst, SeqCst).is_err() {
        let open = OPEN_WINDOW.load(SeqCst);
        scanmaster_core::logging::log_info("EquationWeb", &format!("request ignored: a window is already {}", if open != 0 { "open (brought forward)" } else { "starting" }));
        if open != 0 && !HIDDEN_FOR_TEST.load(SeqCst) {
            unsafe {
                let _ = SetForegroundWindow(HWND(open as *mut _));
            }
        }
        return;
    }
    let guard = BusyGuard;
    // Not too fast, not too many.
    {
        let now = std::time::Instant::now();
        let mut history = HISTORY.lock().unwrap_or_else(|e| e.into_inner());
        history.0.retain(|t| now.duration_since(*t).as_secs() < 60);
        let ended_lately = LAST_END.lock().unwrap_or_else(|e| e.into_inner()).is_some_and(|t| now.duration_since(t) < MIN_GAP);
        let too_soon = ended_lately || history.0.last().is_some_and(|t| now.duration_since(*t) < MIN_GAP);
        if too_soon || history.0.len() >= MAX_PER_MINUTE {
            let tell = !too_soon && history.1.is_none_or(|t| now.duration_since(t).as_secs() >= 30);
            if tell {
                history.1 = Some(now);
            }
            drop(history);
            scanmaster_core::logging::log_warn("EquationWeb", if too_soon { "request ignored: too soon after the last window" } else { "request refused: too many windows in a minute" });
            if tell && !HIDDEN_FOR_TEST.load(SeqCst) {
                crate::announce_for_screen_reader("The equation window has been opened many times in the last minute. Wait a moment, then try again.".into());
            }
            return; // `guard` drops here and lets go of BUSY
        }
        history.0.push(now);
    }
    if !runtime_available() {
        scanmaster_core::logging::log_warn("EquationWeb", "the WebView2 runtime is not installed");
        message(
            "The web view needs the Microsoft Edge WebView2 Runtime, which is not installed on this computer. Install it from Microsoft (search for \"WebView2 Runtime\"), then try again.",
        );
        return;
    }
    let spoken = crate::math_speech::speak_or(mathml, "");
    let html = page_html(mathml, &spoken);
    let owner_raw = owner.0 as isize;
    let user_data = profile_folder();
    let n = STARTED.fetch_add(1, SeqCst) + 1;
    scanmaster_core::logging::log_info("EquationWeb", &format!("window {n} starting (profile {})", user_data.display()));
    let spawned = std::thread::Builder::new().name("equation-web".into()).spawn(move || {
        let _guard = guard; // BUSY is released when this thread ends
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(owner_raw, &html, Some(user_data.clone()))));
        remove_profile(&user_data);
        match outcome {
            Ok(Ok(())) => scanmaster_core::logging::log_info("EquationWeb", &format!("window {n} closed")),
            Ok(Err(e)) => {
                scanmaster_core::logging::log_warn("EquationWeb", &format!("window {n} failed: {e}"));
                message(&format!("The equation could not be shown in a web view: {e}"));
            }
            Err(_) => scanmaster_core::logging::log_warn("EquationWeb", &format!("window {n} panicked")),
        }
    });
    if let Err(e) = spawned {
        scanmaster_core::logging::log_warn("EquationWeb", &format!("no thread for the window: {e}"));
    }
}

/// Where this run's web view keeps its profile (cache, cookies, which it needs to start): one folder of its own per
/// run under `webview2` in the data folder (`%LOCALAPPDATA%\ScanMaster` for an installed copy, beside the program for a
/// portable one), never beside the program files, which a Program Files install cannot write. If that folder cannot be
/// written either, the temporary folder is used. Folders left by a run that did not end cleanly (older than a day) are
/// removed first.
fn profile_folder() -> std::path::PathBuf {
    let run = format!("run-{}", std::process::id());
    let candidates = [
        crate::app_paths::AppPaths::resolve().ok().map(|p| p.user_data_directory.join("webview2")),
        Some(std::env::temp_dir().join("ScanMaster-webview2")),
    ];
    for base in candidates.into_iter().flatten() {
        if std::fs::create_dir_all(&base).is_err() || !scanmaster_core::app_paths::is_writable_dir(&base) {
            continue;
        }
        if let Ok(entries) = std::fs::read_dir(&base) {
            for entry in entries.flatten() {
                let old = entry.metadata().and_then(|m| m.modified()).ok().and_then(|m| m.elapsed().ok()).is_some_and(|age| age.as_secs() > 24 * 3600);
                if old && entry.file_name().to_string_lossy().starts_with("run-") {
                    let _ = std::fs::remove_dir_all(entry.path());
                }
            }
        }
        return base.join(run);
    }
    std::env::temp_dir().join(format!("ScanMaster-webview2-{run}"))
}

/// Removes the profile when the window is closed; the browser's processes take a moment to let go of it.
fn remove_profile(folder: &std::path::Path) {
    for _ in 0..40 {
        if !folder.exists() || std::fs::remove_dir_all(folder).is_ok() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
}

fn message(text: &str) {
    let title = framework::to_wide("ScanMaster");
    let text = framework::to_wide(text);
    unsafe {
        MessageBoxW(None, PCWSTR(text.as_ptr()), PCWSTR(title.as_ptr()), MB_OK | MB_ICONINFORMATION);
    }
}

fn runtime_available() -> bool {
    let mut version = windows::core::PWSTR::null();
    let result = unsafe { GetAvailableCoreWebView2BrowserVersionString(PCWSTR::null(), &mut version) };
    let present = result.is_ok() && !version.is_null();
    if !version.is_null() {
        unsafe { windows::Win32::System::Com::CoTaskMemFree(Some(version.0 as *const _)) };
    }
    present
}

thread_local! {
    static CONTROLLER: std::cell::RefCell<Option<ICoreWebView2Controller>> = const { std::cell::RefCell::new(None) };
}

unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_SIZE => {
            CONTROLLER.with(|c| {
                if let Some(controller) = c.borrow().as_ref() {
                    let mut rect = RECT::default();
                    let _ = GetClientRect(hwnd, &mut rect);
                    let _ = controller.SetBounds(rect);
                }
            });
            LRESULT(0)
        }
        WM_CLOSE => {
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn run(owner_raw: isize, html: &str, user_data: Option<std::path::PathBuf>) -> Result<(), String> {
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().map_err(|e| format!("COM: {e}"))?;
    }
    let result = run_in_apartment(html, user_data);
    unsafe {
        CoUninitialize();
        // Back to the document: Windows returns the focus to the control that had it.
        if !HIDDEN_FOR_TEST.load(Ordering::SeqCst) {
            let _ = SetForegroundWindow(HWND(owner_raw as *mut _));
        }
    }
    result
}

fn run_in_apartment(html: &str, user_data: Option<std::path::PathBuf>) -> Result<(), String> {
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    let instance = unsafe { GetModuleHandleW(None) }.map_err(|e| e.to_string())?;
    let class = framework::to_wide(WINDOW_CLASS_NAME);
    let title = framework::to_wide(WINDOW_TITLE);
    let hwnd = unsafe {
        let wc = WNDCLASSW {
            lpfnWndProc: Some(window_proc),
            hInstance: instance.into(),
            lpszClassName: PCWSTR(class.as_ptr()),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            ..Default::default()
        };
        RegisterClassW(&wc); // already registered the second time: fine
        CreateWindowExW(
            Default::default(),
            PCWSTR(class.as_ptr()),
            PCWSTR(title.as_ptr()),
            WS_OVERLAPPEDWINDOW,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            760,
            520,
            None,
            None,
            Some(instance.into()),
            None,
        )
        .map_err(|e| format!("the window: {e}"))?
    };
    OPEN_WINDOW.store(hwnd.0 as isize, Ordering::SeqCst);
    let result = build_and_run(hwnd, html, user_data);
    // Whatever happened, the window does not stay behind.
    unsafe {
        let _ = DestroyWindow(hwnd);
    }
    OPEN_WINDOW.store(0, Ordering::SeqCst);
    result
}

fn build_and_run(hwnd: HWND, html: &str, user_data: Option<std::path::PathBuf>) -> Result<(), String> {

    let user_data_wide = user_data.as_ref().map(|p| {
        let _ = std::fs::create_dir_all(p);
        framework::to_wide(&p.to_string_lossy())
    });
    // The browser builds its accessibility tree by itself when a screen reader (or any UI Automation client) asks for it;
    // forcing it on from the start (`--force-renderer-accessibility`) made the page's tree be built and kept up to date
    // whether anything read it or not, and is the one thing in this window that is heavier than a plain web view, so it is
    // off. Set SCANMASTER_EQWEB_FORCE_A11Y=1 to turn it on again (for finding out whether a screen reader needs it).
    if std::env::var_os("SCANMASTER_EQWEB_FORCE_A11Y").is_some_and(|v| v == "1") {
        std::env::set_var("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS", "--force-renderer-accessibility");
    }
    let environment = {
        let (tx, rx) = std::sync::mpsc::channel();
        let user_data_ptr = user_data_wide.as_ref().map(|w| PCWSTR(w.as_ptr())).unwrap_or(PCWSTR::null());
        CreateCoreWebView2EnvironmentCompletedHandler::wait_for_async_operation(
            Box::new(move |handler| unsafe {
                CreateCoreWebView2EnvironmentWithOptions(PCWSTR::null(), user_data_ptr, None, &handler).map_err(webview2_com::Error::WindowsError)
            }),
            Box::new(move |error_code, environment| {
                error_code?;
                let _ = tx.send(environment);
                Ok(())
            }),
        )
        .map_err(|e| format!("starting WebView2: {e:?}"))?;
        rx.recv().ok().flatten().ok_or("WebView2 gave no environment")?
    };
    let controller = {
        let (tx, rx) = std::sync::mpsc::channel();
        CreateCoreWebView2ControllerCompletedHandler::wait_for_async_operation(
            Box::new(move |handler| unsafe { environment.CreateCoreWebView2Controller(hwnd, &handler).map_err(webview2_com::Error::WindowsError) }),
            Box::new(move |error_code, controller| {
                error_code?;
                let _ = tx.send(controller);
                Ok(())
            }),
        )
        .map_err(|e| format!("creating the web view: {e:?}"))?;
        rx.recv().ok().flatten().ok_or("WebView2 gave no controller")?
    };
    unsafe {
        let mut rect = RECT::default();
        let _ = GetClientRect(hwnd, &mut rect);
        controller.SetBounds(rect).map_err(|e| e.to_string())?;
        controller.SetIsVisible(true).map_err(|e| e.to_string())?;
        let webview = controller.CoreWebView2().map_err(|e| e.to_string())?;
        let settings = webview.Settings().map_err(|e| e.to_string())?;
        let _ = settings.SetIsScriptEnabled(false);
        let _ = settings.SetAreDefaultContextMenusEnabled(false);
        let _ = settings.SetAreDevToolsEnabled(false);
        let _ = settings.SetIsStatusBarEnabled(false);
        let _ = settings.SetIsWebMessageEnabled(false);
        let _ = settings.SetAreHostObjectsAllowed(false);

        // Escape closes: WebView2 hands the keys to the page, so it is taken here, before the page has it.
        let mut token = 0;
        controller
            .add_AcceleratorKeyPressed(
                &AcceleratorKeyPressedEventHandler::create(Box::new(move |_controller, args| {
                    if let Some(args) = args {
                        let mut kind = COREWEBVIEW2_KEY_EVENT_KIND::default();
                        let mut key = 0u32;
                        args.KeyEventKind(&mut kind)?;
                        args.VirtualKey(&mut key)?;
                        if key == 0x1B && (kind == COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN || kind == COREWEBVIEW2_KEY_EVENT_KIND_KEY_UP) {
                            args.SetHandled(true)?;
                            if kind == COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN {
                                let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                            }
                        }
                    }
                    Ok(())
                })),
                &mut token,
            )
            .map_err(|e| e.to_string())?;

        // The one navigation is the page itself; every other one, and any new window, is refused.
        let first = std::rc::Rc::new(std::cell::Cell::new(true));
        let mut nav_token = 0;
        webview
            .add_NavigationStarting(
                &NavigationStartingEventHandler::create(Box::new(move |_webview, args| {
                    if let Some(args) = args {
                        if !first.replace(false) {
                            scanmaster_core::logging::log_warn("EquationWeb", "a further navigation was refused");
                            args.SetCancel(true)?;
                        }
                    }
                    Ok(())
                })),
                &mut nav_token,
            )
            .map_err(|e| e.to_string())?;
        let mut window_token = 0;
        webview
            .add_NewWindowRequested(
                &NewWindowRequestedEventHandler::create(Box::new(|_webview, args| {
                    if let Some(args) = args {
                        scanmaster_core::logging::log_warn("EquationWeb", "the page asked for a new window: refused");
                        args.SetHandled(true)?;
                    }
                    Ok(())
                })),
                &mut window_token,
            )
            .map_err(|e| e.to_string())?;
        // Nothing is downloaded and no permission is given (a page with no scripts asks for none; this is for certain).
        let mut download_token = 0;
        if let Ok(w4) = windows::core::Interface::cast::<ICoreWebView2_4>(&webview) {
            let _ = w4.add_DownloadStarting(
                &webview2_com::DownloadStartingEventHandler::create(Box::new(|_webview, args| {
                    if let Some(args) = args {
                        args.SetCancel(true)?;
                    }
                    Ok(())
                })),
                &mut download_token,
            );
        }
        // When the page is there, the focus goes into it, so the virtual cursor is on the page.
        let focus_controller = controller.clone();
        let mut done_token = 0;
        webview
            .add_NavigationCompleted(
                &NavigationCompletedEventHandler::create(Box::new(move |_webview, _args| {
                    focus_controller.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC)?;
                    Ok(())
                })),
                &mut done_token,
            )
            .map_err(|e| e.to_string())?;

        let html_wide = framework::to_wide(html);
        webview.NavigateToString(PCWSTR(html_wide.as_ptr())).map_err(|e| e.to_string())?;
        CONTROLLER.with(|c| *c.borrow_mut() = Some(controller.clone()));
        if !HIDDEN_FOR_TEST.load(Ordering::SeqCst) {
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetForegroundWindow(hwnd);
        }

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            // Escape closes, wherever in the window the focus is (the page's own window gets the key first): taken here
            // from the queue before the page can use it. (The accelerator event above is the same, for keys the
            // browser reports to the host that never reach this queue.)
            if (msg.message == WM_KEYDOWN || msg.message == WM_SYSKEYDOWN) && msg.wParam.0 == 0x1B {
                let _ = DestroyWindow(hwnd);
                continue;
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        CONTROLLER.with(|c| *c.borrow_mut() = None);
        let _ = controller.Close();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plain_equation_is_kept() {
        let m = "<math xmlns=\"http://www.w3.org/1998/Math/MathML\"><mfrac><mn>1</mn><mi>x</mi></mfrac></math>";
        assert_eq!(sanitize_mathml(m).unwrap(), "<math><mfrac><mn>1</mn><mi>x</mi></mfrac></math>");
    }

    #[test]
    fn scripts_handlers_and_foreign_elements_are_dropped() {
        let m = "<math><mi onclick=\"alert(1)\" mathvariant=\"bold\">x</mi><script>alert(2)</script><img src=\"x\" onerror=\"alert(3)\"/><mo>+</mo><mi href=\"javascript:x\">y</mi></math>";
        let s = sanitize_mathml(m).unwrap();
        assert!(!s.contains("script") && !s.contains("alert") && !s.contains("img") && !s.contains("onclick") && !s.contains("href"), "{s}");
        assert_eq!(s, "<math><mi mathvariant=\"bold\">x</mi><mo>+</mo><mi>y</mi></math>");
    }

    #[test]
    fn text_is_escaped_and_entities_decoded_once() {
        let s = sanitize_mathml("<math><mo>&lt;</mo><mtext>&lt;script&gt;alert(1)&lt;/script&gt;</mtext><mi>&#x3b1;</mi></math>").unwrap();
        assert_eq!(s, "<math><mo>&lt;</mo><mtext>&lt;script&gt;alert(1)&lt;/script&gt;</mtext><mi>\u{3b1}</mi></math>");
    }

    #[test]
    fn a_prefix_comments_and_unclosed_elements_are_handled() {
        let s = sanitize_mathml("<?xml version=\"1.0\"?><!-- c --><m:math><m:mrow><m:mi>a</m:mi><!--x--><m:mo>=</m:mo>").unwrap();
        assert_eq!(s, "<math><mrow><mi>a</mi><mo>=</mo></mrow></math>");
    }

    #[test]
    fn something_that_is_not_mathml_gives_nothing() {
        assert!(sanitize_mathml("<div><script>x</script></div>").is_none());
        assert!(sanitize_mathml("").is_none());
        assert!(sanitize_mathml("just text").is_none());
    }

    #[test]
    fn the_page_has_a_title_a_heading_the_math_and_no_script_or_network() {
        let html = page_html("<math><mi>x</mi></math>", "x <b>");
        assert!(html.contains("<title>Equation from ScanMaster</title>") && html.contains("<h1>Equation</h1>"));
        assert!(html.contains("<math display=\"block\"><mi>x</mi></math>"));
        assert!(html.contains("default-src 'none'"));
        assert!(html.contains("x &lt;b&gt;"), "the spoken form is escaped");
        assert!(!html.contains("<script"));
    }

    /// By hand (opens a window for a few seconds): shows an equation, lists what UI Automation sees in it (what a
    /// screen reader is given), posts Escape to the page and checks the window closes.
    /// `cargo test -p scanmaster-app --release equation_web_window_real -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn equation_web_window_real() {
        use windows::core::BOOL;
        use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED};
        use windows::Win32::UI::Accessibility::*;
        use windows::Win32::UI::WindowsAndMessaging::{EnumChildWindows, GetClassNameW, WM_KEYUP};
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        let owner = unsafe {
            CreateWindowExW(Default::default(), windows::core::w!("STATIC"), windows::core::w!("owner"), Default::default(), 0, 0, 10, 10, None, None, None, None).unwrap()
        };
        let mathml = "<math xmlns=\"http://www.w3.org/1998/Math/MathML\"><mrow><mi>x</mi><mo>=</mo><mfrac><mrow><mo>-</mo><mi>b</mi><mo>\u{b1}</mo><msqrt><mrow><msup><mi>b</mi><mn>2</mn></msup><mo>-</mo><mn>4</mn><mi>a</mi><mi>c</mi></mrow></msqrt></mrow><mrow><mn>2</mn><mi>a</mi></mrow></mfrac></mrow></math>";
        show_equation_web(owner, mathml);
        let start = std::time::Instant::now();
        while OPEN_WINDOW.load(Ordering::SeqCst) == 0 && start.elapsed().as_secs() < 20 {
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        let hwnd = HWND(OPEN_WINDOW.load(Ordering::SeqCst) as *mut _);
        assert!(!hwnd.0.is_null(), "the window opened");
        std::thread::sleep(std::time::Duration::from_secs(4)); // the page loads
        let automation: IUIAutomation = unsafe { CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).unwrap() };
        let root = unsafe { automation.ElementFromHandle(hwnd).unwrap() };
        let all = unsafe { automation.CreateTrueCondition().unwrap() };
        let mut seen = 0;
        for attempt in 0..5 {
            let found = unsafe { root.FindAll(TreeScope_Descendants, &all).unwrap() };
            seen = unsafe { found.Length().unwrap() };
            println!("attempt {attempt}: {seen} elements");
            if seen > 4 {
                for i in 0..seen.min(60) {
                    let e = unsafe { found.GetElement(i).unwrap() };
                    let name = unsafe { e.CurrentName().unwrap_or_default() };
                    let kind = unsafe { e.CurrentLocalizedControlType().unwrap_or_default() };
                    let ct = unsafe { e.CurrentControlType().unwrap_or_default() };
                    let aria = unsafe { e.CurrentAriaRole().unwrap_or_default() };
                    println!("  [{i}] type {} '{}' name '{}' aria '{}'", ct.0, kind, name, aria);
                }
                break;
            }
            std::thread::sleep(std::time::Duration::from_secs(1));
        }
        assert!(seen > 4, "UI Automation sees the page");
        // Escape into the page's own window.
        struct Found(Vec<HWND>);
        unsafe extern "system" fn each(child: HWND, lparam: LPARAM) -> BOOL {
            let found = &mut *(lparam.0 as *mut Found);
            let mut name = [0u16; 128];
            let n = GetClassNameW(child, &mut name) as usize;
            let class = String::from_utf16_lossy(&name[..n]);
            println!("child window class {class}");
            if class.starts_with("Chrome_") {
                found.0.push(child);
            }
            BOOL(1)
        }
        let mut found = Found(Vec::new());
        unsafe {
            let _ = EnumChildWindows(Some(hwnd), Some(each), LPARAM(&mut found as *mut Found as isize));
        }
        println!("render widget windows: {}", found.0.len());
        let focused = unsafe { automation.GetFocusedElement().ok().map(|e| (e.CurrentName().unwrap_or_default().to_string(), e.CurrentLocalizedControlType().unwrap_or_default().to_string())) };
        println!("focused element: {focused:?}");
        unsafe {
            for target in found.0.iter().copied().chain(std::iter::once(hwnd)) {
                let _ = PostMessageW(Some(target), WM_KEYDOWN, WPARAM(0x1B), LPARAM(0x0001_0001));
                let _ = PostMessageW(Some(target), WM_KEYUP, WPARAM(0x1B), LPARAM(0xC001_0001u32 as isize));
            }
        }
        let start = std::time::Instant::now();
        while OPEN_WINDOW.load(Ordering::SeqCst) != 0 && start.elapsed().as_secs() < 8 {
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        let closed = OPEN_WINDOW.load(Ordering::SeqCst) == 0;
        if !closed {
            unsafe { let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)); }
            std::thread::sleep(std::time::Duration::from_secs(1));
        }
        assert!(closed, "Escape inside the page closed the window");
    }

    /// By hand: asks for the window hundreds of times, from several threads, while it is starting, open, closing and
    /// closed, and checks there is never more than one window and never more than MAX_PER_MINUTE in a minute. Nothing is
    /// shown and no focus is taken. A watchdog ends the whole process after 120 s whatever happens.
    /// `cargo test -p scanmaster-app --release equation_web_cannot_run_away -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn equation_web_cannot_run_away() {
        use std::sync::atomic::AtomicUsize;
        use windows::core::BOOL;
        use windows::Win32::System::Threading::GetCurrentProcessId;
        use windows::Win32::UI::WindowsAndMessaging::{EnumWindows, GetClassNameW, GetWindowThreadProcessId};
        std::thread::spawn(|| {
            std::thread::sleep(std::time::Duration::from_secs(120));
            eprintln!("WATCHDOG: the test ran too long; ending the process");
            std::process::exit(99);
        });
        HIDDEN_FOR_TEST.store(true, Ordering::SeqCst);
        let owner = unsafe {
            CreateWindowExW(Default::default(), windows::core::w!("STATIC"), windows::core::w!("owner"), Default::default(), 0, 0, 10, 10, None, None, None, None).unwrap()
        };
        let owner_raw = owner.0 as isize;
        let mathml = "<math><mi>x</mi><mo>=</mo><mn>1</mn></math>";
        fn windows_now() -> usize {
            static COUNT: AtomicUsize = AtomicUsize::new(0);
            COUNT.store(0, Ordering::SeqCst);
            unsafe extern "system" fn each(hwnd: HWND, _: LPARAM) -> BOOL {
                let mut name = [0u16; 64];
                let n = GetClassNameW(hwnd, &mut name) as usize;
                let mut pid = 0u32;
                GetWindowThreadProcessId(hwnd, Some(&mut pid));
                if String::from_utf16_lossy(&name[..n]) == WINDOW_CLASS_NAME && pid == GetCurrentProcessId() {
                    COUNT.fetch_add(1, Ordering::SeqCst);
                }
                BOOL(1)
            }
            unsafe {
                let _ = windows::Win32::UI::WindowsAndMessaging::EnumWindows(Some(each), LPARAM(0));
            }
            COUNT.load(Ordering::SeqCst)
        }
        let _ = EnumWindows; // (named above through the full path)
        let burst = |n: usize, threads: usize| {
            let handles: Vec<_> = (0..threads)
                .map(|_| {
                    let ml = mathml.to_string();
                    std::thread::spawn(move || {
                        for _ in 0..n / threads {
                            show_equation_web(HWND(owner_raw as *mut _), &ml);
                        }
                    })
                })
                .collect();
            for h in handles {
                h.join().unwrap();
            }
        };
        // 1. 500 requests at once while the first window starts.
        burst(500, 5);
        assert_eq!(STARTED.load(Ordering::SeqCst), 1, "one window for the whole burst");
        let start = std::time::Instant::now();
        while OPEN_WINDOW.load(Ordering::SeqCst) == 0 && start.elapsed().as_secs() < 20 {
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        // 2. 300 more while it is open (and loading).
        burst(300, 3);
        std::thread::sleep(std::time::Duration::from_secs(3));
        burst(300, 3);
        println!("windows of the program: {}, started {}, busy {}, open {}", windows_now(), STARTED.load(Ordering::SeqCst), BUSY.load(Ordering::SeqCst), OPEN_WINDOW.load(Ordering::SeqCst));
        assert!(windows_now() <= 1, "windows {}", windows_now());
        assert_eq!(STARTED.load(Ordering::SeqCst), 1, "started after the open phase");
        // 3. closed, then asked again at once: too soon, nothing starts.
        let hwnd = HWND(OPEN_WINDOW.load(Ordering::SeqCst) as *mut _);
        assert!(!hwnd.0.is_null(), "no open window to close (BUSY {})", BUSY.load(Ordering::SeqCst));
        unsafe { let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)); }
        let start = std::time::Instant::now();
        while BUSY.load(Ordering::SeqCst) && start.elapsed().as_secs() < 30 {
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        println!("after close: busy {} windows {}", BUSY.load(Ordering::SeqCst), windows_now());
        assert!(!BUSY.load(Ordering::SeqCst), "the thread ended after the window was closed");
        assert_eq!(windows_now(), 0, "no window left");
        burst(200, 2);
        println!("after the second burst: started {}", STARTED.load(Ordering::SeqCst));
        assert_eq!(STARTED.load(Ordering::SeqCst), 1, "asked again at once: refused as too soon");
        // 4. Open and close again and again: at most MAX_PER_MINUTE.
        for round in 0..(MAX_PER_MINUTE + 4) {
            std::thread::sleep(MIN_GAP + std::time::Duration::from_millis(100));
            burst(40, 2);
            let start = std::time::Instant::now();
            while OPEN_WINDOW.load(Ordering::SeqCst) == 0 && BUSY.load(Ordering::SeqCst) && start.elapsed().as_secs() < 20 {
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            let open = OPEN_WINDOW.load(Ordering::SeqCst);
            if open != 0 {
                unsafe { let _ = PostMessageW(Some(HWND(open as *mut _)), WM_CLOSE, WPARAM(0), LPARAM(0)); }
            }
            let start = std::time::Instant::now();
            while BUSY.load(Ordering::SeqCst) && start.elapsed().as_secs() < 30 {
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            println!("round {round}: started so far {}", STARTED.load(Ordering::SeqCst));
            assert!(windows_now() <= 1);
        }
        assert_eq!(STARTED.load(Ordering::SeqCst), MAX_PER_MINUTE, "no more than the cap in a minute");
    }

    /// By hand: how long `show_equation_web` keeps the thread that calls it (the program's window thread) from pumping
    /// messages, cold (first use in this process). A screen reader that asks that thread something waits that long.
    /// `cargo test -p scanmaster-app --release equation_web_call_time -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn equation_web_call_time() {
        std::thread::spawn(|| {
            std::thread::sleep(std::time::Duration::from_secs(90));
            std::process::exit(99);
        });
        HIDDEN_FOR_TEST.store(true, Ordering::SeqCst);
        let owner = unsafe {
            CreateWindowExW(Default::default(), windows::core::w!("STATIC"), windows::core::w!("owner"), Default::default(), 0, 0, 10, 10, None, None, None, None).unwrap()
        };
        let mathml = "<math><mfrac><mn>1</mn><mi>x</mi></mfrac></math>";
        let t = std::time::Instant::now();
        let ok = runtime_available();
        println!("runtime_available: {} ms ({ok})", t.elapsed().as_millis());
        let t = std::time::Instant::now();
        let spoken = crate::math_speech::speak_or(mathml, "");
        println!("speak_or (cold): {} ms ({spoken})", t.elapsed().as_millis());
        let t = std::time::Instant::now();
        let folder = profile_folder();
        println!("profile_folder: {} ms", t.elapsed().as_millis());
        let _ = folder;
        let t = std::time::Instant::now();
        show_equation_web(owner, mathml);
        println!("show_equation_web call (MathCAT warm): {} ms", t.elapsed().as_millis());
        std::thread::sleep(std::time::Duration::from_secs(3));
        let open = OPEN_WINDOW.load(Ordering::SeqCst);
        if open != 0 {
            unsafe { let _ = PostMessageW(Some(HWND(open as *mut _)), WM_CLOSE, WPARAM(0), LPARAM(0)); }
        }
        std::thread::sleep(std::time::Duration::from_secs(2));
    }

    /// By hand (hidden, takes no focus): while the window starts and loads, asks it every 10 ms whether its thread answers
    /// (a message sent to it, as a screen reader's calls are) and how long a UI Automation query takes, and reports the
    /// longest waits. A thread that stops answering for a while is what makes a screen reader seem frozen.
    /// `cargo test -p scanmaster-app --release equation_web_thread_answers -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn equation_web_thread_answers() {
        use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED};
        use windows::Win32::UI::Accessibility::*;
        use windows::Win32::UI::WindowsAndMessaging::{SendMessageTimeoutW, SMTO_ABORTIFHUNG, WM_NULL};
        std::thread::spawn(|| {
            std::thread::sleep(std::time::Duration::from_secs(90));
            std::process::exit(99);
        });
        HIDDEN_FOR_TEST.store(true, Ordering::SeqCst);
        let owner = unsafe {
            CreateWindowExW(Default::default(), windows::core::w!("STATIC"), windows::core::w!("owner"), Default::default(), 0, 0, 10, 10, None, None, None, None).unwrap()
        };
        let owner_raw = owner.0 as isize;
        let sampler = std::thread::spawn(move || {
            unsafe { let _ = CoInitializeEx(None, COINIT_MULTITHREADED); }
            let automation: IUIAutomation = unsafe { CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).unwrap() };
            let (mut worst_msg, mut worst_uia, mut samples, mut elements) = (0u128, 0u128, 0u32, 0i32);
            let begin = std::time::Instant::now();
            while begin.elapsed().as_secs() < 9 {
                let open = OPEN_WINDOW.load(Ordering::SeqCst);
                if open != 0 {
                    let hwnd = HWND(open as *mut _);
                    let t = std::time::Instant::now();
                    let mut r = 0usize;
                    let sent = unsafe { SendMessageTimeoutW(hwnd, WM_NULL, WPARAM(0), LPARAM(0), SMTO_ABORTIFHUNG, 3000, Some(&mut r)) };
                    let ms = t.elapsed().as_millis();
                    worst_msg = worst_msg.max(if sent.0 == 0 { 3000 } else { ms });
                    let t = std::time::Instant::now();
                    if let Ok(e) = unsafe { automation.ElementFromHandle(hwnd) } {
                        let _ = unsafe { e.CurrentName() };
                        if samples % 50 == 0 {
                            if let Ok(all) = unsafe { automation.CreateTrueCondition() } {
                                if let Ok(found) = unsafe { e.FindAll(TreeScope_Descendants, &all) } {
                                    elements = elements.max(unsafe { found.Length().unwrap_or(0) });
                                }
                            }
                        }
                    }
                    worst_uia = worst_uia.max(t.elapsed().as_millis());
                    samples += 1;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            println!("elements seen by UI Automation: {elements}");
            println!("samples {samples}: longest wait for a message to the window {worst_msg} ms, for a UI Automation query {worst_uia} ms");
            (worst_msg, worst_uia)
        });
        std::thread::sleep(std::time::Duration::from_millis(300));
        show_equation_web(HWND(owner_raw as *mut _), "<math><mfrac><mn>1</mn><mi>x</mi></mfrac></math>");
        let (msg, uia) = sampler.join().unwrap();
        let open = OPEN_WINDOW.load(Ordering::SeqCst);
        if open != 0 {
            unsafe { let _ = PostMessageW(Some(HWND(open as *mut _)), WM_CLOSE, WPARAM(0), LPARAM(0)); }
        }
        std::thread::sleep(std::time::Duration::from_secs(2));
        assert!(msg < 1000 && uia < 2000);
    }
}
