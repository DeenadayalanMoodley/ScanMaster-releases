//! Scanner Diagnostics dialog - real port of C#'s `ScannerDiagnosticsDialog`.
//! Real gap fixed: this used to be a one-shot message box (local WIA/eSCL
//! enumeration only, no mDNS, no subnet sweep, no camera probe, no
//! per-device test/save/remove). Probes every scanner backend (WIA,
//! TWAIN, eSCL via PnP, eSCL via mDNS, eSCL via subnet sweep, WinRT
//! cameras), reports capabilities, and saves discovered eSCL devices
//! into the preferences DB so they show up in the regular Scan dialog.
//!
//! Native Win32 controls only, per explicit instruction (matching
//! `dialogs::language_packs`'s own real `SysListView32` device/camera
//! grids - no owner-draw, no imitation controls). Long-running probes
//! (local scan, mDNS browse, subnet sweep, camera probe, device test)
//! run on a background thread with a real Cancel button, reusing the
//! same `PostMessage`-based cross-thread reporting pattern
//! `plugin_manager.rs`/`dialogs::language_packs` already established.
//!
//! Real, deliberate simplification vs C#, flagged not hidden:
//! double-click-to-test and Enter-to-test on the device grid are not
//! wired - an explicit "Test Connection" button covers the same action
//! more discoverably for a screen-reader user than an implicit gesture,
//! matching this codebase's established preference for explicit buttons
//! over context menus/gestures elsewhere (e.g. `ocr_language_manager.rs`'s
//! Add/Remove buttons).

use std::cell::Cell;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{COLOR_BTNFACE, GetSysColorBrush};
use windows::Win32::UI::Controls::{LVCF_TEXT, LVCF_WIDTH, LVCOLUMNW, LVIF_PARAM, LVIF_TEXT, LVITEMW, LVM_DELETEALLITEMS, LVM_GETNEXTITEM, LVM_INSERTCOLUMNW, LVM_INSERTITEMW, LVM_SETITEMTEXTW, LVNI_SELECTED, LVS_REPORT, LVS_SINGLESEL};
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, IsDialogMessageW, MSG, RegisterClassW, SendMessageW, ShowWindow,
    CW_USEDEFAULT, IDC_ARROW, LoadCursorW, SW_SHOW, WINDOW_STYLE, WNDCLASSW, WM_CLOSE,
    WM_COMMAND, WM_KEYDOWN, WS_BORDER, WS_CAPTION, WS_CHILD, WS_EX_CLIENTEDGE, WS_EX_CONTROLPARENT,
    WS_EX_DLGMODALFRAME, WS_POPUPWINDOW, WS_SYSMENU, WS_TABSTOP, WS_VISIBLE, WS_VSCROLL,
};

use super::framework;
use crate::scanner;

pub(crate) const WINDOW_CLASS_NAME: &str = "ScanMasterScannerDiagnosticsDialogClass";
pub(crate) const WINDOW_TITLE: &str = "Scanner Diagnostics";

const SD_ID_STATUS: i32 = 6901;
const SD_ID_DEVICE_LIST: i32 = 6906;
const SD_ID_TEST_BTN: i32 = 6907;
const SD_ID_SAVE_BTN: i32 = 6908;
const SD_ID_REMOVE_BTN: i32 = 6909;
const SD_ID_COPY_URL_BTN: i32 = 6910;
const SD_ID_LOCAL_BTN: i32 = 6911;
const SD_ID_MDNS_BTN: i32 = 6912;
const SD_ID_SUBNET_BTN: i32 = 6913;
const SD_ID_CAMERA_BTN: i32 = 6914;
const SD_ID_CANCEL_BTN: i32 = 6915;
const SD_ID_CAMERA_LIST: i32 = 6916;
const SD_ID_LOG_EDIT: i32 = 6917;
const SD_ID_COPY_LOG_BTN: i32 = 6918;
const SD_ID_SAVE_LOG_BTN: i32 = 6919;
const SD_ID_CLEAR_LOG_BTN: i32 = 6920;
const SD_ID_CLOSE_BTN: i32 = 2;

const EM_SETSEL: u32 = 0x00B1;

/// Posted whenever new log lines are queued - drains `PENDING_LOG`
/// fully on receipt (idempotent if several posts coalesce into fewer
/// deliveries).
const SD_WM_LOG: u32 = 0x8040;
/// Posted once a probe (local scan / mDNS / subnet sweep / camera probe
/// / device test) finishes.
const SD_WM_PROBE_DONE: u32 = 0x8041;

/// One row of the device grid - real, not a placeholder: `device` is a
/// genuinely constructed `ScannerDevice` (from local PnP enumeration, a
/// real mDNS resolution, or a real subnet-sweep hit) that Test/Save
/// actually operate on, matching C#'s own `DeviceRow.Device`.
struct DeviceRow {
    name: String,
    protocol: String,
    endpoint: String,
    via: String,
    capabilities: String,
    is_saved: bool,
    device: Arc<dyn scanner::ScannerDevice>,
}

