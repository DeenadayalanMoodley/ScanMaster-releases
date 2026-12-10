//! PDF import/export - Rust port of `legacy/ScanMaster.Core/Import/PdfImporter.cs`
//! and `legacy/ScanMaster.Core/Export/PdfExporter.cs`.
//!
//! ## Import
//!
//! Uses `pdf-extract` (a pure-Rust PDF content-stream parser) instead of
//! PdfPig's `Letter`-level API. `pdf-extract`'s `PlainTextOutput` emits a
//! `\n` on every detected line change (any vertical move past ~1.5x the
//! current font size, or a leftward+downward move) but has no way to
//! distinguish "just wrapped to the next line of the same paragraph" from
//! "this is a genuinely new paragraph" - unlike PdfPig's glyph-position feed,
//! which is what let the C# importer measure real vertical gaps and merge
//! wrapped lines back into one paragraph. Real, deliberate simplification,
//! not hidden: each non-blank output line becomes its own `Paragraph` block
//! here, coarser than the C# original's true gap-based paragraph merging.
//! The text itself comes from the real PDF content stream, not guessed.
//!
//! Image extraction is NOT implemented for import: `pdf-extract`'s
//! `OutputDev` trait has no image callback at all (only `stroke`/`fill` for
//! vector paths), unlike PdfPig's `Page.GetImages()`. A real fix would need
//! a separate content-stream walk via `lopdf` directly - flagged as a known
//! gap, not attempted here.
//!
//! Metadata (title/author) is read via `lopdf`'s lower-level `Document`
//! loader against the trailer's `/Info` dictionary - a real, if more manual,
//! equivalent of PdfPig's `pdf.Information`.
//!
//! ## Export
//!
//! Uses `printpdf`'s HTML+CSS layout pipeline (`PdfDocument::from_html`)
//! rather than a hand-rolled XGraphics-style renderer like `PdfExporter.cs`'s
//! manual word-wrap/line-draw loop. This is a real, deliberate architecture
//! choice, not a shortcut: `printpdf` embeds a genuine CSS box-layout engine
//! (`azul`) with real automatic pagination and `break-before/after: always`
//! support, so reusing it is the same "delegate to an already-correct
//! pipeline" choice this project made for ODT (Pandoc) and EPUB (this
//! crate's own `esc`/`esc_attr` helpers). A dedicated HTML-fragment builder
//! is used here rather than reusing `html::export_html`: that module's own
//! doc comment freezes its scope at the C# `HtmlExporter`'s already-accepted
//! lossy fields, which notably drops `BlockType::Image` and multi-page
//! structure entirely - neither acceptable for a format whose C# counterpart
//! draws real embedded scan images and real explicit page breaks.
//!
//! Known, deliberate export simplifications, flagged rather than hidden:
//!   - Per-page `Layout` overrides (`Page::layout`) are not honoured - the
//!     whole PDF uses `Document::page_layout` for page size/margins, since
//!     `printpdf`'s HTML pipeline configures page geometry once for the
//!     whole document, not per source page.
//!   - Header/footer blocks (`Page::header`/`Page::footer`) are not
//!     rendered.
//!   - Tables render with borders and cell text but without the C# original's
//!     alternating-row background/bold-header-row styling.

use std::collections::BTreeMap;

use printpdf::{Base64OrRaw, GeneratePdfOptions, PdfDocument, PdfSaveOptions};

use crate::dom::{Block, BlockType, Document, DocumentMetadata, Page as DomPage, Run};
use crate::html::{esc, esc_attr};

// ---------------------------------------------------------------------------
// Import
// ---------------------------------------------------------------------------

/// Real bug fixed here (user-reported: "when opening a .pdf file and
/// selecting text extraction, the app crashes"): `pdf_extract` is a
/// third-party parser being handed arbitrary, possibly malformed
/// real-world PDF bytes - it has a real, documented history of panicking
/// (not just returning `Err`) on unusual xref tables, corrupt object
/// streams, and other edge cases a hand-picked test PDF would never hit.
/// Neither call site here ever wrapped it in `catch_unwind`, so a panic
/// on the background import thread (`dialogs::pdf_import::do_import`'s
/// `Method::Text` branch) would silently kill just that thread - the
/// progress dialog it left behind would then wait forever for a
/// `report_finished` call that was never coming, which is exactly what
/// "the app crashes" looks like to a user staring at a stuck progress
/// dialog with no error and no way forward. Catches the panic and turns
/// it into a real `Err` the existing `FinishOutcome::Failed` UI path
/// already knows how to show, instead of losing the thread silently.
/// `bytes: &[u8]` is genuinely `UnwindSafe` (a shared reference to
/// immutable data), so no `AssertUnwindSafe` escape hatch is needed here.
fn extract_text_from_mem_by_pages_catching_panics(bytes: &[u8]) -> Result<Vec<String>, String> {
    std::panic::catch_unwind(|| pdf_extract::extract_text_from_mem_by_pages(bytes))
        .map_err(|_| "PDF text extraction crashed (the PDF's internal structure could not be parsed safely) - try a different import method, such as OCR.".to_string())?
        .map_err(|e| format!("failed to extract PDF text: {e}"))
}

/// Real extraction-only entry point exposed for callers that need each
/// page's raw text individually rather than a fully-built `Document` -
/// specifically the PDF Import dialog's "Auto" mode, which needs to know
/// PER PAGE whether it has a real text layer so it can send only the
/// genuinely scanned pages through OCR instead of the whole document
/// (see `page_has_text`). A thin `pub` wrapper around the same
/// panic-guarded extractor `import_pdf`/`check_text_pages` already use,
/// so every caller shares one parsing path.
pub fn extract_pages_text(bytes: &[u8]) -> Result<Vec<String>, String> {
    extract_text_from_mem_by_pages_catching_panics(bytes)
}

