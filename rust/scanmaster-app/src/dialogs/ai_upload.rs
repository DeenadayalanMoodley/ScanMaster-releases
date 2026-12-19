//! File > Upload to AI: choose a file, a provider (any AI provider, or a
//! document service as in PDF import) and a model, edit the prompt (saved),
//! then Upload. The file is sent in the background with a progress window
//! (Cancel returns at once); the result opens as a new, untitled document
//! with real headings, lists and tables, and optionally the structured JSON
//! it was built from. See `crate::ai_upload` for how files are sent.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{COLOR_BTNFACE, GetSysColorBrush};
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetDlgItem, IsDialogMessageW, LoadCursorW, RegisterClassW, SendMessageW, ShowWindow, CB_ADDSTRING,
    CB_GETCURSEL, CB_RESETCONTENT, CB_SETCURSEL, CW_USEDEFAULT, IDC_ARROW, MSG, SW_SHOW, WINDOW_STYLE, WM_CLOSE, WM_COMMAND, WM_KEYDOWN,
    WNDCLASSW, WS_CAPTION, WS_EX_CONTROLPARENT, WS_EX_DLGMODALFRAME, WS_POPUPWINDOW, WS_SYSMENU,
};

use super::framework;
use crate::ai_upload::{self, Target};

pub(crate) const WINDOW_CLASS_NAME: &str = "ScanMasterAiUploadDialogClass";
const WINDOW_TITLE: &str = "Upload to AI";

const ID_FILE: i32 = 7001;
const ID_BROWSE: i32 = 7002;
const ID_PROVIDER: i32 = 7003;
const ID_MODEL: i32 = 7004;
const ID_REFRESH: i32 = 7005;
const ID_PROMPT: i32 = 7006;
const ID_DEFAULT_PROMPT: i32 = 7007;
const ID_OPEN_JSON: i32 = 7008;
const ID_STATUS: i32 = 7009;
const ID_FORMAT: i32 = 7010;
const ID_DESCRIBE_FIGURES: i32 = 7011;
const ID_UPLOAD: i32 = 1;
const ID_CANCEL: i32 = 2;

const WM_MODELS_LOADED: u32 = 0x8093;

thread_local! {
    static DIALOG: RefCell<Option<HWND>> = const { RefCell::new(None) };
    static OWNER: Cell<Option<HWND>> = const { Cell::new(None) };
    static TARGETS: RefCell<Vec<(String, Target)>> = const { RefCell::new(Vec::new()) };
    static REFRESHING: Cell<bool> = const { Cell::new(false) };
}
/// A finished model listing: (target key, pressed Refresh?, models or error).
#[allow(clippy::type_complexity)]
static PENDING_MODELS: std::sync::Mutex<Option<(String, bool, Result<Vec<String>, String>)>> = std::sync::Mutex::new(None);

thread_local! {
    /// Targets whose models were fetched in this session (fetched once each).
    static FETCHED: RefCell<std::collections::HashSet<String>> = RefCell::new(std::collections::HashSet::new());
}

pub(crate) fn show_ai_upload_dialog(owner: HWND) {
    OWNER.with(|c| c.set(Some(owner)));
    let hwnd = ensure_dialog();
    load_settings(hwnd);
    framework::place_dialog(hwnd);
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
    }
    framework::focus_first_control(hwnd);
}

pub(crate) fn route_ai_upload_is_dialog_message(msg: &MSG) -> bool {
    DIALOG.with(|c| c.borrow().map(|h| unsafe { IsDialogMessageW(h, msg).as_bool() }).unwrap_or(false))
}

