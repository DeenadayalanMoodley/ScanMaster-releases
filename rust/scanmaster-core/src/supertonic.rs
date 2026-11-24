//! Supertonic (diffusion-based neural TTS) - pure, OS-independent halves:
//! text preprocessing/normalization, sentence/paragraph chunking, voice
//! style + config JSON parsing, and the unicode-codepoint text indexer.
//! Direct port of the non-ONNX-Session parts of
//! `legacy/ScanMaster.Core/Speech/SupertonicInference.cs` (itself a port of
//! Supertone Inc.'s MIT-licensed `csharp` reference implementation at
//! <https://github.com/supertone-inc/supertonic/tree/main/csharp>). ONNX
//! inference (4 chained `Session`s + iterative denoising) is
//! runtime-dependent and lives in `scanmaster-app::supertonic_inference`,
//! matching this project's established Piper/Kokoro split.

use fancy_regex::Regex as FancyRegex;
use regex::Regex;
use std::collections::HashMap;
use std::sync::OnceLock;
use unicode_normalization::UnicodeNormalization;

pub const AVAILABLE_LANGUAGES: &[&str] = &[
    "en", "ko", "ja", "ar", "bg", "cs", "da", "de", "el", "es", "et", "fi", "fr", "hi", "hr", "hu", "id", "it", "lt",
    "lv", "nl", "pl", "pt", "ro", "ru", "sk", "sl", "sv", "tr", "uk", "vi", "na",
];

#[derive(Debug, Clone)]
pub struct SupertonicConfig {
    pub sample_rate: i64,
    pub base_chunk_size: i64,
    pub chunk_compress_factor: i64,
    pub latent_dim: i64,
}

impl SupertonicConfig {
    pub fn parse(json: &str) -> Result<Self, String> {
        let root: serde_json::Value = serde_json::from_str(json).map_err(|e| format!("invalid tts.json: {e}"))?;
        let ae = root.get("ae").ok_or("missing 'ae' section")?;
        let ttl = root.get("ttl").ok_or("missing 'ttl' section")?;
        let get_i64 = |v: &serde_json::Value, key: &str| -> Result<i64, String> {
            v.get(key).and_then(|x| x.as_i64()).ok_or_else(|| format!("missing/invalid '{key}'"))
        };
        Ok(Self {
            sample_rate: get_i64(ae, "sample_rate")?,
            base_chunk_size: get_i64(ae, "base_chunk_size")?,
            chunk_compress_factor: get_i64(ttl, "chunk_compress_factor")?,
            latent_dim: get_i64(ttl, "latent_dim")?,
        })
    }
}

/// A single voice's style tensors, kept as flat row-major data plus their
/// real ONNX shapes - direct port of `SupertonicStyle`.
#[derive(Debug, Clone)]
pub struct SupertonicStyle {
    pub ttl: Vec<f32>,
    pub ttl_shape: Vec<i64>,
    pub dp: Vec<f32>,
    pub dp_shape: Vec<i64>,
}

/// Loads a single voice style JSON (batch size 1) - direct port of
/// `SupertonicHelper.LoadVoiceStyle` for the single-path case (the
/// multi-speaker batch path isn't used anywhere in `SupertonicEngine.cs`,
/// so it's not carried forward here - flagged, not silently dropped).
pub fn load_voice_style(json: &str) -> Result<SupertonicStyle, String> {
    let root: serde_json::Value = serde_json::from_str(json).map_err(|e| format!("invalid voice style JSON: {e}"))?;
    let ttl_dims = parse_i64_array(root.pointer("/style_ttl/dims").ok_or("missing style_ttl.dims")?)?;
    let dp_dims = parse_i64_array(root.pointer("/style_dp/dims").ok_or("missing style_dp.dims")?)?;
    let ttl_data = flatten_3d(root.pointer("/style_ttl/data").ok_or("missing style_ttl.data")?)?;
    let dp_data = flatten_3d(root.pointer("/style_dp/data").ok_or("missing style_dp.data")?)?;
    Ok(SupertonicStyle {
        ttl: ttl_data,
        ttl_shape: vec![1, ttl_dims[1], ttl_dims[2]],
        dp: dp_data,
        dp_shape: vec![1, dp_dims[1], dp_dims[2]],
    })
}

