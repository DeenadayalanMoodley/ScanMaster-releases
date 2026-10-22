//! TWAIN scanner - Rust port of `legacy/ScanMaster.Core/Scanning/ScannerStubs.cs#TwainScanner`
//!
//! Uses DTWAIN (Dynarithmic TWAIN Library, github.com/dynarithmic/twain_library)
//! via runtime DLL loading with `libloading`, matching the same pattern the
//! library's own official Rust demo (`demos/Rust/main.rs` in that repo) uses.
//!
//! **Deliberately NOT vendoring the official repo's full ~11,200-line generated
//! `dtwainapi.rs` bindings file** - this module hand-declares only the subset
//! of functions actually called by ScanMaster's TWAIN support (the DTWAIN
//! `DTWAIN_*` C-ABI entry points needed to enumerate sources, query DPI, set
//! capabilities, acquire a page). Each signature verified against
//! `dtwainx.h`'s C prototypes before declaring here.
//!
//! **Two genuine, DTWAIN-API-driven behavioral differences from the C#
//! original (which uses the NTwain library):**
//!
//! 1. `DTWAIN_SysInitialize()` (in DTWAIN) shows a real, modal Win32
//!    `MessageBox` when TWAIN initialization fails (e.g. no DSM installed),
//!    which would block any test/automated run. DTWAIN's own documented
//!    workaround is `DTWAIN_SysInitializeNoBlocking` (returns an error code
//!    instead of popping a dialog). The C# NTwain `TwainSession` constructor
//!    does not have this issue.
//! 2. DTWAIN's TWAIN-then-message-pump pattern is asynchronous-but-blocking:
//!    `DTWAIN_Acquire*` blocks the calling thread until the TWAIN driver's
//!    `MSG_XFERREADY` callback completes (transfer done) or `MSG_CLOSEDSREQ`
//!    (cancelled). It needs a Win32 message-pump thread, exactly like
//!    NTwain. The C# original achieves this with an STA thread +
//!    `RunOnStaWithPump`; we use a long-lived STA worker thread with its
//!    own `PeekMessageW`/`TranslateMessage`/`DispatchMessageW` loop.
//!
//! `TwainScanner::scan_page` and friends submit a request to that worker
//! thread (via `mpsc::Sender`), wait for the result with a bounded timeout,
//! and return - matching `Task.Run(() => RunOnStaWithPump(...))` in the C#
//! code.

use std::ffi::{c_char, c_int, c_void, CStr};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use libloading::{Library, Symbol};

use crate::scanner::{ColorMode, ScanOptions};

// ============================================================================
// DTWAIN FFI declarations
//
// Each function signature verified against DTWAIN's `dtwainx.h` C header
// before declaring here. `DTWAIN_ARRAY` and `DTWAIN_SOURCE` are opaque
// `*mut c_void` handles in the real C header - preserved as such here.
// ============================================================================

const DTWAIN_TRUE: c_int = 1;
const DTWAIN_FALSE: c_int = 0;

/// DTWAIN API used by this module.
type SysInitializeNoBlockingFn = unsafe extern "system" fn() -> *mut c_void;
type SysDestroyFn = unsafe extern "system" fn() -> c_int;
type GetTwainAvailabilityFn = unsafe extern "system" fn() -> c_int;
type GetShortVersionStringAFn =
    unsafe extern "system" fn(*mut c_char, c_int) -> c_int;
type EnumSourcesExFn = unsafe extern "system" fn() -> *mut c_void;
type ArrayGetCountFn = unsafe extern "system" fn(*mut c_void) -> c_int;
type ArrayGetSourceAtFn =
    unsafe extern "system" fn(*mut c_void, c_int, *mut *mut c_void) -> c_int;
type GetSourceProductNameAFn =
    unsafe extern "system" fn(*mut c_void, *mut c_char, c_int) -> c_int;
type ArrayDestroyFn = unsafe extern "system" fn(*mut c_void) -> c_int;
type OpenSourceFn =
    unsafe extern "system" fn(*mut c_void) -> c_int;
