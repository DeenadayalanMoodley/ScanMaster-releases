//! Real, end-to-end verification of the compiled
//! `scanmaster-updatehelper.exe` binary - runs it as a real subprocess
//! against a real manifest file and a real on-disk install tree, then
//! confirms it genuinely swapped the app folder and genuinely restarted
//! the app (via a real, detectable side effect the "restart" target
//! writes to disk).

use std::io::Write as _;
use std::path::PathBuf;
use std::process::Command;

fn unique_temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("scanmaster_updatehelper_integration_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn updatehelper_exe() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_scanmaster-updatehelper"))
}

fn build_zip(path: &std::path::Path, entries: &[(&str, &[u8])]) {
    let file = std::fs::File::create(path).unwrap();
    let mut writer = zip::ZipWriter::new(file);
    let options: zip::write::FileOptions<'_, ()> = zip::write::FileOptions::default();
    for (name, content) in entries {
        writer.start_file(*name, options).unwrap();
        writer.write_all(content).unwrap();
    }
    writer.finish().unwrap();
}

fn exited_pid() -> u32 {
    let mut child = Command::new("cmd.exe").args(["/C", "exit", "0"]).spawn().unwrap();
    let pid = child.id();
    child.wait().unwrap();
    pid
}

#[test]
fn real_updatehelper_swaps_the_app_and_restarts_it() {
    let root = unique_temp_dir("full_flow");
    std::fs::create_dir_all(root.join("app")).unwrap();
    std::fs::write(root.join("app").join("ScanMaster.exe"), b"OLD").unwrap();
    std::fs::write(root.join("ScanMaster.exe"), b"OLD launcher").unwrap();

    // The "restart target" is a real compiled fixture binary
    // (fake-restart-target.exe, built alongside this test) that writes a
    // marker file when run - a real, detectable side effect proving the
    // updater genuinely spawned it, not just claimed to. The update carries it
    // as the new launcher, so the restart runs what the update installed. It reads
    // the marker path from an env var, which it inherits from this test
    // process through the real updatehelper.exe subprocess in between
    // (real env-var inheritance down the process chain, not simulated).
    let fake = std::fs::read(env!("CARGO_BIN_EXE_fake-restart-target")).unwrap();
    let zip_path = root.join("update.zip");
    build_zip(&zip_path, &[("ScanMaster.exe", &fake), ("ScanMaster.UpdateHelper.exe", b"new helper"), ("app/ScanMaster.exe", b"NEW")]);
    let restart_marker = root.join("restarted.marker");
    let sha = {
        use sha2::Digest as _;
        sha2::Sha256::digest(std::fs::read(&zip_path).unwrap()).iter().map(|b| format!("{b:02x}")).collect::<String>()
    };

    let manifest_path = root.join("manifest.json");
    let manifest_json = serde_json::json!({
        "sourceZip": zip_path.to_string_lossy(),
        "targetRoot": root.to_string_lossy(),
        "restartExe": root.join("ScanMaster.exe").to_string_lossy(),
        // A process that has already exited (the helper waits for the
        // given one - ScanMaster - to exit before touching its files).
        "pid": exited_pid(),
        "version": "2.99.0",
        "sha256": sha,
    });
    std::fs::write(&manifest_path, manifest_json.to_string()).unwrap();

    let status = Command::new(updatehelper_exe()).arg(&manifest_path).env("SCANMASTER_TEST_MARKER", &restart_marker).status().expect("real updatehelper process should spawn");
    assert!(status.success(), "real updatehelper should exit 0 on a successful swap");

    assert_eq!(std::fs::read(root.join("app").join("ScanMaster.exe")).unwrap(), b"NEW", "the app binary should be genuinely replaced");
    assert_eq!(std::fs::read(root.join("ScanMaster.UpdateHelper.exe")).unwrap(), b"new helper");

    // The restart target runs on its own: give it a brief real moment to
    // write its marker file before checking.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while !restart_marker.exists() && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    assert!(restart_marker.exists(), "the real restart target should have genuinely been spawned and run");
    let leftovers: Vec<String> = std::fs::read_dir(&root).unwrap().flatten().map(|e| e.file_name().to_string_lossy().to_string()).filter(|n| n.starts_with("update-")).collect();
    assert!(leftovers.is_empty(), "the update must not leave staging or backup folders behind: {leftovers:?}");

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn real_updatehelper_exits_nonzero_with_no_manifest_argument() {
    let status = Command::new(updatehelper_exe()).status().expect("real updatehelper process should spawn");
    assert!(!status.success());
}

/// Installed mode: once ScanMaster has exited, the helper starts the
/// downloaded setup (here the fixture, which writes the marker) instead of
/// swapping files, and leaves the install folder alone.
#[test]
fn real_updatehelper_runs_the_installer_in_installed_mode() {
    let root = unique_temp_dir("installer_mode");
    std::fs::create_dir_all(root.join("app")).unwrap();
    std::fs::write(root.join("app").join("scanmaster-app.exe"), b"OLD").unwrap();
    let marker = root.join("installer_ran.marker");
    let fake_setup = PathBuf::from(env!("CARGO_BIN_EXE_fake-restart-target"));

    let manifest_path = root.join("manifest.json");
    let manifest_json = serde_json::json!({
        "sourceZip": fake_setup.to_string_lossy(),
        "targetRoot": root.to_string_lossy(),
        "restartExe": root.join("ScanMaster.exe").to_string_lossy(),
        "pid": exited_pid(),
        "version": "v2.99.0",
        "installer": fake_setup.to_string_lossy(),
        "installerArgs": ["/SILENT", "/RESTARTAPP=1"],
    });
    std::fs::write(&manifest_path, manifest_json.to_string()).unwrap();

    let status = Command::new(updatehelper_exe()).arg(&manifest_path).env("SCANMASTER_TEST_MARKER", &marker).status().expect("spawn");
    assert!(status.success());
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while !marker.exists() && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    assert!(marker.exists(), "the installer should have been started");
    assert_eq!(std::fs::read(root.join("app").join("scanmaster-app.exe")).unwrap(), b"OLD", "installed mode must not swap files itself");
    let _ = std::fs::remove_dir_all(&root);
}
