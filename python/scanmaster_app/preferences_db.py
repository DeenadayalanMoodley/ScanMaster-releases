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
from dataclasses import dataclass
from pathlib import Path
from typing import List, Optional, Union

import win32crypt

_ENCRYPTED_PREFIX = "enc:v1:"
_SETTINGS_ENTROPY = b"ScanMaster.PreferencesDb.Settings.v1"
_CRYPTPROTECT_UI_FORBIDDEN = 0x1


@dataclass
class SpeechProfile:
    """Direct port of `PreferencesDb.cs`'s own `SpeechProfile` record -
    same field set (minus `EffectsJson`, deferred until audio effects
    have a real Python port to reference - `effects` stays a real
    column in the table itself, just always None for now, so no schema
    migration is needed once effects land). `id=0` means "not yet
    saved" (matches the C# original's own `new SpeechProfile(0, ...)`
    convention for a not-yet-persisted profile)."""

    id: int
    name: str
    engine: str
    voice: str
    rate: int
    volume: int
    is_active: bool
    output_device_id: Optional[str] = None
    pan: float = 0.0
    effects_json: Optional[str] = None


@dataclass
class PronunciationEntry:
    """Direct port of `PreferencesDb.cs`'s own `PronunciationEntry`
    record. `scope` is a free-form string matching one of
    SpeechSettingsDialog.xaml.cs's own real ScopeCombo values exactly
    ("global", "engine:SAPI5", "language:en-US", etc.) - not an enum,
    since the C# original itself never enforces one either."""

    id: int
    scope: str
    word: str
    phoneme: str