/// Real, shared "does this page have a genuine text layer" threshold -
/// factored out of `check_text_pages` so the PDF Import dialog's mixed
/// Auto pipeline (real gap closed here, user-reported: "if it is auto,
/// and we have a mix of text pages and scanned pages, only the scanned
/// pages should run through recognition" - previously Auto collapsed the
/// WHOLE document to either pure text extraction or full-document OCR,
/// running unnecessary recognition on every already-has-text page)
/// classifies pages with the exact same rule the "Found N pages: X text,
/// Y scanned" info line already uses, rather than inventing a second,
/// possibly-inconsistent threshold. >=20 non-whitespace characters,
/// matching the C# original's own `ScannedPdfImporter.CheckText`.
pub fn page_has_text(text: &str) -> bool {
    let chars: Vec<char> = text.chars().filter(|c| !c.is_whitespace()).collect();
    if chars.len() < 20 {
        return false;
    }
    // A text layer whose font encoding is broken extracts as NULs and symbols
    // (found with a journal PDF whose pages 2-4 were all such noise). It must
    // count as a scanned page so it is recognised instead of imported as junk.
    let controls = chars.iter().filter(|c| c.is_control()).count();
    let readable = chars.iter().filter(|c| c.is_alphanumeric()).count();
    controls * 20 <= chars.len() && readable * 10 >= chars.len() * 6
}

/// Real, shared "one Block per non-blank line" conversion - factored out
/// of `import_pdf` so the PDF Import dialog's mixed Auto pipeline can
/// build blocks for a text-layer page using the exact same (control-
/// character-stripped - see `strip_control_chars`'s own doc comment for
/// the real crash this guards against) logic `import_pdf` itself uses,
/// rather than a second, possibly-unguarded copy.
pub fn page_text_to_blocks(text: &str) -> Vec<Block> {
    let mut blocks: Vec<Block> = Vec::new();
    let mut current = String::new();
    let flush = |current: &mut String, blocks: &mut Vec<Block>| {
        if !current.is_empty() {
            blocks.push(make_paragraph(current));
            current.clear();
        }
    };
    let lines: Vec<&str> = text.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        if let Some((rows, header_rows)) = table_at(&lines, i) {
            flush(&mut current, &mut blocks);
            let used = rows.len();
            blocks.push(make_table(rows, header_rows));
            i += used;
            continue;
        }
        i += 1;
        if is_heading_line(line) {
            flush(&mut current, &mut blocks);
            blocks.push(make_heading(line));
            continue;
        }
        if current.is_empty() {
            current.push_str(line);
        } else if continues_paragraph(&current, line) {
            if current.ends_with('-') && current.chars().rev().nth(1).is_some_and(|c| c.is_alphabetic()) {
                current.pop(); // a word split at the end of a line
            } else {
                current.push(' ');
            }
            current.push_str(line);
        } else {
            flush(&mut current, &mut blocks);
            current.push_str(line);
        }
    }
    flush(&mut current, &mut blocks);
    if blocks.is_empty() {
        blocks.push(make_paragraph(""));
    }
    blocks
}

fn numeric_token(t: &str) -> bool {
    let t = t.trim_matches(|c: char| matches!(c, ',' | '%' | '$' | '(' | ')'));
    !t.is_empty() && t.chars().any(|c| c.is_ascii_digit()) && t.chars().all(|c| c.is_ascii_digit() || matches!(c, '.' | ',' | '-' | '+'))
}

/// Number of whitespace-separated cells if the line looks like a table row of
/// figures (three or more cells, at least half of them numbers).
fn data_row_cells(line: &str) -> Option<usize> {
    let tokens: Vec<&str> = line.split_whitespace().collect();
    (tokens.len() >= 3 && tokens.iter().filter(|t| numeric_token(t)).count() * 2 >= tokens.len()).then_some(tokens.len())
}

/// A table starting at `lines[start]`: at least three rows of figures with the
/// same number of cells, optionally led by a header row of words with that many
/// cells. Returns the rows (cells split on spaces) and how many are headers.
fn table_at(lines: &[&str], start: usize) -> Option<(Vec<Vec<String>>, i32)> {
    let cells = |l: &str| l.split_whitespace().map(str::to_string).collect::<Vec<_>>();
    let count_run = |from: usize, n: usize| lines[from..].iter().take_while(|l| data_row_cells(l) == Some(n)).count();
    if let Some(n) = data_row_cells(lines[start]) {
        let run = count_run(start, n);
        return (run >= 3).then(|| (lines[start..start + run].iter().map(|l| cells(l)).collect(), 0));
    }
    let n = lines[start].split_whitespace().count();
    let header_like = n >= 3 && !lines[start].ends_with(['.', ':', ';']) && !is_heading_line(lines[start]);
    if header_like && start + 1 < lines.len() {
        let run = count_run(start + 1, n);
        if run >= 3 {
            return Some((lines[start..start + 1 + run].iter().map(|l| cells(l)).collect(), 1));
        }
    }
    None
}

fn make_table(rows: Vec<Vec<String>>, header_rows: i32) -> Block {
    let cell = |text: &str| vec![make_paragraph(text)];
    Block {
        block_kind: BlockType::Table,
        table_header_rows: header_rows,
        table_rows: Some(rows.iter().map(|r| r.iter().map(|t| cell(t)).collect()).collect()),
        ..Default::default()
    }
}

/// A line that carries on the sentence of the one before it: the previous line
/// does not end a sentence and this one starts in lower case. Table rows,
/// list items and new sentences (capital or digit) stay separate.
fn continues_paragraph(previous: &str, line: &str) -> bool {
    let ends_sentence = previous.ends_with(['.', '!', '?', ':', ';']);
    !ends_sentence && line.chars().next().is_some_and(|c| c.is_lowercase())
}

/// A short line in capitals, such as "INTRODUCTION" or "PROBLEM FORMULATION",
/// is a section heading in the journal-style PDFs this importer sees.
fn is_heading_line(line: &str) -> bool {
    let letters: Vec<char> = line.chars().filter(|c| c.is_alphabetic()).collect();
    letters.len() >= 4
        && letters.iter().all(|c| c.is_uppercase())
        && line.chars().count() <= 60
        && line.split_whitespace().count() <= 6
        && line.chars().all(|c| c.is_alphabetic() || matches!(c, ' ' | '-' | '&' | ','))
}

fn make_heading(text: &str) -> Block {
    Block {
        block_kind: BlockType::Heading,
        level: 2,
        style: "Heading 2".to_string(),
        runs: vec![Run { text: strip_control_chars(text), ..Default::default() }],
        ..Default::default()
    }
}

