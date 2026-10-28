//! The pronunciation dictionary: words the voice says wrongly, and what to say instead.
//!
//! Entries live in a scope: everywhere (`global`), one speech engine (`engine:kokoro`), or one voice
//! of an engine (`voice:kokoro|af_bella`). For a voice, the entries of all three scopes apply, and when
//! the same word is in more than one the narrower scope wins (voice over engine over global).
//!
//! An entry is applied to the text before it goes to the engine, so it works the same for every
//! engine: whole words only, ignoring case, longest entries first.

use std::collections::HashMap;
use std::ops::Range;

/// The scope of entries that apply everywhere.
pub const GLOBAL: &str = "global";

/// The scope of entries for one speech engine (`sapi5`, `winrt`, `piper`, `kokoro`, `supertonic`,
/// `cloud:<id>`).
pub fn engine_scope(engine: &str) -> String {
    format!("engine:{}", normal_engine(engine))
}

/// The scope of entries for one voice of an engine.
pub fn voice_scope(engine: &str, voice_id: &str) -> String {
    format!("voice:{}|{}", normal_engine(engine), voice_id)
}

/// The engine name as scopes spell it: lower case, and SAPI 5 when none is named.
pub fn normal_engine(engine: &str) -> String {
    let engine = engine.trim().to_lowercase();
    if engine.is_empty() { "sapi5".to_string() } else { engine }
}

/// One entry: the scope it is in, the word, and what is said for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub scope: String,
    pub word: String,
    pub replacement: String,
}

/// A change made to the text: `original` (UTF-16 units of the text given) became `spoken` (UTF-16
/// units of the text returned).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edit {
    pub original: Range<usize>,
    pub spoken: Range<usize>,
}

/// Where a position in the spoken text is in the original text. A position inside a replacement is
/// the start of the word that was replaced.
pub fn original_position(edits: &[Edit], spoken_position: usize) -> usize {
    let mut shift: isize = 0;
    for edit in edits {
        if spoken_position < edit.spoken.start {
            break;
        }
        if spoken_position < edit.spoken.end.max(edit.spoken.start + 1) {
            return edit.original.start;
        }
        shift = edit.original.end as isize - edit.spoken.end as isize;
    }
    (spoken_position as isize + shift).max(0) as usize
}

struct Rule {
    word: Vec<char>,
    replacement: String,
}

/// The entries that apply to one voice, ready to use.
#[derive(Default)]
pub struct Rules {
    by_first: HashMap<char, Vec<Rule>>,
}

impl Rules {
    /// The rules for a voice: `entries` in the scopes that apply to `engine` and `voice_id` (any
    /// others are ignored), the narrower scope winning when a word is in several.
    pub fn for_voice(entries: &[Entry], engine: &str, voice_id: &str) -> Rules {
        let global = GLOBAL.to_string();
        let engine_s = engine_scope(engine);
        let voice_s = voice_scope(engine, voice_id);
        let mut chosen: HashMap<String, (u8, &Entry)> = HashMap::new();
        for entry in entries {
            let rank = if entry.scope == global {
                1
            } else if entry.scope.eq_ignore_ascii_case(&engine_s) {
                2
            } else if entry.scope == voice_s {
                3
            } else {
                continue;
            };
            let word = entry.word.trim().to_lowercase();
            if word.is_empty() {
                continue;
            }
            match chosen.get(&word) {
                Some((existing, _)) if *existing >= rank => {}
                _ => {
                    chosen.insert(word, (rank, entry));
                }
            }
        }
        let mut rules = Rules::default();
        for (word, (_, entry)) in chosen {
            let word: Vec<char> = word.chars().collect();
            rules.by_first.entry(word[0]).or_default().push(Rule { word, replacement: entry.replacement.clone() });
        }
        for list in rules.by_first.values_mut() {
            list.sort_by_key(|r| std::cmp::Reverse(r.word.len()));
        }
        rules
    }

    pub fn is_empty(&self) -> bool {
        self.by_first.is_empty()
    }

    /// `text` with the entries applied.
    pub fn apply(&self, text: &str) -> String {
        self.apply_mapped(text, false).0
    }

