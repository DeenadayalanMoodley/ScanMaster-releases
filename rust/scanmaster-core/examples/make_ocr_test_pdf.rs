//! Throwaway: exports a real, known-good one-page PDF with a single
//! large-text line, for live-testing the cloud OCR engines against a PDF
//! that's guaranteed well-formed (unlike a hand-crafted minimal PDF,
//! which risks silently rendering blank under `Windows.Data.Pdf` if any
//! byte offset is subtly wrong).
//!
//! Usage: cargo run -p scanmaster-core --release --example make_ocr_test_pdf

use scanmaster_core::{Block, BlockType, Document, Page, Run};

fn main() {
    let doc = Document {
        pages: vec![Page {
            number: 1,
            blocks: vec![Block {
                block_kind: BlockType::Paragraph,
                runs: vec![Run { text: "ACCESSIBILITY CLOUD OCR TEST".to_string(), bold: true, ..Default::default() }],
                ..Default::default()
            }],
            ..Default::default()
        }],
        ..Default::default()
    };
    let bytes = scanmaster_core::pdf::export_pdf(&doc).expect("export_pdf failed");
    let out = std::env::temp_dir().join("cloud_ocr_test_real.pdf");
    std::fs::write(&out, &bytes).expect("write failed");
    println!("wrote {} bytes to {}", bytes.len(), out.display());
}
