//! EPUB 2/3 import/export - port of `EpubImporter.cs`/`EpubExporter.cs`.
//!
//! Export is a direct structural port of `EpubExporter.cs`'s pure
//! string-building chapter/OPF/nav writer - no new dependency needed.
//!
//! Import is a from-scratch minimal EPUB reader: `EpubImporter.cs` delegates
//! essentially all of container/OPF/spine/manifest parsing to the
//! `VersOne.Epub` NuGet package, which has no Rust equivalent. This module
//! hand-parses `META-INF/container.xml` and the OPF package document (both
//! well-formed, single-rooted XML with no HTML-style mixed content, so
//! `xmltree.rs`'s existing generic tree suffices - no need for `html.rs`'s
//! ordered-content tree here) to resolve the manifest and spine, then
//! delegates each spine item's actual XHTML content to the already-built
//! `html::import_html`, exactly mirroring `EpubImporter.cs`'s own strategy
//! of using `HtmlImporter` per spine item.
//!
//! Deliberate, flagged simplifications vs. `VersOne.Epub`, not silently
//! matched or assumed away:
//! - `spine/itemref[@linear="no"]` is NOT filtered out of the reading order.
//!   `VersOne.Epub`'s `ReadingOrder` may exclude non-linear items; this
//!   reader includes every spine item unconditionally. Real-world EPUBs
//!   rarely use `linear="no"` for anything but supplementary content, so
//!   this is a narrow gap, not a silent behavior claim of full parity.
//! - XHTML spine content is decoded via `String::from_utf8_lossy` rather
//!   than honoring a per-file encoding declaration - real-world EPUBs are
//!   overwhelmingly UTF-8 (the EPUB3 spec requires it; EPUB2 tolerates
//!   other encodings but they're rare in practice), and lossy decoding is a
//!   safer failure mode than panicking or aborting the whole import over one
//!   malformed byte in one chapter.
//! - EPUB3 nav.xhtml and EPUB2 NCX TOC parsing both use strict XML parsing
//!   (`xmltree::parse`) with no HTML-tolerant fallback - matching
//!   `EpubImporter.cs`'s own `ExtractEpubToc`, which wraps the whole
//!   extraction in a try/catch and returns an empty TOC (falling back to
//!   heading-scan navigation) on any failure, not a partial/best-effort
//!   parse.

use std::collections::HashMap;
use std::io::{Cursor, Read, Write as _};

use crate::dom::*;
use crate::html::{esc, esc_attr};
use crate::xmltree::XmlNode;

const MAX_BLOCKS_PER_PAGE: usize = 200;
/// The most paragraphs, headings and so on taken from one book: far above any real book, and
/// enough to stop a small crafted file from filling the memory.
const MAX_BOOK_BLOCKS: usize = 500_000;

#[derive(Debug)]
pub enum EpubError {
    Xml(quick_xml::Error),
    Zip(zip::result::ZipError),
    Io(std::io::Error),
    Invalid(&'static str),
}

impl std::fmt::Display for EpubError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            EpubError::Xml(e) => write!(f, "xml error: {e}"),
            EpubError::Zip(e) => write!(f, "zip error: {e}"),
            EpubError::Io(e) => write!(f, "io error: {e}"),
            EpubError::Invalid(msg) => write!(f, "invalid .epub: {msg}"),
        }
    }
}
impl std::error::Error for EpubError {}
impl From<quick_xml::Error> for EpubError {
    fn from(e: quick_xml::Error) -> Self {
        EpubError::Xml(e)
    }
}
impl From<zip::result::ZipError> for EpubError {
    fn from(e: zip::result::ZipError) -> Self {
        EpubError::Zip(e)
    }
}
impl From<std::io::Error> for EpubError {
    fn from(e: std::io::Error) -> Self {
        EpubError::Io(e)
    }
}

// ---------------------------------------------------------------------------
// Export
// ---------------------------------------------------------------------------

thread_local! {
    /// Image key (as in `Document::image_data`) -> its path in the book, for the
    /// book being written on this thread.
    static PACKAGED_IMAGES: std::cell::RefCell<std::collections::HashMap<String, String>> = std::cell::RefCell::new(std::collections::HashMap::new());
}