fn ensure_dialog() -> HWND {
    DIALOG.with(|cell| {
        if let Some(h) = *cell.borrow() {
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
                560,
                450,
                OWNER.with(Cell::get),
                None,
                Some(instance),
                None,
            )
            .expect("CreateWindowExW(upload to AI)")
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
    let tab = windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0;
    // Each box straight after its label (screen readers name it from that).
    framework::control(hwnd, instance, &static_class, "&File:", 0, 12, 14, 80, 18, 0);
    framework::control(hwnd, instance, &edit_class, "", framework::EDIT_STYLE, 96, 12, 330, 22, ID_FILE);
    framework::control(hwnd, instance, &button_class, "&Browse…", framework::PUSHBUTTON_STYLE, 434, 11, 100, 24, ID_BROWSE);
    framework::control(hwnd, instance, &static_class, "P&rovider:", 0, 12, 48, 80, 18, 0);
    framework::control(hwnd, instance, &combo_class, "", tab | 0x0003 | 0x0020_0000, 96, 46, 330, 300, ID_PROVIDER);
    framework::control(hwnd, instance, &static_class, "&Model:", 0, 12, 82, 80, 18, 0);
    framework::control(hwnd, instance, &combo_class, "", tab | 0x0002 | 0x0020_0000, 96, 80, 330, 300, ID_MODEL);
    framework::control(hwnd, instance, &button_class, "Refresh mo&dels", framework::PUSHBUTTON_STYLE, 434, 79, 100, 24, ID_REFRESH);
    framework::control(hwnd, instance, &static_class, "Re&sult:", 0, 12, 116, 80, 18, 0);
    let format = framework::control(hwnd, instance, &combo_class, "", tab | 0x0003, 96, 114, 438, 200, ID_FORMAT);
    for (_, label) in ai_upload::FORMATS {
        let w = framework::to_wide(label);
        unsafe {
            let _ = SendMessageW(format, CB_ADDSTRING, Some(WPARAM(0)), Some(LPARAM(w.as_ptr() as isize)));
        }
    }
    framework::control(hwnd, instance, &static_class, "&Prompt (saved for next time):", 0, 12, 150, 300, 18, 0);
    let prompt = framework::control(hwnd, instance, &edit_class, "", framework::MULTILINE_STYLE | 0x1000 /* ES_WANTRETURN */, 12, 170, 522, 140, ID_PROMPT);
    framework::disable_tab_capture(prompt);
    framework::control(hwnd, instance, &button_class, "D&efault prompt", framework::PUSHBUTTON_STYLE, 12, 318, 120, 24, ID_DEFAULT_PROMPT);
    framework::control(hwnd, instance, &button_class, "Also open the structured &JSON", framework::CHECKBOX_STYLE, 150, 320, 260, 20, ID_OPEN_JSON);
    framework::control(hwnd, instance, &button_class, "Describe &figures by type", framework::CHECKBOX_STYLE, 150, 344, 260, 20, ID_DESCRIBE_FIGURES);
    framework::control(hwnd, instance, &static_class, "", 0, 12, 374, 522, 36, ID_STATUS);
    framework::control(hwnd, instance, &button_class, "&Upload", framework::DEFAULT_PUSHBUTTON_STYLE, 344, 418, 90, 26, ID_UPLOAD);
    framework::control(hwnd, instance, &button_class, "Cancel", framework::PUSHBUTTON_STYLE, 444, 418, 90, 26, ID_CANCEL);
}

fn item(hwnd: HWND, id: i32) -> HWND {
    unsafe { GetDlgItem(Some(hwnd), id).unwrap_or_default() }
}

fn text(hwnd: HWND, id: i32) -> String {
    framework::get_control_text(item(hwnd, id))
}

fn set_text(hwnd: HWND, id: i32, s: &str) {
    framework::set_control_text(item(hwnd, id), s);
}

fn setting(key: &str) -> Option<String> {
    crate::preferences_db_for_dialogs().and_then(|db| db.get_setting(key)).filter(|s| !s.trim().is_empty())
}

fn save_setting(key: &str, value: &str) {
    if let Some(db) = crate::preferences_db_for_dialogs() {
        let _ = db.set_setting(key, value);
    }
}

fn model_key(target_key: &str) -> String {
    format!("prefs.ai_upload_model.{target_key}")
}

fn selected_target(hwnd: HWND) -> Option<Target> {
    let sel = unsafe { SendMessageW(item(hwnd, ID_PROVIDER), CB_GETCURSEL, None, None).0 };
    if sel < 0 {
        return None;
    }
    let mut target = TARGETS.with(|t| t.borrow().get(sel as usize).map(|(_, t)| t.clone()))?;
    if let Target::Ai { model, .. } = &mut target {
        *model = text(hwnd, ID_MODEL).trim().to_string();
    }
    Some(target)
}

fn load_settings(hwnd: HWND) {
    let targets = ai_upload::targets();
    let combo = item(hwnd, ID_PROVIDER);
    unsafe {
        let _ = SendMessageW(combo, CB_RESETCONTENT, None, None);
        for (label, _) in &targets {
            let w = framework::to_wide(label);
            let _ = SendMessageW(combo, CB_ADDSTRING, Some(WPARAM(0)), Some(LPARAM(w.as_ptr() as isize)));
        }
    }
    // Last choice, else the provider set up in Preferences > AI.
    // The provider set for OCR (Tools > Preferences > AI), which is
    // also where this dialog's choice is kept.
    let wanted = crate::preferences_db_for_dialogs()
        .map(|db| crate::ai_tasks::resolve(&db, crate::ai_tasks::AiTask::Ocr).0)
        .unwrap_or_default();
    let index = targets.iter().position(|(_, t)| ai_upload::target_key(t) == wanted).unwrap_or(0);
    TARGETS.with(|t| *t.borrow_mut() = targets);
    unsafe {
        let _ = SendMessageW(combo, CB_SETCURSEL, Some(WPARAM(index)), None);
    }
    on_provider_changed(hwnd);
    set_text(hwnd, ID_PROMPT, &to_crlf(&setting("prefs.ai_upload_prompt").unwrap_or_else(|| ai_upload::DEFAULT_PROMPT.to_string())));
    framework::set_checked(item(hwnd, ID_OPEN_JSON), setting("prefs.ai_upload_open_json").as_deref() == Some("true"));
    framework::set_checked(item(hwnd, ID_DESCRIBE_FIGURES), setting("prefs.ai_upload_describe_figures").as_deref() == Some("true"));
    let format_index = setting("prefs.ai_upload_format").and_then(|f| f.parse::<usize>().ok()).filter(|i| *i < ai_upload::FORMATS.len()).unwrap_or(0);
    unsafe {
        let _ = SendMessageW(item(hwnd, ID_FORMAT), CB_SETCURSEL, Some(WPARAM(format_index)), None);
    }
    if text(hwnd, ID_FILE).trim().is_empty() {
        set_text(hwnd, ID_STATUS, "Choose a file: PDF, a picture, or any document ScanMaster opens.");
    }
}

fn to_crlf(s: &str) -> String {
    s.replace("\r\n", "\n").replace('\n', "\r\n")
}

/// Whether a target has models to choose from: every AI provider, and
/// Mistral OCR (its OCR models).
fn has_models(target: &Target) -> bool {
    matches!(target, Target::Ai { .. } | Target::MistralOcr)
}

/// The model saved for a target, else the one set in Preferences.
fn saved_model(key: &str) -> Option<String> {
    // The OCR task's own model, when it is for this provider.
    let task_model = crate::preferences_db_for_dialogs().and_then(|db| {
        let (provider, model) = crate::ai_tasks::chosen(&db, crate::ai_tasks::AiTask::Ocr);
        (provider == key && !model.is_empty()).then_some(model)
    });
    task_model.or_else(|| setting(&model_key(key))).or_else(|| match key {
        "service:mistral_ocr" => setting("prefs.ocr_mistral_model"),
        _ if setting(&format!("prefs.ai_model_{key}")).is_some_and(|m| !m.is_empty()) => setting(&format!("prefs.ai_model_{key}")),
        _ => (setting("prefs.ai_provider").as_deref() == Some(key)).then(|| setting("prefs.ai_model")).flatten(),
    })
}

/// The last list fetched for a target, kept so it shows at once (and offline).
fn cached_models(key: &str) -> Vec<String> {
    setting(&format!("prefs.ai_upload_models.{key}")).map(|s| s.lines().map(str::to_string).filter(|l| !l.is_empty()).collect()).unwrap_or_default()
}

/// Fills the model list, keeping `keep` (the saved or typed model) chosen.
fn fill_models(hwnd: HWND, models: &[String], keep: &str) {
    let combo = item(hwnd, ID_MODEL);
    unsafe {
        let _ = SendMessageW(combo, CB_RESETCONTENT, None, None);
        for m in models {
            let w = framework::to_wide(m);
            let _ = SendMessageW(combo, CB_ADDSTRING, Some(WPARAM(0)), Some(LPARAM(w.as_ptr() as isize)));
        }
        let keep = if keep.trim().is_empty() { models.first().map_or("", String::as_str) } else { keep };
        match models.iter().position(|m| m == keep) {
            Some(i) => {
                let _ = SendMessageW(combo, CB_SETCURSEL, Some(WPARAM(i)), None);
            }
            None => set_text(hwnd, ID_MODEL, keep),
        }
    }
}

/// Shows the chosen provider's models - the saved list at once, then the
/// provider's current list, fetched in the background - with its saved
/// model chosen. Document services other than Mistral OCR have no models.
fn on_provider_changed(hwnd: HWND) {
    let Some(target) = selected_target(hwnd) else { return };
    let with_models = has_models(&target);
    framework::set_enabled(hwnd, ID_FORMAT, matches!(target, Target::Ai { .. }));
    for id in [ID_MODEL, ID_REFRESH] {
        framework::set_enabled(hwnd, id, with_models);
    }
    let key = ai_upload::target_key(&target);
    if !with_models {
        fill_models(hwnd, &[], "");
        set_text(hwnd, ID_MODEL, "");
        set_text(hwnd, ID_STATUS, "This service has no models to choose; its settings are in Tools > Preferences > Cloud OCR.");
        return;
    }
    let saved = saved_model(&key).unwrap_or_default();
    let cached = cached_models(&key);
    fill_models(hwnd, &cached, &saved);
    set_text(hwnd, ID_STATUS, if cached.is_empty() { "Loading the models…" } else { "" });
    if !FETCHED.with(|f| f.borrow().contains(&key)) {
        start_model_fetch(hwnd, &target, false);
    }
}

fn do_browse(hwnd: HWND) {
    use windows::Win32::UI::Controls::Dialogs::{GetOpenFileNameW, OFN_EXPLORER, OFN_FILEMUSTEXIST, OFN_PATHMUSTEXIST, OPENFILENAMEW};
    let filter = framework::to_wide(
        "Supported files\0*.pdf;*.png;*.jpg;*.jpeg;*.gif;*.bmp;*.tif;*.tiff;*.webp;*.docx;*.doc;*.odt;*.rtf;*.txt;*.md;*.html;*.htm;*.epub;*.pptx;*.xlsx;*.xls\0PDF\0*.pdf\0Pictures\0*.png;*.jpg;*.jpeg;*.gif;*.bmp;*.tif;*.tiff;*.webp\0All files\0*.*\0\0",
    );
    let title = framework::to_wide("Choose a file to upload");
    let mut buf = [0u16; 1024];
    let current = framework::to_wide(text(hwnd, ID_FILE).trim());
    buf[..current.len().min(1023)].copy_from_slice(&current[..current.len().min(1023)]);
    let mut ofn = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: hwnd,
        lpstrFilter: PCWSTR(filter.as_ptr()),
        lpstrFile: windows::core::PWSTR(buf.as_mut_ptr()),
        nMaxFile: buf.len() as u32,
        lpstrTitle: PCWSTR(title.as_ptr()),
        Flags: OFN_EXPLORER | OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST,
        ..Default::default()
    };
    if unsafe { GetOpenFileNameW(&mut ofn).as_bool() } {
        let len = buf.iter().position(|&c| c == 0).unwrap_or(0);
        set_text(hwnd, ID_FILE, &String::from_utf16_lossy(&buf[..len]));
        set_text(hwnd, ID_STATUS, "");
        framework::focus_control(hwnd, ID_PROVIDER);
    }
}

fn do_refresh_models(hwnd: HWND) {
    let Some(target) = selected_target(hwnd) else { return };
    if has_models(&target) {
        start_model_fetch(hwnd, &target, true);
    }
}

/// Lists the target's models in the background. `pressed` = the Refresh
/// button (then the result is announced and focused; the automatic fetch
/// on choosing a provider stays quiet).
fn start_model_fetch(hwnd: HWND, target: &Target, pressed: bool) {
    let key = ai_upload::target_key(target);
    if REFRESHING.with(|r| r.replace(true)) {
        return;
    }
    FETCHED.with(|f| f.borrow_mut().insert(key.clone()));
    if pressed {
        framework::set_enabled(hwnd, ID_REFRESH, false);
        set_text(hwnd, ID_STATUS, "Loading the models…");
    }
    let target = target.clone();
    let hwnd_raw = hwnd.0 as usize;
    std::thread::spawn(move || {
        let result = ai_upload::list_models(&target);
        *PENDING_MODELS.lock().unwrap() = Some((key, pressed, result));
        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(Some(HWND(hwnd_raw as *mut _)), WM_MODELS_LOADED, WPARAM(0), LPARAM(0));
        }
    });
}