fn parse_i64_array(v: &serde_json::Value) -> Result<Vec<i64>, String> {
    v.as_array().ok_or("expected array")?.iter().map(|x| x.as_i64().ok_or_else(|| "expected int".to_string())).collect()
}

fn flatten_3d(v: &serde_json::Value) -> Result<Vec<f32>, String> {
    let mut out = Vec::new();
    for batch in v.as_array().ok_or("expected 3D array")? {
        for row in batch.as_array().ok_or("expected 3D array")? {
            for val in row.as_array().ok_or("expected 3D array")? {
                out.push(val.as_f64().ok_or("expected number")? as f32);
            }
        }
    }
    Ok(out)
}

/// Codepoint (UTF-16 code unit, matching C#'s `char`-indexed dictionary) ->
/// token id lookup, direct port of `SupertonicUnicodeProcessor`'s indexer.
pub struct UnicodeIndexer {
    table: HashMap<u32, i64>,
}

impl UnicodeIndexer {
    pub fn parse(json: &str) -> Result<Self, String> {
        let arr: Vec<i64> = serde_json::from_str(json).map_err(|e| format!("invalid unicode_indexer.json: {e}"))?;
        let table = arr.into_iter().enumerate().map(|(i, v)| (i as u32, v)).collect();
        Ok(Self { table })
    }

    pub fn get(&self, code_unit: u32) -> Option<i64> {
        self.table.get(&code_unit).copied()
    }
}

fn spacing_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r" ([,.!?;:'])").unwrap())
}

fn extra_space_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\s+").unwrap())
}

fn end_punct_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new("[.!?;:,'\u{0022}\u{201C}\u{201D}\u{2018}\u{2019})\\]}\u{2026}\u{3002}\u{300D}\u{300F}\u{3011}\u{3009}\u{300B}\u{203A}\u{00BB}]$").unwrap()
    })
}

fn special_sym_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new("[\u{2665}\u{2606}\u{2661}\u{00A9}\\\\]").unwrap())
}

fn is_emoji(cp: u32) -> bool {
    (0x1F600..=0x1F64F).contains(&cp)
        || (0x1F300..=0x1F5FF).contains(&cp)
        || (0x1F680..=0x1F6FF).contains(&cp)
        || (0x1F700..=0x1F77F).contains(&cp)
        || (0x1F780..=0x1F7FF).contains(&cp)
        || (0x1F800..=0x1F8FF).contains(&cp)
        || (0x1F900..=0x1F9FF).contains(&cp)
        || (0x1FA00..=0x1FA6F).contains(&cp)
        || (0x1FA70..=0x1FAFF).contains(&cp)
        || (0x2600..=0x26FF).contains(&cp)
        || (0x2700..=0x27BF).contains(&cp)
        || (0x1F1E6..=0x1F1FF).contains(&cp)
}

fn remove_emojis(text: &str) -> String {
    text.chars().filter(|&c| !is_emoji(c as u32)).collect()
}

const SUBSTITUTIONS: &[(&str, &str)] = &[
    ("\u{2013}", "-"), ("\u{2011}", "-"), ("\u{2014}", "-"), ("_", " "),
    ("\u{201C}", "\""), ("\u{201D}", "\""), ("\u{2018}", "'"), ("\u{2019}", "'"),
    ("\u{00B4}", "'"), ("`", "'"), ("[", " "), ("]", " "), ("|", " "), ("/", " "),
    ("#", " "), ("\u{2192}", " "), ("\u{2190}", " "),
];