/// The pictures of `doc` that its image blocks use and whose bytes it holds:
/// (key, path in the book, media type), numbered in order of first use.
fn package_images(doc: &Document) -> Vec<(String, String, &'static str)> {
    fn walk(blocks: &[crate::Block], doc: &Document, out: &mut Vec<(String, String, &'static str)>) {
        for b in blocks {
            if let Some(rows) = &b.table_rows {
                for cell in rows.iter().flatten() {
                    walk(cell, doc, out);
                }
            }
            if b.block_kind != BlockType::Image {
                continue;
            }
            let Some(key) = b.image_path.as_deref() else { continue };
            if out.iter().any(|(k, _, _)| k == key) {
                continue;
            }
            let Some(bytes) = doc.image_data.get(key) else { continue };
            // A packaged image is one of these types; anything else (an SVG is fine as
            // `image/svg+xml`, but unknown bytes are not a picture) is left out.
            if !crate::safe_markup::looks_like_image(bytes) {
                continue;
            }
            let (ext, mime) = crate::html::image_ext_mime(bytes, key);
            out.push((key.to_string(), format!("images/image{}.{ext}", out.len() + 1), mime));
        }
    }
    let mut out = Vec::new();
    for page in &doc.pages {
        walk(&page.blocks, doc, &mut out);
    }
    out
}

pub fn write_epub(doc: &Document) -> Result<Vec<u8>, EpubError> {
    let images = package_images(doc);
    PACKAGED_IMAGES.with(|m| *m.borrow_mut() = images.iter().map(|(k, p, _)| (k.clone(), p.clone())).collect());
    let result = write_epub_with(doc, &images);
    PACKAGED_IMAGES.with(|m| m.borrow_mut().clear());
    result
}

fn write_epub_with(doc: &Document, images: &[(String, String, &'static str)]) -> Result<Vec<u8>, EpubError> {
    let mut zip_buf = Cursor::new(Vec::new());
    {
        let mut zip = zip::ZipWriter::new(&mut zip_buf);
        let stored: zip::write::SimpleFileOptions =
            zip::write::FileOptions::default().compression_method(zip::CompressionMethod::Stored);
        let deflated: zip::write::SimpleFileOptions =
            zip::write::FileOptions::default().compression_method(zip::CompressionMethod::Deflated);

        // "mimetype" must be the first entry in the archive and stored
        // uncompressed - the OCF (Open Container Format) spec's own
        // requirement, mirrored from `EpubExporter.cs`'s
        // `CompressionLevel.NoCompression` first entry.
        zip.start_file("mimetype", stored)?;
        zip.write_all(b"application/epub+zip")?;

        zip.start_file("META-INF/container.xml", deflated)?;
        zip.write_all(CONTAINER_XML.as_bytes())?;

        let mut chapter_files = Vec::with_capacity(doc.pages.len() + 1);
        // The formatting classes the pages use, for the book's style sheet.
        let mut used = std::collections::BTreeSet::new();
        // Comments link to their own page at the end of the book.
        crate::html::begin_marks(doc, &doc.pages, COMMENTS_FILE);
        for (i, page) in doc.pages.iter().enumerate() {
            let filename = format!("chapter{}.xhtml", i + 1);
            let mut chapter_xml = build_chapter(page, &doc.metadata.title, &doc.metadata.lang);
            if i == 0 {
                // Headers and footers, kept where a reading system does not show them.
                chapter_xml = chapter_xml.replacen("</head>", &format!("{}</head>", crate::html::header_footer_meta(doc)), 1);
            }
            zip.start_file(format!("OEBPS/{filename}"), deflated)?;
            zip.write_all(classified(&chapter_xml, &mut used).as_bytes())?;
            chapter_files.push(filename);
        }
        let comments = crate::html::comments_section(doc, &doc.pages, &|page| format!("chapter{}.xhtml", page + 1));
        crate::html::end_marks();
        let notes = crate::html::notes_section(doc);
        if !notes.is_empty() {
            zip.start_file(format!("OEBPS/{NOTES_FILE}"), deflated)?;
            zip.write_all(classified(&build_notes_page(&notes, &doc.metadata.title, &doc.metadata.lang), &mut used).as_bytes())?;
            chapter_files.push(NOTES_FILE.to_string());
        }
        if !comments.is_empty() {
            zip.start_file(format!("OEBPS/{COMMENTS_FILE}"), deflated)?;
            zip.write_all(classified(&build_comments_page(&comments, &doc.metadata.title, &doc.metadata.lang), &mut used).as_bytes())?;
            chapter_files.push(COMMENTS_FILE.to_string());
        }

        for (key, path, _) in images {
            if let Some(bytes) = doc.image_data.get(key) {
                zip.start_file(format!("OEBPS/{path}"), deflated)?;
                zip.write_all(bytes)?;
            }
        }

        zip.start_file("OEBPS/content.opf", deflated)?;
        zip.write_all(build_opf(doc, &chapter_files, images).as_bytes())?;

        zip.start_file("OEBPS/nav.xhtml", deflated)?;
        zip.write_all(build_nav(&chapter_files).as_bytes())?;

        zip.start_file("OEBPS/style.css", deflated)?;
        zip.write_all(format!("{CSS}{}", crate::stylesheet::rules(&used, &doc.styles)).as_bytes())?;

        zip.finish()?;
    }
    Ok(zip_buf.into_inner())
}

const CONTAINER_XML: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container">
  <rootfiles>
    <rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/>
  </rootfiles>
</container>
"#;

const CSS: &str = "body { font-family: serif; font-size: 1em; margin: 1em; }\n\
h1 { font-size: 2em; font-weight: bold; margin: 0.67em 0; }\n\
h2 { font-size: 1.5em; font-weight: bold; margin: 0.75em 0; }\n\
h3 { font-size: 1.17em; font-weight: bold; margin: 0.83em 0; }\n\
h4,h5,h6 { font-size: 1em; font-weight: bold; margin: 1em 0; }\n\
blockquote { font-style: italic; margin-left: 2em; color: #555; }\n\
pre { font-family: monospace; background: #f4f4f4; padding: 0.5em; }\n\
table { border-collapse: collapse; width: 100%; }\n\
td, th { border: 1px solid #ccc; padding: 0.25em; }\n\
table.no-borders td, table.no-borders th { border: none; }\n";

/// A page with its formatting as classes of the book's style sheet.
fn classified(page: &str, used: &mut std::collections::BTreeSet<String>) -> String {
    let (head, body) = page.split_at(page.find("<body>").unwrap_or(0));
    let marker = format!("<meta name=\"{}\" content=\"1\"/>\n</head>", crate::stylesheet::CLASSES_META);
    // Footnotes are on their own page, so a reference links there.
    let body = body.replace("<a href=\"#fn-", &format!("<a href=\"{NOTES_FILE}#fn-"));
    format!("{}{}", head.replacen("</head>", &marker, 1), crate::stylesheet::classify(&body, used))
}

/// The page listing the book's comments.
const COMMENTS_FILE: &str = "comments.xhtml";
/// The page listing the book's footnotes and endnotes.
const NOTES_FILE: &str = "notes.xhtml";

fn build_notes_page(section: &str, book_title: &str, lang: &str) -> String {
    let lang = if lang.trim().is_empty() { "en" } else { lang.trim() };
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE html>\n<html xmlns=\"http://www.w3.org/1999/xhtml\" xml:lang=\"{0}\" lang=\"{0}\">\n<head><meta charset=\"UTF-8\"/>\n<title>{1} — Notes</title>\n<link rel=\"stylesheet\" type=\"text/css\" href=\"style.css\"/>\n</head><body>\n{section}</body></html>\n",
        esc(lang),
        esc(book_title)
    )
}

fn build_comments_page(section: &str, book_title: &str, lang: &str) -> String {
    let lang = if lang.trim().is_empty() { "en" } else { lang.trim() };
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE html>\n<html xmlns=\"http://www.w3.org/1999/xhtml\" xml:lang=\"{0}\" lang=\"{0}\">\n<head><meta charset=\"UTF-8\"/>\n<title>{1} — Comments</title>\n<link rel=\"stylesheet\" type=\"text/css\" href=\"style.css\"/>\n</head><body>\n{section}</body></html>\n",
        esc(lang),
        esc(book_title)
    )
}

fn build_chapter(page: &Page, book_title: &str, lang: &str) -> String {
    let lang = if lang.trim().is_empty() { "en" } else { lang.trim() };
    let mut out = String::new();
    out.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    out.push_str("<!DOCTYPE html>\n");
    out.push_str(&format!("<html xmlns=\"http://www.w3.org/1999/xhtml\" xml:lang=\"{0}\" lang=\"{0}\">\n", esc(lang)));
    out.push_str("<head><meta charset=\"UTF-8\"/>\n");
    out.push_str(&format!("<title>{} — Page {}</title>\n", esc(book_title), page.number));
    out.push_str("<link rel=\"stylesheet\" type=\"text/css\" href=\"style.css\"/>\n");
    out.push_str("</head><body>\n");

    crate::html::append_blocks(&mut out, &page.blocks, append_block);

    out.push_str("</body></html>\n");
    out
}

/// ` lang="xx" xml:lang="xx"` for a paragraph in another language (reading
/// systems and screen readers switch voice on it), and ` dir` for
/// right-to-left text; nothing for the defaults.
fn lang_attrs(b: &Block) -> String {
    let mut out = String::new();
    if let Some(lang) = b.lang.as_deref().map(str::trim).filter(|l| !l.is_empty()) {
        out.push_str(&format!(" lang=\"{0}\" xml:lang=\"{0}\"", esc(lang)));
    }
    if let Some(dir @ ("rtl" | "ltr")) = b.direction.as_deref() {
        out.push_str(&format!(" dir=\"{dir}\""));
    }
    out
}

fn append_block(out: &mut String, b: &Block) {
    let la = lang_attrs(b);
    match b.block_kind {
        BlockType::Table if b.table_rows.is_some() => {
            // `border` is not valid in EPUB: a borderless table is a class of the style sheet.
            out.push_str(&crate::html::table_open_tag(b, if b.table_no_borders { " class=\"no-borders\"" } else { "" }));
            crate::html::append_table_rows(out, b, append_block);
            out.push_str("</table>\n");
        }
        // A picture is packaged into the book (see `package_images`) and written as
        // an <img> with its alternative text; one whose bytes were not found is
        // written as its description in a paragraph, so what it said is not lost.
        BlockType::Image => {
            let packaged = b.image_path.as_deref().and_then(|key| PACKAGED_IMAGES.with(|m| m.borrow().get(key).cloned()));
            let alt = crate::html::image_alt_for_export(b);
            match packaged {
                Some(path) => out.push_str(&format!("<p{la}><img src=\"{}\" alt=\"{}\"{}/></p>\n", esc_attr(&path), esc_attr(alt), crate::html::image_purpose_attrs(b))),
                None if !alt.trim().is_empty() => out.push_str(&format!("<p{la}>[Image: {}]</p>\n", esc(alt))),
                None => {}
            }
        }
        // Everything else is written as it is in a web page: the same formatting, links, notes and so on.
        _ => crate::html::append_block(out, b),
    }
}

/// Whether any paragraph or table cell on `page` holds an equation.
fn page_has_math(page: &crate::Page) -> bool {
    fn block_has(b: &crate::Block) -> bool {
        b.runs.iter().any(|r| r.math.is_some())
            || b.table_rows.as_ref().is_some_and(|rows| rows.iter().flatten().flatten().any(block_has))
    }
    page.blocks.iter().any(block_has)
}

fn build_opf(doc: &Document, chapters: &[String], images: &[(String, String, &'static str)]) -> String {
    let mut out = String::new();
    let uid = uuid_v4();
    out.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    out.push_str("<package xmlns=\"http://www.idpf.org/2007/opf\" version=\"3.0\" unique-identifier=\"uid\">\n");
    out.push_str("<metadata xmlns:dc=\"http://purl.org/dc/elements/1.1/\">\n");
    out.push_str(&format!("  <dc:identifier id=\"uid\">{uid}</dc:identifier>\n"));
    // EPUB needs a title that isn't empty; a creator only if there is one.
    let title = doc.metadata.title.trim();
    out.push_str(&format!("  <dc:title>{}</dc:title>\n", esc(if title.is_empty() { "Untitled" } else { title })));
    if !doc.metadata.author.trim().is_empty() {
        out.push_str(&format!("  <dc:creator>{}</dc:creator>\n", esc(doc.metadata.author.trim())));
    }
    out.push_str(&format!("  <dc:language>{}</dc:language>\n", esc(&doc.metadata.lang)));
    let m = &doc.metadata;
    if !m.subject.trim().is_empty() {
        out.push_str(&format!("  <dc:description>{}</dc:description>\n", esc(m.subject.trim())));
    }
    for keyword in m.keywords.split([';', ',']).map(str::trim).filter(|k| !k.is_empty()) {
        out.push_str(&format!("  <dc:subject>{}</dc:subject>\n", esc(keyword)));
    }
    if !m.publisher.trim().is_empty() {
        out.push_str(&format!("  <dc:publisher>{}</dc:publisher>\n", esc(m.publisher.trim())));
    }
    if !m.publication_date.trim().is_empty() {
        out.push_str(&format!("  <dc:date>{}</dc:date>\n", esc(m.publication_date.trim())));
    }
    if !m.isbn.trim().is_empty() {
        out.push_str(&format!("  <dc:identifier id=\"isbn\">urn:isbn:{}</dc:identifier>\n", esc(m.isbn.trim())));
    }
    out.push_str(&format!("  <meta property=\"dcterms:modified\">{}</meta>\n", now_utc_iso()));
    out.push_str("</metadata>\n");
    out.push_str("<manifest>\n");
    out.push_str("  <item id=\"nav\" href=\"nav.xhtml\" media-type=\"application/xhtml+xml\" properties=\"nav\"/>\n");
    out.push_str("  <item id=\"css\" href=\"style.css\"  media-type=\"text/css\"/>\n");
    for (i, c) in chapters.iter().enumerate() {
        // A chapter with equations must say so (EPUB 3's "mathml" property).
        let props = if doc.pages.get(i).is_some_and(page_has_math) { " properties=\"mathml\"" } else { "" };
        out.push_str(&format!("  <item id=\"c{}\" href=\"{c}\" media-type=\"application/xhtml+xml\"{props}/>\n", i + 1));
    }
    for (i, (_, path, mime)) in images.iter().enumerate() {
        out.push_str(&format!("  <item id=\"img{}\" href=\"{}\" media-type=\"{mime}\"/>\n", i + 1, esc_attr(path)));
    }
    out.push_str("</manifest>\n");
    out.push_str("<spine>\n");
    for i in 0..chapters.len() {
        out.push_str(&format!("  <itemref idref=\"c{}\"/>\n", i + 1));
    }
    out.push_str("</spine>\n");
    out.push_str("</package>\n");
    out
}

fn build_nav(chapters: &[String]) -> String {
    let mut out = String::new();
    out.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    out.push_str("<html xmlns=\"http://www.w3.org/1999/xhtml\" xmlns:epub=\"http://www.idpf.org/2007/ops\">\n");
    out.push_str("<head><title>Navigation</title></head><body>\n");
    out.push_str("<nav epub:type=\"toc\" id=\"toc\"><h1>Table of Contents</h1><ol>\n");
    for (i, c) in chapters.iter().enumerate() {
        let label = if c == COMMENTS_FILE { "Comments".to_string() } else if c == NOTES_FILE { "Notes".to_string() } else { format!("Page {}", i + 1) };
        out.push_str(&format!("  <li><a href=\"{c}\">{label}</a></li>\n"));
    }
    out.push_str("</ol></nav></body></html>\n");
    out
}

/// A real (RFC 4122 v4-shaped) random UUID with no external crate: the
/// exported `dc:identifier` only needs to be unique and well-formed, not
/// cryptographically random, so `std`'s own `RandomState`-derived hashing
/// (via `std::collections::hash_map::DefaultHasher` seeded from
/// `SystemTime`) is a sufficient entropy source here.
fn uuid_v4() -> String {
    use std::hash::{Hash, Hasher};
    use std::time::{SystemTime, UNIX_EPOCH};

    let seed_a = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos();
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    seed_a.hash(&mut hasher);
    std::process::id().hash(&mut hasher);
    let h1 = hasher.finish();
    hasher.write_u128(seed_a.rotate_left(17));
    let h2 = hasher.finish();

    let bytes: [u8; 16] = {
        let mut b = [0u8; 16];
        b[..8].copy_from_slice(&h1.to_le_bytes());
        b[8..].copy_from_slice(&h2.to_le_bytes());
        b
    };
    format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:x}{:02x}-{:x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        bytes[0],
        bytes[1],
        bytes[2],
        bytes[3],
        bytes[4],
        bytes[5],
        (bytes[6] & 0x0f) | 0x40,
        bytes[7],
        (bytes[8] & 0x3f) | 0x80,
        bytes[9],
        bytes[10],
        bytes[11],
        bytes[12],
        bytes[13],
        bytes[14],
        bytes[15],
    )
}

fn now_utc_iso() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let secs = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
    // Deliberately not pulling in `chrono`/`time` for one metadata field -
    // matches `dom.rs`'s own documented rationale for keeping timestamps as
    // plain strings. A minimal civil-from-days calculation (Howard Hinnant's
    // well-known algorithm) converts the Unix timestamp to Y-M-D/H:M:S.
    let days = (secs / 86400) as i64;
    let rem = secs % 86400;
    let (h, m, s) = (rem / 3600, (rem % 3600) / 60, rem % 60);

    let z = days + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = (z - era * 146097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m_num = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m_num <= 2 { y + 1 } else { y };

    format!("{y:04}-{m_num:02}-{d:02}T{h:02}:{m:02}:{s:02}Z")
}

// ---------------------------------------------------------------------------
// Import
// ---------------------------------------------------------------------------

pub fn read_epub(bytes: &[u8], fallback_title: &str) -> Result<Document, EpubError> {
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes))?;
    crate::limits::begin_archive();
    if crate::limits::check_entry_count(zip.len()).is_err() {
        return Err(EpubError::Invalid("the book holds too many files"));
    }

    let container_bytes =
        read_zip_entry(&mut zip, "META-INF/container.xml").ok_or(EpubError::Invalid("META-INF/container.xml not found"))?;
    let container_root = crate::xmltree::parse(&container_bytes)?;
    let rootfile_path = container_root
        .child("rootfiles")
        .and_then(|r| r.child("rootfile"))
        .and_then(|r| r.attr("full-path"))
        .ok_or(EpubError::Invalid("container.xml has no rootfile"))?
        .to_string();

    let opf_bytes = read_zip_entry(&mut zip, &rootfile_path).ok_or(EpubError::Invalid("OPF rootfile not found in archive"))?;
    let opf_root = crate::xmltree::parse(&opf_bytes)?;
    let opf_dir = dir_of(&rootfile_path);

    let title = opf_root
        .child("metadata")
        .and_then(|m| m.child("title"))
        .map(|t| t.text.clone())
        .unwrap_or_else(|| fallback_title.to_string());
    let author = opf_root
        .child("metadata")
        .map(|m| m.children_named("creator").map(|c| c.text.as_str()).collect::<Vec<_>>().join(", "))
        .unwrap_or_default();

    let manifest = opf_root.child("manifest");
    let mut id_to_item: HashMap<&str, (&str, &str, &str)> = HashMap::new();
    if let Some(manifest) = manifest {
        for item in manifest.children_named("item") {
            if let (Some(id), Some(href)) = (item.attr("id"), item.attr("href")) {
                let media_type = item.attr("media-type").unwrap_or("");
                let properties = item.attr("properties").unwrap_or("");
                id_to_item.insert(id, (href, media_type, properties));
            }
        }
    }

    let nav_hrefs: std::collections::HashSet<String> = id_to_item
        .values()
        .filter(|(_, _, props)| props.split_whitespace().any(|p| p == "nav"))
        .map(|(href, _, _)| norm_key(href))
        .collect();

    let mut image_data = std::collections::HashMap::new();
    let mut by_basename: HashMap<String, String> = HashMap::new();
    for (href, media_type, _) in id_to_item.values() {
        if !media_type.starts_with("image/") {
            continue;
        }
        let resolved = resolve_relative(&opf_dir, href);
        if let Some(bytes) = read_zip_entry(&mut zip, &resolved) {
            by_basename.insert(basename(&resolved).to_lowercase(), resolved.clone());
            image_data.insert(resolved, bytes);
        }
    }

    let spine_itemrefs: Vec<String> = opf_root
        .child("spine")
        .map(|s| s.children_named("itemref").filter_map(|i| i.attr("idref").map(str::to_string)).collect())
        .unwrap_or_default();

    let mut pages: Vec<Page> = Vec::new();
    let mut spine_page_map: HashMap<String, i32> = HashMap::new();
    let mut comments = Vec::new();
    let mut notes = Vec::new();
    let mut header_footer = crate::dom::HeaderFooter::default();
    // A chapter listed again is not read again: a few kilobytes could otherwise ask for
    // thousands of copies of one chapter.
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    let (mut blocks_read, mut text_read) = (0usize, 0usize);

    for idref in &spine_itemrefs {
        let Some((href, _, _)) = id_to_item.get(idref.as_str()) else { continue };
        let key = norm_key(href);
        if nav_hrefs.contains(&key) {
            continue;
        }

        let resolved = resolve_relative(&opf_dir, href);
        if !seen.insert(resolved.clone()) {
            continue;
        }
        let Some(xhtml_bytes) = read_zip_entry(&mut zip, &resolved) else { continue };
        text_read += xhtml_bytes.len();
        if text_read > crate::limits::MAX_BOOK_TEXT_BYTES {
            return Err(EpubError::Invalid("the book's text is larger than the 512 MB limit"));
        }
        let xhtml = String::from_utf8_lossy(&xhtml_bytes);

        let page_doc = crate::html::import_html(&xhtml, &title);
        comments.extend(page_doc.comments);
        notes.extend(page_doc.notes);
        if page_doc.header_footer != crate::dom::HeaderFooter::default() {
            header_footer = page_doc.header_footer;
            image_data.extend(page_doc.image_data);
        }
        let mut page_blocks: Vec<Block> = page_doc.pages.into_iter().flat_map(|p| p.blocks).collect();
        if page_blocks.is_empty() {
            continue;
        }
        blocks_read += page_blocks.len();
        if blocks_read > MAX_BOOK_BLOCKS {
            return Err(EpubError::Invalid("the book holds more than 500,000 paragraphs, which is more than ScanMaster opens"));
        }

        for block in &mut page_blocks {
            if block.block_kind != BlockType::Image {
                continue;
            }
            if let Some(resolved_img) = resolve_image_key(block.image_path.as_deref(), &by_basename) {
                block.image_path = Some(resolved_img);
            }
        }

        if let Some(last) = pages.last_mut() {
            last.blocks.push(Block { block_kind: BlockType::Break, ..Default::default() });
        }

        let page_index = pages.len() as i32;
        spine_page_map.insert(key, page_index);

        if page_blocks.len() <= MAX_BLOCKS_PER_PAGE {
            pages.push(Page { number: pages.len() as i32 + 1, blocks: page_blocks, ..Default::default() });
        } else {
            for chunk in page_blocks.chunks(MAX_BLOCKS_PER_PAGE) {
                pages.push(Page { number: pages.len() as i32 + 1, blocks: chunk.to_vec(), ..Default::default() });
            }
        }
    }

    if pages.is_empty() {
        pages.push(Page { number: 1, ..Default::default() });
    }

    let toc = extract_toc(&mut zip, &id_to_item, &opf_dir, &spine_page_map);

    Ok(Document {
        metadata: {
            let meta = opf_root.child("metadata");
            let text = |name: &str| meta.and_then(|m| m.child(name)).map(|t| t.text.trim().to_string()).unwrap_or_default();
            let keywords = meta.map(|m| m.children_named("subject").map(|c| c.text.trim()).filter(|t| !t.is_empty()).collect::<Vec<_>>().join("; ")).unwrap_or_default();
            let isbn = meta
                .map(|m| m.children_named("identifier").map(|c| c.text.trim()).find(|t| t.to_ascii_lowercase().contains("isbn")).unwrap_or(""))
                .map(|t| t.trim_start_matches("urn:isbn:").trim_start_matches("urn:ISBN:").to_string())
                .unwrap_or_default();
            DocumentMetadata { title, author, subject: text("description"), keywords, publisher: text("publisher"), publication_date: text("date"), isbn, ..Default::default() }
        },
        pages,
        image_data,
        table_of_contents: if toc.is_empty() { None } else { Some(toc) },
        comments,
        notes,
        header_footer,
        ..Default::default()
    })
}

