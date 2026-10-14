//! Downloads/verifies/removes addon files (speech engines, voices) declared
//! by an `AddonDescriptor` - Rust port of `ScanMaster.Core/Addons/AddonManager.cs`,
//! via `ureq` (streamed download, matching the pattern already established
//! by `update_checker.rs`/`changelog_fetcher.rs`/`scan_escl.rs`) instead of
//! `HttpClient`, and the `zip` crate (already used by `scanmaster-core` for
//! Kokoro's NPZ/ZIP voice packs and SMDX) instead of `System.IO.Compression`.
//!
//! Network I/O and zip extraction are runtime/OS-adjacent concerns, so this
//! lives in `scanmaster-app`; the pure verification math
//! (`scanmaster_core::download_verify`) and the declarative addon
//! descriptions (`scanmaster_core::addon_models`) stay in `scanmaster-core`.

use scanmaster_core::addon_models::{AddonCategory, AddonDescriptor, AddonStatus};
use scanmaster_core::download_verify::{self, VerifyOutcome};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Debug, Clone)]
pub struct AddonDownloadProgress {
    pub file_name: String,
    pub file_index: usize,
    pub total_files: usize,
    pub file_pct: f64,
    pub overall_pct: f64,
}

/// Directory an addon's files are resolved under - direct port of
/// `AddonManager.RootDir` (`AppContext.BaseDirectory` + `addon.RootDir`).
/// `app_base_dir` is the caller's equivalent of that base directory (the
/// running executable's own directory, same convention `pandoc.rs`/
/// `ffmpeg.rs`/`ocr_tesseract.rs` already use via `current_exe()`), kept as
/// a parameter here rather than a global to stay testable.
pub fn root_dir(app_base_dir: &Path, addon: &AddonDescriptor) -> PathBuf {
    app_base_dir.join(&addon.root_dir)
}

/// Checks disk for every file the addon needs - direct port of
/// `AddonManager.GetStatus`. An addon with zero files (e.g. a
/// not-yet-catalogued placeholder) is always `NotAvailable`.
pub fn get_status(app_base_dir: &Path, addon: &AddonDescriptor) -> AddonStatus {
    if addon.files.is_empty() {
        return AddonStatus::NotAvailable;
    }
    let root = root_dir(app_base_dir, addon);
    for f in &addon.files {
        if !root.join(&f.relative_path).exists() {
            return AddonStatus::Available;
        }
    }
    AddonStatus::Installed
}

/// Removes an addon. A voice shares its folder with every other voice, so only
/// its own files go (and the folder when nothing else is left in it); any other
/// addon owns its folder and the whole folder is removed.
pub fn remove(app_base_dir: &Path, addon: &AddonDescriptor) -> Result<(), String> {
    let root = root_dir(app_base_dir, addon);
    if !root.exists() {
        return Ok(());
    }
    if addon.category == AddonCategory::SpeechVoice {
        for f in &addon.files {
            let path = root.join(&f.relative_path);
            if path.is_file() {
                std::fs::remove_file(&path).map_err(|e| format!("failed to remove {}: {e}", path.display()))?;
            }
        }
        // `remove_dir` only succeeds on an empty folder, which is what is wanted.
        let _ = std::fs::remove_dir(&root);
        return Ok(());
    }
    std::fs::remove_dir_all(&root).map_err(|e| format!("failed to remove {}: {e}", root.display()))
}

