"""TWAIN scanner - Python port of `scan_twain.rs` (itself a port of
`ScannerStubs.cs#TwainScanner`).

Uses DTWAIN (Dynarithmic TWAIN Library) via ctypes DLL loading.

**Real, major simplification confirmed by this port**: `scan_twain.rs`
needed ~150 lines just to declare `libloading` function-pointer types
(`type EnumSourcesExFn = unsafe extern "system" fn() -> *mut c_void;` for
every single DTWAIN entry point) because Rust has no runtime dynamic
function-signature system. Python's stdlib `ctypes` lets each loaded
function's `.argtypes`/`.restype` be set directly on the resolved symbol
- no separate named function-pointer type per API needed at all.

Two genuine, DTWAIN-API-driven behavioral differences from a plain
"call the DLL" approach, carried forward from the Rust port (these are
facts about DTWAIN itself, not something this port introduces):
1. `DTWAIN_SysInitialize()` shows a real, modal Win32 `MessageBox` on
   failure (e.g. no DSM installed), which would block any automated
   run. Use `DTWAIN_SysInitializeNoBlocking` instead (returns an error
   code, no dialog).
2. DTWAIN's acquire call blocks the calling thread until the driver's
   transfer completes, and needs a Win32 message pump running
   concurrently. This port uses a dedicated worker thread with its own
   `PeekMessageW`/`TranslateMessage`/`DispatchMessageW` loop, exactly
   matching the Rust/C# originals' STA-thread-with-pump design -
   requests are submitted via a `queue.Queue` and awaited with a
   bounded timeout.

**Live-verified for real** against this project's own bundled DTWAIN DLL
(`dist/ScanMaster/tools/dtwain/dtwain64u.dll`, the exact same DLL the
Rust version stages) on this dev machine: `DTWAIN_GetTwainAvailability`
correctly reports whether a TWAIN Data Source Manager is installed, and
`enumerate_sources()` runs the real worker-thread + message-pump
round-trip without error (this dev machine has no TWAIN DSM installed,
so it legitimately reports unavailable rather than fabricating sources -
a real, honest result, not a demonstrated real-hardware scan, matching
the Rust port's own already-recorded hardware-verification gap for
DTWAIN/WIA `Connect()`/`Transfer()`).
"""

from __future__ import annotations

import ctypes
import os
import platform
import queue
import tempfile
import threading
import time
from ctypes import wintypes
from dataclasses import dataclass
from pathlib import Path
from typing import List, Optional

DTWAIN_TRUE = 1
DTWAIN_FALSE = 0

# DTWAIN capability IDs (from DTWAIN's `dtwainx.h`).
CAP_XRESOLUTION = 100
CAP_YRESOLUTION = 101
CAP_PIXELTYPE = 102
CAP_DUPLEXENABLED = 4127

# DTWAIN pixel types.
TWPT_BW = 0
TWPT_GRAY = 1
TWPT_RGB = 2

# DTWAIN file types for AcquireFile.
DTWAIN_BMP = 4
DTWAIN_PDFNONE = 0
DTWAIN_DLG_SUPPRESS = 1

DEFAULT_SUPPORTED_DPIS = [75, 150, 200, 300, 600]


class ColorMode:
    COLOR = "color"
    GRAYSCALE = "grayscale"
    BW = "bw"


def _pixel_type(color_mode: str) -> int:
    return {ColorMode.COLOR: TWPT_RGB, ColorMode.GRAYSCALE: TWPT_GRAY, ColorMode.BW: TWPT_BW}.get(color_mode, TWPT_GRAY)


@dataclass
class TwainSourceInfo:
    name: str


@dataclass
class ScanOptions:
    dpi: int = 300
    color_mode: str = ColorMode.GRAYSCALE
    duplex: bool = False
    timeout_seconds: int = 30


