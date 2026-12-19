//! Rust port of `legacy/ScanMaster.Core/Format/SmdxWriter.cs` /
//! `legacy/ScanMaster.Core/Format/SmdxReader.cs`: reads/writes .smdx archives (a ZIP
//! containing `document.xml` plus an `images/` folder).
//!
//! Element/attribute names and structure mirror the C# writer exactly
//! (`document > metadata, page-layout, styles, page*, notes?`, etc.) so a
//! `.smdx` file written by either implementation should be readable by the
//! other - see `xmltree.rs`'s doc comment for the one deliberate,
//! already-flagged simplification (namespace-unaware parsing).

use std::io::{Cursor, Write as _};

use quick_xml::events::{BytesDecl, BytesText, Event};
use quick_xml::writer::Writer;

use crate::dom::*;
use crate::xmltree::XmlNode;

#[derive(Debug)]
pub enum SmdxError {
    Xml(quick_xml::Error),
    Zip(zip::result::ZipError),
    Io(std::io::Error),
    Invalid(&'static str),
}

impl std::fmt::Display for SmdxError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SmdxError::Xml(e) => write!(f, "xml error: {e}"),
            SmdxError::Zip(e) => write!(f, "zip error: {e}"),
            SmdxError::Io(e) => write!(f, "io error: {e}"),
            SmdxError::Invalid(msg) => write!(f, "invalid .smdx: {msg}"),
        }
    }
}
impl std::error::Error for SmdxError {}
impl From<quick_xml::Error> for SmdxError {
    fn from(e: quick_xml::Error) -> Self {
        SmdxError::Xml(e)
    }
}
impl From<zip::result::ZipError> for SmdxError {
    fn from(e: zip::result::ZipError) -> Self {
        SmdxError::Zip(e)
    }
}
impl From<std::io::Error> for SmdxError {
    fn from(e: std::io::Error) -> Self {
        SmdxError::Io(e)
    }
}

// ---------------------------------------------------------------------------
// Public entry points
// ---------------------------------------------------------------------------

/// Writes `doc` as a complete .smdx archive (ZIP: `document.xml` + one entry
/// per `doc.image_data` key under the same relative path). Mirrors
/// `SmdxWriter.WriteStream`.
pub fn write_smdx(doc: &Document) -> Result<Vec<u8>, SmdxError> {
    let xml = document_to_xml_bytes(doc)?;

    let mut zip_buf = Cursor::new(Vec::new());
    {
        let mut zip = zip::ZipWriter::new(&mut zip_buf);
        let options: zip::write::SimpleFileOptions =
            zip::write::FileOptions::default().compression_method(zip::CompressionMethod::Deflated);

        zip.start_file("document.xml", options)?;
        zip.write_all(&xml)?;

        for (relative_path, data) in &doc.image_data {
            zip.start_file(relative_path, options)?;
            zip.write_all(data)?;
        }

        zip.finish()?;
    }
    Ok(zip_buf.into_inner())
}

/// Reads a complete .smdx archive back into a `Document`, including
/// `image_data` populated from the ZIP's `images/` entries. Mirrors
/// `SmdxReader.ReadStream`.
pub fn read_smdx(bytes: &[u8]) -> Result<Document, SmdxError> {
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes))?;
    crate::limits::begin_archive();
    crate::limits::check_entry_count(zip.len())?;

    let xml_bytes = {
        let entry = zip
            .by_name("document.xml")
            .map_err(|_| SmdxError::Invalid("document.xml not found in .smdx"))?;
        crate::limits::read_archive_entry(entry)?
    };

    let mut image_data = std::collections::HashMap::new();
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i)?;
        let name = entry.name()?.into_owned();
        if let Some(stripped) = name.strip_prefix("images/") {
            let _ = stripped; // key stays the full "images/..." path, matching C#'s entry.FullName
            let buf = crate::limits::read_archive_entry(&mut entry)?;
            image_data.insert(name, buf);
        }
    }

    let root = crate::xmltree::parse(&xml_bytes)?;
    let mut doc = parse_document(&root)?;
    doc.image_data = image_data;
    Ok(doc)
}

// ---------------------------------------------------------------------------
// Document -> XML bytes
// ---------------------------------------------------------------------------

pub fn document_to_xml_bytes(doc: &Document) -> std::io::Result<Vec<u8>> {
    let mut writer = Writer::new(Cursor::new(Vec::new()));
    writer.write_event(Event::Decl(BytesDecl::new("1.0", Some("utf-8"), None)))?;

    let attrs = [
        ("xmlns".to_string(), ns::DOC.to_string()),
        ("xmlns:ssml".to_string(), ns::SSML.to_string()),
    ];

    writer
        .create_element("document")
        .with_attributes(attrs.iter().map(|(k, v)| (k.as_str(), v.as_str())))
        .write_inner_content(|w| {
            write_metadata(w, &doc.metadata)?;
            write_page_layout(w, &doc.page_layout, "page-layout")?;
            write_styles(w, &doc.styles)?;
            for page in &doc.pages {
                write_page(w, page)?;
            }
            if !doc.notes.is_empty() {
                write_notes(w, &doc.notes)?;
            }
            if !doc.comments.is_empty() {
                w.create_element("comments").write_inner_content(|w| {
                    for c in &doc.comments {
                        w.create_element("comment")
                            .with_attributes([
                                ("id", c.id.as_str()),
                                ("author", c.author.as_str()),
                                ("date", c.date.as_str()),
                                ("resolved", if c.resolved { "true" } else { "false" }),
                            ])
                            .write_text_content(BytesText::new(&c.text))?;
                    }
                    Ok(())
                })?;
            }
            if !doc.header_footer.is_empty() {
                write_header_footer(w, &doc.header_footer)?;
            }
            Ok(())
        })?;

    Ok(writer.into_inner().into_inner())
}

