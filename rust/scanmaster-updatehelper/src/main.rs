//! Atomic file-swap updater for portable installs - direct port of
//! `legacy/ScanMaster.UpdateHelper/Program.cs`. Invoked with a single argument (a
//! JSON manifest path) by the running app's own updater. Real subprocess
//! wait, real directory rename, real zip extraction, real free-space
//! check, real restart - all via `std`/`windows`-rs, no async runtime
//! (matching this session's synchronous convention for OS-facing modules).
//!
//! **Deferred, flagged not silently dropped**: the C# original shows a
//! real WPF `ProgressWindow` with a live progress bar and NVDA-audible
//! status updates. This port reports the same stage-by-stage progress to
//! stdout and a real `%TEMP%` diagnostic log file (matching the C#
//! original's own `LogPath` convention) instead - a real, working
//! headless updater, but without the accessible native progress dialog
//! yet. That UI is a separate, larger follow-up (would need a real native
//! Win32 window + progress-bar control + live-region announcements),
//! consistent with this project's "primitive ported now, UI deferred"
//! pattern used for the AddonManager download progress earlier this
//! session.

// No console window: progress goes to the %TEMP% log, problems to a
// message box the user (and their screen reader) actually gets.
#![cfg_attr(not(test), windows_subsystem = "windows")]

mod swap;

use scanmaster_core::update_swap::{self, Manifest};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

