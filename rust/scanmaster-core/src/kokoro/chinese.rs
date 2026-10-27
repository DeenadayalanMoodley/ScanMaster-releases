//! Mandarin for Kokoro: Chinese text -> words -> pinyin -> Kokoro's phonemes,
//! a port of misaki's Chinese pipeline (`zh.py`, `transcription.py`, itself
//! adapted from pinyin-to-ipa, MIT) using the same reading data pypinyin and
//! jieba use (MIT; see `data/kokoro/zh/NOTICE.txt`).
//!
//! Steps: numbers become Chinese numerals, Chinese punctuation becomes the
//! punctuation Kokoro knows, each run of Chinese is cut into words (the most
//! likely cut by word frequency, as jieba does), each word is read with
//! pypinyin's phrase readings or its characters' usual readings, and every
//! syllable becomes sounds with tone arrows (→ ↗ ↓ ↘). Latin words inside
//! the text go to the English phonemiser.

use super::g2p::KokoroG2P;
use std::collections::HashMap;
use std::sync::OnceLock;

struct Tables {
    chars: HashMap<char, &'static str>,
    phrases: HashMap<&'static str, &'static str>,
    longest_phrase: usize,
    words: HashMap<&'static str, u32>,
    longest_word: usize,
    log_total: f64,
}

fn tables() -> &'static Tables {
    static TABLES: OnceLock<Tables> = OnceLock::new();
    TABLES.get_or_init(|| {
        let mut chars = HashMap::new();
        for line in include_str!("../../data/kokoro/zh/chars.tsv").lines() {
            if let Some((code, reading)) = line.split_once('\t') {
                if let Some(c) = u32::from_str_radix(code, 16).ok().and_then(char::from_u32) {
                    chars.insert(c, reading);
                }
            }
        }
        let mut phrases = HashMap::new();
        let mut longest_phrase = 1;
        for line in include_str!("../../data/kokoro/zh/phrases.tsv").lines() {
            if let Some((phrase, readings)) = line.split_once('\t') {
                longest_phrase = longest_phrase.max(phrase.chars().count());
                phrases.insert(phrase, readings);
            }
        }
        let mut words = HashMap::new();
        let mut longest_word = 1;
        let mut total = 0f64;
        for line in include_str!("../../data/kokoro/zh/words.tsv").lines() {
            if let Some((word, freq)) = line.split_once('\t') {
                if let Ok(f) = freq.parse::<u32>() {
                    longest_word = longest_word.max(word.chars().count());
                    total += f as f64;
                    words.insert(word, f);
                }
            }
        }
        Tables { chars, phrases, longest_phrase, words, longest_word, log_total: total.ln() }
    })
}

fn is_chinese(c: char) -> bool {
    ('\u{4e00}'..='\u{9fff}').contains(&c)
}

// ── Numbers ────────────────────────────────────────────────────────────

const DIGITS: [char; 10] = ['零', '一', '二', '三', '四', '五', '六', '七', '八', '九'];

fn digit_by_digit(digits: &str) -> String {
    digits.chars().filter_map(|c| c.to_digit(10)).map(|d| DIGITS[d as usize]).collect()
}

/// 0..=9999 in Chinese; `lead` marks a section that starts the number (so 10..19 read 十.., not 一十..).
fn below_ten_thousand(n: u64, lead: bool) -> String {
    let (q, b, s, g) = (n / 1000, n / 100 % 10, n / 10 % 10, n % 10);
    let mut out = String::new();
    let mut zero = false;
    for (value, unit) in [(q, "千"), (b, "百")] {
        if value > 0 {
            if zero {
                out.push('零');
                zero = false;
            }
            out.push(DIGITS[value as usize]);
            out.push_str(unit);
        } else if !out.is_empty() {
            zero = true;
        }
    }
    if s > 0 {
        if zero {
            out.push('零');
            zero = false;
        }
        if !(s == 1 && out.is_empty() && lead) {
            out.push(DIGITS[s as usize]);
        }
        out.push('十');
    } else if !out.is_empty() {
        zero = true;
    }
    if g > 0 {
        if zero {
            out.push('零');
        }
        out.push(DIGITS[g as usize]);
    }
    out
}

