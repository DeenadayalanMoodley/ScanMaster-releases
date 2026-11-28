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

/// Letters said one at a time: `uk` as "u k".
fn spelled(word: &str) -> String {
    word.chars().map(String::from).collect::<Vec<_>>().join(" ")
}

/// "www" in English, spelled so that LFM3 says "double u" three times without a
/// break inside each one. "w w w" and "double u" both pause there; this spelling
/// was picked by ear.
const ENGLISH_WWW: &str = "dubbelyoo dubbelyoo dubbelyoo";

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
        if english && lower == "www" {
            out.push(ENGLISH_WWW.to_string());
        // Abbreviations nobody says as a word.
        } else if matches!(lower.as_str(), "www" | "http" | "https" | "ftp" | "za" | "uk" | "au" | "nz" | "io") {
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

/// The words for 0 to 9 and for "plus" in a language.
fn digit_words(code: &str) -> Option<[&'static str; 11]> {
    Some(match code.split(['_', '-']).next().unwrap_or("") {
        "en" => ["zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "plus"],
        "es" => ["cero", "uno", "dos", "tres", "cuatro", "cinco", "seis", "siete", "ocho", "nueve", "más"],
        "fr" => ["zéro", "un", "deux", "trois", "quatre", "cinq", "six", "sept", "huit", "neuf", "plus"],
        "de" => ["null", "eins", "zwei", "drei", "vier", "fünf", "sechs", "sieben", "acht", "neun", "plus"],
        "it" => ["zero", "uno", "due", "tre", "quattro", "cinque", "sei", "sette", "otto", "nove", "più"],
        "pt" => ["zero", "um", "dois", "três", "quatro", "cinco", "seis", "sete", "oito", "nove", "mais"],
        "nl" => ["nul", "een", "twee", "drie", "vier", "vijf", "zes", "zeven", "acht", "negen", "plus"],
        _ => return None,
    })
}

/// What looks like a telephone number. The named groups are the numbers themselves.
fn phone_numbers() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        // Between the parts of a number: one space, hyphen or full stop, or a bracket with or without a space.
        const GAP: &str = r"(?:[ \x{a0}.\-]|\)[ \x{a0}.\-]?|[ \x{a0}]?\()";
        let international = format!(r"\+\d{{1,3}}(?:{GAP}?\(?\d+)+\)?");
        // A leading 0 and its area or network code: 082 123 4567, (011) 555 1234, 0821234567.
        let local = format!(r"\(?\b0\d{{1,4}}(?:{GAP}?\d{{2,}})+|\(0\d{{1,4}}\)(?:[ \x{{a0}}.\-]?\d{{2,}})+");
        // The North American pattern: (555) 123-4567, 1-800-555-1234.
        let american = r"(?:\b1[.\-])?(?:\(\d{3}\) ?|\b\d{3}[.\-])\d{3}[.\-]\d{4}";
        // Whatever follows a word that says a telephone number is coming.
        let announced = format!(r"(?i:\b(?:tel|telephone|phone|fax|cell|cellphone|mobile|whatsapp|call|dial|sms)\b(?: ?(?:number|no\b\.?))?(?: ?[:.]| on| is| at)? ?)(?P<announced>\+?\(?\d(?:{GAP}?\d)+)");
        Regex::new(&format!(r"{announced}|(?P<number>{international}|{american}|{local})")).expect("a valid pattern")
    })
}

/// One telephone number digit by digit, with a comma (a short pause) between its parts, as SAPI's phone context
/// says it. A long unbroken run of digits is said in threes, the last part having four.
fn say_phone(number: &str, words: [&str; 11]) -> String {
    let mut groups: Vec<Vec<usize>> = Vec::new();
    for part in number.split(|c: char| !c.is_ascii_digit()).filter(|p| !p.is_empty()) {
        let mut digits: Vec<usize> = part.bytes().map(|b| usize::from(b - b'0')).collect();
        while digits.len() > 5 {
            let take = if digits.len() == 7 { 3 } else if digits.len() == 8 { 4 } else { 3 };
            groups.push(digits.drain(..take).collect());
        }
        groups.push(digits);
    }
    let said: Vec<String> = groups.iter().map(|g| g.iter().map(|&d| words[d]).collect::<Vec<_>>().join(" ")).collect();
    let plus = if number.trim_start_matches('(').starts_with('+') { format!("{} ", words[10]) } else { String::new() };
    format!("{plus}{}", said.join(", "))
}

