//! Tesseract OCR engine - Rust port of
//! `legacy/ScanMaster.Core/Ocr/TesseractOcrEngine.cs`.
//!
//! **A real architecture choice, not the C# original's approach**: the C#
//! engine FFI-links `libtesseract`/leptonica via the `Tesseract` NuGet
//! package's managed P/Invoke wrapper. Binding that natively from Rust
//! (via `leptess`/`tesseract-sys`) needs `bindgen` against installed
//! Tesseract/Leptonica dev headers - not available in this sandbox, and
//! not needed anyway: this repo already bundles a REAL, working
//! `tools/tesseract/tesseract.exe` (v5.4.0, confirmed via `--version`) plus
//! a full `tessdata/` directory for the C# app's own use. Shelling out to
//! that bundled CLI binary is the exact same "delegate to an already-
//! correct external tool" pattern this project already used for CHM
//! (`hh.exe`, `chm.rs`) and ODT (`pandoc.exe`, `pandoc.rs`) - reused here
//! rather than re-derived, including the identical spawn/poll/timeout
//! subprocess plumbing from `pandoc.rs`'s `run_pandoc`.
//!
//! Word-level bounding boxes + confidence come from Tesseract's own `tsv`
//! output config (`tesseract <in> <out> tsv`) - a real, documented output
//! format (confirmed by actually running the bundled binary against a real
//! test image before writing the parser, not guessed), not the plain-text
//! `stdout` capture a naive port might reach for first. TSV columns:
//! `level page_num block_num par_num line_num word_num left top width
//! height conf text` - level 5 rows are individual words with a real
//! `conf` (0-100); levels 1-4 (page/block/par/line) are structural rows
//! with `conf == -1` and empty `text`, skipped here.

// Not wired into any menu/command yet - same staging as `ocr_windows.rs`/
// `ocr_paddle.rs`.
#![allow(dead_code)]

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use scanmaster_core::ocr::{OcrResult, OcrWord};

const TESSERACT_TIMEOUT: Duration = Duration::from_secs(60);

/// Whether the bundled `tesseract.exe` can actually be found - mirrors
/// `TesseractOcrEngine.Available`'s "does the data directory exist" check,
/// adapted to this port's subprocess architecture (the real availability
/// question here is "can we find and run the binary", not "is a data
/// directory present" - `find_tessdata` is folded into `recognize` itself
/// since a missing tessdata dir is a real, per-call failure mode
/// `tesseract.exe` itself already reports clearly).
pub fn is_available() -> bool {
    find_tesseract().exists() || which_on_path("tesseract").is_some()
}

/// The Tesseract executable, its tessdata folder and the `-l` code for
/// `language`, for tools that drive Tesseract themselves (Docling). `None`
/// when Tesseract isn't installed.
pub fn setup_for(language: &str) -> Option<(PathBuf, Option<PathBuf>, String)> {
    let exe = find_tesseract();
    let exe = if exe.exists() { exe } else { which_on_path("tesseract")? };
    let tessdata = find_tessdata(&exe);
    Some((exe, tessdata, resolve_lang(language)))
}

pub fn recognize(image_bytes: &[u8], language: &str) -> Result<OcrResult, String> {
    let exe = find_tesseract();
    let exe = if exe.exists() {
        exe
    } else {
        which_on_path("tesseract").ok_or_else(|| {
            "Tesseract is not installed or bundled. Expected tools/tesseract/tesseract.exe \
             next to the application, or 'tesseract' on PATH."
                .to_string()
        })?
    };

    let tessdata_dir = find_tessdata(&exe);
    let lang = resolve_lang(language);

    let tmp = std::env::temp_dir();
    let stem = format!("sm_tess_{}", random_hex());
    let input_path = tmp.join(format!("{stem}.png"));
    let output_base = tmp.join(&stem);
    let output_tsv = tmp.join(format!("{stem}.tsv"));

    std::fs::write(&input_path, image_bytes).map_err(|e| format!("failed to write temp image: {e}"))?;

    let result = (|| -> Result<OcrResult, String> {
        let mut args: Vec<std::ffi::OsString> = vec![
            input_path.as_os_str().to_os_string(),
            output_base.as_os_str().to_os_string(),
            "-l".into(),
            lang.into(),
        ];
        if let Some(dir) = &tessdata_dir {
            args.push("--tessdata-dir".into());
            args.push(dir.as_os_str().to_os_string());
        }
        args.push("tsv".into());

        run_tesseract(&exe, &args)?;

        let tsv = std::fs::read_to_string(&output_tsv)
            .map_err(|e| format!("failed to read Tesseract TSV output: {e}"))?;
        Ok(parse_tsv(&tsv))
    })();

    let _ = std::fs::remove_file(&input_path);
    let _ = std::fs::remove_file(&output_tsv);
    result
}

