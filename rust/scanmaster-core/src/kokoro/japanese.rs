//! Japanese for Kokoro: a port of misaki's Japanese phonemiser (cutlet's
//! kana -> sound table, MIT; misaki, Apache-2.0) on top of a morphological
//! analyser that supplies the readings.
//!
//! The analyser sits behind [`JapaneseReader`] (ScanMaster uses vibrato with
//! the IPAdic dictionary); everything else is here and testable without it:
//! numbers, dates, times, money and percentages become kana, the analyser's
//! words are grouped the way they are spoken (a verb with its endings is one
//! word), kana become sounds, and Latin words go to the English phonemiser.

use super::g2p::KokoroG2P;
use super::japanese_table::KANA_SOUNDS;
use regex::{Captures, Regex};
use std::collections::HashMap;
use std::sync::{Arc, OnceLock};
use unicode_normalization::UnicodeNormalization;

/// One word found by the analyser.
#[derive(Debug, Clone, PartialEq)]
pub struct JaToken {
    pub surface: String,
    /// How the word is pronounced, in katakana (long vowels as ー); empty for a word the dictionary lacks.
    pub pronunciation: String,
    /// Part of speech and its first detail, in IPAdic's terms (名詞, 助詞, 動詞 / 自立, 接尾 ...).
    pub pos: String,
    pub pos_detail: String,
}

pub trait JapaneseReader: Send + Sync {
    fn analyse(&self, text: &str) -> Vec<JaToken>;
}

// ── Numbers as kana ────────────────────────────────────────────────────

const DIGITS: [&str; 10] = ["ゼロ", "いち", "に", "さん", "よん", "ご", "ろく", "なな", "はち", "きゅう"];

/// 1..=9999 in hiragana; `ones` replaces the reading of a final 4, 7 or 9 where a counter wants it (よ, しち, く).
fn below_10000(n: u32, standalone: bool, ones: Option<[&str; 3]>) -> String {
    let (th, h, t, o) = (n / 1000, n / 100 % 10, n / 10 % 10, n % 10);
    let mut out = String::new();
    match th {
        0 => {}
        1 => out.push_str(if standalone { "せん" } else { "いっせん" }),
        3 => out.push_str("さんぜん"),
        8 => out.push_str("はっせん"),
        d => {
            out.push_str(DIGITS[d as usize]);
            out.push_str("せん");
        }
    }
    match h {
        0 => {}
        1 => out.push_str("ひゃく"),
        3 => out.push_str("さんびゃく"),
        6 => out.push_str("ろっぴゃく"),
        8 => out.push_str("はっぴゃく"),
        d => {
            out.push_str(DIGITS[d as usize]);
            out.push_str("ひゃく");
        }
    }
    match t {
        0 => {}
        1 => out.push_str("じゅう"),
        d => {
            out.push_str(DIGITS[d as usize]);
            out.push_str("じゅう");
        }
    }
    if o > 0 {
        let word = match (o, ones) {
            (4, Some(r)) => r[0],
            (7, Some(r)) => r[1],
            (9, Some(r)) => r[2],
            _ => DIGITS[o as usize],
        };
        out.push_str(word);
    }
    out
}

/// A whole number in hiragana (up to nine digits; longer ones are read digit by digit).
fn number_kana(digits: &str, ones: Option<[&str; 3]>) -> String {
    let digits = digits.trim_start_matches('0');
    if digits.is_empty() {
        return "ゼロ".into();
    }
    if digits.len() > 9 {
        return digits.chars().filter_map(|c| c.to_digit(10)).map(|d| DIGITS[d as usize]).collect();
    }
    let n: u32 = digits.parse().unwrap_or(0);
    if n < 10_000 {
        return below_10000(n, true, ones);
    }
    let (oku, man, rest) = (n / 100_000_000, n / 10_000 % 10_000, n % 10_000);
    let mut out = String::new();
    if oku > 0 {
        out.push_str(&below_10000(oku, false, None));
        out.push_str("おく");
    }
    if man > 0 {
        out.push_str(&below_10000(man, false, None));
        out.push_str("まん");
    }
    if rest > 0 {
        out.push_str(&below_10000(rest, false, ones));
    }
    out
}

