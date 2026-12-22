//! HTML export/import - Rust port of `legacy/ScanMaster.Core/Export/HtmlExporter.cs`
//! and `legacy/ScanMaster.Core/Import/HtmlImporter.cs`. Both are real, but
//! deliberately lossy formats, matching the C# originals exactly: export
//! only emits a handful of `Run`/`Block` fields (bold/italic/underline/
//! strikethrough/superscript/subscript/colour; no font face/size, no
//! highlight, no named styles beyond synthesized heading CSS, no notes/SSML/
//! table-of-contents), and import only recognizes a fixed set of tags
//! (headings, paragraphs, images, blockquote, pre/code, lists, figcaption) -
//! anything else is either skipped or recursed into looking for those tags.
//! This is the project's own already-accepted scope for this format (see
//! `docs/plan-rust-rewrite-feasibility.md`'s own notes on `HtmlExporter`/
//! `HtmlImporter` being deliberately lossy where `.smdx` is the lossless
//! format), not a gap introduced by this port.

use std::collections::HashMap;
use std::io::Cursor;

use quick_xml::events::{BytesStart, Event};
use quick_xml::reader::Reader;
use regex::{Captures, Regex};

use crate::dom::{Block, BlockType, CellProps, DocComment, Document, DocumentMetadata, Page, Run, Style};

// ---------------------------------------------------------------------------
// Export
// ---------------------------------------------------------------------------

/// Single-file HTML: images are embedded as `data:` URIs so the page is
/// complete on its own (they used to be dropped entirely). For images as
/// separate files use [`export_html_zip`].
pub fn export_html(doc: &Document) -> String {
    let pages = pages_with_image_srcs(doc, |_, bytes| {
        use base64::Engine as _;
        let (_, mime) = image_ext_mime(bytes, "");
        format!("data:{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes))
    });
    render_html(doc, &pages)
}

/// "Web page with images": a ZIP holding `index.html` plus every image as
/// `images/imageN.ext`, referenced by relative path. Opening the ZIP (or the
/// unzipped `index.html`) brings the images back; see [`resolve_html_images`].
pub fn export_html_zip(doc: &Document) -> Result<Vec<u8>, String> {
    use std::io::Write as _;
    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    let mut by_key: HashMap<String, String> = HashMap::new();
    let pages = pages_with_image_srcs(doc, |key, bytes| {
        if let Some(name) = by_key.get(key) {
            return name.clone();
        }
        let (ext, _) = image_ext_mime(bytes, key);
        let name = format!("images/image{}.{ext}", files.len() + 1);
        files.push((name.clone(), bytes.to_vec()));
        by_key.insert(key.to_string(), name.clone());
        name
    });
    let html = render_html(doc, &pages);
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let deflate = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    // Images are already compressed; storing them avoids wasted work.
    let stored = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    zip.start_file("index.html", deflate).map_err(|e| e.to_string())?;
    zip.write_all(html.as_bytes()).map_err(|e| e.to_string())?;
    for (name, bytes) in &files {
        zip.start_file(name.as_str(), stored).map_err(|e| e.to_string())?;
        zip.write_all(bytes).map_err(|e| e.to_string())?;
    }
    Ok(zip.finish().map_err(|e| e.to_string())?.into_inner())
}

/// The pieces of a web page with its pictures as separate files, for a format that wraps the markup itself
/// (a DAISY 2.02 content document): the markup inside `<body>`, the style sheet, and the pictures as
/// (`images/imageN.ext`, bytes).
pub(crate) struct HtmlParts {
    pub body: String,
    pub css: String,
    pub images: Vec<(String, Vec<u8>)>,
}

pub(crate) fn export_html_parts(doc: &Document) -> HtmlParts {
    let mut images: Vec<(String, Vec<u8>)> = Vec::new();
    let mut by_key: HashMap<String, String> = HashMap::new();
    let pages = pages_with_image_srcs(doc, |key, bytes| {
        if let Some(name) = by_key.get(key) {
            return name.clone();
        }
        let (ext, _) = image_ext_mime(bytes, key);
        let name = format!("images/image{}.{ext}", images.len() + 1);
        images.push((name.clone(), bytes.to_vec()));
        by_key.insert(key.to_string(), name.clone());
        name
    });
    let html = render_html(doc, &pages);
    let start = html.find("<body>").map_or(0, |i| i + "<body>".len());
    let end = html.rfind("</body>").unwrap_or(html.len());
    let body = html[start..end].replace("<!-- page -->\n", "").trim().to_string();
    let css = html.split_once("<style>\n").and_then(|(_, rest)| rest.split_once("</style>")).map(|(css, _)| css.to_string()).unwrap_or_default();
    HtmlParts { body, css, images }
}

/// A copy of the document's pages where every image block's `image_path` is
/// the `src` to write (from `src_for(key, bytes)`); images without bytes keep
/// no path and are written as their alt text only.
fn pages_with_image_srcs(doc: &Document, mut src_for: impl FnMut(&str, &[u8]) -> String) -> Vec<Page> {
    fn walk(blocks: &mut [Block], doc: &Document, src_for: &mut dyn FnMut(&str, &[u8]) -> String) {
        for b in blocks {
            if let Some(rows) = b.table_rows.as_mut() {
                for row in rows.iter_mut() {
                    for cell in row.iter_mut() {
                        walk(cell, doc, src_for);
                    }
                }
            }
            if b.block_kind == BlockType::Image {
                b.image_path = b
                    .image_path
                    .as_deref()
                    .and_then(|k| doc.image_data.get(k).map(|bytes| src_for(k, bytes)));
            }
        }
    }
    let mut pages = doc.pages.clone();
    for p in &mut pages {
        walk(&mut p.blocks, doc, &mut src_for);
    }
    pages
}

/// File extension and MIME type of image bytes, by magic number, falling back
/// to `key`'s own extension.
pub(crate) fn image_ext_mime(bytes: &[u8], key: &str) -> (&'static str, &'static str) {
    if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        return ("png", "image/png");
    }
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return ("jpg", "image/jpeg");
    }
    if bytes.starts_with(b"GIF8") {
        return ("gif", "image/gif");
    }
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return ("webp", "image/webp");
    }
    if bytes.starts_with(b"BM") {
        return ("bmp", "image/bmp");
    }
    let ext = key.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "svg" => ("svg", "image/svg+xml"),
        "gif" => ("gif", "image/gif"),
        "png" => ("png", "image/png"),
        _ => ("jpg", "image/jpeg"),
    }
}

/// Loads the images an imported HTML page refers to: each image block's `src`
/// is a `data:` URI (decoded here) or a relative path handed to `load`. Found
/// images are stored in `doc.image_data` as `images/imageN.ext`; the same
/// `src` twice shares one entry. Images that can't be found stay as blocks
/// without bytes (the editor shows their alt text).
pub fn resolve_html_images(doc: &mut Document, load: &dyn Fn(&str) -> Option<Vec<u8>>) {
    fn decode_data_uri(src: &str) -> Option<Vec<u8>> {
        use base64::Engine as _;
        let rest = src.strip_prefix("data:")?;
        let (meta, payload) = rest.split_once(',')?;
        if !meta.ends_with(";base64") {
            return None;
        }
        let cleaned: String = payload.chars().filter(|c| !c.is_whitespace()).collect();
        base64::engine::general_purpose::STANDARD.decode(cleaned).ok()
    }
    fn walk(
        blocks: &mut [Block],
        load: &dyn Fn(&str) -> Option<Vec<u8>>,
        data: &mut HashMap<String, Vec<u8>>,
        seen: &mut HashMap<String, String>,
    ) {
        for b in blocks {
            if let Some(rows) = b.table_rows.as_mut() {
                for row in rows.iter_mut() {
                    for cell in row.iter_mut() {
                        walk(cell, load, data, seen);
                    }
                }
            }
            if b.block_kind != BlockType::Image {
                continue;
            }
            let Some(src) = b.image_path.clone().filter(|s| !s.is_empty()) else { continue };
            if data.contains_key(&src) {
                continue; // already a key into image_data
            }
            if let Some(key) = seen.get(&src) {
                b.image_path = Some(key.clone());
                continue;
            }
            let bytes = if src.starts_with("data:") { decode_data_uri(&src) } else { load(&src) }
                .filter(|b| b.len() <= crate::safe_markup::MAX_IMPORTED_IMAGE_BYTES);
            if let Some(bytes) = bytes {
                let (ext, _) = image_ext_mime(&bytes, &src);
                let key = format!("images/image{}.{ext}", data.len() + 1);
                data.insert(key.clone(), bytes);
                seen.insert(src, key.clone());
                b.image_path = Some(key);
            }
        }
    }
    let mut seen = HashMap::new();
    let mut data = std::mem::take(&mut doc.image_data);
    for p in &mut doc.pages {
        walk(&mut p.blocks, load, &mut data, &mut seen);
    }
    doc.image_data = data;
}

fn render_html(doc: &Document, pages: &[Page]) -> String {
    begin_marks(doc, pages, "");
    let out = render_html_pages(doc, pages);
    end_marks();
    // Formatting as classes, with their rules in the page's style sheet.
    let at = out.find("</head><body>").unwrap_or(0);
    let (head, body) = out.split_at(at);
    let mut used = std::collections::BTreeSet::new();
    let body = crate::stylesheet::classify(body, &mut used);
    let rules = crate::stylesheet::rules(&used, &doc.styles);
    let head = head.replacen("<style>\n", &format!("<meta name=\"{}\" content=\"1\" />\n<style>\n", crate::stylesheet::CLASSES_META), 1);
    let head = match head.rfind("</style>") {
        Some(end) => format!("{}{rules}{}", &head[..end], &head[end..]),
        None => head,
    };
    format!("{head}{body}")
}

/// The headers and footers as a `<meta>` line for a page's head ("" when there are none).
pub(crate) fn header_footer_meta(doc: &Document) -> String {
    crate::extras::header_footer_json(doc)
        .map(|json| format!("<meta name=\"{}\" content=\"{}\" />\n", crate::extras::HEADER_FOOTER, esc_attr(&json)))
        .unwrap_or_default()
}

fn render_html_pages(doc: &Document, pages: &[Page]) -> String {
    let mut out = String::new();
    out.push_str("<!DOCTYPE html>\n");
    out.push_str(&format!("<html lang=\"{}\">\n", esc_attr(&doc.metadata.lang)));
    out.push_str("<head>\n");
    out.push_str("<meta charset=\"UTF-8\" />\n");
    out.push_str("<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\" />\n");
    out.push_str(&format!("<title>{}</title>\n", esc(&doc.metadata.title)));
    for (name, value) in [("author", &doc.metadata.author), ("subject", &doc.metadata.subject), ("keywords", &doc.metadata.keywords), ("description", &doc.metadata.description)] {
        if !value.trim().is_empty() {
            out.push_str(&format!("<meta name=\"{name}\" content=\"{}\" />\n", esc_attr(value)));
        }
    }
    // Page headers and footers belong to printed pages: kept where a browser does not show them.
    out.push_str(&header_footer_meta(doc));
    out.push_str("<style>\n");
    out.push_str(&css_styles(&doc.styles));
    out.push_str("</style>\n");
    out.push_str("</head><body>\n");

    for (i, page) in pages.iter().enumerate() {
        if i > 0 {
            out.push_str("<hr class=\"smx-page\" />\n");
        }
        out.push_str("<!-- page -->\n");
        append_blocks(&mut out, &page.blocks, append_block);
    }
    out.push_str(&notes_section(doc));
    out.push_str(&comments_section(doc, pages, &|_| String::new()));

    out.push_str("</body></html>\n");
    out
}

/// The attributes of a table cell's tag for a merged cell or a vertical
/// alignment (nothing for a plain cell).
pub(crate) fn cell_attrs(p: &CellProps) -> String {
    let mut s = String::new();
    if p.col_span > 1 {
        s.push_str(&format!(" colspan=\"{}\"", p.col_span));
    }
    if p.row_span > 1 {
        s.push_str(&format!(" rowspan=\"{}\"", p.row_span));
    }
    if matches!(p.valign.as_str(), "middle" | "bottom") {
        s.push_str(&format!(" valign=\"{}\"", p.valign));
    }
    if !p.shade.is_empty() {
        s.push_str(&format!(" style=\"background-color:#{}\"", p.shade));
    }
    s
}

/// Twips as the points of a CSS length ("72pt" for 1440).
pub(crate) fn css_points(twips: i32) -> String {
    let pt = f64::from(twips) / 20.0;
    if (pt - pt.round()).abs() < 0.005 { format!("{}pt", pt.round() as i64) } else { format!("{pt:.1}pt") }
}

/// A CSS or HTML length as twips ("72pt", "96px", "1in", "2cm", or a bare number of pixels).
fn parse_length_twips(v: &str) -> Option<i32> {
    let v = v.trim().to_ascii_lowercase();
    let end = v.find(|c: char| !(c.is_ascii_digit() || c == '.')).unwrap_or(v.len());
    let n: f64 = v[..end].parse().ok()?;
    let twips = match v[end..].trim() {
        "" | "px" => n * 15.0,
        "pt" => n * 20.0,
        "in" => n * 1440.0,
        "cm" => n * 566.929,
        "mm" => n * 56.6929,
        _ => return None, // percentages and the like: the contents decide
    };
    (twips >= 1.0 && twips < 1_000_000.0).then_some(twips.round() as i32)
}

/// The value of one declaration of a `style` attribute.
fn style_value<'a>(style: &'a str, property: &str) -> Option<&'a str> {
    style.split(';').find_map(|d| {
        let (k, v) = d.split_once(':')?;
        k.trim().eq_ignore_ascii_case(property).then_some(v.trim())
    })
}

/// `RRGGBB` of "#rrggbb" or "#rgb" (nothing for anything else).
fn parse_hex_colour(v: &str) -> Option<String> {
    let h = v.trim().strip_prefix('#')?;
    let full = match h.len() {
        6 => h.to_string(),
        3 => h.chars().flat_map(|c| [c, c]).collect(),
        _ => return None,
    };
    full.chars().all(|c| c.is_ascii_hexdigit()).then(|| full.to_ascii_uppercase())
}

/// What `<table>` says about its look: (column widths, alignment, borderless).
fn table_look(table: &HtmlNode) -> (Option<Vec<i32>>, Option<String>, bool) {
    let mut widths: Vec<i32> = Vec::new();
    for group in direct_children_named(table, "colgroup") {
        for col in direct_children_named(group, "col") {
            let w = attr_of(col, "style").and_then(|s| style_value(s, "width")).or_else(|| attr_of(col, "width")).and_then(parse_length_twips).unwrap_or(0);
            let span = attr_of(col, "span").and_then(|v| v.trim().parse::<usize>().ok()).unwrap_or(1).clamp(1, 1000);
            widths.extend(std::iter::repeat(w).take(span));
        }
    }
    for col in direct_children_named(table, "col") {
        widths.push(attr_of(col, "style").and_then(|s| style_value(s, "width")).or_else(|| attr_of(col, "width")).and_then(parse_length_twips).unwrap_or(0));
    }
    let widths = widths.iter().any(|w| *w > 0).then_some(widths);
    let style = attr_of(table, "style").unwrap_or("");
    let align = match attr_of(table, "align").map(|a| a.trim().to_ascii_lowercase()).as_deref() {
        Some("center") => Some("center".to_string()),
        Some("right") => Some("right".to_string()),
        _ => {
            let left = style_value(style, "margin-left").unwrap_or("").to_ascii_lowercase();
            let right = style_value(style, "margin-right").unwrap_or("").to_ascii_lowercase();
            match (left == "auto", right == "auto") {
                (true, true) => Some("center".to_string()),
                (true, false) => Some("right".to_string()),
                _ => None,
            }
        }
    };
    let no_borders = attr_of(table, "border").is_some_and(|b| b.trim() == "0")
        || attr_of(table, "class").is_some_and(|c| c.split_whitespace().any(|x| x == "no-borders"));
    (widths, align, no_borders)
}