    /// `text` with the entries applied, leaving SAPI speech tags (`<rate speed="3">`) as they are.
    pub fn apply_tagged(&self, text: &str) -> (String, Vec<Edit>) {
        self.apply_mapped(text, true)
    }

    /// `apply`, also saying what was changed so a position in the spoken text can be found in the
    /// original (`original_position`). With `skip_tags`, SAPI speech tags are left alone.
    pub fn apply_mapped(&self, text: &str, skip_tags: bool) -> (String, Vec<Edit>) {
        if self.is_empty() {
            return (text.to_string(), Vec::new());
        }
        let chars: Vec<char> = text.chars().collect();
        let mut out = String::with_capacity(text.len() + 16);
        let mut edits = Vec::new();
        let (mut original_units, mut spoken_units) = (0usize, 0usize);
        let mut i = 0;
        while i < chars.len() {
            let c = chars[i];
            if skip_tags && c == '<' {
                if let Some(len) = tag_length(&chars[i..]) {
                    for &t in &chars[i..i + len] {
                        out.push(t);
                        original_units += t.len_utf16();
                        spoken_units += t.len_utf16();
                    }
                    i += len;
                    continue;
                }
            }
            if let Some((len, rule)) = self.match_at(&chars, i) {
                let original_len: usize = chars[i..i + len].iter().map(|c| c.len_utf16()).sum();
                // An entry such as "&" in "R&D" must not run its words into the neighbours.
                let mut replacement = String::new();
                if !is_word(rule.word[0]) && out.chars().last().is_some_and(is_word) && rule.replacement.chars().next().is_some_and(is_word) {
                    replacement.push(' ');
                }
                replacement.push_str(&rule.replacement);
                if !is_word(rule.word[rule.word.len() - 1]) && chars.get(i + len).is_some_and(|c| is_word(*c)) && rule.replacement.chars().last().is_some_and(is_word) {
                    replacement.push(' ');
                }
                let replacement_len: usize = replacement.chars().map(|c| c.len_utf16()).sum();
                out.push_str(&replacement);
                edits.push(Edit { original: original_units..original_units + original_len, spoken: spoken_units..spoken_units + replacement_len });
                original_units += original_len;
                spoken_units += replacement_len;
                i += len;
                continue;
            }
            out.push(c);
            original_units += c.len_utf16();
            spoken_units += c.len_utf16();
            i += 1;
        }
        (out, edits)
    }

    fn match_at(&self, chars: &[char], at: usize) -> Option<(usize, &Rule)> {
        let first = lower(chars[at]);
        let rules = self.by_first.get(&first)?;
        // A word starts after something that is not part of a word.
        if is_word(chars[at]) && at > 0 && is_word(chars[at - 1]) {
            return None;
        }
        'rules: for rule in rules {
            let end = at + rule.word.len();
            if end > chars.len() {
                continue;
            }
            for (k, &w) in rule.word.iter().enumerate() {
                if lower(chars[at + k]) != w {
                    continue 'rules;
                }
            }
            // ...and ends before something that is not part of a word.
            if is_word(chars[end - 1]) && chars.get(end).is_some_and(|c| is_word(*c)) {
                continue;
            }
            return Some((rule.word.len(), rule));
        }
        None
    }
}