/// Direct port of `SupertonicUnicodeProcessor.Preprocess`.
pub fn preprocess(text: &str, lang: &str) -> Result<String, String> {
    let mut text: String = text.nfkd().collect();
    text = remove_emojis(&text);

    for &(from, to) in SUBSTITUTIONS {
        text = text.replace(from, to);
    }

    text = special_sym_re().replace_all(&text, "").into_owned();

    text = text.replace('@', " at ");
    text = text.replace("e.g.,", "for example, ");
    text = text.replace("i.e.,", "that is, ");

    text = spacing_re().replace_all(&text, "$1").into_owned();

    while text.contains("\"\"") {
        text = text.replace("\"\"", "\"");
    }
    while text.contains("''") {
        text = text.replace("''", "'");
    }

    text = extra_space_re().replace_all(&text, " ").trim().to_string();

    if !end_punct_re().is_match(&text) {
        text.push('.');
    }

    if !AVAILABLE_LANGUAGES.contains(&lang) {
        return Err(format!("Invalid language: {lang}"));
    }

    Ok(format!("<{lang}>{text}</{lang}>"))
}

/// `(per-item token-id rows padded to the batch max length, per-item
/// `[max_len]` float mask rows, the padded length)`.
pub type TextIdsResult = (Vec<Vec<i64>>, Vec<Vec<f32>>, usize);

/// Text -> per-item token-id rows (padded to the batch's max length) plus
/// a `[batch][1][max_len]` float mask - direct port of
/// `SupertonicUnicodeProcessor.Call`. Returns the padded length too, since
/// the ONNX side needs it for tensor shapes.
pub fn text_to_ids(
    indexer: &UnicodeIndexer,
    text_list: &[String],
    lang_list: &[String],
) -> Result<TextIdsResult, String> {
    let processed: Vec<String> =
        text_list.iter().zip(lang_list.iter()).map(|(t, l)| preprocess(t, l)).collect::<Result<_, _>>()?;
    let lengths: Vec<usize> = processed.iter().map(|p| p.chars().count()).collect();
    let max_len = lengths.iter().copied().max().unwrap_or(0);

    let mut text_ids = Vec::with_capacity(processed.len());
    for p in &processed {
        let mut row = vec![0i64; max_len];
        for (j, c) in p.chars().enumerate() {
            if let Some(v) = indexer.get(c as u32) {
                row[j] = v;
            }
        }
        text_ids.push(row);
    }

    let text_mask: Vec<Vec<f32>> =
        lengths.iter().map(|&len| (0..max_len).map(|j| if j < len { 1.0 } else { 0.0 }).collect()).collect();

    Ok((text_ids, text_mask, max_len))
}

fn sent_re() -> &'static FancyRegex {
    static RE: OnceLock<FancyRegex> = OnceLock::new();
    RE.get_or_init(|| {
        FancyRegex::new(
            r"(?<!Mr\.|Mrs\.|Ms\.|Dr\.|Prof\.|Sr\.|Jr\.|Ph\.D\.|etc\.|e\.g\.|i\.e\.|vs\.)(?<!\b[A-Z]\.)(?<=[.!?])\s+",
        )
        .expect("sentence-split regex failed to compile")
    })
}

fn para_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\n\s*\n+").unwrap())
}

/// Direct port of `SupertonicHelper.ChunkText`.
pub fn chunk_text(text: &str, max_len: usize) -> Vec<String> {
    let mut chunks = Vec::new();
    let trimmed = text.trim();
    let paras: Vec<&str> = para_re().split(trimmed).map(|p| p.trim()).filter(|p| !p.is_empty()).collect();

    for para in &paras {
        let sents = fancy_split(sent_re(), para);
        let mut cur = String::new();
        for sent in sents {
            if sent.is_empty() {
                continue;
            }
            if cur.chars().count() + sent.chars().count() < max_len {
                if !cur.is_empty() {
                    cur.push(' ');
                }
                cur.push_str(sent);
            } else {
                if !cur.is_empty() {
                    chunks.push(cur.trim().to_string());
                }
                cur = sent.to_string();
            }
        }
        if !cur.is_empty() {
            chunks.push(cur.trim().to_string());
        }
    }

    if chunks.is_empty() && !text.trim().is_empty() {
        chunks.push(text.trim().to_string());
    }

    chunks
}

