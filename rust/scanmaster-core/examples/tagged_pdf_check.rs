//! Imports a document (DOCX, EPUB, HTML), exports it as a tagged PDF, and
//! reports the time, page count and what had to be worked around.
//!
//! cargo run -p scanmaster-core --release --example tagged_pdf_check -- in.docx out.pdf

fn main() {
    let mut args = std::env::args().skip(1);
    let input = args.next().expect("usage: tagged_pdf_check <in.docx|in.epub|in.html> <out.pdf>");
    let output = args.next().expect("output .pdf path");
    let bytes = std::fs::read(&input).expect("read input");
    let title = std::path::Path::new(&input).file_stem().unwrap().to_string_lossy().into_owned();
    let t = std::time::Instant::now();
    let doc = match input.rsplit('.').next().unwrap_or("").to_ascii_lowercase().as_str() {
        "docx" => scanmaster_core::docx::read_docx(&bytes, &title).expect("read docx"),
        "epub" => scanmaster_core::epub::read_epub(&bytes, &title).expect("read epub"),
        _ => scanmaster_core::html::import_html(&String::from_utf8_lossy(&bytes), &title),
    };
    let blocks: usize = doc.pages.iter().map(|p| p.blocks.len()).sum();
    println!("imported {blocks} blocks on {} page(s), {} image(s) in {:.1}s", doc.pages.len(), doc.image_data.len(), t.elapsed().as_secs_f32());
    let t = std::time::Instant::now();
    match scanmaster_core::tagged_pdf::export_tagged_pdf(&doc) {
        Ok((pdf, report)) => {
            std::fs::write(&output, &pdf).expect("write pdf");
            println!("tagged PDF: {} pages, {} KB in {:.1}s; {report:?}", report.pages, pdf.len() / 1024, t.elapsed().as_secs_f32());
        }
        Err(e) => println!("FAILED after {:.1}s: {e}", t.elapsed().as_secs_f32()),
    }
}
