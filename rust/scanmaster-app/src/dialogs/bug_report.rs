//! Help > Report a Bug or Suggest a Feature: a form that becomes an issue on GitHub so it can be tracked.
//!
//! With a GitHub access token (the user's own, kept protected on this computer) Submit makes the issue and says
//! where it is; without one it opens GitHub's new-issue page in the browser with the report filled in, and
//! copies the report to the clipboard as well. What is added from the computer (system information, the end of
//! the log) is shown in a box first, and the log is off unless asked for.
//!
//! The report itself is in `crate::bug_report`.

use std::cell::Cell;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{COLOR_BTNFACE, GetSysColorBrush};
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetDlgItem, IsDialogMessageW, LoadCursorW, PostMessageW, RegisterClassW, SendMessageW, ShowWindow, CB_ADDSTRING,
    CB_GETCURSEL, CB_SETCURSEL, CW_USEDEFAULT, IDC_ARROW, MSG, SW_SHOW, WINDOW_STYLE, WM_CLOSE, WM_COMMAND, WM_KEYDOWN, WNDCLASSW, WS_CAPTION,
    WS_EX_CONTROLPARENT, WS_EX_DLGMODALFRAME, WS_POPUPWINDOW, WS_SYSMENU,
};

use super::framework;
use crate::bug_report::{self, Kind, Report};
use crate::job_mailbox::{JobGate, Mailbox};

pub(crate) const WINDOW_CLASS_NAME: &str = "ScanMasterBugReportDialogClass";
const WINDOW_TITLE: &str = "Report a Bug or Suggest a Feature";

const ID_TYPE_LABEL: i32 = 7701;
const ID_TYPE: i32 = 7702;
const ID_TITLE_LABEL: i32 = 7703;
const ID_TITLE: i32 = 7704;
const ID_WHAT_LABEL: i32 = 7705;
const ID_WHAT: i32 = 7706;
const ID_STEPS_LABEL: i32 = 7707;
const ID_STEPS: i32 = 7708;
const ID_EXPECTED_LABEL: i32 = 7709;
const ID_EXPECTED: i32 = 7710;
const ID_SYSTEM: i32 = 7711;
const ID_LOG: i32 = 7712;
const ID_DETAILS_LABEL: i32 = 7713;
const ID_DETAILS: i32 = 7714;
const ID_TOKEN_LABEL: i32 = 7715;
const ID_TOKEN: i32 = 7716;
const ID_REMEMBER: i32 = 7717;
const ID_STATUS: i32 = 7718;
const ID_SUBMIT: i32 = 7719;
const ID_COPY: i32 = 7720;
const ID_CANCEL: i32 = 2;

const WM_SENT: u32 = 0x80C8;

const TOKEN_KEY: &str = "prefs.github_token";

static JOB: JobGate = JobGate::new();
/// The result of making the issue directly: (job, address of the issue or the reason it failed, the token used).
static SENT: Mailbox<(u64, Result<String, String>, String)> = Mailbox::new();

thread_local! {
    static DIALOG: Cell<Option<HWND>> = const { Cell::new(None) };
    static OWNER: Cell<Option<HWND>> = const { Cell::new(None) };
    static SENDING: Cell<bool> = const { Cell::new(false) };
}

fn item(hwnd: HWND, id: i32) -> HWND {
    unsafe { GetDlgItem(Some(hwnd), id).unwrap_or_default() }
}

fn text(hwnd: HWND, id: i32) -> String {
    framework::get_control_text(item(hwnd, id))
}

fn set(hwnd: HWND, id: i32, t: &str) {
    framework::set_control_text(item(hwnd, id), t);
}

fn tell(hwnd: HWND, t: &str) {
    set(hwnd, ID_STATUS, t);
    crate::announce_for_screen_reader(t.to_string());
}

fn message(hwnd: HWND, t: &str) {
    set(hwnd, ID_STATUS, t);
    let _ = crate::show_message_box(hwnd, t, WINDOW_TITLE);
}

pub(crate) fn show_bug_report_dialog(owner: HWND) {
    OWNER.with(|c| c.set(Some(owner)));
    let hwnd = ensure_dialog();
    refresh_details(hwnd);
    framework::place_dialog(hwnd);
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
    }
    framework::focus_control(hwnd, ID_TITLE);
}

pub(crate) fn route_bug_report_is_dialog_message(msg: &MSG) -> bool {
    DIALOG.with(|c| c.get().map(|h| unsafe { IsDialogMessageW(h, msg).as_bool() }).unwrap_or(false))
}

