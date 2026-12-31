//! Plugin Manager dialog (Tier 2 item 13 of `docs/plan-v2.22-phase1-dialogs.md`).
//! Lists addons from `addon_manager.rs`. Mirrors `PluginManagerDialog.xaml`.
//!
//! Real gap fixed: install used to run fully synchronously on the UI
//! thread with no progress bar and no way to cancel - the whole app froze
//! for the duration of every download. Now runs on a background thread
//! (same `PostMessage`-based cross-thread reporting pattern established by
//! `dialogs/pdf_progress.rs`), with a real `msctls_progress32` bar and a
//! Cancel button wired to `addon_manager::install`'s new `cancel` flag.

use std::cell::Cell;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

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

/// Real bug fixed here (user-reported: Supertonic/Kokoro/Piper installed
/// fine via Plugin Manager but never showed up in Speech Settings, in
/// portable mode): every `app_base` in this file used to be
/// `current_exe().parent()` directly - the RUNNING EXE's own directory,
/// which for this app is always `<install root>\app\` (both portable and
/// installed layouts put `ScanMaster.exe` under `app\`, per
/// `build-release-rust.ps1`/`ScanMaster.iss`). `addon_catalog`'s
/// `root_dir`s are `"speech/piper"` etc., so addons installed against that
/// base landed at `<install root>\app\speech\piper\...` - one directory
/// level too deep. `speech_manager.rs`'s own engine/voice detection (the
/// code Speech Settings actually asks) looks under
/// `AppPaths::home_directory.join("speech")`, i.e. `<install root>\speech\...`
/// - `home_directory` being the install root itself (one level ABOVE the
/// exe's own directory - see `app_paths::find_home`), not the exe's parent.
/// The two never agreed, so an addon could install "successfully" and
/// still be invisible to Speech Settings. Fixed by resolving through the
/// same `AppPaths` (and hence the same `home_directory`) every other
/// module already uses, falling back to `current_exe().parent()` only if
/// `AppPaths::resolve()` itself fails (matching the previous behavior's
/// own fallback for that rare case).
fn addon_app_base() -> std::path::PathBuf {
    crate::app_paths_for_dialogs()
        .map(|p| p.home_directory)
        .unwrap_or_else(|_| {
            std::env::current_exe()
                .ok()
                .and_then(|p| p.parent().map(|p| p.to_path_buf()))
                .unwrap_or_else(|| std::path::PathBuf::from("."))
        })
}

pub(crate) const WINDOW_CLASS_NAME: &str = "ScanMasterPluginManagerDialogClass";
pub(crate) const WINDOW_TITLE: &str = "Plugin Manager";
pub(crate) const PM_ID_ADDON_LIST: i32 = 4101;
pub(crate) const PM_ID_DETAIL: i32 = 4102;
pub(crate) const PM_ID_INSTALL_BTN: i32 = 4103;
pub(crate) const PM_ID_PROGRESS_BAR: i32 = 4105;
pub(crate) const PM_ID_CANCEL_BTN: i32 = 4106;
pub(crate) const PM_ID_IMPORT_BTN: i32 = 4107;
pub(crate) const PM_ID_SETTINGS_BTN: i32 = 4108;
pub(crate) const PM_ID_CLOSE_BTN: i32 = 2;

/// Posted by the background install thread after each file (matching
/// `addon_manager::AddonDownloadProgress`'s per-file granularity).
const PM_WM_REPORT: u32 = 0x8014;
/// Posted once, when the background thread returns.
const PM_WM_FINISHED: u32 = 0x8015;
/// Posted by the Neural Voices import for each line the import tool prints.
const PM_WM_IMPORT_LINE: u32 = 0x8016;
/// Posted when the published catalog has been fetched (its result is in `PENDING_CATALOG`).
const PM_WM_CATALOG: u32 = 0x8017;

enum InstallOutcome {
    Success(String),
    Cancelled(String),
    Failed(String, String),
    /// A finished import (voices from NVDA add-ons): the message to show.
    Imported(String),
}

thread_local! {
    static DIALOG: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
    static OWNER_HWND: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
    static CANCEL_FLAG: std::cell::RefCell<Option<Arc<AtomicBool>>> = const { std::cell::RefCell::new(None) };
    static INSTALL_RUNNING: Cell<bool> = const { Cell::new(false) };
}

static PENDING_PROGRESS: std::sync::Mutex<Option<(usize, usize, String)>> = std::sync::Mutex::new(None);
static PENDING_FINISH: std::sync::Mutex<Option<InstallOutcome>> = std::sync::Mutex::new(None);
static PENDING_LINE: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);
static PENDING_CATALOG: std::sync::Mutex<Option<crate::addon_catalog_live::Refreshed>> = std::sync::Mutex::new(None);

