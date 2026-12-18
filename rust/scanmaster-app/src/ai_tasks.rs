//! Which AI provider and model each job uses (Tools > Preferences > AI).
//!
//! Every job - OCR, proofreading, layout, image descriptions, grammar, the
//! AI Assistant and the dictionary - can have its own provider and model,
//! so each can use the model that suits it best (a strong vision model for
//! OCR, a cheap text model for proofreading many pages, and so on). A job
//! left on "Default" uses the provider chosen on the AI page and the model
//! chosen there for that provider. Keys and hosts always come from the AI
//! page.

use crate::ai_describe::Configured;
use crate::preferences_db::PreferencesDb;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum AiTask {
    Ocr,
    Proofread,
    Layout,
    Describe,
    Grammar,
    Assistant,
    Dictionary,
    Speakers,
    Compare,
}

/// Grammar checking with the bundled LanguageTool instead of an AI model.
pub(crate) const LANGUAGETOOL: &str = "languagetool";

impl AiTask {
    pub(crate) const ALL: [AiTask; 9] = [
        AiTask::Ocr,
        AiTask::Proofread,
        AiTask::Layout,
        AiTask::Describe,
        AiTask::Grammar,
        AiTask::Assistant,
        AiTask::Dictionary,
        AiTask::Speakers,
        AiTask::Compare,
    ];

    pub(crate) fn key(self) -> &'static str {
        match self {
            AiTask::Ocr => "ocr",
            AiTask::Proofread => "proofread",
            AiTask::Layout => "layout",
            AiTask::Describe => "describe",
            AiTask::Grammar => "grammar",
            AiTask::Assistant => "assistant",
            AiTask::Dictionary => "dictionary",
            AiTask::Speakers => "speakers",
            AiTask::Compare => "compare",
        }
    }

    /// The job's name, as on the AI Tasks page.
    pub(crate) fn label(self) -> &'static str {
        match self {
            AiTask::Ocr => "OCR",
            AiTask::Proofread => "Proofreading",
            AiTask::Layout => "Layout",
            AiTask::Describe => "Image descriptions",
            AiTask::Grammar => "Grammar checking",
            AiTask::Assistant => "AI Assistant",
            AiTask::Dictionary => "Dictionary",
            AiTask::Speakers => "Speaker detection",
            AiTask::Compare => "Comparing OCR results",
        }
    }

    /// Jobs that send pictures, so need a model that can see.
    pub(crate) fn needs_vision(self) -> bool {
        matches!(self, AiTask::Ocr | AiTask::Describe)
    }
}

pub(crate) fn provider_setting(task: AiTask) -> String {
    format!("prefs.ai_task_{}_provider", task.key())
}

pub(crate) fn model_setting(task: AiTask) -> String {
    format!("prefs.ai_task_{}_model", task.key())
}

