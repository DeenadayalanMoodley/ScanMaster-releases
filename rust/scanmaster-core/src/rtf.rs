//! RTF export - Rust port of `ScanMaster.Core/Export/RtfExporter.cs`'s
//! `BuildRtf` (a hand-built string writer, not RichEdit-based - despite
//! that C# file's own stale header comment claiming `EM_STREAMOUT`, the
//! actual `Export()` method never touches a RichEdit control at all).
//!
//! RTF *import* is deliberately NOT here: the C# `RtfImporter` parses RTF
//! by streaming it into an off-screen `RICHEDIT50W` control (`EM_STREAMIN`)
//! and reading back plain text - a genuine Win32/UI dependency this crate
//! doesn't have (`scanmaster-core` is business logic only, no Win32). See
//! `scanmaster-app`'s own RTF import code for that half, which reuses this
//! crate only for the `Document` it produces.

use crate::dom::{Block, BlockType, Document, Run};

/// Matches `RtfExporter.BuildRtf` field-for-field: same font table, same
/// stylesheet (indices 0-8 map to Normal/Heading 1-6/Quote/Code, matching
/// `AppendBlock`'s own `\s{level}` usage for headings), same per-block-kind
/// formatting, same known, deliberately-unimplemented gap (run colour is
/// read but never emitted - the C# exporter's own comment already says so:
/// "simplified: ignore for now"; ported as-is, not silently fixed beyond
/// what the C# version actually does).
pub fn export_rtf(doc: &Document) -> String {
    let mut out = String::new();

    out.push_str(r"{\rtf1\ansi\ansicpg1252\deff0");
    // The document language (\deflang), for spell checkers and screen readers.
    if let Some(lcid) = crate::lang_tags::to_lcid(&doc.metadata.lang) {
        out.push_str(&format!(r"\deflang{lcid}"));
    }

    out.push_str(r"{\fonttbl");
    out.push_str(r"{\f0\froman\fcharset0 Times New Roman;}");
    out.push_str(r"{\f1\fswiss\fcharset0 Arial;}");
    out.push_str(r"{\f2\fmodern\fcharset0 Courier New;}");
    out.push('}');

    out.push_str(r"{\stylesheet");
    out.push_str(r"{\s0\f0\fs24 Normal;}");
    out.push_str(r"{\s1\f1\fs48\b Heading 1;}");
    out.push_str(r"{\s2\f1\fs36\b Heading 2;}");
    out.push_str(r"{\s3\f1\fs28\b\i Heading 3;}");
    out.push_str(r"{\s4\f1\fs26\b Heading 4;}");
    out.push_str(r"{\s5\f1\fs24\b\i Heading 5;}");
    out.push_str(r"{\s6\f1\fs24\i Heading 6;}");
    out.push_str(r"{\s7\f0\fs24\i Quote;}");
    out.push_str(r"{\s8\f2\fs20 Code;}");
    out.push('}');

    out.push('\n');

    for (i, page) in doc.pages.iter().enumerate() {
        if i > 0 {
            out.push_str(r"\page");
            out.push('\n');
        }
        for block in &page.blocks {
            append_block(&mut out, block, crate::lang_tags::to_lcid(&doc.metadata.lang));
        }
    }

    out.push('}');
    out
}

fn append_block(out: &mut String, b: &Block, document_lcid: Option<u32>) {
    let start = out.len();
    append_block_body(out, b);
    // Every paragraph says its language (\langN after its \pard): its own,
    // else the document's. Relying on the group to end a foreign paragraph's
    // language isn't enough - RichEdit carried it into the next paragraph.
    if let Some(lcid) = b.lang.as_deref().and_then(crate::lang_tags::to_lcid).or(document_lcid) {
        let mut from = start;
        while let Some(at) = out[from..].find(r"\pard").map(|i| from + i + r"\pard".len()) {
            let code = format!(r"\lang{lcid}");
            out.insert_str(at, &code);
            from = at + code.len();
        }
    }
}