fn fancy_split<'a>(re: &FancyRegex, text: &'a str) -> Vec<&'a str> {
    let mut parts = Vec::new();
    let mut last = 0;
    for m in re.find_iter(text) {
        let m = match m {
            Ok(m) => m,
            Err(_) => break,
        };
        parts.push(&text[last..m.start()]);
        last = m.end();
    }
    parts.push(&text[last..]);
    parts
}

/// Max chunk length by language, matching `SupertonicTextToSpeech.Call`'s
/// inline rule (Korean/Japanese use a shorter limit).
pub fn max_chunk_len(lang: &str) -> usize {
    if lang == "ko" || lang == "ja" {
        120
    } else {
        300
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preprocess_wraps_in_lang_tag_and_appends_terminal_punctuation() {
        let out = preprocess("Hello world", "en").unwrap();
        assert_eq!(out, "<en>Hello world.</en>");
    }

    #[test]
    fn preprocess_rejects_unknown_language() {
        assert!(preprocess("hi", "xx").is_err());
    }

    #[test]
    fn preprocess_collapses_smart_quotes_and_extra_whitespace() {
        let out = preprocess("\u{201C}Hi\u{201D}   there", "en").unwrap();
        assert_eq!(out, "<en>\"Hi\" there.</en>");
    }

    #[test]
    fn preprocess_strips_emoji() {
        let out = preprocess("Hello \u{1F600} world", "en").unwrap();
        assert!(!out.contains('\u{1F600}'));
    }

    #[test]
    fn chunk_text_splits_on_real_sentence_boundaries_not_abbreviations() {
        let chunks = chunk_text("Hello Mr. Smith. How are you? I am fine.", 300);
        assert_eq!(chunks.len(), 1, "short text should stay in one chunk: {chunks:?}");
        assert!(chunks[0].contains("Mr. Smith."));
    }

    #[test]
    fn chunk_text_splits_when_exceeding_max_len() {
        let a = "A".repeat(50);
        let b = "B".repeat(50);
        let text = format!("{a}. {b}.");
        let chunks = chunk_text(&text, 60);
        assert_eq!(chunks.len(), 2, "{chunks:?}");
    }

    #[test]
    fn text_to_ids_pads_rows_to_the_batch_max_length() {
        let indexer = UnicodeIndexer { table: HashMap::from([('a' as u32, 5i64), ('<' as u32, 1), ('e' as u32, 2), ('n' as u32, 3), ('>' as u32, 4)]) };
        let (ids, mask, max_len) = text_to_ids(&indexer, &["a".to_string()], &["en".to_string()]).unwrap();
        assert_eq!(ids.len(), 1);
        assert_eq!(ids[0].len(), max_len);
        assert_eq!(mask[0].len(), max_len);
    }

    #[test]
    fn parse_config_reads_real_field_shapes() {
        let json = r#"{"ae": {"sample_rate": 44100, "base_chunk_size": 512}, "ttl": {"chunk_compress_factor": 6, "latent_dim": 24}}"#;
        let cfg = SupertonicConfig::parse(json).unwrap();
        assert_eq!(cfg.sample_rate, 44100);
        assert_eq!(cfg.base_chunk_size, 512);
        assert_eq!(cfg.chunk_compress_factor, 6);
        assert_eq!(cfg.latent_dim, 24);
    }

    #[test]
    fn load_voice_style_flattens_3d_arrays_and_reads_shape() {
        let json = r#"{
            "style_ttl": {"dims": [1, 2, 3], "data": [[[1.0, 2.0, 3.0], [4.0, 5.0, 6.0]]]},
            "style_dp":  {"dims": [1, 1, 2], "data": [[[7.0, 8.0]]]}
        }"#;
        let style = load_voice_style(json).unwrap();
        assert_eq!(style.ttl_shape, vec![1, 2, 3]);
        assert_eq!(style.ttl, vec![1.0, 2.0, 3.0, 4.0, 5.0, 6.0]);
        assert_eq!(style.dp_shape, vec![1, 1, 2]);
        assert_eq!(style.dp, vec![7.0, 8.0]);
    }
}

