//! The languages Kokoro's voices speak, told from the first letter of a
//! voice id (`af_heart` is American English, `ef_dora` Spanish, ...), and the
//! espeak-ng voice that phonemises each.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    EnUs,
    EnGb,
    Es,
    Fr,
    Hi,
    It,
    PtBr,
    Ja,
    Zh,
}

impl Lang {
    /// The language of a Kokoro voice id; `None` for an id that does not follow Kokoro's naming.
    pub fn of_voice(id: &str) -> Option<Lang> {
        let mut chars = id.chars();
        let (lang, gender, sep) = (chars.next()?, chars.next()?, chars.next()?);
        if sep != '_' || !matches!(gender, 'f' | 'm') {
            return None;
        }
        Some(match lang {
            'a' => Lang::EnUs,
            'b' => Lang::EnGb,
            'e' => Lang::Es,
            'f' => Lang::Fr,
            'h' => Lang::Hi,
            'i' => Lang::It,
            'p' => Lang::PtBr,
            'j' => Lang::Ja,
            'z' => Lang::Zh,
            _ => return None,
        })
    }

    pub fn is_english(self) -> bool {
        matches!(self, Lang::EnUs | Lang::EnGb)
    }

    /// Whether ScanMaster can phonemise the language. Japanese and Chinese need
    /// dictionaries of their own (word splitting and readings) and are not done yet.
    pub fn is_supported(self) -> bool {
        !matches!(self, Lang::Ja | Lang::Zh)
    }

    /// The name espeak-ng knows the language by.
    pub fn espeak_voice(self) -> &'static str {
        match self {
            Lang::EnUs => "en-us",
            Lang::EnGb => "en-GB-x-rp",
            Lang::Es => "es",
            Lang::Fr => "fr",
            Lang::Hi => "hi",
            Lang::It => "it",
            Lang::PtBr => "pt-BR",
            Lang::Ja => "ja",
            Lang::Zh => "cmn",
        }
    }

    /// The language as a speaker would name it, for lists of voices.
    pub fn display_name(self) -> &'static str {
        match self {
            Lang::EnUs => "English (US)",
            Lang::EnGb => "English (UK)",
            Lang::Es => "Spanish",
            Lang::Fr => "French",
            Lang::Hi => "Hindi",
            Lang::It => "Italian",
            Lang::PtBr => "Portuguese (Brazil)",
            Lang::Ja => "Japanese",
            Lang::Zh => "Chinese",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_letter_of_a_voice_id_names_its_language() {
        assert_eq!(Lang::of_voice("af_heart"), Some(Lang::EnUs));
        assert_eq!(Lang::of_voice("bm_george"), Some(Lang::EnGb));
        assert_eq!(Lang::of_voice("ef_dora"), Some(Lang::Es));
        assert_eq!(Lang::of_voice("ff_siwis"), Some(Lang::Fr));
        assert_eq!(Lang::of_voice("hf_alpha"), Some(Lang::Hi));
        assert_eq!(Lang::of_voice("im_nicola"), Some(Lang::It));
        assert_eq!(Lang::of_voice("pf_dora"), Some(Lang::PtBr));
        assert_eq!(Lang::of_voice("jf_alpha"), Some(Lang::Ja));
        assert_eq!(Lang::of_voice("zm_yunxi"), Some(Lang::Zh));
        assert_eq!(Lang::of_voice("heart"), None);
        assert_eq!(Lang::of_voice("xx_y"), None);
    }

    #[test]
    fn only_japanese_and_chinese_are_left_out() {
        assert!(Lang::Es.is_supported() && Lang::Hi.is_supported());
        assert!(!Lang::Ja.is_supported() && !Lang::Zh.is_supported());
    }
}
