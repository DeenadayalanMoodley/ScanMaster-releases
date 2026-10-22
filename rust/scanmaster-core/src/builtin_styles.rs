//! Rust port of `legacy/ScanMaster.Core/Dom/BuiltinStyles.cs`.

use std::collections::HashMap;

use crate::dom::Style;

/// Half-points: 24pt = 48, 18pt = 36, 14pt = 28, 13pt = 26, 12pt = 24,
/// 10pt = 20. (The C# original, and this port until 2026-09, used 480/360/...,
/// ten times too big: every consumer divides by 2, so Heading 1 came out at
/// 240pt in the Styles dialog, when applied, and in DOCX/HTML exports. See
/// [`repair_legacy_size`] for files saved with those values.)
#[allow(clippy::too_many_arguments)]
fn paragraph_style(
    name: &str,
    based_on: Option<&str>,
    bold: Option<bool>,
    italic: Option<bool>,
    face: &str,
    size_hp: i32,
    space_before: i32,
    space_after: i32,
    alignment: Option<&str>,
    style_type: &str,
) -> Style {
    Style {
        name: name.to_string(),
        based_on: based_on.map(str::to_string),
        style_type: style_type.to_string(),
        bold,
        italic,
        font_face: Some(face.to_string()),
        font_size: Some(size_hp),
        space_before: Some(space_before),
        space_after: Some(space_after),
        alignment: alignment.map(str::to_string),
        ..Style::default()
    }
}

/// Character style helper - only carries character-level properties.
fn character_style(
    name: &str,
    bold: Option<bool>,
    italic: Option<bool>,
    underline: Option<bool>,
    face: Option<&str>,
    colour: Option<&str>,
) -> Style {
    Style {
        name: name.to_string(),
        based_on: None,
        style_type: "character".to_string(),
        bold,
        italic,
        underline,
        font_face: face.map(str::to_string),
        colour: colour.map(str::to_string),
        ..Style::default()
    }
}

/// A character style with no look of its own (like the ready-made Speaker styles): what Detect Speakers
/// makes for the fifth speaker onwards, so each can still be given a voice.
pub fn plain_character_style(name: &str) -> Style {
    character_style(name, None, None, None, None, None)
}

/// All built-in styles, in the same order as the C# `All` array.
pub fn all() -> Vec<Style> {
    vec![
        paragraph_style("Normal", None, Some(false), Some(false), "Times New Roman", 24, 0, 0, None, "paragraph"),
        // Headings are linked styles in Word (paragraph-or-character).
        paragraph_style("Heading 1", Some("Normal"), Some(true), Some(false), "Arial", 48, 240, 120, None, "linked"),
        paragraph_style("Heading 2", Some("Normal"), Some(true), Some(false), "Arial", 36, 200, 100, None, "linked"),
        paragraph_style("Heading 3", Some("Normal"), Some(true), Some(true), "Arial", 28, 160, 80, None, "linked"),
        paragraph_style("Heading 4", Some("Normal"), Some(true), Some(false), "Arial", 26, 0, 0, None, "linked"),
        paragraph_style("Heading 5", Some("Normal"), Some(true), Some(true), "Arial", 24, 0, 0, None, "linked"),
        paragraph_style("Heading 6", Some("Normal"), Some(false), Some(true), "Arial", 24, 0, 0, None, "linked"),
        paragraph_style("Quote", Some("Normal"), Some(false), Some(true), "Times New Roman", 24, 0, 0, None, "paragraph"),
        paragraph_style("Code", Some("Normal"), Some(false), Some(false), "Courier New", 20, 0, 0, None, "paragraph"),
        paragraph_style("Header", Some("Normal"), Some(false), Some(false), "Times New Roman", 24, 0, 0, Some("right"), "paragraph"),
        paragraph_style("Footer", Some("Normal"), Some(false), Some(false), "Times New Roman", 24, 0, 0, Some("center"), "paragraph"),
        paragraph_style("Caption", Some("Normal"), Some(false), Some(true), "Times New Roman", 20, 0, 0, None, "paragraph"),
        // Built-in character styles.
        character_style("Emphasis", None, Some(true), None, None, None),
        character_style("Strong", Some(true), None, None, None, None),
        character_style("Code Char", None, Some(false), None, Some("Courier New"), None),
        // Speakers in a dialogue: no look of their own, a voice each in
        // Speech Settings > Document Elements.
        character_style("Speaker 1", None, None, None, None, None),
        character_style("Speaker 2", None, None, None, None, None),
        character_style("Speaker 3", None, None, None, None, None),
        character_style("Speaker 4", None, None, None, None, None),
        // Descriptions of pictures (alt text, long descriptions, PDF
        // import's page descriptions): a voice of their own in Speech
        // Settings > Document Elements.
        character_style(IMAGE_DESCRIPTION, None, None, None, None, None),
    ]
}

/// The character style of picture descriptions, read in its own voice.
pub const IMAGE_DESCRIPTION: &str = "Image Description";

/// Mirrors `BuiltinStyles.CreateDefault()`. Note: the C# dictionary is
/// case-insensitive (`StringComparer.OrdinalIgnoreCase`); this map is
/// exact-keyed by each style's own `Name` (already consistently-cased in
/// `all()` above) - see `Document::style` for case-insensitive lookup.
pub fn create_default() -> HashMap<String, Style> {
    all().into_iter().map(|s| (s.name.clone(), s)).collect()
}

/// Corrects a style saved by a build whose built-in sizes were ten times too
/// big (see `paragraph_style`): a built-in style name carrying exactly the old
/// wrong size gets the real one. Any other size is the user's and is left alone.
pub fn repair_legacy_size(style: &mut Style) {
    let Some(size) = style.font_size else { return };
    if let Some(builtin) = all().into_iter().find(|b| b.name.eq_ignore_ascii_case(&style.name)) {
        if let Some(real) = builtin.font_size {
            if size == real * 10 {
                style.font_size = Some(real);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_sizes_are_real_half_points() {
        let size = |n: &str| all().into_iter().find(|s| s.name == n).and_then(|s| s.font_size);
        assert_eq!(size("Normal"), Some(24), "12pt");
        assert_eq!(size("Heading 1"), Some(48), "24pt");
        assert_eq!(size("Code"), Some(20), "10pt");
    }

    #[test]
    fn repair_legacy_size_fixes_only_the_old_wrong_builtin_values() {
        let mut old = Style { name: "Heading 1".into(), font_size: Some(480), ..Default::default() };
        repair_legacy_size(&mut old);
        assert_eq!(old.font_size, Some(48));
        let mut users = Style { name: "Heading 1".into(), font_size: Some(40), ..Default::default() };
        repair_legacy_size(&mut users);
        assert_eq!(users.font_size, Some(40));
        let mut custom = Style { name: "My Big".into(), font_size: Some(480), ..Default::default() };
        repair_legacy_size(&mut custom);
        assert_eq!(custom.font_size, Some(480));
    }

    #[test]
    fn a_plain_character_style_is_a_character_style_with_no_look_of_its_own() {
        let s = plain_character_style("Speaker 5");
        assert_eq!((s.name.as_str(), s.style_type.as_str()), ("Speaker 5", "character"));
        assert!(s.bold.is_none() && s.italic.is_none() && s.underline.is_none() && s.font_face.is_none() && s.colour.is_none() && s.font_size.is_none());
        // The same as the ready-made Speaker styles.
        let ready = all().into_iter().find(|x| x.name == "Speaker 4").unwrap();
        assert_eq!((ready.style_type, ready.bold, ready.font_face), (s.style_type, s.bold, s.font_face));
    }
}
