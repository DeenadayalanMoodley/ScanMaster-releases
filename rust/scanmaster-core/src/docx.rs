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

    let has_comments = !doc.comments.is_empty();
    prepare_write_marks(doc);
    WRITE_LINKS.with(|l| l.borrow_mut().clear());
    assign_lists(doc);
    WRITE_MEDIA.with(|m| *m.borrow_mut() = WriteMedia { bytes: doc.image_data.clone(), used: Vec::new() });
    // Headers and footers are parts of their own, which the section properties point at.
    let hf = build_header_footer_parts(&doc.header_footer)?;
    let sect = build_sect_pr(doc, &hf);
    let document_xml = build_document_xml(doc, &footnote_ids, &endnote_ids, &sect);
    let media = WRITE_MEDIA.with(|m| std::mem::take(&mut m.borrow_mut().used));
    WRITE_MEDIA.with(|m| *m.borrow_mut() = WriteMedia::default());
    let numbering_xml = WRITE_LISTS.with(|l| {
        let l = l.borrow();
        (!l.defs.is_empty()).then(|| build_numbering_xml(&l))
    });
    WRITE_LISTS.with(|l| *l.borrow_mut() = WriteLists::default());
    WRITE_MARKS.with(|m| *m.borrow_mut() = WriteMarks::default());
    let links = WRITE_LINKS.with(|l| std::mem::take(&mut *l.borrow_mut()));
    let document_xml = document_xml?;
    let styles_xml = build_styles_xml(&doc.styles)?;
    let core_xml = build_core_props_xml(&doc.metadata)?;
    let settings_xml = doc.header_footer.different_even.then(|| {
        format!(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:settings xmlns:w="{W_NS}"><w:evenAndOddHeaders/></w:settings>"#)
    });
    // What the parts above add to the package: content types and relationships.
    let mut extra_types = String::new();
    let mut extra_rels = String::new();
    for ext in media.iter().map(|m| m.ext.as_str()).collect::<std::collections::BTreeSet<_>>() {
        let mime = match ext {
            "jpg" | "jpeg" => "image/jpeg",
            "gif" => "image/gif",
            "bmp" => "image/bmp",
            "webp" => "image/webp",
            _ => "image/png",
        };
        extra_types.push_str(&format!(r#"<Default Extension="{ext}" ContentType="{mime}"/>"#));
    }
    for m in &media {
        extra_rels.push_str(&format!(
            r#"<Relationship Id="{}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="{}"/>"#,
            m.rid, m.target
        ));
    }
    for p in &hf {
        extra_types.push_str(&format!(
            r#"<Override PartName="/word/{}" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.{}+xml"/>"#,
            p.file,
            if p.header { "header" } else { "footer" }
        ));
        extra_rels.push_str(&format!(
            r#"<Relationship Id="{}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/{}" Target="{}"/>"#,
            p.rid,
            if p.header { "header" } else { "footer" },
            p.file
        ));
    }
    if settings_xml.is_some() {
        extra_types.push_str(r#"<Override PartName="/word/settings.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.settings+xml"/>"#);
        extra_rels.push_str(r#"<Relationship Id="rIdSettings" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/settings" Target="settings.xml"/>"#);
    }
    let content_types = content_types_xml(has_footnotes, has_endnotes, has_comments, numbering_xml.is_some(), &extra_types);
    let root_rels = root_rels_xml();
    let document_rels = document_rels_xml(has_footnotes, has_endnotes, has_comments, numbering_xml.is_some(), &links, &extra_rels);

    let mut zip_buf = Cursor::new(Vec::new());
    {
        let mut zip = zip::ZipWriter::new(&mut zip_buf);
        let options: zip::write::SimpleFileOptions =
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

        if let Some(xml) = &numbering_xml {
            zip.start_file("word/numbering.xml", options)?;
            zip.write_all(xml.as_bytes())?;
        }
        for p in &hf {
            zip.start_file(format!("word/{}", p.file), options)?;
            zip.write_all(&p.xml)?;
        }
        if let Some(xml) = &settings_xml {
            zip.start_file("word/settings.xml", options)?;
            zip.write_all(xml.as_bytes())?;
        }
        for m in &media {
            zip.start_file(format!("word/{}", m.target), options)?;
            zip.write_all(&m.bytes)?;
        }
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
        if has_comments {
            zip.start_file("word/comments.xml", options)?;
            zip.write_all(&build_comments_xml(&doc.comments)?)?;
            zip.start_file("word/commentsExtended.xml", options)?;
            zip.write_all(&build_comments_extended_xml(&doc.comments)?)?;
        }

        zip.finish()?;
    }
    Ok(zip_buf.into_inner())
}

pub fn read_docx(bytes: &[u8], fallback_title: &str) -> Result<Document, DocxError> {
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes))?;
    crate::limits::begin_archive();
    if crate::limits::check_entry_count(zip.len()).is_err() {
        return Err(DocxError::Invalid("the .docx holds too many parts"));
    }

    let document_bytes = read_zip_entry(&mut zip, "word/document.xml")
        .ok_or(DocxError::Invalid("word/document.xml not found in .docx"))?;
    let styles_bytes = read_zip_entry(&mut zip, "word/styles.xml");
    let core_bytes = read_zip_entry(&mut zip, "docProps/core.xml");

    let document_root = crate::xmltree::parse(&document_bytes)?;
    READ_NUMBERING.with(|m| {
        *m.borrow_mut() = read_zip_entry(&mut zip, "word/numbering.xml")
            .and_then(|b| crate::xmltree::parse(&b).ok())
            .map(|root| read_numbering(&root))
            .unwrap_or_default();
    });
    READ_STYLE_NUM.with(|m| {
        *m.borrow_mut() = styles_bytes
            .as_deref()
            .and_then(|b| crate::xmltree::parse(b).ok())
            .map(|root| {
                root.children_named("style")
                    .filter_map(|st| {
                        let np = st.child("pPr")?.child("numPr")?;
                        let id = np.child("numId")?.attr("w:val")?.to_string();
                        let ilvl = np.child("ilvl").and_then(|n| n.attr("w:val")).and_then(|v| v.parse().ok()).unwrap_or(0);
                        Some((st.attr("w:styleId")?.to_string(), (id, ilvl)))
                    })
                    .collect()
            })
            .unwrap_or_default();
    });
    READ_LIST_SEEN.with(|m| m.borrow_mut().clear());
    READ_NOTE_COUNT.with(|c| c.set((0, 0)));
    READ_STYLE_NAMES.with(|m| {
        *m.borrow_mut() = styles_bytes
            .as_deref()
            .and_then(|b| crate::xmltree::parse(b).ok())
            .map(|root| {
                root.children_named("style")
                    .filter_map(|st| Some((st.attr("w:styleId")?.to_string(), st.child("name")?.attr("w:val")?.to_string())))
                    .collect()
            })
            .unwrap_or_default();
    });
    let comments = read_comments(
        read_zip_entry(&mut zip, "word/comments.xml").as_deref(),
        read_zip_entry(&mut zip, "word/commentsExtended.xml").as_deref(),
    );
    READ_MARKS.with(|m| {
        *m.borrow_mut() = ReadMarks {
            known_comments: comments.iter().map(|c| c.id.trim_start_matches('w').to_string()).collect(),
            ..Default::default()
        }
    });
    let rels = read_zip_entry(&mut zip, "word/_rels/document.xml.rels")
        .and_then(|b| crate::xmltree::parse(&b).ok())
        .map(|root| image_relationships(&root))
        .unwrap_or_default();
    let links = read_zip_entry(&mut zip, "word/_rels/document.xml.rels")
        .and_then(|b| crate::xmltree::parse(&b).ok())
        .map(|root| {
            root.children_named("Relationship")
                .filter(|r| r.attr("Type").is_some_and(|t| t.ends_with("/hyperlink")))
                .filter_map(|r| Some((r.attr("Id")?.to_string(), r.attr("Target")?.to_string())))
                .collect::<HashMap<_, _>>()
        })
        .unwrap_or_default();
    READ_LINKS.with(|l| *l.borrow_mut() = links);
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
                        image_alt: if pic.decorative { Some(String::new()) } else { pic.alt },
                        image_purpose: pic.decorative.then(|| "decorative".to_string()),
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
            _ => {
                read_marker(child);
            }
        }
    }
    if !blocks.is_empty() || pages.is_empty() {
        flush(&mut pages, &mut blocks);
    }
    READ_MARKS.with(|m| *m.borrow_mut() = ReadMarks::default());
    READ_LINKS.with(|l| l.borrow_mut().clear());
    READ_NUMBERING.with(|m| m.borrow_mut().clear());
    READ_STYLE_NUM.with(|m| m.borrow_mut().clear());
    READ_STYLE_NAMES.with(|m| m.borrow_mut().clear());

    // Footnotes and endnotes, headers and footers, the page's size and margins.
    let notes: Vec<Note> = [("word/footnotes.xml", "footnote", "fn"), ("word/endnotes.xml", "endnote", "en")]
        .iter()
        .flat_map(|(path, kind, prefix)| read_notes(read_zip_entry(&mut zip, path).as_deref(), kind, prefix))
        .collect();
    let (header_footer, page_layout) = read_section(&mut zip, body);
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
        comments,
        notes,
        header_footer,
        page_layout,
        ..Default::default()
    })
}

/// The notes of `word/footnotes.xml` / `word/endnotes.xml` (their separators left out), with ids
/// `fn1`, `en1`, ... that the references in the text carry.
fn read_notes(bytes: Option<&[u8]>, kind: &str, prefix: &str) -> Vec<Note> {
    let Some(root) = bytes.and_then(|b| crate::xmltree::parse(b).ok()) else { return Vec::new() };
    let mut out = Vec::new();
    for n in root.children.iter().filter(|c| c.name == "footnote" || c.name == "endnote") {
        if n.attr("w:type").is_some_and(|t| t != "normal") {
            continue;
        }
        let Some(id) = n.attr("w:id").and_then(|v| v.parse::<i32>().ok()).filter(|i| *i > 0) else { continue };
        let mut runs: Vec<Run> = Vec::new();
        for p in n.children_named("p") {
            for r in paragraph_runs(p) {
                if r.child("footnoteRef").is_some() || r.child("endnoteRef").is_some() {
                    continue;
                }
                runs.extend(convert_run(r));
            }
        }
        if let Some(first) = runs.first_mut() {
            first.text = first.text.trim_start().to_string();
        }
        runs.retain(|r| !r.text.is_empty());
        out.push(Note { id: format!("{prefix}{id}"), kind: kind.to_string(), runs });
    }
    out
}