/// How far to turn a page so its text reads upright (90, 180 or 270 degrees
/// clockwise), from Tesseract's orientation detection (`--psm 0`, the
/// bundled `osd` data); None when upright, unsure, or Tesseract/osd is
/// missing.
pub fn detect_rotation(image_bytes: &[u8]) -> Option<u32> {
    detect_orientation(image_bytes).and_then(|(rotate, confidence)| (matches!(rotate, 90 | 180 | 270) && confidence >= 2.0).then_some(rotate))
}

/// Tesseract's orientation answer for a page: how far to turn it clockwise (0, 90, 180 or 270 degrees) and
/// how sure it is (its own scale: over 2 is sure; a page of little text can be right with under 1). None when
/// Tesseract or its orientation data is missing, or it could not tell at all.
pub fn detect_orientation(image_bytes: &[u8]) -> Option<(u32, f32)> {
    let exe = find_tesseract();
    let exe = if exe.exists() { exe } else { which_on_path("tesseract")? };
    let tessdata_dir = find_tessdata(&exe);
    if let Some(dir) = &tessdata_dir {
        if !dir.join("osd.traineddata").exists() {
            return None;
        }
    }
    let tmp = std::env::temp_dir();
    let stem = format!("sm_osd_{}", random_hex());
    let input_path = tmp.join(format!("{stem}.png"));
    let output_base = tmp.join(&stem);
    let output_osd = tmp.join(format!("{stem}.osd"));
    std::fs::write(&input_path, image_bytes).ok()?;
    let mut args: Vec<std::ffi::OsString> =
        vec![input_path.as_os_str().to_os_string(), output_base.as_os_str().to_os_string(), "--psm".into(), "0".into(), "-l".into(), "osd".into()];
    if let Some(dir) = &tessdata_dir {
        args.push("--tessdata-dir".into());
        args.push(dir.as_os_str().to_os_string());
    }
    let ran = run_tesseract(&exe, &args);
    let osd = std::fs::read_to_string(&output_osd).unwrap_or_default();
    let _ = std::fs::remove_file(&input_path);
    let _ = std::fs::remove_file(&output_osd);
    ran.ok()?;
    parse_osd(&osd)
}

/// A page's reading quality under Tesseract: the sum over its confidently read words (60% or better, at least
/// three letters) of how sure it was. Text the right way up scores in the hundreds; upside down, a handful.
pub fn reading_quality(image_bytes: &[u8], language: &str) -> f32 {
    recognize(image_bytes, language)
        .map(|r| {
            r.words
                .iter()
                .filter(|w| w.confidence >= 0.6 && w.text.chars().filter(|c| c.is_alphabetic()).count() >= 3)
                .map(|w| w.confidence)
                .sum()
        })
        .unwrap_or(0.0)
}

/// "Rotate: 90" and "Orientation confidence: 4.2" (Tesseract's own scale; under ~2 is
/// a guess, e.g. on a picture or a nearly empty page).
fn parse_osd(osd: &str) -> Option<(u32, f32)> {
    let value = |key: &str| osd.lines().find_map(|l| l.strip_prefix(key)).map(str::trim);
    let rotate: u32 = value("Rotate:")?.parse().ok()?;
    let confidence: f32 = value("Orientation confidence:").and_then(|c| c.parse().ok()).unwrap_or(0.0);
    // Tesseract counts its angles anticlockwise ("Rotate: 90" is a page lying on its side with its text
    // running top to bottom, which is put right by turning it 90 degrees anticlockwise); they are given here
    // clockwise, as the pictures are turned.
    matches!(rotate, 0 | 90 | 180 | 270).then_some(((360 - rotate) % 360, confidence))
}