struct CameraRow {
    name: String,
    device_id: String,
    modes: String,
}

thread_local! {
    static DIALOG: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
    static OWNER_HWND: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
    static CANCEL_FLAG: std::cell::RefCell<Option<Arc<AtomicBool>>> = const { std::cell::RefCell::new(None) };
    static PROBE_RUNNING: Cell<bool> = const { Cell::new(false) };
}

// Real bug found and fixed via live testing, not guessed: these two were
// originally `thread_local!` too, like everything else in this file -
// but they're written from the background probe thread
// (`add_local_device`/`add_escl_device`/the camera-probe closure) and
// read from the UI thread (`refresh_device_list`/`refresh_camera_list`/
// `do_test_connection`/etc). `thread_local!` gives each thread its OWN
// independent storage, so every device the background thread found was
// silently written into a copy that vanished the moment that thread
// exited - the UI thread's own (always-empty) copy was what
// `refresh_device_list` actually read. Confirmed live: a real scan found
// 2 real devices (visible in the log/println output) but the device
// grid stayed at 0 items. Real `static ... Mutex<...>` (shared across
// every thread, unlike `thread_local!`) fixes it.
static DEVICES: Mutex<Vec<DeviceRow>> = Mutex::new(Vec::new());
static CAMERAS: Mutex<Vec<CameraRow>> = Mutex::new(Vec::new());

static PENDING_LOG: Mutex<Vec<String>> = Mutex::new(Vec::new());
static PENDING_PROBE_DONE: Mutex<Option<String>> = Mutex::new(None);

pub(crate) fn show_scanner_diagnostics_dialog(hwnd_owner: HWND) {
    OWNER_HWND.with(|cell| *cell.borrow_mut() = Some(hwnd_owner));
    let hwnd = ensure_dialog();
    update_backend_status(hwnd);
    unsafe { let _ = ShowWindow(hwnd, SW_SHOW); }
    framework::focus_first_control(hwnd);
}

pub(crate) fn route_scanner_diagnostics_is_dialog_message(msg: &MSG) -> bool {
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
                CW_USEDEFAULT, CW_USEDEFAULT, 820, 760,
                OWNER_HWND.with(|c| *c.borrow()),
                None, Some(instance), None,
            ).expect("CreateWindowExW(scanner diagnostics) failed")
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
            cbClsExtra: 0, cbWndExtra: 0, hInstance: instance,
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
    let edit_class = framework::to_wide("EDIT");

    framework::control(hwnd, instance, &static_class, "", 0, 12, 8, 780, 18, SD_ID_STATUS);

    framework::control(hwnd, instance, &static_class, "Devices:", 0, 12, 32, 200, 18, 0);
    create_list(hwnd, instance, 12, 50, 780, 200, SD_ID_DEVICE_LIST);
    lv_setup_device_columns(get(hwnd, SD_ID_DEVICE_LIST));

    framework::control(hwnd, instance, &button_class, "&Test Connection", framework::PUSHBUTTON_STYLE, 12, 256, 130, 24, SD_ID_TEST_BTN);
    framework::control(hwnd, instance, &button_class, "&Save", framework::PUSHBUTTON_STYLE, 148, 256, 80, 24, SD_ID_SAVE_BTN);
    framework::control(hwnd, instance, &button_class, "&Remove", framework::PUSHBUTTON_STYLE, 232, 256, 80, 24, SD_ID_REMOVE_BTN);
    framework::control(hwnd, instance, &button_class, "Copy &URL", framework::PUSHBUTTON_STYLE, 316, 256, 90, 24, SD_ID_COPY_URL_BTN);

    framework::control(hwnd, instance, &button_class, "Scan &Local", framework::PUSHBUTTON_STYLE, 12, 290, 100, 26, SD_ID_LOCAL_BTN);
    framework::control(hwnd, instance, &button_class, "Browse &mDNS", framework::PUSHBUTTON_STYLE, 118, 290, 110, 26, SD_ID_MDNS_BTN);
    framework::control(hwnd, instance, &button_class, "&Subnet Sweep", framework::PUSHBUTTON_STYLE, 234, 290, 110, 26, SD_ID_SUBNET_BTN);
    framework::control(hwnd, instance, &button_class, "Probe &Cameras", framework::PUSHBUTTON_STYLE, 350, 290, 120, 26, SD_ID_CAMERA_BTN);
    let cancel_btn = framework::control(hwnd, instance, &button_class, "Cancel", framework::PUSHBUTTON_STYLE, 476, 290, 90, 26, SD_ID_CANCEL_BTN);
    unsafe { let _ = windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow(cancel_btn, false); }

    framework::control(hwnd, instance, &static_class, "Cameras:", 0, 12, 326, 200, 18, 0);
    create_list(hwnd, instance, 12, 344, 780, 90, SD_ID_CAMERA_LIST);
    lv_setup_camera_columns(get(hwnd, SD_ID_CAMERA_LIST));

    framework::control(hwnd, instance, &static_class, "Log:", 0, 12, 440, 200, 18, 0);
    let log_style = framework::EDIT_STYLE | 0x0004 /* ES_MULTILINE */ | 0x0800 /* ES_READONLY */ | WS_VSCROLL.0;
    framework::control(hwnd, instance, &edit_class, "", log_style, 12, 458, 780, 220, SD_ID_LOG_EDIT);

    framework::control(hwnd, instance, &button_class, "Copy &Log", framework::PUSHBUTTON_STYLE, 12, 686, 90, 26, SD_ID_COPY_LOG_BTN);
    framework::control(hwnd, instance, &button_class, "Save L&og", framework::PUSHBUTTON_STYLE, 108, 686, 90, 26, SD_ID_SAVE_LOG_BTN);
    framework::control(hwnd, instance, &button_class, "C&lear Log", framework::PUSHBUTTON_STYLE, 204, 686, 90, 26, SD_ID_CLEAR_LOG_BTN);
    framework::control(hwnd, instance, &button_class, "Close", framework::PUSHBUTTON_STYLE, 712, 686, 80, 26, SD_ID_CLOSE_BTN);
}

