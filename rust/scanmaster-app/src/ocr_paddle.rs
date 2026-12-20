//! PaddleOCR engine via `oar-ocr` (ONNX Runtime) - Rust port of
//! `legacy/ScanMaster.Core/Ocr/OcrEngines.cs`'s `PaddleOcrEngine`.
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
//! **Chinese, Japanese, Kannada (added 2.78.0)**: Simplified Chinese, Traditional Chinese and
//! Japanese all use one model that reads all three plus English: PP-OCRv5 mobile
//! (`pp-ocrv5_mobile_rec.onnx`, `ppocrv5_dict.txt`) until 2.79.0, PP-OCRv6 small
//! (`pp-ocrv6_small_*`, see `V6_DET_FILE`) since 2.80.0, with the v5 files kept as an offline fallback.
//! Kannada has only a PP-OCRv3 model upstream (`ka_pp-ocrv3_mobile_rec.onnx`), paired with
//! PaddleOCR's `ka_dict.txt` from a fixed commit. Measured on rendered test pages, PaddleOCR
//! beats Tesseract for Traditional Chinese and Japanese on scan-like images, ties on Simplified,
//! and is much WORSE than Tesseract for Kannada; the UI and help say so.

#![allow(dead_code)]

use std::io::Read;
use std::path::{Path, PathBuf};

use oar_ocr::oarocr::OAROCRBuilder;
use scanmaster_core::ocr::{OcrResult, OcrWord};

const RELEASE_BASE: &str = "https://github.com/GreatV/oar-ocr/releases/download/v0.3.0";
/// PP-OCRv6 (PaddleOCR 3.7.0, June 2026) ONNX files, mirrored by the same project's release v0.7.0.
const RELEASE_BASE_V6: &str = "https://github.com/GreatV/oar-ocr/releases/download/v0.7.0";

struct ModelSet {
    det_file: &'static str,
    rec_file: &'static str,
    dict_file: &'static str,
}

const DET_FILE: &str = "pp-ocrv5_mobile_det.onnx";
const CJK_REC_FILE: &str = "pp-ocrv5_mobile_rec.onnx";
const CJK_DICT_FILE: &str = "ppocrv5_dict.txt";

/// PP-OCRv6 "small" tier: one detector and one recogniser for Chinese (both scripts), Japanese
/// and English. Measured on the same test pages as the PP-OCRv5 models it replaces for these
/// languages: equal or lower error on every page, and no slower (see the 2.80.0 notes).
/// NOT used elsewhere: v6 does not cover Greek, Cyrillic, Korean, Arabic, the Indic scripts or
/// Thai (measured 20-100% errors there), and for English and Latin it only tied (one character
/// worse on one hard page), so those keep their PP-OCRv5 models. The "tiny" tier was rejected
/// (Japanese 42-53% errors) and "medium" is 3-4 times slower for no measured gain.
const V6_DET_FILE: &str = "pp-ocrv6_small_det.onnx";
const V6_REC_FILE: &str = "pp-ocrv6_small_rec.onnx";
const V6_DICT_FILE: &str = "ppocrv6_dict.txt";

/// The PP-OCRv5 set that Chinese and Japanese used before 2.80.0. Still pinned and still read: it is
/// the fallback when the v6 files cannot be downloaded and the v5 ones are already on disk.
fn legacy_cjk_set() -> ModelSet {
    ModelSet { det_file: DET_FILE, rec_file: CJK_REC_FILE, dict_file: CJK_DICT_FILE }
}

fn is_cjk_language(language: &str) -> bool {
    matches!(language, "chinese" | "zh" | "zh-cn" | "ch" | "chinese_cht" | "zh-tw" | "zh-hant" | "japanese" | "ja" | "japan")
}