fn write_header_footer<W: std::io::Write>(writer: &mut Writer<W>, hf: &HeaderFooter) -> std::io::Result<()> {
    let attrs = [
        ("different-even", hf.different_even.to_string()),
        ("different-first", hf.different_first.to_string()),
        ("header-distance", hf.header_distance.to_string()),
        ("footer-distance", hf.footer_distance.to_string()),
    ];
    writer
        .create_element("headers-footers")
        .with_attributes(attrs.iter().map(|(k, v)| (*k, v.as_str())))
        .write_inner_content(|w| {
            for (tag, blocks) in [
                ("header", &hf.header),
                ("footer", &hf.footer),
                ("even-header", &hf.even_header),
                ("even-footer", &hf.even_footer),
                ("first-header", &hf.first_header),
                ("first-footer", &hf.first_footer),
            ] {
                if !blocks.is_empty() {
                    write_block_container(w, tag, blocks)?;
                }
            }
            Ok(())
        })?;
    Ok(())
}

fn parse_header_footer(e: &XmlNode) -> HeaderFooter {
    let blocks = |tag: &str| e.child(tag).map(parse_blocks).unwrap_or_default();
    HeaderFooter {
        header: blocks("header"),
        footer: blocks("footer"),
        even_header: blocks("even-header"),
        even_footer: blocks("even-footer"),
        first_header: blocks("first-header"),
        first_footer: blocks("first-footer"),
        different_even: e.attr("different-even") == Some("true"),
        different_first: e.attr("different-first") == Some("true"),
        header_distance: attr_int(e, "header-distance", 720),
        footer_distance: attr_int(e, "footer-distance", 720),
    }
}

fn write_metadata<W: std::io::Write>(
    writer: &mut Writer<W>,
    m: &DocumentMetadata,
) -> std::io::Result<()> {
    writer
        .create_element("metadata")
        .write_inner_content(|w| {
            write_text_el(w, "title", &m.title)?;
            write_text_el(w, "author", &m.author)?;
            write_text_el(w, "subject", &m.subject)?;
            write_text_el(w, "keywords", &m.keywords)?;
            write_text_el(w, "description", &m.description)?;
            write_text_el(w, "lang", &m.lang)?;
            write_text_el(w, "created-at", &m.created_at)?;
            write_text_el(w, "modified-at", &m.modified_at)?;
            write_text_el(w, "publisher", &m.publisher)?;
            write_text_el(w, "isbn", &m.isbn)?;
            write_text_el(w, "publication-date", &m.publication_date)?;
            if m.nimas != Default::default() {
                write_text_el(w, "nimas", &serde_json::to_string(&m.nimas).unwrap_or_default())?;
            }
            Ok(())
        })?;
    Ok(())
}

fn write_text_el<W: std::io::Write>(
    writer: &mut Writer<W>,
    local_name: &str,
    value: &str,
) -> std::io::Result<()> {
    if value.is_empty() {
        return Ok(());
    }
    writer
        .create_element(local_name)
        .write_text_content(BytesText::new(value))?;
    Ok(())
}

fn write_page_layout<W: std::io::Write>(
    writer: &mut Writer<W>,
    l: &PageLayout,
    tag: &str,
) -> std::io::Result<()> {
    let mut attrs: Vec<(String, String)> = vec![
        ("paper-size".to_string(), l.paper_size.clone()),
        ("width".to_string(), l.width.to_string()),
        ("height".to_string(), l.height.to_string()),
        ("margin-top".to_string(), l.margin_top.to_string()),
        ("margin-bottom".to_string(), l.margin_bottom.to_string()),
        ("margin-left".to_string(), l.margin_left.to_string()),
        ("margin-right".to_string(), l.margin_right.to_string()),
    ];
    if l.landscape {
        attrs.push(("landscape".to_string(), "true".to_string()));
    }
    attrs.push(("columns".to_string(), l.columns.to_string()));
    attrs.push(("column-gap".to_string(), l.column_gap.to_string()));

    writer
        .create_element(tag)
        .with_attributes(attrs.iter().map(|(k, v)| (k.as_str(), v.as_str())))
        .write_empty()?;
    Ok(())
}

fn write_styles<W: std::io::Write>(
    writer: &mut Writer<W>,
    styles: &std::collections::HashMap<String, Style>,
) -> std::io::Result<()> {
    writer
        .create_element("styles")
        .write_inner_content(|w| {
            for s in styles.values() {
                write_style(w, s)?;
            }
            Ok(())
        })?;
    Ok(())
}

