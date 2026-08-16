//! Scan dialog (Phase B of the full implementation roadmap).
//!
//! Native Win32 dialog mirroring `ScanMaster.App/Dialogs/ScanDialog.xaml.cs` —
//! device picker (WIA/TWAIN/eSCL), operation mode (Scan Only / Scan + OCR /
//! OCR Only), DPI, color mode, OCR engine + language selection, scan mode
//! (Single / ADF), insert position, and a Scan button.
//!
//! The C# version is async with a progress bar and live preview. This Rust
//! port is synchronous (blocking the UI thread during scan) — acceptable
//! for a spike, flagged for production (a background thread + PostMessageW
//! to deliver results would be the real fix).

use std::cell::RefCell;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{COLOR_BTNFACE, GetSysColorBrush};
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, IsDialogMessageW, MSG, RegisterClassW, ShowWindow,
    CW_USEDEFAULT, IDC_ARROW, LoadCursorW, SW_HIDE, SW_SHOW, WINDOW_STYLE, WNDCLASSW, WM_CLOSE,
    WM_COMMAND, WM_KEYDOWN, WS_CAPTION, WS_EX_CONTROLPARENT, WS_EX_DLGMODALFRAME,
    WS_POPUPWINDOW, WS_SYSMENU,
};

use super::framework;
use crate::scanner::{self, ColorMode, InsertPosition, OcrEngine, ScanMode, ScanOperation, ScannerProtocol};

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
pub(crate) const SCAN_ID_CLOSE_BTN: i32 = 2;

thread_local! {
    static DIALOG: RefCell<Option<HWND>> = const { RefCell::new(None) };
    static OWNER_HWND: RefCell<Option<HWND>> = const { RefCell::new(None) };
    static DEVICES: RefCell<Vec<DeviceEntry>> = const { RefCell::new(Vec::new()) };
}

#[derive(Clone)]
struct DeviceEntry {
    name: String,
    protocol: String,
    device_id: String,
}

/// The result of a scan dialog session.
pub(crate) struct ScanResult {
    pub operation: ScanOperation,
    pub insert_position: InsertPosition,
    pub new_document: bool,
    pub ocr_engine: OcrEngine,
    pub ocr_lang: String,
}