/// The `<table>` attributes for a table's alignment and borders, and its columns' widths as `<colgroup>`.
fn table_look_attrs(b: &Block) -> String {
    let mut s = String::new();
    match b.table_align.as_deref() {
        Some("center") => s.push_str(" style=\"margin-left:auto;margin-right:auto\""),
        Some("right") => s.push_str(" style=\"margin-left:auto\""),
        _ => {}
    }
    s
}

fn colgroup(b: &Block) -> String {
    match b.table_col_widths.as_ref() {
        Some(w) if w.iter().any(|x| *x > 0) => {
            let cols: String = w.iter().map(|x| if *x > 0 { format!("<col style=\"width:{}\"/>", css_points(*x)) } else { "<col/>".to_string() }).collect();
            format!("<colgroup>{cols}</colgroup>\n")
        }
        _ => String::new(),
    }
}

/// `<table>` with its description as `title` (what screen readers give a
/// table as its description; `summary` is obsolete and not valid in EPUB).
pub(crate) fn table_open_tag(b: &Block, extra: &str) -> String {
    let description = b.table_description.as_deref().filter(|d| !d.trim().is_empty());
    let extra = if b.table_no_borders { extra.replace("border=\"1\"", "border=\"0\"") } else { extra.to_string() };
    let look = table_look_attrs(b);
    match description {
        Some(d) => format!("<table{extra}{look} title=\"{}\">\n", esc_attr(d)),
        None => format!("<table{extra}{look}>\n"),
    }
}

/// A table's rows: its header rows in `<thead>` as `<th scope="col">` cells
/// (the column headers screen readers say), the rest in `<tbody>`.
pub(crate) fn append_table_rows(out: &mut String, b: &Block, append_block: fn(&mut String, &Block)) {
    let Some(rows) = b.table_rows.as_ref() else { return };
    if rows.is_empty() {
        return; // no rows, so no <tbody> either (an empty one used to close a section never opened)
    }
    // The title is the table's caption, which is also its accessible name.
    if let Some(title) = b.table_title.as_deref().filter(|t| !t.trim().is_empty()) {
        out.push_str(&format!("<caption>{}</caption>\n", esc(title)));
    }
    out.push_str(&colgroup(b));
    let headers = (b.table_header_rows.max(0) as usize).min(rows.len());
    for (i, row) in rows.iter().enumerate() {
        if i == 0 && headers > 0 {
            out.push_str("<thead>\n");
        }
        if i == headers {
            if headers > 0 {
                out.push_str("</thead>\n");
            }
            out.push_str("<tbody>\n");
        }
        let (tag, extra) = if i < headers { ("th", " scope=\"col\"") } else { ("td", "") };
        out.push_str("<tr>");
        for (j, cell) in row.iter().enumerate() {
            // With the first column as the rows' headers, its body cells are <th scope="row">.
            let (tag, extra) = if i >= headers && j == 0 && b.table_first_column_header { ("th", " scope=\"row\"") } else { (tag, extra) };
            out.push_str(&format!("<{tag}{extra}{}>", cell_attrs(&b.cell_props(i, j))));
            append_blocks(out, cell, append_block);
            out.push_str(&format!("</{tag}>"));
        }
        out.push_str("</tr>\n");
    }
    out.push_str(if headers >= rows.len() && headers > 0 { "</thead>\n" } else { "</tbody>\n" });
}

/// `type` and `start` for the opening tag of the list `b` begins.
fn list_attrs(b: &Block) -> String {
    let mut a = String::new();
    if b.is_ordered {
        match b.effective_list_style() {
            "lcletter" => a.push_str(" type=\"a\""),
            "ucletter" => a.push_str(" type=\"A\""),
            "lcroman" => a.push_str(" type=\"i\""),
            "ucroman" => a.push_str(" type=\"I\""),
            _ => {}
        }
        if b.list_start != 1 {
            a.push_str(&format!(" start=\"{}\"", b.list_start));
        }
    }
    a
}

/// Writes `blocks` with `append_block`, wrapping each run of consecutive list
/// items in ONE `<ul>`/`<ol>`. One list per item (the old output) made every
/// numbered item "1." and made screen readers announce a new list each time.
pub(crate) fn append_blocks(out: &mut String, blocks: &[Block], append_block: fn(&mut String, &Block)) {
    // The lists open, outermost first. A list of a deeper level goes inside the item before it.
    let mut open: Vec<&str> = Vec::new();
    // The numbering style of each open list (a numbered list followed by a lettered one is two lists).
    let mut styles: Vec<String> = Vec::new();
    let close_to = |out: &mut String, open: &mut Vec<&str>, depth: usize| {
        while open.len() > depth {
            let t = open.pop().unwrap_or("ul");
            out.push_str(&format!("</{t}>\n"));
            if !open.is_empty() {
                out.push_str("</li>\n");
            }
        }
    };
    for b in blocks {
        if b.block_kind == BlockType::List {
            let tag = if b.is_ordered { "ol" } else { "ul" };
            let level = b.level.max(1) as usize;
            close_to(out, &mut open, level);
            styles.truncate(level);
            if open.len() == level && (open.last() != Some(&tag) || styles.last().map(String::as_str) != Some(b.effective_list_style())) {
                close_to(out, &mut open, level - 1);
                styles.truncate(level - 1);
            }
            while open.len() < level {
                let attrs = if open.len() + 1 == level { list_attrs(b) } else { String::new() };
                if open.is_empty() {
                    // A first list, however deep its first item says it is: it opens at the top.
                    out.push_str(&format!("<{tag}{attrs}>\n"));
                    open.push(tag);
                    styles.push(b.effective_list_style().to_string());
                    continue;
                }
                // Inside the item before: open it again by taking back its closing tag.
                if let Some(stripped) = out.strip_suffix("</li>\n") {
                    let keep = stripped.len();
                    out.truncate(keep);
                } else {
                    out.push_str("<li>");
                }
                out.push_str(&format!("\n<{tag}{attrs}>\n"));
                open.push(tag);
                styles.push(b.effective_list_style().to_string());
            }
        } else {
            close_to(out, &mut open, 0);
        }
        append_block(out, b);
    }
    close_to(out, &mut open, 0);
}

/// What an exported picture says when it has no description. A picture the author marked as
/// decorative has `alt=""` and is not given this.
pub const UNDESCRIBED_ALT: &str = "Image without a description";

/// The `alt` text to write for an image block: its description, an empty one for a picture
/// marked decorative (`Some("")`), or `UNDESCRIBED_ALT` when nobody has described it - so that
/// an informative picture is never passed off as decorative.
pub(crate) fn image_alt_for_export(b: &Block) -> &str {
    match b.image_alt.as_deref() {
        Some(alt) => alt,
        None => UNDESCRIBED_ALT,
    }
}

/// What a picture's purpose adds to its `<img>`: a decorative one is also marked as presentation.
pub(crate) fn image_purpose_attrs(b: &Block) -> String {
    use crate::picture_purpose::{of, Purpose};
    match of(b) {
        Purpose::Informative => String::new(),
        Purpose::Decorative => " role=\"presentation\" data-purpose=\"decorative\"".to_string(),
        other => format!(" data-purpose=\"{}\"", other.key()),
    }
}

/// How many image blocks of `doc` have no description at all (decorative ones, `alt=""`, are not
/// counted), tables included.
pub fn count_undescribed_images(doc: &Document) -> usize {
    fn walk(blocks: &[Block]) -> usize {
        blocks
            .iter()
            .map(|b| {
                let own = usize::from(b.block_kind == BlockType::Image && b.image_alt.is_none());
                let in_table = b.table_rows.as_ref().map_or(0, |rows| rows.iter().flatten().map(|cell| walk(cell)).sum());
                own + in_table
            })
            .sum()
    }
    doc.pages.iter().map(|p| walk(&p.blocks)).sum()
}

/// A heading level HTML has: 1 to 6.
pub(crate) fn heading_level(level: i32) -> i32 {
    level.clamp(1, 6)
}

pub(crate) fn append_block(out: &mut String, b: &Block) {
    match b.block_kind {
        BlockType::Heading => {
            let htag = format!("h{}", heading_level(b.level));
            out.push_str(&format!("<{htag}{}>", style_attr(b)));
            append_runs(out, &b.runs);
            out.push_str(&format!("</{htag}>\n"));
        }
        BlockType::Quote => {
            out.push_str(&format!("<blockquote{}>", style_attr(b)));
            append_runs(out, &b.runs);
            out.push_str("</blockquote>\n");
        }
        BlockType::Code => {
            out.push_str(&format!("<pre{}><code>", style_attr(b)));
            append_runs_pre(out, &b.runs);
            out.push_str("</code></pre>\n");
        }
        // The <ul>/<ol> around consecutive items comes from `append_blocks`.
        BlockType::List => {
            out.push_str(&format!("<li{}>", style_attr(b)));
            append_runs(out, &b.runs);
            out.push_str("</li>\n");
        }
        BlockType::Break => {
            out.push_str("<hr />\n");
        }
        // `image_path` here is already the final src (see `pages_with_image_srcs`).
        BlockType::Image => {
            let alt = image_alt_for_export(b);
            match b.image_path.as_deref().filter(|s| !s.is_empty()) {
                Some(src) => out.push_str(&format!("<p><img src=\"{}\" alt=\"{}\"{} /></p>\n", esc_attr(src), esc_attr(alt), image_purpose_attrs(b))),
                None if !alt.is_empty() => out.push_str(&format!("<p>[Image: {}]</p>\n", esc(alt))),
                None => {}
            }
        }
        BlockType::Table if b.table_rows.is_some() => {
            out.push_str(&table_open_tag(b, " border=\"1\""));
            append_table_rows(out, b, append_block);
            out.push_str("</table>\n");
        }
        _ => {
            // Paragraph (also the fallback for Image/Table-without-rows,
            // matching the C# switch's own `default:` behavior).
            out.push_str(&format!("<p{}>", style_attr(b)));
            append_runs(out, &b.runs);
            out.push_str("</p>\n");
        }
    }
}

/// Whether `b` has a look (alignment, indentation, spacing, style, language, direction) that only
/// markup can carry.
pub(crate) fn block_needs_html(b: &Block) -> bool {
    !style_attr(b).is_empty()
}

/// ` data-style="Name"` for a named paragraph style, so it survives an HTML
/// round trip (`style_of` reads it back), plus ` lang="xx"` for a paragraph
/// in another language (screen readers switch voice on it); nothing for
/// the defaults.
fn style_attr(b: &Block) -> String {
    let mut out = String::new();
    let css = block_css(b);
    if !css.is_empty() {
        out.push_str(&format!(" style=\"{css}\""));
    }
    let s = b.style.as_str();
    if !(s.is_empty() || s == "Normal" || s.starts_with("Heading ")) {
        out.push_str(&format!(" data-style=\"{}\"", esc_attr(s)));
    }
    if let Some(lang) = b.lang.as_deref().filter(|l| !l.is_empty()) {
        out.push_str(&format!(" lang=\"{}\"", esc_attr(lang)));
    }
    if let Some(dir @ ("rtl" | "ltr")) = b.direction.as_deref() {
        out.push_str(&format!(" dir=\"{dir}\""));
    }
    out
}

/// A paragraph's alignment, indentation and spacing as CSS ("" for the defaults).
pub(crate) fn block_css(b: &Block) -> String {
    let mut css = String::new();
    match b.alignment.as_str() {
        a @ ("center" | "right" | "justify") => css.push_str(&format!("text-align:{a};")),
        _ => {}
    }
    if b.indent_left > 0 {
        css.push_str(&format!("margin-left:{};", css_points(b.indent_left)));
    }
    if b.indent_right > 0 {
        css.push_str(&format!("margin-right:{};", css_points(b.indent_right)));
    }
    if b.indent_first != 0 {
        css.push_str(&format!("text-indent:{};", css_points(b.indent_first)));
    }
    if b.space_before > 0 {
        css.push_str(&format!("margin-top:{};", css_points(b.space_before)));
    }
    if b.space_after > 0 {
        css.push_str(&format!("margin-bottom:{};", css_points(b.space_after)));
    }
    if b.line_spacing > 0 {
        // 240 twips is a single line.
        css.push_str(&format!("line-height:{};", f64::from(b.line_spacing) / 240.0));
    }
    css
}

/// A run's font, size and colours as CSS ("" when it has none). A font name is cleaned and a
/// colour checked, so the result can go in an attribute as it is.
pub(crate) fn run_css(r: &Run) -> String {
    let mut css = String::new();
    if let Some(face) = r.font_face.as_deref().map(crate::safe_markup::css_font_name).filter(|f| !f.is_empty()) {
        css.push_str(&format!("font-family:'{face}';"));
    }
    if let Some(size) = r.font_size.filter(|s| *s > 0) {
        css.push_str(&format!("font-size:{}pt;", size as f64 / 2.0));
    }
    if let Some(colour) = r.colour.as_deref().and_then(crate::safe_markup::css_colour) {
        css.push_str(&format!("color:{colour};"));
    }
    if let Some(bg) = r.highlight.as_deref().and_then(crate::safe_markup::css_colour) {
        css.push_str(&format!("background-color:{bg};"));
    }
    css
}

/// A paragraph's runs as markup. A line break inside a run is written as `<br/>`: a raw newline is white
/// space in HTML, so a browser (and this program, reading it back) would run the two lines together.
fn append_runs(out: &mut String, runs: &[Run]) {
    append_runs_with(out, runs, true);
}

/// The runs of a code block, inside `<pre>`: newlines are kept as they are there.
pub(crate) fn append_runs_pre(out: &mut String, runs: &[Run]) {
    append_runs_with(out, runs, false);
}

fn append_runs_with(out: &mut String, runs: &[Run], breaks_as_tags: bool) {
    for r in runs {
        // An equation is written as its MathML, which browsers, EPUB readers
        // and screen readers (MathCAT, MathPlayer) understand.
        if let Some(m) = r.math.as_deref().filter(|m| m.trim_start().starts_with("<math")).and_then(crate::safe_markup::safe_mathml) {
            out.push_str(&m);
            continue;
        }
        // A reference to a footnote or endnote: its marker, linked to the note in the notes list
        // (`notes_section`); reading it back finds the note by the `data-noteref`.
        if let Some(id) = r.note_ref.as_deref().filter(|i| !i.is_empty()) {
            let marker = format!("<sup data-noteref=\"{0}\"><a href=\"#fn-{0}\">{1}</a></sup>", esc_attr(id), esc(&r.text));
            out.push_str(&mark_run(r, marker));
            continue;
        }
        let mut t = esc(&r.text);
        if breaks_as_tags {
            t = t.replace("\r\n", "\n").replace('\n', "<br/>");
        }
        if r.bold {
            t = format!("<strong>{t}</strong>");
        }
        if r.italic {
            t = format!("<em>{t}</em>");
        }
        if r.underline {
            t = format!("<u>{t}</u>");
        }
        if r.strikethrough {
            t = format!("<s>{t}</s>");
        }
        if r.superscript {
            t = format!("<sup>{t}</sup>");
        }
        if r.subscript {
            t = format!("<sub>{t}</sub>");
        }
        let css = run_css(r);
        let lang_attr = r.lang.as_deref().filter(|l| !l.is_empty()).map(|l| format!(" lang=\"{}\"", esc_attr(l))).unwrap_or_default();
        if !css.is_empty() || !lang_attr.is_empty() {
            let style = if css.is_empty() { String::new() } else { format!(" style=\"{css}\"") };
            t = format!("<span{style}{lang_attr}>{t}</span>");
        }
        if let Some(cs) = r.char_style.as_deref().filter(|s| !s.is_empty()) {
            t = format!("<span data-char-style=\"{}\">{t}</span>", esc_attr(cs));
        }
        if let Some(url) = r.link.as_deref().and_then(crate::safe_markup::safe_href) {
            t = format!("<a href=\"{}\">{t}</a>", esc_attr(&url));
        }
        t = mark_run(r, t);
        out.push_str(&t);
    }
}