fn cardinal(n: u64) -> String {
    if n == 0 {
        return "零".into();
    }
    let (yi, wan, ge) = (n / 100_000_000, n / 10_000 % 10_000, n % 10_000);
    let mut out = String::new();
    if yi > 0 {
        out.push_str(&if yi >= 10_000 { cardinal(yi) } else { below_ten_thousand(yi, true) });
        out.push('亿');
    }
    if wan > 0 {
        if !out.is_empty() && wan < 1000 {
            out.push('零');
        }
        out.push_str(&below_ten_thousand(wan, out.is_empty()));
        out.push('万');
    }
    if ge > 0 {
        if !out.is_empty() && ge < 1000 {
            out.push('零');
        }
        out.push_str(&below_ten_thousand(ge, out.is_empty()));
    }
    out
}

fn number_words(text: &str) -> String {
    use regex::{Captures, Regex};
    static CLOCK: OnceLock<Regex> = OnceLock::new();
    static NUMBER: OnceLock<Regex> = OnceLock::new();
    let clock = CLOCK.get_or_init(|| Regex::new(r"(\d{1,2}):(\d{2})").unwrap());
    let number = NUMBER.get_or_init(|| Regex::new(r"([¥$￥]?)(\d+(?:\.\d+)?)(%|％)?(年)?").unwrap());
    let t = clock.replace_all(text, |c: &Captures| {
        let (h, m): (u64, u64) = (c[1].parse().unwrap_or(0), c[2].parse().unwrap_or(0));
        match m {
            0 => format!("{}点整", cardinal(h)),
            1..=9 => format!("{}点零{}分", cardinal(h), cardinal(m)),
            _ => format!("{}点{}分", cardinal(h), cardinal(m)),
        }
    });
    number
        .replace_all(&t, |c: &Captures| {
            let digits = &c[2];
            let (whole, fraction) = digits.split_once('.').map_or((digits, None), |(w, f)| (w, Some(f)));
            // A year, a long code and a number with a leading zero are read digit by digit.
            let words = if c.get(4).is_some() || whole.len() > 9 || (whole.len() > 1 && whole.starts_with('0') && fraction.is_none()) {
                digit_by_digit(whole)
            } else {
                cardinal(whole.parse().unwrap_or(0))
            };
            let mut out = String::new();
            if c.get(3).is_some() {
                out.push_str("百分之");
            }
            out.push_str(&words);
            if let Some(f) = fraction {
                out.push('点');
                out.push_str(&digit_by_digit(f));
            }
            match c.get(1).map(|m| m.as_str()) {
                Some("¥") | Some("￥") => out.push('元'),
                Some("$") => out.push_str("美元"),
                _ => {}
            }
            if c.get(4).is_some() {
                out.push('年');
            }
            out
        })
        .into_owned()
}

fn map_punctuation(text: &str) -> String {
    let mut t = text.to_string();
    for (from, to) in [
        ("、", ", "), ("，", ", "), ("。", ". "), ("．", ". "), ("！", "! "), ("：", ": "), ("；", "; "), ("？", "? "),
        ("«", " “"), ("»", "” "), ("《", " “"), ("》", "” "), ("「", " “"), ("」", "” "), ("【", " “"), ("】", "” "),
        ("（", " ("), ("）", ") "), ("“", " “"), ("”", "” "), ("……", "…"), ("—", "—"),
    ] {
        t = t.replace(from, to);
    }
    t.trim().to_string()
}

// ── Words and readings ─────────────────────────────────────────────────

/// Cuts a run of Chinese characters into words, choosing the cut whose words are most frequent.
fn cut_words(run: &[char]) -> Vec<String> {
    let t = tables();
    let n = run.len();
    // best[i] = (score, length of the first word) for the text from i on
    let mut best: Vec<(f64, usize)> = vec![(0.0, 1); n + 1];
    for i in (0..n).rev() {
        let mut choice = (f64::NEG_INFINITY, 1usize);
        let max_len = t.longest_word.max(t.longest_phrase).min(n - i);
        for len in 1..=max_len {
            let word: String = run[i..i + len].iter().collect();
            let freq = if len == 1 {
                t.words.get(word.as_str()).copied().unwrap_or(1)
            } else {
                match t.words.get(word.as_str()) {
                    Some(f) => *f,
                    None if t.phrases.contains_key(word.as_str()) => 2,
                    None => continue,
                }
            };
            let score = (freq.max(1) as f64).ln() - t.log_total + best[i + len].0;
            if score > choice.0 {
                choice = (score, len);
            }
        }
        best[i] = choice;
    }
    let mut out = Vec::new();
    let mut i = 0;
    while i < n {
        let len = best[i].1;
        out.push(run[i..i + len].iter().collect());
        i += len;
    }
    out
}

