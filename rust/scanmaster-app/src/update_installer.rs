//! Downloads and applies an `UpdateInfo` from `update_checker.rs` - direct
//! port of `ScanMaster.Core/Updates/UpdateInstaller.cs`.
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
use std::path::Path;
use std::process::Command;
use std::time::Duration;

/// Direct port of `UpdateInstaller.RunAsync`'s install-mode dispatch.
pub fn run(info: &UpdateInstallInfo, home_dir: &Path, is_portable: bool, user_agent: &str, progress: &mut impl FnMut(f64)) -> Result<bool, String> {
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
    let dest = std::env::temp_dir().join(format!("ScanMaster-Setup-{}.exe", info.version));
    download_with_progress(installer_url, &dest, user_agent, progress)?;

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
    };
    let manifest_path = std::env::temp_dir().join(format!("ScanMaster-update-{}.json", info.version));
    std::fs::write(&manifest_path, update_swap::manifest_to_json(&manifest)).map_err(|e| format!("failed to write update manifest: {e}"))?;
    let temp_helper = std::env::temp_dir().join(format!("ScanMaster.UpdateHelper.{}.exe", info.version));
    std::fs::copy(&helper, &temp_helper).map_err(|e| format!("could not stage update helper: {e}"))?;
    detached(&mut Command::new(&temp_helper)).arg(&manifest_path).spawn().map_err(|e| format!("failed to launch update helper: {e}"))?;
    Ok(true)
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
    let zip_path = staging.join(format!("ScanMaster-portable-{}.zip", info.version));

    download_with_progress(zip_url, &zip_path, user_agent, progress)?;

    let manifest = Manifest { source_zip: zip_path, target_root: home_dir.to_path_buf(), restart_exe: home_dir.join("ScanMaster.exe"), pid: std::process::id(), version: info.version.clone(), installer: None, installer_args: Vec::new() };
    let manifest_path = staging.join("manifest.json");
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
    let temp_helper = std::env::temp_dir().join(format!("ScanMaster.UpdateHelper.{}.exe", info.version));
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
        let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(600))).http_status_as_error(false).accept_encoding(ureq::config::AutoHeaderValue::None).build().into();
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
    use std::path::PathBuf;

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

    #[test]
    fn run_portable_errors_cleanly_when_the_update_helper_is_missing() {
        // A real, empty "home dir" with no ScanMaster.UpdateHelper.exe -
        // download_with_progress will genuinely try to fetch this URL
        // first, so use a real small reachable URL (the same one this
        // project's other real-network tests already use) to reach the
        // missing-helper check for real, not stub it out.
        let dir = unique_temp_dir("missing_helper");
        let info = UpdateInstallInfo { installer_url: None, zip_url: Some("https://raw.githubusercontent.com/DeenadayalanMoodley/ScanMaster-releases/main/README.md".to_string()), version: "1.0.0".to_string() };
        let result = run(&info, &dir, true, "ScanMaster-Rust-Test/1.0", &mut |_| {});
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
