//! Describe Image dialog: describes the image at the caret with the AI
//! provider set in Preferences > AI, using a prompt made for the type of
//! graphic - chart, map, equation, diagram, photograph... (see
//! `scanmaster_core::image_classes`; 137 types). The type is chosen in the
//! dialog or detected by the model first.
//!
//! Two kinds of description: short alt text (applied to the image) or a long,
//! structured description (headings, tables, lists) inserted after the image.

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Gdi::{COLOR_BTNFACE, GetSysColorBrush};
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetDlgItem, IsDialogMessageW, LoadCursorW, RegisterClassW, SendMessageW, ShowWindow, CB_ADDSTRING,
    CB_GETCURSEL, CB_RESETCONTENT, CB_SETCURSEL, CW_USEDEFAULT, IDC_ARROW, MSG, SW_SHOW, WINDOW_STYLE, WM_CLOSE, WM_COMMAND, WM_KEYDOWN,
    WNDCLASSW, WS_CAPTION, WS_EX_CONTROLPARENT, WS_EX_DLGMODALFRAME, WS_POPUPWINDOW, WS_SYSMENU,
};

use scanmaster_core::image_classes::{ImageDescriptions, Length};

use super::framework;

pub(crate) const WINDOW_CLASS_NAME: &str = "ScanMasterDescribeImageDialogClass";
pub(crate) const WINDOW_TITLE: &str = "Describe Image with AI";

pub(crate) const DI_ID_PROMPT_BOX: i32 = 5101;
pub(crate) const DI_ID_DESCRIBE_BTN: i32 = 5102;
pub(crate) const DI_ID_RESULT_BOX: i32 = 5103;
pub(crate) const DI_ID_APPLY_BTN: i32 = 5104;
pub(crate) const DI_ID_STATUS: i32 = 5105;
const DI_ID_TYPE: i32 = 5106;
const DI_ID_LENGTH: i32 = 5107;
const DI_ID_RESULT_LABEL: i32 = 5108;
pub(crate) const DI_ID_CLOSE_BTN: i32 = 2;

/// Posted when a description request finishes (result in `DI_RESULT`).
const DI_WM_DONE: u32 = 0x8091;

/// A finished request: provider name, detected type (when detecting), the
/// length asked for, and the description or error.
struct Outcome {
    provider: String,
    detected: Option<String>,
    length: Length,
    result: Result<String, String>,
}
static DI_RESULT: std::sync::Mutex<Option<Outcome>> = std::sync::Mutex::new(None);
static DI_BUSY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

thread_local! {
    static DIALOG: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
    static OWNER_HWND: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
    /// The type paths in the Image type list (index 0 = detect).
    static TYPE_PATHS: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
    /// The length of the description now in the result box.
    static RESULT_LENGTH: std::cell::Cell<Length> = const { std::cell::Cell::new(Length::Short) };
}

/// The types and prompts: `image_descriptions.json` in the data folder if
/// there is one (so they can be edited), else the built-in set.
pub(crate) fn image_descriptions() -> ImageDescriptions {
    let custom = crate::app_paths_for_dialogs().ok().map(|p| p.user_data_directory.join("image_descriptions.json"));
    if let Some(path) = custom.filter(|p| p.is_file()) {
        match std::fs::read_to_string(&path).map_err(|e| e.to_string()).and_then(|s| ImageDescriptions::parse(&s)) {
            Ok(d) => return d,
            Err(e) => scanmaster_core::logging::log_warn("Describe", &format!("{}: {e}; using the built-in types", path.display())),
        }
    }
    ImageDescriptions::builtin()
}

pub(crate) fn show_describe_image_dialog(hwnd_owner: HWND) {
    OWNER_HWND.with(|cell| *cell.borrow_mut() = Some(hwnd_owner));
    let hwnd = ensure_dialog();
    fill_types(hwnd);
    let has_image = crate::with_active_editor(|editor| editor.image_at(editor.selection().start).is_some()).unwrap_or(false);
    set_status(hwnd, if has_image { "Choose the type and kind of description, then Describe." } else { "No image at the caret: put the cursor on an image first." });
    framework::place_dialog(hwnd);
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
    }
    framework::focus_first_control(hwnd);
}

pub(crate) fn route_describe_image_is_dialog_message(msg: &MSG) -> bool {
    DIALOG.with(|cell| cell.borrow().map(|hwnd| unsafe { IsDialogMessageW(hwnd, msg).as_bool() }).unwrap_or(false))
}