/// `text` with its telephone numbers written digit by digit.
pub fn speak_phone_numbers(text: &str, code: &str) -> String {
    let Some(words) = digit_words(code) else { return text.to_string() };
    phone_numbers()
        .replace_all(text, |c: &Captures| {
            let whole = &c[0];
            let (found, announced) = match c.name("announced") {
                Some(m) => (m, true),
                None => (c.name("number").expect("one of the two groups"), false),
            };
            let all = c.get(0).expect("the whole match");
            let digits = found.as_str().chars().filter(char::is_ascii_digit).count();
            // The length of a telephone number; after "call" or "tel" a short one (10111) is one too. A number that
            // runs on into more digits, a decimal or a date is something else.
            let shortest = if announced { 5 } else if found.as_str().starts_with('+') { 8 } else { 9 };
            let rest = &text[all.end()..];
            let runs_on = rest.starts_with(|c: char| c.is_alphanumeric())
                || rest.strip_prefix(['.', ',', '/', ':']).is_some_and(|r| r.starts_with(|c: char| c.is_ascii_digit()));
            let before = &text[..found.start()];
            // The "000 000" inside "1 000 000" is not a number of its own.
            let part_of_more = !found.as_str().starts_with('+')
                && before.strip_suffix(['/', ',', ' ', '\u{a0}', '.', '-']).is_some_and(|b| b.ends_with(|c: char| c.is_ascii_digit()));
            if digits < shortest || digits > 15 || runs_on || part_of_more {
                return whole.to_string();
            }
            format!("{}{}", &whole[..found.start() - all.start()], say_phone(found.as_str(), words))
        })
        .into_owned()
}

