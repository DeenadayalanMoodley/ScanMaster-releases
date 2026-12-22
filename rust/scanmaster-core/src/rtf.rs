//! RTF export, a hand-built string writer. `crate::rtf_read` reads it back (and the
//! RTF other programs write).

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
    /// Font table, colour table (entry 0 is "automatic") and style sheet, by name.
    fonts: Vec<String>,
    colours: Vec<String>,
    paragraph_styles: Vec<String>,
    character_styles: Vec<String>,
    notes: HashMap<String, (String, Vec<Run>)>,
    images: HashMap<String, Vec<u8>>,
}

const LINK_BLUE: &str = "#0563C1";
/// Style numbers: 0-8 are the built-in ones, then the document's own.
const FIRST_PARAGRAPH_STYLE: usize = 9;
const FIRST_CHARACTER_STYLE: usize = 100;

/// "#RRGGBB" as three numbers.
fn rgb(colour: &str) -> Option<(u8, u8, u8)> {
    let h = colour.strip_prefix('#').filter(|h| h.len() == 6 && h.is_ascii())?;
    let byte = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).ok();
    Some((byte(0)?, byte(2)?, byte(4)?))
}

fn colour_number(colour: &str) -> Option<usize> {
    MARKS.with(|m| m.borrow().colours.iter().position(|c| c.eq_ignore_ascii_case(colour)).map(|i| i + 1))
}

/// Every run of the document: the body, tables, headers and footers.
fn all_blocks(doc: &Document) -> Vec<&Block> {
    fn add<'a>(b: &'a Block, out: &mut Vec<&'a Block>) {
        out.push(b);
        for cell in b.table_rows.iter().flatten().flatten() {
            cell.iter().for_each(|c| add(c, out));
        }
    }
    let hf = &doc.header_footer;
    let mut out = Vec::new();
    for b in doc.pages.iter().flat_map(|p| &p.blocks).chain([&hf.header, &hf.footer, &hf.even_header, &hf.even_footer, &hf.first_header, &hf.first_footer].into_iter().flatten()) {
        add(b, &mut out);
    }
    out
}

fn prepare_tables(doc: &Document, m: &mut Marks) {
    m.fonts = vec!["Times New Roman".into(), "Arial".into(), "Courier New".into()];
    let add = |list: &mut Vec<String>, name: &str| {
        if !name.is_empty() && !list.iter().any(|n| n.eq_ignore_ascii_case(name)) {
            list.push(name.to_string());
        }
    };
    let runs = all_blocks(doc).into_iter().flat_map(|b| &b.runs).chain(doc.notes.iter().flat_map(|n| &n.runs));
    for r in runs {
        if let Some(face) = &r.font_face {
            add(&mut m.fonts, face);
        }
        for c in [&r.colour, &r.highlight].into_iter().flatten().filter(|c| rgb(c).is_some()) {
            add(&mut m.colours, c);
        }
        if r.link.is_some() {
            add(&mut m.colours, LINK_BLUE);
        }
        if let Some(style) = &r.char_style {
            add(&mut m.character_styles, style);
        }
    }
    for b in all_blocks(doc) {
        if b.block_kind == BlockType::Paragraph && !b.style.is_empty() && b.style != "Normal" {
            add(&mut m.paragraph_styles, &b.style);
        }
        // A cell's shade is `RRGGBB`; the colour table holds `#RRGGBB`.
        for p in b.table_cells.iter().flatten().flatten().filter(|p| rgb(&format!("#{}", p.shade)).is_some()) {
            add(&mut m.colours, &format!("#{}", p.shade));
        }
    }
    m.notes = doc.notes.iter().map(|n| (n.id.clone(), (n.kind.clone(), n.runs.clone()))).collect();
    m.images = doc.image_data.clone();
}

thread_local! {
    static MARKS: std::cell::RefCell<Marks> = std::cell::RefCell::new(Marks::default());
}