fn write_style<W: std::io::Write>(writer: &mut Writer<W>, s: &Style) -> std::io::Result<()> {
    let mut attrs: Vec<(String, String)> = vec![("name".to_string(), s.name.clone())];
    if let Some(v) = &s.based_on {
        attrs.push(("based-on".to_string(), v.clone()));
    }
    if s.style_type != "paragraph" {
        attrs.push(("style-type".to_string(), s.style_type.clone()));
    }
    if let Some(v) = &s.linked_style {
        attrs.push(("linked-style".to_string(), v.clone()));
    }
    if s.hidden {
        attrs.push(("hidden".to_string(), "true".to_string()));
    }
    if !s.quick_style {
        attrs.push(("quick-style".to_string(), "false".to_string()));
    }
    push_bool_opt(&mut attrs, "bold", s.bold);
    push_bool_opt(&mut attrs, "italic", s.italic);
    push_bool_opt(&mut attrs, "underline", s.underline);
    push_str_opt(&mut attrs, "font-face", &s.font_face);
    push_int_opt(&mut attrs, "font-size", s.font_size);
    push_str_opt(&mut attrs, "colour", &s.colour);
    push_str_opt(&mut attrs, "alignment", &s.alignment);
    push_int_opt(&mut attrs, "space-before", s.space_before);
    push_int_opt(&mut attrs, "space-after", s.space_after);
    push_int_opt(&mut attrs, "line-spacing", s.line_spacing);
    push_int_opt(&mut attrs, "indent-left", s.indent_left);
    push_int_opt(&mut attrs, "indent-right", s.indent_right);
    push_int_opt(&mut attrs, "indent-first", s.indent_first);

    writer
        .create_element("style")
        .with_attributes(attrs.iter().map(|(k, v)| (k.as_str(), v.as_str())))
        .write_empty()?;
    Ok(())
}

fn write_page<W: std::io::Write>(writer: &mut Writer<W>, p: &Page) -> std::io::Result<()> {
    let mut attrs: Vec<(String, String)> = vec![
        ("number".to_string(), p.number.to_string()),
        ("number-format".to_string(), p.number_format.clone()),
    ];
    push_int_opt(&mut attrs, "number-start", p.number_start);
    push_str_opt(&mut attrs, "image-path", &p.image_path);
    push_str_opt(&mut attrs, "image-alt", &p.image_alt);
    push_str_opt(&mut attrs, "lang", &p.lang);
    push_str_opt(&mut attrs, "direction", &p.direction);
    if p.own_header_footer {
        attrs.push(("own-header-footer".to_string(), "true".to_string()));
    }

    writer
        .create_element("page")
        .with_attributes(attrs.iter().map(|(k, v)| (k.as_str(), v.as_str())))
        .write_inner_content(|w| {
            if let Some(layout) = &p.layout {
                write_page_layout(w, layout, "page-layout")?;
            }
            if !p.header.is_empty() {
                write_block_container(w, "header", &p.header)?;
            }
            if !p.footer.is_empty() {
                write_block_container(w, "footer", &p.footer)?;
            }
            for b in &p.blocks {
                write_block(w, b)?;
            }
            Ok(())
        })?;
    Ok(())
}

fn write_block_container<W: std::io::Write>(
    writer: &mut Writer<W>,
    tag: &str,
    blocks: &[Block],
) -> std::io::Result<()> {
    writer
        .create_element(tag)
        .write_inner_content(|w| {
            for b in blocks {
                write_block(w, b)?;
            }
            Ok(())
        })?;
    Ok(())
}

fn block_tag(kind: BlockType) -> &'static str {
    match kind {
        BlockType::Paragraph => "paragraph",
        BlockType::Heading => "heading",
        BlockType::List => "list",
        BlockType::Code => "code",
        BlockType::Quote => "quote",
        BlockType::Image => "image",
        BlockType::Table => "table",
        BlockType::Break => "break",
    }
}

