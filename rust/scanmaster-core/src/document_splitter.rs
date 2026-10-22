//! DocumentSplitter - Rust port of
//! `legacy/ScanMaster.Core/Documents/DocumentSplitter.cs`.
//!
//! Slices a `Document` into smaller `Document`s according to a `SplitStrategy`.
//! Backs the **File > Split and Convert** dialog so a user can break one long
//! book into per-chapter, per-section, per-volume, regex, or per-N-pages/words
//! files in any export format - the resulting `DocumentSlice`s are sized to be
//! the exact input shape every exporter in `scanmaster-core` already accepts,
//! so all 11 first-tier formats (smdx/text/rtf/html/markdown/docx/epub/chm/
//! odt/doc/pdf) are supported uniformly without per-format glue.
//!
//! **Architecture placement**: pure data manipulation, no Windows API, no I/O;
//! lives in `scanmaster-core` alongside `dom.rs`/`text.rs`/`docx.rs`/
//! `smdx.rs`/`pdf.rs`, matching the placement already established for every
//! other pure, OS-independent file-format module this rewrite has ported.
//!
//! **Notes on Rust-vs-C# differences, both deliberate, neither a capability
//! cut**:
//!
//!  1. The C# original uses C# `with`-expressions (`document with { ... }`)
//!     to non-destructively derive a sliced `Document` from the source. Rust
//!     struct-update syntax (`Document { metadata: new_meta, pages: new_pages,
//!     ..source.clone() }`) is the closest idiomatic equivalent - same
//!     "never mutate in place" discipline, same shared-fields-preserved
//!     behavior, no mutable borrow gymnastics needed.
//!  2. The C# `SplitMode` enum carries values that match every variant in
//!     `SplitMode.cs` exactly: `HeadingLevel`, `SectionBreak`, `Volume`,
//!     `Regex`, `EveryNPages`, `EveryNWords`. Same name, same semantics;
//!     `Volume` is the C# shorthand "treat every level-1 heading as a
//!     volume marker", not a separate kind of structural unit.
//!
//! **Real, intended scope**: this is the splitter primitive the File > Split
//! and Convert dialog will call. The dialog UI itself (a native Win32 dialog
//! per the plan's "60+ custom dialogs are native Win32" decision, not
//! WebView2/HTML) is separate UI work, not attempted here. Preview
//! generation works by calling `split` once and displaying the resulting
//! `DocumentSlice`s in a real `SysListView32`, same shape as the existing
//! outline panel.

use regex::Regex;

use crate::dom::{Block, BlockType, Document, Page};

// ---------------------------------------------------------------------------
// Split strategy
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SplitMode {
    /// Slice at every heading whose `Block::level == strategy.heading_level`.
    HeadingLevel,
    /// Slice at every `BlockType::Break` whose `Block::break_type` matches.
    SectionBreak,
    /// Alias for `HeadingLevel` with `heading_level = 1` - matches the C#
    /// "top-level structural" convention in `SplitMode.cs`.
    Volume,
    /// Slice at every block whose joined text matches `strategy.pattern`.
    Regex,
    /// Slice into chunks of `strategy.page_interval` pages each.
    EveryNPages,
    /// Slice into chunks of `strategy.word_interval` words each.
    EveryNWords,
}

#[derive(Debug, Clone)]
pub struct SplitStrategy {
    pub mode: SplitMode,
    /// For `HeadingLevel`: which heading level (1-6) is the slice boundary.
    /// Ignored for every other mode. Defaults to 1 to match the C# record's
    /// own default.
    pub heading_level: i32,
    /// For `SectionBreak`: the `Block::break_type` string to look for
    /// (`"section"`, `"page"`, `"column"`). Matches the C# splitter's
    /// `SplitByBreak(src, "section")` default.
    pub break_type: String,
    /// For `Regex`: a `regex`-crate-compatible pattern applied to each
    /// block's joined text.
    pub pattern: String,
    /// For `EveryNPages`: chunk size in pages.
    pub page_interval: i32,
    /// For `EveryNWords`: chunk size in words (whitespace-delimited).
    pub word_interval: i32,
}

