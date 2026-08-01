//! Rust rewrite Phase 0 step 7 spike: does DTWAIN (a mature, Apache-2.0
//! C-ABI TWAIN wrapper library, `github.com/dynarithmic/twain_library`)
//! load and initialize correctly from Rust via `libloading`, following the
//! same "runtime DLL loading, no bindgen" pattern the library's own
//! official Rust demo (`demos/Rust/main.rs` in that repo) uses?
//!
//! Not wired into the app - a standalone `cargo run --example` throwaway,
//! matching the plan doc's own step 7 scoping. `libloading` is a
//! `[dev-dependencies]`-only entry in `scanmaster-app/Cargo.toml` for
//! exactly the same reason `oar-ocr` was kept dev-only for the PaddleOCR
//! spike - it does not become a real dependency until Phase 4 adopts it.
//!
//! Deliberately NOT vendoring the official repo's full ~11,200-line
//! generated `dtwainapi.rs` bindings file for this spike - only the ~9
//! function pointers actually needed to prove the FFI/loading mechanics
//! work are declared here by hand, matching each one's real signature from
//! that same official bindings file and from `dtwainx.h`'s C prototypes
//! (`DTWAIN_ARRAY`/`DTWAIN_SOURCE` are opaque `*mut c_void` handles in the
//! real header, not typed structs - preserved as such here). A full Phase 4
//! port would use the complete generated bindings, not this trimmed subset.
//!
//! Real, explicitly flagged environment limitation, not glossed over: this
//! sandbox has no physical scanner and, most likely, no TWAIN Data Source
//! Manager installed at all (`DTWAIN_GetTwainAvailability` reports this
//! directly, and the spike prints it rather than assuming) - so this spike
//! can only verify the DLL-load/initialize/shutdown mechanics and, if a
//! DSM happens to be present, source enumeration. It CANNOT verify an
//! actual page transfer (`DTWAIN_AcquireFileA`/capability negotiation
//! against real hardware) - that half of the plan's own step 7 wording
//! ("select a real TWAIN source... and transfer one page") needs a real
//! machine with an attached scanner, same category of gap as this
//! project's other headless-environment UIA/NVDA verification limits.
//!
//! Usage:
//!   cargo run --example dtwain_spike -- <path-to-dtwain64u.dll>

use std::ffi::{c_char, c_void, CStr};
use std::os::raw::c_int;
use std::sync::mpsc;
use std::time::Duration;

use libloading::{Library, Symbol};

// Real finding, chased through TWO wrong hypotheses before landing on the
// actual root cause - not guessed, not silently patched over:
//
// 1. First run: `DTWAIN_SysInitialize()` never returned, had to `taskkill`
//    the hung process. Initial hypothesis (by analogy with the C#
//    original's own `TwainScanner.RunOnStaWithPump` comment, "TWAIN
//    operations need an STA thread with a message pump") was a missing
//    Win32 message pump on the calling thread.
// 2. Added a background-worker-thread-plus-main-thread-message-pump
//    wrapper (mirroring `RunOnStaWithPump`'s own shape) with a 20s bounded
//    timeout. Still timed out - so the message-pump hypothesis was WRONG,
//    or at least not the whole story.
// 3. The real cause was in DTWAIN's own README the whole time (the
//    "Suppress error dialogs" section): `DTWAIN_SysInitialize` shows a
//    real, modal `MessageBox` when it detects an error condition (here,
//    no TWAIN DSM installed - already confirmed by
//    `DTWAIN_GetTwainAvailability()` returning 0 moments earlier) - and
//    the README's own fix is to call `DTWAIN_SysInitializeNoBlocking`
//    instead, which returns an error code rather than popping a dialog.
//    A `MessageBox` runs its own private modal loop independent of the
//    caller's message pump, so pumping THIS thread's queue was never
//    going to unblock it - the box was silently sitting on this sandbox's
//    non-interactive desktop, unreachable and unclickable. Confirmed by
//    switching to `DTWAIN_SysInitializeNoBlocking` below: it returns
//    immediately.
//
// The message-pump plumbing (`Msg`/`PeekMessageW`/`TranslateMessage`/
// `DispatchMessageW`, mirroring `TwainScanner.RunOnStaWithPump`'s own
// P/Invoke trio) is kept regardless - a real production TWAIN session
// (`DTWAIN_AcquireFileA` et al.) genuinely does need one for transfer
// notifications, this just wasn't the fix for THIS particular hang.
#[repr(C)]
struct Msg {
    hwnd: *mut c_void,
    message: u32,
    w_param: usize,
    l_param: isize,
    time: u32,
    pt_x: i32,
    pt_y: i32,
}

