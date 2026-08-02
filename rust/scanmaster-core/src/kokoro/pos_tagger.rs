//! Approximate replacement for spaCy's statistical POS tagger - direct
//! port of `KokoroPosTagger.cs`. Rule-based, NOT a faithful port of
//! spaCy's own model (same honest limitation the C# original documents):
//! covers the tag distinctions `kokoro::lexicon` actually branches on well
//! enough for typical prose, but will misjudge heteronyms more often than
//! a real statistical tagger would.

use regex::Regex;
use std::collections::HashSet;
use std::sync::OnceLock;

fn determiners() -> &'static HashSet<&'static str> {
    static SET: OnceLock<HashSet<&'static str>> = OnceLock::new();
    SET.get_or_init(|| {
        ["a", "an", "the", "this", "that", "these", "those", "some", "any", "no", "every", "each"]
            .into_iter()
            .collect()
    })
}

fn prepositions() -> &'static HashSet<&'static str> {
    static SET: OnceLock<HashSet<&'static str>> = OnceLock::new();
    SET.get_or_init(|| {
        [
            "in", "on", "at", "by", "for", "with", "about", "against", "between", "into", "through", "during",
            "before", "after", "above", "below", "from", "up", "down", "of", "off", "over", "under", "vs", "vs.",
            "versus",
        ]
        .into_iter()
        .collect()
    })
}

fn pronouns() -> &'static HashSet<&'static str> {
    static SET: OnceLock<HashSet<&'static str>> = OnceLock::new();
    SET.get_or_init(|| ["i", "you", "he", "she", "it", "we", "they", "me", "him", "her", "us", "them"].into_iter().collect())
}

fn word_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^[A-Za-z](?:[A-Za-z'’]*[A-Za-z])?$").unwrap())
}

fn digit_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^-?\d[\d,\.]*$").unwrap())
}

/// Assigns a simplified Penn-Treebank-ish tag. `is_sentence_start`
/// suppresses the capitalization-implies-proper-noun heuristic for the
/// first word.
pub fn tag(word: &str, is_sentence_start: bool) -> String {
    if word.is_empty() {
        return String::new();
    }
    if word == "I" {
        return "PRP".to_string();
    }
    if word.chars().all(|c| c.is_ascii_digit()) || digit_re().is_match(word) {
        return "CD".to_string();
    }
    if !word_re().is_match(word) {
        return punct_tag(word);
    }

    let lower = word.to_lowercase();
    if lower == "to" {
        return "TO".to_string();
    }
    if determiners().contains(lower.as_str()) {
        return "DT".to_string();
    }
    if prepositions().contains(lower.as_str()) {
        return "IN".to_string();
    }
    if pronouns().contains(lower.as_str()) {
        return "PRP".to_string();
    }
    if lower.ends_with("ly") {
        return "RB".to_string();
    }
    if lower.ends_with("ing") || lower.ends_with("ed") {
        return "VBG".to_string();
    }

    let first_upper = word.chars().next().map(|c| c.is_uppercase()).unwrap_or(false);
    let upper = word.to_uppercase();
    let looks_proper = first_upper && !is_sentence_start && word != upper;
    if looks_proper {
        return "NNP".to_string();
    }
    if word == upper && word.chars().count() > 1 {
        return "NNP".to_string();
    }
    "NN".to_string()
}

fn punct_tag(token: &str) -> String {
    match token {
        "(" => "-LRB-",
        ")" => "-RRB-",
        "“" => "``",
        "”" | "’’" => "''",
        "\"" => "''",
        "," => ",",
        "." => ".",
        ":" | ";" | "!" | "?" => ":",
        "$" | "£" | "€" => "$",
        _ => ".",
    }
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags_pronouns_determiners_and_regular_words() {
        assert_eq!(tag("I", false), "PRP");
        assert_eq!(tag("the", false), "DT");
        assert_eq!(tag("with", false), "IN");
        assert_eq!(tag("quickly", false), "RB");
        assert_eq!(tag("running", false), "VBG");
        assert_eq!(tag("42", false), "CD");
    }

    #[test]
    fn tags_proper_nouns_only_when_not_sentence_start() {
        assert_eq!(tag("Paris", false), "NNP");
        assert_eq!(tag("Paris", true), "NN");
    }

    #[test]
    fn tags_punctuation() {
        assert_eq!(tag("(", false), "-LRB-");
        assert_eq!(tag(",", false), ",");
    }
}