fn resolve_image_key(src: Option<&str>, by_basename: &HashMap<String, String>) -> Option<String> {
    let src = src?;
    if src.is_empty() {
        return None;
    }
    let clean = src.split('#').next().unwrap_or(src).split('?').next().unwrap_or(src);
    by_basename.get(&basename(clean).to_lowercase()).cloned()
}

fn extract_toc<R: Read + std::io::Seek>(
    zip: &mut zip::ZipArchive<R>,
    id_to_item: &HashMap<&str, (&str, &str, &str)>,
    opf_dir: &str,
    spine_page_map: &HashMap<String, i32>,
) -> Vec<TocEntry> {
    // EPUB3 nav document first (mirrors `ExtractEpubToc`'s own try-nav-then-ncx
    // order), each wrapped so a parse failure falls through to the next
    // candidate rather than aborting the whole import - matching
    // `EpubImporter.cs`'s blanket try/catch-and-return-empty.
    if let Some((href, _, _)) = id_to_item.values().find(|(_, _, props)| props.split_whitespace().any(|p| p == "nav")) {
        let resolved = resolve_relative(opf_dir, href);
        if let Some(bytes) = read_zip_entry(zip, &resolved) {
            if let Ok(root) = crate::xmltree::parse(&bytes) {
                if let Some(toc) = find_nav_toc(&root, spine_page_map) {
                    return toc;
                }
            }
        }
    }

    // EPUB2 NCX fallback.
    if let Some((href, _, _)) = id_to_item.values().find(|(_, mt, _)| *mt == "application/x-dtbncx+xml") {
        let resolved = resolve_relative(opf_dir, href);
        if let Some(bytes) = read_zip_entry(zip, &resolved) {
            if let Ok(root) = crate::xmltree::parse(&bytes) {
                if let Some(nav_map) = root.child("navMap") {
                    let entries = build_toc_from_ncx(nav_map.children_named("navPoint"), spine_page_map, 1);
                    if !entries.is_empty() {
                        return entries;
                    }
                }
            }
        }
    }

    Vec::new()
}

