"""Real OS-facing half of ScanMaster's path resolution - Python port of
`rust/scanmaster-app/src/app_paths.rs` (itself the real half of
`ScanMaster.Core/AppPaths.cs`). Resolves the actual running executable's
directory (`sys.executable`) and the real `%LOCALAPPDATA%` environment
variable, then delegates every actual decision to the pure, portable
logic in `scanmaster_core.app_paths`. Also owns the one real
filesystem side effect the Rust/C# original performs (hardlink-or-copy
mirroring of bundled `.traineddata` files), which doesn't belong in the
pure package.
"""

from __future__ import annotations

import os
import shutil
from dataclasses import dataclass
from pathlib import Path
from typing import Optional

from scanmaster_core import app_paths as pure


@dataclass
class AppPaths:
    home_directory: Path
    is_portable: bool
    user_data_directory: Path

    @classmethod
    def resolve(cls) -> "AppPaths":
        """Resolves real paths from the actual running executable's
        location - direct port of the resolution order in the Rust/C#
        original (home directory -> is_portable -> user data directory).

        A `SCANMASTER_HOME` environment variable, if set, overrides the
        executable-based detection entirely and is used as the home
        directory directly - the escape hatch this needs while running
        from a raw dev venv (`python/.venv/Scripts/python.exe` sits TWO
        directories below `python/`, one level deeper than the
        single-directory-below-home shape `find_home` expects from a
        real frozen build), and a legitimate one for any other case
        where the caller already knows exactly where home is."""
        import os
        import sys

        override = os.environ.get("SCANMASTER_HOME")
        if override:
            home_directory = Path(override).resolve()
            is_portable = pure.is_portable(home_directory)
            local_app_data = _real_local_app_data_scanmaster_dir()
            user_data_directory = pure.resolve_user_data(home_directory, is_portable, local_app_data)
            return cls(home_directory=home_directory, is_portable=is_portable, user_data_directory=user_data_directory)

        app_base = Path(sys.executable).resolve().parent
        return cls.resolve_from(app_base)

    @classmethod
    def resolve_from(cls, app_base: Path) -> "AppPaths":
        """Same resolution, but from an explicit app-base directory - the
        seam tests use to verify against a real, disposable temp directory
        tree instead of this dev interpreter's own (non-install-shaped)
        location."""
        home_directory = pure.find_home(app_base)
        is_portable = pure.is_portable(home_directory)

        local_app_data = _real_local_app_data_scanmaster_dir()
        user_data_directory = pure.resolve_user_data(home_directory, is_portable, local_app_data)

        return cls(home_directory=home_directory, is_portable=is_portable, user_data_directory=user_data_directory)

    def preferences_db_path(self) -> Path:
        return pure.preferences_db_path(self.user_data_directory)

    def cache_directory(self) -> Path:
        d = pure.cache_directory(self.user_data_directory)
        d.mkdir(parents=True, exist_ok=True)
        return d

    def log_file_path(self) -> Path:
        return pure.log_file_path(self.user_data_directory)

    def help_directory(self) -> Path:
        return pure.help_directory(self.home_directory)

    def find_tool(self, name: str) -> Path:
        found = pure.find_tool(self.home_directory, name)
        return found if found is not None else Path(name)

    def tessdata_directory(self) -> Path:
        return pure.tessdata_directory(self.home_directory)

    def dictionary_directory(self, lang: str) -> Path:
        return pure.dictionary_directory(self.home_directory, lang)

    def paddle_model_cache_directory(self) -> Path:
        return pure.paddle_model_cache_directory(self.home_directory)

    def libreoffice_directory(self) -> Path:
        return pure.libreoffice_directory(self.home_directory)

    def soffice_exe_path(self) -> Path:
        return pure.soffice_exe_path(self.home_directory)

    def bundled_extension_path(self) -> Path:
        return pure.bundled_extension_path(self.home_directory)

    def migrate_legacy_preferences_db(self) -> None:
        """Real, best-effort one-time migration of a pre-v2.15 prefs DB
        sitting directly in `home_directory` - direct port of the Rust/C#
        `migrate_legacy_preferences_db`."""
        legacy = pure.legacy_preferences_db_path(self.home_directory)
        target = self.preferences_db_path()
        if legacy == target or not legacy.is_file() or target.is_file():
            return
        target.parent.mkdir(parents=True, exist_ok=True)
        try:
            shutil.copy2(legacy, target)
        except OSError:
            return
        for suffix in ("-wal", "-shm"):
            src = legacy.with_name(legacy.name + suffix)
            if src.is_file():
                dst = target.with_name(target.name + suffix)
                try:
                    shutil.copy2(src, dst)
                except OSError:
                    pass

    def writable_tessdata_directory(self) -> Path:
        """Real, best-effort hardlink-or-copy mirroring of bundled
        `.traineddata` files into the writable tessdata directory - direct
        port of the Rust/C# `mirror_bundled_tessdata_once`."""
        if self.is_portable:
            return self.tessdata_directory()
        writable = self.user_data_directory / "tessdata"
        try:
            writable.mkdir(parents=True, exist_ok=True)
        except OSError:
            return writable
        self._mirror_bundled_tessdata_once(writable)
        return writable

    def _mirror_bundled_tessdata_once(self, writable: Path) -> None:
        bundled = self.tessdata_directory()
        if not bundled.is_dir() or writable == bundled:
            return

        for sub in ("configs", "tessconfigs"):
            src = bundled / sub
            dst = writable / sub
            if src.is_dir() and not dst.is_dir():
                try:
                    dst.mkdir(parents=True, exist_ok=True)
                except OSError:
                    continue
                for entry in src.iterdir():
                    dst_file = dst / entry.name
                    if not dst_file.exists():
                        try:
                            shutil.copy2(entry, dst_file)
                        except OSError:
                            pass

        for entry in bundled.iterdir():
            if entry.suffix != ".traineddata":
                continue
            dst = writable / entry.name
            if dst.exists():
                continue
            if not _try_create_hard_link(dst, entry):
                try:
                    shutil.copy2(entry, dst)
                except OSError:
                    pass


def _real_local_app_data_scanmaster_dir() -> Optional[Path]:
    base = os.environ.get("LOCALAPPDATA")
    if not base:
        return None
    d = Path(base) / "ScanMaster"
    try:
        d.mkdir(parents=True, exist_ok=True)
    except OSError:
        return None
    return d if d.is_dir() else None


def _try_create_hard_link(dst: Path, src: Path) -> bool:
    try:
        os.link(src, dst)
        return True
    except OSError:
        return False
