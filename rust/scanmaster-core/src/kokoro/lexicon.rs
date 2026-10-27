//! Direct port of `KokoroLexicon.cs` (misaki/en.py's `Lexicon` class, US
//! English only - GB support and the spaCy "trf"/"sm" split are out of
//! scope, matching the C# original).

use super::lexicon_data::LexiconEntry;
use super::number_words;
use super::token::{KokoroToken, KokoroTokenContext};
use regex::Regex;
use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

pub const PRIMARY_STRESS: char = 'ˈ';
pub const SECONDARY_STRESS: char = 'ˌ';

fn stresses() -> &'static HashSet<char> {
    static SET: OnceLock<HashSet<char>> = OnceLock::new();
    SET.get_or_init(|| ['ˌ', 'ˈ'].into_iter().collect())
}

pub fn vowels() -> &'static HashSet<char> {
    static SET: OnceLock<HashSet<char>> = OnceLock::new();
    SET.get_or_init(|| "AIOQWYaiuæɑɒɔəɛɜɪʊʌᵻ".chars().collect())
}

pub fn consonants() -> &'static HashSet<char> {
    static SET: OnceLock<HashSet<char>> = OnceLock::new();
    SET.get_or_init(|| "bdfhjklmnpstvwzðŋɡɹɾʃʒʤʧθ".chars().collect())
}

fn us_taus() -> &'static HashSet<char> {
    static SET: OnceLock<HashSet<char>> = OnceLock::new();
    SET.get_or_init(|| "AIOWYiuæɑəɛɪɹʊʌ".chars().collect())
}

/// Direct port of misaki/en.py's `apply_stress` - moves/clears stress
/// marks per the numeric "stress" hint.
pub fn apply_stress(ps: Option<&str>, stress: Option<f64>) -> String {
    let ps = match ps {
        Some(p) => p,
        None => return String::new(),
    };

    fn restress(s: &str) -> String {
        let chars: Vec<char> = s.chars().collect();
        let mut keys: Vec<f64> = (0..chars.len()).map(|i| i as f64).collect();
        for i in 0..chars.len() {
            if !stresses().contains(&chars[i]) {
                continue;
            }
            let j = chars.iter().enumerate().skip(i).find(|(_, c)| vowels().contains(c)).map(|(k, _)| k);
            if let Some(j) = j {
                keys[i] = j as f64 - 0.5;
            }
        }
        let mut idx: Vec<usize> = (0..chars.len()).collect();
        idx.sort_by(|&a, &b| keys[a].partial_cmp(&keys[b]).unwrap());
        idx.into_iter().map(|i| chars[i]).collect()
    }

    let s = match stress {
        None => return ps.to_string(),
        Some(s) => s,
    };

    if s < -1.0 {
        return ps.replace([PRIMARY_STRESS, SECONDARY_STRESS], "");
    }
    if s == -1.0 || ((s == 0.0 || s == -0.5) && ps.contains(PRIMARY_STRESS)) {
        return ps.replace(SECONDARY_STRESS, "").replace(PRIMARY_STRESS, &SECONDARY_STRESS.to_string());
    }
    if (s == 0.0 || s == 0.5 || s == 1.0) && !ps.chars().any(|c| stresses().contains(&c)) {
        if !ps.chars().any(|c| vowels().contains(&c)) {
            return ps.to_string();
        }
        return restress(&format!("{SECONDARY_STRESS}{ps}"));
    }
    if s >= 1.0 && !ps.contains(PRIMARY_STRESS) && ps.contains(SECONDARY_STRESS) {
        return ps.replace(SECONDARY_STRESS, &PRIMARY_STRESS.to_string());
    }
    if s > 1.0 && !ps.chars().any(|c| stresses().contains(&c)) {
        if !ps.chars().any(|c| vowels().contains(&c)) {
            return ps.to_string();
        }
        return restress(&format!("{PRIMARY_STRESS}{ps}"));
    }
    ps.to_string()
}

fn vs_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)^vs\.?$").unwrap())
}

fn suffix_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"[a-z']+$").unwrap())
}