/// The Kannada character list is not in the oar-ocr release; it is PaddleOCR's own file, taken from
/// a fixed commit of the official repository (Apache-2.0) and checked against the pinned hash.
const PADDLE_REPO_RAW: &str = "https://raw.githubusercontent.com/PaddlePaddle/PaddleOCR/8cce9b6fd7ccb50226d0c38f94054d81c29b8184/ppocr/utils/dict";

fn download_url(filename: &str) -> String {
    match filename {
        "ka_dict.txt" => format!("{PADDLE_REPO_RAW}/ka_dict.txt"),
        f if f.starts_with("pp-ocrv6_") || f.starts_with("ppocrv6_") => format!("{RELEASE_BASE_V6}/{f}"),
        _ => format!("{RELEASE_BASE}/{filename}"),
    }
}

/// The `PaddleDefs` languages; aliases (`zh`, `ja`, `kn`...) map to the same models.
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
        // One PP-OCRv6 model reads Simplified and Traditional Chinese, Japanese and English together
        // (it needs its own, matching detector as well).
        l if is_cjk_language(l) => {
            return Ok(ModelSet { det_file: V6_DET_FILE, rec_file: V6_REC_FILE, dict_file: V6_DICT_FILE });
        }
        // PP-OCRv3 is the newest Kannada model that exists; Tesseract reads Kannada far better (see the help).
        "kannada" | "kn" | "ka" => ("ka_pp-ocrv3_mobile_rec.onnx", "ka_dict.txt"),
        other => {
            return Err(format!(
                "PaddleOCR language '{other}' is not wired up yet."
            ))
        }
    };
    Ok(ModelSet { det_file: DET_FILE, rec_file, dict_file })
}