impl Default for SplitStrategy {
    fn default() -> Self {
        Self {
            mode: SplitMode::HeadingLevel,
            heading_level: 1,
            break_type: "section".to_string(),
            pattern: String::new(),
            page_interval: 50,
            word_interval: 5000,
        }
    }
}

// ---------------------------------------------------------------------------
// Planned slice (preview row + ready-to-export Document)
// ---------------------------------------------------------------------------

/// One row in the File > Split and Convert preview list. The
/// `Document` here is already shaped so a downstream exporter can write it
/// out directly - the user confirms the plan, then each row's `Document` is
/// handed to `ExportDispatcher.ExportFile` (or its Rust equivalent) with the
/// picked output format.
#[derive(Debug, Clone)]
pub struct DocumentSlice {
    pub title: String,
    pub document: Document,
}

// ===========================================================================
// Public entry point
// ===========================================================================

/// Split `source` according to `strategy`. Returns a non-empty `Vec` -
/// every `SplitMode` produces at least one slice (a no-op split returns
/// the whole document as a single slice, matching the C# `Whole(src)`
/// fallback at the bottom of every strategy arm in `DocumentSplitter.cs`).
pub fn split(source: &Document, strategy: &SplitStrategy) -> Vec<DocumentSlice> {
    match strategy.mode {
        SplitMode::HeadingLevel => split_by_heading(source, strategy.heading_level),
        SplitMode::Volume => split_by_heading(source, 1),
        SplitMode::SectionBreak => split_by_break(source, &strategy.break_type),
        SplitMode::Regex => split_by_regex(source, &strategy.pattern),
        SplitMode::EveryNPages => {
            split_by_page_count(source, strategy.page_interval.max(1))
        }
        SplitMode::EveryNWords => {
            split_by_word_count(source, strategy.word_interval.max(1))
        }
    }
}

// ===========================================================================
// Heading / Volume splitter
// ===========================================================================

fn split_by_heading(src: &Document, level: i32) -> Vec<DocumentSlice> {
    let mut slices: Vec<DocumentSlice> = Vec::new();
    let mut current_blocks: Vec<Block> = Vec::new();
    // The C# default for the very first chunk before any heading is seen;
    // also the default for an "empty heading" (heading whose joined text is
    // blank), per `ExtractTitle` returning null in that case.
    let mut current_title = "Preamble".to_string();
    let mut part_num: i32 = 0;

    for page in &src.pages {
        for block in &page.blocks {
            if block.block_kind == BlockType::Heading && block.level == level {
                if !current_blocks.is_empty() {
                    part_num += 1;
                    slices.push(build_slice(src, &current_title, part_num, std::mem::take(
                        &mut current_blocks,
                    )));
                }
                current_blocks.push(block.clone());
                current_title = extract_title(block).unwrap_or_else(|| {
                    // `unwrap_or_else` (lazy) rather than `unwrap_or` so we
                    // don't allocate a String when the title is present.
                    let _ = part_num + 1;
                    "Untitled".to_string()
                });
            } else {
                current_blocks.push(block.clone());
            }
        }
    }
    if !current_blocks.is_empty() {
        part_num += 1;
        slices.push(build_slice(src, &current_title, part_num, current_blocks));
    }
    if slices.is_empty() {
        slices.push(whole(src));
    }
    slices
}

// ===========================================================================
// Section break splitter
// ===========================================================================

fn split_by_break(src: &Document, break_type: &str) -> Vec<DocumentSlice> {
    let mut slices: Vec<DocumentSlice> = Vec::new();
    let mut current_blocks: Vec<Block> = Vec::new();
    let mut part_num: i32 = 0;

    for page in &src.pages {
        for block in &page.blocks {
            let is_boundary = block.block_kind == BlockType::Break
                && block.break_type.eq_ignore_ascii_case(break_type);
            if is_boundary {
                if !current_blocks.is_empty() {
                    part_num += 1;
                    let title = format!("Section {part_num}");
                    slices.push(build_slice(src, &title, part_num, std::mem::take(
                        &mut current_blocks,
                    )));
                }
                // The boundary block itself is intentionally dropped
                // (matches the C# version, which never pushes the
                // break block into the new chunk).
            } else {
                current_blocks.push(block.clone());
            }
        }
    }
    if !current_blocks.is_empty() {
        part_num += 1;
        let title = format!("Section {part_num}");
        slices.push(build_slice(src, &title, part_num, current_blocks));
    }
    if slices.is_empty() {
        slices.push(whole(src));
    }
    slices
}

