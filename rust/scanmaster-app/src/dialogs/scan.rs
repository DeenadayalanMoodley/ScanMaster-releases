//! Scan dialog - real port of `legacy/ScanMaster.App/Dialogs/ScanDialog.xaml.cs`.
//!
//! Native Win32 dialog: device picker (WIA/TWAIN/eSCL), operation mode
//! (Scan Only / Scan + OCR / OCR Only), DPI, color mode, OCR engine +
//! language selection, scan mode (Single / ADF / Manual / Timed), insert
//! position, a Scan button, and a post-scan preview.
//!
//! **Real gap fixed**: device enumeration, DPI capability query, device
//! test, and scanning itself all used to run inline on the UI thread -
//! genuinely blocking the whole app for as long as a slow WIA/eSCL device
//! took to respond (C#'s original is fully `async`/`await`, never blocks).
//! Every one of those now runs on a background thread, reusing the same
//! `PostMessage`-based cross-thread reporting pattern established in
//! `dialogs::scanner_diagnostics`/`dialogs::plugin_manager` this session -
//! including that pattern's own hard-won lesson: shared state written by
//! a background thread and read by the UI thread must be a real
//! `static ... Mutex<...>`, never `thread_local!` (per-thread storage is
//! invisible across the thread boundary - a real bug found and fixed the
//! first time this pattern was built, not repeated here).
//!
//! **A second real, pre-existing bug found and fixed while wiring Test
//! Connection**: `scanner.rs`'s `WiaScanner::test_connection` was a
//! literal `TODO` stub always returning `Ok((true, "not yet fully
//! implemented"))`, while a genuinely real, working Connect()-based
//! implementation (`scan_wia::test_connection`) already existed one file
//! over and was simply never wired to the trait method. Fixed by wiring
//! it, not rewriting it.
//!
//! **Manual mode, a deliberate simplification vs C#**: C#'s "Manual
//! Multi-Page" swaps the Scan button for "Scan Next Page"/"Done" buttons
//! and pauses between pages. This port treats Manual identically to
//! Single (click Scan once per page) - the same end-user workflow, one
//! fewer state machine, flagged here rather than silently narrowed.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{COLOR_BTNFACE, GetSysColorBrush};
use windows::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, VK_ESCAPE};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, IsDialogMessageW, MSG, PostMessageW, RegisterClassW,
    SendMessageW, ShowWindow, CW_USEDEFAULT, IDC_ARROW, LoadCursorW, SW_SHOW,
    WINDOW_STYLE, WNDCLASSW, WM_CLOSE, WM_COMMAND, WM_KEYDOWN, WS_CAPTION, WS_EX_CONTROLPARENT,
    WS_EX_DLGMODALFRAME, WS_POPUPWINDOW, WS_SYSMENU,
};

use super::framework;
use crate::driver_call;
use crate::scanner::{self, ColorMode, InsertPosition, ScanMode, ScanOperation, ScannedPage, ScannerProtocol};

pub(crate) const WINDOW_CLASS_NAME: &str = "ScanMasterScanDialogClass";
pub(crate) const WINDOW_TITLE: &str = "Scan";

pub(crate) const SCAN_ID_DRIVER_COMBO: i32 = 6001;
pub(crate) const SCAN_ID_DEVICE_COMBO: i32 = 6002;
pub(crate) const SCAN_ID_OPERATION_COMBO: i32 = 6003;
pub(crate) const SCAN_ID_DPI_COMBO: i32 = 6004;
pub(crate) const SCAN_ID_COLOR_COMBO: i32 = 6005;
pub(crate) const SCAN_ID_MODE_COMBO: i32 = 6006;
pub(crate) const SCAN_ID_OCR_ENGINE_COMBO: i32 = 6007;
pub(crate) const SCAN_ID_OCR_LANG_COMBO: i32 = 6008;
pub(crate) const SCAN_ID_INSERT_COMBO: i32 = 6009;
pub(crate) const SCAN_ID_NEW_DOC_CHECK: i32 = 6010;
pub(crate) const SCAN_ID_REFRESH_BTN: i32 = 6011;
pub(crate) const SCAN_ID_SCAN_BTN: i32 = 6012;
pub(crate) const SCAN_ID_STATUS: i32 = 6013;
pub(crate) const SCAN_ID_TEST_BTN: i32 = 6014;
pub(crate) const SCAN_ID_CANCEL_BTN: i32 = 6015;
pub(crate) const SCAN_ID_TIMED_SECONDS_EDIT: i32 = 6016;
pub(crate) const SCAN_ID_PREVIEW: i32 = 6017;
pub(crate) const SCAN_ID_CLOSE_BTN: i32 = 2;

const SCAN_WM_STATUS: u32 = 0x8060;
const SCAN_WM_DEVICES_DONE: u32 = 0x8061;
const SCAN_WM_DPI_DONE: u32 = 0x8062;
const SCAN_WM_TEST_DONE: u32 = 0x8063;
const SCAN_WM_PAGE_DONE: u32 = 0x8064;
const SCAN_WM_SCAN_DONE: u32 = 0x8065;

thread_local! {
    static DIALOG: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
    static OWNER_HWND: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
}

// Written by background worker threads, read by the UI thread - real
// `Mutex`-backed statics, not `thread_local!` (see this module's own doc
// comment for why that distinction matters; it's a real bug this
// codebase already hit once this session).
static DEVICES: Mutex<Vec<DeviceEntry>> = Mutex::new(Vec::new());
static PENDING_STATUS: Mutex<Option<String>> = Mutex::new(None);
static PENDING_DEVICES_READY: Mutex<bool> = Mutex::new(false);
static PENDING_DPI: Mutex<Option<Vec<i32>>> = Mutex::new(None);
static PENDING_TEST: Mutex<Option<String>> = Mutex::new(None);
static PENDING_PAGES: Mutex<Vec<ScannedPage>> = Mutex::new(Vec::new());
static SCAN_CANCEL: Mutex<Option<Arc<AtomicBool>>> = Mutex::new(None);
/// Something the scan thread wants heard, not only shown: said by the window's thread when it next
/// shows the status (the status line is not read out by a screen reader).
static PENDING_SPEECH: Mutex<Option<String>> = Mutex::new(None);
static WORKER_RUNNING: Mutex<bool> = Mutex::new(false);
/// Preferences > Scanning > "Scan in background": the dialog closes while
/// the scan runs and the result is announced.
static SCANNING_IN_BACKGROUND: AtomicBool = AtomicBool::new(false);
static LAST_STATUS: Mutex<String> = Mutex::new(String::new());
/// A scan started by the global scan key: hidden, one page, read, and announced as "Page N ready to read."
static QUICK_SCAN: AtomicBool = AtomicBool::new(false);
/// The picture of the page the quick scan just added, for the sentence about its barcodes.
static QUICK_LAST_IMAGE: Mutex<Vec<u8>> = Mutex::new(Vec::new());
/// OCR engine + language for the running "Scan + OCR" job (`None` = Scan
/// Only). Read by the worker thread, so a real static, not thread_local.
static SCAN_OCR: Mutex<Option<(scanner::OcrEngine, String, scanner::CloudOcrKeys)>> = Mutex::new(None);
/// The page clean-up chosen in Preferences > Scanning, and the scan's dpi,
/// for the worker thread.
static SCAN_PROCESSING: Mutex<Option<(crate::image_processing::ScanProcessing, u32)>> = Mutex::new(None);

#[derive(Clone)]
struct DeviceEntry {
    name: String,
    protocol: String,
}

pub(crate) fn show_scan_dialog(hwnd_owner: HWND, operation: ScanOperation, insert_pos: InsertPosition) -> Option<()> {
    OWNER_HWND.with(|cell| *cell.borrow_mut() = Some(hwnd_owner));
    // Each time the dialog opens starts a new batch for File > Batch Report.
    crate::batch_log::begin("Scan");
    let first_open = DIALOG.with(|cell| cell.borrow().is_none());
    let hwnd = ensure_dialog();
    if first_open {
        apply_saved_defaults(hwnd);
    }
    set_combo_sel(hwnd, SCAN_ID_OPERATION_COMBO, match operation {
        ScanOperation::Scan => 0,
        ScanOperation::ScanOcr => 1,
        ScanOperation::Ocr => 2,
    });
    // Caller-supplied insert position (from the menu command that opened
    // this dialog) takes priority over the saved Preferences default -
    // matches the operation combo's own precedence right above.
    set_combo_sel(hwnd, SCAN_ID_INSERT_COMBO, match insert_pos {
        InsertPosition::After => 0,
        InsertPosition::Before => 1,
        InsertPosition::Begin => 2,
        InsertPosition::End => 3,
    });
    set_control_text(hwnd, SCAN_ID_SCAN_BTN, "&Scan");
    start_refresh_devices(hwnd);
    framework::place_dialog(hwnd);
    unsafe { let _ = ShowWindow(hwnd, SW_SHOW); }
    framework::focus_first_control(hwnd);
    None
}

