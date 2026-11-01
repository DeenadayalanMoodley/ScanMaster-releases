//! Where the API keys are kept. Preferences > API Keys is the one place they
//! are entered; AI, Cloud OCR and Cloud TTS read them from here. Each key stays
//! in the setting the rest of the program already reads (so nothing else had
//! to change), and every setting is encrypted in the database.

use scanmaster_core::api_keys::{self as catalogue, Needs, Service};
use scanmaster_core::ai::provider_keys;

use crate::preferences_db::PreferencesDb;

/// What is kept for one service.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Entry {
    pub key: String,
    /// Mathpix's application ID.
    pub app_id: String,
    /// Ollama's address.
    pub host: String,
}

/// Mistral's key is read by the AI code and by Cloud OCR from two settings; both are kept the same.
const MISTRAL_OCR_SLOT: &str = "prefs.ocr_mistral_key";
const MATHPIX_ID_SLOT: &str = "prefs.ocr_mathpix_app_id";
const OLLAMA_HOST_SLOT: &str = "prefs.ai_ollama_host";

/// The setting that holds the service's key (`None` for a service with no key).
fn key_slot(service: &Service) -> Option<String> {
    match service.id {
        "ollama" => None,
        "mathpix" => Some("prefs.ocr_mathpix_app_key".to_string()),
        "datalab" => Some("prefs.ocr_datalab_key".to_string()),
        id if provider_keys::ALL.contains(&id) => Some(format!("prefs.ai_api_key_{id}")),
        id => Some(format!("prefs.tts_api_key_{id}")),
    }
}

fn read(db: &PreferencesDb, slot: &str) -> String {
    db.get_setting(slot).map(|v| v.trim().to_string()).unwrap_or_default()
}

pub(crate) fn get(db: &PreferencesDb, id: &str) -> Entry {
    let Some(service) = catalogue::service(id) else { return Entry::default() };
    let mut entry = Entry::default();
    if let Some(slot) = key_slot(service) {
        entry.key = read(db, &slot);
        if entry.key.is_empty() && id == "mistral" {
            entry.key = read(db, MISTRAL_OCR_SLOT);
        }
    }
    match service.needs {
        Needs::IdAndKey => entry.app_id = read(db, MATHPIX_ID_SLOT),
        Needs::Host => entry.host = read(db, OLLAMA_HOST_SLOT),
        Needs::Key => {}
    }
    entry
}

/// The key of a service, or empty.
pub(crate) fn key_of(db: &PreferencesDb, id: &str) -> String {
    get(db, id).key
}

/// Whether the service has everything it needs.
pub(crate) fn is_configured(db: &PreferencesDb, id: &str) -> bool {
    let Some(service) = catalogue::service(id) else { return false };
    let entry = get(db, id);
    match service.needs {
        Needs::Key => !entry.key.is_empty(),
        Needs::IdAndKey => !entry.key.is_empty() && !entry.app_id.is_empty(),
        Needs::Host => !entry.host.is_empty(),
    }
}

/// Saves what was entered for a service.
pub(crate) fn set(db: &PreferencesDb, id: &str, entry: &Entry) -> Result<(), String> {
    let service = catalogue::service(id).ok_or("That service is not known.")?;
    if let Some(slot) = key_slot(service) {
        db.set_setting(&slot, entry.key.trim())?;
    }
    match service.needs {
        Needs::IdAndKey => db.set_setting(MATHPIX_ID_SLOT, entry.app_id.trim())?,
        Needs::Host => db.set_setting(OLLAMA_HOST_SLOT, entry.host.trim())?,
        Needs::Key => {}
    }
    if id == "mistral" {
        db.set_setting(MISTRAL_OCR_SLOT, entry.key.trim())?;
    }
    Ok(())
}

/// Forgets everything kept for a service.
pub(crate) fn remove(db: &PreferencesDb, id: &str) -> Result<(), String> {
    set(db, id, &Entry::default())
}

/// The services that have a key (or address) now, in the catalogue's order.
pub(crate) fn configured(db: &PreferencesDb) -> Vec<&'static Service> {
    catalogue::SERVICES.iter().filter(|s| is_configured(db, s.id)).collect()
}

/// The AI providers that have a key (Ollama: an address), in the order of `provider_keys::ALL`.
pub(crate) fn configured_ai_providers(db: &PreferencesDb) -> Vec<&'static str> {
    provider_keys::ALL.iter().copied().filter(|id| is_configured(db, id)).collect()
}

/// Brings keys entered before there was one place for them into it: Mistral's
/// two keys become one, and the key of each Cloud TTS provider moves out of
/// the provider's own settings. Safe to run again.
pub(crate) fn migrate(db: &PreferencesDb) {
    let ai = read(db, "prefs.ai_api_key_mistral");
    let ocr = read(db, MISTRAL_OCR_SLOT);
    if ai.is_empty() && !ocr.is_empty() {
        let _ = db.set_setting("prefs.ai_api_key_mistral", &ocr);
    } else if ocr.is_empty() && !ai.is_empty() {
        let _ = db.set_setting(MISTRAL_OCR_SLOT, &ai);
    }
    forget_unused_default_ollama_host(db);
    crate::cloud_tts::migrate_keys(db);
}

