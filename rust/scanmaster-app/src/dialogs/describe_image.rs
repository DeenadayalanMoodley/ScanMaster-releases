//! Describe Image dialog (Tier 3 item 20 of
//! `docs/plan-v2.22-phase1-dialogs.md`).
//!
//! Mirrors the C# "Describe Image with AI" flow — uses `ai_providers`
//! to generate an alt-text description for the image at the caret,
//! then sets it via `richedit_bridge::set_image_alt_text_at`.

use windows::core::PCWSTR;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Gdi::{COLOR_BTNFACE, GetSysColorBrush};
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, IsDialogMessageW, MSG, RegisterClassW, ShowWindow,
    CW_USEDEFAULT, IDC_ARROW, LoadCursorW, SW_SHOW, WINDOW_STYLE, WNDCLASSW, WM_CLOSE,
    WM_COMMAND, WM_KEYDOWN, WS_CAPTION, WS_EX_CONTROLPARENT, WS_EX_DLGMODALFRAME,
    WS_POPUPWINDOW, WS_SYSMENU,
};

use super::framework;

pub(crate) const WINDOW_CLASS_NAME: &str = "ScanMasterDescribeImageDialogClass";
pub(crate) const WINDOW_TITLE: &str = "Describe Image with AI";

pub(crate) const DI_ID_PROMPT_BOX: i32 = 5101;
pub(crate) const DI_ID_DESCRIBE_BTN: i32 = 5102;
pub(crate) const DI_ID_RESULT_BOX: i32 = 5103;
pub(crate) const DI_ID_APPLY_BTN: i32 = 5104;
pub(crate) const DI_ID_STATUS: i32 = 5105;
pub(crate) const DI_ID_CLOSE_BTN: i32 = 2;

/// Posted when a description request finishes (result in `DI_RESULT`).
const DI_WM_DONE: u32 = 0x8091;
static DI_RESULT: std::sync::Mutex<Option<(String, Result<String, String>)>> = std::sync::Mutex::new(None);
static DI_BUSY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

thread_local! {
    static DIALOG: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
    static OWNER_HWND: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
}

pub(crate) fn show_describe_image_dialog(hwnd_owner: HWND) {
    OWNER_HWND.with(|cell| *cell.borrow_mut() = Some(hwnd_owner));
    let hwnd = ensure_dialog();
    // Check if there's an image at the caret
    crate::with_active_editor(|editor| {
        let sel = editor.selection();
        if editor.image_at(sel.start).is_none() {
            set_status(hwnd, "No image found at the caret. Place the cursor on an image first.");
        } else {
            set_status(hwnd, "Image found. Click Describe to generate alt text.");
        }
    });
    framework::place_dialog(hwnd);
    unsafe { let _ = ShowWindow(hwnd, SW_SHOW); }
    framework::focus_first_control(hwnd);
}

pub(crate) fn route_describe_image_is_dialog_message(msg: &MSG) -> bool {
    DIALOG.with(|cell| {
        cell.borrow().map(|hwnd| unsafe { IsDialogMessageW(hwnd, msg).as_bool() }).unwrap_or(false)
    })
}

fn ensure_dialog() -> HWND {
    DIALOG.with(|cell| {
        if let Some(hwnd) = *cell.borrow() { return hwnd; }
        let instance = framework::module_handle();
        register_di_class(instance);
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
            ).expect("CreateWindowExW(describe image) failed")
        };
        create_di_controls(hwnd, instance);
        *cell.borrow_mut() = Some(hwnd);
        hwnd
    })
}

fn register_di_class(instance: windows::Win32::Foundation::HINSTANCE) {
    let class_w = framework::to_wide(WINDOW_CLASS_NAME);
    unsafe {
        let wc = WNDCLASSW {
            style: windows::Win32::UI::WindowsAndMessaging::WNDCLASS_STYLES(0),
            lpfnWndProc: Some(di_wndproc),
            cbClsExtra: 0, cbWndExtra: 0, hInstance: instance.into(),
            hIcon: windows::Win32::UI::WindowsAndMessaging::HICON(std::ptr::null_mut()),
            hCursor: LoadCursorW(None, IDC_ARROW).expect("LoadCursorW"),
            hbrBackground: windows::Win32::Graphics::Gdi::HBRUSH(GetSysColorBrush(COLOR_BTNFACE).0),
            lpszMenuName: PCWSTR::null(), lpszClassName: PCWSTR(class_w.as_ptr()),
        };
        let _ = RegisterClassW(&wc);
    }
}

