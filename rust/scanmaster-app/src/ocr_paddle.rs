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
//! **Real, deliberate scope cut for this pass, not silently narrowed**:
//! only English (`"en"`) is wired up. `LanguagePackManager.cs`'s
//! `PaddleDefs` list covers 15 languages; porting the full language->model-
//! filename map is separate follow-up work, tracked the same way DTWAIN's
//! real-hardware gap was - a real, working single-language path now, rather
//! than a stub covering all 15 that's untested against any of them.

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

/// English only for now - see this module's own doc comment on why.
fn model_set_for(language: &str) -> Result<ModelSet, String> {
    match language {
        "en" => Ok(ModelSet {
            det_file: "pp-ocrv5_mobile_det.onnx",
            rec_file: "en_pp-ocrv5_mobile_rec.onnx",
            dict_file: "ppocrv5_en_dict.txt",
        }),
        other => Err(format!(
            "PaddleOCR language '{other}' is not wired up yet (only 'en' is supported so far)."
        )),
    }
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
    &[("en", "English")]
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

    let mut words = Vec::new();
    let mut text = String::new();
    for region in &result.text_regions {
        let region_text = region.text.as_ref().map(|t| t.to_string()).unwrap_or_default();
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
