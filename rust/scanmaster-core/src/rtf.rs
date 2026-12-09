//! RTF export - Rust port of `legacy/ScanMaster.Core/Export/RtfExporter.cs`'s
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

use std::collections::{HashMap, HashSet};

use crate::dom::{Block, BlockType, DocComment, Document, Run};

/// Comments and bookmarks: where each starts and ends (the first and last
/// of its runs), so `append_runs` can write RTF's markers around them -
/// `{\*\bkmkstart}`/`{\*\bkmkend}` for a bookmark, `{\*\atrfstart}`/
/// `{\*\atrfend}` and an `{\*\annotation}` (Word's comments) for a comment.
#[derive(Default)]
struct Marks {
    comments: HashMap<String, (usize, DocComment)>,
    first: HashSet<*const Run>,
    last: HashSet<*const Run>,
    first_bookmark: HashSet<*const Run>,
    last_bookmark: HashSet<*const Run>,
}

thread_local! {
    static MARKS: std::cell::RefCell<Marks> = std::cell::RefCell::new(Marks::default());
}

fn prepare_marks(doc: &Document) {
    let mut m = Marks::default();
    for (i, c) in doc.comments.iter().enumerate() {
        m.comments.insert(c.id.clone(), (i + 1, c.clone()));
    }
    let mut first_c: HashMap<String, *const Run> = HashMap::new();
    let mut last_c: HashMap<String, *const Run> = HashMap::new();
    let mut first_b: HashMap<String, *const Run> = HashMap::new();
    let mut last_b: HashMap<String, *const Run> = HashMap::new();
    let mut visit = |r: &Run| {
        if let Some(id) = r.comment_id.as_deref().filter(|id| m.comments.contains_key(*id)) {
            first_c.entry(id.to_string()).or_insert(r as *const Run);
            last_c.insert(id.to_string(), r as *const Run);
        }
        if let Some(name) = r.bookmark.as_deref().filter(|n| !n.is_empty()) {
            first_b.entry(name.to_string()).or_insert(r as *const Run);
            last_b.insert(name.to_string(), r as *const Run);
        }
    };
    for b in doc.pages.iter().flat_map(|p| &p.blocks) {
        b.runs.iter().for_each(&mut visit);
        for cb in b.table_rows.iter().flatten().flatten().flatten() {
            cb.runs.iter().for_each(&mut visit);
        }
    }
    m.first = first_c.into_values().collect();
    m.last = last_c.into_values().collect();
    m.first_bookmark = first_b.into_values().collect();
    m.last_bookmark = last_b.into_values().collect();
    MARKS.with(|x| *x.borrow_mut() = m);
}

/// A bookmark name RTF readers (Word) accept: letters, digits, underscores.
fn rtf_bookmark_name(name: &str) -> String {
    let s: String = name.chars().map(|c| if c.is_alphanumeric() { c } else { '_' }).collect();
    if s.chars().next().is_some_and(char::is_alphabetic) { s } else { format!("B_{s}") }
}

fn marks_before(out: &mut String, r: &Run) {
    let key = r as *const Run;
    MARKS.with(|m| {
        let m = m.borrow();
        if let Some(name) = r.bookmark.as_deref().filter(|_| m.first_bookmark.contains(&key)) {
            out.push_str(&format!("{{\\*\\bkmkstart {}}}", escape_rtf(&rtf_bookmark_name(name))));
        }
        if let Some((n, _)) = r.comment_id.as_deref().and_then(|id| m.comments.get(id)).filter(|_| m.first.contains(&key)) {
            out.push_str(&format!("{{\\*\\atrfstart {n}}}"));
        }
    });
}

