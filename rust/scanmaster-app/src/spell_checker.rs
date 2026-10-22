//! Spell checker using the `zspell` crate (Rust, Hunspell-format-compatible).
//! Rust port of `legacy/ScanMaster.Core/Spelling/SpellChecker.cs`, which used
//! `WeCantSpell.Hunspell`. Requires the same real `.aff`/`.dic` Hunspell
//! dictionary files already checked into `tools/dictionaries/<lang>/`;
//! degrades gracefully (like the C# original) when a dictionary isn't
//! installed for the requested language.
//!
//! Third-party dictionary-engine wiring (not a pure/portable algorithm of
//! its own - `zspell` does the real Hunspell affix/dictionary parsing), so
//! this lives in `scanmaster-app` alongside the other engine-wrapper
//! modules (`piper_inference.rs`, `kokoro_inference.rs`).

// Not wired into any menu/command yet - same staging as the other
// speech/scanning/OCR modules.
#![allow(dead_code)]

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// Built dictionaries, shared by the Spelling dialog, live spelling and
/// Docling. Building one takes zspell about half a minute (it expands every
/// affix), which used to happen - on the UI thread - every time Spelling
/// opened and on the first live-spelling pass. `None` = no dictionary
/// installed for that language.
type Key = (String, PathBuf);
static DICTIONARIES: Mutex<Option<HashMap<Key, Option<Arc<zspell::Dictionary>>>>> = Mutex::new(None);
static LOADING: Mutex<Option<HashSet<Key>>> = Mutex::new(None);

fn build_dictionary(lang: &str, dict_dir: &Path) -> Option<zspell::Dictionary> {
    let (aff_path, dic_path) = resolve_files(dict_dir, lang)?;
    let aff = std::fs::read_to_string(&aff_path).ok()?;
    let dic = std::fs::read_to_string(&dic_path).ok()?;
    // Malformed dictionary - degrade gracefully, matching the C#
    // original's try/catch around `WordList.CreateFromFiles`.
    zspell::builder().config_str(&aff).dict_str(&dic).build().ok()
}

fn cached(key: &Key) -> Option<Option<Arc<zspell::Dictionary>>> {
    DICTIONARIES.lock().unwrap().as_ref().and_then(|m| m.get(key).cloned())
}

fn store(key: Key, dict: Option<zspell::Dictionary>) -> Option<Arc<zspell::Dictionary>> {
    let dict = dict.map(Arc::new);
    DICTIONARIES.lock().unwrap().get_or_insert_with(HashMap::new).insert(key, dict.clone());
    dict
}

pub struct SpellChecker {
    dictionary: Option<Arc<zspell::Dictionary>>,
    lang: String,
    /// Words added via `add_word` during this session - `zspell::Dictionary`
    /// has no post-build mutation API (unlike `WeCantSpell.Hunspell`'s
    /// `WordList.Add`), so session additions are tracked separately and
    /// consulted first by `check`/`suggest`.
    session_words: HashSet<String>,
}

impl SpellChecker {
    /// `dict_dir` is the caller's resolved dictionary root (the C# original
    /// defaults to `AppPaths.HomeDirectory/tools/dictionaries` - kept as an
    /// explicit parameter here, same separation this session's other
    /// modules already use).
    /// Blocks until the dictionary is built (instant once it's cached).
    /// UI code uses `try_new` instead.
    pub fn new(lang: &str, dict_dir: &Path) -> Self {
        let key = (lang.to_string(), dict_dir.to_path_buf());
        let dictionary = match cached(&key) {
            Some(d) => d,
            None => store(key, build_dictionary(lang, dict_dir)),
        };
        Self { dictionary, lang: lang.to_string(), session_words: HashSet::new() }
    }

    /// The checker if its dictionary is ready; otherwise starts building it
    /// in the background (see `preload`) and returns `None` - ask again later.
    pub fn try_new(lang: &str, dict_dir: &Path) -> Option<Self> {
        let key = (lang.to_string(), dict_dir.to_path_buf());
        match cached(&key) {
            Some(dictionary) => Some(Self { dictionary, lang: lang.to_string(), session_words: HashSet::new() }),
            None => {
                preload(lang, dict_dir);
                None
            }
        }
    }

