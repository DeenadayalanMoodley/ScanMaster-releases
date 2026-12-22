//! Choosing a voice by language: a paragraph tagged with a language (Format > Language, Detect Languages with AI) is
//! read with a voice of that language when the engine in use has one. Works on any engine whose voices say what
//! language they speak: the caller gives `(voice id, language tag)` pairs and nothing here knows an engine.

/// The language part of a tag, lower case, with the old and alternative codes brought together: `fr-FR` and `fr_CA`
/// are `fr`; `nb` and `nn` are `no`; `iw` is `he`; `ji` is `yi`; `in` is `id`. Empty when there is no language.
pub fn primary(tag: &str) -> String {
    let p = tag.trim().split(['-', '_']).next().unwrap_or("").to_ascii_lowercase();
    match p.as_str() {
        "nb" | "nn" => "no".to_string(),
        "iw" => "he".to_string(),
        "ji" => "yi".to_string(),
        "in" => "id".to_string(),
        _ => p,
    }
}

/// The region of a tag (`fr-CA` is `CA`), upper case, or empty.
fn region(tag: &str) -> String {
    tag.trim().split(['-', '_']).skip(1).find(|part| part.len() == 2 && part.chars().all(|c| c.is_ascii_alphabetic())).unwrap_or("").to_ascii_uppercase()
}

/// The voice to read a paragraph in `wanted` with: `None` when the voice in use already speaks that language (or the
/// tag names none), and otherwise the first voice that does, one of the same region first. `current` is the voice
/// reading now (its id), `voices` the engine's voices as `(id, language tag)`.
pub fn voice_for(voices: &[(String, String)], current: Option<&str>, wanted: &str) -> Option<String> {
    let language = primary(wanted);
    if language.is_empty() {
        return None;
    }
    let current_language = current.and_then(|c| voices.iter().find(|(id, _)| id == c)).map(|(_, tag)| primary(tag));
    if current_language.as_deref() == Some(language.as_str()) {
        return None;
    }
    let speaking: Vec<&(String, String)> = voices.iter().filter(|(_, tag)| primary(tag) == language).collect();
    let region = region(wanted);
    speaking
        .iter()
        .find(|(_, tag)| !region.is_empty() && self::region(tag) == region)
        .or_else(|| speaking.first())
        .map(|(id, _)| id.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn voices() -> Vec<(String, String)> {
        [("Maeve", "en-GB"), ("Freya", "en-US"), ("Coralie", "fr-FR"), ("Clemence", "fr-CA"), ("Nele", "de-DE"), ("Ingrid", "nb-NO")]
            .iter()
            .map(|(a, b)| (a.to_string(), b.to_string()))
            .collect()
    }

    #[test]
    fn the_language_of_a_tag_is_its_first_part_with_the_old_codes_brought_together() {
        assert_eq!(primary("fr-FR"), "fr");
        assert_eq!(primary("FR_ca"), "fr");
        assert_eq!(primary("nb-NO"), "no");
        assert_eq!(primary("nn"), "no");
        assert_eq!(primary("iw"), "he");
        assert_eq!(primary(""), "");
    }

    #[test]
    fn a_voice_that_already_speaks_the_language_stays() {
        assert_eq!(voice_for(&voices(), Some("Maeve"), "en-US"), None);
        assert_eq!(voice_for(&voices(), Some("Coralie"), "fr"), None);
    }

    #[test]
    fn another_language_gets_a_voice_of_that_language_the_same_region_first() {
        assert_eq!(voice_for(&voices(), Some("Maeve"), "de").as_deref(), Some("Nele"));
        assert_eq!(voice_for(&voices(), Some("Maeve"), "fr").as_deref(), Some("Coralie"));
        assert_eq!(voice_for(&voices(), Some("Maeve"), "fr-CA").as_deref(), Some("Clemence"));
        assert_eq!(voice_for(&voices(), Some("Maeve"), "no").as_deref(), Some("Ingrid"));
    }

    #[test]
    fn nothing_changes_when_there_is_no_voice_for_the_language_or_no_language() {
        assert_eq!(voice_for(&voices(), Some("Maeve"), "ja"), None);
        assert_eq!(voice_for(&voices(), Some("Maeve"), ""), None);
        assert_eq!(voice_for(&[], Some("x"), "fr"), None);
    }

    #[test]
    fn an_unknown_current_voice_is_replaced_by_one_of_the_language() {
        assert_eq!(voice_for(&voices(), None, "fr").as_deref(), Some("Coralie"));
        assert_eq!(voice_for(&voices(), Some("Gone"), "de").as_deref(), Some("Nele"));
    }
}