pub(crate) fn show_plugin_manager_dialog(hwnd_owner: HWND) {
    OWNER_HWND.with(|cell| *cell.borrow_mut() = Some(hwnd_owner));
    let hwnd = ensure_dialog();
    // The list is shown at once from the cached catalog; the published one is fetched meanwhile, and the
    // list is brought up to date (same add-on kept selected) if it has news.
    let home = addon_app_base();
    crate::addon_catalog_live::load_cached(&home);
    let hwnd_raw = hwnd.0 as usize;
    std::thread::spawn(move || {
        let result = crate::addon_catalog_live::refresh(&home);
        *PENDING_CATALOG.lock().unwrap() = Some(result);
        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(Some(HWND(hwnd_raw as *mut _)), PM_WM_CATALOG, WPARAM(0), LPARAM(0));
        }
    });
    populate_addons(hwnd);
    update_action_button(hwnd);
    framework::place_dialog(hwnd);
    unsafe { let _ = ShowWindow(hwnd, SW_SHOW); }
    framework::focus_first_control(hwnd);
}

pub(crate) fn route_plugin_manager_is_dialog_message(msg: &MSG) -> bool {
    DIALOG.with(|cell| {
        cell.borrow().map(|hwnd| unsafe { IsDialogMessageW(hwnd, msg).as_bool() }).unwrap_or(false)
    })
}

fn ensure_dialog() -> HWND {
    DIALOG.with(|cell| {
        if let Some(hwnd) = *cell.borrow() { return hwnd; }
        let instance = framework::module_handle();
        register_plugin_class(instance);
        let class_w = framework::to_wide(WINDOW_CLASS_NAME);
        let title_w = framework::to_wide(WINDOW_TITLE);
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_DLGMODALFRAME | WS_EX_CONTROLPARENT,
                PCWSTR(class_w.as_ptr()), PCWSTR(title_w.as_ptr()),
                WS_CAPTION | WS_SYSMENU | WS_POPUPWINDOW | WINDOW_STYLE(0),
                CW_USEDEFAULT, CW_USEDEFAULT, 620, 500,
                OWNER_HWND.with(|c| c.borrow().clone()),
                None, Some(instance), None,
            ).expect("CreateWindowExW(plugin manager) failed")
        };
        create_plugin_controls(hwnd, instance);
        *cell.borrow_mut() = Some(hwnd);
        hwnd
    })
}

fn register_plugin_class(instance: windows::Win32::Foundation::HINSTANCE) {
    let class_w = framework::to_wide(WINDOW_CLASS_NAME);
    unsafe {
        let wc = WNDCLASSW {
            style: windows::Win32::UI::WindowsAndMessaging::WNDCLASS_STYLES(0),
            lpfnWndProc: Some(plugin_wndproc),
            cbClsExtra: 0, cbWndExtra: 0, hInstance: instance.into(),
            hIcon: windows::Win32::UI::WindowsAndMessaging::HICON(std::ptr::null_mut()),
            hCursor: LoadCursorW(None, IDC_ARROW).expect("LoadCursorW"),
            hbrBackground: windows::Win32::Graphics::Gdi::HBRUSH(GetSysColorBrush(COLOR_BTNFACE).0),
            lpszMenuName: PCWSTR::null(), lpszClassName: PCWSTR(class_w.as_ptr()),
        };
        let _ = RegisterClassW(&wc);
    }
}