fn write_block<W: std::io::Write>(writer: &mut Writer<W>, b: &Block) -> std::io::Result<()> {
    let mut attrs: Vec<(String, String)> = vec![
        ("style".to_string(), b.style.clone()),
        ("alignment".to_string(), b.alignment.clone()),
    ];
    if b.level > 0 {
        attrs.push(("level".to_string(), b.level.to_string()));
    }
    if b.indent_left != 0 {
        attrs.push(("indent-left".to_string(), b.indent_left.to_string()));
    }
    if b.indent_right != 0 {
        attrs.push(("indent-right".to_string(), b.indent_right.to_string()));
    }
    if b.indent_first != 0 {
        attrs.push(("indent-first".to_string(), b.indent_first.to_string()));
    }
    if b.space_before != 0 {
        attrs.push(("space-before".to_string(), b.space_before.to_string()));
    }
    if b.space_after != 0 {
        attrs.push(("space-after".to_string(), b.space_after.to_string()));
    }
    if b.line_spacing != 0 {
        attrs.push(("line-spacing".to_string(), b.line_spacing.to_string()));
    }
    push_str_opt(&mut attrs, "lang", &b.lang);
    push_str_opt(&mut attrs, "direction", &b.direction);

    if b.block_kind == BlockType::List {
        if b.is_ordered {
            attrs.push(("ordered".to_string(), "true".to_string()));
        }
        if b.list_style != "bullet" {
            attrs.push(("list-style".to_string(), b.list_style.clone()));
        }
        if b.list_start != 1 {
            attrs.push(("list-start".to_string(), b.list_start.to_string()));
        }
    }

    if b.block_kind == BlockType::Image {
        push_str_opt(&mut attrs, "image-path", &b.image_path);
        push_str_opt(&mut attrs, "image-alt", &b.image_alt);
        push_int_opt(&mut attrs, "image-width", b.image_width);
        push_int_opt(&mut attrs, "image-height", b.image_height);
        push_str_opt(&mut attrs, "image-purpose", &b.image_purpose);
    }

    if b.block_kind == BlockType::Break {
        attrs.push(("break-type".to_string(), b.break_type.clone()));
    }

    if b.block_kind == BlockType::Table && b.table_header_rows > 0 {
        attrs.push(("header-rows".to_string(), b.table_header_rows.to_string()));
    }
    if b.block_kind == BlockType::Table {
        if let Some(t) = b.table_title.as_deref().filter(|t| !t.is_empty()) {
            attrs.push(("table-title".to_string(), t.to_string()));
        }
        if let Some(d) = b.table_description.as_deref().filter(|d| !d.is_empty()) {
            attrs.push(("table-description".to_string(), d.to_string()));
        }
        if b.table_first_column_header {
            attrs.push(("first-column-header".to_string(), "1".to_string()));
        }
        if let Some(w) = b.table_col_widths.as_ref().filter(|w| w.iter().any(|x| *x > 0)) {
            attrs.push(("col-widths".to_string(), w.iter().map(i32::to_string).collect::<Vec<_>>().join(",")));
        }
        if let Some(a) = b.table_align.as_deref().filter(|a| !a.is_empty()) {
            attrs.push(("table-align".to_string(), a.to_string()));
        }
        if b.table_no_borders {
            attrs.push(("no-borders".to_string(), "1".to_string()));
        }
    }

    writer
        .create_element(block_tag(b.block_kind))
        .with_attributes(attrs.iter().map(|(k, v)| (k.as_str(), v.as_str())))
        .write_inner_content(|w| {
            if b.block_kind == BlockType::Table {
                if let Some(rows) = &b.table_rows {
                    for (ri, row) in rows.iter().enumerate() {
                        w.create_element("tr")
                            .write_inner_content(|w| {
                                for (ci, cell) in row.iter().enumerate() {
                                    let props = b.cell_props(ri, ci);
                                    let (cs, rs) = (props.col_span.to_string(), props.row_span.to_string());
                                    let mut cell_attrs: Vec<(&str, &str)> = Vec::new();
                                    if props.col_span > 1 {
                                        cell_attrs.push(("colspan", cs.as_str()));
                                    }
                                    if props.row_span > 1 {
                                        cell_attrs.push(("rowspan", rs.as_str()));
                                    }
                                    if !props.valign.is_empty() {
                                        cell_attrs.push(("valign", props.valign.as_str()));
                                    }
                                    if !props.shade.is_empty() {
                                        cell_attrs.push(("shade", props.shade.as_str()));
                                    }
                                    w.create_element("td")
                                        .with_attributes(cell_attrs)
                                        .write_inner_content(|w| {
                                            for cb in cell {
                                                write_block(w, cb)?;
                                            }
                                            Ok(())
                                        })?;
                                }
                                Ok(())
                            })?;
                    }
                }
            }
            for run in &b.runs {
                write_run(w, run)?;
            }
            Ok(())
        })?;
    Ok(())
}

fn write_run<W: std::io::Write>(writer: &mut Writer<W>, r: &Run) -> std::io::Result<()> {
    let mut attrs: Vec<(String, String)> = Vec::new();
    push_str_opt(&mut attrs, "char-style", &r.char_style);
    // An equation is stored as MathML, an element of its own in the MathML namespace (an older
    // file kept it as the text of a `math` attribute, which is still read). MathML that does not
    // parse stays in the attribute rather than being lost.
    let math_xml = r.math.as_deref().and_then(|m| {
        let node = crate::xmltree::parse(m.as_bytes()).ok()?;
        (node.name == "math").then(|| node.to_xml_string(Some(MATHML_NS)))
    });
    if math_xml.is_none() {
        push_str_opt(&mut attrs, "math", &r.math);
    }
    push_str_opt(&mut attrs, "comment-id", &r.comment_id);
    push_str_opt(&mut attrs, "bookmark", &r.bookmark);
    push_str_opt(&mut attrs, "link", &r.link);
    push_str_opt(&mut attrs, "note-ref", &r.note_ref);
    if r.bold {
        attrs.push(("bold".to_string(), "true".to_string()));
    }
    if r.italic {
        attrs.push(("italic".to_string(), "true".to_string()));
    }
    if r.underline {
        attrs.push(("underline".to_string(), "true".to_string()));
    }
    if r.strikethrough {
        attrs.push(("strikethrough".to_string(), "true".to_string()));
    }
    if r.superscript {
        attrs.push(("superscript".to_string(), "true".to_string()));
    }
    if r.subscript {
        attrs.push(("subscript".to_string(), "true".to_string()));
    }
    push_str_opt(&mut attrs, "font-face", &r.font_face);
    push_int_opt(&mut attrs, "font-size", r.font_size);
    push_str_opt(&mut attrs, "colour", &r.colour);
    push_str_opt(&mut attrs, "highlight", &r.highlight);
    push_str_opt(&mut attrs, "lang", &r.lang);
    push_str_opt(&mut attrs, "direction", &r.direction);
    if let Some(tag) = &r.ssml_tag {
        attrs.push(("ssml-tag".to_string(), tag.clone()));
        if let Some(ssml_attrs) = &r.ssml_attrs {
            for (k, v) in ssml_attrs {
                attrs.push((format!("ssml-{k}"), v.clone()));
            }
        }
    }

    writer
        .create_element("run")
        .with_attributes(attrs.iter().map(|(k, v)| (k.as_str(), v.as_str())))
        .write_inner_content(|w| {
            w.write_event(Event::Text(BytesText::new(&r.text)))?;
            if let Some(xml) = &math_xml {
                w.get_mut().write_all(xml.as_bytes())?;
            }
            Ok(())
        })?;
    Ok(())
}

