//! Language pack management business logic - real port of
//! `legacy/ScanMaster.Core/Ocr/LanguagePackManager.cs`. Lives in `scanmaster-app`
//! (not `scanmaster-core`) since it needs `ureq` (an app-only dependency,
//! matching `update_checker.rs`/`addon_manager.rs`'s own placement) and
//! the real WinRT `Windows.Media.Ocr` binding for installed-language
//! enumeration.
//!
//! Real, deliberate differences from C#, not missed steps:
//! - PaddleOCR here reflects this Rust port's REAL engine capability
//!   (`ocr_paddle.rs` has 11 of C#'s 15 languages wired up - a
//!   pre-existing, already-documented scope cut for the remaining 4, not
//!   new to this file) rather than C#'s full 15-language
//!   `Sdcb.PaddleOCR.Models.Online` list. Offering a checkbox for a
//!   language this port's PaddleOCR engine cannot actually recognize
//!   would be a UI lie, not real parity.
//! - Tesseract packs download to `tools/tesseract/tessdata` (the same
//!   directory `ocr_tesseract.rs::find_tessdata` actually reads from),
//!   not C#'s installed-vs-portable `AppPaths.WritableTessDataDirectory`
//!   split, which this Rust port hasn't built yet (the same gap
//!   `ocr_paddle.rs`'s own doc comment already flags for its cache dir).

use std::collections::HashSet;
use std::io::Read;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum LanguagePackStatus {
    Installed,
    Available,
}

#[derive(Clone, Debug)]
pub(crate) struct LanguagePack {
    pub(crate) code: String,
    pub(crate) display_name: String,
    pub(crate) status: LanguagePackStatus,
}

// ── Windows OCR ────────────────────────────────────────────────────────

pub(crate) const WINDOWS_SETTINGS_URI: &str = "ms-settings:regionlanguage";

const WINDOWS_OCR_KNOWN: &[(&str, &str)] = &[
    ("en", "English"), ("en-US", "English (US)"), ("en-GB", "English (UK)"),
    ("fr", "French"), ("de", "German"), ("es", "Spanish"), ("it", "Italian"),
    ("pt", "Portuguese"), ("nl", "Dutch"), ("ru", "Russian"),
    ("zh-Hans", "Chinese (Simplified)"), ("zh-Hant", "Chinese (Traditional)"),
    ("ja", "Japanese"), ("ko", "Korean"), ("ar", "Arabic"), ("hi", "Hindi"),
    ("pl", "Polish"), ("cs", "Czech"), ("da", "Danish"), ("fi", "Finnish"),
    ("sv", "Swedish"), ("nb", "Norwegian"), ("hu", "Hungarian"), ("tr", "Turkish"),
    ("uk", "Ukrainian"), ("el", "Greek"), ("he", "Hebrew"), ("th", "Thai"),
    ("vi", "Vietnamese"), ("id", "Indonesian"), ("ms", "Malay"), ("ro", "Romanian"),
    ("sk", "Slovak"), ("sl", "Slovenian"), ("hr", "Croatian"), ("bg", "Bulgarian"),
    ("ca", "Catalan"), ("et", "Estonian"), ("lv", "Latvian"), ("lt", "Lithuanian"),
];

/// Real port of `LanguagePackManager.GetWindowsPacks` - queries the actual
/// installed OCR languages via `OcrEngine::AvailableRecognizerLanguages`
/// (the same WinRT call `ocr_windows.rs`'s own engine uses to find a
/// usable language), not a hardcoded "always available" placeholder.
pub(crate) fn windows_packs() -> Vec<LanguagePack> {
    let installed: HashSet<String> = windows::Media::Ocr::OcrEngine::AvailableRecognizerLanguages()
        .ok()
        .map(|langs| langs.into_iter().filter_map(|l| l.LanguageTag().ok()).map(|t| t.to_string()).collect())
        .unwrap_or_default();

    WINDOWS_OCR_KNOWN
        .iter()
        .map(|&(code, name)| {
            let status = if is_windows_lang_installed(code, &installed) { LanguagePackStatus::Installed } else { LanguagePackStatus::Available };
            LanguagePack { code: code.to_string(), display_name: name.to_string(), status }
        })
        .collect()
}

