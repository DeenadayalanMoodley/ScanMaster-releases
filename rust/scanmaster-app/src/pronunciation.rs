//! The pronunciation dictionary at speaking time: what the voice in use should be told to say
//! instead of the words it gets wrong (Speech Settings > Pronunciation). Every engine goes through
//! `rules_for`, so an entry works the same for SAPI 5, Windows voices, Piper, Kokoro, Supertonic and
//! cloud voices, for reading and for audio export.

use scanmaster_core::pronunciation::{Entry, Rules};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

struct Cache {
    entries: Option<Arc<Vec<Entry>>>,
    rules: HashMap<(String, String), Arc<Rules>>,
}

static CACHE: std::sync::LazyLock<Mutex<Cache>> = std::sync::LazyLock::new(|| Mutex::new(Cache { entries: None, rules: HashMap::new() }));

#[cfg(test)]
pub(crate) static TEST_ENTRIES: Mutex<Option<Vec<Entry>>> = Mutex::new(None);

/// The dictionary was changed: the next speech reads it again.
pub(crate) fn invalidate() {
    let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    cache.entries = None;
    cache.rules.clear();
}

fn load_entries() -> Vec<Entry> {
    #[cfg(test)]
    if let Some(entries) = TEST_ENTRIES.lock().unwrap_or_else(|e| e.into_inner()).clone() {
        return entries;
    }
    crate::preferences_db_for_dialogs().and_then(|db| db.all_pronunciation_entries().ok()).unwrap_or_default()
}

/// The entries that apply to `voice_id` of `engine` (`None` or empty: the engine's default voice).
pub(crate) fn rules_for(engine: &str, voice_id: Option<&str>) -> Arc<Rules> {
    let key = (scanmaster_core::pronunciation::normal_engine(engine), voice_id.unwrap_or("").to_string());
    let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(rules) = cache.rules.get(&key) {
        return rules.clone();
    }
    let entries = cache.entries.get_or_insert_with(|| Arc::new(load_entries())).clone();
    let rules = Arc::new(Rules::for_voice(&entries, &key.0, &key.1));
    cache.rules.insert(key, rules.clone());
    rules
}

/// `text` as it should be given to `voice_id` of `engine`.
pub(crate) fn apply(engine: &str, voice_id: Option<&str>, text: &str) -> String {
    rules_for(engine, voice_id).apply(text)
}
