//! Preferences > AI Tasks: the provider and model each AI job uses (see
//! `crate::ai_tasks`). Each job has a Provider list ("Default" = the
//! provider on the AI page; Grammar's default is LanguageTool; OCR also
//! offers the document services) and a Model box (empty = the model chosen
//! for that provider on the AI page). Only the providers that have a key on the
//! API Keys page are offered.

use std::cell::RefCell;
use std::sync::Mutex;

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, CB_ADDSTRING, CB_GETCURSEL, CB_RESETCONTENT, CB_SETCURSEL};

use super::framework;
use crate::ai_tasks::{AiTask, LANGUAGETOOL};

const ID_TITLE: i32 = 5300;
const ID_INTRO: i32 = 5301;
const ID_REFRESH: i32 = 5302;
const ID_STATUS: i32 = 5303;
/// Per task i: provider label, provider list, model label, model box.
const ID_ROW0: i32 = 5310;

/// The message posted when the model lists have been fetched.
pub(crate) const WM_TASK_MODELS_LOADED: u32 = 0x8034;

/// The ids 5338-5349 belong to other pages of Preferences, so the eighth job's rows start elsewhere.
const ID_ROW_SPEAKERS: i32 = 5360;

const fn row_id(task: usize, part: i32) -> i32 {
    if task < 7 { ID_ROW0 + task as i32 * 4 + part } else { ID_ROW_SPEAKERS + (task as i32 - 7) * 4 + part }
}

pub(crate) const PAGE_IDS: &[i32] = &[
    ID_TITLE, ID_INTRO, ID_REFRESH, ID_STATUS,
    row_id(0, 0), row_id(0, 1), row_id(0, 2), row_id(0, 3),
    row_id(1, 0), row_id(1, 1), row_id(1, 2), row_id(1, 3),
    row_id(2, 0), row_id(2, 1), row_id(2, 2), row_id(2, 3),
    row_id(3, 0), row_id(3, 1), row_id(3, 2), row_id(3, 3),
    row_id(4, 0), row_id(4, 1), row_id(4, 2), row_id(4, 3),
    row_id(5, 0), row_id(5, 1), row_id(5, 2), row_id(5, 3),
    row_id(6, 0), row_id(6, 1), row_id(6, 2), row_id(6, 3),
    row_id(7, 0), row_id(7, 1), row_id(7, 2), row_id(7, 3),
];

thread_local! {
    /// Each task's provider list: (label, key); key "" = Default.
    static CHOICES: RefCell<Vec<Vec<(String, String)>>> = const { RefCell::new(Vec::new()) };
}

/// Model lists fetched in the background: (provider key, models).
/// (provider key, models, what each model can do as `ai_model_caps` lines).
static FETCHED: Mutex<Vec<(String, Result<Vec<String>, String>, String)>> = Mutex::new(Vec::new());

fn provider_label(task: AiTask) -> &'static str {
    match task {
        AiTask::Ocr => "&OCR provider:",
        AiTask::Proofread => "Proofrea&ding provider:",
        AiTask::Layout => "La&yout provider:",
        AiTask::Describe => "Image descri&ptions provider:",
        AiTask::Grammar => "&Grammar checking provider:",
        AiTask::Assistant => "AI Assis&tant provider:",
        AiTask::Dictionary => "Dictionar&y provider:",
        AiTask::Speakers => "&Speaker detection provider:",
    }
}

/// Whether a provider (or document service) can be offered: it has what it needs on the API Keys page.
fn offered(db: &crate::preferences_db::PreferencesDb, key: &str) -> bool {
    match key {
        "service:mistral_ocr" => crate::api_keys::is_configured(db, "mistral"),
        "service:mathpix" => crate::api_keys::is_configured(db, "mathpix"),
        "service:datalab" => crate::api_keys::is_configured(db, "datalab"),
        "service:docling" => crate::ocr_docling::is_available(),
        provider => crate::api_keys::is_configured(db, provider),
    }
}

