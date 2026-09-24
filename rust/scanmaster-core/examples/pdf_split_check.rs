//! Splits a real PDF with `pdf::split_pdf_by_size` and reports the chunk
//! sizes and timing - checks the cloud-OCR upload splitting on real files.
//! `--profile` times each lopdf step for one page range instead.
//!
//! Usage: cargo run -p scanmaster-core --release --example pdf_split_check -- <file.pdf> [max_mb] [--profile]

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let path = args.get(1).expect("usage: pdf_split_check <file.pdf> [max_mb] [--profile]");
    let max_mb: usize = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(40);
    let bytes = std::fs::read(path).expect("read failed");
    println!("{path}: {:.1} MB", bytes.len() as f64 / 1e6);

    if args.iter().any(|a| a == "--profile") {
        let t = std::time::Instant::now();
        let doc = lopdf::Document::load_mem(&bytes).expect("load");
        println!("load_mem: {:.1}s", t.elapsed().as_secs_f64());
        let total = doc.get_pages().len() as u32;
        let t = std::time::Instant::now();
        let mut part = doc.clone();
        println!("clone: {:.1}s", t.elapsed().as_secs_f64());
        let remove: Vec<u32> = (201..=total).collect();
        let t = std::time::Instant::now();
        part.delete_pages(&remove);
        println!("delete_pages({}): {:.1}s", remove.len(), t.elapsed().as_secs_f64());
        let t = std::time::Instant::now();
        part.prune_objects();
        println!("prune_objects: {:.1}s", t.elapsed().as_secs_f64());
        let t = std::time::Instant::now();
        let mut out = Vec::new();
        part.save_to(&mut out).expect("save");
        println!("save_to: {:.1}s ({:.1} MB)", t.elapsed().as_secs_f64(), out.len() as f64 / 1e6);
        return;
    }

    let t = std::time::Instant::now();
    match scanmaster_core::pdf::split_pdf_by_size(&bytes, max_mb * 1_000_000, 500) {
        Ok(chunks) => {
            for c in &chunks {
                println!("  pages {}-{}: {:.1} MB", c.first_page, c.first_page + c.page_count - 1, c.bytes.len() as f64 / 1e6);
            }
            println!("{} chunk(s) in {:.1}s", chunks.len(), t.elapsed().as_secs_f64());
        }
        Err(e) => println!("split failed: {e}"),
    }
}
