//! Markdown import/export - port of `MarkdownExporter.cs`/`MarkdownImporter.cs`.
//!
//! Export is a direct structural port of the C# `AppendBlock`/`AppendInline`
//! CommonMark-writer. Import follows the C# original's own strategy exactly:
//! it does NOT hand-roll a Markdown parser. `MarkdownImporter.cs` uses
//! Markdig to convert Markdown -> HTML, then delegates entirely to
//! `HtmlImporter`. This module does the equivalent with the `pulldown-cmark`
//! crate (CommonMark + tables/strikethrough extensions enabled to match
//! Markdig's `UseAdvancedExtensions()`), then delegates to the already-built
//! `crate::html::import_html`.

use crate::{Block, BlockType, Document, Run};
use pulldown_cmark::{html, Options, Parser};

pub fn export_markdown(doc: &Document) -> String {
    let mut out = String::new();

    if !doc.metadata.title.trim().is_empty() {
        out.push_str("---\n");
        out.push_str(&format!(
            "title: \"{}\"\n",
            doc.metadata.title.replace('"', "\\\"")
        ));
        if !doc.metadata.author.trim().is_empty() {
            out.push_str(&format!(
                "author: \"{}\"\n",
                doc.metadata.author.replace('"', "\\\"")
            ));
        }
        out.push_str("---\n\n");
    }

    let mut first = true;
    for page in &doc.pages {
        if !first {
            out.push('\n');
            out.push_str("---\n\n");
        }
        first = false;
        for block in &page.blocks {
            append_block(&mut out, block);
        }
    }

    out
}

fn append_block(out: &mut String, b: &Block) {
    match b.block_kind {
        BlockType::Heading => {
            out.push_str(&"#".repeat(b.level.max(1) as usize));
            out.push(' ');
            append_inline(out, &b.runs);
            out.push('\n');
            out.push('\n');
        }
        BlockType::Quote => {
            out.push_str("> ");
            append_inline(out, &b.runs);
            out.push('\n');
            out.push('\n');
        }
        BlockType::Code => {
            out.push_str("```\n");
            for r in &b.runs {
                out.push_str(&r.text);
            }
            out.push('\n');
            out.push_str("```\n\n");
        }
        BlockType::List => {
            let bullet = if b.is_ordered { "1." } else { "-" };
            out.push_str(bullet);
            out.push(' ');
            append_inline(out, &b.runs);
            out.push('\n');
        }
        BlockType::Break => {
            out.push('\n');
            out.push_str("---\n\n");
        }
        BlockType::Table if b.table_rows.is_some() => {
            append_table(out, b);
        }
        _ => {
            append_inline(out, &b.runs);
            out.push('\n');
            out.push('\n');
        }
    }
}

fn append_inline(out: &mut String, runs: &[Run]) {
    for r in runs {
        let mut t = r
            .text
            .replace('\\', "\\\\")
            .replace('`', "\\`")
            .replace('*', "\\*")
            .replace('_', "\\_");
        t = if r.bold && r.italic {
            format!("***{t}***")
        } else if r.bold {
            format!("**{t}**")
        } else if r.italic {
            format!("*{t}*")
        } else {
            t
        };
        if r.strikethrough {
            t = format!("~~{t}~~");
        }
        if r.superscript {
            t = format!("^{t}^");
        }
        if r.subscript {
            t = format!("~{t}~");
        }
        out.push_str(&t);
    }
}

fn append_table(out: &mut String, b: &Block) {
    let Some(rows) = &b.table_rows else { return };
    if rows.is_empty() {
        return;
    }
    let cols = rows[0].len();

    append_table_row(out, &rows[0]);
    out.push('|');
    for _ in 0..cols {
        out.push_str(" --- |");
    }
    out.push('\n');

    for row in &rows[1..] {
        append_table_row(out, row);
    }
    out.push('\n');
}

fn append_table_row(out: &mut String, cells: &[Vec<Block>]) {
    out.push('|');
    for cell in cells {
        let mut cell_text = String::new();
        for cb in cell {
            append_inline(&mut cell_text, &cb.runs);
        }
        out.push(' ');
        out.push_str(&cell_text.replace('|', "\\|").replace('\n', " "));
        out.push_str(" |");
    }
    out.push('\n');
}

