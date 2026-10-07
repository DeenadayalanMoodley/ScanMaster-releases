//! DOCX (OOXML WordprocessingML) import/export - port of
//! `DocxExporter.cs`/`DocxImporter.cs`. Hand-builds the OOXML package
//! (ZIP + XML parts) directly via `quick-xml`/`zip` rather than a dedicated
//! OOXML crate - `DocumentFormat.OpenXml` has no ecosystem-standard Rust
//! equivalent, so this writes/reads the same minimal part set the C#
//! `WordprocessingDocument.Create` call produces: `[Content_Types].xml`,
//! `_rels/.rels`, `docProps/core.xml`, `word/document.xml`,
//! `word/styles.xml`, `word/_rels/document.xml.rels`, and (only when
//! referenced) `word/footnotes.xml`/`word/endnotes.xml`.
//!
//! Element/attribute names inside `word/*.xml` reuse the real OOXML `w:`
//! namespace prefix. `xmltree::parse` already strips prefixes down to local
//! names for ELEMENTS (needed for the pre-existing `.smdx` `xmlns:ssml`
//! case), which conveniently also handles `w:` transparently on read - but
//! it does NOT strip prefixes from ATTRIBUTE keys, so every lookup here uses
//! the real `"w:val"`/`"w:type"`/... key, not `"val"`/`"type"`.
//!
//! Deliberately matching, not exceeding, the C# original's own scope:
//! - Images are read on import (`w:drawing` / VML `w:pict`, resolved through
//!   `word/_rels/document.xml.rels`, with their alt text and size) but not
//!   embedded on export (`DocxExporter.cs`'s Image case only emits a
//!   `"[Image: alt]"` text fallback).
//! - Footnotes/endnotes export only - `DocxImporter.cs` never opens
//!   `FootnotesPart`/`EndnotesPart` or handles `w:footnoteReference` on
//!   import, so this port doesn't either.
//! - List numbering references `w:numId` 1/2 with no corresponding
//!   `word/numbering.xml` part - a real, pre-existing gap in the C# original
//!   itself (confirmed by reading `DocxExporter.cs`: neither `AddStyles` nor
//!   `AddNotesParts` ever adds a numbering definitions part), ported as-is
//!   rather than silently fixed here.
//! - The reader resolves parts by CONVENTIONAL path (`word/document.xml`,
//!   `word/styles.xml`, `docProps/core.xml`), not by walking
//!   `_rels/.rels`/`word/_rels/document.xml.rels` relationships - a real
//!   simplification vs. `DocumentFormat.OpenXml`'s full relationship-graph
//!   resolution. Safe for any DOCX actually produced by Word or this
//!   exporter (both always use these exact paths); would fail on a
//!   deliberately relationship-relocated part, which no real-world producer
//!   does.

use std::collections::HashMap;
use std::io::{Cursor, Read, Write as _};

use quick_xml::events::{BytesDecl, BytesText, Event};
use quick_xml::writer::Writer;

use crate::dom::*;
use crate::xmltree::XmlNode;

const W_NS: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
/// Office Math, for equations.
const M_NS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/math";

#[derive(Debug)]
pub enum DocxError {
    Xml(quick_xml::Error),
    Zip(zip::result::ZipError),
    Io(std::io::Error),
    Invalid(&'static str),
}

impl std::fmt::Display for DocxError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DocxError::Xml(e) => write!(f, "xml error: {e}"),
            DocxError::Zip(e) => write!(f, "zip error: {e}"),
            DocxError::Io(e) => write!(f, "io error: {e}"),
            DocxError::Invalid(msg) => write!(f, "invalid .docx: {msg}"),
        }
    }
}
impl std::error::Error for DocxError {}
impl From<quick_xml::Error> for DocxError {
    fn from(e: quick_xml::Error) -> Self {
        DocxError::Xml(e)
    }
}
impl From<zip::result::ZipError> for DocxError {
    fn from(e: zip::result::ZipError) -> Self {
        DocxError::Zip(e)
    }
}
impl From<std::io::Error> for DocxError {
    fn from(e: std::io::Error) -> Self {
        DocxError::Io(e)
    }
}

// ---------------------------------------------------------------------------
// Public entry points
// ---------------------------------------------------------------------------

pub fn write_docx(doc: &Document) -> Result<Vec<u8>, DocxError> {
    let (footnote_ids, endnote_ids) = assign_note_ids(&doc.notes);
    let has_footnotes = !footnote_ids.is_empty();
    let has_endnotes = !endnote_ids.is_empty();
    let notes_by_id: HashMap<&str, &Note> = doc.notes.iter().map(|n| (n.id.as_str(), n)).collect();

    let document_xml = build_document_xml(doc, &footnote_ids, &endnote_ids)?;
    let styles_xml = build_styles_xml(&doc.styles)?;
    let core_xml = build_core_props_xml(&doc.metadata)?;
    let content_types = content_types_xml(has_footnotes, has_endnotes);
    let root_rels = root_rels_xml();
    let document_rels = document_rels_xml(has_footnotes, has_endnotes);

    let mut zip_buf = Cursor::new(Vec::new());
    {
        let mut zip = zip::ZipWriter::new(&mut zip_buf);
        let options: zip::write::FileOptions<'_, ()> =
            zip::write::FileOptions::default().compression_method(zip::CompressionMethod::Deflated);

        zip.start_file("[Content_Types].xml", options)?;
        zip.write_all(content_types.as_bytes())?;

        zip.start_file("_rels/.rels", options)?;
        zip.write_all(root_rels.as_bytes())?;

        zip.start_file("docProps/core.xml", options)?;
        zip.write_all(&core_xml)?;

        zip.start_file("word/document.xml", options)?;
        zip.write_all(&document_xml)?;

        zip.start_file("word/_rels/document.xml.rels", options)?;
        zip.write_all(document_rels.as_bytes())?;

        zip.start_file("word/styles.xml", options)?;
        zip.write_all(&styles_xml)?;

        if has_footnotes {
            let xml = build_notes_xml("footnotes", &footnote_ids, &notes_by_id)?;
            zip.start_file("word/footnotes.xml", options)?;
            zip.write_all(&xml)?;
        }
        if has_endnotes {
            let xml = build_notes_xml("endnotes", &endnote_ids, &notes_by_id)?;
            zip.start_file("word/endnotes.xml", options)?;
            zip.write_all(&xml)?;
        }

        zip.finish()?;
    }
    Ok(zip_buf.into_inner())
}