/// The providers a task can use: Default, then those with a key. `saved` (what the task is set to now)
/// stays in the list, marked, if its key was removed, so nothing is changed behind the user's back.
fn choices_for(task: AiTask, db: &crate::preferences_db::PreferencesDb, saved: &str) -> Vec<(String, String)> {
    let mut out = vec![if task == AiTask::Grammar {
        ("LanguageTool (offline, free)".to_string(), String::new())
    } else {
        ("Default (as on the AI page)".to_string(), String::new())
    }];
    let all: Vec<(String, String)> = if task == AiTask::Ocr {
        crate::ai_upload::targets().into_iter().map(|(label, t)| (label, crate::ai_upload::target_key(&t))).collect()
    } else {
        crate::ai_providers::all().into_iter().map(|p| (p.display_name().to_string(), p.key().to_string())).collect()
    };
    for (label, key) in all {
        if offered(db, &key) {
            out.push((label, key));
        } else if key == saved {
            out.push((format!("{label} (no API key)"), key));
        }
    }
    out
}

pub(crate) fn create(hwnd: HWND, instance: windows::Win32::Foundation::HINSTANCE, x: i32) {
    let static_class = framework::to_wide("STATIC");
    let button_class = framework::to_wide("BUTTON");
    let combobox_class = framework::to_wide("COMBOBOX");
    let list_style = windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0 | 0x0003 | 0x0020_0000; // CBS_DROPDOWNLIST | WS_VSCROLL
    let edit_style = windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0 | 0x0002 | 0x0040 | 0x0020_0000; // CBS_DROPDOWN | CBS_AUTOHSCROLL | WS_VSCROLL
    let y = 24i32;
    framework::control(hwnd, instance, &static_class, "AI Tasks", 0, x, y, 200, 18, ID_TITLE);
    framework::control(
        hwnd, instance, &static_class,
        "The provider and model each job uses. Only providers with a key on the API Keys page are offered. Default uses the provider on the AI page; an empty model uses the model chosen there for that provider.",
        0, x, y + 22, 530, 34, ID_INTRO,
    );
    for (i, task) in AiTask::ALL.into_iter().enumerate() {
        let top = y + 62 + i as i32 * 58;
        framework::control(hwnd, instance, &static_class, provider_label(task), 0, x, top + 3, 200, 18, row_id(i, 0));
        // The providers are filled in when the page loads (and when the keys change).
        framework::control(hwnd, instance, &combobox_class, "", list_style, x + 205, top, 260, 300, row_id(i, 1));
        let model_label = format!("{} model:", task.label());
        framework::control(hwnd, instance, &static_class, &model_label, 0, x, top + 29, 200, 18, row_id(i, 2));
        framework::control(hwnd, instance, &combobox_class, "", edit_style, x + 205, top + 26, 260, 300, row_id(i, 3));
    }
    let bottom = y + 62 + AiTask::ALL.len() as i32 * 58;
    framework::control(hwnd, instance, &button_class, "Refresh model &lists", framework::PUSHBUTTON_STYLE, x, bottom, 140, 24, ID_REFRESH);
    framework::control(hwnd, instance, &static_class, "", 0, x + 150, bottom + 4, 380, 36, ID_STATUS);
}

fn item(hwnd: HWND, id: i32) -> HWND {
    unsafe { GetDlgItem(Some(hwnd), id).unwrap_or_default() }
}

fn selected_key(hwnd: HWND, i: usize) -> String {
    let sel = unsafe { SendMessageW(item(hwnd, row_id(i, 1)), CB_GETCURSEL, None, None).0 }.max(0) as usize;
    CHOICES.with(|c| c.borrow().get(i).and_then(|v| v.get(sel)).map(|(_, k)| k.clone()).unwrap_or_default())
}

/// The provider a task's row stands for now ("Default" resolved).
fn effective_provider(hwnd: HWND, i: usize) -> String {
    let key = selected_key(hwnd, i);
    if !key.is_empty() {
        return key;
    }
    if AiTask::ALL[i] == AiTask::Grammar {
        return LANGUAGETOOL.to_string();
    }
    crate::preferences_db_for_dialogs().map(|db| crate::ai_tasks::default_provider(&db)).unwrap_or_default()
}

/// Whether a provider key has models to choose from.
fn has_models(key: &str) -> bool {
    key == "service:mistral_ocr" || (!key.starts_with("service:") && key != LANGUAGETOOL && !key.is_empty())
}