/// The global scan key (see `crate::global_scan`): scans one page with the Preferences > Scanning settings without
/// showing the Scan window, reads it and adds it to the open document.
pub(crate) fn quick_scan(owner: HWND) {
    if *WORKER_RUNNING.lock().unwrap() || QUICK_SCAN.load(Ordering::SeqCst) {
        crate::announce_for_screen_reader("A scan is already running.".to_string());
        return;
    }
    OWNER_HWND.with(|cell| *cell.borrow_mut() = Some(owner));
    let first_open = DIALOG.with(|cell| cell.borrow().is_none());
    let hwnd = ensure_dialog();
    if unsafe { windows::Win32::UI::WindowsAndMessaging::IsWindowVisible(hwnd).as_bool() } {
        crate::announce_for_screen_reader("The Scan window is open. Use its Scan button.".to_string());
        return;
    }
    crate::batch_log::begin("Scan");
    if first_open {
        apply_saved_defaults(hwnd);
    }
    let scan_only = crate::preferences_db_for_dialogs().and_then(|db| db.get_setting("prefs.scan_operation")).as_deref() == Some("scan");
    set_combo_sel(hwnd, SCAN_ID_OPERATION_COMBO, if scan_only { 0 } else { 1 });
    set_combo_sel(hwnd, SCAN_ID_MODE_COMBO, 0);
    QUICK_SCAN.store(true, Ordering::SeqCst);
    QUICK_LAST_IMAGE.lock().unwrap().clear();
    crate::announce_for_screen_reader("Scanning.".to_string());
    start_refresh_devices(hwnd);
}

pub(crate) fn route_scan_is_dialog_message(msg: &MSG) -> bool {
    DIALOG.with(|cell| {
        cell.borrow().map(|hwnd| unsafe { IsDialogMessageW(hwnd, msg).as_bool() }).unwrap_or(false)
    })
}

fn ensure_dialog() -> HWND {
    DIALOG.with(|cell| {
        if let Some(hwnd) = *cell.borrow() { return hwnd; }
        let instance = framework::module_handle();
        register_scan_class(instance);
        let class_w = framework::to_wide(WINDOW_CLASS_NAME);
        let title_w = framework::to_wide(WINDOW_TITLE);
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_DLGMODALFRAME | WS_EX_CONTROLPARENT,
                PCWSTR(class_w.as_ptr()), PCWSTR(title_w.as_ptr()),
                WS_CAPTION | WS_SYSMENU | WS_POPUPWINDOW | WINDOW_STYLE(0),
                CW_USEDEFAULT, CW_USEDEFAULT, 720, 460,
                OWNER_HWND.with(|c| *c.borrow()),
                None, Some(instance), None,
            ).expect("CreateWindowExW(scan) failed")
        };
        create_scan_controls(hwnd, instance);
        *cell.borrow_mut() = Some(hwnd);
        hwnd
    })
}

fn register_scan_class(instance: windows::Win32::Foundation::HINSTANCE) {
    let class_w = framework::to_wide(WINDOW_CLASS_NAME);
    unsafe {
        let wc = WNDCLASSW {
            style: windows::Win32::UI::WindowsAndMessaging::WNDCLASS_STYLES(0),
            lpfnWndProc: Some(scan_wndproc),
            cbClsExtra: 0, cbWndExtra: 0, hInstance: instance,
            hIcon: windows::Win32::UI::WindowsAndMessaging::HICON(std::ptr::null_mut()),
            hCursor: LoadCursorW(None, IDC_ARROW).expect("LoadCursorW"),
            hbrBackground: windows::Win32::Graphics::Gdi::HBRUSH(GetSysColorBrush(COLOR_BTNFACE).0),
            lpszMenuName: PCWSTR::null(), lpszClassName: PCWSTR(class_w.as_ptr()),
        };
        let _ = RegisterClassW(&wc);
    }
}