pub(crate) fn show_scan_dialog(hwnd_owner: HWND, operation: ScanOperation, insert_pos: InsertPosition) -> Option<ScanResult> {
    OWNER_HWND.with(|cell| *cell.borrow_mut() = Some(hwnd_owner));
    let hwnd = ensure_dialog();
    // Set default operation in the combo
    set_combo_sel(hwnd, SCAN_ID_OPERATION_COMBO, match operation {
        ScanOperation::Scan => 0,
        ScanOperation::ScanOcr => 1,
        ScanOperation::Ocr => 2,
    });
    // Set default insert position
    set_combo_sel(hwnd, SCAN_ID_INSERT_COMBO, match insert_pos {
        InsertPosition::After => 0,
        InsertPosition::Before => 1,
        InsertPosition::Begin => 2,
        InsertPosition::End => 3,
    });
    // Refresh devices
    refresh_devices(hwnd);
    unsafe { let _ = ShowWindow(hwnd, SW_SHOW); }
    None // TODO: modal loop to return result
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
                CW_USEDEFAULT, CW_USEDEFAULT, 480, 400,
                OWNER_HWND.with(|c| c.borrow().clone()),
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
            cbClsExtra: 0, cbWndExtra: 0, hInstance: instance.into(),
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
    let combo_style = windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0 | 0x0003 /* CBS_DROPDOWNLIST */;

    // Driver
    framework::control(hwnd, instance, &static_class, "&Driver:", 0, 12, 10, 60, 18, 0);
    let driver_combo = framework::control(hwnd, instance, &combobox_class, "", combo_style, 76, 8, 150, 200, SCAN_ID_DRIVER_COMBO);
    populate_combo(driver_combo, &["WIA (Default)", "WIA 1", "WIA 2", "TWAIN", "eSCL (Network)"]);

    // Device
    framework::control(hwnd, instance, &static_class, "De&vice:", 0, 240, 10, 50, 18, 0);
    let _device_combo = framework::control(hwnd, instance, &combobox_class, "", combo_style, 296, 8, 170, 200, SCAN_ID_DEVICE_COMBO);
    framework::control(hwnd, instance, &button_class, "&Refresh", framework::PUSHBUTTON_STYLE, 412, 8, 56, 22, SCAN_ID_REFRESH_BTN);

    // Operation
    framework::control(hwnd, instance, &static_class, "&Operation:", 0, 12, 40, 70, 18, 0);
    let op_combo = framework::control(hwnd, instance, &combobox_class, "", combo_style, 86, 38, 150, 200, SCAN_ID_OPERATION_COMBO);
    populate_combo(op_combo, &["Scan Only", "Scan + OCR", "OCR Only"]);

    // DPI
    framework::control(hwnd, instance, &static_class, "&DPI:", 0, 250, 40, 30, 18, 0);
    let dpi_combo = framework::control(hwnd, instance, &combobox_class, "", combo_style, 282, 38, 80, 200, SCAN_ID_DPI_COMBO);
    populate_combo(dpi_combo, &["75", "100", "150", "200", "300", "400", "600", "800", "1200"]);
    set_combo_sel(hwnd, SCAN_ID_DPI_COMBO, 4); // 300

    // Color mode
    framework::control(hwnd, instance, &static_class, "&Color:", 0, 12, 70, 60, 18, 0);
    let color_combo = framework::control(hwnd, instance, &combobox_class, "", combo_style, 76, 68, 100, 200, SCAN_ID_COLOR_COMBO);
    populate_combo(color_combo, &["Color", "Grayscale", "Black & White"]);
    set_combo_sel(hwnd, SCAN_ID_COLOR_COMBO, 1); // Grayscale

    // Scan mode
    framework::control(hwnd, instance, &static_class, "Scan &mode:", 0, 190, 70, 60, 18, 0);
    let mode_combo = framework::control(hwnd, instance, &combobox_class, "", combo_style, 254, 68, 100, 200, SCAN_ID_MODE_COMBO);
    populate_combo(mode_combo, &["Single Page", "ADF (Multi-page)", "Manual", "Timed"]);
    set_combo_sel(hwnd, SCAN_ID_MODE_COMBO, 0); // Single

    // OCR engine
    framework::control(hwnd, instance, &static_class, "OCR &engine:", 0, 12, 100, 70, 18, 0);
    let ocr_combo = framework::control(hwnd, instance, &combobox_class, "", combo_style, 86, 98, 120, 200, SCAN_ID_OCR_ENGINE_COMBO);
    populate_combo(ocr_combo, &["Windows OCR", "Tesseract", "PaddleOCR"]);
    set_combo_sel(hwnd, SCAN_ID_OCR_ENGINE_COMBO, 0); // Windows

    // OCR language
    framework::control(hwnd, instance, &static_class, "OCR &language:", 0, 220, 100, 80, 18, 0);
    let lang_combo = framework::control(hwnd, instance, &combobox_class, "",
        windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0 | 0x0002 /* CBS_DROPDOWN */,
        300, 98, 80, 200, SCAN_ID_OCR_LANG_COMBO);
    populate_combo(lang_combo, &["en", "fr", "de", "es", "it", "pt", "ru", "ja", "ko", "zh"]);
    set_combo_sel(hwnd, SCAN_ID_OCR_LANG_COMBO, 0); // en

    // Insert position
    framework::control(hwnd, instance, &static_class, "&Insert:", 0, 12, 130, 50, 18, 0);
    let insert_combo = framework::control(hwnd, instance, &combobox_class, "", combo_style, 66, 128, 100, 200, SCAN_ID_INSERT_COMBO);
    populate_combo(insert_combo, &["After current", "Before current", "At beginning", "At end"]);
    set_combo_sel(hwnd, SCAN_ID_INSERT_COMBO, 0); // After

    // New document checkbox
    framework::control(hwnd, instance, &button_class, "New &document", framework::CHECKBOX_STYLE, 180, 130, 100, 20, SCAN_ID_NEW_DOC_CHECK);

    // Status
    framework::control(hwnd, instance, &static_class, "", 0, 12, 160, 456, 18, SCAN_ID_STATUS);

    // Scan + Close buttons
    framework::control(hwnd, instance, &button_class, "&Scan", framework::PUSHBUTTON_STYLE, 12, 340, 100, 28, SCAN_ID_SCAN_BTN);
    framework::control(hwnd, instance, &button_class, "Close", framework::PUSHBUTTON_STYLE, 368, 340, 100, 28, SCAN_ID_CLOSE_BTN);
}