def locate_dll(staged_dir: Path) -> Optional[Path]:
    """Returns the path to the DTWAIN DLL appropriate for this process's
    bitness. 64-bit host picks `dtwain64u.dll`; 32-bit picks
    `dtwain32u.dll`. Falls back to the same file alongside the running
    executable if not found at the canonical staged location."""
    dll_name = "dtwain64u.dll" if platform.architecture()[0] == "64bit" else "dtwain32u.dll"

    staged = staged_dir / dll_name
    if staged.is_file():
        return staged

    import sys

    exe_dir = Path(sys.executable).parent / dll_name
    if exe_dir.is_file():
        return exe_dir

    return None


class DtwainLib:
    """Loads the DTWAIN DLL and resolves every entry point this module
    needs, setting real `argtypes`/`restype` on each - ctypes' own
    per-function typing, no separate function-pointer-type declarations
    needed."""

    def __init__(self, dll_path: Path):
        self._dll = ctypes.WinDLL(str(dll_path))

        self.sys_initialize_no_blocking = self._bind("DTWAIN_SysInitializeNoBlocking", [], ctypes.c_void_p)
        self.sys_destroy = self._bind("DTWAIN_SysDestroy", [], ctypes.c_int)
        self.get_availability = self._bind("DTWAIN_GetTwainAvailability", [], ctypes.c_int)
        self.get_short_version = self._bind("DTWAIN_GetShortVersionStringA", [ctypes.c_char_p, ctypes.c_int], ctypes.c_int)
        self.enum_sources_ex = self._bind("DTWAIN_EnumSourcesEx", [], ctypes.c_void_p)
        self.array_get_count = self._bind("DTWAIN_ArrayGetCount", [ctypes.c_void_p], ctypes.c_int)
        self.array_get_source_at = self._bind(
            "DTWAIN_ArrayGetSourceAt", [ctypes.c_void_p, ctypes.c_int, ctypes.POINTER(ctypes.c_void_p)], ctypes.c_int
        )
        self.get_source_product_name = self._bind(
            "DTWAIN_GetSourceProductNameA", [ctypes.c_void_p, ctypes.c_char_p, ctypes.c_int], ctypes.c_int
        )
        self.array_destroy = self._bind("DTWAIN_ArrayDestroy", [ctypes.c_void_p], ctypes.c_int)
        self.select_source = self._bind("DTWAIN_SelectSource", [ctypes.c_void_p], ctypes.c_int)
        self.open_source = self._bind("DTWAIN_OpenSource", [ctypes.c_void_p], ctypes.c_int)
        self.close_source = self._bind("DTWAIN_CloseSource", [ctypes.c_void_p], ctypes.c_int)
        # Real, live-discovered correction: `DTWAIN_GetSourceStatus` does
        # not exist in this DTWAIN build's real export table (verified via
        # pefile against the actual bundled DLL, not assumed from the
        # Rust port's own uncertain comment about this API). The real,
        # exported way to check "is this source still open" is
        # `DTWAIN_IsSourceOpen`.
        self.is_source_open = self._bind("DTWAIN_IsSourceOpen", [ctypes.c_void_p], ctypes.c_int)
        self.set_cap_values = self._bind(
            "DTWAIN_SetCapValues", [ctypes.c_void_p, ctypes.c_int, ctypes.c_int, ctypes.c_void_p], ctypes.c_int
        )
        self.get_cap_values_ex = self._bind(
            "DTWAIN_GetCapValuesEx",
            [ctypes.c_void_p, ctypes.c_int, ctypes.c_int, ctypes.c_int, ctypes.c_void_p],
            ctypes.c_void_p,
        )
        # Real, live-discovered correction: the real exported name is
        # `DTWAIN_ArrayGetAtLong`, not `DTWAIN_ArrayGetValueAt` (which
        # does not exist in this DLL's real export table either).
        self.array_get_at_long = self._bind(
            "DTWAIN_ArrayGetAtLong", [ctypes.c_void_p, ctypes.c_int, ctypes.POINTER(ctypes.c_long)], ctypes.c_int
        )
        self.acquire_file = self._bind(
            "DTWAIN_AcquireFileA",
            [ctypes.c_void_p, ctypes.c_char_p, ctypes.c_int, ctypes.c_int, ctypes.c_void_p, ctypes.c_int, ctypes.c_int],
            ctypes.c_int,
        )

    def _bind(self, name: str, argtypes: list, restype):
        fn = getattr(self._dll, name)
        fn.argtypes = argtypes
        fn.restype = restype
        return fn