// A real backreference (`\1`), which the plain `regex` crate does not
// support at all (confirmed the same way `fancy_regex` was already pulled
// in for `token.rs`'s lookahead needs - tried it first, hit a genuine
// "backreferences are not supported" parse error) - `fancy-regex` again.
fn double_consonant_ing_re() -> &'static fancy_regex::Regex {
    static RE: OnceLock<fancy_regex::Regex> = OnceLock::new();
    RE.get_or_init(|| fancy_regex::Regex::new(r"([bcdgklmnprstvxz])\1ing$|cking$").unwrap())
}

pub struct KokoroLexicon {
    golds: HashMap<String, LexiconEntry>,
    silvers: HashMap<String, LexiconEntry>,
    /// British English: other suffix sounds (-es, -ed, -ing), no flapped t.
    british: bool,
}

fn currencies() -> &'static HashMap<&'static str, (&'static str, &'static str)> {
    static MAP: OnceLock<HashMap<&'static str, (&'static str, &'static str)>> = OnceLock::new();
    MAP.get_or_init(|| HashMap::from([("$", ("dollar", "cent")), ("£", ("pound", "pence")), ("€", ("euro", "cent"))]))
}

fn ordinals() -> &'static HashSet<&'static str> {
    static SET: OnceLock<HashSet<&'static str>> = OnceLock::new();
    SET.get_or_init(|| ["st", "nd", "rd", "th"].into_iter().collect())
}

fn add_symbols() -> &'static HashMap<&'static str, &'static str> {
    static MAP: OnceLock<HashMap<&'static str, &'static str>> = OnceLock::new();
    MAP.get_or_init(|| HashMap::from([(".", "dot"), ("/", "slash")]))
}

fn symbols() -> &'static HashMap<&'static str, &'static str> {
    static MAP: OnceLock<HashMap<&'static str, &'static str>> = OnceLock::new();
    MAP.get_or_init(|| HashMap::from([("%", "percent"), ("&", "and"), ("+", "plus"), ("@", "at")]))
}

fn lexicon_ords() -> &'static HashSet<u32> {
    static SET: OnceLock<HashSet<u32>> = OnceLock::new();
    SET.get_or_init(|| {
        let mut s: HashSet<u32> = HashSet::new();
        s.insert(39);
        s.insert(45);
        s.extend(65..91);
        s.extend(97..123);
        s
    })
}

impl KokoroLexicon {
    pub fn new(golds: HashMap<String, LexiconEntry>, silvers: HashMap<String, LexiconEntry>) -> Self {
        Self { golds, silvers, british: false }
    }

    /// The lexicon for British English (misaki's `gb_*` dictionaries).
    pub fn new_british(golds: HashMap<String, LexiconEntry>, silvers: HashMap<String, LexiconEntry>) -> Self {
        Self { golds, silvers, british: true }
    }

    pub fn get_nnp(&self, word: &str) -> (Option<String>, i32) {
        let mut letters = String::new();
        for c in word.chars() {
            if !c.is_alphabetic() {
                continue;
            }
            let key = c.to_uppercase().to_string();
            match self.golds.get(&key) {
                Some(LexiconEntry::Simple(s)) => letters.push_str(s),
                _ => return (None, 0),
            }
        }
        let joined = apply_stress(Some(&letters), Some(0.0));
        let last_secondary = joined.rfind(SECONDARY_STRESS);
        match last_secondary {
            None => (Some(joined), 3),
            Some(byte_idx) => {
                let before = &joined[..byte_idx];
                let after = &joined[byte_idx + SECONDARY_STRESS.len_utf8()..];
                (Some(format!("{before}{PRIMARY_STRESS}{after}")), 3)
            }
        }
    }