/// SHA-256 and size of every model file this engine downloads (release v0.3.0 of oar-ocr),
/// pinned so a damaged or replaced file is never used.
const PINNED_FILES: &[(&str, &str, u64)] = &[
    ("pp-ocrv5_mobile_det.onnx", "1eb7b4f7ab657ebd1c66d5f79bca7497f29768a2e3c15e52daecbba1a8e4a039", 4826518),
    ("en_pp-ocrv5_mobile_rec.onnx", "8307465d3c9ef2ba4055c3bd0be55aafe11f518630212b7598b70ccb376028ac", 7876014),
    ("ppocrv5_en_dict.txt", "e025a66d31f327ba0c232e03f407ae8d105e1e709e7ccb3f408aa778c24e70d6", 1416),
    ("arabic_pp-ocrv5_mobile_rec.onnx", "2768206d9a0ce48eba45b59619184e18161dde8f44115f029920ca17a9dc0384", 8026538),
    ("ppocrv5_arabic_dict.txt", "7f92f7dbb9b75a4787a83bfb4f6d14a8ab515525130c9d40a9036f61cf6999e9", 2369),
    ("cyrillic_pp-ocrv5_mobile_rec.onnx", "a18d96d7c8d73d90f2ed056549caa1de3a8e6cb744cccba16cd593ea8cd2d569", 8076390),
    ("ppocrv5_cyrillic_dict.txt", "db40aa52ceb112055be80c694afdf655d5d2c4f7873704524cc16a447ca913ba", 2781),
    ("devanagari_pp-ocrv5_mobile_rec.onnx", "b3d50774dfbec6ae02249ff79a925431a4381c8c6f86d342ff6e7b63e5fefa77", 7939902),
    ("ppocrv5_devanagari_dict.txt", "09c7440bfc5477e5c41052304b6b185aff8c4a5e8b2b4c23c1c706f6fe1ee9fc", 1943),
    ("el_pp-ocrv5_mobile_rec.onnx", "5a4a020e48e8783e035e1af135423c2161a363acab9ef16e48238c3d181f0f71", 7836326),
    ("ppocrv5_el_dict.txt", "31defc62c0c3ad3674a82da6192226a2ba98ef4ff014a7045cb88d59f9c3de31", 1103),
    ("eslav_pp-ocrv5_mobile_rec.onnx", "36a66a68097e88b103e0f60f489e88c7239d3ea79d96fbac2d80ac9d134944cd", 7915218),
    ("ppocrv5_eslav_dict.txt", "3e95f1581557162870cacdba5af91a4c6be2890710d395b0c3c7578e7ee5e6eb", 1663),
    ("korean_pp-ocrv5_mobile_rec.onnx", "2d7ed96308065a86103325d22af07a88c4d06afc009f21602a4882342c0cc054", 13446374),
    ("ppocrv5_korean_dict.txt", "a88071c68c01707489baa79ebe0405b7beb5cca229f4fc94cc3ef992328802d7", 47451),
    ("latin_pp-ocrv5_mobile_rec.onnx", "e3a6bfeea1c8a01d6fccfd480a0bd363fd907f8c65931e228bb2736f5c3e142f", 8069614),
    ("ppocrv5_latin_dict.txt", "ccbcc45730b3fbbd9050c5bc74db6a99067141ef1035e3d14889a84a6b9b1aff", 2616),
    ("ta_pp-ocrv5_mobile_rec.onnx", "508d07ac0e1806a8b8857ebf20bd8837d68d962c3fdba030cf0022238ba819b8", 7913282),
    ("ppocrv5_ta_dict.txt", "85b541352ae18dc6ba6d47152d8bf8adff6b0266e605d2eef2990c1bf466117b", 1723),
    ("te_pp-ocrv5_mobile_rec.onnx", "0957fc03425324d30afcd4342a5708687fd0c885a5c0987cae418e96dd761a60", 7926350),
    ("ppocrv5_te_dict.txt", "42f83f5d3fdb50778e4fa5b66c58d99a59ab7792151c5e74f34b8ffd7b61c9d6", 1831),
    // Chinese (Simplified and Traditional), Japanese, English: PP-OCRv5 mobile recognition + its 18,383-character list.
    ("pp-ocrv5_mobile_rec.onnx", "243a0f06d826761323e9045e9b113ab2c191c3aa50565585e628300b8eda0224", 16562373),
    ("ppocrv5_dict.txt", "d1979e9f794c464c0d2e0b70a7fe14dd978e9dc644c0e71f14158cdf8342af1b", 74012),
    // Chinese, Japanese (2.80.0): PP-OCRv6 small, from oar-ocr release v0.7.0 (PaddleOCR, Apache-2.0).
    ("pp-ocrv6_small_det.onnx", "d73e0058b7a8086bbd57f3d10b8bcd4ff95363f67e06e2762b5e814fe9c9410e", 9880512),
    ("pp-ocrv6_small_rec.onnx", "5435fd747c9e0efe15a96d0b378d5bd157e9492ed8fd80edf08f30d02fa24634", 21159378),
    ("ppocrv6_dict.txt", "b5f2bfe2bdd9448429e3e82b51c789775d9b42f2403d082b00662eb77e401c5d", 74947),
    // Kannada: PP-OCRv3 (no newer one exists) + PaddleOCR's ka_dict.txt.
    ("ka_pp-ocrv3_mobile_rec.onnx", "e9592deee670c7ae3b21a7f6ad5d73f080628a30d8f00d26c668cfa3b493de04", 8993741),
    ("ka_dict.txt", "fad3f765943275eec2134a6fbc9b52785426641104d4e7db3a159dc73f341dde", 452),
    ("th_pp-ocrv5_mobile_rec.onnx","5f6ee21242691681261fee01bc39867da9cc8ff9b889f2f048b3cb7f74380217", 7918606),
    ("ppocrv5_th_dict.txt", "57f5406f94bb6688fb7077f7be65f08bbd71cecf48c01ea26c522cb5c4836b7a", 1767),
    // Equation recognition (`ocr_formulas.rs`): page layout, formulas to LaTeX, its tokenizer.
    ("pp-doclayout-m.onnx", "8e458bfc919bbf7a35be9802485b5cd30151cb356364cfad09911d2ee1fc1f76", 23496727),
    ("pp-formulanet-s.onnx", "0ee32c7bfbd9e586364f89f71860476ccb5334e35674a61f3df5e0553d6a6dcc", 231878904),
    ("unimernet_tokenizer.json", "2811d82701ec97c192fa256aa2b4516929373870ae660326cc5b1dc879b95ff2", 2140014),
];

