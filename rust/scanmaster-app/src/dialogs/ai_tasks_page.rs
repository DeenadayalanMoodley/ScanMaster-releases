//! The per-job part of Preferences > AI: the provider and model each AI job
//! uses (see `crate::ai_tasks`). Choose the job in the Job list; its Provider
//! list holds "Default" (= the provider at the top of the page; Grammar's
//! default is LanguageTool; OCR also offers the document services) and the
//! providers that have a key on the API Keys page, and its Model box is empty
//! to use the model chosen for that provider at the top of the page.

use std::cell::{Cell, RefCell};
use std::sync::Mutex;

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, CB_ADDSTRING, CB_GETCURSEL, CB_RESETCONTENT, CB_SETCURSEL};

use super::framework;
use crate::ai_tasks::{AiTask, LANGUAGETOOL};

pub(crate) const ID_JOB_LABEL: i32 = 5301;
pub(crate) const ID_JOB: i32 = 5302;
pub(crate) const ID_PROVIDER_LABEL: i32 = 5303;
pub(crate) const ID_PROVIDER: i32 = 5304;
pub(crate) const ID_MODEL_LABEL: i32 = 5305;
pub(crate) const ID_MODEL: i32 = 5306;
pub(crate) const ID_REFRESH: i32 = 5307;
pub(crate) const ID_STATUS: i32 = 5308;

/// The controls of this part, for the AI page's page switching.
pub(crate) const IDS: &[i32] = &[ID_JOB_LABEL, ID_JOB, ID_PROVIDER_LABEL, ID_PROVIDER, ID_MODEL_LABEL, ID_MODEL, ID_REFRESH, ID_STATUS];

/// The message posted when the model lists have been fetched.
pub(crate) const WM_TASK_MODELS_LOADED: u32 = 0x8034;

/// What one job is set to: provider key ("" = Default) and model ("" = the provider's own).
#[derive(Clone, Default)]
struct Job {
    provider: String,
    model: String,
}

thread_local! {
    /// Every job's settings while the page is open (the boxes show the current one).
    static JOBS: RefCell<Vec<Job>> = const { RefCell::new(Vec::new()) };
    static CURRENT: Cell<usize> = const { Cell::new(0) };
    /// The current job's provider list: (label, key); key "" = Default.
    static CHOICES: RefCell<Vec<(String, String)>> = const { RefCell::new(Vec::new()) };
}

/// Model lists fetched in the background:
/// (provider key, models, what each model can do as `ai_model_caps` lines).
static FETCHED: Mutex<Vec<(String, Result<Vec<String>, String>, String)>> = Mutex::new(Vec::new());

/// The job picked in the Job list.
pub(crate) fn current_job() -> usize {
    CURRENT.with(Cell::get)
}

fn provider_label(task: AiTask) -> String {
    format!("{} provider:", task.label())
}

pub(crate) fn create(hwnd: HWND, instance: windows::Win32::Foundation::HINSTANCE, x: i32, y: i32) {
    let static_class = framework::to_wide("STATIC");
    let button_class = framework::to_wide("BUTTON");
    let combobox_class = framework::to_wide("COMBOBOX");
    let list_style = windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0 | 0x0003 | 0x0020_0000; // CBS_DROPDOWNLIST | WS_VSCROLL
    let edit_style = windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0 | 0x0002 | 0x0040 | 0x0020_0000; // CBS_DROPDOWN | CBS_AUTOHSCROLL | WS_VSCROLL
    framework::control(hwnd, instance, &static_class, "&Job:", 0, x, y + 3, 150, 18, ID_JOB_LABEL);
    let jobs = framework::control(hwnd, instance, &combobox_class, "", list_style, x + 160, y, 260, 300, ID_JOB);
    for task in AiTask::ALL {
        let w = framework::to_wide(task.label());
        unsafe {
            let _ = SendMessageW(jobs, CB_ADDSTRING, Some(WPARAM(0)), Some(LPARAM(w.as_ptr() as isize)));
        }
    }
    framework::control(hwnd, instance, &static_class, "Provider for this job:", 0, x, y + 29, 150, 18, ID_PROVIDER_LABEL);
    framework::control(hwnd, instance, &combobox_class, "", list_style, x + 160, y + 26, 260, 300, ID_PROVIDER);
    framework::control(hwnd, instance, &static_class, "Model for this job:", 0, x, y + 55, 150, 18, ID_MODEL_LABEL);
    framework::control(hwnd, instance, &combobox_class, "", edit_style, x + 160, y + 52, 260, 300, ID_MODEL);
    framework::control(hwnd, instance, &button_class, "Refresh model &lists", framework::PUSHBUTTON_STYLE, x + 430, y + 52, 100, 24, ID_REFRESH);
    framework::control(hwnd, instance, &static_class, "", 0, x, y + 184, 530, 34, ID_STATUS);
}

