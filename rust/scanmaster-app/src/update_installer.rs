//! Downloads and applies an `UpdateInfo` from `update_checker.rs` - direct
//! port of `legacy/ScanMaster.Core/Updates/UpdateInstaller.cs`.
//!
//! Installed mode -> grab the Setup-*.exe and launch Inno Setup silently
//! with `/CLOSEAPPLICATIONS /RESTARTAPPLICATIONS` so it shuts the running
//! app down, swaps files, and restarts it.
//!
//! Portable mode -> grab the zip, write a manifest, then hand off to
//! `scanmaster-updatehelper.exe` (staged as `ScanMaster.UpdateHelper.exe`,
//! see `build-release-rust.ps1`) which waits for our process to exit,
//! atomically swaps `app\` with the new contents (preserving user data),
//! then re-launches `ScanMaster.exe` - the exact same real module already
//! built and verified end to end this session.
//!
//! Real network I/O + real process spawning, so this lives in
//! `scanmaster-app`; the manifest shape/JSON serialization is pure and
//! lives in `scanmaster_core::update_swap` (shared with
//! `scanmaster-updatehelper`'s own `parse_manifest`).

// Not wired into any menu/command yet - same staging as the other
// speech/scanning/OCR modules.
#![allow(dead_code)]

use scanmaster_core::update_swap::{self, Manifest};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

/// Direct port of `UpdateInstaller.RunAsync`'s install-mode dispatch.
pub fn run(info: &UpdateInstallInfo, home_dir: &Path, is_portable: bool, user_agent: &str, progress: &mut impl FnMut(f64)) -> Result<bool, String> {
    if !crate::update_checker::is_safe_tag(&info.version) {
        return Err("The update was not downloaded: the release has a version number that cannot be used.".to_string());
    }
    if is_portable {
        run_portable(info, home_dir, user_agent, progress)
    } else {
        run_installed(info, user_agent, progress)
    }
}

/// The subset of `update_checker::UpdateInfo` this module needs - kept as
/// its own small struct rather than depending on the full type, since
/// `installer_url`/`zip_url` are `Option<String>` there and this module
/// only cares about presence/absence plus the version string used to name
/// staged files (matching `UpdateInstaller.cs`'s own field usage exactly).
#[derive(Debug, Clone)]
pub struct UpdateInstallInfo {
    pub installer_url: Option<String>,
    pub zip_url: Option<String>,
    pub version: String,
}

fn run_installed(info: &UpdateInstallInfo, user_agent: &str, progress: &mut impl FnMut(f64)) -> Result<bool, String> {
    let Some(installer_url) = info.installer_url.as_deref() else { return Ok(false) };
    // A folder of its own that did not exist before, and a fixed name: nothing from the
    // release page ends up in a path.
    let temp = std::env::temp_dir();
    let work = fresh_dir(&temp, "ScanMaster-update-")?;
    let dest = work.join("ScanMaster-Setup.exe");
    download_with_progress(installer_url, &dest, user_agent, progress)?;
    let sha256 = verify_download(installer_url, &dest, &info.version, user_agent)?;

    // /SILENT (not /VERYSILENT) so the user still sees progress;
    // /RESTARTAPP=1 makes the installer start ScanMaster again when done.
    let args: Vec<String> = ["/SILENT", "/CLOSEAPPLICATIONS", "/NORESTART", "/RESTARTAPP=1"].iter().map(|a| a.to_string()).collect();

    // Setup can't replace files ScanMaster has open, and the app used to
    // stay open while it ran. The update helper waits for ScanMaster to
    // exit (the caller closes it next) and then starts setup.
    let home = std::env::current_exe().ok().and_then(|p| p.parent().and_then(|app| app.parent()).map(Path::to_path_buf));
    let helper = home.as_ref().map(|h| h.join("ScanMaster.UpdateHelper.exe")).filter(|h| h.is_file());
    let Some(helper) = helper else {
        // No helper (unusual): start setup directly; it asks Windows to close ScanMaster.
        detached(&mut Command::new(&dest)).args(&args).spawn().map_err(|e| format!("failed to launch installer: {e}"))?;
        return Ok(true);
    };
    let manifest = Manifest {
        source_zip: dest.clone(),
        target_root: home.clone().unwrap_or_default(),
        restart_exe: home.unwrap_or_default().join("ScanMaster.exe"),
        pid: std::process::id(),
        version: info.version.clone(),
        installer: Some(dest.clone()),
        installer_args: args,
        sha256,
    };
    let manifest_path = work.join("manifest.json");
    std::fs::write(&manifest_path, update_swap::manifest_to_json(&manifest)).map_err(|e| format!("failed to write update manifest: {e}"))?;
    let temp_helper = work.join("ScanMaster.UpdateHelper.exe");
    std::fs::copy(&helper, &temp_helper).map_err(|e| format!("could not stage update helper: {e}"))?;
    detached(&mut Command::new(&temp_helper)).arg(&manifest_path).spawn().map_err(|e| format!("failed to launch update helper: {e}"))?;
    Ok(true)
}

