//! Diagnostic hang watchdog.
//!
//! A screen reader freezing while ScanMaster is open usually means the UI
//! thread is blocked (Windows' own hang report for one such freeze read
//! "waiting on nvda.exe"). A blocked thread can't tell us where it is stuck, so
//! a background thread pings the main window; if it stops answering for a few
//! seconds it writes a minidump of this process (every thread's stack) to
//! `%LOCALAPPDATA%\ScanMaster\hang-dumps`. Open it with WinDbg/cdb (`~*k`) to
//! see exactly what the UI thread was waiting on.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, WPARAM};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, CREATE_ALWAYS, FILE_ATTRIBUTE_NORMAL, FILE_GENERIC_WRITE, FILE_SHARE_READ,
};
use windows::Win32::System::Diagnostics::Debug::{MiniDumpWriteDump, MINIDUMP_TYPE};
use windows::Win32::System::Threading::{GetCurrentProcess, GetCurrentProcessId};
use windows::Win32::UI::WindowsAndMessaging::{SendMessageTimeoutW, SMTO_BLOCK, WM_NULL};

/// The UI thread must fail to answer for this long before we call it hung.
const HANG_MS: u32 = 4000;
/// Never write more than this many dumps in one run (each is a few MB).
const MAX_DUMPS_PER_RUN: u32 = 5;
/// Keep at most this many dump files on disk.
const MAX_FILES_ON_DISK: usize = 10;

static DUMPS_WRITTEN: AtomicU32 = AtomicU32::new(0);

fn dump_dir() -> Option<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA")?;
    Some(PathBuf::from(base).join("ScanMaster").join("hang-dumps"))
}

fn prune(dir: &PathBuf) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut files: Vec<_> = rd
        .filter_map(|e| e.ok())
        .filter(|e| e.path().extension().is_some_and(|x| x == "dmp"))
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .collect();
    files.sort();
    while files.len() > MAX_FILES_ON_DISK {
        let (_, p) = files.remove(0);
        let _ = std::fs::remove_file(p);
    }
}

fn write_dump(reason: &str) {
    let Some(dir) = dump_dir() else { return };
    let _ = std::fs::create_dir_all(&dir);
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
    let path = dir.join(format!("hang-{stamp}.dmp"));
    let wide: Vec<u16> = path.to_string_lossy().encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        let Ok(file) = CreateFileW(
            PCWSTR(wide.as_ptr()),
            FILE_GENERIC_WRITE.0,
            FILE_SHARE_READ,
            None,
            CREATE_ALWAYS,
            FILE_ATTRIBUTE_NORMAL,
            None,
        ) else {
            return;
        };
        // ThreadInfo | UnloadedModules. Not the memory the stacks point to: that is where a
        // document's text and an API key would be, and what shows where the program is stuck
        // is the stacks.
        let kind = MINIDUMP_TYPE(0x1000 | 0x20);
        let ok = MiniDumpWriteDump(GetCurrentProcess(), GetCurrentProcessId(), file, kind, None, None, None).is_ok();
        let _ = CloseHandle(file);
        scanmaster_core::logging::log_error(
            "HangWatchdog",
            &format!("{reason}; dump {} -> {}", if ok { "written" } else { "FAILED" }, path.display()),
        );
    }
    prune(&dir);
}

/// Starts the watchdog thread for the main window `hwnd`.
pub fn start(hwnd: HWND) {
    let raw = hwnd.0 as isize;
    let _ = std::thread::Builder::new().name("hang-watchdog".into()).spawn(move || {
        let hwnd = HWND(raw as *mut core::ffi::c_void);
        let mut in_hang = false;
        loop {
            std::thread::sleep(Duration::from_secs(1));
            let mut result = 0usize;
            let answered = unsafe {
                SendMessageTimeoutW(hwnd, WM_NULL, WPARAM(0), LPARAM(0), SMTO_BLOCK, HANG_MS, Some(&mut result))
            }
            .0 != 0;
            if answered {
                in_hang = false;
            } else if !in_hang {
                in_hang = true;
                if DUMPS_WRITTEN.fetch_add(1, Ordering::Relaxed) < MAX_DUMPS_PER_RUN {
                    write_dump(&format!("UI thread did not respond for {} ms", HANG_MS));
                }
            }
        }
    });
}