/// Walks an EPUB3 `nav.xhtml`'s `<nav epub:type="toc">` tree: each `<li>`
/// holds one `<a href="...">Title</a>` plus an optional nested `<ol>`
/// sibling (child items). `xmltree.rs`'s plain tree is fine here (no
/// HTML-style mixed content in a well-formed nav document's `<li>`s - the
/// only text is inside `<a>`, exactly like `.smdx`'s `<run>text</run>`
/// leaves).
fn find_nav_toc(root: &XmlNode, spine_page_map: &HashMap<String, i32>) -> Option<Vec<TocEntry>> {
    fn find_toc_nav(node: &XmlNode) -> Option<&XmlNode> {
        if node.name == "nav" && node.attr("epub:type") == Some("toc") {
            return Some(node);
        }
        node.children.iter().find_map(find_toc_nav)
    }
    let nav = find_toc_nav(root)?;
    let ol = nav.child("ol")?;
    let entries = build_toc_from_nav_ol(ol, spine_page_map, 1);
    if entries.is_empty() { None } else { Some(entries) }
}

fn build_toc_from_nav_ol(ol: &XmlNode, spine_page_map: &HashMap<String, i32>, level: i32) -> Vec<TocEntry> {
    let mut result = Vec::new();
    for li in ol.children_named("li") {
        let Some(a) = li.child("a") else { continue };
        let title = a.text.clone();
        if title.trim().is_empty() {
            continue;
        }
        let href = a.attr("href").unwrap_or("");
        let (file_part, anchor) = match href.split_once('#') {
            Some((f, a)) => (f, Some(a.to_string())),
            None => (href, None),
        };
        let page_index = spine_page_map.get(&norm_key(file_part)).copied().unwrap_or(0);
        let heading_text = anchor.clone().filter(|a| !a.is_empty()).or_else(|| Some(title.clone()));

        let children = li.child("ol").map(|nested| build_toc_from_nav_ol(nested, spine_page_map, level + 1)).filter(|c| !c.is_empty());

        result.push(TocEntry { title, level, page_index, heading_text, children });
    }
    result
}

