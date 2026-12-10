//! OpenDocument text (`.odt`), read and written directly. Pandoc, used before, dropped most
//! formatting both ways (fonts, colours, footnotes, headers, alignment, indentation, comments).

use std::collections::{HashMap, HashSet};
use std::io::{Cursor, Write};

use crate::dom::{Block, BlockType, CellProps, DocComment, Document, Note, Page, Run, Style};
use crate::html::{attr_of, element_value, esc_attr, parse_ordered, HtmlNode};

const NS: &str = concat!(
    " xmlns:office=\"urn:oasis:names:tc:opendocument:xmlns:office:1.0\"",
    " xmlns:style=\"urn:oasis:names:tc:opendocument:xmlns:style:1.0\"",
    " xmlns:text=\"urn:oasis:names:tc:opendocument:xmlns:text:1.0\"",
    " xmlns:table=\"urn:oasis:names:tc:opendocument:xmlns:table:1.0\"",
    " xmlns:draw=\"urn:oasis:names:tc:opendocument:xmlns:drawing:1.0\"",
    " xmlns:fo=\"urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0\"",
    " xmlns:xlink=\"http://www.w3.org/1999/xlink\"",
    " xmlns:dc=\"http://purl.org/dc/elements/1.1/\"",
    " xmlns:meta=\"urn:oasis:names:tc:opendocument:xmlns:meta:1.0\"",
    " xmlns:svg=\"urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0\"",
    " xmlns:loext=\"urn:org:documentfoundation:names:experimental:office:xmlns:loext:1.0\"",
    " office:version=\"1.3\""
);
const DECL: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>";

/// A style's internal name: ODF writes a space (and other punctuation) as its code between underscores.
fn encode_name(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        if c.is_alphanumeric() || c == '-' || c == '.' {
            out.push(c);
        } else {
            out.push_str(&format!("_{:x}_", c as u32));
        }
    }
    if out.chars().next().is_none_or(|c| !(c.is_alphabetic() || c == '_')) {
        out.insert(0, '_');
    }
    out
}

fn pt(twips: i32) -> String {
    format!("{}pt", f64::from(twips) / 20.0)
}