fn append_block_body(out: &mut String, b: &Block) {
    match b.block_kind {
        BlockType::Heading => {
            let s_idx = b.level;
            out.push_str(&format!(r"{{\pard\s{s_idx}"));
            append_alignment(out, &b.alignment);
            out.push(' ');
            append_runs(out, &b.runs, true, false);
            out.push_str("\\par}\n");
        }
        BlockType::Quote => {
            out.push_str(r"{\pard\s7\li720\ri720\i ");
            append_runs(out, &b.runs, false, false);
            out.push_str("\\par}\n");
        }
        BlockType::Code => {
            out.push_str(r"{\pard\s8\f2\fs20 ");
            append_runs(out, &b.runs, false, true);
            out.push_str("\\par}\n");
        }
        BlockType::List => {
            out.push_str(r"{\pard\s0\li360");
            out.push_str(if b.is_ordered { r"\ql " } else { r" \bullet " });
            append_runs(out, &b.runs, false, false);
            out.push_str("\\par}\n");
        }
        BlockType::Break => {
            out.push_str(r"\page");
            out.push('\n');
        }
        BlockType::Table if b.table_rows.is_some() => {
            for row in b.table_rows.as_ref().unwrap() {
                out.push_str(r"{\trowd");
                let cell_width = 1800;
                for c in 0..row.len() {
                    let right = cell_width * (c as i32 + 1);
                    out.push_str(&format!(r"\cellx{right}"));
                }
                for cell in row {
                    out.push_str(r"\pard\intbl ");
                    for cb in cell {
                        append_runs(out, &cb.runs, false, false);
                    }
                    out.push_str(r"\cell");
                }
                out.push_str("\\row}\n");
            }
        }
        _ => {
            // Paragraph (also the fallback for Image/Table-without-rows,
            // matching the C# switch's own `default:` arm).
            out.push_str(r"{\pard\s0");
            append_alignment(out, &b.alignment);
            if b.indent_left > 0 {
                out.push_str(&format!(r"\li{}", b.indent_left));
            }
            if b.indent_right > 0 {
                out.push_str(&format!(r"\ri{}", b.indent_right));
            }
            if b.space_before > 0 {
                out.push_str(&format!(r"\sb{}", b.space_before));
            }
            if b.space_after > 0 {
                out.push_str(&format!(r"\sa{}", b.space_after));
            }
            out.push(' ');
            append_runs(out, &b.runs, false, false);
            out.push_str("\\par}\n");
        }
    }
}

fn append_alignment(out: &mut String, align: &str) {
    out.push_str(match align {
        "center" => r"\qc",
        "right" => r"\qr",
        "justify" => r"\qj",
        _ => r"\ql",
    });
}

fn append_runs(out: &mut String, runs: &[Run], bold: bool, mono: bool) {
    for r in runs {
        let need_bold = r.bold || bold;
        out.push('{');
        if mono || r.font_face.as_deref() == Some("Courier New") {
            out.push_str(r"\f2");
        }
        if let Some(size) = r.font_size {
            out.push_str(&format!(r"\fs{size}"));
        }
        if need_bold {
            out.push_str(r"\b");
        }
        if r.italic {
            out.push_str(r"\i");
        }
        if r.underline {
            out.push_str(r"\ul");
        }
        if r.strikethrough {
            out.push_str(r"\strike");
        }
        if r.superscript {
            out.push_str(r"\super");
        }
        if r.subscript {
            out.push_str(r"\sub");
        }
        // r.colour: inline colour via \red\green\blue - simplified: ignore
        // for now. Matches RtfExporter.cs's own current behavior exactly,
        // not a gap introduced by this port.
        out.push(' ');
        out.push_str(&escape_rtf(&r.text));
        out.push('}');
    }
}

