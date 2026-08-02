//! Maps ScanMaster's document/spell language tags to the codes external
//! engines expect - direct port of `ScanMaster.Core/Lang/LangTags.cs`.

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

#[cfg(test)]
mod tests {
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
