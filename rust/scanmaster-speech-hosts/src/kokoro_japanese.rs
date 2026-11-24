//! The Japanese word reader for Kokoro: vibrato (a Viterbi morphological
//! analyser, MIT/Apache-2.0) with the IPAdic dictionary (see
//! `data/ja/IPADIC-COPYING.txt`), built into the program so Japanese voices
//! need nothing extra to be installed. The dictionary is unpacked the first
//! time a Japanese voice is used and kept for the rest of the session.

use scanmaster_core::kokoro::japanese::{JaToken, JapaneseReader};
use std::sync::{Arc, OnceLock};
use vibrato::{Dictionary, Tokenizer};

static DICTIONARY: &[u8] = include_bytes!("../data/ja/ipadic-system.dic.zst");

pub struct VibratoReader {
    tokenizer: Tokenizer,
}

/// The shared reader (loading the dictionary takes a moment, so it is done once).
pub fn shared() -> Result<Arc<dyn JapaneseReader>, String> {
    static READER: OnceLock<Result<Arc<VibratoReader>, String>> = OnceLock::new();
    READER
        .get_or_init(|| {
            let decoder = zstd::Decoder::new(DICTIONARY).map_err(|e| format!("The Japanese dictionary could not be opened: {e}"))?;
            let dictionary = Dictionary::read(decoder).map_err(|e| format!("The Japanese dictionary could not be read: {e}"))?;
            Ok(Arc::new(VibratoReader { tokenizer: Tokenizer::new(dictionary) }))
        })
        .clone()
        .map(|r| r as Arc<dyn JapaneseReader>)
}

impl JapaneseReader for VibratoReader {
    fn analyse(&self, text: &str) -> Vec<JaToken> {
        let mut worker = self.tokenizer.new_worker();
        worker.reset_sentence(text);
        worker.tokenize();
        (0..worker.num_tokens())
            .map(|i| {
                let token = worker.token(i);
                // IPAdic: part of speech (4 fields), conjugation (2), base form, reading, pronunciation.
                let feature: Vec<&str> = token.feature().split(',').collect();
                let pronunciation = feature.get(8).or_else(|| feature.get(7)).copied().filter(|p| *p != "*").unwrap_or("");
                JaToken {
                    surface: token.surface().to_string(),
                    pronunciation: pronunciation.to_string(),
                    pos: feature.first().copied().unwrap_or("").to_string(),
                    pos_detail: feature.get(1).copied().unwrap_or("").to_string(),
                }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_built_in_dictionary_reads_kanji_and_particles() {
        let reader = shared().unwrap();
        let tokens = reader.analyse("今日は東京に行きます。");
        let pron: Vec<(&str, &str)> = tokens.iter().map(|t| (t.surface.as_str(), t.pronunciation.as_str())).collect();
        assert!(pron.contains(&("今日", "キョー")), "{pron:?}");
        assert!(pron.contains(&("は", "ワ")), "{pron:?}");
        assert!(pron.contains(&("東京", "トーキョー")), "{pron:?}");
    }

    #[test]
    fn a_sentence_comes_out_as_japanese_sounds() {
        let reader = shared().unwrap();
        let p = scanmaster_core::kokoro::japanese::JapanesePhonemizer::new(reader, None);
        let out = p.phonemize("今日は2026年10月27日です。");
        assert!(out.contains("kʲoː") || out.contains("kʲoɯ"), "{out}");
        assert!(out.contains("βa"), "the particle は is read wa: {out}");
        assert!(!out.contains("2026") && !out.contains("27"), "numbers are read: {out}");
        assert!(out.ends_with('.'), "{out}");
    }
}