/// The namespace of MathML, which an equation's `<math>` element is in.
const MATHML_NS: &str = "http://www.w3.org/1998/Math/MathML";

fn write_notes<W: std::io::Write>(writer: &mut Writer<W>, notes: &[Note]) -> std::io::Result<()> {
    writer
        .create_element("notes")
        .write_inner_content(|w| {
            for n in notes {
                w.create_element("note")
                    .with_attributes([("id", n.id.as_str()), ("kind", n.kind.as_str())])
                    .write_inner_content(|w| {
                        for run in &n.runs {
                            write_run(w, run)?;
                        }
                        Ok(())
                    })?;
            }
            Ok(())
        })?;
    Ok(())
}

fn push_str_opt(attrs: &mut Vec<(String, String)>, name: &str, value: &Option<String>) {
    if let Some(v) = value {
        attrs.push((name.to_string(), v.clone()));
    }
}
fn push_int_opt(attrs: &mut Vec<(String, String)>, name: &str, value: Option<i32>) {
    if let Some(v) = value {
        attrs.push((name.to_string(), v.to_string()));
    }
}
fn push_bool_opt(attrs: &mut Vec<(String, String)>, name: &str, value: Option<bool>) {
    if let Some(v) = value {
        attrs.push((name.to_string(), if v { "true" } else { "false" }.to_string()));
    }
}

// ---------------------------------------------------------------------------
// XmlNode -> Document
// ---------------------------------------------------------------------------

pub fn parse_document(root: &XmlNode) -> Result<Document, SmdxError> {
    let metadata = root.child("metadata").map(parse_metadata).unwrap_or_default();
    let page_layout = root
        .child("page-layout")
        .map(parse_page_layout)
        .unwrap_or_default();
    let styles = root.child("styles").map(parse_styles).unwrap_or_else(crate::builtin_styles::create_default);

    let pages = root.children_named("page").map(parse_page).collect();
    let notes = root.child("notes").map(parse_notes).unwrap_or_default();
    let comments = root
        .child("comments")
        .map(|c| {
            c.children_named("comment")
                .map(|e| crate::dom::DocComment {
                    id: e.attr("id").unwrap_or_default().to_string(),
                    author: e.attr("author").unwrap_or_default().to_string(),
                    date: e.attr("date").unwrap_or_default().to_string(),
                    text: e.text.clone(),
                    resolved: e.attr("resolved") == Some("true"),
                })
                .collect()
        })
        .unwrap_or_default();
    let header_footer = root.child("headers-footers").map(parse_header_footer).unwrap_or_default();

    Ok(Document {
        metadata,
        page_layout,
        styles,
        pages,
        notes,
        comments,
        header_footer,
        ..Default::default()
    })
}

fn parse_notes(container: &XmlNode) -> Vec<Note> {
    container
        .children_named("note")
        .map(|ne| Note {
            id: ne.attr("id").unwrap_or_default().to_string(),
            kind: ne.attr("kind").unwrap_or("footnote").to_string(),
            runs: parse_runs(ne),
        })
        .collect()
}

fn parse_metadata(e: &XmlNode) -> DocumentMetadata {
    DocumentMetadata {
        title: e.child("title").map(|c| c.text.clone()).unwrap_or_default(),
        author: e.child("author").map(|c| c.text.clone()).unwrap_or_default(),
        subject: e.child("subject").map(|c| c.text.clone()).unwrap_or_default(),
        keywords: e.child("keywords").map(|c| c.text.clone()).unwrap_or_default(),
        description: e.child("description").map(|c| c.text.clone()).unwrap_or_default(),
        lang: e.child("lang").map(|c| c.text.clone()).unwrap_or_else(|| "en".to_string()),
        created_at: e.child("created-at").map(|c| c.text.clone()).unwrap_or_default(),
        modified_at: e.child("modified-at").map(|c| c.text.clone()).unwrap_or_default(),
        publisher: e.child("publisher").map(|c| c.text.clone()).unwrap_or_default(),
        isbn: e.child("isbn").map(|c| c.text.clone()).unwrap_or_default(),
        publication_date: e.child("publication-date").map(|c| c.text.clone()).unwrap_or_default(),
        nimas: e.child("nimas").and_then(|c| serde_json::from_str(&c.text).ok()).unwrap_or_default(),
    }
}