/// The tone-numbered pinyin of a word: a phrase reading where one is known, else each character's usual reading.
fn readings(word: &[char]) -> Vec<&'static str> {
    let t = tables();
    let mut out = Vec::new();
    let mut i = 0;
    while i < word.len() {
        let longest = t.longest_phrase.min(word.len() - i);
        let mut done = false;
        for len in (2..=longest).rev() {
            let phrase: String = word[i..i + len].iter().collect();
            if let Some(r) = t.phrases.get(phrase.as_str()) {
                out.extend(r.split(' '));
                i += len;
                done = true;
                break;
            }
        }
        if !done {
            if let Some(r) = t.chars.get(&word[i]) {
                out.push(*r);
            }
            i += 1;
        }
    }
    out
}

// ── Pinyin to sounds ───────────────────────────────────────────────────

fn tone_symbol(tone: u32) -> &'static str {
    match tone {
        1 => "→",
        2 => "↗",
        3 => "↓",
        4 => "↘",
        _ => "",
    }
}

fn initial_sound(initial: &str) -> &'static str {
    match initial {
        "b" => "p",
        "c" => "ʦʰ",
        "ch" => "ꭧʰ",
        "d" => "t",
        "f" => "f",
        "g" => "k",
        "h" => "x",
        "j" => "ʨ",
        "k" => "kʰ",
        "l" => "l",
        "m" => "m",
        "n" => "n",
        "p" => "pʰ",
        "q" => "ʨʰ",
        "r" => "ɻ",
        "s" => "s",
        "sh" => "ʂ",
        "t" => "tʰ",
        "x" => "ɕ",
        "z" => "ʦ",
        "zh" => "ꭧ",
        _ => "",
    }
}

/// The sounds of a final, with `@` where the tone goes (after the vowel).
fn final_sound(final_: &str) -> Option<&'static str> {
    Some(match final_ {
        "a" => "a@",
        "ai" => "ai@",
        "an" => "a@n",
        "ang" => "a@ŋ",
        "ao" => "au@",
        "e" => "ɤ@",
        "ei" => "ei@",
        "en" => "ə@n",
        "eng" => "ə@ŋ",
        "i" => "i@",
        "ia" => "ja@",
        "ian" => "jɛ@n",
        "iang" => "ja@ŋ",
        "iao" => "jau@",
        "ie" => "je@",
        "in" => "i@n",
        "iou" => "jou@",
        "ing" => "i@ŋ",
        "iong" => "jʊ@ŋ",
        "ong" => "ʊ@ŋ",
        "ou" => "ou@",
        "u" => "u@",
        "uei" => "wei@",
        "ua" => "wa@",
        "uai" => "wai@",
        "uan" => "wa@n",
        "uen" => "wə@n",
        "uang" => "wa@ŋ",
        "ueng" => "wə@ŋ",
        "uo" | "o" => "wo@",
        "ü" => "y@",
        "üe" => "ɥe@",
        "üan" => "ɥɛ@n",
        "ün" => "y@n",
        _ => return None,
    })
}

