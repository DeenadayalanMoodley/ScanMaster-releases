//! Atomic file-swap updater for portable installs - direct port of
//! `ScanMaster.UpdateHelper/Program.cs`. Invoked with a single argument (a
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
        Ok(()) => {
            log("DoSwap returned OK.");
            if let Err(e) = restart_app(&manifest.restart_exe) {
                log(&format!("Restart FAILED: {e}"));
                message_box(&format!("ScanMaster was updated, but could not be restarted automatically:\n\n{e}\n\nOpen ScanMaster from your Start menu or the install folder."));
            }
        }
        Err(e) => {
            log(&format!("Update FAILED: {e}"));
            message_box(&format!("The ScanMaster update failed: {e}\n\nYour previous installation is intact. Diagnostic log: {}", log_path.display()));
            let _ = restart_app(&manifest.restart_exe);
            std::process::exit(1);
        }
    }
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

/// The real swap - direct port of `Program.DoSwap`. `log`/`report` are
/// injected so this whole function is directly testable without a real
/// `%TEMP%` log file or console output.
fn do_swap(m: &Manifest, log: &mut impl FnMut(&str), report: &mut impl FnMut(&str)) -> Result<(), String> {
    let root = &m.target_root;
    let app_dir = root.join("app");
    let app_old = root.join("app.old");
    log(&format!("DoSwap start. root={}", root.display()));

    report("Checking free disk space...");
    ensure_free_space(&m.source_zip, root)?;

    if app_old.is_dir() {
        report("Removing leftover app.old from a previous run...");
        log("Deleting stale app.old.");
        if let Err(e) = std::fs::remove_dir_all(&app_old) {
            log(&format!("Delete app.old failed (non-fatal): {e}"));
        }
    }

    if app_dir.is_dir() {
        report("Renaming current app folder aside...");
        log(&format!("Renaming {} -> {}", app_dir.display(), app_old.display()));
        rename_with_retry(&app_dir, &app_old, log)?;
    }

    let own_exe = std::env::current_exe().ok();
    let extract_result = extract_zip_preserving_user_data(&m.source_zip, root, own_exe.as_deref(), report);
    match extract_result {
        Ok(()) => {}
        Err(e) => {
            log(&format!("Extract FAILED: {e}"));
            report("Update failed; rolling back to previous version...");
            if app_dir.is_dir() {
                let _ = std::fs::remove_dir_all(&app_dir);
            }
            if app_old.is_dir() {
                if let Err(rex) = std::fs::rename(&app_old, &app_dir) {
                    log(&format!("Rollback failed (non-fatal): {rex}"));
                } else {
                    log("Rollback complete.");
                }
            }
            return Err(e);
        }
    }

    report("Cleaning up previous version...");
    if app_old.is_dir() {
        let _ = std::fs::remove_dir_all(&app_old);
    }
    Ok(())
}

/// Direct port of the `Directory.Move` retry loop: up to 6 attempts with
/// increasing backoff, since the caller's own shutdown can still be
/// releasing file handles for a moment after `WaitForParentExit` returns.
fn rename_with_retry(from: &Path, to: &Path, log: &mut impl FnMut(&str)) -> Result<(), String> {
    const MAX_ATTEMPTS: u32 = 6;
    for attempt in 1..=MAX_ATTEMPTS {
        match std::fs::rename(from, to) {
            Ok(()) => return Ok(()),
            Err(e) if attempt < MAX_ATTEMPTS => {
                log(&format!("rename attempt {attempt} failed, retrying: {e}"));
                std::thread::sleep(std::time::Duration::from_millis(attempt as u64 * 1000));
            }
            Err(e) => {
                log(&format!("rename FAILED after {attempt} attempts: {e}"));
                return Err(format!(
                    "Could not rename the current app folder aside.\n\nThis usually means ScanMaster is installed to a protected location (e.g. Program Files) and the updater is not running as administrator, OR another program is holding a file open in the app folder.\n\nOriginal error: {e}"
                ));
            }
        }
    }
    unreachable!()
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

/// Extracts `source_zip` into `target_root`, skipping any entry under
/// `update_swap::is_user_data_path` whose destination already exists, and
/// falling back to a `.new` sidecar (promoted by the launcher on next
/// start) when overwriting the helper's own currently-running exe fails -
/// direct port of the file loop inside `Program.DoSwap`.
fn extract_zip_preserving_user_data(source_zip: &Path, target_root: &Path, own_exe: Option<&Path>, report: &mut impl FnMut(&str)) -> Result<(), String> {
    let file = std::fs::File::open(source_zip).map_err(|e| format!("failed to open update zip: {e}"))?;
    let mut archive = zip::ZipArchive::new(file).map_err(|e| format!("failed to read update zip: {e}"))?;
    let total = archive.len();
    report(&format!("Extracting update ({total} files)..."));

    for i in 0..total {
        let mut entry = archive.by_index(i).map_err(|e| e.to_string())?;
        let Some(enclosed) = entry.enclosed_name() else { continue };
        let rel = enclosed.to_string_lossy().replace('\\', "/");

        if entry.is_dir() {
            let dir = target_root.join(&enclosed);
            std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            continue;
        }

        let dest = target_root.join(&enclosed);
        if update_swap::is_user_data_path(&rel) && dest.is_file() {
            continue;
        }

        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }

        let dest_is_own_exe = own_exe.is_some_and(|exe| paths_equal_case_insensitive(&dest, exe));
        let write_target = if dest_is_own_exe {
            // Can't overwrite the exe we're currently running from - write
            // a ".new" sidecar instead; the launcher promotes it on next
            // start (see scanmaster-launcher's promote_new_files).
            let mut os = dest.as_os_str().to_os_string();
            os.push(".new");
            PathBuf::from(os)
        } else {
            dest.clone()
        };

        // The launcher (ScanMaster.exe at the root) exits a moment after
        // the app, so its file can still be locked briefly.
        let mut attempt = 0;
        let mut out = loop {
            match std::fs::File::create(&write_target) {
                Ok(f) => break f,
                Err(e) if attempt < 10 => {
                    attempt += 1;
                    let _ = e;
                    std::thread::sleep(std::time::Duration::from_millis(500));
                }
                Err(e) => return Err(format!("failed to write {}: {e}", write_target.display())),
            }
        };
        std::io::copy(&mut entry, &mut out).map_err(|e| format!("failed to extract {}: {e}", write_target.display()))?;
    }
    Ok(())
}