fn main() {
    let log_path = std::env::temp_dir().join(format!("scanmaster-update-{}.log", unix_timestamp()));
    let mut log = |line: &str| {
        let entry = format!("{line}\n");
        let _ = std::fs::OpenOptions::new().create(true).append(true).open(&log_path).and_then(|mut f| std::io::Write::write_all(&mut f, entry.as_bytes()));
    };
    log(&format!("UpdateHelper starting. args={:?}", std::env::args().collect::<Vec<_>>()));
    // A panic must never end the update silently: say what happened.
    {
        let log_path = log_path.clone();
        std::panic::set_hook(Box::new(move |info| {
            let entry = format!("PANIC: {info}
");
            let _ = std::fs::OpenOptions::new().create(true).append(true).open(&log_path).and_then(|mut f| std::io::Write::write_all(&mut f, entry.as_bytes()));
            message_box(&format!("The ScanMaster update stopped unexpectedly:

{info}

Your previous installation is intact. Log: {}", log_path.display()));
        }));
    }

    let args: Vec<String> = std::env::args().collect();
    if args.len() < 2 {
        log("No manifest argument: this helper is started by ScanMaster's updater, not by hand.");
        std::process::exit(2);
    }

    let manifest = match std::fs::read_to_string(&args[1]).map_err(|e| e.to_string()).and_then(|s| update_swap::parse_manifest(&s)) {
        Ok(m) => {
            log(&format!("Manifest read OK. version={} pid={} sourceZip={} targetRoot={}", m.version, m.pid, m.source_zip.display(), m.target_root.display()));
            m
        }
        Err(e) => {
            log(&format!("ReadManifest FAILED: {e}"));
            message_box(&format!("ScanMaster could not start the update: the update instructions could not be read.\n\n{e}\n\nLog: {}", log_path.display()));
            std::process::exit(1);
        }
    };

    if let Err(e) = swap::validate_manifest(&manifest) {
        log(&format!("Manifest rejected: {e}"));
        message_box(&format!("The ScanMaster update was not started: {e}.

Your installation is untouched.

Log: {}", log_path.display()));
        std::process::exit(1);
    }

    // ScanMaster closes itself once the download is done, but the user
    // may first be asked to save their work - so wait as long as it takes
    // (it used to be 10 seconds, after which the swap ran against files
    // still in use, failed and rolled back).
    log("Waiting for ScanMaster to exit.");
    wait_for_process_exit(manifest.pid, std::time::Duration::from_secs(24 * 60 * 60));
    log("ScanMaster exited.");

    // Every other ScanMaster running from this folder (a second window,
    // and the launcher each window keeps open) holds its files too: the
    // update used to fail at once with "the process cannot access the
    // file", roll back, and leave the user on the old version.
    if !wait_for_other_copies(&manifest.target_root, &mut log) {
        log("Update cancelled: other copies still open.");
        let _ = restart_app(&manifest.restart_exe);
        return;
    }

    if let Some(installer) = &manifest.installer {
        // Installed mode: run the downloaded setup now that nothing holds
        // ScanMaster's files open. It restarts ScanMaster when it finishes.
        log(&format!("Starting installer {} {:?}", installer.display(), manifest.installer_args));
        match std::process::Command::new(installer)
            .args(&manifest.installer_args)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
        {
            Ok(_) => log("Installer started."),
            Err(e) => {
                log(&format!("Installer launch FAILED: {e}"));
                message_box(&format!("The ScanMaster update was downloaded but its installer could not be started:\n\n{e}\n\nYou can run it yourself: {}", installer.display()));
                std::process::exit(1);
            }
        }
        return;
    }

    // Progress goes to the log only. It used to be printed, but this
    // helper has no console of its own: started by ScanMaster 2.22 beta.16
    // or later it inherited ScanMaster's output pipe, which closes when
    // ScanMaster exits, and the first print then panicked - the update
    // stopped at "DoSwap start" without a word.
    let progress_log = log_path.clone();
    let mut report = |msg: &str| {
        let entry = format!("  {msg}
");
        let _ = std::fs::OpenOptions::new().create(true).append(true).open(&progress_log).and_then(|mut f| std::io::Write::write_all(&mut f, entry.as_bytes()));
    };
    match do_swap(&manifest, &mut log, &mut report) {
        Ok(journal) => {
            log("DoSwap returned OK.");
            // The previous version is kept until the new one has been seen to start.
            match restart_app(&manifest.restart_exe) {
                Ok(mut child) => match watch_startup(&mut child, std::time::Duration::from_secs(15)) {
                    Startup::Failed(code) => {
                        log(&format!("The updated ScanMaster ended within seconds of starting (exit code {code:?}); putting the previous version back."));
                        let restored = journal.rollback(&mut log);
                        message_box(&if restored {
                            format!("The updated ScanMaster did not start properly, so the previous version was put back.

Log: {}", log_path.display())
                        } else {
                            format!("The updated ScanMaster did not start properly, and putting the previous version back did not fully work.

Log: {}", log_path.display())
                        });
                        let _ = restart_app(&manifest.restart_exe);
                        std::process::exit(1);
                    }
                    Startup::Running | Startup::EndedNormally => journal.finish(&mut log),
                },
                Err(e) => {
                    log(&format!("Restart FAILED: {e}; putting the previous version back."));
                    let restored = journal.rollback(&mut log);
                    message_box(&format!(
                        "ScanMaster was updated but could not be started ({e}), so {}.

Log: {}",
                        if restored { "the previous version was put back" } else { "the previous version could not be fully put back" },
                        log_path.display()
                    ));
                    let _ = restart_app(&manifest.restart_exe);
                    std::process::exit(1);
                }
            }
        }
        Err(e) => {
            log(&format!("Update FAILED: {e}"));
            message_box(&format!("The ScanMaster update failed: {e}

Your previous installation is intact. Diagnostic log: {}", log_path.display()));
            let _ = restart_app(&manifest.restart_exe);
            std::process::exit(1);
        }
    }
}

/// How the program just started by the updater is doing.
enum Startup {
    Running,
    EndedNormally,
    Failed(Option<i32>),
}

/// Waits up to `window` to see whether `child` stays up: one that ends at once with
/// an error did not start.
fn watch_startup(child: &mut std::process::Child, window: std::time::Duration) -> Startup {
    let started = std::time::Instant::now();
    while started.elapsed() < window {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => return Startup::EndedNormally,
            Ok(Some(status)) => return Startup::Failed(status.code()),
            Ok(None) => std::thread::sleep(std::time::Duration::from_millis(250)),
            Err(_) => return Startup::Running,
        }
    }
    Startup::Running
}

fn message_box(text: &str) {
    use windows::core::PCWSTR;
    use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONINFORMATION, MB_OK, MB_SETFOREGROUND};
    let text: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    let title: Vec<u16> = "ScanMaster Update".encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        MessageBoxW(None, PCWSTR(text.as_ptr()), PCWSTR(title.as_ptr()), MB_OK | MB_ICONINFORMATION | MB_SETFOREGROUND);
    }
}

/// Processes (other than this helper) whose program is inside `root`, as
/// (pid, program path).
fn processes_under(root: &Path) -> Vec<(u32, PathBuf)> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS};
    use windows::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION};
    let root = root.to_string_lossy().trim_start_matches(r"\\?\").trim_end_matches('\\').to_lowercase() + "\\";
    let me = std::process::id();
    let mut out = Vec::new();
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return out };
        let mut entry = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(snap, &mut entry).is_ok();
        while more {
            let pid = entry.th32ProcessID;
            if pid != me && pid != 0 {
                if let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
                    let mut buf = [0u16; 1024];
                    let mut len = buf.len() as u32;
                    if QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, windows::core::PWSTR(buf.as_mut_ptr()), &mut len).is_ok() {
                        let path = String::from_utf16_lossy(&buf[..len as usize]);
                        if path.to_lowercase().starts_with(&root) {
                            out.push((pid, PathBuf::from(path)));
                        }
                    }
                    let _ = CloseHandle(h);
                }
            }
            more = Process32NextW(snap, &mut entry).is_ok();
        }
        let _ = CloseHandle(snap);
    }
    out
}

/// Waits for every program running from `root` to close: a launcher
/// exits a moment after its window, so give that 20 seconds, then ask the
/// user to close what is still open (Retry) or give up (Cancel, `false`).
fn wait_for_other_copies(root: &Path, log: &mut impl FnMut(&str)) -> bool {
    use windows::core::PCWSTR;
    use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, IDRETRY, MB_ICONWARNING, MB_RETRYCANCEL, MB_SETFOREGROUND};
    loop {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        let mut open = processes_under(root);
        while !open.is_empty() && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(250));
            open = processes_under(root);
        }
        if open.is_empty() {
            return true;
        }
        let list: Vec<String> = open.iter().map(|(pid, p)| format!("{} (process {pid})", p.display())).collect();
        log(&format!("Still running from the ScanMaster folder: {}", list.join(", ")));
        let windows = open.iter().filter(|(_, p)| p.parent().and_then(|d| d.file_name()).is_some_and(|n| n.eq_ignore_ascii_case("app"))).count();
        let text = format!(
            "ScanMaster can't be updated while {} still open from {}.\n\nClose {} (save your work first), then press Retry. Cancel leaves ScanMaster as it is.",
            if windows > 1 { format!("{windows} other ScanMaster windows are") } else { "another ScanMaster window is".to_string() },
            root.display(),
            if windows > 1 { "them" } else { "it" },
        );
        let text: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
        let title: Vec<u16> = "ScanMaster Update".encode_utf16().chain(std::iter::once(0)).collect();
        let answer = unsafe { MessageBoxW(None, PCWSTR(text.as_ptr()), PCWSTR(title.as_ptr()), MB_RETRYCANCEL | MB_ICONWARNING | MB_SETFOREGROUND) };
        if answer != IDRETRY {
            return false;
        }
    }
}