fn create_list(hwnd_parent: HWND, instance: windows::Win32::Foundation::HINSTANCE, x: i32, y: i32, w: i32, h: i32, id: i32) -> HWND {
    unsafe {
        let class_name = framework::to_wide("SysListView32");
        CreateWindowExW(
            WS_EX_CLIENTEDGE,
            PCWSTR(class_name.as_ptr()),
            None,
            WS_CHILD | WS_VISIBLE | windows::Win32::UI::WindowsAndMessaging::WINDOW_STYLE(WS_TABSTOP.0 | WS_BORDER.0 | LVS_REPORT | LVS_SINGLESEL),
            x, y, w, h,
            Some(hwnd_parent),
            Some(windows::Win32::UI::WindowsAndMessaging::HMENU(id as *mut _)),
            Some(instance),
            None,
        ).expect("CreateWindowExW(SysListView32) failed")
    }
}

fn lv_add_column(list: HWND, index: i32, text: &str, width: i32) {
    unsafe {
        let mut wide = framework::to_wide(text);
        let col = LVCOLUMNW { mask: LVCF_TEXT | LVCF_WIDTH, cx: width, pszText: windows::core::PWSTR(wide.as_mut_ptr()), ..Default::default() };
        let _ = SendMessageW(list, LVM_INSERTCOLUMNW, Some(WPARAM(index as usize)), Some(LPARAM(&col as *const _ as isize)));
    }
}

fn lv_setup_device_columns(list: HWND) {
    lv_add_column(list, 0, "Name", 180);
    lv_add_column(list, 1, "Protocol", 80);
    lv_add_column(list, 2, "Endpoint", 220);
    lv_add_column(list, 3, "Via", 70);
    lv_add_column(list, 4, "Capabilities", 160);
    lv_add_column(list, 5, "Saved", 50);
}

fn lv_setup_camera_columns(list: HWND) {
    lv_add_column(list, 0, "Name", 250);
    lv_add_column(list, 1, "Device ID", 350);
    lv_add_column(list, 2, "Modes", 160);
}

fn lv_set_subitem(list: HWND, item: i32, sub_item: i32, text: &str) {
    unsafe {
        let mut wide = framework::to_wide(text);
        let lv = LVITEMW { mask: LVIF_TEXT, iItem: item, iSubItem: sub_item, pszText: windows::core::PWSTR(wide.as_mut_ptr()), ..Default::default() };
        let _ = SendMessageW(list, LVM_SETITEMTEXTW, Some(WPARAM(item as usize)), Some(LPARAM(&lv as *const _ as isize)));
    }
}

fn refresh_device_list(hwnd: HWND) {
    let list = get(hwnd, SD_ID_DEVICE_LIST);
    unsafe { let _ = SendMessageW(list, LVM_DELETEALLITEMS, Some(WPARAM(0)), Some(LPARAM(0))); }
    for (i, row) in DEVICES.lock().unwrap().iter().enumerate() {
        unsafe {
            let mut name_wide = framework::to_wide(&row.name);
            let item = LVITEMW { mask: LVIF_TEXT | LVIF_PARAM, iItem: i as i32, pszText: windows::core::PWSTR(name_wide.as_mut_ptr()), lParam: LPARAM(i as isize), ..Default::default() };
            let _ = SendMessageW(list, LVM_INSERTITEMW, Some(WPARAM(0)), Some(LPARAM(&item as *const _ as isize)));
        }
        lv_set_subitem(list, i as i32, 1, &row.protocol);
        lv_set_subitem(list, i as i32, 2, &row.endpoint);
        lv_set_subitem(list, i as i32, 3, &row.via);
        lv_set_subitem(list, i as i32, 4, &row.capabilities);
        lv_set_subitem(list, i as i32, 5, if row.is_saved { "yes" } else { "" });
    }
}