pub(crate) fn css_styles(styles: &HashMap<String, Style>) -> String {
    let mut out = String::new();
    out.push_str("body { font-family: 'Times New Roman', serif; font-size: 12pt; margin: 2em; }\n");
    // Sorted: HashMap order changes run to run, so saving the same document
    // twice used to produce different files.
    let mut sorted: Vec<&Style> = styles.values().collect();
    sorted.sort_by(|a, b| a.name.cmp(&b.name));
    for s in sorted {
        if let Some(lvl_str) = s.name.strip_prefix("Heading ") {
            if let Ok(lvl) = lvl_str.parse::<i32>() {
                let size = s.font_size.map(|fs| format!("font-size:{}pt;", fs as f64 / 2.0)).unwrap_or_default();
                let face = s.font_face.as_ref().map(|f| format!("font-family:'{}';", crate::safe_markup::css_font_name(f))).unwrap_or_default();
                let bold = if s.bold == Some(true) { "font-weight:bold;" } else { "" };
                let ital = if s.italic == Some(true) { "font-style:italic;" } else { "" };
                out.push_str(&format!("h{lvl} {{ {face}{size}{bold}{ital} }}\n"));
            }
        }
    }
    out.push_str("blockquote { font-style:italic; margin-left:2em; color:#555; }\n");
    out.push_str("pre { background:#f4f4f4; padding:8px; }\n");
    out
}

// `pub(crate)`, not private: `epub.rs`'s chapter XHTML writer reuses these
// rather than duplicating the same entity-escaping rules a second time.
pub(crate) fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

pub(crate) fn esc_attr(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('"', "&quot;")
}

// ---------------------------------------------------------------------------
// Import - ordered-content mini XML tree (text/element interleaving matters
// for `CollectRuns`, unlike `xmltree.rs`'s `XmlNode`, which merges all direct
// text into one field and is fine for .smdx's `<run>text</run>`-only leaves
// but would silently scramble HTML's mixed content like `<p>a <b>b</b> c</p>`
// - a real, deliberate reason this format gets its own small parser instead
// of reusing `xmltree.rs`).
// ---------------------------------------------------------------------------

#[derive(Clone)]
pub(crate) enum HtmlNode {
    Text(String),
    Element { name: String, attrs: Vec<(String, String)>, children: Vec<HtmlNode> },
}

/// An open element on the parse stack: (tag name, attributes, children so far).
type OpenElement = (String, Vec<(String, String)>, Vec<HtmlNode>);

pub(crate) fn parse_ordered(xml: &[u8]) -> Result<HtmlNode, quick_xml::Error> {
    let mut reader = Reader::from_reader(Cursor::new(xml));
    // Mismatched closing tags are handled below, like a browser does
    // (they used to fail the whole parse - e.g. a fragment ending in a
    // stray `</body></html>`, which lost content).
    reader.config_mut().check_end_names = false;
    reader.config_mut().allow_unmatched_ends = true;
    let mut root: Option<HtmlNode> = None;
    let mut stack: Vec<OpenElement> = Vec::new();
    let mut buf = Vec::new();

    loop {
        match reader.read_event_into(&mut buf)? {
            Event::Start(e) => {
                if stack.len() >= crate::limits::MAX_XML_DEPTH {
                    return Err(crate::limits::depth_error());
                }
                let (name, attrs) = start_name_attrs(&e)?;
                stack.push((name, attrs, Vec::new()));
            }
            Event::Empty(e) => {
                let (name, attrs) = start_name_attrs(&e)?;
                let node = HtmlNode::Element { name, attrs, children: Vec::new() };
                attach(&mut stack, &mut root, node);
            }
            Event::Text(t) => {
                // `decode()` already performs XML entity unescaping (a real,
                // non-obvious finding from testing - passing its output
                // through `quick_xml::escape::unescape` AGAIN silently
                // corrupted already-unescaped text like `&#x00E9;` -> "é"
                // into nothing, since unescape() treats stray `&`/`#`/`;`
                // in already-decoded text as broken entity syntax).
                let text = t.decode()?.into_owned();
                if let Some((_, _, children)) = stack.last_mut() {
                    if !text.is_empty() {
                        push_text(children, &text);
                    }
                }
            }
            // A real, non-obvious finding: quick-xml 0.41 emits entity
            // references (`&#x00E9;`, `&amp;`, ...) as their OWN event, NOT
            // merged into the surrounding `Event::Text` - an earlier version
            // of this parser silently dropped every entity in the document
            // by not handling this case at all (caught by a real test:
            // `Caf&eacute;` round-tripped as `"Caf"`, entity vanished
            // entirely, no error). `resolve_char_ref` handles numeric
            // references directly; the 5 XML-predefined named entities
            // (everything else is converted to numeric by `normalize_html`
            // before this ever runs) need their own small match.
            Event::GeneralRef(r) => {
                let resolved = match r.resolve_char_ref() {
                    Ok(Some(c)) => Some(c),
                    _ => match r.decode().ok().as_deref() {
                        Some("amp") => Some('&'),
                        Some("lt") => Some('<'),
                        Some("gt") => Some('>'),
                        Some("quot") => Some('"'),
                        Some("apos") => Some('\''),
                        _ => None,
                    },
                };
                if let Some(c) = resolved {
                    if let Some((_, _, children)) = stack.last_mut() {
                        push_text(children, &c.to_string());
                    }
                }
            }
            Event::End(e) => {
                let end_name = String::from_utf8_lossy(e.name().as_ref()).into_owned();
                let end_local = end_name.rsplit(':').next().unwrap_or(&end_name).to_string();
                // A closing tag with no open element of that name is
                // ignored; one that closes an outer element first closes
                // the unclosed elements inside it.
                let Some(depth) = stack.iter().rposition(|(n, _, _)| n.eq_ignore_ascii_case(&end_local)) else {
                    buf.clear();
                    continue;
                };
                while stack.len() > depth + 1 {
                    let (name, attrs, children) = stack.pop().unwrap();
                    attach(&mut stack, &mut root, HtmlNode::Element { name, attrs, children });
                }
                let (name, attrs, children) = stack.pop().expect("End event with no matching Start");
                let node = HtmlNode::Element { name, attrs, children };
                // A closing tag at the top level (stack now empty) when
                // `root` is already set means the input has more than one
                // root element (e.g. pulldown-cmark's raw multi-root
                // fragment output `<h1>...</h1><p>...</p>`) - real, valid
                // XML requires exactly one. `attach` would otherwise
                // silently overwrite `root` with just this last element,
                // discarding everything before it with no error at all.
                // Erroring here instead sends the caller (`try_parse`) to
                // its wrapped-in-`<html>` fallback, which is exactly the
                // mechanism that already exists for this case.
                if stack.is_empty() && root.is_some() {
                    return Err(quick_xml::Error::Io(std::sync::Arc::new(std::io::Error::new(
                        std::io::ErrorKind::InvalidData,
                        "multiple root elements",
                    ))));
                }
                attach(&mut stack, &mut root, node);
            }
            Event::Eof => break,
            _ => {}
        }
        buf.clear();
    }

    root.ok_or_else(|| {
        quick_xml::Error::Io(std::sync::Arc::new(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "no root element found",
        )))
    })
}

fn attach(stack: &mut [OpenElement], root: &mut Option<HtmlNode>, node: HtmlNode) {
    if let Some((_, _, children)) = stack.last_mut() {
        children.push(node);
    } else {
        *root = Some(node);
    }
}

/// Appends to the last child if it's already a `Text` node, else pushes a
/// new one - keeps text that arrived as a mix of real `Event::Text` and
/// resolved `Event::GeneralRef` entities (e.g. `"Caf"` + `'é'` + `" & Bar"`)
/// as ONE contiguous run in `collect_inline`, not artificially fragmented at
/// every entity boundary.
fn push_text(children: &mut Vec<HtmlNode>, s: &str) {
    if let Some(HtmlNode::Text(last)) = children.last_mut() {
        last.push_str(s);
    } else {
        children.push(HtmlNode::Text(s.to_string()));
    }
}

fn start_name_attrs(e: &BytesStart) -> Result<(String, Vec<(String, String)>), quick_xml::Error> {
    let name = String::from_utf8_lossy(e.name().as_ref()).into_owned();
    let local_name = name.rsplit(':').next().unwrap_or(&name).to_string();
    let mut attrs = Vec::new();
    for attr in e.attributes() {
        let attr = attr?;
        let key = String::from_utf8_lossy(attr.key.as_ref()).into_owned();
        if key == "xmlns" || key.starts_with("xmlns:") {
            continue;
        }
        #[allow(deprecated)]
        let value = attr.unescape_value()?.into_owned();
        attrs.push((key, value));
    }
    Ok((local_name, attrs))
}

fn try_parse(html: &str) -> Option<HtmlNode> {
    // Always wrap in a synthetic root rather than trying a raw parse first.
    // A raw parse of a *single*-root fragment with no `<html>`/`<body>`
    // wrapper (e.g. `<ul>...</ul>`, pulldown-cmark's typical output) would
    // "succeed" with that element itself as root - but `import_html`'s
    // `parse_children(body)` call iterates the root's CHILDREN, not the
    // root itself, so a fragment whose root IS the one block-level element
    // (the `<ul>`) would have that element silently skipped entirely
    // (real bug, caught by testing Markdown import of a bare list). Always
    // wrapping means `parse_children` is always iterating real sibling
    // block elements, whether the input had 1 or many top-level tags.
    let wrapped = format!("<html>{html}</html>");
    parse_ordered(wrapped.as_bytes()).ok()
}

/// `XElement.Value` equivalent: all descendant text, concatenated, ignoring
/// element boundaries entirely.
pub(crate) fn element_value(node: &HtmlNode) -> String {
    let mut out = String::new();
    fn walk(n: &HtmlNode, out: &mut String) {
        match n {
            HtmlNode::Text(t) => out.push_str(t),
            HtmlNode::Element { children, .. } => {
                for c in children {
                    walk(c, out);
                }
            }
        }
    }
    walk(node, &mut out);
    out
}

/// `Descendants().FirstOrDefault(name)` equivalent - inclusive of `node`
/// itself, depth-first, document order.
fn find_named_inclusive<'a>(node: &'a HtmlNode, name: &str) -> Option<&'a HtmlNode> {
    if let HtmlNode::Element { name: n, .. } = node {
        if n == name {
            return Some(node);
        }
    }
    if let HtmlNode::Element { children, .. } = node {
        for c in children {
            if let Some(found) = find_named_inclusive(c, name) {
                return Some(found);
            }
        }
    }
    None
}

/// `el.Elements("li")` equivalent - direct children only, not descendants.
pub(crate) fn direct_children_named<'a>(node: &'a HtmlNode, name: &str) -> Vec<&'a HtmlNode> {
    match node {
        HtmlNode::Element { children, .. } => children
            .iter()
            .filter(|c| matches!(c, HtmlNode::Element { name: n, .. } if n == name))
            .collect(),
        HtmlNode::Text(_) => Vec::new(),
    }
}

pub(crate) fn attr_of<'a>(node: &'a HtmlNode, name: &str) -> Option<&'a str> {
    if let HtmlNode::Element { attrs, .. } = node {
        attrs.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    } else {
        None
    }
}

pub(crate) fn make_image_block(el: &HtmlNode) -> Block {
    Block {
        block_kind: BlockType::Image,
        image_path: Some(attr_of(el, "src").unwrap_or("").to_string()),
        // No `alt` at all means undescribed (None); `alt=""` is the author's way of saying the
        // picture is decorative (Some("")); and the text this program writes for an undescribed
        // picture is not a description.
        image_alt: attr_of(el, "alt").filter(|a| *a != UNDESCRIBED_ALT).map(str::to_string),
        // A plain `alt=""` is not enough: Markdown's `![](x)` has it too.
        image_purpose: attr_of(el, "data-purpose")
            .and_then(crate::picture_purpose::Purpose::from_key)
            .or_else(|| matches!(attr_of(el, "role"), Some("presentation" | "none")).then_some(crate::picture_purpose::Purpose::Decorative))
            .filter(|p| *p != crate::picture_purpose::Purpose::Informative)
            .map(|p| p.key().to_string()),
        ..Default::default()
    }
}

#[derive(Clone, Default)]
pub(crate) struct InlineFmt {
    bold: bool,
    italic: bool,
    underline: bool,
    strike: bool,
    sup: bool,
    sub: bool,
    /// A character style (`<span data-char-style="Speaker 1">`).
    char_style: Option<String>,
    /// A comment on the text (`<span data-comment="ID">`, from the editor).
    comment_id: Option<String>,
    /// A bookmark (`<span data-bookmark="NAME">`, from the editor).
    bookmark: Option<String>,
    /// A hyperlink (`<a href="...">`).
    link: Option<String>,
    /// Inside `<pre>` (or white-space: pre): source white space is kept as it is.
    pre: bool,
    /// Direct formatting from a `style` attribute: font, size (half-points), colours; and a `lang`.
    font_face: Option<String>,
    font_size: Option<i32>,
    colour: Option<String>,
    highlight: Option<String>,
    lang: Option<String>,
}

impl InlineFmt {
    fn with_tag(mut self, tag: &str, node: &HtmlNode) -> Self {
        if let Some(cs) = attr_of(node, "data-char-style").filter(|s| !s.is_empty()) {
            self.char_style = Some(cs.to_string());
        }
        if let Some(id) = attr_of(node, "data-comment").filter(|s| !s.is_empty()) {
            self.comment_id = Some(id.to_string());
        }
        if let Some(name) = attr_of(node, "data-bookmark").filter(|s| !s.is_empty()) {
            self.bookmark = Some(name.to_string());
        }
        if tag == "pre" || tag == "textarea" || attr_of(node, "style").is_some_and(|s| s.to_ascii_lowercase().replace(' ', "").contains("white-space:pre")) {
            self.pre = true;
        }
        if tag == "a" {
            if let Some(href) = attr_of(node, "href").map(str::trim).filter(|h| !h.is_empty() && !h.starts_with('#')) {
                self.link = Some(href.to_string());
            }
        }
        if let Some(style) = attr_of(node, "style") {
            if let Some(f) = style_value(style, "font-family") {
                let first = f.split(',').next().unwrap_or("").trim().trim_matches(['\'', '"']).trim();
                if !first.is_empty() {
                    self.font_face = Some(first.to_string());
                }
            }
            if let Some(sz) = style_value(style, "font-size").and_then(parse_length_twips) {
                // Twips are twentieths of a point; a run's size is in half-points.
                self.font_size = Some((sz as f64 / 10.0).round() as i32).filter(|v| *v > 0);
            }
            if let Some(c) = style_value(style, "color").and_then(parse_hex_colour) {
                self.colour = Some(format!("#{c}"));
            }
            if let Some(c) = style_value(style, "background-color").and_then(parse_hex_colour) {
                self.highlight = Some(format!("#{c}"));
            }
        }
        if tag == "span" || tag == "a" {
            if let Some(l) = lang_of(node) {
                self.lang = Some(l);
            }
        }
        match tag {
            "code" | "kbd" | "samp" | "tt" if !self.pre && self.font_face.is_none() => self.font_face = Some("Courier New".to_string()),
            "mark" if self.highlight.is_none() => self.highlight = Some("#FFFF00".to_string()),
            _ => {}
        }
        match tag {
            "b" | "strong" => self.bold = true,
            "i" | "em" => self.italic = true,
            "u" | "ins" => self.underline = true,
            "s" | "strike" | "del" => self.strike = true,
            "sup" => self.sup = true,
            "sub" => self.sub = true,
            _ => {}
        }
        self
    }