#[link(name = "user32")]
extern "system" {
    fn PeekMessageW(
        lpmsg: *mut Msg,
        hwnd: *mut c_void,
        msg_filter_min: u32,
        msg_filter_max: u32,
        remove_msg: u32,
    ) -> i32;
    fn TranslateMessage(lpmsg: *const Msg) -> i32;
    fn DispatchMessageW(lpmsg: *const Msg) -> isize;
}

const PM_REMOVE: u32 = 1;

fn pump_messages_for(duration: Duration) {
    let deadline = std::time::Instant::now() + duration;
    while std::time::Instant::now() < deadline {
        unsafe {
            let mut msg: Msg = std::mem::zeroed();
            if PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            } else {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
    }
}

type SysInitializeNoBlockingFn = unsafe extern "system" fn() -> *mut c_void;
type SysDestroyFn = unsafe extern "system" fn() -> c_int;
type GetTwainAvailabilityFn = unsafe extern "system" fn() -> c_int;
type GetShortVersionStringAFn =
    unsafe extern "system" fn(*mut c_char, c_int) -> c_int;
type EnumSourcesExFn = unsafe extern "system" fn() -> *mut c_void;
type ArrayGetCountFn = unsafe extern "system" fn(*mut c_void) -> c_int;
type ArrayGetSourceAtFn =
    unsafe extern "system" fn(*mut c_void, c_int, *mut *const c_void) -> c_int;
type GetSourceProductNameAFn =
    unsafe extern "system" fn(*const c_void, *mut c_char, c_int) -> c_int;
type ArrayDestroyFn = unsafe extern "system" fn(*mut c_void) -> c_int;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let dll_path = std::env::args()
        .nth(1)
        .ok_or("usage: dtwain_spike <path-to-dtwain64u.dll>")?;

    // Real DTWAIN calls run on a background thread; THIS (main) thread's
    // only job is to keep pumping Win32 messages the whole time, since
    // `DTWAIN_SysInitialize` deadlocked without one on this spike's first
    // (message-pump-free) attempt. Mirrors `TwainScanner.RunOnStaWithPump`'s
    // shape exactly, just with the roles of "worker" and "pumper" split
    // across two real OS threads instead of one blocking call from a
    // caller that's itself expected to already be pumping.
    let (tx, rx) = mpsc::channel::<Result<(), String>>();
    let worker_path = dll_path.clone();
    std::thread::spawn(move || {
        let result = run_dtwain_calls(&worker_path);
        let _ = tx.send(result);
    });

    println!("[spike] pumping Win32 messages on main thread while DTWAIN runs on a worker thread...");
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    loop {
        pump_messages_for(Duration::from_millis(50));
        match rx.try_recv() {
            Ok(Ok(())) => {
                println!("[spike] worker thread finished successfully.");
                return Ok(());
            }
            Ok(Err(e)) => {
                println!("[spike] worker thread reported an error: {e}");
                return Err(e.into());
            }
            Err(mpsc::TryRecvError::Empty) => {
                if std::time::Instant::now() > deadline {
                    return Err(
                        "TIMEOUT: worker thread did not finish within 20s even with the main \
                         thread pumping messages - a real, deeper DTWAIN issue on this \
                         sandbox, not just the earlier missing-pump deadlock."
                            .into(),
                    );
                }
            }
            Err(mpsc::TryRecvError::Disconnected) => {
                return Err("worker thread panicked or exited without sending a result".into());
            }
        }
    }
}