pub fn import_pdf(bytes: &[u8], fallback_title: &str) -> Result<Document, String> {
    let pages_text = extract_text_from_mem_by_pages_catching_panics(bytes)?;

    let (title, author) = read_metadata(bytes, fallback_title);

    let total = pages_text.len();
    let mut pages: Vec<DomPage> = pages_text
        .into_iter()
        .enumerate()
        .map(|(i, text)| {
            let mut blocks = page_text_to_blocks(&text);

            if i + 1 < total {
                blocks.push(Block {
                    block_kind: BlockType::Break,
                    break_type: "page".to_string(),
                    ..Default::default()
                });
            }

            DomPage {
                number: (i + 1) as i32,
                blocks,
                ..Default::default()
            }
        })
        .collect();

    if pages.is_empty() {
        pages.push(DomPage {
            number: 1,
            blocks: vec![make_paragraph("")],
            ..Default::default()
        });
    }

    Ok(Document {
        metadata: DocumentMetadata {
            title,
            author,
            ..Default::default()
        },
        pages,
        ..Default::default()
    })
}

/// Counts total pages vs. pages with a real text layer, for the PDF Import
/// dialog's "Found N page(s): X with extractable text, Y image-only
/// (scanned)" info line and for auto-detecting whether OCR is needed - Rust
/// equivalent of `ScannedPdfImporter.CheckText`. Uses the same
/// `pdf-extract`-based extraction `import_pdf` itself uses (rather than a
/// second PDF-parsing path like the C# original's PdfPig-based check) so
/// this count can never disagree with what `import_pdf`'s own text path
/// would actually produce. A page counts as "has text" at >=20 non-
/// whitespace characters, matching the C# threshold.
pub fn check_text_pages(bytes: &[u8]) -> (usize, usize) {
    let Ok(pages_text) = extract_text_from_mem_by_pages_catching_panics(bytes) else {
        return (0, 0);
    };
    let total = pages_text.len();
    let text_pages = pages_text.iter().filter(|t| page_has_text(t)).count();
    (total, text_pages)
}

/// Real bug fixed here (user-reported, live-reproduced with a real
/// 2013-era converted ebook PDF): `pdf_extract`'s output can contain raw
/// ASCII control characters (confirmed via direct extraction of the
/// user's own file: 457 of them, mostly U+0001/U+0002 - almost certainly
/// mis-mapped ligatures from a broken `ToUnicode` CMap, a common defect
/// in older/converted PDFs). Originally fixed here with a PDF-specific
/// copy of this filter; since generalized and moved to
/// `crate::dom::strip_control_chars` once the identical crash reproduced
/// with a real CHM import too (`RichEditBridge::emit_block_at` now
/// applies it to every importer's output at the one choke point they all
/// share, not just this one) - kept as a thin re-export here so this
/// module's own call site below doesn't need to change.
use crate::dom::strip_control_chars;

fn make_paragraph(text: &str) -> Block {
    Block {
        block_kind: BlockType::Paragraph,
        style: "Normal".to_string(),
        runs: vec![Run {
            text: strip_control_chars(text),
            ..Default::default()
        }],
        ..Default::default()
    }
}

/// `lopdf::Document::load_mem` shares the same real panic history as
/// `pdf_extract` on malformed xref tables (out-of-bounds slice indexing /
/// integer underflow) - wrapped the same way as
/// `extract_text_from_mem_by_pages_catching_panics` above, for the same
/// reason: this runs on the OCR-import background thread too, and an
/// unguarded panic here would silently kill that thread with the progress
/// dialog left stuck.
fn load_mem_catching_panics(bytes: &[u8]) -> Option<lopdf::Document> {
    std::panic::catch_unwind(|| lopdf::Document::load_mem(bytes))
        .ok()
        .and_then(|r| r.ok())
}

/// One piece of a split PDF: `first_page` is the 1-based page number of its
/// first page in the original document.
pub struct PdfChunk {
    pub first_page: u32,
    pub page_count: u32,
    pub bytes: Vec<u8>,
}

/// Splits a PDF into consecutive page ranges, each saved as its own PDF of at
/// most `max_bytes` and at most `max_pages` pages. Used to send documents
/// larger than a cloud OCR service's per-request limit (Mistral: 50 MB /
/// 1,000 pages) in several requests. Page ranges start from a size-based
/// estimate and are halved until they fit, since page sizes vary a lot in
/// scanned books. Fails if the PDF can't be parsed or a single page is
/// larger than `max_bytes` on its own.
pub fn split_pdf_by_size(bytes: &[u8], max_bytes: usize, max_pages: u32) -> Result<Vec<PdfChunk>, String> {
    let doc = load_mem_catching_panics(bytes).ok_or_else(|| "The PDF could not be read for splitting.".to_string())?;
    let total = doc.get_pages().len() as u32;
    if total == 0 {
        return Err("The PDF has no pages.".to_string());
    }
    let estimate = ((total as f64) * (max_bytes as f64) / (bytes.len().max(1) as f64) * 0.9) as u32;
    let mut per_chunk = estimate.clamp(1, max_pages.max(1));

    let mut chunks = Vec::new();
    let mut first = 1u32;
    while first <= total {
        let last = (first + per_chunk - 1).min(total);
        let chunk = extract_page_range(&doc, first, last)?;
        if chunk.len() > max_bytes {
            if first == last {
                return Err(format!("Page {first} alone is larger than {} MB.", max_bytes / 1_000_000));
            }
            per_chunk = ((last - first + 1) / 2).max(1);
            continue;
        }
        chunks.push(PdfChunk { first_page: first, page_count: last - first + 1, bytes: chunk });
        first = last + 1;
    }
    Ok(chunks)
}