    fn get_special_case(&self, word: &str, tag: &str, ctx: &KokoroTokenContext) -> (Option<String>, i32) {
        if tag == "ADD" {
            if let Some(&sym) = add_symbols().get(word) {
                return self.lookup(sym, None, Some(-0.5), Some(ctx));
            }
        }
        if let Some(&sym) = symbols().get(word) {
            return self.lookup(sym, None, None, Some(ctx));
        }
        let trimmed = word.trim_matches('.');
        if trimmed.contains('.')
            && word.replace('.', "").chars().all(|c| c.is_alphabetic())
            && word.split('.').max_by_key(|s| s.len()).map(|s| s.len()).unwrap_or(0) < 3
        {
            return self.get_nnp(word);
        }
        if word == "a" || (word == "A" && tag == "DT") {
            return (Some("ə".to_string()), 4);
        }
        if word == "I" && tag == "PRP" {
            return (Some(format!("{SECONDARY_STRESS}I")), 4);
        }
        if word == "to" || word == "To" || (word == "TO" && tag == "TO") {
            if ctx.future_vowel.is_none() {
                let ps = match self.golds.get("to") {
                    Some(LexiconEntry::Simple(s)) => Some(s.clone()),
                    _ => None,
                };
                return (ps, 4);
            }
            return (Some(if ctx.future_vowel == Some(false) { "tə".to_string() } else { "tʊ".to_string() }), 4);
        }
        if word == "the" || word == "The" || (word == "THE" && tag == "DT") {
            return (Some(if ctx.future_vowel == Some(true) { "ði".to_string() } else { "ðə".to_string() }), 4);
        }
        if tag == "IN" && vs_re().is_match(word) {
            return self.lookup("versus", None, None, Some(ctx));
        }
        (None, 0)
    }

    fn get_parent_tag(tag: &str) -> String {
        if tag.starts_with("VB") {
            return "VERB".to_string();
        }
        if tag.starts_with("NN") {
            return "NOUN".to_string();
        }
        if tag.starts_with("ADV") || tag.starts_with("RB") {
            return "ADV".to_string();
        }
        if tag.starts_with("ADJ") || tag.starts_with("JJ") {
            return "ADJ".to_string();
        }
        tag.to_string()
    }

    pub fn is_known(&self, word: &str, _tag: &str) -> bool {
        if self.golds.contains_key(word) || symbols().contains_key(word) || self.silvers.contains_key(word) {
            return true;
        }
        if !word.chars().all(|c| c.is_alphabetic()) || !word.chars().all(|c| lexicon_ords().contains(&(c as u32))) {
            return false;
        }
        if word.chars().count() == 1 {
            return true;
        }
        if word == word.to_uppercase() && self.golds.contains_key(&word.to_lowercase()) {
            return true;
        }
        let rest: String = word.chars().skip(1).collect();
        rest == rest.to_uppercase()
    }

    pub fn lookup(
        &self,
        word: &str,
        tag: Option<&str>,
        stress: Option<f64>,
        ctx: Option<&KokoroTokenContext>,
    ) -> (Option<String>, i32) {
        let mut word = word.to_string();
        let mut is_nnp: Option<bool> = None;
        if word == word.to_uppercase() && !self.golds.contains_key(&word) {
            word = word.to_lowercase();
            is_nnp = Some(tag == Some("NNP"));
        }

        let mut entry: Option<&LexiconEntry> = None;
        let mut rating = 4;
        if let Some(g) = self.golds.get(&word) {
            entry = Some(g);
        }
        if entry.is_none() && is_nnp != Some(true) {
            if let Some(sv) = self.silvers.get(&word) {
                entry = Some(sv);
                rating = 3;
            }
        }

        let mut ps: Option<String> = None;
        if let Some(e) = entry {
            match e {
                LexiconEntry::Tagged(t) => {
                    let mut key = tag.unwrap_or("").to_string();
                    let future_vowel_none = ctx.map(|c| c.future_vowel.is_none()).unwrap_or(true);
                    if future_vowel_none && t.contains_key("None") {
                        key = "None".to_string();
                    } else if !t.contains_key(&key) {
                        key = Self::get_parent_tag(&key);
                    }
                    ps = t.get(&key).cloned().flatten().or_else(|| t.get("DEFAULT").cloned().flatten());
                }
                LexiconEntry::Simple(s) => ps = Some(s.clone()),
            }
        }

        if ps.is_none() || (is_nnp == Some(true) && !ps.as_deref().map(|p| p.contains(PRIMARY_STRESS)).unwrap_or(false))
        {
            let (nnp_ps, nnp_rating) = self.get_nnp(&word);
            if nnp_ps.is_some() {
                return (nnp_ps, nnp_rating);
            }
        }
        (Some(apply_stress(ps.as_deref(), stress)), rating)
    }

    fn s_verb(&self, stem: Option<&str>) -> Option<String> {
        let stem = stem?;
        if stem.is_empty() {
            return None;
        }
        let last = stem.chars().last().unwrap();
        if "ptkfθ".contains(last) {
            return Some(format!("{stem}s"));
        }
        if "szʃʒʧʤ".contains(last) {
            return Some(format!("{stem}{}z", if self.british { 'ɪ' } else { 'ᵻ' }));
        }
        Some(format!("{stem}z"))
    }

