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

use crate::{Block, BlockType, DocComment, Document, Run};
use pulldown_cmark::{html, Event, Options, Parser};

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

    prepare_marks(doc);
    let mut first = true;
    for page in &doc.pages {
        if !first {
            // A page break: an HTML rule marked as one, which reads back as the break (a plain
            // `---` is a thematic break, not a page).
            out.push('\n');
            out.push_str("<hr class=\"smx-page\" />\n\n");
        }
        first = false;
        let mut lists = ListState::default();
        let mut as_html = 0;
        for (i, block) in page.blocks.iter().enumerate() {
            if as_html > 0 {
                as_html -= 1;
            } else if block.block_kind == BlockType::List {
                // Markdown numbers only with figures: a list with letters or Roman numerals is
                // written as the HTML list, which Markdown allows (and shows as lettered).
                if !lists.open() {
                    let list: &[Block] = &page.blocks[i..];
                    let list = &list[..list.iter().position(|b| b.block_kind != BlockType::List).unwrap_or(list.len())];
                    if list.iter().any(|b| b.is_ordered && matches!(b.list_style.as_str(), "lcletter" | "ucletter" | "lcroman" | "ucroman")) {
                        crate::html::append_blocks(&mut out, list, crate::html::append_block);
                        out.push('\n');
                        as_html = list.len() - 1;
                        continue;
                    }
                }
                lists.item(&mut out, block);
            } else {
                if lists.open() {
                    // The list ends; the next block must not read as one more line of its last item.
                    out.push('\n');
                    lists = ListState::default();
                }
                append_block(&mut out, block);
            }
        }
        if lists.open() {
            out.push('\n');
        }
    }
    MARKS.with(|m| *m.borrow_mut() = Marks::default());

    // The footnotes and endnotes.
    for n in &doc.notes {
        let plain: Vec<Run> = n.runs.iter().map(|r| Run { note_ref: None, ..r.clone() }).collect();
        let mut text = String::new();
        append_inline(&mut text, &plain);
        out.push_str(&format!("\n[^{}]: {}\n", note_label(&n.id), text.replace('\n', " ")));
    }

    // The comments and the page headers and footers, in HTML comments: not shown when the
    // Markdown is displayed, and read back. The commented text itself is marked where it is.
    for (_, c) in crate::html::numbered_comments(doc, &doc.pages) {
        if let Some(json) = crate::extras::safe_json(c) {
            out.push_str(&format!("\n<!-- {COMMENT_MARK} {json} -->\n"));
        }
    }
    if let Some(json) = crate::extras::header_footer_json(doc) {
        out.push_str(&format!("\n<!-- {} {json} -->\n", crate::extras::HEADER_FOOTER));
    }

    out
}

const COMMENT_MARK: &str = "scanmaster:comment";
const TABLE_MARK: &str = "scanmaster:table";

/// What a Markdown table cannot say, kept in an HTML comment just before it (not shown when the
/// Markdown is displayed, read back by Scan Master): the title and description, the header rows,
/// the first column as headers, column widths, alignment, no borders, and the merged cells and
/// their vertical alignment and shading.
#[derive(Debug, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct TableLook {
    title: Option<String>,
    description: Option<String>,
    header_rows: i32,
    first_column_header: bool,
    col_widths: Option<Vec<i32>>,
    align: Option<String>,
    no_borders: bool,
    cells: Option<Vec<Vec<crate::dom::CellProps>>>,
}

/// The look of `b`, or `None` when a Markdown table says it all (one header row, nothing else).
fn table_look(b: &Block) -> Option<TableLook> {
    let look = TableLook {
        title: b.table_title.clone().filter(|t| !t.is_empty()),
        description: b.table_description.clone().filter(|t| !t.is_empty()),
        header_rows: b.table_header_rows,
        first_column_header: b.table_first_column_header,
        col_widths: b.table_col_widths.clone().filter(|w| w.iter().any(|x| *x > 0)),
        align: b.table_align.clone().filter(|a| !a.is_empty()),
        no_borders: b.table_no_borders,
        cells: b.table_cells.clone().filter(|c| c.iter().flatten().any(|p| !p.is_plain())),
    };
    let plain = look.title.is_none() && look.description.is_none() && look.header_rows == 1 && !look.first_column_header
        && look.col_widths.is_none() && look.align.is_none() && !look.no_borders && look.cells.is_none();
    (!plain).then_some(look)
}

