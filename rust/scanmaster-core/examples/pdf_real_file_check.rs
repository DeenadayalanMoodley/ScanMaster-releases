//! Times `export_pdf` against a real imported file (any format this crate
//! reads), reporting block/run stats alongside timing - a realistic
//! (non-synthetic, non-extreme-outlier) data point.
//! Usage: cargo run -p scanmaster-core --release --example pdf_real_file_check -- <path>

use std::time::Instant;

fn main() {
    let path = std::env::args().nth(1).expect("usage: pdf_real_file_check <path>");
    let bytes = std::fs::read(&path).expect("read file");
    let title = std::path::Path::new(&path).file_stem().and_then(|s| s.to_str()).unwrap_or("Untitled");
    let ext = std::path::Path::new(&path).extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();

    let doc = match ext.as_str() {
        "docx" => scanmaster_core::docx::read_docx(&bytes, title).expect("read_docx"),
        "epub" => scanmaster_core::epub::read_epub(&bytes, title).expect("read_epub"),
        "pdf" => scanmaster_core::pdf::import_pdf(&bytes, title).expect("import_pdf"),
        other => panic!("unsupported extension: {other}"),
    };

    let total_blocks: usize = doc.pages.iter().map(|p| p.blocks.len()).sum();
    let total_runs: usize = doc.pages.iter().flat_map(|p| &p.blocks).map(|b| b.runs.len()).sum();
    println!("{} page(s), {total_blocks} block(s), {total_runs} run(s) ({:.1} runs/block avg)", doc.pages.len(), total_runs as f64 / total_blocks.max(1) as f64);

    let t0 = Instant::now();
    match scanmaster_core::pdf::export_pdf(&doc) {
        Ok(out) => println!("export_pdf: OK in {:?} ({} bytes)", t0.elapsed(), out.len()),
        Err(e) => println!("export_pdf: ERROR after {:?}: {e}", t0.elapsed()),
    }
}