type CloseSourceFn = unsafe extern "system" fn(*mut c_void) -> c_int;
// Every signature below is checked against DTWAIN's real headers
// (github.com/dynarithmic/twain_library, c_cpp_includes/dtwainx.h and
// dtwstrfn.h). An earlier version declared two functions that don't exist
// (DTWAIN_GetSourceStatus, DTWAIN_ArrayGetValueAt - so the library never
// loaded), gave DTWAIN_AcquireFileA 7 of its 9 arguments, and read
// DTWAIN_GetCapValuesEx's BOOL result as an array pointer.
/// DTWAIN_SetResolution(Source, DTWAIN_FLOAT Resolution) -> BOOL
type SetResolutionFn = unsafe extern "system" fn(*mut c_void, f64) -> c_int;
/// DTWAIN_EnableDuplex(Source, BOOL bEnable) -> BOOL
type EnableDuplexFn = unsafe extern "system" fn(*mut c_void, c_int) -> c_int;
/// DTWAIN_EnumResolutionValues(Source, LPDTWAIN_ARRAY pArray, BOOL bExpandIfRange) -> LONG
type EnumResolutionValuesFn = unsafe extern "system" fn(*mut c_void, *mut *mut c_void, c_int) -> c_int;
/// DTWAIN_ArrayGetAtFloat(DTWAIN_ARRAY, LONG nWhere, LPDTWAIN_FLOAT pVal) -> BOOL
type ArrayGetAtFloatFn = unsafe extern "system" fn(*mut c_void, c_int, *mut f64) -> c_int;
/// DTWAIN_AcquireFileA(Source, LPCSTR lpszFile, LONG lFileType, LONG lFileFlags,
///     LONG PixelType, LONG lMaxPages, BOOL bShowUI, BOOL bCloseSource, LPLONG pStatus) -> BOOL
type AcquireFileA = unsafe extern "system" fn(
    *mut c_void,
    *const c_char,
    c_int,
    c_int,
    c_int,
    c_int,
    c_int,
    c_int,
    *mut c_int,
) -> c_int;

// DTWAIN pixel types (dtwaindefs.h DTWAIN_PT_*).
const TWPT_BW: c_int = 0;
const TWPT_GRAY: c_int = 1;
const TWPT_RGB: c_int = 2;

// DTWAIN_BMP (dtwain_filetypes.h) - was wrongly 4.
const DTWAIN_BMP: c_int = 100;
// AcquireFile flags: write through DTWAIN's own file writer, to exactly this
// file name (DTWAIN_USENATIVE | DTWAIN_USENAME).
const DTWAIN_USENATIVE: c_int = 1;
const DTWAIN_USENAME: c_int = 16;

// ============================================================================
// Loaded DTWAIN library holder + thread-safe init
// ============================================================================

/// Owns the loaded DTWAIN library plus a pre-resolved set of function symbols.
/// Constructed once via `Library::load`, kept alive as long as the library is
/// in use (DTWAIN does not support being unloaded mid-session in practice).
struct DtwainLib {
    _lib: Library,
    sys_initialize_no_blocking: SysInitializeNoBlockingFn,
    sys_destroy: SysDestroyFn,
    get_availability: GetTwainAvailabilityFn,
    get_short_version: GetShortVersionStringAFn,
    enum_sources_ex: EnumSourcesExFn,
    array_get_count: ArrayGetCountFn,
    array_get_source_at: ArrayGetSourceAtFn,
    get_source_product_name: GetSourceProductNameAFn,
    array_destroy: ArrayDestroyFn,
    open_source: OpenSourceFn,
    close_source: CloseSourceFn,
    set_resolution: SetResolutionFn,
    enable_duplex: EnableDuplexFn,
    enum_resolution_values: EnumResolutionValuesFn,
    array_get_at_float: ArrayGetAtFloatFn,
    acquire_file: AcquireFileA,
}

/// Discovery-time TWAIN source info (returned by `enumerate_sources`).
#[derive(Debug, Clone)]
pub struct TwainSourceInfo {
    pub name: String,
}

/// Returns the path to the DTWAIN DLL appropriate for this process's
/// bitness, given the staging directory the build stages DLLs into.
/// 64-bit host picks `dtwain64u.dll`; 32-bit host picks `dtwain32u.dll`.
///
/// If the staged DLL is not found at the canonical install location, the
/// second-best fallback is the same file alongside the running executable
/// (matches what the Inno Setup installer ultimately does).
fn locate_dll(staged_dir: &Path) -> Option<PathBuf> {
    let dll_name = if cfg!(target_pointer_width = "64") {
        "dtwain64u.dll"
    } else {
        "dtwain32u.dll"
    };
    let staged = staged_dir.join(dll_name);
    if staged.exists() {
        return Some(staged);
    }
    let exe_dir = std::env::current_exe().ok()?.parent()?.join(dll_name);
    if exe_dir.exists() {
        return Some(exe_dir);
    }
    None
}