/// The table `rows` as written on a plain grid (see `flatten_merges`) back as the cells there were:
/// a cell covered by a merge is taken out again. `None` when the shape does not fit `props`.
fn unflatten_merges(rows: &[Vec<Vec<Block>>], props: &[Vec<crate::dom::CellProps>]) -> Option<Vec<Vec<Vec<Block>>>> {
    if rows.len() != props.len() {
        return None;
    }
    let mut covered: Vec<usize> = Vec::new();
    let mut out = Vec::with_capacity(rows.len());
    for (r, row) in rows.iter().enumerate() {
        let mut kept: Vec<Vec<Block>> = Vec::new();
        let mut col = 0usize;
        while col < row.len() {
            if covered.get(col).copied().unwrap_or(0) > 0 {
                covered[col] -= 1;
                col += 1;
                continue;
            }
            let p = props[r].get(kept.len())?;
            let span = p.col_span.max(1) as usize;
            if covered.len() < col + span {
                covered.resize(col + span, 0);
            }
            for k in 0..span {
                covered[col + k] = p.row_span.max(1) as usize - 1;
            }
            kept.push(row[col].clone());
            col += span;
        }
        if kept.len() != props[r].len() {
            return None;
        }
        out.push(kept);
    }
    Some(out)
}

fn apply_table_look(b: &mut Block, look: TableLook) {
    b.table_title = look.title;
    b.table_description = look.description;
    b.table_first_column_header = look.first_column_header;
    b.table_align = look.align;
    b.table_no_borders = look.no_borders;
    let Some(rows) = b.table_rows.as_ref() else { return };
    b.table_header_rows = look.header_rows.clamp(0, rows.len() as i32);
    let columns = rows.first().map_or(0, Vec::len);
    b.table_col_widths = look.col_widths.filter(|w| w.len() == columns);
    if let Some(props) = look.cells {
        if let Some(merged) = unflatten_merges(rows, &props) {
            b.table_rows = Some(merged);
            b.table_cells = Some(props);
        }
    }
}

/// What is in `<!-- NAME {...} -->`.
fn hidden<'a>(html: &'a str, name: &str) -> Option<&'a str> {
    html.trim().strip_prefix("<!--")?.strip_suffix("-->")?.trim_start().strip_prefix(name)?.strip_prefix(' ').map(str::trim)
}

/// The Markdown with its pictures as files in the folder `folder` beside it: the text, and the
/// files to write as (path from the Markdown file's folder, bytes). `existing` gives what a file
/// already there holds: one with other contents is left alone and the picture gets another name.
pub fn export_markdown_with_pictures(doc: &Document, folder: &str, existing: &dyn Fn(&str) -> Option<Vec<u8>>) -> (String, Vec<(String, Vec<u8>)>) {
    struct Pictures<'a> {
        doc: &'a Document,
        folder: &'a str,
        existing: &'a dyn Fn(&str) -> Option<Vec<u8>>,
        /// Picture key -> the link written for it.
        links: std::collections::HashMap<String, String>,
        taken: std::collections::HashSet<String>,
        files: Vec<(String, Vec<u8>)>,
    }
    impl Pictures<'_> {
        fn link(&mut self, key: &str) -> Option<String> {
            if let Some(link) = self.links.get(key) {
                return Some(link.clone());
            }
            let bytes = self.doc.image_data.get(key)?;
            let (ext, _) = crate::html::image_ext_mime(bytes, key);
            let stem = key.rsplit(['/', '\\']).next().unwrap_or(key);
            let stem = stem.rsplit_once('.').map_or(stem, |(s, _)| s);
            let stem: String = stem.chars().take(80).map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).collect();
            let stem = if stem.is_empty() { "image".to_string() } else { stem };
            let mut n = 1;
            let path = loop {
                let path = if n == 1 { format!("{}/{stem}.{ext}", self.folder) } else { format!("{}/{stem}_{n}.{ext}", self.folder) };
                n += 1;
                if !self.taken.insert(path.to_lowercase()) {
                    continue;
                }
                match (self.existing)(&path) {
                    None => {
                        self.files.push((path.clone(), bytes.clone()));
                        break path;
                    }
                    Some(there) if there == *bytes => break path,
                    Some(_) => {}
                }
            };
            let link = path.replace('%', "%25").replace('#', "%23").replace('?', "%3F");
            self.links.insert(key.to_string(), link.clone());
            Some(link)
        }
    }
    let mut pictures = Pictures { doc, folder, existing, links: Default::default(), taken: Default::default(), files: Vec::new() };
    let mut written = doc.clone();
    for b in written.pages.iter_mut().flat_map(|p| p.blocks.iter_mut()) {
        if b.block_kind == BlockType::Image {
            if let Some(link) = b.image_path.as_deref().and_then(|k| pictures.link(k)) {
                b.image_path = Some(link);
            }
        }
    }
    (export_markdown(&written), pictures.files)
}

/// Bookmarks: each one's first run.
#[derive(Default)]
struct Marks {
    first_bookmark_run: std::collections::HashSet<*const Run>,
}