/// A comment's date ("YYYY-MM-DDThh:mm:ss") as RTF's packed DTTM number.
fn dttm(date: &str) -> Option<u32> {
    let num = |a: usize, b: usize| date.get(a..b).and_then(|s| s.parse::<u32>().ok());
    let (y, mo, d) = (num(0, 4)?, num(5, 7)?, num(8, 10)?);
    let (h, mi) = (num(11, 13).unwrap_or(0), num(14, 16).unwrap_or(0));
    if !(1900..2412).contains(&y) || !(1..=12).contains(&mo) || !(1..=31).contains(&d) || h > 23 || mi > 59 {
        return None;
    }
    // Day of the week (0 = Sunday), Zeller-style.
    let (yy, mm) = if mo < 3 { (y - 1, mo + 12) } else { (y, mo) };
    let wd = (d + (13 * (mm + 1)) / 5 + yy + yy / 4 - yy / 100 + yy / 400 + 6) % 7;
    Some(mi | (h << 6) | (d << 11) | (mo << 16) | ((y - 1900) << 20) | (wd << 29))
}

fn annotation(n: usize, c: &DocComment) -> String {
    let initials: String = c.author.split_whitespace().filter_map(|p| p.chars().next()).collect();
    let date = dttm(&c.date).map(|v| format!("{{\\*\\atndate {}}}", v as i32)).unwrap_or_default();
    format!(
        "{{\\*\\atnid {}}}{{\\*\\atnauthor {}}}\\chatn{{\\*\\annotation{{\\*\\atnref {n}}}{date}{}}}",
        escape_rtf(&initials),
        escape_rtf(&c.author),
        c.text.split('\n').map(|l| format!("{{\\pard\\plain {}\\par}}", escape_rtf(l.trim_end_matches('\r')))).collect::<String>()
    )
}

/// Comments whose text has gone still go in, at the end.
fn orphan_comments(doc: &Document) -> String {
    let anchored: HashSet<&str> = doc
        .pages
        .iter()
        .flat_map(|p| &p.blocks)
        .flat_map(|b| b.runs.iter().chain(b.table_rows.iter().flatten().flatten().flatten().flat_map(|cb| &cb.runs)))
        .filter_map(|r| r.comment_id.as_deref())
        .collect();
    let mut out = String::new();
    for (i, c) in doc.comments.iter().enumerate() {
        if !anchored.contains(c.id.as_str()) {
            out.push_str(&format!("{{\\*\\atrfstart {0}}}{{\\*\\atrfend {0}}}{1}", i + 1, annotation(i + 1, c)));
        }
    }
    if out.is_empty() { out } else { format!("{{\\pard {out}\\par}}\n") }
}

fn marks_after(out: &mut String, r: &Run) {
    let key = r as *const Run;
    MARKS.with(|m| {
        let m = m.borrow();
        if let Some((n, c)) = r.comment_id.as_deref().and_then(|id| m.comments.get(id)).filter(|_| m.last.contains(&key)) {
            out.push_str(&format!("{{\\*\\atrfend {n}}}{}", annotation(*n, c)));
        }
        if let Some(name) = r.bookmark.as_deref().filter(|_| m.last_bookmark.contains(&key)) {
            out.push_str(&format!("{{\\*\\bkmkend {}}}", escape_rtf(&rtf_bookmark_name(name))));
        }
    });
}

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

    prepare_marks(doc);
    for (i, page) in doc.pages.iter().enumerate() {
        if i > 0 {
            out.push_str(r"\page");
            out.push('\n');
        }
        let markers = crate::dom::list_markers(&page.blocks);
        for (block, marker) in page.blocks.iter().zip(&markers) {
            append_block(&mut out, block, marker.as_deref(), crate::lang_tags::to_lcid(&doc.metadata.lang));
        }
    }

    out.push_str(&orphan_comments(doc));
    MARKS.with(|m| *m.borrow_mut() = Marks::default());
    out.push('}');
    out
}