/// Whether updates are being read from a test feed rather than the real release page; such a
/// feed has no signatures to check. Never true in a released program (see `test_feed`).
fn using_test_feed() -> bool {
    crate::update_checker::test_feed().is_some()
}

/// Makes a new folder `<parent>/<prefix><random>` for one update's files, first clearing away
/// those of earlier updates (one that is still in use stays).
fn fresh_dir(parent: &Path, prefix: &str) -> Result<PathBuf, String> {
    if let Ok(entries) = std::fs::read_dir(parent) {
        for entry in entries.flatten() {
            if entry.file_name().to_string_lossy().starts_with(prefix) && entry.file_type().is_ok_and(|t| t.is_dir()) {
                let _ = std::fs::remove_dir_all(entry.path());
            }
        }
    }
    let dir = parent.join(format!("{prefix}{:032x}", rand::random::<u128>()));
    std::fs::create_dir(&dir).map_err(|e| format!("could not create the folder {}: {e}", dir.display()))?;
    Ok(dir)
}

/// Refuses a download unless it was signed by the release key: fetches `<url>.sig`
/// and checks it against the file. Returns the file's SHA-256 (the helper checks it
/// again before it uses the file), or `None` for a test feed. A file that fails is
/// deleted, so it cannot be used by mistake.
fn verify_download(url: &str, file: &Path, version: &str, user_agent: &str) -> Result<Option<String>, String> {
    if using_test_feed() {
        scanmaster_core::logging::log_warn("Update", "test feed in use: the update's signature is not checked");
        return Ok(None);
    }
    let result = check_signed(&scanmaster_core::update_trust::UPDATE_PUBLIC_KEY, url, file, version, &|u| fetch_signature(u, user_agent));
    match result {
        Ok(sha) => Ok(Some(sha)),
        Err(e) => {
            let _ = std::fs::remove_file(file);
            scanmaster_core::logging::log_warn("Update", &format!("update {version} refused: {e}"));
            Err(format!("The update was not installed, because it could not be verified: {e}. Download it from the ScanMaster release page if you trust it."))
        }
    }
}

/// The signature check itself, with the key and the way of getting the signature
/// given, so it can be tested without the real release key or the network.
fn check_signed(public_key: &[u8; 32], url: &str, file: &Path, version: &str, fetch: &dyn Fn(&str) -> Result<String, String>) -> Result<String, String> {
    if !url.to_ascii_lowercase().starts_with("https://") {
        return Err("the update is not offered over a secure (https) address".to_string());
    }
    let signature = fetch(&format!("{url}.sig")).map_err(|e| format!("the update has no signature ({e})"))?;
    scanmaster_core::update_trust::verify_file(public_key, file, version, &signature)
}

/// How many times the signature is asked for before the update is refused.
const SIGNATURE_TRIES: u32 = 6;

/// The text of a small signature file.
fn fetch_signature(url: &str, user_agent: &str) -> Result<String, String> {
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(60))).http_status_as_error(false).build().into();
    // The big file has just come down, so a failure here (a name that does not resolve for a
    // moment, a busy server) is a passing one: try again a few times before giving up.
    let mut attempt = 0;
    let mut response = loop {
        attempt += 1;
        let outcome = agent.get(url).header("User-Agent", user_agent).call().map_err(|e| e.to_string());
        match outcome {
            Ok(r) if r.status().as_u16() < 500 || attempt >= SIGNATURE_TRIES => break r,
            Err(e) if attempt >= SIGNATURE_TRIES => return Err(e),
            _ => std::thread::sleep(if cfg!(test) { Duration::from_millis(10) } else { Duration::from_secs(3 * attempt as u64) }),
        }
    };
    let status = response.status().as_u16();
    if !(200..300).contains(&status) {
        return Err(format!("HTTP {status}"));
    }
    let bytes = scanmaster_core::limits::read_limited(response.body_mut().as_reader(), 4096).map_err(|e| e.to_string())?;
    String::from_utf8(bytes).map_err(|_| "not text".to_string())
}