fn ensure_dialog() -> HWND {
    DIALOG.with(|cell| {
        if let Some(hwnd) = *cell.borrow() {
            return hwnd;
        }
        let instance = framework::module_handle();
        let class_w = framework::to_wide(WINDOW_CLASS_NAME);
        unsafe {
            let wc = WNDCLASSW {
                lpfnWndProc: Some(di_wndproc),
                hInstance: instance.into(),
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                hbrBackground: windows::Win32::Graphics::Gdi::HBRUSH(GetSysColorBrush(COLOR_BTNFACE).0),
                lpszClassName: PCWSTR(class_w.as_ptr()),
                ..Default::default()
            };
            let _ = RegisterClassW(&wc);
        }
        let title_w = framework::to_wide(WINDOW_TITLE);
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_DLGMODALFRAME | WS_EX_CONTROLPARENT,
                PCWSTR(class_w.as_ptr()),
                PCWSTR(title_w.as_ptr()),
                WS_CAPTION | WS_SYSMENU | WS_POPUPWINDOW | WINDOW_STYLE(0),
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                560,
                520,
                OWNER_HWND.with(|c| *c.borrow()),
                None,
                Some(instance),
                None,
            )
            .expect("CreateWindowExW(describe image) failed")
        };
        create_controls(hwnd, instance);
        *cell.borrow_mut() = Some(hwnd);
        hwnd
    })
}

fn create_controls(hwnd: HWND, instance: windows::Win32::Foundation::HINSTANCE) {
    let static_class = framework::to_wide("STATIC");
    let edit_class = framework::to_wide("EDIT");
    let button_class = framework::to_wide("BUTTON");
    let combo_class = framework::to_wide("COMBOBOX");
    let combo_style = windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0 | 0x0003 | 0x0020_0000; // drop-down list, scroll bar
    // Each control straight after its label (screen readers name it from that).
    framework::control(hwnd, instance, &static_class, "Image &type:", 0, 12, 14, 120, 18, 0);
    framework::control(hwnd, instance, &combo_class, "", combo_style, 140, 12, 396, 400, DI_ID_TYPE);
    framework::control(hwnd, instance, &static_class, "&Kind of description:", 0, 12, 46, 120, 18, 0);
    let length = framework::control(hwnd, instance, &combo_class, "", combo_style, 140, 44, 396, 120, DI_ID_LENGTH);
    for item in ["Short alt text (set on the image)", "Long description (added after the image)"] {
        let w = framework::to_wide(item);
        unsafe {
            let _ = SendMessageW(length, CB_ADDSTRING, Some(WPARAM(0)), Some(LPARAM(w.as_ptr() as isize)));
        }
    }
    framework::control(hwnd, instance, &static_class, "Additional &prompt (optional):", 0, 12, 80, 300, 18, 0);
    let prompt = framework::control(hwnd, instance, &edit_class, "", framework::MULTILINE_STYLE, 12, 100, 524, 56, DI_ID_PROMPT_BOX);
    framework::disable_tab_capture(prompt);
    framework::control(hwnd, instance, &button_class, "&Describe", framework::DEFAULT_PUSHBUTTON_STYLE, 12, 164, 110, 26, DI_ID_DESCRIBE_BTN);
    framework::control(hwnd, instance, &static_class, "Generated d&escription:", 0, 12, 200, 524, 18, DI_ID_RESULT_LABEL);
    let result = framework::control(hwnd, instance, &edit_class, "", framework::MULTILINE_STYLE, 12, 220, 524, 180, DI_ID_RESULT_BOX);
    framework::disable_tab_capture(result);
    framework::control(hwnd, instance, &static_class, "", 0, 12, 406, 524, 34, DI_ID_STATUS);
    framework::control(hwnd, instance, &button_class, "&Apply as Alt Text", framework::PUSHBUTTON_STYLE, 12, 446, 170, 26, DI_ID_APPLY_BTN);
    framework::control(hwnd, instance, &button_class, "Close", framework::PUSHBUTTON_STYLE, 436, 446, 100, 26, DI_ID_CLOSE_BTN);
}

fn item(hwnd: HWND, id: i32) -> HWND {
    unsafe { GetDlgItem(Some(hwnd), id).unwrap_or_default() }
}

