//! Finds the practical size cliff for `pdf::export_pdf` (backed by the
//! third-party `printpdf` crate's HTML layout engine) - built after
//! `format_roundtrip_check` on a real 725,000-entry dictionary showed
//! `export_pdf` peg a CPU core for 8+ minutes with no sign of finishing.
//! Builds synthetic documents of increasing block count and times each
//! export, so a size-based guard in the app can be calibrated against real
//! numbers instead of a guess.
//!
//! Usage: cargo run -p scanmaster-core --release --example pdf_export_size_probe

use scanmaster_core::{Block, BlockType, Document, Page, Run};
use std::time::Instant;

fn doc_with_blocks(n: usize) -> Document {
    let blocks: Vec<Block> = (0..n)
        .map(|i| Block {
            block_kind: BlockType::Paragraph,
            runs: vec![Run { text: format!("Entry {i}: a short definition of moderate length, much like a dictionary."), ..Default::default() }],
            ..Default::default()
        })
        .collect();
    Document { pages: vec![Page { number: 1, blocks, ..Default::default() }], ..Default::default() }
}

/// A richer per-entry shape (heading + multi-run definition with bold/italic),
/// closer to a real dictionary/reference book than `doc_with_blocks`'s flat
/// single-run paragraphs - two blocks per "entry".
fn doc_with_rich_blocks(n_entries: usize) -> Document {
    let mut blocks = Vec::with_capacity(n_entries * 2);
    for i in 0..n_entries {
        blocks.push(Block {
            block_kind: BlockType::Heading,
            level: 3,
            runs: vec![Run { text: format!("word{i}"), bold: true, ..Default::default() }],
            ..Default::default()
        });
        blocks.push(Block {
            block_kind: BlockType::Paragraph,
            runs: vec![
                Run { text: "(n.) ".to_string(), italic: true, ..Default::default() },
                Run { text: format!("a definition of word{i}, with "), ..Default::default() },
                Run { text: "emphasis".to_string(), italic: true, ..Default::default() },
                Run { text: " and cross-references to related terms.".to_string(), ..Default::default() },
            ],
            ..Default::default()
        });
    }
    Document { pages: vec![Page { number: 1, blocks, ..Default::default() }], ..Default::default() }
}

fn main() {
    if std::env::args().nth(1).as_deref() == Some("rich") {
        for n in [2_500usize, 10_000, 20_000, 40_000] {
            let doc = doc_with_rich_blocks(n);
            let total_blocks = n * 2;
            let t0 = Instant::now();
            match scanmaster_core::pdf::export_pdf(&doc) {
                Ok(bytes) => println!("{n:>7} entries ({total_blocks:>7} blocks): OK in {:?} ({} bytes)", t0.elapsed(), bytes.len()),
                Err(e) => println!("{n:>7} entries ({total_blocks:>7} blocks): ERROR after {:?}: {e}", t0.elapsed()),
            }
        }
        return;
    }
    for n in [1_000usize, 5_000, 20_000, 50_000, 100_000] {
        let doc = doc_with_blocks(n);
        let t0 = Instant::now();
        match scanmaster_core::pdf::export_pdf(&doc) {
            Ok(bytes) => println!("{n:>7} blocks: OK in {:?} ({} bytes)", t0.elapsed(), bytes.len()),
            Err(e) => println!("{n:>7} blocks: ERROR after {:?}: {e}", t0.elapsed()),
        }
    }
}