pub fn import_markdown(md: &str, title: &str) -> Document {
    let mut options = Options::empty();
    options.insert(Options::ENABLE_TABLES);
    options.insert(Options::ENABLE_STRIKETHROUGH);
    options.insert(Options::ENABLE_FOOTNOTES);
    options.insert(Options::ENABLE_TASKLISTS);

    let parser = Parser::new_ext(md, options);
    let mut html_out = String::new();
    html::push_html(&mut html_out, parser);

    crate::html::import_html(&html_out, title)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Document, Page};

    #[test]
    fn export_wraps_heading_and_paragraph_with_blank_line_separation() {
        let doc = Document {
            pages: vec![Page {
                blocks: vec![
                    Block {
                        block_kind: BlockType::Heading,
                        level: 2,
                        runs: vec![Run { text: "Title".to_string(), ..Default::default() }],
                        ..Default::default()
                    },
                    Block {
                        block_kind: BlockType::Paragraph,
                        runs: vec![Run { text: "Body text.".to_string(), ..Default::default() }],
                        ..Default::default()
                    },
                ],
                ..Default::default()
            }],
            ..Default::default()
        };
        let md = export_markdown(&doc);
        assert_eq!(md, "## Title\n\nBody text.\n\n");
    }

    #[test]
    fn export_applies_bold_italic_strikethrough_markers() {
        let doc = Document {
            pages: vec![Page {
                blocks: vec![Block {
                    block_kind: BlockType::Paragraph,
                    runs: vec![
                        Run { text: "bold".to_string(), bold: true, ..Default::default() },
                        Run { text: " and ".to_string(), ..Default::default() },
                        Run {
                            text: "struck".to_string(),
                            strikethrough: true,
                            ..Default::default()
                        },
                    ],
                    ..Default::default()
                }],
                ..Default::default()
            }],
            ..Default::default()
        };
        let md = export_markdown(&doc);
        assert_eq!(md, "**bold** and ~~struck~~\n\n");
    }

    #[test]
    fn export_escapes_markdown_special_characters() {
        let doc = Document {
            pages: vec![Page {
                blocks: vec![Block {
                    block_kind: BlockType::Paragraph,
                    runs: vec![Run {
                        text: "a*b_c`d\\e".to_string(),
                        ..Default::default()
                    }],
                    ..Default::default()
                }],
                ..Default::default()
            }],
            ..Default::default()
        };
        let md = export_markdown(&doc);
        assert_eq!(md, "a\\*b\\_c\\`d\\\\e\n\n");
    }

    #[test]
    fn export_table_emits_header_separator_and_rows() {
        let cell = |text: &str| {
            vec![Block {
                runs: vec![Run { text: text.to_string(), ..Default::default() }],
                ..Default::default()
            }]
        };
        let doc = Document {
            pages: vec![Page {
                blocks: vec![Block {
                    block_kind: BlockType::Table,
                    table_rows: Some(vec![
                        vec![cell("H1"), cell("H2")],
                        vec![cell("R1C1"), cell("R1C2")],
                    ]),
                    ..Default::default()
                }],
                ..Default::default()
            }],
            ..Default::default()
        };
        let md = export_markdown(&doc);
        assert_eq!(md, "| H1 | H2 |\n| --- | --- |\n| R1C1 | R1C2 |\n\n");
    }

    #[test]
    fn import_parses_heading_and_paragraph() {
        let doc = import_markdown("# Title\n\nSome body text.\n", "Doc");
        let blocks = &doc.pages[0].blocks;
        assert_eq!(blocks[0].block_kind, BlockType::Heading);
        assert_eq!(blocks[0].level, 1);
        assert_eq!(blocks[0].runs[0].text, "Title");
        assert_eq!(blocks[1].block_kind, BlockType::Paragraph);
        assert_eq!(blocks[1].runs[0].text, "Some body text.");
    }

    #[test]
    fn import_parses_list_items() {
        // List items carry plain text only (`element_value`, no inline
        // formatting) - the existing, already-shipped scope of
        // `html::import_html`'s "ul"/"ol" case, not something this format
        // widens.
        let doc = import_markdown("- **one**\n- two\n", "Doc");
        let blocks = &doc.pages[0].blocks;
        assert!(blocks
            .iter()
            .any(|b| b.block_kind == BlockType::List && b.runs.iter().any(|r| r.text == "one")));
        assert!(blocks
            .iter()
            .any(|b| b.block_kind == BlockType::List && b.runs.iter().any(|r| r.text == "two")));
    }

    #[test]
    fn import_export_round_trip_preserves_heading_and_paragraph_text() {
        let original = "## Section\n\nA plain paragraph.\n\n";
        let doc = import_markdown(original, "Doc");
        let exported = export_markdown(&doc);
        assert!(exported.contains("## Section"));
        assert!(exported.contains("A plain paragraph."));
    }
}