/// No inherited input or output: ScanMaster's own output is a pipe to the
/// debug output window, which closes when ScanMaster exits - and the update
/// helper outlives ScanMaster (an inherited pipe made it fail on its first
/// print, so updates from beta.16 on did nothing).
fn detached(cmd: &mut Command) -> &mut Command {
    use std::process::Stdio;
    cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null())
}

fn run_portable(info: &UpdateInstallInfo, home_dir: &Path, user_agent: &str, progress: &mut impl FnMut(f64)) -> Result<bool, String> {
    let Some(zip_url) = info.zip_url.as_deref() else { return Ok(false) };

    let staging = home_dir.join("..").join("update-staging");
    std::fs::create_dir_all(&staging).map_err(|e| format!("failed to create staging dir {}: {e}", staging.display()))?;
    let staging = staging.canonicalize().unwrap_or(staging);
    let work = fresh_dir(&staging, "download-")?;
    let zip_path = work.join("ScanMaster-portable.zip");

    download_with_progress(zip_url, &zip_path, user_agent, progress)?;
    let sha256 = verify_download(zip_url, &zip_path, &info.version, user_agent)?;

    let manifest = Manifest { source_zip: zip_path, target_root: home_dir.to_path_buf(), restart_exe: home_dir.join("ScanMaster.exe"), pid: std::process::id(), version: info.version.clone(), installer: None, installer_args: Vec::new(), sha256 };
    let manifest_path = work.join("manifest.json");
    std::fs::write(&manifest_path, update_swap::manifest_to_json(&manifest)).map_err(|e| format!("failed to write manifest: {e}"))?;

    let helper = home_dir.join("ScanMaster.UpdateHelper.exe");
    if !helper.is_file() {
        // The helper ships next to ScanMaster.exe in every build produced by
        // build-release-rust.ps1. If it's missing (e.g. upgrading from a
        // pre-helper install), tell the caller so it can fall back to a
        // manual-download message - matches the C# original's
        // FileNotFoundException.
        return Err(format!("ScanMaster.UpdateHelper.exe not found at {} - manual update required.", helper.display()));
    }

    // Copy the helper to a temp location BEFORE launching it. The helper's
    // job is to unzip the new portable bundle on top of the install
    // directory, and the new bundle contains a fresh
    // ScanMaster.UpdateHelper.exe - but Windows refuses to overwrite a
    // running .exe. Running the helper from %TEMP% leaves the install-dir
    // copy unlocked and freely replaceable.
    //
    // The helper comes from the NEW version where it can, so a fix to the
    // updater itself already applies to the update that delivers it (an
    // updater fault otherwise needed a manual update to get past).
    let temp_helper = fresh_dir(&std::env::temp_dir(), "ScanMaster-helper-")?.join("ScanMaster.UpdateHelper.exe");
    if let Err(e) = extract_helper(&manifest.source_zip, &temp_helper) {
        scanmaster_core::logging::log_warn("Update", &format!("using this version's update helper: {e}"));
        std::fs::copy(&helper, &temp_helper).map_err(|e| format!("could not stage update helper to {}: {e}", temp_helper.display()))?;
    }

    detached(&mut Command::new(&temp_helper)).arg(&manifest_path).current_dir(&staging).spawn().map_err(|e| format!("failed to launch update helper: {e}"))?;
    Ok(true)
}

/// Copies the new version's `ScanMaster.UpdateHelper.exe` out of the
/// downloaded portable zip to `dest`.
fn extract_helper(zip_path: &Path, dest: &Path) -> Result<(), String> {
    let file = std::fs::File::open(zip_path).map_err(|e| e.to_string())?;
    let mut archive = zip::ZipArchive::new(file).map_err(|e| e.to_string())?;
    let mut entry = archive.by_name("ScanMaster.UpdateHelper.exe").map_err(|e| e.to_string())?;
    let mut out = std::fs::File::create(dest).map_err(|e| e.to_string())?;
    std::io::copy(&mut entry, &mut out).map_err(|e| e.to_string())?;
    Ok(())
}

/// No update is anywhere near this big (the whole program unpacks to about 2 GB).
const MAX_DOWNLOAD_BYTES: u64 = 4 * 1024 * 1024 * 1024;