    pub fn stem_s(&self, word: &str, tag: &str, stress: Option<f64>, ctx: &KokoroTokenContext) -> (Option<String>, i32) {
        let chars: Vec<char> = word.chars().collect();
        let n = chars.len();
        let stem: Option<String> = if n > 1 && word.ends_with('s') && !word.ends_with("ss") && self.is_known(&chars[..n - 1].iter().collect::<String>(), tag) {
            Some(chars[..n - 1].iter().collect())
        } else if (word.ends_with("'s") || (n > 4 && word.ends_with("es"))) && self.is_known(&chars[..n - 2].iter().collect::<String>(), tag) {
            Some(chars[..n - 2].iter().collect())
        } else if n > 4 && word.ends_with("ies") && self.is_known(&format!("{}y", chars[..n - 3].iter().collect::<String>()), tag) {
            Some(format!("{}y", chars[..n - 3].iter().collect::<String>()))
        } else {
            None
        };
        let Some(stem) = stem else { return (None, 0) };
        let (stem_ps, rating) = self.lookup(&stem, Some(tag), stress, Some(ctx));
        (self.s_verb(stem_ps.as_deref()), rating)
    }

    fn ed_verb(&self, stem: Option<&str>) -> Option<String> {
        let stem = stem?;
        if stem.is_empty() {
            return None;
        }
        let chars: Vec<char> = stem.chars().collect();
        let last = *chars.last().unwrap();
        if "pkfθʃsʧ".contains(last) {
            return Some(format!("{stem}t"));
        }
        if last == 'd' {
            return Some(format!("{stem}{}d", if self.british { 'ɪ' } else { 'ᵻ' }));
        }
        if last != 't' {
            return Some(format!("{stem}d"));
        }
        if self.british || chars.len() < 2 {
            return Some(format!("{stem}ɪd"));
        }
        if us_taus().contains(&chars[chars.len() - 2]) {
            let without_last: String = chars[..chars.len() - 1].iter().collect();
            return Some(format!("{without_last}ɾᵻd"));
        }
        Some(format!("{stem}ᵻd"))
    }

    pub fn stem_ed(&self, word: &str, tag: &str, stress: Option<f64>, ctx: &KokoroTokenContext) -> (Option<String>, i32) {
        let chars: Vec<char> = word.chars().collect();
        let n = chars.len();
        let stem: Option<String> = if word.ends_with('d') && !word.ends_with("dd") && n >= 1 && self.is_known(&chars[..n - 1].iter().collect::<String>(), tag) {
            Some(chars[..n - 1].iter().collect())
        } else if word.ends_with("ed") && !word.ends_with("eed") && n >= 2 && self.is_known(&chars[..n - 2].iter().collect::<String>(), tag) {
            Some(chars[..n - 2].iter().collect())
        } else {
            None
        };
        let Some(stem) = stem else { return (None, 0) };
        let (stem_ps, rating) = self.lookup(&stem, Some(tag), stress, Some(ctx));
        (self.ed_verb(stem_ps.as_deref()), rating)
    }

    fn ing_verb(&self, stem: Option<&str>) -> Option<String> {
        let stem = stem?;
        if stem.is_empty() {
            return None;
        }
        let chars: Vec<char> = stem.chars().collect();
        if self.british {
            if matches!(chars.last(), Some('ə' | 'ː')) {
                return None;
            }
        } else if chars.len() > 1 && *chars.last().unwrap() == 't' && us_taus().contains(&chars[chars.len() - 2]) {
            let without_last: String = chars[..chars.len() - 1].iter().collect();
            return Some(format!("{without_last}ɾɪŋ"));
        }
        Some(format!("{stem}ɪŋ"))
    }