    pub fn available(&self) -> bool {
        self.dictionary.is_some()
    }

    pub fn language(&self) -> &str {
        &self.lang
    }

    /// True if the word is spelled correctly - direct port of `Check`
    /// (an unavailable dictionary is treated as "everything is correct",
    /// matching the C# original's `_wordList is null || _wordList.Check(word)`).
    pub fn check(&self, word: &str) -> bool {
        if self.session_words.iter().any(|w| w.eq_ignore_ascii_case(word)) {
            return true;
        }
        match &self.dictionary {
            None => true,
            Some(dict) => {
                if dict.check_word(word) {
                    return true;
                }
                // Like Hunspell: a capitalised word ("Advanced" at the start
                // of a sentence) or an all-capitals one is right if its
                // lower-case form is; zspell only accepts the listed form.
                let mut chars = word.chars();
                let first_upper = chars.next().is_some_and(char::is_uppercase);
                if first_upper && (chars.clone().all(|c| !c.is_uppercase()) || word.chars().all(|c| !c.is_lowercase())) {
                    let lower = word.to_lowercase();
                    if dict.check_word(&lower) {
                        return true;
                    }
                    // All capitals: also try the capitalised form ("PARIS" -> "Paris").
                    let mut l = lower.chars();
                    let capitalised: String = l.next().map(|f| f.to_uppercase().collect::<String>() + l.as_str()).unwrap_or_default();
                    return dict.check_word(&capitalised);
                }
                false
            }
        }
    }

    /// Spelling suggestions for a misspelled word - direct port of `Suggest`.
    pub fn suggest(&self, word: &str) -> Vec<String> {
        let Some(dict) = &self.dictionary else { return Vec::new() };
        let entry = dict.entry(word);
        entry.suggest().unwrap_or_default().into_iter().map(str::to_string).collect()
    }

    /// Adds a word to the session dictionary - direct port of `AddWord`.
    pub fn add_word(&mut self, word: &str) {
        self.session_words.insert(word.to_string());
    }

    pub fn default_dictionary_root(home_dir: &Path) -> PathBuf {
        home_dir.join("tools").join("dictionaries")
    }
}

/// Builds the dictionary for `lang` on a background thread (once), so it's
/// ready when Spelling or live spelling needs it.
pub fn preload(lang: &str, dict_dir: &Path) {
    let key = (lang.to_string(), dict_dir.to_path_buf());
    if cached(&key).is_some() || !LOADING.lock().unwrap().get_or_insert_with(HashSet::new).insert(key.clone()) {
        return;
    }
    let _ = std::thread::Builder::new().name("spell-dictionary".into()).spawn(move || {
        let started = std::time::Instant::now();
        let dict = build_dictionary(&key.0, &key.1);
        scanmaster_core::logging::log_info("Spelling", &format!("dictionary '{}' ready in {:.1}s (found: {})", key.0, started.elapsed().as_secs_f32(), dict.is_some()));
        if let Some(loading) = LOADING.lock().unwrap().as_mut() {
            loading.remove(&key);
        }
        store(key, dict);
    });
}

/// Finds a `<folder>/<stem>.aff` + `.dic` pair for the language tag,
/// tolerating both hyphen and underscore forms and falling back to the
/// base subtag - direct port of `ResolveFiles`. Folder name and file stem
/// are assumed equal (e.g. `en-US/en-US.aff`, `en_US/en_US.aff`,
/// `en/en.aff`).
fn resolve_files(dict_dir: &Path, lang: &str) -> Option<(PathBuf, PathBuf)> {
    for name in candidate_names(dict_dir, lang) {
        let folder = dict_dir.join(&name);
        if !folder.is_dir() {
            continue;
        }
        // LibreOffice ships en-GB/en_GB.aff (folder hyphen, file
        // underscore), so try both stem forms; fall back to any .aff/.dic
        // pair in the folder.
        let mut stems = vec![name.clone(), name.replace('-', "_"), name.replace('_', "-")];
        stems.dedup();
        for stem in stems {
            let aff = folder.join(format!("{stem}.aff"));
            let dic = folder.join(format!("{stem}.dic"));
            if aff.is_file() && dic.is_file() {
                return Some((aff, dic));
            }
        }
        if let Some(any_aff) = std::fs::read_dir(&folder).ok()?.filter_map(|e| e.ok()).map(|e| e.path()).find(|p| p.extension().and_then(|e| e.to_str()) == Some("aff")) {
            let any_dic = any_aff.with_extension("dic");
            if any_dic.is_file() {
                return Some((any_aff, any_dic));
            }
        }
    }
    None
}

