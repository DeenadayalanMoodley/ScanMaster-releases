//! Camera Capture dialog - real port of `CameraCaptureDialog.xaml.cs`.
//! Real gap fixed: `Scan > Capture from Camera` used to be a `println!`
//! stub with no dialog at all. Real device enumeration + real photo
//! capture via `crate::camera_capture` (`Windows.Devices.Enumeration` +
//! `Windows.Media.Capture` WinRT). See `camera_capture.rs`'s own doc
//! comment for the one real, deliberate scope cut vs C# (no continuous
//! live preview - capture-on-demand only).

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

pub(crate) const WINDOW_CLASS_NAME: &str = "ScanMasterCameraCaptureDialogClass";
pub(crate) const WINDOW_TITLE: &str = "Capture from Camera";

pub(crate) const CC_ID_CAMERA_COMBO: i32 = 5701;
pub(crate) const CC_ID_REFRESH_BTN: i32 = 5702;
pub(crate) const CC_ID_CAPTURE_BTN: i32 = 5703;
pub(crate) const CC_ID_OCR_CHECK: i32 = 5704;
pub(crate) const CC_ID_STATUS: i32 = 5705;
pub(crate) const CC_ID_INSERT_BTN: i32 = 5706;
pub(crate) const CC_ID_CLOSE_BTN: i32 = 2;

thread_local! {
    static DIALOG: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
    static OWNER_HWND: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
    static CAMERAS: std::cell::RefCell<Vec<crate::camera_capture::CameraDevice>> = const { std::cell::RefCell::new(Vec::new()) };
    static CAPTURED: std::cell::RefCell<Option<Vec<u8>>> = const { std::cell::RefCell::new(None) };
}

pub(crate) fn show_camera_capture_dialog(hwnd_owner: HWND) {
    OWNER_HWND.with(|cell| *cell.borrow_mut() = Some(hwnd_owner));
    let hwnd = ensure_dialog();
    CAPTURED.with(|c| *c.borrow_mut() = None);
    set_enabled(hwnd, CC_ID_INSERT_BTN, false);
    let default_ocr = crate::preferences_db_for_dialogs()
        .map(|db| db.get_setting_bool("prefs.ai_proofread_ocr_default", false) || db.get_setting_bool("prefs.ai_describe_images_default", false))
        .unwrap_or(false);
    set_checked(hwnd, CC_ID_OCR_CHECK, default_ocr);
    refresh_cameras(hwnd);
    framework::place_dialog(hwnd);
    unsafe { let _ = ShowWindow(hwnd, SW_SHOW); }
    framework::focus_first_control(hwnd);
}

pub(crate) fn route_camera_capture_is_dialog_message(msg: &MSG) -> bool {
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
                CW_USEDEFAULT, CW_USEDEFAULT, 440, 260,
                OWNER_HWND.with(|c| c.borrow().clone()),
                None, Some(instance), None,
            ).expect("CreateWindowExW(camera capture) failed")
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
    let static_class = framework::to_wide("STATIC");
    let button_class = framework::to_wide("BUTTON");
    let combobox_class = framework::to_wide("COMBOBOX");

    framework::control(hwnd, instance, &static_class, "&Camera:", 0, 12, 12, 60, 18, 0);
    framework::control(hwnd, instance, &combobox_class, "",
        windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0 | 0x0003 /* CBS_DROPDOWNLIST */,
        76, 10, 250, 200, CC_ID_CAMERA_COMBO);
    framework::control(hwnd, instance, &button_class, "&Refresh", framework::PUSHBUTTON_STYLE, 334, 9, 90, 22, CC_ID_REFRESH_BTN);

    framework::control(hwnd, instance, &button_class, "Run &OCR on the captured image", framework::CHECKBOX_STYLE, 12, 46, 260, 20, CC_ID_OCR_CHECK);

    framework::control(hwnd, instance, &static_class, "", 0, 12, 80, 400, 40, CC_ID_STATUS);

    framework::control(hwnd, instance, &button_class, "Ca&pture", framework::PUSHBUTTON_STYLE, 12, 190, 90, 26, CC_ID_CAPTURE_BTN);
    framework::control(hwnd, instance, &button_class, "&Insert", framework::PUSHBUTTON_STYLE, 112, 190, 90, 26, CC_ID_INSERT_BTN);
    framework::control(hwnd, instance, &button_class, "Close", framework::PUSHBUTTON_STYLE, 336, 190, 90, 26, CC_ID_CLOSE_BTN);
}