/// A syllable without its tone, split into (initial, final) as pypinyin's strict mode does, with the
/// spelling shortcuts (iu, ui, un, ju, yi, wu ...) written out in full.
fn split_syllable(normal: &str) -> Option<(&'static str, String)> {
    // y- and w- are spelling devices, not initials.
    const Y: [(&str, &str); 14] = [
        ("yi", "i"), ("ya", "ia"), ("yao", "iao"), ("ye", "ie"), ("you", "iou"), ("yan", "ian"), ("yin", "in"),
        ("yang", "iang"), ("ying", "ing"), ("yong", "iong"), ("yu", "ü"), ("yue", "üe"), ("yuan", "üan"), ("yun", "ün"),
    ];
    const W: [(&str, &str); 9] = [
        ("wu", "u"), ("wa", "ua"), ("wo", "uo"), ("wai", "uai"), ("wei", "uei"), ("wan", "uan"), ("wen", "uen"), ("wang", "uang"), ("weng", "ueng"),
    ];
    for (spelled, full) in Y.iter().chain(W.iter()) {
        if normal == *spelled {
            return Some(("", full.to_string()));
        }
    }
    if normal == "yo" {
        return Some(("", "o".into()));
    }
    const INITIALS: [&str; 21] = ["zh", "ch", "sh", "b", "p", "m", "f", "d", "t", "n", "l", "g", "k", "h", "j", "q", "x", "r", "z", "c", "s"];
    let initial = INITIALS.iter().copied().find(|i| normal.starts_with(i)).unwrap_or("");
    let rest = &normal[initial.len()..];
    let mut final_ = rest.to_string();
    match final_.as_str() {
        "iu" => final_ = "iou".into(),
        "ui" => final_ = "uei".into(),
        "un" if !matches!(initial, "j" | "q" | "x") => final_ = "uen".into(),
        _ => {}
    }
    if matches!(initial, "j" | "q" | "x") {
        final_ = match final_.as_str() {
            "u" => "ü".into(),
            "ue" => "üe".into(),
            "uan" => "üan".into(),
            "un" => "ün".into(),
            other => other.into(),
        };
    }
    if matches!(initial, "l" | "n") {
        final_ = match final_.as_str() {
            "ue" => "üe".into(),
            other => other.into(),
        };
    }
    Some((initial, final_.replace('v', "ü")))
}

/// Kokoro's sounds for one syllable written as pypinyin's TONE3 (`ni3`, `lv4`, `de5`).
fn syllable_sounds(tone3: &str) -> Option<String> {
    let tone = tone3.chars().last()?.to_digit(10)?;
    let normal = &tone3[..tone3.len() - 1];
    let arrow = tone_symbol(tone);
    // Interjections and syllabic consonants.
    let special = match normal {
        "io" => Some("jɔ@"),
        "ê" => Some("ɛ@"),
        "er" => Some("ɚ@"),
        "o" => Some("ɔ@"),
        "hm" => Some("hm@"),
        "hng" => Some("hŋ@"),
        "m" => Some("m@"),
        "n" => Some("n@"),
        "ng" => Some("ŋ@"),
        _ => None,
    };
    if let Some(s) = special {
        return Some(s.replace('@', arrow));
    }
    let (initial, final_) = split_syllable(normal)?;
    let mut out = String::from(initial_sound(initial));
    // The vowel of zhi, chi, shi, ri and of zi, ci, si.
    if final_ == "i" && matches!(initial, "zh" | "ch" | "sh" | "r" | "z" | "c" | "s") {
        out.push('ɨ');
        out.push_str(arrow);
        return Some(out);
    }
    out.push_str(&final_sound(&final_)?.replace('@', arrow));
    Some(out)
}

// ── The phonemiser ─────────────────────────────────────────────────────

pub struct ChinesePhonemizer {
    english: Option<KokoroG2P>,
}

impl ChinesePhonemizer {
    /// `english` says Latin words inside the Chinese text; without it they are left out.
    pub fn new(english: Option<KokoroG2P>) -> Self {
        Self { english }
    }

