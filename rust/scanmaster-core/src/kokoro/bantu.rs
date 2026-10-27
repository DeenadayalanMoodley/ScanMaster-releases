//! isiZulu, isiXhosa and Setswana for Kokoro: Voice Creator's pronunciation
//! rules (NWU rules, CC BY 3.0, with the number, date, time and money
//! reading that comes with them) turn the text into phonemes, which are then
//! put into the sounds Kokoro knows.
//!
//! Kokoro was not trained on these languages and has no click consonants, so
//! this is an approximation: clicks, ejectives and the lateral fricatives are
//! replaced by the closest sound sequences the model has, and the words get
//! the stress these languages have (on the second-to-last syllable), which
//! the rules themselves do not mark.

use super::language::Lang;
use crate::voicecreator_frontend::VoiceCreatorFrontend;
use serde_json::{json, Value};
use unicode_normalization::UnicodeNormalization;

pub struct BantuPhonemizer {
    frontend: VoiceCreatorFrontend,
}

impl BantuPhonemizer {
    pub fn new(lang: Lang) -> Result<Self, String> {
        let (engine, code, rules, text, has_post_rules) = match lang {
            Lang::Zu => ("isizulu-nwu-v4", "zu", include_str!("../../data/voicecreator/isizulu.json"), include_str!("../../data/voicecreator/isizulu-text-large.json"), false),
            Lang::Xh => ("isixhosa-nwu-v3", "xh", include_str!("../../data/voicecreator/isixhosa.json"), include_str!("../../data/voicecreator/isixhosa-text-large.json"), true),
            Lang::Tn => ("setswana-nwu-v1", "tn", include_str!("../../data/voicecreator/setswana.json"), include_str!("../../data/voicecreator/setswana-text.json"), false),
            other => return Err(format!("{} is not a language of this kind.", other.display_name())),
        };
        let rules: Value = serde_json::from_str(rules).map_err(|e| e.to_string())?;
        let text: Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
        let mut definition = json!({ "engine": engine, "Language": code, "entries": [], "rules": rules["Rules"], "normalization": text, "overrides": [] });
        if has_post_rules {
            definition["postRules"] = rules["PostRules"].clone();
        }
        Ok(Self { frontend: VoiceCreatorFrontend::parse(&definition.to_string())? })
    }

    /// Kokoro's phonemes for `text`. A word the rules cannot read (a foreign
    /// word, an acronym) is left out rather than stopping the whole text.
    pub fn phonemize(&self, text: &str) -> String {
        let text = prepare(text);
        let raw = match self.frontend.phonemize(&text) {
            Ok(parts) => parts.concat(),
            Err(_) => self.word_by_word(&text),
        };
        stress_words(&tidy_punctuation(&to_kokoro(&raw)))
    }

    fn word_by_word(&self, text: &str) -> String {
        let mut parts: Vec<String> = Vec::new();
        for token in text.split_whitespace() {
            if let Ok(p) = self.frontend.phonemize(token) {
                parts.push(p.concat());
                continue;
            }
            // An accented foreign word is read without its accents.
            let plain: String = token.nfd().filter(|c| !('\u{300}'..='\u{36f}').contains(c)).collect();
            if plain != token {
                if let Ok(p) = self.frontend.phonemize(&plain) {
                    parts.push(p.concat());
                    continue;
                }
            }
            // An acronym is read letter by letter.
            if let Some(spelled) = spell_acronym(token.trim_end_matches(['.', ',', '?', '!', ';', ':'])) {
                if let Ok(p) = self.frontend.phonemize(&spelled) {
                    parts.push(p.concat());
                    if let Some(last) = token.chars().last().filter(|c| matches!(c, '.' | ',' | '?' | '!' | ';' | ':')) {
                        parts.push(last.to_string());
                    }
                    continue;
                }
            }
            // Keep the punctuation that ends the unreadable word.
            if let Some(last) = token.chars().last().filter(|c| matches!(c, '.' | ',' | '?' | '!' | ';' | ':')) {
                parts.push(last.to_string());
            }
        }
        parts.join(" ")
    }
}

/// Hyphens inside a word join its parts (ku-Okthoba -> kuOkthoba); a hyphen between a word and a
/// number separates them (engu-12 -> engu 12).
fn prepare(text: &str) -> String {
    use std::sync::OnceLock;
    static JOIN: OnceLock<regex::Regex> = OnceLock::new();
    static SPLIT: OnceLock<regex::Regex> = OnceLock::new();
    let join = JOIN.get_or_init(|| regex::Regex::new(r"(\p{L})[-\u{2010}\u{2013}](\p{L})").unwrap());
    let split = SPLIT.get_or_init(|| regex::Regex::new(r"(\p{L})[-\u{2010}\u{2013}](\d)|(\d)[-\u{2010}\u{2013}](\p{L})").unwrap());
    let mut t = text.to_string();
    loop {
        let next = join.replace_all(&t, "$1$2").into_owned();
        if next == t {
            break;
        }
        t = next;
    }
    split
        .replace_all(&t, |c: &regex::Captures| {
            if let Some(letter) = c.get(1) {
                format!("{} {}", letter.as_str(), &c[2])
            } else {
                format!("{} {}", &c[3], &c[4])
            }
        })
        .into_owned()
}