fn decimal_kana(text: &str) -> String {
    match text.split_once('.') {
        Some((whole, fraction)) => {
            let mut out = number_kana(whole, None);
            out.push_str("てん");
            for c in fraction.chars().filter_map(|c| c.to_digit(10)) {
                out.push_str(DIGITS[c as usize]);
            }
            out
        }
        None => number_kana(text, None),
    }
}

fn day_kana(d: u32) -> String {
    match d {
        1 => "ついたち".into(),
        2 => "ふつか".into(),
        3 => "みっか".into(),
        4 => "よっか".into(),
        5 => "いつか".into(),
        6 => "むいか".into(),
        7 => "なのか".into(),
        8 => "ようか".into(),
        9 => "ここのか".into(),
        10 => "とおか".into(),
        14 => "じゅうよっか".into(),
        20 => "はつか".into(),
        24 => "にじゅうよっか".into(),
        _ => format!("{}にち", number_kana(&d.to_string(), Some(["よん", "しち", "く"]))),
    }
}

fn month_kana(m: u32) -> String {
    let base = match m {
        4 => "し".to_string(),
        7 => "しち".to_string(),
        9 => "く".to_string(),
        other => number_kana(&other.to_string(), None),
    };
    format!("{base}がつ")
}

fn hour_kana(h: u32) -> String {
    format!("{}じ", number_kana(&h.to_string(), Some(["よ", "しち", "く"])))
}

fn minute_kana(m: u32) -> String {
    let (tens, ones) = (m / 10, m % 10);
    let head = if tens == 0 { String::new() } else { format!("{}じゅう", if tens == 1 { "" } else { DIGITS[tens as usize] }) };
    let tail = match ones {
        0 => return if tens == 0 { "ぜろふん".into() } else { format!("{}っぷん", head.trim_end_matches("う")) },
        1 => "いっぷん",
        2 => "にふん",
        3 => "さんぷん",
        4 => "よんぷん",
        5 => "ごふん",
        6 => "ろっぷん",
        7 => "ななふん",
        8 => "はっぷん",
        _ => "きゅうふん",
    };
    format!("{head}{tail}")
}

fn hira_to_kata(text: &str) -> String {
    text.chars().map(|c| if ('\u{3041}'..='\u{3096}').contains(&c) { char::from_u32(c as u32 + 0x60).unwrap_or(c) } else { c }).collect()
}

fn kata_to_hira(text: &str) -> String {
    text.chars().map(|c| if ('\u{30A1}'..='\u{30F6}').contains(&c) { char::from_u32(c as u32 - 0x60).unwrap_or(c) } else { c }).collect()
}