fn create_plugin_controls(hwnd: HWND, instance: windows::Win32::Foundation::HINSTANCE) {
    use windows::Win32::UI::Controls::{InitCommonControlsEx, ICC_PROGRESS_CLASS, INITCOMMONCONTROLSEX, PROGRESS_CLASSW};
    unsafe {
        let icc = INITCOMMONCONTROLSEX {
            dwSize: std::mem::size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_PROGRESS_CLASS,
        };
        let _ = InitCommonControlsEx(&icc);
    }

    let static_class = framework::to_wide("STATIC");
    let button_class = framework::to_wide("BUTTON");
    let listbox_class = framework::to_wide("LISTBOX");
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

    framework::control(hwnd, instance, &static_class,
        "Manage add-ons: speech engines, voices and document tools. Select an add-on to see details.",
        0, 12, 10, 596, 30, 0);

    // Real bug fixed: missing LBS_NOTIFY (0x0001) meant this listbox never
    // sent LBN_SELCHANGE, so the selchange handler below never ran - same
    // class of bug as preferences.rs's category list.
    framework::control(hwnd, instance, &listbox_class, "",
        windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0 | 0x0001 | 0x0080 | windows::Win32::UI::WindowsAndMessaging::WS_BORDER.0 | 0x200000,
        12, 44, 596, 280, PM_ID_ADDON_LIST);

    framework::control(hwnd, instance, &button_class, "Description", 0x0007 /* BS_GROUPBOX */, 12, 330, 596, 60, 0);
    framework::control(hwnd, instance, &static_class, "", 0, 20, 350, 580, 36, PM_ID_DETAIL);

    framework::control(hwnd, instance, &progress_class_w, "",
        windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0, 12, 398, 480, 20, PM_ID_PROGRESS_BAR);
    let cancel_btn = framework::control(hwnd, instance, &button_class, "Cancel", framework::PUSHBUTTON_STYLE, 508, 396, 100, 24, PM_ID_CANCEL_BTN);
    unsafe { let _ = windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow(cancel_btn, false); }

    framework::control(hwnd, instance, &button_class, "&Install", framework::PUSHBUTTON_STYLE, 12, 430, 100, 24, PM_ID_INSTALL_BTN);
    let import_btn = framework::control(hwnd, instance, &button_class, "Import &voices...", framework::PUSHBUTTON_STYLE, 120, 430, 130, 24, PM_ID_IMPORT_BTN);
    unsafe { let _ = windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow(import_btn, false); }
    let settings_btn = framework::control(hwnd, instance, &button_class, "Engine &settings...", framework::PUSHBUTTON_STYLE, 258, 430, 150, 24, PM_ID_SETTINGS_BTN);
    unsafe { let _ = windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow(settings_btn, false); }
    framework::control(hwnd, instance, &button_class, "Close", framework::PUSHBUTTON_STYLE, 508, 430, 100, 24, PM_ID_CLOSE_BTN);
}