fn refresh_devices(hwnd: HWND) {
    // Get the selected driver protocol
    let driver_idx = get_combo_sel(hwnd, SCAN_ID_DRIVER_COMBO);
    let protocol = match driver_idx {
        0 => ScannerProtocol::WiaDefault,
        1 => ScannerProtocol::Wia1,
        2 => ScannerProtocol::Wia2,
        3 => ScannerProtocol::Twain,
        4 => ScannerProtocol::Escl,
        _ => ScannerProtocol::WiaDefault,
    };

    set_status(hwnd, "Searching for devices...");

    let devices = scanner::get_devices(protocol);
    let mut entries: Vec<DeviceEntry> = Vec::new();
    for dev in &devices {
        entries.push(DeviceEntry {
            name: dev.name().to_string(),
            protocol: dev.protocol_name().to_string(),
            device_id: String::new(), // device_id is internal to the impl
        });
    }

    DEVICES.with(|cell| *cell.borrow_mut() = entries.clone());

    // Populate device combo
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, CB_RESETCONTENT, CB_ADDSTRING, CB_SETCURSEL};
        if let Ok(combo) = GetDlgItem(Some(hwnd), SCAN_ID_DEVICE_COMBO) {
            let _ = SendMessageW(combo, CB_RESETCONTENT, Some(WPARAM(0)), Some(LPARAM(0)));
            for entry in &entries {
                let display = format!("{} [{}]", entry.name, entry.protocol);
                let wide = framework::to_wide(&display);
                let _ = SendMessageW(combo, CB_ADDSTRING, Some(WPARAM(0)), Some(LPARAM(wide.as_ptr() as isize)));
            }
            if !entries.is_empty() {
                let _ = SendMessageW(combo, CB_SETCURSEL, Some(WPARAM(0)), Some(LPARAM(0)));
            }
        }
    }

    if entries.is_empty() {
        set_status(hwnd, "No devices found. Check connections and try Refresh.");
    } else {
        set_status(hwnd, &format!("Found {} device(s).", entries.len()));
    }
}

unsafe extern "system" fn scan_wndproc(
    hwnd: HWND, msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_CLOSE => { unsafe { let _ = ShowWindow(hwnd, SW_HIDE); } LRESULT(0) }
        WM_KEYDOWN if wparam.0 as u16 == VK_ESCAPE.0 as u16 => { unsafe { let _ = ShowWindow(hwnd, SW_HIDE); } LRESULT(0) }
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as i32;
            let code = ((wparam.0 >> 16) & 0xFFFF) as u16;
            match id {
                SCAN_ID_CLOSE_BTN => unsafe { let _ = ShowWindow(hwnd, SW_HIDE); },
                SCAN_ID_REFRESH_BTN => refresh_devices(hwnd),
                SCAN_ID_DRIVER_COMBO if code == 1 /* CBN_SELCHANGE */ => refresh_devices(hwnd),
                SCAN_ID_SCAN_BTN => do_scan(hwnd),
                _ => {}
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

/// Perform the scan operation. This is synchronous (blocks the UI thread).
fn do_scan(hwnd: HWND) {
    let driver_idx = get_combo_sel(hwnd, SCAN_ID_DRIVER_COMBO);
    let protocol = match driver_idx {
        0 => ScannerProtocol::WiaDefault,
        1 => ScannerProtocol::Wia1,
        2 => ScannerProtocol::Wia2,
        3 => ScannerProtocol::Twain,
        4 => ScannerProtocol::Escl,
        _ => ScannerProtocol::WiaDefault,
    };

    let devices = scanner::get_devices(protocol);
    if devices.is_empty() {
        set_status(hwnd, "No scanner found. Connect a scanner and try Refresh.");
        return;
    }

    let device_idx = get_combo_sel(hwnd, SCAN_ID_DEVICE_COMBO);
    let Some(device) = devices.get(device_idx) else {
        set_status(hwnd, "No device selected.");
        return;
    };

    let dpi_text = get_combo_text(hwnd, SCAN_ID_DPI_COMBO);
    let dpi: i32 = dpi_text.trim().parse().unwrap_or(300);
    let color_idx = get_combo_sel(hwnd, SCAN_ID_COLOR_COMBO);
    let color_mode = match color_idx {
        0 => ColorMode::Color,
        1 => ColorMode::Grayscale,
        2 => ColorMode::Bw,
        _ => ColorMode::Grayscale,
    };

    let options = scanner::ScanOptions {
        dpi,
        color_mode,
        ..Default::default()
    };

    set_status(hwnd, &format!("Scanning with {} at {} DPI...", device.name(), dpi));

    match device.scan_page(&options) {
        Ok(page) => {
            set_status(hwnd, &format!("Scan complete: {} bytes, {} OCR chars", page.image_bytes.len(), page.ocr_text.len()));

            // Insert the scanned page into the document
            if let Some(bridge) = crate::richedit_bridge_clone() {
                // Insert the OCR text at the caret
                if !page.ocr_text.is_empty() {
                    bridge.insert_text_at_caret(&page.ocr_text);
                }
                // Insert the image at the caret
                if !page.image_bytes.is_empty() {
                    bridge.insert_image_at_caret(&page.image_bytes, Some("Scanned page"), None, None);
                }
            }
        }
        Err(e) => {
            set_status(hwnd, &format!("Scan failed: {e}"));
        }
    }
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
            return SendMessageW(combo, CB_GETCURSEL, Some(WPARAM(0)), Some(LPARAM(0))).0 as usize;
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

fn set_status(hwnd: HWND, text: &str) {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SetWindowTextW};
        if let Ok(child) = GetDlgItem(Some(hwnd), SCAN_ID_STATUS) {
            let wide = framework::to_wide(text);
            let _ = SetWindowTextW(child, PCWSTR(wide.as_ptr()));
        }
    }
}