fn create_scan_controls(hwnd: HWND, instance: windows::Win32::Foundation::HINSTANCE) {
    let static_class = framework::to_wide("STATIC");
    let button_class = framework::to_wide("BUTTON");
    let combobox_class = framework::to_wide("COMBOBOX");
    let edit_class = framework::to_wide("EDIT");
    let combo_style = windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0 | 0x0003; // CBS_DROPDOWNLIST

    // Driver
    framework::control(hwnd, instance, &static_class, "&Driver:", 0, 12, 10, 60, 18, 0);
    let driver_combo = framework::control(hwnd, instance, &combobox_class, "", combo_style, 76, 8, 168, 200, SCAN_ID_DRIVER_COMBO);
    populate_combo(driver_combo, &["All scanners (recommended)", "WIA (Default)", "WIA 1", "WIA 2", "TWAIN", "eSCL (Network)"]);
    set_combo_sel(hwnd, SCAN_ID_DRIVER_COMBO, 0); // All scanners - real bug fixed: every other
    // combo in this dialog got an explicit default selection except this
    // one, so it rendered genuinely blank until the user picked something -
    // found via a real screenshot of the live dialog, not code review.

    // Device
    framework::control(hwnd, instance, &static_class, "De&vice:", 0, 250, 10, 46, 18, 0);
    let device_combo = framework::control(hwnd, instance, &combobox_class, "", combo_style, 298, 8, 168, 200, SCAN_ID_DEVICE_COMBO);
    // The rows are long ("... [recommended (Windows scanning, WIA)]"): let the open list be wider than the box.
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::SendMessageW;
        const CB_SETDROPPEDWIDTH: u32 = 0x0160;
        let _ = SendMessageW(device_combo, CB_SETDROPPEDWIDTH, Some(WPARAM(420)), Some(LPARAM(0)));
        let _ = SendMessageW(driver_combo, CB_SETDROPPEDWIDTH, Some(WPARAM(260)), Some(LPARAM(0)));
    }
    framework::control(hwnd, instance, &button_class, "&Refresh", framework::PUSHBUTTON_STYLE, 472, 8, 56, 22, SCAN_ID_REFRESH_BTN);
    framework::control(hwnd, instance, &button_class, "&Test", framework::PUSHBUTTON_STYLE, 532, 8, 50, 22, SCAN_ID_TEST_BTN);

    // Operation
    framework::control(hwnd, instance, &static_class, "&Operation:", 0, 12, 40, 70, 18, 0);
    let op_combo = framework::control(hwnd, instance, &combobox_class, "", combo_style, 86, 38, 150, 200, SCAN_ID_OPERATION_COMBO);
    populate_combo(op_combo, &["Scan Only", "Scan + OCR", "OCR Only"]);

    // DPI
    framework::control(hwnd, instance, &static_class, "D&PI:", 0, 250, 40, 30, 18, 0);
    let dpi_combo = framework::control(hwnd, instance, &combobox_class, "", combo_style, 282, 38, 80, 200, SCAN_ID_DPI_COMBO);
    populate_combo(dpi_combo, &["75", "100", "150", "200", "300", "400", "600", "800", "1200"]);
    set_combo_sel(hwnd, SCAN_ID_DPI_COMBO, 4); // 300 - real fallback until a real device query replaces it

    // Color mode
    framework::control(hwnd, instance, &static_class, "Colo&ur:", 0, 12, 70, 60, 18, 0);
    let color_combo = framework::control(hwnd, instance, &combobox_class, "", combo_style, 76, 68, 100, 200, SCAN_ID_COLOR_COMBO);
    populate_combo(color_combo, &["Color", "Grayscale", "Black & White"]);
    set_combo_sel(hwnd, SCAN_ID_COLOR_COMBO, 1); // Grayscale

    // Scan mode
    // Real layout bug fixed: label widths here used to be too narrow for
    // their own text ("Scan &mode:"/"&Countdown (s):" both got visually
    // clipped against the very next control), found via a real screenshot
    // of the live dialog, not just code review.
    framework::control(hwnd, instance, &static_class, "Scan &mode:", 0, 190, 70, 75, 18, 0);
    let mode_combo = framework::control(hwnd, instance, &combobox_class, "", combo_style, 268, 68, 100, 200, SCAN_ID_MODE_COMBO);
    populate_combo(mode_combo, &["Single Page", "ADF (Multi-page)", "Manual", "Timed"]);
    set_combo_sel(hwnd, SCAN_ID_MODE_COMBO, 0); // Single

    // OCR engine
    // Real layout bug fixed: both OCR labels were too narrow for their own
    // text ("OCR &engine:"/"OCR &language:" both clipped to just "OCR"),
    // found via a real screenshot of the live dialog.
    framework::control(hwnd, instance, &static_class, "OCR &engine:", 0, 12, 100, 90, 18, 0);
    let ocr_combo = framework::control(hwnd, instance, &combobox_class, "", combo_style, 106, 98, 120, 200, SCAN_ID_OCR_ENGINE_COMBO);
    populate_combo(ocr_combo, OCR_ENGINE_LABELS);
    // CB_SETDROPPEDWIDTH: the cloud engines' names are wider than the box.
    unsafe { SendMessageW(ocr_combo, 0x0160, Some(WPARAM(200)), None); }
    set_combo_sel(hwnd, SCAN_ID_OCR_ENGINE_COMBO, 0); // Windows

    // OCR language - real per-engine list (was the same hardcoded 10-code
    // list regardless of which OCR engine was selected above; see
    // `language_packs::installed_codes_for_engine`'s own doc comment).
    framework::control(hwnd, instance, &static_class, "OCR &language:", 0, 240, 100, 100, 18, 0);
    framework::control(hwnd, instance, &combobox_class, "",
        windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0 | 0x0002 /* CBS_DROPDOWN */,
        340, 98, 80, 200, SCAN_ID_OCR_LANG_COMBO);
    repopulate_lang_combo(hwnd, "Windows OCR");

    // Created after the OCR boxes above it: Tab follows the order of creation, and this one sits lower on the page.
    // Timed seconds
    framework::control(hwnd, instance, &static_class, "&Countdown (s):", 0, 330, 132, 100, 18, 0);
    framework::control(hwnd, instance, &edit_class, "5",
        windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0 | windows::Win32::UI::WindowsAndMessaging::WS_BORDER.0,
        434, 130, 40, 20, SCAN_ID_TIMED_SECONDS_EDIT);

    // Insert position
    framework::control(hwnd, instance, &static_class, "&Insert:", 0, 12, 130, 50, 18, 0);
    let insert_combo = framework::control(hwnd, instance, &combobox_class, "", combo_style, 66, 128, 100, 200, SCAN_ID_INSERT_COMBO);
    populate_combo(insert_combo, &["After current", "Before current", "At beginning", "At end"]);
    set_combo_sel(hwnd, SCAN_ID_INSERT_COMBO, 0); // After

    // New document checkbox
    // Real layout bug fixed: 100px was too narrow for the checkbox glyph +
    // "Ne&w document" text, clipping to "New docume" - found via a real
    // screenshot of the live dialog.
    framework::control(hwnd, instance, &button_class, "Ne&w document", framework::CHECKBOX_STYLE, 180, 130, 140, 20, SCAN_ID_NEW_DOC_CHECK);

    // Status
    framework::control(hwnd, instance, &static_class, "", 0, 12, 160, 456, 36, SCAN_ID_STATUS);

    // Preview (post-scan)
    framework::control(hwnd, instance, &static_class, "Preview:", 0, 480, 40, 60, 18, 0);
    // Real bug found and fixed while building Print Preview
    // (dialogs::print_preview): `SS_BITMAP` is `0x000E`, not `0x0002`
    // (which is actually `SS_RIGHT`) - the wrong value here meant this
    // control was never really a bitmap-type STATIC at all, so
    // `set_preview`'s `STM_SETIMAGE` call was silently a no-op the whole
    // time. Confirmed live: `STM_GETIMAGE` read back `0` immediately
    // after a same-process `STM_SETIMAGE` call with the wrong style bit,
    // and correctly read back the real bitmap handle once fixed.
    framework::control(hwnd, instance, &static_class, "", 0x000E /* SS_BITMAP */ | 0x0200 /* SS_CENTERIMAGE */ | 0x1000 /* SS_SUNKEN */,
        480, 60, 220, 240, SCAN_ID_PREVIEW);

    // Scan / Cancel / Close buttons
    framework::control(hwnd, instance, &button_class, "&Scan", framework::PUSHBUTTON_STYLE, 12, 380, 100, 28, SCAN_ID_SCAN_BTN);
    let cancel_btn = framework::control(hwnd, instance, &button_class, "Ca&ncel", framework::PUSHBUTTON_STYLE, 120, 380, 100, 28, SCAN_ID_CANCEL_BTN);
    unsafe { let _ = EnableWindow(cancel_btn, false); }
    framework::control(hwnd, instance, &button_class, "Close", framework::PUSHBUTTON_STYLE, 608, 380, 100, 28, SCAN_ID_CLOSE_BTN);
}

/// Real gap fixed: this dialog's own combo defaults (driver/DPI/color/
/// mode/insert), its "New document" checkbox, and its preview-pane
/// visibility used to always reset to hardcoded values every launch,
/// completely ignoring the Preferences > Scanning page a user had
/// already filled in and saved (`prefs.scan_*`, written by
/// `preferences.rs::save_all_settings` but never read anywhere -
/// confirmed by grep before this fix). Applied once, the first time the
/// dialog is created per app session - later opens keep whatever the
/// user last picked in the dialog itself, matching how every other combo
/// here already behaves across repeated opens.
fn apply_saved_defaults(hwnd: HWND) {
    let Some(db) = crate::preferences_db_for_dialogs() else { return };

    let driver = db.get_setting("prefs.scan_driver").unwrap_or_default().to_lowercase();
    set_combo_sel(hwnd, SCAN_ID_DRIVER_COMBO, if driver.contains("twain") { 4 }
        else if driver.contains("escl") { 5 }
        else if driver.contains("wia 2") { 3 }
        else if driver.contains("wia 1") { 2 }
        else if driver.contains("wia") { 1 }
        else { 0 });

    let dpi = db.get_setting_int("prefs.scan_dpi", 300).to_string();
    if let Some(idx) = ["75", "100", "150", "200", "300", "400", "600", "800", "1200"]
        .iter().position(|v| *v == dpi)
    {
        set_combo_sel(hwnd, SCAN_ID_DPI_COMBO, idx);
    }

    let color = db.get_setting("prefs.scan_color_mode").unwrap_or_default().to_lowercase();
    set_combo_sel(hwnd, SCAN_ID_COLOR_COMBO, if color.starts_with('b') || color.contains("black") { 2 }
        else if color.starts_with("gray") || color.starts_with("grey") { 1 }
        else { 0 });

    let mode = db.get_setting("prefs.scan_mode").unwrap_or_default().to_lowercase();
    set_combo_sel(hwnd, SCAN_ID_MODE_COMBO, if mode.contains("adf") { 1 }
        else if mode.contains("manual") { 2 }
        else if mode.contains("timed") { 3 }
        else { 0 });

    let insert = db.get_setting("prefs.scan_insert_pos").unwrap_or_default().to_lowercase();
    set_combo_sel(hwnd, SCAN_ID_INSERT_COMBO, if insert.starts_with("before") { 1 }
        else if insert.contains("begin") { 2 }
        else if insert.contains("end") { 3 }
        else { 0 });

    set_check(hwnd, SCAN_ID_NEW_DOC_CHECK, db.get_setting("prefs.scan_destination").as_deref() == Some("new"));

    let engine = db.get_setting("prefs.scan_ocr_engine").unwrap_or_default().to_lowercase();
    set_combo_sel(hwnd, SCAN_ID_OCR_ENGINE_COMBO, if engine.contains("tesseract") { 1 } else if engine.contains("paddle") { 2 } else { 0 });
    repopulate_lang_combo_from_current_engine(hwnd);
    if let Some(lang) = db.get_setting("prefs.scan_ocr_lang").filter(|l| !l.is_empty()) {
        select_lang_code(hwnd, &lang);
    }

    let show_preview = db.get_setting_bool("prefs.scan_preview", true);
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, ShowWindow, SW_SHOW, SW_HIDE};
        if let Ok(preview) = GetDlgItem(Some(hwnd), SCAN_ID_PREVIEW) {
            let _ = ShowWindow(preview, if show_preview { SW_SHOW } else { SW_HIDE });
        }
    }
}

