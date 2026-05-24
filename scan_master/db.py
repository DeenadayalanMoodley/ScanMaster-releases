"""Scan Master SQLite3 database layer.

All user preferences, styles, keyboard profiles, speech profiles,
autocorrect rules, pronunciation dictionaries, and recent files are
stored in ``preferences.db`` next to the executable.  This replaces the
old ``wx.FileConfig`` / ``scan_master.ini`` approach.

Usage::

    from scan_master.db import init_db, get_db

    # At app startup (call once):
    init_db(db_path)          # creates/opens preferences.db

    # Anywhere in the app:
    db = get_db()
    db.set_setting("window.x", "100")
    x = db.get_setting("window.x", "0")
"""

from __future__ import annotations

import json
import sqlite3
import threading
from pathlib import Path
from typing import Any


# ---------------------------------------------------------------------------
# Module-level singleton
# ---------------------------------------------------------------------------

_db: "DBManager | None" = None
_lock = threading.Lock()


def init_db(db_path: str | Path) -> "DBManager":
    """Initialise (or open) the database at *db_path*.

    Call once at application startup before calling :func:`get_db`.
    Returns the singleton :class:`DBManager`.
    """
    global _db
    with _lock:
        if _db is None:
            _db = DBManager(str(db_path))
    return _db


def get_db() -> "DBManager":
    """Return the singleton :class:`DBManager`.

    :func:`init_db` must have been called first.
    """
    if _db is None:
        raise RuntimeError("Database not initialised — call init_db() first.")
    return _db


# ---------------------------------------------------------------------------
# Schema
# ---------------------------------------------------------------------------

_SCHEMA = """
PRAGMA journal_mode=WAL;
PRAGMA foreign_keys=ON;

CREATE TABLE IF NOT EXISTS settings (
    key   TEXT PRIMARY KEY,
    value TEXT
);

CREATE TABLE IF NOT EXISTS styles (
    name       TEXT PRIMARY KEY,
    font_face  TEXT    NOT NULL DEFAULT 'Times New Roman',
    font_size  INTEGER NOT NULL DEFAULT 12,
    bold       INTEGER NOT NULL DEFAULT 0,
    italic     INTEGER NOT NULL DEFAULT 0,
    underline  INTEGER NOT NULL DEFAULT 0,
    alignment  INTEGER NOT NULL DEFAULT 1,
    is_builtin INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS keyboard_profiles (
    id        INTEGER PRIMARY KEY AUTOINCREMENT,
    name      TEXT UNIQUE NOT NULL,
    is_active INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS keyboard_bindings (
    id           INTEGER PRIMARY KEY AUTOINCREMENT,
    profile_id   INTEGER NOT NULL REFERENCES keyboard_profiles(id) ON DELETE CASCADE,
    feature_name TEXT    NOT NULL,
    key_chord    TEXT    NOT NULL,
    UNIQUE(profile_id, feature_name)
);

CREATE TABLE IF NOT EXISTS speech_profiles (
    id               INTEGER PRIMARY KEY AUTOINCREMENT,
    name             TEXT UNIQUE NOT NULL,
    engine_name      TEXT NOT NULL DEFAULT 'SAPI5',
    language         TEXT NOT NULL DEFAULT 'en-US',
    voice_id         TEXT NOT NULL DEFAULT '',
    rate             INTEGER NOT NULL DEFAULT 0,
    pitch            INTEGER NOT NULL DEFAULT 0,
    volume           INTEGER NOT NULL DEFAULT 100,
    pause_sentence   INTEGER NOT NULL DEFAULT 300,
    pause_paragraph  INTEGER NOT NULL DEFAULT 600,
    is_active        INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS pronunciation_dict (
    id      INTEGER PRIMARY KEY AUTOINCREMENT,
    scope   TEXT NOT NULL,
    word    TEXT NOT NULL,
    phoneme TEXT NOT NULL,
    UNIQUE(scope, word)
);

CREATE TABLE IF NOT EXISTS autocorrect (
    id             INTEGER PRIMARY KEY AUTOINCREMENT,
    trigger_text   TEXT UNIQUE NOT NULL,
    replacement    TEXT NOT NULL,
    apply_on_space INTEGER NOT NULL DEFAULT 1,
    enabled        INTEGER NOT NULL DEFAULT 1
);

CREATE TABLE IF NOT EXISTS languages (
    bcp47_tag      TEXT PRIMARY KEY,
    display_name   TEXT NOT NULL,
    tesseract_lang TEXT NOT NULL DEFAULT '',
    hunspell_lang  TEXT NOT NULL DEFAULT '',
    sapi_lang      TEXT NOT NULL DEFAULT '',
    is_installed   INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS document_languages (
    document_path TEXT NOT NULL,
    bcp47_tag     TEXT NOT NULL REFERENCES languages(bcp47_tag) ON DELETE CASCADE,
    is_primary    INTEGER NOT NULL DEFAULT 0,
    UNIQUE(document_path, bcp47_tag)
);

CREATE TABLE IF NOT EXISTS recent_files (
    id          INTEGER PRIMARY KEY AUTOINCREMENT,
    path        TEXT UNIQUE NOT NULL,
    last_opened TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS bookmarks (
    id        INTEGER PRIMARY KEY AUTOINCREMENT,
    doc_path  TEXT    NOT NULL,
    page_idx  INTEGER NOT NULL DEFAULT 0,
    char_pos  INTEGER NOT NULL DEFAULT 0,
    name      TEXT    NOT NULL,
    UNIQUE(doc_path, name)
);

CREATE TABLE IF NOT EXISTS notes (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    doc_path   TEXT    NOT NULL,
    page_idx   INTEGER NOT NULL DEFAULT 0,
    char_pos   INTEGER NOT NULL DEFAULT 0,
    title      TEXT    NOT NULL DEFAULT '',
    content    TEXT    NOT NULL DEFAULT '',
    created_at TEXT    NOT NULL
);

CREATE TABLE IF NOT EXISTS comments (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    doc_path   TEXT    NOT NULL,
    page_idx   INTEGER NOT NULL DEFAULT 0,
    sel_start  INTEGER NOT NULL DEFAULT 0,
    sel_end    INTEGER NOT NULL DEFAULT 0,
    author     TEXT    NOT NULL DEFAULT '',
    content    TEXT    NOT NULL DEFAULT '',
    created_at TEXT    NOT NULL
);

CREATE TABLE IF NOT EXISTS clips (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    name       TEXT NOT NULL UNIQUE,
    content    TEXT NOT NULL DEFAULT '',
    created_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS element_speech_styles (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    profile_id INTEGER NOT NULL REFERENCES speech_profiles(id) ON DELETE CASCADE,
    element    TEXT    NOT NULL,
    voice_id   TEXT    NOT NULL DEFAULT '',
    rate       INTEGER NOT NULL DEFAULT 0,
    volume     INTEGER NOT NULL DEFAULT 100,
    pitch      INTEGER NOT NULL DEFAULT 0,
    UNIQUE(profile_id, element)
);
"""

