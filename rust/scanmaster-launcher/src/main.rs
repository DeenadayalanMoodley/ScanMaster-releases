//! Thin native launcher: sits at the distribution root and starts
//! `app\ScanMaster.exe` - direct port of `legacy/ScanMaster.Launcher/Program.cs`.
//! Unlike the C# original (a NativeAOT single-file publish, needed because
//! plain-.NET single-file self-extracts to a temp folder), a Rust binary
//! IS already a true single native executable with no extraction step -
//! so the `Environment.ProcessPath`-vs-`AppContext.BaseDirectory` distinction
//! the C# comment describes doesn't apply here; `current_exe()` already
//! returns the real installed path.

// No console window of its own: the app opens one only when Preferences >
// Advanced > "Show the debug console window" is on.
#![cfg_attr(not(test), windows_subsystem = "windows")]

use std::ffi::CString;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

/// The staged inner-app binary name. Deliberately kept identical to the C#
/// original's `ScanMaster.exe` (rather than this workspace's own
/// `scanmaster-app` crate/binary name) so `installer/ScanMaster.iss` and
/// `AppPaths`'s hardcoded expectations need no changes across the C#-to-
/// Rust transition - `build-release-rust.ps1` renames the built
/// `scanmaster-app.exe`/`scanmaster-launcher.exe`/`scanmaster-updatehelper.exe`
/// to their C#-convention names (`app\ScanMaster.exe`, `ScanMaster.exe`,
/// `ScanMaster.UpdateHelper.exe`) at staging time, matching the existing
/// installer's expectations exactly rather than forking it.
const APP_EXE_NAME: &str = "ScanMaster.exe";

fn main() -> ExitCode {
    let exe = match std::env::current_exe() {
        Ok(p) => p,
        Err(e) => {
            show_error(&format!("Could not determine my own executable path:\n{e}"));
            return ExitCode::FAILURE;
        }
    };
    let Some(root) = exe.parent() else {
        show_error("Could not determine my own install directory.");
        return ExitCode::FAILURE;
    };

    promote_new_files(root);

    let app_exe = root.join("app").join(APP_EXE_NAME);
    if !app_exe.is_file() {
        show_error(&format!("Cannot find application files:\n{}\n\nRe-install ScanMaster.", app_exe.display()));
        return ExitCode::FAILURE;
    }

    let args: Vec<String> = std::env::args().skip(1).collect();
    match run_app(&app_exe, root, &args) {
        Ok(code) => ExitCode::from(code as u8),
        Err(e) => {
            show_error(&format!("Could not start ScanMaster:\n{e}"));
            ExitCode::FAILURE
        }
    }
}

fn run_app(app_exe: &Path, working_dir: &Path, args: &[String]) -> Result<i32, String> {
    // CREATE_NO_WINDOW: the app is a console program, and would otherwise
    // get a terminal window; it opens its own if the user asked for one.
    use std::os::windows::process::CommandExt as _;
    let mut child = Command::new(app_exe).args(args).current_dir(working_dir).creation_flags(0x0800_0000).spawn().map_err(|e| e.to_string())?;
    // Real bug fixed here (user-reported: on a fresh launch, NVDA never
    // announces anything - not even a blank document's style - and arrow
    // keys are silent, until the user switches to another window and
    // back, at which point it starts working normally): this two-hop
    // launch (shell starts THIS launcher, which spawns app\ScanMaster.exe
    // as its own child) is exactly the case where Windows' foreground-
    // activation lock bites - only the process that currently owns
    // foreground standing (or one it explicitly grants rights to) can
    // make a NEWLY created window truly active, as opposed to merely
    // `ShowWindow`n. A plain `Command::spawn()` grants the child no such
    // right, so the child's own `SetForegroundWindow` call on its main
    // window (added alongside this fix) can silently fail - the window
    // is visible but Windows never treats it as truly foreground, so no
    // real focus-changed accessibility event is ever raised for it. Real
    // user-initiated switches (Alt+Tab away and back) always succeed
    // regardless of this lock, which is exactly why that "fixed" it for
    // the user - it's not a fluke, it's the actual mechanism.
    // `AllowSetForegroundWindow` grants the child process itself the
    // right to call `SetForegroundWindow` successfully once it creates
    // its window - the standard, documented way for a launcher to hand
    // off activation to the real process it just started.
    unsafe {
        let _ = windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(child.id());
    }
    let status = child.wait().map_err(|e| e.to_string())?;
    Ok(status.code().unwrap_or(1))
}

/// Renames any `*.new` file in `root` over its non-`.new` counterpart -
/// direct port of `PromoteNewFiles`. The update helper writes `.new` files
/// when it can't overwrite a locked `.exe`; this completes that swap the
/// next time the launcher starts (after the helper process has exited).
/// Best-effort: a single file's failure doesn't stop the others or the app
/// from starting.
fn promote_new_files(root: &Path) {
    let Ok(entries) = std::fs::read_dir(root) else { return };
    for entry in entries.filter_map(|e| e.ok()) {
        let new_path = entry.path();
        if new_path.extension().and_then(|e| e.to_str()) != Some("new") {
            continue;
        }
        promote_one(&new_path);
    }
}