fn set_check(hwnd: HWND, id: i32, on: bool) {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, BM_SETCHECK};
        use windows::Win32::UI::Controls::{BST_CHECKED, BST_UNCHECKED};
        if let Ok(child) = GetDlgItem(Some(hwnd), id) {
            let state = if on { BST_CHECKED } else { BST_UNCHECKED };
            let _ = SendMessageW(child, BM_SETCHECK, Some(WPARAM(state.0 as usize)), Some(LPARAM(0)));
        }
    }
}

fn get_check(hwnd: HWND, id: i32) -> bool {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, BM_GETCHECK};
        use windows::Win32::UI::Controls::BST_CHECKED;
        if let Ok(child) = GetDlgItem(Some(hwnd), id) {
            return SendMessageW(child, BM_GETCHECK, Some(WPARAM(0)), Some(LPARAM(0))).0 as u32 == BST_CHECKED.0 as u32;
        }
    }
    false
}

fn selected_protocol(hwnd: HWND) -> ScannerProtocol {
    match get_combo_sel(hwnd, SCAN_ID_DRIVER_COMBO) {
        0 => ScannerProtocol::All,
        1 => ScannerProtocol::WiaDefault,
        2 => ScannerProtocol::Wia1,
        3 => ScannerProtocol::Wia2,
        4 => ScannerProtocol::Twain,
        5 => ScannerProtocol::Escl,
        _ => ScannerProtocol::All,
    }
}

/// Real fix: device enumeration is a COM/HTTP call that can genuinely
/// block for seconds on a slow or unreachable device - runs on a
/// background thread now, reporting back via `SCAN_WM_DEVICES_DONE`
/// instead of blocking the UI thread the way this used to.
fn start_refresh_devices(hwnd: HWND) {
    let protocol = selected_protocol(hwnd);
    let hwnd_raw = hwnd.0 as usize;
    set_status(hwnd, "Searching for devices...");
    set_busy(hwnd, true);

    std::thread::spawn(move || {
        let devices = scanner::refresh_devices(protocol);
        let entries: Vec<DeviceEntry> = devices
            .iter()
            .map(|d| DeviceEntry { name: d.name().to_string(), protocol: d.protocol_name().to_string() })
            .collect();
        *DEVICES.lock().unwrap() = entries;
        *PENDING_DEVICES_READY.lock().unwrap() = true;
        unsafe { let _ = PostMessageW(Some(HWND(hwnd_raw as *mut _)), SCAN_WM_DEVICES_DONE, WPARAM(0), LPARAM(0)); }
    });
}

fn on_devices_done(hwnd: HWND) {
    set_busy(hwnd, false);
    let entries = DEVICES.lock().unwrap().clone();

    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, CB_RESETCONTENT, CB_ADDSTRING, CB_SETCURSEL};
        if let Ok(combo) = GetDlgItem(Some(hwnd), SCAN_ID_DEVICE_COMBO) {
            let _ = SendMessageW(combo, CB_RESETCONTENT, Some(WPARAM(0)), Some(LPARAM(0)));
            let labels = scanner::display_labels(&entries.iter().map(|e| (e.name.clone(), e.protocol.clone())).collect::<Vec<_>>());
            for display in &labels {
                let wide = framework::to_wide(&display);
                let _ = SendMessageW(combo, CB_ADDSTRING, Some(WPARAM(0)), Some(LPARAM(wide.as_ptr() as isize)));
            }
            if !entries.is_empty() {
                let _ = SendMessageW(combo, CB_SETCURSEL, Some(WPARAM(0)), Some(LPARAM(0)));
            }
        }
    }

    if QUICK_SCAN.load(Ordering::SeqCst) {
        if entries.is_empty() {
            QUICK_SCAN.store(false, Ordering::SeqCst);
            crate::announce_for_screen_reader("No scanner found. Check that it is switched on and connected, then press the scan key again.".to_string());
            return;
        }
        start_scan(hwnd);
        if !*WORKER_RUNNING.lock().unwrap() {
            QUICK_SCAN.store(false, Ordering::SeqCst);
            crate::announce_for_screen_reader("The scan could not start.".to_string());
        }
        return;
    }
    let user_refresh = USER_REFRESH.swap(false, Ordering::SeqCst);
    if entries.is_empty() {
        set_status(hwnd, "No devices found. Check connections and try Refresh.");
        if user_refresh {
            let _ = crate::show_message_box(hwnd, "No scanners found. Check the scanner is on and connected, then press Refresh.", "Scan");
        }
    } else {
        set_status(hwnd, &format!("Found {} device(s).", entries.len()));
        if user_refresh {
            framework::focus_control(hwnd, SCAN_ID_DEVICE_COMBO);
        }
        start_dpi_query(hwnd);
    }
}

/// Set when Refresh is pressed (not for the search when the dialog opens),
/// so the finished search moves focus to the device list.
static USER_REFRESH: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Real fix: the DPI combo used to be a static hardcoded list, never
/// actually asked the device what it supports. `ScannerDevice::
/// get_supported_dpi` is already real for eSCL (HTTP capabilities
/// fetch) and TWAIN (DTWAIN capability query); for WIA it's a documented
/// fallback list (querying `WIA_IPS_XRES`'s real range needs more COM
/// work than this pass covers - an honest fallback, not a lie, same as
/// `scanner.rs`'s own doc comment already flags). Runs on a background
/// thread since it's a real device round-trip.
fn start_dpi_query(hwnd: HWND) {
    let protocol = selected_protocol(hwnd);
    let device_idx = get_combo_sel(hwnd, SCAN_ID_DEVICE_COMBO);
    let hwnd_raw = hwnd.0 as usize;

    std::thread::spawn(move || {
        let devices = scanner::get_devices(protocol);
        let Some(device) = devices.get(device_idx) else { return };
        let dpi_values = device.get_supported_dpi().ok();
        *PENDING_DPI.lock().unwrap() = dpi_values;
        unsafe { let _ = PostMessageW(Some(HWND(hwnd_raw as *mut _)), SCAN_WM_DPI_DONE, WPARAM(0), LPARAM(0)); }
    });
}

fn on_dpi_done(hwnd: HWND) {
    let Some(values) = PENDING_DPI.lock().unwrap().take() else { return };
    if values.is_empty() { return; }

    let current = get_combo_text(hwnd, SCAN_ID_DPI_COMBO);
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, CB_RESETCONTENT, CB_ADDSTRING, CB_SETCURSEL};
        if let Ok(combo) = GetDlgItem(Some(hwnd), SCAN_ID_DPI_COMBO) {
            let _ = SendMessageW(combo, CB_RESETCONTENT, Some(WPARAM(0)), Some(LPARAM(0)));
            let mut closest_idx = 0usize;
            let mut closest_diff = i32::MAX;
            let current_dpi: i32 = current.trim().parse().unwrap_or(300);
            for (i, dpi) in values.iter().enumerate() {
                let wide = framework::to_wide(&dpi.to_string());
                let _ = SendMessageW(combo, CB_ADDSTRING, Some(WPARAM(0)), Some(LPARAM(wide.as_ptr() as isize)));
                let diff = (dpi - current_dpi).abs();
                if diff < closest_diff { closest_diff = diff; closest_idx = i; }
            }
            let _ = SendMessageW(combo, CB_SETCURSEL, Some(WPARAM(closest_idx)), Some(LPARAM(0)));
        }
    }
}

