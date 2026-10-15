//! Update dialog - real port of `UpdateDialog.xaml.cs`.
//!
//! Real gaps fixed: `Help > Check for Updates` used to be a sequence of
//! blocking `MessageBoxW` calls with no way to remind-later or ignore a
//! specific version (persisted, matching C#'s `update.ignored_version`/
//! `update.last_check_utc` preference keys), no rendered release notes
//! (raw JSON `notes` string dumped straight into a message box), and no
//! progress bar during download/install (the existing
//! `update_installer::run`'s real `progress: &mut impl FnMut(f64)`
//! callback was passed a no-op closure). This dialog shows the version
//! comparison, a lightly-rendered notes body (bullets/headers turned into
//! readable plain text, matching this codebase's established
//! `help.rs::strip_html`-style approach rather than real rich text), three
//! real choices (Update Now / Remind Me Later / Ignore This Version), and
//! a real progress bar during the actual download.

use std::cell::{Cell, RefCell};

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
use crate::update_checker::UpdateInfo;

pub(crate) const WINDOW_CLASS_NAME: &str = "ScanMasterUpdateDialogClass";
pub(crate) const WINDOW_TITLE: &str = "Update Available";

pub(crate) const UPD_ID_VERSIONS: i32 = 6301;
pub(crate) const UPD_ID_NOTES: i32 = 6302;
pub(crate) const UPD_ID_UPDATE_NOW: i32 = 6303;
pub(crate) const UPD_ID_REMIND_LATER: i32 = 6304;
pub(crate) const UPD_ID_IGNORE: i32 = 6305;
pub(crate) const UPD_ID_PROGRESS_BAR: i32 = 6306;
pub(crate) const UPD_ID_STATUS: i32 = 6307;
pub(crate) const UPD_ID_CHAN_STABLE: i32 = 6308;
pub(crate) const UPD_ID_CHAN_CANDIDATE: i32 = 6309;
pub(crate) const UPD_ID_CHAN_BETA: i32 = 6310;
pub(crate) const UPD_ID_OK_BTN: i32 = 1;
pub(crate) const UPD_ID_CLOSE_BTN: i32 = 2;

pub(crate) const LAST_CHECK_KEY: &str = "update.last_check_utc";
pub(crate) const IGNORED_KEY: &str = "update.ignored_version";
pub(crate) const CHANNEL_KEY: &str = "update.channel";

const UPD_WM_PROGRESS: u32 = 0x8016;
const UPD_WM_FINISHED: u32 = 0x8017;

enum InstallOutcome {
    Success,
    Failed(String),
}

thread_local! {
    static DIALOG: RefCell<Option<HWND>> = const { RefCell::new(None) };
    static OWNER_HWND: RefCell<Option<HWND>> = const { RefCell::new(None) };
    static CURRENT_INFO: RefCell<Option<UpdateInfo>> = const { RefCell::new(None) };
    static INSTALL_RUNNING: Cell<bool> = const { Cell::new(false) };
}

static PENDING_PROGRESS: std::sync::Mutex<Option<f64>> = std::sync::Mutex::new(None);
static PENDING_FINISH: std::sync::Mutex<Option<InstallOutcome>> = std::sync::Mutex::new(None);

/// Persists the "last checked" timestamp, matching C#'s `MarkChecked` -
/// resets the 24h auto-check throttle window for when a background
/// silent check exists.
pub(crate) fn mark_checked() {
    if let Some(db) = crate::preferences_db_for_dialogs() {
        let now = chrono::Utc::now().to_rfc3339();
        let _ = db.set_setting(LAST_CHECK_KEY, &now);
    }
}

/// The update channel the user chose; before they choose, a beta build stays on betas and any
/// other build on stable releases.
pub(crate) fn update_channel() -> crate::update_checker::Channel {
    use crate::update_checker::Channel;
    crate::preferences_db_for_dialogs()
        .and_then(|db| db.get_setting(CHANNEL_KEY))
        .and_then(|v| Channel::from_setting(&v))
        .unwrap_or(if env!("CARGO_PKG_VERSION").contains('-') { Channel::Beta } else { Channel::Stable })
}