    fn run(&self, text: &str) -> Run {
        Run {
            text: text.to_string(),
            char_style: self.char_style.clone(),
            comment_id: self.comment_id.clone(),
            bookmark: self.bookmark.clone(),
            link: self.link.clone(),
            bold: self.bold,
            italic: self.italic,
            underline: self.underline,
            strikethrough: self.strike,
            superscript: self.sup,
            subscript: self.sub,
            font_face: self.font_face.clone(),
            font_size: self.font_size,
            colour: self.colour.clone(),
            highlight: self.highlight.clone(),
            lang: self.lang.clone(),
            ..Default::default()
        }
    }
}

/// A paragraph's inline content, in document order: formatted text runs and
/// the images between them.
enum InlinePiece {
    Text(Run),
    Image(Block),
}

fn collect_inline(el: &HtmlNode, fmt: InlineFmt, out: &mut Vec<InlinePiece>) {
    let HtmlNode::Element { children, .. } = el else { return };
    for node in children {
        match node {
            HtmlNode::Text(t) => {
                // Source white space is one space, as in a browser: a book's XHTML is hard-wrapped
                // ("that\ngoes"), and keeping the line break glued the two words together.
                let mut text = if fmt.pre { t.clone() } else { collapse_white_space(t) };
                if !fmt.pre && text.starts_with(' ') && !space_allowed_after(out) {
                    text.remove(0);
                }
                if !text.is_empty() {
                    out.push(InlinePiece::Text(fmt.run(&text)));
                }
            }
            HtmlNode::Element { name, .. } => {
                let tag = name.to_lowercase();
                match tag.as_str() {
                    // A hard line break inside a paragraph; dropping it used to
                    // glue the words on either side together.
                    "br" => out.push(InlinePiece::Text(fmt.run("\n"))),
                    "img" => out.push(InlinePiece::Image(make_image_block(node))),
                    "math" => out.push(InlinePiece::Text(math_run(node, &fmt))),
                    // A reference to a note (DTBook's <noteref>, rewritten by `daisy`): the marker text is
                    // the run, pointing at the note with this id.
                    _ if attr_of(node, "data-noteref").is_some_and(|m| !m.is_empty()) => {
                        let mut r = fmt.run(&element_value(node));
                        r.note_ref = attr_of(node, "data-noteref").map(str::to_string);
                        out.push(InlinePiece::Text(r));
                    }
                    // The editor saves an equation as <span data-math="MATHML">.
                    // Pieces of one equation next to each other are one run.
                    _ if attr_of(node, "data-math").is_some_and(|m| !m.is_empty()) => {
                        let mathml = attr_of(node, "data-math").unwrap_or_default().to_string();
                        let text = element_value(node);
                        if let Some(InlinePiece::Text(last)) = out.last_mut() {
                            if last.math.as_deref() == Some(mathml.as_str()) {
                                last.text.push_str(&text);
                                continue;
                            }
                        }
                        let mut r = fmt.run(&text);
                        r.math = Some(mathml);
                        out.push(InlinePiece::Text(r));
                    }
                    _ => collect_inline(node, fmt.clone().with_tag(&tag, node), out),
                }
            }
        }
    }
}

/// Runs of source white space (spaces, tabs, line breaks) become one space.
fn collapse_white_space(t: &str) -> String {
    let mut out = String::with_capacity(t.len());
    let mut in_space = false;
    for c in t.chars() {
        if matches!(c, ' ' | '\t' | '\n' | '\r' | '\u{c}') {
            if !in_space {
                out.push(' ');
            }
            in_space = true;
        } else {
            out.push(c);
            in_space = false;
        }
    }
    out
}

/// Whether a space may follow what has been collected: not at the start of a paragraph, after a space, or
/// after a line break (a browser drops it there).
fn space_allowed_after(out: &[InlinePiece]) -> bool {
    match out.last() {
        None => false,
        Some(InlinePiece::Image(_)) => true,
        Some(InlinePiece::Text(r)) => !(r.text.is_empty() || r.text.ends_with(' ') || r.text.ends_with('\n')),
    }
}

/// A space at the very end of a paragraph is dropped, as a browser does.
fn trim_end_space(pieces: &mut Vec<InlinePiece>) {
    while let Some(InlinePiece::Text(r)) = pieces.last_mut() {
        if r.math.is_none() {
            while r.text.ends_with(' ') {
                r.text.pop();
            }
        }
        if r.text.is_empty() && r.math.is_none() {
            pieces.pop();
        } else {
            break;
        }
    }
}

/// Text runs of `el` (images skipped), starting from `fmt`.
pub(crate) fn inline_runs(el: &HtmlNode, fmt: InlineFmt) -> Vec<Run> {
    let mut pieces = Vec::new();
    collect_inline(el, fmt, &mut pieces);
    trim_end_space(&mut pieces);
    pieces
        .into_iter()
        .filter_map(|p| match p {
            InlinePiece::Text(r) => Some(r),
            InlinePiece::Image(_) => None,
        })
        .collect()
}

/// An HTML `<math>` element as an equation run: its MathML, and the
/// readable one-line form as its text.
fn math_run(el: &HtmlNode, fmt: &InlineFmt) -> Run {
    let mut mathml = String::new();
    write_markup(el, &mut mathml, true);
    let text = crate::math::mathml_to_linear(&mathml)
        .filter(|t| !t.trim().is_empty())
        .unwrap_or_else(|| element_value(el).split_whitespace().collect::<Vec<_>>().join(" "));
    let mut r = fmt.run(&text);
    r.math = Some(mathml);
    r
}

/// `node` written back as markup (the root `<math>` given the MathML
/// namespace).
fn write_markup(node: &HtmlNode, out: &mut String, root: bool) {
    match node {
        HtmlNode::Text(t) => out.push_str(&esc(t)),
        HtmlNode::Element { name, attrs, children } => {
            out.push('<');
            out.push_str(name);
            if root && name == "math" {
                out.push_str(" xmlns=\"http://www.w3.org/1998/Math/MathML\"");
            }
            for (k, v) in attrs {
                let k = k.rsplit(':').next().unwrap_or(k);
                out.push_str(&format!(" {k}=\"{}\"", esc_attr(v)));
            }
            if children.is_empty() {
                out.push_str("/>");
                return;
            }
            out.push('>');
            for c in children {
                write_markup(c, out, false);
            }
            out.push_str(&format!("</{name}>"));
        }
    }
}

/// `style="text-align:..."` -> the DOM alignment name ("" = left/default).
fn alignment_of(el: &HtmlNode) -> String {
    let Some(style) = attr_of(el, "style") else { return String::new() };
    for decl in style.split(';') {
        if let Some((k, v)) = decl.split_once(':') {
            if k.trim().eq_ignore_ascii_case("text-align") {
                let v = v.trim().to_ascii_lowercase();
                if matches!(v.as_str(), "center" | "right" | "justify") {
                    return v;
                }
            }
        }
    }
    String::new()
}

/// A block with the indentation, spacing and line spacing its element's `style` says.
pub(crate) fn with_block_fmt(mut b: Block, el: &HtmlNode) -> Block {
    let Some(style) = attr_of(el, "style") else { return b };
    let twips = |p: &str| style_value(style, p).and_then(parse_length_twips);
    b.indent_left = twips("margin-left").unwrap_or(0);
    b.indent_right = twips("margin-right").unwrap_or(0);
    // (a hanging indent is a negative one)
    b.indent_first = style_value(style, "text-indent")
        .and_then(|v| match v.trim().strip_prefix('-') {
            Some(hanging) => parse_length_twips(hanging).map(|t| -t),
            None => parse_length_twips(v),
        })
        .unwrap_or(0);
    b.space_before = twips("margin-top").unwrap_or(0);
    b.space_after = twips("margin-bottom").unwrap_or(0);
    if let Some(lh) = style_value(style, "line-height").and_then(|v| v.trim().parse::<f64>().ok()).filter(|v| *v > 0.0 && *v < 20.0) {
        b.line_spacing = (lh * 240.0).round() as i32;
    }
    if b.alignment.is_empty() {
        b.alignment = alignment_of(el);
    }
    b
}

/// Paragraph language from a `lang` attribute.
fn lang_of(el: &HtmlNode) -> Option<String> {
    attr_of(el, "lang")
        .or_else(|| attr_of(el, "xml:lang"))
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(str::to_string)
}

/// Paragraph direction from a `dir` attribute (`rtl`/`ltr`).
fn dir_of(el: &HtmlNode) -> Option<String> {
    attr_of(el, "dir").map(|d| d.trim().to_ascii_lowercase()).filter(|d| d == "rtl" || d == "ltr")
}

/// Named paragraph style from `data-style` (written by the editor's save
/// export), else `default`.
fn style_of(el: &HtmlNode, default: &str) -> String {
    attr_of(el, "data-style").filter(|s| !s.is_empty()).unwrap_or(default).to_string()
}

fn parse_children(parent: &HtmlNode, blocks: &mut Vec<Block>) {
    let HtmlNode::Element { children, .. } = parent else { return };
    // Text straight inside a container (`<div>Some <b>text</b></div>`, a
    // `<dd>`, a `<footer>`) is a paragraph of its own; it used to be dropped,
    // with only the container's block elements kept.
    let mut loose: Vec<HtmlNode> = Vec::new();
    let flush = |loose: &mut Vec<HtmlNode>, blocks: &mut Vec<Block>| {
        if loose.iter().any(|n| !element_value(n).trim().is_empty()) {
            let p = HtmlNode::Element { name: "p".to_string(), attrs: Vec::new(), children: std::mem::take(loose) };
            parse_element(&p, blocks);
        }
        loose.clear();
    };
    for node in children {
        let is_block = match node {
            HtmlNode::Text(_) => false,
            HtmlNode::Element { name, .. } => {
                let tag = name.to_lowercase();
                // An equation inside text stays in its line.
                !(is_inline_tag(&tag) || (tag == "math" && loose.iter().any(|n| !element_value(n).trim().is_empty())))
            }
        };
        if is_block {
            flush(&mut loose, blocks);
            parse_element(node, blocks);
        } else {
            loose.push(node.clone());
        }
    }
    flush(&mut loose, blocks);
}

/// Elements that are part of a line of text rather than blocks of their own.
fn is_inline_tag(tag: &str) -> bool {
    matches!(
        tag,
        "a" | "abbr" | "b" | "bdi" | "bdo" | "br" | "cite" | "code" | "data" | "dfn" | "em" | "i" | "kbd" | "mark" | "q" | "s" | "samp"
            | "small" | "span" | "strike" | "strong" | "sub" | "sup" | "time" | "u" | "var" | "del" | "ins" | "font" | "tt" | "wbr"
    )
}

pub(crate) fn parse_element(el: &HtmlNode, blocks: &mut Vec<Block>) {
    let HtmlNode::Element { name, .. } = el else { return };
    let tag = name.to_lowercase();
    match tag.as_str() {
        "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
            let level: i32 = tag[1..].parse().unwrap_or(1);
            let mut runs = inline_runs(el, InlineFmt::default());
            if runs.is_empty() {
                runs.push(Run::default());
            }
            blocks.push(with_block_fmt(Block {
                block_kind: BlockType::Heading,
                level,
                style: format!("Heading {level}"),
                alignment: alignment_of(el),
                lang: lang_of(el),
                direction: dir_of(el),
                runs,
                ..Default::default()
            }, el));
        }
        "p" => {
            let mut pieces = Vec::new();
            collect_inline(el, InlineFmt::default(), &mut pieces);
            trim_end_space(&mut pieces);
            let has_image = pieces.iter().any(|p| matches!(p, InlinePiece::Image(_)));
            let (alignment, style, lang, direction) = (alignment_of(el), style_of(el, "Normal"), lang_of(el), dir_of(el));
            let mut runs: Vec<Run> = Vec::new();
            let flush = |runs: &mut Vec<Run>, blocks: &mut Vec<Block>| {
                // Next to an image, whitespace-only text is just markup
                // indentation, not a paragraph of its own.
                let keep = if has_image { runs.iter().any(|r| !r.text.trim().is_empty()) } else { !runs.is_empty() };
                if keep {
                    // The editor saves quotes and code as styled paragraphs.
                    let block_kind = match style.as_str() {
                        "Quote" => BlockType::Quote,
                        "Code" => BlockType::Code,
                        _ => BlockType::Paragraph,
                    };
                    blocks.push(with_block_fmt(Block {
                        block_kind,
                        style: style.clone(),
                        alignment: alignment.clone(),
                        lang: lang.clone(),
                        direction: direction.clone(),
                        runs: std::mem::take(runs),
                        ..Default::default()
                    }, el));
                }
                runs.clear();
            };
            for piece in pieces {
                match piece {
                    InlinePiece::Text(r) => runs.push(r),
                    InlinePiece::Image(img) => {
                        flush(&mut runs, blocks);
                        blocks.push(img);
                    }
                }
            }
            flush(&mut runs, blocks);
        }
        "img" => blocks.push(make_image_block(el)),
        // An equation on its own between paragraphs.
        "math" => blocks.push(Block {
            block_kind: BlockType::Paragraph,
            style: "Normal".to_string(),
            alignment: "center".to_string(),
            runs: vec![math_run(el, &InlineFmt::default())],
            ..Default::default()
        }),
        "figcaption" => {
            let runs = inline_runs(el, InlineFmt::default());
            if !runs.is_empty() {
                blocks.push(Block { block_kind: BlockType::Paragraph, style: "Normal".to_string(), runs, ..Default::default() });
            }
        }
        "blockquote" => blocks.push(with_block_fmt(Block {
            block_kind: BlockType::Quote,
            style: "Quote".to_string(),
            alignment: alignment_of(el),
            lang: lang_of(el),
            runs: inline_runs(el, InlineFmt::default()),
            ..Default::default()
        }, el)),
        "pre" | "code" => {
            // The newline before `</code>` ends the last line; it is not a line of its own.
            let mut text = element_value(el);
            if text.ends_with('\n') {
                text.pop();
                if text.ends_with('\r') {
                    text.pop();
                }
            }
            blocks.push(Block { block_kind: BlockType::Code, style: "Code".to_string(), runs: vec![Run { text, ..Default::default() }], ..Default::default() })
        }
        "ul" | "ol" => list_items(el, &tag, 1, blocks),
        "table" => {
            let (rows, props) = table_rows(el);
            if !rows.is_empty() {
                let table_header_rows = table_header_rows(el).min(rows.len() as i32);
                let table_cells = props.iter().flatten().any(|p| !p.is_plain()).then_some(props);
                let table_title = direct_children_named(el, "caption").first().map(|c| element_value(c).trim().to_string()).filter(|t| !t.is_empty());
                let table_description = attr_of(el, "title").or_else(|| attr_of(el, "summary")).map(|d| d.trim().to_string()).filter(|d| !d.is_empty());
                let table_first_column_header = first_column_is_header(el, table_header_rows as usize);
                let (table_col_widths, table_align, table_no_borders) = table_look(el);
                blocks.push(Block {
                    block_kind: BlockType::Table,
                    table_rows: Some(rows),
                    table_header_rows,
                    table_cells,
                    table_title,
                    table_description,
                    table_first_column_header,
                    table_col_widths,
                    table_align,
                    table_no_borders,
                    ..Default::default()
                });
            }
        }
        "br" => {}
        // A page break (what this program writes between pages); any other rule is just a rule.
        "hr" if class_has(el, "smx-page") => blocks.push(Block { block_kind: BlockType::Break, break_type: "page".to_string(), ..Default::default() }),
        "head" | "title" | "meta" | "link" | "style" | "script" | "noscript" | "nav" => {}
        _ => parse_children(el, blocks),
    }
}