/// Real streamed download with progress reporting - direct port of
/// `UpdateInstaller.DownloadAsync`, synchronous rather than `async`/`await`
/// (matching this session's non-async `ureq`-module convention). On any
/// failure, deletes the partial file rather than leaving it behind,
/// matching the C# original's own cleanup-on-catch.
fn download_with_progress(url: &str, dest: &Path, user_agent: &str, progress: &mut impl FnMut(f64)) -> Result<(), String> {
    let result = (|| -> Result<(), String> {
        // `accept_encoding(None)` disables ureq's default automatic gzip
        // negotiation - confirmed via a real request during this session's
        // verification that with the default enabled, a real server
        // response with real, verified (curl-confirmed) Content-Length
        // framing still made `Body::content_length()` return `None`,
        // exactly matching that method's own documented behavior ("after
        // transparent decompression, the original Content-Length no longer
        // reflects the actual body size"). Real progress reporting for a
        // real multi-hundred-MB update download needs a real byte total,
        // so compression is traded away here in favor of that.
        let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(3 * 60 * 60))).http_status_as_error(false).accept_encoding(ureq::config::AutoHeaderValue::None).build().into();
        let mut response = agent.get(url).header("User-Agent", user_agent).call().map_err(|e| format!("download request failed: {e}"))?;
        let status = response.status().as_u16();
        if !(200..300).contains(&status) {
            return Err(format!("download failed: HTTP {status}"));
        }

        let total = response.body().content_length();

        let mut reader = response.body_mut().as_reader();
        let mut out = std::fs::File::create(dest).map_err(|e| format!("failed to create {}: {e}", dest.display()))?;
        let mut buffer = [0u8; 81920];
        let mut received: u64 = 0;
        loop {
            let n = std::io::Read::read(&mut reader, &mut buffer).map_err(|e| format!("read failed: {e}"))?;
            if n == 0 {
                break;
            }
            std::io::Write::write_all(&mut out, &buffer[..n]).map_err(|e| format!("write failed: {e}"))?;
            received += n as u64;
            if received > MAX_DOWNLOAD_BYTES {
                return Err("the download is far larger than a ScanMaster update, so it was stopped".to_string());
            }
            if let Some(total) = total {
                if total > 0 {
                    progress(received as f64 / total as f64);
                }
            }
        }
        Ok(())
    })();

    if result.is_err() {
        let _ = std::fs::remove_file(dest);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_signature_is_asked_for_again_when_the_server_is_busy_for_a_moment() {
        let (address, seen) = crate::cloud_tts::test_support::serve(vec![(503, b"busy".to_vec()), (503, b"busy".to_vec()), (200, b"the-signature".to_vec())]);
        let got = fetch_signature(&format!("{address}/ScanMasterSetup.exe.sig"), "test").expect("the third try is answered");
        assert_eq!(got, "the-signature");
        assert_eq!(seen.lock().unwrap().len(), 3);
    }

    #[test]
    fn a_missing_signature_is_not_asked_for_again_and_again() {
        let (address, seen) = crate::cloud_tts::test_support::serve(vec![(404, b"not found".to_vec())]);
        let e = fetch_signature(&format!("{address}/x.sig"), "test").unwrap_err();
        assert_eq!(e, "HTTP 404");
        assert_eq!(seen.lock().unwrap().len(), 1);
    }

    fn unique_temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("scanmaster_update_installer_test_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn run_returns_false_when_installed_mode_has_no_installer_url() {
        let info = UpdateInstallInfo { installer_url: None, zip_url: None, version: "1.0.0".to_string() };
        let dir = unique_temp_dir("no_installer_url");
        let mut progress_calls = 0;
        let result = run(&info, &dir, false, "test", &mut |_| progress_calls += 1);
        assert_eq!(result, Ok(false));
        assert_eq!(progress_calls, 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn run_returns_false_when_portable_mode_has_no_zip_url() {
        let info = UpdateInstallInfo { installer_url: None, zip_url: None, version: "1.0.0".to_string() };
        let dir = unique_temp_dir("no_zip_url");
        let result = run(&info, &dir, true, "test", &mut |_| {});
        assert_eq!(result, Ok(false));
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn signed_file(version: &str) -> (PathBuf, [u8; 32], String) {
        let dir = unique_temp_dir(&format!("signed_{version}"));
        let file = dir.join(format!("ScanMasterSetup-{version}.exe"));
        std::fs::write(&file, b"installer bytes").unwrap();
        let (seed, public) = scanmaster_core::update_trust::generate_key().unwrap();
        let sha = scanmaster_core::update_trust::sha256_of_file(&file).unwrap();
        let signature = scanmaster_core::update_trust::sign_statement(&seed, &scanmaster_core::update_trust::signed_statement(version, &format!("ScanMasterSetup-{version}.exe"), &sha)).unwrap();
        (file, public, signature)
    }

    /// Real gap this guards against: a downloaded installer or update helper was
    /// run with nothing to show it came from the person who makes the releases.
    #[test]
    fn a_download_is_accepted_only_with_a_matching_signature_over_https() {
        let (file, public, signature) = signed_file("9.0.1");
        let url = "https://example.com/ScanMasterSetup-9.0.1.exe";
        let ok = check_signed(&public, url, &file, "9.0.1", &|u| { assert!(u.ends_with(".exe.sig")); Ok(signature.clone()) });
        assert!(ok.is_ok(), "{ok:?}");
        // No signature file, a wrong one, a file that was changed, and plain http are refused.
        assert!(check_signed(&public, url, &file, "9.0.1", &|_| Err("HTTP 404".into())).is_err());
        assert!(check_signed(&public, url, &file, "9.0.1", &|_| Ok("AAAA".into())).is_err());
        assert!(check_signed(&public, "http://example.com/ScanMasterSetup-9.0.1.exe", &file, "9.0.1", &|_| Ok(signature.clone())).is_err());
        std::fs::write(&file, b"installer bytes, changed").unwrap();
        assert!(check_signed(&public, url, &file, "9.0.1", &|_| Ok(signature.clone())).is_err());
        let _ = std::fs::remove_dir_all(file.parent().unwrap());
    }

    /// A tag from the release page must never become part of a path.
    #[test]
    fn a_version_that_would_leave_the_folder_is_refused_before_anything_is_downloaded() {
        let info = UpdateInstallInfo { installer_url: Some("https://example.invalid/x.exe".into()), zip_url: None, version: r"v9.0.0-a\..\..\x.1".to_string() };
        let e = run(&info, &std::env::temp_dir(), false, "test", &mut |_| panic!("nothing to download")).unwrap_err();
        assert!(e.contains("cannot be used"), "{e}");
    }

    #[test]
    fn each_update_gets_a_new_folder_and_old_ones_are_cleared() {
        let parent = unique_temp_dir("fresh");
        let first = fresh_dir(&parent, "download-").unwrap();
        std::fs::write(first.join("big.zip"), b"x").unwrap();
        let second = fresh_dir(&parent, "download-").unwrap();
        assert_ne!(first, second);
        assert!(!first.exists() && second.is_dir());
        let _ = std::fs::remove_dir_all(&parent);
    }

    #[test]
    fn the_real_release_key_is_not_the_placeholder() {
        assert_ne!(scanmaster_core::update_trust::UPDATE_PUBLIC_KEY, [0u8; 32]);
    }

    #[test]
    fn run_portable_errors_cleanly_when_the_update_helper_is_missing() {
        // A real, empty "home dir" with no ScanMaster.UpdateHelper.exe -
        // download_with_progress will genuinely try to fetch this URL
        // first, so use a real small reachable URL (the same one this
        // project's other real-network tests already use) to reach the
        // missing-helper check for real, not stub it out.
        let dir = unique_temp_dir("missing_helper");
        let info = UpdateInstallInfo { installer_url: None, zip_url: Some("https://raw.githubusercontent.com/DeenadayalanMoodley/ScanMaster-releases/main/README.md".to_string()), version: "1.0.0".to_string() };
        // The download here is not a signed release: use the test-feed switch.
        std::env::set_var("SCANMASTER_UPDATE_FEED", "test");
        let result = run(&info, &dir, true, "ScanMaster-Rust-Test/1.0", &mut |_| {});
        std::env::remove_var("SCANMASTER_UPDATE_FEED");
        assert!(result.is_err());
        assert!(result.unwrap_err().contains("UpdateHelper.exe not found"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn download_with_progress_real_small_file_reports_completion_and_writes_real_bytes() {
        let dir = unique_temp_dir("download_progress");
        let dest = dir.join("README.md");
        let mut last_progress = 0.0;
        download_with_progress("https://raw.githubusercontent.com/DeenadayalanMoodley/ScanMaster-releases/main/README.md", &dest, "ScanMaster-Rust-Test/1.0", &mut |p| last_progress = p).expect("real download should succeed");
        assert!(last_progress > 0.99, "expected progress to reach ~1.0, got {last_progress}");
        let content = std::fs::read_to_string(&dest).unwrap();
        assert!(content.contains("ScanMaster"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn download_with_progress_deletes_the_partial_file_on_a_real_404() {
        let dir = unique_temp_dir("download_404");
        let dest = dir.join("nope.bin");
        let result = download_with_progress("https://raw.githubusercontent.com/DeenadayalanMoodley/ScanMaster-releases/main/this-file-does-not-exist-12345.md", &dest, "ScanMaster-Rust-Test/1.0", &mut |_| {});
        assert!(result.is_err());
        assert!(!dest.exists(), "a failed download must not leave a partial/empty file behind");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
