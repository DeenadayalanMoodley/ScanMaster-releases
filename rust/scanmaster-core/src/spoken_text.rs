//! Writing text the way it is said, for speech engines that get plain text and guess at numbers and addresses
//! (LFM3 Audio): web and email addresses are read symbol by symbol as a screen reader says them, and numbers,
//! dates, times and money are written out as words in the languages ScanMaster can do that for.

use crate::kokoro::language::Lang;
use regex::{Captures, Regex};
use std::sync::OnceLock;

/// The words for `.`, `/`, `@` and `-` in a language (by the start of its code, `en_US` or `fr`).
fn symbol_words(code: &str) -> Option<[&'static str; 4]> {
    Some(match code.split(['_', '-']).next().unwrap_or("") {
        "en" => ["dot", "slash", "at", "dash"],
        "es" => ["punto", "barra", "arroba", "guion"],
        "fr" => ["point", "barre oblique", "arobase", "tiret"],
        "de" => ["Punkt", "Schrägstrich", "at", "Bindestrich"],
        "it" => ["punto", "barra", "chiocciola", "trattino"],
        "pt" => ["ponto", "barra", "arroba", "traço"],
        "nl" => ["punt", "slash", "apenstaartje", "streepje"],
        _ => return None,
    })
}

fn addresses() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    // A web address (with a scheme or www.), an email address, or a bare site name with a common ending.
    RE.get_or_init(|| {
        Regex::new(r"(?i)\b(?:(?:https?|ftp)://[^\s<>\x22']+|www\.[^\s<>\x22']+|[\w.+-]+@[\w-]+(?:\.[\w-]+)+|(?:[a-z0-9-]+\.)+(?:com|org|net|edu|gov|info|io|co\.[a-z]{2}|ac\.[a-z]{2}|org\.[a-z]{2})\b(?:/[^\s<>\x22']*)?)").expect("a valid pattern")
    })
}

/// Letters said one at a time: `www` as "w w w".
fn spelled(word: &str) -> String {
    word.chars().map(String::from).collect::<Vec<_>>().join(" ")
}

/// One address as it is said.
fn say_address(address: &str, words: [&str; 4], english: bool) -> String {
    let [dot, slash, at, dash] = words;
    let mut out: Vec<String> = Vec::new();
    let mut word = String::new();
    let flush = |word: &mut String, out: &mut Vec<String>| {
        if word.is_empty() {
            return;
        }
        let lower = word.to_lowercase();
        // Abbreviations nobody says as a word.
        if matches!(lower.as_str(), "www" | "http" | "https" | "ftp" | "za" | "uk" | "au" | "nz" | "io") {
            out.push(spelled(&lower));
        } else {
            out.push(word.clone());
        }
        word.clear();
    };
    for c in address.chars() {
        let symbol = match c {
            '.' => Some(dot),
            '/' => Some(slash),
            '@' => Some(at),
            '-' => Some(dash),
            ':' => Some(if english { "colon" } else { "" }),
            '_' => Some(if english { "underscore" } else { "" }),
            '?' => Some(if english { "question mark" } else { "" }),
            '=' => Some(if english { "equals" } else { "" }),
            '&' => Some(if english { "and" } else { "" }),
            '#' => Some(if english { "hash" } else { "" }),
            '~' => Some(if english { "tilde" } else { "" }),
            _ => None,
        };
        match symbol {
            Some(s) => {
                flush(&mut word, &mut out);
                if !s.is_empty() {
                    out.push(s.to_string());
                }
            }
            None => word.push(c),
        }
    }
    flush(&mut word, &mut out);
    out.join(" ")
}

/// `text` with its web and email addresses written as they are said, in the language `code`.
pub fn speak_addresses(text: &str, code: &str) -> String {
    let Some(words) = symbol_words(code) else { return text.to_string() };
    let english = code.starts_with("en");
    addresses()
        .replace_all(text, |c: &Captures| {
            let whole = &c[0];
            // Punctuation that ends the sentence is not part of the address.
            let address = whole.trim_end_matches(['.', ',', ';', ':', '!', '?', ')', ']', '}']);
            format!("{}{}", say_address(address, words, english), &whole[address.len()..])
        })
        .into_owned()
}

/// South African rand (`R1,250.50`), which the English number rules do not know.
fn speak_rand(text: &str) -> String {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r"\bR ?(\d{1,3}(?:[ ,]\d{3})+|\d{1,15})(?:\.(\d{2}))?\b").expect("a valid pattern"));
    re.replace_all(text, |c: &Captures| {
        let whole: i64 = c[1].chars().filter(char::is_ascii_digit).collect::<String>().parse().unwrap_or(0);
        let mut said = format!("{} rand", crate::kokoro::number_words::cardinal(whole));
        if let Some(cents) = c.get(2).and_then(|m| m.as_str().parse::<i64>().ok()).filter(|&n| n > 0) {
            said.push_str(&format!(" and {} cents", crate::kokoro::number_words::cardinal(cents)));
        }
        said
    })
    .into_owned()
}

/// `text` as it is said in the language `code` (`en_US`, `fr`, ...): addresses, then numbers, dates, times and
/// money in English, and numeric dates in Spanish, French, Italian and Portuguese.
pub fn spoken_form(text: &str, code: &str) -> String {
    let mut said = speak_addresses(text, code);
    if code.starts_with("en") {
        said = speak_rand(&said);
    }
    let lang = match code {
        "en_GB" | "en-GB" => Some(Lang::EnGb),
        c if c.starts_with("en") => Some(Lang::EnUs),
        c if c.starts_with("es") => Some(Lang::Es),
        c if c.starts_with("fr") => Some(Lang::Fr),
        c if c.starts_with("it") => Some(Lang::It),
        c if c.starts_with("pt") => Some(Lang::PtBr),
        _ => None,
    };
    match lang {
        Some(l) => crate::kokoro::normalize::normalize(&said, l),
        None => said,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn web_and_email_addresses_are_said_symbol_by_symbol() {
        assert_eq!(
            speak_addresses("Visit https://www.example.com/path today.", "en_US"),
            "Visit h t t p s colon slash slash w w w dot example dot com slash path today."
        );
        assert_eq!(speak_addresses("Write to john.doe@example.co.za.", "en_GB"), "Write to john dot doe at example dot co dot z a.");
        assert_eq!(speak_addresses("See my-site.org/a_b?x=1", "en_US"), "See my dash site dot org slash a underscore b question mark x equals 1");
        assert_eq!(speak_addresses("Voir www.exemple.com", "fr"), "Voir w w w point exemple point com");
        // Not addresses: sentences and numbers stay as they are.
        for plain in ["It is 3.5 km. Then we stop.", "e.g. this and i.e. that", "Mr. Smith arrived."] {
            assert_eq!(speak_addresses(plain, "en_US"), plain);
        }
        assert_eq!(speak_addresses("www.example.com", "ar"), "www.example.com");
    }

    #[test]
    fn numbers_dates_and_money_become_words_in_english() {
        let said = spoken_form("The total was $1,250 on 12 March 2024, at 14:35. We had 42 guests.", "en_GB");
        assert!(!said.chars().any(|c| c.is_ascii_digit()), "{said}");
        assert!(said.contains("forty") && said.contains("dollars"), "{said}");
        assert_eq!(spoken_form("It cost R1,234.50 or R5.", "en_GB"), "It cost one thousand two hundred thirty four rand and fifty cents or five rand.");
    }
}