// ---------------------------------------------------------------------------
// TSV parsing
// ---------------------------------------------------------------------------

fn parse_tsv(tsv: &str) -> OcrResult {
    let mut words = Vec::new();
    let mut text = String::new();
    let mut last_line_key: Option<(i64, i64, i64, i64)> = None;

    for row in tsv.lines().skip(1) {
        let cols: Vec<&str> = row.split('\t').collect();
        if cols.len() < 12 {
            continue;
        }
        let level = cols[0];
        if level != "5" {
            continue;
        }
        let (Ok(block), Ok(par), Ok(line), Ok(left), Ok(top), Ok(width), Ok(height), Ok(conf)) = (
            cols[2].parse::<i64>(),
            cols[3].parse::<i64>(),
            cols[4].parse::<i64>(),
            cols[6].parse::<f32>(),
            cols[7].parse::<f32>(),
            cols[8].parse::<f32>(),
            cols[9].parse::<f32>(),
            cols[10].parse::<f32>(),
        ) else {
            continue;
        };
        let word_text = cols[11];
        if conf < 0.0 {
            continue;
        }

        let line_key = (block, par, line, 0);
        if last_line_key.is_some() && last_line_key != Some(line_key) {
            text.push('\n');
        } else if !text.is_empty() && last_line_key == Some(line_key) {
            text.push(' ');
        }
        last_line_key = Some(line_key);

        text.push_str(word_text);
        words.push(OcrWord {
            text: word_text.to_string(),
            bounds: (left, top, width, height),
            confidence: conf / 100.0,
        });
    }

    OcrResult { text, words }
}

// ---------------------------------------------------------------------------
// Language mapping - direct port of `TesseractOcrEngine.MapLanguage`
// ---------------------------------------------------------------------------

/// Real bug fixed here: `map_language` only ever covers ~35 BCP-47 codes,
/// silently collapsing anything else (e.g. `chi_tra`, `ben`, `tam`, `guj` -
/// any of the ~85 OTHER languages this app actually bundles `.traineddata`
/// for) to English. That was invisible while the PDF Import/Scan/
/// Preferences language dropdowns only ever offered those same ~35 codes
/// anyway - but now that `language_packs::installed_codes_for_engine`
/// drives those dropdowns from the REAL installed tessdata directory, a
/// user picking e.g. "Chinese (Traditional)" would otherwise have silently
/// gotten English-language OCR back with no error. If `language` already
/// exactly matches an installed `.traineddata` stem (case-insensitive -
/// exactly what the language dropdowns now populate the combo with), it's
/// used verbatim; only an actual BCP-47 tag from some other caller (e.g. a
/// document's own `metadata.language` field) falls through to the old
/// narrow mapping.
fn resolve_lang(language: &str) -> String {
    let installed = crate::language_packs::installed_tesseract_codes();
    if installed.iter().any(|c| c.eq_ignore_ascii_case(language)) {
        return language.to_ascii_lowercase();
    }
    map_language(language).to_string()
}

fn map_language(bcp47: &str) -> &'static str {
    let lower = bcp47.to_ascii_lowercase();
    let exact = match lower.as_str() {
        "en" | "en-us" | "en-gb" => "eng",
        "af" => "afr",
        "sq" => "sqi",
        "ar" => "ara",
        "zh" | "zh-cn" => "chi_sim",
        "zh-tw" => "chi_tra",
        "hr" => "hrv",
        "cs" => "ces",
        "da" => "dan",
        "nl" => "nld",
        "fi" => "fin",
        "fr" => "fra",
        "de" => "deu",
        "el" => "ell",
        "he" => "heb",
        "hu" => "hun",
        "id" => "ind",
        "it" => "ita",
        "ja" => "jpn",
        "ko" => "kor",
        "ms" => "msa",
        "nb" => "nor",
        "pl" => "pol",
        "pt" => "por",
        "ro" => "ron",
        "ru" => "rus",
        "sk" => "slk",
        "sl" => "slv",
        "es" => "spa",
        "sv" => "swe",
        "tl" => "tgl",
        "th" => "tha",
        "tr" => "tur",
        "uk" => "ukr",
        "vi" => "vie",
        _ => "",
    };
    if !exact.is_empty() {
        return exact;
    }
    // Language-only prefix fallback, matching the C# original's
    // `bcp47.Split('-')[0]` retry.
    let prefix = lower.split('-').next().unwrap_or("");
    map_language_prefix(prefix)
}