fn lower(c: char) -> char {
    c.to_lowercase().next().unwrap_or(c)
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The length in characters of the SAPI-style tag at the start of `chars` (`<rate speed="3">`,
/// `</rate>`, `<silence msec="500"/>`), if it is one.
fn tag_length(chars: &[char]) -> Option<usize> {
    let second = *chars.get(1)?;
    if !(second.is_ascii_alphabetic() || second == '/') {
        return None;
    }
    let limit = chars.len().min(400);
    let close = chars[..limit].iter().position(|&c| c == '>')?;
    if chars[..close].contains(&'\n') {
        return None;
    }
    Some(close + 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(scope: &str, word: &str, replacement: &str) -> Entry {
        Entry { scope: scope.to_string(), word: word.to_string(), replacement: replacement.to_string() }
    }

    #[test]
    fn whole_words_are_replaced_ignoring_case() {
        let rules = Rules::for_voice(&[entry(GLOBAL, "SQL", "sequel")], "kokoro", "af_bella");
        assert_eq!(rules.apply("Use sql, SQL and Sql. Not SQLite or mySQL."), "Use sequel, sequel and sequel. Not SQLite or mySQL.");
    }

    #[test]
    fn longer_entries_win_and_phrases_work() {
        let rules = Rules::for_voice(&[entry(GLOBAL, "St", "Saint"), entry(GLOBAL, "St. Paul", "Saint Paul's"), entry(GLOBAL, "Dr", "Doctor")], "sapi5", "");
        assert_eq!(rules.apply("Dr Who met St. Paul at St Ives."), "Doctor Who met Saint Paul's at Saint Ives.");
    }

    #[test]
    fn the_narrower_scope_wins_and_other_scopes_are_ignored() {
        let entries = [
            entry(GLOBAL, "Nguyen", "win"),
            entry(&engine_scope("cloud:g1"), "Nguyen", "nwin"),
            entry(&voice_scope("cloud:g1", "en-US-Neural2-A"), "Nguyen", "nuwen"),
            entry(&engine_scope("kokoro"), "Nguyen", "kokoro only"),
            entry(&voice_scope("cloud:g1", "other"), "Nguyen", "other voice"),
        ];
        assert_eq!(Rules::for_voice(&entries, "cloud:g1", "en-US-Neural2-A").apply("Nguyen"), "nuwen");
        assert_eq!(Rules::for_voice(&entries, "cloud:g1", "en-US-Neural2-B").apply("Nguyen"), "nwin");
        assert_eq!(Rules::for_voice(&entries, "kokoro", "af_bella").apply("Nguyen"), "kokoro only");
        assert_eq!(Rules::for_voice(&entries, "piper", "x").apply("Nguyen"), "win");
        assert_eq!(Rules::for_voice(&entries, "SAPI5", "x").apply("Nguyen"), "win");
    }

    #[test]
    fn engine_names_match_whatever_their_case_and_sapi_is_the_default() {
        assert_eq!(engine_scope("SAPI5"), engine_scope(""));
        let rules = Rules::for_voice(&[entry("engine:SAPI5", "x", "ex")], "", "v");
        assert_eq!(rules.apply("x"), "ex");
    }

    #[test]
    fn speech_tags_are_left_alone_when_asked() {
        let rules = Rules::for_voice(&[entry(GLOBAL, "rate", "speed"), entry(GLOBAL, "a", "an")], "sapi5", "");
        let (out, _) = rules.apply_tagged("the <rate speed=\"3\">rate</rate> a < b");
        assert_eq!(out, "the <rate speed=\"3\">speed</rate> an < b");
        assert_eq!(rules.apply("the <rate speed=\"3\">rate</rate>"), "the <speed speed=\"3\">speed</speed>");
    }

    #[test]
    fn positions_in_the_spoken_text_are_found_in_the_original() {
        let rules = Rules::for_voice(&[entry(GLOBAL, "SQL", "sequel"), entry(GLOBAL, "now", "right now, today")], "sapi5", "");
        let original = "😀 Learn SQL now, café too";
        let (spoken, edits) = rules.apply_mapped(original, false);
        assert_eq!(spoken, "😀 Learn sequel right now, today, café too");
        let find = |s: &str, text: &str| text.encode_utf16().count() - text[text.find(s).unwrap()..].encode_utf16().count();
        assert_eq!(original_position(&edits, find("Learn", &spoken)), find("Learn", original));
        assert_eq!(original_position(&edits, find("sequel", &spoken)), find("SQL", original));
        assert_eq!(original_position(&edits, find("now", &spoken)), find("now", original));
        assert_eq!(original_position(&edits, find("too", &spoken)), find("too", original));
    }

    #[test]
    fn no_entries_leave_the_text_alone() {
        let rules = Rules::for_voice(&[], "kokoro", "x");
        assert!(rules.is_empty());
        assert_eq!(rules.apply("Same <b>text</b>."), "Same <b>text</b>.");
    }

    #[test]
    fn entries_that_are_not_letters_still_work() {
        let rules = Rules::for_voice(&[entry(GLOBAL, "&", "and"), entry(GLOBAL, "C++", "C plus plus")], "kokoro", "x");
        assert_eq!(rules.apply("R&D, Tom & Jerry, C++ rocks"), "R and D, Tom and Jerry, C plus plus rocks");
    }
}