/// Whether PaddleOCR can run here: the engine is linked into the program, so what it needs
/// is a place to keep its models. (This used to say yes without looking.)
pub fn is_available() -> bool {
    let dir = cache_dir();
    std::fs::create_dir_all(&dir).is_ok() && {
        let probe = dir.join(".write-test");
        let ok = std::fs::write(&probe, b"x").is_ok();
        let _ = std::fs::remove_file(&probe);
        ok
    }
}

fn cache_dir() -> PathBuf {
    // `%LOCALAPPDATA%\ScanMaster\models\paddle`, or the temporary folder if that is not set.
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    base.join("ScanMaster").join("models").join("paddle")
}

fn pinned(filename: &str) -> Option<(&'static str, u64)> {
    PINNED_FILES.iter().find(|(name, _, _)| *name == filename).map(|(_, hash, size)| (*hash, *size))
}

/// Whether `path` is the file that was pinned: its size at once, its SHA-256 the first time it
/// is looked at in this run (a model is read often and hashing it each time would be waste).
fn is_intact(path: &Path, filename: &str, check_hash: bool) -> bool {
    let Some((hash, size)) = pinned(filename) else { return path.is_file() };
    match std::fs::metadata(path) {
        Ok(m) if m.is_file() && m.len() == size => {}
        _ => return false,
    }
    !check_hash || scanmaster_core::download_verify::sha256_hex_file(path).is_ok_and(|actual| actual.eq_ignore_ascii_case(hash))
}

fn ensure_cached(dir: &Path, filename: &str) -> Result<PathBuf, String> {
    static VERIFIED: std::sync::Mutex<Vec<PathBuf>> = std::sync::Mutex::new(Vec::new());
    let dest = dir.join(filename);
    let already_verified = VERIFIED.lock().map(|v| v.contains(&dest)).unwrap_or(false);
    if dest.exists() {
        if is_intact(&dest, filename, !already_verified) {
            if let Ok(mut v) = VERIFIED.lock() {
                v.push(dest.clone());
            }
            return Ok(dest);
        }
        // Damaged, cut short or not what was pinned: fetched again.
        scanmaster_core::logging::log_warn("Paddle", &format!("{filename} in the model cache is damaged; downloading it again"));
        let _ = std::fs::remove_file(&dest);
    }
    std::fs::create_dir_all(dir).map_err(|e| format!("failed to create model cache dir: {e}"))?;

    let url = download_url(filename);
    let response = ureq::get(&url)
        .call()
        .map_err(|e| format!("failed to download {filename}: {e}"))?;
    let max = pinned(filename).map(|(_, size)| size).unwrap_or(256 * 1024 * 1024);
    let bytes = scanmaster_core::limits::read_limited(response.into_body().into_reader(), max)
        .map_err(|e| format!("failed to read {filename} response body: {e}"))?;
    // The bytes are checked before they are written under the name the engine will use.
    if let Some((hash, size)) = pinned(filename) {
        let actual = scanmaster_core::download_verify::sha256_hex_bytes(&bytes);
        if bytes.len() as u64 != size || !actual.eq_ignore_ascii_case(hash) {
            return Err(format!("{filename} was not downloaded correctly (it does not match the file this version expects); try again later"));
        }
    }

    let tmp_dest = dir.join(format!("{filename}.download"));
    std::fs::write(&tmp_dest, &bytes).map_err(|e| format!("failed to write {filename}: {e}"))?;
    if dest.exists() {
        let _ = std::fs::remove_file(&dest);
    }
    std::fs::rename(&tmp_dest, &dest).map_err(|e| format!("failed to finalize {filename}: {e}"))?;
    if let Ok(mut v) = VERIFIED.lock() {
        v.push(dest.clone());
    }
    Ok(dest)
}

