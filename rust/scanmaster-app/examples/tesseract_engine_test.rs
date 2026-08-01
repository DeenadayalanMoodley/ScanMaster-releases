//! Real end-to-end verification for `ocr_tesseract.rs` against the real
//! bundled `tools/tesseract/tesseract.exe`, same ground-truth image as the
//! Windows OCR and PaddleOCR engine ports.
//!
//! Usage: cargo run --example tesseract_engine_test -- <path-to-png>

#[path = "../src/ocr_tesseract.rs"]
mod ocr_tesseract;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let image_path = std::env::args().nth(1).ok_or("usage: tesseract_engine_test <image-path>")?;
    let bytes = std::fs::read(&image_path)?;

    println!("[test] Tesseract available? {}", ocr_tesseract::is_available());
    println!("[test] recognizing {image_path} ({} bytes)...", bytes.len());

    let start = std::time::Instant::now();
    let result = ocr_tesseract::recognize(&bytes, "en")?;
    println!("[test] done in {:.2}ms", start.elapsed().as_secs_f64() * 1000.0);
    println!("[test] {} word(s) recognized.", result.words.len());
    println!("[test] === recognized text ===\n{}", result.text);
    for w in &result.words {
        println!("  {:?} ({:.1}%) at {:?}", w.text, w.confidence * 100.0, w.bounds);
    }

    Ok(())
}