fn set_update_channel(channel: crate::update_checker::Channel) {
    if let Some(db) = crate::preferences_db_for_dialogs() {
        let _ = db.set_setting(CHANNEL_KEY, channel.as_setting());
    }
}

fn show_channel(hwnd: HWND) {
    use crate::update_checker::Channel;
    let chosen = update_channel();
    set_checked(hwnd, UPD_ID_CHAN_STABLE, chosen == Channel::Stable);
    set_checked(hwnd, UPD_ID_CHAN_CANDIDATE, chosen == Channel::Candidate);
    set_checked(hwnd, UPD_ID_CHAN_BETA, chosen == Channel::Beta);
}

/// Persists the ignored version tag, matching C#'s `IgnoreVersion`.
fn ignore_version(tag: &str) {
    if let Some(db) = crate::preferences_db_for_dialogs() {
        let _ = db.set_setting(IGNORED_KEY, tag);
    }
}

/// Reads the ignored version tag, matching C#'s `GetIgnored` - exposed for
/// a future silent/background check to consult before showing this
/// dialog unprompted (the current only entry point, Help > Check for
/// Updates, is manual and always shows regardless, matching C#'s own
/// documented "manual check always shows" rule).
pub(crate) fn ignored_version() -> Option<String> {
    crate::preferences_db_for_dialogs().and_then(|db| db.get_setting(IGNORED_KEY))
}

pub(crate) fn show_update_dialog(hwnd_owner: HWND, current: &crate::update_checker::SimpleVersion, info: Option<UpdateInfo>) {
    OWNER_HWND.with(|cell| *cell.borrow_mut() = Some(hwnd_owner));
    let hwnd = ensure_dialog();

    // Full version names, betas included: "v2.22.0" for both used to make
    // every beta update look like the version already installed.
    let _ = current;
    let channel = update_channel();
    let current_line = format!("Current version: v{}", env!("CARGO_PKG_VERSION"));
    let have_update = info.is_some();
    match &info {
        Some(info) => {
            let new_version = if info.tag_name.trim().is_empty() { format!("v{}", info.version.to_string_full()) } else { info.tag_name.clone() };
            set_text(hwnd, UPD_ID_VERSIONS, &format!("{current_line}\r\nNew version: {new_version}"));
            set_text(hwnd, UPD_ID_NOTES, &render_notes(&info.notes));
        }
        None => {
            set_text(hwnd, UPD_ID_VERSIONS, &format!("{current_line}\r\nYou have the latest {} version.", channel.label()));
            set_text(hwnd, UPD_ID_NOTES, "There is no newer version on this update channel. To look for beta or release candidate builds, choose that channel below.");
        }
    }
    set_window_title(hwnd, if have_update { "Update Available" } else { "Check for Updates" });
    set_text(hwnd, UPD_ID_STATUS, "");
    show_channel(hwnd);
    set_checked(hwnd, UPD_ID_UPDATE_NOW, true);
    set_checked(hwnd, UPD_ID_REMIND_LATER, false);
    set_checked(hwnd, UPD_ID_IGNORE, false);
    for id in [UPD_ID_UPDATE_NOW, UPD_ID_REMIND_LATER, UPD_ID_IGNORE] {
        set_enabled(hwnd, id, have_update);
    }
    set_progress_pos(hwnd, 0);
    set_enabled(hwnd, UPD_ID_OK_BTN, have_update);
    CURRENT_INFO.with(|c| *c.borrow_mut() = info);
    INSTALL_RUNNING.with(|c| c.set(false));

    framework::place_dialog(hwnd);
    unsafe { let _ = ShowWindow(hwnd, SW_SHOW); }
    framework::focus_first_control(hwnd);
}