/// Real Test Connection - reuses the same `test_connection()` trait
/// method Scanner Diagnostics already proved live against real hardware,
/// on a background thread so a slow/sleeping device can't freeze the
/// dialog.
fn start_test_connection(hwnd: HWND) {
    let protocol = selected_protocol(hwnd);
    let device_idx = get_combo_sel(hwnd, SCAN_ID_DEVICE_COMBO);
    let hwnd_raw = hwnd.0 as usize;

    if DEVICES.lock().unwrap().is_empty() {
        set_status(hwnd, "No device selected.");
        return;
    }

    set_status(hwnd, "Testing connection...");
    set_busy(hwnd, true);

    std::thread::spawn(move || {
        let devices = scanner::get_devices(protocol);
        let msg = match devices.get(device_idx) {
            Some(device) => match device.test_connection() {
                Ok((true, msg)) => format!("Connection OK: {msg}"),
                Ok((false, msg)) => format!("Connection failed: {msg}"),
                Err(e) => format!("Connection test error: {e}"),
            },
            None => "Device not found.".to_string(),
        };
        *PENDING_TEST.lock().unwrap() = Some(msg);
        unsafe { let _ = PostMessageW(Some(HWND(hwnd_raw as *mut _)), SCAN_WM_TEST_DONE, WPARAM(0), LPARAM(0)); }
    });
}

fn on_test_done(hwnd: HWND) {
    set_busy(hwnd, false);
    framework::focus_control(hwnd, SCAN_ID_TEST_BTN);
    if let Some(msg) = PENDING_TEST.lock().unwrap().take() {
        set_status(hwnd, &msg);
        // The status line isn't read out; the result must be heard.
        let _ = crate::show_message_box(hwnd, &msg, "Test Connection");
        // A scanner whose certificate was refused: offer to trust it.
        if crate::escl_trust::offer_trust(hwnd) {
            set_status(hwnd, "Scanner trusted. Choose Test Connection again.");
        }
    }
}

struct ScanJob {
    protocol: ScannerProtocol,
    device_idx: usize,
    dpi: i32,
    color_mode: ColorMode,
    mode: ScanMode,
    max_adf_pages: i32,
    timed_seconds: u64,
}

/// Real fix for the dialog's namesake bug: scanning used to call
/// `device.scan_page` directly on the UI thread. Now spawns a background
/// worker that handles Single/Manual (one page), ADF (loop until the
/// device errors - most eSCL/WIA feeders signal "empty" as a scan error,
/// there's no separate empty-feeder probe in this port yet, so the loop
/// stops on the first error and treats it as "feeder empty" rather than
/// a hard failure) and Timed (sleep the countdown, scan, repeat) modes,
/// reporting each completed page back via `SCAN_WM_PAGE_DONE` so it can
/// be inserted into the document and shown in the preview pane
/// immediately, and `SCAN_WM_SCAN_DONE` when the whole session ends
/// (Cancel, ADF/timeout exhaustion, or `max_adf_pages` reached).
fn start_scan(hwnd: HWND) {
    if *WORKER_RUNNING.lock().unwrap() {
        return;
    }
    // "OCR Only" scans nothing: like C# it recognises the document's
    // existing pages (Scan > Recognize Pages), so no scanner is needed.
    if get_combo_sel(hwnd, SCAN_ID_OPERATION_COMBO) == 2 {
        if let Some(owner) = OWNER_HWND.with(|cell| *cell.borrow()) {
            framework::hide_dialog(hwnd);
            unsafe { let _ = PostMessageW(Some(owner), WM_COMMAND, WPARAM(crate::ID_SCAN_RECOGNIZE_ONLY), LPARAM(0)); }
        }
        return;
    }
    if DEVICES.lock().unwrap().is_empty() {
        set_status(hwnd, "No scanner found. Connect a scanner and try Refresh.");
        return;
    }

    let protocol = selected_protocol(hwnd);
    let device_idx = get_combo_sel(hwnd, SCAN_ID_DEVICE_COMBO);
    let dpi: i32 = get_combo_text(hwnd, SCAN_ID_DPI_COMBO).trim().parse().unwrap_or(300);
    let color_mode = match get_combo_sel(hwnd, SCAN_ID_COLOR_COMBO) {
        0 => ColorMode::Color,
        1 => ColorMode::Grayscale,
        2 => ColorMode::Bw,
        _ => ColorMode::Grayscale,
    };
    let mode = match get_combo_sel(hwnd, SCAN_ID_MODE_COMBO) {
        1 => ScanMode::Adf,
        2 => ScanMode::Manual,
        3 => ScanMode::Timed,
        _ => ScanMode::Single,
    };
    let timed_seconds: u64 = get_edit_text(hwnd, SCAN_ID_TIMED_SECONDS_EDIT).trim().parse().unwrap_or(5);
    if get_combo_sel(hwnd, SCAN_ID_OPERATION_COMBO) == 1 {
        let engine = ocr_engine_at(get_combo_sel(hwnd, SCAN_ID_OCR_ENGINE_COMBO).max(0) as usize);
        if !crate::send_review::confirm(hwnd, "the picture of each page scanned now", vec![crate::send_review::ocr_service(&engine)]) {
            return;
        }
    }
    // Real gap fixed: this used to be hardcoded to 50 regardless of the
    // user-editable "Max ADF pages" field on Preferences > Scanning.
    let max_adf_pages = crate::preferences_db_for_dialogs()
        .map(|db| db.get_setting_int("prefs.scan_max_adf_pages", 50))
        .unwrap_or(50);

    // Real gap fixed: the "New document" checkbox was created but never
    // read anywhere - checking it now actually opens a fresh tab (the
    // same path File > New uses) before the scanned page(s) land, instead
    // of always inserting into whatever document was already active.
    if get_check(hwnd, SCAN_ID_NEW_DOC_CHECK) {
        if let Some(owner) = OWNER_HWND.with(|cell| *cell.borrow()) {
            crate::do_file_new(owner);
        }
    }

    // Real gap fixed: "Scan + OCR" never ran OCR - the operation and OCR
    // engine/language combos were shown but never read, so every scan
    // landed as an image only.
    *SCAN_OCR.lock().unwrap() = (get_combo_sel(hwnd, SCAN_ID_OPERATION_COMBO) == 1).then(|| {
        let engine = ocr_engine_at(get_combo_sel(hwnd, SCAN_ID_OCR_ENGINE_COMBO));
        let lang = crate::language_packs::code_from_combo_label(&get_combo_text(hwnd, SCAN_ID_OCR_LANG_COMBO));
        (engine, if lang.is_empty() { "en".to_string() } else { lang }, scanner::CloudOcrKeys::load())
    });

    let processing = crate::image_processing::ScanProcessing::load();
    *SCAN_PROCESSING.lock().unwrap() = processing.any().then_some((processing, dpi.max(0) as u32));

    let job = ScanJob { protocol, device_idx, dpi, color_mode, mode, max_adf_pages, timed_seconds };

    let cancel = Arc::new(AtomicBool::new(false));
    *SCAN_CANCEL.lock().unwrap() = Some(cancel.clone());
    *WORKER_RUNNING.lock().unwrap() = true;

    let hwnd_raw = hwnd.0 as usize;
    set_status(hwnd, "Scanning...");
    set_busy(hwnd, true);
    let quick = QUICK_SCAN.load(Ordering::SeqCst);
    if quick || crate::preferences_db_for_dialogs().is_some_and(|db| db.get_setting_bool("prefs.scan_background", false)) {
        SCANNING_IN_BACKGROUND.store(true, Ordering::SeqCst);
        framework::hide_dialog(hwnd);
        if !quick {
            crate::announce_for_screen_reader("Scanning in the background.".to_string());
        }
    }

    std::thread::spawn(move || {
        run_scan_job(hwnd_raw, job, &cancel);
        *WORKER_RUNNING.lock().unwrap() = false;
        unsafe { let _ = PostMessageW(Some(HWND(hwnd_raw as *mut _)), SCAN_WM_SCAN_DONE, WPARAM(0), LPARAM(0)); }
    });
}

