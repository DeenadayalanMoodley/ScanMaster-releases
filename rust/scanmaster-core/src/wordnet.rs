//! Full WordNet 3.x query service for the Dictionary tool - direct port of
//! `legacy/ScanMaster.Core/Spelling/WordNetLookup.cs`. Pure `std::fs` file parsing
//! (index/data file lookups, byte-offset seeks), no OS/runtime dependency
//! beyond portable file I/O, matching the precedent already established by
//! `logging.rs`/`preferences_db.rs`/`lexicon_data.rs` for this class of
//! "reads plain files off disk" module living in `scanmaster-core`.
//!
//! WordNet file format (briefly):
//!   index.<pos>  line: lemma pos synset_cnt p_cnt [ptrs ...] sense_cnt tagsense_cnt off1 off2 ...
//!   data.<pos>   line at byte offset off: off lex ss_type w_cnt word lex_id [word lex_id]... p_cnt [ptr ...] | gloss
//!   Each ptr is: ptr_symbol synset_offset pos source/target(hex)
//!
//! Pointer symbols we care about:
//!   "!"  antonym   - opposite meaning (same POS)
//!   "@"  hypernym  - broader category (e.g. "vehicle" for "car")
//!   "@i" instance hypernym
//!   "~"  hyponym   - narrower term  (e.g. "sedan" for "car")
//!   "~i" instance hyponym
//!   "&"  similar-to (adjectives only) - used to surface near-synonyms
//!
//! Synonyms come from the word list inside the synset itself (multiple
//! lemmas sharing one synset = they mean the same thing).

// Not wired into any menu/command yet - same staging as the other
// speech/scanning/OCR modules.
#![allow(dead_code)]