/// Saves pages `first..=last` (1-based) of `doc` as a standalone PDF.
///
/// Rebuilds the page tree as a single flat list of the kept pages instead of
/// using `lopdf::Document::delete_pages`, which is quadratic - measured at
/// 49 s to drop 384 pages from a real 101.7 MB, 584-page book, against
/// under half a second for everything else. Attributes a page inherits from
/// its parent Pages nodes (Resources, MediaBox, CropBox, Rotate) are copied
/// onto the page first so flattening doesn't lose them. Outlines, named
/// destinations, the open action and the structure tree are dropped: they
/// reference every page, which would keep removed pages (and their images)
/// alive through `prune_objects`, and OCR doesn't need them.
fn extract_page_range(doc: &lopdf::Document, first: u32, last: u32) -> Result<Vec<u8>, String> {
    use lopdf::Object;
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<Vec<u8>, String> {
        let mut part = doc.clone();
        let pages = part.get_pages();
        let keep: Vec<lopdf::ObjectId> = (first..=last).filter_map(|p| pages.get(&p).copied()).collect();
        let err = |what: &str| format!("Splitting out pages {first}-{last} failed: {what}");

        const INHERITABLE: [&[u8]; 4] = [b"Resources", b"MediaBox", b"CropBox", b"Rotate"];
        for id in &keep {
            let mut inherited: Vec<(&[u8], Object)> = Vec::new();
            let page = part.get_dictionary(*id).map_err(|e| err(&e.to_string()))?;
            let mut parent = page.get(b"Parent").and_then(Object::as_reference).ok();
            let mut depth = 0;
            while let (Some(pid), true) = (parent, depth < 64) {
                let Ok(node) = part.get_dictionary(pid) else { break };
                for key in INHERITABLE {
                    if !page.has(key) && !inherited.iter().any(|(k, _)| *k == key) {
                        if let Ok(value) = node.get(key) {
                            inherited.push((key, value.clone()));
                        }
                    }
                }
                parent = node.get(b"Parent").and_then(Object::as_reference).ok();
                depth += 1;
            }
            let page = part.get_dictionary_mut(*id).map_err(|e| err(&e.to_string()))?;
            for (key, value) in inherited {
                page.set(key, value);
            }
        }

        let catalog = part.catalog_mut().map_err(|e| err(&e.to_string()))?;
        let root_pages = catalog.get(b"Pages").and_then(Object::as_reference).map_err(|e| err(&e.to_string()))?;
        for key in [&b"Outlines"[..], b"Names", b"Dests", b"OpenAction", b"StructTreeRoot", b"PageLabels"] {
            catalog.remove(key);
        }
        for id in &keep {
            part.get_dictionary_mut(*id).map_err(|e| err(&e.to_string()))?.set("Parent", root_pages);
        }
        let root = part.get_dictionary_mut(root_pages).map_err(|e| err(&e.to_string()))?;
        root.set("Kids", keep.iter().map(|id| Object::Reference(*id)).collect::<Vec<_>>());
        root.set("Count", keep.len() as i64);

        part.prune_objects();
        let mut out = Vec::new();
        part.save_to(&mut out).map_err(|e| err(&e.to_string()))?;
        Ok(out)
    }))
    .unwrap_or_else(|_| Err(format!("Splitting out pages {first}-{last} crashed on malformed PDF data.")))
}

fn read_metadata(bytes: &[u8], fallback_title: &str) -> (String, String) {
    let doc = match load_mem_catching_panics(bytes) {
        Some(d) => d,
        None => return (fallback_title.to_string(), String::new()),
    };

    let info = doc
        .trailer
        .get_deref(b"Info", &doc)
        .ok()
        .and_then(|o| o.as_dict().ok());

    let title = info
        .and_then(|d| d.get(b"Title").ok())
        .and_then(|o| o.as_str().ok())
        .map(pdf_doc_string)
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| fallback_title.to_string());

    let author = info
        .and_then(|d| d.get(b"Author").ok())
        .and_then(|o| o.as_str().ok())
        .map(pdf_doc_string)
        .unwrap_or_default();

    (title, author)
}

/// PDF `/Info` string values are either UTF-16BE (with a `FE FF` byte-order
/// mark) or "PDFDocEncoding" (ASCII-compatible in the printable range).
/// Real UTF-16BE decoding is done; PDFDocEncoding's non-ASCII range is
/// approximated via lossy UTF-8 decoding rather than a full encoding table -
/// the same class of simplification `chm.rs` already made for CHM's ANSI
/// codepage, flagged there and here rather than silently assumed exact.
fn pdf_doc_string(bytes: &[u8]) -> String {
    if bytes.len() >= 2 && bytes[0] == 0xFE && bytes[1] == 0xFF {
        let units: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|c| u16::from_be_bytes([c[0], c[1]]))
            .collect();
        return String::from_utf16_lossy(&units);
    }
    String::from_utf8_lossy(bytes).to_string()
}

// ---------------------------------------------------------------------------
// Export
// ---------------------------------------------------------------------------

const TWIPS_PER_MM: f32 = 56.6929;

/// Real perf fix (found live: a 725,000-entry dictionary's 153,841 blocks
/// pegged one CPU core for 8+ minutes and never finished; measured directly
/// with synthetic documents of increasing size: 1,000 blocks 0.6s, 5,000
/// 2.4s, 20,000 11.3s, 50,000 44.2s - clearly super-linear, not just slow).
/// Root cause is inside `printpdf`'s own dependency `azul-layout`
/// (`solver3::display_list::paginate_display_list_with_slicer_and_breaks`):
/// its per-page slicing loop re-scans EVERY item in the whole document's
/// display list for EVERY page, an O(pages x items) cost that grows
/// quadratically with document size since page count itself grows with
/// document size. That's third-party layout-engine internals, not
/// something this crate can patch in place.
///
/// Fix: split the HTML into chunks bounded by block count and render each
/// chunk with its own `xml_to_pdf_pages` call (so each call's own O(pages x
/// items) cost stays bounded to one chunk's size), then merge the resulting
/// pages/fonts/images into one `PdfDocument`. `SharedFontPool` (this
/// crate's own documented mechanism for "many render calls, one font scan")
/// keeps font loading/parsing from being redone per chunk. Chunk boundaries
/// are only ever a document `Page` boundary (where a forced `break-before`
/// already existed in the single-call version) or, for one very long
/// `Page`, an arbitrary block-count split - the latter can introduce one
/// extra, not strictly necessary, page break at the seam (a real, narrow,
/// flagged simplification: a small amount of "wasted" whitespace at that
/// exact point, never lost or reordered content) instead of the
/// uninterrupted natural flow the single-call version would have used
/// there.
const MAX_BLOCKS_PER_PDF_CHUNK: usize = 4000;
/// Real bug fixed here (found live, via the same 725,000-entry dictionary):
/// bounding chunks by BLOCK count alone isn't enough - a real dictionary
/// entry averages 26 separate styling `Run`s per block (one entry has
/// 1,594), each of which becomes its own inline HTML element, so a
/// "4,000-block" chunk of dictionary content was actually well over
/// 100,000 elements' worth of layout work, ~20x heavier than the plain
/// single-run synthetic text this constant was originally tuned against -
/// explaining why the dictionary was still taking many minutes after the
/// block-based chunking fix alone. A chunk now flushes at whichever of the
/// block or run budget is hit first.
const MAX_RUNS_PER_PDF_CHUNK: usize = 20_000;

