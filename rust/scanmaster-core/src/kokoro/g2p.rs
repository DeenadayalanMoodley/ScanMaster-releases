//! Orchestrates text -> phoneme-string conversion - direct port of
//! misaki/en.py's `G2P` class (`tokenize`/`retokenize`/`__call__`), minus
//! its spaCy dependency (see `pos_tagger`) and the `[text](feature)`
//! inline-annotation syntax (not needed for plain document text).
//! "fallback" (espeak-ng for out-of-vocabulary words) is intentionally
//! omitted, matching misaki's own default `G2P(fallback=None)` behavior:
//! unknown words render as U+2753 ('❓').

use super::lexicon::{apply_stress, consonants, vowels, KokoroLexicon, PRIMARY_STRESS};
use super::pos_tagger;
use super::token::{subtokenize, KokoroToken, KokoroTokenContext};
use fancy_regex::Regex;
use std::collections::HashSet;
use std::sync::OnceLock;

fn subtoken_junks() -> &'static HashSet<char> {
    static SET: OnceLock<HashSet<char>> = OnceLock::new();
    SET.get_or_init(|| "',-._‘’/".chars().collect())
}

fn puncts() -> &'static HashSet<char> {
    static SET: OnceLock<HashSet<char>> = OnceLock::new();
    SET.get_or_init(|| ";:,.!?—…\"“”".chars().collect())
}

fn non_quote_puncts() -> &'static HashSet<char> {
    static SET: OnceLock<HashSet<char>> = OnceLock::new();
    SET.get_or_init(|| puncts().iter().copied().filter(|&p| p != '"' && p != '“' && p != '”').collect())
}

fn punct_tags() -> &'static HashSet<&'static str> {
    static SET: OnceLock<HashSet<&'static str>> = OnceLock::new();
    SET.get_or_init(|| ["-LRB-", "-RRB-", "``", "''", ":", "$", "#", ".", ","].into_iter().collect())
}

fn punct_tag_phonemes(tag: &str) -> Option<&'static str> {
    match tag {
        "-LRB-" => Some("("),
        "-RRB-" => Some(")"),
        "``" => Some("“"),
        "''" => Some("”"),
        _ => None,
    }
}

fn word_split_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\s+|[^\s]+").unwrap())
}

enum Word {
    Single(KokoroToken),
    Group(Vec<KokoroToken>),
}

/// Says a word the dictionary lacks (espeak-ng, when it is installed): its phonemes in Misaki's alphabet.
pub type WordFallback = Box<dyn Fn(&str) -> Option<String> + Send + Sync>;

pub struct KokoroG2P {
    lexicon: KokoroLexicon,
    unk: String,
    fallback: Option<WordFallback>,
}

impl KokoroG2P {
    pub fn new(lexicon: KokoroLexicon) -> Self {
        Self { lexicon, unk: "❓".to_string(), fallback: None }
    }

    /// A way to pronounce words the dictionary does not have (names, new or foreign words).
    pub fn with_fallback(mut self, fallback: WordFallback) -> Self {
        self.fallback = Some(fallback);
        self
    }

    // ── Simplified tokenizer (stand-in for spaCy) ──────────────────────

    fn tokenize(&self, text: &str) -> Vec<KokoroToken> {
        let mut raw: Vec<(String, bool)> = Vec::new();
        for m in word_split_re().find_iter(text) {
            let m = m.unwrap();
            let s = m.as_str().to_string();
            let is_space = s.chars().next().map(|c| c.is_whitespace()).unwrap_or(false);
            raw.push((s, is_space));
        }

        let mut tokens = Vec::new();
        let mut sentence_start = true;
        for i in 0..raw.len() {
            if raw[i].1 {
                continue;
            }
            let chunk = &raw[i].0;
            let whitespace = if i + 1 < raw.len() && raw[i + 1].1 { " " } else { "" };
            let pieces = split_word_and_punct(chunk);
            let n = pieces.len();
            for (p, piece) in pieces.into_iter().enumerate() {
                let last = p == n - 1;
                let tag = pos_tagger::tag(&piece, sentence_start);
                sentence_start = piece == "." || piece == "!" || piece == "?";
                tokens.push(KokoroToken::new(piece, tag, if last { whitespace } else { "" }));
            }
        }
        tokens
    }

    // ── retokenize (ported from misaki/en.py) ──────────────────────────