/// A `<ul>`/`<ol>`'s numbering style (from `type`) and start number (from `start`, on its first item only).
fn html_list_numbering(list: &HtmlNode, tag: &str, first: bool) -> (String, i32) {
    if tag != "ol" {
        return ("bullet".to_string(), 1);
    }
    let style = match attr_of(list, "type").map(str::trim) {
        Some("a") => "lcletter",
        Some("A") => "ucletter",
        Some("i") => "lcroman",
        Some("I") => "ucroman",
        _ => "arabic",
    };
    let start = if first { attr_of(list, "start").and_then(|v| v.trim().parse::<i32>().ok()).unwrap_or(1) } else { 1 };
    (style.to_string(), start)
}

/// The items of a `<ul>`/`<ol>` at nesting `level` (1 at the top), then those of the lists inside each item
/// one level deeper: an item's own text is what is not in a list inside it.
fn list_items(list: &HtmlNode, tag: &str, level: i32, blocks: &mut Vec<Block>) {
    let mut first = true;
    for li in direct_children_named(list, "li") {
        let own = match li {
            HtmlNode::Element { name, attrs, children } => HtmlNode::Element {
                name: name.clone(),
                attrs: attrs.clone(),
                children: children.iter().filter(|c| !matches!(c, HtmlNode::Element { name, .. } if name == "ul" || name == "ol")).cloned().collect(),
            },
            other => other.clone(),
        };
        let (list_style, list_start) = html_list_numbering(list, tag, first);
        first = false;
        blocks.push(with_block_fmt(Block {
            block_kind: BlockType::List,
            is_ordered: tag == "ol",
            list_style,
            list_start,
            level,
            style: style_of(li, "Normal"),
            alignment: alignment_of(li),
            lang: lang_of(li),
            direction: dir_of(li),
            runs: inline_runs(&own, InlineFmt::default()),
            ..Default::default()
        }, li));
        if let HtmlNode::Element { children, .. } = li {
            for inner in children {
                if let HtmlNode::Element { name, .. } = inner {
                    if name == "ul" || name == "ol" {
                        list_items(inner, name, level + 1, blocks);
                    }
                }
            }
        }
    }
}

/// Rows of a `<table>`: its own `<tr>`s, directly or inside `<thead>`/
/// `<tbody>`/`<tfoot>` (not rows of nested tables), each a list of cells.
/// Tables used to fall through to `parse_children`, and since cell text is
/// usually not wrapped in `<p>`, whole tables silently vanished from HTML,
/// Markdown and EPUB imports.
/// How many of a `<table>`'s first rows are header rows: those in its
/// `<thead>`, else a first row made only of `<th>` cells.
/// Whether every body row starts with a `<th>`: the first column is the rows' headers.
fn first_column_is_header(table: &HtmlNode, header_rows: usize) -> bool {
    let mut trs = direct_children_named(table, "tr");
    for section in ["thead", "tbody", "tfoot"] {
        for part in direct_children_named(table, section) {
            trs.extend(direct_children_named(part, "tr"));
        }
    }
    let body: Vec<&&HtmlNode> = trs.iter().skip(header_rows).collect();
    !body.is_empty()
        && body.iter().all(|tr| {
            let HtmlNode::Element { children, .. } = tr else { return false };
            children
                .iter()
                .find(|c| matches!(c, HtmlNode::Element { name, .. } if name.eq_ignore_ascii_case("td") || name.eq_ignore_ascii_case("th")))
                .is_some_and(|c| matches!(c, HtmlNode::Element { name, .. } if name.eq_ignore_ascii_case("th")))
        })
}

fn table_header_rows(table: &HtmlNode) -> i32 {
    let in_head: usize = direct_children_named(table, "thead").into_iter().map(|h| direct_children_named(h, "tr").len()).sum();
    if in_head > 0 {
        return in_head as i32;
    }
    let mut trs = direct_children_named(table, "tr");
    for section in ["tbody"] {
        for part in direct_children_named(table, section) {
            trs.extend(direct_children_named(part, "tr"));
        }
    }
    let first_is_header = trs.first().is_some_and(|tr| {
        let HtmlNode::Element { children, .. } = tr else { return false };
        let cells: Vec<&HtmlNode> = children.iter().filter(|c| matches!(c, HtmlNode::Element { name, .. } if name.eq_ignore_ascii_case("td") || name.eq_ignore_ascii_case("th"))).collect();
        !cells.is_empty() && cells.iter().all(|c| matches!(c, HtmlNode::Element { name, .. } if name.eq_ignore_ascii_case("th")))
    });
    i32::from(first_is_header)
}

fn table_rows(table: &HtmlNode) -> (Vec<Vec<Vec<Block>>>, Vec<Vec<CellProps>>) {
    let mut trs = direct_children_named(table, "tr");
    for section in ["thead", "tbody", "tfoot"] {
        for part in direct_children_named(table, section) {
            trs.extend(direct_children_named(part, "tr"));
        }
    }
    let span = |cell: &HtmlNode, name: &str| attr_of(cell, name).and_then(|v| v.trim().parse::<i32>().ok()).unwrap_or(1).clamp(1, 1000);
    let mut rows: Vec<Vec<Vec<Block>>> = Vec::new();
    let mut props: Vec<Vec<CellProps>> = Vec::new();
    for tr in trs {
        let HtmlNode::Element { children, .. } = tr else { continue };
        let cells: Vec<&HtmlNode> = children
            .iter()
            .filter(|c| matches!(c, HtmlNode::Element { name, .. } if name.eq_ignore_ascii_case("td") || name.eq_ignore_ascii_case("th")))
            .collect();
        props.push(
            cells
                .iter()
                .map(|c| {
                    let valign = attr_of(c, "valign").map(|v| v.trim().to_ascii_lowercase()).filter(|v| v == "middle" || v == "bottom").unwrap_or_default();
                    let shade = attr_of(c, "style")
                        .and_then(|s| style_value(s, "background-color").or_else(|| style_value(s, "background")))
                        .or_else(|| attr_of(c, "bgcolor"))
                        .and_then(parse_hex_colour)
                        .unwrap_or_default();
                    CellProps { col_span: span(c, "colspan"), row_span: span(c, "rowspan"), valign, shade }
                })
                .collect(),
        );
        rows.push(cells.into_iter().map(table_cell_blocks).collect());
    }
    // A row with no cells is dropped - unless a cell above runs down into it.
    if !props.iter().flatten().any(|p| p.row_span > 1) {
        let keep: Vec<bool> = rows.iter().map(|r| !r.is_empty()).collect();
        let mut i = 0;
        rows.retain(|_| (keep[i], i += 1).0);
        i = 0;
        props.retain(|_| (keep[i], i += 1).0);
    }
    (rows, props)
}

/// A cell's content: its block-level children if it has any (paragraphs,
/// lists, images, nested tables), otherwise its inline text as one
/// paragraph. Header cells (`<th>`) are bold.
fn table_cell_blocks(cell: &HtmlNode) -> Vec<Block> {
    const BLOCK_TAGS: &[&str] = &["p", "div", "ul", "ol", "table", "img", "pre", "blockquote", "h1", "h2", "h3", "h4", "h5", "h6"];
    let HtmlNode::Element { name, children, .. } = cell else { return Vec::new() };
    let has_block_child = children
        .iter()
        .any(|c| matches!(c, HtmlNode::Element { name, .. } if BLOCK_TAGS.iter().any(|t| name.eq_ignore_ascii_case(t))));
    let mut blocks = Vec::new();
    if has_block_child {
        parse_children(cell, &mut blocks);
    } else {
        let runs = inline_runs(cell, InlineFmt { bold: name.eq_ignore_ascii_case("th"), ..Default::default() });
        blocks.push(Block { block_kind: BlockType::Paragraph, style: "Normal".to_string(), runs, ..Default::default() });
    }
    blocks
}

// ---------------------------------------------------------------------------
// Regex-based fallback - used when strict XML parsing fails entirely (very
// common for real-world HTML: unclosed `<br>`/`<img>`, unescaped `&`, etc.)
// ---------------------------------------------------------------------------

/// Real, deliberate scope reduction vs. `HttpUtility.HtmlDecode`'s full
/// 253-entry HTML4 named-entity table: covers the ~60 most common named
/// entities plus the 5 XML built-ins and numeric (`&#NNN;`/`&#xHHH;`)
/// entities. An unrecognized named entity is left as-is (not silently
/// dropped/mangled) - flagged here rather than pretending full parity with
/// the C# original.
fn decode_named_entity(name: &str) -> Option<char> {
    Some(match name {
        "nbsp" => '\u{00A0}',
        "copy" => '\u{00A9}',
        "reg" => '\u{00AE}',
        "trade" => '\u{2122}',
        "mdash" => '\u{2014}',
        "ndash" => '\u{2013}',
        "hellip" => '\u{2026}',
        "lsquo" => '\u{2018}',
        "rsquo" => '\u{2019}',
        "ldquo" => '\u{201C}',
        "rdquo" => '\u{201D}',
        "times" => '\u{00D7}',
        "divide" => '\u{00F7}',
        "plusmn" => '\u{00B1}',
        "deg" => '\u{00B0}',
        "euro" => '\u{20AC}',
        "pound" => '\u{00A3}',
        "yen" => '\u{00A5}',
        "cent" => '\u{00A2}',
        "sect" => '\u{00A7}',
        "para" => '\u{00B6}',
        "middot" => '\u{00B7}',
        "laquo" => '\u{00AB}',
        "raquo" => '\u{00BB}',
        // Menu paths ("File › Save"), arrows, spaces and maths signs (the
        // help uses › throughout; it was left out and the sign vanished).
        "lsaquo" => '\u{2039}',
        "rsaquo" => '\u{203A}',
        "larr" => '\u{2190}',
        "uarr" => '\u{2191}',
        "rarr" => '\u{2192}',
        "darr" => '\u{2193}',
        "harr" => '\u{2194}',
        "rArr" => '\u{21D2}',
        "ensp" => '\u{2002}',
        "emsp" => '\u{2003}',
        "thinsp" => '\u{2009}',
        "minus" => '\u{2212}',
        "le" => '\u{2264}',
        "ge" => '\u{2265}',
        "ne" => '\u{2260}',
        "asymp" => '\u{2248}',
        "infin" => '\u{221E}',
        "check" => '\u{2713}',
        "iexcl" => '\u{00A1}',
        "iquest" => '\u{00BF}',
        "bull" => '\u{2022}',
        "dagger" => '\u{2020}',
        "Dagger" => '\u{2021}',
        "frac12" => '\u{00BD}',
        "frac14" => '\u{00BC}',
        "frac34" => '\u{00BE}',
        "aacute" => '\u{00E1}',
        "eacute" => '\u{00E9}',
        "iacute" => '\u{00ED}',
        "oacute" => '\u{00F3}',
        "uacute" => '\u{00FA}',
        "ntilde" => '\u{00F1}',
        "uuml" => '\u{00FC}',
        "ouml" => '\u{00F6}',
        "auml" => '\u{00E4}',
        "szlig" => '\u{00DF}',
        "agrave" => '\u{00E0}',
        "egrave" => '\u{00E8}',
        "ograve" => '\u{00F2}',
        "ugrave" => '\u{00F9}',
        "ecirc" => '\u{00EA}',
        "ocirc" => '\u{00F4}',
        "acirc" => '\u{00E2}',
        "ccedil" => '\u{00E7}',
        _ => return None,
    })
}

fn decode_entities(s: &str) -> String {
    static RE_RE_CACHE: std::sync::LazyLock<Regex> = std::sync::LazyLock::new(|| Regex::new(r"&(#x?[0-9A-Fa-f]+|[A-Za-z][A-Za-z0-9]*);").expect("valid regex"));
    let re: &Regex = &RE_RE_CACHE;
    re.replace_all(s, |caps: &Captures| {
        let body = &caps[1];
        if let Some(hex) = body.strip_prefix('#').and_then(|b| b.strip_prefix(['x', 'X'])) {
            if let Ok(cp) = u32::from_str_radix(hex, 16) {
                if let Some(c) = char::from_u32(cp) {
                    return c.to_string();
                }
            }
            return caps[0].to_string();
        }
        if let Some(dec) = body.strip_prefix('#') {
            if let Ok(cp) = dec.parse::<u32>() {
                if let Some(c) = char::from_u32(cp) {
                    return c.to_string();
                }
            }
            return caps[0].to_string();
        }
        match body {
            "amp" => "&".to_string(),
            "lt" => "<".to_string(),
            "gt" => ">".to_string(),
            "quot" => "\"".to_string(),
            "apos" => "'".to_string(),
            _ => decode_named_entity(body).map(|c| c.to_string()).unwrap_or_else(|| caps[0].to_string()),
        }
    })
    .into_owned()
}

/// Direct port of `ExtractBlocksByRegex` - the sentinel-based heading
/// extraction (`\x01level\x02text\x03`) preserves heading level through the
/// tag-stripping pass exactly as the C# version does.
fn extract_blocks_by_regex(html: &str) -> Vec<Block> {
    static SCRIPT_STYLE_HEAD_RE_RE_CACHE: std::sync::LazyLock<Regex> = std::sync::LazyLock::new(|| Regex::new(r"(?is)<(?:script|style|head)\b[^>]*>[\s\S]*?</(?:script|style|head)>").expect("valid regex"));
    let script_style_head_re: &Regex = &SCRIPT_STYLE_HEAD_RE_RE_CACHE;
    let mut html = script_style_head_re.replace_all(html, "").into_owned();

    static ANY_TAG_RE_RE_CACHE: std::sync::LazyLock<Regex> = std::sync::LazyLock::new(|| Regex::new(r"<[^>]+>").expect("valid regex"));
    let any_tag_re: &Regex = &ANY_TAG_RE_RE_CACHE;
    // Rust's `regex` crate deliberately has no backreference support (it
    // guarantees linear-time matching, unlike .NET's `Regex` which the C#
    // original's single `<(h[1-6])\b[^>]*>([\s\S]*?)</\1>` pattern relies
    // on) - real finding, not assumed, caught by `Regex::new` returning a
    // genuine parse error at runtime the first time this path actually ran.
    // Six separate per-level patterns (no backreference needed since each
    // is hardcoded to its own level) produce the identical result.
    for level in 1..=6u8 {
        static HEADINGS: std::sync::LazyLock<Vec<Regex>> = std::sync::LazyLock::new(|| {
            (1..=6).map(|l| Regex::new(&format!(r"(?is)<h{l}\b[^>]*>([\s\S]*?)</h{l}>")).expect("valid regex")).collect()
        });
        html = HEADINGS[usize::from(level - 1)]
            .replace_all(&html, |caps: &Captures| {
                let inner = any_tag_re.replace_all(&caps[1], "");
                let decoded = decode_entities(&inner);
                format!("\u{1}{level}\u{2}{}\u{3}\n", decoded.trim())
            })
            .into_owned();
    }

    static BLOCK_END_RE_RE_CACHE: std::sync::LazyLock<Regex> = std::sync::LazyLock::new(|| Regex::new(r"(?is)</(?:p|div|li|td|th|dt|dd|blockquote|pre|tr)\b[^>]*>|<br\s*/?>").expect("valid regex"));
    let block_end_re: &Regex = &BLOCK_END_RE_RE_CACHE;
    html = block_end_re.replace_all(&html, "\n").into_owned();

    html = any_tag_re.replace_all(&html, " ").into_owned();
    html = decode_entities(&html);

    static WHITESPACE_RE_RE_CACHE: std::sync::LazyLock<Regex> = std::sync::LazyLock::new(|| Regex::new(r"\s+").expect("valid regex"));
    let whitespace_re: &Regex = &WHITESPACE_RE_RE_CACHE;
    let mut blocks = Vec::new();
    for line in html.split('\n') {
        let text = whitespace_re.replace_all(line, " ").trim().to_string();
        if text.is_empty() {
            continue;
        }

        let chars: Vec<char> = text.chars().collect();
        if chars.len() >= 4 && chars[0] == '\u{1}' && chars[2] == '\u{2}' {
            let level = ((chars[1] as u32).saturating_sub('0' as u32) as i32).clamp(1, 6);
            let htext: String = chars[3..].iter().collect::<String>();
            let htext = htext.trim_end_matches('\u{3}').trim().to_string();
            if !htext.is_empty() {
                blocks.push(Block {
                    block_kind: BlockType::Heading,
                    level,
                    style: format!("Heading {level}"),
                    runs: vec![Run { text: htext, ..Default::default() }],
                    ..Default::default()
                });
            }
        } else {
            blocks.push(Block {
                block_kind: BlockType::Paragraph,
                style: "Normal".to_string(),
                runs: vec![Run { text, ..Default::default() }],
                ..Default::default()
            });
        }
    }
    blocks
}