/// Text as ODF holds it: runs of spaces, tabs and line breaks are elements, not characters.
fn odf_text(out: &mut String, text: &str, at_start: &mut bool) {
    let mut spaces = 0usize;
    let flush = |out: &mut String, spaces: &mut usize, at_start: bool| {
        if *spaces == 0 {
            return;
        }
        let mut rest = *spaces;
        // The first of a run of spaces may be a plain one, except at the start of a paragraph.
        if !at_start {
            out.push(' ');
            rest -= 1;
        }
        if rest > 0 {
            out.push_str(&format!("<text:s text:c=\"{rest}\"/>"));
        }
        *spaces = 0;
    };
    for c in text.chars() {
        if c == ' ' {
            spaces += 1;
            continue;
        }
        flush(out, &mut spaces, *at_start);
        *at_start = false;
        match c {
            '\t' => out.push_str("<text:tab/>"),
            '\n' => {
                out.push_str("<text:line-break/>");
                *at_start = true;
            }
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    flush(out, &mut spaces, *at_start);
    if !text.is_empty() && text.ends_with(' ') {
        *at_start = false;
    }
}

fn language_attrs(tag: &str) -> String {
    let mut parts = tag.split(['-', '_']);
    let language = parts.next().unwrap_or("");
    let country = parts.next().unwrap_or("");
    if language.is_empty() || !language.chars().all(|c| c.is_ascii_alphabetic()) {
        return String::new();
    }
    let mut s = format!(" fo:language=\"{}\"", esc_attr(language));
    if country.len() == 2 {
        s.push_str(&format!(" fo:country=\"{}\"", esc_attr(country)));
    } else if !country.is_empty() {
        s.push_str(&format!(" style:rfc-language-tag=\"{}\"", esc_attr(tag)));
    }
    s
}

struct Writer<'a> {
    doc: &'a Document,
    /// Automatic styles of the part being written: definition -> name.
    auto: HashMap<String, String>,
    auto_xml: String,
    auto_prefix: &'static str,
    fonts: HashSet<String>,
    char_styles: HashSet<String>,
    para_styles: HashSet<String>,
    /// Pictures and equations to go into the package: path, media type, bytes.
    files: Vec<(String, String, Vec<u8>)>,
    objects: usize,
    started_comments: HashSet<String>,
    open_comment: Option<String>,
    open_bookmark: Option<String>,
    page_break: bool,
}

impl Writer<'_> {
    /// The name of the automatic style with this body, making it if it is new. `kind` is the
    /// letter of its name and `attrs` its family and parent.
    fn auto_style(&mut self, kind: &str, attrs: &str, body: &str) -> String {
        let key = format!("{kind}|{attrs}|{body}");
        if let Some(name) = self.auto.get(&key) {
            return name.clone();
        }
        let name = format!("{}{kind}{}", self.auto_prefix, self.auto.len() + 1);
        self.auto_xml.push_str(&format!("<style:style style:name=\"{name}\" {attrs}>{body}</style:style>"));
        self.auto.insert(key, name.clone());
        name
    }

    fn text_properties(&mut self, r: &Run) -> String {
        let mut p = String::new();
        if r.bold {
            p.push_str(" fo:font-weight=\"bold\"");
        }
        if r.italic {
            p.push_str(" fo:font-style=\"italic\"");
        }
        if r.underline {
            p.push_str(" style:text-underline-style=\"solid\" style:text-underline-width=\"auto\" style:text-underline-color=\"font-color\"");
        }
        if r.strikethrough {
            p.push_str(" style:text-line-through-style=\"solid\"");
        }
        if r.superscript {
            p.push_str(" style:text-position=\"super 58%\"");
        } else if r.subscript {
            p.push_str(" style:text-position=\"sub 58%\"");
        }
        if let Some(face) = r.font_face.as_deref().map(crate::safe_markup::css_font_name).filter(|f| !f.is_empty()) {
            p.push_str(&format!(" style:font-name=\"{}\"", esc_attr(&face)));
            self.fonts.insert(face);
        }
        if let Some(size) = r.font_size.filter(|s| *s > 0) {
            p.push_str(&format!(" fo:font-size=\"{}pt\"", f64::from(size) / 2.0));
        }
        if let Some(c) = r.colour.as_deref().and_then(crate::safe_markup::css_colour).filter(|c| c.starts_with('#')) {
            p.push_str(&format!(" fo:color=\"{c}\""));
        }
        if let Some(c) = r.highlight.as_deref().and_then(crate::safe_markup::css_colour).filter(|c| c.starts_with('#')) {
            p.push_str(&format!(" fo:background-color=\"{c}\""));
        }
        if let Some(lang) = r.lang.as_deref() {
            p.push_str(&language_attrs(lang));
        }
        p
    }

    /// Ends the comment or bookmark the text so far is under, unless it carries on.
    fn close_marks(&mut self, out: &mut String, next: Option<&Run>) {
        if self.open_comment.is_some() && next.and_then(|r| r.comment_id.as_ref()) != self.open_comment.as_ref() {
            let id = self.open_comment.take().unwrap_or_default();
            out.push_str(&format!("<office:annotation-end office:name=\"{}\"/>", esc_attr(&id)));
        }
        if self.open_bookmark.is_some() && next.and_then(|r| r.bookmark.as_ref()) != self.open_bookmark.as_ref() {
            let name = self.open_bookmark.take().unwrap_or_default();
            out.push_str(&format!("<text:bookmark-end text:name=\"{}\"/>", esc_attr(&name)));
        }
    }

    fn runs(&mut self, out: &mut String, runs: &[Run]) {
        let mut at_start = true;
        for r in runs {
            self.close_marks(out, Some(r));
            if let Some(name) = r.bookmark.as_ref().filter(|b| self.open_bookmark.as_ref() != Some(b)) {
                out.push_str(&format!("<text:bookmark-start text:name=\"{}\"/>", esc_attr(name)));
                self.open_bookmark = Some(name.clone());
            }
            if let Some(id) = r.comment_id.as_ref().filter(|c| self.open_comment.as_ref() != Some(c)) {
                if let Some(c) = self.doc.comments.iter().find(|c| &c.id == id) {
                    if self.started_comments.insert(id.clone()) {
                        let resolved = if c.resolved { " loext:resolved=\"true\"" } else { "" };
                        out.push_str(&format!("<office:annotation office:name=\"{}\"{resolved}><dc:creator>{}</dc:creator>", esc_attr(id), esc_attr(&c.author)));
                        if !c.date.is_empty() {
                            out.push_str(&format!("<dc:date>{}</dc:date>", esc_attr(&c.date)));
                        }
                        for line in c.text.split('\n') {
                            out.push_str("<text:p>");
                            odf_text(out, line, &mut true);
                            out.push_str("</text:p>");
                        }
                        out.push_str("</office:annotation>");
                        self.open_comment = Some(id.clone());
                    }
                }
            }
            if let Some(mathml) = r.math.as_deref().and_then(crate::safe_markup::safe_mathml) {
                self.objects += 1;
                let name = format!("Formula{}", self.objects);
                out.push_str(&format!(
                    "<draw:frame draw:name=\"{name}\" text:anchor-type=\"as-char\"><draw:object xlink:href=\"./{name}\" xlink:type=\"simple\" xlink:show=\"embed\" xlink:actuate=\"onLoad\"/><svg:desc>{}</svg:desc></draw:frame>",
                    esc_attr(&r.text)
                ));
                self.files.push((format!("{name}/content.xml"), "text/xml".into(), format!("{DECL}{mathml}").into_bytes()));
                at_start = false;
                continue;
            }
            if let Some(note) = r.note_ref.as_ref().and_then(|id| self.doc.notes.iter().find(|n| &n.id == id)) {
                let class = if note.kind == "endnote" { "endnote" } else { "footnote" };
                out.push_str(&format!(
                    "<text:note text:id=\"{}\" text:note-class=\"{class}\"><text:note-citation>{}</text:note-citation><text:note-body><text:p>",
                    esc_attr(&encode_name(&note.id)),
                    esc_attr(&r.text)
                ));
                let body = note.runs.clone();
                // (The note's own text: no comments or bookmarks of the surrounding paragraph.)
                let mut note_start = true;
                for nr in &body {
                    self.styled(out, nr, &mut note_start);
                }
                out.push_str("</text:p></text:note-body></text:note>");
                at_start = false;
                continue;
            }
            self.styled(out, r, &mut at_start);
        }
    }

    /// One run's text inside its link and styles.
    fn styled(&mut self, out: &mut String, r: &Run, at_start: &mut bool) {
        if r.text.is_empty() {
            return;
        }
        let link = r.link.as_deref().and_then(crate::safe_markup::safe_href);
        if let Some(url) = &link {
            out.push_str(&format!("<text:a xlink:type=\"simple\" xlink:href=\"{}\">", esc_attr(url)));
        }
        let char_style = r.char_style.as_deref().filter(|s| !s.is_empty());
        if let Some(name) = char_style {
            self.char_styles.insert(name.to_string());
            out.push_str(&format!("<text:span text:style-name=\"{}\">", encode_name(name)));
        }
        let props = self.text_properties(r);
        if !props.is_empty() {
            let name = self.auto_style("T", "style:family=\"text\"", &format!("<style:text-properties{props}/>"));
            out.push_str(&format!("<text:span text:style-name=\"{name}\">"));
        }
        odf_text(out, &r.text, at_start);
        if !props.is_empty() {
            out.push_str("</text:span>");
        }
        if char_style.is_some() {
            out.push_str("</text:span>");
        }
        if link.is_some() {
            out.push_str("</text:a>");
        }
    }

    /// The style name a paragraph is written with: its named style, or an automatic one over it
    /// holding the paragraph's own formatting.
    fn paragraph_style(&mut self, b: &Block) -> String {
        let named = match b.block_kind {
            BlockType::Heading => encode_name(&format!("Heading {}", b.level.clamp(1, 6))),
            BlockType::Quote if b.style.is_empty() || b.style == "Normal" => "Quotations".to_string(),
            BlockType::Code if b.style.is_empty() || b.style == "Normal" => encode_name("Preformatted Text"),
            _ if b.style.is_empty() || b.style == "Normal" => "Standard".to_string(),
            _ => {
                self.para_styles.insert(b.style.clone());
                encode_name(&b.style)
            }
        };
        let mut p = String::new();
        match b.alignment.as_str() {
            "center" => p.push_str(" fo:text-align=\"center\""),
            "right" => p.push_str(" fo:text-align=\"end\""),
            "justify" => p.push_str(" fo:text-align=\"justify\""),
            _ => {}
        }
        // A list item's indent is the list's.
        let list = b.block_kind == BlockType::List;
        if b.indent_left != 0 && !list {
            p.push_str(&format!(" fo:margin-left=\"{}\"", pt(b.indent_left)));
        }
        if b.indent_right != 0 {
            p.push_str(&format!(" fo:margin-right=\"{}\"", pt(b.indent_right)));
        }
        if b.indent_first != 0 && !list {
            p.push_str(&format!(" fo:text-indent=\"{}\"", pt(b.indent_first)));
        }
        if b.space_before != 0 {
            p.push_str(&format!(" fo:margin-top=\"{}\"", pt(b.space_before)));
        }
        if b.space_after != 0 {
            p.push_str(&format!(" fo:margin-bottom=\"{}\"", pt(b.space_after)));
        }
        if b.line_spacing > 0 {
            p.push_str(&format!(" fo:line-height=\"{}%\"", f64::from(b.line_spacing) / 2.4));
        }
        if b.direction.as_deref() == Some("rtl") {
            p.push_str(" style:writing-mode=\"rl-tb\"");
        }
        if std::mem::take(&mut self.page_break) {
            p.push_str(" fo:break-before=\"page\"");
        }
        let language = b.lang.as_deref().map(language_attrs).unwrap_or_default();
        if p.is_empty() && language.is_empty() {
            return named;
        }
        let mut body = String::new();
        if !p.is_empty() {
            body.push_str(&format!("<style:paragraph-properties{p}/>"));
        }
        if !language.is_empty() {
            body.push_str(&format!("<style:text-properties{language}/>"));
        }
        self.auto_style("P", &format!("style:family=\"paragraph\" style:parent-style-name=\"{named}\""), &body)
    }

    fn paragraph(&mut self, out: &mut String, b: &Block) {
        let style = self.paragraph_style(b);
        if b.block_kind == BlockType::Heading {
            out.push_str(&format!("<text:h text:style-name=\"{style}\" text:outline-level=\"{}\">", b.level.clamp(1, 6)));
        } else {
            out.push_str(&format!("<text:p text:style-name=\"{style}\">"));
        }
        self.runs(out, &b.runs);
        self.close_marks(out, None);
        out.push_str(if b.block_kind == BlockType::Heading { "</text:h>" } else { "</text:p>" });
    }

    fn image(&mut self, out: &mut String, b: &Block) {
        let alt = b.image_alt.as_deref().unwrap_or("");
        let style = self.paragraph_style(&Block { block_kind: BlockType::Paragraph, runs: Vec::new(), ..b.clone() });
        out.push_str(&format!("<text:p text:style-name=\"{style}\">"));
        match b.image_path.as_ref().and_then(|p| self.doc.image_data.get(p).map(|d| (p, d))) {
            Some((key, data)) => {
                let (ext, mime) = crate::html::image_ext_mime(data, key);
                self.objects += 1;
                let path = format!("Pictures/picture{}.{ext}", self.objects);
                // Pixels at 96 an inch; without a size, the picture's own, no wider than the page.
                let (w, h) = match (b.image_width.filter(|v| *v > 0), b.image_height.filter(|v| *v > 0)) {
                    (Some(w), Some(h)) => (w, h),
                    _ => image::load_from_memory(data).map(|i| (i.width() as i32, i.height() as i32)).unwrap_or((300, 200)),
                };
                let scale = (576.0 / f64::from(w.max(1))).min(1.0);
                out.push_str(&format!(
                    "<draw:frame draw:name=\"Picture{}\" text:anchor-type=\"as-char\" svg:width=\"{:.4}in\" svg:height=\"{:.4}in\"><draw:image xlink:href=\"{path}\" xlink:type=\"simple\" xlink:show=\"embed\" xlink:actuate=\"onLoad\"/>",
                    self.objects,
                    f64::from(w) * scale / 96.0,
                    f64::from(h) * scale / 96.0,
                ));
                // The title is the alt text.
                if !alt.is_empty() {
                    out.push_str(&format!("<svg:title>{}</svg:title>", esc_attr(alt)));
                }
                out.push_str("</draw:frame>");
                self.files.push((path, mime.to_string(), data.clone()));
            }
            None if !alt.is_empty() => {
                odf_text(out, &format!("[Image: {alt}]"), &mut true);
            }
            None => {}
        }
        out.push_str("</text:p>");
    }

    fn table(&mut self, out: &mut String, b: &Block) {
        let Some(rows) = &b.table_rows else { return };
        // Which column each cell starts in, and which places a merge covers.
        let mut covered: HashSet<(usize, usize)> = HashSet::new();
        let mut placed: Vec<Vec<usize>> = Vec::new();
        let mut columns = 0usize;
        for (ri, row) in rows.iter().enumerate() {
            let mut col = 0usize;
            let mut starts = Vec::new();
            for ci in 0..row.len() {
                while covered.contains(&(ri, col)) {
                    col += 1;
                }
                let props = b.cell_props(ri, ci);
                let (cs, rs) = (props.col_span.clamp(1, 1000) as usize, props.row_span.clamp(1, 10000) as usize);
                for dr in 0..rs {
                    for dc in 0..cs {
                        if (dr, dc) != (0, 0) {
                            covered.insert((ri + dr, col + dc));
                        }
                    }
                }
                starts.push(col);
                col += cs;
            }
            while covered.contains(&(ri, col)) {
                col += 1;
            }
            columns = columns.max(col);
            placed.push(starts);
        }
        let mut properties = String::new();
        let width: i32 = b.table_col_widths.as_ref().map(|w| w.iter().sum()).unwrap_or(0);
        if let Some(align @ ("center" | "right")) = b.table_align.as_deref() {
            properties.push_str(&format!(" table:align=\"{align}\""));
        }
        if width > 0 {
            properties.push_str(&format!(" style:width=\"{}\"", pt(width)));
        }
        if std::mem::take(&mut self.page_break) {
            properties.push_str(" fo:break-before=\"page\"");
        }
        out.push_str("<table:table");
        if !properties.is_empty() {
            let name = self.auto_style("Ta", "style:family=\"table\"", &format!("<style:table-properties{properties}/>"));
            out.push_str(&format!(" table:style-name=\"{name}\""));
        }
        if b.table_first_column_header {
            out.push_str(" table:use-first-column-styles=\"true\"");
        }
        out.push('>');
        if let Some(t) = b.table_title.as_deref().filter(|t| !t.is_empty()) {
            out.push_str(&format!("<table:title>{}</table:title>", esc_attr(t)));
        }
        if let Some(t) = b.table_description.as_deref().filter(|t| !t.is_empty()) {
            out.push_str(&format!("<table:desc>{}</table:desc>", esc_attr(t)));
        }
        for c in 0..columns {
            let w = b.table_col_widths.as_ref().and_then(|w| w.get(c)).copied().unwrap_or(0);
            if w > 0 {
                let name = self.auto_style("Co", "style:family=\"table-column\"", &format!("<style:table-column-properties style:column-width=\"{}\"/>", pt(w)));
                out.push_str(&format!("<table:table-column table:style-name=\"{name}\"/>"));
            } else {
                out.push_str("<table:table-column/>");
            }
        }
        let header_rows = (b.table_header_rows.max(0) as usize).min(rows.len());
        if header_rows > 0 {
            out.push_str("<table:table-header-rows>");
        }
        for (ri, row) in rows.iter().enumerate() {
            if ri == header_rows && header_rows > 0 {
                out.push_str("</table:table-header-rows>");
            }
            out.push_str("<table:table-row>");
            let mut col = 0usize;
            for (ci, cell) in row.iter().enumerate() {
                while col < placed[ri][ci] {
                    out.push_str("<table:covered-table-cell/>");
                    col += 1;
                }
                let props = b.cell_props(ri, ci);
                let mut p = if b.table_no_borders { " fo:border=\"none\"".to_string() } else { " fo:border=\"0.5pt solid #000000\"".to_string() };
                p.push_str(" fo:padding=\"2pt\"");
                if !props.shade.is_empty() && props.shade.chars().all(|c| c.is_ascii_hexdigit()) {
                    p.push_str(&format!(" fo:background-color=\"#{}\"", props.shade));
                }
                if matches!(props.valign.as_str(), "top" | "middle" | "bottom") {
                    p.push_str(&format!(" style:vertical-align=\"{}\"", props.valign));
                }
                let name = self.auto_style("C", "style:family=\"table-cell\"", &format!("<style:table-cell-properties{p}/>"));
                out.push_str(&format!("<table:table-cell table:style-name=\"{name}\" office:value-type=\"string\""));
                if props.col_span > 1 {
                    out.push_str(&format!(" table:number-columns-spanned=\"{}\"", props.col_span.min(1000)));
                }
                if props.row_span > 1 {
                    out.push_str(&format!(" table:number-rows-spanned=\"{}\"", props.row_span.min(10000)));
                }
                out.push('>');
                if cell.is_empty() {
                    out.push_str("<text:p/>");
                } else {
                    self.blocks(out, cell);
                }
                out.push_str("</table:table-cell>");
                col += 1;
                for _ in 1..props.col_span.clamp(1, 1000) {
                    out.push_str("<table:covered-table-cell/>");
                    col += 1;
                }
            }
            while col < columns {
                out.push_str("<table:covered-table-cell/>");
                col += 1;
            }
            out.push_str("</table:table-row>");
        }
        if header_rows > 0 && header_rows == rows.len() {
            out.push_str("</table:table-header-rows>");
        }
        out.push_str("</table:table>");
    }

    /// Consecutive list items as nested lists.
    fn list(&mut self, out: &mut String, items: &[Block]) {
        // One list style for the whole list, saying what each level looks like.
        let mut levels = String::new();
        for level in 1..=10 {
            let item = items.iter().find(|b| b.level.clamp(1, 10) == level).unwrap_or(&items[0]);
            let indent = format!(
                "<style:list-level-properties text:list-level-position-and-space-mode=\"label-alignment\"><style:list-level-label-alignment text:label-followed-by=\"listtab\" fo:margin-left=\"{}in\" fo:text-indent=\"-0.25in\"/></style:list-level-properties>",
                0.5 * f64::from(level)
            );
            let format = match item.effective_list_style() {
                "bullet" => None,
                "lcletter" => Some("a"),
                "ucletter" => Some("A"),
                "lcroman" => Some("i"),
                "ucroman" => Some("I"),
                _ => Some("1"),
            };
            match format {
                None => {
                    let bullet = if level % 2 == 1 { "\u{2022}" } else { "\u{25E6}" };
                    levels.push_str(&format!("<text:list-level-style-bullet text:level=\"{level}\" text:bullet-char=\"{bullet}\">{indent}</text:list-level-style-bullet>"));
                }
                Some(f) => levels.push_str(&format!(
                    "<text:list-level-style-number text:level=\"{level}\" style:num-format=\"{f}\" style:num-suffix=\".\" text:start-value=\"{}\">{indent}</text:list-level-style-number>",
                    item.list_start.max(1)
                )),
            }
        }
        let key = format!("L|{levels}");
        let name = match self.auto.get(&key) {
            Some(n) => n.clone(),
            None => {
                let n = format!("{}L{}", self.auto_prefix, self.auto.len() + 1);
                self.auto_xml.push_str(&format!("<text:list-style style:name=\"{n}\">{levels}</text:list-style>"));
                self.auto.insert(key, n.clone());
                n
            }
        };
        let mut depth = 0usize;
        for (i, item) in items.iter().enumerate() {
            let want = (item.level.max(1) as usize).min(depth + 1).min(10);
            while depth > want {
                out.push_str("</text:list-item></text:list>");
                depth -= 1;
            }
            if depth == want {
                out.push_str("</text:list-item><text:list-item>");
            } else {
                // A list begins: the outermost names the style.
                if depth == 0 {
                    out.push_str(&format!("<text:list text:style-name=\"{name}\"><text:list-item"));
                    if i == 0 && item.is_ordered && item.list_start != 1 {
                        out.push_str(&format!(" text:start-value=\"{}\"", item.list_start.max(0)));
                    }
                    out.push('>');
                } else {
                    out.push_str("<text:list><text:list-item>");
                }
                depth += 1;
            }
            self.paragraph(out, item);
        }
        while depth > 0 {
            out.push_str("</text:list-item></text:list>");
            depth -= 1;
        }
    }

    fn blocks(&mut self, out: &mut String, blocks: &[Block]) {
        let mut i = 0;
        while i < blocks.len() {
            let b = &blocks[i];
            match b.block_kind {
                BlockType::List => {
                    let first = b.effective_list_style().to_string();
                    let mut end = i + 1;
                    while end < blocks.len() && blocks[end].block_kind == BlockType::List && (blocks[end].level > 1 || blocks[end].effective_list_style() == first) {
                        end += 1;
                    }
                    self.list(out, &blocks[i..end]);
                    i = end;
                    continue;
                }
                BlockType::Table => self.table(out, b),
                BlockType::Image => self.image(out, b),
                BlockType::Break => {
                    if b.break_type != "column" {
                        self.page_break = true;
                    }
                }
                _ => self.paragraph(out, b),
            }
            i += 1;
        }
    }

    /// A named style as the document defines it.
    fn named_style(&mut self, name: &str, family: &str) -> String {
        let style = self.doc.styles.get(name).cloned().or_else(|| crate::builtin_styles::all().into_iter().find(|s| s.name == name));
        let mut p = String::new();
        let mut t = String::new();
        if let Some(s) = &style {
            let run = Run {
                bold: s.bold.unwrap_or(false),
                italic: s.italic.unwrap_or(false),
                underline: s.underline.unwrap_or(false),
                font_face: s.font_face.clone(),
                font_size: s.font_size,
                colour: s.colour.clone(),
                ..Default::default()
            };
            t = self.text_properties(&run);
            if family == "paragraph" {
                match s.alignment.as_deref() {
                    Some("center") => p.push_str(" fo:text-align=\"center\""),
                    Some("right") => p.push_str(" fo:text-align=\"end\""),
                    Some("justify") => p.push_str(" fo:text-align=\"justify\""),
                    _ => {}
                }
                if let Some(v) = s.space_before.filter(|v| *v > 0) {
                    p.push_str(&format!(" fo:margin-top=\"{}\"", pt(v)));
                }
                if let Some(v) = s.space_after.filter(|v| *v > 0) {
                    p.push_str(&format!(" fo:margin-bottom=\"{}\"", pt(v)));
                }
            }
        }
        // Looks the built-in names should have even when the document defines none.
        if style.is_none() && name == "Quote" {
            t = " fo:font-style=\"italic\"".into();
            p = " fo:margin-left=\"36pt\"".into();
        }
        let mut out = String::new();
        if !p.is_empty() {
            out.push_str(&format!("<style:paragraph-properties{p}/>"));
        }
        if !t.is_empty() {
            out.push_str(&format!("<style:text-properties{t}/>"));
        }
        out
    }

    fn font_declarations(&self) -> String {
        let mut names: Vec<&String> = self.fonts.iter().collect();
        names.sort();
        let faces: String = names.iter().map(|f| format!("<style:font-face style:name=\"{0}\" svg:font-family=\"'{0}'\"/>", esc_attr(f))).collect();
        format!("<office:font-face-decls>{faces}</office:font-face-decls>")
    }
}