unsafe extern "system" fn plugin_wndproc(
    hwnd: HWND, msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_CLOSE => {
            // Same "can't close while running" invariant as pdf_progress.rs.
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
        PM_WM_REPORT => {
            if let Some((index, total, name)) = PENDING_PROGRESS.lock().unwrap().take() {
                set_progress_range(hwnd, total.max(1) as u32);
                set_progress_pos(hwnd, index as u32);
                set_text(hwnd, PM_ID_DETAIL, &format!("Installing {name} ({index} / {total})..."));
            }
            LRESULT(0)
        }
        PM_WM_IMPORT_LINE => {
            if let Some(line) = PENDING_LINE.lock().unwrap().take() {
                set_text(hwnd, PM_ID_DETAIL, &format!("Importing voices: {line}"));
            }
            LRESULT(0)
        }
        PM_WM_CATALOG => {
            if let Some(crate::addon_catalog_live::Refreshed::Updated(version)) = PENDING_CATALOG.lock().unwrap().take() {
                // Not while something is being installed (the rows must stay where they are for it).
                if !INSTALL_RUNNING.with(Cell::get) {
                    let keep = selected_id(hwnd);
                    populate_addons(hwnd);
                    if let Some(id) = keep {
                        if let Some(i) = crate::addon_catalog_live::catalog().iter().position(|a| a.id == id) {
                            unsafe {
                                if let Ok(list) = windows::Win32::UI::WindowsAndMessaging::GetDlgItem(Some(hwnd), PM_ID_ADDON_LIST) {
                                    let _ = windows::Win32::UI::WindowsAndMessaging::SendMessageW(list, 0x0186 /* LB_SETCURSEL */, Some(WPARAM(i)), None);
                                }
                            }
                        }
                    }
                    update_detail(hwnd);
                }
                scanmaster_core::logging::log_info("PluginManager", &format!("the add-on list was brought up to date (catalog {version})"));
            }
            LRESULT(0)
        }
        PM_WM_FINISHED => {
            if let Some(outcome) = PENDING_FINISH.lock().unwrap().take() {
                on_finished(hwnd, outcome);
            }
            LRESULT(0)
        }
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as i32;
            let code = ((wparam.0 >> 16) & 0xFFFF) as u16;
            match id {
                PM_ID_CLOSE_BTN if !INSTALL_RUNNING.with(Cell::get) => framework::hide_dialog(hwnd),
                // One button: Install, or Uninstall for an installed add-on.
                PM_ID_INSTALL_BTN => {
                    if selected_is_installed(hwnd) {
                        do_remove(hwnd);
                    } else {
                        do_install(hwnd);
                    }
                }
                // Real race fixed here: if the background install had
                // already finished (e.g. a tiny/already-cached file) by the
                // time this click was processed, writing "Cancelling..."
                // unconditionally overwrote the real final status
                // (on_finished's text) with a stale message that then never
                // got corrected - confirmed live by cancelling a fast
                // install and seeing "Cancelling..." stick around even
                // after the Install button had already re-enabled itself.
                PM_ID_IMPORT_BTN if !INSTALL_RUNNING.with(Cell::get) => do_import(hwnd),
                PM_ID_SETTINGS_BTN if !INSTALL_RUNNING.with(Cell::get) => do_engine_settings(hwnd),
                PM_ID_CANCEL_BTN if INSTALL_RUNNING.with(Cell::get) => {
                    if let Some(flag) = CANCEL_FLAG.with(|c| c.borrow().clone()) {
                        flag.store(true, Ordering::Relaxed);
                    }
                    set_enabled(hwnd, PM_ID_CANCEL_BTN, false);
                    set_text(hwnd, PM_ID_DETAIL, "Cancelling...");
                }
                PM_ID_ADDON_LIST if code == 1 /* LBN_SELCHANGE */ => {
                    update_detail(hwnd);
                }
                _ => {}
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

/// Populate the addon list from `crate::addon_catalog_live::catalog()`.
fn populate_addons(hwnd: HWND) {
    let catalog = crate::addon_catalog_live::catalog();
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, LB_RESETCONTENT, LB_ADDSTRING};
        if let Ok(list) = GetDlgItem(Some(hwnd), PM_ID_ADDON_LIST) {
            let _ = SendMessageW(list, LB_RESETCONTENT, Some(WPARAM(0)), Some(LPARAM(0)));
            let app_base = addon_app_base();
            for addon in &catalog {
                let status = crate::addon_manager::get_status(&app_base, addon);
                let status_str = match status {
                    scanmaster_core::addon_models::AddonStatus::Installed => " [Installed]",
                    scanmaster_core::addon_models::AddonStatus::Available => " [Available]",
                    scanmaster_core::addon_models::AddonStatus::Downloading => " [Downloading]",
                    scanmaster_core::addon_models::AddonStatus::Error => " [Error]",
                    scanmaster_core::addon_models::AddonStatus::NotAvailable => " [N/A]",
                };
                let display = format!("{}{}", addon.display_name, status_str);
                let wide = framework::to_wide(&display);
                let _ = SendMessageW(list, LB_ADDSTRING, Some(WPARAM(0)), Some(LPARAM(wide.as_ptr() as isize)));
            }
        }
    }
}

/// Whether the selected add-on is installed.
fn selected_is_installed(hwnd: HWND) -> bool {
    let sel = get_list_sel(hwnd, PM_ID_ADDON_LIST);
    let catalog = crate::addon_catalog_live::catalog();
    usize::try_from(sel).ok().and_then(|i| catalog.get(i)).is_some_and(|addon| {
        crate::addon_manager::get_status(&addon_app_base(), addon) == scanmaster_core::addon_models::AddonStatus::Installed
    })
}

/// The action button says what it will do for the selected add-on:
/// Install, or Uninstall once it's installed (it used to stay "Install").
fn update_action_button(hwnd: HWND) {
    let installed = selected_is_installed(hwnd);
    set_text(hwnd, PM_ID_INSTALL_BTN, if installed { "&Uninstall" } else { "&Install" });
    if !INSTALL_RUNNING.with(Cell::get) {
        set_enabled(hwnd, PM_ID_INSTALL_BTN, get_list_sel(hwnd, PM_ID_ADDON_LIST) >= 0);
    }
    // The import button: the voices of Neural Voices, or the helper program of LFM3 Audio.
    let id = selected_id(hwnd);
    let host_import = id.as_deref().and_then(host_import_of);
    let label = match (&host_import, id.as_deref()) {
        (Some(i), _) => i.button.clone(),
        (None, Some("lfm3audio")) => "Import &engine...".to_string(),
        _ => "Import &voices...".to_string(),
    };
    set_text(hwnd, PM_ID_IMPORT_BTN, &label);
    let importable = host_import.is_some() || matches!(id.as_deref(), Some("neuralvoices") | Some("lfm3audio"));
    // Engine programs from the catalog can have settings of their own.
    let has_program = id.as_deref().is_some_and(|i| crate::addon_catalog_live::extras(i).and_then(|e| e.engine).is_some());
    set_enabled(hwnd, PM_ID_SETTINGS_BTN, !INSTALL_RUNNING.with(Cell::get) && installed && has_program);
    set_enabled(hwnd, PM_ID_IMPORT_BTN, !INSTALL_RUNNING.with(Cell::get) && installed && importable);
}

/// The settings of the selected engine program.
fn do_engine_settings(hwnd: HWND) {
    let Some(id) = selected_id(hwnd) else { return };
    let home = addon_app_base().to_string_lossy().into_owned();
    let name = crate::addon_catalog_live::find(&id).map(|a| a.display_name).unwrap_or_else(|| id.clone());
    super::engine_settings::show_engine_settings(hwnd, &home, &crate::engine_host::engine_id(&id), &name);
    framework::focus_control(hwnd, PM_ID_ADDON_LIST);
}

/// An engine program whose catalog entry has an Import button (`host_ui.import`): asks for one file and puts it in
/// the folder the entry names; the program takes it in when it starts (it is stopped now so it starts again), and
/// what it did is read from `import-log.txt` in that folder.
fn do_import_host(hwnd: HWND, id: &str, import: scanmaster_core::addon_remote::HostImport) {
    let Some(addon) = crate::addon_catalog_live::find(id) else { return };
    let base = addon_app_base();
    if crate::addon_manager::get_status(&base, &addon) != scanmaster_core::addon_models::AddonStatus::Installed {
        set_text(hwnd, PM_ID_DETAIL, &format!("Install or update {} first (the Install button), then import.", addon.display_name));
        return;
    }
    let patterns = import.extensions.iter().map(|e| format!("*.{e}")).collect::<Vec<_>>().join(";");
    let filter = format!("{}\0{patterns}\0All files\0*.*\0\0", addon.display_name);
    let Some(file) = pick_addon_file(hwnd, &import.title, &filter) else { return };
    let allowed = file.extension().is_some_and(|x| import.extensions.iter().any(|e| e.eq_ignore_ascii_case(&x.to_string_lossy())));
    let Some(name) = file.file_name().map(|n| n.to_owned()).filter(|_| allowed) else {
        set_text(hwnd, PM_ID_DETAIL, &format!("{} cannot import that kind of file ({}).", addon.display_name, import.extensions.join(", ")));
        return;
    };
    LAST_SELECTED.with(|c| c.set(get_list_sel(hwnd, PM_ID_ADDON_LIST)));
    let home = base.to_string_lossy().into_owned();
    INSTALL_RUNNING.with(|c| c.set(true));
    set_enabled(hwnd, PM_ID_INSTALL_BTN, false);
    set_enabled(hwnd, PM_ID_IMPORT_BTN, false);
    set_text(hwnd, PM_ID_DETAIL, &format!("Importing into {}...", addon.display_name));
    let hwnd_raw = hwnd.0 as usize;
    let (id, root, display) = (id.to_string(), scanmaster_core::app_paths::addon_path(&base, &addon.root_dir), addon.display_name.clone());
    std::thread::spawn(move || {
        let folder = root.join(&import.folder);
        let result = (|| -> Result<String, String> {
            crate::engine_host::stop_all();
            std::fs::create_dir_all(&folder).map_err(|e| format!("cannot create {}: {e}", folder.display()))?;
            let _ = std::fs::remove_file(folder.join("import-log.txt"));
            std::fs::copy(&file, folder.join(&name)).map_err(|e| format!("cannot copy {}: {e}", file.display()))?;
            // Starting the program makes it take the file in.
            let voices = crate::engine_host::voices(&home, &crate::engine_host::engine_id(&id));
            let said = std::fs::read_to_string(folder.join("import-log.txt")).unwrap_or_default().replace("\r\n", " ");
            if folder.join(&name).exists() {
                return Err(format!("{display} did not take the file in. {said}").trim().to_string());
            }
            Ok(format!("{display}: {} Choose its voices under Speech Settings ({} voices now).", if said.is_empty() { "imported.".to_string() } else { said }, voices.len()))
        })();
        let message = result.unwrap_or_else(|e| format!("Import failed: {e}"));
        *PENDING_FINISH.lock().unwrap() = Some(InstallOutcome::Imported(message));
        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(Some(HWND(hwnd_raw as *mut _)), PM_WM_FINISHED, WPARAM(0), LPARAM(0));
        }
    });
}