fn prepare_marks(doc: &Document) {
    let mut m = Marks::default();
    prepare_tables(doc, &mut m);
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

pub fn export_rtf(doc: &Document) -> String {
    let mut out = String::new();
    prepare_marks(doc);

    out.push_str(r"{\rtf1\ansi\ansicpg1252\deff0");
    // The document language (\deflang), for spell checkers and screen readers.
    if let Some(lcid) = crate::lang_tags::to_lcid(&doc.metadata.lang) {
        out.push_str(&format!(r"\deflang{lcid}"));
    }

    MARKS.with(|m| {
        let m = m.borrow();
        out.push_str(r"{\fonttbl");
        for (i, name) in m.fonts.iter().enumerate() {
            let family = match i {
                0 => r"\froman",
                1 => r"\fswiss",
                2 => r"\fmodern",
                _ => r"\fnil",
            };
            out.push_str(&format!(r"{{\f{i}{family}\fcharset0 {};}}", escape_rtf(name)));
        }
        out.push('}');

        if !m.colours.is_empty() {
            out.push_str(r"{\colortbl;");
            for colour in &m.colours {
                let (r, g, b) = rgb(colour).unwrap_or_default();
                out.push_str(&format!(r"\red{r}\green{g}\blue{b};"));
            }
            out.push('}');
        }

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
        for (i, name) in m.paragraph_styles.iter().enumerate() {
            out.push_str(&format!(r"{{\s{}\f0\fs24 {};}}", FIRST_PARAGRAPH_STYLE + i, escape_rtf(name)));
        }
        for (i, name) in m.character_styles.iter().enumerate() {
            out.push_str(&format!(r"{{\*\cs{}\additive {};}}", FIRST_CHARACTER_STYLE + i, escape_rtf(name)));
        }
        out.push('}');
    });

    let meta = &doc.metadata;
    if !meta.title.is_empty() || !meta.author.is_empty() {
        out.push_str(&format!(r"{{\info{{\title {}}}{{\author {}}}}}", escape_rtf(&meta.title), escape_rtf(&meta.author)));
    }

    let layout = &doc.page_layout;
    out.push_str(&format!(
        r"\paperw{}\paperh{}\margl{}\margr{}\margt{}\margb{}",
        layout.width, layout.height, layout.margin_left, layout.margin_right, layout.margin_top, layout.margin_bottom
    ));
    if layout.landscape {
        out.push_str(r"\landscape");
    }
    let hf = &doc.header_footer;
    if hf.different_even {
        out.push_str(r"\facingp");
    }
    if hf.different_first {
        out.push_str(r"\titlepg");
    }
    // Footnotes at the foot of the page: without this Word takes them for endnotes.
    if !doc.notes.is_empty() {
        out.push_str(r"\ftnbj");
    }
    out.push('\n');

    let lcid = crate::lang_tags::to_lcid(&doc.metadata.lang);
    let parts: [(&str, &Vec<Block>, bool); 6] = [
        (if hf.different_even { r"\headerr" } else { r"\header" }, &hf.header, true),
        (if hf.different_even { r"\footerr" } else { r"\footer" }, &hf.footer, true),
        (r"\headerl", &hf.even_header, hf.different_even),
        (r"\footerl", &hf.even_footer, hf.different_even),
        (r"\headerf", &hf.first_header, hf.different_first),
        (r"\footerf", &hf.first_footer, hf.different_first),
    ];
    for (word, blocks, used) in parts {
        if used && !blocks.is_empty() {
            out.push('{');
            out.push_str(word);
            out.push(' ');
            for block in blocks {
                append_block(&mut out, block, None, lcid, &doc.metadata.lang);
            }
            out.push_str("}\n");
        }
    }

    for (i, page) in doc.pages.iter().enumerate() {
        if i > 0 {
            out.push_str(r"\page");
            out.push('\n');
        }
        let markers = crate::dom::list_markers(&page.blocks);
        for (block, marker) in page.blocks.iter().zip(&markers) {
            append_block(&mut out, block, marker.as_deref(), lcid, &doc.metadata.lang);
        }
    }

    out.push_str(&orphan_comments(doc));
    MARKS.with(|m| *m.borrow_mut() = Marks::default());
    out.push('}');
    out
}

/// `\langN`, and the exact tag where the number cannot say it (a region the table lacks).
fn language_code(tag: &str) -> Option<String> {
    let lcid = crate::lang_tags::to_lcid(tag)?;
    let mut code = format!(r"\lang{lcid}");
    if crate::lang_tags::from_lcid(lcid).as_deref() != Some(tag) {
        code.push_str(&format!(r"{{\*\smlang {}}}", escape_rtf(tag)));
    }
    Some(code)
}

fn append_block(out: &mut String, b: &Block, marker: Option<&str>, document_lcid: Option<u32>, document_lang: &str) {
    let start = out.len();
    append_block_body(out, b, marker);
    // Every paragraph says its language (\langN after its \pard): its own,
    // else the document's. Relying on the group to end a foreign paragraph's
    // language isn't enough - RichEdit carried it into the next paragraph.
    let code = b
        .lang
        .as_deref()
        .and_then(language_code)
        .or_else(|| document_lcid.map(|lcid| if document_lang.contains('-') { language_code(document_lang).unwrap_or_else(|| format!(r"\lang{lcid}")) } else { format!(r"\lang{lcid}") }));
    if let Some(code) = code {
        let mut from = start;
        while let Some(at) = out[from..].find(r"\pard").map(|i| from + i + r"\pard".len()) {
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
            paragraph_properties(out, b);
            out.push(' ');
            append_runs(out, &b.runs, true, false);
            out.push_str("\\par}\n");
        }
        BlockType::Quote => {
            out.push_str(r"{\pard\s7\li720\ri720");
            paragraph_properties(out, b); // a set indent comes after, and wins
            out.push_str(r"\i ");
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
            out.push_str(&format!(r"{{\pard\s0\li{left}\fi-360\tx{left}"));
            // For readers of this file: the kind of list, its level and first number.
            // (no space after the group: it would be text)
            out.push_str(&format!(r"{{\*\smlist {} {} {}}}", b.effective_list_style(), b.level, b.list_start));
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
            // The title and description (Word's alternative text) in groups other readers skip.
            if let Some(t) = b.table_title.as_deref().filter(|t| !t.is_empty()) {
                out.push_str(&format!(r"{{\*\smtabletitle {}}}", escape_rtf(t)));
            }
            if let Some(d) = b.table_description.as_deref().filter(|d| !d.is_empty()) {
                out.push_str(&format!(r"{{\*\smtabledesc {}}}", escape_rtf(d)));
            }
            if b.table_first_column_header {
                out.push_str(r"{\*\smtablefirstcol}");
            }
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
                        if let Some(n) = colour_number(&format!("#{}", p.shade)).filter(|_| !p.shade.is_empty()) {
                            flags.push_str(&format!(r"\clcbpat{n}"));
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
                        // Borders all round, unless the table has none (Word shows what is written).
                        if !b.table_no_borders {
                            for side in ["t", "l", "b", "r"] {
                                out.push_str(&format!(r"\clbrdr{side}\brdrs\brdrw10"));
                            }
                        }
                        let right = right_edge(c + k);
                        out.push_str(&format!(r"\cellx{right}"));
                    }
                }
                for (cell_number, _, span, _) in &placed {
                    out.push_str(r"\pard\intbl ");
                    if let Some(cell) = cell_number.and_then(|n| row.get(n)) {
                        let markers = crate::dom::list_markers(cell);
                        for (n, cb) in cell.iter().enumerate() {
                            if n > 0 {
                                out.push_str(r"\par\pard\intbl ");
                            }
                            if cb.block_kind == BlockType::List {
                                out.push_str(&format!(r"{{\*\smlist {} {} {}}}", cb.effective_list_style(), cb.level, cb.list_start));
                                out.push_str(&escape_rtf(markers[n].as_deref().unwrap_or("\u{2022}")));
                                out.push_str(r"\tab ");
                            }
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
        BlockType::Image => append_image(out, b),
        _ => {
            // Paragraph (also the fallback for a table without rows).
            let style = MARKS.with(|m| m.borrow().paragraph_styles.iter().position(|n| *n == b.style).map_or(0, |i| FIRST_PARAGRAPH_STYLE + i));
            out.push_str(&format!(r"{{\pard\s{style}"));
            paragraph_properties(out, b);
            out.push(' ');
            append_runs(out, &b.runs, false, false);
            out.push_str("\\par}\n");
        }
    }
}

fn paragraph_properties(out: &mut String, b: &Block) {
    append_alignment(out, &b.alignment);
    for (word, value) in [("li", b.indent_left), ("ri", b.indent_right), ("fi", b.indent_first), ("sb", b.space_before), ("sa", b.space_after)] {
        if value != 0 {
            out.push_str(&format!("\\{word}{value}"));
        }
    }
    if b.line_spacing > 0 {
        out.push_str(&format!(r"\sl{}\slmult1", b.line_spacing));
    }
    if b.direction.as_deref() == Some("rtl") {
        out.push_str(r"\rtlpar");
    }
}

/// A picture as PNG or JPEG (others are converted), with its description.
fn append_image(out: &mut String, b: &Block) {
    let alt = b.image_alt.clone().unwrap_or_default();
    let data = b.image_path.as_ref().and_then(|p| MARKS.with(|m| m.borrow().images.get(p).cloned()));
    let picture = data.and_then(|data| {
        let image = image::load_from_memory(&data).ok()?;
        let size = (image.width() as i32, image.height() as i32);
        if data.starts_with(&[0x89, b'P']) {
            Some(("pngblip", data, size))
        } else if data.starts_with(&[0xFF, 0xD8]) {
            Some(("jpegblip", data, size))
        } else {
            let mut png = std::io::Cursor::new(Vec::new());
            image.write_to(&mut png, image::ImageFormat::Png).ok()?;
            Some(("pngblip", png.into_inner(), size))
        }
    });
    let Some((kind, data, (w, h))) = picture else {
        out.push_str(&format!("{{\\pard [Image: {}]\\par}}\n", escape_rtf(&alt)));
        return;
    };
    let (w, h) = match (b.image_width, b.image_height) {
        (Some(w), Some(h)) if w > 0 && h > 0 => (w, h),
        _ => (w, h),
    };
    out.push_str(r"{\pard\s0 {\pict");
    if !alt.is_empty() {
        out.push_str(&format!(r"{{\*\picprop{{\sp{{\sn wzDescription}}{{\sv {}}}}}}}", escape_rtf(&alt)));
    }
    out.push_str(&format!("\\{kind}\\picwgoal{}\\pichgoal{} ", w.saturating_mul(15), h.saturating_mul(15)));
    for (i, byte) in data.iter().enumerate() {
        if i > 0 && i % 64 == 0 {
            out.push('\n');
        }
        let _ = std::fmt::Write::write_fmt(out, format_args!("{byte:02x}"));
    }
    out.push_str("}\\par}\n");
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
    let mut i = 0;
    while i < runs.len() {
        // Runs with the same address are one link, however they are formatted.
        let link = runs[i].link.as_deref().and_then(crate::safe_markup::safe_href);
        let Some(link) = link else {
            append_run(out, &runs[i], bold, mono, false);
            i += 1;
            continue;
        };
        let end = runs[i..].iter().position(|r| r.link != runs[i].link).map_or(runs.len(), |n| i + n);
        let link = link.replace('"', "%22");
        let instruction = match link.strip_prefix('#') {
            Some(anchor) => format!(r#"HYPERLINK \\l "{}""#, escape_rtf(anchor)),
            None => format!(r#"HYPERLINK "{}""#, escape_rtf(&link)),
        };
        out.push_str(&format!(r"{{\field{{\*\fldinst{{{instruction}}}}}{{\fldrslt{{"));
        for r in &runs[i..end] {
            append_run(out, r, bold, mono, true);
        }
        out.push_str("}}}");
        i = end;
    }
}

fn append_run(out: &mut String, r: &Run, bold: bool, mono: bool, linked: bool) {
    marks_before(out, r);
    let note = r.note_ref.as_ref().and_then(|id| MARKS.with(|m| m.borrow().notes.get(id).cloned()));
    if let Some((kind, runs)) = note {
        out.push_str(r"{\super\chftn{\footnote");
        if kind == "endnote" {
            out.push_str(r"\ftnalt");
        }
        out.push_str(r"\pard\plain\fs20 {\super\chftn} ");
        // (a note's own runs cannot hold another note)
        for nr in &runs {
            let mut nr = nr.clone();
            nr.note_ref = None;
            append_run(out, &nr, false, false, false);
        }
        out.push_str("}}");
        marks_after(out, r);
        return;
    }
    if let Some(math) = &r.math {
        out.push_str(&format!(r"{{\*\smmath {}}}", escape_rtf(math)));
    }
    out.push('{');
    if let Some(face) = &r.font_face {
        if let Some(n) = MARKS.with(|m| m.borrow().fonts.iter().position(|f| f.eq_ignore_ascii_case(face))) {
            out.push_str(&format!(r"\f{n}"));
        }
    } else if mono {
        out.push_str(r"\f2");
    }
    if let Some(n) = r.char_style.as_ref().and_then(|s| MARKS.with(|m| m.borrow().character_styles.iter().position(|c| c == s))) {
        out.push_str(&format!(r"\cs{}", FIRST_CHARACTER_STYLE + n));
    }
    if let Some(size) = r.font_size {
        out.push_str(&format!(r"\fs{size}"));
    }
    for (on, word) in [
        (r.bold || bold, r"\b"),
        (r.italic, r"\i"),
        (r.underline || linked, r"\ul"),
        (r.strikethrough, r"\strike"),
        (r.superscript, r"\super"),
        (r.subscript, r"\sub"),
    ] {
        if on {
            out.push_str(word);
        }
    }
    let colour = r.colour.as_deref().or(linked.then_some(LINK_BLUE));
    if let Some(n) = colour.and_then(colour_number) {
        out.push_str(&format!(r"\cf{n}"));
    }
    if let Some(n) = r.highlight.as_deref().and_then(colour_number) {
        out.push_str(&format!(r"\chshdng0\chcbpat{n}\cb{n}"));
    }
    if let Some(code) = r.lang.as_deref().and_then(language_code) {
        out.push_str(&code);
    }
    // The space ends the control words; straight after '{' it would be
    // text (every plain run used to start with a stray space).
    // After a group (a language tag) nothing is needed.
    if !out.ends_with('{') && !out.ends_with('}') {
        out.push(' ');
    }
    out.push_str(&escape_rtf(&r.text));
    out.push('}');
    marks_after(out, r);
}

fn escape_rtf(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '\\' | '{' | '}' => {
                out.push('\\');
                out.push(ch);
            }
            '\n' => out.push_str("\\line "),
            '\t' => out.push_str("\\tab "),
            '\r' => {}
            c if (c as u32) < 128 => out.push(c),
            c => {
                // \u takes a signed 16-bit number: two of them beyond that range.
                let mut units = [0u16; 2];
                for unit in c.encode_utf16(&mut units) {
                    out.push_str(&format!(r"\u{}?", *unit as i16));
                }
            }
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