/// Well-known models, offered until the provider's own list has been
/// fetched (that needs an API key and a network request, so the lists used
/// to be empty - nothing to pick - until Refresh had worked).
fn suggested_models(key: &str) -> &'static [&'static str] {
    match key {
        "openai" => &["gpt-4o", "gpt-4o-mini", "gpt-4.1", "gpt-4.1-mini"],
        "anthropic" => &["claude-sonnet-5-5", "claude-opus-5-5", "claude-haiku-5-5", "claude-fable-5-1"],
        "gemini" => &["gemini-2.5-flash", "gemini-2.5-pro", "gemini-2.0-flash"],
        "mistral" => &["mistral-large-latest", "mistral-small-latest", "pixtral-large-latest"],
        "openrouter" => &["openai/gpt-4o-mini", "openai/gpt-4o", "anthropic/claude-sonnet-5-5", "google/gemini-2.5-flash"],
        "ollama" => &["llama3.1:8b", "llama3.2-vision", "qwen2.5vl"],
        "ollama_cloud" => &["gpt-oss:120b", "qwen3-coder:480b"],
        "huggingface" => &["meta-llama/Llama-3.3-70B-Instruct", "Qwen/Qwen2.5-VL-7B-Instruct"],
        "service:mistral_ocr" => &["mistral-ocr-latest"],
        _ => &[],
    }
}

/// The fetched list if there is one, else the well-known models; the model
/// chosen for the provider on the AI page is always in it.
fn cached_models(key: &str) -> Vec<String> {
    let db = crate::preferences_db_for_dialogs();
    let mut models: Vec<String> = db
        .as_ref()
        .and_then(|db| db.get_setting(&format!("prefs.ai_upload_models.{key}")))
        .map(|s| s.lines().map(str::to_string).filter(|l| !l.is_empty()).collect())
        .unwrap_or_default();
    if models.is_empty() {
        models = suggested_models(key).iter().map(|m| m.to_string()).collect();
    }
    if let Some(own) = db.as_ref().and_then(|db| db.get_setting(&format!("prefs.ai_model_{key}"))).map(|m| m.trim().to_string()).filter(|m| !m.is_empty()) {
        if !models.contains(&own) {
            models.insert(0, own);
        }
    }
    models
}

/// The models a job should be offered: those that can read pictures for the
/// jobs that send pictures, chat models for the rest. Where the provider's
/// own list has not said what each can do, the names are read; if nothing
/// would be left, the whole list is offered rather than an empty one.
fn models_for(task: usize, provider: &str) -> Vec<String> {
    let all = cached_models(provider);
    let known = crate::preferences_db_for_dialogs()
        .and_then(|db| db.get_setting(&format!("prefs.ai_upload_model_caps.{provider}")))
        .map(|t| crate::ai_model_caps::decode(&t))
        .unwrap_or_default();
    let needs_vision = AiTask::ALL[task].needs_vision();
    let fitting: Vec<String> = all
        .iter()
        .filter(|m| crate::ai_model_caps::suits(known.get(*m).copied().unwrap_or_else(|| crate::ai_model_caps::guess(m)), needs_vision))
        .cloned()
        .collect();
    if fitting.is_empty() { all } else { fitting }
}

/// Whether the provider's own model list has been fetched before.
fn has_fetched(key: &str) -> bool {
    // The list and what each model can do (lists saved before that was
    // recorded are fetched again).
    crate::preferences_db_for_dialogs().is_some_and(|db| {
        db.get_setting(&format!("prefs.ai_upload_models.{key}")).is_some_and(|s| !s.trim().is_empty())
            && db.get_setting(&format!("prefs.ai_upload_model_caps.{key}")).is_some()
    })
}

/// Fills a task's model list for its provider, keeping the text typed.
fn fill_models(hwnd: HWND, i: usize, models: &[String]) {
    let combo = item(hwnd, row_id(i, 3));
    let keep = framework::get_control_text(combo);
    unsafe {
        let _ = SendMessageW(combo, CB_RESETCONTENT, None, None);
        for m in models {
            let w = framework::to_wide(m);
            let _ = SendMessageW(combo, CB_ADDSTRING, Some(WPARAM(0)), Some(LPARAM(w.as_ptr() as isize)));
        }
    }
    framework::set_control_text(combo, &keep);
}

fn on_provider_changed(hwnd: HWND, i: usize) {
    let provider = effective_provider(hwnd, i);
    framework::set_control_text(item(hwnd, row_id(i, 3)), "");
    fill_models(hwnd, i, &models_for(i, &provider));
    framework::set_enabled(hwnd, row_id(i, 3), has_models(&provider));
    update_status(hwnd);
}