/// Asks for one file with the standard Open dialog (an NVDA add-on).
fn pick_addon_file(hwnd: HWND, title: &str, filter: &str) -> Option<std::path::PathBuf> {
    use windows::Win32::UI::Controls::Dialogs::{GetOpenFileNameW, OFN_EXPLORER, OFN_FILEMUSTEXIST, OFN_PATHMUSTEXIST, OPENFILENAMEW};
    let filter_w = framework::to_wide(filter);
    let title_w = framework::to_wide(title);
    let mut buf = [0u16; 1024];
    let mut ofn = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: hwnd,
        lpstrFilter: PCWSTR(filter_w.as_ptr()),
        lpstrFile: windows::core::PWSTR(buf.as_mut_ptr()),
        nMaxFile: buf.len() as u32,
        lpstrTitle: PCWSTR(title_w.as_ptr()),
        Flags: OFN_EXPLORER | OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST,
        ..Default::default()
    };
    if unsafe { GetOpenFileNameW(&mut ofn).as_bool() } {
        let len = buf.iter().position(|&c| c == 0).unwrap_or(0);
        Some(std::path::PathBuf::from(String::from_utf16_lossy(&buf[..len])))
    } else {
        None
    }
}

/// LFM3 Audio: asks for the NVDA add-on and unpacks the helper program and its runtime from it, on a
/// background thread.
fn do_import_lfm3(hwnd: HWND) {
    let Some(addon) = pick_addon_file(hwnd, "The LFM3 Audio NVDA add-on (lfm3Audio-*.nvda-addon)", "NVDA add-ons\0*.nvda-addon\0All files\0*.*\0\0") else { return };
    LAST_SELECTED.with(|c| c.set(get_list_sel(hwnd, PM_ID_ADDON_LIST)));
    let home = addon_app_base().to_string_lossy().into_owned();
    INSTALL_RUNNING.with(|c| c.set(true));
    set_enabled(hwnd, PM_ID_INSTALL_BTN, false);
    set_enabled(hwnd, PM_ID_IMPORT_BTN, false);
    set_text(hwnd, PM_ID_DETAIL, "Importing the engine...");
    let hwnd_raw = hwnd.0 as usize;
    std::thread::spawn(move || {
        let result = crate::lfm3_audio::import_addon(&home, &addon, |name| {
            *PENDING_LINE.lock().unwrap() = Some(name.to_string());
            unsafe {
                let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(Some(HWND(hwnd_raw as *mut _)), PM_WM_IMPORT_LINE, WPARAM(0), LPARAM(0));
            }
        });
        let message = match result {
            Ok(count) => format!("LFM3 Audio engine imported ({count} files). Choose it under Speech Settings."),
            Err(e) => format!("Import failed: {e}"),
        };
        *PENDING_FINISH.lock().unwrap() = Some(InstallOutcome::Imported(message));
        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(Some(HWND(hwnd_raw as *mut _)), PM_WM_FINISHED, WPARAM(0), LPARAM(0));
        }
    });
}