# ---------------------------------------------------------------------------
# Seed data
# ---------------------------------------------------------------------------

_BUILTIN_STYLES: list[dict] = [
    {"name": "Normal",    "font_face": "Times New Roman", "font_size": 12,
     "bold": 0, "italic": 0, "underline": 0, "alignment": 1},
    {"name": "Heading 1", "font_face": "Arial",           "font_size": 24,
     "bold": 1, "italic": 0, "underline": 0, "alignment": 1},
    {"name": "Heading 2", "font_face": "Arial",           "font_size": 20,
     "bold": 1, "italic": 0, "underline": 0, "alignment": 1},
    {"name": "Heading 3", "font_face": "Arial",           "font_size": 16,
     "bold": 1, "italic": 0, "underline": 0, "alignment": 1},
    {"name": "Heading 4", "font_face": "Arial",           "font_size": 14,
     "bold": 1, "italic": 1, "underline": 0, "alignment": 1},
    {"name": "Heading 5", "font_face": "Arial",           "font_size": 12,
     "bold": 1, "italic": 0, "underline": 0, "alignment": 1},
    {"name": "Heading 6", "font_face": "Arial",           "font_size": 10,
     "bold": 1, "italic": 0, "underline": 0, "alignment": 1},
    {"name": "Quote",     "font_face": "Times New Roman", "font_size": 12,
     "bold": 0, "italic": 1, "underline": 0, "alignment": 1},
    {"name": "Code",      "font_face": "Courier New",     "font_size": 10,
     "bold": 0, "italic": 0, "underline": 0, "alignment": 1},
    {"name": "Header",    "font_face": "Arial",           "font_size": 10,
     "bold": 0, "italic": 0, "underline": 0, "alignment": 1},
    {"name": "Footer",    "font_face": "Arial",           "font_size": 10,
     "bold": 0, "italic": 0, "underline": 0, "alignment": 1},
]

_BUILTIN_NAMES: frozenset[str] = frozenset(s["name"] for s in _BUILTIN_STYLES)