fn non_empty(s: Option<String>) -> Option<String> {
    s.map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

/// The provider chosen on the AI page.
pub(crate) fn default_provider(db: &PreferencesDb) -> String {
    non_empty(db.get_setting("prefs.ai_provider")).unwrap_or_else(|| scanmaster_core::ai::provider_keys::OPENAI.to_string())
}

/// The model chosen on the AI page for `provider`.
pub(crate) fn provider_model(db: &PreferencesDb, provider: &str) -> String {
    non_empty(db.get_setting(&format!("prefs.ai_model_{provider}")))
        .or_else(|| (provider == default_provider(db)).then(|| non_empty(db.get_setting("prefs.ai_model"))).flatten())
        .unwrap_or_default()
}

/// What the job is set to on the AI Tasks page: provider key (empty for
/// "Default") and model (empty for the provider's own).
pub(crate) fn chosen(db: &PreferencesDb, task: AiTask) -> (String, String) {
    let provider = non_empty(db.get_setting(&provider_setting(task)))
        // Upload to AI remembered its own choice before there were tasks.
        .or_else(|| (task == AiTask::Ocr).then(|| non_empty(db.get_setting("prefs.ai_upload_provider"))).flatten())
        .unwrap_or_default();
    (provider, non_empty(db.get_setting(&model_setting(task))).unwrap_or_default())
}

/// The provider and model the job uses. The provider can also be
/// `LANGUAGETOOL` (Grammar, its default) or a document service such as
/// `service:mistral_ocr` (OCR).
pub(crate) fn resolve(db: &PreferencesDb, task: AiTask) -> (String, String) {
    let (provider, model) = chosen(db, task);
    let provider = if !provider.is_empty() {
        provider
    } else if task == AiTask::Grammar {
        LANGUAGETOOL.to_string()
    } else {
        default_provider(db)
    };
    let model = if model.is_empty() { provider_model(db, &provider) } else { model };
    (provider, model)
}

/// Whether grammar checking uses an AI model rather than LanguageTool.
pub(crate) fn grammar_uses_ai(db: &PreferencesDb) -> bool {
    db.get_setting_bool("prefs.ai_enabled", false) && resolve(db, AiTask::Grammar).0 != LANGUAGETOOL
}

/// The job's provider, ready to call - or why it can't be.
pub(crate) fn configured(task: AiTask) -> Result<Configured, String> {
    let db = crate::preferences_db_for_dialogs().ok_or("Preferences are not available.")?;
    configured_in(&db, task)
}

pub(crate) fn configured_in(db: &PreferencesDb, task: AiTask) -> Result<Configured, String> {
    if !db.get_setting_bool("prefs.ai_enabled", false) {
        return Err("AI is turned off. Turn it on in Tools > Preferences > AI.".into());
    }
    let (provider, model) = resolve(db, task);
    if provider == LANGUAGETOOL || provider.starts_with("service:") {
        return Err(format!("{} is set to a service that isn't an AI model.", task.label()));
    }
    check_and_configure(db, &provider, &model, task.label())
}

/// A provider and model chosen by hand (Compare OCR Results' own pickers), checked like a job's.
pub(crate) fn configured_for(provider: &str, model: &str, what: &str) -> Result<Configured, String> {
    let db = crate::preferences_db_for_dialogs().ok_or("Preferences are not available.")?;
    if !db.get_setting_bool("prefs.ai_enabled", false) {
        return Err("AI is turned off. Turn it on in Tools > Preferences > AI.".into());
    }
    check_and_configure(&db, provider, model, what)
}

/// The provider and model chosen on the AI page, for jobs without a task
/// of their own (detecting languages, document properties).
pub(crate) fn configured_default() -> Result<Configured, String> {
    let db = crate::preferences_db_for_dialogs().ok_or("Preferences are not available.")?;
    if !db.get_setting_bool("prefs.ai_enabled", false) {
        return Err("AI is turned off. Turn it on in Tools > Preferences > AI.".into());
    }
    let provider = default_provider(&db);
    let model = provider_model(&db, &provider);
    check_and_configure(&db, &provider, &model, "AI")
}

fn check_and_configure(db: &PreferencesDb, provider_key: &str, model: &str, what: &str) -> Result<Configured, String> {
    let provider = crate::ai_providers::get(provider_key)
        .ok_or_else(|| format!("Provider '{provider_key}' isn't recognised. Choose one in Tools > Preferences > AI."))?;
    if model.trim().is_empty() {
        return Err(format!(
            "No {} model is chosen for {what}. Choose one in Tools > Preferences > AI, or for the provider on the AI page.",
            provider.display_name()
        ));
    }
    let has_key = non_empty(db.get_setting(&format!("prefs.ai_api_key_{provider_key}"))).is_some();
    if provider.requires_api_key() && !has_key {
        return Err(format!("{} needs an API key: add it in Tools > Preferences > API Keys.", provider.display_name()));
    }
    Configured::for_provider(provider_key, model.trim())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tasks_fall_back_to_the_ai_page_and_grammar_to_languagetool() {
        let db = PreferencesDb::open_in_memory().unwrap();
        db.set_setting("prefs.ai_provider", "openrouter").unwrap();
        db.set_setting("prefs.ai_model_openrouter", "router-model").unwrap();
        db.set_setting("prefs.ai_model_gemini", "gemini-pro").unwrap();
        // Default: the AI page's provider and its model.
        assert_eq!(resolve(&db, AiTask::Proofread), ("openrouter".into(), "router-model".into()));
        // Grammar defaults to LanguageTool.
        assert_eq!(resolve(&db, AiTask::Grammar).0, LANGUAGETOOL);
        // A provider of its own takes that provider's model...
        db.set_setting(&provider_setting(AiTask::Describe), "gemini").unwrap();
        assert_eq!(resolve(&db, AiTask::Describe), ("gemini".into(), "gemini-pro".into()));
        // ...unless the task names its own model.
        db.set_setting(&model_setting(AiTask::Describe), "gemini-vision").unwrap();
        assert_eq!(resolve(&db, AiTask::Describe), ("gemini".into(), "gemini-vision".into()));
        // Upload to AI's earlier choice carries over to OCR.
        db.set_setting("prefs.ai_upload_provider", "service:mistral_ocr").unwrap();
        assert_eq!(resolve(&db, AiTask::Ocr).0, "service:mistral_ocr");
        assert!(!grammar_uses_ai(&db));
    }
}