/// Update the detail panel with the selected addon's description.
fn update_detail(hwnd: HWND) {
    update_action_button(hwnd);
    let sel = get_list_sel(hwnd, PM_ID_ADDON_LIST);
    if sel < 0 { return; }
    let catalog = crate::addon_catalog_live::catalog();
    if let Some(addon) = catalog.get(sel as usize) {
        let mut detail = format!("{}\n{}\nSize: {:.1} MB", addon.description, addon.id, addon.estimated_bytes as f64 / 1_048_576.0);
        if let Some(extras) = crate::addon_catalog_live::extras(&addon.id) {
            if let Some(v) = &extras.version {
                detail.push_str(&format!("\nVersion: {v}"));
            }
            if !extras.requires.is_empty() {
                let names: Vec<String> = extras
                    .requires
                    .iter()
                    .map(|id| crate::addon_catalog_live::find(id).map_or_else(|| id.clone(), |a| a.display_name))
                    .collect();
                detail.push_str(&format!("\nNeeds: {}", names.join(", ")));
            }
            if extras.engine.is_some() {
                detail.push_str("\nThis is a speech engine that runs as a separate program.");
            }
        }
        set_text(hwnd, PM_ID_DETAIL, &detail);
    }
}

/// The Import button an engine program's catalog entry asks for, if it does.
fn host_import_of(id: &str) -> Option<scanmaster_core::addon_remote::HostImport> {
    crate::addon_catalog_live::extras(id).and_then(|e| e.host_ui).and_then(|u| u.import)
}

/// The catalog id of the selected add-on.
fn selected_id(hwnd: HWND) -> Option<String> {
    let sel = get_list_sel(hwnd, PM_ID_ADDON_LIST);
    usize::try_from(sel).ok().and_then(|i| crate::addon_catalog_live::catalog().get(i).map(|a| a.id.clone()))
}