/// The text-reading models for `language`, or English ones when it has none here
/// (used by the equation pipeline, which reads text in whatever language the page has).
pub(crate) fn models_for(language: &str) -> Result<(PathBuf, PathBuf, PathBuf), String> {
    let language = if model_set_for(language).is_ok() { language } else { "en" };
    ensure_models(language)
}

/// One pinned model file from the cache, downloaded if it is not there.
pub(crate) fn ensure_cached_model(filename: &str) -> Result<PathBuf, String> {
    ensure_cached(&cache_dir(), filename)
}

pub(crate) fn model_is_cached(filename: &str) -> bool {
    is_intact(&cache_dir().join(filename), filename, false)
}

fn ensure_models(language: &str) -> Result<(PathBuf, PathBuf, PathBuf), String> {
    let set = model_set_for(language)?;
    let dir = cache_dir();
    let fetch = |set: &ModelSet| -> Result<(PathBuf, PathBuf, PathBuf), String> {
        Ok((ensure_cached(&dir, set.det_file)?, ensure_cached(&dir, set.rec_file)?, ensure_cached(&dir, set.dict_file)?))
    };
    match fetch(&set) {
        Ok(paths) => Ok(paths),
        // Chinese and Japanese worked with the PP-OCRv5 files before 2.80.0: if the new ones cannot be
        // fetched (offline) but the old ones are there, keep reading rather than fail.
        Err(e) if is_cjk_language(language) => {
            let old = legacy_cjk_set();
            if [old.det_file, old.rec_file, old.dict_file].iter().all(|f| is_intact(&dir.join(f), f, true)) {
                scanmaster_core::logging::log_warn("Paddle", &format!("PP-OCRv6 files unavailable ({e}); using the PP-OCRv5 files already on disk"));
                fetch(&old)
            } else {
                Err(e)
            }
        }
        Err(e) => Err(e),
    }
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
        ("chinese", "Chinese, Simplified"),
        ("chinese_cht", "Chinese, Traditional"),
        ("japanese", "Japanese"),
        ("kannada", "Kannada, Tesseract is more accurate"),
    ]
}

