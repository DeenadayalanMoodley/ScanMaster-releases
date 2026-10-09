//! Character (inline) styles: a named style on a stretch of text inside a
//! paragraph - each speaker in a dialogue, for example - like bold or
//! italic but with a name. Speech Settings > Document Elements can give
//! each one its own voice, rate, pauses and effects. A style can also carry
//! formatting (bold, italic, underline, colour, font); the ready-made
//! Speaker styles carry none, so the text looks unchanged.

use scanmaster_core::dom::Style;

/// The ready-made speaker styles (Format > Character Style).
pub(crate) const SPEAKERS: [&str; 4] = ["Speaker 1", "Speaker 2", "Speaker 3", "Speaker 4"];

pub(crate) fn is_character(style: &Style) -> bool {
    style.style_type.eq_ignore_ascii_case("character")
}

/// Every character style: the built-in ones, then the user's own.
pub(crate) fn character_styles() -> Vec<Style> {
    let mut styles: Vec<Style> = scanmaster_core::builtin_styles::all().into_iter().filter(is_character).collect();
    if let Some(custom) = crate::preferences_db_for_dialogs().and_then(|db| db.get_custom_styles().ok()) {
        for s in custom.into_iter().filter(is_character) {
            styles.retain(|b| !b.name.eq_ignore_ascii_case(&s.name));
            styles.push(s);
        }
    }
    styles
}

/// The character style called `name`, if there is one.
pub(crate) fn find(name: &str) -> Option<Style> {
    character_styles().into_iter().find(|s| s.name.eq_ignore_ascii_case(name))
}

/// Puts `style` on the selection: its name, and whatever formatting it
/// carries (only what it turns on - a plain style changes nothing visible).
/// Inserts a long picture description (HTML) after the paragraph at the
/// caret and marks it with the Image Description style, so it is read in
/// that element's voice. The caret ends after it, as before.
pub(crate) fn insert_image_description(editor: &dyn crate::editor_backend::EditorBackend, html: &str) -> bool {
    use crate::editor_backend::SelectionRange;
    let before = editor.document_length();
    if !editor.insert_html_after_paragraph(html) {
        return false;
    }
    let end = editor.selection().end;
    let start = (end - (editor.document_length() - before)).max(0);
    editor.set_selection(SelectionRange { start, end });
    editor.set_char_style(Some(scanmaster_core::builtin_styles::IMAGE_DESCRIPTION));
    editor.set_selection(SelectionRange { start: end, end });
    true
}

pub(crate) fn apply(editor: &dyn crate::editor_backend::EditorBackend, style: &Style) {
    editor.set_char_style(Some(&style.name));
    if let Some(face) = style.font_face.as_deref().filter(|f| !f.is_empty()) {
        editor.set_font_family(face);
    }
    if let Some(half_points) = style.font_size {
        editor.set_font_size(half_points as f64 / 2.0);
    }
    if style.bold == Some(true) {
        editor.set_bold(true);
    }
    if style.italic == Some(true) {
        editor.set_italic(true);
    }
    if style.underline == Some(true) {
        editor.set_underline(true);
    }
    if let Some(rgb) = style.colour.as_deref().and_then(|c| i32::from_str_radix(c.trim_start_matches('#'), 16).ok()) {
        editor.set_foreground_color(rgb);
    }
}

/// Takes the character style off the selection, and the formatting it put
/// on.
pub(crate) fn remove(editor: &dyn crate::editor_backend::EditorBackend) {
    let sel = editor.selection();
    let (start, end) = (sel.start.min(sel.end), sel.start.max(sel.end));
    let styled: Vec<String> = editor
        .char_style_ranges()
        .into_iter()
        .filter(|(s, e, _)| *s < end.max(start + 1) && *e > start)
        .map(|(_, _, n)| n)
        .collect();
    editor.set_char_style(None);
    for name in styled {
        if let Some(style) = find(&name) {
            if style.bold == Some(true) {
                editor.set_bold(false);
            }
            if style.italic == Some(true) {
                editor.set_italic(false);
            }
            if style.underline == Some(true) {
                editor.set_underline(false);
            }
        }
    }
}

thread_local! {
    /// The character style the cursor was last in, for the announcement.
    static LAST_AT_CARET: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

/// After the cursor moves: the name of the character style it has just
/// moved into, if it is a different one (what a screen reader is told, so
/// you can hear who says what).
pub(crate) fn entered_style(editor: &dyn crate::editor_backend::EditorBackend) -> Option<String> {
    let sel = editor.selection();
    let now = if sel.start == sel.end { editor.char_style_at(sel.start) } else { None };
    LAST_AT_CARET.with(|c| {
        let mut last = c.borrow_mut();
        let changed = *last != now;
        *last = now.clone();
        if changed { now } else { None }
    })
}
