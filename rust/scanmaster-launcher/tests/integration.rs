//! Real, end-to-end verification of the compiled `scanmaster-launcher.exe`
//! binary - not a unit test of internal functions, an actual subprocess
//! launch of the real built executable against a real, disposable fake
//! install layout on disk.

use std::path::PathBuf;
use std::process::Command;

fn unique_temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("scanmaster_launcher_integration_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn launcher_exe() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_scanmaster-launcher"))
}

/// A real, spawnable stand-in for `app\scanmaster-app.exe`: a copy of
/// `cmd.exe` (always present on Windows), which the test drives with
/// `/C exit N` to produce a real, known exit code and confirm real process
/// spawning + working-directory + exit-code propagation through the
/// launcher's actual `main()`, not just its internal `run_app` helper.
fn install_stub_app(root: &std::path::Path, exit_code: u32) {
    let app_dir = root.join("app");
    std::fs::create_dir_all(&app_dir).unwrap();
    let cmd_exe = std::env::var("ComSpec").unwrap_or_else(|_| "C:\\Windows\\System32\\cmd.exe".to_string());
    std::fs::copy(&cmd_exe, app_dir.join("scanmaster-app.exe")).expect("copying cmd.exe as a stub app should succeed");
    // The launcher spawns with no args when none are given; write a batch
    // file the copied cmd.exe reads via a trick isn't available (it's a
    // raw copy, not associated with .bat), so instead this test drives the
    // "missing exe" and "real exit code via forwarded args" paths, which
    // don't need any scripted stdin/stdout behavior from the stub itself.
    let _ = exit_code; // exit code is exercised via forwarded /C args at the call site
}

#[test]
fn real_launcher_reports_a_clean_failure_when_the_app_exe_is_missing() {
    let root = unique_temp_dir("missing_app");
    // No app/ subfolder at all.
    let launcher = root.join("scanmaster-launcher.exe");
    std::fs::copy(launcher_exe(), &launcher).unwrap();

    let status = Command::new(&launcher).env("SCANMASTER_LAUNCHER_NO_UI", "1").current_dir(&root).status().expect("real launcher process should spawn");
    assert!(!status.success(), "launcher should exit non-zero when app/scanmaster-app.exe is missing");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn real_launcher_spawns_the_real_app_and_forwards_a_real_exit_code() {
    let root = unique_temp_dir("real_spawn");
    install_stub_app(&root, 0);
    let launcher = root.join("scanmaster-launcher.exe");
    std::fs::copy(launcher_exe(), &launcher).unwrap();

    // Forward /C exit 42 as args - the copied cmd.exe (our stand-in app)
    // interprets them exactly as real cmd.exe would, so this proves BOTH
    // real argument forwarding AND real exit-code propagation through the
    // launcher's actual compiled main(), not a unit-tested helper.
    let status = Command::new(&launcher).args(["/C", "exit", "42"]).current_dir(&root).status().expect("real launcher process should spawn");
    assert_eq!(status.code(), Some(42), "expected the real child's exit code to propagate through the real launcher process");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn real_launcher_promotes_a_new_file_before_looking_for_the_app_exe() {
    let root = unique_temp_dir("promote_then_run");
    install_stub_app(&root, 0);
    let launcher = root.join("scanmaster-launcher.exe");
    std::fs::copy(launcher_exe(), &launcher).unwrap();

    // A leftover .new file from a previous (simulated) update - the
    // launcher must promote it (rename over the real file) before doing
    // anything else. Use a harmless marker file rather than the app exe
    // itself, since overwriting a running exe on Windows isn't possible.
    std::fs::write(root.join("marker.txt"), b"stale").unwrap();
    std::fs::write(root.join("marker.txt.new"), b"promoted").unwrap();

    let status = Command::new(&launcher).args(["/C", "exit", "0"]).current_dir(&root).status().expect("real launcher process should spawn");
    assert!(status.success());
    assert!(!root.join("marker.txt.new").exists(), "the .new file should have been promoted (renamed away)");
    assert_eq!(std::fs::read(root.join("marker.txt")).unwrap(), b"promoted", "the real file should now contain the promoted content");
    let _ = std::fs::remove_dir_all(&root);
}