_SEED_LANGUAGES: list[dict] = [
    {"bcp47_tag": "en-US", "display_name": "English (United States)",
     "tesseract_lang": "eng", "hunspell_lang": "en_US", "sapi_lang": "409"},
    {"bcp47_tag": "en-GB", "display_name": "English (United Kingdom)",
     "tesseract_lang": "eng", "hunspell_lang": "en_GB", "sapi_lang": "809"},
    {"bcp47_tag": "af-ZA", "display_name": "Afrikaans",
     "tesseract_lang": "afr", "hunspell_lang": "af_ZA", "sapi_lang": "436"},
    {"bcp47_tag": "fr-FR", "display_name": "French (France)",
     "tesseract_lang": "fra", "hunspell_lang": "fr_FR", "sapi_lang": "40C"},
    {"bcp47_tag": "de-DE", "display_name": "German (Germany)",
     "tesseract_lang": "deu", "hunspell_lang": "de_DE", "sapi_lang": "407"},
    {"bcp47_tag": "es-ES", "display_name": "Spanish (Spain)",
     "tesseract_lang": "spa", "hunspell_lang": "es_ES", "sapi_lang": "C0A"},
    {"bcp47_tag": "pt-PT", "display_name": "Portuguese (Portugal)",
     "tesseract_lang": "por", "hunspell_lang": "pt_PT", "sapi_lang": "816"},
    {"bcp47_tag": "nl-NL", "display_name": "Dutch (Netherlands)",
     "tesseract_lang": "nld", "hunspell_lang": "nl_NL", "sapi_lang": "413"},
    {"bcp47_tag": "it-IT", "display_name": "Italian (Italy)",
     "tesseract_lang": "ita", "hunspell_lang": "it_IT", "sapi_lang": "410"},
    {"bcp47_tag": "zh-CN", "display_name": "Chinese (Simplified)",
     "tesseract_lang": "chi_sim", "hunspell_lang": "zh_CN", "sapi_lang": "804"},
    {"bcp47_tag": "ar-SA", "display_name": "Arabic",
     "tesseract_lang": "ara", "hunspell_lang": "ar", "sapi_lang": "401"},
]

_DEFAULT_PROFILE_NAME = "Default"


# ---------------------------------------------------------------------------
# DBManager
# ---------------------------------------------------------------------------