/// Neural Voices: asks for the folder of NVDA add-ons and imports the Speech SDK and the voices from it,
/// on a background thread.
fn do_import(hwnd: HWND) {
    if INSTALL_RUNNING.with(Cell::get) { return; }
    if selected_id(hwnd).as_deref() == Some("lfm3audio") {
        return do_import_lfm3(hwnd);
    }
    if let Some((id, import)) = selected_id(hwnd).and_then(|id| host_import_of(&id).map(|i| (id, i))) {
        return do_import_host(hwnd, &id, import);
    }
    let Some(folder) = super::batch_audio::show_folder_dialog(hwnd, "Folder with the Neural Voices NVDA add-ons (the driver and the voices)") else { return };
    LAST_SELECTED.with(|c| c.set(get_list_sel(hwnd, PM_ID_ADDON_LIST)));
    let home = addon_app_base().to_string_lossy().into_owned();
    INSTALL_RUNNING.with(|c| c.set(true));
    set_enabled(hwnd, PM_ID_INSTALL_BTN, false);
    set_enabled(hwnd, PM_ID_IMPORT_BTN, false);
    set_text(hwnd, PM_ID_DETAIL, "Importing voices...");
    let hwnd_raw = hwnd.0 as usize;
    std::thread::spawn(move || {
        let result = crate::neural_voices::import_voices(&home, &folder, |line| {
            *PENDING_LINE.lock().unwrap() = Some(line.to_string());
            unsafe {
                let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(Some(HWND(hwnd_raw as *mut _)), PM_WM_IMPORT_LINE, WPARAM(0), LPARAM(0));
            }
        });
        let message = match result {
            Ok(last) => format!("Voices imported. {last}"),
            Err(e) => format!("Import failed: {e}"),
        };
        *PENDING_FINISH.lock().unwrap() = Some(InstallOutcome::Imported(message));
        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(Some(HWND(hwnd_raw as *mut _)), PM_WM_FINISHED, WPARAM(0), LPARAM(0));
        }
    });
}

/// Install the selected addon on a background thread, reporting real
/// per-file progress back to the UI thread via `PostMessage`.
fn do_install(hwnd: HWND) {
    if INSTALL_RUNNING.with(Cell::get) { return; }
    let sel = get_list_sel(hwnd, PM_ID_ADDON_LIST);
    if sel < 0 { return; }
    let catalog = crate::addon_catalog_live::catalog();
    let Some(addon) = catalog.get(sel as usize).cloned() else { return };
    LAST_SELECTED.with(|c| c.set(sel));

    let app_base = addon_app_base();
    let user_agent = "ScanMaster-Rust";

    let cancel_flag = Arc::new(AtomicBool::new(false));
    CANCEL_FLAG.with(|c| *c.borrow_mut() = Some(cancel_flag.clone()));
    INSTALL_RUNNING.with(|c| c.set(true));
    set_enabled(hwnd, PM_ID_CANCEL_BTN, true);
    set_enabled(hwnd, PM_ID_INSTALL_BTN, false);
    set_progress_pos(hwnd, 0);
    set_text(hwnd, PM_ID_DETAIL, &format!("Installing {}...", addon.display_name));

    let display_name = addon.display_name.clone();
    let hwnd_raw = hwnd.0 as usize;
    std::thread::spawn(move || {
        let result = crate::addon_manager::install(&app_base, &addon, user_agent, Some(&cancel_flag), |p| {
            *PENDING_PROGRESS.lock().unwrap() = Some((p.file_index, p.total_files, p.file_name.clone()));
            unsafe {
                let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                    Some(HWND(hwnd_raw as *mut _)), PM_WM_REPORT, WPARAM(0), LPARAM(0),
                );
            }
        });
        let outcome = match result {
            Ok(()) => InstallOutcome::Success(display_name),
            Err(e) if e == "cancelled" => InstallOutcome::Cancelled(display_name),
            Err(e) => InstallOutcome::Failed(display_name, e),
        };
        *PENDING_FINISH.lock().unwrap() = Some(outcome);
        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                Some(HWND(hwnd_raw as *mut _)), PM_WM_FINISHED, WPARAM(0), LPARAM(0),
            );
        }
    });
}

fn on_finished(hwnd: HWND, outcome: InstallOutcome) {
    INSTALL_RUNNING.with(|c| c.set(false));
    set_enabled(hwnd, PM_ID_CANCEL_BTN, false);
    set_enabled(hwnd, PM_ID_INSTALL_BTN, true);
    match outcome {
        InstallOutcome::Success(name) => {
            set_text(hwnd, PM_ID_DETAIL, &format!("{name} installed successfully."));
            populate_addons(hwnd);
        }
        InstallOutcome::Cancelled(name) => {
            set_text(hwnd, PM_ID_DETAIL, &format!("Install of {name} cancelled."));
            set_progress_pos(hwnd, 0);
            populate_addons(hwnd);
        }
        InstallOutcome::Failed(name, e) => {
            set_text(hwnd, PM_ID_DETAIL, &format!("Install of {name} failed: {e}"));
            set_progress_pos(hwnd, 0);
        }
        InstallOutcome::Imported(message) => {
            set_text(hwnd, PM_ID_DETAIL, &message);
            set_progress_pos(hwnd, 0);
        }
    }
    report_and_refocus(hwnd);
}