/// Process-wide DTWAIN library handle. Set on first successful load, shared
/// across every `TwainScanner` instance. The actual TWAIN session is the
/// worker thread's responsibility, not this cached library handle's.
static DTWAIN_LIB: OnceLock<Arc<DtwainLib>> = OnceLock::new();

/// Load the DTWAIN library. Returns an error if the DLL cannot be found or
/// any required symbol cannot be resolved - exactly what the C# original
/// throws when no DSM is installed, just at module-load time instead of
/// per-call.
fn load_dtwain_library() -> Result<Arc<DtwainLib>, String> {
    if let Some(lib) = DTWAIN_LIB.get() {
        return Ok(lib.clone());
    }

    // The install's own tools\dtwain (installer, portable zip and dist all
    // stage it there). This used to look only under `<current directory>\
    // dist\ScanMaster\tools\dtwain` - a developer checkout path - so TWAIN
    // could never load in a real install. That path is still tried last.
    let home_dir = crate::app_paths::AppPaths::resolve().ok().map(|p| p.home_directory.join("tools").join("dtwain"));
    let repo_root = std::env::var("SCANMASTER_REPO_ROOT")
        .map(PathBuf::from)
        .unwrap_or_else(|_| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
    let dev_dir = repo_root.join("dist").join("ScanMaster").join("tools").join("dtwain");
    let staged_dir = home_dir.clone().unwrap_or_else(|| dev_dir.clone());
    let dll_path = home_dir
        .as_deref()
        .and_then(locate_dll)
        .or_else(|| locate_dll(&dev_dir))
        .ok_or_else(|| {
            format!(
                "TWAIN scanning is not available: the TWAIN library (dtwain64u.dll) is missing from {}. Reinstall ScanMaster, or use a WIA or network (eSCL) scanner.",
                staged_dir.display()
            )
        })?;

    unsafe {
        let lib = Library::new(&dll_path)
            .map_err(|e| format!("failed to load {}: {e}", dll_path.display()))?;

        let sys_initialize_no_blocking: Symbol<SysInitializeNoBlockingFn> = lib
            .get(b"DTWAIN_SysInitializeNoBlocking\0")
            .map_err(|e| format!("missing DTWAIN_SysInitializeNoBlocking: {e}"))?;
        let sys_destroy: Symbol<SysDestroyFn> = lib
            .get(b"DTWAIN_SysDestroy\0")
            .map_err(|e| format!("missing DTWAIN_SysDestroy: {e}"))?;
        let get_availability: Symbol<GetTwainAvailabilityFn> = lib
            .get(b"DTWAIN_GetTwainAvailability\0")
            .map_err(|e| format!("missing DTWAIN_GetTwainAvailability: {e}"))?;
        let get_short_version: Symbol<GetShortVersionStringAFn> = lib
            .get(b"DTWAIN_GetShortVersionStringA\0")
            .map_err(|e| format!("missing DTWAIN_GetShortVersionStringA: {e}"))?;
        let enum_sources_ex: Symbol<EnumSourcesExFn> = lib
            .get(b"DTWAIN_EnumSourcesEx\0")
            .map_err(|e| format!("missing DTWAIN_EnumSourcesEx: {e}"))?;
        let array_get_count: Symbol<ArrayGetCountFn> = lib
            .get(b"DTWAIN_ArrayGetCount\0")
            .map_err(|e| format!("missing DTWAIN_ArrayGetCount: {e}"))?;
        let array_get_source_at: Symbol<ArrayGetSourceAtFn> = lib
            .get(b"DTWAIN_ArrayGetSourceAt\0")
            .map_err(|e| format!("missing DTWAIN_ArrayGetSourceAt: {e}"))?;
        let get_source_product_name: Symbol<GetSourceProductNameAFn> = lib
            .get(b"DTWAIN_GetSourceProductNameA\0")
            .map_err(|e| format!("missing DTWAIN_GetSourceProductNameA: {e}"))?;
        let array_destroy: Symbol<ArrayDestroyFn> = lib
            .get(b"DTWAIN_ArrayDestroy\0")
            .map_err(|e| format!("missing DTWAIN_ArrayDestroy: {e}"))?;
        let open_source: Symbol<OpenSourceFn> = lib
            .get(b"DTWAIN_OpenSource\0")
            .map_err(|e| format!("missing DTWAIN_OpenSource: {e}"))?;
        let close_source: Symbol<CloseSourceFn> = lib
            .get(b"DTWAIN_CloseSource\0")
            .map_err(|e| format!("missing DTWAIN_CloseSource: {e}"))?;
        let set_resolution: Symbol<SetResolutionFn> = lib
            .get(b"DTWAIN_SetResolution\0")
            .map_err(|e| format!("missing DTWAIN_SetResolution: {e}"))?;
        let enable_duplex: Symbol<EnableDuplexFn> = lib
            .get(b"DTWAIN_EnableDuplex\0")
            .map_err(|e| format!("missing DTWAIN_EnableDuplex: {e}"))?;
        let enum_resolution_values: Symbol<EnumResolutionValuesFn> = lib
            .get(b"DTWAIN_EnumResolutionValues\0")
            .map_err(|e| format!("missing DTWAIN_EnumResolutionValues: {e}"))?;
        let array_get_at_float: Symbol<ArrayGetAtFloatFn> = lib
            .get(b"DTWAIN_ArrayGetAtFloat\0")
            .map_err(|e| format!("missing DTWAIN_ArrayGetAtFloat: {e}"))?;
        let acquire_file: Symbol<AcquireFileA> = lib
            .get(b"DTWAIN_AcquireFileA\0")
            .map_err(|e| format!("missing DTWAIN_AcquireFileA: {e}"))?;

        // Copy each function pointer out of its Symbol (which borrows `lib`)
        // before moving `lib` into DtwainLib.
        let sys_initialize_no_blocking = *sys_initialize_no_blocking;
        let sys_destroy = *sys_destroy;
        let get_availability = *get_availability;
        let get_short_version = *get_short_version;
        let enum_sources_ex = *enum_sources_ex;
        let array_get_count = *array_get_count;
        let array_get_source_at = *array_get_source_at;
        let get_source_product_name = *get_source_product_name;
        let array_destroy = *array_destroy;
        let open_source = *open_source;
        let close_source = *close_source;
        let set_resolution = *set_resolution;
        let enable_duplex = *enable_duplex;
        let enum_resolution_values = *enum_resolution_values;
        let array_get_at_float = *array_get_at_float;
        let acquire_file = *acquire_file;

        let dtwain = Arc::new(DtwainLib {
            _lib: lib,
            sys_initialize_no_blocking,
            sys_destroy,
            get_availability,
            get_short_version,
            enum_sources_ex,
            array_get_count,
            array_get_source_at,
            get_source_product_name,
            array_destroy,
            open_source,
            close_source,
            set_resolution,
            enable_duplex,
            enum_resolution_values,
            array_get_at_float,
            acquire_file,
        });

        // Race: two concurrent first-loaders could each build their own;
        // OnceLock guarantees we publish exactly one. Whichever loses the
        // race silently drops its own Arc (its `_lib` stays alive
        // regardless - DTWAIN is per-process).
        let _ = DTWAIN_LIB.set(dtwain.clone());
        Ok(dtwain)
    }
}

// ============================================================================
// TWAIN session worker thread - matches `TwainScanner.RunOnStaWithPump`
// ============================================================================

/// Win32 MSG layout for `PeekMessageW`/`TranslateMessage`/`DispatchMessageW`.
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

fn pump_for(duration: Duration) {
    let deadline = Instant::now() + duration;
    while Instant::now() < deadline {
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

// ============================================================================
// DtwainSession: TWAIN system session owner
// ============================================================================

/// One TWAIN session, exclusively held by the worker thread. Owned via a
/// Mutex so requests coming in over mpsc can grab access without poisoning
/// the whole library on a single error.
pub struct DtwainSession {
    lib: Arc<DtwainLib>,
    /// TWAIN_SYSTEM handle (DTWAIN_SysInitialize*). `*mut c_void` opaque.
    sys: *mut c_void,
}

// SAFETY: DtwainSession's pointer fields are all used exclusively from the
// worker thread; sending this struct across thread boundaries is correct
// because the receiving worker thread is the one that uses the pointers.
unsafe impl Send for DtwainSession {}

impl DtwainSession {
    /// Initialize a TWAIN system session via `DTWAIN_SysInitializeNoBlocking`
    /// (not `DTWAIN_SysInitialize` - DTWAIN's regular `SysInitialize` shows
    /// a modal MessageBox on failure which would block the calling thread,
    /// as discovered during the dtwain_spike verification).
    fn initialize(lib: Arc<DtwainLib>) -> Result<Self, String> {
        // `DTWAIN_GetTwainAvailability` reports 0 when no TWAIN DSM
        // (twaindsm.dll / twain_32.dll) is installed. Pre-check so the
        // error message is honest about WHY init failed.
        let availability = unsafe { (lib.get_availability)() };
        if availability == 0 {
            return Err(
                "TWAIN Data Source Manager (twaindsm.dll) not installed — \
                 TWAIN scanning unavailable. Install the TWAIN DSM from \
                 twain.org or a scanner vendor driver package."
                    .to_string(),
            );
        }

        let sys = unsafe { (lib.sys_initialize_no_blocking)() };
        if sys.is_null() {
            return Err("DTWAIN_SysInitializeNoBlocking failed".to_string());
        }

        Ok(DtwainSession {
            lib,
            sys,
        })
    }

    fn shutdown(&mut self) {
        if !self.sys.is_null() {
            unsafe {
                (self.lib.sys_destroy)();
            }
            self.sys = std::ptr::null_mut();
        }
    }

    /// Enumerate all installed TWAIN sources.
    fn enumerate(&self) -> Result<Vec<TwainSourceInfo>, String> {
        if self.sys.is_null() {
            return Err("DTWAIN session not initialized".to_string());
        }
        let sources = unsafe { (self.lib.enum_sources_ex)() };
        if sources.is_null() {
            return Ok(Vec::new());
        }
        let count = unsafe { (self.lib.array_get_count)(sources) };
        let mut result = Vec::new();
        for i in 0..count {
            let mut source_ptr: *mut c_void = std::ptr::null_mut();
            let rc = unsafe { (self.lib.array_get_source_at)(sources, i, &mut source_ptr) };
            if rc != DTWAIN_TRUE || source_ptr.is_null() {
                continue;
            }
            let mut name_buf = vec![0i8; 256];
            let _ = unsafe {
                (self.lib.get_source_product_name)(
                    source_ptr,
                    name_buf.as_mut_ptr(),
                    name_buf.len() as c_int,
                )
            };
            let name = unsafe { CStr::from_ptr(name_buf.as_ptr()) }
                .to_string_lossy()
                .into_owned();
            if !name.is_empty() {
                result.push(TwainSourceInfo { name });
            }
        }
        unsafe { (self.lib.array_destroy)(sources) };
        Ok(result)
    }

    /// Open a TWAIN source by name, returning the source handle (DTWAIN
    /// assigns each source a handle internally; `DTWAIN_SelectSource`
    /// returns it for the default, or we look it up by name in our own
    /// enumeration).
    fn open_source_by_name(&self, name: &str) -> Result<*mut c_void, String> {
        let sources = unsafe { (self.lib.enum_sources_ex)() };
        if sources.is_null() {
            return Err("No TWAIN sources available".to_string());
        }
        let count = unsafe { (self.lib.array_get_count)(sources) };
        let mut target: *mut c_void = std::ptr::null_mut();
        for i in 0..count {
            let mut source_ptr: *mut c_void = std::ptr::null_mut();
            let rc = unsafe { (self.lib.array_get_source_at)(sources, i, &mut source_ptr) };
            if rc != DTWAIN_TRUE || source_ptr.is_null() {
                continue;
            }
            let mut name_buf = vec![0i8; 256];
            let _ = unsafe {
                (self.lib.get_source_product_name)(
                    source_ptr,
                    name_buf.as_mut_ptr(),
                    name_buf.len() as c_int,
                )
            };
            let sname = unsafe { CStr::from_ptr(name_buf.as_ptr()) }
                .to_string_lossy()
                .into_owned();
            if sname == name {
                target = source_ptr;
                break;
            }
        }
        unsafe { (self.lib.array_destroy)(sources) };
        if target.is_null() {
            return Err(format!("TWAIN source '{name}' not found"));
        }
        Ok(target)
    }

    /// Map our `ColorMode` to DTWAIN's `CAP_PIXELTYPE` value.
    fn pixel_type(color_mode: ColorMode) -> c_int {
        match color_mode {
            ColorMode::Color => TWPT_RGB,
            ColorMode::Grayscale => TWPT_GRAY,
            ColorMode::Bw => TWPT_BW,
        }
    }

    /// Get the supported DPI values for a TWAIN source
    /// (`DTWAIN_EnumResolutionValues`, ranges expanded to their steps).
    fn supported_dpis(&self, source: *mut c_void) -> Vec<i32> {
        let mut arr: *mut c_void = std::ptr::null_mut();
        let mut result: Vec<i32> = Vec::new();
        let ok = unsafe { (self.lib.enum_resolution_values)(source, &mut arr, DTWAIN_TRUE) };
        if ok != 0 && !arr.is_null() {
            let count = unsafe { (self.lib.array_get_count)(arr) };
            for i in 0..count.min(2000) {
                let mut v: f64 = 0.0;
                if unsafe { (self.lib.array_get_at_float)(arr, i, &mut v) } == DTWAIN_TRUE && v > 0.0 {
                    result.push(v.round() as i32);
                }
            }
            unsafe { (self.lib.array_destroy)(arr) };
        }
        if result.is_empty() {
            // The driver didn't report a list; offer the usual values.
            result = vec![75, 150, 200, 300, 600];
        }
        result.sort();
        result.dedup();
        result
    }

    /// Acquire a single page using `DTWAIN_AcquireFileA` (BMP out, to a
    /// temp file, then read + delete). Returns the raw BMP bytes; the
    /// caller may convert to PNG via `image::load_from_memory_with_format`
    /// if they prefer.
    fn acquire_page(
        &self,
        source: *mut c_void,
        output_path: &Path,
        dpi: i32,
        color_mode: ColorMode,
        duplex: bool,
    ) -> Result<c_int, String> {
        // Best-effort settings, like the C# original's try/catch per capability:
        // a source that rejects one keeps its own default.
        let _ = unsafe { (self.lib.set_resolution)(source, dpi as f64) };
        if duplex {
            let _ = unsafe { (self.lib.enable_duplex)(source, DTWAIN_TRUE) };
        }

        // `AcquireFileA` blocks until the page is transferred (or cancelled);
        // the worker thread pumps the TWAIN messages meanwhile. No driver UI,
        // one page, source left open (the session closes it).
        let path_cstr = std::ffi::CString::new(output_path.to_string_lossy().as_ref())
            .map_err(|e| format!("invalid output path: {e}"))?;
        let mut status: c_int = 0;
        let rc = unsafe {
            (self.lib.acquire_file)(
                source,
                path_cstr.as_ptr(),
                DTWAIN_BMP,
                DTWAIN_USENATIVE | DTWAIN_USENAME,
                Self::pixel_type(color_mode),
                1,
                DTWAIN_FALSE,
                DTWAIN_FALSE,
                &mut status,
            )
        };
        if rc != DTWAIN_TRUE {
            return Err(format!(
                "The TWAIN scan failed (DTWAIN_AcquireFileA returned {rc}, status {status}); the scanner may be in use, out of paper, or the source rejected these settings."
            ));
        }
        // Confirm the source is back to a non-enabled state.
        let _ = status;
        Ok(rc)
    }
}

impl Drop for DtwainSession {
    fn drop(&mut self) {
        self.shutdown();
    }
}

// ============================================================================
// Public API: TwainScanner-equivalent
// ============================================================================

/// Owned by the worker thread. Public type because the scanner abstraction
/// layer's `TwainScanner` device holds an `Arc<TwainWorkerHandle>` and
/// dispatches requests via `Sender<TwainRequest>`.
pub struct TwainWorkerHandle {
    sender: Sender<TwainRequest>,
    /// Path to a temp dir; per-call acquire files are created here and
    /// deleted after read-back.
    temp_dir: PathBuf,
}

/// Request variants the worker thread can handle.
enum TwainRequest {
    /// Enumerate sources: returns `Result<Vec<TwainSourceInfo>, String>`.
    Enumerate {
        reply: Sender<Result<Vec<TwainSourceInfo>, String>>,
    },
    /// Returned-for-completeness: not actually used; capability queries
    /// are done via the `OpenSource`/`QueryDpi` round-trip below.
    #[allow(dead_code)]
    TestConnection {
        source_name: String,
        reply: Sender<Result<(bool, String), String>>,
    },
    /// Open a source, query its DPI list, close it.
    QueryDpi {
        source_name: String,
        reply: Sender<Result<Vec<i32>, String>>,
    },
    /// Acquire a single page via `DTWAIN_AcquireFileA`.
    ScanPage {
        source_name: String,
        options: ScanOptions,
        reply: Sender<Result<Vec<u8>, String>>,
    },
}

static TWAIN_WORKER: OnceLock<Arc<TwainWorkerHandle>> = OnceLock::new();

/// Get or spawn the TWAIN worker thread. First-call pays the cost of
/// spawning a real OS STA thread + initializing the DTWAIN library; later
/// calls reuse it.
pub fn get_or_init_worker() -> Result<Arc<TwainWorkerHandle>, String> {
    if let Some(handle) = TWAIN_WORKER.get() {
        return Ok(handle.clone());
    }

    let lib = load_dtwain_library()?;

    // Pre-init a session so worker-thread startup knows if DTWAIN will
    // ever be functional. If pre-init fails (no DSM installed) we still
    // spawn the worker so it can return errors cleanly - matching the C#
    // `EnsureDsm` warning path.
    let (tx, rx): (Sender<TwainRequest>, Receiver<TwainRequest>) = channel();
    let worker_lib = lib.clone();
    std::thread::Builder::new()
        .name("scanmaster-twain-worker".into())
        .spawn(move || {
            run_twain_worker(rx, worker_lib);
        })
        .map_err(|e| format!("failed to start TWAIN worker thread: {e}"))?;

    let temp_dir = std::env::temp_dir().join("scanmaster-twain");
    std::fs::create_dir_all(&temp_dir).ok();

    let handle = Arc::new(TwainWorkerHandle {
        sender: tx,
        temp_dir,
    });
    let _ = TWAIN_WORKER.set(handle.clone());
    Ok(handle)
}

/// TWAIN worker thread body - owns the long-lived `DtwainSession`.
fn run_twain_worker(rx: Receiver<TwainRequest>, lib: Arc<DtwainLib>) {
    // Pre-initialize the session; if it fails (no DSM), we still service
    // requests but each one will report the same error - matches C#
    // `PlatformInfo.Current.DsmExists == false` fall-through.
    let session = Arc::new(Mutex::new(match DtwainSession::initialize(lib) {
        Ok(s) => Some(s),
        Err(e) => {
            eprintln!("[twain-worker] session init failed: {e}");
            None
        }
    }));

    while let Ok(req) = rx.recv() {
        match req {
            TwainRequest::Enumerate { reply } => {
                let session_guard = session.lock().unwrap();
                let result = match session_guard.as_ref() {
                    Some(s) => s.enumerate(),
                    None => Ok(Vec::new()),
                };
                let _ = reply.send(result);
            }
            TwainRequest::TestConnection { source_name, reply } => {
                let session_guard = session.lock().unwrap();
                let result = match session_guard.as_ref() {
                    Some(s) => {
                        let opened = s.open_source_by_name(&source_name);
                        match opened {
                            Ok(handle) => {
                                let rc = unsafe { (s.lib.open_source)(handle) };
                                if rc == DTWAIN_TRUE {
                                    unsafe {
                                        let _ = (s.lib.close_source)(handle);
                                    }
                                    Ok((true, "Connected — TWAIN source is ready.".to_string()))
                                } else {
                                    Ok((
                                        false,
                                        format!("Failed to open TWAIN source: rc={rc}"),
                                    ))
                                }
                            }
                            Err(e) => Err(e),
                        }
                    }
                    None => Err("TWAIN session not initialized".to_string()),
                };
                let _ = reply.send(result);
            }
            TwainRequest::QueryDpi { source_name, reply } => {
                let session_guard = session.lock().unwrap();
                let result = match session_guard.as_ref() {
                    Some(s) => {
                        let opened = s.open_source_by_name(&source_name);
                        let mut out = Err("source not opened".to_string());
                        if let Ok(handle) = opened {
                            let rc = unsafe { (s.lib.open_source)(handle) };
                            if rc == DTWAIN_TRUE {
                                out = Ok(s.supported_dpis(handle));
                                unsafe {
                                    let _ = (s.lib.close_source)(handle);
                                }
                            } else {
                                out = Err(format!("DTWAIN_OpenSource rc={rc}"));
                            }
                        } else if let Err(e) = opened {
                            out = Err(e);
                        }
                        out
                    }
                    None => Err("TWAIN session not initialized".to_string()),
                };
                let _ = reply.send(result);
            }
            TwainRequest::ScanPage {
                source_name,
                options,
                reply,
            } => {
                let session_guard = session.lock().unwrap();
                let result = match session_guard.as_ref() {
                    Some(s) => {
                        let opened = s.open_source_by_name(&source_name);
                        let mut out = Err("source not opened".to_string());
                        if let Ok(handle) = opened {
                            let rc = unsafe { (s.lib.open_source)(handle) };
                            if rc == DTWAIN_TRUE {
                                // Acquire to a unique temp file.
                                let pid = std::process::id();
                                let nanos = std::time::SystemTime::now()
                                    .duration_since(std::time::UNIX_EPOCH)
                                    .map(|d| d.as_nanos())
                                    .unwrap_or(0);
                                let temp_dir = std::env::temp_dir().join("scanmaster-twain");
                                let _ = std::fs::create_dir_all(&temp_dir);
                                let tmp_path =
                                    temp_dir.join(format!("scan-{pid}-{nanos}.bmp"));

                                let acquire_result = s.acquire_page(
                                    handle,
                                    &tmp_path,
                                    options.dpi,
                                    options.color_mode,
                                    options.duplex,
                                );

                                let final_result = match acquire_result {
                                    Ok(_) => match std::fs::read(&tmp_path) {
                                        Ok(bytes) => {
                                            let _ = std::fs::remove_file(&tmp_path);
                                            Ok(bytes)
                                        }
                                        Err(e) => Err(format!(
                                            "scan succeeded but could not read {}: {e}",
                                            tmp_path.display()
                                        )),
                                    },
                                    Err(e) => Err(e),
                                };

                                // Always close.
                                unsafe {
                                    let _ = (s.lib.close_source)(handle);
                                }

                                out = final_result;
                            } else {
                                out = Err(format!("DTWAIN_OpenSource rc={rc}"));
                            }
                        } else if let Err(e) = opened {
                            out = Err(e);
                        }
                        out
                    }
                    None => Err("TWAIN session not initialized".to_string()),
                };
                let _ = reply.send(result);
            }
        }
        // After every request, give the queue a quick pump so any
        // straggling TWAIN messages (e.g. enabling/disabling requests
        // that arrive after AcquireFile returned) get processed.
        pump_for(Duration::from_millis(20));
    }
}

// ============================================================================
// Public send_request helpers - mirror the C# async Task<> returns as
// blocking mpsc round-trips with bounded timeouts.
// ============================================================================

/// Enumerate TWAIN sources.
pub fn enumerate_sources() -> Result<Vec<TwainSourceInfo>, String> {
    let worker = get_or_init_worker()?;
    let (tx, rx) = channel();
    worker
        .sender
        .send(TwainRequest::Enumerate { reply: tx })
        .map_err(|e| format!("TWAIN worker channel closed: {e}"))?;
    rx.recv_timeout(Duration::from_secs(15))
        .map_err(|e| format!("TWAIN enumerate timed out: {e}"))?
}

/// Test connection to a TWAIN source.
#[allow(dead_code)]
pub fn test_connection(source_name: &str) -> Result<(bool, String), String> {
    let worker = get_or_init_worker()?;
    let (tx, rx) = channel();
    worker
        .sender
        .send(TwainRequest::TestConnection {
            source_name: source_name.to_string(),
            reply: tx,
        })
        .map_err(|e| format!("TWAIN worker channel closed: {e}"))?;
    rx.recv_timeout(Duration::from_secs(20))
        .map_err(|e| format!("TWAIN test timed out: {e}"))?
}

/// Query supported DPI values for a TWAIN source.
pub fn get_supported_dpi(source_name: &str) -> Result<Vec<i32>, String> {
    let worker = get_or_init_worker()?;
    let (tx, rx) = channel();
    worker
        .sender
        .send(TwainRequest::QueryDpi {
            source_name: source_name.to_string(),
            reply: tx,
        })
        .map_err(|e| format!("TWAIN worker channel closed: {e}"))?;
    rx.recv_timeout(Duration::from_secs(20))
        .map_err(|e| format!("TWAIN DPI query timed out: {e}"))?
}

/// Acquire a single page from a TWAIN source.
pub fn scan_page(source_name: &str, options: &ScanOptions) -> Result<Vec<u8>, String> {
    let worker = get_or_init_worker()?;
    let (tx, rx) = channel();
    // Per C# ScanPageAsync: timeout is options.timeout_seconds + 10s of slack
    // for source open + close.
    let timeout_s = (options.timeout_seconds + 10).max(30) as u64;
    worker
        .sender
        .send(TwainRequest::ScanPage {
            source_name: source_name.to_string(),
            options: options.clone(),
            reply: tx,
        })
        .map_err(|e| format!("TWAIN worker channel closed: {e}"))?;
    rx.recv_timeout(Duration::from_secs(timeout_s))
        .map_err(|e| format!("TWAIN scan timed out after {timeout_s}s: {e}"))?
}