fn create_di_controls(hwnd: HWND, instance: windows::Win32::Foundation::HINSTANCE) {
    let static_class = framework::to_wide("STATIC");
    let edit_class = framework::to_wide("EDIT");
    let button_class = framework::to_wide("BUTTON");

    framework::control(hwnd, instance, &static_class, "Describe the image at the caret using AI.", 0, 12, 10, 456, 30, 0);

    framework::control(hwnd, instance, &static_class, "Additional &prompt (optional):", 0, 12, 44, 200, 18, 0);
    framework::control(hwnd, instance, &edit_class, "",
        framework::MULTILINE_STYLE,
        12, 64, 456, 60, DI_ID_PROMPT_BOX);

    framework::control(hwnd, instance, &button_class, "&Describe", framework::PUSHBUTTON_STYLE, 12, 130, 100, 24, DI_ID_DESCRIBE_BTN);

    framework::control(hwnd, instance, &static_class, "Generated description:", 0, 12, 162, 200, 18, 0);
    framework::control(hwnd, instance, &edit_class, "",
        framework::MULTILINE_READONLY_STYLE,
        12, 182, 456, 120, DI_ID_RESULT_BOX);

    framework::control(hwnd, instance, &static_class, "", 0, 12, 308, 456, 18, DI_ID_STATUS);

    framework::control(hwnd, instance, &button_class, "&Apply as Alt Text", framework::PUSHBUTTON_STYLE, 12, 334, 120, 24, DI_ID_APPLY_BTN);
    framework::control(hwnd, instance, &button_class, "Close", framework::PUSHBUTTON_STYLE, 368, 334, 100, 24, DI_ID_CLOSE_BTN);
}