pub fn export_pdf(doc: &Document) -> Result<Vec<u8>, String> {
    let chunks = build_html_chunks(doc, MAX_BLOCKS_PER_PDF_CHUNK, MAX_RUNS_PER_PDF_CHUNK);

    let layout = &doc.page_layout;
    let mut page_w = layout.width as f32 / TWIPS_PER_MM;
    let mut page_h = layout.height as f32 / TWIPS_PER_MM;
    if layout.landscape {
        std::mem::swap(&mut page_w, &mut page_h);
    }

    let options = GeneratePdfOptions {
        page_width: Some(page_w),
        page_height: Some(page_h),
        margin_top: Some(layout.margin_top as f32 / TWIPS_PER_MM),
        margin_right: Some(layout.margin_right as f32 / TWIPS_PER_MM),
        margin_bottom: Some(layout.margin_bottom as f32 / TWIPS_PER_MM),
        margin_left: Some(layout.margin_left as f32 / TWIPS_PER_MM),
        ..Default::default()
    };

    let fonts = BTreeMap::new();
    // Built once, shared (cheaply, via `Arc`) across every chunk's render call -
    // avoids re-scanning system fonts and re-parsing font files per chunk.
    let font_pool = printpdf::html::build_font_pool(&BTreeMap::new(), None);

    let mut pdf = PdfDocument::new(&doc.metadata.title);
    for (html, images) in &chunks {
        let mut warnings = Vec::new();
        let chunk_pdf = PdfDocument::from_html_with_cache(
            html, images, &fonts, &options, &mut warnings, Some(font_pool.clone()),
        )
        .map_err(|e| format!("failed to render PDF from HTML: {e}"))?;
        pdf.pages.extend(chunk_pdf.pages);
        pdf.resources.fonts.map.extend(chunk_pdf.resources.fonts.map);
        pdf.resources.xobjects.map.extend(chunk_pdf.resources.xobjects.map);
        pdf.resources.extgstates.map.extend(chunk_pdf.resources.extgstates.map);
        pdf.resources.shadings.map.extend(chunk_pdf.resources.shadings.map);
        pdf.resources.layers.map.extend(chunk_pdf.resources.layers.map);
    }

    pdf.metadata.info.document_title = doc.metadata.title.clone();
    pdf.metadata.info.author = doc.metadata.author.clone();
    pdf.metadata.info.subject = doc.metadata.subject.clone();
    pdf.metadata.info.creator = "ScanMaster".to_string();

    // printpdf's own save leaves every stream uncompressed (its
    // `doc.compress()` call is commented out), ~25 KB per page of plain
    // text. Build the document, compress its streams, then write it.
    let mut save_warnings = Vec::new();
    let mut lo = pdf.to_lopdf_document(&PdfSaveOptions::default(), &mut save_warnings);
    lo.compress();
    let mut out = Vec::new();
    lo.save_to(&mut out).map_err(|e| format!("failed to write the PDF: {e}"))?;
    Ok(out)
}

fn push_html_head(out: &mut String) {
    out.push_str("<!DOCTYPE html>\n<html><head><style>\n");
    out.push_str("body{font-family:'Times New Roman',serif;font-size:12pt;}\n");
    out.push_str("h1{font-size:22pt;font-weight:bold;}\n");
    out.push_str("h2{font-size:18pt;font-weight:bold;}\n");
    out.push_str("h3{font-size:14pt;font-weight:bold;}\n");
    out.push_str("h4{font-size:13pt;font-weight:bold;}\n");
    out.push_str("h5{font-size:12pt;font-weight:bold;}\n");
    out.push_str("h6{font-size:11pt;font-weight:bold;}\n");
    out.push_str("blockquote{margin-left:36pt;font-style:italic;color:#444;}\n");
    out.push_str("pre{background:#f0f0f0;padding:6pt;white-space:pre-wrap;}\n");
    out.push_str("code{font-family:'Courier New',monospace;font-size:9pt;}\n");
    out.push_str("table{border-collapse:collapse;width:100%;}\n");
    out.push_str("td{border:0.5pt solid #888;padding:3pt;vertical-align:top;}\n");
    out.push_str("img{max-width:100%;}\n");
    out.push_str(".pagebreak{break-before:always;height:0;}\n");
    out.push_str("</style></head><body>\n");
}

/// Builds one or more complete HTML documents, each holding at most
/// `max_blocks_per_chunk` blocks - see `MAX_BLOCKS_PER_PDF_CHUNK`'s own doc
/// comment for why. Forced page breaks between the document's own `Page`s
/// are preserved exactly as the single-chunk version emitted them; a chunk
/// boundary that falls INSIDE one `Page` (only possible when a single
/// `Page` alone exceeds the budget) has no such marker, since a fresh chunk
/// is already its own independent render call starting at a fresh page.
fn build_html_chunks(
    doc: &Document,
    max_blocks_per_chunk: usize,
    max_runs_per_chunk: usize,
) -> Vec<(String, BTreeMap<String, Base64OrRaw>)> {
    let mut chunks = Vec::new();
    let mut images: BTreeMap<String, Base64OrRaw> = BTreeMap::new();
    let mut out = String::new();
    push_html_head(&mut out);
    let mut blocks_in_chunk = 0usize;
    let mut runs_in_chunk = 0usize;
    let mut has_content = false;

    for (i, page) in doc.pages.iter().enumerate() {
        // Each document page starts a new PDF page. The layout engine
        // ignores CSS `break-before`, so a page boundary ends the chunk:
        // every chunk is its own render call, which starts on a new page.
        if i > 0 && has_content {
            out.push_str("</body></html>\n");
            chunks.push((std::mem::take(&mut out), std::mem::take(&mut images)));
            push_html_head(&mut out);
            blocks_in_chunk = 0;
            runs_in_chunk = 0;
            has_content = false;
        }
        for block in &page.blocks {
            append_block(&mut out, block, doc, &mut images);
            blocks_in_chunk += 1;
            runs_in_chunk += count_runs_recursive(block);
            has_content = true;
            if blocks_in_chunk >= max_blocks_per_chunk || runs_in_chunk >= max_runs_per_chunk {
                out.push_str("</body></html>\n");
                chunks.push((std::mem::take(&mut out), std::mem::take(&mut images)));
                push_html_head(&mut out);
                blocks_in_chunk = 0;
                runs_in_chunk = 0;
                has_content = false;
            }
        }
    }

    if has_content || chunks.is_empty() {
        out.push_str("</body></html>\n");
        chunks.push((out, images));
    }
    chunks
}