thread_local! {
    static MARKS: std::cell::RefCell<Marks> = std::cell::RefCell::new(Marks::default());
}

fn prepare_marks(doc: &Document) {
    let mut m = Marks::default();
    let mut seen = std::collections::HashSet::new();
    let mut visit = |r: &Run| {
        if let Some(name) = r.bookmark.as_deref().filter(|n| !n.is_empty()) {
            if seen.insert(name.to_string()) {
                m.first_bookmark_run.insert(r as *const Run);
            }
        }
    };
    for b in doc.pages.iter().flat_map(|p| &p.blocks) {
        b.runs.iter().for_each(&mut visit);
        for cb in b.table_rows.iter().flatten().flatten().flatten() {
            cb.runs.iter().for_each(&mut visit);
        }
    }
    MARKS.with(|x| *x.borrow_mut() = m);
}

/// Run text `t` with its bookmark (an HTML span with an `id`, which
/// Markdown allows) and the mark of the comment it is part of.
fn mark_run(r: &Run, mut t: String) -> String {
    let key = r as *const Run;
    MARKS.with(|m| {
        let m = m.borrow();
        if let Some(name) = r.bookmark.as_deref().filter(|_| m.first_bookmark_run.contains(&key)) {
            t = format!(
                "<span id=\"{}\" data-bookmark=\"{}\">{t}</span>",
                crate::html::esc_attr(&crate::html::bookmark_html_id(name)),
                crate::html::esc_attr(name)
            );
        }
        if let Some(id) = r.comment_id.as_deref().filter(|i| !i.is_empty()) {
            t = format!("<span data-comment=\"{}\">{t}</span>", crate::html::esc_attr(id));
        }
    });
    t
}

/// The lists being written: for each open nesting level, how far its items' text is indented
/// (the width of its parent's marker), whether it is numbered, and the number of its next item.
#[derive(Default)]
struct ListState {
    levels: Vec<(usize, bool, i32)>,
}

impl ListState {
    fn open(&self) -> bool {
        !self.levels.is_empty()
    }

    fn item(&mut self, out: &mut String, b: &Block) {
        let depth = (b.level.max(1) as usize).min(self.levels.len() + 1);
        self.levels.truncate(depth);
        let indent: usize = if depth > 1 { self.levels[depth - 2].0 } else { 0 };
        let ordered = b.is_ordered;
        let number = match self.levels.get(depth - 1) {
            Some(&(_, was_ordered, next)) if was_ordered == ordered => next,
            _ => b.list_start.max(0),
        };
        let marker = if ordered { format!("{number}.") } else { "-".to_string() };
        let width = indent + marker.len() + 1;
        let entry = (width, ordered, number + 1);
        if self.levels.len() == depth {
            self.levels[depth - 1] = entry;
        } else {
            self.levels.push(entry);
        }
        out.push_str(&" ".repeat(indent));
        out.push_str(&marker);
        out.push(' ');
        // A ballot box at the start of an item is a task-list box.
        let task = b.runs.first().and_then(|r| {
            let rest = r.text.strip_prefix(TASK_DONE).map(|rest| ("[x] ", rest)).or_else(|| r.text.strip_prefix(TASK_TO_DO).map(|rest| ("[ ] ", rest)))?;
            Some((rest.0, rest.1.trim_start().to_string()))
        });
        match task {
            Some((marker, rest)) => {
                let mut runs = b.runs.clone();
                runs[0].text = rest;
                runs.retain(|r| !r.text.is_empty());
                out.push_str(marker);
                out.push_str(&rendered_inline_escaped(&runs));
            }
            None => out.push_str(&rendered_inline_escaped(&b.runs)),
        }
        out.push('\n');
    }
}

/// How a task-list box reads in the document: a screen reader says "ballot box" (with a cross).
const TASK_DONE: char = '\u{2612}';
const TASK_TO_DO: char = '\u{2610}';

fn append_block(out: &mut String, b: &Block) {
    // Alignment, indentation, spacing, a named style or a language have no Markdown form: such a
    // paragraph is written as HTML, which Markdown allows (and reads back).
    if matches!(b.block_kind, BlockType::Heading | BlockType::Quote | BlockType::Paragraph) && crate::html::block_needs_html(b) {
        crate::html::append_block(out, b);
        out.push('\n');
        return;
    }
    match b.block_kind {
        BlockType::Image => {
            let alt = b.image_alt.as_deref().unwrap_or("").replace('[', "\\[").replace(']', "\\]");
            match b.image_path.as_deref().filter(|p| !p.is_empty()) {
                Some(path) => out.push_str(&format!("![{alt}]({})\n\n", path.replace(' ', "%20").replace('(', "%28").replace(')', "%29"))),
                None if !alt.is_empty() => out.push_str(&format!("![{alt}]()\n\n")),
                None => {}
            }
        }
        BlockType::Heading => {
            out.push_str(&"#".repeat(b.level.max(1) as usize));
            out.push(' ');
            append_inline(out, &b.runs);
            out.push('\n');
            out.push('\n');
        }
        BlockType::Quote => {
            out.push_str("> ");
            out.push_str(&rendered_inline_escaped(&b.runs));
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
            out.push_str(&rendered_inline_escaped(&b.runs));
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
            out.push_str(&rendered_inline_escaped(&b.runs));
            out.push('\n');
            out.push('\n');
        }
    }
}