fn combo_sel(hwnd: HWND, id: i32) -> i32 {
    unsafe { SendMessageW(item(hwnd, id), CB_GETCURSEL, None, None).0 as i32 }
}

fn setting(key: &str) -> Option<String> {
    crate::preferences_db_for_dialogs().and_then(|db| db.get_setting(key))
}

fn save_setting(key: &str, value: &str) {
    if let Some(db) = crate::preferences_db_for_dialogs() {
        let _ = db.set_setting(key, value);
    }
}

/// Fills the Image type list (detect, then every type as "Group > Type"),
/// choosing the last-used type and kind of description.
fn fill_types(hwnd: HWND) {
    let descriptions = image_descriptions();
    let mut paths = vec![String::new()];
    paths.extend(descriptions.entries().into_iter().map(|e| e.path));
    let combo = item(hwnd, DI_ID_TYPE);
    unsafe {
        let _ = SendMessageW(combo, CB_RESETCONTENT, None, None);
        for (i, path) in paths.iter().enumerate() {
            let label = if i == 0 { "Detect automatically".to_string() } else { path.clone() };
            let w = framework::to_wide(&label);
            let _ = SendMessageW(combo, CB_ADDSTRING, Some(WPARAM(0)), Some(LPARAM(w.as_ptr() as isize)));
        }
        let saved = setting("prefs.describe_image_type").unwrap_or_default();
        let index = paths.iter().position(|p| *p == saved).unwrap_or(0);
        let _ = SendMessageW(combo, CB_SETCURSEL, Some(WPARAM(index)), None);
        let long = setting("prefs.describe_image_length").as_deref() == Some("long");
        let _ = SendMessageW(item(hwnd, DI_ID_LENGTH), CB_SETCURSEL, Some(WPARAM(usize::from(long))), None);
    }
    TYPE_PATHS.with(|t| *t.borrow_mut() = paths);
}

fn chosen_length(hwnd: HWND) -> Length {
    if combo_sel(hwnd, DI_ID_LENGTH) == 1 { Length::Long } else { Length::Short }
}

/// Fails with a message the user hears (the status line isn't read out).
fn fail(hwnd: HWND, message: &str) {
    set_status(hwnd, message);
    let _ = crate::show_message_box(hwnd, message, WINDOW_TITLE);
}