/// Preferences used to save Ollama's default address whenever OK was pressed,
/// whether or not Ollama was ever used. Now that a saved address means "Ollama
/// is set up", that unused default is dropped; an Ollama that is in use (chosen
/// for AI or for a task, or with a model chosen) keeps its address.
fn forget_unused_default_ollama_host(db: &PreferencesDb) {
    let host = read(db, OLLAMA_HOST_SLOT);
    if host.trim_end_matches('/') != catalogue::OLLAMA_DEFAULT_HOST {
        return;
    }
    let ollama = provider_keys::OLLAMA;
    let in_use = read(db, "prefs.ai_provider") == ollama
        || !read(db, &format!("prefs.ai_model_{ollama}")).is_empty()
        || crate::ai_tasks::AiTask::ALL.iter().any(|task| read(db, &crate::ai_tasks::provider_setting(*task)) == ollama);
    if !in_use {
        let _ = db.set_setting(OLLAMA_HOST_SLOT, "");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db() -> PreferencesDb {
        PreferencesDb::open_in_memory().unwrap()
    }

    #[test]
    fn a_key_is_saved_read_and_removed() {
        let db = db();
        assert!(!is_configured(&db, "anthropic"));
        set(&db, "anthropic", &Entry { key: "  sk-ant-1 ".into(), ..Default::default() }).unwrap();
        assert!(is_configured(&db, "anthropic"));
        assert_eq!(key_of(&db, "anthropic"), "sk-ant-1");
        // Stored where the AI code already reads it.
        assert_eq!(db.get_setting("prefs.ai_api_key_anthropic").as_deref(), Some("sk-ant-1"));
        remove(&db, "anthropic").unwrap();
        assert!(!is_configured(&db, "anthropic"));
    }

    #[test]
    fn mistral_has_one_key_for_ai_and_cloud_ocr() {
        let db = db();
        set(&db, "mistral", &Entry { key: "m-1".into(), ..Default::default() }).unwrap();
        assert_eq!(db.get_setting("prefs.ocr_mistral_key").as_deref(), Some("m-1"));
        assert_eq!(db.get_setting("prefs.ai_api_key_mistral").as_deref(), Some("m-1"));
        remove(&db, "mistral").unwrap();
        assert_eq!(key_of(&db, "mistral"), "");
        assert_eq!(read(&db, MISTRAL_OCR_SLOT), "");
    }

    #[test]
    fn mathpix_needs_both_its_id_and_its_key_and_ollama_only_an_address() {
        let db = db();
        set(&db, "mathpix", &Entry { key: "k".into(), ..Default::default() }).unwrap();
        assert!(!is_configured(&db, "mathpix"));
        set(&db, "mathpix", &Entry { key: "k".into(), app_id: "id".into(), ..Default::default() }).unwrap();
        assert!(is_configured(&db, "mathpix"));
        assert!(!is_configured(&db, "ollama"));
        set(&db, "ollama", &Entry { host: "http://localhost:11434".into(), ..Default::default() }).unwrap();
        assert!(is_configured(&db, "ollama"));
        assert_eq!(configured_ai_providers(&db), vec!["ollama"]);
    }

    #[test]
    fn migrate_makes_the_two_mistral_keys_one() {
        let db = db();
        db.set_setting(MISTRAL_OCR_SLOT, "ocr-only").unwrap();
        migrate(&db);
        assert_eq!(key_of(&db, "mistral"), "ocr-only");
        assert_eq!(read(&db, "prefs.ai_api_key_mistral"), "ocr-only");
        let db2 = self::db();
        db2.set_setting("prefs.ai_api_key_mistral", "ai-only").unwrap();
        migrate(&db2);
        assert_eq!(read(&db2, MISTRAL_OCR_SLOT), "ai-only");
    }

    #[test]
    fn migrate_drops_an_ollama_address_that_was_only_the_saved_default() {
        let db = db();
        db.set_setting(OLLAMA_HOST_SLOT, "http://localhost:11434").unwrap();
        migrate(&db);
        assert!(!is_configured(&db, "ollama"), "never used");
        // Used (chosen for AI): kept.
        db.set_setting(OLLAMA_HOST_SLOT, "http://localhost:11434").unwrap();
        db.set_setting("prefs.ai_provider", "ollama").unwrap();
        migrate(&db);
        assert!(is_configured(&db, "ollama"));
        // Another address is always kept.
        let db2 = self::db();
        db2.set_setting(OLLAMA_HOST_SLOT, "http://nas:11434").unwrap();
        migrate(&db2);
        assert!(is_configured(&db2, "ollama"));
    }

    #[test]
    fn configured_lists_services_in_catalogue_order() {
        let db = db();
        set(&db, "datalab", &Entry { key: "d".into(), ..Default::default() }).unwrap();
        set(&db, "openai", &Entry { key: "o".into(), ..Default::default() }).unwrap();
        let ids: Vec<&str> = configured(&db).iter().map(|s| s.id).collect();
        assert_eq!(ids, vec!["openai", "datalab"]);
    }
}