/// Renders `runs` via `append_inline`, then escapes leading markdown block
/// syntax on the resulting line - see `escape_leading_syntax`'s own doc
/// comment for the real bug this fixes.
fn rendered_inline_escaped(runs: &[Run]) -> String {
    let mut line = String::new();
    append_inline(&mut line, runs);
    escape_leading_syntax(&line).into_owned()
}

/// Escapes markdown block-syntax characters at the very START of a rendered
/// line so literal text (e.g. a dictionary entry beginning "1. obsolete
/// form of...", or "- see also...") round-trips as one plain block instead
/// of being silently reparsed as an ATX heading / list item / blockquote /
/// thematic break on import. Real bug found live: exporting the 725,000-
/// entry Collins dictionary (`.epub`) to Markdown and reading it back
/// turned 153,841 blocks into 1,291,775 and dropped 25% of the text - most
/// definitions happen to start with a number, dash, or `>`/`#`, none of it
/// escaped. `*`/`_`/backtick/backslash are already escaped everywhere by
/// `append_inline`'s blanket per-character replace, which incidentally also
/// defuses the `***`/`___`/`` ``` `` thematic-break and fence forms - only
/// the characters that are exclusively special at line-start are handled
/// here. Applied to Quote/List content too, not just plain paragraphs:
/// CommonMark parses blockquote and list-item content recursively as more
/// block-level markdown, so the same "1. " or "# " at the start of THEIR
/// text would misparse one level deeper, just less visibly.
///
/// Deliberate, flagged simplification: a paragraph whose text is exactly
/// `===`/`---` immediately after another paragraph (setext heading syntax)
/// is not covered - that depends on the NEXT block, not this one's own
/// leading character, and is a narrower, not-yet-seen case.
fn escape_leading_syntax(text: &str) -> std::borrow::Cow<'_, str> {
    let Some(&first) = text.as_bytes().first() else {
        return std::borrow::Cow::Borrowed(text);
    };
    if matches!(first, b'#' | b'-' | b'+' | b'>') {
        return std::borrow::Cow::Owned(format!("\\{text}"));
    }
    if first.is_ascii_digit() {
        let digits_end = text.find(|c: char| !c.is_ascii_digit()).unwrap_or(text.len());
        // Ordered-list marker: 1-9 digits, then '.' or ')', then whitespace or end of line.
        if (1..=9).contains(&digits_end) {
            let rest = &text[digits_end..];
            let mut chars = rest.chars();
            if let Some(marker @ ('.' | ')')) = chars.next() {
                let after = chars.as_str();
                if after.is_empty() || after.starts_with([' ', '\t']) {
                    return std::borrow::Cow::Owned(format!("{}\\{marker}{after}", &text[..digits_end]));
                }
            }
        }
    }
    std::borrow::Cow::Borrowed(text)
}

/// A footnote label Markdown accepts (no spaces or brackets).
fn note_label(id: &str) -> String {
    id.chars().map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).collect()
}