/// Direct port of `CandidateNames` - when a base-subtag request ("en") has
/// no bare folder, picks the first installed regional variant ("en-US",
/// "en-GB", ...) so the default `prefs.spell_lang="en"` works.
/// How good a regional dictionary `tag` is for a bare language `base`
/// (lower is better): the language's home region first ("de" -> de-DE,
/// "fr" -> fr-FR), US then British English for "en", then the rest.
fn region_rank(base: &str, tag: &str) -> u8 {
    let region = tag.split(['-', '_']).nth(1).unwrap_or("").to_ascii_uppercase();
    let base_upper = base.to_ascii_uppercase();
    if region == base_upper {
        0
    } else if base.eq_ignore_ascii_case("en") && region == "US" {
        1
    } else if base.eq_ignore_ascii_case("en") && region == "GB" {
        2
    } else {
        3
    }
}

/// The installed dictionary (from `tags`) to use for the saved language
/// `wanted`: the same tag, else the best regional form of its language
/// ("en" -> en-US), else None. The Spelling dialog used to take the first
/// folder alphabetically - Czech - when "en" had no folder of its own.
pub fn best_installed(wanted: &str, tags: &[String]) -> Option<String> {
    let norm = |t: &str| t.replace('_', "-").to_ascii_lowercase();
    if let Some(t) = tags.iter().find(|t| norm(t) == norm(wanted)) {
        return Some(t.clone());
    }
    let base = wanted.split(['-', '_']).next().unwrap_or(wanted);
    tags.iter()
        .filter(|t| norm(t).split('-').next() == Some(&base.to_ascii_lowercase()))
        .min_by_key(|t| (region_rank(base, t), (*t).clone()))
        .cloned()
}