fn build_toc_from_ncx<'a>(
    points: impl Iterator<Item = &'a XmlNode>,
    spine_page_map: &HashMap<String, i32>,
    level: i32,
) -> Vec<TocEntry> {
    let mut result = Vec::new();
    for pt in points {
        let title = pt
            .child("navLabel")
            .and_then(|nl| nl.child("text"))
            .map(|t| t.text.clone())
            .unwrap_or_default();
        if title.trim().is_empty() {
            continue;
        }
        let src = pt.child("content").and_then(|c| c.attr("src")).unwrap_or("");
        let (file_part, anchor) = match src.split_once('#') {
            Some((f, a)) => (f, Some(a.to_string())),
            None => (src, None),
        };
        let page_index = spine_page_map.get(&norm_key(file_part)).copied().unwrap_or(0);
        let heading_text = anchor.clone().filter(|a| !a.is_empty()).or_else(|| Some(title.clone()));

        let nested: Vec<&XmlNode> = pt.children_named("navPoint").collect();
        let children = if nested.is_empty() { None } else { Some(build_toc_from_ncx(nested.into_iter(), spine_page_map, level + 1)) };

        result.push(TocEntry { title, level, page_index, heading_text, children });
    }
    result
}

// ---------------------------------------------------------------------------
// Path / zip helpers
// ---------------------------------------------------------------------------