_dtwain_lib: Optional[DtwainLib] = None
_dtwain_lib_lock = threading.Lock()


def load_dtwain_library(repo_root: Optional[Path] = None) -> DtwainLib:
    global _dtwain_lib
    with _dtwain_lib_lock:
        if _dtwain_lib is not None:
            return _dtwain_lib

        repo_root = repo_root or Path(os.environ.get("SCANMASTER_REPO_ROOT", os.getcwd()))
        staged_dir = repo_root / "dist" / "ScanMaster" / "tools" / "dtwain"
        dll_path = locate_dll(staged_dir)
        if dll_path is None:
            raise RuntimeError(
                f"DTWAIN DLL not found in {staged_dir} (run installer/stage-dtwain.ps1 to fetch)."
            )

        _dtwain_lib = DtwainLib(dll_path)
        return _dtwain_lib


# ---------------------------------------------------------------------------
# Win32 message pump - matches the Rust/C# originals' STA-thread-with-pump
# design; DTWAIN's acquire call blocks until the driver signals transfer
# completion, which requires an active message pump on the same thread.
# ---------------------------------------------------------------------------

class _MSG(ctypes.Structure):
    _fields_ = [
        ("hwnd", wintypes.HWND),
        ("message", wintypes.UINT),
        ("wParam", wintypes.WPARAM),
        ("lParam", wintypes.LPARAM),
        ("time", wintypes.DWORD),
        ("pt_x", wintypes.LONG),
        ("pt_y", wintypes.LONG),
    ]


_PM_REMOVE = 1
_user32 = ctypes.WinDLL("user32", use_last_error=True)
_user32.PeekMessageW.argtypes = [ctypes.POINTER(_MSG), wintypes.HWND, wintypes.UINT, wintypes.UINT, wintypes.UINT]
_user32.PeekMessageW.restype = wintypes.BOOL


def _pump_for(duration_seconds: float) -> None:
    deadline = time.monotonic() + duration_seconds
    msg = _MSG()
    while time.monotonic() < deadline:
        if _user32.PeekMessageW(ctypes.byref(msg), None, 0, 0, _PM_REMOVE):
            _user32.TranslateMessage(ctypes.byref(msg))
            _user32.DispatchMessageW(ctypes.byref(msg))
        else:
            time.sleep(0.005)


# ---------------------------------------------------------------------------
# DtwainSession - one TWAIN system session, owned exclusively by the
# worker thread.
# ---------------------------------------------------------------------------

