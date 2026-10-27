//! Text clean-up before phonemising: dates, times, money, percentages,
//! ordinals, years and other numbers become words, and common abbreviations
//! are spelled out, so the dictionary and espeak-ng only ever see words.
//! English is done fully; Spanish, French, Italian and Portuguese get their
//! numeric dates turned into text (espeak-ng reads the numbers itself).

use super::language::Lang;
use super::number_words as nw;
use regex::{Captures, Regex};
use std::sync::OnceLock;

const MONTHS_EN: [&str; 12] =
    ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
const MONTHS_ES: [&str; 12] =
    ["enero", "febrero", "marzo", "abril", "mayo", "junio", "julio", "agosto", "septiembre", "octubre", "noviembre", "diciembre"];
const MONTHS_FR: [&str; 12] =
    ["janvier", "février", "mars", "avril", "mai", "juin", "juillet", "août", "septembre", "octobre", "novembre", "décembre"];
const MONTHS_IT: [&str; 12] =
    ["gennaio", "febbraio", "marzo", "aprile", "maggio", "giugno", "luglio", "agosto", "settembre", "ottobre", "novembre", "dicembre"];
const MONTHS_PT: [&str; 12] =
    ["janeiro", "fevereiro", "março", "abril", "maio", "junho", "julho", "agosto", "setembro", "outubro", "novembro", "dezembro"];

/// The text with its numbers, dates and abbreviations written out for `lang`.
pub fn normalize(text: &str, lang: Lang) -> String {
    match lang {
        Lang::EnUs | Lang::EnGb => english(text, lang == Lang::EnGb),
        Lang::Es | Lang::Fr | Lang::It | Lang::PtBr => numeric_dates(text, lang),
        // The Nguni and Tswana rules read numbers and dates themselves.
        // Chinese reads its own numbers (see `chinese`).
        Lang::Hi | Lang::Ja | Lang::Zh | Lang::Zu | Lang::Xh | Lang::Tn => text.to_string(),
    }
}