fn map_language_prefix(prefix: &str) -> &'static str {
    match prefix {
        "en" => "eng",
        "af" => "afr",
        "sq" => "sqi",
        "ar" => "ara",
        "zh" => "chi_sim",
        "hr" => "hrv",
        "cs" => "ces",
        "da" => "dan",
        "nl" => "nld",
        "fi" => "fin",
        "fr" => "fra",
        "de" => "deu",
        "el" => "ell",
        "he" => "heb",
        "hu" => "hun",
        "id" => "ind",
        "it" => "ita",
        "ja" => "jpn",
        "ko" => "kor",
        "ms" => "msa",
        "nb" => "nor",
        "pl" => "pol",
        "pt" => "por",
        "ro" => "ron",
        "ru" => "rus",
        "sk" => "slk",
        "sl" => "slv",
        "es" => "spa",
        "sv" => "swe",
        "tl" => "tgl",
        "th" => "tha",
        "tr" => "tur",
        "uk" => "ukr",
        "vi" => "vie",
        _ => "eng",
    }
}

// ---------------------------------------------------------------------------
// Binary/tessdata discovery
// ---------------------------------------------------------------------------

/// Same two-tier shape as `pandoc.rs`'s `find_pandoc` (bundled `tools/`
/// subfolder next to the running executable, else bare name on `PATH`),
/// rooted at `tools/tesseract/tesseract.exe` to match this repo's real
/// existing bundle layout.
/// Real bug fixed here: this used to look for `tools/tesseract/tesseract.exe`
/// next to `current_exe()` directly - correct for a flat dev-build layout
/// (`target/debug/scanmaster-app.exe`), but wrong for the actual shipped
/// layout, where the running binary is `app\ScanMaster.exe` and `tools\`
/// is a SIBLING of `app\`, one level up, not inside it. That mismatch
/// masked itself throughout most of this port's testing because this dev
/// machine happens to have a real `tesseract` on `PATH` (the
/// `which_on_path` fallback in `is_available`/`recognize` silently covered
/// for it) - only visible in a real packaged install/portable build with
/// no system-wide Tesseract, which is exactly what a user reported: "PDF
/// import says Tesseract is not installed. It is installed in tools."
/// `AppPaths::resolve()` already has the correct, already-tested walk-up-
/// to-the-real-install-root logic (`find_home` checks whether app_base's
/// PARENT has a `tools/`/`help/` folder) - it just was never plugged into
/// this module. Falls back to the old flat-layout guess, then bare
/// `tesseract` on PATH, so nothing regresses for a dev/cargo-run layout.
fn find_tesseract() -> PathBuf {
    if let Ok(paths) = crate::app_paths::AppPaths::resolve() {
        let bundled = paths.find_tool("tesseract");
        if bundled.exists() {
            return bundled;
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(exe_dir) = exe.parent() {
            let bundled = exe_dir.join("tools").join("tesseract").join("tesseract.exe");
            if bundled.exists() {
                return bundled;
            }
        }
    }
    PathBuf::from("tesseract")
}

fn find_tessdata(tesseract_exe: &Path) -> Option<PathBuf> {
    let dir = tesseract_exe.parent()?.join("tessdata");
    if dir.exists() {
        Some(dir)
    } else {
        None
    }
}

fn which_on_path(name: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let candidate = dir.join(format!("{name}.exe"));
        if candidate.exists() {
            return Some(candidate);
        }
    }
    None
}

fn random_hex() -> String {
    use std::hash::{Hash, Hasher};
    use std::time::{SystemTime, UNIX_EPOCH};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos().hash(&mut hasher);
    std::process::id().hash(&mut hasher);
    format!("{:016x}", hasher.finish())
}