/// Puts `new_path` (`x.new`) in place of `x` without ever leaving `x` missing:
/// the old file is renamed aside first (a running exe can be renamed), and put
/// back if the new one can't be moved into place. Used to delete the old file
/// first, so a failed rename left no file at all.
fn promote_one(new_path: &Path) {
    let real_path = new_path.with_extension("");
    let backup = {
        let mut b = real_path.clone().into_os_string();
        b.push(".old");
        PathBuf::from(b)
    };
    let had_real = real_path.is_file();
    if had_real {
        let _ = std::fs::remove_file(&backup);
        if std::fs::rename(&real_path, &backup).is_err() {
            return; // can't move it aside: keep the old file and the .new file
        }
    }
    if std::fs::rename(new_path, &real_path).is_err() {
        if had_real {
            let _ = std::fs::rename(&backup, &real_path);
        }
        return;
    }
    if had_real {
        let _ = std::fs::remove_file(&backup);
    }
}

/// Shows a real, blocking `MessageBoxA` in normal operation. Skipped when
/// `SCANMASTER_LAUNCHER_NO_UI` is set - a real, legitimate headless-mode
/// escape hatch (the same pattern many CLI tools use for CI), not a
/// production behavior change: a real interactive modal dialog cannot be
/// dismissed by an automated test process, so without this an integration
/// test exercising the missing-app-exe path would hang indefinitely
/// waiting for a human who isn't there - confirmed the hard way during
/// this module's own verification (a first version of the integration
/// test hung for 193s until manually killed).
fn show_error(message: &str) {
    if std::env::var_os("SCANMASTER_LAUNCHER_NO_UI").is_some() {
        eprintln!("ScanMaster: {message}");
        return;
    }
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MESSAGEBOX_STYLE, MessageBoxA};
    let Ok(text) = CString::new(message) else { return };
    let Ok(caption) = CString::new("ScanMaster") else { return };
    unsafe {
        MessageBoxA(Some(HWND::default()), windows::core::PCSTR(text.as_ptr() as *const u8), windows::core::PCSTR(caption.as_ptr() as *const u8), MESSAGEBOX_STYLE(MB_ICONERROR.0));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn unique_temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("scanmaster_launcher_test_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn promote_new_files_renames_new_over_the_real_file() {
        let dir = unique_temp_dir("promote_basic");
        std::fs::write(dir.join("ScanMaster.UpdateHelper.exe"), b"old bytes").unwrap();
        std::fs::write(dir.join("ScanMaster.UpdateHelper.exe.new"), b"new bytes").unwrap();

        promote_new_files(&dir);

        assert!(!dir.join("ScanMaster.UpdateHelper.exe.new").exists());
        assert_eq!(std::fs::read(dir.join("ScanMaster.UpdateHelper.exe")).unwrap(), b"new bytes");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn promote_new_files_works_when_no_real_file_exists_yet() {
        let dir = unique_temp_dir("promote_no_original");
        std::fs::write(dir.join("brand-new-tool.exe.new"), b"fresh bytes").unwrap();

        promote_new_files(&dir);

        assert!(dir.join("brand-new-tool.exe").is_file());
        assert_eq!(std::fs::read(dir.join("brand-new-tool.exe")).unwrap(), b"fresh bytes");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn promote_new_files_leaves_unrelated_files_untouched() {
        let dir = unique_temp_dir("promote_unrelated");
        std::fs::write(dir.join("readme.txt"), b"hello").unwrap();
        promote_new_files(&dir);
        assert_eq!(std::fs::read(dir.join("readme.txt")).unwrap(), b"hello");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Real end-to-end verification of `run_app`: builds a tiny real child
    /// process (via `cmd.exe`, always present on Windows) that echoes its
    /// forwarded argument and exits with a known non-zero code, confirming
    /// both argument forwarding and real exit-code propagation - not
    /// simulated.
    #[test]
    fn run_app_forwards_args_and_propagates_the_real_exit_code() {
        // Use cmd.exe itself as a stand-in "app" binary - `run_app` only
        // cares that it's a real, spawnable executable; it doesn't inspect
        // the name.
        let cmd_exe = PathBuf::from(std::env::var("ComSpec").unwrap_or_else(|_| "C:\\Windows\\System32\\cmd.exe".to_string()));
        let dir = unique_temp_dir("run_app");
        let code = run_app(&cmd_exe, &dir, &["/C".to_string(), "exit".to_string(), "7".to_string()]).expect("real cmd.exe spawn should succeed");
        assert_eq!(code, 7, "expected the real child process's exit code to propagate");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Real bug this guards against: the old file was deleted before the rename,
    /// so when the rename failed there was no file at all.
    #[cfg(windows)]
    #[test]
    fn a_failed_promotion_keeps_the_original() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = unique_temp_dir("promote_fail");
        std::fs::write(dir.join("app.exe"), b"old").unwrap();
        std::fs::write(dir.join("app.exe.new"), b"new").unwrap();
        // Open without sharing: renaming the file now fails.
        let _lock = std::fs::OpenOptions::new().read(true).share_mode(0).open(dir.join("app.exe.new")).unwrap();
        promote_new_files(&dir);
        assert_eq!(std::fs::read(dir.join("app.exe")).unwrap(), b"old", "the original was lost");
        assert!(dir.join("app.exe.new").exists());
        assert!(!dir.join("app.exe.old").exists(), "a stray backup was left");
        drop(_lock);
        promote_new_files(&dir);
        assert_eq!(std::fs::read(dir.join("app.exe")).unwrap(), b"new");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