fn run_scan_job(hwnd_raw: usize, job: ScanJob, cancel: &AtomicBool) {
    let devices = scanner::get_devices(job.protocol);
    let Some(device) = devices.get(job.device_idx) else {
        report_status(hwnd_raw, "No device selected.");
        return;
    };

    // ADF mode scans from the feeder (two sides if Preferences says so); every other mode from the glass.
    let duplex = crate::preferences_db_for_dialogs().is_some_and(|db| db.get_setting_bool("prefs.scan_duplex", false));
    let feeder = matches!(job.mode, ScanMode::Adf);
    let options = scanner::ScanOptions {
        dpi: job.dpi,
        color_mode: job.color_mode,
        source: if feeder { scanner::ScanSource::Feeder } else { scanner::ScanSource::Platen },
        duplex: feeder && duplex,
        ..Default::default()
    };

    match job.mode {
        ScanMode::Single | ScanMode::Manual => {
            report_status(hwnd_raw, &format!("Scanning with {} at {} DPI...", device.name(), job.dpi));
            scan_one_page(hwnd_raw, device.as_ref(), &options, cancel);
        }
        ScanMode::Adf => {
            report_status(hwnd_raw, "Scanning from the document feeder...");
            let mut count = 0usize;
            let mut on_page = |page: ScannedPage| {
                count += 1;
                report_status(hwnd_raw, &format!("Scanned page {count} (feeder)..."));
                report_page(hwnd_raw, page);
            };
            let max_pages = job.max_adf_pages.max(1) as usize;
            // A busy scanner is waited for before the first page; later errors are not "busy".
            let result = while_busy(hwnd_raw, cancel, &mut || device.scan_pages(&options, max_pages, cancel, &mut on_page));
            match result {
                Ok(n) if cancel.load(Ordering::SeqCst) => report_status(hwnd_raw, &format!("{} {n} page(s) kept.", cancelled_words())),
                Ok(n) => report_status(hwnd_raw, &format!("Feeder scan complete: {n} page(s).")),
                Err(e) if e == scanner::CANCELLED => report_status(hwnd_raw, &cancelled_words()),
                Err(e) if count > 0 => report_status(hwnd_raw, &e),
                Err(e) => report_status(hwnd_raw, &format!("Scan failed: {e}")),
            }
        }
        ScanMode::Timed => {
            let mut count = 0;
            while count < job.max_adf_pages && !cancel.load(Ordering::SeqCst) {
                let mut remaining = job.timed_seconds;
                while remaining > 0 && !cancel.load(Ordering::SeqCst) {
                    report_status(hwnd_raw, &format!("Next scan in {remaining}s... ({count} page(s) so far, Cancel to stop)"));
                    std::thread::sleep(std::time::Duration::from_secs(1));
                    remaining -= 1;
                }
                if cancel.load(Ordering::SeqCst) { break; }
                report_status(hwnd_raw, &format!("Scanning page {}...", count + 1));
                match while_busy(hwnd_raw, cancel, &mut || device.scan_page_cancellable(&options, cancel)) {
                    Ok(page) => {
                        report_page(hwnd_raw, page);
                        count += 1;
                    }
                    Err(e) if e == scanner::CANCELLED => {
                        report_status(hwnd_raw, &format!("{} {count} page(s) kept.", cancelled_words()));
                        return;
                    }
                    Err(e) => {
                        report_status(hwnd_raw, &format!("Timed scan stopped: {e}"));
                        return;
                    }
                }
            }
            report_status(hwnd_raw, &format!("Timed scan complete: {count} page(s)."));
        }
    }
}

fn scan_one_page(hwnd_raw: usize, device: &dyn scanner::ScannerDevice, options: &scanner::ScanOptions, cancel: &AtomicBool) {
    match while_busy(hwnd_raw, cancel, &mut || device.scan_page_cancellable(options, cancel)) {
        Ok(page) => {
            let bytes = page.image_bytes.len();
            report_page(hwnd_raw, page);
            report_status(hwnd_raw, &format!("Scan complete: {bytes} bytes."));
        }
        Err(e) if e == scanner::CANCELLED => report_status(hwnd_raw, &cancelled_words()),
        Err(e) => report_status(hwnd_raw, &format!("Scan failed: {e}")),
    }
}

/// What is said when Cancel ended a scan.
fn cancelled_words() -> String {
    if driver_call::abandoned_calls() > 0 {
        "Scan cancelled. The scanner's driver may still be finishing the page; if the scanner says it is busy, wait a moment.".to_string()
    } else {
        "Scan cancelled.".to_string()
    }
}

/// Runs `attempt` again while the scanner says it is busy, up to 15 seconds, saying so (and speaking
/// it the first time) and stopping at Cancel. See `scanner::retry_while_busy`.
fn while_busy<T>(hwnd_raw: usize, cancel: &AtomicBool, attempt: &mut dyn FnMut() -> Result<T, String>) -> Result<T, String> {
    scanner::retry_while_busy(cancel, scanner::BUSY_WAIT, scanner::BUSY_STEP, &mut |left, first| {
        let seconds = left.as_secs_f32().round() as u64;
        if first {
            let mut say = format!("The scanner is busy. Waiting up to {seconds} seconds for it. Choose Cancel to stop waiting.");
            if driver_call::abandoned_calls() > 0 {
                say.push_str(" A page you cancelled earlier may still be finishing in the scanner's driver.");
            }
            report_spoken(hwnd_raw, &say);
        } else {
            report_status(hwnd_raw, &format!("The scanner is busy. Waiting for it, {seconds} seconds left. Choose Cancel to stop."));
        }
    }, attempt)
}

/// Shown like `report_status`, and also spoken.
fn report_spoken(hwnd_raw: usize, text: &str) {
    *PENDING_SPEECH.lock().unwrap() = Some(text.to_string());
    report_status(hwnd_raw, text);
}

fn report_status(hwnd_raw: usize, text: &str) {
    *PENDING_STATUS.lock().unwrap() = Some(text.to_string());
    unsafe { let _ = PostMessageW(Some(HWND(hwnd_raw as *mut _)), SCAN_WM_STATUS, WPARAM(0), LPARAM(0)); }
}

fn report_page(hwnd_raw: usize, page: ScannedPage) {
    // Preferences > Scanning clean-up first (deskew, crop, ...); a split
    // book spread becomes two pages, each recognised on its own.
    let processing = *SCAN_PROCESSING.lock().unwrap();
    let pages = match processing {
        Some((p, dpi)) if !page.image_bytes.is_empty() => {
            report_status(hwnd_raw, "Cleaning up the page...");
            match p.process(&page.image_bytes, (dpi > 0).then_some(dpi)) {
                Ok(images) => images.into_iter().map(|bytes| ScannedPage { image_bytes: bytes, ocr_text: page.ocr_text.clone() }).collect(),
                Err(e) => {
                    report_status(hwnd_raw, &format!("Page clean-up failed, keeping the page as scanned: {e}"));
                    vec![page]
                }
            }
        }
        _ => vec![page],
    };
    for page in pages {
        report_one_page(hwnd_raw, page);
    }
}

fn report_one_page(hwnd_raw: usize, mut page: ScannedPage) {
    // Runs on the worker thread, so OCR never blocks the UI.
    let ocr = SCAN_OCR.lock().unwrap().clone();
    if let Some((engine, lang, keys)) = ocr {
        if !page.image_bytes.is_empty() && page.ocr_text.is_empty() {
            report_status(hwnd_raw, "Recognising text...");
            crate::barcodes::note_page(&page.image_bytes);
            let result = scanner::recognize_image_full(engine, &page.image_bytes, &lang, &keys);
            let (name, reports) = crate::batch_log::scan_label(engine, &keys);
            crate::batch_log::record_result(&name, reports, &result);
            match result {
                Ok(r) => page.ocr_text = r.text,
                Err(e) => report_status(hwnd_raw, &format!("OCR failed: {e}")),
            }
        } else if !page.image_bytes.is_empty() {
            crate::batch_log::record_text_layer(&page.ocr_text);
        }
    } else if !page.image_bytes.is_empty() {
        crate::batch_log::record_skipped("Scanned as a picture only: no text recognition was asked for.");
    }
    PENDING_PAGES.lock().unwrap().push(page);
    unsafe { let _ = PostMessageW(Some(HWND(hwnd_raw as *mut _)), SCAN_WM_PAGE_DONE, WPARAM(0), LPARAM(0)); }
}

fn on_status(hwnd: HWND) {
    if let Some(text) = PENDING_STATUS.lock().unwrap().take() {
        set_status(hwnd, &text);
        if let Some(say) = PENDING_SPEECH.lock().unwrap().take() {
            crate::announce_for_screen_reader(say);
        }
        // A scan that failed on an untrusted certificate: offer to trust it.
        if crate::escl_trust::offer_trust(hwnd) {
            set_status(hwnd, "Scanner trusted. Scan again.");
        }
    }
}

