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
    same field set including `effects_json` (a serialized
    `voice_effects.EffectSelection`, resolved against `effect_presets`
    via `effect_presets.resolve` at apply time). `id=0` means
    "not yet saved" (matches the C# original's own
    `new SpeechProfile(0, ...)` convention for a not-yet-persisted
    profile)."""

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
    """Started as a direct port of `PreferencesDb.cs`'s own
    `PronunciationEntry` record, then extended past the C# original per
    explicit user request: the C# original itself never applies these
    entries to real speech anywhere (CRUD-only there); this port's own
    `pronunciation.py` genuinely substitutes `word` with `replacement`
    before text reaches the synthesizer, and `whole_word`/`is_regex`/
    `match_begin`/`match_middle`/`match_end` control exactly where/how
    `word` must match (see `pronunciation.build_pattern`'s own doc
    comment for the precise regex semantics of each flag combination).
    `scope` is a free-form string matching one of SpeechSettingsDialog.
    xaml.cs's own real ScopeCombo values exactly ("global",
    "engine:SAPI5", "language:en-US", etc.) - not an enum, since the C#
    original itself never enforces one either."""

    id: int
    scope: str
    word: str
    replacement: str
    whole_word: bool = False
    is_regex: bool = False
    match_begin: bool = False
    match_middle: bool = False
    match_end: bool = False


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


@dataclass
class EffectPreset:
    """Direct port of `PreferencesDb.cs`'s own `EffectPreset` record - a
    named, editable parameter bundle for one of the 8 `EffectType`
    values (`effect_type` is the display name, e.g. "Reverb", matching
    `EffectTypeNames.DisplayName` exactly, not the enum). `params_json`
    is that effect's own params dataclass (see voice_effects.py)
    serialized via `voice_effects.params_to_json`."""

    id: int
    effect_type: str
    name: str
    params_json: str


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
                whole_word   INTEGER DEFAULT 0,
                is_regex     INTEGER DEFAULT 0,
                match_begin  INTEGER DEFAULT 0,
                match_middle INTEGER DEFAULT 0,
                match_end    INTEGER DEFAULT 0,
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
            CREATE TABLE IF NOT EXISTS effect_presets (
                id           INTEGER PRIMARY KEY AUTOINCREMENT,
                effect_type  TEXT NOT NULL,
                name         TEXT NOT NULL,
                params_json  TEXT NOT NULL,
                UNIQUE(effect_type, name)
            );
            """
        )
        self._conn.commit()
        # Idempotent migration for an existing pronunciation_dict table
        # created before whole_word/is_regex/match_begin/match_middle/
        # match_end existed - CREATE TABLE IF NOT EXISTS above only
        # covers a brand-new DB. Matches PreferencesDb.cs's own real
        # TryExecute ALTER COLUMN idiom (sqlite3 errors on a column that
        # already exists, safely ignored).
        for column in ("whole_word", "is_regex", "match_begin", "match_middle", "match_end"):
            try:
                self._conn.execute(f"ALTER TABLE pronunciation_dict ADD COLUMN {column} INTEGER DEFAULT 0")
            except sqlite3.OperationalError:
                pass
        self._conn.commit()
        self._seed_built_in_effect_presets()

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

    # ── Effect presets ───────────────────────────────────────────────
    # Direct port of PreferencesDb.cs's own GetEffectPresets/
    # GetEffectPreset/UpsertEffectPreset/DeleteEffectPreset. Speech
    # profiles/element styles reference these by name (see
    # voice_effects.EffectSelection) - the actual numeric parameters
    # always come from here, resolved fresh at apply time
    # (effect_presets.resolve), so editing a preset updates every
    # profile/style that references it immediately.

    def get_effect_presets(self, effect_type: str) -> List[EffectPreset]:
        rows = self._conn.execute(
            "SELECT id, name, params_json FROM effect_presets WHERE effect_type = ? ORDER BY name",
            (effect_type,),
        ).fetchall()
        return [EffectPreset(id=r[0], effect_type=effect_type, name=r[1], params_json=r[2]) for r in rows]

    def get_effect_preset(self, effect_type: str, name: str) -> Optional[EffectPreset]:
        row = self._conn.execute(
            "SELECT id, params_json FROM effect_presets WHERE effect_type = ? AND name = ?",
            (effect_type, name),
        ).fetchone()
        if row is None:
            return None
        return EffectPreset(id=row[0], effect_type=effect_type, name=name, params_json=row[1])

    def upsert_effect_preset(self, effect_type: str, name: str, params_json: str) -> None:
        self._conn.execute(
            """
            INSERT INTO effect_presets (effect_type, name, params_json) VALUES (?, ?, ?)
            ON CONFLICT(effect_type, name) DO UPDATE SET params_json=excluded.params_json
            """,
            (effect_type, name, params_json),
        )
        self._conn.commit()

    def delete_effect_preset(self, effect_type: str, name: str) -> None:
        self._conn.execute("DELETE FROM effect_presets WHERE effect_type = ? AND name = ?", (effect_type, name))
        self._conn.commit()

    def _seed_built_in_effect_presets(self) -> None:
        """Seeds a starter set of named presets per effect type on first
        run only (checked per effect type, so a user who deletes every
        preset of one type doesn't get it silently re-seeded on next
        launch, but a NEW effect type added later still gets its own
        starter presets even on an existing install) - direct port of
        PreferencesDb.cs's own SeedBuiltInEffectPresets, same preset
        names/values."""

        def seed(effect_type: str, *presets: tuple) -> None:
            count = self._conn.execute(
                "SELECT COUNT(*) FROM effect_presets WHERE effect_type = ?", (effect_type,)
            ).fetchone()[0]
            if count > 0:
                return
            for name, params_json in presets:
                self.upsert_effect_preset(effect_type, name, params_json)

        seed(
            "Reverb",
            ("Small Room", '{"Mix":0.22,"RoomSize":0.30}'),
            ("Large Room", '{"Mix":0.32,"RoomSize":0.55}'),
            ("Hall", '{"Mix":0.42,"RoomSize":0.72}'),
            ("Church", '{"Mix":0.55,"RoomSize":0.85}'),
            ("Stadium", '{"Mix":0.65,"RoomSize":0.97}'),
        )
        seed(
            "Echo",
            ("Slapback", '{"DelayMs":90,"Feedback":0.15,"Mix":0.30}'),
            ("Medium Delay", '{"DelayMs":300,"Feedback":0.35,"Mix":0.35}'),
            ("Long Delay", '{"DelayMs":600,"Feedback":0.45,"Mix":0.40}'),
        )
        seed(
            "Compression",
            ("Gentle", '{"ThresholdDb":-12,"Ratio":2}'),
            ("Broadcast", '{"ThresholdDb":-20,"Ratio":4}'),
            ("Heavy", '{"ThresholdDb":-30,"Ratio":8}'),
        )
        seed(
            "Chorus",
            ("Subtle", '{"Mix":0.20,"DepthMs":3,"RateHz":0.8,"Feedback":0.10}'),
            ("Lush", '{"Mix":0.50,"DepthMs":6,"RateHz":1.5,"Feedback":0.25}'),
        )
        seed(
            "Distortion",
            ("Warm Drive", '{"GainDb":6,"Edge":30}'),
            ("Heavy Fuzz", '{"GainDb":18,"Edge":80}'),
        )
        seed(
            "Flanger",
            ("Subtle Sweep", '{"Mix":0.30,"DepthMs":2,"RateHz":0.30,"Feedback":0.20}'),
            ("Jet Plane", '{"Mix":0.60,"DepthMs":5,"RateHz":0.15,"Feedback":0.70}'),
        )
        seed(
            "Gargle",
            ("Robot", '{"RateHz":20,"SquareWave":true}'),
            ("Underwater", '{"RateHz":5,"SquareWave":false}'),
        )
        seed(
            "Equalizer",
            ("Flat", '{"BassDb":0,"MidDb":0,"TrebleDb":0}'),
            ("Bass Boost", '{"BassDb":8,"MidDb":0,"TrebleDb":0}'),
            ("Treble Boost", '{"BassDb":0,"MidDb":0,"TrebleDb":8}'),
            ("Telephone", '{"BassDb":-12,"MidDb":6,"TrebleDb":-12}'),
            ("Warm", '{"BassDb":3,"MidDb":0,"TrebleDb":-3}'),
        )

    # ── Pronunciation dictionary ────────────────────────────────────
    # Started as a direct port of PreferencesDb.cs's own
    # GetPronunciationEntries/UpsertPronunciation/DeletePronunciation.
    # Real, honest finding from reading the C# speech engine pipeline
    # directly (SpeechEngines.cs, ISpeechEngine.cs, every concrete
    # engine): entries were NEVER actually applied anywhere during real
    # synthesis in the C# original - CRUD-only there. Per explicit user
    # request, this port now goes further: word/whole-word/regex/match-
    # position fields (see PronunciationEntry's own doc comment) and
    # pronunciation.py's real text substitution, genuinely wired into
    # Read All/Read from Cursor - see scanmaster_bridge.py's
    # _build_pronunciation_transform.

    def get_pronunciation_entries(self, scope: str) -> List[PronunciationEntry]:
        rows = self._conn.execute(
            "SELECT id, word, replace, whole_word, is_regex, match_begin, match_middle, match_end "
            "FROM pronunciation_dict WHERE scope = ? ORDER BY word",
            (scope,),
        ).fetchall()
        return [
            PronunciationEntry(
                id=r[0],
                scope=scope,
                word=r[1],
                replacement=r[2] or "",
                whole_word=bool(r[3]),
                is_regex=bool(r[4]),
                match_begin=bool(r[5]),
                match_middle=bool(r[6]),
                match_end=bool(r[7]),
            )
            for r in rows
        ]

    def upsert_pronunciation(
        self,
        scope: str,
        word: str,
        replacement: str,
        whole_word: bool = False,
        is_regex: bool = False,
        match_begin: bool = False,
        match_middle: bool = False,
        match_end: bool = False,
    ) -> None:
        self._conn.execute(
            """
            INSERT INTO pronunciation_dict
                (scope, word, replace, whole_word, is_regex, match_begin, match_middle, match_end)
            VALUES (?, ?, ?, ?, ?, ?, ?, ?)
            ON CONFLICT(scope, word) DO UPDATE SET
                replace=excluded.replace, whole_word=excluded.whole_word, is_regex=excluded.is_regex,
                match_begin=excluded.match_begin, match_middle=excluded.match_middle, match_end=excluded.match_end
            """,
            (
                scope, word, replacement,
                1 if whole_word else 0, 1 if is_regex else 0,
                1 if match_begin else 0, 1 if match_middle else 0, 1 if match_end else 0,
            ),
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