fn on_models_loaded(hwnd: HWND) {
    REFRESHING.with(|r| r.set(false));
    framework::set_enabled(hwnd, ID_REFRESH, true);
    let Some((key, pressed, result)) = PENDING_MODELS.lock().unwrap().take() else { return };
    if let Ok(models) = &result {
        save_setting(&format!("prefs.ai_upload_models.{key}"), &models.join("\n"));
    }
    // The provider was changed while this was loading: fetch the new one's.
    let current = selected_target(hwnd);
    if current.as_ref().map(ai_upload::target_key).as_deref() != Some(key.as_str()) {
        if let Some(t) = current.filter(has_models) {
            if !FETCHED.with(|f| f.borrow().contains(&ai_upload::target_key(&t))) {
                start_model_fetch(hwnd, &t, false);
            }
        }
        return;
    }
    if pressed {
        // Focus the list first: the message box gives focus back to it.
        framework::focus_control(hwnd, ID_MODEL);
    }
    match result {
        Ok(models) => {
            let typed = text(hwnd, ID_MODEL);
            let keep = if typed.trim().is_empty() { saved_model(&key).unwrap_or_default() } else { typed };
            fill_models(hwnd, &models, &keep);
            let message = if models.is_empty() { "The provider listed no models; type a model name.".to_string() } else { format!("{} models available.", models.len()) };
            set_text(hwnd, ID_STATUS, &message);
            if pressed {
                let _ = crate::show_message_box(hwnd, &message, WINDOW_TITLE);
            }
        }
        Err(e) => {
            set_text(hwnd, ID_STATUS, &format!("Could not list the models ({e}). Type a model name, or check the key and press Refresh models."));
            if pressed {
                let _ = crate::show_message_box(hwnd, &format!("Could not list the models: {e}"), WINDOW_TITLE);
            }
        }
    }
}

