"""Central path resolver for ScanMaster - Python port of the pure/portable
half of the Rust `scanmaster-core::app_paths` module (itself a port of
`ScanMaster.Core/AppPaths.cs`).

Two install shapes are supported: Portable (`{home}/portable.marker`
present, all user data lives alongside the app) and Installed (no
marker; user-writable data lives under a separate, UAC-unprotected data
directory). Every function here takes its inputs explicitly (the
resolved app-base directory, an optional `LOCALAPPDATA`-equivalent path)
rather than reading `sys.executable`/environment variables itself -
keeping this module pure and unit-testable. The real
`sys.executable`/`%LOCALAPPDATA%`/hardlink-creation calls that supply
those inputs live in `scanmaster_app.app_paths`.
"""

from __future__ import annotations

from pathlib import Path
from typing import Optional

PORTABLE_MARKER_NAME = "portable.marker"


def find_home(app_base: Path) -> Path:
    """Checks whether `app_base`'s PARENT looks like the install root (has
    a `tools/` or `help/` subfolder, a `ScanMaster.bat`, or the portable
    marker) and returns that parent; otherwise falls back to `app_base`
    itself (running in-place, e.g. from a source checkout)."""
    parent = app_base.parent
    if parent == app_base:
        return app_base
    if (
        (parent / "tools").is_dir()
        or (parent / "help").is_dir()
        or (parent / "ScanMaster.bat").is_file()
        or (parent / PORTABLE_MARKER_NAME).is_file()
    ):
        return parent
    return app_base


def is_portable(home: Path) -> bool:
    return (home / PORTABLE_MARKER_NAME).is_file()


def resolve_user_data(home: Path, portable: bool, local_app_data: Optional[Path]) -> Path:
    """`local_app_data` is the caller's real `%LOCALAPPDATA%`-derived value
    (already resolved to `.../ScanMaster`), or `None` if unavailable/it
    couldn't be created - the caller is responsible for that resolution
    and directory-creation, matching the Rust/C# original's own "fall
    back to home if creation fails" contract."""
    if portable:
        return home
    return local_app_data if local_app_data is not None else home


def preferences_db_path(user_data: Path) -> Path:
    return user_data / "scan_master.db"


def cache_directory(user_data: Path) -> Path:
    return user_data / "cache"


def log_file_path(user_data: Path) -> Path:
    return user_data / "scanmaster.log"


def help_directory(home: Path) -> Path:
    return home / "help"


def find_tool(home: Path, name: str) -> Optional[Path]:
    """Direct port of the Rust `find_tool`'s search order, minus the final
    "assume it's on PATH" step - the caller decides what to do with a
    not-found tool."""
    tools_dir = home / "tools"
    sub_folder = tools_dir / name / f"{name}.exe"
    if sub_folder.is_file():
        return sub_folder
    flat = tools_dir / f"{name}.exe"
    if flat.is_file():
        return flat
    return None


def tessdata_directory(home: Path) -> Path:
    return home / "tools" / "tesseract" / "tessdata"


def writable_tessdata_directory(home: Path, user_data: Path, portable: bool) -> Path:
    if portable:
        return tessdata_directory(home)
    return user_data / "tessdata"


def dictionary_directory(home: Path, lang: str) -> Path:
    return home / "tools" / "dictionaries" / lang


def paddleocr_directory(home: Path) -> Path:
    return home / "tools" / "paddleocr"


def paddle_model_cache_directory(home: Path) -> Path:
    return paddleocr_directory(home) / "models"


def legacy_preferences_db_path(home: Path) -> Path:
    """Legacy pre-v2.15 preferences DB path (sat directly in `home`) - used
    by the one-time migration check."""
    return home / "scan_master.db"


# New in this architecture (not part of the Rust port): the bundled
# portable LibreOffice install and the ScanMaster bridge extension,
# staged the same way tesseract/languagetool/jre already are under
# `home/tools/`.

def libreoffice_directory(home: Path) -> Path:
    return home / "tools" / "libreoffice"


def soffice_exe_path(home: Path) -> Path:
    return libreoffice_directory(home) / "program" / "soffice.exe"


def bundled_extension_path(home: Path) -> Path:
    return home / "tools" / "scanmaster_bridge.oxt"