pub fn write_odt(doc: &Document) -> Result<Vec<u8>, String> {
    let mut w = Writer {
        doc,
        auto: HashMap::new(),
        auto_xml: String::new(),
        auto_prefix: "",
        fonts: HashSet::new(),
        char_styles: HashSet::new(),
        para_styles: HashSet::new(),
        files: Vec::new(),
        objects: 0,
        started_comments: HashSet::new(),
        open_comment: None,
        open_bookmark: None,
        page_break: false,
    };
    let mut body = String::new();
    for (i, page) in doc.pages.iter().enumerate() {
        if i > 0 {
            // Two breaks running are an empty page.
            if w.page_break {
                w.paragraph(&mut body, &Block::default());
            }
            w.page_break = true;
        }
        w.blocks(&mut body, &page.blocks);
    }
    if w.page_break {
        w.paragraph(&mut body, &Block::default());
    }
    let content_auto = std::mem::take(&mut w.auto_xml);

    // Headers and footers live in styles.xml, with automatic styles of their own.
    w.auto.clear();
    w.auto_prefix = "M";
    let hf = &doc.header_footer;
    let mut master = String::new();
    for (name, blocks, wanted) in [
        ("header", &hf.header, true),
        ("header-left", &hf.even_header, hf.different_even),
        ("header-first", &hf.first_header, hf.different_first),
        ("footer", &hf.footer, true),
        ("footer-left", &hf.even_footer, hf.different_even),
        ("footer-first", &hf.first_footer, hf.different_first),
    ] {
        if !wanted || (blocks.is_empty() && !name.contains('-')) {
            continue;
        }
        let mut inner = String::new();
        w.blocks(&mut inner, blocks);
        master.push_str(&format!("<style:{name}>{inner}</style:{name}>"));
    }
    let styles_auto = std::mem::take(&mut w.auto_xml);

    // The named styles.
    let mut named = String::new();
    let doc_language = language_attrs(&doc.metadata.lang);
    let normal = w.named_style("Normal", "paragraph");
    named.push_str(&format!("<style:default-style style:family=\"paragraph\"><style:text-properties{doc_language}/></style:default-style>"));
    named.push_str(&format!("<style:style style:name=\"Standard\" style:family=\"paragraph\">{normal}</style:style>"));
    for level in 1..=6 {
        let name = format!("Heading {level}");
        let body = w.named_style(&name, "paragraph");
        named.push_str(&format!(
            "<style:style style:name=\"{}\" style:display-name=\"{name}\" style:family=\"paragraph\" style:parent-style-name=\"Standard\" style:default-outline-level=\"{level}\">{body}</style:style>",
            encode_name(&name)
        ));
    }
    let quote = w.named_style("Quote", "paragraph");
    named.push_str(&format!("<style:style style:name=\"Quotations\" style:family=\"paragraph\" style:parent-style-name=\"Standard\">{quote}</style:style>"));
    let code = w.named_style("Code", "paragraph");
    named.push_str(&format!(
        "<style:style style:name=\"{}\" style:display-name=\"Preformatted Text\" style:family=\"paragraph\" style:parent-style-name=\"Standard\">{code}</style:style>",
        encode_name("Preformatted Text")
    ));
    for (family, mut names) in [("paragraph", w.para_styles.iter().cloned().collect::<Vec<_>>()), ("text", w.char_styles.iter().cloned().collect::<Vec<_>>())] {
        names.sort();
        for name in names {
            let body = w.named_style(&name, family);
            let parent = if family == "paragraph" { " style:parent-style-name=\"Standard\"" } else { "" };
            named.push_str(&format!(
                "<style:style style:name=\"{}\" style:display-name=\"{}\" style:family=\"{family}\"{parent}>{body}</style:style>",
                encode_name(&name),
                esc_attr(&name)
            ));
        }
    }

    let l = &doc.page_layout;
    let page_layout = format!(
        "<style:page-layout style:name=\"Layout\"><style:page-layout-properties fo:page-width=\"{}\" fo:page-height=\"{}\" fo:margin-top=\"{}\" fo:margin-bottom=\"{}\" fo:margin-left=\"{}\" fo:margin-right=\"{}\" style:print-orientation=\"{}\"/><style:header-style/><style:footer-style/></style:page-layout>",
        pt(l.width),
        pt(l.height),
        pt(l.margin_top),
        pt(l.margin_bottom),
        pt(l.margin_left),
        pt(l.margin_right),
        if l.landscape { "landscape" } else { "portrait" }
    );
    let fonts = w.font_declarations();
    let content = format!("{DECL}<office:document-content{NS}>{fonts}<office:automatic-styles>{content_auto}</office:automatic-styles><office:body><office:text>{body}</office:text></office:body></office:document-content>");
    let styles = format!(
        "{DECL}<office:document-styles{NS}>{fonts}<office:styles>{named}</office:styles><office:automatic-styles>{page_layout}{styles_auto}</office:automatic-styles><office:master-styles><style:master-page style:name=\"Standard\" style:page-layout-name=\"Layout\">{master}</style:master-page></office:master-styles></office:document-styles>"
    );
    let m = &doc.metadata;
    let mut meta = format!("{DECL}<office:document-meta{NS}><office:meta><meta:generator>ScanMaster</meta:generator>");
    for (tag, value) in [
        ("dc:title", &m.title),
        ("dc:creator", &m.author),
        ("meta:initial-creator", &m.author),
        ("dc:subject", &m.subject),
        ("meta:keyword", &m.keywords),
        ("dc:description", &m.description),
        ("dc:language", &m.lang),
    ] {
        if !value.is_empty() {
            meta.push_str(&format!("<{tag}>{}</{tag}>", esc_attr(value)));
        }
    }
    meta.push_str("</office:meta></office:document-meta>");

    let mut manifest = format!("{DECL}<manifest:manifest xmlns:manifest=\"urn:oasis:names:tc:opendocument:xmlns:manifest:1.0\" manifest:version=\"1.3\">");
    let mut entry = |path: &str, mime: &str| manifest.push_str(&format!("<manifest:file-entry manifest:full-path=\"{}\" manifest:media-type=\"{mime}\"/>", esc_attr(path)));
    entry("/", "application/vnd.oasis.opendocument.text");
    for part in ["content.xml", "styles.xml", "meta.xml"] {
        entry(part, "text/xml");
    }
    for (path, mime, _) in &w.files {
        if let Some(folder) = path.strip_suffix("content.xml") {
            entry(folder, "application/vnd.oasis.opendocument.formula");
        }
        entry(path, mime);
    }
    manifest.push_str("</manifest:manifest>");

    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let deflate = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    let stored = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    let parts: [(&str, &[u8]); 5] = [
        ("mimetype", b"application/vnd.oasis.opendocument.text"),
        ("content.xml", content.as_bytes()),
        ("styles.xml", styles.as_bytes()),
        ("meta.xml", meta.as_bytes()),
        ("META-INF/manifest.xml", manifest.as_bytes()),
    ];
    for (name, bytes) in parts.into_iter().chain(w.files.iter().map(|(p, _, b)| (p.as_str(), b.as_slice()))) {
        // The type comes first, uncompressed, so a program can tell the file by its first bytes.
        zip.start_file(name, if name == "mimetype" { stored } else { deflate }).map_err(|e| e.to_string())?;
        zip.write_all(bytes).map_err(|e| e.to_string())?;
    }
    Ok(zip.finish().map_err(|e| e.to_string())?.into_inner())
}