fn item(hwnd: HWND, id: i32) -> HWND {
    unsafe { GetDlgItem(Some(hwnd), id).unwrap_or_default() }
}

fn selected_key(hwnd: HWND) -> String {
    let sel = unsafe { SendMessageW(item(hwnd, ID_PROVIDER), CB_GETCURSEL, None, None).0 }.max(0) as usize;
    CHOICES.with(|c| c.borrow().get(sel).map(|(_, k)| k.clone()).unwrap_or_default())
}

/// The provider a job stands for now ("Default" resolved).
fn effective_provider_of(task: AiTask, key: &str) -> String {
    if !key.is_empty() {
        return key.to_string();
    }
    if task == AiTask::Grammar {
        return LANGUAGETOOL.to_string();
    }
    crate::preferences_db_for_dialogs().map(|db| crate::ai_tasks::default_provider(&db)).unwrap_or_default()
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

/// The providers a job can use: Default, then those with a key. `saved` (what the job is set to now)
/// stays in the list, marked, if its key was removed, so nothing is changed behind the user's back.
fn choices_for(task: AiTask, db: &crate::preferences_db::PreferencesDb, saved: &str) -> Vec<(String, String)> {
    let mut out = vec![if task == AiTask::Grammar {
        ("LanguageTool (offline, free)".to_string(), String::new())
    } else {
        ("Default (as at the top of this page)".to_string(), String::new())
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
/// chosen for the provider at the top of the page is always in it.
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
fn models_for(task: AiTask, provider: &str) -> Vec<String> {
    let all = cached_models(provider);
    let known = crate::preferences_db_for_dialogs()
        .and_then(|db| db.get_setting(&format!("prefs.ai_upload_model_caps.{provider}")))
        .map(|t| crate::ai_model_caps::decode(&t))
        .unwrap_or_default();
    let needs_vision = task.needs_vision();
    let fitting: Vec<String> = all
        .iter()
        .filter(|m| crate::ai_model_caps::suits(known.get(*m).copied().unwrap_or_else(|| crate::ai_model_caps::guess(m)), needs_vision))
        .cloned()
        .collect();
    if fitting.is_empty() { all } else { fitting }
}

/// The models to offer for `provider` in a job's model box (see `models_for`).
pub(crate) fn models_offered(task: AiTask, provider: &str) -> Vec<String> {
    models_for(task, provider)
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

/// Fills the Model list, keeping the text typed.
fn fill_models(hwnd: HWND, models: &[String]) {
    let combo = item(hwnd, ID_MODEL);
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

/// Keeps what the boxes show as the current job's settings.
fn stash(hwnd: HWND) {
    let i = current_job();
    let provider = selected_key(hwnd);
    let model = framework::get_control_text(item(hwnd, ID_MODEL)).trim().to_string();
    JOBS.with(|j| {
        if let Some(job) = j.borrow_mut().get_mut(i) {
            job.provider = provider;
            job.model = model;
        }
    });
}

/// Shows job `i`: its providers, the chosen one, and its model.
fn show_job(hwnd: HWND, i: usize, db: &crate::preferences_db::PreferencesDb) {
    let i = i.min(AiTask::ALL.len() - 1);
    CURRENT.with(|c| c.set(i));
    let task = AiTask::ALL[i];
    let job = JOBS.with(|j| j.borrow().get(i).cloned()).unwrap_or_default();
    unsafe {
        let _ = SendMessageW(item(hwnd, ID_JOB), CB_SETCURSEL, Some(WPARAM(i)), None);
    }
    let choices = choices_for(task, db, &job.provider);
    let list = item(hwnd, ID_PROVIDER);
    unsafe {
        let _ = SendMessageW(list, CB_RESETCONTENT, None, None);
        for (label, _) in &choices {
            let w = framework::to_wide(label);
            let _ = SendMessageW(list, CB_ADDSTRING, Some(WPARAM(0)), Some(LPARAM(w.as_ptr() as isize)));
        }
        let index = choices.iter().position(|(_, k)| *k == job.provider).unwrap_or(0);
        let _ = SendMessageW(list, CB_SETCURSEL, Some(WPARAM(index)), None);
    }
    framework::set_control_text(item(hwnd, ID_PROVIDER_LABEL), &provider_label(task));
    CHOICES.with(|c| *c.borrow_mut() = choices);
    let effective = effective_provider_of(task, &selected_key(hwnd));
    framework::set_control_text(item(hwnd, ID_MODEL), "");
    fill_models(hwnd, &models_for(task, &effective));
    framework::set_control_text(item(hwnd, ID_MODEL), &job.model);
    framework::set_enabled(hwnd, ID_MODEL, has_models(&effective));
    update_status(hwnd);
}

fn on_provider_changed(hwnd: HWND) {
    let task = AiTask::ALL[current_job()];
    let effective = effective_provider_of(task, &selected_key(hwnd));
    framework::set_control_text(item(hwnd, ID_MODEL), "");
    fill_models(hwnd, &models_for(task, &effective));
    framework::set_enabled(hwnd, ID_MODEL, has_models(&effective));
    update_status(hwnd);
}

/// Warns about the current job sending pictures to a provider that can't see them.
fn update_status(hwnd: HWND) {
    let task = AiTask::ALL[current_job()];
    let mut note = String::new();
    if task.needs_vision() {
        if let Some(p) = crate::ai_providers::get(&effective_provider_of(task, &selected_key(hwnd))) {
            if !p.supports_vision() {
                note = format!("{} can't read images, so it can't do {}.", p.display_name(), task.label());
            }
        }
    }
    framework::set_control_text(item(hwnd, ID_STATUS), &note);
}

/// After a key was added, changed or removed: the list offers the providers that have one now.
pub(crate) fn keys_changed(hwnd: HWND) {
    let Some(db) = crate::preferences_db_for_dialogs() else { return };
    stash(hwnd);
    show_job(hwnd, current_job(), &db);
    fetch_missing(hwnd);
}

pub(crate) fn load(hwnd: HWND) {
    let Some(db) = crate::preferences_db_for_dialogs() else { return };
    let jobs: Vec<Job> = AiTask::ALL
        .into_iter()
        .map(|task| {
            let (provider, model) = crate::ai_tasks::chosen(&db, task);
            Job { provider, model }
        })
        .collect();
    JOBS.with(|j| *j.borrow_mut() = jobs);
    show_job(hwnd, 0, &db);
    fetch_missing(hwnd);
}

/// Providers whose lists were never fetched are fetched now, in the
/// background, for those that already have what they need (a key).
fn fetch_missing(hwnd: HWND) {
    let mut missing: Vec<String> = JOBS
        .with(|j| j.borrow().iter().enumerate().map(|(i, job)| effective_provider_of(AiTask::ALL[i], &job.provider)).collect::<Vec<_>>())
        .into_iter()
        .filter(|p| has_models(p) && !has_fetched(p) && can_list(p))
        .collect();
    missing.sort();
    missing.dedup();
    if !missing.is_empty() {
        framework::set_enabled(hwnd, ID_REFRESH, false);
        spawn_fetch(hwnd.0 as usize, missing);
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
    stash(hwnd);
    let jobs = JOBS.with(|j| j.borrow().clone());
    for (i, task) in AiTask::ALL.into_iter().enumerate() {
        let Some(job) = jobs.get(i) else { continue };
        let model = if has_models(&effective_provider_of(task, &job.provider)) { job.model.clone() } else { String::new() };
        let _ = db.set_setting(&crate::ai_tasks::provider_setting(task), &job.provider);
        let _ = db.set_setting(&crate::ai_tasks::model_setting(task), &model);
        if task == AiTask::Ocr {
            // Upload to AI's own memory of its provider is the OCR task now.
            let _ = db.set_setting("prefs.ai_upload_provider", &job.provider);
        }
    }
}

/// Fetches the model lists of every provider the jobs use, in the
/// background (each is a request to the provider).
fn refresh(hwnd: HWND) {
    stash(hwnd);
    let mut providers: Vec<String> = JOBS
        .with(|j| j.borrow().iter().enumerate().map(|(i, job)| effective_provider_of(AiTask::ALL[i], &job.provider)).collect::<Vec<_>>())
        .into_iter()
        .filter(|p| has_models(p))
        .collect();
    providers.sort();
    providers.dedup();
    if providers.is_empty() {
        framework::set_control_text(item(hwnd, ID_STATUS), "None of the jobs uses a provider with models to list.");
        return;
    }
    framework::set_enabled(hwnd, ID_REFRESH, false);
    framework::set_control_text(item(hwnd, ID_STATUS), &format!("Fetching model lists from {} provider(s)...", providers.len()));
    spawn_fetch(hwnd.0 as usize, providers);
}

fn spawn_fetch(hwnd_raw: usize, providers: Vec<String>) {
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
    let task = AiTask::ALL[current_job()];
    let provider = effective_provider_of(task, &selected_key(hwnd));
    if has_models(&provider) {
        fill_models(hwnd, &models_for(task, &provider));
    }
    framework::set_enabled(hwnd, ID_REFRESH, true);
    let fetched = results.len() - failed.len();
    let mut status = format!("Model lists updated for {fetched} provider(s).");
    if !failed.is_empty() {
        status.push_str(&format!(" Couldn't fetch: {}", failed.join("; ")));
    }
    framework::set_control_text(item(hwnd, ID_STATUS), &status);
}

/// Handles this part's commands; `true` if it was one of them. Choosing
/// another job tells the page, so it can show that job's own settings.
pub(crate) fn on_command(hwnd: HWND, id: i32, code: u16) -> bool {
    match id {
        ID_REFRESH => refresh(hwnd),
        ID_JOB => {
            if code == 1 {
                // CBN_SELCHANGE
                let Some(db) = crate::preferences_db_for_dialogs() else { return true };
                stash(hwnd);
                let sel = unsafe { SendMessageW(item(hwnd, ID_JOB), CB_GETCURSEL, None, None).0 }.max(0) as usize;
                show_job(hwnd, sel, &db);
                super::preferences::job_changed(hwnd, current_job());
            }
        }
        ID_PROVIDER => {
            if code == 1 {
                // CBN_SELCHANGE
                on_provider_changed(hwnd);
            }
        }
        ID_MODEL => {}
        _ => return false,
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_control_ids_are_all_different() {
        let mut s = IDS.to_vec();
        s.sort();
        s.dedup();
        assert_eq!(s.len(), IDS.len());
    }

    #[test]
    fn a_job_names_its_provider_list() {
        assert_eq!(provider_label(AiTask::Ocr), "OCR provider:");
        assert_eq!(provider_label(AiTask::Speakers), "Speaker detection provider:");
    }
}