class DBManager:
    """Manages the Scan Master SQLite3 preferences database.

    Thread-safe for single-writer / multi-reader patterns.  All public
    methods acquire an internal lock so background threads (e.g. dictionary
    downloads, OCR) can safely call them without corrupting the database.
    """

    def __init__(self, db_path: str) -> None:
        self._path = db_path
        self._lock = threading.Lock()
        self._conn = sqlite3.connect(
            db_path,
            check_same_thread=False,
            isolation_level=None,   # autocommit; we use explicit transactions
        )
        self._conn.row_factory = sqlite3.Row
        self._apply_schema()
        self._seed_defaults()

    # ------------------------------------------------------------------
    # Internal helpers
    # ------------------------------------------------------------------

    def _execute(self, sql: str, params: tuple = ()) -> sqlite3.Cursor:
        with self._lock:
            return self._conn.execute(sql, params)

    def _executemany(self, sql: str, params_list) -> None:
        with self._lock:
            self._conn.executemany(sql, params_list)

    def _apply_schema(self) -> None:
        with self._lock:
            self._conn.executescript(_SCHEMA)

    def _seed_defaults(self) -> None:
        """Insert seed data only if the tables are empty (first run)."""
        # Builtin styles
        row = self._conn.execute(
            "SELECT COUNT(*) FROM styles WHERE is_builtin=1"
        ).fetchone()
        if row[0] == 0:
            self._conn.executemany(
                """INSERT OR IGNORE INTO styles
                   (name, font_face, font_size, bold, italic, underline, alignment, is_builtin)
                   VALUES (:name,:font_face,:font_size,:bold,:italic,:underline,:alignment,1)""",
                _BUILTIN_STYLES,
            )

        # Languages
        row = self._conn.execute("SELECT COUNT(*) FROM languages").fetchone()
        if row[0] == 0:
            self._conn.executemany(
                """INSERT OR IGNORE INTO languages
                   (bcp47_tag, display_name, tesseract_lang, hunspell_lang, sapi_lang)
                   VALUES
                   (:bcp47_tag,:display_name,:tesseract_lang,:hunspell_lang,:sapi_lang)""",
                _SEED_LANGUAGES,
            )

        # Default keyboard profile
        row = self._conn.execute(
            "SELECT COUNT(*) FROM keyboard_profiles"
        ).fetchone()
        if row[0] == 0:
            self._conn.execute(
                "INSERT INTO keyboard_profiles (name, is_active) VALUES (?, 1)",
                (_DEFAULT_PROFILE_NAME,),
            )

        # Default speech profile
        row = self._conn.execute(
            "SELECT COUNT(*) FROM speech_profiles"
        ).fetchone()
        if row[0] == 0:
            self._conn.execute(
                """INSERT INTO speech_profiles
                   (name, engine_name, language, is_active)
                   VALUES (?, 'SAPI5', 'en-US', 1)""",
                ("Default",),
            )

    # ------------------------------------------------------------------
    # Settings (key-value)
    # ------------------------------------------------------------------

    def get_setting(self, key: str, default: str | None = None) -> str | None:
        """Return the stored string value for *key*, or *default*."""
        row = self._execute(
            "SELECT value FROM settings WHERE key=?", (key,)
        ).fetchone()
        return row["value"] if row else default

    def set_setting(self, key: str, value: Any) -> None:
        """Upsert *key* → *value* in the settings table."""
        self._execute(
            "INSERT OR REPLACE INTO settings (key, value) VALUES (?, ?)",
            (key, str(value)),
        )

    def get_setting_int(self, key: str, default: int = 0) -> int:
        v = self.get_setting(key)
        try:
            return int(v) if v is not None else default
        except (ValueError, TypeError):
            return default

    def get_setting_bool(self, key: str, default: bool = False) -> bool:
        return bool(self.get_setting_int(key, int(default)))

    # ------------------------------------------------------------------
    # Styles
    # ------------------------------------------------------------------

    def get_all_styles(self) -> list[dict]:
        """Return all styles (built-in first, then user alphabetically)."""
        rows = self._execute(
            "SELECT * FROM styles ORDER BY is_builtin DESC, name"
        ).fetchall()
        return [dict(r) for r in rows]

    def get_style(self, name: str) -> dict | None:
        row = self._execute(
            "SELECT * FROM styles WHERE name=?", (name,)
        ).fetchone()
        return dict(row) if row else None

    def upsert_style(self, style: dict) -> None:
        """Insert or update a style.  Built-in flag is preserved for existing rows."""
        self._execute(
            """INSERT INTO styles
               (name, font_face, font_size, bold, italic, underline, alignment, is_builtin)
               VALUES (:name,:font_face,:font_size,:bold,:italic,:underline,:alignment,:is_builtin)
               ON CONFLICT(name) DO UPDATE SET
                 font_face  = excluded.font_face,
                 font_size  = excluded.font_size,
                 bold       = excluded.bold,
                 italic     = excluded.italic,
                 underline  = excluded.underline,
                 alignment  = excluded.alignment""",
            {
                "name":       style.get("name", ""),
                "font_face":  style.get("font_face", "Times New Roman"),
                "font_size":  style.get("font_size", 12),
                "bold":       int(bool(style.get("bold", False))),
                "italic":     int(bool(style.get("italic", False))),
                "underline":  int(bool(style.get("underline", False))),
                "alignment":  style.get("alignment", 1),
                "is_builtin": int(bool(style.get("is_builtin", False))),
            },
        )

    def delete_style(self, name: str) -> None:
        """Delete a user style.  Built-in styles are not deleted."""
        if name in _BUILTIN_NAMES:
            return
        self._execute(
            "DELETE FROM styles WHERE name=? AND is_builtin=0", (name,)
        )

    def get_builtin_names(self) -> frozenset[str]:
        return _BUILTIN_NAMES

    # ------------------------------------------------------------------
    # Keyboard profiles
    # ------------------------------------------------------------------

    def get_keyboard_profiles(self) -> list[dict]:
        rows = self._execute(
            "SELECT * FROM keyboard_profiles ORDER BY name"
        ).fetchall()
        return [dict(r) for r in rows]

    def get_active_keyboard_profile(self) -> dict | None:
        row = self._execute(
            "SELECT * FROM keyboard_profiles WHERE is_active=1 LIMIT 1"
        ).fetchone()
        return dict(row) if row else None

    def create_keyboard_profile(self, name: str) -> int:
        cur = self._execute(
            "INSERT INTO keyboard_profiles (name, is_active) VALUES (?, 0)", (name,)
        )
        return cur.lastrowid

    def rename_keyboard_profile(self, profile_id: int, new_name: str) -> None:
        self._execute(
            "UPDATE keyboard_profiles SET name=? WHERE id=?", (new_name, profile_id)
        )

    def delete_keyboard_profile(self, profile_id: int) -> None:
        self._execute(
            "DELETE FROM keyboard_profiles WHERE id=? AND name != ?",
            (profile_id, _DEFAULT_PROFILE_NAME),
        )

    def set_active_keyboard_profile(self, profile_id: int) -> None:
        with self._lock:
            self._conn.execute("UPDATE keyboard_profiles SET is_active=0")
            self._conn.execute(
                "UPDATE keyboard_profiles SET is_active=1 WHERE id=?", (profile_id,)
            )

    # ------------------------------------------------------------------
    # Keyboard bindings
    # ------------------------------------------------------------------

    def get_bindings(self, profile_id: int) -> dict[str, str]:
        """Return {feature_name: key_chord} for *profile_id*."""
        rows = self._execute(
            "SELECT feature_name, key_chord FROM keyboard_bindings WHERE profile_id=?",
            (profile_id,),
        ).fetchall()
        return {r["feature_name"]: r["key_chord"] for r in rows}

    def set_binding(self, profile_id: int, feature_name: str, key_chord: str) -> None:
        self._execute(
            """INSERT INTO keyboard_bindings (profile_id, feature_name, key_chord)
               VALUES (?, ?, ?)
               ON CONFLICT(profile_id, feature_name) DO UPDATE SET key_chord=excluded.key_chord""",
            (profile_id, feature_name, key_chord),
        )

    def delete_binding(self, profile_id: int, feature_name: str) -> None:
        self._execute(
            "DELETE FROM keyboard_bindings WHERE profile_id=? AND feature_name=?",
            (profile_id, feature_name),
        )

    def copy_bindings(self, src_profile_id: int, dst_profile_id: int) -> None:
        """Copy all bindings from source profile to destination profile."""
        rows = self._execute(
            "SELECT feature_name, key_chord FROM keyboard_bindings WHERE profile_id=?",
            (src_profile_id,),
        ).fetchall()
        self._executemany(
            """INSERT OR REPLACE INTO keyboard_bindings
               (profile_id, feature_name, key_chord) VALUES (?, ?, ?)""",
            [(dst_profile_id, r["feature_name"], r["key_chord"]) for r in rows],
        )

    # ------------------------------------------------------------------
    # Speech profiles
    # ------------------------------------------------------------------

    def get_speech_profiles(self) -> list[dict]:
        rows = self._execute(
            "SELECT * FROM speech_profiles ORDER BY name"
        ).fetchall()
        return [dict(r) for r in rows]

    def get_active_speech_profile(self) -> dict | None:
        row = self._execute(
            "SELECT * FROM speech_profiles WHERE is_active=1 LIMIT 1"
        ).fetchone()
        return dict(row) if row else None

    def upsert_speech_profile(self, profile: dict) -> int:
        cur = self._execute(
            """INSERT INTO speech_profiles
               (name, engine_name, language, voice_id, rate, pitch, volume,
                pause_sentence, pause_paragraph, is_active)
               VALUES (:name,:engine_name,:language,:voice_id,:rate,:pitch,:volume,
                       :pause_sentence,:pause_paragraph,:is_active)
               ON CONFLICT(name) DO UPDATE SET
                 engine_name     = excluded.engine_name,
                 language        = excluded.language,
                 voice_id        = excluded.voice_id,
                 rate            = excluded.rate,
                 pitch           = excluded.pitch,
                 volume          = excluded.volume,
                 pause_sentence  = excluded.pause_sentence,
                 pause_paragraph = excluded.pause_paragraph,
                 is_active       = excluded.is_active""",
            {
                "name":            profile.get("name", "Default"),
                "engine_name":     profile.get("engine_name", "SAPI5"),
                "language":        profile.get("language", "en-US"),
                "voice_id":        profile.get("voice_id", ""),
                "rate":            profile.get("rate", 0),
                "pitch":           profile.get("pitch", 0),
                "volume":          profile.get("volume", 100),
                "pause_sentence":  profile.get("pause_sentence", 300),
                "pause_paragraph": profile.get("pause_paragraph", 600),
                "is_active":       int(bool(profile.get("is_active", 0))),
            },
        )
        return cur.lastrowid

    def delete_speech_profile(self, profile_id: int) -> None:
        self._execute(
            "DELETE FROM speech_profiles WHERE id=? AND name != 'Default'",
            (profile_id,),
        )

    def set_active_speech_profile(self, profile_id: int) -> None:
        with self._lock:
            self._conn.execute("UPDATE speech_profiles SET is_active=0")
            self._conn.execute(
                "UPDATE speech_profiles SET is_active=1 WHERE id=?", (profile_id,)
            )

    # ------------------------------------------------------------------
    # Pronunciation dictionaries
    # ------------------------------------------------------------------

    def get_pronunciation_entries(self, scope: str) -> list[dict]:
        """Return all entries for the given *scope*."""
        rows = self._execute(
            "SELECT * FROM pronunciation_dict WHERE scope=? ORDER BY word",
            (scope,),
        ).fetchall()
        return [dict(r) for r in rows]

    def get_all_pronunciation_entries(self) -> list[dict]:
        rows = self._execute(
            "SELECT * FROM pronunciation_dict ORDER BY scope, word"
        ).fetchall()
        return [dict(r) for r in rows]

    def upsert_pronunciation(self, scope: str, word: str, phoneme: str) -> None:
        self._execute(
            """INSERT INTO pronunciation_dict (scope, word, phoneme) VALUES (?, ?, ?)
               ON CONFLICT(scope, word) DO UPDATE SET phoneme=excluded.phoneme""",
            (scope, word, phoneme),
        )

    def delete_pronunciation(self, entry_id: int) -> None:
        self._execute(
            "DELETE FROM pronunciation_dict WHERE id=?", (entry_id,)
        )

    def build_pronunciation_map(self, scope_chain: list[str]) -> dict[str, str]:
        """Return word→phoneme mapping applying scopes in priority order.

        Later scopes in *scope_chain* override earlier ones.
        Typical chain: ["global", "engine:SAPI5", "language:en-US", "voice:<id>"]
        """
        result: dict[str, str] = {}
        for scope in scope_chain:
            for entry in self.get_pronunciation_entries(scope):
                result[entry["word"].lower()] = entry["phoneme"]
        return result

    # ------------------------------------------------------------------
    # Autocorrect
    # ------------------------------------------------------------------

    def get_autocorrect_rules(self) -> list[dict]:
        rows = self._execute(
            "SELECT * FROM autocorrect WHERE enabled=1 ORDER BY trigger_text"
        ).fetchall()
        return [dict(r) for r in rows]

    def get_all_autocorrect_rules(self) -> list[dict]:
        rows = self._execute(
            "SELECT * FROM autocorrect ORDER BY trigger_text"
        ).fetchall()
        return [dict(r) for r in rows]

    def upsert_autocorrect(
        self,
        trigger: str,
        replacement: str,
        apply_on_space: bool = True,
        enabled: bool = True,
    ) -> None:
        self._execute(
            """INSERT INTO autocorrect (trigger_text, replacement, apply_on_space, enabled)
               VALUES (?, ?, ?, ?)
               ON CONFLICT(trigger_text) DO UPDATE SET
                 replacement    = excluded.replacement,
                 apply_on_space = excluded.apply_on_space,
                 enabled        = excluded.enabled""",
            (trigger, replacement, int(apply_on_space), int(enabled)),
        )

    def delete_autocorrect(self, rule_id: int) -> None:
        self._execute("DELETE FROM autocorrect WHERE id=?", (rule_id,))

    def set_autocorrect_enabled(self, rule_id: int, enabled: bool) -> None:
        self._execute(
            "UPDATE autocorrect SET enabled=? WHERE id=?", (int(enabled), rule_id)
        )

    # ------------------------------------------------------------------
    # Languages
    # ------------------------------------------------------------------

    def get_languages(self) -> list[dict]:
        rows = self._execute(
            "SELECT * FROM languages ORDER BY display_name"
        ).fetchall()
        return [dict(r) for r in rows]

    def get_language(self, bcp47_tag: str) -> dict | None:
        row = self._execute(
            "SELECT * FROM languages WHERE bcp47_tag=?", (bcp47_tag,)
        ).fetchone()
        return dict(row) if row else None

    def get_installed_languages(self) -> list[dict]:
        rows = self._execute(
            "SELECT * FROM languages WHERE is_installed=1 ORDER BY display_name"
        ).fetchall()
        return [dict(r) for r in rows]

    def set_language_installed(self, bcp47_tag: str, installed: bool) -> None:
        self._execute(
            "UPDATE languages SET is_installed=? WHERE bcp47_tag=?",
            (int(installed), bcp47_tag),
        )

    def add_language(
        self,
        bcp47_tag: str,
        display_name: str,
        tesseract_lang: str = "",
        hunspell_lang: str = "",
        sapi_lang: str = "",
    ) -> None:
        self._execute(
            """INSERT OR IGNORE INTO languages
               (bcp47_tag, display_name, tesseract_lang, hunspell_lang, sapi_lang)
               VALUES (?, ?, ?, ?, ?)""",
            (bcp47_tag, display_name, tesseract_lang, hunspell_lang, sapi_lang),
        )

    # ------------------------------------------------------------------
    # Document languages
    # ------------------------------------------------------------------

    def get_document_languages(self, document_path: str) -> list[dict]:
        rows = self._execute(
            """SELECT dl.*, l.display_name FROM document_languages dl
               JOIN languages l ON l.bcp47_tag = dl.bcp47_tag
               WHERE dl.document_path=?""",
            (document_path,),
        ).fetchall()
        return [dict(r) for r in rows]

    def set_document_primary_language(self, document_path: str, bcp47_tag: str) -> None:
        with self._lock:
            self._conn.execute(
                "UPDATE document_languages SET is_primary=0 WHERE document_path=?",
                (document_path,),
            )
            self._conn.execute(
                """INSERT INTO document_languages (document_path, bcp47_tag, is_primary)
                   VALUES (?, ?, 1)
                   ON CONFLICT(document_path, bcp47_tag) DO UPDATE SET is_primary=1""",
                (document_path, bcp47_tag),
            )

    def add_document_language(self, document_path: str, bcp47_tag: str) -> None:
        self._execute(
            """INSERT OR IGNORE INTO document_languages
               (document_path, bcp47_tag, is_primary) VALUES (?, ?, 0)""",
            (document_path, bcp47_tag),
        )

    def remove_document_language(self, document_path: str, bcp47_tag: str) -> None:
        self._execute(
            "DELETE FROM document_languages WHERE document_path=? AND bcp47_tag=?",
            (document_path, bcp47_tag),
        )

    # ------------------------------------------------------------------
    # Recent files
    # ------------------------------------------------------------------

    MAX_RECENT = 20

    def add_recent_file(self, path: str) -> None:
        from datetime import datetime, timezone
        ts = datetime.now(timezone.utc).isoformat()
        with self._lock:
            self._conn.execute(
                """INSERT INTO recent_files (path, last_opened) VALUES (?, ?)
                   ON CONFLICT(path) DO UPDATE SET last_opened=excluded.last_opened""",
                (path, ts),
            )
            # Trim to MAX_RECENT most recent
            self._conn.execute(
                """DELETE FROM recent_files WHERE id NOT IN (
                       SELECT id FROM recent_files ORDER BY last_opened DESC LIMIT ?
                   )""",
                (self.MAX_RECENT,),
            )

    def get_recent_files(self) -> list[str]:
        rows = self._execute(
            "SELECT path FROM recent_files ORDER BY last_opened DESC"
        ).fetchall()
        return [r["path"] for r in rows]

    def remove_recent_file(self, path: str) -> None:
        self._execute("DELETE FROM recent_files WHERE path=?", (path,))

    def clear_recent_files(self) -> None:
        self._execute("DELETE FROM recent_files")

    # ------------------------------------------------------------------
    # Migration from scan_master.ini (wx.FileConfig)
    # ------------------------------------------------------------------

    def migrate_from_ini(self, ini_path: str) -> bool:
        """Import settings from a legacy ``scan_master.ini`` file.

        Returns ``True`` if migration was performed, ``False`` if the file
        was not found or was already migrated.  Safe to call multiple times
        (idempotent).
        """
        if not Path(ini_path).exists():
            return False
        if self.get_setting("_migrated_from_ini") == "1":
            return False

        try:
            import configparser
            cfg = configparser.ConfigParser()
            cfg.read(ini_path, encoding="utf-8")

            # Window geometry
            if cfg.has_section("Window"):
                for key in ("x", "y", "width", "height", "maximised"):
                    if cfg.has_option("Window", key):
                        self.set_setting(f"window.{key}", cfg["Window"][key])

            # View preferences
            if cfg.has_section("View"):
                for key in ("standardtoolbar", "formattingtoolbar", "statusbar"):
                    if cfg.has_option("View", key):
                        self.set_setting(f"view.{key}", cfg["View"][key])

            # User styles (JSON blob)
            if cfg.has_section("Styles") and cfg.has_option("Styles", "userstyles"):
                raw = cfg["Styles"]["userstyles"]
                try:
                    styles = json.loads(raw)
                    for s in styles:
                        name = s.get("name", "").strip()
                        if name and name not in _BUILTIN_NAMES:
                            self.upsert_style({**s, "is_builtin": False})
                except (json.JSONDecodeError, TypeError):
                    pass

            # Recent files
            if cfg.has_section("FileHistory"):
                for i in range(20):
                    key = f"file{i}"
                    if cfg.has_option("FileHistory", key):
                        p = cfg["FileHistory"][key]
                        if p and Path(p).exists():
                            self.add_recent_file(p)

            self.set_setting("_migrated_from_ini", "1")
            return True

        except Exception:
            return False

    # ------------------------------------------------------------------
    # Bookmarks
    # ------------------------------------------------------------------

    def add_bookmark(self, doc_path: str, page_idx: int,
                     char_pos: int, name: str) -> int:
        cur = self._execute(
            """INSERT INTO bookmarks (doc_path, page_idx, char_pos, name)
               VALUES (?, ?, ?, ?)
               ON CONFLICT(doc_path, name) DO UPDATE SET
                 page_idx = excluded.page_idx,
                 char_pos = excluded.char_pos""",
            (doc_path, page_idx, char_pos, name),
        )
        return cur.lastrowid

    def get_bookmarks(self, doc_path: str) -> list[dict]:
        rows = self._execute(
            "SELECT * FROM bookmarks WHERE doc_path=? ORDER BY page_idx, char_pos",
            (doc_path,),
        ).fetchall()
        return [dict(r) for r in rows]

    def delete_bookmark(self, bookmark_id: int) -> None:
        self._execute("DELETE FROM bookmarks WHERE id=?", (bookmark_id,))

    # ------------------------------------------------------------------
    # Notes
    # ------------------------------------------------------------------

    def add_note(self, doc_path: str, page_idx: int, char_pos: int,
                 title: str, content: str) -> int:
        from datetime import datetime, timezone
        ts = datetime.now(timezone.utc).isoformat()
        cur = self._execute(
            """INSERT INTO notes (doc_path, page_idx, char_pos, title, content, created_at)
               VALUES (?, ?, ?, ?, ?, ?)""",
            (doc_path, page_idx, char_pos, title, content, ts),
        )
        return cur.lastrowid

    def get_notes(self, doc_path: str) -> list[dict]:
        rows = self._execute(
            "SELECT * FROM notes WHERE doc_path=? ORDER BY page_idx, char_pos",
            (doc_path,),
        ).fetchall()
        return [dict(r) for r in rows]

    def update_note(self, note_id: int, title: str, content: str) -> None:
        self._execute(
            "UPDATE notes SET title=?, content=? WHERE id=?",
            (title, content, note_id),
        )

    def delete_note(self, note_id: int) -> None:
        self._execute("DELETE FROM notes WHERE id=?", (note_id,))

    # ------------------------------------------------------------------
    # Comments
    # ------------------------------------------------------------------

    def add_comment(self, doc_path: str, page_idx: int, sel_start: int,
                    sel_end: int, author: str, content: str) -> int:
        from datetime import datetime, timezone
        ts = datetime.now(timezone.utc).isoformat()
        cur = self._execute(
            """INSERT INTO comments
               (doc_path, page_idx, sel_start, sel_end, author, content, created_at)
               VALUES (?, ?, ?, ?, ?, ?, ?)""",
            (doc_path, page_idx, sel_start, sel_end, author, content, ts),
        )
        return cur.lastrowid

    def get_comments(self, doc_path: str) -> list[dict]:
        rows = self._execute(
            "SELECT * FROM comments WHERE doc_path=? ORDER BY page_idx, sel_start",
            (doc_path,),
        ).fetchall()
        return [dict(r) for r in rows]

    def update_comment(self, comment_id: int, author: str, content: str) -> None:
        self._execute(
            "UPDATE comments SET author=?, content=? WHERE id=?",
            (author, content, comment_id),
        )

    def delete_comment(self, comment_id: int) -> None:
        self._execute("DELETE FROM comments WHERE id=?", (comment_id,))

    # ------------------------------------------------------------------
    # Clips
    # ------------------------------------------------------------------

    def add_clip(self, name: str, content: str) -> int:
        from datetime import datetime, timezone
        ts = datetime.now(timezone.utc).isoformat()
        cur = self._execute(
            """INSERT INTO clips (name, content, created_at)
               VALUES (?, ?, ?)
               ON CONFLICT(name) DO UPDATE SET
                 content    = excluded.content,
                 created_at = excluded.created_at""",
            (name, content, ts),
        )
        return cur.lastrowid

    def get_all_clips(self) -> list[dict]:
        rows = self._execute(
            "SELECT * FROM clips ORDER BY name"
        ).fetchall()
        return [dict(r) for r in rows]

    def update_clip(self, clip_id: int, name: str, content: str) -> None:
        self._execute(
            "UPDATE clips SET name=?, content=? WHERE id=?",
            (name, content, clip_id),
        )

    def delete_clip(self, clip_id: int) -> None:
        self._execute("DELETE FROM clips WHERE id=?", (clip_id,))

    # ------------------------------------------------------------------
    # Element speech styles
    # ------------------------------------------------------------------

    def get_element_speech_styles(self, profile_id: int) -> list[dict]:
        """Return all element-level speech style overrides for *profile_id*.

        Each row: ``{id, profile_id, element, voice_id, rate, volume, pitch}``
        """
        rows = self._execute(
            """SELECT * FROM element_speech_styles
               WHERE profile_id=? ORDER BY element""",
            (profile_id,),
        ).fetchall()
        return [dict(r) for r in rows]

    def get_element_speech_style(
        self, profile_id: int, element: str
    ) -> dict | None:
        """Return the style override for a specific *element* in *profile_id*."""
        row = self._execute(
            """SELECT * FROM element_speech_styles
               WHERE profile_id=? AND element=?""",
            (profile_id, element),
        ).fetchone()
        return dict(row) if row else None

    def upsert_element_speech_style(
        self,
        profile_id: int,
        element: str,
        voice_id: str = "",
        rate: int = 0,
        volume: int = 100,
        pitch: int = 0,
    ) -> None:
        """Insert or update an element-level speech style override."""
        self._execute(
            """INSERT INTO element_speech_styles
               (profile_id, element, voice_id, rate, volume, pitch)
               VALUES (?, ?, ?, ?, ?, ?)
               ON CONFLICT(profile_id, element) DO UPDATE SET
                 voice_id = excluded.voice_id,
                 rate     = excluded.rate,
                 volume   = excluded.volume,
                 pitch    = excluded.pitch""",
            (profile_id, element, voice_id, rate, volume, pitch),
        )

    def delete_element_speech_style(self, style_id: int) -> None:
        """Delete a specific element speech style override by row *id*."""
        self._execute(
            "DELETE FROM element_speech_styles WHERE id=?", (style_id,)
        )

    def delete_element_speech_style_for_element(
        self, profile_id: int, element: str
    ) -> None:
        """Delete the style override for a specific *element* in *profile_id*."""
        self._execute(
            "DELETE FROM element_speech_styles WHERE profile_id=? AND element=?",
            (profile_id, element),
        )

    def get_element_styles_as_dict(self, profile_id: int) -> dict[str, dict]:
        """Return element-style overrides as ``{element_name: {voice_id, rate, volume, pitch}}``.

        Convenient for passing to :func:`~scan_master.dom.build_ssml_from_page`.
        """
        rows = self.get_element_speech_styles(profile_id)
        return {
            r["element"]: {
                "voice_id": r["voice_id"],
                "rate":     r["rate"],
                "volume":   r["volume"],
                "pitch":    r["pitch"],
            }
            for r in rows
        }

    # ------------------------------------------------------------------
    # Close
    # ------------------------------------------------------------------

    def close(self) -> None:
        """Flush and close the database connection."""
        with self._lock:
            try:
                self._conn.execute("PRAGMA wal_checkpoint(TRUNCATE)")
                self._conn.close()
            except sqlite3.Error:
                pass