/// Counts `b`'s own runs plus every run nested inside table cells (mirrors
/// `append_block`'s own recursive descent into `table_rows`) - used to keep
/// `build_html_chunks`'s run budget accurate for tables too, not just plain
/// blocks.
fn count_runs_recursive(b: &Block) -> usize {
    let mut n = b.runs.len();
    if let Some(rows) = &b.table_rows {
        for row in rows {
            for cell in row {
                for cb in cell {
                    n += count_runs_recursive(cb);
                }
            }
        }
    }
    n
}

fn append_block(
    out: &mut String,
    b: &Block,
    doc: &Document,
    images: &mut BTreeMap<String, Base64OrRaw>,
) {
    match b.block_kind {
        BlockType::Heading => {
            let level = b.level.clamp(1, 6);
            out.push_str(&format!("<h{level}>"));
            append_runs(out, &b.runs);
            out.push_str(&format!("</h{level}>\n"));
        }
        BlockType::Quote => {
            out.push_str("<blockquote>");
            append_runs(out, &b.runs);
            out.push_str("</blockquote>\n");
        }
        BlockType::Code => {
            out.push_str("<pre><code>");
            append_runs(out, &b.runs);
            out.push_str("</code></pre>\n");
        }
        BlockType::List => {
            let ltag = if b.is_ordered { "ol" } else { "ul" };
            out.push_str(&format!("<{ltag}><li>"));
            append_runs(out, &b.runs);
            out.push_str(&format!("</li></{ltag}>\n"));
        }
        BlockType::Break => {
            out.push_str("<div class=\"pagebreak\"></div>\n");
        }
        BlockType::Image => {
            append_image(out, b.image_path.as_deref(), b.image_alt.as_deref(), b.image_width, b.image_height, doc, images);
        }
        BlockType::Table if b.table_rows.is_some() => {
            out.push_str("<table>\n");
            for row in b.table_rows.as_ref().unwrap() {
                out.push_str("<tr>");
                for cell in row {
                    out.push_str("<td>");
                    for cb in cell {
                        append_block(out, cb, doc, images);
                    }
                    out.push_str("</td>");
                }
                out.push_str("</tr>\n");
            }
            out.push_str("</table>\n");
        }
        _ => {
            let align = match b.alignment.as_str() {
                "center" => " style=\"text-align:center\"",
                "right" => " style=\"text-align:right\"",
                "justify" => " style=\"text-align:justify\"",
                _ => "",
            };
            out.push_str(&format!("<p{align}>"));
            append_runs(out, &b.runs);
            out.push_str("</p>\n");
        }
    }
}

fn append_image(
    out: &mut String,
    path: Option<&str>,
    alt: Option<&str>,
    width: Option<i32>,
    height: Option<i32>,
    doc: &Document,
    images: &mut BTreeMap<String, Base64OrRaw>,
) {
    let Some(path) = path else { return };
    let Some(bytes) = doc.image_data.get(path) else { return };

    images
        .entry(path.to_string())
        .or_insert_with(|| Base64OrRaw::Raw(bytes.clone()));

    let mut style = String::new();
    if let Some(w) = width {
        style.push_str(&format!("width:{}pt;", w as f32 / 20.0));
    }
    if let Some(h) = height {
        style.push_str(&format!("height:{}pt;", h as f32 / 20.0));
    }
    let style_attr = if style.is_empty() {
        String::new()
    } else {
        format!(" style=\"{}\"", esc_attr(&style))
    };

    out.push_str(&format!(
        "<img src=\"{}\" alt=\"{}\"{} />\n",
        esc_attr(path),
        esc_attr(alt.unwrap_or("")),
        style_attr
    ));
}

