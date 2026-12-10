//! Plain-text import/export - Rust port of `legacy/ScanMaster.Core/Import/
//! PlainTextImporter.cs` / `legacy/ScanMaster.Core/Export/PlainTextExporter.cs`.

use crate::dom::{Block, BlockType, Document, DocumentMetadata, Page, Run};

/// Matches `ImportOptions.LinesPerPage`'s C# default (50), auto-bumped to
/// 200 for very large documents (over 10,000 lines) the same way the C#
/// importer does, so a huge text file doesn't produce thousands of
/// single-page-worth-of-lines pages.
pub fn import_text(text: &str, title: &str) -> Document {
    // A form feed ends a page (export writes one after each); a file without any is one run of lines.
    let mut segments: Vec<&str> = text.split('\x0C').collect();
    if segments.len() > 1 && segments.last().is_some_and(|l| l.trim().is_empty()) {
        segments.pop();
    }
    let total_lines: usize = segments.iter().map(|s| s.lines().count()).sum();
    let lpp = if total_lines > 10_000 { 200usize } else { 50usize };

    let mut pages = Vec::new();
    let mut page_num = 1i32;
    for (i, segment) in segments.iter().enumerate() {
        // The line break right after a form feed belongs to it.
        let segment = if i > 0 { segment.strip_prefix("\r\n").or_else(|| segment.strip_prefix('\n')).unwrap_or(segment) } else { segment };
        let all_lines: Vec<&str> = segment.lines().collect();
        let mut start = 0usize;
        loop {
            let end = (start + lpp).min(all_lines.len());
            if start >= all_lines.len() && !(start == 0 && segments.len() > 1) {
                break;
            }
            let blocks: Vec<Block> = all_lines[start..end]
                .iter()
                .map(|line| Block {
                    block_kind: BlockType::Paragraph,
                    style: "Normal".to_string(),
                    runs: vec![Run { text: (*line).to_string(), ..Default::default() }],
                    ..Default::default()
                })
                .collect();
            pages.push(Page { number: page_num, blocks, ..Default::default() });
            page_num += 1;
            start = end;
            if start >= all_lines.len() {
                break;
            }
        }
    }

    if pages.is_empty() {
        pages.push(Page::default());
    }

    Document {
        metadata: DocumentMetadata { title: title.to_string(), ..Default::default() },
        pages,
        ..Default::default()
    }
}

/// For formats that cannot make words clickable: the address to write after run `i`, when
/// a web, mail or phone link ends there and its words do not already say the address.
pub(crate) fn link_address_after(runs: &[crate::dom::Run], i: usize) -> Option<String> {
    let link = runs[i].link.as_deref()?;
    if runs.get(i + 1).is_some_and(|next| next.link.as_deref() == Some(link)) {
        return None;
    }
    let link = crate::safe_markup::safe_href(link)?;
    let lower = link.to_ascii_lowercase();
    if !["http:", "https:", "mailto:", "tel:"].iter().any(|p| lower.starts_with(p)) {
        return None;
    }
    let start = runs[..i].iter().rposition(|r| r.link != runs[i].link).map_or(0, |p| p + 1);
    let words: String = runs[start..=i].iter().map(|r| r.text.as_str()).collect();
    let bare = |s: &str| {
        let s = s.trim().trim_end_matches('/').to_ascii_lowercase();
        ["https://", "http://", "mailto:", "tel:"].iter().find_map(|p| s.strip_prefix(p).map(str::to_string)).unwrap_or(s)
    };
    (bare(&words) != bare(&link)).then_some(link)
}