/// Direct port of `NormalizeHtml`: strips DOCTYPE/XML declarations/IE
/// conditional comments, converts HTML named entities to numeric XML
/// entities (XML only predefines 5), and self-closes void elements so
/// strict XML parsing has a chance of succeeding on ordinary HTML4/5.
fn normalize_html(html: &str) -> String {
    let mut s = html.to_string();

    if let Some(idx) = find_ci(&s, "<!DOCTYPE") {
        if let Some(end) = s[idx..].find('>') {
            s.replace_range(idx..idx + end + 1, "");
        }
    }

    static XML_DECL_RE_RE_CACHE: std::sync::LazyLock<Regex> = std::sync::LazyLock::new(|| Regex::new(r"(?is)<\?xml[^?]*\?>").expect("valid regex"));
    let xml_decl_re: &Regex = &XML_DECL_RE_RE_CACHE;
    s = xml_decl_re.replace_all(&s, "").into_owned();

    static IE_RE_RE_CACHE: std::sync::LazyLock<Regex> = std::sync::LazyLock::new(|| Regex::new(r"(?is)<!--\[if[^\]]*\]>[\s\S]*?<!\[endif\]-->").expect("valid regex"));
    let ie_re: &Regex = &IE_RE_RE_CACHE;
    s = ie_re.replace_all(&s, "").into_owned();

    static NAMED_RE_RE_CACHE: std::sync::LazyLock<Regex> = std::sync::LazyLock::new(|| Regex::new(r"&([A-Za-z][A-Za-z0-9]*);").expect("valid regex"));
    let named_re: &Regex = &NAMED_RE_RE_CACHE;
    s = named_re
        .replace_all(&s, |caps: &Captures| {
            let name = &caps[1];
            if matches!(name, "amp" | "lt" | "gt" | "quot" | "apos") {
                caps[0].to_string()
            } else if let Some(ch) = decode_named_entity(name) {
                format!("&#x{:04X};", ch as u32)
            } else {
                caps[0].to_string()
            }
        })
        .into_owned();

    static VOID_RE_RE_CACHE: std::sync::LazyLock<Regex> = std::sync::LazyLock::new(|| Regex::new(r"(?is)<(area|base|basefont|br|col|frame|hr|img|input|isindex|link|meta|param|embed|source|track|wbr)(\b[^>]*)>").expect("valid regex"));
    let void_re: &Regex = &VOID_RE_RE_CACHE;
    s = void_re
        .replace_all(&s, |caps: &Captures| {
            let attrs = &caps[2];
            if attrs.trim_end().ends_with('/') {
                caps[0].to_string()
            } else {
                format!("<{}{}/>", &caps[1], attrs)
            }
        })
        .into_owned();

    s
}

fn find_ci(haystack: &str, needle: &str) -> Option<usize> {
    let haystack_lower = haystack.to_lowercase();
    let needle_lower = needle.to_lowercase();
    haystack_lower.find(&needle_lower)
}

/// The blocks as pages: a page break starts the next page.
fn split_pages(blocks: Vec<Block>) -> Vec<Page> {
    let mut pages = vec![Vec::new()];
    for b in blocks {
        if b.block_kind == BlockType::Break && b.break_type == "page" {
            pages.push(Vec::new());
        } else if let Some(last) = pages.last_mut() {
            last.push(b);
        }
    }
    pages.into_iter().enumerate().map(|(i, blocks)| Page { number: i as i32 + 1, blocks, ..Default::default() }).collect()
}

/// The text of the page's `<title>`.
fn page_title(html: &str) -> Option<String> {
    static RE: std::sync::LazyLock<Regex> = std::sync::LazyLock::new(|| Regex::new(r"(?is)<title[^>]*>(.*?)</title>").expect("valid regex"));
    RE.captures(html).map(|c| decode_entities(c[1].trim()))
}