fn do_upload(hwnd: HWND) {
    let path = PathBuf::from(text(hwnd, ID_FILE).trim().trim_matches('"'));
    let fail = |message: &str, focus: i32| {
        set_text(hwnd, ID_STATUS, message);
        framework::focus_control(hwnd, focus);
        let _ = crate::show_message_box(hwnd, message, WINDOW_TITLE);
    };
    if path.as_os_str().is_empty() || !path.is_file() {
        return fail("Choose a file to upload (Browse).", ID_FILE);
    }
    let Some(target) = selected_target(hwnd) else { return fail("Choose a provider.", ID_PROVIDER) };
    if let Err(e) = ai_upload::check_ready(&target) {
        let focus = if matches!(&target, Target::Ai { model, .. } if model.trim().is_empty()) { ID_MODEL } else { ID_PROVIDER };
        return fail(&e, focus);
    }
    let prompt = text(hwnd, ID_PROMPT).replace("\r\n", "\n");
    let open_json = framework::is_checked(item(hwnd, ID_OPEN_JSON));
    let describe_figures = framework::is_checked(item(hwnd, ID_DESCRIBE_FIGURES));
    let format_index = unsafe { SendMessageW(item(hwnd, ID_FORMAT), CB_GETCURSEL, None, None).0 }.max(0) as usize;
    let format = ai_upload::FORMATS.get(format_index).map_or(ai_upload::OutputFormat::Structured, |f| f.0);
    // Remember everything for next time.
    let key = ai_upload::target_key(&target);
    save_setting("prefs.ai_upload_provider", &key);
    save_setting(&crate::ai_tasks::provider_setting(crate::ai_tasks::AiTask::Ocr), &key);
    let chosen_model = match &target {
        Target::Ai { model, .. } => model.trim().to_string(),
        Target::MistralOcr => text(hwnd, ID_MODEL).trim().to_string(),
        _ => String::new(),
    };
    if matches!(target, Target::Ai { .. } | Target::MistralOcr) {
        save_setting(&model_key(&key), &chosen_model);
    }
    save_setting(&crate::ai_tasks::model_setting(crate::ai_tasks::AiTask::Ocr), &chosen_model);
    save_setting("prefs.ai_upload_prompt", &prompt);
    save_setting("prefs.ai_upload_open_json", if open_json { "true" } else { "false" });
    save_setting("prefs.ai_upload_describe_figures", if describe_figures { "true" } else { "false" });
    save_setting("prefs.ai_upload_format", &format_index.to_string());

    // Formats other than PDF and pictures go as their text; read here, on
    // the UI thread, where every importer works.
    let file_text = match (&target, ai_upload::file_kind(&path)) {
        (Target::Ai { .. }, ai_upload::FileKind::Other) => match crate::import_document_from_path(&path) {
            Ok(doc) => Some(scanmaster_core::markdown::export_markdown(&doc)),
            Err(e) => return fail(&format!("The file could not be read: {e}"), ID_FILE),
        },
        _ => None,
    };

    // A PDF or a picture goes as pictures of its pages (or as the file itself).
    if !matches!(ai_upload::file_kind(&path), ai_upload::FileKind::Other) {
        let recipient = match &target {
            Target::Ai { provider, model } => crate::ai_describe::Configured::for_provider(provider, model).ok().and_then(|c| crate::send_review::ai(&c)),
            Target::MistralOcr => Some("Mistral OCR".to_string()),
            Target::Mathpix => Some("Mathpix".to_string()),
            Target::Datalab => Some("Datalab".to_string()),
            Target::Docling => None,
        };
        let what = format!("the file {}", path.file_name().and_then(|n| n.to_str()).unwrap_or("chosen"));
        if !crate::send_review::confirm(hwnd, &what, vec![recipient]) {
            return;
        }
    }
    let owner = OWNER.with(Cell::get).unwrap_or(hwnd);
    framework::hide_dialog(hwnd);
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("file").to_string();
    let cancel = super::pdf_progress::show_pdf_progress_dialog(owner, WINDOW_TITLE, &name, "Uploading", 0);
    super::pdf_progress::allow_cancel_immediately();
    let progress_raw = super::pdf_progress::dialog_hwnd().map(|h| h.0 as usize).unwrap_or(0);
    let owner_raw = owner.0 as usize;
    let job = ai_upload::UploadJob { path, target, prompt, text: file_text, format, describe_figures };
    std::thread::spawn(move || {
        let cancelled = cancel.clone();
        let is_cancelled = move || cancelled.load(std::sync::atomic::Ordering::Relaxed);
        let status_cancel = cancel.clone();
        let status = move |s: &str| {
            if !status_cancel.load(std::sync::atomic::Ordering::Relaxed) {
                super::pdf_progress::report_status(progress_raw, s);
            }
        };
        let progress = |done: u32, total: u32| {
            if !is_cancelled() && total > 0 {
                super::pdf_progress::report_progress(progress_raw, done, total);
            }
        };
        let status_box: Box<dyn Fn(&str)> = Box::new(status.clone());
        let result = crate::ocr_cloud::with_context(cancel.clone(), status_box, || ai_upload::run(&job, &progress, &status, &cancel));
        if is_cancelled() {
            return; // the progress window has closed; drop the result
        }
        match result {
            Ok(result) => {
                let title = result.document.metadata.title.clone();
                let mut documents = vec![(result.document, title.clone())];
                if open_json {
                    let json_doc = scanmaster_core::text::import_text(&result.json, &format!("{title} (JSON)"));
                    documents.push((json_doc, format!("{title} (JSON)")));
                }
                crate::post_new_documents(owner_raw, documents, result.warning);
                super::pdf_progress::report_finished(progress_raw, super::pdf_progress::FinishOutcome::Success);
            }
            Err(e) => super::pdf_progress::report_finished(
                progress_raw,
                super::pdf_progress::FinishOutcome::Failed(format!("{e}\n\nCheck the provider, model and key, or try another provider.")),
            ),
        }
    });
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_CLOSE => {
            framework::hide_dialog(hwnd);
            LRESULT(0)
        }
        WM_KEYDOWN if wparam.0 as u16 == VK_ESCAPE.0 => {
            framework::hide_dialog(hwnd);
            LRESULT(0)
        }
        WM_MODELS_LOADED => {
            on_models_loaded(hwnd);
            LRESULT(0)
        }
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as i32;
            let code = ((wparam.0 >> 16) & 0xFFFF) as u16;
            match id {
                ID_CANCEL => framework::hide_dialog(hwnd),
                ID_UPLOAD => do_upload(hwnd),
                ID_BROWSE => do_browse(hwnd),
                ID_REFRESH => do_refresh_models(hwnd),
                ID_PROVIDER if code == 1 /* CBN_SELCHANGE */ => on_provider_changed(hwnd),
                ID_DEFAULT_PROMPT => {
                    set_text(hwnd, ID_PROMPT, &to_crlf(ai_upload::DEFAULT_PROMPT));
                    framework::focus_control(hwnd, ID_PROMPT);
                }
                _ => {}
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