fn escape_rtf(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        if ch == '\\' || ch == '{' || ch == '}' {
            out.push('\\');
        }
        if (ch as u32) < 128 {
            out.push(ch);
        } else {
            out.push_str(&format!(r"\u{}?", ch as u32));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dom::{Document, Page};

    fn bilingual_doc() -> crate::Document {
        use crate::{Block, BlockType, Run};
        let para = |text: &str, lang: Option<&str>| Block {
            block_kind: BlockType::Paragraph,
            style: "Normal".to_string(),
            runs: vec![Run { text: text.to_string(), ..Default::default() }],
            lang: lang.map(str::to_string),
            ..Default::default()
        };
        crate::Document {
            metadata: crate::DocumentMetadata { title: "Two languages".to_string(), lang: "en".to_string(), ..Default::default() },
            pages: vec![crate::Page {
                number: 1,
                blocks: vec![para("Good morning.", None), para("Bonjour tout le monde.", Some("fr")), para("Goeie more.", Some("af"))],
                ..Default::default()
            }],
            ..Default::default()
        }
    }

    fn block_langs(doc: &crate::Document) -> Vec<Option<String>> {
        doc.pages.iter().flat_map(|p| &p.blocks).filter(|b| !b.runs.is_empty()).map(|b| b.lang.clone()).collect()
    }

    #[test]
    fn paragraph_languages_are_written_to_rtf() {
        let rtf = export_rtf(&bilingual_doc());
        assert!(rtf.contains(r"\deflang1033"), "{rtf}");
        assert!(rtf.contains(r"\pard\lang1036\s0"), "{rtf}");
        assert!(rtf.contains(r"\pard\lang1078\s0"), "{rtf}");
        assert!(rtf.contains(r"\pard\lang1033\s0"), "{rtf}");
        assert_eq!(rtf.matches(r"\lang").count(), 3);
    }

    #[test]
    fn export_wraps_content_in_rtf_header_and_stylesheet() {
        let doc = Document { pages: vec![Page::default()], ..Default::default() };
        let rtf = export_rtf(&doc);
        assert!(rtf.starts_with(r"{\rtf1\ansi\ansicpg1252\deff0"));
        assert!(rtf.contains(r"\fonttbl"));
        assert!(rtf.contains(r"\stylesheet"));
        assert!(rtf.ends_with('}'));
    }

    #[test]
    fn export_heading_uses_stylesheet_index_and_bold() {
        let doc = Document {
            pages: vec![Page {
                blocks: vec![Block {
                    block_kind: BlockType::Heading,
                    level: 2,
                    runs: vec![Run { text: "Title".to_string(), ..Default::default() }],
                    ..Default::default()
                }],
                ..Default::default()
            }],
            ..Default::default()
        };
        let rtf = export_rtf(&doc);
        // (every paragraph states its language, the document's by default)
        assert!(rtf.contains(r"\pard\lang1033\s2"), "{rtf}");
        assert!(rtf.contains(r"\b"));
        assert!(rtf.contains("Title"));
    }

    #[test]
    fn export_escapes_backslash_braces_and_non_ascii() {
        // Backslash, an opening brace, and a real non-ASCII character (\u00e9,
        // U+00E9 = 233) - each needs different escaping: `\`/`{`/`}` get a
        // literal backslash prefix (kept, not stripped), non-ASCII becomes
        // RTF's `\uN?` escape.
        let doc = Document {
            pages: vec![Page {
                blocks: vec![Block {
                    runs: vec![Run { text: "a\\b{\u{00e9}".to_string(), ..Default::default() }],
                    ..Default::default()
                }],
                ..Default::default()
            }],
            ..Default::default()
        };
        let rtf = export_rtf(&doc);
        let mut expected = String::from("a");
        expected.push('\\');
        expected.push('\\');
        expected.push('b');
        expected.push('\\');
        expected.push('{');
        expected.push_str(r"\u233?");
        assert!(rtf.contains(&expected), "rtf was: {rtf}");
    }

    #[test]
    fn export_multiple_pages_separated_by_page_break() {
        let doc = Document {
            pages: vec![
                Page {
                    blocks: vec![Block {
                        runs: vec![Run { text: "Page one".to_string(), ..Default::default() }],
                        ..Default::default()
                    }],
                    ..Default::default()
                },
                Page {
                    blocks: vec![Block {
                        runs: vec![Run { text: "Page two".to_string(), ..Default::default() }],
                        ..Default::default()
                    }],
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        let rtf = export_rtf(&doc);
        assert!(rtf.contains("Page one"));
        assert!(rtf.contains(r"\page"));
        assert!(rtf.contains("Page two"));
    }

    #[test]
    fn export_table_emits_trowd_cellx_and_cell_content() {
        let cell = Block {
            runs: vec![Run { text: "R1C1".to_string(), ..Default::default() }],
            ..Default::default()
        };
        let doc = Document {
            pages: vec![Page {
                blocks: vec![Block {
                    block_kind: BlockType::Table,
                    table_rows: Some(vec![vec![vec![cell]]]),
                    ..Default::default()
                }],
                ..Default::default()
            }],
            ..Default::default()
        };
        let rtf = export_rtf(&doc);
        assert!(rtf.contains(r"\trowd"));
        assert!(rtf.contains(r"\cellx1800"));
        assert!(rtf.contains("R1C1"));
        assert!(rtf.contains(r"\row}"));
    }
}