fn append_inline(out: &mut String, runs: &[Run]) {
    for r in runs {
        // An equation made from LaTeX goes back as LaTeX ($...$ or $$...$$);
        // others as their readable text.
        if let Some(latex) = r.math.as_deref().and_then(crate::math::latex_of) {
            let fence = if r.math.as_deref().is_some_and(crate::math::is_display) { "$$" } else { "$" };
            out.push_str(&format!("{fence}{latex}{fence}"));
            continue;
        }
        // An equation that is not LaTeX goes as its MathML, which Markdown allows inline and reads back.
        if let Some(m) = r.math.as_deref().filter(|m| m.trim_start().starts_with("<math")).and_then(crate::safe_markup::safe_mathml) {
            out.push_str(&m);
            continue;
        }
        // A footnote or endnote reference: `[^label]`, with the note at the end (`[^label]: text`).
        if let Some(id) = r.note_ref.as_deref().filter(|i| !i.is_empty()) {
            out.push_str(&mark_run(r, format!("[^{}]", note_label(id))));
            continue;
        }
        let mono = r.font_face.as_deref().is_some_and(|f| f.eq_ignore_ascii_case("Courier New")) && !r.text.is_empty() && !r.text.contains('`') && !r.text.contains('\n');
        let mut t = if mono {
            format!("`{}`", r.text)
        } else {
            r.text
                .replace('\\', "\\\\")
                .replace('`', "\\`")
                .replace('*', "\\*")
                .replace('_', "\\_")
                .replace('<', "\\<")
                .replace('&', "\\&")
                .replace('[', "\\[")
                .replace(']', "\\]")
        };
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
        // What Markdown has no marks for goes in HTML, which Markdown allows inline.
        let mut css = String::new();
        if let Some(face) = r.font_face.as_deref().filter(|_| !mono).map(crate::safe_markup::css_font_name).filter(|f| !f.is_empty()) {
            css.push_str(&format!("font-family:'{face}';"));
        }
        if let Some(size) = r.font_size.filter(|s| *s > 0) {
            css.push_str(&format!("font-size:{}pt;", size as f64 / 2.0));
        }
        if let Some(c) = r.colour.as_deref().and_then(crate::safe_markup::css_colour) {
            css.push_str(&format!("color:{c};"));
        }
        if let Some(c) = r.highlight.as_deref().and_then(crate::safe_markup::css_colour) {
            css.push_str(&format!("background-color:{c};"));
        }
        let lang = r.lang.as_deref().filter(|l| !l.is_empty()).map(|l| format!(" lang=\"{}\"", crate::html::esc_attr(l))).unwrap_or_default();
        if !css.is_empty() || !lang.is_empty() {
            let style = if css.is_empty() { String::new() } else { format!(" style=\"{css}\"") };
            t = format!("<span{style}{lang}>{t}</span>");
        }
        if r.underline {
            t = format!("<u>{t}</u>");
        }
        if r.superscript {
            t = format!("<sup>{t}</sup>");
        }
        if r.subscript {
            t = format!("<sub>{t}</sub>");
        }
        if let Some(cs) = r.char_style.as_deref().filter(|s| !s.is_empty()) {
            t = format!("<span data-char-style=\"{}\">{t}</span>", crate::html::esc_attr(cs));
        }
        if let Some(url) = r.link.as_deref().and_then(crate::safe_markup::safe_href) {
            let url = url.replace(' ', "%20").replace('(', "%28").replace(')', "%29");
            t = format!("[{t}]({url})");
        }
        t = mark_run(r, t);
        out.push_str(&t);
    }
}

/// A table's cells on a plain grid: Markdown has no merged cells, so a cell
/// merged across or down keeps its text in the place it starts and the places
/// it covers are empty cells (the columns still line up).
fn flatten_merges(b: &Block, rows: &[Vec<Vec<Block>>]) -> Vec<Vec<Vec<Block>>> {
    let mut covered: Vec<usize> = Vec::new();
    let mut grid = Vec::with_capacity(rows.len());
    for (r, row) in rows.iter().enumerate() {
        let mut out: Vec<Vec<Block>> = Vec::new();
        let mut j = 0usize;
        loop {
            let col = out.len();
            if covered.get(col).copied().unwrap_or(0) > 0 {
                covered[col] -= 1;
                out.push(Vec::new());
            } else if j < row.len() {
                let props = b.cell_props(r, j);
                out.push(row[j].clone());
                let span = props.col_span.max(1) as usize;
                if covered.len() < col + span {
                    covered.resize(col + span, 0);
                }
                for k in 1..span {
                    out.push(Vec::new());
                    covered[col + k] = (props.row_span.max(1) as usize) - 1;
                }
                covered[col] = (props.row_span.max(1) as usize) - 1;
                j += 1;
            } else {
                break;
            }
        }
        // Columns covered from above beyond the row's last cell.
        for c in out.len()..covered.len() {
            if covered[c] > 0 {
                covered[c] -= 1;
                out.push(Vec::new());
            } else {
                break;
            }
        }
        grid.push(out);
    }
    grid
}

fn append_table(out: &mut String, b: &Block) {
    let Some(rows) = &b.table_rows else { return };
    if rows.is_empty() {
        return;
    }
    let flat;
    let rows = if b.table_cells.is_some() {
        flat = flatten_merges(b, rows);
        &flat
    } else {
        rows
    };
    let cols = rows[0].len();

    if let Some(json) = table_look(b).as_ref().and_then(crate::extras::safe_json) {
        out.push_str(&format!("<!-- {TABLE_MARK} {json} -->\n\n"));
    }
    append_table_row(out, &rows[0], true);
    out.push('|');
    for _ in 0..cols {
        out.push_str(" --- |");
    }
    out.push('\n');

    for row in &rows[1..] {
        append_table_row(out, row, false);
    }
    out.push('\n');
}