/// Downloads every missing file for the addon, verifying each against its
/// pinned/server-advertised SHA-256 and atomically installing it - direct
/// port of `AddonManager.InstallAsync`. Already-present files are skipped,
/// so an interrupted install can simply be retried. `progress` is called
/// after every file completes (and once per file that was already
/// present); a real byte-level `FilePct` during a single file's download
/// would need a background thread here since this function is synchronous
/// (matching the rest of this session's `ureq`-based modules, none of
/// which are async) - deferred, flagged, not attempted: `file_pct` is
/// always 0 or 100, only `overall_pct` is meaningfully granular today.
///
/// `cancel`, if given, is checked once per file (matching the
/// once-per-page polling `pdf_render::render_and_ocr_blocking` already
/// uses for the same purpose) - real gap fixed: the Plugin Manager dialog
/// used to have no way to cancel a real install at all, running fully
/// synchronously on the UI thread with no progress bar either.
pub fn install(
    app_base_dir: &Path,
    addon: &AddonDescriptor,
    user_agent: &str,
    cancel: Option<&std::sync::atomic::AtomicBool>,
    mut progress: impl FnMut(AddonDownloadProgress),
) -> Result<(), String> {
    let root = root_dir(app_base_dir, addon);
    let total = addon.files.len();

    for (i, file) in addon.files.iter().enumerate() {
        if let Some(flag) = cancel {
            if flag.load(std::sync::atomic::Ordering::Relaxed) {
                return Err("cancelled".to_string());
            }
        }
        let local_path = root.join(file.relative_path.replace('/', std::path::MAIN_SEPARATOR_STR));

        if local_path.exists() {
            progress(AddonDownloadProgress {
                file_name: file.relative_path.clone(),
                file_index: i + 1,
                total_files: total,
                file_pct: 100.0,
                overall_pct: (i + 1) as f64 / total as f64 * 100.0,
            });
            continue;
        }

        progress(AddonDownloadProgress {
            file_name: file.relative_path.clone(),
            file_index: i + 1,
            total_files: total,
            file_pct: 0.0,
            overall_pct: i as f64 / total as f64 * 100.0,
        });

        if let Some(extract_to) = &file.extract_zip_to {
            let extract_dir = root.join(extract_to.replace('/', std::path::MAIN_SEPARATOR_STR));
            let zip_file_name = file.url.rsplit('/').next().unwrap_or("download.zip");
            let zip_path = root.join(zip_file_name);
            download_file(&file.url, &zip_path, file.sha256_hex.as_deref(), user_agent)?;
            extract_zip(&zip_path, &extract_dir)?;
            let _ = std::fs::remove_file(&zip_path);
        } else {
            download_file(&file.url, &local_path, file.sha256_hex.as_deref(), user_agent)?;
        }

        progress(AddonDownloadProgress {
            file_name: file.relative_path.clone(),
            file_index: i + 1,
            total_files: total,
            file_pct: 100.0,
            overall_pct: (i + 1) as f64 / total as f64 * 100.0,
        });
    }

    Ok(())
}

