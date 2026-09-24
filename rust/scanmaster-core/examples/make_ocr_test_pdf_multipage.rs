//! Throwaway: exports a real, known-good TWO-page PDF (plain, unstyled
//! text) for live-testing the whole-document cloud OCR page-splitting
//! logic (`ocr_cloud.rs`'s `split_on_pagebreak_markers`/
//! `split_datalab_paginated_markdown`) against a real multi-page
//! document, not just a single page.
//!
//! Usage: cargo run -p scanmaster-core --release --example make_ocr_test_pdf_multipage

use scanmaster_core::{Block, BlockType, Document, Page, Run};

fn main() {
    let doc = Document {
        pages: vec![
            Page {
                number: 1,
                blocks: vec![Block {
                    block_kind: BlockType::Paragraph,
                    runs: vec![Run { text: "PAGE ONE MARKER TEXT".to_string(), ..Default::default() }],
                    ..Default::default()
                }],
                ..Default::default()
            },
            Page {
                number: 2,
                blocks: vec![Block {
                    block_kind: BlockType::Paragraph,
                    runs: vec![Run { text: "PAGE TWO MARKER TEXT".to_string(), ..Default::default() }],
                    ..Default::default()
                }],
                ..Default::default()
            },
        ],
        ..Default::default()
    };
    let bytes = scanmaster_core::pdf::export_pdf(&doc).expect("export_pdf failed");
    let out = std::env::temp_dir().join("cloud_ocr_test_multipage.pdf");
    std::fs::write(&out, &bytes).expect("write failed");
    println!("wrote {} bytes to {}", bytes.len(), out.display());
}