pub fn read_docx(bytes: &[u8], fallback_title: &str) -> Result<Document, DocxError> {
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes))?;

    let document_bytes = read_zip_entry(&mut zip, "word/document.xml")
        .ok_or(DocxError::Invalid("word/document.xml not found in .docx"))?;
    let styles_bytes = read_zip_entry(&mut zip, "word/styles.xml");
    let core_bytes = read_zip_entry(&mut zip, "docProps/core.xml");

    let document_root = crate::xmltree::parse(&document_bytes)?;
    let rels = read_zip_entry(&mut zip, "word/_rels/document.xml.rels")
        .and_then(|b| crate::xmltree::parse(&b).ok())
        .map(|root| image_relationships(&root))
        .unwrap_or_default();
    let mut image_data: HashMap<String, Vec<u8>> = HashMap::new();
    let body = document_root
        .child("body")
        .ok_or(DocxError::Invalid("word/document.xml has no <w:body>"))?;

    // Hard page breaks (`<w:br w:type="page"/>`, and `<w:pageBreakBefore/>`)
    // start a new `Page`. They used to be ignored, so every DOCX imported as
    // one page - including this module's own `write_docx` output, which puts
    // each break in its own paragraph, so a multi-page round trip collapsed.
    let mut pages: Vec<Page> = Vec::new();
    let mut blocks = Vec::new();
    let flush = |pages: &mut Vec<Page>, blocks: &mut Vec<Block>| {
        let number = pages.len() as i32 + 1;
        pages.push(Page { number, blocks: std::mem::take(blocks), ..Default::default() });
    };
    for child in &body.children {
        match child.name.as_str() {
            "p" => {
                let break_before = child.child("pPr").and_then(|pp| pp.child("pageBreakBefore")).is_some();
                if break_before && !blocks.is_empty() {
                    flush(&mut pages, &mut blocks);
                }
                if let Some(block) = convert_paragraph(child) {
                    blocks.extend(split_block_at_line_breaks(block));
                }
                // Pictures in the paragraph (e.g. figures in a Mathpix or
                // Word document) follow its text as image blocks.
                for pic in paragraph_images(child) {
                    let Some(target) = rels.get(&pic.rel_id) else { continue };
                    let key = format!("images/docx_{}", target.rsplit('/').next().unwrap_or(target));
                    if !image_data.contains_key(&key) {
                        let Some(bytes) = read_zip_entry(&mut zip, target) else { continue };
                        image_data.insert(key.clone(), bytes);
                    }
                    blocks.push(Block {
                        block_kind: BlockType::Image,
                        image_path: Some(key),
                        image_alt: pic.alt,
                        image_width: pic.size.map(|s| s.0),
                        image_height: pic.size.map(|s| s.1),
                        ..Default::default()
                    });
                }
                if paragraph_has_page_break(child) {
                    flush(&mut pages, &mut blocks);
                }
            }
            "tbl" => blocks.push(convert_table(child)),
            _ => {}
        }
    }
    if !blocks.is_empty() || pages.is_empty() {
        flush(&mut pages, &mut blocks);
    }

    let mut merged_styles = crate::builtin_styles::create_default();
    if let Some(styles_bytes) = &styles_bytes {
        let styles_root = crate::xmltree::parse(styles_bytes)?;
        for (name, style) in build_style_map(&styles_root) {
            merged_styles.insert(name, style);
        }
    }

    let core_root = core_bytes.as_deref().and_then(|b| crate::xmltree::parse(b).ok());
    let title = core_root
        .as_ref()
        .and_then(|c| c.child("title"))
        .map(|t| t.text.clone())
        .unwrap_or_else(|| fallback_title.to_string());
    let author = core_root.as_ref().and_then(|c| c.child("creator")).map(|t| t.text.clone()).unwrap_or_default();
    let subject = core_root.as_ref().and_then(|c| c.child("subject")).map(|t| t.text.clone()).unwrap_or_default();
    let keywords = core_root.as_ref().and_then(|c| c.child("keywords")).map(|t| t.text.clone()).unwrap_or_default();

    // The document language: core.xml, else the style defaults, else the
    // language most paragraphs are in. Paragraphs in it then carry no
    // language of their own - Word puts one on nearly every run.
    let core_lang = core_root.as_ref().and_then(|c| c.child("language")).map(|t| t.text.trim().to_string()).filter(|l| !l.is_empty());
    let default_lang = styles_bytes
        .as_deref()
        .and_then(|b| crate::xmltree::parse(b).ok())
        .and_then(|root| {
            root.child("docDefaults")
                .and_then(|d| d.child("rPrDefault"))
                .and_then(|d| d.child("rPr"))
                .and_then(|r| r.child("lang"))
                .and_then(|l| l.attr("w:val"))
                .map(str::to_string)
        });
    let lang = core_lang.or(default_lang).or_else(|| most_common_block_lang(&pages)).unwrap_or_else(|| "en".to_string());
    for page in &mut pages {
        drop_block_lang_matching(&mut page.blocks, &lang);
    }

    Ok(Document {
        metadata: DocumentMetadata { title, author, subject, keywords, lang, ..Default::default() },
        styles: merged_styles,
        pages,
        image_data,
        ..Default::default()
    })
}

fn most_common_block_lang(pages: &[Page]) -> Option<String> {
    let mut counts: HashMap<String, usize> = HashMap::new();
    for b in pages.iter().flat_map(|p| &p.blocks) {
        if let Some(l) = &b.lang {
            *counts.entry(l.clone()).or_default() += 1;
        }
    }
    counts.into_iter().max_by_key(|(_, n)| *n).map(|(l, _)| l)
}

/// Clears paragraph (and table-cell paragraph) languages equal to `lang`.
fn drop_block_lang_matching(blocks: &mut [Block], lang: &str) {
    for b in blocks {
        if b.lang.as_deref().is_some_and(|l| l.eq_ignore_ascii_case(lang)) {
            b.lang = None;
        }
        if let Some(rows) = &mut b.table_rows {
            for cell in rows.iter_mut().flatten() {
                drop_block_lang_matching(cell, lang);
            }
        }
    }
}

/// Image relationship ids -> zip paths (`rId5` -> `word/media/image1.png`)
/// from `word/_rels/document.xml.rels`; external (linked) images skipped.
fn image_relationships(rels_root: &XmlNode) -> HashMap<String, String> {
    rels_root
        .children_named("Relationship")
        .filter(|r| r.attr("Type").is_some_and(|t| t.ends_with("/image")) && r.attr("TargetMode") != Some("External"))
        .filter_map(|r| {
            let target = r.attr("Target")?;
            let path = match target.strip_prefix('/') {
                Some(abs) => abs.to_string(),
                None => format!("word/{target}"),
            };
            Some((r.attr("Id")?.to_string(), path))
        })
        .collect()
}

struct DocxPicture {
    rel_id: String,
    alt: Option<String>,
    /// Pixels (96 dpi) from the drawing's extent.
    size: Option<(i32, i32)>,
}

/// Every picture in a paragraph, in order: DrawingML (`w:drawing` ->
/// `a:blip r:embed`, alt text from `wp:docPr` descr/title, size from
/// `wp:extent`) and legacy VML (`w:pict` -> `v:imagedata r:id`).
fn paragraph_images(p: &XmlNode) -> Vec<DocxPicture> {
    fn find<'a>(n: &'a XmlNode, name: &str, out: &mut Vec<&'a XmlNode>) {
        if n.name == name {
            out.push(n);
        }
        for c in &n.children {
            find(c, name, out);
        }
    }
    let mut drawings = Vec::new();
    find(p, "drawing", &mut drawings);
    let mut out = Vec::new();
    for d in drawings {
        let mut blips = Vec::new();
        find(d, "blip", &mut blips);
        let Some(rel_id) = blips.iter().find_map(|b| b.attr("r:embed")) else { continue };
        let mut doc_pr = Vec::new();
        find(d, "docPr", &mut doc_pr);
        let alt = doc_pr
            .first()
            .and_then(|pr| pr.attr("descr").filter(|a| !a.trim().is_empty()).or(pr.attr("title").filter(|a| !a.trim().is_empty())))
            .map(|a| a.trim().to_string());
        let mut extents = Vec::new();
        find(d, "extent", &mut extents);
        const EMU_PER_PX: i64 = 9525;
        let size = extents.first().and_then(|e| {
            let cx: i64 = e.attr("cx")?.parse().ok()?;
            let cy: i64 = e.attr("cy")?.parse().ok()?;
            (cx > 0 && cy > 0).then(|| ((cx / EMU_PER_PX) as i32, (cy / EMU_PER_PX) as i32))
        });
        out.push(DocxPicture { rel_id: rel_id.to_string(), alt, size });
    }
    let mut picts = Vec::new();
    find(p, "pict", &mut picts);
    for pict in picts {
        let mut data = Vec::new();
        find(pict, "imagedata", &mut data);
        if let Some(rel_id) = data.first().and_then(|d| d.attr("r:id")) {
            let alt = data.first().and_then(|d| d.attr("o:title")).filter(|a| !a.trim().is_empty()).map(str::to_string);
            out.push(DocxPicture { rel_id: rel_id.to_string(), alt, size: None });
        }
    }
    out
}

/// Splits a paragraph at in-paragraph line breaks ('\n' in its runs) into
/// one paragraph per line, each keeping the original's paragraph
/// formatting - the same one-paragraph-per-line shape the OCR import path
/// uses, so every line is its own navigable unit.
fn split_block_at_line_breaks(block: Block) -> Vec<Block> {
    if !block.runs.iter().any(|r| r.text.contains('\n')) {
        return vec![block];
    }
    let template = Block { runs: Vec::new(), ..block.clone() };
    let mut out = vec![template.clone()];
    for run in block.runs {
        let mut parts = run.text.split('\n').peekable();
        while let Some(part) = parts.next() {
            if !part.is_empty() {
                out.last_mut().unwrap().runs.push(Run { text: part.to_string(), ..run.clone() });
            }
            if parts.peek().is_some() {
                out.push(template.clone());
            }
        }
    }
    out.retain(|b| !b.runs.is_empty());
    if out.is_empty() { vec![template] } else { out }
}