fn refresh_cameras(hwnd: HWND) {
    set_text(hwnd, CC_ID_STATUS, "Searching for cameras…");
    match crate::camera_capture::enumerate_cameras_blocking() {
        Ok(cameras) => {
            unsafe {
                use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, CB_RESETCONTENT, CB_ADDSTRING, CB_SETCURSEL};
                if let Ok(combo) = GetDlgItem(Some(hwnd), CC_ID_CAMERA_COMBO) {
                    let _ = SendMessageW(combo, CB_RESETCONTENT, Some(WPARAM(0)), Some(LPARAM(0)));
                    for cam in &cameras {
                        let wide = framework::to_wide(&cam.name);
                        let _ = SendMessageW(combo, CB_ADDSTRING, Some(WPARAM(0)), Some(LPARAM(wide.as_ptr() as isize)));
                    }
                    if !cameras.is_empty() {
                        let _ = SendMessageW(combo, CB_SETCURSEL, Some(WPARAM(0)), Some(LPARAM(0)));
                    }
                }
            }
            let count = cameras.len();
            let status = if count > 0 {
                format!("Found {count} camera(s). Select one and click Capture.")
            } else {
                "No cameras found. Connect a camera and click Refresh.".to_string()
            };
            set_text(hwnd, CC_ID_STATUS, &status);
            set_enabled(hwnd, CC_ID_CAPTURE_BTN, count > 0);
            CAMERAS.with(|c| *c.borrow_mut() = cameras);
        }
        Err(e) => {
            set_text(hwnd, CC_ID_STATUS, &format!("Cannot enumerate cameras: {e}"));
            set_enabled(hwnd, CC_ID_CAPTURE_BTN, false);
        }
    }
}

fn selected_camera_id(hwnd: HWND) -> Option<String> {
    let idx = unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, CB_GETCURSEL};
        let Ok(combo) = GetDlgItem(Some(hwnd), CC_ID_CAMERA_COMBO) else { return None };
        let sel = SendMessageW(combo, CB_GETCURSEL, Some(WPARAM(0)), Some(LPARAM(0))).0;
        if sel < 0 { return None; }
        sel as usize
    };
    CAMERAS.with(|c| c.borrow().get(idx).map(|cam| cam.id.clone()))
}

fn do_capture(hwnd: HWND) {
    let Some(device_id) = selected_camera_id(hwnd) else {
        set_text(hwnd, CC_ID_STATUS, "Select a camera first.");
        return;
    };
    set_enabled(hwnd, CC_ID_CAPTURE_BTN, false);
    set_text(hwnd, CC_ID_STATUS, "Capturing…");
    match crate::camera_capture::capture_photo_blocking(&device_id) {
        Ok(bytes) => {
            let kb = bytes.len() / 1024;
            CAPTURED.with(|c| *c.borrow_mut() = Some(bytes));
            set_text(hwnd, CC_ID_STATUS, &format!("Captured {kb} KB. Click Insert to add to document."));
            set_enabled(hwnd, CC_ID_INSERT_BTN, true);
        }
        Err(e) => {
            set_text(hwnd, CC_ID_STATUS, &format!("Capture failed: {e}"));
        }
    }
    set_enabled(hwnd, CC_ID_CAPTURE_BTN, true);
}

