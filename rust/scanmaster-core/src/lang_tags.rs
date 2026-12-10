//! Maps ScanMaster's document/spell language tags to the codes external
//! engines expect - direct port of `legacy/ScanMaster.Core/Lang/LangTags.cs`.

use std::collections::HashMap;
use std::sync::OnceLock;

fn bcp47_map() -> &'static HashMap<&'static str, &'static str> {
    static MAP: OnceLock<HashMap<&'static str, &'static str>> = OnceLock::new();
    MAP.get_or_init(|| {
        HashMap::from([
            ("en", "en-US"), ("en-us", "en-US"), ("en-gb", "en-GB"),
            ("af", "af-ZA"), ("ar", "ar-SA"), ("zh", "zh-CN"), ("fr", "fr-FR"),
            ("de", "de-DE"), ("hi", "hi-IN"), ("it", "it-IT"), ("ja", "ja-JP"),
            ("ko", "ko-KR"), ("nl", "nl-NL"), ("pl", "pl-PL"), ("pt", "pt-PT"),
            ("ru", "ru-RU"), ("es", "es-ES"), ("sv", "sv-SE"), ("tr", "tr-TR"),
        ])
    })
}

fn lt_code_map() -> &'static HashMap<&'static str, &'static str> {
    static MAP: OnceLock<HashMap<&'static str, &'static str>> = OnceLock::new();
    MAP.get_or_init(|| {
        HashMap::from([
            ("en", "en-US"), ("en-us", "en-US"), ("en-gb", "en-GB"),
            ("af", "af"), ("ar", "ar"), ("zh", "zh-CN"), ("fr", "fr"),
            ("de", "de-DE"), ("hi", "hi"), ("it", "it"), ("ja", "ja-JP"),
            ("ko", "ko"), ("nl", "nl"), ("pl", "pl-PL"), ("pt", "pt-PT"),
            ("ru", "ru-RU"), ("es", "es"), ("sv", "sv"), ("tr", "tr"),
        ])
    })
}

/// App tag -> BCP-47 (region-qualified where the OS spell engine expects
/// it) - direct port of `LangTags.ToBcp47`. Lookup is case-insensitive,
/// matching the C# original's `StringComparer.OrdinalIgnoreCase`
/// dictionary.
pub fn to_bcp47(app_tag: Option<&str>) -> String {
    match app_tag {
        None => "en-US".to_string(),
        Some(tag) if tag.trim().is_empty() => "en-US".to_string(),
        Some(tag) => bcp47_map().get(tag.to_lowercase().as_str()).map(|s| s.to_string()).unwrap_or_else(|| tag.to_string()),
    }
}

/// App tag -> LanguageTool language code - direct port of
/// `LangTags.ToLanguageToolCode`.
pub fn to_language_tool_code(app_tag: Option<&str>) -> String {
    match app_tag {
        None => "en-US".to_string(),
        Some(tag) if tag.trim().is_empty() => "en-US".to_string(),
        Some(tag) => lt_code_map().get(tag.to_lowercase().as_str()).map(|s| s.to_string()).unwrap_or_else(|| tag.to_string()),
    }
}