fn parse_page_layout(e: &XmlNode) -> PageLayout {
    PageLayout {
        paper_size: e.attr("paper-size").unwrap_or("A4").to_string(),
        width: attr_int(e, "width", 11906),
        height: attr_int(e, "height", 16838),
        margin_top: attr_int(e, "margin-top", 1440),
        margin_bottom: attr_int(e, "margin-bottom", 1440),
        margin_left: attr_int(e, "margin-left", 1800),
        margin_right: attr_int(e, "margin-right", 1800),
        landscape: attr_bool(e, "landscape"),
        columns: attr_int(e, "columns", 1),
        column_gap: attr_int(e, "column-gap", 720),
        gutter: 0,
        facing_pages: false,
    }
}

fn parse_styles(e: &XmlNode) -> std::collections::HashMap<String, Style> {
    let mut dict = crate::builtin_styles::create_default();
    for se in e.children_named("style") {
        let name = match se.attr("name") {
            Some(n) if !n.is_empty() => n.to_string(),
            _ => continue,
        };
        let mut style = Style {
            name: name.clone(),
            based_on: se.attr("based-on").map(str::to_string),
            style_type: se.attr("style-type").unwrap_or("paragraph").to_string(),
            linked_style: se.attr("linked-style").map(str::to_string),
            hidden: attr_bool(se, "hidden"),
            quick_style: se.attr("quick-style") != Some("false"),
            bold: attr_bool_opt(se, "bold"),
            italic: attr_bool_opt(se, "italic"),
            underline: attr_bool_opt(se, "underline"),
            font_face: se.attr("font-face").map(str::to_string),
            font_size: attr_int_opt(se, "font-size"),
            colour: se.attr("colour").map(str::to_string),
            alignment: se.attr("alignment").map(str::to_string),
            space_before: attr_int_opt(se, "space-before"),
            space_after: attr_int_opt(se, "space-after"),
            line_spacing: attr_int_opt(se, "line-spacing"),
            indent_left: attr_int_opt(se, "indent-left"),
            indent_right: attr_int_opt(se, "indent-right"),
            indent_first: attr_int_opt(se, "indent-first"),
        };
        crate::builtin_styles::repair_legacy_size(&mut style);
        dict.insert(name, style);
    }
    dict
}

fn parse_page(e: &XmlNode) -> Page {
    Page {
        number: attr_int(e, "number", 1),
        number_format: e.attr("number-format").unwrap_or("arabic").to_string(),
        number_start: attr_int_opt(e, "number-start"),
        layout: e.child("page-layout").map(parse_page_layout),
        image_path: e.attr("image-path").map(str::to_string),
        image_alt: e.attr("image-alt").map(str::to_string),
        lang: e.attr("lang").map(str::to_string),
        direction: e.attr("direction").map(str::to_string),
        header: e.child("header").map(parse_blocks).unwrap_or_default(),
        footer: e.child("footer").map(parse_blocks).unwrap_or_default(),
        own_header_footer: e.attr("own-header-footer") == Some("true"),
        blocks: parse_blocks(e),
    }
}

fn parse_blocks(container: &XmlNode) -> Vec<Block> {
    container
        .children
        .iter()
        .filter_map(parse_block)
        .collect()
}

fn block_kind_from_tag(tag: &str) -> Option<BlockType> {
    Some(match tag {
        "paragraph" => BlockType::Paragraph,
        "heading" => BlockType::Heading,
        "list" => BlockType::List,
        "code" => BlockType::Code,
        "quote" => BlockType::Quote,
        "image" => BlockType::Image,
        "table" => BlockType::Table,
        "break" => BlockType::Break,
        _ => return None,
    })
}

fn parse_block(e: &XmlNode) -> Option<Block> {
    let kind = block_kind_from_tag(&e.name)?;

    let table_rows = if kind == BlockType::Table {
        Some(
            e.children_named("tr")
                .map(|row_el| row_el.children_named("td").map(parse_blocks).collect())
                .collect(),
        )
    } else {
        None
    };
    let table_cells = if kind == BlockType::Table {
        let props: Vec<Vec<CellProps>> = e
            .children_named("tr")
            .map(|row_el| {
                row_el
                    .children_named("td")
                    .map(|td| CellProps {
                        col_span: attr_int(td, "colspan", 1).max(1),
                        row_span: attr_int(td, "rowspan", 1).max(1),
                        valign: td.attr("valign").unwrap_or("").to_string(),
                        shade: td.attr("shade").unwrap_or("").to_string(),
                    })
                    .collect()
            })
            .collect();
        props.iter().flatten().any(|p| !p.is_plain()).then_some(props)
    } else {
        None
    };

    Some(Block {
        block_kind: kind,
        style: e.attr("style").unwrap_or("Normal").to_string(),
        level: attr_int(e, "level", 1),
        alignment: e.attr("alignment").unwrap_or("left").to_string(),
        indent_left: attr_int(e, "indent-left", 0),
        indent_right: attr_int(e, "indent-right", 0),
        indent_first: attr_int(e, "indent-first", 0),
        space_before: attr_int(e, "space-before", 0),
        space_after: attr_int(e, "space-after", 0),
        line_spacing: attr_int(e, "line-spacing", 0),
        is_ordered: attr_bool(e, "ordered"),
        list_style: e.attr("list-style").unwrap_or("bullet").to_string(),
        list_start: attr_int(e, "list-start", 1),
        lang: e.attr("lang").map(str::to_string),
        direction: e.attr("direction").map(str::to_string),
        image_path: e.attr("image-path").map(str::to_string),
        image_alt: e.attr("image-alt").map(str::to_string),
        image_width: attr_int_opt(e, "image-width"),
        image_height: attr_int_opt(e, "image-height"),
        image_purpose: e.attr("image-purpose").map(str::to_string),
        table_rows,
        table_header_rows: attr_int(e, "header-rows", 0),
        table_cells,
        table_title: e.attr("table-title").map(str::to_string),
        table_description: e.attr("table-description").map(str::to_string),
        table_first_column_header: e.attr("first-column-header") == Some("1"),
        table_col_widths: e.attr("col-widths").map(|w| w.split(',').map(|x| x.trim().parse::<i32>().unwrap_or(0)).collect()),
        table_align: e.attr("table-align").filter(|a| !a.is_empty()).map(str::to_string),
        table_no_borders: e.attr("no-borders") == Some("1"),
        break_type: e.attr("break-type").unwrap_or("page").to_string(),
        runs: parse_runs(e),
    })
}