fn do_insert(hwnd: HWND) {
    let Some(captured) = CAPTURED.with(|c| c.borrow().clone()) else { return };

    // Preferences > Scanning clean-up (straighten, crop, flatten a page
    // photographed at an angle, ...); a book spread can become two pages.
    let processing = crate::image_processing::ScanProcessing::load();
    let images = if processing.any() {
        set_text(hwnd, CC_ID_STATUS, "Cleaning up the picture…");
        match processing.process(&captured, None) {
            Ok(images) => images,
            Err(e) => {
                set_text(hwnd, CC_ID_STATUS, &format!("Clean-up failed, inserting the picture as taken: {e}"));
                vec![captured]
            }
        }
    } else {
        vec![captured]
    };

    let want_ocr = get_checked(hwnd, CC_ID_OCR_CHECK);
    let (engine, lang) = crate::preferences_db_for_dialogs()
        .map(|db| {
            let engine_str = db.get_setting("prefs.scan_ocr_engine").or_else(|| db.get_setting("prefs.ocr_engine")).unwrap_or_else(|| "windows".to_string());
            let lang = db.get_setting("prefs.scan_ocr_lang").or_else(|| db.get_setting("prefs.ocr_lang")).unwrap_or_else(|| "en".to_string());
            (crate::scanner::OcrEngine::from_str(&engine_str), lang)
        })
        .unwrap_or((crate::scanner::OcrEngine::Windows, "en".to_string()));
    for bytes in images {
        let mut ocr_text = String::new();
        if want_ocr {
            set_text(hwnd, CC_ID_STATUS, "Running OCR…");
            let result = match engine {
                crate::scanner::OcrEngine::Windows => crate::ocr_windows::recognize_blocking(&bytes, &lang),
                crate::scanner::OcrEngine::Tesseract => crate::ocr_tesseract::recognize(&bytes, &lang),
                crate::scanner::OcrEngine::Paddle => crate::ocr_paddle::recognize(&bytes, &lang),
                _ => crate::ocr_windows::recognize_blocking(&bytes, &lang),
            };
            match result {
                Ok(r) => ocr_text = r.text,
                Err(e) => {
                    set_text(hwnd, CC_ID_STATUS, &format!("OCR failed: {e}"));
                    return;
                }
            }
        }
        crate::with_active_editor(|editor| {
            editor.insert_image_at_caret(&bytes, None, None, None);
            if !ocr_text.is_empty() {
                editor.insert_at_caret(&format!("\r\n{ocr_text}\r\n"));
            }
        });
    }

    set_text(hwnd, CC_ID_STATUS, "Inserted into the document.");
    set_enabled(hwnd, CC_ID_INSERT_BTN, false);
    CAPTURED.with(|c| *c.borrow_mut() = None);
}

unsafe extern "system" fn wndproc(
    hwnd: HWND, msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_CLOSE => { framework::hide_dialog(hwnd); LRESULT(0) }
        WM_KEYDOWN if wparam.0 as u16 == VK_ESCAPE.0 as u16 => { framework::hide_dialog(hwnd); LRESULT(0) }
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as i32;
            match id {
                CC_ID_CLOSE_BTN => framework::hide_dialog(hwnd),
                CC_ID_REFRESH_BTN => {
                    refresh_cameras(hwnd);
                    // Focus the refreshed list; if it's empty, say so.
                    if CAMERAS.with(|c| c.borrow().is_empty()) {
                        let _ = crate::show_message_box(hwnd, "No cameras found. Connect a camera and press Refresh.", "Camera Capture");
                    } else {
                        framework::focus_control(hwnd, CC_ID_CAMERA_COMBO);
                    }
                }
                CC_ID_CAPTURE_BTN => do_capture(hwnd),
                CC_ID_INSERT_BTN => do_insert(hwnd),
                _ => {}
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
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

fn set_checked(hwnd: HWND, id: i32, on: bool) {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::GetDlgItem;
        if let Ok(child) = GetDlgItem(Some(hwnd), id) {
            framework::set_checked(child, on);
        }
    }
}

fn get_checked(hwnd: HWND, id: i32) -> bool {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, BM_GETCHECK};
        use windows::Win32::UI::Controls::BST_CHECKED;
        if let Ok(child) = GetDlgItem(Some(hwnd), id) {
            return SendMessageW(child, BM_GETCHECK, Some(WPARAM(0)), Some(LPARAM(0))).0 as u32 == BST_CHECKED.0 as u32;
        }
    }
    false
}