    pub fn stem_ing(&self, word: &str, tag: &str, stress: Option<f64>, ctx: &KokoroTokenContext) -> (Option<String>, i32) {
        let chars: Vec<char> = word.chars().collect();
        let n = chars.len();
        let stem: Option<String> = if word.ends_with("ing") && n >= 3 && self.is_known(&chars[..n - 3].iter().collect::<String>(), tag) {
            Some(chars[..n - 3].iter().collect())
        } else if word.ends_with("ing") && n >= 3 && self.is_known(&format!("{}e", chars[..n - 3].iter().collect::<String>()), tag) {
            Some(format!("{}e", chars[..n - 3].iter().collect::<String>()))
        } else if double_consonant_ing_re().is_match(word).unwrap_or(false) && n >= 4 && self.is_known(&chars[..n - 4].iter().collect::<String>(), tag) {
            Some(chars[..n - 4].iter().collect())
        } else {
            None
        };
        let Some(stem) = stem else { return (None, 0) };
        let (stem_ps, rating) = self.lookup(&stem, Some(tag), stress, Some(ctx));
        (self.ing_verb(stem_ps.as_deref()), rating)
    }

    pub fn get_word(&self, word: &str, tag: &str, stress: Option<f64>, ctx: &KokoroTokenContext) -> (Option<String>, i32) {
        let (special, special_rating) = self.get_special_case(word, tag, ctx);
        if special.is_some() {
            return (special, special_rating);
        }
        if self.is_known(word, tag) {
            return self.lookup(word, Some(tag), stress, Some(ctx));
        }
        if let Some(stripped) = word.strip_suffix("s'") {
            let candidate = format!("{stripped}'s");
            if self.is_known(&candidate, tag) {
                return self.lookup(&candidate, Some(tag), stress, Some(ctx));
            }
        }
        if let Some(candidate) = word.strip_suffix('\'') {
            if self.is_known(candidate, tag) {
                return self.lookup(candidate, Some(tag), stress, Some(ctx));
            }
        }

        let (s, r1) = self.stem_s(word, tag, stress, ctx);
        if s.is_some() {
            return (s, r1);
        }
        let (ed, r2) = self.stem_ed(word, tag, stress, ctx);
        if ed.is_some() {
            return (ed, r2);
        }
        let (ing, r3) = self.stem_ing(word, tag, Some(stress.unwrap_or(0.5)), ctx);
        if ing.is_some() {
            return (ing, r3);
        }
        (None, 0)
    }

    fn is_currency_amount(word: &str) -> bool {
        if !word.contains('.') {
            return true;
        }
        if word.matches('.').count() > 1 {
            return false;
        }
        let cents = word.split('.').nth(1).unwrap_or("");
        cents.len() < 3 || cents.chars().all(|c| c == '0')
    }