/// Whether every model file `language` needs is already cached locally -
/// the real "Installed" check `dialogs::language_packs` needs, without
/// triggering a download the way calling `recognize()` would.
pub(crate) fn is_installed(language: &str) -> bool {
    let Ok(set) = model_set_for(language) else { return false };
    let dir = cache_dir();
    // A file counts only if it is the size that was pinned, so a half-downloaded one does not.
    [set.det_file, set.rec_file, set.dict_file]
        .iter()
        .all(|f| is_intact(&dir.join(f), f, false))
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
    // The detector lists lines from the top down, which reads straight across columns.
    let quads: Vec<_> = result.text_regions.iter().map(|r| r.bounding_box.points.iter().map(|p| (p.x, p.y)).collect()).collect();
    for i in scanmaster_core::reading_order::column_order(&quads, is_rtl) {
        let region = &result.text_regions[i];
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

    #[test]
    fn chinese_japanese_and_kannada_are_wired_with_a_paired_model_and_list() {
        for code in ["chinese", "chinese_cht", "japanese", "zh", "zh-TW", "ja", "japan"] {
            let set = model_set_for(&code.to_ascii_lowercase()).unwrap_or_else(|e| panic!("{code}: {e}"));
            assert_eq!((set.det_file, set.rec_file, set.dict_file), ("pp-ocrv6_small_det.onnx", "pp-ocrv6_small_rec.onnx", "ppocrv6_dict.txt"), "{code}");
        }
        for code in ["kannada", "kn", "ka"] {
            let set = model_set_for(code).unwrap();
            assert_eq!((set.rec_file, set.dict_file), ("ka_pp-ocrv3_mobile_rec.onnx", "ka_dict.txt"), "{code}");
        }
        let names: Vec<&str> = known_languages().iter().map(|l| l.0).collect();
        for code in ["chinese", "chinese_cht", "japanese", "kannada"] {
            assert!(names.contains(&code), "{code} is offered");
        }
        assert!(download_url("ka_dict.txt").contains("raw.githubusercontent.com/PaddlePaddle/PaddleOCR/8cce9b6f"));
        assert!(download_url("pp-ocrv5_mobile_rec.onnx").starts_with(RELEASE_BASE));
        assert!(download_url("pp-ocrv6_small_rec.onnx").ends_with("/v0.7.0/pp-ocrv6_small_rec.onnx"));
        assert!(download_url("ppocrv6_dict.txt").ends_with("/v0.7.0/ppocrv6_dict.txt"));
    }

    /// Every language except Chinese and Japanese must keep exactly the PP-OCRv5 (or v3 Kannada) files it
    /// had before the 2.80.0 move to PP-OCRv6: v6 measured worse or no better there.
    #[test]
    fn only_chinese_and_japanese_moved_to_v6() {
        for (code, _) in known_languages() {
            let set = model_set_for(code).unwrap();
            let v6 = set.rec_file.contains("ocrv6");
            let cjk = matches!(*code, "chinese" | "chinese_cht" | "japanese");
            assert_eq!(v6, cjk, "{code}");
            assert_eq!(set.det_file.contains("ocrv6"), cjk, "{code} detector matches its recogniser");
        }
        let old = legacy_cjk_set();
        assert_eq!((old.rec_file, old.dict_file), ("pp-ocrv5_mobile_rec.onnx", "ppocrv5_dict.txt"));
        assert!(pinned(old.rec_file).is_some(), "the fallback files stay pinned");
    }

    /// The pinned v6 hashes are those of the files that were benchmarked.
    #[test]
    fn v6_files_are_pinned_to_the_benchmarked_hashes() {
        assert_eq!(pinned("pp-ocrv6_small_det.onnx"), Some(("d73e0058b7a8086bbd57f3d10b8bcd4ff95363f67e06e2762b5e814fe9c9410e", 9880512)));
        assert_eq!(pinned("pp-ocrv6_small_rec.onnx"), Some(("5435fd747c9e0efe15a96d0b378d5bd157e9492ed8fd80edf08f30d02fa24634", 21159378)));
        assert_eq!(pinned("ppocrv6_dict.txt"), Some(("b5f2bfe2bdd9448429e3e82b51c789775d9b42f2403d082b00662eb77e401c5d", 74947)));
    }

    fn cer(reference: &str, hypothesis: &str) -> f64 {
        let strip = |s: &str| s.chars().filter(|c| !c.is_whitespace()).collect::<Vec<_>>();
        let (a, b) = (strip(reference), strip(hypothesis));
        let mut prev: Vec<usize> = (0..=b.len()).collect();
        for (i, ca) in a.iter().enumerate() {
            let mut cur = vec![i + 1];
            for (j, cb) in b.iter().enumerate() {
                cur.push((prev[j + 1] + 1).min(cur[j] + 1).min(prev[j] + usize::from(ca != cb)));
            }
            prev = cur;
        }
        100.0 * prev[b.len()] as f64 / a.len().max(1) as f64
    }

    /// Real engine over the benchmark pages (folder in `SCANMASTER_OCR_BENCH_PAGES`, with `truth.json`):
    /// Chinese and Japanese must read each page no worse than the PP-OCRv5 baseline measured before the
    /// change (character error rate in %, with a little slack for rounding). Needs the network once.
    #[test]
    #[ignore]
    fn cjk_accuracy_is_not_below_the_pp_ocrv5_baseline() {
        let dir = std::path::PathBuf::from(std::env::var("SCANMASTER_OCR_BENCH_PAGES").expect("set SCANMASTER_OCR_BENCH_PAGES"));
        let truth: serde_json::Value = serde_json::from_slice(&std::fs::read(dir.join("truth.json")).unwrap()).unwrap();
        // (language, page, PP-OCRv5 error % measured before the change)
        let baseline = [
            ("chinese", "chinese__clean.png", 0.0), ("chinese", "chinese__scan.png", 5.1), ("chinese", "chinese__hard.png", 2.5),
            ("chinese_cht", "chinese_cht__clean.png", 0.0), ("chinese_cht", "chinese_cht__scan.png", 6.8), ("chinese_cht", "chinese_cht__hard.png", 16.0),
            ("japanese", "japanese__clean.png", 0.0), ("japanese", "japanese__scan.png", 2.5), ("japanese", "japanese__hard.png", 5.1),
        ];
        for (language, page, v5_error) in baseline {
            let reference: String = truth[page].as_array().unwrap().iter().map(|l| l.as_str().unwrap()).collect();
            let result = recognize(&std::fs::read(dir.join(page)).unwrap(), language).unwrap();
            let hypothesis: String = result.words.iter().map(|w| w.text.as_str()).collect();
            let error = cer(&reference, &hypothesis);
            println!("[bench] {page}: {error:.1}% (v5 baseline {v5_error}%)");
            assert!(error <= v5_error + 0.5, "{page}: {error:.1}% is worse than the v5 baseline {v5_error}%");
            assert!(!result.words.is_empty() && result.words.iter().all(|w| w.bounds.2 > 0.0 && w.bounds.3 > 0.0));
        }
    }

    /// Downloads the real models (hash-checked) and reads the rendered pages in the folder named by
    /// `SCANMASTER_CJK_TEST_DIR` (`zh_clean.png`, `ja_clean.png`, `kn_clean.png`). Needs the network.
    #[test]
    #[ignore]
    fn reads_real_chinese_japanese_and_kannada_pages_after_downloading() {
        let dir = std::path::PathBuf::from(std::env::var("SCANMASTER_CJK_TEST_DIR").expect("set SCANMASTER_CJK_TEST_DIR"));
        for (language, file, expect) in [("chinese", "zh_clean.png", "视障人士"), ("japanese", "ja_clean.png", "公園を散歩"), ("kannada", "kn_clean.png", "ಓದುವ")] {
            download_with_progress(language, |_| {}).unwrap();
            assert!(is_installed(language), "{language}");
            let text = recognize(&std::fs::read(dir.join(file)).unwrap(), language).unwrap().text;
            println!("[test] {language}: {text:?}");
            assert!(text.contains(expect), "{language}: {text:?}");
        }
    }

    #[test]
    fn every_model_file_that_is_used_has_a_pin() {
        for language in known_languages() {
            let set = model_set_for(language.0).unwrap();
            for file in [set.det_file, set.rec_file, set.dict_file] {
                let (hash, size) = pinned(file).unwrap_or_else(|| panic!("{file} has no pinned hash"));
                assert_eq!(hash.len(), 64, "{file}");
                assert!(size > 0);
            }
        }
    }

    #[test]
    fn a_cached_file_is_intact_only_if_it_is_the_pinned_size_and_hash() {
        let dir = std::env::temp_dir().join(format!("scanmaster_paddle_cache_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = "ppocrv5_en_dict.txt"; // 1416 bytes pinned
        let path = dir.join(file);
        assert!(!is_intact(&path, file, false), "missing");
        std::fs::write(&path, b"short").unwrap();
        assert!(!is_intact(&path, file, false), "the wrong size");
        std::fs::write(&path, vec![b'x'; 1416]).unwrap();
        assert!(is_intact(&path, file, false), "the right size passes the quick check");
        assert!(!is_intact(&path, file, true), "the right size but not the pinned content fails the full check");
        std::fs::create_dir_all(dir.join("folder.txt")).unwrap();
        assert!(!is_intact(&dir.join("folder.txt"), file, false), "a folder is not a model file");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