/// Streams `url` to `dest_path` via a `.tmp` file, verifies it against
/// `pinned_sha256` (falling back to the server-advertised ETag/
/// X-Linked-ETag hash when unpinned), then atomically renames into place -
/// direct port of `AddonManager.DownloadFileAsync`. On a byte-count or hash
/// mismatch, the `.tmp` file is deleted (best-effort) and an `Err` is
/// returned rather than leaving a corrupt partial file at `dest_path`.
fn download_file(url: &str, dest_path: &Path, pinned_sha256: Option<&str>, user_agent: &str) -> Result<(), String> {
    if let Some(parent) = dest_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("failed to create {}: {e}", parent.display()))?;
    }

    // `accept_encoding(None)` disables ureq's default automatic gzip
    // negotiation. Real root cause confirmed via a real request during this
    // session's `update_installer.rs` work: with the default enabled, a
    // server response that a plain `curl` confirms DOES carry a real
    // `Content-Length` header still made `Body::content_length()` return
    // `None`, exactly matching that method's own documented behavior
    // ("after transparent decompression, the original Content-Length no
    // longer reflects the actual body size, so we return None"). Also
    // switched `.headers().get("content-length")` (which never worked
    // right for this, decompressing or not - it reads the generic header
    // map, not the framing ureq actually used) to the real, documented
    // `Body::content_length()` accessor.
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(120))).accept_encoding(ureq::config::AutoHeaderValue::None).build().into();
    let mut response = agent
        .get(url)
        .header("User-Agent", user_agent)
        .call()
        .map_err(|e| format!("download failed for {url}: {e}"))?;

    let content_length = response.body().content_length();

    let etag_values: Vec<String> = response
        .headers()
        .get_all("etag")
        .iter()
        .chain(response.headers().get_all("x-linked-etag").iter())
        .filter_map(|v| v.to_str().ok().map(str::to_string))
        .collect();
    let server_sha = download_verify::server_advertised_sha256(etag_values.iter().map(String::as_str));

    let mut tmp_path = dest_path.as_os_str().to_os_string();
    tmp_path.push(".tmp");
    let tmp_path = PathBuf::from(tmp_path);
    let mut written: u64 = 0;
    {
        let mut reader = response.body_mut().as_reader();
        let mut dst = std::fs::File::create(&tmp_path).map_err(|e| format!("failed to create {}: {e}", tmp_path.display()))?;
        let mut buffer = [0u8; 81920];
        loop {
            let n = reader.read(&mut buffer).map_err(|e| format!("read failed downloading {url}: {e}"))?;
            if n == 0 {
                break;
            }
            dst.write_all(&buffer[..n]).map_err(|e| format!("write failed for {}: {e}", tmp_path.display()))?;
            written += n as u64;
        }
    }

    if let Some(expected) = content_length {
        if written != expected {
            let _ = std::fs::remove_file(&tmp_path);
            return Err(format!("incomplete download for {url}: expected {expected} bytes, got {written}"));
        }
    }

    let actual_hash = download_verify::sha256_hex_file(&tmp_path)?;
    match download_verify::verify(&actual_hash, pinned_sha256, server_sha.as_deref()) {
        VerifyOutcome::Verified | VerifyOutcome::NoExpectedHash { .. } => {}
        VerifyOutcome::Mismatch { expected, actual } => {
            let _ = std::fs::remove_file(&tmp_path);
            return Err(format!("hash mismatch for {url}: expected {expected}, got {actual}"));
        }
    }

    if dest_path.exists() {
        std::fs::remove_file(dest_path).map_err(|e| format!("failed to remove existing {}: {e}", dest_path.display()))?;
    }
    std::fs::rename(&tmp_path, dest_path).map_err(|e| format!("failed to move {} to {}: {e}", tmp_path.display(), dest_path.display()))?;
    Ok(())
}

