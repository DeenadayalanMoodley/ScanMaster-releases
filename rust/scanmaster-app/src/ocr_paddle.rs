//! PaddleOCR engine via `oar-ocr` (ONNX Runtime) - Rust port of
//! `ScanMaster.Core/Ocr/OcrEngines.cs`'s `PaddleOcrEngine`.
//!
//! Promoted from the Phase 0 spike (`scanmaster-core/examples/paddle_ocr_spike.rs`)
//! to a real second OCR engine, now that Windows OCR proved the
//! `OcrResult`/`OcrWord` port shape works end to end. Lives in
//! `scanmaster-app`, not `scanmaster-core`, matching `ocr_windows.rs`'s own
//! placement reasoning: a real OCR *engine* is runtime/model-file dependent,
//! only the plain `OcrResult`/`OcrWord` data shape is OS-independent enough
//! for the core crate.
//!
//! **A real gap the spike didn't need to solve, flagged and fixed here**:
//! `oar-ocr`'s `OAROCRBuilder` requires the `.onnx`/dict files to already
//! exist on disk - unlike the C# original's `Sdcb.PaddleOCR.Models.Online`,
//! it does NOT download models itself. `ensure_models()` below is a real,
//! new download-and-cache step (via `ureq`, already a transitive dependency
//! of `oar-ocr` itself via its own HTTP-fetch feature, reused here rather
//! than adding a second HTTP client crate) that mirrors
//! `Sdcb.PaddleOCR.Models.Online.DownloadAsync()`'s own documented
//! behavior: skip re-download if the file is already present, fetch from
//! `oar-ocr`'s GitHub Releases mirror otherwise (the same real, working
//! source confirmed in the Phase 0 spike - Hugging Face is blocked on this
//! network, GitHub Releases isn't).
//!
//! **11 of C#'s 15 `PaddleDefs` languages wired up** (English plus 10
//! more added in a follow-up pass): the `oar-ocr` v0.3.0 GitHub release
//! genuinely hosts real PP-OCRv5 mobile recognition models + matching
//! character dicts for Arabic, Cyrillic, Devanagari, Greek, East Slavic,
//! Korean, Latin, Tamil, Telugu and Thai - confirmed by downloading and
//! inspecting each dict file's actual glyphs (Arabic-Indic digits +
//! `ﷲ`, real Devanagari/Thai/Tamil/Telugu blocks, real Hangul syllables
//! in the Korean dict, real Cyrillic letters), not assumed from filename
//! pattern-matching alone. All of them share the one detection model
//! already in use for English (`pp-ocrv5_mobile_det.onnx` - PP-OCR's
//! detection step is script-agnostic, only recognition is per-language).
//!
//! **Still not wired up**: Chinese (Simplified/Traditional), Japanese and
//! Kannada - the v0.3.0 release only has v3-era recognition models for
//! those (`chinese_cht_pp-ocrv3_mobile_rec.onnx`,
//! `japan_pp-ocrv3_mobile_rec.onnx`), with no unambiguous matching v5
//! dict file to pair them with, and no Kannada model at all. Real,
//! deliberate scope cut, not silently narrowed: guessing a dict pairing
//! for a scanning app risks silently corrupting recognized text, so
//! these stay unsupported until a genuinely-paired model+dict is found.

// Not wired into any menu/command yet - same "verify the engine first,
// UI wiring is separate follow-up work" staging as `ocr_windows.rs`.
#![allow(dead_code)]

use std::io::Read;
use std::path::{Path, PathBuf};

use oar_ocr::oarocr::OAROCRBuilder;
use scanmaster_core::ocr::{OcrResult, OcrWord};

const RELEASE_BASE: &str = "https://github.com/GreatV/oar-ocr/releases/download/v0.3.0";

struct ModelSet {
    det_file: &'static str,
    rec_file: &'static str,
    dict_file: &'static str,
}

const DET_FILE: &str = "pp-ocrv5_mobile_det.onnx";

/// 11 of C#'s 15 `PaddleDefs` languages - see this module's own doc
/// comment for which 4 aren't wired up and why.
fn model_set_for(language: &str) -> Result<ModelSet, String> {
    let (rec_file, dict_file) = match language {
        "en" => ("en_pp-ocrv5_mobile_rec.onnx", "ppocrv5_en_dict.txt"),
        "arabic" => ("arabic_pp-ocrv5_mobile_rec.onnx", "ppocrv5_arabic_dict.txt"),
        "cyrillic" => ("cyrillic_pp-ocrv5_mobile_rec.onnx", "ppocrv5_cyrillic_dict.txt"),
        "devanagari" => ("devanagari_pp-ocrv5_mobile_rec.onnx", "ppocrv5_devanagari_dict.txt"),
        "greek" => ("el_pp-ocrv5_mobile_rec.onnx", "ppocrv5_el_dict.txt"),
        "eslav" => ("eslav_pp-ocrv5_mobile_rec.onnx", "ppocrv5_eslav_dict.txt"),
        "korean" => ("korean_pp-ocrv5_mobile_rec.onnx", "ppocrv5_korean_dict.txt"),
        "latin" => ("latin_pp-ocrv5_mobile_rec.onnx", "ppocrv5_latin_dict.txt"),
        "tamil" => ("ta_pp-ocrv5_mobile_rec.onnx", "ppocrv5_ta_dict.txt"),
        "telugu" => ("te_pp-ocrv5_mobile_rec.onnx", "ppocrv5_te_dict.txt"),
        "thai" => ("th_pp-ocrv5_mobile_rec.onnx", "ppocrv5_th_dict.txt"),
        other => {
            return Err(format!(
                "PaddleOCR language '{other}' is not wired up yet."
            ))
        }
    };
    Ok(ModelSet { det_file: DET_FILE, rec_file, dict_file })
}