/// Headers, footers and page set-up from the body's section properties.
fn read_section<R: Read + std::io::Seek>(zip: &mut zip::ZipArchive<R>, body: &XmlNode) -> (HeaderFooter, PageLayout) {
    let mut hf = HeaderFooter::default();
    let mut layout = PageLayout::default();
    let Some(sect) = body.child("sectPr") else { return (hf, layout) };
    let rels: HashMap<String, String> = read_zip_entry(zip, "word/_rels/document.xml.rels")
        .and_then(|b| crate::xmltree::parse(&b).ok())
        .map(|root| {
            root.children_named("Relationship")
                .filter_map(|r| Some((r.attr("Id")?.to_string(), r.attr("Target")?.to_string())))
                .collect()
        })
        .unwrap_or_default();
    let mut part = |reference: &XmlNode| -> Vec<Block> {
        let Some(target) = reference.attr("r:id").and_then(|id| rels.get(id)) else { return Vec::new() };
        let path = match target.strip_prefix('/') {
            Some(abs) => abs.to_string(),
            None => format!("word/{target}"),
        };
        let Some(root) = read_zip_entry(zip, &path).and_then(|b| crate::xmltree::parse(&b).ok()) else { return Vec::new() };
        root.children_named("p").filter_map(convert_paragraph).flat_map(split_block_at_line_breaks).collect()
    };
    for r in sect.children_named("headerReference") {
        match r.attr("w:type").unwrap_or("default") {
            "first" => hf.first_header = part(r),
            "even" => hf.even_header = part(r),
            _ => hf.header = part(r),
        }
    }
    for r in sect.children_named("footerReference") {
        match r.attr("w:type").unwrap_or("default") {
            "first" => hf.first_footer = part(r),
            "even" => hf.even_footer = part(r),
            _ => hf.footer = part(r),
        }
    }
    hf.different_first = sect.child("titlePg").is_some_and(|t| t.attr("w:val").is_none_or(|v| v != "0" && v != "false"));
    hf.different_even = read_zip_entry(zip, "word/settings.xml")
        .and_then(|b| crate::xmltree::parse(&b).ok())
        .is_some_and(|s| s.child("evenAndOddHeaders").is_some());
    let num = |n: Option<&XmlNode>, k: &str| n.and_then(|e| e.attr(k)).and_then(|v| v.parse::<i32>().ok());
    if let Some(sz) = sect.child("pgSz") {
        let (w, h) = (num(Some(sz), "w:w").unwrap_or(layout.width), num(Some(sz), "w:h").unwrap_or(layout.height));
        layout.landscape = sz.attr("w:orient") == Some("landscape");
        // The width and height are stored for portrait; landscape swaps them.
        (layout.width, layout.height) = if layout.landscape && w > h { (h, w) } else { (w, h) };
        if (layout.width, layout.height) != (11906, 16838) {
            layout.paper_size = "Custom".to_string();
        }
    }
    if let Some(m) = sect.child("pgMar") {
        layout.margin_top = num(Some(m), "w:top").unwrap_or(layout.margin_top);
        layout.margin_bottom = num(Some(m), "w:bottom").unwrap_or(layout.margin_bottom);
        layout.margin_left = num(Some(m), "w:left").unwrap_or(layout.margin_left);
        layout.margin_right = num(Some(m), "w:right").unwrap_or(layout.margin_right);
        layout.gutter = num(Some(m), "w:gutter").unwrap_or(0);
        hf.header_distance = num(Some(m), "w:header").unwrap_or(hf.header_distance);
        hf.footer_distance = num(Some(m), "w:footer").unwrap_or(hf.footer_distance);
    }
    if let Some(c) = sect.child("cols") {
        layout.columns = num(Some(c), "w:num").unwrap_or(1).max(1);
        layout.column_gap = num(Some(c), "w:space").unwrap_or(layout.column_gap);
    }
    (hf, layout)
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
    decorative: bool,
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
        let mut marks = Vec::new();
        find(d, "decorative", &mut marks);
        let decorative = marks.iter().any(|m| matches!(m.attr("val"), Some("1" | "true")));
        let mut extents = Vec::new();
        find(d, "extent", &mut extents);
        const EMU_PER_PX: i64 = 9525;
        let size = extents.first().and_then(|e| {
            let cx: i64 = e.attr("cx")?.parse().ok()?;
            let cy: i64 = e.attr("cy")?.parse().ok()?;
            (cx > 0 && cy > 0).then(|| ((cx / EMU_PER_PX) as i32, (cy / EMU_PER_PX) as i32))
        });
        out.push(DocxPicture { rel_id: rel_id.to_string(), alt, size, decorative });
    }
    let mut picts = Vec::new();
    find(p, "pict", &mut picts);
    for pict in picts {
        let mut data = Vec::new();
        find(pict, "imagedata", &mut data);
        if let Some(rel_id) = data.first().and_then(|d| d.attr("r:id")) {
            let alt = data.first().and_then(|d| d.attr("o:title")).filter(|a| !a.trim().is_empty()).map(str::to_string);
            out.push(DocxPicture { rel_id: rel_id.to_string(), alt, size: None, decorative: false });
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
    let entry = zip.by_name(name).ok()?;
    // Counted against the archive's limits (see `limits`); too big reads as missing.
    crate::limits::read_archive_entry(entry).ok()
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
    sect_pr: &str,
) -> std::io::Result<Vec<u8>> {
    let mut writer = Writer::new(Cursor::new(Vec::new()));
    writer.write_event(Event::Decl(BytesDecl::new("1.0", Some("UTF-8"), Some("yes"))))?;

    writer
        .create_element("w:document")
        .with_attribute(("xmlns:w", W_NS))
        .with_attribute(("xmlns:m", M_NS))
        .with_attribute(("xmlns:r", "http://schemas.openxmlformats.org/officeDocument/2006/relationships"))
        .with_attribute(("xmlns:wp", "http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing"))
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
                write_orphan_comments(w, doc)?;
                if !wrote_any {
                    w.create_element("w:p").write_empty()?;
                }
                w.get_mut().write_all(sect_pr.as_bytes())?;
                Ok(())
            })?;
            Ok(())
        })?;

    Ok(writer.into_inner().into_inner())
}

// ---------------------------------------------------------------------------
// Pictures, headers and footers - export
// ---------------------------------------------------------------------------

#[derive(Default)]
struct WriteMedia {
    /// The document's pictures by key (`Document::image_data`).
    bytes: HashMap<String, Vec<u8>>,
    used: Vec<MediaPart>,
}

struct MediaPart {
    key: String,
    rid: String,
    /// Path inside `word/` (`media/image1.png`).
    target: String,
    ext: String,
    bytes: Vec<u8>,
}

fn image_extension(bytes: &[u8]) -> &'static str {
    match bytes {
        [0xFF, 0xD8, ..] => "jpeg",
        [b'G', b'I', b'F', ..] => "gif",
        [b'B', b'M', ..] => "bmp",
        [b'R', b'I', b'F', b'F', ..] => "webp",
        _ => "png",
    }
}

/// A picture as an inline drawing in its own paragraph, with its description as the alternative
/// text. `false` when the picture has no bytes to embed (the caller writes its description as text).
fn write_picture<W: std::io::Write>(writer: &mut Writer<W>, block: &Block) -> std::io::Result<bool> {
    let Some(key) = block.image_path.as_deref() else { return Ok(false) };
    let found = WRITE_MEDIA.with(|m| {
        let mut m = m.borrow_mut();
        if let Some(p) = m.used.iter().find(|p| p.key == key) {
            return Some((p.rid.clone(), p.bytes.clone()));
        }
        let bytes = m.bytes.get(key)?.clone();
        let n = m.used.len() + 1;
        let ext = image_extension(&bytes).to_string();
        let rid = format!("rIdImg{n}");
        m.used.push(MediaPart { key: key.to_string(), rid: rid.clone(), target: format!("media/image{n}.{ext}"), ext, bytes: bytes.clone() });
        Some((rid, bytes))
    });
    let Some((rid, bytes)) = found else { return Ok(false) };
    // Size in pixels (96 dpi) -> EMU.
    let (w_px, h_px) = match (block.image_width, block.image_height) {
        (Some(w), Some(h)) if w > 0 && h > 0 => (w, h),
        _ => image::ImageReader::new(Cursor::new(&bytes))
            .with_guessed_format()
            .ok()
            .and_then(|r| r.into_dimensions().ok())
            .map(|(w, h)| (w as i32, h as i32))
            .unwrap_or((300, 200)),
    };
    let (cx, cy) = (i64::from(w_px.max(1)) * 9525, i64::from(h_px.max(1)) * 9525);
    let n = WRITE_MEDIA.with(|m| m.borrow().used.iter().position(|p| p.rid == rid).unwrap_or(0) + 1);
    let alt = esc_xml(block.image_alt.as_deref().unwrap_or(""));
    let decorative = if crate::picture_purpose::of(block) == crate::picture_purpose::Purpose::Decorative {
        r#"<a:extLst xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><a:ext uri="{C183D7F6-B498-43B3-948B-1728B52AA6E4}"><adec:decorative xmlns:adec="http://schemas.microsoft.com/office/drawing/2017/decorative" val="1"/></a:ext></a:extLst>"#
    } else {
        ""
    };
    let xml = format!(
        r#"<w:p><w:r><w:drawing><wp:inline distT="0" distB="0" distL="0" distR="0"><wp:extent cx="{cx}" cy="{cy}"/><wp:docPr id="{n}" name="Picture {n}" descr="{alt}">{decorative}</wp:docPr><a:graphic xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:pic xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:nvPicPr><pic:cNvPr id="{n}" name="image{n}" descr="{alt}"/><pic:cNvPicPr/></pic:nvPicPr><pic:blipFill><a:blip r:embed="{rid}"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill><pic:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="{cx}" cy="{cy}"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></pic:spPr></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>"#
    );
    writer.get_mut().write_all(xml.as_bytes())?;
    Ok(true)
}

fn esc_xml(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

struct HfPart {
    header: bool,
    /// "default", "first" or "even".
    kind: &'static str,
    rid: String,
    file: String,
    xml: Vec<u8>,
}

fn build_header_footer_parts(hf: &HeaderFooter) -> std::io::Result<Vec<HfPart>> {
    let mut parts = Vec::new();
    let mut add = |header: bool, kind: &'static str, blocks: &[Block], parts: &mut Vec<HfPart>| -> std::io::Result<()> {
        if blocks.is_empty() {
            return Ok(());
        }
        let n = parts.len() + 1;
        let tag = if header { "w:hdr" } else { "w:ftr" };
        let mut writer = Writer::new(Cursor::new(Vec::new()));
        writer.write_event(Event::Decl(BytesDecl::new("1.0", Some("UTF-8"), Some("yes"))))?;
        let none = HashMap::new();
        writer
            .create_element(tag)
            .with_attribute(("xmlns:w", W_NS))
            .with_attribute(("xmlns:m", M_NS))
            .with_attribute(("xmlns:r", "http://schemas.openxmlformats.org/officeDocument/2006/relationships"))
            .write_inner_content(|w| {
                for b in blocks {
                    write_block(w, b, &none, &none)?;
                }
                Ok(())
            })?;
        parts.push(HfPart {
            header,
            kind,
            rid: format!("rIdHf{n}"),
            file: format!("{}{n}.xml", if header { "header" } else { "footer" }),
            xml: writer.into_inner().into_inner(),
        });
        Ok(())
    };
    add(true, "default", &hf.header, &mut parts)?;
    add(true, "first", &hf.first_header, &mut parts)?;
    add(true, "even", &hf.even_header, &mut parts)?;
    add(false, "default", &hf.footer, &mut parts)?;
    add(false, "first", &hf.first_footer, &mut parts)?;
    add(false, "even", &hf.even_footer, &mut parts)?;
    Ok(parts)
}