fn read_zip_entry<R: Read + std::io::Seek>(zip: &mut zip::ZipArchive<R>, name: &str) -> Option<Vec<u8>> {
    let entry = zip.by_name(name).ok()?;
    // Counted against the archive's limits (see `limits`); too big reads as missing.
    crate::limits::read_archive_entry(entry).ok()
}

fn dir_of(path: &str) -> String {
    match path.rfind('/') {
        Some(idx) => path[..idx].to_string(),
        None => String::new(),
    }
}

fn basename(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// Resolves an OPF-manifest-relative href (which may itself contain `../`)
/// against the OPF's own directory into a zip-entry-lookup-ready path.
fn resolve_relative(base_dir: &str, href: &str) -> String {
    let mut parts: Vec<&str> = if base_dir.is_empty() { Vec::new() } else { base_dir.split('/').collect() };
    for segment in href.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            other => parts.push(other),
        }
    }
    parts.join("/")
}

/// Normalises a file path/href to a comparable key (basename, lower-case) -
/// mirrors `EpubImporter.cs`'s `NormKey`.
fn norm_key(s: &str) -> String {
    if s.is_empty() {
        String::new()
    } else {
        basename(s).to_lowercase()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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

    fn book_with_spine(chapter: &str, refs: usize) -> Vec<u8> {
        use std::io::Write;
        let mut buf = Cursor::new(Vec::new());
        {
            let mut zip = zip::ZipWriter::new(&mut buf);
            let o = zip::write::SimpleFileOptions::default();
            let mut put = |name: &str, text: &str| {
                zip.start_file(name, o).unwrap();
                zip.write_all(text.as_bytes()).unwrap();
            };
            put("META-INF/container.xml", r#"<container><rootfiles><rootfile full-path="b.opf"/></rootfiles></container>"#);
            let spine = r#"<itemref idref="c"/>"#.repeat(refs);
            put("b.opf", &format!(r#"<package><metadata><title>T</title></metadata><manifest><item id="c" href="c.xhtml" media-type="application/xhtml+xml"/></manifest><spine>{spine}</spine></package>"#));
            put("c.xhtml", chapter);
            zip.finish().unwrap();
        }
        buf.into_inner()
    }

    #[test]
    fn a_chapter_listed_thousands_of_times_is_read_once() {
        let chapter = format!("<html><body>{}</body></html>", "<p>words</p>".repeat(500));
        let doc = read_epub(&book_with_spine(&chapter, 2000), "x").unwrap();
        let blocks: usize = doc.pages.iter().map(|p| p.blocks.len()).sum();
        assert_eq!(blocks, 500);
    }

    #[test]
    fn a_book_with_too_many_paragraphs_is_refused_with_a_reason() {
        let chapter = format!("<html><body>{}</body></html>", "<p>w</p>".repeat(MAX_BOOK_BLOCKS + 1));
        let error = read_epub(&book_with_spine(&chapter, 1), "x").unwrap_err();
        assert!(error.to_string().contains("500,000"), "{error}");
    }

    #[test]
    fn paragraph_languages_round_trip_through_epub() {
        let bytes = write_epub(&bilingual_doc()).unwrap();
        let back = read_epub(&bytes, "x").unwrap();
        assert_eq!(back.metadata.lang, "en");
        assert_eq!(block_langs(&back), vec![None, Some("fr".to_string()), Some("af".to_string())]);
    }

    fn sample_doc() -> Document {
        Document {
            metadata: DocumentMetadata {
                title: "My Book".to_string(),
                author: "An Author".to_string(),
                subject: "A short summary.".to_string(),
                keywords: "alpha; beta".to_string(),
                publisher: "Sams".to_string(),
                isbn: "0-672-30168-7".to_string(),
                publication_date: "01/01/1992".to_string(),
                ..Default::default()
            },
            pages: vec![
                Page {
                    blocks: vec![
                        Block {
                            block_kind: BlockType::Heading,
                            level: 1,
                            runs: vec![Run { text: "Chapter One".to_string(), bold: true, ..Default::default() }],
                            ..Default::default()
                        },
                        Block {
                            runs: vec![
                                Run { text: "Plain, ".to_string(), ..Default::default() },
                                Run { text: "italic".to_string(), italic: true, ..Default::default() },
                            ],
                            ..Default::default()
                        },
                    ],
                    ..Default::default()
                },
                Page {
                    blocks: vec![Block {
                        block_kind: BlockType::Heading,
                        level: 1,
                        runs: vec![Run { text: "Chapter Two".to_string(), ..Default::default() }],
                        ..Default::default()
                    }],
                    ..Default::default()
                },
            ],
            ..Default::default()
        }
    }

    #[test]
    fn export_produces_a_valid_zip_with_required_epub_parts() {
        let doc = sample_doc();
        let bytes = write_epub(&doc).expect("write_epub");
        let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).expect("valid zip");
        for name in ["mimetype", "META-INF/container.xml", "OEBPS/content.opf", "OEBPS/nav.xhtml", "OEBPS/chapter1.xhtml", "OEBPS/chapter2.xhtml"] {
            assert!(zip.by_name(name).is_ok(), "missing part: {name}");
        }
        let mut mimetype = String::new();
        zip.by_name("mimetype").unwrap().read_to_string(&mut mimetype).unwrap();
        assert_eq!(mimetype, "application/epub+zip");
    }

    #[test]
    fn mimetype_entry_is_first_and_stored_uncompressed() {
        let doc = sample_doc();
        let bytes = write_epub(&doc).expect("write_epub");
        let zip = zip::ZipArchive::new(Cursor::new(bytes)).expect("valid zip");
        assert_eq!(zip.name_for_index(0).and_then(Result::ok).as_deref(), Some("mimetype"));
    }

    #[test]
    fn import_export_round_trip_preserves_two_chapters_with_formatting() {
        let doc = sample_doc();
        let bytes = write_epub(&doc).expect("write_epub");
        let round_tripped = read_epub(&bytes, "fallback").expect("read_epub");

        assert_eq!(round_tripped.metadata.title, "My Book");
        assert_eq!(round_tripped.metadata.author, "An Author");
        assert_eq!(round_tripped.metadata.subject, "A short summary.");
        assert_eq!(round_tripped.metadata.keywords, "alpha; beta");
        assert_eq!(round_tripped.metadata.publisher, "Sams");
        assert_eq!(round_tripped.metadata.isbn, "0-672-30168-7");
        assert_eq!(round_tripped.metadata.publication_date, "01/01/1992");
        assert_eq!(round_tripped.pages.len(), 2);

        let page1 = &round_tripped.pages[0].blocks;
        assert_eq!(page1[0].block_kind, BlockType::Heading);
        // Headings use `html::parse_element`'s `element_value` (plain
        // concatenated text only), not `collect_runs` - inline formatting
        // inside a heading has never survived HTML import, an existing
        // html.rs scope this format inherits by delegating to it, not a new
        // gap. The paragraph below (which DOES use `collect_runs`) is the
        // real formatting-preservation check.
        assert_eq!(page1[0].runs[0].text, "Chapter One");
        assert_eq!(page1[1].runs[0].text, "Plain, ");
        assert_eq!(page1[1].runs[1].text, "italic");
        assert!(page1[1].runs[1].italic);

        let page2 = &round_tripped.pages[1].blocks;
        assert_eq!(page2[0].runs[0].text, "Chapter Two");
    }

    #[test]
    fn import_toc_from_own_exported_nav_resolves_page_indices() {
        let doc = sample_doc();
        let bytes = write_epub(&doc).expect("write_epub");
        let round_tripped = read_epub(&bytes, "fallback").expect("read_epub");

        let toc = round_tripped.table_of_contents.expect("table_of_contents");
        assert_eq!(toc.len(), 2);
        assert_eq!(toc[0].title, "Page 1");
        assert_eq!(toc[0].page_index, 0);
        assert_eq!(toc[1].title, "Page 2");
        assert_eq!(toc[1].page_index, 1);
    }

    #[test]
    fn resolve_relative_handles_parent_directory_segments() {
        assert_eq!(resolve_relative("OEBPS", "images/pic.png"), "OEBPS/images/pic.png");
        assert_eq!(resolve_relative("OEBPS/text", "../images/pic.png"), "OEBPS/images/pic.png");
        assert_eq!(resolve_relative("", "content.opf"), "content.opf");
    }

    #[test]
    fn empty_document_produces_one_fallback_page() {
        let doc = Document { pages: vec![], ..Default::default() };
        let bytes = write_epub(&doc).expect("write_epub");
        let round_tripped = read_epub(&bytes, "fallback").expect("read_epub");
        assert_eq!(round_tripped.pages.len(), 1);
        assert!(round_tripped.pages[0].blocks.is_empty());
    }

    /// Real bug this guards against: an image block was written as an empty
    /// paragraph, so every picture was lost from an exported book.
    #[test]
    fn export_packages_pictures_with_their_alternative_text_and_they_read_back() {
        let png: Vec<u8> = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 1, 2, 3, 4];
        let mut doc = Document::default();
        doc.metadata.title = "Pictures".into();
        doc.image_data.insert("images/pic.png".into(), png.clone());
        doc.pages.push(Page {
            blocks: vec![Block { block_kind: BlockType::Image, image_path: Some("images/pic.png".into()), image_alt: Some("A cat on a mat".into()), ..Default::default() }],
            ..Default::default()
        });
        let bytes = write_epub(&doc).unwrap();
        let mut zip = zip::ZipArchive::new(Cursor::new(&bytes)).unwrap();
        let mut packaged = Vec::new();
        zip.by_name("OEBPS/images/image1.png").expect("the picture is in the book").read_to_end(&mut packaged).unwrap();
        assert_eq!(packaged, png);
        let mut chapter = String::new();
        zip.by_name("OEBPS/chapter1.xhtml").unwrap().read_to_string(&mut chapter).unwrap();
        assert!(chapter.contains("<img src=\"images/image1.png\" alt=\"A cat on a mat\"/>"), "{chapter}");
        let mut opf = String::new();
        zip.by_name("OEBPS/content.opf").unwrap().read_to_string(&mut opf).unwrap();
        assert!(opf.contains("href=\"images/image1.png\" media-type=\"image/png\""), "{opf}");
        // And it reads back as a picture with its text.
        let back = read_epub(&bytes, "Pictures").unwrap();
        let block = back.pages.iter().flat_map(|p| &p.blocks).find(|b| b.block_kind == BlockType::Image).expect("an image block");
        assert_eq!(block.image_alt.as_deref(), Some("A cat on a mat"));
        assert_eq!(back.image_data.values().next(), Some(&png));
    }

    #[test]
    fn a_picture_without_bytes_is_written_as_its_description() {
        let mut doc = Document::default();
        doc.pages.push(Page {
            blocks: vec![Block { block_kind: BlockType::Image, image_path: Some("images/missing.png".into()), image_alt: Some("A chart of sales".into()), ..Default::default() }],
            ..Default::default()
        });
        let bytes = write_epub(&doc).unwrap();
        let mut zip = zip::ZipArchive::new(Cursor::new(&bytes)).unwrap();
        let mut chapter = String::new();
        zip.by_name("OEBPS/chapter1.xhtml").unwrap().read_to_string(&mut chapter).unwrap();
        assert!(chapter.contains("[Image: A chart of sales]") && !chapter.contains("<img"), "{chapter}");
    }
}