fn extract_zip(zip_path: &Path, extract_dir: &Path) -> Result<(), String> {
    std::fs::create_dir_all(extract_dir).map_err(|e| format!("failed to create {}: {e}", extract_dir.display()))?;
    let file = std::fs::File::open(zip_path).map_err(|e| format!("failed to open {}: {e}", zip_path.display()))?;
    let mut archive = zip::ZipArchive::new(file).map_err(|e| format!("failed to open zip {}: {e}", zip_path.display()))?;

    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(|e| e.to_string())?;
        let Some(enclosed) = entry.enclosed_name() else { continue };
        let out_path = extract_dir.join(enclosed);

        if entry.is_dir() {
            std::fs::create_dir_all(&out_path).map_err(|e| e.to_string())?;
            continue;
        }
        if let Some(parent) = out_path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let mut out_file = std::fs::File::create(&out_path).map_err(|e| format!("failed to create {}: {e}", out_path.display()))?;
        std::io::copy(&mut entry, &mut out_file).map_err(|e| format!("failed to extract {}: {e}", out_path.display()))?;
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use scanmaster_core::addon_models::AddonFile;

    fn unique_temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("scanmaster_addon_manager_test_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn sample_addon(root: &str, files: Vec<AddonFile>) -> AddonDescriptor {
        AddonDescriptor {
            id: "sample".to_string(),
            display_name: "Sample".to_string(),
            category: AddonCategory::SpeechEngine,
            description: "A sample addon for tests.".to_string(),
            root_dir: root.to_string(),
            files,
            estimated_bytes: 0,
            license_note: None,
        }
    }

    #[test]
    fn get_status_is_not_available_for_an_addon_with_no_files() {
        let base = unique_temp_dir("no_files");
        let addon = sample_addon("addon", vec![]);
        assert_eq!(get_status(&base, &addon), AddonStatus::NotAvailable);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn get_status_is_available_when_a_file_is_missing_and_installed_when_all_present() {
        let base = unique_temp_dir("status");
        let addon = sample_addon("addon", vec![AddonFile::new("model.bin", "https://example.com/model.bin", "")]);
        assert_eq!(get_status(&base, &addon), AddonStatus::Available);

        let root = root_dir(&base, &addon);
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("model.bin"), b"fake model bytes").unwrap();
        assert_eq!(get_status(&base, &addon), AddonStatus::Installed);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn remove_deletes_the_addons_root_directory() {
        let base = unique_temp_dir("remove");
        let addon = sample_addon("addon", vec![AddonFile::new("model.bin", "https://example.com/model.bin", "")]);
        let root = root_dir(&base, &addon);
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("model.bin"), b"fake model bytes").unwrap();

        remove(&base, &addon).unwrap();
        assert!(!root.exists());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn remove_is_a_no_op_when_the_root_never_existed() {
        let base = unique_temp_dir("remove_noop");
        let addon = sample_addon("addon", vec![]);
        assert!(remove(&base, &addon).is_ok());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn extract_zip_writes_real_files_from_a_real_in_memory_zip() {
        let base = unique_temp_dir("extract");
        let zip_path = base.join("sample.zip");
        {
            let file = std::fs::File::create(&zip_path).unwrap();
            let mut writer = zip::ZipWriter::new(file);
            let options: zip::write::FileOptions<'_, ()> = zip::write::FileOptions::default();
            writer.start_file("nested/hello.txt", options).unwrap();
            writer.write_all(b"hello from inside the zip").unwrap();
            writer.finish().unwrap();
        }

        let extract_dir = base.join("out");
        extract_zip(&zip_path, &extract_dir).unwrap();
        let extracted = std::fs::read_to_string(extract_dir.join("nested").join("hello.txt")).unwrap();
        assert_eq!(extracted, "hello from inside the zip");
        let _ = std::fs::remove_dir_all(&base);
    }

    /// Real bug this guards against: every Piper voice shares one folder, and
    /// removing one voice deleted the folder - every other voice with it.
    #[test]
    fn removing_one_voice_keeps_the_other_voices_and_unrelated_files() {
        let base = unique_temp_dir("remove_voice");
        let voices = base.join("speech/piper/voices");
        std::fs::create_dir_all(&voices).unwrap();
        for name in ["a.onnx", "a.onnx.json", "b.onnx", "b.onnx.json", "notes.txt"] {
            std::fs::write(voices.join(name), b"x").unwrap();
        }
        let voice = |id: &str| {
            let mut d = sample_addon("speech/piper/voices", vec![AddonFile::new(format!("{id}.onnx"), String::new(), ""), AddonFile::new(format!("{id}.onnx.json"), String::new(), "")]);
            d.category = AddonCategory::SpeechVoice;
            d
        };
        remove(&base, &voice("a")).unwrap();
        assert!(!voices.join("a.onnx").exists() && !voices.join("a.onnx.json").exists());
        assert!(voices.join("b.onnx").exists() && voices.join("b.onnx.json").exists(), "the other voice was removed");
        assert!(voices.join("notes.txt").exists(), "an unrelated file was removed");
        remove(&base, &voice("b")).unwrap();
        assert!(voices.join("notes.txt").exists());
        std::fs::remove_file(voices.join("notes.txt")).unwrap();
        remove(&base, &voice("a")).unwrap(); // nothing left to remove: not an error
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn removing_an_engine_removes_its_whole_folder() {
        let base = unique_temp_dir("remove_engine");
        let root = base.join("speech/kokoro");
        std::fs::create_dir_all(root.join("sub")).unwrap();
        std::fs::write(root.join("sub/model.bin"), b"x").unwrap();
        remove(&base, &sample_addon("speech/kokoro", vec![AddonFile::new("sub/model.bin".to_string(), String::new(), "")])).unwrap();
        assert!(!root.exists());
        let _ = std::fs::remove_dir_all(&base);
    }
}
