//! Turns espeak-ng's phonemes into the ones Kokoro was trained on - a port of
//! misaki's `espeak.py` (`EspeakFallback` for English words the dictionary
//! lacks, `EspeakG2P` for Spanish, French, Hindi, Italian and Brazilian
//! Portuguese). Pure text work: the espeak-ng call itself sits behind the
//! [`Espeak`] trait so this half is testable without the library.
//!
//! espeak-ng is asked for IPA with `^` between the two halves of a diphthong
//! or affricate (`a^ɪ`, `t^ʃ`); the tables below turn those into Kokoro's
//! single-letter phonemes (`I`, `ʧ`).

use super::g2p::WordFallback;
use super::language::Lang;
use std::sync::Arc;

/// What the phonemiser needs from espeak-ng.
pub trait Espeak: Send + Sync {
    /// IPA for `text` in the espeak-ng voice `voice`, with `^` ties, stress
    /// marks and spaces between words; no punctuation is kept.
    fn phonemes(&self, voice: &str, text: &str) -> Result<String, String>;
}

/// Misaki's English table: longest key first so that `ʔˌn̩` wins over `ʔn̩`.
fn english_table() -> Vec<(&'static str, &'static str)> {
    let mut table: Vec<(&'static str, &'static str)> = vec![
        ("ʔˌn\u{329}", "ʔn"),
        ("ʔn\u{329}", "ʔn"),
        ("a^ɪ", "I"),
        ("a^ʊ", "W"),
        ("d^ʒ", "ʤ"),
        ("e^ɪ", "A"),
        ("e", "A"),
        ("t^ʃ", "ʧ"),
        ("ɔ^ɪ", "Y"),
        ("ə^l", "ᵊl"),
        ("ʲo", "jo"),
        ("ʲə", "jə"),
        ("ʲ", ""),
        ("ɚ", "əɹ"),
        ("r", "ɹ"),
        ("x", "k"),
        ("ç", "k"),
        ("ɐ", "ə"),
        ("ɬ", "l"),
        ("\u{303}", ""),
    ];
    table.sort_by_key(|(key, _)| std::cmp::Reverse(key.chars().count()));
    table
}