/// `header`: the editor shows header cells in bold, so their runs are bold; Markdown headers are bold already,
/// and the stars would be read out ("star star Name star star") and come back as bold text.
fn append_table_row(out: &mut String, cells: &[Vec<Block>], header: bool) {
    out.push('|');
    for cell in cells {
        let mut cell_text = String::new();
        for cb in cell {
            if header && cb.runs.iter().any(|r| r.bold) {
                let plain: Vec<Run> = cb.runs.iter().map(|r| Run { bold: false, ..r.clone() }).collect();
                append_inline(&mut cell_text, &plain);
            } else {
                append_inline(&mut cell_text, &cb.runs);
            }
        }
        out.push(' ');
        out.push_str(&cell_text.replace('|', "\\|").replace('\n', " "));
        out.push_str(" |");
    }
    out.push('\n');
}

/// Markdown as HTML (tables, strikethrough and footnotes enabled), for
/// putting Markdown into the editor as real structure.
pub fn markdown_to_html(md: &str) -> String {
    let mut options = Options::empty();
    options.insert(Options::ENABLE_TABLES);
    options.insert(Options::ENABLE_STRIKETHROUGH);
    options.insert(Options::ENABLE_FOOTNOTES);
    let mut out = String::new();
    html::push_html(&mut out, Parser::new_ext(md, options));
    out
}

pub fn import_markdown(md: &str, title: &str) -> Document {
    let mut options = Options::empty();
    options.insert(Options::ENABLE_TABLES);
    options.insert(Options::ENABLE_STRIKETHROUGH);
    options.insert(Options::ENABLE_FOOTNOTES);
    options.insert(Options::ENABLE_TASKLISTS);
    options.insert(Options::ENABLE_MATH);

    // Equations ($...$, $$...$$; OCR services and AI models write them in
    // LaTeX) become MathML, which the HTML importer keeps as equations. One
    // that can't be converted stays as its LaTeX text.
    let (front, md) = split_front_matter(md);
    let md = keep_numbers_as_answers(&latex_delimiters_to_dollars(md));
    // Footnote definitions come out of the text and go in as the document's notes; a reference
    // becomes a marker run pointing at its note (the HTML importer reads both).
    let mut events: Vec<Event> = Vec::new();
    let mut note_html = String::new();
    let mut numbers: Vec<String> = Vec::new();
    let mut comments: Vec<DocComment> = Vec::new();
    let mut header_footer: Option<String> = None;
    let mut pending_look: Option<TableLook> = None;
    let mut looks: std::collections::HashMap<usize, TableLook> = std::collections::HashMap::new();
    let mut tables_seen = 0usize;
    {
        let mut def: Option<(String, Vec<Event>)> = None;
        for event in Parser::new_ext(&md, options) {
            match event {
                Event::Start(pulldown_cmark::Tag::FootnoteDefinition(label)) => def = Some((label.to_string(), Vec::new())),
                Event::End(pulldown_cmark::TagEnd::FootnoteDefinition) => {
                    if let Some((label, inner)) = def.take() {
                        let mut h = String::new();
                        html::push_html(&mut h, inner.into_iter());
                        note_html.push_str(&format!("<div class=\"note\" data-note-id=\"{}\" data-kind=\"footnote\">{h}</div>\n", crate::html::esc_attr(&label)));
                    }
                }
                Event::FootnoteReference(label) => {
                    let label = label.to_string();
                    let n = match numbers.iter().position(|l| *l == label) {
                        Some(i) => i + 1,
                        None => {
                            numbers.push(label.clone());
                            numbers.len()
                        }
                    };
                    events.push(Event::InlineHtml(format!("<sup data-noteref=\"{}\">{n}</sup>", crate::html::esc_attr(&label)).into()));
                }
                Event::Html(ref h) if hidden(h, COMMENT_MARK).is_some() => {
                    comments.extend(hidden(h, COMMENT_MARK).and_then(|j| serde_json::from_str::<DocComment>(j).ok()));
                }
                Event::Html(ref h) if hidden(h, TABLE_MARK).is_some() => {
                    pending_look = hidden(h, TABLE_MARK).and_then(|j| serde_json::from_str::<TableLook>(j).ok());
                }
                event @ Event::Start(pulldown_cmark::Tag::Table(_)) if def.is_none() => {
                    if let Some(look) = pending_look.take() {
                        looks.insert(tables_seen, look);
                    }
                    tables_seen += 1;
                    events.push(event);
                }
                Event::Html(ref h) if hidden(h, crate::extras::HEADER_FOOTER).is_some() => {
                    header_footer = hidden(h, crate::extras::HEADER_FOOTER).map(str::to_string);
                }
                other => match def.as_mut() {
                    Some((_, inner)) => inner.push(other),
                    None => events.push(other),
                },
            }
        }
    }
    let parser = events.into_iter().map(|event| match event {
        Event::InlineMath(latex) | Event::DisplayMath(latex) if latex.trim().is_empty() => Event::Text(latex),
        Event::InlineMath(latex) => match crate::math::latex_to_mathml(&latex, false) {
            Ok(mathml) => Event::InlineHtml(mathml.into()),
            Err(_) => Event::Text(format!("${latex}$").into()),
        },
        Event::DisplayMath(latex) => match crate::math::latex_to_mathml(&latex, true) {
            Ok(mathml) => Event::InlineHtml(mathml.into()),
            Err(_) => Event::Text(format!("$${latex}$$").into()),
        },
        Event::TaskListMarker(done) => Event::Text(format!("{} ", if done { TASK_DONE } else { TASK_TO_DO }).into()),
        other => other,
    });
    let mut html_out = String::new();
    html::push_html(&mut html_out, parser);
    if !note_html.is_empty() {
        html_out.push_str(&format!("<section class=\"notes\">{note_html}</section>"));
    }

    let mut doc = crate::html::import_html(&html_out, title);
    doc.comments.extend(comments);
    if !looks.is_empty() {
        // The tables of the Markdown, in order, are the tables of the body.
        let mut index = 0usize;
        for page in &mut doc.pages {
            for b in &mut page.blocks {
                if b.block_kind == BlockType::Table && b.table_rows.is_some() {
                    if let Some(look) = looks.remove(&index) {
                        apply_table_look(b, look);
                    }
                    index += 1;
                }
            }
        }
    }
    if let Some(json) = header_footer {
        crate::extras::apply_header_footer_json(&mut doc, &json);
    }
    if let Some(t) = front.get("title").filter(|t| !t.is_empty()) {
        doc.metadata.title = t.clone();
    }
    if let Some(a) = front.get("author") {
        doc.metadata.author = a.clone();
    }
    doc
}