/// Windows returns BCP-47 tags that may be more specific than our known
/// codes (e.g. installed "en-US" should match known "en") - direct port
/// of `LanguagePackManager.IsWindowsLangInstalled`'s own matching logic.
fn is_windows_lang_installed(known_code: &str, installed: &HashSet<String>) -> bool {
    if installed.iter().any(|t| t.eq_ignore_ascii_case(known_code)) {
        return true;
    }
    for tag in installed {
        if tag.to_lowercase().starts_with(&format!("{}-", known_code.to_lowercase())) {
            return true;
        }
        if known_code.to_lowercase().starts_with(&format!("{}-", tag.to_lowercase())) {
            return true;
        }
    }
    false
}

// ── Tesseract ──────────────────────────────────────────────────────────

pub(crate) fn tessdata_dir() -> PathBuf {
    crate::dialogs::ocr_language_manager::tessdata_dir()
}

pub(crate) fn installed_tesseract_codes() -> HashSet<String> {
    let mut codes = HashSet::new();
    if let Ok(read) = std::fs::read_dir(tessdata_dir()) {
        for entry in read.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()).map(|e| e.eq_ignore_ascii_case("traineddata")).unwrap_or(false) {
                if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                    codes.insert(stem.to_string());
                }
            }
        }
    }
    codes
}

/// Real network fetch against the actual `tessdata_fast` GitHub repo tree
/// - direct port of `LanguagePackManager.GetTesseractPacksAsync`'s
/// GitHub-API call, minus the in-memory fallback-to-last-successful-fetch
/// cache (this function is always called from a background thread here,
/// so a failed fetch just surfaces as a real error to the caller instead
/// of silently falling back to stale data).
pub(crate) fn fetch_tesseract_catalog() -> Result<Vec<String>, String> {
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(std::time::Duration::from_secs(30))).build().into();
    let mut response = agent
        .get("https://api.github.com/repos/tesseract-ocr/tessdata_fast/git/trees/HEAD")
        .header("User-Agent", "ScanMaster-Rust")
        .header("Accept", "application/vnd.github+json")
        .call()
        .map_err(|e| e.to_string())?;
    let mut body = String::new();
    response.body_mut().as_reader().read_to_string(&mut body).map_err(|e| e.to_string())?;
    let json: serde_json::Value = serde_json::from_str(&body).map_err(|e| e.to_string())?;
    let tree = json.get("tree").and_then(|t| t.as_array()).ok_or("unexpected GitHub API response shape")?;
    let mut codes: Vec<String> = tree
        .iter()
        .filter_map(|e| e.get("path").and_then(|p| p.as_str()))
        .filter(|p| p.to_lowercase().ends_with(".traineddata"))
        .map(|p| p[..p.len() - ".traineddata".len()].to_string())
        .collect();
    codes.sort();
    codes.dedup();
    Ok(codes)
}

pub(crate) fn tesseract_display_name(code: &str) -> String {
    TESS_NAMES
        .iter()
        .find(|&&(c, _)| c.eq_ignore_ascii_case(code))
        .map(|&(_, n)| n.to_string())
        .unwrap_or_else(|| code.to_string())
}