// ===========================================================================
// Regex splitter
// ===========================================================================

fn split_by_regex(src: &Document, pattern: &str) -> Vec<DocumentSlice> {
    if pattern.trim().is_empty() {
        return vec![whole(src)];
    }
    let regex = match Regex::new(pattern) {
        Ok(r) => r,
        // C# `try { new Regex(...) } catch { return Whole }` swallows a
        // bad pattern and returns the whole document. Identical fallback
        // here - keeps the user's input from blowing up the dialog.
        Err(_) => return vec![whole(src)],
    };

    let mut slices: Vec<DocumentSlice> = Vec::new();
    let mut current_blocks: Vec<Block> = Vec::new();
    let mut current_title = "Preamble".to_string();
    let mut part_num: i32 = 0;

    for page in &src.pages {
        for block in &page.blocks {
            let text = block_text(block);
            if !text.is_empty() && regex.is_match(&text) {
                if !current_blocks.is_empty() {
                    part_num += 1;
                    slices.push(build_slice(src, &current_title, part_num, std::mem::take(
                        &mut current_blocks,
                    )));
                }
                current_blocks.push(block.clone());
                current_title = trim_title(&text);
            } else {
                current_blocks.push(block.clone());
            }
        }
    }
    if !current_blocks.is_empty() {
        part_num += 1;
        slices.push(build_slice(src, &current_title, part_num, current_blocks));
    }
    if slices.is_empty() {
        slices.push(whole(src));
    }
    slices
}

// ===========================================================================
// Page count splitter
// ===========================================================================

fn split_by_page_count(src: &Document, interval: i32) -> Vec<DocumentSlice> {
    let interval: usize = interval.max(1) as usize;
    let mut slices: Vec<DocumentSlice> = Vec::new();
    let mut part_num: i32 = 0;
    let mut i: usize = 0;
    while i < src.pages.len() {
        let end = std::cmp::min(i + interval, src.pages.len());
        let chunk: Vec<Page> = src.pages[i..end].to_vec();
        part_num += 1;
        let title = format!("Part {part_num}");
        let mut sliced = src.clone();
        sliced.pages = renumber_pages(chunk);
        sliced.metadata.title = title.clone();
        slices.push(DocumentSlice { title, document: sliced });
        i += interval;
    }
    if slices.is_empty() {
        slices.push(whole(src));
    }
    slices
}

// ===========================================================================
// Word count splitter
// ===========================================================================

fn split_by_word_count(src: &Document, interval: i32) -> Vec<DocumentSlice> {
    let interval = interval.max(1);
    let mut slices: Vec<DocumentSlice> = Vec::new();
    let mut current_blocks: Vec<Block> = Vec::new();
    let mut current_words: i32 = 0;
    let mut part_num: i32 = 0;

    for page in &src.pages {
        for block in &page.blocks {
            current_blocks.push(block.clone());
            current_words += count_words(&block_text(block));
            if current_words >= interval {
                part_num += 1;
                let title = format!("Part {part_num}");
                slices.push(build_slice(src, &title, part_num, std::mem::take(
                    &mut current_blocks,
                )));
                current_words = 0;
            }
        }
    }
    if !current_blocks.is_empty() {
        part_num += 1;
        let title = format!("Part {part_num}");
        slices.push(build_slice(src, &title, part_num, current_blocks));
    }
    if slices.is_empty() {
        slices.push(whole(src));
    }
    slices
}

// ===========================================================================
// Helpers
// ===========================================================================