fn re(cell: &'static OnceLock<Regex>, pattern: &str) -> &'static Regex {
    cell.get_or_init(|| Regex::new(pattern).expect("a valid pattern"))
}

/// `replace_all` whose closure also sees the text before the match.
fn replace_with(re: &Regex, text: &str, f: impl Fn(&Captures, &str) -> Option<String>) -> String {
    let mut out = String::with_capacity(text.len() + 16);
    let mut last = 0;
    for caps in re.captures_iter(text) {
        let whole = caps.get(0).unwrap();
        out.push_str(&text[last..whole.start()]);
        match f(&caps, &text[..whole.start()]) {
            Some(replacement) => out.push_str(&replacement),
            None => out.push_str(whole.as_str()),
        }
        last = whole.end();
    }
    out.push_str(&text[last..]);
    out
}

fn month_index(name: &str) -> Option<usize> {
    let lower = name.trim_end_matches('.').to_lowercase();
    MONTHS_EN.iter().position(|m| {
        let m = m.to_lowercase();
        m == lower || (lower.len() >= 3 && m.starts_with(&lower)) || (lower == "sept" && m == "september")
    })
}

const MONTH_PATTERN: &str = r"(?:Jan(?:uary)?|Feb(?:ruary)?|Mar(?:ch)?|Apr(?:il)?|May|June?|July?|Aug(?:ust)?|Sep(?:t(?:ember)?)?|Oct(?:ober)?|Nov(?:ember)?|Dec(?:ember)?)";

fn digits_one_by_one(digits: &str) -> String {
    const NAMES: [&str; 10] = ["zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine"];
    digits.chars().filter_map(|c| c.to_digit(10)).map(|d| NAMES[d as usize]).collect::<Vec<_>>().join(" ")
}

/// A whole number in words; a number too long for that is read digit by digit.
fn cardinal(digits: &str) -> String {
    match digits.parse::<i64>() {
        Ok(n) if digits.len() <= 15 => nw::cardinal(n),
        _ => digits_one_by_one(digits),
    }
}

fn ordinal(n: u32) -> String {
    nw::ordinal(n as i64)
}

/// A year as people say it: 1984 -> nineteen eighty four, 2005 -> two thousand five, 2026 -> twenty twenty six.
fn year_words(n: i64) -> String {
    match n {
        2000..=2009 => nw::cardinal(n),
        1000..=9999 => nw::year(n),
        _ => nw::cardinal(n),
    }
}

fn two_digit_year(y: &str) -> i64 {
    let n: i64 = y.parse().unwrap_or(0);
    if y.len() == 2 {
        if n < 50 { 2000 + n } else { 1900 + n }
    } else {
        n
    }
}

fn english(text: &str, british: bool) -> String {
    let mut t = text.to_string();

    // Abbreviations first, so that their full stops do not look like the end of a sentence.
    static ABBR: OnceLock<Regex> = OnceLock::new();
    t = re(&ABBR, r"\b(Mr|Mrs|Ms|Dr|Prof|Jr|Sr|Mt|vs|etc|approx|e\.g|i\.e)\.").replace_all(&t, |c: &Captures| {
        match &c[1] {
            "Mr" => "Mister",
            "Mrs" => "Missus",
            "Ms" => "Miz",
            "Dr" => "Doctor",
            "Prof" => "Professor",
            "Jr" => "Junior",
            "Sr" => "Senior",
            "Mt" => "Mount",
            "vs" => "versus",
            "etc" => "et cetera",
            "approx" => "approximately",
            "e.g" => "for example",
            _ => "that is",
        }
        .to_string()
    })
    .into_owned();

    // 2026-10-27
    static ISO: OnceLock<Regex> = OnceLock::new();
    t = replace_with(re(&ISO, r"\b(\d{4})-(\d{2})-(\d{2})\b"), &t, |c, _| {
        let (y, m, d): (i64, usize, u32) = (c[1].parse().ok()?, c[2].parse().ok()?, c[3].parse().ok()?);
        ((1..=12).contains(&m) && (1..=31).contains(&d)).then(|| format!("{} {}, {}", MONTHS_EN[m - 1], ordinal(d), year_words(y)))
    });

    // 27/10/2026, 10/27/26, 27.10.2026
    static NUMERIC: OnceLock<Regex> = OnceLock::new();
    t = replace_with(re(&NUMERIC, r"\b(\d{1,2})([/.])(\d{1,2})([/.])(\d{4}|\d{2})\b"), &t, |c, _| {
        if &c[2] != &c[4] || (&c[2] == "." && c[5].len() != 4) {
            return None;
        }
        let (a, b): (usize, usize) = (c[1].parse().ok()?, c[3].parse().ok()?);
        let (month, day) = if a > 12 && b <= 12 {
            (b, a)
        } else if b > 12 && a <= 12 {
            (a, b)
        } else if british || &c[2] == "." {
            (b, a)
        } else {
            (a, b)
        };
        ((1..=12).contains(&month) && (1..=31).contains(&day))
            .then(|| format!("{} {}, {}", MONTHS_EN[month - 1], ordinal(day as u32), year_words(two_digit_year(&c[5]))))
    });

    // October 27th, 2026 / Oct. 27 / October 27
    static MONTH_FIRST: OnceLock<Regex> = OnceLock::new();
    let month_first = format!(r"\b({MONTH_PATTERN})\.?\s+(\d{{1,2}})(?:st|nd|rd|th)?\b(?:,?\s+(\d{{4}})\b)?");
    t = replace_with(re(&MONTH_FIRST, &month_first), &t, |c, _| {
        let (m, d) = (month_index(&c[1])?, c[2].parse::<u32>().ok()?);
        if !(1..=31).contains(&d) {
            return None;
        }
        let year = c.get(3).map(|y| format!(", {}", year_words(y.as_str().parse().unwrap_or(0)))).unwrap_or_default();
        Some(format!("{} {}{year}", MONTHS_EN[m], ordinal(d)))
    });

    // 27 October 2026 / 27th of October
    static DAY_FIRST: OnceLock<Regex> = OnceLock::new();
    let day_first = format!(r"\b(\d{{1,2}})(?:st|nd|rd|th)?\s+(?:of\s+)?({MONTH_PATTERN})\b\.?(?:,?\s+(\d{{4}})\b)?");
    t = replace_with(re(&DAY_FIRST, &day_first), &t, |c, before| {
        let (d, m) = (c[1].parse::<u32>().ok()?, month_index(&c[2])?);
        if !(1..=31).contains(&d) {
            return None;
        }
        let year = c.get(3).map(|y| format!(", {}", year_words(y.as_str().parse().unwrap_or(0)))).unwrap_or_default();
        let the = if before.trim_end().to_lowercase().ends_with("the") { "" } else { "the " };
        Some(format!("{the}{} of {}{year}", ordinal(d), MONTHS_EN[m]))
    });

    // October 2026
    static MONTH_YEAR: OnceLock<Regex> = OnceLock::new();
    let month_year = format!(r"\b({MONTH_PATTERN})\.?,?\s+(\d{{4}})\b");
    t = replace_with(re(&MONTH_YEAR, &month_year), &t, |c, _| {
        Some(format!("{} {}", MONTHS_EN[month_index(&c[1])?], year_words(c[2].parse().ok()?)))
    });

    // 3:45 pm, 10:00 AM, 14:30
    static CLOCK_AMPM: OnceLock<Regex> = OnceLock::new();
    t = replace_with(re(&CLOCK_AMPM, r"\b(\d{1,2}):(\d{2})(?::\d{2})?\s*([AaPp])\.?[Mm]\b\.?"), &t, |c, _| {
        let (h, m): (i64, i64) = (c[1].parse().ok()?, c[2].parse().ok()?);
        if h > 12 || m > 59 {
            return None;
        }
        let part = if c[3].eq_ignore_ascii_case("a") { "ay em" } else { "pee em" };
        let minutes = match m {
            0 => String::new(),
            1..=9 => format!(" oh {}", nw::cardinal(m)),
            _ => format!(" {}", nw::cardinal(m)),
        };
        Some(format!("{}{minutes} {part}", nw::cardinal(h)))
    });
    static CLOCK_24: OnceLock<Regex> = OnceLock::new();
    t = replace_with(re(&CLOCK_24, r"\b([01]?\d|2[0-3]):([0-5]\d)\b"), &t, |c, before| {
        // Not part of a longer clock or ratio such as 1:2:3.
        if before.ends_with(':') {
            return None;
        }
        let (h, m): (i64, i64) = (c[1].parse().ok()?, c[2].parse().ok()?);
        Some(match m {
            0 => format!("{} o'clock", nw::cardinal(h)),
            1..=9 => format!("{} oh {}", nw::cardinal(h), nw::cardinal(m)),
            _ => format!("{} {}", nw::cardinal(h), nw::cardinal(m)),
        })
    });

    // $5.50, £1,200, €3 million
    static MONEY: OnceLock<Regex> = OnceLock::new();
    t = replace_with(re(&MONEY, r"([$£€])\s?(\d[\d,]*)(?:\.(\d+))?(?:\s?(trillion|billion|million|thousand))?"), &t, |c, _| {
        let (major, minor) = match &c[1] {
            "$" => ("dollar", "cent"),
            "£" => ("pound", "penny"),
            _ => ("euro", "cent"),
        };
        let whole = c[2].replace(',', "");
        if whole.is_empty() {
            return None;
        }
        if let Some(scale) = c.get(4) {
            let fraction = c.get(3).map(|f| format!(" point {}", digits_one_by_one(f.as_str()))).unwrap_or_default();
            return Some(format!("{}{fraction} {} {}s", cardinal(&whole), scale.as_str(), major));
        }
        let n: i64 = whole.parse().unwrap_or(i64::MAX);
        let mut out = format!("{} {}{}", cardinal(&whole), major, if n == 1 { "" } else { "s" });
        if let Some(f) = c.get(3) {
            let cents: i64 = format!("{:0<2}", &f.as_str()[..f.as_str().len().min(2)]).parse().unwrap_or(0);
            if cents > 0 {
                let unit = if cents == 1 { minor.to_string() } else if minor == "penny" { "pence".to_string() } else { format!("{minor}s") };
                out.push_str(&format!(" and {} {unit}", nw::cardinal(cents)));
            }
        }
        Some(out)
    });

    // 50%, 12.5 %
    static PERCENT: OnceLock<Regex> = OnceLock::new();
    t = replace_with(re(&PERCENT, r"(\d[\d,]*)(?:\.(\d+))?\s?%"), &t, |c, _| {
        let fraction = c.get(2).map(|f| format!(" point {}", digits_one_by_one(f.as_str()))).unwrap_or_default();
        Some(format!("{}{fraction} percent", cardinal(&c[1].replace(',', ""))))
    });

    // 1st, 22nd, 103rd
    static ORDINAL: OnceLock<Regex> = OnceLock::new();
    t = replace_with(re(&ORDINAL, r"\b(\d+)(?:st|nd|rd|th)\b"), &t, |c, _| Some(nw::ordinal(c[1].parse().ok()?)));

    // 1990-1995
    static YEAR_RANGE: OnceLock<Regex> = OnceLock::new();
    t = replace_with(re(&YEAR_RANGE, r"\b(1[0-9]{3}|20[0-9]{2})\s?[-–]\s?(1[0-9]{3}|20[0-9]{2})\b"), &t, |c, _| {
        let (a, b): (i64, i64) = (c[1].parse().ok()?, c[2].parse().ok()?);
        (b > a).then(|| format!("{} to {}", year_words(a), year_words(b)))
    });

    // 3.14 (before the whole numbers, which would split it)
    static DECIMAL: OnceLock<Regex> = OnceLock::new();
    t = replace_with(re(&DECIMAL, r"\b(\d[\d,]*)\.(\d+)\b"), &t, |c, _| {
        Some(format!("{} point {}", cardinal(&c[1].replace(',', "")), digits_one_by_one(&c[2])))
    });

    // 1,234,567 and plain numbers; a year when the words before it say so.
    static WHOLE: OnceLock<Regex> = OnceLock::new();
    t = replace_with(re(&WHOLE, r"\b\d[\d,]*\b"), &t, |c, before| {
        let raw = c.get(0).unwrap().as_str();
        let digits = raw.replace(',', "");
        if raw.contains(',') && !raw.split(',').skip(1).all(|g| g.len() == 3) {
            return None;
        }
        if digits.len() > 1 && digits.starts_with('0') || digits.len() > 15 {
            return Some(digits_one_by_one(&digits));
        }
        let n: i64 = digits.parse().ok()?;
        if !raw.contains(',') && digits.len() == 4 && (1100..=2099).contains(&n) && year_context(before) {
            return Some(year_words(n));
        }
        Some(nw::cardinal(n))
    });

    // A fuller stop for & and @ is left to the dictionary; tidy the spaces the rewriting may have left.
    t
}

/// Whether the word before a four-digit number suggests that it is a year.
fn year_context(before: &str) -> bool {
    let word: String = before
        .trim_end()
        .chars()
        .rev()
        .take_while(|c| c.is_alphabetic() || *c == '.')
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    matches!(
        word.to_lowercase().trim_end_matches('.'),
        "in" | "since" | "until" | "till" | "by" | "from" | "year" | "of" | "circa" | "c" | "before" | "after" | "during" | "to" | "and" | "between" | "early" | "late" | "mid" | "back"
    ) || before.trim_end().ends_with(',') && false
}

/// Numeric dates written out as text, for the languages whose numbers espeak-ng reads itself.
fn numeric_dates(text: &str, lang: Lang) -> String {
    let months = match lang {
        Lang::Es => &MONTHS_ES,
        Lang::Fr => &MONTHS_FR,
        Lang::It => &MONTHS_IT,
        _ => &MONTHS_PT,
    };
    let render = |d: u32, m: usize, y: i64| -> String {
        let month = months[m - 1];
        match lang {
            Lang::Es | Lang::PtBr => format!("{d} de {month} de {y}"),
            Lang::Fr if d == 1 => format!("1er {month} {y}"),
            _ => format!("{d} {month} {y}"),
        }
    };
    static ISO: OnceLock<Regex> = OnceLock::new();
    let t = replace_with(re(&ISO, r"\b(\d{4})-(\d{2})-(\d{2})\b"), text, |c, _| {
        let (y, m, d): (i64, usize, u32) = (c[1].parse().ok()?, c[2].parse().ok()?, c[3].parse().ok()?);
        ((1..=12).contains(&m) && (1..=31).contains(&d)).then(|| render(d, m, y))
    });
    static DAY_FIRST: OnceLock<Regex> = OnceLock::new();
    replace_with(re(&DAY_FIRST, r"\b(\d{1,2})[/.](\d{1,2})[/.](\d{4})\b"), &t, |c, _| {
        let (d, m, y): (u32, usize, i64) = (c[1].parse().ok()?, c[2].parse().ok()?, c[3].parse().ok()?);
        ((1..=12).contains(&m) && (1..=31).contains(&d)).then(|| render(d, m, y))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn us(t: &str) -> String {
        normalize(t, Lang::EnUs)
    }
    fn gb(t: &str) -> String {
        normalize(t, Lang::EnGb)
    }

    #[test]
    fn written_out_dates_are_read_with_ordinal_days_and_spoken_years() {
        assert_eq!(us("On October 27, 2026 we met."), "On October twenty seventh, twenty twenty six we met.");
        assert_eq!(us("Oct. 3rd"), "October third");
        assert_eq!(us("Back in March 1984."), "Back in March nineteen eighty four.");
        assert_eq!(us("27 October 2026"), "the twenty seventh of October, twenty twenty six");
        assert_eq!(us("the 1st of May"), "the first of May");
        assert_eq!(us("In June 2005"), "In June two thousand five");
    }

    #[test]
    fn numeric_dates_follow_the_variety_of_english() {
        assert_eq!(us("12/05/2024"), "December fifth, twenty twenty four");
        assert_eq!(gb("12/05/2024"), "May twelfth, twenty twenty four");
        assert_eq!(us("27/10/2026"), "October twenty seventh, twenty twenty six");
        assert_eq!(us("10/27/26"), "October twenty seventh, twenty twenty six");
        assert_eq!(us("2026-10-27"), "October twenty seventh, twenty twenty six");
        assert_eq!(us("version 1.2.3"), "version one point two.three");
    }

    #[test]
    fn times_are_read_as_people_say_them() {
        assert_eq!(us("at 3:45 pm"), "at three forty five pee em");
        assert_eq!(us("at 10:00 AM"), "at ten ay em");
        assert_eq!(us("at 9:05 a.m."), "at nine oh five ay em");
        assert_eq!(us("at 14:30"), "at fourteen thirty");
        assert_eq!(us("at 8:00"), "at eight o'clock");
    }

    #[test]
    fn money_percent_and_ordinals() {
        assert_eq!(us("$5.50"), "five dollars and fifty cents");
        assert_eq!(us("$1"), "one dollar");
        assert_eq!(us("£1,200"), "one thousand two hundred pounds");
        assert_eq!(us("€3 million"), "three million euros");
        assert_eq!(us("50%"), "fifty percent");
        assert_eq!(us("12.5 %"), "twelve point five percent");
        assert_eq!(us("the 22nd floor"), "the twenty second floor");
    }

    #[test]
    fn numbers_years_and_codes() {
        assert_eq!(us("1,234,567 people"), "one million two hundred thirty four thousand five hundred sixty seven people");
        assert_eq!(us("3.14"), "three point one four");
        assert_eq!(us("in 1984"), "in nineteen eighty four");
        assert_eq!(us("1984 people"), "one thousand nine hundred eighty four people");
        assert_eq!(us("1990-1995"), "nineteen ninety to nineteen ninety five");
        assert_eq!(us("pin 0042"), "pin zero zero four two");
    }

    #[test]
    fn abbreviations_are_spelled_out() {
        assert_eq!(us("Dr. Smith and Mrs. Jones"), "Doctor Smith and Missus Jones");
        assert_eq!(us("cats vs. dogs"), "cats versus dogs");
    }

    #[test]
    fn spanish_french_italian_and_portuguese_dates_become_text() {
        assert_eq!(normalize("el 27/10/2026", Lang::Es), "el 27 de octubre de 2026");
        assert_eq!(normalize("le 2026-10-27", Lang::Fr), "le 27 octobre 2026");
        assert_eq!(normalize("1.5.2024", Lang::Fr), "1er mai 2024");
        assert_eq!(normalize("il 03/12/2020", Lang::It), "il 3 dicembre 2020");
        assert_eq!(normalize("em 25/12/2020", Lang::PtBr), "em 25 de dezembro de 2020");
        assert_eq!(normalize("बारह 12", Lang::Hi), "बारह 12");
    }
}
