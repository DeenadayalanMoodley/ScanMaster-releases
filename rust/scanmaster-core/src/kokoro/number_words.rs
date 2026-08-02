//! Minimal English number-to-words converter, standing in for Python's
//! `num2words` package - direct port of `EnglishNumberWords.cs`. Covers
//! cardinals, ordinals, and simple year reading, the cases
//! `kokoro::lexicon::get_number` actually needs.

const ONES: [&str; 20] = [
    "zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten",
    "eleven", "twelve", "thirteen", "fourteen", "fifteen", "sixteen", "seventeen", "eighteen",
    "nineteen",
];

const ORDINAL_ONES: [&str; 20] = [
    "zeroth", "first", "second", "third", "fourth", "fifth", "sixth", "seventh", "eighth",
    "ninth", "tenth", "eleventh", "twelfth", "thirteenth", "fourteenth", "fifteenth",
    "sixteenth", "seventeenth", "eighteenth", "nineteenth",
];

const TENS: [&str; 10] = ["", "", "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety"];

const ORDINAL_TENS: [&str; 10] =
    ["", "", "twentieth", "thirtieth", "fortieth", "fiftieth", "sixtieth", "seventieth", "eightieth", "ninetieth"];

const SCALES: [(i64, &str); 4] =
    [(1_000_000_000_000, "trillion"), (1_000_000_000, "billion"), (1_000_000, "million"), (1_000, "thousand")];

pub fn cardinal(n: i64) -> String {
    convert(n, false)
}

pub fn ordinal(n: i64) -> String {
    convert(n, true)
}

/// Reads a 4-digit number as a year, e.g. 1984 -> "nineteen eighty four".
pub fn year(n: i64) -> String {
    if n < 0 {
        return format!("minus {}", year(-n));
    }
    if !(1000..=9999).contains(&n) {
        return cardinal(n);
    }
    let high = n / 100;
    let low = n % 100;
    if low == 0 {
        return format!("{} hundred", cardinal(high));
    }
    let low_words = if low < 10 { format!("oh {}", cardinal(low)) } else { cardinal(low) };
    format!("{} {}", cardinal(high), low_words)
}

pub fn convert(n: i64, ordinal_form: bool) -> String {
    if n == 0 {
        return if ordinal_form { ORDINAL_ONES[0] } else { ONES[0] }.to_string();
    }
    let mut prefix = String::new();
    let mut remaining = n;
    if remaining < 0 {
        prefix.push_str("minus ");
        remaining = -remaining;
    }

    let mut parts: Vec<String> = Vec::new();
    for &(value, name) in &SCALES {
        if remaining >= value {
            let count = remaining / value;
            remaining %= value;
            parts.push(format!("{} {}", convert_below_thousand(count, false), name));
        }
    }
    if remaining > 0 || parts.is_empty() {
        parts.push(convert_below_thousand(remaining, ordinal_form));
    } else if ordinal_form {
        if let Some(last) = parts.last_mut() {
            last.push_str("th");
        }
    }

    prefix.push_str(&parts.join(" "));
    prefix
}

fn convert_below_thousand(n: i64, ordinal_form: bool) -> String {
    if n == 0 {
        return if ordinal_form { ORDINAL_ONES[0] } else { ONES[0] }.to_string();
    }
    let mut parts: Vec<String> = Vec::new();
    let mut n = n;
    if n >= 100 {
        let hundreds = n / 100;
        n %= 100;
        let suffix = if n == 0 && ordinal_form { "th" } else { "" };
        parts.push(format!("{} hundred{}", ONES[hundreds as usize], suffix));
    }
    if n > 0 {
        if n < 20 {
            parts.push(if ordinal_form { ORDINAL_ONES[n as usize] } else { ONES[n as usize] }.to_string());
        } else {
            let tens = (n / 10) as usize;
            let ones = (n % 10) as usize;
            if ones == 0 {
                parts.push(if ordinal_form { ORDINAL_TENS[tens] } else { TENS[tens] }.to_string());
            } else {
                let ones_word = if ordinal_form { ORDINAL_ONES[ones] } else { ONES[ones] };
                parts.push(format!("{} {}", TENS[tens], ones_word));
            }
        }
    }
    parts.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cardinal_matches_known_values() {
        assert_eq!(cardinal(0), "zero");
        assert_eq!(cardinal(15), "fifteen");
        assert_eq!(cardinal(99), "ninety nine");
        assert_eq!(cardinal(100), "one hundred");
        assert_eq!(cardinal(1984), "one thousand nine hundred eighty four");
        assert_eq!(cardinal(-5), "minus five");
    }

    #[test]
    fn ordinal_matches_known_values() {
        assert_eq!(ordinal(1), "first");
        assert_eq!(ordinal(21), "twenty first");
        assert_eq!(ordinal(1000), "one thousandth");
    }

    #[test]
    fn year_matches_known_values() {
        assert_eq!(year(1984), "nineteen eighty four");
        assert_eq!(year(2005), "twenty oh five");
        assert_eq!(year(1900), "nineteen hundred");
    }
}