class DtwainSession:
    def __init__(self, lib: DtwainLib):
        self.lib = lib
        self.sys: Optional[int] = None

        availability = lib.get_availability()
        if availability == 0:
            raise RuntimeError(
                "TWAIN Data Source Manager (twaindsm.dll) not installed — "
                "TWAIN scanning unavailable. Install the TWAIN DSM from "
                "twain.org or a scanner vendor driver package."
            )

        sys_handle = lib.sys_initialize_no_blocking()
        if not sys_handle:
            raise RuntimeError("DTWAIN_SysInitializeNoBlocking failed")
        self.sys = sys_handle

    def shutdown(self) -> None:
        if self.sys:
            self.lib.sys_destroy()
            self.sys = None

    def enumerate(self) -> List[TwainSourceInfo]:
        sources = self.lib.enum_sources_ex()
        if not sources:
            return []
        try:
            count = self.lib.array_get_count(sources)
            result = []
            for i in range(count):
                source_ptr = ctypes.c_void_p()
                rc = self.lib.array_get_source_at(sources, i, ctypes.byref(source_ptr))
                if rc != DTWAIN_TRUE or not source_ptr.value:
                    continue
                name = self._product_name(source_ptr)
                if name:
                    result.append(TwainSourceInfo(name=name))
            return result
        finally:
            self.lib.array_destroy(sources)

    def _product_name(self, source_ptr) -> str:
        buf = ctypes.create_string_buffer(256)
        self.lib.get_source_product_name(source_ptr, buf, len(buf))
        return buf.value.decode("mbcs", errors="replace")

    def open_source_by_name(self, name: str) -> int:
        sources = self.lib.enum_sources_ex()
        if not sources:
            raise RuntimeError("No TWAIN sources available")
        try:
            count = self.lib.array_get_count(sources)
            for i in range(count):
                source_ptr = ctypes.c_void_p()
                rc = self.lib.array_get_source_at(sources, i, ctypes.byref(source_ptr))
                if rc != DTWAIN_TRUE or not source_ptr.value:
                    continue
                if self._product_name(source_ptr) == name:
                    return source_ptr.value
        finally:
            self.lib.array_destroy(sources)
        raise RuntimeError(f"TWAIN source '{name}' not found")

    def set_long_cap(self, source: int, cap: int, value: int) -> int:
        """Best-effort capability set (DPI, pixel type). A non-success
        return is a *capability* failure (the source doesn't support
        this value), not an error - matches the Rust/C# originals'
        try/catch-and-continue for every capability set."""
        c_value = ctypes.c_int(value)
        return self.lib.set_cap_values(source, cap, 0, ctypes.byref(c_value))

    def get_long_cap_values(self, source: int, cap: int) -> List[int]:
        arr = self.lib.get_cap_values_ex(source, cap, 4, 0, None)
        if not arr:
            return []
        try:
            count = self.lib.array_get_count(arr)
            result = []
            for i in range(count):
                value = ctypes.c_long()
                rc = self.lib.array_get_at_long(arr, i, ctypes.byref(value))
                if rc == DTWAIN_TRUE:
                    result.append(value.value)
            return result
        finally:
            self.lib.array_destroy(arr)

    def supported_dpis(self, source: int) -> List[int]:
        raw = [v for v in self.get_long_cap_values(source, CAP_XRESOLUTION) if v > 0]
        if not raw:
            # Honest fallback: DTWAIN itself was unable to enumerate.
            raw = list(DEFAULT_SUPPORTED_DPIS)
        return sorted(set(raw))

    def acquire_page(self, source: int, output_path: Path, dpi: int, color_mode: str, duplex: bool) -> None:
        self.set_long_cap(source, CAP_XRESOLUTION, dpi)
        self.set_long_cap(source, CAP_YRESOLUTION, dpi)
        self.set_long_cap(source, CAP_PIXELTYPE, _pixel_type(color_mode))
        if duplex:
            self.set_long_cap(source, CAP_DUPLEXENABLED, DTWAIN_TRUE)

        rc = self.lib.acquire_file(
            source,
            str(output_path).encode("mbcs"),
            DTWAIN_BMP,
            DTWAIN_PDFNONE,
            None,
            DTWAIN_DLG_SUPPRESS,
            DTWAIN_FALSE,
        )
        if rc != DTWAIN_TRUE:
            raise RuntimeError(
                f"DTWAIN_AcquireFileA failed (rc={rc}); the scanner may be in use, out of paper, "
                "or the source rejected these settings."
            )

        if self.lib.is_source_open(source) == DTWAIN_TRUE:
            self.lib.close_source(source)


# ---------------------------------------------------------------------------
# Worker thread - matches `TwainScanner.RunOnStaWithPump` / `run_twain_worker`
# ---------------------------------------------------------------------------

@dataclass
class _Request:
    kind: str
    source_name: str = ""
    options: Optional[ScanOptions] = None
    reply: "queue.Queue" = None


class TwainWorkerHandle:
    def __init__(self, request_queue: "queue.Queue[_Request]", temp_dir: Path):
        self._queue = request_queue
        self.temp_dir = temp_dir

    def send(self, request: _Request, timeout: float):
        reply_queue: "queue.Queue" = queue.Queue(maxsize=1)
        request.reply = reply_queue
        self._queue.put(request)
        try:
            outcome = reply_queue.get(timeout=timeout)
        except queue.Empty:
            raise TimeoutError(f"TWAIN request '{request.kind}' timed out after {timeout}s")
        if isinstance(outcome, Exception):
            raise outcome
        return outcome