    pub fn phonemize(&self, text: &str) -> String {
        let text = map_punctuation(&number_words(text));
        let mut out = String::new();
        let chars: Vec<char> = text.chars().collect();
        let mut i = 0;
        while i < chars.len() {
            let c = chars[i];
            let mut j = i;
            if is_chinese(c) {
                while j < chars.len() && is_chinese(chars[j]) {
                    j += 1;
                }
                let words: Vec<String> = cut_words(&chars[i..j])
                    .into_iter()
                    .map(|w| readings(&w.chars().collect::<Vec<_>>()).into_iter().filter_map(syllable_sounds).collect::<String>())
                    .filter(|w| !w.is_empty())
                    .collect();
                out.push_str(&words.join(" "));
            } else if c.is_ascii_alphabetic() {
                while j < chars.len() && (chars[j].is_ascii_alphabetic() || (matches!(chars[j], '\'' | '’' | '-') && j + 1 < chars.len() && chars[j + 1].is_ascii_alphabetic())) {
                    j += 1;
                }
                let word: String = chars[i..j].iter().collect();
                if let Some(g2p) = &self.english {
                    if !out.is_empty() && !out.ends_with(' ') {
                        out.push(' ');
                    }
                    out.push_str(g2p.phonemize(&word).trim());
                    out.push(' ');
                }
            } else {
                j = i + 1;
                // Only the punctuation Kokoro knows is kept.
                if matches!(c, ';' | ':' | ',' | '.' | '!' | '?' | '—' | '…' | '"' | '(' | ')' | '“' | '”' | ' ') {
                    out.push(c);
                }
            }
            i = j.max(i + 1);
        }
        out.trim().to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_become_chinese_numerals() {
        assert_eq!(cardinal(0), "零");
        assert_eq!(cardinal(10), "十");
        assert_eq!(cardinal(11), "十一");
        assert_eq!(cardinal(20), "二十");
        assert_eq!(cardinal(105), "一百零五");
        assert_eq!(cardinal(110), "一百一十");
        assert_eq!(cardinal(2026), "二千零二十六");
        assert_eq!(cardinal(10000), "一万");
        assert_eq!(cardinal(100_000_000), "一亿");
        assert_eq!(cardinal(12_345), "一万二千三百四十五");
        assert_eq!(number_words("2026年10月27日"), "二零二六年十月二十七日");
        assert_eq!(number_words("增长50%，3.14"), "增长百分之五十，三点一四");
        assert_eq!(number_words("现在3:05"), "现在三点零五分");
        assert_eq!(number_words("¥100"), "一百元");
    }

    #[test]
    fn syllables_are_read_as_misakis_table_does() {
        assert_eq!(syllable_sounds("ni3").unwrap(), "ni↓");
        assert_eq!(syllable_sounds("hao3").unwrap(), "xau↓");
        assert_eq!(syllable_sounds("zhong1").unwrap(), "ꭧʊ→ŋ");
        assert_eq!(syllable_sounds("guo2").unwrap(), "kwo↗");
        assert_eq!(syllable_sounds("shi4").unwrap(), "ʂɨ↘");
        assert_eq!(syllable_sounds("si1").unwrap(), "sɨ→");
        assert_eq!(syllable_sounds("xue2").unwrap(), "ɕɥe↗");
        assert_eq!(syllable_sounds("jun1").unwrap(), "ʨy→n");
        assert_eq!(syllable_sounds("lv4").unwrap(), "ly↘");
        assert_eq!(syllable_sounds("nv3").unwrap(), "ny↓");
        assert_eq!(syllable_sounds("you3").unwrap(), "jou↓");
        assert_eq!(syllable_sounds("liu2").unwrap(), "ljou↗");
        assert_eq!(syllable_sounds("gui4").unwrap(), "kwei↘");
        assert_eq!(syllable_sounds("yuan2").unwrap(), "ɥɛ↗n");
        assert_eq!(syllable_sounds("wu3").unwrap(), "u↓");
        assert_eq!(syllable_sounds("de5").unwrap(), "tɤ");
        assert_eq!(syllable_sounds("er2").unwrap(), "ɚ↗");
    }

    #[test]
    fn words_are_cut_and_read_with_phrase_readings() {
        let chars: Vec<char> = "我喜欢吃苹果".chars().collect();
        let words = cut_words(&chars);
        assert_eq!(words.concat(), "我喜欢吃苹果");
        assert!(words.iter().any(|w| w == "喜欢") && words.iter().any(|w| w == "苹果"), "{words:?}");
        // 一不小心 has its own reading (yí bù ...), 银行 reads háng.
        assert_eq!(readings(&"一不小心".chars().collect::<Vec<_>>()), vec!["yi2", "bu4", "xiao3", "xin1"]);
        assert_eq!(readings(&"银行".chars().collect::<Vec<_>>()), vec!["yin2", "hang2"]);
    }

    #[test]
    fn a_sentence_comes_out_as_words_with_tone_arrows_and_punctuation() {
        let zh = ChinesePhonemizer::new(None);
        let out = zh.phonemize("你好，世界。");
        // Syllables of one word run together; words are separated by a space.
        assert_eq!(out, "ni↓xau↓, ʂɨ↘ʨje↘.");
        assert_eq!(zh.phonemize("我喜欢苹果"), "wo↓ ɕi↓xwa→n pʰi↗ŋkwo↓");
    }
}