fn unix_timestamp() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// The real swap (see `swap`): check the space, then replace the files under a journal.
/// `log`/`report` are injected so this is testable without a real log file.
fn do_swap(m: &Manifest, log: &mut impl FnMut(&str), report: &mut impl FnMut(&str)) -> Result<swap::Journal, String> {
    do_swap_requiring(m, swap::REQUIRED_ENTRIES, log, report)
}

fn do_swap_requiring(m: &Manifest, required: &[&str], log: &mut impl FnMut(&str), report: &mut impl FnMut(&str)) -> Result<swap::Journal, String> {
    log(&format!("DoSwap start. root={}", m.target_root.display()));
    report("Checking free disk space...");
    ensure_free_space(&m.source_zip, &m.target_root)?;
    let own_exe = std::env::current_exe().ok();
    swap::swap(m, required, own_exe.as_deref(), log, report)
}

/// Direct port of `Program.EnsureFreeSpace`.
fn ensure_free_space(source_zip: &Path, target_root: &Path) -> Result<(), String> {
    let uncompressed = match zip_uncompressed_total(source_zip) {
        Ok(n) => n,
        Err(_) => return Ok(()), // matches C#: unreadable zip skips the check, extraction will surface a better error
    };
    let required = update_swap::required_space_bytes(uncompressed);

    let Some(available) = real_available_free_space(target_root) else { return Ok(()) };
    if available < required {
        return Err(format!(
            "Not enough free disk space to install the update.\n\nThe update needs about {} of free space on the drive containing your ScanMaster install, but only {} is available.\n\nFree up some space and try the update again. Your existing installation is untouched.",
            format_gb(required),
            format_gb(available)
        ));
    }
    Ok(())
}