    /// Simplified from misaki's `get_number`: handles cardinals, ordinals,
    /// simple currency amounts, and plain digit sequences.
    pub fn get_number(&self, word: &str, currency: Option<&str>, is_head: bool, _num_flags: &str) -> (Option<String>, i32) {
        let suffix_m = suffix_re().find(word);
        let suffix: Option<String> = suffix_m.map(|m| m.as_str().to_string());
        let core_end = suffix.as_ref().map(|s| word.len() - s.len()).unwrap_or(word.len());
        let mut core = word[..core_end].to_string();

        let mut result: Vec<(Option<String>, i32)> = Vec::new();
        let mut negative = false;
        if let Some(stripped) = core.strip_prefix('-') {
            negative = true;
            core = stripped.to_string();
        }

        let add_words = |result: &mut Vec<(Option<String>, i32)>, phrase: &str| {
            for w in phrase.split(' ').filter(|s| !s.is_empty()) {
                result.push(self.lookup(w, None, if w == "point" { Some(-2.0) } else { None }, None));
            }
        };

        if negative {
            result.push(self.lookup("minus", None, None, None));
        }

        if let Some(cur) = currency.filter(|c| currencies().contains_key(*c) && Self::is_currency_amount(&core)) {
            let core_no_commas = core.replace(',', "");
            let parts: Vec<&str> = core_no_commas.split('.').collect();
            let major: i64 = parts.first().filter(|s| !s.is_empty()).and_then(|s| s.parse().ok()).unwrap_or(0);
            let minor: i64 = parts.get(1).filter(|s| !s.is_empty()).and_then(|s| s.parse().ok()).unwrap_or(0);
            let (major_name, minor_name) = currencies()[cur];
            let mut wrote_major = false;
            if major != 0 || minor == 0 {
                add_words(&mut result, &number_words::cardinal(major));
                let unit_word = if major == 1 { major_name.to_string() } else { format!("{major_name}s") };
                result.push(self.lookup(&unit_word, None, None, None));
                wrote_major = true;
            }
            if minor != 0 {
                if wrote_major {
                    result.push(self.lookup("and", None, None, None));
                }
                add_words(&mut result, &number_words::cardinal(minor));
                let unit_word = if minor_name == "pence" {
                    "pence".to_string()
                } else if minor == 1 {
                    minor_name.to_string()
                } else {
                    format!("{minor_name}s")
                };
                result.push(self.lookup(&unit_word, None, None, None));
            }
        } else if core.contains('.') {
            let core_no_commas = core.replace(',', "");
            let segments: Vec<&str> = core_no_commas.split('.').collect();
            for (i, seg) in segments.iter().enumerate() {
                if i > 0 {
                    result.push(self.lookup("point", None, Some(-2.0), None));
                }
                if seg.is_empty() {
                    continue;
                }
                if seg.starts_with('0') || seg.len() > 3 {
                    for d in seg.chars() {
                        add_words(&mut result, &number_words::cardinal(d as i64 - '0' as i64));
                    }
                } else if let Ok(v) = seg.parse::<i64>() {
                    add_words(&mut result, &number_words::cardinal(v));
                }
            }
        } else if !core.is_empty() {
            let digits_only = core.replace(',', "");
            if digits_only.is_empty() || !digits_only.chars().all(|c| c.is_ascii_digit()) {
                return (None, 0);
            }
            let value: i64 = digits_only.parse().unwrap_or(0);
            if !is_head && (digits_only.starts_with('0') || digits_only.len() > 3) {
                for d in digits_only.chars() {
                    add_words(&mut result, &number_words::cardinal(d as i64 - '0' as i64));
                }
            } else if digits_only.len() == 4 && suffix.is_none() && result.is_empty() {
                add_words(&mut result, &number_words::year(value));
            } else if suffix.as_deref().map(|s| ordinals().contains(s)).unwrap_or(false) {
                add_words(&mut result, &number_words::ordinal(value));
            } else {
                add_words(&mut result, &number_words::cardinal(value));
            }
        }

        if result.is_empty() {
            return (None, 0);
        }
        let joined = result.iter().map(|(ps, _)| ps.clone().unwrap_or_default()).collect::<Vec<_>>().join(" ");
        let rating = result.iter().map(|(_, r)| *r).min().unwrap_or(0);
        match suffix.as_deref() {
            Some("s") | Some("'s") => (self.s_verb(Some(&joined)), rating),
            Some("ed") | Some("'d") => (self.ed_verb(Some(&joined)), rating),
            Some("ing") => (self.ing_verb(Some(&joined)), rating),
            _ => (Some(joined), rating),
        }
    }

    pub fn append_currency(&self, ps: Option<&str>, currency: Option<&str>) -> Option<String> {
        // C# returns `ps` unchanged when there's no currency (or no match
        // for it) - a real transcription bug was caught here via the
        // round-trip test: using `?` on `currency` early-returns `None`
        // for the whole function instead of passing `ps` through,
        // silently blanking every plain (non-currency) word's phonemes.
        let Some(currency) = currency else { return ps.map(|p| p.to_string()) };
        let Some(&(sing, _)) = currencies().get(currency) else { return ps.map(|p| p.to_string()) };
        let ctx = KokoroTokenContext::default();
        let (currency_ps, _) = self.stem_s(&format!("{sing}s"), "", None, &ctx);
        match currency_ps {
            Some(cp) => Some(format!("{} {}", ps.unwrap_or(""), cp)),
            None => ps.map(|p| p.to_string()),
        }
    }

    pub fn is_number(word: &str, is_head: bool) -> bool {
        if !word.chars().any(|c| c.is_ascii_digit()) {
            return false;
        }
        let suffixes = ["ing", "'d", "ed", "'s", "st", "nd", "rd", "th", "s"];
        let mut w = word;
        for s in suffixes {
            if let Some(stripped) = w.strip_suffix(s) {
                w = stripped;
                break;
            }
        }
        for (i, c) in w.chars().enumerate() {
            if c.is_ascii_digit() || c == ',' || c == '.' {
                continue;
            }
            if is_head && i == 0 && c == '-' {
                continue;
            }
            return false;
        }
        true
    }