/// Drains newly-scanned pages, inserting each into the document and
/// updating the preview pane - runs on the UI thread (the worker thread
/// only ever touches `PENDING_PAGES`, never the RichEdit bridge or GDI
/// directly), matching the "background thread reports, UI thread acts"
/// split this session's other dialogs already established.
fn on_page_done(hwnd: HWND) {
    let pages: Vec<ScannedPage> = std::mem::take(&mut *PENDING_PAGES.lock().unwrap());
    // Real gap fixed: the Insert combo was never read - every page landed
    // at the caret. Like C#'s `InsertScannedPage`, each scanned page now
    // becomes its own new page before/after the current one, or at the
    // beginning/end (always the end in a new document).
    let position = if get_check(hwnd, SCAN_ID_NEW_DOC_CHECK) {
        InsertPosition::End
    } else {
        match get_combo_sel(hwnd, SCAN_ID_INSERT_COMBO) {
            1 => InsertPosition::Before,
            2 => InsertPosition::Begin,
            3 => InsertPosition::End,
            _ => InsertPosition::After,
        }
    };
    for page in pages {
        let Some(index) = crate::with_active_editor(|editor| insert_scanned_page(editor, &page, position)) else { continue };
        // The page's own scan, for View > Image Only/Both (as C# sets
        // `Page.ImagePath`).
        crate::insert_scanned_page_image(index, &page.image_bytes);
        set_preview(hwnd, &page.image_bytes);
        if QUICK_SCAN.load(Ordering::SeqCst) {
            *QUICK_LAST_IMAGE.lock().unwrap() = page.image_bytes.clone();
        } else {
            crate::barcodes::announce_page(&page.image_bytes);
        }
    }
}

/// Inserts one scanned page as a new page at `position` and returns its
/// 0-based index. The OCR text becomes the page's paragraphs; a page with
/// no text (Scan Only, or OCR found nothing) gets the image inline so it
/// isn't empty.
pub(crate) fn insert_scanned_page(editor: &dyn crate::editor_backend::EditorBackend, page: &ScannedPage, position: InsertPosition) -> usize {
    let text = page.ocr_text.lines().map(str::trim_end).collect::<Vec<_>>().join("\r\n");
    let text = text.trim_matches(['\r', '\n']).to_string();
    let put_content = || {
        if !text.is_empty() {
            editor.insert_at_caret(&text);
        } else if !page.image_bytes.is_empty() {
            editor.insert_image_at_caret(&page.image_bytes, Some("Scanned page"), None, None);
        }
    };
    insert_page_with(editor, position, &put_content)
}

/// Makes a new page at `position` (the first page of an empty document) and has `put_content` put its
/// content at the caret; returns the page's 0-based index.
pub(crate) fn insert_page_with(editor: &dyn crate::editor_backend::EditorBackend, position: InsertPosition, put_content: &dyn Fn()) -> usize {
    use crate::editor_backend::SelectionRange;
    use crate::page_manager;
    let len = editor.document_length();
    let empty = editor.text_range(SelectionRange { start: 0, end: len }).trim().is_empty();
    if empty {
        editor.replace_range(SelectionRange { start: 0, end: len }, "");
        editor.set_selection(SelectionRange { start: 0, end: 0 });
        put_content();
        editor.set_selection(SelectionRange { start: 0, end: 0 });
        return 0;
    }
    let count = page_manager::page_count(editor).max(1);
    let cur = page_manager::current_page_index(editor);
    let target = match position {
        InsertPosition::Begin => 0,
        InsertPosition::Before => cur,
        InsertPosition::After => cur + 1,
        InsertPosition::End => count,
    }
    .clamp(0, count);
    // A page break is a paragraph of its own (what the editors load and
    // save as one).
    const BREAK: &str = "\r\u{000C}\r";
    if target == 0 {
        // New first page: content, then a break before the old first page.
        editor.set_selection(SelectionRange { start: 0, end: 0 });
        put_content();
        editor.insert_at_caret(BREAK);
    } else {
        // After the end of page target-1's content: a break, then the
        // content, which becomes page `target`.
        let at = page_manager::page_content_range(editor, target as usize - 1).map_or(len, |r| r.end);
        editor.set_selection(SelectionRange { start: at, end: at });
        editor.insert_at_caret(BREAK);
        put_content();
    }
    page_manager::go_to_page(editor, target);
    target as usize
}

fn on_scan_done(hwnd: HWND) {
    set_busy(hwnd, false);
    *SCAN_CANCEL.lock().unwrap() = None;
    // Manual mode: one page per click, so after a page the button says so
    // (C#'s "Scan Next Page"; Close is "Done").
    let manual = get_combo_sel(hwnd, SCAN_ID_MODE_COMBO) == 2;
    let page_added = LAST_STATUS.lock().unwrap().starts_with("Scan complete");
    if manual && page_added {
        set_control_text(hwnd, SCAN_ID_SCAN_BTN, "Scan &Next Page");
        set_status(hwnd, "Page added. Put the next page on the scanner and choose Scan Next Page, or Close when you're done.");
    }
    if SCANNING_IN_BACKGROUND.swap(false, Ordering::SeqCst) {
        let status = LAST_STATUS.lock().unwrap().clone();
        if QUICK_SCAN.swap(false, Ordering::SeqCst) {
            let image = std::mem::take(&mut *QUICK_LAST_IMAGE.lock().unwrap());
            // A batch that failed part of the way through must not be hidden by "ready to read".
            let failed = status.starts_with("The scan failed");
            let said = if failed {
                status
            } else if page_added {
                let number = crate::with_active_editor(|e| crate::page_manager::current_page_index(e).max(0) + 1).unwrap_or(1);
                let codes = crate::barcodes::announcement(&image);
                if codes.is_empty() { format!("Page {number} ready to read.") } else { format!("Page {number} ready to read. {codes}") }
            } else if status.is_empty() {
                "Scan finished, but no page was added.".to_string()
            } else {
                status
            };
            crate::announce_for_screen_reader(said);
            return;
        }
        crate::announce_for_screen_reader(if status.is_empty() { "Scan finished.".to_string() } else { status });
        return;
    }
    // Back on the Scan button (its name says "Scan Next Page" when that's
    // next); a failure is shown, since the status line isn't read out.
    framework::focus_control(hwnd, SCAN_ID_SCAN_BTN);
    let status = LAST_STATUS.lock().unwrap().clone();
    let lower = status.to_ascii_lowercase();
    if lower.contains("fail") || lower.contains("error") || lower.contains("could not") || lower.contains("cancel") {
        let _ = crate::show_message_box(hwnd, &status, "Scan");
    }
}

fn set_preview(hwnd: HWND, image_bytes: &[u8]) {
    if image_bytes.is_empty() { return; }
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, STM_SETIMAGE, IMAGE_BITMAP};
        use windows::Win32::Graphics::Gdi::HGDIOBJ;
        let Ok(preview) = GetDlgItem(Some(hwnd), SCAN_ID_PREVIEW) else { return };
        let Some(hbitmap_raw) = crate::richedit_bridge::create_bitmap_from_bytes(image_bytes, Some(framework::dpi_scale(hwnd, 216)), Some(framework::dpi_scale(hwnd, 236))) else { return };
        let old = SendMessageW(
            preview, STM_SETIMAGE,
            Some(WPARAM(IMAGE_BITMAP.0 as usize)),
            Some(LPARAM(hbitmap_raw)),
        );
        // Delete the previous preview bitmap (STM_SETIMAGE returns the old
        // handle) so repeated scans don't leak one GDI bitmap per page.
        if old.0 != 0 {
            let _ = windows::Win32::Graphics::Gdi::DeleteObject(HGDIOBJ(old.0 as *mut _));
        }
    }
}