    fn retokenize(&self, tokens: Vec<KokoroToken>) -> Vec<Word> {
        let mut words: Vec<Word> = Vec::new();
        let mut currency: Option<String> = None;
        let n = tokens.len();

        for i in 0..n {
            let token = &tokens[i];
            let mut ts: Vec<KokoroToken> = if token.alias.is_none() && token.phonemes.is_none() {
                subtokenize(&token.text)
                    .into_iter()
                    .map(|t| {
                        let mut clone = token.clone();
                        clone.text = t;
                        clone.whitespace = String::new();
                        clone
                    })
                    .collect()
            } else {
                vec![token.clone()]
            };
            if let Some(last) = ts.last_mut() {
                last.whitespace = token.whitespace.clone();
            }

            let ts_len = ts.len();
            for j in 0..ts_len {
                let mut t = ts[j].clone();
                if t.alias.is_some() || t.phonemes.is_some() {
                    // leave as-is
                } else if t.tag == "$" && (t.text == "$" || t.text == "£" || t.text == "€") {
                    currency = Some(t.text.clone());
                    t.phonemes = Some(String::new());
                    t.rating = Some(4);
                } else if t.tag == ":" && (t.text == "-" || t.text == "–") {
                    t.phonemes = Some("—".to_string());
                    t.rating = Some(3);
                } else if punct_tags().contains(t.tag.as_str()) {
                    let fallback = if t.text.chars().count() == 1 && puncts().contains(&t.text.chars().next().unwrap()) {
                        t.text.clone()
                    } else {
                        String::new()
                    };
                    t.phonemes = Some(punct_tag_phonemes(&t.tag).map(|s| s.to_string()).unwrap_or(fallback));
                    t.rating = Some(4);
                } else if let Some(cur) = currency.clone() {
                    if t.tag != "CD" {
                        currency = None;
                    } else if j + 1 == ts_len && (i + 1 == n || tokens[i + 1].tag != "CD") {
                        t.currency = Some(cur);
                    }
                } else if j > 0
                    && j < ts_len - 1
                    && t.text == "2"
                    && ts[j - 1].text.chars().last().map(|c| c.is_alphabetic()).unwrap_or(false)
                    && ts[j + 1].text.chars().next().map(|c| c.is_alphabetic()).unwrap_or(false)
                {
                    t.alias = Some("to".to_string());
                }

                if t.alias.is_some() || t.phonemes.is_some() {
                    words.push(Word::Single(t));
                } else if let Some(Word::Group(last_group)) = words.last_mut() {
                    if last_group.last().map(|lt| lt.whitespace.is_empty()).unwrap_or(false) {
                        t.is_head = false;
                        last_group.push(t);
                        continue;
                    }
                    words.push(if !t.whitespace.is_empty() { Word::Single(t) } else { Word::Group(vec![t]) });
                } else {
                    words.push(if !t.whitespace.is_empty() { Word::Single(t) } else { Word::Group(vec![t]) });
                }
            }
        }

        // Collapse single-item groups to Single, matching the C#'s final select.
        words
            .into_iter()
            .map(|w| match w {
                Word::Group(g) if g.len() == 1 => Word::Single(g.into_iter().next().unwrap()),
                other => other,
            })
            .collect()
    }

    // ── main loop (ported from misaki/en.py's G2P.__call__) ────────────

    fn token_context(ctx: &KokoroTokenContext, ps: Option<&str>) -> KokoroTokenContext {
        let mut vowel = ctx.future_vowel;
        if let Some(ps) = ps {
            if !ps.is_empty() {
                for c in ps.chars() {
                    if vowels().contains(&c) {
                        vowel = Some(true);
                        break;
                    }
                    if consonants().contains(&c) {
                        vowel = Some(false);
                        break;
                    }
                    if non_quote_puncts().contains(&c) {
                        vowel = None;
                        break;
                    }
                }
            }
        }
        KokoroTokenContext { future_vowel: vowel }
    }

    fn merge_tokens(tokens: &[KokoroToken], force: bool) -> Option<KokoroToken> {
        if !force && tokens.iter().any(|t| t.alias.is_some() || t.phonemes.is_some()) {
            return None;
        }
        let mut text = String::new();
        for t in &tokens[..tokens.len() - 1] {
            text.push_str(&t.text);
            text.push_str(&t.whitespace);
        }
        text.push_str(&tokens[tokens.len() - 1].text);

        let tag = tokens
            .iter()
            .max_by_key(|t| t.text.chars().map(|c| if c.is_uppercase() { 2 } else { 1 }).sum::<i32>())
            .unwrap()
            .tag
            .clone();

        let mut merged = KokoroToken::new(text, tag, tokens[tokens.len() - 1].whitespace.clone());
        merged.is_head = tokens[0].is_head;

        let mut stresses: Vec<f64> = tokens.iter().filter_map(|t| t.stress).collect();
        stresses.dedup_by(|a, b| a == b);
        let unique_stresses: HashSet<u64> = tokens.iter().filter_map(|t| t.stress).map(|s| s.to_bits()).collect();
        merged.stress = if unique_stresses.len() == 1 { tokens.iter().find_map(|t| t.stress) } else { None };

        let currencies: HashSet<String> = tokens.iter().filter_map(|t| t.currency.clone()).collect();
        merged.currency = currencies.into_iter().max();

        let mut flag_chars: Vec<char> = tokens.iter().flat_map(|t| t.num_flags.chars()).collect();
        flag_chars.sort_unstable();
        flag_chars.dedup();
        merged.num_flags = flag_chars.into_iter().collect();

        Some(merged)
    }