fn paragraph_has_page_break(p: &XmlNode) -> bool {
    paragraph_runs(p).any(|r| r.children_named("br").any(|br| br.attr("w:type") == Some("page")))
}

/// A paragraph's `<w:r>` runs in document order, including runs nested in
/// `<w:hyperlink>`, `<w:ins>` (tracked insertions) and `<w:smartTag>` -
/// only direct `<w:r>` children used to be read, so any linked text was
/// silently dropped on import.
fn paragraph_runs(p: &XmlNode) -> impl Iterator<Item = &XmlNode> {
    p.children.iter().flat_map(|c| -> Box<dyn Iterator<Item = &XmlNode>> {
        match c.name.as_str() {
            "r" => Box::new(std::iter::once(c)),
            "hyperlink" | "ins" | "smartTag" => Box::new(c.children_named("r")),
            _ => Box::new(std::iter::empty()),
        }
    })
}

/// Plain text of an Office Math (`<m:oMath>`) element: every `<m:t>`
/// descendant in order. Equations used to be dropped entirely on import;
/// this keeps their characters (e.g. "x=a+b") as readable text rather than
/// losing them, though fraction/superscript layout is flattened.
fn math_text(node: &XmlNode) -> String {
    let mut out = String::new();
    fn walk(n: &XmlNode, out: &mut String) {
        if n.name == "t" {
            out.push_str(&n.text);
        }
        for c in &n.children {
            walk(c, out);
        }
    }
    walk(node, &mut out);
    out
}

/// An Office Math equation as a run holding its MathML, with the readable
/// one-line form as its text (just its characters if that can't be made).
fn math_run(node: &XmlNode) -> Option<Run> {
    let mathml = crate::math::omml_to_mathml(node);
    let text = crate::math::mathml_to_linear(&mathml).filter(|t| !t.trim().is_empty()).unwrap_or_else(|| math_text(node));
    if text.trim().is_empty() {
        return None;
    }
    Some(Run { text, math: Some(mathml), ..Default::default() })
}

fn read_zip_entry<R: Read + std::io::Seek>(zip: &mut zip::ZipArchive<R>, name: &str) -> Option<Vec<u8>> {
    let mut entry = zip.by_name(name).ok()?;
    let mut buf = Vec::new();
    entry.read_to_end(&mut buf).ok()?;
    Some(buf)
}

// ---------------------------------------------------------------------------
// Footnotes / endnotes - id assignment (mirrors `AssignNoteIds`)
// ---------------------------------------------------------------------------

fn assign_note_ids(notes: &[Note]) -> (HashMap<String, i32>, HashMap<String, i32>) {
    let mut footnote_ids = HashMap::new();
    let mut endnote_ids = HashMap::new();
    let mut fn_id = 1;
    let mut en_id = 1;
    for n in notes {
        if n.kind == "endnote" {
            endnote_ids.insert(n.id.clone(), en_id);
            en_id += 1;
        } else {
            footnote_ids.insert(n.id.clone(), fn_id);
            fn_id += 1;
        }
    }
    (footnote_ids, endnote_ids)
}

fn build_notes_xml(
    kind_tag: &str,
    ids: &HashMap<String, i32>,
    notes_by_id: &HashMap<&str, &Note>,
) -> std::io::Result<Vec<u8>> {
    let is_footnote = kind_tag == "footnotes";
    let mut writer = Writer::new(Cursor::new(Vec::new()));
    writer.write_event(Event::Decl(BytesDecl::new("1.0", Some("UTF-8"), Some("yes"))))?;

    writer
        .create_element(format!("w:{kind_tag}"))
        .with_attribute(("xmlns:w", W_NS))
        .with_attribute(("xmlns:m", M_NS))
        .write_inner_content(|w| {
            let note_tag = if is_footnote { "w:footnote" } else { "w:endnote" };

            w.create_element(note_tag)
                .with_attributes([("w:type", "separator"), ("w:id", "-1")])
                .write_inner_content(|w| {
                    w.create_element("w:p").write_inner_content(|w| {
                        w.create_element("w:r").write_inner_content(|w| {
                            w.create_element("w:separator").write_empty()?;
                            Ok(())
                        })?;
                        Ok(())
                    })?;
                    Ok(())
                })?;
            w.create_element(note_tag)
                .with_attributes([("w:type", "continuationSeparator"), ("w:id", "0")])
                .write_inner_content(|w| {
                    w.create_element("w:p").write_inner_content(|w| {
                        w.create_element("w:r").write_inner_content(|w| {
                            w.create_element("w:continuationSeparator").write_empty()?;
                            Ok(())
                        })?;
                        Ok(())
                    })?;
                    Ok(())
                })?;

            let mut ordered: Vec<(&String, &i32)> = ids.iter().collect();
            ordered.sort_by_key(|(_, id)| **id);
            for (note_id, ox_id) in ordered {
                if let Some(note) = notes_by_id.get(note_id.as_str()) {
                    w.create_element(note_tag)
                        .with_attribute(("w:id", ox_id.to_string().as_str()))
                        .write_inner_content(|w| write_note_paragraph(w, note, is_footnote))?;
                }
            }
            Ok(())
        })?;

    Ok(writer.into_inner().into_inner())
}