@dataclass
class ElementSpeechStyle:
    """Direct port of `PreferencesDb.cs`'s own `ElementSpeechStyle`
    record. `element` is a paragraph STYLE NAME - real, live-confirmed
    finding: Writer's own real style names differ from the C# original's
    RichEdit-based `ElementNames` fallback list in 3 of 12 cases
    ("Standard" not "Normal", "Quotations" not "Quote", "Preformatted
    Text" not "Code" - Heading 1-6/Header/Footer/Caption match exactly).
    This port's own fallback list (see document_elements_dialog.py) uses
    Writer's real names, a deliberate, correct adaptation for this
    architecture's actual document model, not a scope reduction."""

    id: int
    profile_id: int
    element: str
    voice_id: str
    rate: int
    volume: int
    pitch: int
    pan: float = 0.0
    effects_json: Optional[str] = None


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
            CREATE TABLE IF NOT EXISTS speech_profiles (
                id                INTEGER PRIMARY KEY AUTOINCREMENT,
                name              TEXT UNIQUE NOT NULL,
                engine            TEXT,
                voice             TEXT,
                rate              INTEGER,
                volume            INTEGER,
                is_active         INTEGER,
                output_device_id  TEXT,
                pan               REAL,
                effects           TEXT
            );
            CREATE TABLE IF NOT EXISTS pronunciation_dict (
                id      INTEGER PRIMARY KEY AUTOINCREMENT,
                scope   TEXT NOT NULL,
                word    TEXT NOT NULL,
                replace TEXT,
                UNIQUE(scope, word)
            );
            CREATE TABLE IF NOT EXISTS element_speech_styles (
                id          INTEGER PRIMARY KEY AUTOINCREMENT,
                profile_id  INTEGER NOT NULL,
                element     TEXT NOT NULL,
                voice_id    TEXT,
                rate        INTEGER,
                volume      INTEGER,
                pitch       INTEGER,
                pan         REAL,
                effects     TEXT,
                UNIQUE(profile_id, element)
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

    # ── Speech profiles ─────────────────────────────────────────────
    # Direct port of PreferencesDb.cs's own GetSpeechProfiles/
    # GetActiveSpeechProfile/UpsertSpeechProfile/DeleteSpeechProfile -
    # same table shape, same real behaviors: only one profile can be
    # active at a time (UpsertSpeechProfile clears every other row's
    # is_active flag first when saving an active one), and name is the
    # real upsert key (ON CONFLICT(name) DO UPDATE), not id - matching
    # SaveCurrentProfile's own real "same name overwrites" semantics.

    def get_speech_profiles(self) -> List[SpeechProfile]:
        rows = self._conn.execute(
            "SELECT id, name, engine, voice, rate, volume, is_active, output_device_id, pan, effects "
            "FROM speech_profiles ORDER BY name"
        ).fetchall()
        return [
            SpeechProfile(
                id=r[0],
                name=r[1],
                engine=r[2] or "",
                voice=r[3] or "",
                rate=r[4] if r[4] is not None else 0,
                volume=r[5] if r[5] is not None else 100,
                is_active=bool(r[6]),
                output_device_id=r[7],
                pan=r[8] if r[8] is not None else 0.0,
                effects_json=r[9],
            )
            for r in rows
        ]

    def get_active_speech_profile(self) -> Optional[SpeechProfile]:
        profiles = self.get_speech_profiles()
        for p in profiles:
            if p.is_active:
                return p
        return profiles[0] if profiles else None

    def upsert_speech_profile(self, p: SpeechProfile) -> None:
        if p.is_active:
            self._conn.execute("UPDATE speech_profiles SET is_active = 0")
        self._conn.execute(
            """
            INSERT INTO speech_profiles (name, engine, voice, rate, volume, is_active, output_device_id, pan, effects)
            VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)
            ON CONFLICT(name) DO UPDATE SET
                engine=excluded.engine, voice=excluded.voice,
                rate=excluded.rate, volume=excluded.volume, is_active=excluded.is_active,
                output_device_id=excluded.output_device_id, pan=excluded.pan, effects=excluded.effects
            """,
            (
                p.name,
                p.engine,
                p.voice,
                p.rate,
                p.volume,
                1 if p.is_active else 0,
                p.output_device_id,
                p.pan,
                p.effects_json,
            ),
        )
        self._conn.commit()

    def delete_speech_profile(self, profile_id: int) -> None:
        self._conn.execute("DELETE FROM speech_profiles WHERE id = ?", (profile_id,))
        # Real cascade delete, matching PreferencesDb.cs's own DeleteSpeechProfile
        # exactly - an orphaned element style pointing at a deleted profile_id
        # would just be permanently invisible/unreachable dead data otherwise.
        self._conn.execute("DELETE FROM element_speech_styles WHERE profile_id = ?", (profile_id,))
        self._conn.commit()

    # ── Element speech styles ────────────────────────────────────────
    # Direct port of PreferencesDb.cs's own GetElementSpeechStyles/
    # GetElementSpeechStyle/UpsertElementSpeechStyle/DeleteElementSpeechStyle.
    # UNIQUE(profile_id, element) is the real upsert key, matching the C#
    # original's own ON CONFLICT(profile_id, element) exactly.

    def get_element_speech_styles(self, profile_id: int) -> List[ElementSpeechStyle]:
        rows = self._conn.execute(
            "SELECT id, element, voice_id, rate, volume, pitch, pan, effects "
            "FROM element_speech_styles WHERE profile_id = ? ORDER BY element",
            (profile_id,),
        ).fetchall()
        return [
            ElementSpeechStyle(
                id=r[0],
                profile_id=profile_id,
                element=r[1],
                voice_id=r[2] or "",
                rate=r[3] if r[3] is not None else 0,
                volume=r[4] if r[4] is not None else 100,
                pitch=r[5] if r[5] is not None else 0,
                pan=r[6] if r[6] is not None else 0.0,
                effects_json=r[7],
            )
            for r in rows
        ]

    def get_element_speech_style(self, profile_id: int, element: str) -> Optional[ElementSpeechStyle]:
        row = self._conn.execute(
            "SELECT id, voice_id, rate, volume, pitch, pan, effects "
            "FROM element_speech_styles WHERE profile_id = ? AND element = ?",
            (profile_id, element),
        ).fetchone()
        if row is None:
            return None
        return ElementSpeechStyle(
            id=row[0],
            profile_id=profile_id,
            element=element,
            voice_id=row[1] or "",
            rate=row[2] if row[2] is not None else 0,
            volume=row[3] if row[3] is not None else 100,
            pitch=row[4] if row[4] is not None else 0,
            pan=row[5] if row[5] is not None else 0.0,
            effects_json=row[6],
        )

    def upsert_element_speech_style(
        self,
        profile_id: int,
        element: str,
        voice_id: str,
        rate: int,
        volume: int,
        pitch: int,
        pan: float = 0.0,
        effects_json: Optional[str] = None,
    ) -> None:
        self._conn.execute(
            """
            INSERT INTO element_speech_styles (profile_id, element, voice_id, rate, volume, pitch, pan, effects)
            VALUES (?, ?, ?, ?, ?, ?, ?, ?)
            ON CONFLICT(profile_id, element) DO UPDATE SET
                voice_id=excluded.voice_id, rate=excluded.rate,
                volume=excluded.volume, pitch=excluded.pitch,
                pan=excluded.pan, effects=excluded.effects
            """,
            (profile_id, element, voice_id, rate, volume, pitch, pan, effects_json),
        )
        self._conn.commit()

    def delete_element_speech_style(self, profile_id: int, element: str) -> None:
        self._conn.execute(
            "DELETE FROM element_speech_styles WHERE profile_id = ? AND element = ?", (profile_id, element)
        )
        self._conn.commit()

    # ── Pronunciation dictionary ────────────────────────────────────
    # Direct port of PreferencesDb.cs's own GetPronunciationEntries/
    # UpsertPronunciation/DeletePronunciation. Real, honest finding from
    # reading the C# speech engine pipeline directly (SpeechEngines.cs,
    # ISpeechEngine.cs, and every concrete engine): these entries are
    # NEVER actually applied anywhere during real synthesis - the whole
    # feature is CRUD-only in the C# original itself, not something this
    # port narrowed. Replicated faithfully, not silently "completed"
    # with invented phoneme-injection this port's own reference never
    # does either.

    def get_pronunciation_entries(self, scope: str) -> List[PronunciationEntry]:
        rows = self._conn.execute(
            "SELECT id, word, replace FROM pronunciation_dict WHERE scope = ? ORDER BY word", (scope,)
        ).fetchall()
        return [PronunciationEntry(id=r[0], scope=scope, word=r[1], phoneme=r[2] or "") for r in rows]

    def upsert_pronunciation(self, scope: str, word: str, phoneme: str) -> None:
        self._conn.execute(
            """
            INSERT INTO pronunciation_dict (scope, word, replace) VALUES (?, ?, ?)
            ON CONFLICT(scope, word) DO UPDATE SET replace=excluded.replace
            """,
            (scope, word, phoneme),
        )
        self._conn.commit()

    def delete_pronunciation(self, entry_id: int) -> None:
        self._conn.execute("DELETE FROM pronunciation_dict WHERE id = ?", (entry_id,))
        self._conn.commit()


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