/// A syllabic mark (U+0329) on a letter becomes a schwa before it: `n̩` -> `ᵊn`.
fn syllabic_to_schwa(ps: &str) -> String {
    let chars: Vec<char> = ps.chars().collect();
    let mut out = String::with_capacity(ps.len());
    let mut i = 0;
    while i < chars.len() {
        if i + 1 < chars.len() && chars[i + 1] == '\u{329}' && !chars[i].is_whitespace() {
            out.push('ᵊ');
            out.push(chars[i]);
            i += 2;
        } else if chars[i] == '\u{329}' {
            i += 1;
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}

/// Kokoro's phonemes for one English word, from espeak-ng's raw IPA of it.
pub fn english_word(raw: &str, british: bool) -> String {
    let mut ps = raw.trim().to_string();
    // Before the table below turns every `e` into `A`.
    if british {
        ps = ps.replace("e^ə", "ɛː");
    }
    for (old, new) in english_table() {
        ps = ps.replace(old, new);
    }
    ps = syllabic_to_schwa(&ps);
    if british {
        ps = ps.replace("iə", "ɪə").replace("ə^ʊ", "Q");
    } else {
        ps = ps.replace("o^ʊ", "O").replace("ɜːɹ", "ɜɹ").replace("ɜː", "ɜɹ").replace("ɪə", "iə").replace('ː', "");
    }
    ps = ps.replace('o', "ɔ").replace('ɾ', "T").replace('ʔ', "t");
    ps.replace('^', "")
}

/// The fallback that says an English word the dictionary lacks with espeak-ng.
pub fn english_fallback(espeak: Arc<dyn Espeak>, british: bool) -> WordFallback {
    let voice = if british { Lang::EnGb } else { Lang::EnUs }.espeak_voice();
    Box::new(move |word: &str| {
        let raw = espeak.phonemes(voice, word).ok()?;
        let ps = english_word(&raw, british);
        (!ps.trim().is_empty()).then_some(ps)
    })
}

/// Misaki's table for the other languages (applied in this order).
const OTHER_TABLE: [(&str, &str); 9] = [
    ("a^ɪ", "I"),
    ("a^ʊ", "W"),
    ("d^z", "ʣ"),
    ("d^ʒ", "ʤ"),
    ("e^ɪ", "A"),
    ("o^ʊ", "O"),
    ("ə^ʊ", "Q"),
    ("s^s", "S"),
    ("t^s", "ʦ"),
];
const OTHER_TABLE_2: [(&str, &str); 2] = [("t^ʃ", "ʧ"), ("ɔ^ɪ", "Y")];

/// Kokoro's phonemes for a stretch of text in one of the espeak-ng languages
/// (no punctuation in it).
pub fn other_language_words(raw: &str) -> String {
    let mut ps = raw.trim().to_string();
    for (old, new) in OTHER_TABLE.iter().chain(OTHER_TABLE_2.iter()) {
        ps = ps.replace(old, new);
    }
    ps.replace('^', "").replace('-', "")
}

/// Punctuation that is kept in the phonemes (the model uses it for phrasing) and splits the text
/// into stretches espeak-ng is asked about one at a time.
fn is_kept_punctuation(c: char) -> bool {
    matches!(c, ';' | ':' | ',' | '.' | '!' | '?' | '—' | '…' | '"' | '“' | '”' | '(' | ')' | '«' | '»' | '¿' | '¡' | '।' | '–')
}

/// The phonemes for `text` in the espeak-ng language `lang` (not English with a dictionary:
/// Spanish, French, Hindi, Italian, Brazilian Portuguese).
pub fn other_language(espeak: &dyn Espeak, lang: Lang, text: &str) -> String {
    let mut out = String::new();
    let mut stretch = String::new();
    let mut pending_space = false;
    let flush = |stretch: &mut String, out: &mut String, pending_space: &mut bool| {
        let words = stretch.trim();
        if !words.is_empty() {
            if *pending_space && !out.is_empty() && !out.ends_with(' ') {
                out.push(' ');
            }
            // A stretch espeak-ng cannot say stays out rather than stopping the whole text.
            if let Ok(raw) = espeak.phonemes(lang.espeak_voice(), words) {
                out.push_str(&other_language_words(&raw));
            }
            *pending_space = false;
        }
        stretch.clear();
    };
    for c in text.chars() {
        if is_kept_punctuation(c) {
            flush(&mut stretch, &mut out, &mut pending_space);
            if pending_space && matches!(c, '¿' | '¡' | '(' | '«') && !out.is_empty() && !out.ends_with(' ') {
                out.push(' ');
            }
            out.push(match c {
                '।' => '.',
                '–' => '—',
                other => other,
            });
            pending_space = false;
        } else if c.is_whitespace() {
            if stretch.is_empty() {
                pending_space = true;
            } else {
                stretch.push(' ');
            }
        } else {
            stretch.push(c);
        }
    }
    flush(&mut stretch, &mut out, &mut pending_space);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fake;
    impl Espeak for Fake {
        fn phonemes(&self, voice: &str, text: &str) -> Result<String, String> {
            Ok(format!("<{voice}:{text}>"))
        }
    }

    #[test]
    fn english_diphthongs_and_affricates_become_single_letters() {
        assert_eq!(english_word("t^ʃˈe^ɪn", false), "ʧˈAn");
        assert_eq!(english_word("hˈa^ɪ", false), "hˈI");
        assert_eq!(english_word("ɹˈo^ʊd", false), "ɹˈOd");
    }

    #[test]
    fn american_english_drops_length_and_flaps_the_t() {
        assert_eq!(english_word("bˈɜːd", false), "bˈɜɹd");
        assert_eq!(english_word("wˈɔːɾɚ", false), "wˈɔTəɹ");
    }

    #[test]
    fn british_english_keeps_its_own_vowels() {
        assert_eq!(english_word("ˈe^əɹ", true), "ˈɛːɹ");
        assert_eq!(english_word("hˈə^ʊm", true), "hˈQm");
    }

    #[test]
    fn a_syllabic_consonant_gets_a_schwa() {
        assert_eq!(syllabic_to_schwa("bˈʌtn\u{329}"), "bˈʌtᵊn");
    }

    #[test]
    fn other_languages_keep_punctuation_and_map_ties() {
        let out = other_language(&Fake, Lang::Es, "Hola, ¿qué tal? Bien.");
        assert_eq!(out, "<es:Hola>, ¿<es:qué tal>? <es:Bien>.");
    }

    #[test]
    fn hindi_sentence_end_becomes_a_full_stop() {
        let out = other_language(&Fake, Lang::Hi, "नमस्ते। ठीक");
        assert_eq!(out, "<hi:नमस्ते>. <hi:ठीक>");
    }

    #[test]
    fn other_language_words_maps_ties_and_drops_hyphens() {
        assert_eq!(other_language_words("t^sˈa^ɪ-t^ʃ"), "ʦˈIʧ");
    }

    #[test]
    fn the_english_fallback_asks_espeak_for_the_british_or_american_voice() {
        struct Echo;
        impl Espeak for Echo {
            fn phonemes(&self, voice: &str, _: &str) -> Result<String, String> {
                Ok(if voice == "en-GB-x-rp" { "ɡˈe^ə" } else { "ɡˈɛɹ" }.to_string())
            }
        }
        let us = english_fallback(Arc::new(Echo), false);
        let gb = english_fallback(Arc::new(Echo), true);
        assert_eq!(us("x").as_deref(), Some("ɡˈɛɹ"));
        assert_eq!(gb("x").as_deref(), Some("ɡˈɛː"));
    }
}
