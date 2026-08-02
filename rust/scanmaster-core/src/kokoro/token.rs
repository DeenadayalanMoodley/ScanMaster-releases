//! Direct port of `KokoroToken.cs` - misaki/en.py's MutableToken +
//! subtokenize regex. Uses `fancy-regex` (not the `regex` crate already
//! used elsewhere in this crate) because `SUBTOKEN_REGEX` genuinely needs
//! lookahead (`\p{Lu}(?=\p{Lu}\p{Ll})` etc.) - confirmed by trying it
//! against the plain `regex` crate first and hitting a real, documented
//! "look-around is not supported" parse error (that crate is deliberately
//! backtracking-free/linear-time and does not support it at all), not
//! guessed in advance.

use fancy_regex::Regex;
use std::sync::OnceLock;

#[derive(Debug, Clone)]
pub struct KokoroToken {
    pub text: String,
    pub tag: String,
    pub whitespace: String,
    pub is_head: bool,
    pub alias: Option<String>,
    pub phonemes: Option<String>,
    pub stress: Option<f64>,
    pub currency: Option<String>,
    pub num_flags: String,
    pub prespace: bool,
    pub rating: Option<i32>,
}

impl KokoroToken {
    pub fn new(text: impl Into<String>, tag: impl Into<String>, whitespace: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            tag: tag.into(),
            whitespace: whitespace.into(),
            is_head: true,
            alias: None,
            phonemes: None,
            stress: None,
            currency: None,
            num_flags: String::new(),
            prespace: false,
            rating: None,
        }
    }

    fn is_diphthong(c: char) -> bool {
        matches!(c, 'A' | 'I' | 'O' | 'Q' | 'W' | 'Y' | 'ʤ' | 'ʧ')
    }

    pub fn stress_weight(&self) -> i32 {
        match &self.phonemes {
            None => 0,
            Some(ps) => ps.chars().map(|c| if Self::is_diphthong(c) { 2 } else { 1 }).sum(),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct KokoroTokenContext {
    pub future_vowel: Option<bool>,
}

fn subtoken_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            "^['‘’]+|\\p{Lu}(?=\\p{Lu}\\p{Ll})|(?:^-)?(?:\\d?[,.]?\\d)+|[-_]+|\
             ['‘’]{2,}|\\p{L}*?(?:['‘’]\\p{L})*?\\p{Ll}(?=\\p{Lu})|\
             \\p{L}+(?:['‘’]\\p{L})*|[^-_\\p{L}'‘’\\d]|['‘’]+$",
        )
        .expect("SUBTOKEN_REGEX failed to compile")
    })
}

pub fn subtokenize(word: &str) -> Vec<String> {
    subtoken_regex()
        .find_iter(word)
        .filter_map(|m| m.ok())
        .map(|m| m.as_str().to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subtokenize_splits_camel_case_boundary() {
        assert_eq!(subtokenize("McDonald's"), vec!["Mc", "Donald's"]);
    }

    #[test]
    fn subtokenize_splits_punctuation_and_digits() {
        assert_eq!(subtokenize("Hello,World-2day!"), vec!["Hello", ",", "World", "-", "2", "day", "!"]);
    }

    #[test]
    fn stress_weight_counts_diphthongs_double() {
        let mut t = KokoroToken::new("x", "NN", "");
        t.phonemes = Some("AI".to_string());
        assert_eq!(t.stress_weight(), 4);
        t.phonemes = Some("ab".to_string());
        assert_eq!(t.stress_weight(), 2);
    }
}