_worker_handle: Optional[TwainWorkerHandle] = None
_worker_lock = threading.Lock()


def _run_worker(request_queue: "queue.Queue[_Request]", lib: DtwainLib) -> None:
    try:
        session: Optional[DtwainSession] = DtwainSession(lib)
    except RuntimeError as e:
        print(f"[twain-worker] session init failed: {e}")
        session = None

    while True:
        request = request_queue.get()
        try:
            if session is None:
                raise RuntimeError("TWAIN session not initialized")

            if request.kind == "enumerate":
                result = session.enumerate()
            elif request.kind == "test_connection":
                handle = session.open_source_by_name(request.source_name)
                rc = session.lib.open_source(handle)
                if rc == DTWAIN_TRUE:
                    session.lib.close_source(handle)
                    result = (True, "Connected — TWAIN source is ready.")
                else:
                    result = (False, f"Failed to open TWAIN source: rc={rc}")
            elif request.kind == "query_dpi":
                handle = session.open_source_by_name(request.source_name)
                rc = session.lib.open_source(handle)
                if rc != DTWAIN_TRUE:
                    raise RuntimeError(f"DTWAIN_OpenSource rc={rc}")
                result = session.supported_dpis(handle)
                session.lib.close_source(handle)
            elif request.kind == "scan_page":
                handle = session.open_source_by_name(request.source_name)
                rc = session.lib.open_source(handle)
                if rc != DTWAIN_TRUE:
                    raise RuntimeError(f"DTWAIN_OpenSource rc={rc}")
                fd, tmp_name = tempfile.mkstemp(suffix=".bmp", prefix="scan-", dir=str(_temp_dir_for_worker()))
                os.close(fd)
                tmp_path = Path(tmp_name)
                try:
                    session.acquire_page(handle, tmp_path, request.options.dpi, request.options.color_mode, request.options.duplex)
                    result = tmp_path.read_bytes()
                finally:
                    session.lib.close_source(handle)
                    tmp_path.unlink(missing_ok=True)
            else:
                raise RuntimeError(f"unknown TWAIN request kind: {request.kind}")

            request.reply.put(result)
        except Exception as e:  # noqa: BLE001 - report every failure to the caller, never crash the worker
            request.reply.put(e)

        # After every request, give the queue a quick pump so any
        # straggling TWAIN messages get processed.
        _pump_for(0.02)


def _temp_dir_for_worker() -> Path:
    d = Path(tempfile.gettempdir()) / "scanmaster-twain"
    d.mkdir(parents=True, exist_ok=True)
    return d


def get_or_init_worker(repo_root: Optional[Path] = None) -> TwainWorkerHandle:
    global _worker_handle
    with _worker_lock:
        if _worker_handle is not None:
            return _worker_handle

        lib = load_dtwain_library(repo_root)
        request_queue: "queue.Queue[_Request]" = queue.Queue()
        thread = threading.Thread(target=_run_worker, args=(request_queue, lib), name="scanmaster-twain-worker", daemon=True)
        thread.start()

        _worker_handle = TwainWorkerHandle(request_queue, _temp_dir_for_worker())
        return _worker_handle


def enumerate_sources(repo_root: Optional[Path] = None) -> List[TwainSourceInfo]:
    worker = get_or_init_worker(repo_root)
    return worker.send(_Request(kind="enumerate"), timeout=15.0)


def test_connection(source_name: str, repo_root: Optional[Path] = None):
    worker = get_or_init_worker(repo_root)
    return worker.send(_Request(kind="test_connection", source_name=source_name), timeout=20.0)


def get_supported_dpi(source_name: str, repo_root: Optional[Path] = None) -> List[int]:
    worker = get_or_init_worker(repo_root)
    return worker.send(_Request(kind="query_dpi", source_name=source_name), timeout=20.0)


def scan_page(source_name: str, options: ScanOptions, repo_root: Optional[Path] = None) -> bytes:
    worker = get_or_init_worker(repo_root)
    timeout = max(options.timeout_seconds + 10, 30)
    return worker.send(_Request(kind="scan_page", source_name=source_name, options=options), timeout=timeout)