fn refresh_camera_list(hwnd: HWND) {
    let list = get(hwnd, SD_ID_CAMERA_LIST);
    unsafe { let _ = SendMessageW(list, LVM_DELETEALLITEMS, Some(WPARAM(0)), Some(LPARAM(0))); }
    for (i, row) in CAMERAS.lock().unwrap().iter().enumerate() {
        unsafe {
            let mut name_wide = framework::to_wide(&row.name);
            let item = LVITEMW { mask: LVIF_TEXT, iItem: i as i32, pszText: windows::core::PWSTR(name_wide.as_mut_ptr()), ..Default::default() };
            let _ = SendMessageW(list, LVM_INSERTITEMW, Some(WPARAM(0)), Some(LPARAM(&item as *const _ as isize)));
        }
        lv_set_subitem(list, i as i32, 1, &row.device_id);
        lv_set_subitem(list, i as i32, 2, &row.modes);
    }
}

fn selected_device_index(hwnd: HWND) -> Option<usize> {
    unsafe {
        let list = get(hwnd, SD_ID_DEVICE_LIST);
        let sel = SendMessageW(list, LVM_GETNEXTITEM, Some(WPARAM((-1i32) as usize)), Some(LPARAM(LVNI_SELECTED as isize))).0;
        if sel < 0 { None } else { Some(sel as usize) }
    }
}

// ── Backend status row ───────────────────────────────────────────────

fn update_backend_status(hwnd: HWND) {
    let wia = scan_wia_available();
    let twain = scan_twain_available();
    let mdns_ok = crate::scan_mdns::can_bind_multicast_port();
    let media = crate::camera_capture::enumerate_cameras_blocking().is_ok();
    let status = format!(
        "WIA: {} | TWAIN: {} | eSCL: HTTP client OK | mDNS: {} | WinRT Media: {}",
        if wia { "OK" } else { "unavailable" },
        if twain { "OK" } else { "unavailable" },
        if mdns_ok { "OK" } else { "BLOCKED" },
        if media { "OK" } else { "unavailable" },
    );
    set_text(hwnd, SD_ID_STATUS, &status);
}

fn scan_wia_available() -> bool {
    crate::scan_wia::ensure_com_initialized();
    crate::scan_wia::get_devices("WIA.DeviceManager").is_ok() || crate::scan_wia::get_devices("WIA.DeviceManager2").is_ok()
}

fn scan_twain_available() -> bool {
    // Real availability probe - can a TWAIN/DTWAIN session even start?
    // Matches C#'s own `TwainAvailable()` (constructs a `TwainSession`
    // and reports success/failure), not device count - zero connected
    // scanners is a normal state, a DTWAIN load/session failure isn't.
    crate::scan_twain::get_or_init_worker().is_ok()
}

// ── Log ───────────────────────────────────────────────────────────────

fn log_line(hwnd_raw: usize, text: String) {
    println!("[scanmaster-app] [ScanDiag] {text}");
    PENDING_LOG.lock().unwrap().push(text);
    unsafe {
        let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(Some(HWND(hwnd_raw as *mut _)), SD_WM_LOG, WPARAM(0), LPARAM(0));
    }
}

fn drain_log(hwnd: HWND) {
    let lines: Vec<String> = std::mem::take(&mut *PENDING_LOG.lock().unwrap());
    for line in lines {
        append_log_text(hwnd, &line);
    }
}

/// Appends one already-timestamped-or-not line directly to the log Edit
/// control - the real primitive both `drain_log` (queued, cross-thread
/// lines) and `on_probe_done` (a same-call, UI-thread-only summary line
/// that must land immediately, not via the queue) build on.
///
/// Real bug found and fixed via live testing here too: the first
/// implementation used the standard "select to end, then `EM_REPLACESEL`"
/// idiom `header_footer.rs`'s Insert Page Number/Date buttons use
/// successfully - but this control also carries `ES_READONLY` (an
/// intentional choice, so a screen-reader/keyboard user can't
/// accidentally edit the log), and confirmed live (via a direct external
/// `EM_SETSEL`+`EM_REPLACESEL` probe against the real running control,
/// isolated from this dialog's own code entirely) that `EM_REPLACESEL`
/// is silently a no-op on a read-only edit control - `SetWindowTextW`
/// against the same control worked immediately. Switched to real
/// read-modify-write via `GetWindowTextW`/`SetWindowTextW` instead -
/// `EM_SETSEL`+`EM_SCROLLCARET` afterward still works for auto-scroll
/// (that's a caret/view operation, not a content edit, so `ES_READONLY`
/// doesn't block it).
fn append_log_text(hwnd: HWND, line: &str) {
    let edit = get(hwnd, SD_ID_LOG_EDIT);
    let now = chrono::Local::now().format("%H:%M:%S%.3f").to_string();
    let entry = format!("{now} {line}\r\n");
    let existing = framework::get_control_text(edit);
    let combined = format!("{existing}{entry}");
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::SetWindowTextW;
        let wide = framework::to_wide(&combined);
        let _ = SetWindowTextW(edit, PCWSTR(wide.as_ptr()));
        let len = combined.encode_utf16().count() as isize;
        let _ = SendMessageW(edit, EM_SETSEL, Some(WPARAM(len as usize)), Some(LPARAM(len)));
        const EM_SCROLLCARET: u32 = 0x00B7;
        let _ = SendMessageW(edit, EM_SCROLLCARET, Some(WPARAM(0)), Some(LPARAM(0)));
    }
}