// ---------------------------------------------------------------------------
// Subprocess plumbing - identical spawn/poll/timeout shape to
// `pandoc.rs::run_pandoc`, reused rather than re-derived.
// ---------------------------------------------------------------------------

fn run_tesseract(exe: &Path, args: &[std::ffi::OsString]) -> Result<(), String> {
    let mut child = crate::ffmpeg::NoWindow::no_window(&mut Command::new(exe))
        .args(args)
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("failed to start Tesseract: {e}"))?;

    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let mut stderr_text = String::new();
                if let Some(mut stderr) = child.stderr.take() {
                    let _ = stderr.read_to_string(&mut stderr_text);
                }
                if !status.success() {
                    return Err(format!(
                        "Tesseract exited with code {}: {stderr_text}",
                        status.code().unwrap_or(-1)
                    ));
                }
                return Ok(());
            }
            Ok(None) => {
                if start.elapsed() > TESSERACT_TIMEOUT {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err("Tesseract did not complete within 60 seconds.".to_string());
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(e) => return Err(format!("failed to wait on Tesseract: {e}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Real TSV captured from running the bundled tesseract.exe against a
    // 3-line test image (see the module doc comment), not hand-fabricated.
    const SAMPLE_TSV: &str = "level\tpage_num\tblock_num\tpar_num\tline_num\tword_num\tleft\ttop\twidth\theight\tconf\ttext\n\
1\t1\t0\t0\t0\t0\t0\t0\t900\t300\t-1\t\n\
2\t1\t1\t0\t0\t0\t27\t47\t746\t34\t-1\t\n\
3\t1\t1\t1\t0\t0\t27\t47\t746\t34\t-1\t\n\
4\t1\t1\t1\t1\t0\t27\t47\t746\t34\t-1\t\n\
5\t1\t1\t1\t1\t1\t27\t47\t62\t27\t96.888397\tThe\n\
5\t1\t1\t1\t1\t2\t102\t47\t86\t34\t95.928177\tquick\n\
4\t1\t2\t1\t2\t0\t28\t176\t375\t27\t-1\t\n\
5\t1\t2\t1\t2\t1\t28\t176\t156\t21\t93.290283\t1234567890\n";

    #[test]
    fn parse_tsv_extracts_words_with_bounds_and_confidence_and_line_breaks() {
        let result = parse_tsv(SAMPLE_TSV);
        assert_eq!(result.words.len(), 3);
        assert_eq!(result.words[0].text, "The");
        assert_eq!(result.words[0].bounds, (27.0, 47.0, 62.0, 27.0));
        assert!((result.words[0].confidence - 0.968_884).abs() < 1e-4);
        assert_eq!(result.text, "The quick\n1234567890");
    }

    #[test]
    fn map_language_handles_exact_and_prefix_and_unknown_codes() {
        assert_eq!(map_language("en"), "eng");
        assert_eq!(map_language("en-US"), "eng");
        assert_eq!(map_language("zh-TW"), "chi_tra");
        assert_eq!(map_language("fr-CA"), "fra"); // prefix fallback
        assert_eq!(map_language("xx-unknown"), "eng"); // unknown -> default
    }
}

#[cfg(test)]
mod orientation_tests {
    use super::parse_osd;

    #[test]
    fn tesseracts_anticlockwise_angles_become_clockwise_turns() {
        let osd = |rotate: u32| format!("Page number: 0
Orientation in degrees: 90
Rotate: {rotate}
Orientation confidence: 4.60
Script: Latin
");
        // A page on its side that Tesseract says to turn 90 (anticlockwise) is turned 270 clockwise, as a picture is.
        assert_eq!(parse_osd(&osd(90)), Some((270, 4.6)));
        assert_eq!(parse_osd(&osd(270)), Some((90, 4.6)));
        assert_eq!(parse_osd(&osd(180)), Some((180, 4.6)));
        assert_eq!(parse_osd(&osd(0)), Some((0, 4.6)));
        assert_eq!(parse_osd("nothing useful"), None);
        assert_eq!(parse_osd("Rotate: 45
Orientation confidence: 9
"), None);
    }
}