fn write_note_paragraph<W: std::io::Write>(
    writer: &mut Writer<W>,
    note: &Note,
    is_footnote: bool,
) -> std::io::Result<()> {
    let style_name = if is_footnote { "FootnoteReference" } else { "EndnoteReference" };
    let ref_mark_tag = if is_footnote { "w:footnoteRef" } else { "w:endnoteRef" };

    writer.create_element("w:p").write_inner_content(|w| {
        w.create_element("w:r").write_inner_content(|w| {
            w.create_element("w:rPr").write_inner_content(|w| {
                w.create_element("w:rStyle").with_attribute(("w:val", style_name)).write_empty()?;
                Ok(())
            })?;
            w.create_element(ref_mark_tag).write_empty()?;
            Ok(())
        })?;
        w.create_element("w:r").write_inner_content(|w| {
            w.create_element("w:t").with_attribute(("xml:space", "preserve")).write_text_content(BytesText::new(" "))?;
            Ok(())
        })?;
        for r in &note.runs {
            write_run(w, r, None, &HashMap::new(), &HashMap::new())?;
        }
        Ok(())
    })?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Styles - export (mirrors `AddStyles`/`MakeStyle`)
// ---------------------------------------------------------------------------

fn build_styles_xml(styles: &HashMap<String, Style>) -> std::io::Result<Vec<u8>> {
    let mut writer = Writer::new(Cursor::new(Vec::new()));
    writer.write_event(Event::Decl(BytesDecl::new("1.0", Some("UTF-8"), Some("yes"))))?;

    writer
        .create_element("w:styles")
        .with_attribute(("xmlns:w", W_NS))
        .write_inner_content(|w| {
            write_style(w, "Normal", "Normal", Some("Normal"), false, false, "Times New Roman", 24, false, None)?;
            for (name, s) in styles {
                if name == "Normal" {
                    continue;
                }
                let style_id = name.replace(' ', "");
                let is_heading = name.strip_prefix("Heading ").is_some_and(|n| n.parse::<i32>().is_ok());
                let is_char = s.style_type == "character";
                let based_on = if is_char { None } else { Some("Normal") };
                let font_size = s.font_size.unwrap_or(if is_heading { heading_size(name) } else { 24 });
                write_style(
                    w,
                    &style_id,
                    name,
                    based_on,
                    s.bold.unwrap_or(is_heading),
                    s.italic.unwrap_or(false),
                    s.font_face.as_deref().unwrap_or("Arial"),
                    font_size,
                    is_char,
                    s.linked_style.as_ref().map(|l| l.replace(' ', "")),
                )?;
            }
            Ok(())
        })?;

    Ok(writer.into_inner().into_inner())
}

#[allow(clippy::too_many_arguments)]
fn write_style<W: std::io::Write>(
    writer: &mut Writer<W>,
    style_id: &str,
    name: &str,
    based_on: Option<&str>,
    bold: bool,
    italic: bool,
    font: &str,
    half_pts: i32,
    is_char: bool,
    linked_style_id: Option<String>,
) -> std::io::Result<()> {
    let mut attrs = vec![
        ("w:type", if is_char { "character" } else { "paragraph" }),
        ("w:styleId", style_id),
        ("w:customStyle", "1"),
    ];
    writer
        .create_element("w:style")
        .with_attributes(attrs.drain(..))
        .write_inner_content(|w| {
            w.create_element("w:name").with_attribute(("w:val", name)).write_empty()?;
            if let Some(b) = based_on {
                w.create_element("w:basedOn").with_attribute(("w:val", b)).write_empty()?;
            }
            if let Some(link) = &linked_style_id {
                w.create_element("w:link").with_attribute(("w:val", link.as_str())).write_empty()?;
            }
            w.create_element("w:rPr").write_inner_content(|w| {
                if bold {
                    w.create_element("w:b").write_empty()?;
                }
                if italic {
                    w.create_element("w:i").write_empty()?;
                }
                w.create_element("w:rFonts").with_attribute(("w:ascii", font)).write_empty()?;
                w.create_element("w:sz").with_attribute(("w:val", half_pts.to_string().as_str())).write_empty()?;
                Ok(())
            })?;
            Ok(())
        })?;
    Ok(())
}

fn heading_size(name: &str) -> i32 {
    match name {
        "Heading 1" => 48,
        "Heading 2" => 36,
        "Heading 3" => 28,
        "Heading 4" => 26,
        "Heading 5" => 24,
        "Heading 6" => 24,
        _ => 24,
    }
}

// ---------------------------------------------------------------------------
// Body - export (mirrors `AppendBlock`/`MakeParagraph`/`MakeListParagraph`/
// `MakeRun`/`MakeTable`/`AppendPageBreak`)
// ---------------------------------------------------------------------------

fn build_document_xml(
    doc: &Document,
    footnote_ids: &HashMap<String, i32>,
    endnote_ids: &HashMap<String, i32>,
) -> std::io::Result<Vec<u8>> {
    let mut writer = Writer::new(Cursor::new(Vec::new()));
    writer.write_event(Event::Decl(BytesDecl::new("1.0", Some("UTF-8"), Some("yes"))))?;

    writer
        .create_element("w:document")
        .with_attribute(("xmlns:w", W_NS))
        .with_attribute(("xmlns:m", M_NS))
        .write_inner_content(|w| {
            let mut wrote_any = false;
            w.create_element("w:body").write_inner_content(|w| {
                let mut first_page = true;
                for page in &doc.pages {
                    if !first_page {
                        write_page_break(w)?;
                        wrote_any = true;
                    }
                    first_page = false;
                    for block in &page.blocks {
                        write_block(w, block, footnote_ids, endnote_ids)?;
                        wrote_any = true;
                    }
                }
                if !wrote_any {
                    w.create_element("w:p").write_empty()?;
                }
                Ok(())
            })?;
            Ok(())
        })?;

    Ok(writer.into_inner().into_inner())
}

fn write_block<W: std::io::Write>(
    writer: &mut Writer<W>,
    block: &Block,
    footnote_ids: &HashMap<String, i32>,
    endnote_ids: &HashMap<String, i32>,
) -> std::io::Result<()> {
    match block.block_kind {
        BlockType::Heading | BlockType::Paragraph | BlockType::Quote | BlockType::Code => {
            write_paragraph(writer, block, footnote_ids, endnote_ids)?;
        }
        BlockType::List => write_list_paragraph(writer, block, footnote_ids, endnote_ids)?,
        BlockType::Table if block.table_rows.is_some() => write_table(writer, block, footnote_ids, endnote_ids)?,
        BlockType::Break => write_page_break(writer)?,
        BlockType::Image => {
            writer.create_element("w:p").write_inner_content(|w| {
                w.create_element("w:r").write_inner_content(|w| {
                    let alt = block.image_alt.as_deref().or(block.image_path.as_deref()).unwrap_or("image");
                    w.create_element("w:t")
                        .with_attribute(("xml:space", "preserve"))
                        .write_text_content(BytesText::new(&format!("[Image: {alt}]")))?;
                    Ok(())
                })?;
                Ok(())
            })?;
        }
        _ => {}
    }
    Ok(())
}

fn write_paragraph<W: std::io::Write>(
    writer: &mut Writer<W>,
    block: &Block,
    footnote_ids: &HashMap<String, i32>,
    endnote_ids: &HashMap<String, i32>,
) -> std::io::Result<()> {
    writer.create_element("w:p").write_inner_content(|w| {
        write_paragraph_properties(w, block)?;
        write_block_runs(w, block, footnote_ids, endnote_ids)?;
        Ok(())
    })?;
    Ok(())
}

/// A paragraph's runs; an equation as Word's Office Math (a display
/// equation on its own in its paragraph as `<m:oMathPara>`).
fn write_block_runs<W: std::io::Write>(
    w: &mut Writer<W>,
    block: &Block,
    footnote_ids: &HashMap<String, i32>,
    endnote_ids: &HashMap<String, i32>,
) -> std::io::Result<()> {
    let alone = block.runs.iter().filter(|r| !r.text.trim().is_empty()).count() == 1;
    for run in &block.runs {
        if let Some(omml) = run.math.as_deref().and_then(crate::math::mathml_to_omml) {
            let omml = match omml.strip_prefix("<m:oMathPara>").and_then(|o| o.strip_suffix("</m:oMathPara>")) {
                Some(inline) if !alone => inline.to_string(),
                _ => omml,
            };
            w.write_event(Event::Text(BytesText::from_escaped(omml)))?;
            continue;
        }
        write_run(w, run, block.lang.as_deref(), footnote_ids, endnote_ids)?;
    }
    Ok(())
}

fn write_paragraph_properties<W: std::io::Write>(writer: &mut Writer<W>, block: &Block) -> std::io::Result<()> {
    let style_id = if block.block_kind == BlockType::Heading {
        format!("Heading{}", block.level)
    } else {
        block.style.replace(' ', "")
    };
    writer.create_element("w:pPr").write_inner_content(|w| {
        w.create_element("w:pStyle").with_attribute(("w:val", style_id.as_str())).write_empty()?;

        if block.alignment != "left" {
            let val = match block.alignment.as_str() {
                "center" => "center",
                "right" => "right",
                "justify" => "both",
                _ => "left",
            };
            w.create_element("w:jc").with_attribute(("w:val", val)).write_empty()?;
        }

        if block.indent_left != 0 || block.indent_right != 0 || block.indent_first != 0 {
            let mut attrs = Vec::new();
            if block.indent_left > 0 {
                attrs.push(("w:left".to_string(), block.indent_left.to_string()));
            }
            if block.indent_right > 0 {
                attrs.push(("w:right".to_string(), block.indent_right.to_string()));
            }
            if block.indent_first > 0 {
                attrs.push(("w:firstLine".to_string(), block.indent_first.to_string()));
            }
            w.create_element("w:ind").with_attributes(attrs.iter().map(|(k, v)| (k.as_str(), v.as_str()))).write_empty()?;
        }

        if block.space_before != 0 || block.space_after != 0 {
            let mut attrs = Vec::new();
            if block.space_before > 0 {
                attrs.push(("w:before".to_string(), block.space_before.to_string()));
            }
            if block.space_after > 0 {
                attrs.push(("w:after".to_string(), block.space_after.to_string()));
            }
            w.create_element("w:spacing").with_attributes(attrs.iter().map(|(k, v)| (k.as_str(), v.as_str()))).write_empty()?;
        }
        Ok(())
    })?;
    Ok(())
}

fn write_list_paragraph<W: std::io::Write>(
    writer: &mut Writer<W>,
    block: &Block,
    footnote_ids: &HashMap<String, i32>,
    endnote_ids: &HashMap<String, i32>,
) -> std::io::Result<()> {
    writer.create_element("w:p").write_inner_content(|w| {
        w.create_element("w:pPr").write_inner_content(|w| {
            w.create_element("w:pStyle").with_attribute(("w:val", "ListParagraph")).write_empty()?;
            w.create_element("w:numPr").write_inner_content(|w| {
                w.create_element("w:ilvl").with_attribute(("w:val", "0")).write_empty()?;
                w.create_element("w:numId")
                    .with_attribute(("w:val", if block.is_ordered { "2" } else { "1" }))
                    .write_empty()?;
                Ok(())
            })?;
            Ok(())
        })?;
        write_block_runs(w, block, footnote_ids, endnote_ids)?;
        Ok(())
    })?;
    Ok(())
}

fn write_run<W: std::io::Write>(
    writer: &mut Writer<W>,
    r: &Run,
    paragraph_lang: Option<&str>,
    footnote_ids: &HashMap<String, i32>,
    endnote_ids: &HashMap<String, i32>,
) -> std::io::Result<()> {
    if let Some(note_ref) = &r.note_ref {
        if let Some(&fn_id) = footnote_ids.get(note_ref) {
            writer.create_element("w:r").write_inner_content(|w| {
                w.create_element("w:rPr").write_inner_content(|w| {
                    w.create_element("w:rStyle").with_attribute(("w:val", "FootnoteReference")).write_empty()?;
                    Ok(())
                })?;
                w.create_element("w:footnoteReference").with_attribute(("w:id", fn_id.to_string().as_str())).write_empty()?;
                Ok(())
            })?;
            return Ok(());
        }
        if let Some(&en_id) = endnote_ids.get(note_ref) {
            writer.create_element("w:r").write_inner_content(|w| {
                w.create_element("w:rPr").write_inner_content(|w| {
                    w.create_element("w:rStyle").with_attribute(("w:val", "EndnoteReference")).write_empty()?;
                    Ok(())
                })?;
                w.create_element("w:endnoteReference").with_attribute(("w:id", en_id.to_string().as_str())).write_empty()?;
                Ok(())
            })?;
            return Ok(());
        }
    }

    // The run's language, else its paragraph's (Word keeps language per run).
    let lang = r.lang.as_deref().or(paragraph_lang).map(str::trim).filter(|l| !l.is_empty());
    writer.create_element("w:r").write_inner_content(|w| {
        let has_rpr = lang.is_some()
            || r.char_style.is_some()
            || r.bold
            || r.italic
            || r.underline
            || r.strikethrough
            || r.superscript
            || r.subscript
            || r.font_face.is_some()
            || r.font_size.is_some()
            || r.colour.is_some();
        if has_rpr {
            w.create_element("w:rPr").write_inner_content(|w| {
                if let Some(cs) = &r.char_style {
                    w.create_element("w:rStyle").with_attribute(("w:val", cs.replace(' ', "").as_str())).write_empty()?;
                }
                if r.bold {
                    w.create_element("w:b").write_empty()?;
                }
                if r.italic {
                    w.create_element("w:i").write_empty()?;
                }
                if r.underline {
                    w.create_element("w:u").with_attribute(("w:val", "single")).write_empty()?;
                }
                if r.strikethrough {
                    w.create_element("w:strike").write_empty()?;
                }
                if r.superscript {
                    w.create_element("w:vertAlign").with_attribute(("w:val", "superscript")).write_empty()?;
                }
                if r.subscript {
                    w.create_element("w:vertAlign").with_attribute(("w:val", "subscript")).write_empty()?;
                }
                if let Some(face) = &r.font_face {
                    w.create_element("w:rFonts").with_attribute(("w:ascii", face.as_str())).write_empty()?;
                }
                if let Some(size) = r.font_size {
                    w.create_element("w:sz").with_attribute(("w:val", size.to_string().as_str())).write_empty()?;
                }
                if let Some(colour) = &r.colour {
                    w.create_element("w:color").with_attribute(("w:val", colour.trim_start_matches('#'))).write_empty()?;
                }
                if let Some(lang) = lang {
                    w.create_element("w:lang").with_attribute(("w:val", lang)).write_empty()?;
                }
                Ok(())
            })?;
        }
        w.create_element("w:t").with_attribute(("xml:space", "preserve")).write_text_content(BytesText::new(&r.text))?;
        Ok(())
    })?;
    Ok(())
}

fn write_table<W: std::io::Write>(
    writer: &mut Writer<W>,
    block: &Block,
    footnote_ids: &HashMap<String, i32>,
    endnote_ids: &HashMap<String, i32>,
) -> std::io::Result<()> {
    let Some(rows) = &block.table_rows else { return Ok(()) };
    writer.create_element("w:tbl").write_inner_content(|w| {
        w.create_element("w:tblPr").write_inner_content(|w| {
            w.create_element("w:tblBorders").write_inner_content(|w| {
                for tag in ["w:top", "w:bottom", "w:left", "w:right", "w:insideH", "w:insideV"] {
                    w.create_element(tag).with_attributes([("w:val", "single"), ("w:sz", "4")]).write_empty()?;
                }
                Ok(())
            })?;
            Ok(())
        })?;

        for row in rows {
            w.create_element("w:tr").write_inner_content(|w| {
                for cell_blocks in row {
                    w.create_element("w:tc").write_inner_content(|w| {
                        w.create_element("w:tcPr").write_inner_content(|w| {
                            w.create_element("w:tcW").with_attributes([("w:w", "0"), ("w:type", "auto")]).write_empty()?;
                            Ok(())
                        })?;
                        if cell_blocks.is_empty() {
                            w.create_element("w:p").write_empty()?;
                        } else {
                            for cb in cell_blocks {
                                write_paragraph(w, cb, footnote_ids, endnote_ids)?;
                            }
                        }
                        Ok(())
                    })?;
                }
                Ok(())
            })?;
        }
        Ok(())
    })?;
    Ok(())
}

fn write_page_break<W: std::io::Write>(writer: &mut Writer<W>) -> std::io::Result<()> {
    writer.create_element("w:p").write_inner_content(|w| {
        w.create_element("w:r").write_inner_content(|w| {
            w.create_element("w:br").with_attribute(("w:type", "page")).write_empty()?;
            Ok(())
        })?;
        Ok(())
    })?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Body - import (mirrors `ConvertParagraph`/`ConvertRun`/`ConvertTable`)
// ---------------------------------------------------------------------------

fn convert_paragraph(p: &XmlNode) -> Option<Block> {
    let ppr = p.child("pPr");
    let style_id = ppr.and_then(|pp| pp.child("pStyle")).and_then(|s| s.attr("w:val")).unwrap_or("Normal");

    let mut kind = BlockType::Paragraph;
    let mut level = 0;
    let mut style = style_id.to_string();

    if style_id.len() >= 7 && style_id[..7].eq_ignore_ascii_case("Heading") {
        let n = style_id["Heading".len()..].replace(' ', "");
        if let Ok(h) = n.trim().parse::<i32>() {
            if (1..=6).contains(&h) {
                kind = BlockType::Heading;
                level = h;
                style = format!("Heading {h}");
            }
        }
    } else if style_id == "Quote" || style_id == "BlockText" {
        kind = BlockType::Quote;
        style = "Quote".to_string();
    }

    let mut runs: Vec<Run> = Vec::new();
    for c in &p.children {
        match c.name.as_str() {
            "r" => runs.extend(convert_run(c)),
            "hyperlink" | "ins" | "smartTag" => runs.extend(c.children_named("r").filter_map(convert_run)),
            "oMath" | "oMathPara" => runs.extend(math_run(c)),
            _ => {}
        }
    }
    if runs.is_empty() && kind == BlockType::Paragraph {
        return None;
    }

    let align_val = ppr.and_then(|pp| pp.child("jc")).and_then(|j| j.attr("w:val"));
    let alignment = match align_val {
        Some("center") => "center",
        Some("right") => "right",
        Some("both") => "justify",
        _ => "left",
    }
    .to_string();

    let ind = ppr.and_then(|pp| pp.child("ind"));
    let spacing = ppr.and_then(|pp| pp.child("spacing"));

    // A paragraph whose runs all share one language is in that language
    // (run languages then aren't repeated); a mixed one keeps them per run.
    let text_runs = || runs.iter().filter(|r| !r.text.trim().is_empty());
    let first_lang = text_runs().next().and_then(|r| r.lang.clone());
    let mark_lang = ppr.and_then(|pp| pp.child("rPr")).and_then(|r| r.child("lang")).and_then(|l| l.attr("w:val")).map(str::to_string);
    let lang = match first_lang {
        Some(l) if text_runs().all(|r| r.lang.as_deref() == Some(l.as_str())) => Some(l),
        None if text_runs().all(|r| r.lang.is_none()) => mark_lang,
        _ => None,
    };
    if lang.is_some() {
        for r in &mut runs {
            r.lang = None;
        }
    }

    Some(Block {
        block_kind: kind,
        style,
        level,
        alignment,
        indent_left: parse_twips(ind.and_then(|i| i.attr("w:left"))),
        indent_right: parse_twips(ind.and_then(|i| i.attr("w:right"))),
        indent_first: parse_twips(ind.and_then(|i| i.attr("w:firstLine"))),
        space_before: parse_twips(spacing.and_then(|s| s.attr("w:before"))),
        space_after: parse_twips(spacing.and_then(|s| s.attr("w:after"))),
        runs,
        lang,
        ..Default::default()
    })
}

fn convert_run(run_el: &XmlNode) -> Option<Run> {
    // `<w:br/>` (a line break that isn't a page break) and `<w:cr/>` become
    // '\n', which `split_block_at_line_breaks` turns into separate
    // paragraphs; `<w:tab/>` becomes '\t'. Only `<w:t>` used to be read, so
    // two lines separated by a line break were glued into one word
    // ("TEXTPAGE") - confirmed live on a Mathpix-generated DOCX.
    let mut text = String::new();
    for c in &run_el.children {
        match c.name.as_str() {
            "t" => text.push_str(&c.text),
            "tab" => text.push('\t'),
            "br" if c.attr("w:type") != Some("page") => text.push('\n'),
            "cr" => text.push('\n'),
            _ => {}
        }
    }
    if text.is_empty() {
        return None;
    }

    let rpr = run_el.child("rPr");
    let bold = rpr.and_then(|r| r.child("b")).is_some();
    let italic = rpr.and_then(|r| r.child("i")).is_some();
    let underline = rpr.and_then(|r| r.child("u")).is_some();
    let strike = rpr.and_then(|r| r.child("strike")).is_some();
    let vert_align = rpr.and_then(|r| r.child("vertAlign")).and_then(|v| v.attr("w:val"));
    let sup = vert_align == Some("superscript");
    let sub = vert_align == Some("subscript");

    let face = rpr.and_then(|r| r.child("rFonts")).and_then(|f| f.attr("w:ascii")).map(str::to_string);
    let size = rpr.and_then(|r| r.child("sz")).and_then(|s| s.attr("w:val")).and_then(|v| v.parse::<i32>().ok());
    let color = rpr.and_then(|r| r.child("color")).and_then(|c| c.attr("w:val")).and_then(|c| {
        if c == "auto" {
            None
        } else {
            Some(format!("#{c}"))
        }
    });
    let char_style = rpr.and_then(|r| r.child("rStyle")).and_then(|s| s.attr("w:val")).map(str::to_string);
    let lang = rpr.and_then(|r| r.child("lang")).and_then(|l| l.attr("w:val")).map(str::trim).filter(|l| !l.is_empty()).map(str::to_string);

    Some(Run {
        text,
        char_style,
        bold,
        italic,
        underline,
        strikethrough: strike,
        superscript: sup,
        subscript: sub,
        font_face: face,
        font_size: size,
        colour: color,
        lang,
        ..Default::default()
    })
}

fn convert_table(table: &XmlNode) -> Block {
    let rows: Vec<Vec<Vec<Block>>> = table
        .children_named("tr")
        .map(|row_el| {
            row_el
                .children_named("tc")
                .map(|cell_el| {
                    let mut cell_blocks: Vec<Block> =
                        cell_el.children_named("p").filter_map(convert_paragraph).collect();
                    if cell_blocks.is_empty() {
                        cell_blocks.push(Block { block_kind: BlockType::Paragraph, style: "Normal".to_string(), ..Default::default() });
                    }
                    cell_blocks
                })
                .collect()
        })
        .collect();
    Block { block_kind: BlockType::Table, table_rows: Some(rows), ..Default::default() }
}

fn build_style_map(styles_el: &XmlNode) -> HashMap<String, Style> {
    let mut id_to_name: HashMap<&str, &str> = HashMap::new();
    for style in styles_el.children_named("style") {
        if let (Some(sid), Some(snm)) = (style.attr("w:styleId"), style.child("name").and_then(|n| n.attr("w:val"))) {
            id_to_name.insert(sid, snm);
        }
    }

    let mut map = HashMap::new();
    for style in styles_el.children_named("style") {
        let (Some(id), Some(name)) = (style.attr("w:styleId"), style.child("name").and_then(|n| n.attr("w:val"))) else {
            continue;
        };
        let _ = id;

        let rpr = style.child("rPr");
        let ppr_style = style.child("pPr");

        let mut style_type = if style.attr("w:type") == Some("character") { "character" } else { "paragraph" }.to_string();
        let link_val = style.child("link").and_then(|l| l.attr("w:val"));
        let linked_name = link_val.and_then(|v| id_to_name.get(v)).map(|s| s.to_string());
        if linked_name.is_some() && style_type == "paragraph" {
            style_type = "linked".to_string();
        }

        let alignment = ppr_style.and_then(|pp| pp.child("jc")).and_then(|j| j.attr("w:val")).and_then(|av| match av {
            "center" => Some("center".to_string()),
            "right" => Some("right".to_string()),
            "both" => Some("justify".to_string()),
            _ => None,
        });

        map.insert(
            name.to_string(),
            Style {
                name: name.to_string(),
                style_type,
                linked_style: linked_name,
                bold: rpr.and_then(|r| r.child("b")).map(|_| true),
                italic: rpr.and_then(|r| r.child("i")).map(|_| true),
                font_face: rpr.and_then(|r| r.child("rFonts")).and_then(|f| f.attr("w:ascii")).map(str::to_string),
                font_size: rpr.and_then(|r| r.child("sz")).and_then(|s| s.attr("w:val")).and_then(|v| v.parse().ok()),
                alignment,
                space_before: ppr_style.and_then(|pp| pp.child("spacing")).and_then(|s| s.attr("w:before")).and_then(|v| v.parse().ok()),
                space_after: ppr_style.and_then(|pp| pp.child("spacing")).and_then(|s| s.attr("w:after")).and_then(|v| v.parse().ok()),
                ..Default::default()
            },
        );
    }
    map
}

fn parse_twips(v: Option<&str>) -> i32 {
    v.and_then(|s| s.parse().ok()).unwrap_or(0)
}

// ---------------------------------------------------------------------------
// Package-level parts: [Content_Types].xml, _rels, docProps/core.xml
// ---------------------------------------------------------------------------

fn content_types_xml(has_footnotes: bool, has_endnotes: bool) -> String {
    let mut overrides = String::new();
    overrides.push_str(r#"<Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>"#);
    overrides.push_str(r#"<Override PartName="/word/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"/>"#);
    overrides.push_str(r#"<Override PartName="/docProps/core.xml" ContentType="application/vnd.openxmlformats-package.core-properties+xml"/>"#);
    if has_footnotes {
        overrides.push_str(r#"<Override PartName="/word/footnotes.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.footnotes+xml"/>"#);
    }
    if has_endnotes {
        overrides.push_str(r#"<Override PartName="/word/endnotes.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.endnotes+xml"/>"#);
    }
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/>{overrides}</Types>"#
    )
}

fn root_rels_xml() -> String {
    r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties" Target="docProps/core.xml"/></Relationships>"#.to_string()
}

fn document_rels_xml(has_footnotes: bool, has_endnotes: bool) -> String {
    let mut rels = String::new();
    rels.push_str(r#"<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/>"#);
    let mut next_id = 2;
    if has_footnotes {
        rels.push_str(&format!(
            r#"<Relationship Id="rId{next_id}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/footnotes" Target="footnotes.xml"/>"#
        ));
        next_id += 1;
    }
    if has_endnotes {
        rels.push_str(&format!(
            r#"<Relationship Id="rId{next_id}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/endnotes" Target="endnotes.xml"/>"#
        ));
    }
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{rels}</Relationships>"#
    )
}

fn build_core_props_xml(m: &DocumentMetadata) -> std::io::Result<Vec<u8>> {
    let mut writer = Writer::new(Cursor::new(Vec::new()));
    writer.write_event(Event::Decl(BytesDecl::new("1.0", Some("UTF-8"), Some("yes"))))?;

    writer
        .create_element("cp:coreProperties")
        .with_attributes([
            ("xmlns:cp", "http://schemas.openxmlformats.org/package/2006/metadata/core-properties"),
            ("xmlns:dc", "http://purl.org/dc/elements/1.1/"),
        ])
        .write_inner_content(|w| {
            w.create_element("dc:title").write_text_content(BytesText::new(&m.title))?;
            w.create_element("dc:creator").write_text_content(BytesText::new(&m.author))?;
            if !m.subject.trim().is_empty() {
                w.create_element("dc:subject").write_text_content(BytesText::new(m.subject.trim()))?;
            }
            if !m.keywords.trim().is_empty() {
                w.create_element("cp:keywords").write_text_content(BytesText::new(m.keywords.trim()))?;
            }
            if !m.lang.trim().is_empty() {
                w.create_element("dc:language").write_text_content(BytesText::new(m.lang.trim()))?;
            }
            Ok(())
        })?;

    Ok(writer.into_inner().into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Note, Page};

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
    fn paragraph_languages_round_trip_through_docx() {
        let bytes = write_docx(&bilingual_doc()).unwrap();
        let back = read_docx(&bytes, "x").unwrap();
        assert_eq!(back.metadata.lang, "en");
        assert_eq!(block_langs(&back), vec![None, Some("fr".to_string()), Some("af".to_string())]);
    }

    fn page_text(page: &Page) -> String {
        page.blocks.iter().flat_map(|b| b.runs.iter()).map(|r| r.text.as_str()).collect::<Vec<_>>().join(" ")
    }

    /// A minimal .docx whose `word/document.xml` body is `body_xml`.
    fn docx_from_body(body_xml: &str) -> Vec<u8> {
        let xml = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><w:body>{body_xml}</w:body></w:document>"#
        );
        let mut buf = Cursor::new(Vec::new());
        {
            let mut zip = zip::ZipWriter::new(&mut buf);
            zip.start_file("word/document.xml", zip::write::SimpleFileOptions::default()).unwrap();
            zip.write_all(xml.as_bytes()).unwrap();
            zip.finish().unwrap();
        }
        buf.into_inner()
    }

    #[test]
    fn pictures_are_imported_with_alt_text_and_size() {
        let body = r#"<w:p><w:r><w:t>Before</w:t></w:r></w:p>
<w:p><w:r><w:drawing><wp:inline xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing"><wp:extent cx="1143000" cy="762000"/><wp:docPr id="1" name="Picture 1" descr="A red rectangle"/><a:graphic xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><a:graphicData><pic:pic xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:blipFill><a:blip r:embed="rId7"/></pic:blipFill></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>
<w:p><w:r><w:pict><v:shape xmlns:v="urn:schemas-microsoft-com:vml"><v:imagedata r:id="rId8" o:title="Old picture"/></v:shape></w:pict></w:r></w:p>
<w:p><w:r><w:t>After</w:t></w:r></w:p>"#;
        let xml = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><w:body>{body}</w:body></w:document>"#
        );
        let rels = r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId7" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="media/image1.png"/><Relationship Id="rId8" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="/word/media/old.png"/><Relationship Id="rId9" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="http://example.com/x.png" TargetMode="External"/></Relationships>"#;
        let mut buf = Cursor::new(Vec::new());
        {
            let mut zip = zip::ZipWriter::new(&mut buf);
            let opts = zip::write::SimpleFileOptions::default();
            zip.start_file("word/document.xml", opts).unwrap();
            zip.write_all(xml.as_bytes()).unwrap();
            zip.start_file("word/_rels/document.xml.rels", opts).unwrap();
            zip.write_all(rels.as_bytes()).unwrap();
            zip.start_file("word/media/image1.png", opts).unwrap();
            zip.write_all(b"PNG-ONE").unwrap();
            zip.start_file("word/media/old.png", opts).unwrap();
            zip.write_all(b"PNG-OLD").unwrap();
            zip.finish().unwrap();
        }
        let doc = read_docx(&buf.into_inner(), "t").unwrap();
        let blocks = &doc.pages[0].blocks;
        let kinds: Vec<_> = blocks.iter().map(|b| b.block_kind.clone()).collect();
        assert_eq!(kinds, vec![BlockType::Paragraph, BlockType::Image, BlockType::Image, BlockType::Paragraph]);
        let img = &blocks[1];
        assert_eq!(img.image_alt.as_deref(), Some("A red rectangle"));
        assert_eq!((img.image_width, img.image_height), (Some(120), Some(80)));
        assert_eq!(doc.image_data.get(img.image_path.as_deref().unwrap()).map(Vec::as_slice), Some(&b"PNG-ONE"[..]));
        let old = &blocks[2];
        assert_eq!(old.image_alt.as_deref(), Some("Old picture"));
        assert_eq!(doc.image_data.get(old.image_path.as_deref().unwrap()).map(Vec::as_slice), Some(&b"PNG-OLD"[..]));
    }

    /// A real Word file: `SM_DOCX=path cargo test ... real_docx_pictures -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn real_docx_pictures() {
        let path = std::env::var("SM_DOCX").expect("SM_DOCX");
        let doc = read_docx(&std::fs::read(path).unwrap(), "t").unwrap();
        for b in doc.pages.iter().flat_map(|p| &p.blocks) {
            match b.block_kind {
                BlockType::Image => println!("IMAGE {:?} alt={:?} {:?}x{:?} bytes={}", b.image_path, b.image_alt, b.image_width, b.image_height,
                    b.image_path.as_ref().and_then(|k| doc.image_data.get(k)).map_or(0, Vec::len)),
                _ => println!("TEXT {}", b.runs.iter().map(|r| r.text.as_str()).collect::<String>()),
            }
        }
    }

    #[test]
    fn multi_page_document_round_trips_as_multiple_pages() {
        let page = |text: &str| Page {
            blocks: vec![Block { runs: vec![Run { text: text.to_string(), ..Default::default() }], ..Default::default() }],
            ..Default::default()
        };
        let doc = Document { pages: vec![page("First page"), page("Second page")], ..Default::default() };
        let back = read_docx(&write_docx(&doc).unwrap(), "t").unwrap();
        assert_eq!(back.pages.len(), 2, "page break must start a new page");
        assert_eq!(page_text(&back.pages[0]), "First page");
        assert_eq!(page_text(&back.pages[1]), "Second page");
    }

    #[test]
    fn hyperlink_text_is_imported() {
        let bytes = docx_from_body(
            r#"<w:p><w:r><w:t xml:space="preserve">See </w:t></w:r><w:hyperlink r:id="rId1"><w:r><w:t>the site</w:t></w:r></w:hyperlink></w:p>"#,
        );
        let doc = read_docx(&bytes, "t").unwrap();
        assert_eq!(page_text(&doc.pages[0]), "See  the site");
    }

    #[test]
    fn equations_are_exported_as_office_math() {
        let mathml = crate::math::latex_to_mathml(r"\frac{a}{b}", false).unwrap();
        let doc = Document {
            pages: vec![crate::Page {
                blocks: vec![Block {
                    block_kind: BlockType::Paragraph,
                    runs: vec![
                        Run { text: "Half: ".into(), ..Default::default() },
                        Run { text: "a/b".into(), math: Some(mathml), ..Default::default() },
                    ],
                    ..Default::default()
                }],
                ..Default::default()
            }],
            ..Default::default()
        };
        let bytes = write_docx(&doc).unwrap();
        let back = read_docx(&bytes, "t").unwrap();
        let run = back.pages[0].blocks[0].runs.iter().find(|r| r.math.is_some()).expect("the equation comes back as an equation");
        assert!(run.math.as_deref().unwrap().contains("<mfrac>"), "{:?}", run.math);
        assert_eq!(run.text, "a/b");
    }

    #[test]
    fn equation_text_is_imported() {
        let bytes = docx_from_body(
            r#"<w:p><w:r><w:t xml:space="preserve">Area: </w:t></w:r><m:oMath><m:r><m:t>A=πr</m:t></m:r><m:sSup><m:e><m:r><m:t></m:t></m:r></m:e><m:sup><m:r><m:t>2</m:t></m:r></m:sup></m:sSup></m:oMath></w:p>"#,
        );
        let doc = read_docx(&bytes, "t").unwrap();
        let text = page_text(&doc.pages[0]);
        assert!(text.contains("A = πr²"), "an equation is imported in its readable form, got {text:?}");
        let run = doc.pages[0].blocks[0].runs.iter().find(|r| r.math.is_some()).expect("the equation keeps its MathML");
        assert!(run.math.as_deref().unwrap().contains("<msup>"), "{:?}", run.math);
    }

    #[test]
    fn line_break_inside_a_paragraph_splits_it_instead_of_gluing_words() {
        // The exact shape seen live in a Mathpix DOCX: two lines in one
        // paragraph separated by <w:br/>, which used to import as
        // "PAGE ONE MARKER TEXTPAGE TWO MARKER TEXT".
        let bytes = docx_from_body(
            r#"<w:p><w:r><w:t>PAGE ONE MARKER TEXT</w:t><w:br/><w:t>PAGE TWO MARKER TEXT</w:t></w:r></w:p>"#,
        );
        let doc = read_docx(&bytes, "t").unwrap();
        let texts: Vec<String> = doc.pages[0].blocks.iter().map(|b| b.runs.iter().map(|r| r.text.as_str()).collect()).collect();
        assert_eq!(texts, vec!["PAGE ONE MARKER TEXT", "PAGE TWO MARKER TEXT"]);
    }

    #[test]
    fn page_break_before_starts_a_new_page() {
        let bytes = docx_from_body(
            r#"<w:p><w:r><w:t>One</w:t></w:r></w:p><w:p><w:pPr><w:pageBreakBefore/></w:pPr><w:r><w:t>Two</w:t></w:r></w:p>"#,
        );
        let doc = read_docx(&bytes, "t").unwrap();
        assert_eq!(doc.pages.len(), 2);
        assert_eq!(page_text(&doc.pages[1]), "Two");
    }

    fn sample_doc() -> Document {
        Document {
            metadata: DocumentMetadata { title: "My Doc".to_string(), author: "Author".to_string(), ..Default::default() },
            pages: vec![Page {
                blocks: vec![
                    Block {
                        block_kind: BlockType::Heading,
                        level: 1,
                        runs: vec![Run { text: "Title".to_string(), bold: true, ..Default::default() }],
                        ..Default::default()
                    },
                    Block {
                        block_kind: BlockType::Paragraph,
                        runs: vec![
                            Run { text: "Plain, ".to_string(), ..Default::default() },
                            Run { text: "italic".to_string(), italic: true, ..Default::default() },
                        ],
                        ..Default::default()
                    },
                    Block {
                        block_kind: BlockType::List,
                        is_ordered: true,
                        runs: vec![Run { text: "First item".to_string(), ..Default::default() }],
                        ..Default::default()
                    },
                    Block {
                        block_kind: BlockType::Table,
                        table_rows: Some(vec![vec![
                            vec![Block { runs: vec![Run { text: "R1C1".to_string(), ..Default::default() }], ..Default::default() }],
                            vec![Block { runs: vec![Run { text: "R1C2".to_string(), ..Default::default() }], ..Default::default() }],
                        ]]),
                        ..Default::default()
                    },
                ],
                ..Default::default()
            }],
            ..Default::default()
        }
    }

    #[test]
    fn export_produces_a_valid_zip_with_required_ooxml_parts() {
        let doc = sample_doc();
        let bytes = write_docx(&doc).expect("write_docx");
        let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).expect("valid zip");
        for name in ["[Content_Types].xml", "_rels/.rels", "docProps/core.xml", "word/document.xml", "word/styles.xml", "word/_rels/document.xml.rels"] {
            assert!(zip.by_name(name).is_ok(), "missing part: {name}");
        }
    }

    #[test]
    fn import_export_round_trip_preserves_heading_paragraph_list_and_table() {
        let doc = sample_doc();
        let bytes = write_docx(&doc).expect("write_docx");
        let round_tripped = read_docx(&bytes, "fallback").expect("read_docx");

        assert_eq!(round_tripped.metadata.title, "My Doc");
        assert_eq!(round_tripped.metadata.author, "Author");

        let blocks = &round_tripped.pages[0].blocks;
        assert_eq!(blocks[0].block_kind, BlockType::Heading);
        assert_eq!(blocks[0].level, 1);
        assert_eq!(blocks[0].runs[0].text, "Title");
        assert!(blocks[0].runs[0].bold);

        assert_eq!(blocks[1].block_kind, BlockType::Paragraph);
        assert_eq!(blocks[1].runs[0].text, "Plain, ");
        assert_eq!(blocks[1].runs[1].text, "italic");
        assert!(blocks[1].runs[1].italic);

        // Real, pre-existing gap in DocxImporter.cs itself, not fixed here:
        // ConvertParagraph has no case for w:pStyle="ListParagraph" (only
        // Heading/Quote/BlockText), so a list item imports back as a plain
        // Paragraph, not List - the numbering (w:numPr) is silently dropped
        // on import even though export writes it correctly. One-directional,
        // matching the C# original exactly.
        assert_eq!(blocks[2].block_kind, BlockType::Paragraph);
        assert_eq!(blocks[2].style, "ListParagraph");
        assert_eq!(blocks[2].runs[0].text, "First item");

        assert_eq!(blocks[3].block_kind, BlockType::Table);
        let rows = blocks[3].table_rows.as_ref().unwrap();
        assert_eq!(rows[0][0][0].runs[0].text, "R1C1");
        assert_eq!(rows[0][1][0].runs[0].text, "R1C2");
    }

    #[test]
    fn export_footnote_reference_produces_real_ooxml_footnote() {
        let doc = Document {
            notes: vec![Note { id: "f1".to_string(), kind: "footnote".to_string(), runs: vec![Run { text: "A real footnote.".to_string(), ..Default::default() }] }],
            pages: vec![Page {
                blocks: vec![Block {
                    runs: vec![
                        Run { text: "Body".to_string(), ..Default::default() },
                        Run { text: "1".to_string(), superscript: true, note_ref: Some("f1".to_string()), ..Default::default() },
                    ],
                    ..Default::default()
                }],
                ..Default::default()
            }],
            ..Default::default()
        };
        let bytes = write_docx(&doc).expect("write_docx");
        let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).expect("valid zip");
        assert!(zip.by_name("word/footnotes.xml").is_ok());

        let mut footnotes_bytes = Vec::new();
        zip.by_name("word/footnotes.xml").unwrap().read_to_end(&mut footnotes_bytes).unwrap();
        let footnotes_xml = String::from_utf8(footnotes_bytes).unwrap();
        assert!(footnotes_xml.contains("A real footnote."));

        let mut document_bytes = Vec::new();
        zip.by_name("word/document.xml").unwrap().read_to_end(&mut document_bytes).unwrap();
        let document_xml = String::from_utf8(document_bytes).unwrap();
        assert!(document_xml.contains("w:footnoteReference"));
    }

    #[test]
    fn import_skips_empty_normal_paragraphs() {
        let doc = Document {
            pages: vec![Page {
                blocks: vec![
                    Block { block_kind: BlockType::Paragraph, runs: vec![], ..Default::default() },
                    Block { runs: vec![Run { text: "Real text".to_string(), ..Default::default() }], ..Default::default() },
                ],
                ..Default::default()
            }],
            ..Default::default()
        };
        let bytes = write_docx(&doc).expect("write_docx");
        let round_tripped = read_docx(&bytes, "fallback").expect("read_docx");
        assert_eq!(round_tripped.pages[0].blocks.len(), 1);
        assert_eq!(round_tripped.pages[0].blocks[0].runs[0].text, "Real text");
    }

    #[test]
    fn import_uses_fallback_title_matching_filename_convention() {
        let doc = Document { pages: vec![Page::default()], ..Default::default() };
        let bytes = write_docx(&doc).expect("write_docx");
        let round_tripped = read_docx(&bytes, "fallback").expect("read_docx");
        // metadata.title is "" (Document::default's title), not the missing-element
        // fallback case - dc:title IS present (just empty), matching C#'s own
        // "present but empty string" vs. "absent entirely" distinction.
        assert_eq!(round_tripped.metadata.title, "");
    }
}
