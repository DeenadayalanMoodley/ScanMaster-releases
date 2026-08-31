"""SQLite-backed preferences store - Python port of the CORE mechanism
in `rust/scanmaster-app/src/preferences_db.rs` (itself a port of
`ScanMaster.Core/Preferences/PreferencesDb.cs`), via stdlib `sqlite3`
and `pywin32`'s `win32crypt` (real DPAPI `CryptProtectData`/
`CryptUnprotectData` bindings) instead of hand-rolled FFI.

Deliberately scoped to the generic `settings` key-value table only for
now - the Rust file also carries ~20 feature-specific tables (speech
profiles, voice-effect presets, keyboard bindings, scanner devices,
etc.) that don't belong in this Foundation phase; each gets ported
alongside its own feature phase (see the plan's phased porting
sequence), adding `CREATE TABLE IF NOT EXISTS` statements to
`_init_schema` incrementally rather than all at once. Same settings-table
schema and `enc:v1:` encryption prefix as the Rust/C# original, so an
existing `scan_master.db` file's `settings` rows load and decrypt
correctly.
"""

from __future__ import annotations

import base64
import sqlite3
from pathlib import Path
from typing import Optional, Union

import win32crypt

_ENCRYPTED_PREFIX = "enc:v1:"
_SETTINGS_ENTROPY = b"ScanMaster.PreferencesDb.Settings.v1"
_CRYPTPROTECT_UI_FORBIDDEN = 0x1


class PreferencesDb:
    def __init__(self, conn: sqlite3.Connection):
        self._conn = conn
        self._init_schema()

    @classmethod
    def open(cls, db_path: Union[str, Path]) -> "PreferencesDb":
        db_path = Path(db_path)
        db_path.parent.mkdir(parents=True, exist_ok=True)
        conn = sqlite3.connect(db_path, check_same_thread=False)
        return cls(conn)

    @classmethod
    def open_in_memory(cls) -> "PreferencesDb":
        return cls(sqlite3.connect(":memory:", check_same_thread=False))

    # ── Schema ───────────────────────────────────────────────────────

    def _init_schema(self) -> None:
        self._conn.executescript(
            """
            CREATE TABLE IF NOT EXISTS settings (
                key   TEXT PRIMARY KEY,
                value TEXT
            );
            """
        )
        self._conn.commit()

    # ── Settings ─────────────────────────────────────────────────────

    def get_setting(self, key: str) -> Optional[str]:
        row = self._conn.execute("SELECT value FROM settings WHERE key = ?", (key,)).fetchone()
        if row is None:
            return None
        raw = row[0]
        if not raw.startswith(_ENCRYPTED_PREFIX):
            # Legacy rows (pre-encryption) are auto-migrated when read.
            self.set_setting(key, raw)
            return raw
        return _try_decrypt(raw)

    def get_setting_int(self, key: str, fallback: int) -> int:
        raw = self.get_setting(key)
        if raw is None:
            return fallback
        try:
            return int(raw)
        except ValueError:
            return fallback

    def get_setting_bool(self, key: str, fallback: bool) -> bool:
        raw = self.get_setting(key)
        if raw is None:
            return fallback
        return raw == "1" or raw.lower() == "true"

    def set_setting(self, key: str, value: str) -> None:
        encrypted = _encrypt(value)
        self._conn.execute("INSERT OR REPLACE INTO settings (key, value) VALUES (?, ?)", (key, encrypted))
        self._conn.commit()

    def set_setting_int(self, key: str, value: int) -> None:
        self.set_setting(key, str(value))

    def set_setting_bool(self, key: str, value: bool) -> None:
        self.set_setting(key, "1" if value else "0")

    def close(self) -> None:
        self._conn.close()


def _encrypt(plaintext: str) -> str:
    cipher = win32crypt.CryptProtectData(
        plaintext.encode("utf-8"), None, _SETTINGS_ENTROPY, None, None, _CRYPTPROTECT_UI_FORBIDDEN
    )
    return _ENCRYPTED_PREFIX + base64.b64encode(cipher).decode("ascii")


def _try_decrypt(stored: str) -> Optional[str]:
    if not stored.startswith(_ENCRYPTED_PREFIX):
        return None
    payload = stored[len(_ENCRYPTED_PREFIX):]
    try:
        cipher = base64.b64decode(payload)
        _descr, plain = win32crypt.CryptUnprotectData(
            cipher, _SETTINGS_ENTROPY, None, None, _CRYPTPROTECT_UI_FORBIDDEN
        )
        return plain.decode("utf-8")
    except Exception:
        return None