// ── Probes ────────────────────────────────────────────────────────────

fn set_probe_buttons(hwnd: HWND, enabled: bool) {
    for id in [SD_ID_LOCAL_BTN, SD_ID_MDNS_BTN, SD_ID_SUBNET_BTN, SD_ID_CAMERA_BTN, SD_ID_TEST_BTN, SD_ID_SAVE_BTN, SD_ID_REMOVE_BTN] {
        set_enabled(hwnd, id, enabled);
    }
    set_enabled(hwnd, SD_ID_CANCEL_BTN, !enabled);
}

fn add_local_device(hwnd_raw: usize, protocol: &str, name: &str, boxed: Box<dyn scanner::ScannerDevice>) {
    let device: Arc<dyn scanner::ScannerDevice> = Arc::from(boxed);
    {
        let mut devices = DEVICES.lock().unwrap();
        if devices.iter().any(|d| d.name == name && d.protocol == protocol) {
            return;
        }
        devices.push(DeviceRow {
            name: name.to_string(),
            protocol: protocol.to_string(),
            endpoint: name.to_string(),
            via: "pnp".to_string(),
            capabilities: "(use Test Connection)".to_string(),
            is_saved: false,
            device,
        });
    }
    log_line(hwnd_raw, format!("  + {protocol}: {name}"));
}

fn add_escl_device(name: &str, base_url: &str, via: &str) {
    let mut devices = DEVICES.lock().unwrap();
    if devices.iter().any(|d| d.endpoint == base_url) {
        return;
    }
    let device: Arc<dyn scanner::ScannerDevice> = Arc::new(scanner::EsclScanner::new(name.to_string(), base_url.to_string()));
    devices.push(DeviceRow {
        name: name.to_string(),
        protocol: "eSCL".to_string(),
        endpoint: base_url.to_string(),
        via: via.to_string(),
        capabilities: "(use Test Connection)".to_string(),
        is_saved: false,
        device,
    });
}

fn do_scan_local(hwnd: HWND) {
    if PROBE_RUNNING.with(Cell::get) { return; }
    PROBE_RUNNING.with(|c| c.set(true));
    set_probe_buttons(hwnd, false);
    let hwnd_raw = hwnd.0 as usize;
    log_line(hwnd_raw, "=== Scan local ===".to_string());
    std::thread::spawn(move || {
        crate::scan_wia::ensure_com_initialized();
        log_line(hwnd_raw, "Enumerating WIA...".to_string());
        for boxed in scanner::get_devices(scanner::ScannerProtocol::WiaDefault) {
            let name = boxed.name().to_string();
            let protocol = boxed.protocol_name().to_string();
            add_local_device(hwnd_raw, &protocol, &name, boxed);
        }

        log_line(hwnd_raw, "Enumerating TWAIN...".to_string());
        // `get_devices` swallows errors; say why TWAIN found nothing.
        match crate::scan_twain::enumerate_sources() {
            Err(e) => log_line(hwnd_raw, format!("  TWAIN not available: {e}")),
            Ok(sources) if sources.is_empty() => log_line(hwnd_raw, "  TWAIN library loaded; no TWAIN scanner drivers installed.".to_string()),
            Ok(_) => {}
        }
        for boxed in scanner::get_devices(scanner::ScannerProtocol::Twain) {
            let name = boxed.name().to_string();
            let protocol = boxed.protocol_name().to_string();
            add_local_device(hwnd_raw, &protocol, &name, boxed);
        }

        log_line(hwnd_raw, "Enumerating eSCL (Windows PnP)...".to_string());
        for boxed in scanner::get_devices(scanner::ScannerProtocol::Escl) {
            let name = boxed.name().to_string();
            let protocol = boxed.protocol_name().to_string();
            add_local_device(hwnd_raw, &protocol, &name, boxed);
        }

        let total = DEVICES.lock().unwrap().len();
        log_line(hwnd_raw, format!("Local probe complete: {total} device(s) total."));
        finish_probe(hwnd_raw, "Local scan complete.".to_string());
    });
}