// ---------------------------------------------------------------------------
// Reading
// ---------------------------------------------------------------------------

fn children(n: &HtmlNode) -> &[HtmlNode] {
    match n {
        HtmlNode::Element { children, .. } => children,
        HtmlNode::Text(_) => &[],
    }
}

fn name_of(n: &HtmlNode) -> &str {
    match n {
        HtmlNode::Element { name, .. } => name,
        HtmlNode::Text(_) => "",
    }
}

fn child<'a>(n: &'a HtmlNode, name: &str) -> Option<&'a HtmlNode> {
    children(n).iter().find(|c| name_of(c) == name)
}

fn length_twips(v: &str) -> Option<i32> {
    let v = v.trim();
    let (negative, v) = match v.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, v),
    };
    let end = v.find(|c: char| !(c.is_ascii_digit() || c == '.')).unwrap_or(v.len());
    let n: f64 = v[..end].parse().ok()?;
    let twips = match &v[end..] {
        "pt" => n * 20.0,
        "in" => n * 1440.0,
        "cm" => n * 1440.0 / 2.54,
        "mm" => n * 144.0 / 2.54,
        "pc" => n * 240.0,
        "px" => n * 15.0,
        _ => return None,
    };
    (twips < 1_000_000.0).then(|| if negative { -(twips.round() as i32) } else { twips.round() as i32 })
}

/// One `style:style` as read: every property by its attribute name.
#[derive(Default, Clone)]
struct OdfStyle {
    family: String,
    parent: String,
    display: String,
    properties: HashMap<String, String>,
}