fn append_block(out: &mut String, b: &Block, marker: Option<&str>, document_lcid: Option<u32>) {
    let start = out.len();
    append_block_body(out, b, marker);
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

fn append_block_body(out: &mut String, b: &Block, marker: Option<&str>) {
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
            // The marker is written as text with a hanging indent: a reader sees "1." or a bullet the
            // same way in every program, and none of RTF's list tables is needed for that.
            let left = 360 * (b.level.clamp(1, 9) + 1);
            out.push_str(&format!(r"{{\pard\s0\li{left}\fi-360\tx{left} "));
            out.push_str(&escape_rtf(marker.unwrap_or("\u{2022}")));
            out.push_str(r"\tab ");
            append_runs(out, &b.runs, false, false);
            out.push_str("\\par}\n");
        }
        BlockType::Break => {
            out.push_str(r"\page");
            out.push('\n');
        }
        BlockType::Table if b.table_rows.is_some() => {
            // Merged cells: a cell merged across is a first cell (`\clmgf`) and
            // continuing ones (`\clmrg`); merged down, `\clvmgf` then `\clvmrg`
            // in the rows below, where the covered cells are written empty.
            let widths = b.table_col_widths.clone().unwrap_or_default();
            // Where the column ends (twips from the left): the sum of the widths up to it.
            let right_edge = |col: usize| -> i32 { (0..=col).map(|c| widths.get(c).copied().filter(|w| *w > 0).unwrap_or(1800)).sum() };
            let mut covered: Vec<(i32, i32)> = Vec::new(); // by column: rows still to cover, columns wide
            for (row_index, row) in b.table_rows.as_ref().unwrap().iter().enumerate() {
                out.push_str(r"{\trowd");
                match b.table_align.as_deref() {
                    Some("center") => out.push_str(r"\trqc"),
                    Some("right") => out.push_str(r"\trqr"),
                    _ => {}
                }
                // A header row (repeated on each page; Word's column headers).
                if (row_index as i32) < b.table_header_rows {
                    out.push_str(r"\trhdr");
                }
                // (cell number or None for a continued one, first column, columns, flags of the first cell)
                let mut placed: Vec<(Option<usize>, usize, usize, String)> = Vec::new();
                let (mut col, mut j) = (0usize, 0usize);
                loop {
                    if let Some(&(left, width)) = covered.get(col).filter(|c| c.0 > 0) {
                        covered[col].0 -= 1;
                        placed.push((None, col, width as usize, r"\clvmrg".to_string()));
                        col += width as usize;
                        let _ = left;
                    } else if j < row.len() {
                        let p = b.cell_props(row_index, j);
                        let span = p.col_span.max(1) as usize;
                        let mut flags = String::new();
                        if p.row_span > 1 {
                            flags.push_str(r"\clvmgf");
                            if covered.len() < col + 1 {
                                covered.resize(col + 1, (0, 1));
                            }
                            covered[col] = (p.row_span - 1, span as i32);
                        }
                        match p.valign.as_str() {
                            "middle" => flags.push_str(r"\clvertalc"),
                            "bottom" => flags.push_str(r"\clvertalb"),
                            _ => {}
                        }
                        placed.push((Some(j), col, span, flags));
                        col += span;
                        j += 1;
                    } else {
                        break;
                    }
                }
                // One cell definition per column; a merged cell has several.
                for (_, c, span, flags) in &placed {
                    for k in 0..*span {
                        if *span > 1 {
                            out.push_str(if k == 0 { r"\clmgf" } else { r"\clmrg" });
                        }
                        if k == 0 || flags.contains(r"\clvmrg") {
                            out.push_str(flags);
                        } else if flags.contains(r"\clvmgf") {
                            out.push_str(r"\clvmgf");
                        }
                        let right = right_edge(c + k);
                        out.push_str(&format!(r"\cellx{right}"));
                    }
                }
                for (cell_number, _, span, _) in &placed {
                    out.push_str(r"\pard\intbl ");
                    if let Some(cell) = cell_number.and_then(|n| row.get(n)) {
                        for cb in cell {
                            append_runs(out, &cb.runs, false, false);
                        }
                    }
                    out.push_str(r"\cell");
                    for _ in 1..*span {
                        out.push_str(r"\pard\intbl \cell");
                    }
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
        marks_before(out, r);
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
        // The space ends the control words; straight after '{' it would be
        // text (every plain run used to start with a stray space).
        if !out.ends_with('{') {
            out.push(' ');
        }
        out.push_str(&escape_rtf(&r.text));
        out.push('}');
        marks_after(out, r);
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