/// One line per block's concatenated run text, a form-feed between pages -
/// same shape as `PlainTextExporter`'s output (a real page separator
/// convention, not just a blank line, so a downstream reader can tell pages
/// apart).
pub fn export_text(doc: &Document) -> String {
    let mut out = String::new();
    for page in &doc.pages {
        let markers = crate::dom::list_markers(&page.blocks);
        for (block, marker) in page.blocks.iter().zip(&markers) {
            // A list item says what it is: its marker ("•", "3.", "b.") after two spaces per nesting level.
            if let Some(m) = marker {
                out.push_str(&"  ".repeat(block.level.clamp(1, 9) as usize - 1));
                out.push_str(m);
                out.push(' ');
            }
            for (i, run) in block.runs.iter().enumerate() {
                out.push_str(&run.text);
                if let Some(address) = link_address_after(&block.runs, i) {
                    out.push_str(&format!(" <{address}>"));
                }
            }
            out.push('\n');
        }
        out.push_str("\x0C\n");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_text_says_where_a_link_leads() {
        let run = |t: &str, link: &str| crate::dom::Run { text: t.into(), link: Some(link.into()), ..Default::default() };
        let doc = crate::dom::Document {
            pages: vec![crate::dom::Page {
                blocks: vec![crate::dom::Block {
                    runs: vec![run("the ", "https://example.com/"), run("site", "https://example.com/"), crate::dom::Run { text: ", ".into(), ..Default::default() }, run("example.org", "https://example.org/")],
                    ..Default::default()
                }],
                ..Default::default()
            }],
            ..Default::default()
        };
        assert!(export_text(&doc).starts_with("the site <https://example.com/>, example.org\n"));
    }

    #[test]
    fn import_builds_one_paragraph_per_line() {
        let doc = import_text("First line\nSecond line\n\nFourth line", "My Doc");
        assert_eq!(doc.metadata.title, "My Doc");
        assert_eq!(doc.pages.len(), 1);
        let blocks = &doc.pages[0].blocks;
        assert_eq!(blocks.len(), 4);
        assert_eq!(blocks[0].runs[0].text, "First line");
        assert_eq!(blocks[2].runs[0].text, "");
        assert_eq!(blocks[3].runs[0].text, "Fourth line");
    }

    #[test]
    fn import_paginates_at_50_lines() {
        let text = (0..120).map(|i| format!("line {i}")).collect::<Vec<_>>().join("\n");
        let doc = import_text(&text, "Big");
        assert_eq!(doc.pages.len(), 3); // 50 + 50 + 20
        assert_eq!(doc.pages[0].blocks.len(), 50);
        assert_eq!(doc.pages[2].blocks.len(), 20);
        assert_eq!(doc.pages[1].blocks[0].runs[0].text, "line 50");
    }

    #[test]
    fn import_empty_text_produces_one_empty_page() {
        let doc = import_text("", "Empty");
        assert_eq!(doc.pages.len(), 1);
        assert!(doc.pages[0].blocks.is_empty());
    }

    #[test]
    fn export_joins_run_text_and_separates_pages_with_form_feed() {
        let doc = Document {
            pages: vec![
                Page {
                    blocks: vec![Block {
                        runs: vec![
                            Run { text: "Hello, ".to_string(), ..Default::default() },
                            Run { text: "world.".to_string(), ..Default::default() },
                        ],
                        ..Default::default()
                    }],
                    ..Default::default()
                },
                Page {
                    blocks: vec![Block {
                        runs: vec![Run { text: "Page two.".to_string(), ..Default::default() }],
                        ..Default::default()
                    }],
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        let text = export_text(&doc);
        assert!(text.contains("Hello, world.\n"));
        assert!(text.contains('\x0C'));
        assert!(text.contains("Page two.\n"));
    }

    // Plain text is a real, deliberately one-directional format - notes,
    // formatting, styles, images etc. have nothing to round-trip through
    // it, unlike .smdx. Only line TEXT is expected to survive.
    #[test]
    fn import_export_round_trip_preserves_line_text() {
        let original = "Alpha\nBeta\nGamma";
        let doc = import_text(original, "RT");
        let exported = export_text(&doc);
        for line in original.lines() {
            assert!(exported.contains(line), "missing line {line:?} in exported text");
        }
    }
}