/// The section properties: header and footer parts, page size and margins, columns.
fn build_sect_pr(doc: &Document, parts: &[HfPart]) -> String {
    let l = &doc.page_layout;
    let hf = &doc.header_footer;
    let mut x = String::from("<w:sectPr>");
    for p in parts.iter().filter(|p| p.header) {
        x.push_str(&format!(r#"<w:headerReference w:type="{}" r:id="{}"/>"#, p.kind, p.rid));
    }
    for p in parts.iter().filter(|p| !p.header) {
        x.push_str(&format!(r#"<w:footerReference w:type="{}" r:id="{}"/>"#, p.kind, p.rid));
    }
    let (w, h) = if l.landscape && l.width < l.height { (l.height, l.width) } else { (l.width, l.height) };
    let orient = if l.landscape { r#" w:orient="landscape""# } else { "" };
    x.push_str(&format!(r#"<w:pgSz w:w="{w}" w:h="{h}"{orient}/>"#));
    x.push_str(&format!(
        r#"<w:pgMar w:top="{}" w:right="{}" w:bottom="{}" w:left="{}" w:header="{}" w:footer="{}" w:gutter="{}"/>"#,
        l.margin_top, l.margin_right, l.margin_bottom, l.margin_left, hf.header_distance, hf.footer_distance, l.gutter
    ));
    if l.columns > 1 {
        x.push_str(&format!(r#"<w:cols w:num="{}" w:space="{}"/>"#, l.columns, l.column_gap));
    }
    if hf.different_first {
        x.push_str("<w:titlePg/>");
    }
    x.push_str("</w:sectPr>");
    x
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
        BlockType::Image if write_picture(writer, block)? => {}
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
        let index = write_marks_before(w, run)?;
        if let Some(omml) = run.math.as_deref().and_then(crate::math::mathml_to_omml) {
            let omml = match omml.strip_prefix("<m:oMathPara>").and_then(|o| o.strip_suffix("</m:oMathPara>")) {
                Some(inline) if !alone => inline.to_string(),
                _ => omml,
            };
            w.write_event(Event::Text(BytesText::from_escaped(omml)))?;
        } else if let Some(url) = run.link.as_deref().filter(|_| run.note_ref.is_none()).and_then(crate::safe_markup::safe_href) {
            let rid = WRITE_LINKS.with(|l| {
                let mut l = l.borrow_mut();
                let i = l.iter().position(|u| *u == url).unwrap_or_else(|| {
                    l.push(url.clone());
                    l.len() - 1
                });
                100 + i
            });
            w.create_element("w:hyperlink").with_attribute(("r:id", format!("rId{rid}").as_str())).write_inner_content(|w| {
                write_run(w, run, block.lang.as_deref(), footnote_ids, endnote_ids)
            })?;
        } else {
            write_run(w, run, block.lang.as_deref(), footnote_ids, endnote_ids)?;
        }
        write_marks_after(w, run, index)?;
    }
    Ok(())
}

fn write_paragraph_properties<W: std::io::Write>(writer: &mut Writer<W>, block: &Block) -> std::io::Result<()> {
    let is_list = block.block_kind == BlockType::List;
    let style_id = if block.block_kind == BlockType::Heading {
        format!("Heading{}", block.level)
    } else if is_list && block.style == "Normal" {
        "ListParagraph".to_string()
    } else if block.block_kind == BlockType::Quote && matches!(block.style.as_str(), "Normal" | "") {
        "Quote".to_string()
    } else if block.block_kind == BlockType::Code && matches!(block.style.as_str(), "Normal" | "") {
        "Code".to_string()
    } else {
        block.style.replace(' ', "")
    };
    let num = if is_list { WRITE_LISTS.with(|l| l.borrow().assign.get(&(block as *const Block)).copied()) } else { None };
    // Schema order: pStyle, numPr, spacing, ind, jc.
    writer.create_element("w:pPr").write_inner_content(|w| {
        w.create_element("w:pStyle").with_attribute(("w:val", style_id.as_str())).write_empty()?;

        if let Some((num_id, ilvl)) = num {
            w.create_element("w:numPr").write_inner_content(|w| {
                w.create_element("w:ilvl").with_attribute(("w:val", ilvl.to_string().as_str())).write_empty()?;
                w.create_element("w:numId").with_attribute(("w:val", num_id.to_string().as_str())).write_empty()?;
                Ok(())
            })?;
        }

        if block.space_before != 0 || block.space_after != 0 || block.line_spacing > 0 {
            let mut attrs = Vec::new();
            if block.space_before > 0 {
                attrs.push(("w:before".to_string(), block.space_before.to_string()));
            }
            if block.space_after > 0 {
                attrs.push(("w:after".to_string(), block.space_after.to_string()));
            }
            if block.line_spacing > 0 {
                attrs.push(("w:line".to_string(), block.line_spacing.to_string()));
                attrs.push(("w:lineRule".to_string(), "auto".to_string()));
            }
            w.create_element("w:spacing").with_attributes(attrs.iter().map(|(k, v)| (k.as_str(), v.as_str()))).write_empty()?;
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

        if !matches!(block.alignment.as_str(), "left" | "") {
            let val = match block.alignment.as_str() {
                "center" => "center",
                "right" => "right",
                "justify" => "both",
                _ => "left",
            };
            w.create_element("w:jc").with_attribute(("w:val", val)).write_empty()?;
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
    write_paragraph(writer, block, footnote_ids, endnote_ids)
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
            || r.colour.is_some()
            || r.highlight.is_some();
        if has_rpr {
            // Schema order: rStyle, rFonts, b, i, strike, color, sz, shd, u, vertAlign, lang.
            w.create_element("w:rPr").write_inner_content(|w| {
                if let Some(cs) = &r.char_style {
                    w.create_element("w:rStyle").with_attribute(("w:val", cs.replace(' ', "").as_str())).write_empty()?;
                }
                if let Some(face) = &r.font_face {
                    w.create_element("w:rFonts").with_attributes([("w:ascii", face.as_str()), ("w:hAnsi", face.as_str()), ("w:cs", face.as_str())]).write_empty()?;
                }
                if r.bold {
                    w.create_element("w:b").write_empty()?;
                }
                if r.italic {
                    w.create_element("w:i").write_empty()?;
                }
                if r.strikethrough {
                    w.create_element("w:strike").write_empty()?;
                }
                if let Some(colour) = &r.colour {
                    w.create_element("w:color").with_attribute(("w:val", colour.trim_start_matches('#'))).write_empty()?;
                }
                if let Some(size) = r.font_size {
                    w.create_element("w:sz").with_attribute(("w:val", size.to_string().as_str())).write_empty()?;
                }
                if let Some(fill) = r.highlight.as_deref().map(|h| h.trim_start_matches('#')).filter(|h| h.len() == 6) {
                    w.create_element("w:shd").with_attributes([("w:val", "clear"), ("w:color", "auto"), ("w:fill", fill)]).write_empty()?;
                }
                if r.underline {
                    w.create_element("w:u").with_attribute(("w:val", "single")).write_empty()?;
                }
                if r.superscript {
                    w.create_element("w:vertAlign").with_attribute(("w:val", "superscript")).write_empty()?;
                }
                if r.subscript {
                    w.create_element("w:vertAlign").with_attribute(("w:val", "subscript")).write_empty()?;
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
            // The table's alignment goes before its borders (the order Word's schema asks for).
            match block.table_align.as_deref() {
                Some("center") => { w.create_element("w:jc").with_attribute(("w:val", "center")).write_empty()?; }
                Some("right") => { w.create_element("w:jc").with_attribute(("w:val", "right")).write_empty()?; }
                _ => {}
            }
            let border = if block.table_no_borders { ("w:val", "none") } else { ("w:val", "single") };
            w.create_element("w:tblBorders").write_inner_content(|w| {
                for tag in ["w:top", "w:left", "w:bottom", "w:right", "w:insideH", "w:insideV"] {
                    w.create_element(tag).with_attributes([border, ("w:sz", "4")]).write_empty()?;
                }
                Ok(())
            })?;
            // The first row / column are headers, and the table's alt text.
            let look = [
                ("w:firstRow", if block.table_header_rows > 0 { "1" } else { "0" }),
                ("w:firstColumn", if block.table_first_column_header { "1" } else { "0" }),
            ];
            w.create_element("w:tblLook").with_attributes(look).write_empty()?;
            if let Some(t) = block.table_title.as_deref().filter(|t| !t.is_empty()) {
                w.create_element("w:tblCaption").with_attribute(("w:val", t)).write_empty()?;
            }
            if let Some(d) = block.table_description.as_deref().filter(|d| !d.is_empty()) {
                w.create_element("w:tblDescription").with_attribute(("w:val", d)).write_empty()?;
            }
            Ok(())
        })?;

        // The columns' widths: a grid, the width a column has when it was set.
        if let Some(widths) = block.table_col_widths.as_ref().filter(|w| w.iter().any(|x| *x > 0)) {
            w.create_element("w:tblGrid").write_inner_content(|w| {
                for x in widths {
                    w.create_element("w:gridCol").with_attribute(("w:w", x.max(&0).to_string().as_str())).write_empty()?;
                }
                Ok(())
            })?;
        }
        let mut pending: Vec<(i32, i32)> = Vec::new(); // by column: rows still to cover, columns wide
        for (row_index, row) in rows.iter().enumerate() {
            w.create_element("w:tr").write_inner_content(|w| {
                // A header row repeats on each page, and is what Word and
                // screen readers take as the column headers.
                if (row_index as i32) < block.table_header_rows {
                    w.create_element("w:trPr").write_inner_content(|w| {
                        w.create_element("w:tblHeader").write_empty()?;
                        Ok(())
                    })?;
                }
                // Cells a merged cell above covers are not in `row`; Word wants
                // them there, marked as continuing the merge.
                let mut col = 0usize;
                let mut j = 0usize;
                loop {
                    if let Some(p) = pending.get_mut(col).filter(|p| p.0 > 0) {
                        let span = p.1;
                        p.0 -= 1;
                        w.create_element("w:tc").write_inner_content(|w| {
                            w.create_element("w:tcPr").write_inner_content(|w| {
                                w.create_element("w:tcW").with_attributes([("w:w", "0"), ("w:type", "auto")]).write_empty()?;
                                if span > 1 {
                                    w.create_element("w:gridSpan").with_attribute(("w:val", span.to_string().as_str())).write_empty()?;
                                }
                                w.create_element("w:vMerge").write_empty()?;
                                Ok(())
                            })?;
                            w.create_element("w:p").write_empty()?;
                            Ok(())
                        })?;
                        col += span.max(1) as usize;
                        continue;
                    }
                    let Some(cell_blocks) = row.get(j) else { break };
                    let props = block.cell_props(row_index, j);
                    let (span, down) = (props.col_span.max(1), props.row_span.max(1));
                    if down > 1 {
                        if pending.len() <= col {
                            pending.resize(col + 1, (0, 1));
                        }
                        pending[col] = (down - 1, span);
                    }
                    w.create_element("w:tc").write_inner_content(|w| {
                        w.create_element("w:tcPr").write_inner_content(|w| {
                            w.create_element("w:tcW").with_attributes([("w:w", "0"), ("w:type", "auto")]).write_empty()?;
                            if span > 1 {
                                w.create_element("w:gridSpan").with_attribute(("w:val", span.to_string().as_str())).write_empty()?;
                            }
                            if down > 1 {
                                w.create_element("w:vMerge").with_attribute(("w:val", "restart")).write_empty()?;
                            }
                            if !props.shade.is_empty() {
                                w.create_element("w:shd").with_attributes([("w:val", "clear"), ("w:color", "auto"), ("w:fill", props.shade.as_str())]).write_empty()?;
                            }
                            match props.valign.as_str() {
                                "middle" => w.create_element("w:vAlign").with_attribute(("w:val", "center")).write_empty()?,
                                "bottom" => w.create_element("w:vAlign").with_attribute(("w:val", "bottom")).write_empty()?,
                                _ => w,
                            };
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
                    col += span as usize;
                    j += 1;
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
    } else if style_id == "Code" {
        kind = BlockType::Code;
        style = "Code".to_string();
    } else if let Some(name) = READ_STYLE_NAMES.with(|m| m.borrow().get(style_id).cloned()) {
        // Word's style ids drop the spaces of the style's name ("Speaker1" is "Speaker 1").
        style = name;
    }

    // A list item: numbered by a numbering definition, its own or its style's.
    let mut list: Option<(bool, String, i32, i32)> = None;
    if kind == BlockType::Paragraph {
        if let Some((num_id, ilvl)) = paragraph_numbering(ppr, style_id) {
            let level_def = READ_NUMBERING.with(|m| m.borrow().get(&num_id).and_then(|l| l.get(ilvl.clamp(0, 8) as usize).cloned()));
            let def = level_def.unwrap_or(NumLevel { style: "bullet".to_string(), start: 1 });
            let first = READ_LIST_SEEN.with(|seen| {
                let mut seen = seen.borrow_mut();
                seen.retain(|(n, l)| !(*n == num_id && *l > ilvl));
                seen.insert((num_id.clone(), ilvl))
            });
            kind = BlockType::List;
            level = ilvl.clamp(0, 8) + 1;
            if matches!(style_id, "ListParagraph" | "ListBullet" | "ListNumber") || style_id.starts_with("List") {
                style = "Normal".to_string();
            }
            list = Some((def.style != "bullet", def.style, if first { def.start } else { 1 }, ilvl));
        } else {
            READ_LIST_SEEN.with(|seen| seen.borrow_mut().clear());
        }
    } else {
        READ_LIST_SEEN.with(|seen| seen.borrow_mut().clear());
    }

    let mut runs: Vec<Run> = Vec::new();
    // Each run gets the comment and bookmark open where it is.
    let marked = |mut r: Run| {
        apply_read_marks(&mut r);
        r
    };
    for c in &p.children {
        match c.name.as_str() {
            "r" => runs.extend(convert_run(c).map(marked)),
            "hyperlink" | "ins" | "smartTag" => {
                let link = (c.name == "hyperlink").then(|| {
                    c.attr("r:id")
                        .and_then(|id| READ_LINKS.with(|l| l.borrow().get(id).cloned()))
                        .map(|u| if let Some(a) = c.attr("w:anchor") { format!("{u}#{a}") } else { u })
                        .or_else(|| c.attr("w:anchor").map(|a| format!("#{a}")))
                }).flatten().filter(|u| !u.starts_with('#'));
                for inner in &c.children {
                    if inner.name == "r" {
                        runs.extend(convert_run(inner).map(|mut r| {
                            r.link = link.clone();
                            r
                        }).map(marked));
                    } else {
                        read_marker(inner);
                    }
                }
            }
            "oMath" | "oMathPara" => runs.extend(math_run(c).map(marked)),
            _ => {
                read_marker(c);
            }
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
        line_spacing: match spacing.map(|s| (s.attr("w:line"), s.attr("w:lineRule"))) {
            Some((Some(v), None | Some("auto"))) => v.parse().unwrap_or(0),
            _ => 0,
        },
        runs,
        lang,
        is_ordered: list.as_ref().is_some_and(|l| l.0),
        list_style: list.as_ref().map_or_else(|| "bullet".to_string(), |l| l.1.clone()),
        list_start: list.as_ref().map_or(1, |l| l.2),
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
    // A reference to a footnote or endnote: its number, as a note marker.
    if let Some(r) = run_el.child("footnoteReference").map(|r| (r, "fn", 0)).or_else(|| run_el.child("endnoteReference").map(|r| (r, "en", 1))) {
        if let Some(id) = r.0.attr("w:id") {
            let n = READ_NOTE_COUNT.with(|c| {
                let mut v = c.get();
                let slot = if r.2 == 0 { &mut v.0 } else { &mut v.1 };
                *slot += 1;
                let n = *slot;
                c.set(v);
                n
            });
            return Some(Run { text: n.to_string(), superscript: true, note_ref: Some(format!("{}{id}", r.1)), ..Default::default() });
        }
    }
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
    let char_style = rpr
        .and_then(|r| r.child("rStyle"))
        .and_then(|s| s.attr("w:val"))
        .map(|id| READ_STYLE_NAMES.with(|m| m.borrow().get(id).cloned()).unwrap_or_else(|| id.to_string()));
    let highlight = rpr
        .and_then(|r| r.child("shd"))
        .and_then(|s| s.attr("w:fill"))
        .filter(|f| f.len() == 6 && f.chars().all(|c| c.is_ascii_hexdigit()))
        .map(|f| format!("#{}", f.to_ascii_uppercase()))
        .or_else(|| {
            rpr.and_then(|r| r.child("highlight")).and_then(|h| h.attr("w:val")).and_then(|name| {
                Some(match name {
                    "yellow" => "#FFFF00",
                    "green" => "#00FF00",
                    "cyan" => "#00FFFF",
                    "magenta" => "#FF00FF",
                    "blue" => "#0000FF",
                    "red" => "#FF0000",
                    "darkBlue" => "#000080",
                    "darkCyan" => "#008080",
                    "darkGreen" => "#008000",
                    "darkMagenta" => "#800080",
                    "darkRed" => "#800000",
                    "darkYellow" => "#808000",
                    "darkGray" => "#808080",
                    "lightGray" => "#C0C0C0",
                    "black" => "#000000",
                    "white" => "#FFFFFF",
                    _ => return None,
                })
                .map(str::to_string)
            })
        });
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
        highlight,
        lang,
        ..Default::default()
    })
}

fn convert_table(table: &XmlNode) -> Block {
    // The first rows marked as header rows (`<w:tblHeader/>`).
    let table_header_rows = table
        .children_named("tr")
        .take_while(|tr| tr.child("trPr").and_then(|p| p.child("tblHeader")).is_some_and(|h| h.attr("w:val") != Some("0") && h.attr("w:val") != Some("false")))
        .count() as i32;
    let mut rows: Vec<Vec<Vec<Block>>> = Vec::new();
    let mut props: Vec<Vec<CellProps>> = Vec::new();
    // The cell (row, index in row) a merge going down started in, by column.
    let mut open: HashMap<usize, (usize, usize)> = HashMap::new();
    for row_el in table.children_named("tr") {
        let mut row: Vec<Vec<Block>> = Vec::new();
        let mut row_props: Vec<CellProps> = Vec::new();
        let mut col = 0usize;
        for cell_el in row_el.children_named("tc") {
            let pr = cell_el.child("tcPr");
            let span = pr.and_then(|p| p.child("gridSpan")).and_then(|g| g.attr("w:val")).and_then(|v| v.parse::<i32>().ok()).unwrap_or(1).clamp(1, 1000);
            let merge = pr.and_then(|p| p.child("vMerge"));
            let continues = merge.is_some_and(|m| m.attr("w:val").is_none_or(|v| v != "restart"));
            if continues {
                if let Some(&(r, c)) = open.get(&col) {
                    props[r][c].row_span += 1;
                    col += span as usize;
                    continue;
                }
            }
            let valign = match pr.and_then(|p| p.child("vAlign")).and_then(|v| v.attr("w:val")) {
                Some("center") => "middle",
                Some("bottom") => "bottom",
                _ => "",
            };
            let mut cell_blocks: Vec<Block> = cell_el.children_named("p").filter_map(convert_paragraph).collect();
            if cell_blocks.is_empty() {
                cell_blocks.push(Block { block_kind: BlockType::Paragraph, style: "Normal".to_string(), ..Default::default() });
            }
            if merge.is_some() {
                open.insert(col, (rows.len(), row.len()));
            } else {
                open.remove(&col);
            }
            row.push(cell_blocks);
            let shade = pr
                .and_then(|p| p.child("shd"))
                .filter(|s| s.attr("w:val") != Some("nil"))
                .and_then(|s| s.attr("w:fill"))
                .filter(|f| f.len() == 6 && f.chars().all(|c| c.is_ascii_hexdigit()))
                .map(str::to_ascii_uppercase)
                .unwrap_or_default();
            row_props.push(CellProps { col_span: span, row_span: 1, valign: valign.to_string(), shade });
            col += span as usize;
        }
        rows.push(row);
        props.push(row_props);
    }
    let table_cells = props.iter().flatten().any(|p| !p.is_plain()).then_some(props);
    let pr = table.child("tblPr");
    let val = |name: &str| pr.and_then(|p| p.child(name)).and_then(|e| e.attr("w:val")).map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
    let table_first_column_header = pr
        .and_then(|p| p.child("tblLook"))
        .is_some_and(|l| matches!(l.attr("w:firstColumn"), Some("1" | "true")));
    Block {
        block_kind: BlockType::Table,
        table_rows: Some(rows),
        table_header_rows,
        table_cells,
        table_col_widths: {
            let widths: Vec<i32> = table.child("tblGrid").map(|g| g.children_named("gridCol").map(|c| c.attr("w:w").and_then(|v| v.parse::<i32>().ok()).unwrap_or(0).max(0)).collect()).unwrap_or_default();
            // A grid Word wrote for itself has every column's width; a set one is the same, so both are widths.
            (widths.iter().any(|x| *x > 0)).then_some(widths)
        },
        table_align: match pr.and_then(|p| p.child("jc")).and_then(|j| j.attr("w:val")) {
            Some("center") => Some("center".to_string()),
            Some("right" | "end") => Some("right".to_string()),
            _ => None,
        },
        table_no_borders: pr.and_then(|p| p.child("tblBorders")).and_then(|b| b.child("top")).is_some_and(|t| t.attr("w:val") == Some("nil") || t.attr("w:val") == Some("none")),
        table_title: val("tblCaption"),
        table_description: val("tblDescription"),
        table_first_column_header,
        ..Default::default()
    }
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

fn content_types_xml(has_footnotes: bool, has_endnotes: bool, has_comments: bool, has_numbering: bool, extra: &str) -> String {
    let mut overrides = String::from(extra);
    overrides.push_str(r#"<Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>"#);
    overrides.push_str(r#"<Override PartName="/word/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"/>"#);
    overrides.push_str(r#"<Override PartName="/docProps/core.xml" ContentType="application/vnd.openxmlformats-package.core-properties+xml"/>"#);
    if has_numbering {
        overrides.push_str(r#"<Override PartName="/word/numbering.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.numbering+xml"/>"#);
    }
    if has_footnotes {
        overrides.push_str(r#"<Override PartName="/word/footnotes.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.footnotes+xml"/>"#);
    }
    if has_endnotes {
        overrides.push_str(r#"<Override PartName="/word/endnotes.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.endnotes+xml"/>"#);
    }
    if has_comments {
        overrides.push_str(r#"<Override PartName="/word/comments.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.comments+xml"/>"#);
        overrides.push_str(r#"<Override PartName="/word/commentsExtended.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.commentsExtended+xml"/>"#);
    }
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/>{overrides}</Types>"#
    )
}

fn root_rels_xml() -> String {
    r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties" Target="docProps/core.xml"/></Relationships>"#.to_string()
}

fn document_rels_xml(has_footnotes: bool, has_endnotes: bool, has_comments: bool, has_numbering: bool, links: &[String], extra: &str) -> String {
    let mut rels = String::from(extra);
    rels.push_str(r#"<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/>"#);
    let mut next_id = 2;
    if has_numbering {
        rels.push_str(&format!(
            r#"<Relationship Id="rId{next_id}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/numbering" Target="numbering.xml"/>"#
        ));
        next_id += 1;
    }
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
        next_id += 1;
    }
    if has_comments {
        rels.push_str(&format!(
            r#"<Relationship Id="rId{next_id}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/comments" Target="comments.xml"/>"#
        ));
        next_id += 1;
        rels.push_str(&format!(
            r#"<Relationship Id="rId{next_id}" Type="http://schemas.microsoft.com/office/2011/relationships/commentsExtended" Target="commentsExtended.xml"/>"#
        ));
    }
    for (i, url) in links.iter().enumerate() {
        let target = url.replace('&', "&amp;").replace('"', "&quot;").replace('<', "&lt;").replace('>', "&gt;");
        rels.push_str(&format!(
            r#"<Relationship Id="rId{}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink" Target="{target}" TargetMode="External"/>"#,
            100 + i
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

// ---------------------------------------------------------------------------
// Comments and bookmarks (`Run::comment_id` / `Run::bookmark`, and
// `Document::comments`): Word's `word/comments.xml` (with "resolved" in
// `word/commentsExtended.xml`), `<w:commentRangeStart/End>` and
// `<w:commentReference>` around the commented text, and
// `<w:bookmarkStart/End>` around a bookmark's text.
// ---------------------------------------------------------------------------

/// What writing the body needs to place comment and bookmark markers: each
/// one's Word id, and the run (counted through the document in writing
/// order) where it ends.
#[derive(Default)]
struct WriteMarks {
    comment_ids: HashMap<String, i32>,
    bookmarks: HashMap<String, (i32, String)>,
    last_comment: HashMap<String, usize>,
    last_bookmark: HashMap<String, usize>,
    started_comments: std::collections::HashSet<String>,
    started_bookmarks: std::collections::HashSet<String>,
    next_run: usize,
}

thread_local! {
    /// Hyperlink addresses written so far (relationship `rId{100+index}`).
    static WRITE_LINKS: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
    /// Hyperlink relationship id -> address, while reading.
    static READ_LINKS: std::cell::RefCell<HashMap<String, String>> = std::cell::RefCell::new(HashMap::new());
    static WRITE_MARKS: std::cell::RefCell<WriteMarks> = std::cell::RefCell::new(WriteMarks::default());
    static WRITE_LISTS: std::cell::RefCell<WriteLists> = std::cell::RefCell::new(WriteLists::default());
    static WRITE_MEDIA: std::cell::RefCell<WriteMedia> = std::cell::RefCell::new(WriteMedia::default());
    /// Style id -> name (`Speaker1` -> `Speaker 1`), while reading.
    static READ_STYLE_NAMES: std::cell::RefCell<HashMap<String, String>> = std::cell::RefCell::new(HashMap::new());
    /// Footnote and endnote references met so far, for their visible numbers, while reading.
    static READ_NOTE_COUNT: std::cell::Cell<(i32, i32)> = const { std::cell::Cell::new((0, 0)) };
    /// `word/numbering.xml` while reading: numId -> its nine levels.
    static READ_NUMBERING: std::cell::RefCell<HashMap<String, Vec<NumLevel>>> = std::cell::RefCell::new(HashMap::new());
    /// Paragraph styles that carry their own numbering (Word's "List Bullet"): style id -> (numId, ilvl).
    static READ_STYLE_NUM: std::cell::RefCell<HashMap<String, (String, i32)>> = std::cell::RefCell::new(HashMap::new());
    /// (numId, ilvl) pairs whose list has already started, to put a start number on the first item only.
    static READ_LIST_SEEN: std::cell::RefCell<std::collections::HashSet<(String, i32)>> = std::cell::RefCell::new(std::collections::HashSet::new());
    static READ_MARKS: std::cell::RefCell<ReadMarks> = std::cell::RefCell::new(ReadMarks::default());
}

/// Every run of the body, in the order `build_document_xml` writes them.
fn body_runs(doc: &Document) -> Vec<&Run> {
    fn block_runs<'a>(b: &'a Block, out: &mut Vec<&'a Run>) {
        match b.block_kind {
            BlockType::Heading | BlockType::Paragraph | BlockType::Quote | BlockType::Code | BlockType::List => out.extend(&b.runs),
            BlockType::Table => {
                for row in b.table_rows.iter().flatten() {
                    for cell in row {
                        for cb in cell {
                            out.extend(&cb.runs);
                        }
                    }
                }
            }
            _ => {}
        }
    }
    let mut out = Vec::new();
    for page in &doc.pages {
        for b in &page.blocks {
            block_runs(b, &mut out);
        }
    }
    out
}

/// A bookmark name Word accepts: letters, digits and underscores, starting
/// with a letter, at most 40 characters (spaces become underscores, which
/// reading turns back).
fn word_bookmark_name(name: &str, taken: &std::collections::HashSet<String>) -> String {
    let mut s: String = name.chars().map(|c| if c.is_alphanumeric() { c } else { '_' }).collect();
    if !s.chars().next().is_some_and(char::is_alphabetic) {
        s = format!("B_{s}");
    }
    let base: String = s.chars().take(36).collect();
    let mut out = base.clone();
    let mut n = 2;
    while taken.contains(&out.to_lowercase()) {
        out = format!("{base}_{n}");
        n += 1;
    }
    out
}

fn prepare_write_marks(doc: &Document) {
    let mut m = WriteMarks::default();
    for (i, c) in doc.comments.iter().enumerate() {
        m.comment_ids.insert(c.id.clone(), i as i32);
    }
    let mut taken = std::collections::HashSet::new();
    for (i, r) in body_runs(doc).iter().enumerate() {
        if let Some(id) = r.comment_id.as_deref().filter(|id| m.comment_ids.contains_key(*id)) {
            m.last_comment.insert(id.to_string(), i);
        }
        if let Some(name) = r.bookmark.as_deref().filter(|n| !n.is_empty()) {
            if !m.bookmarks.contains_key(name) {
                let word = word_bookmark_name(name, &taken);
                taken.insert(word.to_lowercase());
                let id = m.bookmarks.len() as i32;
                m.bookmarks.insert(name.to_string(), (id, word));
            }
            m.last_bookmark.insert(name.to_string(), i);
        }
    }
    WRITE_MARKS.with(|w| *w.borrow_mut() = m);
}

// ---------------------------------------------------------------------------
// Lists - `word/numbering.xml`
// ---------------------------------------------------------------------------

/// One level of a numbering definition.
#[derive(Clone, Debug, PartialEq)]
struct NumLevel {
    /// The block's `list_style`: "bullet", "arabic", "lcletter", "ucletter", "lcroman" or "ucroman".
    style: String,
    start: i32,
}

/// Each run of consecutive list items gets a numbering definition of its own, so that a
/// numbered list starts at its own number, and a bullet list after a numbered one is a bullet list.
#[derive(Default)]
struct WriteLists {
    defs: Vec<Vec<Option<NumLevel>>>,
    /// A list item -> (numId, ilvl).
    assign: HashMap<*const Block, (i32, i32)>,
}

fn assign_lists(doc: &Document) {
    fn sequence(blocks: &[Block], lists: &mut WriteLists) {
        let mut current: Option<usize> = None;
        for b in blocks {
            if b.block_kind == BlockType::Table {
                current = None;
                for cell in b.table_rows.iter().flatten().flatten() {
                    sequence(cell, lists);
                }
                continue;
            }
            if b.block_kind != BlockType::List {
                current = None;
                continue;
            }
            let lvl = (b.level.clamp(1, 9) - 1) as usize;
            let style = b.effective_list_style().to_string();
            let fits = current.is_some_and(|c| lists.defs[c][lvl].as_ref().is_none_or(|l| l.style == style));
            if !fits {
                lists.defs.push(vec![None; 9]);
                current = Some(lists.defs.len() - 1);
            }
            let c = current.unwrap_or(0);
            if lists.defs[c][lvl].is_none() {
                lists.defs[c][lvl] = Some(NumLevel { style, start: b.list_start.max(0) });
            }
            lists.assign.insert(b as *const Block, (c as i32 + 1, lvl as i32));
        }
    }
    let mut lists = WriteLists::default();
    for page in &doc.pages {
        sequence(&page.blocks, &mut lists);
    }
    WRITE_LISTS.with(|l| *l.borrow_mut() = lists);
}

fn num_fmt_of(style: &str) -> &'static str {
    match style {
        "lcletter" => "lowerLetter",
        "ucletter" => "upperLetter",
        "lcroman" => "lowerRoman",
        "ucroman" => "upperRoman",
        "bullet" => "bullet",
        _ => "decimal",
    }
}

fn list_style_of_num_fmt(fmt: &str) -> &'static str {
    match fmt {
        "bullet" | "none" => "bullet",
        "lowerLetter" => "lcletter",
        "upperLetter" => "ucletter",
        "lowerRoman" => "lcroman",
        "upperRoman" => "ucroman",
        _ => "arabic",
    }
}

fn build_numbering_xml(lists: &WriteLists) -> String {
    const BULLETS: [&str; 3] = ["\u{2022}", "\u{25E6}", "\u{25AA}"];
    let mut x = String::from(r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:numbering xmlns:w=""#);
    x.push_str(W_NS);
    x.push_str(r#"">"#);
    for (i, def) in lists.defs.iter().enumerate() {
        x.push_str(&format!(r#"<w:abstractNum w:abstractNumId="{i}"><w:multiLevelType w:val="hybridMultilevel"/>"#));
        for (k, level) in def.iter().enumerate() {
            let (fmt, start, text) = match level {
                Some(l) if l.style != "bullet" => (num_fmt_of(&l.style), l.start, format!("%{}.", k + 1)),
                _ => ("bullet", 1, BULLETS[k % 3].to_string()),
            };
            let left = 720 * (k + 1);
            x.push_str(&format!(
                r#"<w:lvl w:ilvl="{k}"><w:start w:val="{start}"/><w:numFmt w:val="{fmt}"/><w:lvlText w:val="{text}"/><w:lvlJc w:val="left"/><w:pPr><w:ind w:left="{left}" w:hanging="360"/></w:pPr></w:lvl>"#
            ));
        }
        x.push_str("</w:abstractNum>");
    }
    for i in 0..lists.defs.len() {
        x.push_str(&format!(r#"<w:num w:numId="{}"><w:abstractNumId w:val="{i}"/></w:num>"#, i + 1));
    }
    x.push_str("</w:numbering>");
    x
}

fn read_numbering(root: &XmlNode) -> HashMap<String, Vec<NumLevel>> {
    let levels_of = |abs: &XmlNode| -> Vec<NumLevel> {
        let mut out = vec![NumLevel { style: "bullet".to_string(), start: 1 }; 9];
        for lvl in abs.children_named("lvl") {
            let Some(i) = lvl.attr("w:ilvl").and_then(|v| v.parse::<usize>().ok()).filter(|i| *i < 9) else { continue };
            let fmt = lvl.child("numFmt").and_then(|n| n.attr("w:val")).unwrap_or("decimal");
            let start = lvl.child("start").and_then(|n| n.attr("w:val")).and_then(|v| v.parse().ok()).unwrap_or(1);
            out[i] = NumLevel { style: list_style_of_num_fmt(fmt).to_string(), start };
        }
        out
    };
    let mut abstracts: HashMap<&str, &XmlNode> = HashMap::new();
    for a in root.children_named("abstractNum") {
        if let Some(id) = a.attr("w:abstractNumId") {
            abstracts.insert(id, a);
        }
    }
    let mut out = HashMap::new();
    for num in root.children_named("num") {
        let (Some(id), Some(abs)) = (num.attr("w:numId"), num.child("abstractNumId").and_then(|a| a.attr("w:val"))) else { continue };
        let Some(abs) = abstracts.get(abs) else { continue };
        let mut levels = levels_of(abs);
        for o in num.children_named("lvlOverride") {
            let Some(i) = o.attr("w:ilvl").and_then(|v| v.parse::<usize>().ok()).filter(|i| *i < 9) else { continue };
            if let Some(st) = o.child("startOverride").and_then(|s| s.attr("w:val")).and_then(|v| v.parse().ok()) {
                levels[i].start = st;
            }
        }
        out.insert(id.to_string(), levels);
    }
    out
}

/// (numId, ilvl) of a paragraph: its own, else its style's. `None` for no list (numId 0 is "no list").
fn paragraph_numbering(ppr: Option<&XmlNode>, style_id: &str) -> Option<(String, i32)> {
    if let Some(np) = ppr.and_then(|p| p.child("numPr")) {
        let id = np.child("numId").and_then(|n| n.attr("w:val"))?;
        if id == "0" {
            return None;
        }
        let ilvl = np.child("ilvl").and_then(|n| n.attr("w:val")).and_then(|v| v.parse().ok()).unwrap_or(0);
        return Some((id.to_string(), ilvl));
    }
    READ_STYLE_NUM.with(|m| m.borrow().get(style_id).cloned()).filter(|(id, _)| id != "0")
}

fn comment_reference<W: std::io::Write>(w: &mut Writer<W>, id: i32) -> std::io::Result<()> {
    let id = id.to_string();
    w.create_element("w:commentRangeEnd").with_attribute(("w:id", id.as_str())).write_empty()?;
    w.create_element("w:r").write_inner_content(|w| {
        w.create_element("w:rPr").write_inner_content(|w| {
            w.create_element("w:rStyle").with_attribute(("w:val", "CommentReference")).write_empty()?;
            Ok(())
        })?;
        w.create_element("w:commentReference").with_attribute(("w:id", id.as_str())).write_empty()?;
        Ok(())
    })?;
    Ok(())
}

/// Before a run: the starts of the bookmark and comment it begins.
fn write_marks_before<W: std::io::Write>(w: &mut Writer<W>, run: &Run) -> std::io::Result<usize> {
    WRITE_MARKS.with(|m| {
        let mut m = m.borrow_mut();
        let index = m.next_run;
        m.next_run += 1;
        if let Some(name) = run.bookmark.as_deref() {
            if let Some((id, word)) = m.bookmarks.get(name).cloned() {
                if m.started_bookmarks.insert(name.to_string()) {
                    w.create_element("w:bookmarkStart")
                        .with_attributes([("w:id", id.to_string().as_str()), ("w:name", word.as_str())])
                        .write_empty()?;
                }
            }
        }
        if let Some(cid) = run.comment_id.as_deref() {
            if let Some(&id) = m.comment_ids.get(cid) {
                if m.started_comments.insert(cid.to_string()) {
                    w.create_element("w:commentRangeStart").with_attribute(("w:id", id.to_string().as_str())).write_empty()?;
                }
            }
        }
        Ok(index)
    })
}

/// After a run: the ends of the comment and bookmark it is the last of.
fn write_marks_after<W: std::io::Write>(w: &mut Writer<W>, run: &Run, index: usize) -> std::io::Result<()> {
    WRITE_MARKS.with(|m| {
        let m = m.borrow();
        if let Some(cid) = run.comment_id.as_deref() {
            if let (Some(&id), Some(&last)) = (m.comment_ids.get(cid), m.last_comment.get(cid)) {
                if last == index {
                    comment_reference(w, id)?;
                }
            }
        }
        if let Some(name) = run.bookmark.as_deref() {
            if let (Some((id, _)), Some(&last)) = (m.bookmarks.get(name), m.last_bookmark.get(name)) {
                if last == index {
                    w.create_element("w:bookmarkEnd").with_attribute(("w:id", id.to_string().as_str())).write_empty()?;
                }
            }
        }
        Ok(())
    })
}

/// Comments whose text has gone still go in, on an empty last paragraph.
fn write_orphan_comments<W: std::io::Write>(w: &mut Writer<W>, doc: &Document) -> std::io::Result<()> {
    let orphans: Vec<i32> = WRITE_MARKS.with(|m| {
        let m = m.borrow();
        doc.comments.iter().filter(|c| !m.last_comment.contains_key(&c.id)).filter_map(|c| m.comment_ids.get(&c.id).copied()).collect()
    });
    if orphans.is_empty() {
        return Ok(());
    }
    w.create_element("w:p").write_inner_content(|w| {
        for id in orphans {
            w.create_element("w:commentRangeStart").with_attribute(("w:id", id.to_string().as_str())).write_empty()?;
            comment_reference(w, id)?;
        }
        Ok(())
    })?;
    Ok(())
}

const W14_NS: &str = "http://schemas.microsoft.com/office/word/2010/wordml";
const W15_NS: &str = "http://schemas.microsoft.com/office/word/2012/wordml";
const MC_NS: &str = "http://schemas.openxmlformats.org/markup-compatibility/2006";

/// The paragraph id of comment `index`'s (last) paragraph, which
/// `commentsExtended.xml` uses to say it is resolved.
fn comment_para_id(index: usize) -> String {
    format!("{:08X}", 0x1000_0000 + index)
}

fn build_comments_xml(comments: &[DocComment]) -> std::io::Result<Vec<u8>> {
    let mut writer = Writer::new(Cursor::new(Vec::new()));
    writer.write_event(Event::Decl(BytesDecl::new("1.0", Some("UTF-8"), Some("yes"))))?;
    writer
        .create_element("w:comments")
        .with_attributes([("xmlns:w", W_NS), ("xmlns:w14", W14_NS), ("xmlns:mc", MC_NS), ("mc:Ignorable", "w14")])
        .write_inner_content(|w| {
            for (i, c) in comments.iter().enumerate() {
                let id = i.to_string();
                let initials: String = c.author.split_whitespace().filter_map(|p| p.chars().next()).collect();
                let mut el = w.create_element("w:comment").with_attributes([
                    ("w:id", id.as_str()),
                    ("w:author", if c.author.is_empty() { "Unknown" } else { c.author.as_str() }),
                    ("w:initials", initials.as_str()),
                ]);
                if !c.date.is_empty() {
                    el = el.with_attribute(("w:date", c.date.as_str()));
                }
                el.write_inner_content(|w| {
                    let lines: Vec<&str> = c.text.split('\n').collect();
                    for (k, line) in lines.iter().enumerate() {
                        let para_id = comment_para_id(i);
                        let mut p = w.create_element("w:p");
                        if k + 1 == lines.len() {
                            p = p.with_attribute(("w14:paraId", para_id.as_str()));
                        }
                        p.write_inner_content(|w| {
                            w.create_element("w:pPr").write_inner_content(|w| {
                                w.create_element("w:pStyle").with_attribute(("w:val", "CommentText")).write_empty()?;
                                Ok(())
                            })?;
                            if k == 0 {
                                w.create_element("w:r").write_inner_content(|w| {
                                    w.create_element("w:rPr").write_inner_content(|w| {
                                        w.create_element("w:rStyle").with_attribute(("w:val", "CommentReference")).write_empty()?;
                                        Ok(())
                                    })?;
                                    w.create_element("w:annotationRef").write_empty()?;
                                    Ok(())
                                })?;
                            }
                            w.create_element("w:r").write_inner_content(|w| {
                                w.create_element("w:t")
                                    .with_attribute(("xml:space", "preserve"))
                                    .write_text_content(BytesText::new(line.trim_end_matches('\r')))?;
                                Ok(())
                            })?;
                            Ok(())
                        })?;
                    }
                    Ok(())
                })?;
            }
            Ok(())
        })?;
    Ok(writer.into_inner().into_inner())
}

fn build_comments_extended_xml(comments: &[DocComment]) -> std::io::Result<Vec<u8>> {
    let mut writer = Writer::new(Cursor::new(Vec::new()));
    writer.write_event(Event::Decl(BytesDecl::new("1.0", Some("UTF-8"), Some("yes"))))?;
    writer
        .create_element("w15:commentsEx")
        .with_attributes([("xmlns:w15", W15_NS), ("xmlns:mc", MC_NS), ("mc:Ignorable", "w15")])
        .write_inner_content(|w| {
            for (i, c) in comments.iter().enumerate() {
                let para_id = comment_para_id(i);
                w.create_element("w15:commentEx")
                    .with_attributes([("w15:paraId", para_id.as_str()), ("w15:done", if c.resolved { "1" } else { "0" })])
                    .write_empty()?;
            }
            Ok(())
        })?;
    Ok(writer.into_inner().into_inner())
}

/// What reading the body needs: the comments from `comments.xml` (by Word
/// id), and the comments and bookmarks open where reading has got to.
#[derive(Default)]
struct ReadMarks {
    known_comments: std::collections::HashSet<String>,
    open_comments: Vec<String>,
    /// Word bookmark id -> our name.
    open_bookmarks: Vec<(String, String)>,
    /// Bookmarks that haven't been put on any text yet (a bookmark at a
    /// point, with nothing between its start and end, goes on the next run).
    pending_bookmarks: Vec<String>,
}

/// Our name for a Word bookmark (None for Word's own hidden ones, such as
/// `_GoBack` and `_Toc...`).
fn bookmark_name_from_word(name: &str) -> Option<String> {
    if name.is_empty() || name.starts_with('_') {
        return None;
    }
    Some(name.replace('_', " ").trim().to_string()).filter(|n| !n.is_empty())
}

/// A comment or bookmark marker in the body; true if `node` was one.
fn read_marker(node: &XmlNode) -> bool {
    let id = node.attr("w:id").unwrap_or("").to_string();
    READ_MARKS.with(|m| {
        let mut m = m.borrow_mut();
        match node.name.as_str() {
            "commentRangeStart" => {
                if m.known_comments.contains(&id) {
                    m.open_comments.push(id);
                }
            }
            "commentRangeEnd" => m.open_comments.retain(|c| *c != id),
            "bookmarkStart" => {
                if let Some(name) = node.attr("w:name").and_then(bookmark_name_from_word) {
                    m.pending_bookmarks.push(name.clone());
                    m.open_bookmarks.push((id, name));
                }
            }
            "bookmarkEnd" => m.open_bookmarks.retain(|(b, _)| *b != id),
            _ => return false,
        }
        true
    })
}

/// Puts the open comment and bookmark (or a waiting one) on `run`.
fn apply_read_marks(run: &mut Run) {
    READ_MARKS.with(|m| {
        let mut m = m.borrow_mut();
        if let Some(id) = m.open_comments.last() {
            run.comment_id = Some(format!("w{id}"));
        }
        let name = if m.pending_bookmarks.is_empty() {
            m.open_bookmarks.last().map(|(_, n)| n.clone())
        } else {
            Some(m.pending_bookmarks.remove(0))
        };
        if let Some(name) = name {
            m.pending_bookmarks.retain(|n| *n != name);
            run.bookmark = Some(name);
        }
    });
}

/// `word/comments.xml` (and `commentsExtended.xml` for which are resolved)
/// as the document's comments, ids "w<Word id>".
fn read_comments(comments_xml: Option<&[u8]>, extended_xml: Option<&[u8]>) -> Vec<DocComment> {
    let Some(root) = comments_xml.and_then(|b| crate::xmltree::parse(b).ok()) else { return Vec::new() };
    let done: std::collections::HashSet<String> = extended_xml
        .and_then(|b| crate::xmltree::parse(b).ok())
        .map(|r| {
            r.children_named("commentEx")
                .filter(|e| matches!(e.attr("w15:done"), Some("1") | Some("true")))
                .filter_map(|e| e.attr("w15:paraId").map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    fn texts(n: &XmlNode, out: &mut String) {
        match n.name.as_str() {
            "t" => out.push_str(&n.text),
            "tab" => out.push('\t'),
            _ => n.children.iter().for_each(|c| texts(c, out)),
        }
    }
    root.children_named("comment")
        .map(|c| {
            let paragraphs: Vec<&XmlNode> = c.children_named("p").collect();
            let text = paragraphs
                .iter()
                .map(|p| {
                    let mut s = String::new();
                    texts(p, &mut s);
                    s
                })
                .collect::<Vec<_>>()
                .join("\n");
            let resolved = paragraphs.last().and_then(|p| p.attr("w14:paraId")).is_some_and(|id| done.contains(id));
            DocComment {
                id: format!("w{}", c.attr("w:id").unwrap_or("")),
                author: c.attr("w:author").unwrap_or("").to_string(),
                date: c.attr("w:date").unwrap_or("").trim_end_matches('Z').to_string(),
                text: text.trim().to_string(),
                resolved,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Note, Page};

    /// A document with comments (one over two paragraphs, one resolved, one
    /// whose text has gone) and bookmarks, for the round trips.
    pub(crate) fn marked_document() -> Document {
        let run = |t: &str, c: Option<&str>, b: Option<&str>| Run {
            text: t.into(),
            comment_id: c.map(str::to_string),
            bookmark: b.map(str::to_string),
            ..Default::default()
        };
        let para = |runs: Vec<Run>| Block { block_kind: BlockType::Paragraph, style: "Normal".into(), alignment: "left".into(), runs, ..Default::default() };
        let mut page = Page::default();
        page.blocks.push(para(vec![run("Start ", None, Some("Chapter notes")), run("noted", Some("c1"), None), run(" & plain.", None, None)]));
        page.blocks.push(para(vec![run("Two ", Some("c2"), None)]));
        page.blocks.push(para(vec![run("paragraphs", Some("c2"), Some("Second")), run(" end.", None, None)]));
        let comment = |id: &str, text: &str, resolved: bool| DocComment {
            id: id.into(), author: "Sam Lee".into(), date: "2026-10-10T09:00:00".into(), text: text.into(), resolved,
        };
        Document {
            pages: vec![page],
            comments: vec![comment("c1", "Check <this> & that", false), comment("c2", "Over two\nlines", true), comment("c3", "Text gone", false)],
            ..Default::default()
        }
    }

    #[test]
    fn comments_and_bookmarks_round_trip_through_docx() {
        let doc = marked_document();
        let bytes = write_docx(&doc).unwrap();
        let mut zip = zip::ZipArchive::new(Cursor::new(&bytes)).unwrap();
        let mut xml = String::new();
        zip.by_name("word/document.xml").unwrap().read_to_string(&mut xml).unwrap();
        assert_eq!(xml.matches("<w:commentReference").count(), 3, "{xml}");
        assert!(xml.contains(r#"w:name="Chapter_notes""#), "{xml}");
        assert!(zip.by_name("word/commentsExtended.xml").is_ok());

        let back = read_docx(&bytes, "t").unwrap();
        assert_eq!(back.comments.len(), 3);
        let by_text = |t: &str| back.comments.iter().find(|c| c.text == t).unwrap_or_else(|| panic!("{t}: {:?}", back.comments));
        let c1 = by_text("Check <this> & that");
        assert_eq!((c1.author.as_str(), c1.date.as_str(), c1.resolved), ("Sam Lee", "2026-10-10T09:00:00", false));
        let c2 = by_text("Over two\nlines");
        assert!(c2.resolved);
        let runs: Vec<&Run> = back.pages.iter().flat_map(|p| &p.blocks).flat_map(|b| &b.runs).collect();
        let on = |t: &str| runs.iter().find(|r| r.text.contains(t)).unwrap_or_else(|| panic!("{t}"));
        assert_eq!(on("noted").comment_id.as_ref(), Some(&c1.id));
        assert_eq!(on("Two").comment_id.as_ref(), Some(&c2.id));
        assert_eq!(on("paragraphs").comment_id.as_ref(), Some(&c2.id));
        assert!(on("plain").comment_id.is_none() && on("end.").comment_id.is_none());
        assert_eq!(on("Start").bookmark.as_deref(), Some("Chapter notes"));
        assert_eq!(on("paragraphs").bookmark.as_deref(), Some("Second"));
        assert!(on("noted").bookmark.is_none());
    }

    /// The comments and bookmarks of a document read back from another
    /// format, checked against `marked_document`'s.
    fn check_marks(back: &Document, format: &str) {
        assert_eq!(back.comments.len(), 3, "{format}: {:?}", back.comments);
        let by_text = |t: &str| back.comments.iter().find(|c| c.text == t).unwrap_or_else(|| panic!("{format} {t}: {:?}", back.comments));
        let c1 = by_text("Check <this> & that");
        assert_eq!((c1.author.as_str(), c1.date.as_str(), c1.resolved), ("Sam Lee", "2026-10-10T09:00:00", false), "{format}");
        let c2 = by_text("Over two\nlines");
        assert!(c2.resolved, "{format}");
        let runs: Vec<&Run> = back.pages.iter().flat_map(|p| &p.blocks).flat_map(|b| &b.runs).collect();
        let on = |t: &str| runs.iter().find(|r| r.text.contains(t)).unwrap_or_else(|| panic!("{format}: {t} in {runs:?}"));
        assert_eq!(on("noted").comment_id.as_ref(), Some(&c1.id), "{format}");
        assert_eq!(on("paragraphs").comment_id.as_ref(), Some(&c2.id), "{format}");
        assert!(on("plain").comment_id.is_none(), "{format}");
        assert_eq!(on("Start").bookmark.as_deref(), Some("Chapter notes"), "{format}");
        assert_eq!(on("paragraphs").bookmark.as_deref(), Some("Second"), "{format}");
        assert!(!runs.iter().any(|r| r.text.contains("[1]") || r.text.contains("Back to the text")), "{format}: links became text");
    }

    #[test]
    fn comments_and_bookmarks_round_trip_through_html_and_epub() {
        let doc = marked_document();
        let html = crate::html::export_html(&doc);
        assert!(html.contains(r##"<a class="comment-ref" href="#comment-1""##), "{html}");
        assert!(html.contains(r#"id="bookmark-Chapter-notes""#), "{html}");
        assert!(html.contains(r#"<section class="comments""#), "{html}");
        check_marks(&crate::html::import_html(&html, "t"), "html");

        let epub = crate::epub::write_epub(&doc).unwrap();
        let mut zip = zip::ZipArchive::new(Cursor::new(&epub)).unwrap();
        let mut chapter = String::new();
        zip.by_name("OEBPS/chapter1.xhtml").unwrap().read_to_string(&mut chapter).unwrap();
        assert!(chapter.contains(r#"href="comments.xhtml#comment-1""#), "{chapter}");
        let mut list = String::new();
        zip.by_name("OEBPS/comments.xhtml").unwrap().read_to_string(&mut list).unwrap();
        assert!(list.contains(r#"href="chapter1.xhtml#comment-ref-1""#), "{list}");
        crate::xmltree::parse(chapter.as_bytes()).expect("chapter is well-formed XHTML");
        crate::xmltree::parse(list.as_bytes()).expect("comments page is well-formed XHTML");
        let back = crate::epub::read_epub(&epub, "t").unwrap();
        check_marks(&back, "epub");
        assert!(!back.pages.iter().flat_map(|p| &p.blocks).any(|b| b.runs.iter().any(|r| r.text == "Comments")), "the list isn't a page");
    }

    #[test]
    fn comments_and_bookmarks_in_rtf_and_markdown() {
        let doc = marked_document();
        let rtf = crate::rtf::export_rtf(&doc);
        assert!(rtf.contains(r"{\*\bkmkstart Chapter_notes}{") && rtf.contains(r"{\*\bkmkend Chapter_notes}"), "{rtf}");
        assert!(rtf.contains(r"{\*\atrfstart 1}{noted}{\*\atrfend 1}") || rtf.contains(r"{\*\atrfstart 1}{ noted}"), "{rtf}");
        assert!(rtf.contains(r"{\*\atnauthor Sam Lee}") && rtf.contains(r"\atndate "), "{rtf}");
        assert!(rtf.contains(r"{\*\atrfstart 3}{\*\atrfend 3}"), "the comment whose text has gone: {rtf}");
        assert!(!rtf.contains("{ Start"), "no stray space before plain text: {rtf}");

        let md = crate::markdown::export_markdown(&doc);
        // The commented text is marked and the comments are in HTML comments, which are not shown.
        assert!(md.contains(r#"<span data-comment="c1">noted</span>"#) && md.contains("<!-- scanmaster:comment {"), "{md}");
        assert!(!md.contains("[^comment"), "{md}");
        assert!(md.contains(r#"<span id="bookmark-Chapter-notes" data-bookmark="Chapter notes">Start </span>"#), "{md}");
        let back = crate::markdown::import_markdown(&md, "t");
        let runs: Vec<&Run> = back.pages.iter().flat_map(|p| &p.blocks).flat_map(|b| &b.runs).collect();
        assert!(runs.iter().any(|r| r.text.contains("Start") && r.bookmark.as_deref() == Some("Chapter notes")), "{runs:?}");
        let comments = |d: &Document| {
            let mut c: Vec<(String, String, String, bool)> = d.comments.iter().map(|c| (c.id.clone(), c.author.clone(), c.text.clone(), c.resolved)).collect();
            c.sort();
            c
        };
        assert_eq!(comments(&back), comments(&doc));
        assert!(runs.iter().any(|r| r.text == "noted" && r.comment_id.as_deref() == Some("c1")), "{runs:?}");
    }

    /// Writes `marked_document` to SCANMASTER_MARKS_SAMPLE (.docx), for
    /// checking in Word.
    #[test]
    #[ignore]
    fn write_marked_sample() {
        let Ok(path) = std::env::var("SCANMASTER_MARKS_SAMPLE") else { return };
        let doc = marked_document();
        std::fs::write(&path, write_docx(&doc).unwrap()).unwrap();
        let base = path.trim_end_matches(".docx");
        std::fs::write(format!("{base}.epub"), crate::epub::write_epub(&doc).unwrap()).unwrap();
        std::fs::write(format!("{base}.html"), crate::html::export_html(&doc)).unwrap();
        std::fs::write(format!("{base}.rtf"), crate::rtf::export_rtf(&doc)).unwrap();
        std::fs::write(format!("{base}.md"), crate::markdown::export_markdown(&doc)).unwrap();
        if let Ok((pdf, _)) = crate::tagged_pdf::export_tagged_pdf(&doc) {
            std::fs::write(format!("{base}.pdf"), pdf).unwrap();
        }
    }

    #[test]
    fn merged_cells_and_vertical_alignment_survive_the_formats_that_keep_them() {
        let cell = |t: &str| vec![Block { runs: vec![Run { text: t.into(), ..Default::default() }], ..Default::default() }];
        // Row 0: "Wide" over two columns. Row 1: "Tall" down two rows, "B", "C". Row 2: (covered), "D", "E".
        let table = Block {
            block_kind: BlockType::Table,
            table_rows: Some(vec![vec![cell("Wide")], vec![cell("Tall"), cell("B"), cell("C")], vec![cell("D"), cell("E")]]),
            table_cells: Some(vec![
                vec![CellProps { col_span: 3, ..Default::default() }],
                vec![CellProps { row_span: 2, valign: "middle".into(), ..Default::default() }, CellProps::default(), CellProps::default()],
                vec![CellProps::default(), CellProps { valign: "bottom".into(), ..Default::default() }],
            ]),
            ..Default::default()
        };
        let mut page = Page::default();
        page.blocks.push(table.clone());
        let doc = Document { pages: vec![page], ..Default::default() };
        let cells = |d: &Document| d.pages.iter().flat_map(|p| &p.blocks).find(|b| b.block_kind == BlockType::Table).map(|b| (b.table_rows.clone().unwrap().iter().map(|r| r.len()).collect::<Vec<_>>(), b.table_cells.clone()));
        let want = cells(&doc);

        assert_eq!(cells(&crate::smdx::read_smdx(&crate::smdx::write_smdx(&doc).unwrap()).unwrap()), want, "smdx");
        assert_eq!(cells(&read_docx(&write_docx(&doc).unwrap(), "t").unwrap()), want, "docx");
        let html = crate::html::export_html(&doc);
        assert!(html.contains(r#"colspan="3""#) && html.contains(r#"rowspan="2""#) && html.contains(r#"valign="middle""#), "{html}");
        assert_eq!(cells(&crate::html::import_html(&html, "t")), want, "html");
        // A plain table carries no extras at all.
        let plain = crate::html::import_html("<table><tr><td>A</td></tr></table>", "t");
        assert!(plain.pages[0].blocks[0].table_cells.is_none());
        // An empty row that a rowspan runs down into is kept.
        let kept = crate::html::import_html("<table><tr><td rowspan=\"2\">A</td></tr><tr></tr></table>", "t");
        assert_eq!(kept.pages[0].blocks[0].table_rows.as_ref().unwrap().len(), 2);
        let dropped = crate::html::import_html("<table><tr><td>A</td></tr><tr></tr></table>", "t");
        assert_eq!(dropped.pages[0].blocks[0].table_rows.as_ref().unwrap().len(), 1);
    }

    #[test]
    fn table_header_rows_survive_every_format() {
        let cell = |t: &str| vec![Block { runs: vec![Run { text: t.into(), ..Default::default() }], ..Default::default() }];
        let table = Block {
            block_kind: BlockType::Table,
            table_rows: Some(vec![vec![cell("Name"), cell("Age")], vec![cell("Ann"), cell("31")]]),
            table_header_rows: 1,
            ..Default::default()
        };
        let mut page = Page::default();
        page.blocks.push(table);
        let doc = Document { pages: vec![page], ..Default::default() };
        let headers = |d: &Document| d.pages.iter().flat_map(|p| &p.blocks).find(|b| b.block_kind == BlockType::Table).map(|b| b.table_header_rows);

        assert_eq!(headers(&crate::smdx::read_smdx(&crate::smdx::write_smdx(&doc).unwrap()).unwrap()), Some(1), "smdx");
        let bytes = write_docx(&doc).unwrap();
        assert_eq!(headers(&read_docx(&bytes, "t").unwrap()), Some(1), "docx");
        let html = crate::html::export_html(&doc);
        assert!(html.contains(r#"<thead>"#) && html.contains(r#"<th scope="col">"#), "{html}");
        assert_eq!(headers(&crate::html::import_html(&html, "t")), Some(1), "html");
        assert_eq!(headers(&crate::epub::read_epub(&crate::epub::write_epub(&doc).unwrap(), "t").unwrap()), Some(1), "epub");
        assert!(crate::rtf::export_rtf(&doc).contains(r"\trowd\trhdr"), "rtf");
        // A first row of <th> cells (no <thead>) is a header row too.
        let plain = crate::html::import_html("<table><tr><th>A</th><th>B</th></tr><tr><td>1</td><td>2</td></tr></table>", "t");
        assert_eq!(headers(&plain), Some(1));
        let none = crate::html::import_html("<table><tr><td>A</td></tr><tr><td>1</td></tr></table>", "t");
        assert_eq!(headers(&none), Some(0));
    }

    /// Title, description and "first column is a header" are kept by every
    /// format that has a place for them, and the merged cells are written by the
    /// ones that can show them.
    #[test]
    fn table_title_description_and_first_column_survive_the_formats() {
        let cell = |t: &str| vec![Block { runs: vec![Run { text: t.into(), ..Default::default() }], ..Default::default() }];
        let table = Block {
            block_kind: BlockType::Table,
            table_rows: Some(vec![vec![cell("Month"), cell("Sales")], vec![cell("Jan"), cell("5")], vec![cell("Feb"), cell("7")]]),
            table_header_rows: 1,
            table_title: Some("Sales & costs".into()),
            table_description: Some("Monthly \"sales\" in boxes".into()),
            table_first_column_header: true,
            ..Default::default()
        };
        let mut page = Page::default();
        page.blocks.push(table);
        let doc = Document { pages: vec![page], ..Default::default() };
        let props = |d: &Document| {
            d.pages.iter().flat_map(|p| &p.blocks).find(|b| b.block_kind == BlockType::Table).map(|b| (b.table_title.clone(), b.table_description.clone(), b.table_first_column_header))
        };
        let want = Some((Some("Sales & costs".to_string()), Some("Monthly \"sales\" in boxes".to_string()), true));
        assert_eq!(props(&crate::smdx::read_smdx(&crate::smdx::write_smdx(&doc).unwrap()).unwrap()), want, "smdx");
        assert_eq!(props(&read_docx(&write_docx(&doc).unwrap(), "t").unwrap()), want, "docx");
        let html = crate::html::export_html(&doc);
        assert!(html.contains("<caption>Sales &amp; costs</caption>") && html.contains("<th scope=\"row\">"), "{html}");
        assert_eq!(props(&crate::html::import_html(&html, "t")), want, "html");
        assert_eq!(props(&crate::epub::read_epub(&crate::epub::write_epub(&doc).unwrap(), "t").unwrap()), want, "epub");
        // A table with none of them says none.
        let plain = crate::html::import_html("<table><tr><td>A</td><td>B</td></tr><tr><td>1</td><td>2</td></tr></table>", "t");
        assert_eq!(props(&plain), Some((None, None, false)));
        // A table with a row of row headers but no header row.
        let rows = crate::html::import_html("<table><tr><th>Jan</th><td>5</td></tr><tr><th>Feb</th><td>7</td></tr></table>", "t");
        assert_eq!(props(&rows), Some((None, None, true)));
    }

    #[test]
    fn column_widths_alignment_borders_and_shading_survive_the_formats() {
        let cell = |t: &str| vec![Block { runs: vec![Run { text: t.into(), ..Default::default() }], ..Default::default() }];
        let table = Block {
            block_kind: BlockType::Table,
            table_rows: Some(vec![vec![cell("A"), cell("B")], vec![cell("1"), cell("2")]]),
            table_cells: Some(vec![
                vec![CellProps::default(), CellProps { shade: "FFFF00".into(), ..Default::default() }],
                vec![CellProps::default(), CellProps::default()],
            ]),
            table_col_widths: Some(vec![2880, 0]),
            table_align: Some("center".into()),
            table_no_borders: true,
            ..Default::default()
        };
        let mut page = Page::default();
        page.blocks.push(table);
        let doc = Document { pages: vec![page], ..Default::default() };
        let look = |d: &Document| {
            d.pages.iter().flat_map(|p| &p.blocks).find(|b| b.block_kind == BlockType::Table).map(|b| (b.table_col_widths.clone(), b.table_align.clone(), b.table_no_borders, b.cell_props(0, 1).shade))
        };
        let want = Some((Some(vec![2880, 0]), Some("center".to_string()), true, "FFFF00".to_string()));
        assert_eq!(look(&crate::smdx::read_smdx(&crate::smdx::write_smdx(&doc).unwrap()).unwrap()), want, "smdx");
        assert_eq!(look(&read_docx(&write_docx(&doc).unwrap(), "t").unwrap()), want, "docx");
        let html = crate::html::export_html(&doc);
        assert!(html.contains("<col style=\"width:144pt\"/>") && html.contains("border=\"0\"") && html.contains("margin-left:auto;margin-right:auto") && html.contains("background-color:#FFFF00"), "{html}");
        assert_eq!(look(&crate::html::import_html(&html, "t")), want, "html");
        assert_eq!(look(&crate::epub::read_epub(&crate::epub::write_epub(&doc).unwrap(), "t").unwrap()).map(|l| (l.0, l.1, l.3)), want.clone().map(|l| (l.0, l.1, l.3)), "epub");
        let rtf = crate::rtf::export_rtf(&doc);
        assert!(rtf.contains(r"\trqc") && rtf.contains(r"\cellx2880\cellx4680"), "{rtf}");
        // A plain table says none of it.
        let plain = crate::html::import_html("<table border=\"1\"><tr><td>A</td></tr></table>", "t");
        assert_eq!(look(&plain), Some((None, None, false, String::new())));
        // Widths in other units, and the old `bgcolor` / `align` attributes.
        let old = crate::html::import_html("<table align=\"right\" border=\"0\"><col width=\"96\"/><col style=\"width:1in\"/><tr><td>A</td><td bgcolor=\"#0f0\">B</td></tr></table>", "t");
        assert_eq!(look(&old), Some((Some(vec![1440, 1440]), Some("right".to_string()), true, "00FF00".to_string())));
    }

    #[test]
    fn merged_cells_reach_rtf_markdown_and_daisy() {
        let cell = |t: &str| vec![Block { runs: vec![Run { text: t.into(), ..Default::default() }], ..Default::default() }];
        // Row 0: "Wide" over three columns. Row 1: "Tall" down two rows, "B", "C". Row 2: (covered), "D", "E".
        let table = Block {
            block_kind: BlockType::Table,
            table_rows: Some(vec![vec![cell("Wide")], vec![cell("Tall"), cell("B"), cell("C")], vec![cell("D"), cell("E")]]),
            table_cells: Some(vec![
                vec![CellProps { col_span: 3, ..Default::default() }],
                vec![CellProps { row_span: 2, valign: "middle".into(), ..Default::default() }, CellProps::default(), CellProps::default()],
                vec![CellProps::default(), CellProps::default()],
            ]),
            // Without borders, so that the cell definitions are the merges and widths alone.
            table_no_borders: true,
            ..Default::default()
        };
        let mut page = Page::default();
        page.blocks.push(table);
        let doc = Document { pages: vec![page], ..Default::default() };
        let rtf = crate::rtf::export_rtf(&doc);
        assert!(rtf.contains(r"\clmgf\cellx1800\clmrg\cellx3600\clmrg\cellx5400"), "{rtf}");
        assert!(rtf.contains(r"\clvmgf\clvertalc\cellx1800") && rtf.contains(r"\clvmrg\cellx1800"), "{rtf}");
        // The row that was covered has a cell for the column "Tall" runs down.
        assert_eq!(rtf.matches(r"\cell").count() - rtf.matches(r"\cellx").count(), 3 + 3 + 3, "{rtf}");
        let md = crate::markdown::export_markdown(&doc);
        assert!(md.contains("| Wide |  |  |") && md.contains("| Tall | B | C |") && md.contains("|  | D | E |"), "{md}");
        let daisy_xml: String = crate::daisy::export_fileset(&doc, "book", "id").unwrap().into_iter().map(|(_, bytes)| String::from_utf8_lossy(&bytes).into_owned()).collect();
        assert!(daisy_xml.contains("colspan=\"3\"") && daisy_xml.contains("rowspan=\"2\""), "{daisy_xml}");
    }

    /// Converts SCANMASTER_HTML_TO_SMDX (an .html file) to .smdx beside it,
    /// for live tests.
    #[test]
    #[ignore]
    fn html_to_smdx_sample() {
        let Ok(path) = std::env::var("SCANMASTER_HTML_TO_SMDX") else { return };
        let doc = crate::html::import_html(&std::fs::read_to_string(&path).unwrap(), "Tables");
        std::fs::write(path.replace(".html", ".smdx"), crate::smdx::write_smdx(&doc).unwrap()).unwrap();
    }

    /// Reads SCANMASTER_MARKS_READ (.docx, e.g. saved by Word) and prints
    /// its comments and marked runs.
    #[test]
    #[ignore]
    fn read_marked_sample() {
        let Ok(path) = std::env::var("SCANMASTER_MARKS_READ") else { return };
        let doc = read_docx(&std::fs::read(path).unwrap(), "t").unwrap();
        for c in &doc.comments {
            println!("comment {} by {} ({}) resolved={}: {:?}", c.id, c.author, c.date, c.resolved, c.text);
        }
        for r in doc.pages.iter().flat_map(|p| &p.blocks).flat_map(|b| &b.runs) {
            if r.comment_id.is_some() || r.bookmark.is_some() {
                println!("run {:?} comment={:?} bookmark={:?}", r.text, r.comment_id, r.bookmark);
            }
        }
    }

    #[test]
    fn word_point_bookmarks_and_hidden_ones() {
        // A bookmark at a point goes on the next text; Word's own hidden
        // bookmarks (_GoBack) aren't read.
        let body = r#"<w:p><w:bookmarkStart w:id="0" w:name="Here"/><w:bookmarkEnd w:id="0"/><w:bookmarkStart w:id="1" w:name="_GoBack"/><w:bookmarkEnd w:id="1"/><w:r><w:t>After</w:t></w:r><w:r><w:t> more</w:t></w:r></w:p>"#;
        let xml = format!(r#"<?xml version="1.0"?><w:document xmlns:w="{W_NS}"><w:body>{body}</w:body></w:document>"#);
        let mut buf = Cursor::new(Vec::new());
        {
            let mut zip = zip::ZipWriter::new(&mut buf);
            let o: zip::write::SimpleFileOptions = zip::write::FileOptions::default();
            zip.start_file("word/document.xml", o).unwrap();
            zip.write_all(xml.as_bytes()).unwrap();
            zip.finish().unwrap();
        }
        let doc = read_docx(&buf.into_inner(), "t").unwrap();
        let runs = &doc.pages[0].blocks[0].runs;
        assert_eq!(runs[0].bookmark.as_deref(), Some("Here"));
        assert!(runs[1].bookmark.is_none());
    }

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
    fn a_decorative_picture_stays_decorative_in_word() {
        let mut doc = Document::default();
        let mut picture = Block { block_kind: BlockType::Image, image_path: Some("images/a.png".into()), ..Default::default() };
        crate::picture_purpose::set(&mut picture, crate::picture_purpose::Purpose::Decorative);
        let mut png = std::io::Cursor::new(Vec::new());
        image::DynamicImage::new_rgb8(4, 4).write_to(&mut png, image::ImageFormat::Png).unwrap();
        doc.image_data.insert("images/a.png".into(), png.into_inner());
        doc.pages.push(crate::dom::Page { number: 1, blocks: vec![picture], ..Default::default() });
        let back = read_docx(&write_docx(&doc).unwrap(), "t").unwrap();
        let block = back.pages.iter().flat_map(|p| &p.blocks).find(|b| b.block_kind == BlockType::Image).unwrap();
        assert_eq!((block.image_alt.as_deref(), block.image_purpose.as_deref()), (Some(""), Some("decorative")));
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
    fn dangerous_links_are_not_written_to_word_or_daisy() {
        let bad = ["javascript:alert(1)", "file:///C:/Windows/System32/calc.exe", "ms-msdt:/id PCWDiagnostic", r"\\evil\share\a"];
        let mut runs: Vec<Run> = bad.iter().map(|l| Run { text: "bad ".into(), link: Some(l.to_string()), ..Default::default() }).collect();
        runs.push(Run { text: "good".into(), link: Some("https://example.com/".into()), ..Default::default() });
        let doc = Document { pages: vec![Page { blocks: vec![Block { runs, ..Default::default() }], ..Default::default() }], ..Default::default() };

        let back = read_docx(&write_docx(&doc).unwrap(), "t").unwrap();
        let runs = &back.pages[0].blocks[0].runs;
        assert_eq!(runs.iter().filter_map(|r| r.link.as_deref()).collect::<Vec<_>>(), ["https://example.com/"]);
        assert_eq!(runs.iter().map(|r| r.text.as_str()).collect::<String>(), "bad bad bad bad good", "the words are all kept");

        let files = crate::daisy::export_daisy3_fileset(&doc, "book", "id").unwrap();
        let text = files.iter().map(|(_, bytes)| String::from_utf8_lossy(bytes).into_owned()).collect::<String>();
        assert!(text.contains(r#"href="https://example.com/""#));
        for word in ["javascript:", "calc.exe", "ms-msdt", "evil"] {
            assert!(!text.contains(word), "{word}");
        }
    }

    #[test]
    fn hyperlinks_round_trip() {
        let run = |t: &str, l: Option<&str>| Run { text: t.into(), link: l.map(str::to_string), ..Default::default() };
        let doc = Document {
            pages: vec![Page {
                blocks: vec![Block { runs: vec![run("See ", None), run("the site", Some("https://example.com/a?b=1&c=2")), run(".", None)], ..Default::default() }],
                ..Default::default()
            }],
            ..Default::default()
        };
        let bytes = write_docx(&doc).unwrap();
        let back = read_docx(&bytes, "t").unwrap();
        let runs = &back.pages[0].blocks[0].runs;
        let linked: Vec<_> = runs.iter().filter(|r| r.link.is_some()).collect();
        assert_eq!(linked.len(), 1, "{runs:?}");
        assert_eq!(linked[0].text, "the site");
        assert_eq!(linked[0].link.as_deref(), Some("https://example.com/a?b=1&c=2"));
        assert!(runs.iter().filter(|r| r.link.is_none()).map(|r| r.text.as_str()).collect::<String>().contains("See"));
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

        // The numbering (word/numbering.xml) is written and read back: a list item stays a list item.
        assert_eq!(blocks[2].block_kind, BlockType::List);
        assert!(blocks[2].is_ordered);
        assert_eq!(blocks[2].level, 1);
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

#[cfg(test)]
mod word_equation_sample {
    use super::*;

    /// Writes a Word file of varied equations to SCANMASTER_MATH_DOCX, for opening in Word.
    #[test]
    #[ignore]
    fn write_equation_sample() {
        let Ok(path) = std::env::var("SCANMASTER_MATH_DOCX") else { return };
        crate::unicodemath::set_word_linear(std::env::var("SCANMASTER_MATH_LINEAR").is_ok_and(|v| v == "1"));
        let equations = [
            (r"x=\frac{-b\pm\sqrt{b^2-4ac}}{2a}", false),
            (r"\sum_{i=1}^{n} i = \frac{n(n+1)}{2}", false),
            (r"\int_0^1 x^2\,dx = \frac13", true),
            (r"\sqrt[3]{x+1}", false),
            (r"\begin{pmatrix} a & b \ c & d \end{pmatrix}", true),
            (r"\hat{x} + \vec{v} + \overline{AB}", false),
            (r"\lim_{x\to 0} \frac{\sin x}{x} = 1", false),
            (r"\left( \frac{a}{b} \right)^2 \leq \alpha_1 + \beta_{ij}", false),
            (r"\overline{AB} + \underline{CD} + \bar{x}", false),
            (r"\overbrace{a+b+c}^{n} + \underbrace{d+e}_{m}", false),
            (r"\mathbb{R} \neq \emptyset, \mathrm{d}x, \boxed{y}", false),
        ];
        let blocks = equations
            .iter()
            .map(|(latex, display)| {
                let mathml = crate::math::latex_to_mathml(latex, *display).expect("converts");
                let text = crate::math::mathml_to_linear(&mathml).unwrap_or_default();
                Block { block_kind: BlockType::Paragraph, runs: vec![Run { text, math: Some(mathml), ..Default::default() }], ..Default::default() }
            })
            .collect();
        let doc = Document { pages: vec![crate::Page { blocks, ..Default::default() }], ..Default::default() };
        std::fs::write(path, write_docx(&doc).unwrap()).unwrap();
    }
}

#[cfg(test)]
mod word_equation_readback {
    use super::*;

    /// Reads SCANMASTER_MATH_DOCX_IN (a file Word saved) and prints each equation.
    #[test]
    #[ignore]
    fn read_back_word_equations() {
        let Ok(path) = std::env::var("SCANMASTER_MATH_DOCX_IN") else { return };
        let doc = read_docx(&std::fs::read(path).unwrap(), "t").unwrap();
        for b in &doc.pages[0].blocks {
            for r in b.runs.iter().filter(|r| r.math.is_some()) {
                let m = r.math.as_deref().unwrap();
                let tags: std::collections::BTreeSet<&str> = ["mfrac", "msqrt", "mroot", "msub", "msup", "msubsup", "munder", "mover", "munderover", "mtable", "mo"].into_iter().filter(|t| m.contains(&format!("<{t}"))).collect();
                println!("EQ {:?} {:?}", r.text, tags);
            }
        }
    }
}