fn parse_runs(block_el: &XmlNode) -> Vec<Run> {
    block_el.children_named("run").map(parse_run).collect()
}

fn parse_run(e: &XmlNode) -> Run {
    let ssml_tag = e.attr("ssml-tag").map(str::to_string);
    let ssml_attrs = ssml_tag.as_ref().map(|_| {
        e.attrs
            .iter()
            .filter(|(k, _)| k.starts_with("ssml-") && k != "ssml-tag")
            .map(|(k, v)| (k["ssml-".len()..].to_string(), v.clone()))
            .collect::<std::collections::HashMap<_, _>>()
    });

    Run {
        text: e.text.clone(),
        char_style: e.attr("char-style").map(str::to_string),
        math: e
            .child("math")
            .map(|m| m.to_xml_string(Some(MATHML_NS)))
            .or_else(|| e.attr("math").filter(|m| !m.is_empty()).map(str::to_string)),
        comment_id: e.attr("comment-id").filter(|m| !m.is_empty()).map(str::to_string),
        bookmark: e.attr("bookmark").filter(|m| !m.is_empty()).map(str::to_string),
        link: e.attr("link").filter(|m| !m.is_empty()).map(str::to_string),
        note_ref: e.attr("note-ref").map(str::to_string),
        bold: attr_bool(e, "bold"),
        italic: attr_bool(e, "italic"),
        underline: attr_bool(e, "underline"),
        strikethrough: attr_bool(e, "strikethrough"),
        superscript: attr_bool(e, "superscript"),
        subscript: attr_bool(e, "subscript"),
        font_face: e.attr("font-face").map(str::to_string),
        font_size: attr_int_opt(e, "font-size"),
        colour: e.attr("colour").map(str::to_string),
        highlight: e.attr("highlight").map(str::to_string),
        lang: e.attr("lang").map(str::to_string),
        direction: e.attr("direction").map(str::to_string),
        ssml_tag,
        ssml_attrs,
    }
}

// ---------------------------------------------------------------------------
// Attribute helpers (mirror SmdxReader.cs's IntAttr/NullInt/BoolAttr/NullBool)
// ---------------------------------------------------------------------------

fn attr_int(e: &XmlNode, name: &str, fallback: i32) -> i32 {
    e.attr(name).and_then(|v| v.parse().ok()).unwrap_or(fallback)
}
fn attr_int_opt(e: &XmlNode, name: &str) -> Option<i32> {
    e.attr(name).and_then(|v| v.parse().ok())
}
fn attr_bool(e: &XmlNode, name: &str) -> bool {
    e.attr(name).map(|v| v.eq_ignore_ascii_case("true")).unwrap_or(false)
}
fn attr_bool_opt(e: &XmlNode, name: &str) -> Option<bool> {
    e.attr(name).map(|v| v.eq_ignore_ascii_case("true"))
}

#[cfg(test)]
mod header_footer_tests {
    use super::*;

    #[test]
    fn headers_footers_and_own_pages_survive_a_save() {
        let para = |t: &str, bold: bool| vec![Block { runs: vec![Run { text: t.into(), bold, font_size: Some(20), font_face: Some("Georgia".into()), ..Default::default() }], alignment: "right".into(), ..Default::default() }];
        let mut doc = Document { pages: vec![Page::default(), Page::default()], ..Default::default() };
        doc.header_footer.header = para("Odd {PAGE}", true);
        doc.header_footer.even_footer = para("Even", false);
        doc.header_footer.first_header = para("First", false);
        doc.header_footer.different_even = true;
        doc.header_footer.different_first = true;
        doc.header_footer.header_distance = 500;
        doc.pages[1].own_header_footer = true;
        let back = read_smdx(&write_smdx(&doc).unwrap()).unwrap();
        assert_eq!(back.header_footer, doc.header_footer);
        assert!(back.pages[1].own_header_footer && !back.pages[0].own_header_footer);
        let run = &back.header_footer.header[0].runs[0];
        assert!(run.bold && run.font_size == Some(20) && run.font_face.as_deref() == Some("Georgia"));
        assert_eq!(back.header_footer.header[0].alignment, "right");
    }