fn kind_of(hwnd: HWND) -> Kind {
    let i = unsafe { SendMessageW(item(hwnd, ID_TYPE), CB_GETCURSEL, None, None).0 }.max(0) as usize;
    Kind::ALL.get(i).copied().unwrap_or(Kind::Bug)
}

/// Words for the three text boxes, which mean something different for each kind of report.
fn relabel(hwnd: HWND) {
    let (what, steps, expected) = match kind_of(hwnd) {
        Kind::Bug => ("&What happened:", "Steps to &reproduce (one per line):", "What you &expected:"),
        Kind::Feature => ("&What would you like:", "&Why it would help:", "Anything &else:"),
        Kind::Question => ("&Your question:", "What you have &tried:", "Anything &else:"),
    };
    set(hwnd, ID_WHAT_LABEL, what);
    set(hwnd, ID_STEPS_LABEL, steps);
    set(hwnd, ID_EXPECTED_LABEL, expected);
}

fn registry_text(key: &str, name: &str) -> String {
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ};
    let key_w = framework::to_wide(key);
    let name_w = framework::to_wide(name);
    let mut buf = [0u16; 256];
    let mut size = (buf.len() * 2) as u32;
    let ok = unsafe {
        RegGetValueW(HKEY_LOCAL_MACHINE, PCWSTR(key_w.as_ptr()), PCWSTR(name_w.as_ptr()), RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr() as *mut _), Some(&mut size))
    };
    if ok.0 != 0 {
        return String::new();
    }
    let len = (size as usize / 2).saturating_sub(1).min(buf.len());
    String::from_utf16_lossy(&buf[..len])
}

/// Which screen reader is running, as far as can be told.
fn screen_readers() -> String {
    use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, SystemParametersInfoW, SPI_GETSCREENREADER, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS};
    let mut found: Vec<&str> = Vec::new();
    unsafe {
        let nvda_class = framework::to_wide("wxWindowClassNR");
        let nvda_title = framework::to_wide("NVDA");
        if FindWindowW(PCWSTR(nvda_class.as_ptr()), PCWSTR(nvda_title.as_ptr())).is_ok() {
            found.push("NVDA");
        }
        let jaws_class = framework::to_wide("JFWUI2");
        if FindWindowW(PCWSTR(jaws_class.as_ptr()), PCWSTR::null()).is_ok() {
            found.push("JAWS");
        }
        let mut flag = windows::core::BOOL(0);
        let _ = SystemParametersInfoW(SPI_GETSCREENREADER, 0, Some(&mut flag as *mut _ as *mut _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0));
        if found.is_empty() {
            return if flag.as_bool() { "a screen reader is running (Windows reports one)".to_string() } else { "none detected".to_string() };
        }
    }
    found.join(", ")
}