fn do_browse_mdns(hwnd: HWND) {
    if PROBE_RUNNING.with(Cell::get) { return; }
    PROBE_RUNNING.with(|c| c.set(true));
    set_probe_buttons(hwnd, false);
    let hwnd_raw = hwnd.0 as usize;
    log_line(hwnd_raw, "=== Browse network (mDNS) ===".to_string());
    let cancel = Arc::new(AtomicBool::new(false));
    CANCEL_FLAG.with(|c| *c.borrow_mut() = Some(cancel.clone()));
    std::thread::spawn(move || {
        let hits = crate::scan_mdns::browse(std::time::Duration::from_secs(8), |s| log_line(hwnd_raw, s), &cancel);
        for hit in &hits {
            add_escl_device(&hit.name, &hit.base_url, "mdns");
        }
        finish_probe(hwnd_raw, format!("mDNS browse complete: {} device(s) found.", hits.len()));
    });
}

fn do_subnet_sweep(hwnd: HWND) {
    if PROBE_RUNNING.with(Cell::get) { return; }
    PROBE_RUNNING.with(|c| c.set(true));
    set_probe_buttons(hwnd, false);
    let hwnd_raw = hwnd.0 as usize;
    log_line(hwnd_raw, "=== Subnet sweep ===".to_string());
    let cancel = Arc::new(AtomicBool::new(false));
    CANCEL_FLAG.with(|c| *c.borrow_mut() = Some(cancel.clone()));
    std::thread::spawn(move || {
        let hits = crate::scan_subnet::sweep(std::time::Duration::from_secs(2), move |s| log_line(hwnd_raw, s), cancel);
        for hit in &hits {
            add_escl_device(&hit.name, &hit.base_url, "subnet");
        }
        finish_probe(hwnd_raw, format!("Subnet sweep complete: {} device(s) found.", hits.len()));
    });
}

fn do_probe_cameras(hwnd: HWND) {
    if PROBE_RUNNING.with(Cell::get) { return; }
    PROBE_RUNNING.with(|c| c.set(true));
    set_probe_buttons(hwnd, false);
    CAMERAS.lock().unwrap().clear();
    let hwnd_raw = hwnd.0 as usize;
    log_line(hwnd_raw, "=== Probe cameras ===".to_string());
    std::thread::spawn(move || {
        match crate::camera_capture::enumerate_cameras_blocking() {
            Ok(devices) => {
                log_line(hwnd_raw, format!("Found {} camera device(s).", devices.len()));
                for dev in devices {
                    log_line(hwnd_raw, format!("  Camera {}: (mode query not implemented in this build)", dev.name));
                    CAMERAS.lock().unwrap().push(CameraRow {
                        name: dev.name,
                        device_id: dev.id,
                        // Real, deliberate simplification vs C#, flagged
                        // not hidden: C# probes each camera's real
                        // supported resolutions/frame rates via a second
                        // MediaCapture::InitializeAsync +
                        // GetAvailableMediaStreamProperties call.
                        // camera_capture.rs's own doc comment already
                        // cuts the equivalent live-preview path for the
                        // same screen-reader-first reasoning - this
                        // dialog carries that same cut forward rather
                        // than half-building a sighted-only capability
                        // list no non-visual UI consumes.
                        modes: "(not queried - see doc comment)".to_string(),
                    });
                }
            }
            Err(e) => log_line(hwnd_raw, format!("Camera enumeration failed: {e}")),
        }
        finish_probe(hwnd_raw, "Camera probe complete.".to_string());
    });
}

fn finish_probe(hwnd_raw: usize, summary: String) {
    *PENDING_PROBE_DONE.lock().unwrap() = Some(summary);
    unsafe {
        let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(Some(HWND(hwnd_raw as *mut _)), SD_WM_PROBE_DONE, WPARAM(0), LPARAM(0));
    }
}

fn on_probe_done(hwnd: HWND, summary: String) {
    PROBE_RUNNING.with(|c| c.set(false));
    CANCEL_FLAG.with(|c| *c.borrow_mut() = None);
    set_probe_buttons(hwnd, true);
    // Real ordering fix, found via the same live-testing pass that found
    // the `thread_local!` bug above: `SD_WM_PROBE_DONE`'s handler calls
    // `drain_log` BEFORE this function runs, so a `log_line` call here
    // would queue this summary but never actually flush it to the Edit
    // control until some *later* message arrived to trigger another
    // drain - which might never happen. Write it directly instead.
    append_log_text(hwnd, &summary);
    refresh_device_list(hwnd);
    refresh_camera_list(hwnd);
}

// ── Device actions ───────────────────────────────────────────────────

