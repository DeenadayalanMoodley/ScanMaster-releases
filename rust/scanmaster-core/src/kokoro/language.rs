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
    /// isiZulu, isiXhosa and Setswana, read by a Spanish or Italian voice (see `bantu`).
    Zu,
    Xh,
    Tn,
}

impl Lang {
    /// The language a Kokoro voice id reads: `ef_dora` reads Spanish, `if_sara@zu` reads isiZulu
    /// with the Italian voice; `None` for an id that does not follow Kokoro's naming.
    pub fn of_voice(id: &str) -> Option<Lang> {
        if let Some((base, suffix)) = id.split_once('@') {
            Lang::of_voice(base)?;
            return match suffix {
                "zu" => Some(Lang::Zu),
                "xh" => Some(Lang::Xh),
                "tn" => Some(Lang::Tn),
                _ => None,
            };
        }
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

    /// The voice Kokoro's model is given: the id without a language suffix.
    pub fn model_voice(id: &str) -> &str {
        id.split_once('@').map_or(id, |(base, _)| base)
    }

    /// The Kokoro voices that read isiZulu, isiXhosa or Setswana: those of the languages whose
    /// vowels are closest to theirs (five clean vowels).
    pub const BANTU_BASE_VOICES: [&'static str; 8] = ["ef_dora", "em_alex", "em_santa", "if_sara", "im_nicola", "pf_dora", "pm_alex", "pm_santa"];

    pub fn is_bantu(self) -> bool {
        matches!(self, Lang::Zu | Lang::Xh | Lang::Tn)
    }

    pub fn is_english(self) -> bool {
        matches!(self, Lang::EnUs | Lang::EnGb)
    }

    /// Whether ScanMaster can phonemise the language. Japanese needs a
    /// reading dictionary of its own and is not done yet.
    pub fn is_supported(self) -> bool {
        !matches!(self, Lang::Ja)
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
            Lang::Zu | Lang::Xh | Lang::Tn => "",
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
            Lang::Zu => "isiZulu (approximate)",
            Lang::Xh => "isiXhosa (approximate)",
            Lang::Tn => "Setswana (approximate)",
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
        assert_eq!(Lang::of_voice("if_sara@zu"), Some(Lang::Zu));
        assert_eq!(Lang::of_voice("ef_dora@xh"), Some(Lang::Xh));
        assert_eq!(Lang::of_voice("pm_alex@tn"), Some(Lang::Tn));
        assert_eq!(Lang::of_voice("if_sara@fr"), None);
        assert_eq!(Lang::model_voice("if_sara@zu"), "if_sara");
        assert_eq!(Lang::model_voice("af_heart"), "af_heart");
        assert_eq!(Lang::of_voice("heart"), None);
        assert_eq!(Lang::of_voice("xx_y"), None);
    }

    #[test]
    fn only_japanese_is_left_out() {
        assert!(Lang::Es.is_supported() && Lang::Hi.is_supported() && Lang::Zh.is_supported());
        assert!(!Lang::Ja.is_supported());
    }
}