/// Enables/disables the controls that must not be touched while a
/// background device/scan operation is in flight, and shows/hides the
/// Cancel button - the same "disable while busy" pattern
/// `scanner_diagnostics.rs`'s `set_probe_buttons` already established.
fn set_busy(hwnd: HWND, busy: bool) {
    for id in [SCAN_ID_SCAN_BTN, SCAN_ID_TEST_BTN, SCAN_ID_REFRESH_BTN, SCAN_ID_DRIVER_COMBO, SCAN_ID_DEVICE_COMBO] {
        set_enabled(hwnd, id, !busy);
    }
    set_enabled(hwnd, SCAN_ID_CANCEL_BTN, busy);
}

fn set_control_text(hwnd: HWND, id: i32, text: &str) {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SetWindowTextW};
        if let Ok(child) = GetDlgItem(Some(hwnd), id) {
            let wide = framework::to_wide(text);
            let _ = SetWindowTextW(child, PCWSTR(wide.as_ptr()));
        }
    }
}

/// Selects the language whose code is `code` in the OCR language combo
/// (items read "Name (code)"), if it is there.
fn select_lang_code(hwnd: HWND, code: &str) {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, CB_GETCOUNT};
        let Ok(combo) = GetDlgItem(Some(hwnd), SCAN_ID_OCR_LANG_COMBO) else { return };
        let count = SendMessageW(combo, CB_GETCOUNT, None, None).0.max(0) as usize;
        for i in 0..count {
            set_combo_sel(hwnd, SCAN_ID_OCR_LANG_COMBO, i);
            if crate::language_packs::code_from_combo_label(&get_combo_text(hwnd, SCAN_ID_OCR_LANG_COMBO)) == code {
                return;
            }
        }
        set_combo_sel(hwnd, SCAN_ID_OCR_LANG_COMBO, 0);
    }
}

fn set_enabled(hwnd: HWND, id: i32, enabled: bool) {
    super::framework::set_enabled(hwnd, id, enabled);
}

unsafe extern "system" fn scan_wndproc(
    hwnd: HWND, msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_CLOSE => { framework::hide_dialog(hwnd); LRESULT(0) }
        WM_KEYDOWN if wparam.0 as u16 == VK_ESCAPE.0 => { framework::hide_dialog(hwnd); LRESULT(0) }
        SCAN_WM_STATUS => { on_status(hwnd); LRESULT(0) }
        SCAN_WM_DEVICES_DONE => { on_devices_done(hwnd); LRESULT(0) }
        SCAN_WM_DPI_DONE => { on_dpi_done(hwnd); LRESULT(0) }
        SCAN_WM_TEST_DONE => { on_test_done(hwnd); LRESULT(0) }
        SCAN_WM_PAGE_DONE => { on_page_done(hwnd); LRESULT(0) }
        SCAN_WM_SCAN_DONE => { on_scan_done(hwnd); LRESULT(0) }
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as i32;
            let code = ((wparam.0 >> 16) & 0xFFFF) as u16;
            match id {
                SCAN_ID_CLOSE_BTN => framework::hide_dialog(hwnd),
                SCAN_ID_REFRESH_BTN => {
                    USER_REFRESH.store(true, Ordering::SeqCst);
                    start_refresh_devices(hwnd);
                }
                SCAN_ID_DRIVER_COMBO if code == 1 /* CBN_SELCHANGE */ => start_refresh_devices(hwnd),
                SCAN_ID_DEVICE_COMBO if code == 1 => start_dpi_query(hwnd),
                SCAN_ID_OCR_ENGINE_COMBO if code == 1 => repopulate_lang_combo_from_current_engine(hwnd),
                SCAN_ID_TEST_BTN => start_test_connection(hwnd),
                SCAN_ID_SCAN_BTN => start_scan(hwnd),
                SCAN_ID_CANCEL_BTN => {
                    if let Some(cancel) = SCAN_CANCEL.lock().unwrap().as_ref() {
                        cancel.store(true, Ordering::SeqCst);
                    }
                    set_status(hwnd, "Cancelling...");
                }
                _ => {}
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn repopulate_lang_combo(hwnd: HWND, engine_label: &str) {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, CB_RESETCONTENT, CB_SETCURSEL};
        let Ok(combo) = GetDlgItem(Some(hwnd), SCAN_ID_OCR_LANG_COMBO) else { return };
        let _ = SendMessageW(combo, CB_RESETCONTENT, Some(WPARAM(0)), Some(LPARAM(0)));
        for (code, display) in crate::language_packs::installed_codes_for_engine(engine_label) {
            let label = crate::language_packs::combo_label(&code, &display);
            let wide = framework::to_wide(&label);
            let _ = SendMessageW(combo, windows::Win32::UI::WindowsAndMessaging::CB_ADDSTRING, Some(WPARAM(0)), Some(LPARAM(wide.as_ptr() as isize)));
        }
        let _ = SendMessageW(combo, CB_SETCURSEL, Some(WPARAM(0)), Some(LPARAM(0)));
    }
}

/// The Scan + OCR engines: the local ones, and the cloud ones (each page is
/// sent to the service, with the key saved in Preferences > Cloud OCR).
const OCR_ENGINE_LABELS: &[&str] = &["Windows OCR", "Tesseract", "PaddleOCR", "Mistral OCR (cloud)", "Mathpix (cloud)", "Datalab (cloud)"];

fn ocr_engine_at(index: usize) -> scanner::OcrEngine {
    match index {
        1 => scanner::OcrEngine::Tesseract,
        2 => scanner::OcrEngine::Paddle,
        3 => scanner::OcrEngine::MistralOcr,
        4 => scanner::OcrEngine::Mathpix,
        5 => scanner::OcrEngine::Datalab,
        _ => scanner::OcrEngine::Windows,
    }
}

fn repopulate_lang_combo_from_current_engine(hwnd: HWND) {
    // Cloud engines detect the language themselves; the list is Windows'.
    let label = OCR_ENGINE_LABELS.get(get_combo_sel(hwnd, SCAN_ID_OCR_ENGINE_COMBO)).copied().unwrap_or("Windows OCR");
    repopulate_lang_combo(hwnd, if label.ends_with("(cloud)") { "Windows OCR" } else { label });
}

fn populate_combo(combo: HWND, items: &[&str]) {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{SendMessageW, CB_ADDSTRING};
        for item in items {
            let wide = framework::to_wide(item);
            let _ = SendMessageW(combo, CB_ADDSTRING, Some(WPARAM(0)), Some(LPARAM(wide.as_ptr() as isize)));
        }
    }
}

fn set_combo_sel(hwnd: HWND, id: i32, index: usize) {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, CB_SETCURSEL};
        if let Ok(combo) = GetDlgItem(Some(hwnd), id) {
            let _ = SendMessageW(combo, CB_SETCURSEL, Some(WPARAM(index)), Some(LPARAM(0)));
        }
    }
}

fn get_combo_sel(hwnd: HWND, id: i32) -> usize {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, CB_GETCURSEL};
        if let Ok(combo) = GetDlgItem(Some(hwnd), id) {
            let sel = SendMessageW(combo, CB_GETCURSEL, Some(WPARAM(0)), Some(LPARAM(0))).0;
            if sel >= 0 { return sel as usize; }
        }
    }
    0
}

fn get_combo_text(hwnd: HWND, id: i32) -> String {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, CB_GETCURSEL, CB_GETLBTEXT};
        if let Ok(combo) = GetDlgItem(Some(hwnd), id) {
            let sel = SendMessageW(combo, CB_GETCURSEL, Some(WPARAM(0)), Some(LPARAM(0))).0 as i32;
            if sel >= 0 {
                let mut buf = [0u16; 64];
                let len = SendMessageW(combo, CB_GETLBTEXT, Some(WPARAM(sel as usize)), Some(LPARAM(buf.as_mut_ptr() as isize))).0 as usize;
                return String::from_utf16_lossy(&buf[..len]);
            }
        }
    }
    String::new()
}

fn get_edit_text(hwnd: HWND, id: i32) -> String {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::GetDlgItem;
        if let Ok(child) = GetDlgItem(Some(hwnd), id) {
            return framework::get_control_text(child);
        }
    }
    String::new()
}

fn set_status(hwnd: HWND, text: &str) {
    *LAST_STATUS.lock().unwrap() = text.to_string();
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SetWindowTextW};
        if let Ok(child) = GetDlgItem(Some(hwnd), SCAN_ID_STATUS) {
            let wide = framework::to_wide(text);
            let _ = SetWindowTextW(child, PCWSTR(wide.as_ptr()));
        }
    }
}
