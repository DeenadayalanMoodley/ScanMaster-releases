//! Rust rewrite Phase 0 step 6 spike: does `oar-ocr` (an ONNX-Runtime-backed,
//! pure-Rust PP-OCR pipeline) work end to end, well enough to replace
//! `Sdcb.PaddleOCR` (the C# original's native-PaddleInference-backed engine)?
//!
//! Not wired into the app - this is a standalone `cargo run --example`
//! throwaway, matching the plan doc's own step 6 scoping ("load a staged
//! PP-OCR ONNX model, run detection plus recognition on a sample scanned
//! page, and compare text/accuracy against the current Sdcb.PaddleOCR
//! output"). `oar-ocr` is a `[dev-dependencies]`-only entry in
//! `scanmaster-core/Cargo.toml` for exactly this reason - it does not
//! become a real dependency of the shipping crate until Phase 4 actually
//! adopts it.
//!
//! A real, deliberate model-source difference from the C# original, not
//! hidden: `Sdcb.PaddleOCR` downloads PaddlePaddle-native model files
//! (`.pdmodel`/`.pdiparams`) via `Sdcb.PaddleOCR.Models.Online`; `oar-ocr`
//! needs the SAME underlying PP-OCRv5 models re-exported as ONNX, hosted on
//! `oar-ocr`'s own GitHub Releases (`github.com/GreatV/oar-ocr/releases`) -
//! not Baidu's original PaddleOCR release, and not on Hugging Face (already
//! confirmed blocked on this network in an earlier spike). Real files
//! fetched for this run: `pp-ocrv5_mobile_det.onnx` (4.6MB),
//! `en_pp-ocrv5_mobile_rec.onnx` (7.5MB), `ppocrv5_en_dict.txt` - the exact
//! filenames `docs/models.md` in the `oar-ocr` crate's own source lists for
//! "PP-OCRv5 Mobile" detection + "PP-OCRv5 English Mobile" recognition.
//!
//! Usage:
//!   cargo run --example paddle_ocr_spike -- \
//!     <det.onnx> <rec.onnx> <dict.txt> <sample-image.png>

use oar_ocr::oarocr::OAROCRBuilder;
use oar_ocr::utils::load_image;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().collect();
    if args.len() != 5 {
        eprintln!("usage: {} <det.onnx> <rec.onnx> <dict.txt> <image>", args[0]);
        std::process::exit(2);
    }
    let (det, rec, dict, image_path) = (&args[1], &args[2], &args[3], &args[4]);

    println!("[spike] building OAROCR pipeline (det={det}, rec={rec}, dict={dict})...");
    let build_start = std::time::Instant::now();
    let ocr = OAROCRBuilder::new(det, rec, dict).build()?;
    println!("[spike] pipeline built in {:.2}ms", build_start.elapsed().as_secs_f64() * 1000.0);

    let img = load_image(image_path)?;
    println!("[spike] loaded {} ({}x{})", image_path, img.width(), img.height());

    let run_start = std::time::Instant::now();
    let results = ocr.predict(vec![img])?;
    println!("[spike] inference completed in {:.2}ms", run_start.elapsed().as_secs_f64() * 1000.0);

    let result = results.first().ok_or("no result returned")?;
    println!("[spike] {} text region(s) detected:", result.text_regions.len());
    let mut all_text = String::new();
    let quads: Vec<_> = result.text_regions.iter().map(|r| r.bounding_box.points.iter().map(|p| (p.x, p.y)).collect()).collect();
    for (i, index) in scanmaster_core::reading_order::column_order(&quads, false).into_iter().enumerate() {
        let region = &result.text_regions[index];
        let text = region.text.as_ref().map(|t| t.to_string()).unwrap_or_default();
        let score = region.confidence.unwrap_or(0.0) * 100.0;
        println!("  [{}] \"{text}\" ({score:.1}%)", i + 1);
        if !all_text.is_empty() {
            all_text.push('\n');
        }
        all_text.push_str(&text);
    }

    println!("\n[spike] === full recognized text ===\n{all_text}");
    Ok(())
}
