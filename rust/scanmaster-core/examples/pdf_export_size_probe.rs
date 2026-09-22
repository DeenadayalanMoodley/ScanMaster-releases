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

fn main() {
    for n in [1_000usize, 5_000, 20_000, 50_000, 100_000] {
        let doc = doc_with_blocks(n);
        let t0 = Instant::now();
        match scanmaster_core::pdf::export_pdf(&doc) {
            Ok(bytes) => println!("{n:>7} blocks: OK in {:?} ({} bytes)", t0.elapsed(), bytes.len()),
            Err(e) => println!("{n:>7} blocks: ERROR after {:?}: {e}", t0.elapsed()),
        }
    }
}