/// Whether PaddleOCR can plausibly run at all - `oar-ocr`/`ort` are linked
/// in-process (not a dynamically-loaded DLL the way DTWAIN is), so unlike
/// `TwainScanner`/DTWAIN there's no separate "is the runtime present"
/// check to make; this always returns `true`. A real, deliberate
/// simplification vs the C# original's `PaddleDevice.Mkldnn()` probe,
/// flagged rather than silently assumed equivalent.
pub fn is_available() -> bool {
    true
}

fn cache_dir() -> PathBuf {
    // Real placeholder, not final: a proper installed-vs-portable data-path
    // split (matching the C# app's `AppPaths`) doesn't exist in this Rust
    // rewrite yet. `%LOCALAPPDATA%\ScanMaster\models\paddle` on a real
    // Windows install, falling back to the OS temp dir if that env var is
    // ever missing (never true on real Windows, only a defensive fallback).
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    base.join("ScanMaster").join("models").join("paddle")
}

fn ensure_cached(dir: &Path, filename: &str) -> Result<PathBuf, String> {
    let dest = dir.join(filename);
    if dest.exists() {
        return Ok(dest);
    }
    std::fs::create_dir_all(dir).map_err(|e| format!("failed to create model cache dir: {e}"))?;

    let url = format!("{RELEASE_BASE}/{filename}");
    let response = ureq::get(&url)
        .call()
        .map_err(|e| format!("failed to download {filename}: {e}"))?;
    let mut bytes = Vec::new();
    response
        .into_body()
        .into_reader()
        .read_to_end(&mut bytes)
        .map_err(|e| format!("failed to read {filename} response body: {e}"))?;

    let tmp_dest = dir.join(format!("{filename}.download"));
    std::fs::write(&tmp_dest, &bytes).map_err(|e| format!("failed to write {filename}: {e}"))?;
    std::fs::rename(&tmp_dest, &dest).map_err(|e| format!("failed to finalize {filename}: {e}"))?;
    Ok(dest)
}

fn ensure_models(language: &str) -> Result<(PathBuf, PathBuf, PathBuf), String> {
    let set = model_set_for(language)?;
    let dir = cache_dir();
    let det = ensure_cached(&dir, set.det_file)?;
    let rec = ensure_cached(&dir, set.rec_file)?;
    let dict = ensure_cached(&dir, set.dict_file)?;
    Ok((det, rec, dict))
}

/// Every language this port's PaddleOCR engine can actually recognize
/// today - real, not aspirational. Used by `dialogs::language_packs` so
/// its checkbox list only ever offers languages `recognize()` above can
/// genuinely handle, rather than mirroring C#'s full 15-language
/// `Sdcb.PaddleOCR` list against an engine that can't back most of it yet
/// (see this module's own doc comment for why only `"en"` is wired up).
pub(crate) fn known_languages() -> &'static [(&'static str, &'static str)] {
    &[
        ("en", "English"),
        ("arabic", "Arabic / Persian / Urdu"),
        ("cyrillic", "Cyrillic"),
        ("devanagari", "Devanagari (Hi/Mr/Ne)"),
        ("eslav", "East Slavic (Ru/Uk/Be)"),
        ("greek", "Greek"),
        ("korean", "Korean"),
        ("latin", "Latin (Fr/De/Es/It/Pt…)"),
        ("tamil", "Tamil"),
        ("telugu", "Telugu"),
        ("thai", "Thai"),
    ]
}

/// Whether every model file `language` needs is already cached locally -
/// the real "Installed" check `dialogs::language_packs` needs, without
/// triggering a download the way calling `recognize()` would.
pub(crate) fn is_installed(language: &str) -> bool {
    let Ok(set) = model_set_for(language) else { return false };
    let dir = cache_dir();
    [set.det_file, set.rec_file, set.dict_file]
        .iter()
        .all(|f| dir.join(f).exists())
}