/// The facts about this computer and ScanMaster that help to find a fault.
fn system_information() -> String {
    let db = crate::preferences_db_for_dialogs();
    let setting = |k: &str| db.as_ref().and_then(|d| d.get_setting(k)).unwrap_or_default();
    let windows_name = {
        let product = registry_text(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion", "ProductName");
        let display = registry_text(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion", "DisplayVersion");
        let build = registry_text(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion", "CurrentBuild");
        // Windows 11 still says "Windows 10" in this value; its build numbers start at 22000.
        let product = if build.parse::<u32>().is_ok_and(|b| b >= 22000) { product.replace("Windows 10", "Windows 11") } else { product };
        format!("{product} {display} (build {build})").replace("  ", " ")
    };
    let paths = crate::app_paths_for_dialogs().ok();
    let kind = match &paths {
        Some(p) if p.is_portable => "portable copy",
        Some(_) => "installed",
        None => "unknown",
    };
    let engine = setting("prefs.speech_engine");
    let voice = setting("prefs.speech_voice");
    [
        format!("- ScanMaster {} ({kind})", env!("CARGO_PKG_VERSION")),
        format!("- Windows: {windows_name}"),
        format!("- Screen reader: {}", screen_readers()),
        format!("- Speech engine: {}{}", if engine.is_empty() { "default" } else { &engine }, if voice.is_empty() { String::new() } else { format!(", voice {voice}") }),
        format!("- Update channel: {}", match setting("update.channel").as_str() { "" => "stable".to_string(), c => c.to_string() }),
    ]
    .join("\n")
}

fn log_text() -> String {
    let Some(path) = crate::app_paths_for_dialogs().ok().map(|p| p.log_file_path()) else { return String::new() };
    let raw = std::fs::read(&path).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
    bug_report::log_tail(&raw, 40)
}

/// Shows what will be added from this computer.
fn refresh_details(hwnd: HWND) {
    let mut shown = String::new();
    if framework::is_checked(item(hwnd, ID_SYSTEM)) {
        shown.push_str("System information:\r\n");
        shown.push_str(&system_information().replace('\n', "\r\n"));
    }
    if framework::is_checked(item(hwnd, ID_LOG)) {
        if !shown.is_empty() {
            shown.push_str("\r\n\r\n");
        }
        shown.push_str("End of the log:\r\n");
        shown.push_str(&log_text().replace('\n', "\r\n"));
    }
    if shown.is_empty() {
        shown = "Nothing from this computer will be added.".to_string();
    }
    set(hwnd, ID_DETAILS, &shown);
}

fn current_report(hwnd: HWND) -> Report {
    Report {
        kind: kind_of(hwnd),
        title: text(hwnd, ID_TITLE),
        what: text(hwnd, ID_WHAT),
        steps: text(hwnd, ID_STEPS),
        expected: text(hwnd, ID_EXPECTED),
        system: if framework::is_checked(item(hwnd, ID_SYSTEM)) { system_information() } else { String::new() },
        log: if framework::is_checked(item(hwnd, ID_LOG)) { log_text() } else { String::new() },
    }
    .normalised()
}

impl Report {
    /// Line breaks as the boxes give them (CR LF) become plain ones.
    fn normalised(mut self) -> Self {
        for field in [&mut self.what, &mut self.steps, &mut self.expected] {
            *field = field.replace("\r\n", "\n");
        }
        self
    }
}

/// What is wrong with the form, if anything.
fn problem(report: &Report) -> Option<&'static str> {
    if report.title.trim().is_empty() {
        return Some("Give the report a short summary: it becomes the title of the issue.");
    }
    if report.what.trim().is_empty() {
        return Some("Say what happened (or what you would like, or your question) in the first box.");
    }
    None
}

fn ensure_dialog() -> HWND {
    if let Some(h) = DIALOG.with(Cell::get) {
        return h;
    }
    let instance = framework::module_handle();
    let class = framework::to_wide(WINDOW_CLASS_NAME);
    unsafe {
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: instance.into(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            hbrBackground: windows::Win32::Graphics::Gdi::HBRUSH(GetSysColorBrush(COLOR_BTNFACE).0),
            lpszClassName: PCWSTR(class.as_ptr()),
            ..Default::default()
        };
        let _ = RegisterClassW(&wc);
    }
    let title = framework::to_wide(WINDOW_TITLE);
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_DLGMODALFRAME | WS_EX_CONTROLPARENT,
            PCWSTR(class.as_ptr()),
            PCWSTR(title.as_ptr()),
            WS_CAPTION | WS_SYSMENU | WS_POPUPWINDOW | WINDOW_STYLE(0),
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            640,
            640,
            OWNER.with(Cell::get),
            None,
            Some(instance),
            None,
        )
        .expect("CreateWindowExW(bug report) failed")
    };
    let static_class = framework::to_wide("STATIC");
    let button_class = framework::to_wide("BUTTON");
    let combo_class = framework::to_wide("COMBOBOX");
    let edit_class = framework::to_wide("EDIT");
    let tab = windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0;
    let combo_style = tab | 0x0003 | 0x0020_0000; // CBS_DROPDOWNLIST | WS_VSCROLL
    let multiline = framework::MULTILINE_STYLE;

    // Each box straight after its label (a screen reader names it from that); creation order is tab order.
    framework::control(hwnd, instance, &static_class, "&Type of report:", 0, 12, 14, 110, 18, ID_TYPE_LABEL);
    framework::control(hwnd, instance, &combo_class, "", combo_style, 130, 10, 480, 100, ID_TYPE);
    framework::control(hwnd, instance, &static_class, "&Short summary (the title of the issue):", 0, 12, 46, 320, 18, ID_TITLE_LABEL);
    framework::control(hwnd, instance, &edit_class, "", framework::EDIT_STYLE, 12, 64, 598, 22, ID_TITLE);
    framework::control(hwnd, instance, &static_class, "&What happened:", 0, 12, 94, 400, 18, ID_WHAT_LABEL);
    let what = framework::control(hwnd, instance, &edit_class, "", multiline, 12, 112, 598, 66, ID_WHAT);
    framework::control(hwnd, instance, &static_class, "Steps to &reproduce (one per line):", 0, 12, 184, 400, 18, ID_STEPS_LABEL);
    let steps = framework::control(hwnd, instance, &edit_class, "", multiline, 12, 202, 598, 58, ID_STEPS);
    framework::control(hwnd, instance, &static_class, "What you &expected:", 0, 12, 266, 400, 18, ID_EXPECTED_LABEL);
    let expected = framework::control(hwnd, instance, &edit_class, "", multiline, 12, 284, 598, 44, ID_EXPECTED);
    for b in [what, steps, expected] {
        framework::disable_tab_capture(b);
    }
    framework::control(hwnd, instance, &button_class, "Include &system information (version, Windows, screen reader, speech)", framework::CHECKBOX_STYLE, 12, 336, 598, 20, ID_SYSTEM);
    framework::control(hwnd, instance, &button_class, "Include the end of the &log (your user name is hidden)", framework::CHECKBOX_STYLE, 12, 358, 598, 20, ID_LOG);
    framework::set_checked(item(hwnd, ID_SYSTEM), true);
    framework::control(hwnd, instance, &static_class, "&Details that will be added from this computer:", 0, 12, 384, 400, 18, ID_DETAILS_LABEL);
    framework::control(hwnd, instance, &edit_class, "", framework::MULTILINE_READONLY_STYLE | tab, 12, 402, 598, 66, ID_DETAILS);
    framework::control(hwnd, instance, &static_class, "GitHub access &token (optional):", 0, 12, 478, 200, 18, ID_TOKEN_LABEL);
    framework::control(hwnd, instance, &edit_class, "", framework::EDIT_STYLE | 0x0020 /* ES_PASSWORD */, 214, 474, 220, 22, ID_TOKEN);
    framework::control(hwnd, instance, &button_class, "&Remember it on this computer", framework::CHECKBOX_STYLE, 442, 476, 170, 20, ID_REMEMBER);
    framework::control(hwnd, instance, &static_class, "", 0, 12, 504, 598, 52, ID_STATUS);
    framework::control(hwnd, instance, &button_class, "S&ubmit to GitHub", framework::DEFAULT_PUSHBUTTON_STYLE, 12, 566, 150, 26, ID_SUBMIT);
    framework::control(hwnd, instance, &button_class, "Copy to &clipboard", framework::PUSHBUTTON_STYLE, 170, 566, 150, 26, ID_COPY);
    framework::control(hwnd, instance, &button_class, "Cancel", framework::PUSHBUTTON_STYLE, 510, 566, 100, 26, ID_CANCEL);

    let combo = item(hwnd, ID_TYPE);
    for k in Kind::ALL {
        let w = framework::to_wide(k.label());
        unsafe {
            SendMessageW(combo, CB_ADDSTRING, Some(WPARAM(0)), Some(LPARAM(w.as_ptr() as isize)));
        }
    }
    unsafe {
        SendMessageW(combo, CB_SETCURSEL, Some(WPARAM(0)), None);
    }
    framework::set_checked(item(hwnd, ID_REMEMBER), true);
    set(
        hwnd,
        ID_STATUS,
        "Without a token, Submit opens GitHub in your browser with the report filled in (sign in to GitHub there and press Submit new issue). With a token it makes the issue for you.",
    );
    DIALOG.with(|c| c.set(Some(hwnd)));
    hwnd
}