/// A leading `---` ... `---` block of `key: "value"` lines (what `export_markdown` writes, and what
/// most Markdown tools call front matter): its title and author, and the Markdown after it. Without
/// it, the closing `---` turned the line above into a heading.
fn split_front_matter(md: &str) -> (std::collections::HashMap<String, String>, &str) {
    let mut map = std::collections::HashMap::new();
    let body = md.strip_prefix('\u{FEFF}').unwrap_or(md);
    let Some(rest) = body.strip_prefix("---\n").or_else(|| body.strip_prefix("---\r\n")) else { return (map, md) };
    let mut offset = 0usize;
    for line in rest.split_inclusive('\n') {
        let t = line.trim_end_matches(['\r', '\n']);
        if t == "---" || t == "..." {
            return (map, &rest[offset + line.len()..]);
        }
        let Some((k, v)) = t.split_once(':') else { return (std::collections::HashMap::new(), md) };
        let v = v.trim();
        let v = match v.strip_prefix('"').and_then(|x| x.strip_suffix('"')) {
            Some(inner) => inner.replace("\\\"", "\""),
            None => v.trim_matches('\'').to_string(),
        };
        map.insert(k.trim().to_ascii_lowercase(), v);
        offset += line.len();
    }
    (std::collections::HashMap::new(), md)
}

/// A list item that is only a number, such as the answer in `14. 30.`: Markdown's rules make it
/// an empty list inside the item, and the number is lost. Its full stop is escaped, so it stays text.
fn keep_numbers_as_answers(md: &str) -> String {
    static LINE: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r"^([ \t]*(?:\d{1,9}[.)]|[-*+])[ \t]+\d{1,9})([.)][ \t]*\r?\n?)$").expect("valid regex"));
    let mut out = String::with_capacity(md.len());
    // The fence a code block opened with; nothing inside one is changed.
    let mut fence: Option<&str> = None;
    for line in md.split_inclusive('\n') {
        let start = line.trim_start();
        let marks = start.len() - start.trim_start_matches(['`', '~']).len();
        match fence {
            Some(open) => {
                if start.starts_with(open) && start[marks..].trim().is_empty() {
                    fence = None;
                }
            }
            None if marks >= 3 => fence = Some(&start[..marks]),
            None => {
                if let Some(c) = LINE.captures(line) {
                    out.push_str(&c[1]);
                    out.push('\\');
                    out.push_str(&c[2]);
                    continue;
                }
            }
        }
        out.push_str(line);
    }
    out
}