/// The `content` of `<meta name="NAME" content="...">`.
fn page_meta(html: &str, name: &str) -> Option<String> {
    static RE: std::sync::LazyLock<Regex> = std::sync::LazyLock::new(|| Regex::new(r#"(?is)<meta\s+[^>]*>"#).expect("valid regex"));
    // `name="..."` and `content="..."`, compiled once.
    static ATTRS: std::sync::LazyLock<[Regex; 2]> = std::sync::LazyLock::new(|| {
        ["name", "content"].map(|n| Regex::new(&format!(r#"(?is)\b{n}\s*=\s*(?:"([^"]*)"|'([^']*)')"#)).expect("valid regex"))
    });
    RE.find_iter(html).find_map(|m| {
        let tag = m.as_str();
        let attr = |n: &str| -> Option<String> {
            let re = &ATTRS[usize::from(n == "content")];
            re.captures(tag).map(|c| decode_entities(c.get(1).or(c.get(2)).map_or("", |m| m.as_str())))
        };
        (attr("name")?.eq_ignore_ascii_case(name)).then(|| attr("content")).flatten().map(|v| v.trim().to_string())
    })
}

/// Direct port of `HtmlImporter.ImportHtml`.
pub fn import_html(html: &str, title: &str) -> Document {
    let cleaned = normalize_html(html);

    let mut comments = Vec::new();
    let mut notes = Vec::new();
    let blocks = match try_parse(&cleaned) {
        Some(mut root) => {
            if page_meta(&cleaned, crate::stylesheet::CLASSES_META).is_some() {
                crate::stylesheet::apply_classes(&mut root);
            }
            notes = take_notes(&mut root);
            // The comments list (from ScanMaster's own pages) is the
            // document's comments, not text.
            comments = take_comments(&mut root);
            let body = find_named_inclusive(&root, "body").unwrap_or(&root);
            let mut blocks = Vec::new();
            parse_children(body, &mut blocks);
            blocks
        }
        None => extract_blocks_by_regex(&cleaned),
    };

    // The page's language (<html lang="fr">), else ScanMaster's default.
    let mut metadata = DocumentMetadata { title: title.to_string(), ..Default::default() };
    if let Some(lang) = page_language(html) {
        metadata.lang = lang;
    }
    if let Some(t) = page_title(&cleaned).filter(|t| !t.is_empty()) {
        metadata.title = t;
    }
    metadata.author = page_meta(&cleaned, "author").unwrap_or_default();
    metadata.subject = page_meta(&cleaned, "subject").unwrap_or_default();
    metadata.keywords = page_meta(&cleaned, "keywords").unwrap_or_default();
    metadata.description = page_meta(&cleaned, "description").unwrap_or_default();
    let mut doc = Document { metadata, pages: split_pages(blocks), comments, notes, ..Default::default() };
    if let Some(json) = page_meta(&cleaned, crate::extras::HEADER_FOOTER) {
        crate::extras::apply_header_footer_json(&mut doc, &json);
    }
    doc
}

// ── Comments and bookmarks in web pages (and EPUB chapters) ──
//
// Commented text is `<span class="comment" data-comment="ID">` (its
// comment as a tooltip), followed after its last part by a numbered link to
// the comment ("[1]", like a footnote reference); the comments are listed
// at the end in `<section class="comments">`, each with a link back to its
// text. A bookmark's text is `<span data-bookmark="NAME">`, the first part
// with an `id` so links can go to it. Reading a page back takes the list
// as the document's comments (and leaves out the links).

struct CommentPlace {
    number: usize,
    /// Which page (EPUB chapter) the comment's text starts on.
    page: usize,
}

#[derive(Default)]
struct MarkContext {
    comments: HashMap<String, CommentPlace>,
    first_comment_run: std::collections::HashSet<*const Run>,
    last_comment_run: std::collections::HashSet<*const Run>,
    /// The first run of each bookmark, and its `id`.
    first_bookmark_run: HashMap<*const Run, String>,
    titles: HashMap<String, String>,
    /// Where the comments list is: "" (this page) or e.g. "comments.xhtml".
    list_href: String,
}

thread_local! {
    static MARKS: std::cell::RefCell<Option<MarkContext>> = const { std::cell::RefCell::new(None) };
}

/// Every run of `blocks`, tables included, in reading order.
fn visit_runs<'a>(blocks: &'a [Block], f: &mut dyn FnMut(&'a Run)) {
    for b in blocks {
        b.runs.iter().for_each(&mut *f);
        for row in b.table_rows.iter().flatten() {
            for cell in row {
                visit_runs(cell, f);
            }
        }
    }
}

/// An `id` from a bookmark's name: letters, digits, '-' and '_'.
pub(crate) fn bookmark_html_id(name: &str) -> String {
    let slug: String = name.trim().chars().map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '-' }).collect();
    format!("bookmark-{slug}")
}

/// The comments in the order their text comes (then any whose text has
/// gone), numbered from 1: (number, comment).
pub(crate) fn numbered_comments<'a>(doc: &'a Document, pages: &[Page]) -> Vec<(usize, &'a DocComment)> {
    let mut order: Vec<&str> = Vec::new();
    for page in pages {
        visit_runs(&page.blocks, &mut |r| {
            if let Some(id) = r.comment_id.as_deref() {
                if !order.contains(&id) {
                    order.push(id);
                }
            }
        });
    }
    let mut out: Vec<&DocComment> = order.iter().filter_map(|id| doc.comments.iter().find(|c| c.id == *id)).collect();
    out.extend(doc.comments.iter().filter(|c| !order.contains(&c.id.as_str())));
    out.into_iter().enumerate().map(|(i, c)| (i + 1, c)).collect()
}

/// Sets up writing `pages` of `doc` with its comments and bookmarks marked;
/// `list_href` is where the comments list will be ("" for the same page).
pub(crate) fn begin_marks(doc: &Document, pages: &[Page], list_href: &str) {
    let mut ctx = MarkContext { list_href: list_href.to_string(), ..Default::default() };
    let numbers: HashMap<&str, usize> = numbered_comments(doc, pages).into_iter().map(|(n, c)| (c.id.as_str(), n)).collect();
    let mut last: HashMap<String, *const Run> = HashMap::new();
    let mut ids_used = std::collections::HashSet::new();
    for (pi, page) in pages.iter().enumerate() {
        visit_runs(&page.blocks, &mut |r| {
            if let Some(id) = r.comment_id.as_deref() {
                if let Some(&number) = numbers.get(id) {
                    if !ctx.comments.contains_key(id) {
                        ctx.comments.insert(id.to_string(), CommentPlace { number, page: pi });
                        ctx.first_comment_run.insert(r as *const Run);
                    }
                    last.insert(id.to_string(), r as *const Run);
                }
            }
            if let Some(name) = r.bookmark.as_deref().filter(|n| !n.is_empty()) {
                if ids_used.insert(name.to_string()) {
                    ctx.first_bookmark_run.insert(r as *const Run, bookmark_html_id(name));
                }
            }
        });
    }
    ctx.last_comment_run = last.into_values().collect();
    for c in &doc.comments {
        ctx.titles.insert(c.id.clone(), format!("Comment by {}: {}", c.author, c.text));
    }
    MARKS.with(|m| *m.borrow_mut() = Some(ctx));
}

pub(crate) fn end_marks() {
    MARKS.with(|m| *m.borrow_mut() = None);
}

/// Where the text of comment `id` starts, for the comments list's links:
/// (its number, the page it is on).
fn comment_place(id: &str) -> Option<(usize, usize)> {
    MARKS.with(|m| m.borrow().as_ref().and_then(|c| c.comments.get(id).map(|p| (p.number, p.page))))
}

/// Run text `t` with its comment and bookmark marks.
pub(crate) fn mark_run(r: &Run, mut t: String) -> String {
    let key = r as *const Run;
    MARKS.with(|m| {
        let m = m.borrow();
        let ctx = m.as_ref();
        if let Some(id) = r.comment_id.as_deref().filter(|s| !s.is_empty()) {
            let place = ctx.and_then(|c| c.comments.get(id));
            let first = ctx.is_some_and(|c| c.first_comment_run.contains(&key));
            let last = ctx.is_some_and(|c| c.last_comment_run.contains(&key));
            let anchor = match place {
                Some(p) if first => format!(" id=\"comment-ref-{}\"", p.number),
                _ => String::new(),
            };
            let title = ctx
                .and_then(|c| c.titles.get(id))
                .map(|t| format!(" title=\"{}\"", esc_attr(t)))
                .unwrap_or_default();
            t = format!("<span class=\"comment\" data-comment=\"{}\"{anchor}{title}>{t}</span>", esc_attr(id));
            if let (Some(p), true) = (place, last) {
                let href = ctx.map(|c| c.list_href.as_str()).unwrap_or("");
                t.push_str(&format!(
                    "<a class=\"comment-ref\" href=\"{href}#comment-{0}\" role=\"doc-noteref\" aria-label=\"Comment {0}\">[{0}]</a>",
                    p.number
                ));
            }
        }
        if let Some(name) = r.bookmark.as_deref().filter(|s| !s.is_empty()) {
            let id = ctx
                .and_then(|c| c.first_bookmark_run.get(&key))
                .map(|id| format!(" id=\"{}\"", esc_attr(id)))
                .unwrap_or_default();
            t = format!("<span data-bookmark=\"{}\"{id}>{t}</span>", esc_attr(name));
        }
        t
    })
}

/// The list of comments, each with a link back to its text; `back_href`
/// gives the file a page's text is in ("" for the same page). Empty when
/// there are no comments.
pub(crate) fn comments_section(doc: &Document, pages: &[Page], back_href: &dyn Fn(usize) -> String) -> String {
    let numbered = numbered_comments(doc, pages);
    if numbered.is_empty() {
        return String::new();
    }
    let mut out = String::from("<section class=\"comments\" aria-labelledby=\"comments-title\">\n<h2 id=\"comments-title\">Comments</h2>\n<ol>\n");
    for (n, c) in numbered {
        out.push_str(&format!(
            "<li id=\"comment-{n}\" data-comment-id=\"{}\" data-author=\"{}\" data-date=\"{}\" data-resolved=\"{}\">",
            esc_attr(&c.id),
            esc_attr(&c.author),
            esc_attr(&c.date),
            c.resolved
        ));
        let who = if c.author.is_empty() { String::from("Comment") } else { format!("Comment by {}", esc(&c.author)) };
        let state = if c.resolved { " (resolved)" } else { "" };
        out.push_str(&format!("<p class=\"comment-author\">{who}{state}</p>"));
        for line in c.text.split('\n') {
            out.push_str(&format!("<p class=\"comment-text\">{}</p>", esc(line.trim_end_matches('\r'))));
        }
        if let Some((number, page)) = comment_place(&c.id) {
            out.push_str(&format!("<p><a class=\"comment-back\" href=\"{}#comment-ref-{number}\">Back to the text</a></p>", back_href(page)));
        }
        out.push_str("</li>\n");
    }
    out.push_str("</ol>\n</section>\n");
    out
}

/// The document's footnotes and endnotes as a list at the end of a page (empty when there are none).
pub(crate) fn notes_section(doc: &Document) -> String {
    if doc.notes.is_empty() {
        return String::new();
    }
    let mut out = String::from("<section class=\"notes\" aria-label=\"Notes\">\n");
    for n in &doc.notes {
        out.push_str(&format!("<div class=\"note\" id=\"fn-{0}\" data-note-id=\"{0}\" data-kind=\"{1}\"><p>", esc_attr(&n.id), esc_attr(&n.kind)));
        let plain: Vec<Run> = n.runs.iter().map(|r| Run { note_ref: None, ..r.clone() }).collect();
        append_runs(&mut out, &plain);
        out.push_str("</p></div>\n");
    }
    out.push_str("</section>\n");
    out
}

/// Takes the notes list out of a page, returning the notes it lists.
fn take_notes(node: &mut HtmlNode) -> Vec<crate::Note> {
    let mut found = Vec::new();
    let HtmlNode::Element { children, .. } = node else { return found };
    children.retain(|c| {
        if matches!(c, HtmlNode::Element { name, .. } if name.eq_ignore_ascii_case("section")) && class_has(c, "notes") {
            if let HtmlNode::Element { children: items, .. } = c {
                for item in items {
                    if let Some(id) = attr_of(item, "data-note-id") {
                        let mut runs = inline_runs(item, InlineFmt::default());
                        for r in &mut runs {
                            r.note_ref = None;
                        }
                        found.push(crate::Note { id: id.to_string(), kind: attr_of(item, "data-kind").unwrap_or("footnote").to_string(), runs });
                    }
                }
            }
            return false;
        }
        true
    });
    for c in children.iter_mut() {
        found.extend(take_notes(c));
    }
    found
}

fn class_has(node: &HtmlNode, class: &str) -> bool {
    attr_of(node, "class").is_some_and(|c| c.split_whitespace().any(|x| x.eq_ignore_ascii_case(class)))
}

/// Takes the comments list (and the links to it) out of a page, returning
/// the comments it lists.
fn take_comments(node: &mut HtmlNode) -> Vec<DocComment> {
    let mut found = Vec::new();
    let HtmlNode::Element { children, .. } = node else { return found };
    children.retain(|c| {
        let is_element = |tag: &str| matches!(c, HtmlNode::Element { name, .. } if name.eq_ignore_ascii_case(tag));
        if is_element("section") && class_has(c, "comments") {
            collect_comments(c, &mut found);
            return false;
        }
        !(is_element("a") && class_has(c, "comment-ref"))
    });
    for c in children.iter_mut() {
        found.extend(take_comments(c));
    }
    found
}

fn collect_comments(node: &HtmlNode, out: &mut Vec<DocComment>) {
    let HtmlNode::Element { name, children, .. } = node else { return };
    if name.eq_ignore_ascii_case("li") {
        if let Some(id) = attr_of(node, "data-comment-id") {
            let lines: Vec<String> = children
                .iter()
                .filter(|c| class_has(c, "comment-text"))
                .map(|c| element_value(c).trim().to_string())
                .collect();
            out.push(DocComment {
                id: id.to_string(),
                author: attr_of(node, "data-author").unwrap_or("").to_string(),
                date: attr_of(node, "data-date").unwrap_or("").to_string(),
                text: lines.join("\n"),
                resolved: attr_of(node, "data-resolved") == Some("true"),
            });
            return;
        }
    }
    for c in children {
        collect_comments(c, out);
    }
}


/// The `lang` (or `xml:lang`) of the `<html>` element.
fn page_language(html: &str) -> Option<String> {
    static RE: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let re = RE.get_or_init(|| regex::Regex::new(r#"(?is)<html\b[^>]*?\b(?:xml:)?lang\s*=\s*["']([^"']+)["']"#).unwrap());
    re.captures(html).map(|c| c[1].trim().to_string()).filter(|l| !l.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dom::BlockType;

    /// Stability regression: real-world/scraped/hand-edited HTML is routinely
    /// not well-formed XML (unclosed tags, mismatched nesting, bare `&`). The
    /// strict-XML `parse_ordered` path is expected to fail on these and fall
    /// back to `extract_blocks_by_regex` (see `import_html`'s own match) -
    /// confirmed here that the whole pipeline never panics and always
    /// produces a usable document, for both paths.
    #[test]
    fn import_html_never_panics_on_malformed_input() {
        let cases = [
            "<p>unclosed paragraph",
            "<b><i>mismatched</b></i>",
            "<div><p>ok</div></p>",
            "plain text, no tags at all",
            "<p>bare ampersand: A & B</p>",
            "",
            "<<<>>>garbage<<<",
            "<p>one</p><p>two</p><p>three",
        ];
        for html in cases {
            let doc = import_html(html, "Test");
            assert!(!doc.pages.is_empty(), "import_html({html:?}) produced no pages");
        }
    }

    #[test]
    fn export_wraps_headings_paragraphs_and_inline_formatting() {
        let doc = Document {
            pages: vec![Page {
                blocks: vec![
                    Block {
                        block_kind: BlockType::Heading,
                        level: 1,
                        runs: vec![Run { text: "Title".to_string(), bold: true, ..Default::default() }],
                        ..Default::default()
                    },
                    Block {
                        runs: vec![Run { text: "plain and ".to_string(), ..Default::default() }, Run {
                            text: "italic".to_string(),
                            italic: true,
                            ..Default::default()
                        }],
                        ..Default::default()
                    },
                ],
                ..Default::default()
            }],
            ..Default::default()
        };
        let html = export_html(&doc);
        assert!(html.contains("<h1>"));
        assert!(html.contains("<strong>Title</strong>"));
        assert!(html.contains("<em>italic</em>"));
        assert!(html.starts_with("<!DOCTYPE html>"));
    }

    #[test]
    fn export_escapes_html_special_characters() {
        let doc = Document {
            pages: vec![Page {
                blocks: vec![Block {
                    runs: vec![Run { text: "<script>&\"".to_string(), ..Default::default() }],
                    ..Default::default()
                }],
                ..Default::default()
            }],
            ..Default::default()
        };
        let html = export_html(&doc);
        assert!(html.contains("&lt;script&gt;&amp;&quot;"));
        assert!(!html.contains("<script>"));
    }

    #[test]
    fn import_keeps_inline_formatting_alignment_styles_and_image_order() {
        let html = "<h2 style=\"text-align:center\">A <b>bold</b> title</h2>\n\
                    <p data-style=\"Caption\">x<sup>2</sup> H<sub>2</sub>O <s>old</s><br>next</p>\n\
                    <p>before <img src=\"a.png\" alt=\"A\"> after</p>\n\
                    <ul><li data-style=\"Note\"><i>item</i></li></ul>\n";
        let doc = import_html(html, "Doc");
        let b = &doc.pages[0].blocks;
        assert_eq!(b[0].alignment, "center");
        assert!(b[0].runs.iter().any(|r| r.bold && r.text == "bold"), "headings keep bold");
        assert_eq!(b[1].style, "Caption");
        assert!(b[1].runs.iter().any(|r| r.superscript && r.text == "2"));
        assert!(b[1].runs.iter().any(|r| r.subscript && r.text == "2"));
        assert!(b[1].runs.iter().any(|r| r.strikethrough && r.text == "old"));
        let text: String = b[1].runs.iter().map(|r| r.text.as_str()).collect();
        assert!(text.ends_with("old\nnext"), "<br> keeps the words apart: {text:?}");
        let kinds: Vec<BlockType> = b[2..5].iter().map(|x| x.block_kind.clone()).collect();
        assert_eq!(kinds, vec![BlockType::Paragraph, BlockType::Image, BlockType::Paragraph], "image stays between its text");
        assert_eq!(b[3].image_alt.as_deref(), Some("A"));
        assert_eq!(b[5].block_kind, BlockType::List);
        assert_eq!(b[5].style, "Note");
        assert!(b[5].runs[0].italic);
    }

    fn doc_with_images() -> Document {
        let png = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 1, 2, 3];
        let jpg = vec![0xFF, 0xD8, 0xFF, 0xE0, 9, 9];
        let mut doc = import_html("<p>x</p>", "Doc");
        doc.pages[0].blocks = vec![
            Block { block_kind: BlockType::Image, image_path: Some("images/ocr_p0001_img-0".into()), image_alt: Some("Cat & dog".into()), ..Default::default() },
            Block { runs: vec![Run { text: "between".into(), ..Default::default() }], ..Default::default() },
            Block { block_kind: BlockType::Image, image_path: Some("images/b.jpg".into()), ..Default::default() },
            Block { block_kind: BlockType::Image, image_path: Some("images/missing.png".into()), image_alt: Some("gone".into()), ..Default::default() },
        ];
        doc.image_data.insert("images/ocr_p0001_img-0".into(), png);
        doc.image_data.insert("images/b.jpg".into(), jpg);
        doc
    }

    fn image_bytes_in_order(doc: &Document) -> Vec<Vec<u8>> {
        doc.pages.iter().flat_map(|p| &p.blocks)
            .filter(|b| b.block_kind == BlockType::Image)
            .filter_map(|b| b.image_path.as_ref().and_then(|k| doc.image_data.get(k)).cloned())
            .collect()
    }

    #[test]
    fn html_zip_round_trips_images_through_index_html_and_image_files() {
        use std::io::Read as _;
        let doc = doc_with_images();
        let bytes = export_html_zip(&doc).unwrap();
        let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
        let mut names: Vec<String> = zip.file_names().map(|n| n.unwrap().into_owned()).collect();
        names.sort();
        assert_eq!(names, vec!["images/image1.png", "images/image2.jpg", "index.html"]);
        let mut html = String::new();
        zip.by_name("index.html").unwrap().read_to_string(&mut html).unwrap();
        assert!(html.contains("<img src=\"images/image1.png\" alt=\"Cat &amp; dog\" />"), "{html}");
        assert!(html.contains("[Image: gone]"), "an image without bytes keeps its alt text");

        let mut back = import_html(&html, "Doc");
        let load = |src: &str| {
            let mut buf = Vec::new();
            zip::ZipArchive::new(Cursor::new(export_html_zip(&doc).unwrap())).unwrap()
                .by_name(src).ok()?.read_to_end(&mut buf).ok()?;
            Some(buf)
        };
        resolve_html_images(&mut back, &load);
        assert_eq!(image_bytes_in_order(&back), image_bytes_in_order(&doc));
        let alts: Vec<_> = back.pages[0].blocks.iter().filter(|b| b.block_kind == BlockType::Image).map(|b| b.image_alt.clone()).collect();
        assert_eq!(alts[0].as_deref(), Some("Cat & dog"));
    }

    #[test]
    fn single_file_html_embeds_images_as_data_uris_and_reads_them_back() {
        let doc = doc_with_images();
        let html = export_html(&doc);
        assert!(html.contains("<img src=\"data:image/png;base64,"), "{html}");
        let mut back = import_html(&html, "Doc");
        resolve_html_images(&mut back, &|_| None);
        assert_eq!(image_bytes_in_order(&back), image_bytes_in_order(&doc));
    }

    #[test]
    fn the_page_language_becomes_the_document_language() {
        assert_eq!(import_html("<html lang=\"fr\"><body><p>Bonjour</p></body></html>", "x").metadata.lang, "fr");
        assert_eq!(import_html("<html xmlns=\"http://www.w3.org/1999/xhtml\" xml:lang=\"de-DE\"><body><p>Hallo</p></body></html>", "x").metadata.lang, "de-DE");
        assert_eq!(import_html("<p>no html element</p>", "x").metadata.lang, "en");
    }

    #[test]
    fn paragraph_language_round_trips_through_html() {
        let html = "<p lang=\"fr-FR\">Bonjour</p><h2 lang=\"de\">Titel</h2><ul><li lang=\"es\">uno</li></ul><p>plain</p>";
        let back = import_html(&export_html(&import_html(html, "Doc")), "Doc");
        let langs: Vec<Option<&str>> = back.pages.iter().flat_map(|p| &p.blocks).map(|b| b.lang.as_deref()).collect();
        assert_eq!(langs, vec![Some("fr-FR"), Some("de"), Some("es"), None]);
    }

    #[test]
    fn paragraph_direction_round_trips_through_html() {
        let html = "<p dir=\"rtl\">مرحبا</p><h2 dir=\"RTL\">عنوان</h2><ul><li dir=\"rtl\">أ</li></ul><p dir=\"sideways\">x</p><p>plain</p>";
        let back = import_html(&export_html(&import_html(html, "Doc")), "Doc");
        let dirs: Vec<Option<&str>> = back.pages.iter().flat_map(|p| &p.blocks).map(|b| b.direction.as_deref()).collect();
        assert_eq!(dirs, vec![Some("rtl"), Some("rtl"), Some("rtl"), None, None]);
    }

    #[test]
    fn named_styles_round_trip_through_html() {
        let html = "<p data-style=\"Caption\">c</p><p>n</p><ul><li data-style=\"A &amp; B\">i</li></ul>";
        let back = import_html(&export_html(&import_html(html, "Doc")), "Doc");
        let styles: Vec<&str> = back.pages.iter().flat_map(|p| &p.blocks).map(|b| b.style.as_str()).collect();
        assert_eq!(styles, vec!["Caption", "Normal", "A & B"]);
    }

    #[test]
    fn export_groups_consecutive_list_items_into_one_list() {
        let item = |t: &str, ordered: bool| Block {
            block_kind: BlockType::List,
            is_ordered: ordered,
            runs: vec![Run { text: t.into(), ..Default::default() }],
            ..Default::default()
        };
        let mut doc = import_html("<p>x</p>", "Doc");
        doc.pages[0].blocks = vec![item("a", true), item("b", true), item("c", false)];
        let html = export_html(&doc);
        assert!(html.contains("<ol>\n<li>a</li>\n<li>b</li>\n</ol>\n<ul>\n<li>c</li>\n</ul>\n"), "{html}");
        // And it reads back as the same three items.
        let back = import_html(&html, "Doc");
        let kinds: Vec<(BlockType, bool)> = back.pages.iter().flat_map(|p| &p.blocks).map(|b| (b.block_kind.clone(), b.is_ordered)).collect();
        assert_eq!(kinds, vec![(BlockType::List, true), (BlockType::List, true), (BlockType::List, false)]);
    }

    #[test]
    fn text_straight_inside_containers_is_kept() {
        let doc = import_html("<div class=\"tip\">A <b>tip</b> here.<ul><li>Item</li></ul>And after.</div><footer>&copy; 2026 Me.</footer>", "t");
        let texts: Vec<String> = doc.pages[0].blocks.iter().map(|b| b.runs.iter().map(|r| r.text.as_str()).collect()).collect();
        assert_eq!(texts, vec!["A tip here.", "Item", "And after.", "\u{a9} 2026 Me."]);
        assert!(doc.pages[0].blocks[0].runs.iter().any(|r| r.bold && r.text == "tip"));
    }

    #[test]
    fn import_keeps_tables_instead_of_dropping_them() {
        // pulldown-cmark's output for a Markdown pipe table: cell text is not
        // wrapped in <p>, which is why tables used to vanish on import.
        let html = "<p>Before</p>\n<table><thead><tr><th>Key</th><th>Action</th></tr></thead>\n\
                    <tbody><tr><td>cd</td><td>change <strong>directory</strong></td></tr>\n\
                    <tr><td>pwd</td><td><p>print dir</p></td></tr></tbody></table>\n<p>After</p>\n";
        let doc = import_html(html, "Doc");
        let blocks = &doc.pages[0].blocks;
        let kinds: Vec<BlockType> = blocks.iter().map(|b| b.block_kind.clone()).collect();
        assert_eq!(kinds, vec![BlockType::Paragraph, BlockType::Table, BlockType::Paragraph]);
        let rows = blocks[1].table_rows.as_ref().unwrap();
        let cell = |r: usize, c: usize| rows[r][c].iter().flat_map(|b| b.runs.iter()).map(|x| x.text.as_str()).collect::<String>();
        assert_eq!(rows.len(), 3);
        assert_eq!((cell(0, 0), cell(0, 1)), ("Key".to_string(), "Action".to_string()));
        assert!(rows[0][0][0].runs[0].bold, "header cells are bold");
        assert_eq!((cell(1, 0), cell(1, 1)), ("cd".to_string(), "change directory".to_string()));
        assert!(rows[1][1][0].runs.iter().any(|r| r.bold && r.text == "directory"));
        assert_eq!(cell(2, 1), "print dir");
    }

    #[test]
    fn import_parses_multi_root_fragment_without_dropping_earlier_elements() {
        // No enclosing <html>/<body> at all - e.g. pulldown-cmark's raw
        // output. Real regression: `parse_ordered`'s root-overwrite bug
        // silently kept only the LAST top-level element here.
        let html = "<h1>Title</h1>\n<p>Some body text.</p>\n";
        let doc = import_html(html, "Doc");
        let blocks = &doc.pages[0].blocks;
        assert_eq!(blocks.len(), 2);
        assert_eq!(blocks[0].block_kind, BlockType::Heading);
        assert_eq!(blocks[0].runs[0].text, "Title");
        assert_eq!(blocks[1].block_kind, BlockType::Paragraph);
        assert_eq!(blocks[1].runs[0].text, "Some body text.");
    }

    #[test]
    fn import_parses_well_formed_html_headings_and_paragraphs() {
        let html = "<html><body><h2>Section</h2><p>Some <b>bold</b> text.</p></body></html>";
        let doc = import_html(html, "Doc");
        let blocks = &doc.pages[0].blocks;
        assert_eq!(blocks[0].block_kind, BlockType::Heading);
        assert_eq!(blocks[0].level, 2);
        assert_eq!(blocks[0].runs[0].text, "Section");
        assert_eq!(blocks[1].block_kind, BlockType::Paragraph);
        assert_eq!(blocks[1].runs[0].text, "Some ");
        assert!(!blocks[1].runs[0].bold);
        assert_eq!(blocks[1].runs[1].text, "bold");
        assert!(blocks[1].runs[1].bold);
    }

    #[test]
    fn import_handles_lists_and_images() {
        let html = "<html><body><ul><li>One</li><li>Two</li></ul><img src=\"pic.png\" alt=\"A pic\"/></body></html>";
        let doc = import_html(html, "Doc");
        let blocks = &doc.pages[0].blocks;
        assert_eq!(blocks[0].block_kind, BlockType::List);
        assert!(!blocks[0].is_ordered);
        assert_eq!(blocks[0].runs[0].text, "One");
        assert_eq!(blocks[1].runs[0].text, "Two");
        assert_eq!(blocks[2].block_kind, BlockType::Image);
        assert_eq!(blocks[2].image_path.as_deref(), Some("pic.png"));
        assert_eq!(blocks[2].image_alt.as_deref(), Some("A pic"));
    }

    #[test]
    fn import_falls_back_to_regex_for_malformed_html() {
        // Unclosed <br>, no root element - real-world HTML4/CHM-style
        // markup that strict XML parsing genuinely cannot handle even
        // after normalization's void-element self-closing (multiple
        // top-level siblings with mismatched tags below trigger the
        // fallback).
        let html = "<h1>Title</h1><p>First <b>para</p><p>Second para</p>";
        let doc = import_html(html, "Doc");
        let blocks = &doc.pages[0].blocks;
        assert_eq!(blocks[0].block_kind, BlockType::Heading);
        assert_eq!(blocks[0].runs[0].text, "Title");
        assert!(blocks.iter().any(|b| b.runs.iter().any(|r| r.text.contains("First"))));
        assert!(blocks.iter().any(|b| b.runs.iter().any(|r| r.text.contains("Second para"))));
    }

    #[test]
    fn import_decodes_named_and_numeric_entities() {
        let html = "<html><body><p>Caf&eacute; &amp; Bar &#8212; &#x2014;</p></body></html>";
        let doc = import_html(html, "Doc");
        let text: String = doc.pages[0].blocks[0].runs.iter().map(|r| r.text.as_str()).collect();
        assert!(text.contains('\u{00E9}'), "text was: {text:?}");
        assert!(text.contains('&'));
        assert!(text.contains('\u{2014}'));
    }

    #[test]
    fn import_export_round_trip_preserves_heading_and_paragraph_text() {
        let doc = Document {
            pages: vec![Page {
                blocks: vec![
                    Block {
                        block_kind: BlockType::Heading,
                        level: 1,
                        runs: vec![Run { text: "My Title".to_string(), ..Default::default() }],
                        ..Default::default()
                    },
                    Block {
                        runs: vec![Run { text: "My paragraph text.".to_string(), ..Default::default() }],
                        ..Default::default()
                    },
                ],
                ..Default::default()
            }],
            ..Default::default()
        };
        let html = export_html(&doc);
        let reimported = import_html(&html, "Doc");
        let blocks = &reimported.pages[0].blocks;
        assert!(blocks.iter().any(|b| b.runs.iter().any(|r| r.text == "My Title")));
        assert!(blocks.iter().any(|b| b.runs.iter().any(|r| r.text == "My paragraph text.")));
    }

    fn doc_with_runs(runs: Vec<Run>) -> Document {
        Document { pages: vec![Page { blocks: vec![Block { runs, ..Default::default() }], ..Default::default() }], ..Default::default() }
    }

    /// Real bug this guards against: an equation was written into the page exactly
    /// as stored, so MathML followed by a script element reached the output.
    #[test]
    fn export_does_not_pass_a_script_through_an_equation() {
        let hostile = "<math></math><script>alert(1)</script>".to_string();
        let html = export_html(&doc_with_runs(vec![Run { text: "x squared".into(), math: Some(hostile), ..Default::default() }]));
        assert!(!html.contains("<script"), "{html}");
        assert!(html.contains("x squared"), "the equation's text should be written instead");
        let fine = "<math><mi>x</mi></math>".to_string();
        let html = export_html(&doc_with_runs(vec![Run { text: "x".into(), math: Some(fine), ..Default::default() }]));
        assert!(html.contains("<math><mi>x</mi></math>"), "{html}");
    }

    #[test]
    fn export_does_not_write_script_links_or_css_escapes() {
        let html = export_html(&doc_with_runs(vec![
            Run { text: "click".into(), link: Some("javascript:alert(1)".into()), ..Default::default() },
            Run { text: "file".into(), link: Some("file:///C:/Windows/win.ini".into()), ..Default::default() },
            Run { text: "ok".into(), link: Some("https://example.com/".into()), ..Default::default() },
            Run { text: "coloured".into(), colour: Some("red;background:url(http://x/a)".into()), ..Default::default() },
        ]));
        assert!(!html.contains("javascript:") && !html.contains("file:///"), "{html}");
        assert!(html.contains("<a href=\"https://example.com/\">ok</a>"), "{html}");
        assert!(html.contains("click") && html.contains("coloured"), "the words must remain");
        assert!(!html.contains("url(http"), "{html}");
    }

    #[test]
    fn a_hostile_heading_font_cannot_close_the_stylesheet() {
        let mut doc = doc_with_runs(vec![Run { text: "t".into(), ..Default::default() }]);
        let style = crate::dom::Style { name: "Heading 1".into(), font_face: Some("x'}</style><script>alert(1)</script>".into()), ..Default::default() };
        doc.styles.insert(style.name.clone(), style);
        let html = export_html(&doc);
        assert!(!html.contains("<script"), "{html}");
        assert_eq!(html.matches("</style>").count(), 1);
    }

    #[test]
    fn importing_very_deeply_nested_html_does_not_overflow_the_stack() {
        let deep = format!("<html><body>{}text{}</body></html>", "<div>".repeat(100_000), "</div>".repeat(100_000));
        let doc = import_html(&deep, "Deep");
        assert!(!doc.pages.is_empty());
    }

    fn doc_with_blocks(blocks: Vec<Block>) -> Document {
        // The bytes of every picture the blocks name, so each one is written as an <img>.
        let mut image_data = std::collections::HashMap::new();
        for b in &blocks {
            if let Some(key) = &b.image_path {
                image_data.insert(key.clone(), vec![0x89, b'P', b'N', b'G', 1, 2, 3, 4]);
            }
        }
        Document { pages: vec![Page { blocks, ..Default::default() }], image_data, ..Default::default() }
    }

    /// Real gap this guards against: a picture nobody had described was written with `alt=""`,
    /// the way a decorative one is, so an informative picture was hidden from screen readers.
    #[test]
    fn a_picture_purpose_round_trips_through_a_web_page() {
        let mut picture = Block { block_kind: BlockType::Image, image_path: Some("a.png".into()), ..Default::default() };
        crate::picture_purpose::set(&mut picture, crate::picture_purpose::Purpose::Decorative);
        let html = export_html(&doc_with_blocks(vec![picture]));
        assert!(html.contains("alt=\"\" role=\"presentation\" data-purpose=\"decorative\""), "{html}");
        let back = import_html(&html, "t");
        let block = back.pages.iter().flat_map(|p| &p.blocks).find(|b| b.block_kind == BlockType::Image).unwrap();
        assert_eq!((block.image_alt.as_deref(), block.image_purpose.as_deref()), (Some(""), Some("decorative")));
    }

    #[test]
    fn an_undescribed_picture_is_not_passed_off_as_decorative() {
        let described = Block { block_kind: BlockType::Image, image_path: Some("a.png".into()), image_alt: Some("A cat".into()), ..Default::default() };
        let decorative = Block { block_kind: BlockType::Image, image_path: Some("b.png".into()), image_alt: Some(String::new()), ..Default::default() };
        let undescribed = Block { block_kind: BlockType::Image, image_path: Some("c.png".into()), image_alt: None, ..Default::default() };
        let doc = doc_with_blocks(vec![described, decorative, undescribed]);
        let html = export_html(&doc);
        assert!(html.contains("alt=\"A cat\""), "{html}");
        assert!(html.contains("alt=\"\" />"), "a decorative picture keeps its empty alt: {html}");
        assert!(html.contains("alt=\"Image without a description\""), "{html}");
        assert_eq!(count_undescribed_images(&doc), 1, "only the undescribed one is counted");
    }

    #[test]
    fn the_three_kinds_of_picture_survive_an_html_round_trip() {
        let doc = doc_with_blocks(vec![
            Block { block_kind: BlockType::Image, image_path: Some("a.png".into()), image_alt: Some("A cat".into()), ..Default::default() },
            Block { block_kind: BlockType::Image, image_path: Some("b.png".into()), image_alt: Some(String::new()), ..Default::default() },
            Block { block_kind: BlockType::Image, image_path: Some("c.png".into()), image_alt: None, ..Default::default() },
        ]);
        let back = import_html(&export_html(&doc), "x");
        let alts: Vec<Option<String>> = back.pages[0].blocks.iter().filter(|b| b.block_kind == BlockType::Image).map(|b| b.image_alt.clone()).collect();
        assert_eq!(alts, vec![Some("A cat".to_string()), Some(String::new()), None]);
    }

    #[test]
    fn heading_levels_are_kept_within_one_to_six() {
        let blocks = vec![0, 7, 12, -3].into_iter().map(|level| Block { block_kind: BlockType::Heading, level, runs: vec![Run { text: "H".into(), ..Default::default() }], ..Default::default() }).collect();
        let html = export_html(&doc_with_blocks(blocks));
        assert!(!html.contains("<h0") && !html.contains("<h7") && !html.contains("<h12"), "{html}");
        assert!(html.matches("<h1").count() >= 2 && html.contains("<h6"), "{html}");
    }

    #[test]
    fn a_table_with_no_rows_writes_no_stray_section() {
        let table = Block { block_kind: BlockType::Table, table_rows: Some(Vec::new()), ..Default::default() };
        let html = export_html(&doc_with_blocks(vec![table]));
        assert!(!html.contains("</tbody>") && !html.contains("</thead>"), "{html}");
    }

    #[test]
    fn a_quote_and_code_in_another_language_carry_it() {
        let quote = Block { block_kind: BlockType::Quote, lang: Some("fr".into()), runs: vec![Run { text: "Bonjour".into(), ..Default::default() }], ..Default::default() };
        let html = export_html(&doc_with_blocks(vec![quote]));
        assert!(html.contains("<blockquote lang=\"fr\""), "{html}");
    }

    fn paragraph_text(html: &str) -> Vec<String> {
        let doc = import_html(html, "t");
        doc.pages.iter().flat_map(|p| &p.blocks).map(crate::audio_export::block_text).collect()
    }

    /// Real bug (a Project Gutenberg EPUB: 1014 of 1176 paragraphs): a book's XHTML is hard-wrapped, and the
    /// line break inside a paragraph was kept, so "that\ngoes" reached the editor as one word, "thatgoes".
    #[test]
    fn source_line_breaks_inside_a_paragraph_are_spaces() {
        assert_eq!(paragraph_text("<p>a thing\nthat goes\r\nhere</p>"), vec!["a thing that goes here"]);
        assert_eq!(paragraph_text("<p>\n    indented\n    lines\n</p>"), vec!["indented lines"]);
        assert_eq!(paragraph_text("<p>that\tgoes   on</p>"), vec!["that goes on"]);
        // Between inline elements, and inside a heading, a list item and a link.
        assert_eq!(paragraph_text("<p><span>that</span>\n<span>goes</span></p>"), vec!["that goes"]);
        assert_eq!(paragraph_text("<p>see <a href=\"https://example.com/\">that</a>\ngoes</p>"), vec!["see that goes"]);
        assert_eq!(paragraph_text("<h1>one\ntwo</h1>"), vec!["one two"]);
        assert_eq!(paragraph_text("<ul><li>one\ntwo</li></ul>"), vec!["one two"]);
        // One space where two meet across elements.
        assert_eq!(paragraph_text("<p><em>that </em> goes</p>"), vec!["that goes"]);
    }

    #[test]
    fn real_line_breaks_and_non_breaking_spaces_are_kept() {
        assert_eq!(paragraph_text("<p>one<br/>\n   two</p>"), vec!["one\ntwo"]);
        assert_eq!(paragraph_text("<p>that&#160;goes</p>"), vec!["that\u{a0}goes"]);
        // Nothing between two words is added where the markup has none.
        assert_eq!(paragraph_text("<p>that<sup>1</sup>goes</p>"), vec!["that1goes"]);
        // Preformatted text keeps its line breaks and indentation.
        assert_eq!(paragraph_text("<pre>line one\n  line two</pre>"), vec!["line one\n  line two"]);
    }

    #[test]
    fn a_line_break_in_a_run_is_written_as_br_and_comes_back() {
        let para = Block { runs: vec![Run { text: "first line\nsecond line".into(), ..Default::default() }], ..Default::default() };
        let html = export_html(&doc_with_blocks(vec![para]));
        assert!(html.contains("first line<br/>second line"), "{html}");
        assert_eq!(paragraph_text(&html), vec!["first line\nsecond line"], "the break survives a save and a reopen");
        // A code block keeps its newlines as they are inside <pre>.
        let code = Block { block_kind: BlockType::Code, runs: vec![Run { text: "a\nb".into(), ..Default::default() }], ..Default::default() };
        let html = export_html(&doc_with_blocks(vec![code]));
        assert!(html.contains("<code>a\nb</code>") && !html.contains("<br/>"), "{html}");
        assert_eq!(paragraph_text(&html), vec!["a\nb"]);
    }
}