    fn resolve_tokens(&self, tokens: &mut [KokoroToken]) {
        let mut text = String::new();
        for t in &tokens[..tokens.len() - 1] {
            text.push_str(&t.text);
            text.push_str(&t.whitespace);
        }
        text.push_str(&tokens[tokens.len() - 1].text);

        let distinct_kinds: HashSet<i32> = text
            .chars()
            .filter(|c| !subtoken_junks().contains(c))
            .map(|c| if c.is_alphabetic() { 0 } else if c.is_ascii_digit() { 1 } else { 2 })
            .collect();
        let prespace = text.contains(' ') || text.contains('/') || distinct_kinds.len() > 1;

        let n = tokens.len();
        // Index-based on purpose: the body needs both `i == n - 1` (last
        // token) and `i > 0` (not-first token) special cases alongside
        // mutation, which doesn't map cleanly onto `iter_mut().enumerate()`.
        #[allow(clippy::needless_range_loop)]
        for i in 0..n {
            if tokens[i].phonemes.is_none() {
                if i == n - 1 && tokens[i].text.chars().count() == 1 && non_quote_puncts().contains(&tokens[i].text.chars().next().unwrap()) {
                    tokens[i].phonemes = Some(tokens[i].text.clone());
                    tokens[i].rating = Some(3);
                } else if tokens[i].text.chars().all(|c| subtoken_junks().contains(&c)) {
                    tokens[i].phonemes = Some(String::new());
                    tokens[i].rating = Some(3);
                }
            } else if i > 0 {
                tokens[i].prespace = prespace;
            }
        }
        if prespace {
            return;
        }

        let indices: Vec<(bool, i32, usize)> = tokens
            .iter()
            .enumerate()
            .filter(|(_, t)| !t.phonemes.as_deref().unwrap_or("").is_empty())
            .map(|(i, t)| {
                let has_primary = t.phonemes.as_deref().map(|p| p.contains(PRIMARY_STRESS)).unwrap_or(false);
                (has_primary, t.stress_weight(), i)
            })
            .collect();

        if indices.len() == 2 && tokens[indices[0].2].text.chars().count() == 1 {
            let i = indices[1].2;
            tokens[i].phonemes = Some(apply_stress(tokens[i].phonemes.as_deref(), Some(-0.5)));
            return;
        }

        let primary_count = indices.iter().filter(|x| x.0).count();
        if indices.len() < 2 || primary_count <= indices.len().div_ceil(2) {
            return;
        }

        let mut sorted = indices.clone();
        sorted.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)));
        for &(_, _, i) in sorted.iter().take(indices.len() / 2) {
            tokens[i].phonemes = Some(apply_stress(tokens[i].phonemes.as_deref(), Some(-0.5)));
        }
    }

    pub fn phonemize(&self, text: &str) -> String {
        let tokens = self.tokenize(text);
        let mut words = self.retokenize(tokens);
        let mut ctx = KokoroTokenContext::default();

        for wi in (0..words.len()).rev() {
            match &mut words[wi] {
                Word::Single(single) => {
                    if single.phonemes.is_none() {
                        let (ps, rating) = self.lexicon.resolve(single, &ctx);
                        single.phonemes = ps;
                        single.rating = Some(rating);
                    }
                    ctx = Self::token_context(&ctx, single.phonemes.as_deref());
                }
                Word::Group(group) => {
                    let mut left = 0usize;
                    let mut right = group.len();
                    while left < right {
                        let merged = Self::merge_tokens(&group[left..right], false);
                        let (ps, rating) = match &merged {
                            Some(m) => self.lexicon.resolve(m, &ctx),
                            None => (None, 0),
                        };
                        if let Some(ps) = ps {
                            group[left].phonemes = Some(ps.clone());
                            group[left].rating = Some(rating);
                            for t in group.iter_mut().take(right).skip(left + 1) {
                                t.phonemes = Some(String::new());
                                t.rating = Some(rating);
                            }
                            ctx = Self::token_context(&ctx, Some(&ps));
                            right = left;
                            left = 0;
                        } else if left + 1 < right {
                            left += 1;
                        } else {
                            right -= 1;
                            let t = &mut group[right];
                            if t.phonemes.is_none() && t.text.chars().all(|c| subtoken_junks().contains(&c)) {
                                t.phonemes = Some(String::new());
                                t.rating = Some(3);
                            }
                            left = 0;
                        }
                    }
                    self.resolve_tokens(group);
                }
            }
        }

        let mut sb = String::new();
        for w in &words {
            let list: Vec<&KokoroToken> = match w {
                Word::Single(t) => vec![t],
                Word::Group(g) => g.iter().collect(),
            };
            for t in list {
                if t.prespace && !sb.is_empty() && !sb.chars().last().unwrap().is_whitespace() && !t.phonemes.as_deref().unwrap_or("").is_empty() {
                    sb.push(' ');
                }
                match t.phonemes.as_deref() {
                    Some(ph) => sb.push_str(ph),
                    // A word the dictionary lacks (a name, a coined word) was dropped from the
                    // speech; it is spelled out letter by letter instead.
                    None => {
                        let said = self.fallback.as_ref().filter(|_| t.text.chars().any(|c| c.is_alphabetic())).and_then(|f| f(&t.text)).filter(|p| !p.trim().is_empty());
                        match said.or_else(|| spell_out(&t.text)) {
                            Some(spelled) => sb.push_str(&spelled),
                            None => sb.push_str(&self.unk),
                        }
                    }
                }
                sb.push_str(&t.whitespace);
            }
        }
        sb
    }
}