/// Real streaming download with real byte-level progress and real
/// mid-download cancellation - direct port of
/// `LanguagePackManager.DownloadTesseractPackAsync`'s stream/chunk-read
/// loop, writing to a `.tmp` file and only promoting it into place once
/// the full byte count is confirmed (same truncated-download guard the
/// C# original has, minus the LFS-hash verification step - GitHub's raw
/// content endpoint doesn't advertise one the way the mirrored addon
/// downloads in `addon_manager.rs` do).
pub(crate) fn download_tesseract_pack(code: &str, cancel: &AtomicBool, mut progress: impl FnMut(f64)) -> Result<(), String> {
    let dir = tessdata_dir();
    std::fs::create_dir_all(&dir).map_err(|e| format!("failed to create tessdata dir: {e}"))?;
    let dest = dir.join(format!("{code}.traineddata"));
    let tmp = dir.join(format!("{code}.traineddata.tmp"));

    let url = format!("https://github.com/tesseract-ocr/tessdata_fast/raw/main/{code}.traineddata");
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(std::time::Duration::from_secs(120)))
        .accept_encoding(ureq::config::AutoHeaderValue::None)
        .build()
        .into();
    let mut response = agent.get(&url).header("User-Agent", "ScanMaster-Rust").call().map_err(|e| format!("download failed: {e}"))?;
    let total = response.body().content_length();

    let written = {
        let mut reader = response.body_mut().as_reader();
        let mut file = std::fs::File::create(&tmp).map_err(|e| format!("failed to create temp file: {e}"))?;
        let mut buf = [0u8; 81920];
        let mut written: u64 = 0;
        loop {
            if cancel.load(Ordering::Relaxed) {
                drop(file);
                let _ = std::fs::remove_file(&tmp);
                return Err("cancelled".to_string());
            }
            let n = reader.read(&mut buf).map_err(|e| format!("read failed: {e}"))?;
            if n == 0 {
                break;
            }
            use std::io::Write;
            file.write_all(&buf[..n]).map_err(|e| format!("write failed: {e}"))?;
            written += n as u64;
            if let Some(total) = total {
                progress(written as f64 / total as f64);
            }
        }
        written
    };

    if let Some(total) = total {
        if written != total {
            let _ = std::fs::remove_file(&tmp);
            return Err(format!("incomplete download: expected {total} bytes, got {written}"));
        }
    }
    if dest.exists() {
        let _ = std::fs::remove_file(&dest);
    }
    std::fs::rename(&tmp, &dest).map_err(|e| format!("failed to finalize download: {e}"))?;
    progress(1.0);
    Ok(())
}

/// Direct port of `LanguagePackManager.TessNames` - same ~120-language
/// display-name lookup, so the list reads identically in both apps.
const TESS_NAMES: &[(&str, &str)] = &[
    ("afr", "Afrikaans"), ("amh", "Amharic"),
    ("ara", "Arabic"), ("asm", "Assamese"),
    ("aze", "Azerbaijani"), ("bel", "Belarusian"),
    ("ben", "Bengali"), ("bod", "Tibetan"),
    ("bos", "Bosnian"), ("bre", "Breton"),
    ("bul", "Bulgarian"), ("cat", "Catalan"),
    ("ceb", "Cebuano"), ("ces", "Czech"),
    ("chi_sim", "Chinese (Simplified)"), ("chi_tra", "Chinese (Traditional)"),
    ("chr", "Cherokee"), ("cos", "Corsican"),
    ("cym", "Welsh"), ("dan", "Danish"),
    ("deu", "German"), ("div", "Dhivehi"),
    ("dzo", "Dzongkha"), ("ell", "Greek"),
    ("eng", "English"), ("enm", "English (Middle)"),
    ("epo", "Esperanto"), ("est", "Estonian"),
    ("eus", "Basque"), ("fao", "Faroese"),
    ("fas", "Persian"), ("fil", "Filipino"),
    ("fin", "Finnish"), ("fra", "French"),
    ("frk", "Frankish"), ("frm", "French (Middle)"),
    ("fry", "Western Frisian"), ("gla", "Scottish Gaelic"),
    ("gle", "Irish"), ("glg", "Galician"),
    ("grc", "Ancient Greek"), ("guj", "Gujarati"),
    ("hat", "Haitian Creole"), ("heb", "Hebrew"),
    ("hin", "Hindi"), ("hrv", "Croatian"),
    ("hun", "Hungarian"), ("hye", "Armenian"),
    ("iku", "Inuktitut"), ("ind", "Indonesian"),
    ("isl", "Icelandic"), ("ita", "Italian"),
    ("ita_old", "Italian (Old)"), ("jav", "Javanese"),
    ("jpn", "Japanese"), ("kan", "Kannada"),
    ("kat", "Georgian"), ("kaz", "Kazakh"),
    ("khm", "Khmer"), ("kir", "Kyrgyz"),
    ("kmr", "Kurdish (Kurmanji)"), ("kor", "Korean"),
    ("lao", "Lao"), ("lat", "Latin"),
    ("lav", "Latvian"), ("lit", "Lithuanian"),
    ("ltz", "Luxembourgish"), ("mal", "Malayalam"),
    ("mar", "Marathi"), ("mkd", "Macedonian"),
    ("mlt", "Maltese"), ("mon", "Mongolian"),
    ("mri", "Maori"), ("msa", "Malay"),
    ("mya", "Burmese"), ("nep", "Nepali"),
    ("nld", "Dutch"), ("nor", "Norwegian"),
    ("oci", "Occitan"), ("ori", "Odia"),
    ("pan", "Punjabi"), ("pol", "Polish"),
    ("por", "Portuguese"), ("pus", "Pashto"),
    ("ron", "Romanian"), ("rus", "Russian"),
    ("san", "Sanskrit"), ("sin", "Sinhala"),
    ("slk", "Slovak"), ("slv", "Slovenian"),
    ("snd", "Sindhi"), ("spa", "Spanish"),
    ("spa_old", "Spanish (Old)"), ("sqi", "Albanian"),
    ("srp", "Serbian"), ("srp_latn", "Serbian (Latin)"),
    ("sun", "Sundanese"), ("swa", "Swahili"),
    ("swe", "Swedish"), ("syr", "Syriac"),
    ("tam", "Tamil"), ("tat", "Tatar"),
    ("tel", "Telugu"), ("tgk", "Tajik"),
    ("tha", "Thai"), ("tir", "Tigrinya"),
    ("ton", "Tonga"), ("tur", "Turkish"),
    ("uig", "Uyghur"), ("ukr", "Ukrainian"),
    ("urd", "Urdu"), ("uzb", "Uzbek"),
    ("vie", "Vietnamese"), ("yid", "Yiddish"),
    ("yor", "Yoruba"),
];