fn candidate_names(dict_dir: &Path, lang: &str) -> Vec<String> {
    let mut out = Vec::new();
    if lang.trim().is_empty() {
        return out;
    }
    out.push(lang.to_string()); // en-US
    if lang.contains('-') {
        out.push(lang.replace('-', "_")); // en_US
    }
    if lang.contains('_') {
        out.push(lang.replace('_', "-")); // en-US (from en_US)
    }
    let cut = lang.find(['-', '_']);
    let base_tag = cut.map(|c| &lang[..c]).unwrap_or(lang);
    if cut.is_some() {
        out.push(base_tag.to_string()); // en
    }

    if let Ok(entries) = std::fs::read_dir(dict_dir) {
        let prefixes = [format!("{base_tag}-"), format!("{base_tag}_")];
        let mut dirs: Vec<String> = entries.filter_map(|e| e.ok()).filter(|e| e.path().is_dir()).filter_map(|e| e.file_name().into_string().ok()).collect();
        dirs.sort_by_key(|d| (region_rank(base_tag, d), d.clone()));
        for name in dirs {
            if prefixes.iter().any(|p| name.to_lowercase().starts_with(&p.to_lowercase())) {
                out.push(name);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bare_language_picks_its_home_or_usual_region() {
        let tags: Vec<String> = ["cs-CZ", "de-AT", "de-DE", "en-AU", "en-GB", "en-US", "fr-FR"].iter().map(|s| s.to_string()).collect();
        assert_eq!(best_installed("en", &tags).as_deref(), Some("en-US"));
        assert_eq!(best_installed("en_GB", &tags).as_deref(), Some("en-GB"));
        assert_eq!(best_installed("de", &tags).as_deref(), Some("de-DE"));
        assert_eq!(best_installed("it", &tags), None);
    }

    #[test]
    fn candidate_names_yields_hyphen_underscore_and_base_tag_forms() {
        let dir = std::env::temp_dir().join(format!("scanmaster_spell_candidates_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let names = candidate_names(&dir, "en-US");
        assert!(names.contains(&"en-US".to_string()));
        assert!(names.contains(&"en_US".to_string()));
        assert!(names.contains(&"en".to_string()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn candidate_names_falls_back_to_an_installed_regional_variant_for_a_bare_base_tag() {
        let dir = std::env::temp_dir().join(format!("scanmaster_spell_regional_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("en-GB")).unwrap();
        std::fs::create_dir_all(dir.join("en-US")).unwrap();

        let names = candidate_names(&dir, "en");
        // Bare "en" folder wasn't created, but real installed regional
        // variants are offered as fallbacks, the usual one (US) first.
        assert!(names.iter().any(|n| n == "en-GB"));
        assert!(names.iter().any(|n| n == "en-US"));
        let gb_pos = names.iter().position(|n| n == "en-GB").unwrap();
        let us_pos = names.iter().position(|n| n == "en-US").unwrap();
        assert!(us_pos < gb_pos);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn resolve_files_finds_a_real_aff_dic_pair_when_folder_and_stem_match() {
        let dir = std::env::temp_dir().join(format!("scanmaster_spell_resolve_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let folder = dir.join("en-US");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("en-US.aff"), "SET UTF-8\n").unwrap();
        std::fs::write(folder.join("en-US.dic"), "1\nhello\n").unwrap();

        let (aff, dic) = resolve_files(&dir, "en-US").expect("should find the real pair");
        assert!(aff.ends_with("en-US.aff"));
        assert!(dic.ends_with("en-US.dic"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn resolve_files_tolerates_hyphen_folder_with_underscore_stem() {
        // LibreOffice's real convention for e.g. en-GB.
        let dir = std::env::temp_dir().join(format!("scanmaster_spell_resolve_underscore_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let folder = dir.join("en-GB");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("en_GB.aff"), "SET UTF-8\n").unwrap();
        std::fs::write(folder.join("en_GB.dic"), "1\ncolour\n").unwrap();

        let (aff, dic) = resolve_files(&dir, "en-GB").expect("should find the underscore-stem pair");
        assert!(aff.ends_with("en_GB.aff"));
        assert!(dic.ends_with("en_GB.dic"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn resolve_files_returns_none_when_nothing_matches() {
        let dir = std::env::temp_dir().join(format!("scanmaster_spell_resolve_none_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        assert!(resolve_files(&dir, "xx-ZZ").is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn new_degrades_gracefully_when_no_dictionary_is_installed_and_check_returns_true() {
        let dir = std::env::temp_dir().join(format!("scanmaster_spell_missing_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let checker = SpellChecker::new("xx-ZZ", &dir);
        assert!(!checker.available());
        // Matches the C# original: an unavailable dictionary treats
        // everything as correctly spelled rather than flagging it.
        assert!(checker.check("anything at all"));
        assert!(checker.suggest("anything").is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn add_word_makes_a_session_word_check_as_correct_even_without_a_real_dictionary() {
        let dir = std::env::temp_dir().join(format!("scanmaster_spell_sessionword_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let mut checker = SpellChecker::new("xx-ZZ", &dir);
        checker.add_word("scanmaster");
        assert!(checker.check("ScanMaster")); // case-insensitive, matching WeCantSpell's own behavior
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod live_dictionary_tests {
    use super::*;

    /// Needs the real dictionaries in dist: `cargo test -- --ignored live_dictionary`
    #[test]
    #[ignore]
    fn live_dictionary_accepts_common_words() {
        let root = Path::new(r"D:\Projects\ScanMaster\dist\ScanMaster-rust\tools\dictionaries");
        for lang in ["en", "en-US", "en-GB"] {
            let started = std::time::Instant::now();
            let (aff, dic) = resolve_files(root, lang).expect("resolve");
            let sc = SpellChecker::new(lang, root);
            println!("{lang}: {} / {} built in {:.1}s", aff.display(), dic.display(), started.elapsed().as_secs_f32());
            for w in ["of", "the", "and", "Advanced", "Division", "programming", "colour", "color", "teh"] {
                println!("   {w}: {}", sc.check(w));
            }
        }
    }
}