    /// Direct port of misaki's `Lexicon.__call__`.
    pub fn resolve(&self, t: &KokoroToken, ctx: &KokoroTokenContext) -> (Option<String>, i32) {
        let word = t.alias.clone().unwrap_or_else(|| t.text.clone()).replace(['‘', '’'], "'");
        let stress = if word == word.to_lowercase() {
            None
        } else if word == word.to_uppercase() {
            Some(2.0)
        } else {
            Some(0.5)
        };
        let (ps, rating) = self.get_word(&word, &t.tag, stress, ctx);
        if let Some(ps) = ps {
            let with_currency = self.append_currency(Some(&ps), t.currency.as_deref());
            return (Some(apply_stress(with_currency.as_deref(), t.stress)), rating);
        }
        if Self::is_number(&word, t.is_head) {
            let (nps, nrating) = self.get_number(&word, t.currency.as_deref(), t.is_head, &t.num_flags);
            return (Some(apply_stress(nps.as_deref(), t.stress)), nrating);
        }
        if !word.chars().all(|c| lexicon_ords().contains(&(c as u32))) {
            return (None, 0);
        }
        let lower = word.to_lowercase();
        let upper = word.to_uppercase();
        let rest_lower: String = word.chars().skip(1).collect::<String>().to_lowercase();
        let rest: String = word.chars().skip(1).collect();
        if word != lower && (word == upper || rest == rest_lower) {
            let (ps2, rating2) = self.get_word(&lower, &t.tag, stress, ctx);
            if let Some(ps2) = ps2 {
                return (Some(apply_stress(self.append_currency(Some(&ps2), t.currency.as_deref()).as_deref(), t.stress)), rating2);
            }
        }
        (None, 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_lexicon() -> KokoroLexicon {
        let mut golds = HashMap::new();
        golds.insert("cat".to_string(), LexiconEntry::Simple("kˈæt".to_string()));
        golds.insert("the".to_string(), LexiconEntry::Simple("ðə".to_string()));
        golds.insert("to".to_string(), LexiconEntry::Simple("tə".to_string()));
        golds.insert("a".to_string(), LexiconEntry::Simple("ə".to_string()));
        golds.insert(
            "read".to_string(),
            LexiconEntry::Tagged(HashMap::from([
                ("VB".to_string(), Some("ɹˈid".to_string())),
                ("VBD".to_string(), Some("ɹˈɛd".to_string())),
                ("DEFAULT".to_string(), Some("ɹˈid".to_string())),
            ])),
        );
        let silvers = HashMap::new();
        KokoroLexicon::new(golds, silvers)
    }

    #[test]
    fn apply_stress_returns_empty_for_none() {
        assert_eq!(apply_stress(None, Some(1.0)), "");
    }

    #[test]
    fn apply_stress_passes_through_when_no_stress_hint() {
        assert_eq!(apply_stress(Some("kˈæt"), None), "kˈæt");
    }

    #[test]
    fn lookup_finds_a_simple_entry() {
        let lex = make_lexicon();
        let (ps, rating) = lex.lookup("cat", None, None, None);
        assert_eq!(ps.as_deref(), Some("kˈæt"));
        assert_eq!(rating, 4);
    }

    #[test]
    fn lookup_resolves_tagged_entry_by_tag() {
        let lex = make_lexicon();
        let (ps, _) = lex.lookup("read", Some("VBD"), None, None);
        assert_eq!(ps.as_deref(), Some("ɹˈɛd"));
    }

    #[test]
    fn get_special_case_handles_a_and_the() {
        let lex = make_lexicon();
        let ctx = KokoroTokenContext::default();
        assert_eq!(lex.get_special_case("a", "DT", &ctx).0.as_deref(), Some("ə"));
        assert_eq!(lex.get_special_case("the", "DT", &ctx).0.as_deref(), Some("ðə"));
    }

    #[test]
    fn is_number_recognizes_plain_and_suffixed_digits() {
        assert!(KokoroLexicon::is_number("42", true));
        assert!(KokoroLexicon::is_number("3rd", true));
        assert!(!KokoroLexicon::is_number("cat", true));
    }

    #[test]
    fn get_number_reads_a_plain_cardinal() {
        let lex = make_lexicon();
        let (ps, _) = lex.get_number("15", None, true, "");
        assert!(ps.is_some());
    }
}