/// Windows LCIDs for language tags, for formats that store a number (RTF's
/// `\langN`). Primary tags map to their usual country.
const LCIDS: &[(&str, u32)] = &[
    ("af", 0x0436), ("af-za", 0x0436), ("ar", 0x0401), ("ar-sa", 0x0401), ("bg", 0x0402), ("ca", 0x0403), ("cs", 0x0405),
    ("cy", 0x0452), ("da", 0x0406), ("de", 0x0407), ("de-de", 0x0407), ("de-at", 0x0C07), ("de-ch", 0x0807), ("el", 0x0408),
    ("en", 0x0409), ("en-us", 0x0409), ("en-gb", 0x0809), ("en-au", 0x0C09), ("en-ca", 0x1009), ("en-za", 0x1C09),
    ("es", 0x0C0A), ("es-es", 0x0C0A), ("es-mx", 0x080A), ("et", 0x0425), ("eu", 0x042D), ("fa", 0x0429), ("fi", 0x040B),
    ("fr", 0x040C), ("fr-fr", 0x040C), ("fr-ca", 0x0C0C), ("fr-be", 0x080C), ("ga", 0x083C), ("gl", 0x0456), ("he", 0x040D),
    ("hi", 0x0439), ("hr", 0x041A), ("hu", 0x040E), ("hy", 0x042B), ("id", 0x0421), ("is", 0x040F), ("it", 0x0410),
    ("ja", 0x0411), ("ka", 0x0437), ("ko", 0x0412), ("la", 0x0476), ("lt", 0x0427), ("lv", 0x0426), ("mk", 0x042F),
    ("ms", 0x043E), ("mt", 0x043A), ("nb", 0x0414), ("no", 0x0414), ("nn", 0x0814), ("nl", 0x0413), ("nl-be", 0x0813),
    ("pl", 0x0415), ("pt", 0x0816), ("pt-pt", 0x0816), ("pt-br", 0x0416), ("ro", 0x0418), ("ru", 0x0419), ("sk", 0x041B),
    ("sl", 0x0424), ("sq", 0x041C), ("sr", 0x241A), ("st", 0x0430), ("sv", 0x041D), ("sw", 0x0441), ("ta", 0x0449),
    ("th", 0x041E), ("tn", 0x0432), ("tr", 0x041F), ("uk", 0x0422), ("ur", 0x0420), ("vi", 0x042A), ("xh", 0x0434),
    ("zh", 0x0804), ("zh-cn", 0x0804), ("zh-tw", 0x0404), ("zu", 0x0435),
];

/// Language tag -> Windows LCID (`"fr"` -> 0x040C), None when unknown.
pub fn to_lcid(tag: &str) -> Option<u32> {
    let t = tag.trim().to_ascii_lowercase().replace('_', "-");
    LCIDS.iter().find(|(k, _)| *k == t).or_else(|| {
        let primary = t.split('-').next().unwrap_or("");
        LCIDS.iter().find(|(k, _)| *k == primary)
    }).map(|(_, l)| *l)
}

/// Windows LCID -> language tag (0x040C -> "fr", 0x0809 -> "en-GB"), None when unknown.
pub fn from_lcid(lcid: u32) -> Option<String> {
    LCIDS.iter().find(|(_, l)| *l == lcid).map(|(tag, _)| match tag.split_once('-') {
        Some((language, region)) => format!("{language}-{}", region.to_ascii_uppercase()),
        None => tag.to_string(),
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn language_tags_map_to_lcids() {
        assert_eq!(super::to_lcid("fr"), Some(0x040C));
        assert_eq!(super::to_lcid("en-GB"), Some(0x0809));
        assert_eq!(super::to_lcid("de-LI"), Some(0x0407));
        assert_eq!(super::to_lcid("xx"), None);
    }

    use super::*;

    #[test]
    fn to_bcp47_maps_known_tags_case_insensitively() {
        assert_eq!(to_bcp47(Some("en")), "en-US");
        assert_eq!(to_bcp47(Some("EN")), "en-US");
        assert_eq!(to_bcp47(Some("de")), "de-DE");
        assert_eq!(to_bcp47(Some("en-GB")), "en-GB");
    }

    #[test]
    fn to_bcp47_falls_back_to_the_tag_itself_when_unmapped() {
        assert_eq!(to_bcp47(Some("xx-YY")), "xx-YY");
    }

    #[test]
    fn to_bcp47_defaults_to_en_us_for_none_or_empty() {
        assert_eq!(to_bcp47(None), "en-US");
        assert_eq!(to_bcp47(Some("")), "en-US");
        assert_eq!(to_bcp47(Some("  ")), "en-US");
    }

    #[test]
    fn to_language_tool_code_maps_known_tags() {
        assert_eq!(to_language_tool_code(Some("fr")), "fr");
        assert_eq!(to_language_tool_code(Some("pt")), "pt-PT");
        assert_eq!(to_language_tool_code(Some("en")), "en-US");
    }
}