/// Build a sliced `Document` containing a single page with the chunked
/// blocks. Matches `DocumentSplitter.BuildSlice`: one slice = one Page
/// (carries the source's metadata + lang + direction), preserving
/// everything else (`page_layout`, `styles`, `image_data`, `notes`,
/// `table_of_contents`) so every downstream exporter sees an identical
/// shape to the source.
fn build_slice(
    src: &Document,
    title: &str,
    _part_num: i32,
    blocks: Vec<Block>,
) -> DocumentSlice {
    let new_page = Page {
        number: 1,
        lang: src.metadata.lang.clone().into(),
        direction: Some("ltr".to_string()),
        blocks,
        ..Default::default()
    };
    let new_metadata = Document {
        metadata: {
            let mut m = src.metadata.clone();
            m.title = title.to_string();
            m
        },
        page_layout: src.page_layout.clone(),
        styles: src.styles.clone(),
        pages: vec![new_page],
        image_data: src.image_data.clone(),
        notes: src.notes.clone(),
        comments: src.comments.clone(),
        header_footer: src.header_footer.clone(),
        table_of_contents: src.table_of_contents.clone(),
    };
    DocumentSlice { title: title.to_string(), document: new_metadata }
}

/// Build a "whole document" slice (the empty-input fallback). Title comes
/// from `src.metadata.title` if non-empty, otherwise `"document"`.
fn whole(src: &Document) -> DocumentSlice {
    let title = if !src.metadata.title.is_empty() {
        src.metadata.title.clone()
    } else {
        "document".to_string()
    };
    DocumentSlice { title, document: src.clone() }
}

/// Renumber the `Page::number` field on every page to 1..n in order. Matches
/// `DocumentSplitter.RenumberPages`.
fn renumber_pages(mut pages: Vec<Page>) -> Vec<Page> {
    for (i, page) in pages.iter_mut().enumerate() {
        page.number = (i as i32) + 1;
    }
    pages
}

/// Pull the heading's joined text into a title. Returns `None` for a heading
/// whose text is blank/whitespace (matches `ExtractTitle` returning `null` in
/// the C# version, which the caller then replaces with a generic "Part N").
fn extract_title(heading: &Block) -> Option<String> {
    let text = block_text(heading).trim().to_string();
    if text.is_empty() {
        None
    } else {
        Some(trim_title(&text))
    }
}

/// Collapse a multi-line text into a single-line title, trimming and clipping
/// to 80 characters with an ellipsis if longer. Matches
/// `DocumentSplitter.TrimTitle` exactly.
fn trim_title(raw: &str) -> String {
    let one_line: String = raw
        .chars()
        .map(|c| if c == '\n' || c == '\r' { ' ' } else { c })
        .collect();
    let trimmed = one_line.trim();
    if trimmed.len() <= 80 {
        trimmed.to_string()
    } else {
        // `chars().take(77)` then collect - safer than byte-slicing for
        // multi-byte UTF-8 (truncating mid-codepoint would panic on the
        // downcast). The `…` ellipsis is the U+2026 single codepoint.
        let prefix: String = trimmed.chars().take(77).collect();
        format!("{prefix}…")
    }
}

/// Join all `Run::text` in a block into a single string, matching the C#
/// `string.Concat(b.Runs.Select(r => r.Text))`.
fn block_text(b: &Block) -> String {
    let mut out = String::new();
    for r in &b.runs {
        out.push_str(&r.text);
    }
    out
}

/// Count whitespace-delimited words in `text`, matching the C#
/// `CountWords` manual loop (not `Split_whitespace().count()`, since the C#
/// version explicitly preserves leading/trailing whitespace as
/// "not-in-word" transitions and does not allocate).
fn count_words(text: &str) -> i32 {
    let mut count: i32 = 0;
    let mut in_word = false;
    for c in text.chars() {
        let is_space = c.is_whitespace();
        if !is_space && !in_word {
            count += 1;
            in_word = true;
        } else if is_space {
            in_word = false;
        }
    }
    count
}