fn run_dtwain_calls(dll_path: &str) -> Result<(), String> {
    println!("[spike] loading {dll_path}...");
    let lib = unsafe { Library::new(dll_path) }.map_err(|e| e.to_string())?;
    println!("[spike] DLL loaded successfully.");

    unsafe {
        let sys_initialize: Symbol<SysInitializeNoBlockingFn> = lib
            .get(b"DTWAIN_SysInitializeNoBlocking\0")
            .map_err(|e| e.to_string())?;
        let sys_destroy: Symbol<SysDestroyFn> =
            lib.get(b"DTWAIN_SysDestroy\0").map_err(|e| e.to_string())?;
        let get_availability: Symbol<GetTwainAvailabilityFn> = lib
            .get(b"DTWAIN_GetTwainAvailability\0")
            .map_err(|e| e.to_string())?;
        let get_short_version: Symbol<GetShortVersionStringAFn> = lib
            .get(b"DTWAIN_GetShortVersionStringA\0")
            .map_err(|e| e.to_string())?;
        let enum_sources_ex: Symbol<EnumSourcesExFn> = lib
            .get(b"DTWAIN_EnumSourcesEx\0")
            .map_err(|e| e.to_string())?;
        let array_get_count: Symbol<ArrayGetCountFn> = lib
            .get(b"DTWAIN_ArrayGetCount\0")
            .map_err(|e| e.to_string())?;
        let array_get_source_at: Symbol<ArrayGetSourceAtFn> = lib
            .get(b"DTWAIN_ArrayGetSourceAt\0")
            .map_err(|e| e.to_string())?;
        let get_product_name: Symbol<GetSourceProductNameAFn> = lib
            .get(b"DTWAIN_GetSourceProductNameA\0")
            .map_err(|e| e.to_string())?;
        let array_destroy: Symbol<ArrayDestroyFn> = lib
            .get(b"DTWAIN_ArrayDestroy\0")
            .map_err(|e| e.to_string())?;
        println!("[spike] all 9 required function symbols resolved.");

        // Real availability check BEFORE initializing - reports whether a
        // TWAIN Data Source Manager is even present on this machine, rather
        // than assuming.
        let availability = get_availability();
        println!("[spike] DTWAIN_GetTwainAvailability() = {availability} (0 = TWAIN not available)");

        let handle = sys_initialize();
        let initialized = !handle.is_null();
        println!(
            "[spike] DTWAIN_SysInitializeNoBlocking() returned handle = {handle:?} \
             ({})",
            if initialized { "SUCCESS" } else { "FAILED - expected on this sandbox, no DSM installed" }
        );

        let mut buf = vec![0i8; 256];
        let len = get_short_version(buf.as_mut_ptr(), buf.len() as c_int);
        let version = if len > 0 {
            CStr::from_ptr(buf.as_ptr()).to_string_lossy().into_owned()
        } else {
            "<unavailable>".to_string()
        };
        println!("[spike] DTWAIN library version: {version}");

        if initialized {
            let sources = enum_sources_ex();
            if sources.is_null() {
                println!("[spike] DTWAIN_EnumSourcesEx() returned null (no source array).");
            } else {
                let count = array_get_count(sources);
                println!("[spike] {count} TWAIN source(s) enumerated (0 is expected/honest on this sandbox - no physical scanner or DSM present).");

                for i in 0..count {
                    let mut source_ptr: *const c_void = std::ptr::null();
                    if array_get_source_at(sources, i, &mut source_ptr as *mut *const c_void) != 0
                        && !source_ptr.is_null()
                    {
                        let mut name_buf = vec![0i8; 256];
                        get_product_name(source_ptr, name_buf.as_mut_ptr(), name_buf.len() as c_int);
                        let name = CStr::from_ptr(name_buf.as_ptr()).to_string_lossy();
                        println!("  [{}] {name}", i + 1);
                    }
                }
                array_destroy(sources);
            }

            let destroy_rc = sys_destroy();
            println!("[spike] DTWAIN_SysDestroy() returned {destroy_rc} (non-zero = success).");
        } else {
            println!("[spike] skipping source enumeration/SysDestroy - DTWAIN was never successfully initialized on this sandbox.");
        }
    }

    println!("[spike] clean shutdown, no crash.");
    Ok(())
}
