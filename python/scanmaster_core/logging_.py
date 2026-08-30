"""Thread-safe rotating file logger - Python port of the Rust
`scanmaster-core::logging` module (itself a port of
`ScanMaster.Core/Logging/AppLogger.cs`). Named `logging_` (trailing
underscore) to avoid shadowing Python's own stdlib `logging` module on
`import logging` from sibling code.

Deliberately NOT built on Python's stdlib `logging`/`RotatingFileHandler`:
this preserves the exact on-disk format and single-`.old`-file rotation
behavior the Rust/C# versions already produce (and that this project's
own debugging workflow this session has been reading directly), rather
than switching to stdlib logging's own numbered-backup rotation and
format conventions.
"""

from __future__ import annotations

import contextlib
import datetime
import queue
import threading
import time
from enum import IntEnum
from pathlib import Path
from typing import Optional


class Level(IntEnum):
    IO_TRACE = 0
    DEBUG = 1
    INFO = 2
    WARN = 3
    ERROR = 4
    OFF = 5

    @classmethod
    def from_tag(cls, tag: Optional[str]) -> "Level":
        """Maps the persisted `prefs.log_level` tag to a `Level`,
        defaulting to `INFO` for anything unrecognised."""
        return {
            "off": cls.OFF,
            "debug": cls.DEBUG,
            "iotrace": cls.IO_TRACE,
        }.get(tag or "", cls.INFO)

    def _tag(self) -> str:
        return {
            Level.DEBUG: "DBG",
            Level.INFO: "INF",
            Level.WARN: "WRN",
            Level.ERROR: "ERR",
        }.get(self, "   ")


_min_level = Level.INFO
_queue: Optional["queue.Queue[Optional[str]]"] = None
_writer_thread: Optional[threading.Thread] = None
_lock = threading.Lock()


def min_level() -> Level:
    return _min_level


def set_min_level(level: Level) -> None:
    global _min_level
    _min_level = level


def initialize(log_directory: Path) -> None:
    """Call once at application start. Rotation: an existing
    `scanmaster.log` becomes `scanmaster.old` (overwriting any previous
    one), then a fresh `scanmaster.log` is opened for this session."""
    global _queue, _writer_thread

    log_directory = Path(log_directory)
    log_directory.mkdir(parents=True, exist_ok=True)
    log_path = log_directory / "scanmaster.log"
    old_path = log_directory / "scanmaster.old"

    if log_path.exists():
        old_path.unlink(missing_ok=True)
        log_path.rename(old_path)

    try:
        file = open(log_path, "w", encoding="utf-8")
    except OSError:
        file = None

    with _lock:
        _queue = queue.Queue()
        _writer_thread = threading.Thread(target=_writer_loop, args=(_queue, file), name="AppLogger", daemon=True)
        _writer_thread.start()

    log_info("Logger", f"---- ScanMaster started  {_now_string()}  ----")


def shutdown() -> None:
    """Flushes the queue and closes the writer thread."""
    global _queue, _writer_thread
    with _lock:
        q = _queue
        t = _writer_thread
        _queue = None
        _writer_thread = None
    if q is None:
        return
    log_info("Logger", "---- ScanMaster shutting down ----")
    q.put(None)  # sentinel - the Python equivalent of dropping the Sender
    if t is not None:
        t.join()


def log_io_trace(category: str, message: str) -> None:
    _log(Level.IO_TRACE, category, None, message)


def log_debug(category: str, message: str) -> None:
    _log(Level.DEBUG, category, None, message)


def log_info(category: str, message: str) -> None:
    _log(Level.INFO, category, None, message)


def log_warn(category: str, message: str) -> None:
    _log(Level.WARN, category, None, message)


def log_error(category: str, message: str) -> None:
    _log(Level.ERROR, category, None, message)


def log_error_with(category: str, err: BaseException, message: str) -> None:
    """Logs an error with a real error chain (`__cause__`/`__context__`
    walked to the root), formatted the same way as the Rust/C# original's
    chain (indented, with a `--- caused by ---` separator between links).
    """
    _log(Level.ERROR, category, err, message)


def log_warn_with(category: str, err: BaseException, message: str) -> None:
    _log(Level.WARN, category, err, message)


@contextlib.contextmanager
def time_scope(category: str, label: str, level: Level = Level.INFO):
    """Context manager that logs its own elapsed time on exit - the
    idiomatic Python equivalent of the Rust `TimeScope` RAII guard
    (relying on `__del__`/garbage-collection timing for a log side effect
    would not be idiomatic or reliable here). Skips starting the timer at
    all when the level wouldn't pass the current filter.

    Usage: `with time_scope("Import", "OCR page 1"): ...`
    """
    start = time.perf_counter() if level >= _min_level else None
    try:
        yield
    finally:
        if start is not None:
            elapsed_ms = int((time.perf_counter() - start) * 1000)
            _log(level, category, None, f"{label} took {elapsed_ms}ms")


def _log(level: Level, category: str, err: Optional[BaseException], message: str) -> None:
    if level < _min_level:
        return
    with _lock:
        q = _queue
    if q is None:
        return

    line = f"{_now_string()}  {level._tag()}  [{category}]  {message}"

    if err is not None:
        parts = [line]
        cur: Optional[BaseException] = err
        first = True
        while cur is not None:
            if not first:
                parts.append("    --- caused by ---")
            parts.append(f"    {cur}")
            first = False
            cur = cur.__cause__ or cur.__context__
        line = "\n".join(parts)

    q.put(line)


def _writer_loop(q: "queue.Queue[Optional[str]]", file) -> None:
    while True:
        line = q.get()
        if line is None:
            break
        if file is not None:
            file.write(line + "\n")
            # Flush after every line so a UI-thread freeze never strands
            # the most recent entries in the buffer.
            file.flush()
        else:
            print(line)
    if file is not None:
        file.flush()
        file.close()


def _now_string() -> str:
    return datetime.datetime.now().strftime("%Y-%m-%d %H:%M:%S.%f")[:-3]