fn saved_token() -> String {
    crate::preferences_db_for_dialogs().and_then(|db| db.get_setting(TOKEN_KEY)).unwrap_or_default()
}

fn submit(hwnd: HWND) {
    if SENDING.with(Cell::get) {
        return;
    }
    let report = current_report(hwnd);
    if let Some(p) = problem(&report) {
        message(hwnd, p);
        framework::focus_control(hwnd, if report.title.trim().is_empty() { ID_TITLE } else { ID_WHAT });
        return;
    }
    let typed = text(hwnd, ID_TOKEN).trim().to_string();
    let token = if typed.is_empty() { saved_token() } else { typed };
    if token.trim().is_empty() {
        // Through the browser: the whole report on the clipboard too, in case the address had to be cut.
        let (url, cut) = bug_report::browser_url(&report);
        let full = format!("{}\n\n{}", report.issue_title(), report.body());
        let _ = crate::set_clipboard_text(hwnd, &full);
        crate::hyperlinks::open(&url);
        let mut said = String::from("Your browser has opened GitHub with the report filled in. Sign in to GitHub if it asks, check it, and press Submit new issue.");
        if cut {
            said.push_str(" The report was too long for the address, so part was left out; the whole report is on the clipboard to paste.");
        } else {
            said.push_str(" A copy is on the clipboard too.");
        }
        tell(hwnd, &said);
        return;
    }
    SENDING.with(|s| s.set(true));
    framework::set_enabled(hwnd, ID_SUBMIT, false);
    tell(hwnd, "Sending the report to GitHub…");
    let job = JOB.begin();
    let raw = hwnd.0 as usize;
    std::thread::spawn(move || {
        let result = bug_report::create_issue(&token, &report);
        SENT.post((job, result, token));
        unsafe {
            let _ = PostMessageW(Some(HWND(raw as *mut _)), WM_SENT, WPARAM(0), LPARAM(0));
        }
    });
}