/// `\(...\)` and `\[...\]` (Mathpix's math delimiters) as `$...$` and
/// `$$...$$`, which the Markdown reader knows. Markdown would otherwise
/// read `\(` as an escaped bracket and lose the equation.
fn latex_delimiters_to_dollars(md: &str) -> String {
    static DISPLAY: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r"(?s)\\\[(.+?)\\\]").expect("valid regex"));
    static INLINE: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r"\\\((.+?)\\\)").expect("valid regex"));
    if !md.contains("\\(") && !md.contains("\\[") {
        return md.to_string();
    }
    let md = DISPLAY.replace_all(md, |c: &regex::Captures| format!("$${}$$", c[1].trim()));
    INLINE.replace_all(&md, |c: &regex::Captures| format!("${}$", c[1].trim())).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn equations_become_mathml() {
        let doc = import_markdown("Einstein: $E = mc^2$ and\n\n$$\\int_0^1 x\\,dx = \\frac{1}{2}$$\n\nMathpix: \\(a^2+b^2\\) and \\[\\sqrt{2}\\]. Price $5 and $10.", "t");
        let runs: Vec<&Run> = doc.pages[0].blocks.iter().flat_map(|b| b.runs.iter()).collect();
        let maths: Vec<&str> = runs.iter().filter(|r| r.math.is_some()).map(|r| r.text.as_str()).collect();
        assert_eq!(maths.len(), 4, "{maths:?}");
        assert_eq!(maths[0], "E = mc²");
        assert!(crate::math::is_display(runs.iter().find(|r| r.text.contains('∫')).unwrap().math.as_deref().unwrap()));
        let all: String = runs.iter().map(|r| r.text.as_str()).collect();
        assert!(all.contains("Price $5 and $10."), "{all}");
        // And back out as LaTeX.
        let md = export_markdown(&doc);
        assert!(md.contains("$E = mc^2$") && md.contains(r"$$\int_0^1"), "{md}");
    }
    use crate::{Document, Page};

    #[test]
    fn a_numbered_answer_that_is_a_number_is_kept() {
        let doc = import_markdown("14. 30.\n15. 40)\n- 7.\n\n```\n1. 2.\n```\n", "t");
        let text: Vec<String> = doc.pages[0].blocks.iter().map(|b| b.runs.iter().map(|r| r.text.as_str()).collect::<String>().trim_end().to_string()).collect();
        assert_eq!(text, ["30.", "40)", "7.", "1. 2."]);
    }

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

    /// Real bug regression: paragraph text beginning with a markdown block
    /// marker (`#`, `-`, `+`, `>`, or an ordered-list-looking `1. `/`1) `)
    /// must round-trip as one plain paragraph - found live exporting a
    /// 725,000-entry dictionary to Markdown, where the vast majority of
    /// entries begin with a number or dash: 153,841 blocks became
    /// 1,291,775 and 25% of the text vanished (consumed as list-marker
    /// syntax) before this fix.
    #[test]
    fn paragraphs_starting_with_markdown_syntax_round_trip_as_one_block() {
        let cases = [
            "1. obsolete form of run",
            "42) see also entry below",
            "- a dash-prefixed definition",
            "+ a plus-prefixed definition",
            "# not actually a heading",
            "> not actually a quote",
            "9 a bare number, no marker, needs no escaping",
            "1.2.3 a version-looking string, no trailing space after the first period",
        ];
        for text in cases {
            let doc = Document {
                pages: vec![Page {
                    blocks: vec![Block {
                        block_kind: BlockType::Paragraph,
                        runs: vec![Run { text: text.to_string(), ..Default::default() }],
                        ..Default::default()
                    }],
                    ..Default::default()
                }],
                ..Default::default()
            };
            let md = export_markdown(&doc);
            let reimported = import_markdown(&md, "Test");
            let got_blocks = &reimported.pages[0].blocks;
            assert_eq!(got_blocks.len(), 1, "{text:?} exported as {md:?} became {} blocks on reimport", got_blocks.len());
            assert_eq!(got_blocks[0].block_kind, BlockType::Paragraph, "{text:?} exported as {md:?} reimported as {:?}", got_blocks[0].block_kind);
            let got_text: String = got_blocks[0].runs.iter().map(|r| r.text.as_str()).collect();
            assert_eq!(got_text, text, "{text:?} exported as {md:?} lost/changed text on reimport");
        }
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
                    table_header_rows: 1,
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
    fn header_cells_are_not_wrapped_in_bold_stars() {
        let cell = |text: &str, bold: bool| vec![Block { runs: vec![Run { text: text.to_string(), bold, ..Default::default() }], ..Default::default() }];
        let doc = Document {
            pages: vec![Page {
                blocks: vec![Block {
                    block_kind: BlockType::Table,
                    table_rows: Some(vec![vec![cell("Name", true), cell("Age", true)], vec![cell("Ann", false), cell("31", true)]]),
                    table_header_rows: 1,
                    ..Default::default()
                }],
                ..Default::default()
            }],
            ..Default::default()
        };
        // Only the header row loses its bold; a bold word in the body is the author's.
        assert_eq!(export_markdown(&doc), "| Name | Age |\n| --- | --- |\n| Ann | **31** |\n\n");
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