/// After an install or remove: back to the add-on list (same add-on
/// selected) and the outcome said aloud (the detail text isn't read out
/// when it changes).
fn report_and_refocus(hwnd: HWND) {
    let outcome = unsafe {
        windows::Win32::UI::WindowsAndMessaging::GetDlgItem(Some(hwnd), PM_ID_DETAIL).map(framework::get_control_text).unwrap_or_default()
    };
    let sel = LAST_SELECTED.with(Cell::get);
    unsafe {
        if let Ok(list) = windows::Win32::UI::WindowsAndMessaging::GetDlgItem(Some(hwnd), PM_ID_ADDON_LIST) {
            if sel >= 0 && windows::Win32::UI::WindowsAndMessaging::SendMessageW(list, 0x0188 /* LB_GETCURSEL */, None, None).0 < 0 {
                let _ = windows::Win32::UI::WindowsAndMessaging::SendMessageW(list, 0x0186 /* LB_SETCURSEL */, Some(WPARAM(sel as usize)), None);
            }
        }
    }
    update_action_button(hwnd);
    framework::focus_control(hwnd, PM_ID_ADDON_LIST);
    if !outcome.is_empty() {
        let _ = crate::show_message_box(hwnd, &outcome, "Plugin Manager");
    }
}

thread_local! {
    /// The add-on list row an install/remove was started from.
    static LAST_SELECTED: Cell<i32> = const { Cell::new(-1) };
}

/// Remove the selected addon.
fn do_remove(hwnd: HWND) {
    if INSTALL_RUNNING.with(Cell::get) { return; }
    let sel = get_list_sel(hwnd, PM_ID_ADDON_LIST);
    if sel < 0 { return; }
    let catalog = crate::addon_catalog_live::catalog();
    let Some(addon) = catalog.get(sel as usize) else { return };

    let app_base = addon_app_base();
    LAST_SELECTED.with(|c| c.set(sel));
    // One that sits in the install folder (put there before, or by an administrator) cannot be removed by a normal user.
    let in_install_folder = scanmaster_core::app_paths::addon_overlay().is_some()
        && !scanmaster_core::app_paths::addon_path(&app_base, &addon.root_dir).starts_with(scanmaster_core::app_paths::addon_overlay().unwrap_or_default())
        && !scanmaster_core::app_paths::is_writable_dir(&app_base);
    let result = if in_install_folder {
        Err(format!("it is in ScanMaster's program folder, {}, which needs administrator rights to change. Run ScanMaster as administrator to remove it, or delete that folder yourself.", scanmaster_core::app_paths::addon_path(&app_base, &addon.root_dir).display()))
    } else {
        crate::addon_manager::remove(&app_base, addon)
    };
    match result {
        Ok(()) => {
            set_text(hwnd, PM_ID_DETAIL, &format!("{} removed.", addon.display_name));
            populate_addons(hwnd);
        }
        Err(e) => {
            set_text(hwnd, PM_ID_DETAIL, &format!("Remove failed: {e}"));
        }
    }
    report_and_refocus(hwnd);
}

fn get_list_sel(hwnd: HWND, id: i32) -> i32 {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, LB_GETCURSEL};
        if let Ok(list) = GetDlgItem(Some(hwnd), id) {
            return SendMessageW(list, LB_GETCURSEL, Some(WPARAM(0)), Some(LPARAM(0))).0 as i32;
        }
    }
    -1
}

fn set_progress_range(hwnd: HWND, max: u32) {
    unsafe {
        use windows::Win32::UI::Controls::PBM_SETRANGE32;
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW};
        if let Ok(bar) = GetDlgItem(Some(hwnd), PM_ID_PROGRESS_BAR) {
            let _ = SendMessageW(bar, PBM_SETRANGE32, Some(WPARAM(0)), Some(LPARAM(max as isize)));
        }
    }
}

fn set_progress_pos(hwnd: HWND, pos: u32) {
    unsafe {
        use windows::Win32::UI::Controls::PBM_SETPOS;
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW};
        if let Ok(bar) = GetDlgItem(Some(hwnd), PM_ID_PROGRESS_BAR) {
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