/// The check started by choosing a channel failed: say so in the window, and give back the
/// buttons that were held while it ran.
pub(crate) fn note_check_failed() {
    let Some(hwnd) = DIALOG.with(|d| *d.borrow()) else { return };
    if !unsafe { windows::Win32::UI::WindowsAndMessaging::IsWindowVisible(hwnd).as_bool() } {
        return;
    }
    set_text(hwnd, UPD_ID_STATUS, "The check failed. Choose a channel to try again.");
    let have_update = CURRENT_INFO.with(|c| c.borrow().is_some());
    set_enabled(hwnd, UPD_ID_OK_BTN, have_update);
}

fn set_window_title(hwnd: HWND, title: &str) {
    unsafe {
        let wide = framework::to_wide(title);
        let _ = windows::Win32::UI::WindowsAndMessaging::SetWindowTextW(hwnd, PCWSTR(wide.as_ptr()));
    }
}

pub(crate) fn route_update_is_dialog_message(msg: &MSG) -> bool {
    DIALOG.with(|cell| {
        cell.borrow().map(|hwnd| unsafe { IsDialogMessageW(hwnd, msg).as_bool() }).unwrap_or(false)
    })
}

/// Lightweight Markdown-to-plain-text rendering, matching the
/// established `help.rs::strip_html` approach (readable plain text, not
/// real rich formatting - a native `EDIT` control can't do bold/headers).
fn render_notes(notes: &str) -> String {
    if notes.trim().is_empty() {
        return "(No release notes published - visit the GitHub Releases page for details.)".to_string();
    }
    let mut out = String::with_capacity(notes.len());
    for raw_line in notes.replace("\r\n", "\n").split('\n') {
        let line = raw_line.trim_end();
        if line.is_empty() {
            out.push_str("\r\n");
            continue;
        }
        if let Some(rest) = line.strip_prefix("### ").or_else(|| line.strip_prefix("## ")) {
            out.push_str(rest);
        } else if let Some(rest) = line.strip_prefix("- ").or_else(|| line.strip_prefix("* ")) {
            out.push_str("\u{2022} ");
            out.push_str(rest);
        } else {
            out.push_str(line);
        }
        out.push_str("\r\n");
    }
    out.replace("**", "").replace('`', "")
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
                CW_USEDEFAULT, CW_USEDEFAULT, 520, 490,
                OWNER_HWND.with(|c| c.borrow().clone()),
                None, Some(instance), None,
            ).expect("CreateWindowExW(update) failed")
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
    use windows::Win32::UI::Controls::{InitCommonControlsEx, ICC_PROGRESS_CLASS, INITCOMMONCONTROLSEX, PROGRESS_CLASSW};
    unsafe {
        let icc = INITCOMMONCONTROLSEX {
            dwSize: std::mem::size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_PROGRESS_CLASS,
        };
        let _ = InitCommonControlsEx(&icc);
    }

    let static_class = framework::to_wide("STATIC");
    let edit_class = framework::to_wide("EDIT");
    let button_class = framework::to_wide("BUTTON");
    let progress_class_w: Vec<u16> = unsafe {
        let mut v = Vec::new();
        let mut p = PROGRESS_CLASSW.0;
        loop {
            let c = *p;
            v.push(c);
            if c == 0 { break; }
            p = p.add(1);
        }
        v
    };

    framework::control(hwnd, instance, &static_class, "", 0, 12, 10, 480, 36, UPD_ID_VERSIONS);

    framework::control(hwnd, instance, &static_class, "Release notes:", 0, 12, 52, 200, 18, 0);
    framework::control(hwnd, instance, &edit_class, "",
        framework::MULTILINE_READONLY_STYLE,
        12, 70, 480, 140, UPD_ID_NOTES);

    let radio_style = framework::RADIO_STYLE;
    // Which releases to look for. Choosing one looks again at once.
    framework::control(hwnd, instance, &button_class, "Update channel", framework::GROUPBOX_STYLE, 12, 216, 480, 44, 0);
    framework::control(hwnd, instance, &button_class, "&Stable releases", radio_style, 24, 234, 140, 20, UPD_ID_CHAN_STABLE);
    framework::control(hwnd, instance, &button_class, "Release &candidates", radio_style, 168, 234, 150, 20, UPD_ID_CHAN_CANDIDATE);
    framework::control(hwnd, instance, &button_class, "&Beta releases", radio_style, 324, 234, 160, 20, UPD_ID_CHAN_BETA);

    framework::control(hwnd, instance, &button_class, "Choice", framework::GROUPBOX_STYLE, 12, 264, 480, 90, 0);
    framework::control(hwnd, instance, &button_class, "&Update now", radio_style, 24, 282, 200, 20, UPD_ID_UPDATE_NOW);
    framework::control(hwnd, instance, &button_class, "&Remind me later", radio_style, 24, 304, 200, 20, UPD_ID_REMIND_LATER);
    framework::control(hwnd, instance, &button_class, "&Ignore this version", radio_style, 24, 326, 200, 20, UPD_ID_IGNORE);

    // Not a Tab stop: it's empty until an update downloads, and stood
    // between the choices and OK.
    framework::control(hwnd, instance, &progress_class_w, "", 0, 12, 362, 480, 20, UPD_ID_PROGRESS_BAR);
    framework::control(hwnd, instance, &static_class, "", 0, 12, 386, 480, 18, UPD_ID_STATUS);

    framework::control(hwnd, instance, &button_class, "OK", framework::DEFAULT_PUSHBUTTON_STYLE, 312, 410, 85, 26, UPD_ID_OK_BTN);
    framework::control(hwnd, instance, &button_class, "Cancel", framework::PUSHBUTTON_STYLE, 404, 410, 85, 26, UPD_ID_CLOSE_BTN);
}