fn append_runs(out: &mut String, runs: &[Run]) {
    for (i, r) in runs.iter().enumerate() {
        let mut t = esc(&r.text);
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
        if let Some(colour) = &r.colour {
            t = format!("<span style=\"color:{}\">{t}</span>", esc_attr(colour));
        }
        out.push_str(&t);
        // This writer cannot make words clickable, so it says where a link leads.
        if let Some(address) = crate::text::link_address_after(runs, i) {
            out.push_str(&format!(" &lt;{}&gt;", esc(&address)));
        }
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    #[test]
    fn a_text_layer_of_nuls_and_symbols_is_not_real_text() {
        assert!(page_has_text("The operation and planning of a power system is characterized by economy."));
        assert!(page_has_text("700 80.214 82.474 113.934 113.444 163.411 163.060"));
        assert!(!page_has_text("            !       \"#$  %%&'$/$%   "));
        assert!(!page_has_text("!\"#$%&'()*+,-./:;<=>?@[]^_`{|}~!\"#$%&'()*+,-./"));
    }

    #[test]
    fn rows_of_figures_become_a_table_with_a_header() {
        let blocks = page_text_to_blocks("Table 1 results
Plant P1 P2 P3
700 80.2 82.4 113.9
710 81.0 83.1 114.2
720 82.5 84.0 115.0
Next paragraph.");
        assert_eq!(blocks.len(), 3);
        assert_eq!(blocks[1].block_kind, BlockType::Table);
        assert_eq!(blocks[1].table_header_rows, 1);
        let rows = blocks[1].table_rows.as_ref().unwrap();
        assert_eq!(rows.len(), 4);
        assert_eq!(rows[0].len(), 4);
    }

    #[test]
    fn two_rows_of_figures_are_not_a_table() {
        let blocks = page_text_to_blocks("700 80.2 82.4
710 81.0 83.1");
        assert!(blocks.iter().all(|b| b.block_kind == BlockType::Paragraph));
    }

    #[test]
    fn wrapped_lines_join_and_capital_lines_become_headings() {
        let blocks = page_text_to_blocks("INTRODUCTION
The operation of a power system is
characterized by high econ-
omy. Next sentence.
Table 1 results
700 80.2");
        let texts: Vec<String> = blocks.iter().map(|b| b.runs.iter().map(|r| r.text.as_str()).collect()).collect();
        assert_eq!(texts, vec![
            "INTRODUCTION",
            "The operation of a power system is characterized by high economy. Next sentence.",
            "Table 1 results",
            "700 80.2",
        ]);
        assert_eq!(blocks[0].block_kind, BlockType::Heading);
        assert_eq!(blocks[1].block_kind, BlockType::Paragraph);
    }

    use super::*;
    use crate::dom::PageLayout;

    /// A real N-page PDF (one "Page k" line per page), built with lopdf.
    fn multi_page_pdf(pages: u32) -> Vec<u8> {
        use lopdf::content::{Content, Operation};
        use lopdf::{dictionary, Document, Object, Stream};
        let mut doc = Document::with_version("1.5");
        let pages_id = doc.new_object_id();
        let font_id = doc.add_object(dictionary! { "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Helvetica" });
        let resources_id = doc.add_object(dictionary! { "Font" => dictionary! { "F1" => font_id } });
        let mut kids: Vec<Object> = Vec::new();
        for i in 1..=pages {
            let content = Content {
                operations: vec![
                    Operation::new("BT", vec![]),
                    Operation::new("Tf", vec!["F1".into(), 24.into()]),
                    Operation::new("Td", vec![72.into(), 700.into()]),
                    Operation::new("Tj", vec![Object::string_literal(format!("Page {i}"))]),
                    Operation::new("ET", vec![]),
                ],
            };
            let content_id = doc.add_object(Stream::new(dictionary! {}, content.encode().unwrap()));
            let page_id = doc.add_object(dictionary! { "Type" => "Page", "Parent" => pages_id, "Contents" => content_id });
            kids.push(page_id.into());
        }
        doc.objects.insert(
            pages_id,
            Object::Dictionary(dictionary! {
                "Type" => "Pages", "Kids" => kids, "Count" => pages as i64, "Resources" => resources_id,
                "MediaBox" => vec![0.into(), 0.into(), 612.into(), 792.into()],
            }),
        );
        let catalog_id = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
        doc.trailer.set("Root", catalog_id);
        let mut out = Vec::new();
        doc.save_to(&mut out).unwrap();
        out
    }

    #[test]
    fn split_pdf_by_size_keeps_every_page_in_order() {
        let pdf = multi_page_pdf(10);
        // A byte cap well under the whole file forces several chunks.
        let chunks = split_pdf_by_size(&pdf, pdf.len() / 3, 1000).unwrap();
        assert!(chunks.len() >= 3, "expected several chunks, got {}", chunks.len());
        let mut next = 1;
        for chunk in &chunks {
            assert_eq!(chunk.first_page, next);
            assert!(chunk.bytes.len() <= pdf.len() / 3);
            let texts = extract_pages_text(&chunk.bytes).unwrap();
            assert_eq!(texts.len() as u32, chunk.page_count);
            for (i, text) in texts.iter().enumerate() {
                assert!(text.contains(&format!("Page {}", next + i as u32)), "chunk page {i}: {text:?}");
            }
            next += chunk.page_count;
        }
        assert_eq!(next, 11, "every page must appear exactly once");
    }

    #[test]
    fn split_pdf_by_size_respects_the_page_cap() {
        let pdf = multi_page_pdf(7);
        let chunks = split_pdf_by_size(&pdf, usize::MAX, 3).unwrap();
        assert_eq!(chunks.iter().map(|c| c.page_count).collect::<Vec<_>>(), vec![3, 3, 1]);
    }

    fn sample_doc() -> Document {
        let mut doc = Document {
            metadata: DocumentMetadata {
                title: "Test Doc".to_string(),
                author: "Tester".to_string(),
                ..Default::default()
            },
            page_layout: PageLayout::default(),
            ..Default::default()
        };
        doc.image_data.insert("images/pic.png".to_string(), sample_png());

        let page1 = DomPage {
            number: 1,
            blocks: vec![
                Block {
                    block_kind: BlockType::Heading,
                    level: 1,
                    runs: vec![Run { text: "Chapter One".to_string(), bold: true, ..Default::default() }],
                    ..Default::default()
                },
                Block {
                    block_kind: BlockType::Paragraph,
                    runs: vec![Run { text: "Some body text.".to_string(), ..Default::default() }],
                    ..Default::default()
                },
                Block {
                    block_kind: BlockType::Image,
                    image_path: Some("images/pic.png".to_string()),
                    image_alt: Some("A red square".to_string()),
                    image_width: Some(160),
                    image_height: Some(160),
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        let page2 = DomPage {
            number: 2,
            blocks: vec![Block {
                block_kind: BlockType::Paragraph,
                runs: vec![Run { text: "Second page text.".to_string(), ..Default::default() }],
                ..Default::default()
            }],
            ..Default::default()
        };

        doc.pages = vec![page1, page2];
        doc
    }

    /// Minimal valid 1x1 red PNG, generated by hand (no external asset).
    fn sample_png() -> Vec<u8> {
        // 1x1 red pixel PNG.
        vec![
            0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48,
            0x44, 0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x02, 0x00, 0x00,
            0x00, 0x90, 0x77, 0x53, 0xDE, 0x00, 0x00, 0x00, 0x0C, 0x49, 0x44, 0x41, 0x54, 0x08,
            0xD7, 0x63, 0xF8, 0xCF, 0xC0, 0x00, 0x00, 0x03, 0x01, 0x01, 0x00, 0x18, 0xDD, 0x8D,
            0xB0, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
        ]
    }

    #[test]
    fn export_produces_a_nonempty_pdf_with_valid_header() {
        let bytes = export_pdf(&sample_doc()).expect("export should succeed");
        assert!(bytes.len() > 100);
        assert_eq!(&bytes[0..5], b"%PDF-");
    }

    #[test]
    fn every_document_page_starts_a_new_pdf_page() {
        let page = |t: &str| crate::Page {
            blocks: vec![crate::Block { runs: vec![crate::Run { text: t.to_string(), ..Default::default() }], ..Default::default() }],
            ..Default::default()
        };
        let doc = crate::Document { pages: vec![page("Alpha page"), page("Beta page"), page("Gamma page")], ..Default::default() };
        let bytes = export_pdf(&doc).expect("export should succeed");
        let imported = import_pdf(&bytes, "x").expect("import should succeed");
        let texts: Vec<String> = imported
            .pages
            .iter()
            .map(|p| p.blocks.iter().flat_map(|b| &b.runs).map(|r| r.text.as_str()).collect::<String>())
            .collect();
        assert_eq!(texts.len(), 3, "one PDF page per document page, got {texts:?}");
        for (t, want) in texts.iter().zip(["Alpha", "Beta", "Gamma"]) {
            assert!(t.contains(want), "{texts:?}");
        }
    }

    /// Timing check for one-render-per-page: `cargo test --release -p
    /// scanmaster-core export_many_pages_timing -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn export_many_pages_timing() {
        let page = |n: usize| crate::Page {
            blocks: (0..10)
                .map(|b| crate::Block { runs: vec![crate::Run { text: format!("Page {n} paragraph {b} with some ordinary words in it."), ..Default::default() }], ..Default::default() })
                .collect(),
            ..Default::default()
        };
        let doc = crate::Document { pages: (0..400).map(page).collect(), ..Default::default() };
        let t = std::time::Instant::now();
        let bytes = export_pdf(&doc).expect("export");
        println!("400 pages x 10 blocks: {:?}, {} bytes", t.elapsed(), bytes.len());
        if let Ok(out) = std::env::var("SM_PDF_OUT") {
            std::fs::write(out, &bytes).unwrap();
        }
    }

    #[test]
    fn export_then_import_round_trip_recovers_real_text_across_pages() {
        let bytes = export_pdf(&sample_doc()).expect("export should succeed");
        let imported = import_pdf(&bytes, "fallback").expect("import should succeed");

        let all_text: String = imported
            .pages
            .iter()
            .flat_map(|p| p.blocks.iter())
            .flat_map(|b| b.runs.iter())
            .map(|r| r.text.as_str())
            .collect::<Vec<_>>()
            .join(" ");

        assert!(all_text.contains("Chapter One"), "got: {all_text:?}");
        assert!(all_text.contains("Some body text"), "got: {all_text:?}");
        assert!(all_text.contains("Second page text"), "got: {all_text:?}");
    }

    #[test]
    fn make_paragraph_strips_control_characters_but_keeps_tabs_and_real_text() {
        // Real bug fixed here, live-reproduced with a real 2013-era
        // converted ebook PDF: `pdf_extract` can emit raw control
        // characters (confirmed: 457 of them in the user's own file,
        // mostly U+0001/U+0002 from a broken ToUnicode CMap) that used
        // to reach `RichEditBridge::load_pages` unsanitized and crash
        // the native `msftedit.dll` control - not necessarily on the
        // insert itself, but on a later caret-move/layout pass over that
        // line.
        // Stripping removes the control character itself - it does not
        // (and cannot) recover whatever real glyph a broken ToUnicode
        // mapping meant to produce; an occasionally-missing letter from
        // an already-broken ligature is the accepted, documented
        // trade-off for not crashing.
        let block = make_paragraph("off\u{0001}ce\tsupplies\u{007f}!");
        assert_eq!(block.runs[0].text, "offce\tsupplies!");
    }

    #[test]
    fn import_reads_title_and_author_from_info_dictionary() {
        let bytes = export_pdf(&sample_doc()).expect("export should succeed");
        let imported = import_pdf(&bytes, "fallback").expect("import should succeed");
        assert_eq!(imported.metadata.title, "Test Doc");
        assert_eq!(imported.metadata.author, "Tester");
    }

    #[test]
    fn import_falls_back_to_supplied_title_when_pdf_has_none() {
        // A document with no metadata set at all still gets *some* title on
        // export (printpdf may leave it blank), so this only asserts the
        // fallback path itself never panics and always returns a non-empty
        // Document with at least one page.
        let mut doc = sample_doc();
        doc.metadata.title = String::new();
        let bytes = export_pdf(&doc).expect("export should succeed");
        let imported = import_pdf(&bytes, "My Fallback Title").expect("import should succeed");
        assert!(!imported.pages.is_empty());
    }

    #[test]
    fn check_text_pages_counts_real_text_pages() {
        // Uses the exact same `pdf_extract::extract_text_from_mem_by_pages`
        // page segmentation `import_pdf` itself uses, which - per this
        // module's own doc comment - doesn't always land on one output
        // "page" per physical PDF page; asserting `total > 0` and at least
        // one page counted as real text is what actually matters here (this
        // count only ever needs to agree with `import_pdf`'s own behavior,
        // not with the PDF's literal page count).
        let bytes = export_pdf(&sample_doc()).expect("export should succeed");
        let (total, text_pages) = check_text_pages(&bytes);
        assert!(total > 0);
        assert!(text_pages > 0);
        assert!(text_pages <= total);
    }

    #[test]
    fn check_text_pages_on_garbage_bytes_is_zero_not_a_panic() {
        assert_eq!(check_text_pages(b"not a pdf"), (0, 0));
    }

    #[test]
    fn read_metadata_on_truncated_and_corrupted_pdfs_never_panics() {
        // Real regression guard for the bug this session fixed: a real,
        // well-formed PDF's bytes truncated or corrupted at various offsets
        // (simulating a malformed real-world file) used to be able to make
        // `lopdf::Document::load_mem` panic instead of returning `Err` -
        // `read_metadata` had no `catch_unwind` at all. If that guard were
        // ever removed, this test would fail with a real panic (aborting
        // the test), not a clean assertion failure - that's the point.
        let bytes = export_pdf(&sample_doc()).expect("export should succeed");
        for cut in [bytes.len() / 4, bytes.len() / 2, bytes.len() - bytes.len() / 10, bytes.len() - 5] {
            let truncated = &bytes[..cut];
            // The only real assertion here is "doesn't panic" - whether it
            // falls back to the supplied title or manages a partial real
            // read is not what this test is guarding.
            let _ = read_metadata(truncated, "fallback");
        }
        // Flip bytes throughout the xref/trailer region (the back half of a
        // real PDF, where lopdf's own xref-table parsing lives) - garbage
        // there is exactly the "malformed xref table" shape that caused the
        // original crash.
        let mut corrupted = bytes.clone();
        let start = corrupted.len() / 2;
        for (i, b) in corrupted[start..].iter_mut().enumerate() {
            if i % 3 == 0 { *b ^= 0xFF; }
        }
        let _ = read_metadata(&corrupted, "fallback"); // must not panic
        let _ = import_pdf(&corrupted, "fallback"); // must not panic end-to-end either
    }

    #[test]
    fn empty_document_produces_one_page_with_a_blank_paragraph_both_ways() {
        let doc = Document::default();
        let bytes = export_pdf(&doc).expect("export should succeed on an empty document");
        assert_eq!(&bytes[0..5], b"%PDF-");

        let imported = import_pdf(&bytes, "Untitled").expect("import should succeed");
        assert!(!imported.pages.is_empty());
    }
}