/// Warns about a job that sends pictures to a provider that can't see them.
fn update_status(hwnd: HWND) {
    let mut notes = Vec::new();
    for (i, task) in AiTask::ALL.into_iter().enumerate() {
        if !task.needs_vision() {
            continue;
        }
        let provider = effective_provider(hwnd, i);
        if let Some(p) = crate::ai_providers::get(&provider) {
            if !p.supports_vision() {
                notes.push(format!("{} can't read images, so it can't do {}.", p.display_name(), task.label()));
            }
        }
    }
    framework::set_control_text(item(hwnd, ID_STATUS), &notes.join(" "));
}

/// Fills each task's provider list with the providers that have a key, keeping `keep[i]` chosen.
fn rebuild_choices(hwnd: HWND, db: &crate::preferences_db::PreferencesDb, keep: &[String]) {
    let mut all = Vec::new();
    for (i, task) in AiTask::ALL.into_iter().enumerate() {
        let choices = choices_for(task, db, &keep[i]);
        let list = item(hwnd, row_id(i, 1));
        unsafe {
            let _ = SendMessageW(list, CB_RESETCONTENT, None, None);
            for (label, _) in &choices {
                let w = framework::to_wide(label);
                let _ = SendMessageW(list, CB_ADDSTRING, Some(WPARAM(0)), Some(LPARAM(w.as_ptr() as isize)));
            }
            let index = choices.iter().position(|(_, k)| *k == keep[i]).unwrap_or(0);
            let _ = SendMessageW(list, CB_SETCURSEL, Some(WPARAM(index)), None);
        }
        all.push(choices);
    }
    CHOICES.with(|c| *c.borrow_mut() = all);
}

/// After a key was added, changed or removed: the lists offer the providers that have one now.
pub(crate) fn keys_changed(hwnd: HWND) {
    let Some(db) = crate::preferences_db_for_dialogs() else { return };
    let keep: Vec<String> = (0..AiTask::ALL.len()).map(|i| selected_key(hwnd, i)).collect();
    rebuild_choices(hwnd, &db, &keep);
    for i in 0..AiTask::ALL.len() {
        let provider = effective_provider(hwnd, i);
        fill_models(hwnd, i, &models_for(i, &provider));
        framework::set_enabled(hwnd, row_id(i, 3), has_models(&provider));
    }
    update_status(hwnd);
    fetch_missing(hwnd);
}

pub(crate) fn load(hwnd: HWND) {
    let Some(db) = crate::preferences_db_for_dialogs() else { return };
    let saved: Vec<String> = AiTask::ALL.into_iter().map(|task| crate::ai_tasks::chosen(&db, task).0).collect();
    rebuild_choices(hwnd, &db, &saved);
    for (i, task) in AiTask::ALL.into_iter().enumerate() {
        let (provider, model) = crate::ai_tasks::chosen(&db, task);
        let index = CHOICES.with(|c| c.borrow().get(i).and_then(|v| v.iter().position(|(_, k)| *k == provider))).unwrap_or(0);
        unsafe {
            let _ = SendMessageW(item(hwnd, row_id(i, 1)), CB_SETCURSEL, Some(WPARAM(index)), None);
        }
        let effective = effective_provider(hwnd, i);
        framework::set_control_text(item(hwnd, row_id(i, 3)), "");
        fill_models(hwnd, i, &models_for(i, &effective));
        framework::set_control_text(item(hwnd, row_id(i, 3)), &model);
        framework::set_enabled(hwnd, row_id(i, 3), has_models(&effective));
    }
    update_status(hwnd);
    fetch_missing(hwnd);
}

/// Providers whose lists were never fetched are fetched now, in the
/// background, for those that already have what they need (a key).
fn fetch_missing(hwnd: HWND) {
    let mut missing: Vec<String> = (0..AiTask::ALL.len())
        .map(|i| effective_provider(hwnd, i))
        .filter(|p| has_models(p) && !has_fetched(p) && can_list(p))
        .collect();
    missing.sort();
    missing.dedup();
    if !missing.is_empty() {
        fetch(hwnd, missing);
    }
}

/// Whether listing a provider's models can work: it has its key (or needs none).
fn can_list(key: &str) -> bool {
    let db = crate::preferences_db_for_dialogs();
    if key == "service:mistral_ocr" {
        return !crate::dialogs::pdf_import::cloud_ocr_setting("prefs.ocr_mistral_key").is_empty();
    }
    match crate::ai_providers::get(key) {
        Some(p) => !p.requires_api_key() || db.is_some_and(|db| db.get_setting(&format!("prefs.ai_api_key_{key}")).is_some_and(|k| !k.trim().is_empty())),
        None => false,
    }
}