use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Pos {
    Noun,
    Verb,
    Adjective,
    Adverb,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sense {
    pub pos: Pos,
    pub definition: String,
    pub examples: Vec<String>,
    pub synonyms: Vec<String>,
    pub antonyms: Vec<String>,
    pub hypernyms: Vec<String>,
    pub hyponyms: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WordEntry {
    pub word: String,
    pub senses: Vec<Sense>,
}

const POS_FILES: &[(&str, Pos)] = &[("index.noun", Pos::Noun), ("index.verb", Pos::Verb), ("index.adj", Pos::Adjective), ("index.adv", Pos::Adverb)];

type LemmaIndex = HashMap<String, Vec<(Pos, u64)>>;

pub struct WordNetLookup {
    dict_dir: Option<PathBuf>,
    index: OnceLock<Mutex<LemmaIndex>>,
}

impl WordNetLookup {
    /// `dict_dir` is the caller's resolved WordNet `dict` directory (the C#
    /// original defaults to `AppPaths.HomeDirectory/tools/wordnet[/dict]` -
    /// kept as an explicit parameter here, same separation this session's
    /// other modules already use, rather than baking in a global app-data
    /// path lookup). Only considered valid if `index.noun` is actually
    /// present there, matching the C# original's own availability check.
    pub fn new(dict_dir: &Path) -> Self {
        let dict_dir = if dict_dir.join("index.noun").is_file() { Some(dict_dir.to_path_buf()) } else { None };
        Self { dict_dir, index: OnceLock::new() }
    }

    pub fn available(&self) -> bool {
        self.dict_dir.is_some()
    }

    pub fn lookup(&self, word: &str) -> Option<WordEntry> {
        let dict_dir = self.dict_dir.as_deref()?;
        if word.trim().is_empty() {
            return None;
        }

        let index = self.ensure_index(dict_dir);
        let key = word.trim().to_lowercase().replace(' ', "_");
        let entries = {
            let guard = index.lock().unwrap();
            guard.get(&key).cloned()
        }?;

        let mut senses = Vec::new();
        for (pos, off) in entries {
            if let Some(s) = read_sense(dict_dir, pos, off) {
                senses.push(s);
            }
        }
        if senses.is_empty() {
            None
        } else {
            Some(WordEntry { word: word.trim().to_string(), senses })
        }
    }

    fn ensure_index(&self, dict_dir: &Path) -> &Mutex<LemmaIndex> {
        self.index.get_or_init(|| Mutex::new(build_index(dict_dir)))
    }
}

fn build_index(dict_dir: &Path) -> LemmaIndex {
    let mut map: LemmaIndex = HashMap::new();
    for (file, pos) in POS_FILES {
        let path = dict_dir.join(file);
        let Ok(content) = std::fs::read_to_string(&path) else { continue };
        for line in content.lines() {
            if line.is_empty() || line.starts_with(' ') {
                continue; // skip header/comment lines
            }
            let t: Vec<&str> = line.split_whitespace().collect();
            // lemma pos synset_cnt p_cnt [ptr_symbols] sense_cnt tagsense_cnt synset_offset...
            if t.len() < 5 {
                continue;
            }
            let Ok(synset_cnt) = t[2].parse::<usize>() else { continue };
            if synset_cnt < 1 {
                continue;
            }
            let lemma = t[0].to_string();
            let bucket = map.entry(lemma).or_default();
            if t.len() < synset_cnt {
                continue;
            }
            for tok in &t[t.len() - synset_cnt..] {
                if let Ok(off) = tok.parse::<u64>() {
                    bucket.push((*pos, off));
                }
            }
        }
    }
    map
}

fn data_file_name(pos: Pos) -> &'static str {
    match pos {
        Pos::Noun => "data.noun",
        Pos::Verb => "data.verb",
        Pos::Adjective => "data.adj",
        Pos::Adverb => "data.adv",
    }
}

/// Reads one `\n`-terminated line starting at `offset` from the given
/// part-of-speech's data file - direct port of `ReadSenseLine`.
fn read_sense_line(dict_dir: &Path, pos: Pos, offset: u64) -> String {
    let path = dict_dir.join(data_file_name(pos));
    let Ok(mut file) = std::fs::File::open(&path) else { return String::new() };
    if file.seek(SeekFrom::Start(offset)).is_err() {
        return String::new();
    }
    let mut bytes = Vec::new();
    let mut byte = [0u8; 1];
    loop {
        match file.read(&mut byte) {
            Ok(0) => break,
            Ok(_) => {
                if byte[0] == b'\n' {
                    break;
                }
                bytes.push(byte[0]);
            }
            Err(_) => break,
        }
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

fn read_first_word(dict_dir: &Path, pos: Pos, offset: u64) -> Option<String> {
    let line = read_sense_line(dict_dir, pos, offset);
    if line.is_empty() {
        return None;
    }
    let header = line.split('|').next().unwrap_or(&line).trim();
    let t: Vec<&str> = header.split_whitespace().collect();
    // The first word lemma is at token index 4 (after offset, lex, ss_type, w_cnt).
    if t.len() < 5 {
        return None;
    }
    Some(t[4].replace('_', " "))
}

fn read_sense(dict_dir: &Path, pos: Pos, offset: u64) -> Option<Sense> {
    let line = read_sense_line(dict_dir, pos, offset);
    if line.is_empty() {
        return None;
    }

    let bar = line.find('|');
    let header = bar.map(|b| line[..b].trim()).unwrap_or(line.trim());
    let raw_gloss = bar.map(|b| line[b + 1..].trim()).unwrap_or("");

    // Header tokens: synset_offset lex_filenum ss_type w_cnt word lex_id [word lex_id]... p_cnt [ptr ...]
    let t: Vec<&str> = header.split_whitespace().collect();
    if t.len() < 4 {
        return None;
    }
    let w_cnt = u32::from_str_radix(t[3], 16).ok()?;

    let mut idx = 4usize; // after synset_offset, lex_filenum, ss_type, w_cnt
    let mut synonyms = Vec::new();
    let mut i = 0u32;
    while i < w_cnt && idx + 1 < t.len() {
        synonyms.push(t[idx].replace('_', " "));
        // skip lex_id at idx+1
        idx += 2;
        i += 1;
    }

    let p_cnt: usize = if idx < t.len() { t[idx].parse().unwrap_or(0) } else { 0 };
    idx += 1;

    let mut antonyms = Vec::new();
    let mut hypernyms = Vec::new();
    let mut hyponyms = Vec::new();

    let mut p = 0usize;
    while p < p_cnt && idx + 3 < t.len() {
        let sym = t[idx];
        let Ok(target_off) = t[idx + 1].parse::<u64>() else {
            idx += 4;
            p += 1;
            continue;
        };
        let target_pos_char = t[idx + 2];
        let target_pos = match target_pos_char {
            "n" => Pos::Noun,
            "v" => Pos::Verb,
            "a" | "s" => Pos::Adjective,
            "r" => Pos::Adverb,
            _ => pos,
        };

        if let Some(target_word) = read_first_word(dict_dir, target_pos, target_off) {
            match sym {
                "!" => antonyms.push(target_word),
                "@" | "@i" => hypernyms.push(target_word),
                "~" | "~i" => hyponyms.push(target_word),
                "&" => synonyms.push(target_word), // adjective "similar to"
                _ => {}
            }
        }

        idx += 4;
        p += 1;
    }

    // Examples are inside the gloss after ';' splits.
    let mut examples = Vec::new();
    let definition;
    if let Some(first_semi) = raw_gloss.find(';') {
        definition = raw_gloss[..first_semi].trim().to_string();
        for part in raw_gloss[first_semi + 1..].split(';') {
            let s = part.trim().trim_matches('"');
            if !s.is_empty() {
                examples.push(s.to_string());
            }
        }
    } else {
        definition = raw_gloss.to_string();
    }

    Some(Sense { pos, definition, examples, synonyms: dedup(synonyms), antonyms: dedup(antonyms), hypernyms: dedup(hypernyms), hyponyms: dedup(hyponyms) })
}

/// Dedup, preserving first-occurrence order, case-insensitively - direct
/// port of `Dedup`.
fn dedup(source: Vec<String>) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for s in source {
        if s.trim().is_empty() {
            continue;
        }
        if seen.insert(s.to_lowercase()) {
            out.push(s);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unavailable_when_dict_dir_has_no_index_noun() {
        let dir = std::env::temp_dir().join(format!("scanmaster_wordnet_test_missing_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let lookup = WordNetLookup::new(&dir);
        assert!(!lookup.available());
        assert!(lookup.lookup("car").is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Builds a tiny, real, byte-accurate WordNet-format fixture (not a
    /// mock object) - one noun synset for "car" (synonym "auto", one
    /// hyponym pointer to "sedan") and one for "sedan" - to exercise the
    /// real index-parsing + byte-offset-seek + pointer-resolution logic
    /// end to end, matching this project's "verify against real file
    /// formats" discipline without needing the multi-hundred-MB real
    /// WordNet database checked into the repo.
    fn build_fixture(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("scanmaster_wordnet_test_fixture_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        // data.noun: two synsets. The "car" synset's hyponym pointer must
        // reference "sedan"'s REAL byte offset in the file - since the
        // pointer's offset field is always written zero-padded to 8 digits
        // (fixed width), a placeholder of the same width doesn't change
        // `car_line`'s length, so measuring the placeholder version's
        // length gives the exact real offset in one pass (not guessed,
        // not circular).
        // Header format: offset lex_filenum ss_type w_cnt (word lex_id)...
        // p_cnt (ptr_sym offset pos source)... | gloss
        let sedan_line = "00000060 03 n 01 sedan 0 000 | a car with four doors\n";
        let car_line_with_placeholder = "00000000 03 n 02 car 0 auto 0 001 ~ 00000000 n 0000 | a motor vehicle with four wheels; \"he needs a car to get to work\"\n";
        let sedan_off = car_line_with_placeholder.len();
        let car_line = car_line_with_placeholder.replacen("~ 00000000 n", &format!("~ {sedan_off:08} n"), 1);
        assert_eq!(car_line.len(), car_line_with_placeholder.len(), "placeholder substitution must not change line length");
        std::fs::write(dir.join("data.noun"), format!("{car_line}{sedan_line}")).unwrap();

        // index.noun: "car" -> offset 0 (into data.noun); "sedan" -> real offset of its own line.
        let sedan_index_off = car_line.len();
        std::fs::write(dir.join("index.noun"), format!("car n 1 1 ~ 1 0 00000000\nsedan n 1 0 1 0 {sedan_index_off:08}\n")).unwrap();

        dir
    }

    #[test]
    fn lookup_finds_a_real_synset_with_synonyms_and_gloss() {
        let dir = build_fixture("synset");
        let lookup = WordNetLookup::new(&dir);
        assert!(lookup.available());

        let entry = lookup.lookup("car").expect("car should resolve");
        assert_eq!(entry.word, "car");
        assert_eq!(entry.senses.len(), 1);
        let sense = &entry.senses[0];
        assert_eq!(sense.pos, Pos::Noun);
        assert!(sense.definition.starts_with("a motor vehicle"));
        assert!(sense.synonyms.contains(&"auto".to_string()));
        assert_eq!(sense.hyponyms, vec!["sedan".to_string()]);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn lookup_extracts_a_real_example_sentence_from_the_gloss() {
        let dir = build_fixture("examples");
        let lookup = WordNetLookup::new(&dir);
        let entry = lookup.lookup("car").unwrap();
        assert_eq!(entry.senses[0].definition, "a motor vehicle with four wheels");
        assert_eq!(entry.senses[0].examples, vec!["he needs a car to get to work".to_string()]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn lookup_is_case_insensitive_and_returns_none_for_unknown_words() {
        let dir = build_fixture("case_insensitive");
        let lookup = WordNetLookup::new(&dir);
        assert!(lookup.lookup("CAR").is_some());
        assert!(lookup.lookup("zzz_not_a_real_word").is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn lookup_resolves_a_second_lemma_from_the_same_fixture() {
        let dir = build_fixture("second_lemma");
        let lookup = WordNetLookup::new(&dir);
        let entry = lookup.lookup("sedan").expect("sedan should resolve");
        assert_eq!(entry.senses[0].definition, "a car with four doors");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