// ── PaddleOCR ──────────────────────────────────────────────────────────

/// Real port of `LanguagePackManager.GetPaddlePacks` - real, not
/// aspirational: only lists the languages `ocr_paddle.rs`'s engine can
/// actually recognize today (see this module's own doc comment).
pub(crate) fn paddle_packs() -> Vec<LanguagePack> {
    crate::ocr_paddle::known_languages()
        .iter()
        .map(|&(code, name)| {
            let status = if crate::ocr_paddle::is_installed(code) { LanguagePackStatus::Installed } else { LanguagePackStatus::Available };
            LanguagePack { code: code.to_string(), display_name: name.to_string(), status }
        })
        .collect()
}

pub(crate) fn download_paddle_pack(code: &str, progress: impl FnMut(f64)) -> Result<(), String> {
    crate::ocr_paddle::download_with_progress(code, progress)
}

// ── OCR-language dropdowns (Scan / PDF Import / Preferences) ────────────

/// Real bug fixed here: the OCR-language combos in `dialogs::scan`,
/// `dialogs::pdf_import`, and `dialogs::preferences` all showed the exact
/// same hardcoded 10-code list (`en fr de es it pt ru ja ko zh`) no matter
/// which OCR engine was selected - never actually asking Windows OCR what
/// language packs are installed, never reading the bundled Tesseract
/// `tessdata/` directory, never checking which PaddleOCR models are
/// downloaded. The real per-engine queries already existed and were
/// already used by the Language Packs manager dialog (`windows_packs`/
/// `installed_tesseract_codes`+`tesseract_display_name`/`paddle_packs`
/// above) - this is the missing link wiring them into the OCR-language
/// dropdowns themselves, filtered to installed-only (an OCR run needs a
/// language that's actually usable right now, unlike the manager dialog
/// which also lists downloadable-but-not-installed packs).
///
/// Returns `(code, display_name)` pairs, `code` being exactly the string
/// each engine's own `recognize()` expects verbatim (a real BCP-47 tag for
/// Windows OCR, an exact `.traineddata` stem for Tesseract, PaddleOCR's own
/// model-name convention) - never a value that needs a second translation
/// step before it reaches the engine.
pub(crate) fn installed_codes_for_engine(engine_label: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = match engine_label {
        "Tesseract" => installed_tesseract_codes().iter().map(|c| (c.clone(), tesseract_display_name(c))).collect(),
        "PaddleOCR" => paddle_packs()
            .into_iter()
            .filter(|p| p.status == LanguagePackStatus::Installed)
            .map(|p| (p.code, p.display_name))
            .collect(),
        _ => windows_packs()
            .into_iter()
            .filter(|p| p.status == LanguagePackStatus::Installed)
            .map(|p| (p.code, p.display_name))
            .collect(),
    };
    out.sort_by(|a, b| a.1.cmp(&b.1));

    if out.is_empty() {
        // Defensive fallback so a dropdown is never left empty (e.g. a
        // fresh/broken install with no traineddata files at all) - a
        // reasonable single default per engine, not a silent lie about
        // what's "installed".
        let (code, name) = match engine_label {
            "Tesseract" => ("eng", "English"),
            "PaddleOCR" => ("en", "English"),
            _ => ("en-US", "English (US)"),
        };
        out.push((code.to_string(), name.to_string()));
    }
    out
}