/// Downloads every model file `language` needs (skipping any already
/// cached, via `ensure_cached`'s own existing-file check), reporting
/// coarse per-file progress - the same per-file (not per-byte) precision
/// `addon_manager::install`'s own doc comment already documents as a
/// deliberate, accepted limitation elsewhere in this codebase for
/// multi-file downloads.
pub(crate) fn download_with_progress(language: &str, mut progress: impl FnMut(f64)) -> Result<(), String> {
    let set = model_set_for(language)?;
    let dir = cache_dir();
    let files = [set.det_file, set.rec_file, set.dict_file];
    for (i, f) in files.iter().enumerate() {
        ensure_cached(&dir, f)?;
        progress((i + 1) as f64 / files.len() as f64);
    }
    Ok(())
}

pub fn recognize(image_bytes: &[u8], language: &str) -> Result<OcrResult, String> {
    let (det, rec, dict) = ensure_models(language)?;

    // A fresh pipeline per call, not cached across calls the way the C#
    // original's `ConcurrentDictionary<string, Lazy<PaddleOcrAll>>` keeps
    // one warm instance per language for the process lifetime. The Phase 0
    // spike measured ~165ms to build the pipeline - negligible next to a
    // full scan+OCR page, so correctness first here; per-language instance
    // caching is a real, deliberate follow-up performance item, not
    // forgotten.
    let ocr = OAROCRBuilder::new(&det, &rec, &dict)
        .build()
        .map_err(|e| format!("failed to build PaddleOCR pipeline: {e}"))?;

    let img = image::load_from_memory(image_bytes)
        .map_err(|e| format!("failed to decode image: {e}"))?;

    let mut results = ocr
        .predict(vec![img.into()])
        .map_err(|e| format!("PaddleOCR inference failed: {e}"))?;
    let result = results.pop().ok_or("PaddleOCR returned no result")?;

    // Real fix, found via live testing: PP-OCR's recognition model has no
    // notion of text direction - it reads a cropped line's pixels strictly
    // left to right, so for an RTL script the raw output comes out
    // character-reversed relative to logical reading order (confirmed
    // live: rendering "مرحبا بالعالم" and recognizing it with the "arabic"
    // model returned the exact character-reversal "ملاعلاب ابحرم" - every
    // character was correctly recognized, only the order was backwards).
    // `Sdcb.PaddleOCR`/the C# original doesn't need this because .NET's
    // Uniscribe/DirectWrite text layer handles RTL display itself; this
    // Rust port stores plain strings, so the reversal has to happen here.
    let is_rtl = language == "arabic";

    let mut words = Vec::new();
    let mut text = String::new();
    for region in &result.text_regions {
        let mut region_text = region.text.as_ref().map(|t| t.to_string()).unwrap_or_default();
        if is_rtl {
            region_text = region_text.chars().rev().collect();
        }
        let confidence = region.confidence.unwrap_or(0.0);
        let b = &region.bounding_box;
        words.push(OcrWord {
            text: region_text.clone(),
            bounds: (b.x_min(), b.y_min(), b.x_max() - b.x_min(), b.y_max() - b.y_min()),
            confidence,
        });
        if !text.is_empty() {
            text.push('\n');
        }
        text.push_str(&region_text);
    }

    Ok(OcrResult { text, words })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Real end-to-end verification, not just a code review: downloads the
    /// real Greek model+dict (if not already cached) and runs real
    /// inference against a real rendered Greek-text image. Marked
    /// `#[ignore]` since it downloads ~8MB and needs network access -
    /// not something `cargo test --workspace` should do on every run.
    /// Run explicitly with `cargo test -p scanmaster-app --bin
    /// scanmaster-app ocr_paddle::tests::recognizes_real_greek_text --
    /// --ignored --nocapture`.
    #[test]
    #[ignore]
    fn recognizes_real_greek_text() {
        let path = std::env::temp_dir().join("greek_test.png");
        let bytes = std::fs::read(&path).expect("run the PowerShell image-render step first");
        let result = recognize(&bytes, "greek").expect("PaddleOCR recognize() failed");
        println!("[test] recognized text: {:?}", result.text);
        assert_eq!(result.text, "Καλημέρα κόσμε");
    }

    /// Same real end-to-end pattern as `recognizes_real_greek_text`, for a
    /// structurally different (right-to-left) script - also locks in the
    /// RTL character-reversal fix above (this exact string caught the bug
    /// live: without the fix, this assertion failed with the visually-
    /// reversed "ملاعلاب ابحرم" instead).
    #[test]
    #[ignore]
    fn recognizes_real_arabic_text() {
        let path = std::env::temp_dir().join("arabic_test.png");
        let bytes = std::fs::read(&path).expect("run the PowerShell image-render step first");
        let result = recognize(&bytes, "arabic").expect("PaddleOCR recognize() failed");
        println!("[test] recognized text: {:?}", result.text);
        assert_eq!(result.text, "مرحبا بالعالم");
    }
}