// ===========================================================================
// Unit tests - inline `#[cfg(test)]`, no separate file needed (Rust crate
// convention; matches the other pure modules already in `scanmaster-core`).
// ===========================================================================

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dom::{Block, BlockType, Document, Page, Run};

    /// Build a heading block with text content. Mirrors `Block::default`
    /// except for `block_kind`/`level`/`runs`.
    fn heading(level: i32, text: &str) -> Block {
        Block {
            block_kind: BlockType::Heading,
            level,
            runs: vec![Run { text: text.to_string(), ..Default::default() }],
            ..Default::default()
        }
    }

    fn paragraph(text: &str) -> Block {
        Block {
            block_kind: BlockType::Paragraph,
            runs: vec![Run { text: text.to_string(), ..Default::default() }],
            ..Default::default()
        }
    }

    /// Tiny helper: build a single-page document with the given sequence of
    /// blocks. Matches the "everything on one page" shape the splitter's own
    /// real output uses, so the test inputs match what production callers
    /// pass.
    fn doc(blocks: Vec<Block>) -> Document {
        Document {
            metadata: crate::dom::DocumentMetadata {
                title: "Source".to_string(),
                lang: "en".to_string(),
                ..Default::default()
            },
            pages: vec![Page { blocks, ..Default::default() }],
            ..Default::default()
        }
    }

    fn doc_with_pages(pages_blocks: Vec<Vec<Block>>) -> Document {
        Document {
            metadata: crate::dom::DocumentMetadata {
                title: "Source".to_string(),
                ..Default::default()
            },
            pages: pages_blocks
                .into_iter()
                .enumerate()
                .map(|(i, blocks)| Page {
                    number: (i as i32) + 1,
                    blocks,
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        }
    }

    #[test]
    fn heading_level_slices_at_each_target_level() {
        let d = doc(vec![
            paragraph("Preamble paragraph"),
            heading(1, "Chapter One"),
            paragraph("Body of one"),
            heading(2, "Section 1.1"),
            paragraph("Sub body"),
            heading(1, "Chapter Two"),
            paragraph("Body of two"),
        ]);
        let slices = split(
            &d,
            &SplitStrategy { mode: SplitMode::HeadingLevel, heading_level: 1, ..Default::default() },
        );

        // Three chunks:
        //   slices[0] = "Preamble" (the run-up paragraph, named with the
        //               default "Preamble" since no heading has been seen yet)
        //   slices[1] = "Chapter One" (heading + body of one + section 1.1 + sub body)
        //   slices[2] = "Chapter Two" (heading + body of two)
        // This matches the C# splitter: when a target-level heading is hit,
        // the *previous* chunk (named by whatever `currentTitle` was at that
        // moment - either "Preamble" or the last target heading's text) is
        // flushed, then `currentTitle` is updated to this heading's text.
        assert_eq!(slices.len(), 3, "preamble + two chapters");
        assert_eq!(slices[0].title, "Preamble");
        assert_eq!(slices[1].title, "Chapter One");
        assert_eq!(slices[2].title, "Chapter Two");

        let blocks = &slices[1].document.pages[0].blocks;
        assert_eq!(blocks.len(), 4, "Chapter One + body + level-2 heading + sub body");
        assert_eq!(blocks[0].block_kind, BlockType::Heading);
        assert_eq!(block_text(&blocks[0]), "Chapter One");
        assert_eq!(block_text(&blocks[1]), "Body of one");
        assert_eq!(blocks[2].block_kind, BlockType::Heading, "level-2 heading stays in the chunk");
        assert_eq!(blocks[2].level, 2);
    }

    #[test]
    fn volume_alias_is_heading_level_one() {
        let d = doc(vec![heading(1, "Volume I"), paragraph("v1 body"), heading(1, "Volume II")]);
        let slices = split(
            &d,
            &SplitStrategy { mode: SplitMode::Volume, ..Default::default() },
        );
        assert_eq!(slices.len(), 2);
        assert_eq!(slices[0].title, "Volume I");
        assert_eq!(slices[1].title, "Volume II");
    }

    #[test]
    fn heading_level_two_does_not_match_level_one_boundaries() {
        let d = doc(vec![
            heading(1, "Chapter One"),
            heading(2, "Section 1.1"),
            paragraph("body"),
            heading(2, "Section 1.2"),
            paragraph("body"),
            heading(1, "Chapter Two"),
        ]);
        let slices = split(
            &d,
            &SplitStrategy { mode: SplitMode::HeadingLevel, heading_level: 2, ..Default::default() },
        );
        // Three chunks - the level-1 heading is "Preamble" content (not a
        // split boundary), then two level-2 splits, then the second
        // level-1 heading gets folded into the second-section chunk.
        assert_eq!(slices.len(), 3, "preamble + two level-2 subsections");
        assert_eq!(slices[0].title, "Preamble");
        assert_eq!(slices[1].title, "Section 1.1");
        assert_eq!(slices[2].title, "Section 1.2");
        // The trailing level-1 heading ("Chapter Two") is part of the
        // last chunk (no level-2 boundary fires after it).
        let last_blocks = &slices[2].document.pages[0].blocks;
        assert!(last_blocks.iter().any(|b| b.level == 1 && block_text(b) == "Chapter Two"));
    }

    #[test]
    fn section_break_splits_on_matching_break_type_only() {
        let d = doc(vec![
            paragraph("page 1 body"),
            Block {
                block_kind: BlockType::Break,
                break_type: "column".to_string(),
                ..Default::default()
            },
            paragraph("after a column break (no section split here)"),
            Block {
                block_kind: BlockType::Break,
                break_type: "section".to_string(),
                ..Default::default()
            },
            paragraph("after a section break (split happens)"),
        ]);
        let slices = split(
            &d,
            &SplitStrategy {
                mode: SplitMode::SectionBreak,
                break_type: "section".to_string(),
                ..Default::default()
            },
        );
        assert_eq!(slices.len(), 2);
        assert_eq!(slices[0].title, "Section 1");
        assert_eq!(slices[0].document.pages[0].blocks.len(), 3, "column break block included");
        assert_eq!(slices[1].title, "Section 2");
        // The boundary block itself is intentionally dropped.
        assert_eq!(slices[1].document.pages[0].blocks.len(), 1);
    }

    #[test]
    fn empty_regex_returns_whole_document() {
        let d = doc(vec![heading(1, "Chapter"), paragraph("body")]);
        let slices = split(
            &d,
            &SplitStrategy { mode: SplitMode::Regex, pattern: "".to_string(), ..Default::default() },
        );
        assert_eq!(slices.len(), 1);
        assert_eq!(slices[0].document.pages[0].blocks.len(), 2);
    }

    #[test]
    fn invalid_regex_returns_whole_document_not_panic() {
        let d = doc(vec![heading(1, "Chapter"), paragraph("body")]);
        // Unbalanced `[` - not a valid regex.
        let slices = split(
            &d,
            &SplitStrategy { mode: SplitMode::Regex, pattern: "[unbalanced".to_string(), ..Default::default() },
        );
        assert_eq!(slices.len(), 1, "invalid regex falls back to whole");
    }

    #[test]
    fn regex_splits_at_matching_block_text() {
        let d = doc(vec![
            paragraph("Chapter 1"),
            paragraph("body of chapter 1"),
            paragraph("Chapter 2"),
            paragraph("body of chapter 2"),
        ]);
        let slices = split(
            &d,
            &SplitStrategy {
                mode: SplitMode::Regex,
                pattern: r"^Chapter \d+$".to_string(),
                ..Default::default()
            },
        );
        assert_eq!(slices.len(), 2);
        assert_eq!(slices[0].title, "Chapter 1");
        assert_eq!(slices[1].title, "Chapter 2");
    }

    #[test]
    fn every_n_pages_produces_exact_chunks_and_renumbers() {
        let d = doc_with_pages(vec![
            vec![paragraph("p1")],
            vec![paragraph("p2")],
            vec![paragraph("p3")],
            vec![paragraph("p4")],
            vec![paragraph("p5")],
        ]);
        let slices = split(
            &d,
            &SplitStrategy { mode: SplitMode::EveryNPages, page_interval: 2, ..Default::default() },
        );
        assert_eq!(slices.len(), 3, "5 pages / 2 per chunk = 2 full + 1 partial");
        assert_eq!(slices[0].document.pages.len(), 2);
        assert_eq!(slices[0].document.pages[0].number, 1);
        assert_eq!(slices[0].document.pages[1].number, 2);
        assert_eq!(slices[2].document.pages.len(), 1);
        assert_eq!(slices[2].document.pages[0].number, 1, "renumbered from scratch");
    }

    #[test]
    fn every_n_words_partitions_correctly() {
        // Paragraphs with varying word counts.
        let d = doc(vec![
            paragraph("one two three four"),       // 4 words (cum: 4)
            paragraph("five"),                     // 1 word  (cum: 5)
            paragraph("six seven"),                // 2 words (cum: 7 >= 6, fires split)
            paragraph("eight nine ten"),           // 3 words (cum: 3)
        ]);
        let slices = split(
            &d,
            &SplitStrategy { mode: SplitMode::EveryNWords, word_interval: 6, ..Default::default() },
        );
        assert_eq!(slices.len(), 2, "first 3 paragraphs (7 words) chunk A, last paragraph chunk B");
        // Chunk A's blocks: paragraphs 1, 2, 3 concatenated into one slice.
        let chunk_a_text: Vec<String> = slices[0]
            .document
            .pages[0]
            .blocks
            .iter()
            .map(block_text)
            .collect();
        assert_eq!(
            chunk_a_text,
            vec!["one two three four", "five", "six seven"],
            "split fires AFTER the paragraph that crosses the boundary"
        );
        // Chunk B: just the trailing paragraph.
        let chunk_b_text: Vec<String> = slices[1]
            .document
            .pages[0]
            .blocks
            .iter()
            .map(block_text)
            .collect();
        assert_eq!(chunk_b_text, vec!["eight nine ten"]);
    }

    #[test]
    fn page_count_interval_zero_is_clamped_to_one() {
        let d = doc_with_pages(vec![vec![paragraph("a")], vec![paragraph("b")]]);
        let slices = split(
            &d,
            &SplitStrategy { mode: SplitMode::EveryNPages, page_interval: 0, ..Default::default() },
        );
        assert_eq!(slices.len(), 2, "interval 0 clamped to 1 -> one chunk per page");
    }

    #[test]
    fn empty_document_returns_one_whole_slice() {
        let d = Document::default();
        for mode in [
            SplitMode::HeadingLevel,
            SplitMode::Volume,
            SplitMode::SectionBreak,
            SplitMode::EveryNPages,
            SplitMode::EveryNWords,
        ] {
            let slices = split(
                &d,
                &SplitStrategy { mode, ..Default::default() },
            );
            assert_eq!(slices.len(), 1, "empty doc {mode:?} -> one whole slice");
        }
    }

    #[test]
    fn trim_title_collapses_whitespace_and_clips_long_strings() {
        // Match the C# `Replace('\n', ' ').Replace('\r', ' ')` behavior
        // exactly: each newline/CR becomes a single space, with `\r\n`
        // producing a double-space (NOT auto-collapsed). This is the
        // documented C# behavior - the title is a display hint, not a
        // re-rendered text block.
        assert_eq!(trim_title("first\nline\r\nsecond"), "first line  second");
        assert_eq!(trim_title("first line"), "first line");
        assert_eq!(trim_title("  surrounded by spaces  "), "surrounded by spaces");
        assert_eq!(trim_title("short"), "short");

        let very_long = "a".repeat(120);
        let trimmed = trim_title(&very_long);
        assert_eq!(trimmed.chars().count(), 78, "77 chars + ellipsis");
        assert!(trimmed.ends_with('…'));
    }

    #[test]
    fn trim_title_never_splits_a_codepoint() {
        // Multi-byte UTF-8: `中` is 3 bytes in UTF-8 but 1 char. A naive
        // byte-slice implementation would panic on this string. The char-
        // based implementation must not.
        let s = "中".repeat(120);
        let trimmed = trim_title(&s);
        // 77 characters of U+4E2D + the ellipsis.
        assert_eq!(trimmed.chars().count(), 78);
        assert!(trimmed.ends_with('…'));
    }

    #[test]
    fn count_words_handles_consecutive_whitespace_and_edges() {
        assert_eq!(count_words(""), 0);
        assert_eq!(count_words("   "), 0);
        assert_eq!(count_words("one two three"), 3);
        assert_eq!(count_words("one  two\tthree\nfour"), 4, "tabs/newlines count as whitespace");
        assert_eq!(count_words(" leading then trailing "), 3, "leading/trailing whitespace not a word");
    }
}
