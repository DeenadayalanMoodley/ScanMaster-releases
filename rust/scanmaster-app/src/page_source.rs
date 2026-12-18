//! The current page of the active document, as Compare OCR Results needs it:
//! its picture (the page's own scan, or else the picture at the caret) and a
//! way to put recognised text in place of the page's text.

use crate::page_manager;

/// The page's index (0-based) and its picture as PNG.
pub(crate) fn current_page_image() -> Option<(usize, Vec<u8>)> {
    let index = crate::with_active_editor(|e| page_manager::current_page_index(e).max(0) as usize)?;
    let doc = crate::with_active_tab(|t| t.document.clone()).flatten().or_else(|| crate::with_active_editor(|e| e.extract_document().0));
    let own = doc.and_then(|d| {
        let key = d.pages.get(index)?.image_path.clone()?;
        d.image_data.get(&key).cloned()
    });
    let bytes = own.or_else(|| crate::with_active_editor(|e| e.image_at(e.selection().start).map(|i| i.bytes)).flatten())?;
    Some((index, as_png(&bytes)?))
}

/// The picture as PNG (what the OCR engines are given).
pub(crate) fn as_png(bytes: &[u8]) -> Option<Vec<u8>> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Some(bytes.to_vec());
    }
    let img = image::load_from_memory(bytes).ok()?;
    let mut out = Vec::new();
    img.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png).ok()?;
    Some(out)
}

/// Puts `text` in place of the text of page `index`. False when the page is gone.
pub(crate) fn replace_page_text(index: usize, text: &str) -> bool {
    crate::with_active_editor(|e| {
        let range = page_manager::page_content_range(e, index)?;
        let lines: Vec<&str> = text.lines().map(str::trim_end).collect();
        let text = lines.join("\r\n");
        e.replace_range(range, text.trim_matches(['\r', '\n']));
        Some(())
    })
    .flatten()
    .is_some()
}