fn do_describe(hwnd: HWND) {
    let image = crate::with_active_editor(|editor| editor.image_at(editor.selection().start)).flatten();
    let Some(image) = image else { return fail(hwnd, "There's no image at the caret. Put the cursor on an image first.") };
    let Some(db) = crate::preferences_db_for_dialogs() else { return fail(hwnd, "Preferences are not available.") };
    if !db.get_setting_bool("prefs.ai_enabled", false) {
        return fail(hwnd, "AI is turned off. Turn it on in Tools > Preferences > AI.");
    }
    let provider_key = db.get_setting("prefs.ai_provider").unwrap_or_else(|| scanmaster_core::ai::provider_keys::OPENAI.to_string());
    let Some(provider) = crate::ai_providers::get(&provider_key) else {
        return fail(hwnd, &format!("Provider '{provider_key}' isn't recognised. Choose one in Tools > Preferences > AI."));
    };
    if !provider.supports_vision() {
        return fail(hwnd, &format!("{} can't read images. Choose a vision-capable provider in Tools > Preferences > AI.", provider.display_name()));
    }
    let model = db.get_setting("prefs.ai_model").unwrap_or_default();
    if model.is_empty() {
        return fail(hwnd, "No model is chosen. Open Tools > Preferences > AI and choose one (Refresh models lists them).");
    }
    let api_key = db.get_setting(&format!("prefs.ai_api_key_{provider_key}"));
    if provider.requires_api_key() && api_key.as_deref().map(|s| s.trim().is_empty()).unwrap_or(true) {
        return fail(hwnd, &format!("{} needs an API key: add it in Tools > Preferences > AI.", provider.display_name()));
    }
    let base_url = (provider_key == scanmaster_core::ai::provider_keys::OLLAMA)
        .then(|| db.get_setting("prefs.ai_ollama_host").unwrap_or_else(|| "http://localhost:11434".to_string()));
    let cfg = scanmaster_core::ai::AiProviderConfig { api_key: api_key.map(|s| s.trim().to_string()), base_url, model };

    let type_index = combo_sel(hwnd, DI_ID_TYPE).max(0) as usize;
    let chosen_type = TYPE_PATHS.with(|t| t.borrow().get(type_index).cloned()).unwrap_or_default();
    let length = chosen_length(hwnd);
    save_setting("prefs.describe_image_type", &chosen_type);
    save_setting("prefs.describe_image_length", if length == Length::Long { "long" } else { "short" });
    let extra = get_text(hwnd, DI_ID_PROMPT_BOX);

    if DI_BUSY.swap(true, std::sync::atomic::Ordering::SeqCst) {
        return fail(hwnd, "Still waiting for the previous description.");
    }
    set_status(
        hwnd,
        &format!("{} ({}) is {}…", provider.display_name(), cfg.model, if chosen_type.is_empty() { "working out the type, then describing" } else { "describing" }),
    );
    set_text(hwnd, DI_ID_RESULT_BOX, "");
    let name = provider.display_name().to_string();
    let hwnd_raw = hwnd.0 as usize;
    let bytes = image.bytes.clone();
    std::thread::spawn(move || {
        let descriptions = image_descriptions();
        let ask = |system: &str, user: String, max_tokens: i64| -> Result<String, String> {
            let p = crate::ai_providers::get(&provider_key).ok_or("Provider not recognised.")?;
            let req = scanmaster_core::ai::AiCompletionRequest { system_prompt: system.to_string(), user_prompt: user, temperature: 0.2, max_tokens };
            p.complete_with_images(&req, std::slice::from_ref(&bytes), &cfg).map(|r| r.trim().to_string()).map_err(|e| e.to_string())
        };
        let mut detected = None;
        let result = (|| {
            let class_path = if chosen_type.is_empty() {
                let reply = ask("You classify images for an accessibility tool.", descriptions.classification_prompt(), 60)?;
                let found = descriptions.parse_classification(&reply).map(|e| e.path);
                detected = Some(found.clone().unwrap_or_else(|| "not recognised (general description)".to_string()));
                found
            } else {
                Some(chosen_type.clone())
            };
            let entry = class_path.as_deref().and_then(|p| descriptions.find(p));
            let prompt = descriptions.description_prompt(entry.as_ref().map(|e| e.class), length, &extra);
            let system = "You describe images in documents for blind and low-vision readers, accurately and without guessing beyond what is shown.";
            ask(system, prompt, if length == Length::Long { 4096 } else { 600 })
        })();
        *DI_RESULT.lock().unwrap() = Some(Outcome { provider: name, detected, length, result });
        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(Some(HWND(hwnd_raw as *mut _)), DI_WM_DONE, WPARAM(0), LPARAM(0));
        }
    });
}

/// Shows the description (or the error) and puts focus on it. Its label
/// says the detected type, so a screen reader announces it with the box.
fn on_describe_done(hwnd: HWND) {
    DI_BUSY.store(false, std::sync::atomic::Ordering::SeqCst);
    let Some(outcome) = DI_RESULT.lock().unwrap().take() else { return };
    let label = match &outcome.detected {
        Some(t) => format!("Generated d&escription (detected type: {t}):"),
        None => "Generated d&escription:".to_string(),
    };
    set_text(hwnd, DI_ID_RESULT_LABEL, &label);
    RESULT_LENGTH.with(|c| c.set(outcome.length));
    set_text(hwnd, DI_ID_APPLY_BTN, if outcome.length == Length::Long { "&Insert After Image" } else { "&Apply as Alt Text" });
    match outcome.result {
        Ok(description) => {
            set_text(hwnd, DI_ID_RESULT_BOX, &description.replace("\r\n", "\n").replace('\n', "\r\n"));
            set_status(hwnd, &format!("Description from {}. You can edit it, then {}.", outcome.provider, if outcome.length == Length::Long { "insert it after the image" } else { "apply it as alt text" }));
        }
        Err(e) => {
            set_text(hwnd, DI_ID_RESULT_BOX, &format!("Error from {}: {e}", outcome.provider));
            set_status(hwnd, &format!("Error: {e}"));
        }
    }
    framework::focus_control(hwnd, DI_ID_RESULT_BOX);
}