/// The phonemes (Misaki's, as the model reads them) for saying each letter of `word` by its
/// name, or `None` unless `word` is made only of ASCII letters.
fn spell_out(word: &str) -> Option<String> {
    const LETTERS: [&str; 26] = [
        "ˈA", "bˈi", "sˈi", "dˈi", "ˈi", "ˈɛf", "ʤˈi", "ˈAʧ", "ˈI", "ʤˈA", "kˈA", "ˈɛl", "ˈɛm",
        "ˈɛn", "ˈO", "pˈi", "kjˈu", "ˈɑɹ", "ˈɛs", "tˈi", "jˈu", "vˈi", "dˈʌbᵊlju", "ˈɛks", "wˈI", "zˈi",
    ];
    if word.is_empty() || !word.chars().all(|c| c.is_ascii_alphabetic()) {
        return None;
    }
    let names: Vec<&str> = word.chars().map(|c| LETTERS[(c.to_ascii_lowercase() as u8 - b'a') as usize]).collect();
    Some(names.join(" "))
}

fn split_word_and_punct(chunk: &str) -> Vec<String> {
    let chars: Vec<char> = chunk.chars().collect();
    let mut start = 0;
    let mut end = chars.len();
    while start < end && is_boundary_punct(chars[start]) {
        start += 1;
    }
    while end > start && is_boundary_punct(chars[end - 1]) {
        end -= 1;
    }
    let mut out = Vec::new();
    for c in &chars[..start] {
        out.push(c.to_string());
    }
    if end > start {
        out.push(chars[start..end].iter().collect());
    }
    for c in &chars[end..] {
        out.push(c.to_string());
    }
    out
}

fn is_boundary_punct(c: char) -> bool {
    !c.is_alphanumeric() && c != '\'' && c != '’' && c != '-'
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::lexicon_data::LexiconEntry;
    use std::collections::HashMap;

    fn make_g2p() -> KokoroG2P {
        let mut golds = HashMap::new();
        golds.insert("hello".to_string(), LexiconEntry::Simple("hˈɛloʊ".to_string()));
        golds.insert("the".to_string(), LexiconEntry::Simple("ðə".to_string()));
        golds.insert("world".to_string(), LexiconEntry::Simple("wˈɜːld".to_string()));
        let silvers = HashMap::new();
        KokoroG2P::new(KokoroLexicon::new(golds, silvers))
    }

    #[test]
    fn phonemize_produces_known_words_and_punctuation() {
        let g2p = make_g2p();
        let out = g2p.phonemize("Hello, world.");
        assert!(out.contains("hˈɛloʊ"), "got {out:?}");
        assert!(out.contains("wˈɜːld"), "got {out:?}");
        assert!(out.contains(','));
        assert!(out.contains('.'));
    }

    #[test]
    fn phonemize_spells_out_a_word_the_dictionary_lacks() {
        let g2p = make_g2p();
        let out = g2p.phonemize("xyzzy");
        assert!(!out.contains('❓'), "got {out:?}");
        assert_eq!(out, "ˈɛks wˈI zˈi zˈi wˈI", "got {out:?}");
    }

    #[test]
    fn phonemize_marks_what_cannot_be_spelled_with_the_placeholder() {
        let g2p = make_g2p();
        let out = g2p.phonemize("\u{2603}\u{2603}");
        assert!(out.contains('❓') || out.trim().is_empty(), "got {out:?}");
    }
}