    #[test]
    fn comments_survive_a_save() {
        let runs = vec![
            Run { text: "A ".into(), bookmark: Some("Start & end".into()), ..Default::default() },
            Run { text: "noted".into(), comment_id: Some("c1".into()), ..Default::default() },
            Run { text: " word & more".into(), ..Default::default() },
        ];
        let mut page = Page::default();
        page.blocks.push(Block { runs, ..Default::default() });
        let mut doc = Document { pages: vec![page], ..Default::default() };
        doc.comments.push(crate::dom::DocComment {
            id: "c1".into(), author: "Sam".into(), date: "2026-10-10T09:00:00".into(),
            text: "Check <this> & that".into(), resolved: true,
        });
        let back = read_smdx(&write_smdx(&doc).unwrap()).unwrap();
        assert_eq!(back.comments, doc.comments);
        let ids: Vec<Option<&str>> = back.pages[0].blocks[0].runs.iter().map(|r| r.comment_id.as_deref()).collect();
        assert_eq!(ids, vec![None, Some("c1"), None]);
        assert_eq!(back.pages[0].blocks[0].runs[0].bookmark.as_deref(), Some("Start & end"));
        // And exported HTML shows it, with the comment as its tooltip.
        let html = crate::html::export_html(&back);
        assert!(html.contains("data-comment=\"c1\" id=\"comment-ref-1\" title=\"Comment by Sam: Check &lt;this> &amp; that\">noted<"), "{html}");
    }
}

#[cfg(test)]
mod header_footer_sample {
    use super::*;

    /// Writes a sample for live testing to SCANMASTER_HF_SAMPLE.
    #[test]
    #[ignore]
    fn write_header_footer_sample() {
        let Ok(path) = std::env::var("SCANMASTER_HF_SAMPLE") else { return };
        let block = |runs: Vec<Run>, align: &str| vec![Block { runs, alignment: align.into(), ..Default::default() }];
        let run = |t: &str| Run { text: t.into(), ..Default::default() };
        let body = |n: usize| {
            (0..6)
                .map(|i| Block { runs: vec![run(&format!("Page {n}, paragraph {}. The quick brown fox jumps over the lazy dog, again and again, to fill the line.", i + 1))], ..Default::default() })
                .collect::<Vec<_>>()
        };
        let mut doc = Document { pages: (1..=5).map(|n| Page { blocks: body(n), ..Default::default() }).collect(), ..Default::default() };
        doc.metadata.title = "Header Test".into();
        let hf = &mut doc.header_footer;
        hf.header = block(vec![Run { text: "Odd header - {TITLE}".into(), bold: true, font_face: Some("Georgia".into()), font_size: Some(32), ..Default::default() }], "center");
        hf.even_header = block(vec![Run { text: "Even header".into(), italic: true, font_size: Some(28), colour: Some("#0000C0".into()), ..Default::default() }], "right");
        hf.footer = block(vec![run("Page "), Run { text: "{PAGE}".into(), bold: true, ..Default::default() }, run(" of {PAGES}")], "center");
        hf.even_footer = block(vec![Run { text: "{PAGE} - even".into(), underline: true, ..Default::default() }], "left");
        hf.different_even = true;
        doc.pages[2].own_header_footer = true;
        doc.pages[2].header = block(vec![Run { text: "This page only".into(), bold: true, colour: Some("#C00000".into()), font_size: Some(36), ..Default::default() }], "left");
        std::fs::write(path, write_smdx(&doc).unwrap()).unwrap();
    }
}

#[cfg(test)]
mod equation_tests {
    use super::*;

    const MATHML: &str = "<math xmlns=\"http://www.w3.org/1998/Math/MathML\"><mrow><mi>x</mi><mo>=</mo><mfrac><mn>1</mn><mn>2</mn></mfrac><mo>&lt;</mo><mi>y</mi></mrow><annotation encoding=\"application/x-tex\">a &amp; b</annotation></math>";

    #[test]
    fn an_equation_is_stored_as_mathml_and_comes_back() {
        let run = Run { text: "x = 1/2 < y".into(), math: Some(MATHML.into()), ..Default::default() };
        let doc = Document { pages: vec![Page { blocks: vec![Block { runs: vec![run], ..Default::default() }], ..Default::default() }], ..Default::default() };
        let xml = String::from_utf8(document_to_xml_bytes(&doc).unwrap()).unwrap();
        assert!(xml.contains("<math xmlns=\"http://www.w3.org/1998/Math/MathML\">"), "{xml}");
        assert!(xml.contains("<mfrac><mn>1</mn><mn>2</mn></mfrac>") && !xml.contains(" math=\""), "{xml}");
        let back = read_smdx(&write_smdx(&doc).unwrap()).unwrap();
        let r = &back.pages[0].blocks[0].runs[0];
        assert_eq!(r.text, "x = 1/2 < y");
        assert_eq!(r.math.as_deref(), Some(MATHML));
    }

    #[test]
    fn an_older_file_with_the_equation_in_an_attribute_is_still_read() {
        let xml = format!(
            "<document xmlns=\"https://scanmaster.app/ns/doc/2\"><page number=\"1\"><paragraph><run math=\"{}\">x</run></paragraph></page></document>",
            MATHML.replace('&', "&amp;").replace('<', "&lt;").replace('"', "&quot;")
        );
        let doc = parse_document(&crate::xmltree::parse(xml.as_bytes()).unwrap()).unwrap();
        let run = doc.pages[0].blocks[0].runs.iter().find(|r| r.math.is_some()).expect("the equation is read");
        assert_eq!(run.math.as_deref(), Some(MATHML));
    }
}