fn do_apply(hwnd: HWND) {
    let text = get_text(hwnd, DI_ID_RESULT_BOX).replace("\r\n", "\n");
    if text.trim().is_empty() || text.starts_with("Error from ") {
        return fail(hwnd, "There's no description to use yet: press Describe first.");
    }
    if RESULT_LENGTH.with(std::cell::Cell::get) == Length::Long {
        let html = long_description_html(&text);
        let inserted = crate::with_active_editor(|editor| {
            let pos = editor.selection().start;
            if editor.image_at(pos).is_none() {
                return None;
            }
            // Give the image a short pointer to the description if it has no alt text.
            if editor.image_at(pos).is_some_and(|i| i.alt_text.as_deref().unwrap_or("").trim().is_empty()) {
                editor.set_image_alt_text_at(pos, "Described in the text after the image.");
            }
            Some(editor.insert_html_after_paragraph(&html))
        })
        .flatten();
        match inserted {
            Some(true) => {
                set_status(hwnd, "The description was added after the image.");
                let _ = crate::show_message_box(hwnd, "The description was added after the image.", WINDOW_TITLE);
            }
            Some(false) => fail(hwnd, "This editor can't insert formatted text; copy the description from the box instead."),
            None => fail(hwnd, "There's no image at the caret any more. Put the cursor back on the image."),
        }
        return;
    }
    let applied = crate::with_active_editor(|editor| editor.set_image_alt_text_at(editor.selection().start, text.trim())).unwrap_or(false);
    if applied {
        set_status(hwnd, "Alt text applied.");
        let _ = crate::show_message_box(hwnd, "Alt text applied to the image.", WINDOW_TITLE);
    } else {
        fail(hwnd, "There's no image at the caret any more. Put the cursor back on the image.");
    }
}

/// The long description as HTML to insert after the image: an "Image
/// description" label, then the Markdown with its headings moved down to
/// levels 5 and 6 so they sit under the document's own headings instead of
/// breaking its outline.
fn long_description_html(markdown: &str) -> String {
    let levels: Vec<usize> = markdown.lines().filter_map(|l| {
        let t = l.trim_start();
        let n = t.chars().take_while(|c| *c == '#').count();
        (n > 0 && n <= 6 && t[n..].starts_with(' ')).then_some(n)
    }).collect();
    let top = levels.iter().copied().min().unwrap_or(1);
    let demoted: String = markdown
        .lines()
        .map(|l| {
            let t = l.trim_start();
            let n = t.chars().take_while(|c| *c == '#').count();
            if n > 0 && n <= 6 && t[n..].starts_with(' ') {
                let level = (5 + n - top).min(6);
                format!("{} {}", "#".repeat(level), t[n..].trim())
            } else {
                l.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    format!("<p><strong>Image description</strong></p>{}", scanmaster_core::markdown::markdown_to_html(&demoted))
}

unsafe extern "system" fn di_wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> windows::Win32::Foundation::LRESULT {
    match msg {
        WM_CLOSE => {
            framework::hide_dialog(hwnd);
            windows::Win32::Foundation::LRESULT(0)
        }
        WM_KEYDOWN if wparam.0 as u16 == VK_ESCAPE.0 => {
            framework::hide_dialog(hwnd);
            windows::Win32::Foundation::LRESULT(0)
        }
        WM_COMMAND => {
            match (wparam.0 & 0xFFFF) as i32 {
                DI_ID_CLOSE_BTN => framework::hide_dialog(hwnd),
                DI_ID_DESCRIBE_BTN => do_describe(hwnd),
                DI_ID_APPLY_BTN => do_apply(hwnd),
                _ => {}
            }
            windows::Win32::Foundation::LRESULT(0)
        }
        DI_WM_DONE => {
            on_describe_done(hwnd);
            windows::Win32::Foundation::LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn set_status(hwnd: HWND, text: &str) {
    framework::set_control_text(item(hwnd, DI_ID_STATUS), text);
}

fn set_text(hwnd: HWND, id: i32, text: &str) {
    framework::set_control_text(item(hwnd, id), text);
}

fn get_text(hwnd: HWND, id: i32) -> String {
    framework::get_control_text(item(hwnd, id))
}

#[cfg(test)]
mod tests {
    use super::long_description_html;

    #[test]
    fn long_description_headings_sit_below_the_document_headings() {
        let html = long_description_html("Identify this as a bar chart.\n\n## Data\n\n| A | B |\n|---|---|\n| 1 | 2 |\n\n### Notes\n\nText.");
        assert!(html.starts_with("<p><strong>Image description</strong></p>"));
        assert!(html.contains("<h5>Data</h5>") && html.contains("<h6>Notes</h6>"), "{html}");
        assert!(html.contains("<table>"));
    }
}