unsafe extern "system" fn wndproc(
    hwnd: HWND, msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_CLOSE => {
            if !INSTALL_RUNNING.with(Cell::get) {
                framework::hide_dialog(hwnd);
            }
            LRESULT(0)
        }
        WM_KEYDOWN if wparam.0 as u16 == VK_ESCAPE.0 as u16 => {
            if !INSTALL_RUNNING.with(Cell::get) {
                framework::hide_dialog(hwnd);
            }
            LRESULT(0)
        }
        UPD_WM_PROGRESS => {
            if let Some(fraction) = PENDING_PROGRESS.lock().unwrap().take() {
                set_progress_pos(hwnd, (fraction * 100.0) as u32);
            }
            LRESULT(0)
        }
        UPD_WM_FINISHED => {
            if let Some(outcome) = PENDING_FINISH.lock().unwrap().take() {
                on_finished(hwnd, outcome);
            }
            LRESULT(0)
        }
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as i32;
            match id {
                UPD_ID_CLOSE_BTN if !INSTALL_RUNNING.with(Cell::get) => framework::hide_dialog(hwnd),
                UPD_ID_OK_BTN => do_ok(hwnd),
                UPD_ID_CHAN_STABLE | UPD_ID_CHAN_CANDIDATE | UPD_ID_CHAN_BETA if !INSTALL_RUNNING.with(Cell::get) => {
                    // Only a click or arrow that moves the choice, not the notification for
                    // the radio that was already on.
                    use crate::update_checker::Channel;
                    let chosen = match id {
                        UPD_ID_CHAN_CANDIDATE => Channel::Candidate,
                        UPD_ID_CHAN_BETA => Channel::Beta,
                        _ => Channel::Stable,
                    };
                    if chosen != update_channel() {
                        set_update_channel(chosen);
                        set_text(hwnd, UPD_ID_STATUS, &format!("Looking for {} releases...", chosen.label()));
                        set_enabled(hwnd, UPD_ID_OK_BTN, false);
                        if let Some(owner) = OWNER_HWND.with(|c| *c.borrow()) {
                            crate::do_check_updates(owner);
                        }
                    }
                }
                _ => {}
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn do_ok(hwnd: HWND) {
    if INSTALL_RUNNING.with(Cell::get) { return; }

    if is_checked(hwnd, UPD_ID_REMIND_LATER) {
        mark_checked();
        framework::hide_dialog(hwnd);
        return;
    }
    if is_checked(hwnd, UPD_ID_IGNORE) {
        let tag = CURRENT_INFO.with(|c| c.borrow().as_ref().map(|i| i.tag_name.clone()));
        if let Some(tag) = tag {
            ignore_version(&tag);
        }
        framework::hide_dialog(hwnd);
        return;
    }

    // Update now.
    let info = CURRENT_INFO.with(|c| c.borrow().clone());
    let Some(info) = info else { return };

    INSTALL_RUNNING.with(|c| c.set(true));
    set_enabled(hwnd, UPD_ID_OK_BTN, false);
    set_progress_pos(hwnd, 0);
    set_text(hwnd, UPD_ID_STATUS, "Downloading update...");

    let paths = crate::app_paths::AppPaths::resolve().ok();
    let home_dir = paths.as_ref().map(|p| p.home_directory.clone()).unwrap_or_else(|| {
        std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|p| p.to_path_buf()))
            .unwrap_or_else(|| std::path::PathBuf::from("."))
    });
    let is_portable = paths.map(|p| p.is_portable).unwrap_or(false);
    let install_info = crate::update_installer::UpdateInstallInfo {
        installer_url: info.installer_url.clone(),
        zip_url: info.zip_url.clone(),
        version: info.tag_name.clone(),
    };
    let hwnd_raw = hwnd.0 as usize;
    std::thread::spawn(move || {
        let mut report = |fraction: f64| {
            *PENDING_PROGRESS.lock().unwrap() = Some(fraction);
            unsafe {
                let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                    Some(HWND(hwnd_raw as *mut _)), UPD_WM_PROGRESS, WPARAM(0), LPARAM(0),
                );
            }
        };
        let result = crate::update_installer::run(&install_info, &home_dir, is_portable, "ScanMaster-Rust/0.0.1", &mut report);
        let outcome = match result {
            Ok(_) => InstallOutcome::Success,
            Err(e) => InstallOutcome::Failed(e),
        };
        *PENDING_FINISH.lock().unwrap() = Some(outcome);
        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                Some(HWND(hwnd_raw as *mut _)), UPD_WM_FINISHED, WPARAM(0), LPARAM(0),
            );
        }
    });
}