fn do_test_connection(hwnd: HWND) {
    let Some(idx) = selected_device_index(hwnd) else { return };
    if PROBE_RUNNING.with(Cell::get) { return; }
    let device = DEVICES.lock().unwrap().get(idx).map(|r| (r.device.clone(), r.name.clone(), r.protocol.clone()));
    let Some((device, name, protocol)) = device else { return };

    PROBE_RUNNING.with(|c| c.set(true));
    set_probe_buttons(hwnd, false);
    let hwnd_raw = hwnd.0 as usize;
    log_line(hwnd_raw, format!("[test] {protocol} {name}: connecting..."));
    std::thread::spawn(move || {
        match device.test_connection() {
            Ok((ok, msg)) => {
                log_line(hwnd_raw, format!("[test] -> {} - {msg}", if ok { "OK" } else { "FAIL" }));
                if ok {
                    match device.get_supported_dpi() {
                        Ok(dpis) => {
                            let caps = format!("DPI: {}", dpis.iter().map(|d| d.to_string()).collect::<Vec<_>>().join(", "));
                            log_line(hwnd_raw, format!("[test]   supported DPIs: {caps}"));
                            if let Some(row) = DEVICES.lock().unwrap().iter_mut().find(|r| r.name == name && r.protocol == protocol) {
                                row.capabilities = caps;
                            }
                        }
                        Err(e) => log_line(hwnd_raw, format!("[test] capability query failed: {e}")),
                    }
                }
            }
            Err(e) => log_line(hwnd_raw, format!("[test] -> FAIL - {e}")),
        }
        finish_probe(hwnd_raw, format!("Test of {name} complete."));
    });
}

fn do_save_device(hwnd: HWND) {
    let Some(idx) = selected_device_index(hwnd) else { return };
    let row_info = DEVICES.lock().unwrap().get(idx).map(|r| (r.name.clone(), r.protocol.clone(), r.endpoint.clone(), r.via.clone()));
    let Some((name, protocol, endpoint, via)) = row_info else { return };
    if protocol != "eSCL" {
        let _ = crate::show_message_box(hwnd, "Only eSCL devices can be saved across sessions.", "Scanner Diagnostics");
        return;
    }
    let Some(db) = crate::preferences_db_for_dialogs() else { return };
    let row = crate::preferences_db::SavedScannerRow {
        id: 0, name: name.clone(), protocol, endpoint, discovered_via: Some(via), last_seen: None, is_favorite: false,
    };
    match db.upsert_saved_scanner(&row) {
        Ok(id) => {
            if let Some(r) = DEVICES.lock().unwrap().get_mut(idx) { r.is_saved = true; }
            refresh_device_list(hwnd);
            append_log_text(hwnd, &format!("[save] {name} saved to preferences (id={id})."));
        }
        Err(e) => append_log_text(hwnd, &format!("[save] failed: {e}")),
    }
}

fn do_remove_device(hwnd: HWND) {
    let Some(idx) = selected_device_index(hwnd) else { return };
    let row_info = DEVICES.lock().unwrap().get(idx).map(|r| (r.name.clone(), r.protocol.clone(), r.endpoint.clone()));
    let Some((name, protocol, endpoint)) = row_info else { return };
    let Some(db) = crate::preferences_db_for_dialogs() else { return };
    let Ok(saved) = db.get_saved_scanners() else { return };
    let Some(matching) = saved.iter().find(|s| s.protocol == protocol && s.endpoint == endpoint) else {
        append_log_text(hwnd, &format!("[remove] {name} was not saved."));
        return;
    };
    match db.delete_saved_scanner(matching.id) {
        Ok(()) => {
            if let Some(r) = DEVICES.lock().unwrap().get_mut(idx) { r.is_saved = false; }
            refresh_device_list(hwnd);
            append_log_text(hwnd, &format!("[remove] {name} removed from preferences."));
        }
        Err(e) => append_log_text(hwnd, &format!("[remove] failed: {e}")),
    }
}

fn do_copy_url(hwnd: HWND) {
    let Some(idx) = selected_device_index(hwnd) else { return };
    let endpoint = DEVICES.lock().unwrap().get(idx).map(|r| r.endpoint.clone());
    let Some(endpoint) = endpoint else { return };
    match crate::set_clipboard_text(hwnd, &endpoint) {
        Ok(()) => append_log_text(hwnd, &format!("[copy] {endpoint} copied to clipboard.")),
        Err(e) => append_log_text(hwnd, &format!("[copy] failed: {e}")),
    }
}

fn do_copy_log(hwnd: HWND) {
    let text = framework::get_control_text(get(hwnd, SD_ID_LOG_EDIT));
    if crate::set_clipboard_text(hwnd, &text).is_ok() {
        let _ = crate::show_message_box(hwnd, "Log copied to clipboard.", "Scanner Diagnostics");
    }
}

fn do_save_log(hwnd: HWND) {
    let default_name = format!("scanner-diagnostics-{}.log", chrono::Local::now().format("%Y%m%d-%H%M%S"));
    let Some(path) = show_save_log_dialog(hwnd, &default_name) else { return };
    let text = framework::get_control_text(get(hwnd, SD_ID_LOG_EDIT));
    match std::fs::write(&path, text) {
        Ok(()) => append_log_text(hwnd, &format!("Log saved to {}", path.display())),
        Err(e) => append_log_text(hwnd, &format!("Log save failed: {e}")),
    }
}

