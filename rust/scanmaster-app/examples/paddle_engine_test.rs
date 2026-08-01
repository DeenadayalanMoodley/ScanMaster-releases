//! Real end-to-end verification for `ocr_paddle.rs`'s promoted (no longer
//! spike-only) PaddleOCR engine - including the real download-and-cache
//! path (`ensure_models`), not just inference against pre-fetched files
//! like the Phase 0 spike did.
//!
//! Usage: cargo run --example paddle_engine_test -- <path-to-png>

#[path = "../src/ocr_paddle.rs"]
mod ocr_paddle;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let image_path = std::env::args().nth(1).ok_or("usage: paddle_engine_test <image-path>")?;
    let bytes = std::fs::read(&image_path)?;

    println!("[test] PaddleOCR available? {}", ocr_paddle::is_available());
    println!("[test] recognizing {image_path} ({} bytes)...", bytes.len());

    let start = std::time::Instant::now();
    let result = ocr_paddle::recognize(&bytes, "en")?;
    println!("[test] done in {:.2}ms", start.elapsed().as_secs_f64() * 1000.0);
    println!("[test] {} region(s) recognized.", result.words.len());
    println!("[test] === recognized text ===\n{}", result.text);
    for w in &result.words {
        println!("  {:?} ({:.1}%) at {:?}", w.text, w.confidence * 100.0, w.bounds);
    }

    Ok(())
}
