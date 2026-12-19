//! What a picture is for, which decides how it should be described (the choices of the W3C
//! alternative-text decision tree). Kept on the image block as `image_purpose` (the `key` text);
//! no purpose means informative.

use crate::dom::{Block, BlockType};

/// What the editor shows (and a screen reader says) for a decorative picture. It is never written
/// to a file: decorative pictures are exported with an empty alternative text.
pub const DECORATIVE_LABEL: &str = "Decorative picture";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Purpose {
    #[default]
    Informative,
    Decorative,
    Functional,
    TextImage,
    Complex,
}

impl Purpose {
    pub const ALL: [Purpose; 5] = [Purpose::Informative, Purpose::Decorative, Purpose::Functional, Purpose::TextImage, Purpose::Complex];

    pub fn key(self) -> &'static str {
        match self {
            Purpose::Informative => "informative",
            Purpose::Decorative => "decorative",
            Purpose::Functional => "functional",
            Purpose::TextImage => "text",
            Purpose::Complex => "complex",
        }
    }

    pub fn from_key(key: &str) -> Option<Purpose> {
        Purpose::ALL.into_iter().find(|p| p.key().eq_ignore_ascii_case(key.trim()))
    }

    /// The wording in the Picture Properties list.
    pub fn label(self) -> &'static str {
        match self {
            Purpose::Informative => "Informative (adds information)",
            Purpose::Decorative => "Decorative (adds nothing; screen readers skip it)",
            Purpose::Functional => "Functional (a button or link; describe what it does)",
            Purpose::TextImage => "Picture of text (give the words)",
            Purpose::Complex => "Complex (chart, map or diagram; needs a long description)",
        }
    }

    /// Extra instruction for the AI that writes the description; empty for informative.
    pub fn prompt_hint(self) -> &'static str {
        match self {
            Purpose::Informative | Purpose::Decorative => "",
            Purpose::Functional => "This picture works as a button or link: say what it does or where it leads, not what it looks like.",
            Purpose::TextImage => "This is a picture of text: give the text in it, exactly as written, and nothing about its appearance.",
            Purpose::Complex => "This is a complex graphic: for short alt text, name the kind of graphic and its main point; the detail goes in a long description.",
        }
    }
}

/// The purpose stored on a picture block.
pub fn of(block: &Block) -> Purpose {
    block.image_purpose.as_deref().and_then(Purpose::from_key).unwrap_or_default()
}

/// Puts `purpose` on a picture block: decorative also empties the alternative text (which is how
/// every exporter marks a decorative picture).
pub fn set(block: &mut Block, purpose: Purpose) {
    if block.block_kind != BlockType::Image {
        return;
    }
    block.image_purpose = (purpose != Purpose::Informative).then(|| purpose.key().to_string());
    if purpose == Purpose::Decorative {
        block.image_alt = Some(String::new());
    } else if block.image_alt.as_deref() == Some(DECORATIVE_LABEL) {
        block.image_alt = None;
    }
}

/// Every picture block, table cells included.
pub fn for_each_picture(blocks: &mut [Block], f: &mut dyn FnMut(&mut Block)) {
    for b in blocks {
        if b.block_kind == BlockType::Image {
            f(b);
        }
        if let Some(rows) = b.table_rows.as_mut() {
            for cell in rows.iter_mut().flatten() {
                for_each_picture(cell, f);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(alt: Option<&str>) -> Block {
        Block { block_kind: BlockType::Image, image_alt: alt.map(String::from), ..Default::default() }
    }

    #[test]
    fn keys_round_trip_and_informative_is_the_default() {
        for p in Purpose::ALL {
            assert_eq!(Purpose::from_key(p.key()), Some(p));
        }
        assert_eq!(of(&picture(None)), Purpose::Informative);
    }

    #[test]
    fn decorative_empties_the_description_and_back_again_is_undescribed() {
        let mut b = picture(Some("A line"));
        set(&mut b, Purpose::Decorative);
        assert_eq!(b.image_alt.as_deref(), Some(""));
        assert_eq!(of(&b), Purpose::Decorative);
        let mut back = picture(Some(DECORATIVE_LABEL));
        set(&mut back, Purpose::Informative);
        assert_eq!((back.image_alt, back.image_purpose), (None, None));
    }
}