/// Letter names in Zulu spelling for an acronym such as USA, or `None` when `word` is not one.
fn spell_acronym(word: &str) -> Option<String> {
    const NAMES: [&str; 26] = [
        "ey", "bi", "si", "di", "i", "efu", "ji", "ayichi", "ayi", "jeyi", "keyi", "elu", "emu", "enu", "owu", "pi", "kiyu", "ari", "esi",
        "ti", "yu", "vi", "dabhuliyu", "ekisi", "wayi", "zedi",
    ];
    if word.len() < 2 || word.len() > 6 || !word.bytes().all(|b| b.is_ascii_uppercase()) {
        return None;
    }
    Some(word.bytes().map(|b| NAMES[(b - b'A') as usize]).collect::<Vec<_>>().join(" "))
}

/// The voice's phonemes in the sounds Kokoro has.
fn to_kokoro(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len() + 8);
    for c in raw.nfd() {
        match c {
            'ǀ' => out.push_str("ʦ"),
            'ǁ' => out.push_str("kl"),
            'ǃ' => out.push_str("kʔ"),
            'ɓ' => out.push('b'),
            'ɮ' => out.push_str("ðl"),
            'ɬ' => out.push_str("ʃl"),
            'ɦ' => out.push('h'),
            // Ejective mark and the tie bar joining the halves of an affricate.
            'ʼ' | '\u{361}' | '\u{35c}' => {}
            other => out.push(other),
        }
    }
    out
}

/// "word , word ?" -> "word, word?"
fn tidy_punctuation(ps: &str) -> String {
    let mut out = String::with_capacity(ps.len());
    for c in ps.chars() {
        if matches!(c, '.' | ',' | '?' | '!' | ';' | ':') {
            while out.ends_with(' ') {
                out.pop();
            }
        }
        out.push(c);
    }
    out
}

fn is_vowel(c: char) -> bool {
    matches!(c, 'a' | 'ɛ' | 'i' | 'ɔ' | 'u' | 'ɪ' | 'ʊ' | 'e' | 'o')
}

/// Marks the second-to-last syllable of every word with Kokoro's stress mark.
fn stress_words(ps: &str) -> String {
    ps.split(' ').map(stress_word).collect::<Vec<_>>().join(" ")
}

fn stress_word(word: &str) -> String {
    let chars: Vec<char> = word.chars().collect();
    let nuclei: Vec<usize> = chars.iter().enumerate().filter(|(_, c)| is_vowel(**c)).map(|(i, _)| i).collect();
    // One syllable stays as it is; a word of two or more is stressed on the next to last.
    if nuclei.len() < 2 {
        return word.to_string();
    }
    let nucleus = nuclei[nuclei.len() - 2];
    // The syllable starts at the consonants after the previous vowel.
    let mut start = nucleus;
    while start > 0 && !is_vowel(chars[start - 1]) && chars[start - 1] != 'ˈ' {
        start -= 1;
    }
    // A syllabic nasal or other consonant before the first vowel stays in the word's first syllable.
    let mut out: String = chars[..start].iter().collect();
    out.push('ˈ');
    out.extend(&chars[start..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zulu_greetings_and_clicks_are_approximated_with_the_next_to_last_syllable_stressed() {
        let zu = BantuPhonemizer::new(Lang::Zu).unwrap();
        assert_eq!(zu.phonemize("Sawubona."), "sawuˈbɔna.");
        assert_eq!(zu.phonemize("Ngiyabonga!"), "ŋɡijabˈɔŋɡa!".replace("bˈɔ", "ˈbɔ"));
        // c (dental), q (pop) and x (lateral) become sounds Kokoro has.
        let clicks = zu.phonemize("c q x");
        assert_eq!(clicks, "ʦ kʔ kl");
    }

    #[test]
    fn numbers_and_dates_are_read_in_the_language() {
        let zu = BantuPhonemizer::new(Lang::Zu).unwrap();
        assert!(zu.phonemize("12").contains("ʃumi"), "{}", zu.phonemize("12"));
        let xh = BantuPhonemizer::new(Lang::Xh).unwrap();
        assert!(!xh.phonemize("27/10/2026").is_empty());
    }

    #[test]
    fn setswana_reads_its_own_letters() {
        let tn = BantuPhonemizer::new(Lang::Tn).unwrap();
        let out = tn.phonemize("Dumela, rra.");
        assert_eq!(out, "duˈmɪla, rra.");
    }

    #[test]
    fn a_word_the_rules_cannot_read_is_left_out_not_fatal() {
        let zu = BantuPhonemizer::new(Lang::Zu).unwrap();
        let out = zu.phonemize("Sawubona café, unjani?");
        assert!(out.contains("sawu") && out.contains("ˈ") && out.ends_with('?'), "{out}");
    }

    #[test]
    fn hyphens_acronyms_and_accents_no_longer_cost_the_word() {
        let zu = BantuPhonemizer::new(Lang::Zu).unwrap();
        let out = zu.phonemize("ku-Okthoba, engu-12, café, USA.");
        assert!(out.contains("kuɔ"), "{out}");
        assert!(out.contains("ʃumi"), "twelve is read: {out}");
        assert!(out.matches(' ').count() >= 5, "every word is there: {out}");
        assert_eq!(prepare("ku-Okthoba engu-12 27-Okthoba"), "kuOkthoba engu 12 27 Okthoba");
    }

    #[test]
    fn stress_goes_before_the_syllable_it_belongs_to() {
        assert_eq!(stress_word("umuntu"), "uˈmuntu");
        assert_eq!(stress_word("ba"), "ba");
        assert_eq!(stress_word("sawubona"), "sawuˈbona");
    }
}
