//! What a format has no element for, kept inside the file where its readers neither show nor speak
//! it (a `<meta>` in a web page, EPUB or DAISY book; an HTML comment in Markdown), so that opening
//! the file again here gives the document back.
//!
//! What comes back is from a file, so it is treated as untrusted: a picture is only one that was
//! stored with it, and a link only one that exports would write.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::dom::{Block, BlockType, Document, HeaderFooter};

/// The name the headers and footers are stored under.
pub(crate) const HEADER_FOOTER: &str = "scanmaster:header-footer";

#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
struct Stored {
    parts: HeaderFooter,
    /// Pictures the headers and footers use: key -> base64.
    images: BTreeMap<String, String>,
}

fn all_parts(h: &mut HeaderFooter) -> [&mut Vec<Block>; 6] {
    [&mut h.header, &mut h.footer, &mut h.even_header, &mut h.even_footer, &mut h.first_header, &mut h.first_footer]
}

fn walk(blocks: &mut [Block], f: &mut dyn FnMut(&mut Block)) {
    for b in blocks {
        f(b);
        for cell in b.table_rows.iter_mut().flatten().flatten() {
            walk(cell, f);
        }
    }
}

/// JSON with no `<`, `>` or `--` in it, so it can sit in an attribute or an HTML comment.
pub(crate) fn safe_json<T: Serialize>(value: &T) -> Option<String> {
    let json = serde_json::to_string(value).ok()?;
    // None of the three can occur outside a string (a number has at most one minus sign), and
    // inside one an escape means the same.
    Some(json.replace('<', "\\u003c").replace('>', "\\u003e").replace("--", "-\\u002d"))
}

/// The document's headers and footers (and their pictures) as text, or `None` when it has none.
pub(crate) fn header_footer_json(doc: &Document) -> Option<String> {
    use base64::Engine as _;
    if doc.header_footer == HeaderFooter::default() {
        return None;
    }
    let mut stored = Stored { parts: doc.header_footer.clone(), ..Default::default() };
    for part in all_parts(&mut stored.parts) {
        walk(part, &mut |b| {
            if let Some((key, bytes)) = b.image_path.as_deref().and_then(|k| doc.image_data.get_key_value(k)) {
                stored.images.insert(key.clone(), base64::engine::general_purpose::STANDARD.encode(bytes));
            }
        });
    }
    safe_json(&stored)
}

/// Puts headers and footers stored by [`header_footer_json`] into `doc`.
pub(crate) fn apply_header_footer_json(doc: &mut Document, json: &str) {
    use base64::Engine as _;
    let Ok(mut stored) = serde_json::from_str::<Stored>(json) else { return };
    // The pictures get names of their own: the document may already use the stored ones.
    let mut names: BTreeMap<String, String> = BTreeMap::new();
    for (n, (key, data)) in stored.images.iter().enumerate() {
        let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(data) else { continue };
        if bytes.len() > crate::safe_markup::MAX_IMPORTED_IMAGE_BYTES {
            continue;
        }
        let (ext, _) = crate::html::image_ext_mime(&bytes, key);
        let name = format!("images/header{}.{ext}", n + 1);
        doc.image_data.insert(name.clone(), bytes);
        names.insert(key.clone(), name);
    }
    for part in all_parts(&mut stored.parts) {
        walk(part, &mut |b| {
            if b.block_kind == BlockType::Image || b.image_path.is_some() {
                b.image_path = b.image_path.as_ref().and_then(|k| names.get(k).cloned());
            }
            for r in &mut b.runs {
                r.link = r.link.as_deref().and_then(crate::safe_markup::safe_href);
            }
        });
    }
    doc.header_footer = stored.parts;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dom::Run;

    #[test]
    fn headers_come_back_and_nothing_in_the_text_ends_the_attribute_or_comment() {
        let mut doc = Document::default();
        doc.header_footer.header = vec![Block { runs: vec![Run { text: "a --> b <i> -5 \"q\"".into(), ..Default::default() }], indent_first: -360, ..Default::default() }];
        doc.header_footer.footer = vec![Block { block_kind: BlockType::Image, image_path: Some("C:/Windows/secret.png".into()), ..Default::default() }];
        let json = header_footer_json(&doc).unwrap();
        assert!(!json.contains('<') && !json.contains('>') && !json.contains("--"), "{json}");
        let mut back = Document::default();
        apply_header_footer_json(&mut back, &json);
        assert_eq!(back.header_footer.header, doc.header_footer.header);
        // A picture that was not stored with the headers is not followed to a file.
        assert_eq!(back.header_footer.footer[0].image_path, None);
    }
}
