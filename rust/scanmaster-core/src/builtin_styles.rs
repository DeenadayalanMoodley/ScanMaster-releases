//! Rust port of `ScanMaster.Core/Dom/BuiltinStyles.cs`.

use std::collections::HashMap;

use crate::dom::Style;

/// Half-points: 24pt = 480, 18pt = 360, 14pt = 280, 13pt = 260, 12pt = 240,
/// 10pt = 200 - matching the C# helper's own comment.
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

/// All built-in styles, in the same order as the C# `All` array.
pub fn all() -> Vec<Style> {
    vec![
        paragraph_style("Normal", None, Some(false), Some(false), "Times New Roman", 240, 0, 0, None, "paragraph"),
        // Headings are linked styles in Word (paragraph-or-character).
        paragraph_style("Heading 1", Some("Normal"), Some(true), Some(false), "Arial", 480, 240, 120, None, "linked"),
        paragraph_style("Heading 2", Some("Normal"), Some(true), Some(false), "Arial", 360, 200, 100, None, "linked"),
        paragraph_style("Heading 3", Some("Normal"), Some(true), Some(true), "Arial", 280, 160, 80, None, "linked"),
        paragraph_style("Heading 4", Some("Normal"), Some(true), Some(false), "Arial", 260, 0, 0, None, "linked"),
        paragraph_style("Heading 5", Some("Normal"), Some(true), Some(true), "Arial", 240, 0, 0, None, "linked"),
        paragraph_style("Heading 6", Some("Normal"), Some(false), Some(true), "Arial", 240, 0, 0, None, "linked"),
        paragraph_style("Quote", Some("Normal"), Some(false), Some(true), "Times New Roman", 240, 0, 0, None, "paragraph"),
        paragraph_style("Code", Some("Normal"), Some(false), Some(false), "Courier New", 200, 0, 0, None, "paragraph"),
        paragraph_style("Header", Some("Normal"), Some(false), Some(false), "Times New Roman", 240, 0, 0, Some("right"), "paragraph"),
        paragraph_style("Footer", Some("Normal"), Some(false), Some(false), "Times New Roman", 240, 0, 0, Some("center"), "paragraph"),
        paragraph_style("Caption", Some("Normal"), Some(false), Some(true), "Times New Roman", 200, 0, 0, None, "paragraph"),
        // Built-in character styles.
        character_style("Emphasis", None, Some(true), None, None, None),
        character_style("Strong", Some(true), None, None, None, None),
        character_style("Code Char", None, Some(false), None, Some("Courier New"), None),
    ]
}

/// Mirrors `BuiltinStyles.CreateDefault()`. Note: the C# dictionary is
/// case-insensitive (`StringComparer.OrdinalIgnoreCase`); this map is
/// exact-keyed by each style's own `Name` (already consistently-cased in
/// `all()` above) - see `Document::style` for case-insensitive lookup.
pub fn create_default() -> HashMap<String, Style> {
    all().into_iter().map(|s| (s.name.clone(), s)).collect()
}
