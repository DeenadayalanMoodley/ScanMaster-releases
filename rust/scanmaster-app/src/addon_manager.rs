//! Downloads/verifies/removes addon files (speech engines, voices) declared
//! by an `AddonDescriptor` - Rust port of `legacy/ScanMaster.Core/Addons/AddonManager.cs`,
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
    scanmaster_core::app_paths::addon_path(app_base_dir, &addon.root_dir)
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
        // A file that is there and not empty: a folder of that name, or a file left empty or
        // cut short, does not make it installed.
        let present = root.join(&f.relative_path).metadata().is_ok_and(|m| m.is_file() && m.len() > 0);
        if !present {
            return AddonStatus::Available;
        }
    }
    AddonStatus::Installed
}

/// Removes an addon. A voice shares its folder with every other voice, so only
/// its own files go (and the folder when nothing else is left in it); any other
/// addon owns its folder and the whole folder is removed.
pub fn remove(app_base_dir: &Path, addon: &AddonDescriptor) -> Result<(), String> {
    // A running engine program from the catalog has its files locked.
    crate::engine_host::stop_all();
    let root = root_dir(app_base_dir, addon);
    if !root.exists() {
        return Ok(());
    }
    // Neural Voices keeps the user's imported voices and SDK in its folder: only the program files go
    // (the running host is stopped first, it locks them).
    if addon.id == "neuralvoices" {
        crate::neural_voices::stop_host();
    }
    // LFM3 Audio: the running helper has the model and its DLLs open.
    if addon.id == "lfm3audio" || addon.id == "lfm3audio-cuda" {
        crate::lfm3_audio::stop_host();
    }
    // An engine program's catalog entry can name what the user put there that stays (imported voices).
    if let Some(keep) = crate::addon_catalog_live::extras(&addon.id).and_then(|e| e.host_ui).map(|u| u.keep).filter(|k| !k.is_empty()) {
        return remove_keeping(&root, &keep);
    }
    // The NVIDIA accelerator shares LFM3 Audio's folder: only its own folder goes, not the model.
    if addon.id == "lfm3audio-cuda" {
        let accelerators = root.join("accelerators");
        return if accelerators.exists() { std::fs::remove_dir_all(&accelerators).map_err(|e| format!("failed to remove {}: {e}", accelerators.display())) } else { Ok(()) };
    }
    if addon.category == AddonCategory::SpeechVoice || addon.id == "neuralvoices" {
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

/// Removes everything in `root` except the entries named in `keep`, and the folder too when nothing is kept there.
fn remove_keeping(root: &Path, keep: &[String]) -> Result<(), String> {
    let Ok(entries) = std::fs::read_dir(root) else { return Ok(()) };
    for entry in entries.flatten() {
        if keep.iter().any(|k| entry.file_name().to_string_lossy().eq_ignore_ascii_case(k)) {
            continue;
        }
        let path = entry.path();
        let removed = if path.is_dir() { std::fs::remove_dir_all(&path) } else { std::fs::remove_file(&path) };
        removed.map_err(|e| format!("failed to remove {}: {e}", path.display()))?;
    }
    // Only succeeds when nothing is left.
    let _ = std::fs::remove_dir(root);
    Ok(())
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
    crate::engine_host::stop_all();
    let root = root_dir(app_base_dir, addon);
    let total = addon.files.len();

    for (i, file) in addon.files.iter().enumerate() {
        if let Some(flag) = cancel {
            if flag.load(std::sync::atomic::Ordering::Relaxed) {
                return Err("cancelled".to_string());
            }
        }
        let local_path = root.join(file.relative_path.replace('/', std::path::MAIN_SEPARATOR_STR));

        if local_path.exists() && existing_file_is_good(&local_path, file) {
            progress(AddonDownloadProgress {
                file_name: file.relative_path.clone(),
                file_index: i + 1,
                total_files: total,
                file_pct: 100.0,
                overall_pct: (i + 1) as f64 / total as f64 * 100.0,
            });
            continue;
        }

        // What is there is not what was pinned (or is not a file): replaced by a fresh download.
        if local_path.exists() {
            let _ = remove_any(&local_path);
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

/// Whether a file that is already in place can be kept: it is a real, non-empty file and, where
/// the download has a pinned SHA-256, it is that file. (A bundle's marker file, which stands for a
/// whole unpacked folder, is checked only for being there.)
fn existing_file_is_good(path: &Path, file: &scanmaster_core::addon_models::AddonFile) -> bool {
    if !path.metadata().is_ok_and(|m| m.is_file() && m.len() > 0) {
        return false;
    }
    if file.extract_zip_to.is_some() {
        return true;
    }
    match file.sha256_hex.as_deref().filter(|h| !h.trim().is_empty()) {
        Some(pinned) => download_verify::sha256_hex_file(path).is_ok_and(|actual| actual.eq_ignore_ascii_case(pinned.trim())),
        None => true,
    }
}

fn remove_any(path: &Path) -> std::io::Result<()> {
    if path.is_dir() { std::fs::remove_dir_all(path) } else { std::fs::remove_file(path) }
}

/// Streams `url` to `dest_path` via a `.tmp` file, verifies it against
/// `pinned_sha256` (falling back to the server-advertised ETag/
/// X-Linked-ETag hash when unpinned), then atomically renames into place -
/// direct port of `AddonManager.DownloadFileAsync`. On a byte-count or hash
/// mismatch, the `.tmp` file is deleted (best-effort) and an `Err` is
/// returned rather than leaving a corrupt partial file at `dest_path`.
fn download_file(url: &str, dest_path: &Path, pinned_sha256: Option<&str>, user_agent: &str) -> Result<(), String> {
    // Everything installed here is a program, a model or a voice, so it needs a pinned SHA-256:
    // what a server says about its own file is not enough to trust it.
    if pinned_sha256.is_none_or(|h| h.trim().is_empty()) {
        return Err(format!("no checksum is pinned for {url}, so it was not downloaded"));
    }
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

/// Unpacks a zip into `extract_dir` without ever leaving it half done: everything is unpacked into a
/// staging folder first (every entry must have a safe name, within the size limits) and only then
/// moved into place, a whole top-level folder at a time. An entry point that exists therefore
/// belongs to a complete unpacking.
fn extract_zip(zip_path: &Path, extract_dir: &Path) -> Result<(), String> {
    std::fs::create_dir_all(extract_dir).map_err(|e| format!("failed to create {}: {e}", extract_dir.display()))?;
    let stage = extract_dir.join(format!(".unpack-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&stage);
    let result = unpack_into(zip_path, &stage).and_then(|()| move_into_place(&stage, extract_dir));
    let _ = std::fs::remove_dir_all(&stage);
    result
}

fn unpack_into(zip_path: &Path, stage: &Path) -> Result<(), String> {
    use std::io::Read as _;
    let file = std::fs::File::open(zip_path).map_err(|e| format!("failed to open {}: {e}", zip_path.display()))?;
    let mut archive = zip::ZipArchive::new(file).map_err(|e| format!("failed to open zip {}: {e}", zip_path.display()))?;
    scanmaster_core::limits::check_entry_count(archive.len()).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(stage).map_err(|e| e.to_string())?;
    let mut total: u64 = 0;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(|e| e.to_string())?;
        let Some(enclosed) = entry.enclosed_name() else {
            return Err(format!("the download holds an entry with an unsafe path ({})", entry.name().unwrap_or_default()));
        };
        let out_path = stage.join(enclosed);
        if entry.is_dir() {
            std::fs::create_dir_all(&out_path).map_err(|e| e.to_string())?;
            continue;
        }
        if entry.size() > ADDON_MAX_ENTRY_BYTES {
            return Err(format!("the download holds a file over the size limit ({})", entry.name().unwrap_or_default()));
        }
        if let Some(parent) = out_path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let mut out_file = std::fs::File::create(&out_path).map_err(|e| format!("failed to create {}: {e}", out_path.display()))?;
        let expected = entry.size();
        let copied = std::io::copy(&mut (&mut entry).take(expected.saturating_add(1)), &mut out_file).map_err(|e| format!("failed to extract {}: {e}", out_path.display()))?;
        if copied != expected {
            return Err(format!("{} unpacked to {copied} bytes, not the {expected} it should have", out_path.display()));
        }
        total += copied;
        if total > ADDON_MAX_UNPACKED_BYTES {
            return Err("the download unpacks to more than ScanMaster will accept".to_string());
        }
    }
    Ok(())
}

/// The largest single file, and the most in all, that an add-on archive may unpack to.
const ADDON_MAX_ENTRY_BYTES: u64 = 2 * 1024 * 1024 * 1024;
const ADDON_MAX_UNPACKED_BYTES: u64 = 8 * 1024 * 1024 * 1024;

fn move_into_place(stage: &Path, extract_dir: &Path) -> Result<(), String> {
    for child in std::fs::read_dir(stage).map_err(|e| e.to_string())? {
        let child = child.map_err(|e| e.to_string())?.path();
        let Some(name) = child.file_name() else { continue };
        let dest = extract_dir.join(name);
        if dest.exists() {
            remove_any(&dest).map_err(|e| format!("failed to replace {}: {e}", dest.display()))?;
        }
        std::fs::rename(&child, &dest).map_err(|e| format!("failed to move {} into place: {e}", dest.display()))?;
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
            let options: zip::write::SimpleFileOptions = zip::write::FileOptions::default();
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

    fn zip_of(path: &Path, entries: &[(&str, &[u8])]) {
        use std::io::Write as _;
        let file = std::fs::File::create(path).unwrap();
        let mut writer = zip::ZipWriter::new(file);
        let options: zip::write::SimpleFileOptions = zip::write::FileOptions::default();
        for (name, content) in entries {
            writer.start_file(*name, options).unwrap();
            writer.write_all(content).unwrap();
        }
        writer.finish().unwrap();
    }

    #[test]
    fn extract_zip_unpacks_everything_and_leaves_no_staging_folder() {
        let dir = unique_temp_dir("extract_ok");
        let zip = dir.join("bundle.zip");
        zip_of(&zip, &[("data/en_dict", b"words"), ("data/sub/other.txt", b"x"), ("top.txt", b"top")]);
        let target = dir.join("addon");
        std::fs::create_dir_all(&target).unwrap();
        std::fs::write(target.join("keep.txt"), b"already here").unwrap();
        extract_zip(&zip, &target).unwrap();
        assert_eq!(std::fs::read(target.join("data/en_dict")).unwrap(), b"words");
        assert_eq!(std::fs::read(target.join("data/sub/other.txt")).unwrap(), b"x");
        assert_eq!(std::fs::read(target.join("top.txt")).unwrap(), b"top");
        assert_eq!(std::fs::read(target.join("keep.txt")).unwrap(), b"already here", "other files of the add-on stay");
        assert!(std::fs::read_dir(&target).unwrap().flatten().all(|e| !e.file_name().to_string_lossy().starts_with(".unpack")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Real bug this guards against: an unpacking that failed part way left its first files in
    /// the final folder, so the add-on looked installed.
    #[test]
    fn a_failed_extraction_puts_nothing_in_the_final_folder() {
        let dir = unique_temp_dir("extract_fail");
        let zip = dir.join("bundle.zip");
        zip_of(&zip, &[("data/en_dict", b"words"), ("../evil.txt", b"outside")]);
        let target = dir.join("addon");
        let error = extract_zip(&zip, &target).unwrap_err();
        assert!(error.contains("unsafe path"), "{error}");
        assert!(!target.join("data").exists(), "part of a failed unpacking was left behind");
        assert!(!dir.join("evil.txt").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn status_needs_real_non_empty_files_not_folders_or_empty_ones() {
        let base = unique_temp_dir("status_real");
        let addon = sample_addon("speech/x", vec![AddonFile::new("model.bin", String::new(), "")]);
        assert_eq!(get_status(&base, &addon), AddonStatus::Available);
        let root = base.join("speech/x");
        std::fs::create_dir_all(root.join("model.bin")).unwrap(); // a FOLDER of that name
        assert_eq!(get_status(&base, &addon), AddonStatus::Available);
        std::fs::remove_dir_all(root.join("model.bin")).unwrap();
        std::fs::write(root.join("model.bin"), b"").unwrap(); // empty
        assert_eq!(get_status(&base, &addon), AddonStatus::Available);
        std::fs::write(root.join("model.bin"), b"data").unwrap();
        assert_eq!(get_status(&base, &addon), AddonStatus::Installed);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn an_existing_file_is_kept_only_if_it_matches_its_pin() {
        let dir = unique_temp_dir("existing_pin");
        let path = dir.join("model.bin");
        std::fs::write(&path, b"abc").unwrap();
        let abc = download_verify::sha256_hex_bytes(b"abc");
        assert!(existing_file_is_good(&path, &AddonFile::new("model.bin", String::new(), abc.clone())));
        assert!(!existing_file_is_good(&path, &AddonFile::new("model.bin", String::new(), "0".repeat(64))));
        assert!(existing_file_is_good(&path, &AddonFile { relative_path: "m".into(), url: String::new(), sha256_hex: None, extract_zip_to: None }), "no pin: only presence is checked");
        std::fs::write(&path, b"").unwrap();
        assert!(!existing_file_is_good(&path, &AddonFile::new("model.bin", String::new(), abc)), "an empty file is never good");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_download_without_a_pinned_checksum_is_refused_before_any_request() {
        let dir = unique_temp_dir("no_pin");
        let dest = dir.join("file.bin");
        let error = download_file("https://example.invalid/file.bin", &dest, None, "test").unwrap_err();
        assert!(error.contains("no checksum is pinned"), "{error}");
        assert!(download_file("https://example.invalid/file.bin", &dest, Some("  "), "test").is_err());
        assert!(!dest.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Real run, by hand (network): `SM_RO_HOME` is a copy laid out as installed (no portable marker, `tools` or `help` inside) whose
    /// folder the current user may not write, and LOCALAPPDATA points at a folder of the test's own. Installs several kinds of
    /// add-on and has the engine speak from where they went.
    /// `cargo test -p scanmaster-app --release read_only_install_folder_real -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn read_only_install_folder_real() {
        let home = std::path::PathBuf::from(std::env::var("SM_RO_HOME").expect("SM_RO_HOME"));
        let user_data = std::path::PathBuf::from(std::env::var("SM_RO_USER").expect("SM_RO_USER"));
        // Before the fix this is where it failed: the add-on went to the install folder.
        let err = std::fs::create_dir_all(home.join("speech").join("piper")).unwrap_err();
        println!("a plain write into the install folder: {err} (code {:?})", err.raw_os_error());
        assert_eq!(err.raw_os_error(), Some(5));

        let paths = crate::app_paths::AppPaths::resolve_from(&home).unwrap();
        assert!(!paths.is_portable);
        let overlay = scanmaster_core::app_paths::addon_overlay().expect("the install folder is read-only, so add-ons go to the user folder");
        println!("add-ons go to {}", overlay.display());
        assert!(overlay.starts_with(&user_data));
        crate::addon_catalog_live::load_cached(&home);
        for id in ["neuralvoices", "piper", "piper-voice-en_us-lessac-low"] {
            let addon = crate::addon_catalog_live::find(id).unwrap_or_else(|| panic!("{id} is in the catalog"));
            assert_eq!(get_status(&home, &addon), AddonStatus::Available, "{id}");
            install(&home, &addon, "ScanMaster-test", None, |_| {}).unwrap_or_else(|e| panic!("{id}: {e}"));
            assert_eq!(get_status(&home, &addon), AddonStatus::Installed, "{id}");
            assert!(root_dir(&home, &addon).starts_with(&overlay), "{id} went to {}", root_dir(&home, &addon).display());
            println!("{id}: installed in {}", root_dir(&home, &addon).display());
        }
        assert!(!home.join("speech").exists(), "nothing was written to the install folder");
        let home_s = home.to_string_lossy().into_owned();
        assert!(crate::speech_manager::engine_is_ready("piper"), "the engine counts as ready");
        let engine = crate::engine_host::engine_id("piper");
        let voices = crate::engine_host::voices(&home_s, &engine);
        println!("voices: {}", voices.len());
        assert!(voices.iter().any(|v| v.id.contains("lessac-low")), "the voice installed in the user folder is offered");
        let (pcm, rate, _) = crate::engine_host::synthesize_timed(&home_s, &engine, &voices.iter().find(|v| v.id.contains("lessac-low")).unwrap().id, "This was spoken from the user folder.", 0).expect("speaks");
        println!("spoke {} samples at {rate} Hz", pcm.len());
        assert!(pcm.len() > rate as usize / 2);
        crate::engine_host::stop_all();

        // Docling (issue 1: "failed to create C:\\Program Files\\ScanMaster\\tools/docling"): install, detect, run.
        let docling = crate::addon_catalog_live::find("docling").expect("docling is in the catalog");
        assert!(!crate::ocr_docling::is_available());
        install(&home, &docling, "ScanMaster-test", None, |_| {}).expect("docling installs");
        assert_eq!(get_status(&home, &docling), AddonStatus::Installed);
        assert!(root_dir(&home, &docling).starts_with(&overlay));
        assert!(crate::ocr_docling::is_available(), "docling is detected in the user folder");
        assert!(!home.join("tools").join("docling").exists(), "nothing was written to the install folder");
        let content = "BT /F1 24 Tf 72 700 Td (Hello from the user folder.) Tj ET";
        let objs = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>".to_string(),
            format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()),
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
        ];
        let mut pdf = String::from("%PDF-1.4\n");
        let mut offsets = Vec::new();
        for (i, o) in objs.iter().enumerate() {
            offsets.push(pdf.len());
            pdf.push_str(&format!("{} 0 obj\n{o}\nendobj\n", i + 1));
        }
        let xref = pdf.len();
        pdf.push_str(&format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1));
        for off in offsets {
            pdf.push_str(&format!("{off:010} 00000 n \n"));
        }
        pdf.push_str(&format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objs.len() + 1));
        let doc = crate::ocr_docling::convert(pdf.as_bytes(), "test", "en", &|_, _| {}, None).expect("docling converts a PDF from the user folder");
        let text = format!("{doc:?}");
        println!("docling output mentions text: {}", text.contains("Hello"));
        assert!(text.contains("Hello"), "{text}");
    }
}