pub(crate) fn save(hwnd: HWND) {
    let Some(db) = crate::preferences_db_for_dialogs() else { return };
    for (i, task) in AiTask::ALL.into_iter().enumerate() {
        let provider = selected_key(hwnd, i);
        let model = framework::get_control_text(item(hwnd, row_id(i, 3))).trim().to_string();
        let model = if has_models(&effective_provider(hwnd, i)) { model } else { String::new() };
        let _ = db.set_setting(&crate::ai_tasks::provider_setting(task), &provider);
        let _ = db.set_setting(&crate::ai_tasks::model_setting(task), &model);
        if task == AiTask::Ocr {
            // Upload to AI's own memory of its provider is the OCR task now.
            let _ = db.set_setting("prefs.ai_upload_provider", &provider);
        }
    }
}

/// Fetches the model lists of every provider the tasks use, in the
/// background (each is a request to the provider).
fn refresh(hwnd: HWND) {
    let mut providers: Vec<String> = (0..AiTask::ALL.len()).map(|i| effective_provider(hwnd, i)).filter(|p| has_models(p)).collect();
    providers.sort();
    providers.dedup();
    if providers.is_empty() {
        framework::set_control_text(item(hwnd, ID_STATUS), "None of the tasks uses a provider with models to list.");
        return;
    }
    fetch(hwnd, providers);
}

fn fetch(hwnd: HWND, providers: Vec<String>) {
    framework::set_enabled(hwnd, ID_REFRESH, false);
    framework::set_control_text(item(hwnd, ID_STATUS), &format!("Fetching model lists from {} provider(s)...", providers.len()));
    let hwnd_raw = hwnd.0 as usize;
    std::thread::spawn(move || {
        let results: Vec<(String, Result<Vec<String>, String>, String)> = providers
            .into_iter()
            .map(|key| {
                let target = match key.as_str() {
                    "service:mistral_ocr" => crate::ai_upload::Target::MistralOcr,
                    _ => crate::ai_upload::Target::Ai { provider: key.clone(), model: String::new() },
                };
                let list = crate::ai_upload::list_models(&target);
                // What each model can do, so each job is offered the right kind.
                let caps = match (&list, &target) {
                    (Ok(names), crate::ai_upload::Target::Ai { .. }) => crate::ai_model_caps::fetch(&key, &crate::ai_upload::ai_config(&key, ""), names),
                    _ => String::new(),
                };
                (key, list, caps)
            })
            .collect();
        *FETCHED.lock().unwrap() = results;
        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(Some(HWND(hwnd_raw as *mut _)), WM_TASK_MODELS_LOADED, WPARAM(0), LPARAM(0));
        }
    });
}

pub(crate) fn on_models_loaded(hwnd: HWND) {
    let results = std::mem::take(&mut *FETCHED.lock().unwrap());
    let db = crate::preferences_db_for_dialogs();
    let mut failed = Vec::new();
    for (key, result, caps) in &results {
        match result {
            Ok(models) => {
                if let Some(db) = &db {
                    let _ = db.set_setting(&format!("prefs.ai_upload_models.{key}"), &models.join("\n"));
                    let _ = db.set_setting(&format!("prefs.ai_upload_model_caps.{key}"), caps);
                }
            }
            Err(e) => failed.push(format!("{key}: {e}")),
        }
    }
    for i in 0..AiTask::ALL.len() {
        let provider = effective_provider(hwnd, i);
        if has_models(&provider) {
            fill_models(hwnd, i, &models_for(i, &provider));
        }
    }
    framework::set_enabled(hwnd, ID_REFRESH, true);
    let fetched = results.len() - failed.len();
    let mut status = format!("Model lists updated for {fetched} provider(s).");
    if !failed.is_empty() {
        status.push_str(&format!(" Couldn't fetch: {}", failed.join("; ")));
    }
    framework::set_control_text(item(hwnd, ID_STATUS), &status);
}

/// Handles this page's commands; `true` if it was one of them.
pub(crate) fn on_command(hwnd: HWND, id: i32, code: u16) -> bool {
    if id == ID_REFRESH {
        refresh(hwnd);
        return true;
    }
    if (ID_ROW0..ID_ROW0 + AiTask::ALL.len() as i32 * 4).contains(&id) && (id - ID_ROW0) % 4 == 1 {
        if code == 1 {
            // CBN_SELCHANGE
            on_provider_changed(hwnd, ((id - ID_ROW0) / 4) as usize);
        }
        return true;
    }
    false
}