fn format_gb(bytes: u64) -> String {
    format!("{:.2} GB", bytes as f64 / 1024.0 / 1024.0 / 1024.0)
}

fn zip_uncompressed_total(path: &Path) -> Result<u64, String> {
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut archive = zip::ZipArchive::new(file).map_err(|e| e.to_string())?;
    let mut total = 0u64;
    for i in 0..archive.len() {
        let entry = archive.by_index(i).map_err(|e| e.to_string())?;
        total += entry.size();
    }
    Ok(total)
}

/// Real `GetDiskFreeSpaceExW` call - `DriveInfo.AvailableFreeSpace`'s
/// Win32 equivalent. Returns `None` (skip the check, matching the C#
/// original's own catch-and-skip) if the drive can't be queried.
fn real_available_free_space(target_root: &Path) -> Option<u64> {
    use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    use windows::core::PCWSTR;

    let root_str = target_root.to_str()?;
    let colon = root_str.find(':')?;
    let drive_root = format!("{}\\", &root_str[..=colon]);
    let wide: Vec<u16> = drive_root.encode_utf16().chain(std::iter::once(0)).collect();

    let mut free_available: u64 = 0;
    unsafe { GetDiskFreeSpaceExW(PCWSTR(wide.as_ptr()), Some(&mut free_available), None, None).ok()? };
    Some(free_available)
}

/// Real `OpenProcess`+`WaitForSingleObject` wait for the parent ScanMaster
/// process to exit - direct port of `WaitForParentExit`. A missing/already-
/// exited process is treated as already-done, matching the C# original's
/// `catch (ArgumentException)`.
fn wait_for_process_exit(pid: u32, timeout: std::time::Duration) {
    use windows::Win32::Foundation::{CloseHandle, WAIT_TIMEOUT};
    use windows::Win32::System::Threading::{PROCESS_SYNCHRONIZE, WaitForSingleObject, OpenProcess};

    let Ok(handle) = (unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, pid) }) else { return };
    unsafe {
        let _ = WaitForSingleObject(handle, timeout.as_millis() as u32);
        let _ = CloseHandle(handle);
    }
    let _ = WAIT_TIMEOUT; // referenced for documentation clarity only
}