fn paths_equal_case_insensitive(a: &Path, b: &Path) -> bool {
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => a.to_string_lossy().eq_ignore_ascii_case(&b.to_string_lossy()),
    }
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

fn restart_app(exe: &Path) -> Result<(), String> {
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
    cmd.spawn().map_err(|e| e.to_string())?;
    Ok(())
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

    /// Real, full end-to-end verification of `do_swap` against a real
    /// on-disk "old install" directory tree and a real zip file - not a
    /// mock. Confirms the three properties that actually matter for data
    /// safety: the app folder is genuinely replaced, real user data
    /// (a downloaded dictionary + a log file + the portable marker) is
    /// genuinely left untouched even though the update zip also contains
    /// entries at those same paths, and app.old is cleaned up on success.
    #[test]
    fn do_swap_replaces_the_app_folder_and_preserves_real_user_data() {
        let root = unique_temp_dir("swap_success");
        std::fs::create_dir_all(root.join("app")).unwrap();
        std::fs::write(root.join("app").join("scanmaster-app.exe"), b"OLD app binary bytes").unwrap();
        std::fs::create_dir_all(root.join("tools").join("dictionaries").join("en-US")).unwrap();
        std::fs::write(root.join("tools").join("dictionaries").join("en-US").join("en_US.dic"), b"user's real downloaded dictionary").unwrap();
        std::fs::write(root.join("scanmaster.log"), b"user's real prior session log").unwrap();
        std::fs::write(root.join("portable.marker"), b"").unwrap();

        let zip_path = root.join("update.zip");
        build_zip(
            &zip_path,
            &[
                ("app/scanmaster-app.exe", b"NEW app binary bytes"),
                ("help/index.html", b"<html>new help content</html>"),
                // Update zip ALSO contains these user-data-shaped paths -
                // must be skipped since real local copies already exist.
                ("tools/dictionaries/en-US/en_US.dic", b"a DIFFERENT dictionary from the update"),
                ("scanmaster.log", b"a log file from the update, must not overwrite the user's real one"),
            ],
        );

        let manifest = Manifest { source_zip: zip_path, target_root: root.clone(), restart_exe: root.join("app").join("scanmaster-app.exe"), pid: std::process::id(), version: "2.99.0".to_string(), installer: None, installer_args: Vec::new() };

        let mut log_lines = Vec::new();
        let mut report_lines = Vec::new();
        do_swap(&manifest, &mut |l| log_lines.push(l.to_string()), &mut |r| report_lines.push(r.to_string())).expect("real do_swap should succeed");

        assert_eq!(std::fs::read(root.join("app").join("scanmaster-app.exe")).unwrap(), b"NEW app binary bytes");
        assert!(root.join("help").join("index.html").is_file());
        assert_eq!(std::fs::read(root.join("tools").join("dictionaries").join("en-US").join("en_US.dic")).unwrap(), b"user's real downloaded dictionary", "a real user dictionary must survive an update untouched");
        assert_eq!(std::fs::read(root.join("scanmaster.log")).unwrap(), b"user's real prior session log", "a real user log file must survive an update untouched");
        assert!(!root.join("app.old").exists(), "app.old should be cleaned up after a successful swap");

        let _ = std::fs::remove_dir_all(&root);
    }

    /// Real verification of the rollback path: a genuinely corrupt zip
    /// causes extraction to fail, and `do_swap` must restore the original
    /// `app/` folder from the rename-aside rather than leaving the
    /// install in a half-swapped, broken state.
    #[test]
    fn do_swap_rolls_back_a_real_app_folder_when_extraction_genuinely_fails() {
        let root = unique_temp_dir("swap_rollback");
        std::fs::create_dir_all(root.join("app")).unwrap();
        std::fs::write(root.join("app").join("scanmaster-app.exe"), b"ORIGINAL app binary, must survive").unwrap();

        let bad_zip = root.join("corrupt.zip");
        std::fs::write(&bad_zip, b"this is not a real zip file at all").unwrap();

        let manifest = Manifest { source_zip: bad_zip, target_root: root.clone(), restart_exe: root.join("app").join("scanmaster-app.exe"), pid: std::process::id(), version: "2.99.0".to_string(), installer: None, installer_args: Vec::new() };

        let result = do_swap(&manifest, &mut |_| {}, &mut |_| {});
        assert!(result.is_err(), "a corrupt zip must be reported as a real failure");
        assert!(root.join("app").join("scanmaster-app.exe").is_file(), "the original app.exe must be restored after a failed update");
        assert_eq!(std::fs::read(root.join("app").join("scanmaster-app.exe")).unwrap(), b"ORIGINAL app binary, must survive");
        assert!(!root.join("app.old").exists(), "app.old must not be left behind after a successful rollback");

        let _ = std::fs::remove_dir_all(&root);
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