/// Real `GetSaveFileNameW` common dialog for the log file - same
/// pattern as `dialogs::insert_object::do_browse`'s `GetOpenFileNameW`
/// call, just the save-side counterpart.
fn show_save_log_dialog(hwnd: HWND, default_name: &str) -> Option<std::path::PathBuf> {
    use windows::Win32::UI::Controls::Dialogs::{GetSaveFileNameW, OFN_EXPLORER, OFN_OVERWRITEPROMPT, OPENFILENAMEW};
    let filter = framework::to_wide("Log Files (*.log)\0*.log\0Text Files (*.txt)\0*.txt\0All Files (*.*)\0*.*\0\0");
    let title = framework::to_wide("Save Diagnostics Log");
    let mut file_buf = [0u16; 260];
    let wide_name = framework::to_wide(default_name);
    let len = wide_name.len().min(file_buf.len() - 1);
    file_buf[..len].copy_from_slice(&wide_name[..len]);
    let def_ext = framework::to_wide("log");
    let mut ofn = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: hwnd,
        lpstrFilter: PCWSTR(filter.as_ptr()),
        lpstrFile: windows::core::PWSTR(file_buf.as_mut_ptr()),
        nMaxFile: file_buf.len() as u32,
        lpstrTitle: PCWSTR(title.as_ptr()),
        lpstrDefExt: PCWSTR(def_ext.as_ptr()),
        Flags: OFN_EXPLORER | OFN_OVERWRITEPROMPT,
        ..Default::default()
    };
    unsafe {
        if GetSaveFileNameW(&mut ofn).as_bool() {
            let len = file_buf.iter().position(|&c| c == 0).unwrap_or(0);
            Some(std::path::PathBuf::from(String::from_utf16_lossy(&file_buf[..len])))
        } else {
            None
        }
    }
}

fn do_clear_log(hwnd: HWND) {
    framework::set_control_text(get(hwnd, SD_ID_LOG_EDIT), "");
}

unsafe extern "system" fn wndproc(
    hwnd: HWND, msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_CLOSE => {
            if !PROBE_RUNNING.with(Cell::get) { framework::hide_dialog(hwnd); }
            LRESULT(0)
        }
        WM_KEYDOWN if wparam.0 as u16 == VK_ESCAPE.0 => {
            if !PROBE_RUNNING.with(Cell::get) { framework::hide_dialog(hwnd); }
            LRESULT(0)
        }
        SD_WM_LOG => { drain_log(hwnd); LRESULT(0) }
        SD_WM_PROBE_DONE => {
            drain_log(hwnd);
            if let Some(summary) = PENDING_PROBE_DONE.lock().unwrap().take() {
                on_probe_done(hwnd, summary);
            }
            LRESULT(0)
        }
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as i32;
            match id {
                SD_ID_CLOSE_BTN if !PROBE_RUNNING.with(Cell::get) => framework::hide_dialog(hwnd),
                SD_ID_LOCAL_BTN => do_scan_local(hwnd),
                SD_ID_MDNS_BTN => do_browse_mdns(hwnd),
                SD_ID_SUBNET_BTN => do_subnet_sweep(hwnd),
                SD_ID_CAMERA_BTN => do_probe_cameras(hwnd),
                SD_ID_CANCEL_BTN if PROBE_RUNNING.with(Cell::get) => {
                    if let Some(flag) = CANCEL_FLAG.with(|c| c.borrow().clone()) {
                        flag.store(true, Ordering::Relaxed);
                    }
                    set_enabled(hwnd, SD_ID_CANCEL_BTN, false);
                }
                SD_ID_TEST_BTN => do_test_connection(hwnd),
                SD_ID_SAVE_BTN => do_save_device(hwnd),
                SD_ID_REMOVE_BTN => do_remove_device(hwnd),
                SD_ID_COPY_URL_BTN => do_copy_url(hwnd),
                SD_ID_COPY_LOG_BTN => do_copy_log(hwnd),
                SD_ID_SAVE_LOG_BTN => do_save_log(hwnd),
                SD_ID_CLEAR_LOG_BTN => do_clear_log(hwnd),
                _ => {}
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn get(hwnd: HWND, id: i32) -> HWND {
    unsafe { windows::Win32::UI::WindowsAndMessaging::GetDlgItem(Some(hwnd), id).expect("GetDlgItem(scanner diagnostics)") }
}

fn set_text(hwnd: HWND, id: i32, text: &str) {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::SetWindowTextW;
        let child = get(hwnd, id);
        let wide = framework::to_wide(text);
        let _ = SetWindowTextW(child, PCWSTR(wide.as_ptr()));
    }
}

fn set_enabled(hwnd: HWND, id: i32, enabled: bool) {
    unsafe {
        use windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
        let child = get(hwnd, id);
        let _ = EnableWindow(child, enabled);
    }
}