fn read_style(n: &HtmlNode, name: &str) -> OdfStyle {
    let mut s = OdfStyle {
        family: attr_of(n, "style:family").unwrap_or("").to_string(),
        parent: attr_of(n, "style:parent-style-name").unwrap_or("").to_string(),
        display: attr_of(n, "style:display-name").map(str::to_string).unwrap_or_else(|| name.replace("_20_", " ")),
        properties: HashMap::new(),
    };
    for c in children(n) {
        if let HtmlNode::Element { name, attrs, .. } = c {
            if name.ends_with("-properties") {
                s.properties.extend(attrs.iter().cloned());
            }
        }
    }
    s
}

#[derive(Default, Clone)]
struct ListLevel {
    format: String,
    start: i32,
}

struct Reader<'a> {
    zip: zip::ZipArchive<Cursor<&'a [u8]>>,
    named: HashMap<(String, String), OdfStyle>,
    auto: HashMap<(String, String), OdfStyle>,
    lists: HashMap<String, Vec<ListLevel>>,
    fonts: HashMap<String, String>,
    images: HashMap<String, Vec<u8>>,
    notes: Vec<Note>,
    comments: Vec<DocComment>,
    /// Comments whose range has begun and not ended.
    open_comments: Vec<(String, String)>,
    /// Comments with an end mark somewhere, by name.
    ranged: HashSet<String>,
    open_bookmarks: Vec<String>,
    /// How far each list style has counted, for lists that carry on.
    list_counts: HashMap<String, i32>,
    used_styles: HashSet<(String, String)>,
}