/// The Supertonic language code for an ISO 639-3 code `whatlang` reports, when Supertonic speaks it.
fn code_of(iso3: &str) -> Option<&'static str> {
    Some(match iso3 {
        "eng" => "en",
        "kor" => "ko",
        "jpn" => "ja",
        "arb" | "ara" => "ar",
        "bul" => "bg",
        "ces" => "cs",
        "dan" => "da",
        "deu" => "de",
        "ell" => "el",
        "spa" => "es",
        "est" => "et",
        "fin" => "fi",
        "fra" => "fr",
        "hin" => "hi",
        "hrv" => "hr",
        "hun" => "hu",
        "ind" => "id",
        "ita" => "it",
        "lit" => "lt",
        "lav" => "lv",
        "nld" => "nl",
        "pol" => "pl",
        "por" => "pt",
        "ron" => "ro",
        "rus" => "ru",
        "slk" => "sk",
        "slv" => "sl",
        "swe" => "sv",
        "tur" => "tr",
        "ukr" => "uk",
        "vie" => "vi",
        _ => return None,
    })
}

/// Works out which language a text is in, for Supertonic (whose voices have no language of their own: the
/// language is told to the model with every text). A short text or a mixed one is often not clear, so the
/// language of the last clear text is kept for it - a sentence like "Ja." in a German book stays German.
#[derive(Debug, Clone)]
pub struct LanguageGuess {
    last: &'static str,
}

impl Default for LanguageGuess {
    fn default() -> Self {
        Self { last: "en" }
    }
}

impl LanguageGuess {
    /// Starts with a language (`"en"` when it is not one Supertonic speaks).
    pub fn starting_with(code: &str) -> Self {
        Self { last: AVAILABLE_LANGUAGES.iter().copied().find(|c| *c == code && *c != "na").unwrap_or("en") }
    }

    /// The language to speak `text` in.
    pub fn of(&mut self, text: &str) -> &'static str {
        if let Some(info) = whatlang::detect(text) {
            // Scripts that only one language uses are certain however short; others need a clear result.
            let script_only = matches!(info.script(), whatlang::Script::Hangul | whatlang::Script::Hiragana | whatlang::Script::Katakana);
            if info.is_reliable() || (script_only && info.confidence() > 0.2) {
                if let Some(code) = code_of(info.lang().code()) {
                    self.last = code;
                }
            }
        }
        self.last
    }
}

#[cfg(test)]
mod language_tests {
    use super::*;

    #[test]
    fn the_language_of_a_text_is_found_and_short_texts_keep_the_last_one() {
        let mut g = LanguageGuess::default();
        assert_eq!(g.of("The quick brown fox jumps over the lazy dog, and then it goes home."), "en");
        assert_eq!(g.of("Der schnelle braune Fuchs springt über den faulen Hund und geht dann nach Hause."), "de");
        assert_eq!(g.of("Ja."), "de", "a short text keeps the language before it");
        assert_eq!(g.of("Le renard brun rapide saute par-dessus le chien paresseux et rentre ensuite à la maison."), "fr");
        assert_eq!(g.of("안녕하세요, 만나서 반갑습니다."), "ko");
        assert_eq!(g.of("Быстрая коричневая лиса прыгает через ленивую собаку и идёт домой."), "ru");
        assert_eq!(LanguageGuess::starting_with("xx").of("?"), "en");
        assert!(AVAILABLE_LANGUAGES.contains(&LanguageGuess::default().of("Hola")));
    }
}