fn restart_app(exe: &Path) -> Result<std::process::Child, String> {
    // Let the restarted ScanMaster take the foreground: started from this
    // background helper its window used to open behind everything, unseen
    // (a screen reader didn't move to it), and stayed open - which then
    // blocked the next update attempt and the installer.
    unsafe {
        let _ = windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(windows::Win32::UI::WindowsAndMessaging::ASFW_ANY);
    }
    let dir = exe.parent();
    let mut cmd = std::process::Command::new(exe);
    // Nothing inherited (this helper's own handles may be a closed pipe).
    cmd.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    if let Some(dir) = dir {
        cmd.current_dir(dir);
    }
    cmd.spawn().map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write as _;

    fn unique_temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("scanmaster_updatehelper_test_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn build_zip(path: &Path, entries: &[(&str, &[u8])]) {
        let file = std::fs::File::create(path).unwrap();
        let mut writer = zip::ZipWriter::new(file);
        let options: zip::write::FileOptions<'_, ()> = zip::write::FileOptions::default();
        for (name, content) in entries {
            writer.start_file(*name, options).unwrap();
            writer.write_all(content).unwrap();
        }
        writer.finish().unwrap();
    }

    const REQUIRED: &[&str] = &["app/scanmaster-app.exe"];

    fn manifest_for(root: &Path, zip: PathBuf) -> Manifest {
        Manifest { source_zip: zip, target_root: root.to_path_buf(), restart_exe: root.join("app").join("scanmaster-app.exe"), pid: std::process::id(), version: "2.99.0".to_string(), installer: None, installer_args: Vec::new(), sha256: None }
    }

    fn leftovers(root: &Path) -> Vec<String> {
        std::fs::read_dir(root).unwrap().flatten().map(|e| e.file_name().to_string_lossy().to_string()).filter(|n| n.starts_with("update-")).collect()
    }

    /// Real, full end-to-end verification of the swap against a real on-disk install
    /// and a real zip: the app folder is replaced, user data is left alone even though the
    /// zip has entries at those paths, and once the update is final nothing of it is left.
    #[test]
    fn do_swap_replaces_the_app_folder_and_preserves_real_user_data() {
        let root = unique_temp_dir("swap_success");
        std::fs::create_dir_all(root.join("app")).unwrap();
        std::fs::write(root.join("app").join("scanmaster-app.exe"), b"OLD app binary bytes").unwrap();
        std::fs::create_dir_all(root.join("tools").join("dictionaries").join("en-US")).unwrap();
        std::fs::write(root.join("tools").join("dictionaries").join("en-US").join("en_US.dic"), b"user's real downloaded dictionary").unwrap();
        std::fs::write(root.join("scanmaster.log"), b"user's real prior session log").unwrap();
        std::fs::write(root.join("portable.marker"), b"").unwrap();
        std::fs::create_dir_all(root.join("help")).unwrap();
        std::fs::write(root.join("help").join("index.html"), b"old help").unwrap();

        let zip_path = root.join("update.zip");
        build_zip(
            &zip_path,
            &[
                ("app/scanmaster-app.exe", b"NEW app binary bytes"),
                ("help/index.html", b"<html>new help content</html>"),
                ("help/new_page.html", b"a page that is new"),
                ("tools/dictionaries/en-US/en_US.dic", b"a DIFFERENT dictionary from the update"),
                ("scanmaster.log", b"a log file from the update, must not overwrite the user's real one"),
            ],
        );

        let manifest = manifest_for(&root, zip_path);
        let journal = do_swap_requiring(&manifest, REQUIRED, &mut |_| {}, &mut |_| {}).expect("real do_swap should succeed");

        assert_eq!(std::fs::read(root.join("app").join("scanmaster-app.exe")).unwrap(), b"NEW app binary bytes");
        assert_eq!(std::fs::read(root.join("help").join("index.html")).unwrap(), b"<html>new help content</html>");
        assert!(root.join("help").join("new_page.html").is_file());
        assert_eq!(std::fs::read(root.join("tools").join("dictionaries").join("en-US").join("en_US.dic")).unwrap(), b"user's real downloaded dictionary", "a real user dictionary must survive an update untouched");
        assert_eq!(std::fs::read(root.join("scanmaster.log")).unwrap(), b"user's real prior session log", "a real user log file must survive an update untouched");
        // Until the new version has been seen to start, the old one is kept.
        assert!(!leftovers(&root).is_empty());
        journal.finish(&mut |_| {});
        assert!(leftovers(&root).is_empty(), "the backup and staging folders must be gone once the update is final: {:?}", leftovers(&root));

        let _ = std::fs::remove_dir_all(&root);
    }

    /// A corrupt zip is refused before anything in the install is touched.
    #[test]
    fn do_swap_refuses_a_corrupt_zip_and_leaves_the_install_alone() {
        let root = unique_temp_dir("swap_corrupt");
        std::fs::create_dir_all(root.join("app")).unwrap();
        std::fs::write(root.join("app").join("scanmaster-app.exe"), b"ORIGINAL app binary, must survive").unwrap();
        let bad_zip = root.join("corrupt.zip");
        std::fs::write(&bad_zip, b"this is not a real zip file at all").unwrap();

        let result = do_swap_requiring(&manifest_for(&root, bad_zip), REQUIRED, &mut |_| {}, &mut |_| {});
        assert!(result.is_err(), "a corrupt zip must be reported as a real failure");
        assert_eq!(std::fs::read(root.join("app").join("scanmaster-app.exe")).unwrap(), b"ORIGINAL app binary, must survive");
        assert!(leftovers(&root).is_empty(), "{:?}", leftovers(&root));
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Real bug this guards against: a zip without the program in it extracted fine, the old
    /// app was deleted, and only the restart showed there was nothing to run.
    #[test]
    fn do_swap_refuses_an_update_that_lacks_the_program() {
        let root = unique_temp_dir("swap_missing_exe");
        std::fs::create_dir_all(root.join("app")).unwrap();
        std::fs::write(root.join("app").join("scanmaster-app.exe"), b"ORIGINAL").unwrap();
        let zip_path = root.join("update.zip");
        build_zip(&zip_path, &[("help/index.html", b"only help")]);

        let error = do_swap_requiring(&manifest_for(&root, zip_path), REQUIRED, &mut |_| {}, &mut |_| {}).unwrap_err();
        assert!(error.contains("app/scanmaster-app.exe"), "{error}");
        assert_eq!(std::fs::read(root.join("app").join("scanmaster-app.exe")).unwrap(), b"ORIGINAL");
        assert!(leftovers(&root).is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn do_swap_refuses_an_entry_with_an_unsafe_path() {
        let root = unique_temp_dir("swap_unsafe");
        std::fs::create_dir_all(root.join("app")).unwrap();
        std::fs::write(root.join("app").join("scanmaster-app.exe"), b"ORIGINAL").unwrap();
        let zip_path = root.join("update.zip");
        build_zip(&zip_path, &[("app/scanmaster-app.exe", b"NEW"), ("../escaped.txt", b"outside")]);
        let error = do_swap_requiring(&manifest_for(&root, zip_path), REQUIRED, &mut |_| {}, &mut |_| {}).unwrap_err();
        assert!(error.contains("unsafe path"), "{error}");
        assert_eq!(std::fs::read(root.join("app").join("scanmaster-app.exe")).unwrap(), b"ORIGINAL");
        assert!(!root.parent().unwrap().join("escaped.txt").exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Real bug this guards against: only `app\` was put back when an update failed, so a failure
    /// after other files had been replaced left a mix of old and new versions.
    #[test]
    fn a_failure_part_way_through_puts_every_file_back() {
        let root = unique_temp_dir("swap_rollback_all");
        std::fs::create_dir_all(root.join("app")).unwrap();
        std::fs::write(root.join("app").join("scanmaster-app.exe"), b"OLD app").unwrap();
        std::fs::write(root.join("ScanMaster.exe"), b"OLD launcher").unwrap();
        std::fs::create_dir_all(root.join("help")).unwrap();
        std::fs::write(root.join("help").join("index.html"), b"OLD help").unwrap();
        // A FILE where the update needs a folder: installing `zzz/page.txt` fails, after the
        // app folder, the launcher and the help page have already been replaced.
        std::fs::write(root.join("zzz"), b"a file the user keeps").unwrap();

        let zip_path = root.join("update.zip");
        build_zip(
            &zip_path,
            &[
                ("app/scanmaster-app.exe", b"NEW app"),
                ("ScanMaster.exe", b"NEW launcher"),
                ("help/index.html", b"NEW help"),
                ("help/added.html", b"NEW added page"),
                ("zzz/page.txt", b"cannot be installed"),
            ],
        );
        let result = do_swap_requiring(&manifest_for(&root, zip_path), REQUIRED, &mut |_| {}, &mut |_| {});
        assert!(result.is_err());
        assert_eq!(std::fs::read(root.join("app").join("scanmaster-app.exe")).unwrap(), b"OLD app");
        assert_eq!(std::fs::read(root.join("ScanMaster.exe")).unwrap(), b"OLD launcher");
        assert_eq!(std::fs::read(root.join("help").join("index.html")).unwrap(), b"OLD help");
        assert!(!root.join("help").join("added.html").exists(), "a file the update added was left behind");
        assert_eq!(std::fs::read(root.join("zzz")).unwrap(), b"a file the user keeps");
        assert!(leftovers(&root).is_empty(), "{:?}", leftovers(&root));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_rollback_after_a_successful_swap_restores_the_old_version() {
        let root = unique_temp_dir("swap_late_rollback");
        std::fs::create_dir_all(root.join("app")).unwrap();
        std::fs::write(root.join("app").join("scanmaster-app.exe"), b"OLD app").unwrap();
        std::fs::write(root.join("ScanMaster.exe"), b"OLD launcher").unwrap();
        let zip_path = root.join("update.zip");
        build_zip(&zip_path, &[("app/scanmaster-app.exe", b"NEW app"), ("ScanMaster.exe", b"NEW launcher"), ("extra.txt", b"new")]);
        let journal = do_swap_requiring(&manifest_for(&root, zip_path), REQUIRED, &mut |_| {}, &mut |_| {}).unwrap();
        assert_eq!(std::fs::read(root.join("app").join("scanmaster-app.exe")).unwrap(), b"NEW app");
        assert!(journal.rollback(&mut |_| {}));
        assert_eq!(std::fs::read(root.join("app").join("scanmaster-app.exe")).unwrap(), b"OLD app");
        assert_eq!(std::fs::read(root.join("ScanMaster.exe")).unwrap(), b"OLD launcher");
        assert!(!root.join("extra.txt").exists());
        assert!(leftovers(&root).is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_manifest_is_checked_before_it_is_used() {
        let root = unique_temp_dir("manifest_checks");
        std::fs::create_dir_all(root.join("app")).unwrap();
        let zip_path = root.join("update.zip");
        build_zip(&zip_path, &[("app/scanmaster-app.exe", b"NEW")]);
        let good = manifest_for(&root, zip_path.clone());
        assert!(swap::validate_manifest(&good).is_ok());

        // The program to restart must be inside the install.
        let outside = Manifest { restart_exe: PathBuf::from(r"C:\Windows\System32\cmd.exe"), ..good.clone() };
        assert!(swap::validate_manifest(&outside).is_err());
        // The file must still be the one that was checked.
        let right = scanmaster_core::update_trust::sha256_of_file(&zip_path).unwrap();
        assert!(swap::validate_manifest(&Manifest { sha256: Some(right.clone()), ..good.clone() }).is_ok());
        assert!(swap::validate_manifest(&Manifest { sha256: Some("0".repeat(64)), ..good.clone() }).is_err());
        std::fs::write(&zip_path, b"swapped after the check").unwrap();
        assert!(swap::validate_manifest(&Manifest { sha256: Some(right), ..good.clone() }).is_err());
        // A missing install folder or file.
        assert!(swap::validate_manifest(&Manifest { target_root: root.join("nope"), ..good.clone() }).is_err());
        assert!(swap::validate_manifest(&Manifest { source_zip: root.join("nope.zip"), ..good }).is_err());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn watch_startup_tells_a_program_that_failed_from_one_that_runs() {
        let mut failed = std::process::Command::new("cmd.exe").args(["/C", "exit", "3"]).spawn().unwrap();
        assert!(matches!(watch_startup(&mut failed, std::time::Duration::from_secs(10)), Startup::Failed(Some(3))));
        let mut fine = std::process::Command::new("cmd.exe").args(["/C", "exit", "0"]).spawn().unwrap();
        assert!(matches!(watch_startup(&mut fine, std::time::Duration::from_secs(10)), Startup::EndedNormally));
        let mut running = std::process::Command::new("ping.exe").args(["-n", "6", "127.0.0.1"]).stdout(std::process::Stdio::null()).spawn().unwrap();
        assert!(matches!(watch_startup(&mut running, std::time::Duration::from_millis(500)), Startup::Running));
        let _ = running.kill();
        let _ = running.wait();
    }

    #[test]
    fn wait_for_process_exit_returns_promptly_once_a_real_child_process_exits() {
        let mut child = std::process::Command::new("cmd.exe").args(["/C", "exit", "0"]).spawn().expect("real cmd.exe spawn should succeed");
        let pid = child.id();
        child.wait().unwrap(); // ensure it has genuinely exited before we wait on it

        let start = std::time::Instant::now();
        wait_for_process_exit(pid, std::time::Duration::from_secs(10));
        // Should return almost immediately (already-exited process), not
        // block for anywhere near the 10s timeout.
        assert!(start.elapsed() < std::time::Duration::from_secs(2), "waiting on an already-exited real process should return promptly");
    }

    /// A program still running from the ScanMaster folder is found (and so
    /// waited for), and one running elsewhere isn't.
    #[test]
    fn processes_under_finds_a_program_running_from_the_folder() {
        let dir = unique_temp_dir("procs_under");
        let exe = dir.join("PING.EXE");
        std::fs::copy(r"C:\Windows\System32\PING.EXE", &exe).unwrap();
        let mut child = std::process::Command::new(&exe).args(["-n", "4", "127.0.0.1"]).stdout(std::process::Stdio::null()).spawn().unwrap();
        let found = processes_under(&dir);
        assert!(found.iter().any(|(pid, _)| *pid == child.id()), "{found:?}");
        assert!(processes_under(&dir.join("elsewhere")).is_empty());
        let _ = child.kill();
        let _ = child.wait();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn wait_for_process_exit_does_not_panic_on_a_nonexistent_pid() {
        // Matches the C# original's `catch (ArgumentException)` - an
        // already-gone/never-existed PID must not crash the updater.
        wait_for_process_exit(999_999_999, std::time::Duration::from_millis(500));
    }

    #[test]
    fn ensure_free_space_skips_cleanly_when_the_zip_is_unreadable() {
        let root = unique_temp_dir("freespace_unreadable");
        let bad_zip = root.join("not-a-zip.zip");
        std::fs::write(&bad_zip, b"garbage").unwrap();
        // Matches the C# original: an unreadable zip is not fatal here -
        // extraction itself will surface a real, better error later.
        assert!(ensure_free_space(&bad_zip, &root).is_ok());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn ensure_free_space_passes_for_a_real_tiny_zip_on_a_real_drive() {
        let root = unique_temp_dir("freespace_ok");
        let zip_path = root.join("tiny.zip");
        build_zip(&zip_path, &[("app/scanmaster-app.exe", b"tiny")]);
        assert!(ensure_free_space(&zip_path, &root).is_ok(), "a tiny real zip should never fail a real free-space check");
        let _ = std::fs::remove_dir_all(&root);
    }
}
