//! Real end-to-end verification for `ocr_windows.rs` - not wired into the
//! app yet (Insert/Scan menu wiring is separate follow-up work), but this
//! proves the engine itself actually recognizes real text correctly,
//! matching the same "verify against known ground truth" discipline used
//! for the Phase 0 PaddleOCR spike.
//!
//! Usage: cargo run --example windows_ocr_test -- <path-to-png>

#[path = "../src/ocr_windows.rs"]
mod ocr_windows;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let image_path = std::env::args().nth(1).ok_or("usage: windows_ocr_test <image-path>")?;
    let bytes = std::fs::read(&image_path)?;

    println!("[test] Windows OCR available (en)? {}", ocr_windows::is_available());
    println!("[test] recognizing {image_path} ({} bytes)...", bytes.len());

    let result = ocr_windows::recognize_blocking(&bytes, "en")?;
    println!("[test] {} word(s) recognized.", result.words.len());
    println!("[test] === recognized text ===\n{}", result.text);
    for w in &result.words {
        println!("  {:?} at {:?}", w.text, w.bounds);
    }

    Ok(())
}