unsafe extern "system" fn di_wndproc(
    hwnd: HWND, msg: u32,
    wparam: windows::Win32::Foundation::WPARAM,
    lparam: windows::Win32::Foundation::LPARAM,
) -> windows::Win32::Foundation::LRESULT {
    match msg {
        WM_CLOSE => { framework::hide_dialog(hwnd); windows::Win32::Foundation::LRESULT(0) }
        WM_KEYDOWN if wparam.0 as u16 == VK_ESCAPE.0 as u16 => { framework::hide_dialog(hwnd); windows::Win32::Foundation::LRESULT(0) }
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as i32;
            match id {
                DI_ID_CLOSE_BTN => framework::hide_dialog(hwnd),
                DI_ID_DESCRIBE_BTN => do_describe(hwnd),
                DI_ID_APPLY_BTN => do_apply(hwnd),
                _ => {}
            }
            windows::Win32::Foundation::LRESULT(0)
        }
        DI_WM_DONE => { on_describe_done(hwnd); windows::Win32::Foundation::LRESULT(0) }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn do_describe(hwnd: HWND) {
    let image = crate::with_active_editor(|editor| {
        let sel = editor.selection();
        editor.image_at(sel.start)
    }).flatten();
    let Some(image) = image else {
        set_status(hwnd, "No image at the caret.");
        return;
    };

    let Some(db) = crate::preferences_db_for_dialogs() else {
        set_status(hwnd, "Preferences not available.");
        return;
    };
    if !db.get_setting_bool("prefs.ai_enabled", false) {
        set_status(hwnd, "AI is not enabled. Configure in Preferences > AI.");
        return;
    }

    let provider_key = db.get_setting("prefs.ai_provider")
        .unwrap_or_else(|| scanmaster_core::ai::provider_keys::OPENAI.to_string());
    let Some(provider) = crate::ai_providers::get(&provider_key) else {
        set_status(hwnd, &format!("Provider '{provider_key}' not recognised. Open Preferences > AI."));
        return;
    };
    if !provider.supports_vision() {
        set_status(hwnd, &format!("{} does not support image input. Choose a vision-capable provider in Preferences > AI.", provider.display_name()));
        return;
    }

    let model = db.get_setting("prefs.ai_model").unwrap_or_default();
    if model.is_empty() {
        set_status(hwnd, "No model selected. Open Preferences > AI and click Refresh models.");
        return;
    }

    let api_key = db.get_setting(&format!("prefs.ai_api_key_{provider_key}"));
    if provider.requires_api_key() && api_key.as_deref().map(|s| s.trim().is_empty()).unwrap_or(true) {
        set_status(hwnd, &format!("{} API key not configured.", provider.display_name()));
        return;
    }
    let base_url = if provider_key == scanmaster_core::ai::provider_keys::OLLAMA {
        db.get_setting("prefs.ai_ollama_host").or_else(|| Some("http://localhost:11434".to_string()))
    } else {
        None
    };
    let cfg = scanmaster_core::ai::AiProviderConfig {
        api_key: api_key.map(|s| s.trim().to_string()),
        base_url,
        model,
    };

    let extra_prompt = get_text(hwnd, DI_ID_PROMPT_BOX);
    let user_prompt = if extra_prompt.trim().is_empty() {
        "Describe this image concisely for use as alt text for a blind or low-vision reader. Focus on the content and purpose of the image, not its visual style.".to_string()
    } else {
        format!("Describe this image concisely for use as alt text for a blind or low-vision reader.\n\n{}", extra_prompt.trim())
    };
    let req = scanmaster_core::ai::AiCompletionRequest {
        system_prompt: "You write concise, accurate alt text for images in documents, for blind and low-vision readers.".to_string(),
        user_prompt,
        temperature: 0.3,
        max_tokens: 512,
    };

    set_status(hwnd, &format!("Waiting for {} ({})...", provider.display_name(), cfg.model));
    set_text(hwnd, DI_ID_RESULT_BOX, "");

    // On a worker thread, so the app stays responsive while it waits.
    if DI_BUSY.swap(true, std::sync::atomic::Ordering::SeqCst) {
        set_status(hwnd, "Still waiting for the previous description.");
        return;
    }
    let name = provider.display_name().to_string();
    let hwnd_raw = hwnd.0 as usize;
    let bytes = image.bytes.clone();
    std::thread::spawn(move || {
        let result = match crate::ai_providers::get(&provider_key) {
            Some(provider) => provider.complete_with_images(&req, &[bytes], &cfg).map(|r| r.trim().to_string()).map_err(|e| e.to_string()),
            None => Err(format!("Provider '{provider_key}' not recognised.")),
        };
        *DI_RESULT.lock().unwrap() = Some((name, result));
        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                Some(HWND(hwnd_raw as *mut _)), DI_WM_DONE,
                windows::Win32::Foundation::WPARAM(0), windows::Win32::Foundation::LPARAM(0),
            );
        }
    });
}

/// Shows the description (or the error) and puts focus on it.
fn on_describe_done(hwnd: HWND) {
    DI_BUSY.store(false, std::sync::atomic::Ordering::SeqCst);
    let Some((name, result)) = DI_RESULT.lock().unwrap().take() else { return };
    match result {
        Ok(description) => {
            set_text(hwnd, DI_ID_RESULT_BOX, &description);
            set_status(hwnd, &format!("Description received from {name}. Press Apply to use it as alt text."));
        }
        Err(e) => {
            set_text(hwnd, DI_ID_RESULT_BOX, &format!("Error from {name}: {e}"));
            set_status(hwnd, &format!("Error: {e}"));
        }
    }
    framework::focus_control(hwnd, DI_ID_RESULT_BOX);
}

fn do_apply(hwnd: HWND) {
    let alt_text = get_text(hwnd, DI_ID_RESULT_BOX);
    if alt_text.is_empty() { return; }
    let applied = crate::with_active_editor(|editor| {
        let sel = editor.selection();
        editor.set_image_alt_text_at(sel.start, &alt_text)
    }).unwrap_or(false);
    if applied {
        set_status(hwnd, "Alt text applied.");
    } else {
        set_status(hwnd, "No image at the caret.");
    }
}

fn set_status(hwnd: HWND, text: &str) {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SetWindowTextW};
        if let Ok(child) = GetDlgItem(Some(hwnd), DI_ID_STATUS) {
            let wide = framework::to_wide(text);
            let _ = SetWindowTextW(child, PCWSTR(wide.as_ptr()));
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

fn get_text(hwnd: HWND, id: i32) -> String {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::GetDlgItem;
        if let Ok(child) = GetDlgItem(Some(hwnd), id) {
            return framework::get_control_text(child);
        }
    }
    String::new()
}