impl Reader<'_> {
    fn part(&mut self, name: &str) -> Result<Option<Vec<u8>>, String> {
        let Ok(entry) = self.zip.by_name(name) else { return Ok(None) };
        crate::limits::read_archive_entry(entry).map(Some).map_err(|e| e.to_string())
    }

    fn style(&self, family: &str, name: &str) -> Option<&OdfStyle> {
        let key = (family.to_string(), name.to_string());
        self.auto.get(&key).or_else(|| self.named.get(&key))
    }

    /// The properties set directly (by automatic styles), and the named style underneath.
    fn direct(&self, family: &str, name: &str) -> (HashMap<String, String>, String) {
        let key = (family.to_string(), name.to_string());
        match self.auto.get(&key) {
            Some(s) => (s.properties.clone(), s.parent.clone()),
            None => (HashMap::new(), name.to_string()),
        }
    }

    fn apply_text(&self, run: &mut Run, p: &HashMap<String, String>) {
        let get = |k: &str| p.get(k).map(String::as_str);
        if let Some(v) = get("fo:font-weight") {
            run.bold = v == "bold" || v.parse::<i32>().is_ok_and(|w| w >= 600);
        }
        if let Some(v) = get("fo:font-style") {
            run.italic = v != "normal";
        }
        if let Some(v) = get("style:text-underline-style") {
            run.underline = v != "none";
        }
        if let Some(v) = get("style:text-line-through-style") {
            run.strikethrough = v != "none";
        }
        if let Some(v) = get("style:text-position") {
            let first = v.split_whitespace().next().unwrap_or("");
            let raise = first.trim_end_matches('%').parse::<f64>().unwrap_or(0.0);
            run.superscript = first == "super" || raise > 0.0;
            run.subscript = first == "sub" || raise < 0.0;
        }
        let face = get("style:font-name").map(|n| self.fonts.get(n).cloned().unwrap_or_else(|| n.to_string())).or_else(|| get("fo:font-family").map(str::to_string));
        if let Some(face) = face {
            let face = face.trim().trim_matches(['\'', '"']).to_string();
            run.font_face = (!face.is_empty()).then_some(face);
        }
        if let Some(size) = get("fo:font-size").and_then(length_twips) {
            run.font_size = Some((size as f64 / 10.0).round() as i32).filter(|v| *v > 0);
        }
        if let Some(c) = get("fo:color").filter(|c| c.starts_with('#')) {
            run.colour = Some(c.to_ascii_uppercase());
        }
        if let Some(c) = get("fo:background-color") {
            run.highlight = c.starts_with('#').then(|| c.to_ascii_uppercase());
        }
        if let Some(lang) = language_of(p) {
            run.lang = Some(lang);
        }
    }

    /// The runs of a paragraph, heading, span or link. Pictures found among them are returned as
    /// blocks with the number of runs that came before each.
    fn inline(&mut self, node: &HtmlNode, format: &Run, runs: &mut Vec<Run>, pictures: &mut Vec<(usize, Block)>) -> Result<(), String> {
        for c in children(node) {
            match c {
                HtmlNode::Text(t) => {
                    // Layout white space in the XML collapses to one space.
                    let mut text = String::new();
                    for ch in t.chars() {
                        if matches!(ch, ' ' | '\t' | '\r' | '\n') {
                            if !text.ends_with(' ') {
                                text.push(' ');
                            }
                        } else {
                            text.push(ch);
                        }
                    }
                    self.push(runs, format, &text);
                }
                HtmlNode::Element { name, .. } => match name.as_str() {
                    "s" => {
                        let n = attr_of(c, "text:c").and_then(|v| v.parse::<usize>().ok()).unwrap_or(1).min(10_000);
                        self.push(runs, format, &" ".repeat(n));
                    }
                    "tab" => self.push(runs, format, "\t"),
                    "line-break" => self.push(runs, format, "\n"),
                    "span" => {
                        let mut f = format.clone();
                        if let Some(style) = attr_of(c, "text:style-name") {
                            let (direct, named) = self.direct("text", style);
                            if let Some(s) = self.style("text", &named).filter(|_| !named.is_empty()) {
                                let display = s.display.clone();
                                // (The programs' own link, note and default styles are not ones the writer chose.)
                                const OWN: [&str; 8] = ["Default Paragraph Font", "Footnote Reference", "Endnote Reference", "Footnote anchor", "Endnote anchor", "Hyperlink", "Internet link", "Visited Internet Link"];
                                if !OWN.iter().any(|o| o.eq_ignore_ascii_case(&display)) {
                                    self.used_styles.insert(("text".into(), named.clone()));
                                    f.char_style = Some(display);
                                }
                            }
                            self.apply_text(&mut f, &direct);
                        }
                        self.inline(c, &f, runs, pictures)?;
                    }
                    "a" => {
                        let mut f = format.clone();
                        f.link = attr_of(c, "xlink:href").and_then(crate::safe_markup::safe_href);
                        self.inline(c, &f, runs, pictures)?;
                    }
                    "bookmark-start" => {
                        if let Some(n) = attr_of(c, "text:name").filter(|n| !n.starts_with('_')) {
                            self.open_bookmarks.push(n.to_string());
                        }
                    }
                    "bookmark-end" => {
                        if let Some(n) = attr_of(c, "text:name") {
                            self.open_bookmarks.retain(|b| b != n);
                        }
                    }
                    "annotation" => {
                        let id = format!("c{}", self.comments.len() + 1);
                        let value = |tag: &str| child(c, tag).map(element_value).unwrap_or_default();
                        let text = children(c).iter().filter(|p| matches!(name_of(p), "p" | "list")).map(element_value).collect::<Vec<_>>().join("\n");
                        self.comments.push(DocComment {
                            id: id.clone(),
                            author: value("creator"),
                            date: value("date"),
                            text,
                            resolved: attr_of(c, "loext:resolved") == Some("true"),
                        });
                        match attr_of(c, "office:name").filter(|n| self.ranged.contains(*n)) {
                            Some(n) => self.open_comments.push((n.to_string(), id)),
                            // A comment at a point: on the text from here to the paragraph's end.
                            None => self.open_comments.push((String::new(), id)),
                        }
                    }
                    "annotation-end" => {
                        if let Some(n) = attr_of(c, "office:name") {
                            self.open_comments.retain(|(name, _)| name != n);
                        }
                    }
                    "note" => {
                        let id = format!("n{}", self.notes.len() + 1);
                        let kind = if attr_of(c, "text:note-class") == Some("endnote") { "endnote" } else { "footnote" };
                        let marker = child(c, "note-citation").map(element_value).unwrap_or_default();
                        // The note's text, without the marks open around its marker.
                        let outer = (std::mem::take(&mut self.open_comments), std::mem::take(&mut self.open_bookmarks));
                        let mut body = Vec::new();
                        if let Some(b) = child(c, "note-body") {
                            for p in children(b).iter().filter(|p| matches!(name_of(p), "p" | "h")) {
                                if !body.is_empty() {
                                    self.push(&mut body, &Run::default(), "\n");
                                }
                                let base = self.paragraph_format(p);
                                self.inline(p, &base, &mut body, &mut Vec::new())?;
                            }
                        }
                        (self.open_comments, self.open_bookmarks) = outer;
                        // (An empty last paragraph is not part of the note's words.)
                        while let Some(last) = body.last_mut() {
                            let kept = last.text.trim_end_matches('\n').len();
                            last.text.truncate(kept);
                            if kept > 0 {
                                break;
                            }
                            body.pop();
                        }
                        self.notes.push(Note { id: id.clone(), kind: kind.to_string(), runs: body });
                        let f = Run { note_ref: Some(id), superscript: true, ..format.clone() };
                        self.push(runs, &f, &marker);
                    }
                    "frame" => self.frame(c, format, runs, pictures)?,
                    // Fields (page numbers, dates, references) hold their text.
                    "soft-page-break" | "change" | "change-start" | "change-end" => {}
                    _ => self.inline(c, format, runs, pictures)?,
                },
            }
        }
        Ok(())
    }

    fn push(&mut self, runs: &mut Vec<Run>, format: &Run, text: &str) {
        if text.is_empty() {
            return;
        }
        let mut run = format.clone();
        run.text = text.to_string();
        run.comment_id = self.open_comments.last().map(|c| c.1.clone());
        run.bookmark = self.open_bookmarks.last().cloned();
        match runs.last_mut() {
            Some(last) if last.note_ref.is_none() && run.note_ref.is_none() && last.math.is_none() && Run { text: String::new(), ..last.clone() } == Run { text: String::new(), ..run.clone() } => {
                last.text.push_str(text)
            }
            _ => runs.push(run),
        }
    }

    fn frame(&mut self, node: &HtmlNode, format: &Run, runs: &mut Vec<Run>, pictures: &mut Vec<(usize, Block)>) -> Result<(), String> {
        let alt = ["title", "desc"].iter().filter_map(|t| child(node, t)).map(element_value).find(|t| !t.is_empty());
        if let Some(object) = child(node, "object") {
            let mathml = match child(object, "math") {
                Some(_) => None,
                None => match attr_of(object, "xlink:href") {
                    Some(href) => {
                        let path = format!("{}/content.xml", href.trim_start_matches("./").trim_end_matches('/'));
                        self.part(&path)?.map(|b| String::from_utf8_lossy(&b).into_owned())
                    }
                    None => None,
                },
            };
            let mathml = mathml.and_then(|m| m.find("<math").or_else(|| m.find("<math:math")).map(|i| m[i..].replace("<math:", "<").replace("</math:", "</").replace("xmlns:math=", "xmlns=")));
            if let Some(m) = mathml.and_then(|m| crate::safe_markup::safe_mathml(&m)) {
                let text = crate::math::mathml_to_linear(&m).or_else(|| alt.clone()).unwrap_or_else(|| "equation".into());
                let f = Run { math: Some(m), ..format.clone() };
                self.push(runs, &f, &text);
                return Ok(());
            }
        }
        if let Some(image) = child(node, "image") {
            let href = attr_of(image, "xlink:href").unwrap_or("").trim_start_matches("./").to_string();
            let data = match self.part(&href)? {
                Some(d) => Some(d),
                None => child(image, "binary-data").and_then(|b| {
                    use base64::Engine as _;
                    let text: String = element_value(b).split_whitespace().collect();
                    base64::engine::general_purpose::STANDARD.decode(text).ok()
                }),
            };
            if let Some(data) = data.filter(|d| crate::safe_markup::looks_like_image(d)) {
                let (ext, _) = crate::html::image_ext_mime(&data, &href);
                let key = format!("images/odt{}.{ext}", self.images.len() + 1);
                self.images.insert(key.clone(), data);
                let pixels = |a: &str| attr_of(node, a).and_then(length_twips).map(|t| (t as f64 / 15.0).round() as i32).filter(|v| *v > 0);
                pictures.push((runs.len(), Block { block_kind: BlockType::Image, image_path: Some(key), image_alt: alt, image_width: pixels("svg:width"), image_height: pixels("svg:height"), ..Default::default() }));
                return Ok(());
            }
        }
        // A text box: its words.
        if let Some(text_box) = child(node, "text-box") {
            for p in children(text_box).iter().filter(|p| matches!(name_of(p), "p" | "h")) {
                let base = self.paragraph_format(p);
                self.inline(p, &base, runs, pictures)?;
            }
        }
        Ok(())
    }

    /// The character formatting a paragraph gives all its text directly.
    fn paragraph_format(&self, p: &HtmlNode) -> Run {
        let mut run = Run::default();
        if let Some(style) = attr_of(p, "text:style-name") {
            let (mut direct, _) = self.direct("paragraph", style);
            // (The language belongs to the paragraph, not to each run.)
            for k in ["fo:language", "fo:country", "style:rfc-language-tag"] {
                direct.remove(k);
            }
            self.apply_text(&mut run, &direct);
        }
        run
    }

    /// A paragraph or heading as blocks (a picture inside it is a block of its own). Returns
    /// whether it starts a new page.
    fn paragraph(&mut self, p: &HtmlNode, blocks: &mut Vec<Block>) -> Result<bool, String> {
        let style = attr_of(p, "text:style-name").unwrap_or("").to_string();
        let (direct, named) = self.direct("paragraph", &style);
        let mut block = Block::default();
        if name_of(p) == "h" {
            block.block_kind = BlockType::Heading;
            block.level = attr_of(p, "text:outline-level").and_then(|v| v.parse().ok()).unwrap_or(1).clamp(1, 6);
        }
        // Walk up the named styles for what kind of paragraph this is.
        let mut at = named.clone();
        for _ in 0..8 {
            let display = self.style("paragraph", &at).map(|s| s.display.as_str()).unwrap_or("");
            if at == "Quotations" || matches!(display, "Quotations" | "Quote") {
                block.block_kind = BlockType::Quote;
            } else if matches!(display, "Preformatted Text" | "Source Text" | "HTML Preformatted") {
                block.block_kind = BlockType::Code;
            }
            let Some(s) = self.style("paragraph", &at) else { break };
            at = s.parent.clone();
        }
        let standard = matches!(block.block_kind, BlockType::Quote | BlockType::Code)
            || matches!(named.as_str(), "" | "Standard" | "Text_20_body" | "Table_20_Contents" | "Table_20_Heading" | "Footnote" | "Endnote" | "Header" | "Footer" | "List_20_Paragraph")
            || named.starts_with("Heading");
        if !standard {
            if let Some(s) = self.style("paragraph", &named) {
                block.style = s.display.clone();
                self.used_styles.insert(("paragraph".into(), named.clone()));
            }
        }
        let get = |k: &str| direct.get(k).map(String::as_str);
        block.alignment = match get("fo:text-align") {
            Some("center") => "center".into(),
            Some("end" | "right") => "right".into(),
            Some("justify") => "justify".into(),
            _ => block.alignment,
        };
        let twips = |k: &str| get(k).and_then(length_twips).unwrap_or(0);
        block.indent_left = twips("fo:margin-left");
        block.indent_right = twips("fo:margin-right");
        block.indent_first = twips("fo:text-indent");
        block.space_before = twips("fo:margin-top");
        block.space_after = twips("fo:margin-bottom");
        if let Some(percent) = get("fo:line-height").and_then(|v| v.strip_suffix('%')).and_then(|v| v.parse::<f64>().ok()) {
            if percent > 0.0 && percent < 2000.0 && (percent - 100.0).abs() > 0.5 {
                block.line_spacing = (percent * 2.4).round() as i32;
            }
        }
        if get("style:writing-mode") == Some("rl-tb") {
            block.direction = Some("rtl".into());
        }
        block.lang = language_of(&direct);
        let page_break = get("fo:break-before") == Some("page");

        let format = self.paragraph_format(p);
        let mut runs = Vec::new();
        let mut pictures = Vec::new();
        self.inline(p, &format, &mut runs, &mut pictures)?;
        // A comment at a point ends with its paragraph.
        self.open_comments.retain(|(name, _)| !name.is_empty());
        if pictures.is_empty() {
            block.runs = runs;
            blocks.push(block);
        } else {
            let mut from = 0;
            for (at, picture) in pictures {
                if at > from {
                    blocks.push(Block { runs: runs[from..at].to_vec(), ..block.clone() });
                    from = at;
                }
                blocks.push(Block { alignment: block.alignment.clone(), ..picture });
            }
            if from < runs.len() {
                blocks.push(Block { runs: runs[from..].to_vec(), ..block });
            }
        }
        Ok(page_break)
    }

    fn list(&mut self, node: &HtmlNode, style: &str, depth: usize, pages: &mut Vec<Vec<Block>>) -> Result<(), String> {
        let style = attr_of(node, "text:style-name").unwrap_or(style).to_string();
        let level = self.lists.get(&style).and_then(|l| l.get(depth - 1)).cloned().unwrap_or_default();
        let carries_on = attr_of(node, "text:continue-numbering") == Some("true") || attr_of(node, "text:continue-list").is_some();
        let count_key = format!("{style}/{depth}");
        let mut start = if carries_on { self.list_counts.get(&count_key).copied().unwrap_or(level.start.max(1)) } else { level.start.max(1) };
        let mut counted = 0;
        for item in children(node).iter().filter(|c| matches!(name_of(c), "list-item" | "list-header")) {
            if let Some(v) = attr_of(item, "text:start-value").and_then(|v| v.parse().ok()) {
                if counted == 0 {
                    start = v;
                }
            }
            counted += 1;
            let mut first = true;
            for c in children(item) {
                match name_of(c) {
                    "p" | "h" => {
                        let mut blocks = Vec::new();
                        if self.paragraph(c, &mut blocks)? {
                            pages.push(Vec::new());
                        }
                        for b in &mut blocks {
                            if first && matches!(b.block_kind, BlockType::Paragraph | BlockType::Quote | BlockType::Code) {
                                b.block_kind = BlockType::List;
                                b.level = depth as i32;
                                b.is_ordered = !level.format.is_empty();
                                b.list_style = match level.format.as_str() {
                                    "" => "bullet",
                                    "a" => "lcletter",
                                    "A" => "ucletter",
                                    "i" => "lcroman",
                                    "I" => "ucroman",
                                    _ => "arabic",
                                }
                                .into();
                                // Only a list's first item says where it starts.
                                b.list_start = if counted == 1 { start } else { 1 };
                                b.indent_left = 0;
                                b.indent_first = 0;
                                first = false;
                            }
                        }
                        if let Some(page) = pages.last_mut() {
                            page.extend(blocks);
                        }
                    }
                    "list" => self.list(c, &style, (depth + 1).min(10), pages)?,
                    "table" => {
                        let table = self.table(c)?;
                        if let Some(page) = pages.last_mut() {
                            page.push(table);
                        }
                    }
                    _ => {}
                }
            }
        }
        self.list_counts.insert(count_key, start + counted);
        Ok(())
    }

    fn table(&mut self, node: &HtmlNode) -> Result<Block, String> {
        let mut block = Block { block_kind: BlockType::Table, ..Default::default() };
        let mut rows = Vec::new();
        let mut cells: Vec<Vec<CellProps>> = Vec::new();
        let mut widths = Vec::new();
        let mut borderless = None;
        if let Some(style) = attr_of(node, "table:style-name") {
            let p = self.style("table", style).map(|s| s.properties.clone()).unwrap_or_default();
            block.table_align = p.get("table:align").filter(|a| *a == "center" || *a == "right").cloned();
        }
        block.table_first_column_header = attr_of(node, "table:use-first-column-styles") == Some("true");
        block.table_title = child(node, "title").map(element_value).filter(|t| !t.is_empty());
        block.table_description = child(node, "desc").map(element_value).filter(|t| !t.is_empty());
        // Rows and columns may be wrapped in groups.
        let mut stack: Vec<(&HtmlNode, bool)> = children(node).iter().rev().map(|c| (c, false)).collect();
        while let Some((n, header)) = stack.pop() {
            match name_of(n) {
                "table-column" => {
                    let repeat = attr_of(n, "table:number-columns-repeated").and_then(|v| v.parse::<usize>().ok()).unwrap_or(1).clamp(1, 1000);
                    let width = attr_of(n, "table:style-name").and_then(|s| self.style("table-column", s)).and_then(|s| s.properties.get("style:column-width")).and_then(|v| length_twips(v)).unwrap_or(0);
                    widths.extend(std::iter::repeat_n(width, repeat.min(1000usize.saturating_sub(widths.len()))));
                }
                "table-row" => {
                    if header && rows.len() == block.table_header_rows as usize {
                        block.table_header_rows += 1;
                    }
                    let mut row = Vec::new();
                    let mut row_props = Vec::new();
                    for cell in children(n).iter().filter(|c| name_of(c) == "table-cell") {
                        let span = |a: &str| attr_of(cell, a).and_then(|v| v.parse::<i32>().ok()).unwrap_or(1).clamp(1, 10_000);
                        let mut props = CellProps { col_span: span("table:number-columns-spanned"), row_span: span("table:number-rows-spanned"), ..Default::default() };
                        if let Some(s) = attr_of(cell, "table:style-name").and_then(|s| self.style("table-cell", s)) {
                            if let Some(c) = s.properties.get("fo:background-color").and_then(|c| c.strip_prefix('#')) {
                                props.shade = c.to_ascii_uppercase();
                            }
                            if let Some(v) = s.properties.get("style:vertical-align").filter(|v| *v == "middle" || *v == "bottom") {
                                props.valign = v.clone();
                            }
                            let bordered = s.properties.iter().any(|(k, v)| k.starts_with("fo:border") && v != "none");
                            borderless = Some(borderless.unwrap_or(true) && !bordered);
                        }
                        let mut pages = vec![Vec::new()];
                        self.body(cell, &mut pages)?;
                        row.push(pages.concat());
                        row_props.push(props);
                    }
                    rows.push(row);
                    cells.push(row_props);
                }
                other => {
                    let header = header || other == "table-header-rows";
                    if matches!(other, "table-header-rows" | "table-rows" | "table-row-group" | "table-columns" | "table-column-group" | "table-header-columns") {
                        stack.extend(children(n).iter().rev().map(|c| (c, header)));
                    }
                }
            }
        }
        block.table_no_borders = borderless == Some(true);
        if cells.iter().flatten().any(|c| !c.is_plain()) {
            block.table_cells = Some(cells);
        }
        if widths.iter().any(|w| *w > 0) {
            block.table_col_widths = Some(widths);
        }
        block.table_rows = Some(rows);
        Ok(block)
    }

    /// The block content of the text body, a cell, a section or a header.
    fn body(&mut self, node: &HtmlNode, pages: &mut Vec<Vec<Block>>) -> Result<(), String> {
        for c in children(node) {
            match name_of(c) {
                "p" | "h" => {
                    let mut blocks = Vec::new();
                    if self.paragraph(c, &mut blocks)? && pages.iter().any(|p| !p.is_empty()) {
                        pages.push(Vec::new());
                    }
                    if let Some(page) = pages.last_mut() {
                        page.extend(blocks);
                    }
                }
                "list" => self.list(c, "", 1, pages)?,
                "table" => {
                    let breaks = attr_of(c, "table:style-name").and_then(|s| self.style("table", s)).is_some_and(|s| s.properties.get("fo:break-before").map(String::as_str) == Some("page"));
                    if breaks && pages.iter().any(|p| !p.is_empty()) {
                        pages.push(Vec::new());
                    }
                    let table = self.table(c)?;
                    if let Some(page) = pages.last_mut() {
                        page.push(table);
                    }
                }
                "section" | "table-of-content" | "index-body" | "index-title" | "alphabetical-index" | "bibliography" | "user-index" | "illustration-index" | "table-index" | "numbered-paragraph" => self.body(c, pages)?,
                "frame" => {
                    let mut runs = Vec::new();
                    let mut pictures = Vec::new();
                    self.frame(c, &Run::default(), &mut runs, &mut pictures)?;
                    if let Some(page) = pages.last_mut() {
                        if !runs.is_empty() {
                            page.push(Block { runs, ..Default::default() });
                        }
                        page.extend(pictures.into_iter().map(|p| p.1));
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// Reads a part's font declarations, styles and list styles, into the named or automatic maps.
    fn styles(&mut self, root: &HtmlNode, automatic_too: bool) {
        if let Some(decls) = child(root, "font-face-decls") {
            for f in children(decls) {
                if let (Some(n), Some(family)) = (attr_of(f, "style:name"), attr_of(f, "svg:font-family")) {
                    self.fonts.insert(n.to_string(), family.to_string());
                }
            }
        }
        for (section, automatic) in [("styles", false), ("automatic-styles", true)] {
            if automatic && !automatic_too {
                continue;
            }
            let Some(s) = child(root, section) else { continue };
            for n in children(s) {
                let Some(name) = attr_of(n, "style:name") else { continue };
                match name_of(n) {
                    "style" => {
                        let style = read_style(n, name);
                        let key = (style.family.clone(), name.to_string());
                        if automatic {
                            self.auto.insert(key, style);
                        } else {
                            self.named.insert(key, style);
                        }
                    }
                    "list-style" => {
                        let mut levels = vec![ListLevel::default(); 10];
                        for l in children(n) {
                            let Some(at) = attr_of(l, "text:level").and_then(|v| v.parse::<usize>().ok()).filter(|v| (1..=10).contains(v)) else { continue };
                            if name_of(l) == "list-level-style-number" {
                                levels[at - 1] = ListLevel {
                                    format: attr_of(l, "style:num-format").unwrap_or("1").to_string(),
                                    start: attr_of(l, "text:start-value").and_then(|v| v.parse().ok()).unwrap_or(1),
                                };
                            }
                        }
                        self.lists.insert(name.to_string(), levels);
                    }
                    _ => {}
                }
            }
        }
    }
}

fn language_of(p: &HashMap<String, String>) -> Option<String> {
    if let Some(tag) = p.get("style:rfc-language-tag") {
        return Some(tag.clone());
    }
    let language = p.get("fo:language").filter(|l| *l != "none" && *l != "zxx")?;
    Some(match p.get("fo:country").filter(|c| *c != "none") {
        Some(country) => format!("{language}-{country}"),
        None => language.clone(),
    })
}

fn parse_part(bytes: &[u8]) -> Result<HtmlNode, String> {
    parse_ordered(bytes).map_err(|e| format!("the document's XML is not readable: {e}"))
}

pub fn read_odt(bytes: &[u8], fallback_title: &str) -> Result<Document, String> {
    let zip = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|e| format!("not an OpenDocument file: {e}"))?;
    crate::limits::begin_archive();
    crate::limits::check_entry_count(zip.len()).map_err(|e| e.to_string())?;
    let mut r = Reader {
        zip,
        named: HashMap::new(),
        auto: HashMap::new(),
        lists: HashMap::new(),
        fonts: HashMap::new(),
        images: HashMap::new(),
        notes: Vec::new(),
        comments: Vec::new(),
        open_comments: Vec::new(),
        ranged: HashSet::new(),
        open_bookmarks: Vec::new(),
        list_counts: HashMap::new(),
        used_styles: HashSet::new(),
    };
    let content_bytes = r.part("content.xml")?.ok_or_else(|| match r.part("META-INF/manifest.xml") {
        Ok(Some(_)) => "this OpenDocument file has no text, or it is protected with a password".to_string(),
        _ => "not an OpenDocument file: it has no content.xml".to_string(),
    })?;
    // An encrypted file's parts are not XML; its manifest says so.
    if r.part("META-INF/manifest.xml")?.is_some_and(|m| String::from_utf8_lossy(&m).contains("encryption-data")) {
        return Err("This document is protected with a password. Remove the password in the program that made it, then open it again.".into());
    }
    let content = parse_part(&content_bytes)?;
    let mut doc = Document { styles: crate::builtin_styles::create_default(), ..Default::default() };

    // styles.xml first: the named styles, then the page and its headers and footers.
    if let Some(bytes) = r.part("styles.xml")? {
        let styles = parse_part(&bytes)?;
        r.styles(&styles, true);
        if let Some(layout) = child(&styles, "automatic-styles").and_then(|a| child(a, "page-layout")).and_then(|p| child(p, "page-layout-properties")) {
            let set = |value: &mut i32, name: &str| {
                if let Some(v) = attr_of(layout, name).and_then(length_twips).filter(|v| *v >= 0) {
                    *value = v;
                }
            };
            let l = &mut doc.page_layout;
            set(&mut l.width, "fo:page-width");
            set(&mut l.height, "fo:page-height");
            set(&mut l.margin_top, "fo:margin-top");
            set(&mut l.margin_bottom, "fo:margin-bottom");
            set(&mut l.margin_left, "fo:margin-left");
            set(&mut l.margin_right, "fo:margin-right");
            l.landscape = attr_of(layout, "style:print-orientation") == Some("landscape");
            let near = |a: i32, b: i32| (a - b).abs() < 30;
            let (w, h) = if l.landscape { (l.height, l.width) } else { (l.width, l.height) };
            l.paper_size = match (w, h) {
                (w, h) if near(w, 11906) && near(h, 16838) => "A4",
                (w, h) if near(w, 12240) && near(h, 15840) => "Letter",
                (w, h) if near(w, 12240) && near(h, 20160) => "Legal",
                _ => "Custom",
            }
            .into();
        }
        if let Some(master) = child(&styles, "master-styles").and_then(|m| child(m, "master-page")) {
            let part = |r: &mut Reader, name: &str| -> Result<Option<Vec<Block>>, String> {
                let Some(node) = child(master, name) else { return Ok(None) };
                let mut pages = vec![Vec::new()];
                r.body(node, &mut pages)?;
                Ok(Some(pages.concat()))
            };
            let hf = &mut doc.header_footer;
            hf.header = part(&mut r, "header")?.unwrap_or_default();
            hf.footer = part(&mut r, "footer")?.unwrap_or_default();
            let (eh, ef) = (part(&mut r, "header-left")?, part(&mut r, "footer-left")?);
            hf.different_even = eh.is_some() || ef.is_some();
            hf.even_header = eh.unwrap_or_default();
            hf.even_footer = ef.unwrap_or_default();
            let (fh, ff) = (part(&mut r, "header-first")?, part(&mut r, "footer-first")?);
            hf.different_first = fh.is_some() || ff.is_some();
            hf.first_header = fh.unwrap_or_default();
            hf.first_footer = ff.unwrap_or_default();
        }
        // The content's automatic styles use the same names as these.
        r.auto.clear();
        r.lists.clear();
        if let Some(lang) = child(&styles, "styles")
            .and_then(|s| children(s).iter().find(|d| name_of(d) == "default-style" && attr_of(d, "style:family") == Some("paragraph")))
            .map(|d| read_style(d, ""))
            .and_then(|s| language_of(&s.properties))
        {
            doc.metadata.lang = lang;
        }
        r.styles(&styles, false);
    }
    r.styles(&content, true);

    let text = child(&content, "body").and_then(|b| child(b, "text")).ok_or("this file is not a text document")?;
    let mut stack = vec![text];
    while let Some(n) = stack.pop() {
        if name_of(n) == "annotation-end" {
            if let Some(name) = attr_of(n, "office:name") {
                r.ranged.insert(name.to_string());
            }
        }
        stack.extend(children(n));
    }
    let mut pages = vec![Vec::new()];
    r.body(text, &mut pages)?;
    doc.pages = pages.into_iter().enumerate().map(|(i, blocks)| Page { number: i as i32 + 1, blocks, ..Default::default() }).collect();

    // The named styles the text uses.
    for (family, name) in &r.used_styles {
        let Some(s) = r.named.get(&(family.clone(), name.clone())) else { continue };
        if doc.styles.contains_key(&s.display) {
            continue;
        }
        let mut run = Run::default();
        r.apply_text(&mut run, &s.properties);
        let get = |k: &str| s.properties.get(k).map(String::as_str);
        let style = Style {
            name: s.display.clone(),
            style_type: if family == "text" { "character".into() } else { "paragraph".into() },
            bold: run.bold.then_some(true),
            italic: run.italic.then_some(true),
            underline: run.underline.then_some(true),
            font_face: run.font_face,
            font_size: run.font_size,
            colour: run.colour,
            alignment: match get("fo:text-align") {
                Some("center") => Some("center".into()),
                Some("end" | "right") => Some("right".into()),
                Some("justify") => Some("justify".into()),
                _ => None,
            },
            space_before: get("fo:margin-top").and_then(length_twips),
            space_after: get("fo:margin-bottom").and_then(length_twips),
            ..Default::default()
        };
        doc.styles.insert(s.display.clone(), style);
    }

    doc.metadata.title = fallback_title.to_string();
    if let Some(bytes) = r.part("meta.xml")? {
        if let Some(meta) = child(&parse_part(&bytes)?, "meta") {
            let value = |tag: &str| child(meta, tag).map(element_value).filter(|v| !v.trim().is_empty());
            if let Some(v) = value("title") {
                doc.metadata.title = v;
            }
            doc.metadata.author = value("initial-creator").or_else(|| value("creator")).unwrap_or_default();
            doc.metadata.subject = value("subject").unwrap_or_default();
            doc.metadata.keywords = value("keyword").unwrap_or_default();
            doc.metadata.description = value("description").unwrap_or_default();
            if let Some(v) = value("language") {
                doc.metadata.lang = v;
            }
        }
    }
    doc.image_data = r.images;
    doc.notes = r.notes;
    doc.comments = r.comments;
    Ok(doc)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A file the way LibreOffice writes one: indented XML, formatting in automatic styles over
    /// named ones, a list carried on after a paragraph, a section and a point comment.
    #[test]
    fn reads_a_libreoffice_style_file() {
        let content = format!(
            "{DECL}<office:document-content{NS}><office:automatic-styles>\
             <style:style style:name=\"P1\" style:family=\"paragraph\" style:parent-style-name=\"Text_20_body\"><style:text-properties fo:font-weight=\"bold\"/></style:style>\
             <style:style style:name=\"T1\" style:family=\"text\"><style:text-properties fo:color=\"#ff0000\"/></style:style>\
             <text:list-style style:name=\"L1\"><text:list-level-style-number text:level=\"1\" style:num-format=\"1\"/></text:list-style>\
             </office:automatic-styles><office:body><office:text>\n\
             <text:p text:style-name=\"P1\">All bold <text:span text:style-name=\"T1\">red</text:span><text:s text:c=\"2\"/>end</text:p>\n\
             <text:list text:style-name=\"L1\">\n <text:list-item>\n  <text:p>one</text:p>\n </text:list-item>\n</text:list>\n\
             <text:p>between</text:p>\n\
             <text:list text:style-name=\"L1\" text:continue-numbering=\"true\"><text:list-item><text:p>two</text:p></text:list-item></text:list>\n\
             <text:section text:name=\"s\"><text:p>in a section<office:annotation><dc:creator>Al</dc:creator><text:p>why</text:p></office:annotation> here</text:p></text:section>\n\
             </office:text></office:body></office:document-content>"
        );
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        zip.start_file("content.xml", zip::write::SimpleFileOptions::default()).unwrap();
        zip.write_all(content.as_bytes()).unwrap();
        let doc = read_odt(&zip.finish().unwrap().into_inner(), "T").unwrap();
        let blocks = &doc.pages[0].blocks;
        let texts: Vec<String> = blocks.iter().map(|b| b.runs.iter().map(|r| r.text.as_str()).collect()).collect();
        assert_eq!(texts, ["All bold red  end", "one", "between", "two", "in a section here"]);
        assert!(blocks[0].runs.iter().all(|r| r.bold));
        assert_eq!(blocks[0].runs[1].colour.as_deref(), Some("#FF0000"));
        assert_eq!((blocks[1].is_ordered, blocks[1].list_start, blocks[3].list_start), (true, 1, 2));
        assert_eq!((doc.comments[0].author.as_str(), doc.comments[0].text.as_str()), ("Al", "why"));
        assert_eq!(blocks[4].runs[1].comment_id.as_deref(), Some("c1"));
    }
}