fn on_sent(hwnd: HWND) {
    SENDING.with(|s| s.set(false));
    framework::set_enabled(hwnd, ID_SUBMIT, true);
    while let Some((job, result, token)) = SENT.take() {
        if !JOB.is_current(job) {
            continue;
        }
        match result {
            Err(e) => message(hwnd, &format!("{e}\r\n\r\nThe report is still here. Correct the token, or clear the token box and press Submit to finish in your browser instead.")),
            Ok(url) => {
                // A token that worked is kept if asked: it is not kept before it is known to be good.
                if framework::is_checked(item(hwnd, ID_REMEMBER)) && !text(hwnd, ID_TOKEN).trim().is_empty() {
                    if let Some(db) = crate::preferences_db_for_dialogs() {
                        let _ = db.set_setting(TOKEN_KEY, &token);
                    }
                }
                let _ = crate::set_clipboard_text(hwnd, &url);
                clear_form(hwnd);
                tell(hwnd, &format!("The issue was made: {url} (its address is on the clipboard; opening it in your browser)."));
                crate::hyperlinks::open(&url);
            }
        }
    }
}

fn clear_form(hwnd: HWND) {
    for id in [ID_TITLE, ID_WHAT, ID_STEPS, ID_EXPECTED, ID_TOKEN] {
        set(hwnd, id, "");
    }
}

fn copy_report(hwnd: HWND) {
    let report = current_report(hwnd);
    if let Some(p) = problem(&report) {
        message(hwnd, p);
        return;
    }
    let full = format!("{}\n\n{}", report.issue_title(), report.body());
    match crate::set_clipboard_text(hwnd, &full) {
        Ok(()) => tell(hwnd, "The report is on the clipboard."),
        Err(e) => message(hwnd, &format!("Could not copy: {e}")),
    }
}

fn close(hwnd: HWND) {
    set(hwnd, ID_TOKEN, "");
    framework::hide_dialog(hwnd);
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_CLOSE => {
            close(hwnd);
            LRESULT(0)
        }
        WM_KEYDOWN if wparam.0 as u16 == VK_ESCAPE.0 => {
            close(hwnd);
            LRESULT(0)
        }
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as i32;
            let notify = ((wparam.0 >> 16) & 0xFFFF) as u32;
            match id {
                ID_SUBMIT => submit(hwnd),
                ID_COPY => copy_report(hwnd),
                ID_CANCEL => close(hwnd),
                ID_TYPE if notify == 1 => relabel(hwnd),
                ID_SYSTEM | ID_LOG => refresh_details(hwnd),
                _ => {}
            }
            LRESULT(0)
        }
        WM_SENT => {
            on_sent(hwnd);
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report(title: &str, what: &str) -> Report {
        Report { kind: Kind::Bug, title: title.into(), what: what.into(), steps: String::new(), expected: String::new(), system: String::new(), log: String::new() }
    }

    #[test]
    fn a_report_needs_a_title_and_a_description() {
        assert!(problem(&report("", "x")).unwrap().contains("short summary"));
        assert!(problem(&report("t", "  ")).unwrap().contains("first box"));
        assert!(problem(&report("t", "x")).is_none());
    }

    #[test]
    fn line_breaks_from_the_boxes_become_plain_ones() {
        let mut r = report("t", "a\r\nb");
        r.steps = "1\r\n2".into();
        let n = r.normalised();
        assert_eq!((n.what.as_str(), n.steps.as_str()), ("a\nb", "1\n2"));
    }

    #[test]
    fn the_control_ids_are_all_different() {
        let ids = [
            ID_TYPE_LABEL, ID_TYPE, ID_TITLE_LABEL, ID_TITLE, ID_WHAT_LABEL, ID_WHAT, ID_STEPS_LABEL, ID_STEPS, ID_EXPECTED_LABEL, ID_EXPECTED, ID_SYSTEM, ID_LOG,
            ID_DETAILS_LABEL, ID_DETAILS, ID_TOKEN_LABEL, ID_TOKEN, ID_REMEMBER, ID_STATUS, ID_SUBMIT, ID_COPY, ID_CANCEL,
        ];
        let mut s = ids.to_vec();
        s.sort();
        s.dedup();
        assert_eq!(s.len(), ids.len());
    }
}