fn on_finished(hwnd: HWND, outcome: InstallOutcome) {
    INSTALL_RUNNING.with(|c| c.set(false));
    match outcome {
        InstallOutcome::Success => {
            // The update is applied once ScanMaster has exited (files in use
            // can't be replaced), and ScanMaster is started again after it.
            // It used to just say "please restart" and stay open, so the
            // update never went in.
            set_progress_pos(hwnd, 100);
            set_text(hwnd, UPD_ID_STATUS, "Update downloaded. ScanMaster will now close to install it, and start again when it's done.");
            framework::hide_dialog(hwnd);
            if let Some(main) = crate::main_window() {
                unsafe {
                    use windows::Win32::UI::WindowsAndMessaging::{IsWindow, SendMessageW, WM_CLOSE};
                    // Asks to save any unsaved documents first.
                    SendMessageW(main, WM_CLOSE, None, None);
                    if IsWindow(Some(main)).as_bool() {
                        crate::announce_for_screen_reader(
                            "The update is ready. It will be installed when you close ScanMaster.".to_string(),
                        );
                    }
                }
            }
        }
        InstallOutcome::Failed(e) => {
            set_text(hwnd, UPD_ID_STATUS, &format!("Update failed: {e}"));
            set_enabled(hwnd, UPD_ID_OK_BTN, true);
        }
    }
}

fn is_checked(hwnd: HWND, id: i32) -> bool {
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

fn set_progress_pos(hwnd: HWND, pos: u32) {
    unsafe {
        use windows::Win32::UI::Controls::PBM_SETPOS;
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW};
        if let Ok(bar) = GetDlgItem(Some(hwnd), UPD_ID_PROGRESS_BAR) {
            let _ = SendMessageW(bar, PBM_SETPOS, Some(WPARAM(pos as usize)), Some(LPARAM(0)));
        }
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

fn set_enabled(hwnd: HWND, id: i32, enabled: bool) {
    super::framework::set_enabled(hwnd, id, enabled);
}