fn re(cell: &'static OnceLock<Regex>, pattern: &str) -> &'static Regex {
    cell.get_or_init(|| Regex::new(pattern).expect("a valid pattern"))
}

/// The text with its numbers, dates, times, money and percentages written in katakana.
fn normalize(text: &str) -> String {
    static WAVE: OnceLock<Regex> = OnceLock::new();
    static CLOCK: OnceLock<Regex> = OnceLock::new();
    static YEAR: OnceLock<Regex> = OnceLock::new();
    static MONTH: OnceLock<Regex> = OnceLock::new();
    static DAY: OnceLock<Regex> = OnceLock::new();
    static HOUR: OnceLock<Regex> = OnceLock::new();
    static MINUTE: OnceLock<Regex> = OnceLock::new();
    static YEN: OnceLock<Regex> = OnceLock::new();
    static PERCENT: OnceLock<Regex> = OnceLock::new();
    static NUMBER: OnceLock<Regex> = OnceLock::new();
    let mut t = text.to_string();
    for (from, to) in [('ㇰ', 'ク'), ('ㇱ', 'シ'), ('ㇲ', 'ス'), ('ㇳ', 'ト'), ('ㇴ', 'ヌ'), ('ㇵ', 'ハ'), ('ㇶ', 'ヒ'), ('ㇷ', 'フ'), ('ㇸ', 'ヘ'), ('ㇹ', 'ホ'), ('ㇺ', 'ム'), ('ㇻ', 'ラ'), ('ㇼ', 'リ'), ('ㇽ', 'ル'), ('ㇾ', 'レ'), ('ㇿ', 'ロ')] {
        t = t.replace(from, &to.to_string());
    }
    t = re(&WAVE, r"[〜～](\d)").replace_all(&t, "から$1").into_owned();
    t = t.nfkc().collect();
    let kata = |s: String| hira_to_kata(&s);
    // 3:45 -> 3時45分
    t = re(&CLOCK, r"(\d{1,2}):(\d{2})").replace_all(&t, |c: &Captures| {
        let (h, m): (u32, u32) = (c[1].parse().unwrap_or(0), c[2].parse().unwrap_or(0));
        if m == 0 { kata(hour_kana(h)) } else { kata(format!("{}{}", hour_kana(h), minute_kana(m))) }
    }).into_owned();
    t = re(&YEAR, r"(\d{1,9})年").replace_all(&t, |c: &Captures| kata(format!("{}ねん", number_kana(&c[1], Some(["よ", "しち", "く"]))))).into_owned();
    t = re(&MONTH, r"(\d{1,2})月").replace_all(&t, |c: &Captures| match c[1].parse::<u32>() {
        Ok(m) if (1..=12).contains(&m) => kata(month_kana(m)),
        _ => c[0].to_string(),
    }).into_owned();
    t = re(&DAY, r"(\d{1,2})日").replace_all(&t, |c: &Captures| match c[1].parse::<u32>() {
        Ok(d) if (1..=31).contains(&d) => kata(day_kana(d)),
        _ => c[0].to_string(),
    }).into_owned();
    t = re(&HOUR, r"(\d{1,2})時").replace_all(&t, |c: &Captures| kata(hour_kana(c[1].parse().unwrap_or(0)))).into_owned();
    t = re(&MINUTE, r"(\d{1,2})分").replace_all(&t, |c: &Captures| kata(minute_kana(c[1].parse().unwrap_or(0)))).into_owned();
    t = re(&YEN, r"(\d[\d,]*)円").replace_all(&t, |c: &Captures| kata(format!("{}えん", number_kana(&c[1].replace(',', ""), Some(["よ", "なな", "きゅう"]))))).into_owned();
    t = re(&PERCENT, r"(\d[\d,]*(?:\.\d+)?)%").replace_all(&t, |c: &Captures| format!("{}パーセント", kata(decimal_kana(&c[1].replace(',', ""))))).into_owned();
    t = re(&NUMBER, r"\d[\d,]*(?:\.\d+)?").replace_all(&t, |c: &Captures| format!(" {} ", kata(decimal_kana(&c[0].replace(',', ""))))).into_owned();
    t
}

// ── Kana to sounds ─────────────────────────────────────────────────────

fn table() -> &'static HashMap<String, &'static str> {
    static TABLE: OnceLock<HashMap<String, &'static str>> = OnceLock::new();
    TABLE.get_or_init(|| KANA_SOUNDS.iter().map(|(k, v)| (k.to_string(), *v)).collect())
}

const SUTEGANA: &str = "ゃゅょぁぃぅぇぉ";
const ODORI: &str = "〃々ゝゞヽ";

fn add_dakuten(c: char) -> Option<char> {
    let plain: Vec<char> = "かきくけこさしすせそたちつてとはひふへほ".chars().collect();
    let voiced: Vec<char> = "がぎぐげござじずぜぞだぢづでどばびぶべぼ".chars().collect();
    plain.iter().position(|&p| p == c).map(|i| voiced[i])
}

fn single_mapping(pk: Option<char>, kk: char, nk: Option<char>) -> String {
    let table = table();
    let lookup = |s: &str| table.get(s).copied();
    if ODORI.contains(kk) {
        return match kk {
            'ゝ' | 'ヽ' => pk.map(|p| p.to_string()).unwrap_or_default(),
            'ゞ' => pk.and_then(add_dakuten).and_then(|v| lookup(&v.to_string())).unwrap_or("").to_string(),
            _ => String::new(),
        };
    }
    if let Some(p) = pk {
        if let Some(s) = lookup(&format!("{p}{kk}")) {
            return s.to_string();
        }
    }
    if let Some(n) = nk {
        if lookup(&format!("{kk}{n}")).is_some() {
            return String::new();
        }
        if SUTEGANA.contains(n) {
            if kk == 'っ' {
                return String::new();
            }
            if let (Some(a), Some(b)) = (lookup(&kk.to_string()), lookup(&n.to_string())) {
                let mut chars: Vec<char> = a.chars().collect();
                chars.pop();
                return chars.into_iter().collect::<String>() + b;
            }
        }
    }
    if SUTEGANA.contains(kk) {
        return String::new();
    }
    match kk {
        'ー' => "ː".into(),
        'っ' => "ʔ".into(),
        'ん' => {
            let next = nk.and_then(|n| lookup(&n.to_string()));
            match next {
                Some(s) if s.starts_with(['m', 'p', 'b']) => "m".into(),
                Some(s) if s.starts_with(['k', 'ɡ']) => "ŋ".into(),
                Some(s) if s.starts_with("ɲ") || s.starts_with("ʨ") || s.starts_with("ʥ") => "ɲ".into(),
                Some(s) if s.starts_with(['n', 't', 'd', 'ɾ', 'z']) => "n".into(),
                _ => "ɴ".into(),
            }
        }
        other => lookup(&other.to_string()).unwrap_or("").to_string(),
    }
}

fn hiragana_to_sounds(hira: &str) -> String {
    let chars: Vec<char> = hira.chars().collect();
    let mut out = String::new();
    for i in 0..chars.len() {
        out.push_str(&single_mapping(if i > 0 { Some(chars[i - 1]) } else { None }, chars[i], chars.get(i + 1).copied()));
    }
    out
}

// ── Words ──────────────────────────────────────────────────────────────

fn is_kana(c: char) -> bool {
    ('\u{3041}'..='\u{30FF}').contains(&c) || c == 'ー'
}

/// Whether `token` is spoken as part of the word before it: endings, auxiliaries, counters, the "te" form.
fn joins_previous(token: &JaToken, previous: &JaToken) -> bool {
    if previous.pos == "接頭詞" {
        return true;
    }
    match token.pos.as_str() {
        "助動詞" => true,
        "動詞" => token.pos_detail == "非自立" || token.pos_detail == "接尾",
        "形容詞" => token.pos_detail == "非自立" || token.pos_detail == "接尾",
        "名詞" => token.pos_detail == "接尾" && !matches!(token.surface.as_str(), "さん" | "君" | "くん" | "ちゃん" | "様" | "さま" | "氏"),
        "助詞" => token.pos_detail == "接続助詞" && matches!(token.surface.as_str(), "て" | "で" | "ば" | "ながら" | "たり" | "つつ"),
        _ => false,
    }
}

pub struct JapanesePhonemizer {
    reader: Arc<dyn JapaneseReader>,
    english: Option<KokoroG2P>,
}

impl JapanesePhonemizer {
    /// `english` says the Latin words inside Japanese text; without it they are left as they are.
    pub fn new(reader: Arc<dyn JapaneseReader>, english: Option<KokoroG2P>) -> Self {
        Self { reader, english }
    }

    pub fn phonemize(&self, text: &str) -> String {
        let text = normalize(text);
        let tokens = self.reader.analyse(&text);
        // Group the analyser's words the way they are spoken.
        let mut groups: Vec<Vec<&JaToken>> = Vec::new();
        for token in &tokens {
            if token.surface.trim().is_empty() {
                continue;
            }
            match groups.last_mut() {
                Some(group) if group.last().is_some_and(|prev| joins_previous(token, prev)) => group.push(token),
                _ => groups.push(vec![token]),
            }
        }
        // (sounds, space after)
        let mut out: Vec<(String, bool)> = Vec::new();
        for group in groups {
            let surface: String = group.iter().map(|t| t.surface.as_str()).collect();
            let sounds = self.group_sounds(&group, &surface);
            if sounds.is_empty() {
                continue;
            }
            let first = surface.chars().next().unwrap_or(' ');
            let opener = matches!(first, '「' | '『' | '«' | '“') || sounds == "(" || sounds == "[";
            let closer = matches!(first, '」' | '』' | '»' | '”') || sounds.chars().all(|c| ").]?!,:;…".contains(c));
            if opener {
                if let Some(prev) = out.last_mut() {
                    prev.1 = true;
                }
                out.push((sounds, false));
            } else if closer {
                if let Some(prev) = out.last_mut() {
                    prev.1 = false;
                }
                out.push((sounds, true));
            } else if sounds == " " {
                out.push((sounds, false));
            } else {
                out.push((sounds, true));
            }
        }
        let joined: String = out.iter().map(|(s, space)| format!("{s}{}", if *space { " " } else { "" })).collect();
        let collapsed = joined.split_whitespace().collect::<Vec<_>>().join(" ");
        // A pause (ʔ) takes no spaces beside it.
        let mut result = String::with_capacity(collapsed.len());
        let chars: Vec<char> = collapsed.chars().collect();
        for (i, &c) in chars.iter().enumerate() {
            if c == ' ' {
                let before = i.checked_sub(1).map(|j| chars[j]);
                let after = chars.get(i + 1).copied();
                let after_stop = before.is_some_and(|b| !"!\",.:;?»—…”".contains(b)) && after == Some('ʔ');
                let before_stop = before == Some('ʔ') && after.is_some_and(|a| !"\"«“".contains(a));
                if after_stop || before_stop {
                    continue;
                }
            }
            result.push(c);
        }
        result
    }

    fn group_sounds(&self, group: &[&JaToken], surface: &str) -> String {
        // Latin text (English words, codes): said in English.
        if surface.is_ascii() {
            if surface.chars().any(|c| c.is_ascii_alphabetic()) {
                return match &self.english {
                    Some(g2p) => g2p.phonemize(surface).trim().to_string(),
                    None => surface.to_string(),
                };
            }
            return surface.to_string();
        }
        // Words the dictionary reads, kana as they are written; anything else (an unknown kanji word) is left out.
        let mut kana = String::new();
        for token in group {
            if token.pos == "記号" || token.surface.chars().all(|c| !c.is_alphanumeric() && !is_kana(c)) {
                // Punctuation and symbols keep their own sound.
                for c in token.surface.chars() {
                    let key = c.to_string();
                    kana.push_str(table().get(&key).copied().unwrap_or(&key));
                }
            } else if !token.pronunciation.is_empty() {
                kana.push_str(&token.pronunciation);
            } else if token.surface.chars().all(is_kana) {
                kana.push_str(&token.surface);
            }
        }
        if kana.chars().all(|c| !is_kana(c)) {
            return kana;
        }
        hiragana_to_sounds(&kata_to_hira(&kana))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tok(surface: &str, pron: &str, pos: &str, detail: &str) -> JaToken {
        JaToken { surface: surface.into(), pronunciation: pron.into(), pos: pos.into(), pos_detail: detail.into() }
    }

    /// Answers with fixed tokens, in place of a dictionary.
    struct Fixed(Vec<JaToken>);
    impl JapaneseReader for Fixed {
        fn analyse(&self, _: &str) -> Vec<JaToken> {
            self.0.clone()
        }
    }

    fn say(tokens: Vec<JaToken>) -> String {
        JapanesePhonemizer::new(Arc::new(Fixed(tokens)), None).phonemize("x")
    }

    #[test]
    fn numbers_are_read_in_kana() {
        assert_eq!(number_kana("0", None), "ゼロ");
        assert_eq!(number_kana("10", None), "じゅう");
        assert_eq!(number_kana("27", None), "にじゅうなな");
        assert_eq!(number_kana("300", None), "さんびゃく");
        assert_eq!(number_kana("1000", None), "せん");
        assert_eq!(number_kana("2026", None), "にせんにじゅうろく");
        assert_eq!(number_kana("10000", None), "いちまん");
        assert_eq!(number_kana("11000", None), "いちまんいっせん");
        assert_eq!(number_kana("123456789", None), "いちおくにせんさんびゃくよんじゅうごまんろくせんななひゃくはちじゅうきゅう");
        assert_eq!(decimal_kana("3.14"), "さんてんいちよん");
    }

    #[test]
    fn dates_times_money_and_percentages_have_their_own_readings() {
        assert_eq!(normalize("2024年"), hira_to_kata("にせんにじゅうよねん"));
        assert_eq!(normalize("10月27日"), hira_to_kata("じゅうがつにじゅうしちにち"));
        assert_eq!(normalize("4月1日"), hira_to_kata("しがつついたち"));
        assert_eq!(normalize("3:45"), hira_to_kata("さんじよんじゅうごふん"));
        assert_eq!(normalize("9時"), hira_to_kata("くじ"));
        assert_eq!(normalize("100円"), hira_to_kata("ひゃくえん"));
        assert_eq!(normalize("50%"), format!("{}パーセント", hira_to_kata("ごじゅう")));
    }

    #[test]
    fn kana_become_the_sounds_of_the_japanese_voices() {
        assert_eq!(hiragana_to_sounds("こんにちは"), "koɲɲiʨiha");
        assert_eq!(hiragana_to_sounds("きょう"), "kʲoɯ");
        assert_eq!(hiragana_to_sounds("きっぷ"), "kʲiʔpɯ");
        assert_eq!(hiragana_to_sounds("とうきょう"), "toɯkʲoɯ");
        assert_eq!(hiragana_to_sounds("かんぱい"), "kampai");
        assert_eq!(hiragana_to_sounds("こーひー"), "koːçiː");
    }

    #[test]
    fn a_verb_with_its_endings_is_one_word_and_particles_stand_apart() {
        let out = say(vec![
            tok("私", "ワタシ", "名詞", "代名詞"),
            tok("は", "ワ", "助詞", "係助詞"),
            tok("食べ", "タベ", "動詞", "自立"),
            tok("まし", "マシ", "助動詞", "*"),
            tok("た", "タ", "助動詞", "*"),
            tok("。", "。", "記号", "句点"),
        ]);
        assert_eq!(out, "βataɕi βa tabemaɕita.");
    }

    #[test]
    fn a_word_the_dictionary_lacks_is_left_out_and_latin_text_is_kept() {
        let out = say(vec![tok("猫", "ネコ", "名詞", "一般"), tok("鱸", "", "名詞", "一般"), tok("OK", "", "名詞", "固有名詞")]);
        assert_eq!(out, "neko OK");
    }

    #[test]
    fn quotes_and_commas_take_the_right_spaces() {
        let out = say(vec![
            tok("彼", "カレ", "名詞", "代名詞"),
            tok("は", "ワ", "助詞", "係助詞"),
            tok("「", "「", "記号", "括弧開"),
            tok("はい", "ハイ", "感動詞", "*"),
            tok("」", "」", "記号", "括弧閉"),
            tok("、", "、", "記号", "読点"),
            tok("と", "ト", "助詞", "格助詞"),
        ]);
        assert_eq!(out, "kaɾe βa “hai”, to");
    }
}
