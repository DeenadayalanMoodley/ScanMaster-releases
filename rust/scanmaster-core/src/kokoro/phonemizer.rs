//! One phonemiser per Kokoro voice language: English through misaki's
//! dictionaries (American or British) with espeak-ng for the words they lack,
//! and Spanish, French, Hindi, Italian and Brazilian Portuguese through
//! espeak-ng. Every text first has its numbers, dates and abbreviations
//! written out (see `normalize`).

use super::bantu::BantuPhonemizer;
use super::chinese::ChinesePhonemizer;
use super::espeak_map::{english_fallback, other_language, Espeak};
use super::g2p::KokoroG2P;
use super::japanese::{JapanesePhonemizer, JapaneseReader};
use super::language::Lang;
use super::normalize::normalize;
use std::sync::Arc;

pub struct KokoroPhonemizer {
    lang: Lang,
    english: Option<KokoroG2P>,
    bantu: Option<BantuPhonemizer>,
    chinese: Option<ChinesePhonemizer>,
    japanese: Option<JapanesePhonemizer>,
    espeak: Option<Arc<dyn Espeak>>,
}

impl KokoroPhonemizer {
    /// `espeak` is espeak-ng when it is installed (it comes with the Piper add-on). English
    /// works without it, but then says a word its dictionary lacks letter by letter.
    pub fn new(lang: Lang, espeak: Option<Arc<dyn Espeak>>) -> Result<Self, String> {
        Self::new_with_reader(lang, espeak, None)
    }

    /// `reader` is the Japanese dictionary's analyser, needed for Japanese voices.
    pub fn new_with_reader(lang: Lang, espeak: Option<Arc<dyn Espeak>>, reader: Option<Arc<dyn JapaneseReader>>) -> Result<Self, String> {
        if !lang.is_supported() {
            return Err(format!("Kokoro's {} voices are not supported yet.", lang.display_name()));
        }
        if lang.is_english() {
            let mut g2p = super::load_bundled_g2p_for(lang == Lang::EnGb)?;
            if let Some(e) = &espeak {
                g2p = g2p.with_fallback(english_fallback(e.clone(), lang == Lang::EnGb));
            }
            return Ok(Self { lang, english: Some(g2p), bantu: None, chinese: None, japanese: None, espeak });
        }
        if lang == Lang::Ja {
            let reader = reader.ok_or("Japanese voices need the Japanese dictionary, which is missing.")?;
            let mut english = super::load_bundled_g2p_for(false)?;
            if let Some(e) = &espeak {
                english = english.with_fallback(english_fallback(e.clone(), false));
            }
            return Ok(Self { lang, english: None, bantu: None, chinese: None, japanese: Some(JapanesePhonemizer::new(reader, Some(english))), espeak });
        }
        if lang == Lang::Zh {
            // Latin words inside Chinese text are said in English.
            let mut english = super::load_bundled_g2p_for(false)?;
            if let Some(e) = &espeak {
                english = english.with_fallback(english_fallback(e.clone(), false));
            }
            return Ok(Self { lang, english: None, bantu: None, chinese: Some(ChinesePhonemizer::new(Some(english))), japanese: None, espeak });
        }
        if lang.is_bantu() {
            return Ok(Self { lang, english: None, bantu: Some(BantuPhonemizer::new(lang)?), chinese: None, japanese: None, espeak: None });
        }
        if espeak.is_none() {
            return Err(format!(
                "Kokoro needs espeak-ng to speak {}. Install the Piper add-on in the Plugin Manager; it brings espeak-ng.",
                lang.display_name()
            ));
        }
        Ok(Self { lang, english: None, bantu: None, chinese: None, japanese: None, espeak })
    }

    pub fn lang(&self) -> Lang {
        self.lang
    }

    /// Kokoro's phonemes for `text`.
    pub fn phonemize(&self, text: &str) -> String {
        let text = normalize(text, self.lang);
        if let Some(bantu) = &self.bantu {
            return bantu.phonemize(&text);
        }
        if let Some(chinese) = &self.chinese {
            return chinese.phonemize(&text);
        }
        if let Some(japanese) = &self.japanese {
            return japanese.phonemize(&text);
        }
        match (&self.english, &self.espeak) {
            (Some(g2p), _) => g2p.phonemize(&text),
            (None, Some(espeak)) => other_language(espeak.as_ref(), self.lang, &text),
            (None, None) => String::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Answers with a marker for the voice and the text, in letters espeak's English clean-up leaves alone.
    struct Fake;
    impl Espeak for Fake {
        fn phonemes(&self, voice: &str, text: &str) -> Result<String, String> {
            Ok(match voice {
                "en-us" => "bˈab".to_string(),
                "en-GB-x-rp" => "bˈib".to_string(),
                _ => format!("{voice}|{text}"),
            })
        }
    }

    #[test]
    fn english_says_a_missing_word_with_espeak_and_a_date_in_words() {
        let p = KokoroPhonemizer::new(Lang::EnUs, Some(Arc::new(Fake))).unwrap();
        let out = p.phonemize("Zorblax met us on October 27, 2026.");
        assert!(out.contains("bˈab"), "{out}");
        assert!(!out.contains('❓'), "{out}");
        assert!(out.contains("twenty") || out.contains("twˈɛn"), "the year is spoken: {out}");
        assert!(!out.contains("27") && !out.contains("2026"), "{out}");
    }

    #[test]
    fn british_english_uses_the_british_dictionary_and_voice() {
        let p = KokoroPhonemizer::new(Lang::EnGb, Some(Arc::new(Fake))).unwrap();
        assert!(p.phonemize("Zorblax").contains("bˈib"), "{}", p.phonemize("Zorblax"));
    }

    #[test]
    fn spanish_goes_through_espeak_with_its_date_written_out() {
        let p = KokoroPhonemizer::new(Lang::Es, Some(Arc::new(Fake))).unwrap();
        assert_eq!(p.phonemize("Hola, el 27/10/2026."), "es|Hola, es|el 27 de octubre de 2026.");
    }

    #[test]
    fn a_language_without_espeak_or_support_says_why() {
        let e = KokoroPhonemizer::new(Lang::Fr, None).err().unwrap();
        assert!(e.contains("Piper"), "{e}");
        let e = KokoroPhonemizer::new(Lang::Ja, Some(Arc::new(Fake))).err().unwrap();
        assert!(e.contains("dictionary"), "{e}");
        assert!(KokoroPhonemizer::new(Lang::EnUs, None).is_ok(), "English needs no espeak");
    }
}