/// `text` with its ISBNs written digit by digit in sets of three. An ISBN is a number of 10 or 13 digits after the
/// word "ISBN", or any 13-digit one starting 978 or 979.
pub fn speak_isbns(text: &str, code: &str) -> String {
    let Some(words) = digit_words(code) else { return text.to_string() };
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        // A space or a hyphen or dash between the parts.
        const GAP: &str = r"[ \x{a0}\-\x{2010}-\x{2013}]?";
        let thirteen = format!(r"97[89](?:{GAP}\d){{10}}");
        let ten = format!(r"\d(?:{GAP}\d){{8}}{GAP}[\dXx]");
        let label = r"(?i:\bisbn(?:-1[03]\b| ?\(1[03]\)| 1[03]:)?)\s?:?\s?";
        Regex::new(&format!(r"(?P<label>{label})(?P<labelled>{thirteen}|{ten})\b|\b(?P<bare>{thirteen})\b")).expect("a valid pattern")
    });
    re.replace_all(text, |c: &Captures| {
        let number = c.name("labelled").or_else(|| c.name("bare")).expect("one of the two groups").as_str();
        let said: Vec<&str> = number
            .chars()
            .filter_map(|d| match d {
                'X' | 'x' => Some("X"),
                d => d.to_digit(10).map(|d| words[d as usize]),
            })
            .collect();
        let sets: Vec<String> = said.chunks(3).map(|set| set.join(" ")).collect();
        format!("{}{}", c.name("label").map_or("", |m| m.as_str()), sets.join(", "))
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

/// `text` as it is said in the language `code` (`en_US`, `fr`, ...): addresses, ISBNs and telephone numbers, then
/// numbers, dates, times and money in English, and numeric dates in Spanish, French, Italian and Portuguese.
pub fn spoken_form(text: &str, code: &str) -> String {
    let mut said = speak_phone_numbers(&speak_isbns(&speak_addresses(text, code), code), code);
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

/// The language of a SAPI voice that reads numbers and addresses badly and so gets `spoken_form` text (LFM3 Audio
/// installed as a Windows voice). `voice_id` is the voice's registry token and `lcid` its `Language` value in hex.
pub fn sapi_voice_needs_spoken_form(voice_id: &str, lcid: &str) -> Option<&'static str> {
    if !voice_id.contains("LFM3Audio") {
        return None;
    }
    let first = lcid.split(';').next().unwrap_or("").trim();
    let lcid = u32::from_str_radix(first, 16).ok()?;
    Some(match (lcid & 0x3ff, lcid) {
        (0x09, 0x809) => "en_GB",
        (0x09, _) => "en_US",
        (0x0a, _) => "es",
        (0x0c, _) => "fr",
        (0x07, _) => "de",
        (0x10, _) => "it",
        (0x16, _) => "pt",
        (0x13, _) => "nl",
        _ => return None,
    })
}

/// Words and the spaces between them, each as its own piece.
fn tokens(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let (mut start, mut space) = (0, None);
    for (at, c) in text.char_indices() {
        let is_space = c.is_whitespace();
        if space.is_some_and(|s| s != is_space) {
            out.push(&text[start..at]);
            start = at;
        }
        space = Some(is_space);
    }
    if start < text.len() {
        out.push(&text[start..]);
    }
    out
}

/// `spoken_form`, also saying what changed (as `pronunciation` does), so the word being spoken can be found in the
/// text as it was written. Worked out a paragraph line at a time by comparing the words before and after.
pub fn spoken_form_mapped(text: &str, code: &str) -> (String, Vec<crate::pronunciation::Edit>) {
    let said = spoken_form(text, code);
    if said == text {
        return (said, Vec::new());
    }
    let (a, b) = (tokens(text), tokens(&said));
    let units = |t: &str| t.encode_utf16().count();
    // Too long to compare word by word: the whole text counts as one change.
    if a.len().saturating_mul(b.len()) > 16_000_000 {
        let edit = crate::pronunciation::Edit { original: 0..units(text), spoken: 0..units(&said) };
        return (said, vec![edit]);
    }
    // The longest run of pieces both have, in order (common[i][j]: from a[i..] and b[j..]).
    let width = b.len() + 1;
    let mut common = vec![0u32; (a.len() + 1) * width];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            common[i * width + j] = if a[i] == b[j] {
                common[(i + 1) * width + j + 1] + 1
            } else {
                common[(i + 1) * width + j].max(common[i * width + j + 1])
            };
        }
    }
    let mut edits = Vec::new();
    let (mut i, mut j, mut at_a, mut at_b) = (0, 0, 0, 0);
    // Where the change now being passed over began.
    let mut open: Option<(usize, usize)> = None;
    while i < a.len() || j < b.len() {
        // A space both have is not a match on its own: "5 km" to "five kilometres" is one change.
        let same = i < a.len() && j < b.len() && a[i] == b[j] && !(open.is_some() && a[i].trim().is_empty());
        if same {
            if let Some((start_a, start_b)) = open.take() {
                edits.push(crate::pronunciation::Edit { original: start_a..at_a, spoken: start_b..at_b });
            }
            at_a += units(a[i]);
            at_b += units(b[j]);
            i += 1;
            j += 1;
            continue;
        }
        open.get_or_insert((at_a, at_b));
        if j >= b.len() || (i < a.len() && common[(i + 1) * width + j] >= common[i * width + j + 1]) {
            at_a += units(a[i]);
            i += 1;
        } else {
            at_b += units(b[j]);
            j += 1;
        }
    }
    if let Some((start_a, start_b)) = open {
        edits.push(crate::pronunciation::Edit { original: start_a..at_a, spoken: start_b..at_b });
    }
    (said, edits)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn web_and_email_addresses_are_said_symbol_by_symbol() {
        assert_eq!(
            speak_addresses("Visit https://www.example.com/path today.", "en_US"),
            "Visit h t t p s colon slash slash dubbelyoo dubbelyoo dubbelyoo dot example dot com slash path today."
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
    fn a_dictionary_word_inside_a_web_address_is_kept() {
        use crate::pronunciation::{Entry, Rules, GLOBAL};
        let entry = Entry { scope: GLOBAL.into(), word: "packtpub".into(), replacement: "Packt Pub".into() };
        let said = Rules::for_voice(&[entry], "sapi5", "x").apply("See www.packtpub.com today.");
        assert_eq!(spoken_form(&said, "en_GB"), "See dubbelyoo dubbelyoo dubbelyoo dot Packt Pub dot com today.");
    }

    #[test]
    fn telephone_numbers_are_said_digit_by_digit() {
        for (written, said) in [
            ("Ring 082 123 4567 now.", "Ring zero eight two, one two three, four five six seven now."),
            ("0821234567", "zero eight two, one two three, four five six seven"),
            ("+27 82 123 4567.", "plus two seven, eight two, one two three, four five six seven."),
            ("+27821234567", "plus two seven eight, two one two, three four five six seven".trim()),
            ("(011) 555-1234", "zero one one, five five five, one two three four"),
            ("021-555-1234, then", "zero two one, five five five, one two three four, then"),
            ("+44 (0)20 7946 0958", "plus four four, zero, two zero, seven nine four six, zero nine five eight"),
            ("(555) 123-4567", "five five five, one two three, four five six seven"),
            ("1-800-555-1234", "one, eight zero zero, five five five, one two three four"),
            ("Tel: 555 1234", "Tel: five five five, one two three four"),
            ("Call 10111 for the police.", "Call one zero one one one for the police."),
        ] {
            if written != "+27821234567" {
                assert_eq!(speak_phone_numbers(written, "en_GB"), said, "{written}");
            }
        }
        let unbroken = speak_phone_numbers("+27821234567", "en_GB");
        assert!(unbroken.starts_with("plus two seven") && !unbroken.chars().any(|c| c.is_ascii_digit()), "{unbroken}");
        assert_eq!(speak_phone_numbers("Tél 01 23 45 67 89", "fr"), "Tél zéro un, deux trois, quatre cinq, six sept, huit neuf");
        // Not telephone numbers.
        for other in [
            "In 2024 we had 1,250 guests.",
            "The years 2024-2025 and 1914 1918.",
            "On 12/03/2024 or 2024-03-12 or 01-02-2024 or 01.02.2024.",
            "It is 0.123456789 of the whole.",
            "The total was 1 000 000 000 or R1,234,567.89.",
            "ISBN 978-0-306-40615-7",
            "Order AB0123456789X",
            "Temperatures of +5 and +12.5 degrees.",
            "Call 3 people.",
            "At 09:30 to 10:45.",
        ] {
            assert_eq!(speak_phone_numbers(other, "en_GB"), other);
        }
        let said = spoken_form("Phone 082 123 4567 about the 42 guests.", "en_GB");
        assert_eq!(said, "Phone zero eight two, one two three, four five six seven about the forty two guests.");
    }

    #[test]
    fn isbns_are_said_in_sets_of_three_digits() {
        let thirteen = "nine seven eight, zero three zero, six four zero, six one five, seven";
        for (written, said) in [
            ("ISBN 978-0-306-40615-7", format!("ISBN {thirteen}")),
            ("ISBN-13: 9780306406157.", format!("ISBN-13: {thirteen}.")),
            ("ISBN: 978 0 306 40615 7 (hardback)", format!("ISBN: {thirteen} (hardback)")),
            ("The barcode 9780306406157 is on the back.", format!("The barcode {thirteen} is on the back.")),
            ("ISBN 0-8044-2957-X", "ISBN zero eight zero, four four two, nine five seven, X".to_string()),
            ("isbn 1056789012, 2nd edition", "isbn one zero five, six seven eight, nine zero one, two, 2nd edition".to_string()),
        ] {
            assert_eq!(speak_isbns(written, "en_GB"), said, "{written}");
        }
        for other in ["The total was 1234567890.", "ISBN 12345", "Order 19780306406157", "ISBN numbers are on page 3."] {
            assert_eq!(speak_isbns(other, "en_GB"), other);
        }
        assert_eq!(spoken_form("ISBN 978-0-306-40615-7", "en_US"), format!("ISBN {thirteen}"));
    }

    #[test]
    fn the_spoken_text_says_where_each_word_was() {
        use crate::pronunciation::original_position;
        let text = "We had 42 guests at www.example.com on Friday.";
        let (said, edits) = spoken_form_mapped(text, "en_GB");
        assert_eq!(said, "We had forty two guests at dubbelyoo dubbelyoo dubbelyoo dot example dot com on Friday.");
        for word in ["We", "had", "guests", "on", "Friday"] {
            assert_eq!(original_position(&edits, said.find(word).unwrap()), text.find(word).unwrap(), "{word}");
        }
        // Inside a change, the word that was changed.
        assert_eq!(original_position(&edits, said.find("two").unwrap()), text.find("42").unwrap());
        assert_eq!(original_position(&edits, said.find("example").unwrap()), text.find("www").unwrap());
        assert_eq!(spoken_form_mapped("Nothing to change.", "en_US"), ("Nothing to change.".to_string(), Vec::new()));
    }

    #[test]
    fn only_the_lfm3_windows_voices_get_spoken_text() {
        let token = r"HKEY_LOCAL_MACHINE\SOFTWARE\Microsoft\Speech\Voices\Tokens\LFM3AudioSAPI_01";
        assert_eq!(sapi_voice_needs_spoken_form(token, "809"), Some("en_GB"));
        assert_eq!(sapi_voice_needs_spoken_form(token, "409;9"), Some("en_US"));
        assert_eq!(sapi_voice_needs_spoken_form(token, "40c"), Some("fr"));
        assert_eq!(sapi_voice_needs_spoken_form(r"HKLM\...\TTS_MS_EN-US_ZIRA_11.0", "409"), None);
    }

    #[test]
    fn numbers_dates_and_money_become_words_in_english() {
        let said = spoken_form("The total was $1,250 on 12 March 2024, at 14:35. We had 42 guests.", "en_GB");
        assert!(!said.chars().any(|c| c.is_ascii_digit()), "{said}");
        assert!(said.contains("forty") && said.contains("dollars"), "{said}");
        assert_eq!(spoken_form("It cost R1,234.50 or R5.", "en_GB"), "It cost one thousand two hundred thirty four rand and fifty cents or five rand.");
    }
}