/// Builds the single combo-item string for one `(code, display_name)` pair
/// - `"English (en-US)"` - readable by a screen reader and unambiguous to
/// parse back with `code_from_combo_label`, without the item-data
/// heap-allocation/leak bookkeeping `dialogs::spell_check::populate_lang_combo`
/// needs (that dialog repopulates its combo far more often per session;
/// these three don't, so the simpler plain-string round-trip is a real,
/// deliberate choice, not a missed pattern).
pub(crate) fn combo_label(code: &str, display_name: &str) -> String {
    format!("{display_name} ({code})")
}

/// Inverse of `combo_label`: pulls the code out of the LAST parenthesized
/// group, so display names that already contain their own parens (e.g.
/// "Chinese (Traditional)" -> "Chinese (Traditional) (chi_tra)") still
/// parse correctly. Falls back to the trimmed whole string for any old
/// plain-code value (defensive - no live call site should hit this today).
pub(crate) fn code_from_combo_label(text: &str) -> String {
    if let (Some(open), Some(close)) = (text.rfind('('), text.rfind(')')) {
        if open < close {
            return text[open + 1..close].to_string();
        }
    }
    text.trim().to_string()
}

#[cfg(test)]
mod ocr_lang_dropdown_tests {
    use super::*;

    #[test]
    fn combo_label_round_trips_through_code_from_combo_label() {
        assert_eq!(code_from_combo_label(&combo_label("fr", "French")), "fr");
        // A display name that already contains its own parens must still
        // yield the trailing code, not the display name's inner group.
        assert_eq!(code_from_combo_label(&combo_label("chi_tra", "Chinese (Traditional)")), "chi_tra");
    }

    #[test]
    fn code_from_combo_label_falls_back_to_the_whole_string_for_a_plain_code() {
        assert_eq!(code_from_combo_label("en"), "en");
    }

    #[test]
    fn installed_codes_for_engine_is_never_empty_even_with_nothing_installed() {
        // This dev-build sandbox has no bundled tessdata/ and no real
        // PaddleOCR models on disk, so both engines exercise the real
        // "nothing installed" fallback path, not a mock.
        for engine in ["Tesseract", "PaddleOCR", "Windows OCR", "unknown-engine"] {
            let codes = installed_codes_for_engine(engine);
            assert!(!codes.is_empty(), "{engine} should never return an empty dropdown");
        }
    }

    #[test]
    fn installed_codes_for_engine_uses_real_tesseract_display_names() {
        // Real, not mocked: writes an actual .traineddata file into the
        // real tessdata directory this dev binary resolves to, so this
        // exercises the genuine directory-listing code path.
        let dir = tessdata_dir();
        let _ = std::fs::create_dir_all(&dir);
        let marker = dir.join("kor.traineddata");
        std::fs::write(&marker, b"fake").unwrap();

        let codes = installed_codes_for_engine("Tesseract");
        assert!(codes.iter().any(|(code, name)| code == "kor" && name == "Korean"), "got: {codes:?}");

        let _ = std::fs::remove_file(&marker);
    }
}
