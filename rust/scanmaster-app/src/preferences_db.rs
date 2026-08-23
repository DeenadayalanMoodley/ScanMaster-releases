//! SQLite-backed preferences store - Rust port of
//! `ScanMaster.Core/Preferences/PreferencesDb.cs`, via `rusqlite` (bundled
//! SQLite) instead of `Microsoft.Data.Sqlite`, and direct `windows-rs`
//! DPAPI bindings (`CryptProtectData`/`CryptUnprotectData`) instead of
//! `System.Security.Cryptography.ProtectedData` - both verified for real
//! before writing this module (`rusqlite` compiles/links its bundled
//! SQLite cleanly; a standalone DPAPI round-trip encrypt/decrypt example
//! ran successfully against the real Windows DPAPI on this machine).
//! Same schema as the C# original, so existing `scan_master.db`/
//! `preferences.db` files load cleanly - table/column names, default
//! values, and the `enc:v1:` settings-encryption prefix are all
//! byte-for-byte identical.

// Not wired into any menu/command yet - same staging as the other
// speech/scanning/OCR modules.
#![allow(dead_code)]

use rusqlite::{params, Connection, OptionalExtension};
use windows::Win32::Security::Cryptography::{
    CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
};

const ENCRYPTED_PREFIX: &str = "enc:v1:";
const SETTINGS_ENTROPY: &[u8] = b"ScanMaster.PreferencesDb.Settings.v1";

#[derive(Debug, Clone, PartialEq)]
pub struct KeyboardProfile {
    pub id: i64,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SpeechProfile {
    pub id: i64,
    pub name: String,
    pub engine: String,
    pub voice: String,
    pub rate: i32,
    pub volume: i32,
    pub is_active: bool,
    pub output_device_id: Option<String>,
    pub pan: f32,
    pub effects_json: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ElementSpeechStyle {
    pub id: i64,
    pub profile_id: i64,
    pub element: String,
    pub voice_id: String,
    pub rate: i32,
    pub volume: i32,
    pub pitch: i32,
    pub pan: f32,
    pub effects_json: Option<String>,
    pub pause_before_ms: i32,
    pub pause_after_ms: i32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct EffectPreset {
    pub id: i64,
    pub effect_type: String,
    pub name: String,
    pub params_json: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PronunciationEntry {
    pub id: i64,
    pub scope: String,
    pub word: String,
    pub phoneme: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SavedScannerRow {
    pub id: i64,
    pub name: String,
    /// "WIA1" | "WIA2" | "eSCL" | "TWAIN"
    pub protocol: String,
    /// eSCL: full base URL; WIA/TWAIN: device id.
    pub endpoint: String,
    pub discovered_via: Option<String>,
    pub last_seen: Option<String>,
    pub is_favorite: bool,
}

pub struct PreferencesDb {
    conn: Connection,
}

impl PreferencesDb {
    pub fn open(db_path: &std::path::Path) -> Result<Self, String> {
        if let Some(dir) = db_path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let conn = Connection::open(db_path).map_err(|e| format!("failed to open preferences DB: {e}"))?;
        let db = Self { conn };
        db.init_schema()?;
        Ok(db)
    }

    pub fn open_in_memory() -> Result<Self, String> {
        let conn = Connection::open_in_memory().map_err(|e| e.to_string())?;
        let db = Self { conn };
        db.init_schema()?;
        Ok(db)
    }

    // ── Schema ───────────────────────────────────────────────────────

    fn init_schema(&self) -> Result<(), String> {
        self.conn
            .execute_batch(
                r#"
            CREATE TABLE IF NOT EXISTS settings (
                key   TEXT PRIMARY KEY,
                value TEXT
            );
            CREATE TABLE IF NOT EXISTS styles (
                name  TEXT PRIMARY KEY,
                data  TEXT
            );
            CREATE TABLE IF NOT EXISTS keyboard_profiles (
                id    INTEGER PRIMARY KEY,
                name  TEXT UNIQUE
            );
            CREATE TABLE IF NOT EXISTS keyboard_bindings (
                profile_id  INTEGER,
                feature     TEXT,
                chord       TEXT,
                PRIMARY KEY (profile_id, feature)
            );
            CREATE TABLE IF NOT EXISTS speech_profiles (
                id          INTEGER PRIMARY KEY,
                name        TEXT UNIQUE,
                engine      TEXT,
                voice       TEXT,
                rate        INTEGER,
                volume      INTEGER,
                is_active   INTEGER DEFAULT 0
            );
            CREATE TABLE IF NOT EXISTS element_speech_styles (
                id          INTEGER PRIMARY KEY,
                profile_id  INTEGER,
                element     TEXT,
                voice_id    TEXT,
                rate        INTEGER DEFAULT 0,
                volume      INTEGER DEFAULT 100,
                pitch       INTEGER DEFAULT 0,
                UNIQUE(profile_id, element)
            );
            CREATE TABLE IF NOT EXISTS pronunciation_dict (
                id       INTEGER PRIMARY KEY,
                scope    TEXT,
                word     TEXT,
                replace  TEXT,
                UNIQUE(scope, word)
            );
            CREATE TABLE IF NOT EXISTS recent_files (
                path       TEXT PRIMARY KEY,
                accessed   TEXT
            );
            CREATE TABLE IF NOT EXISTS scanner_devices (
                id              INTEGER PRIMARY KEY AUTOINCREMENT,
                name            TEXT NOT NULL,
                protocol        TEXT NOT NULL,
                endpoint        TEXT NOT NULL,
                discovered_via  TEXT,
                last_seen       TEXT,
                is_favorite     INTEGER DEFAULT 0,
                UNIQUE(protocol, endpoint)
            );
            CREATE TABLE IF NOT EXISTS effect_presets (
                id           INTEGER PRIMARY KEY,
                effect_type  TEXT NOT NULL,
                name         TEXT NOT NULL,
                params_json  TEXT NOT NULL,
                UNIQUE(effect_type, name)
            );
        "#,
            )
            .map_err(|e| format!("failed to init schema: {e}"))?;

        // Migrations - ADD COLUMN errors (already exists) are ignored,
        // matching the C# original's TryExecute.
        let _ = self.conn.execute("ALTER TABLE speech_profiles ADD COLUMN is_active INTEGER DEFAULT 0", []);
        let _ = self.conn.execute("ALTER TABLE speech_profiles ADD COLUMN output_device_id TEXT DEFAULT NULL", []);
        let _ = self.conn.execute("ALTER TABLE speech_profiles ADD COLUMN pan REAL DEFAULT 0", []);
        let _ = self.conn.execute("ALTER TABLE speech_profiles ADD COLUMN effects TEXT DEFAULT NULL", []);
        let _ = self.conn.execute("ALTER TABLE element_speech_styles ADD COLUMN pan REAL DEFAULT 0", []);
        let _ = self.conn.execute("ALTER TABLE element_speech_styles ADD COLUMN effects TEXT DEFAULT NULL", []);
        // Real gap closed here (user-reported: "in the speech elements
        // panel, we need to have a pause before and a pause after each
        // element") - genuinely new, not a C# parity port: C#'s own
        // `ElementSpeechStyle` has no equivalent field at all.
        let _ = self.conn.execute("ALTER TABLE element_speech_styles ADD COLUMN pause_before_ms INTEGER DEFAULT 0", []);
        let _ = self.conn.execute("ALTER TABLE element_speech_styles ADD COLUMN pause_after_ms INTEGER DEFAULT 0", []);

        self.seed_built_in_effect_presets()?;
        Ok(())
    }

    // ── Settings ─────────────────────────────────────────────────────

    pub fn get_setting(&self, key: &str) -> Option<String> {
        let raw: Option<String> =
            self.conn.query_row("SELECT value FROM settings WHERE key = ?1", params![key], |r| r.get(0)).optional().ok().flatten();
        let raw = raw?;

        if !raw.starts_with(ENCRYPTED_PREFIX) {
            // Legacy rows (pre-encryption) are auto-migrated when read.
            let _ = self.set_setting(key, &raw);
            return Some(raw);
        }
        try_decrypt(&raw)
    }

    pub fn get_setting_int(&self, key: &str, fallback: i32) -> i32 {
        self.get_setting(key).and_then(|v| v.parse().ok()).unwrap_or(fallback)
    }

    pub fn get_setting_bool(&self, key: &str, fallback: bool) -> bool {
        match self.get_setting(key) {
            None => fallback,
            Some(v) => v == "1" || v.eq_ignore_ascii_case("true"),
        }
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<(), String> {
        let encrypted = encrypt(value)?;
        self.conn
            .execute("INSERT OR REPLACE INTO settings (key, value) VALUES (?1, ?2)", params![key, encrypted])
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn set_setting_int(&self, key: &str, value: i32) -> Result<(), String> {
        self.set_setting(key, &value.to_string())
    }

    pub fn set_setting_bool(&self, key: &str, value: bool) -> Result<(), String> {
        self.set_setting(key, if value { "1" } else { "0" })
    }

    // ── Recent files ─────────────────────────────────────────────────

    pub fn get_recent_files(&self, max: i32) -> Result<Vec<String>, String> {
        let mut stmt = self
            .conn
            .prepare("SELECT path FROM recent_files ORDER BY accessed DESC LIMIT ?1")
            .map_err(|e| e.to_string())?;
        let rows = stmt.query_map(params![max], |r| r.get::<_, String>(0)).map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())
    }

    pub fn add_recent_file(&self, path: &str) -> Result<(), String> {
        let now = now_iso8601();
        self.conn
            .execute("INSERT OR REPLACE INTO recent_files (path, accessed) VALUES (?1, ?2)", params![path, now])
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    // ── Keyboard profiles ────────────────────────────────────────────

    pub fn get_keyboard_profiles(&self) -> Result<Vec<KeyboardProfile>, String> {
        self.ensure_default_profile()?;
        let mut stmt = self.conn.prepare("SELECT id, name FROM keyboard_profiles ORDER BY id").map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| Ok(KeyboardProfile { id: r.get(0)?, name: r.get(1)? }))
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())
    }

    pub fn get_active_profile_id(&self) -> Result<i64, String> {
        match self.get_setting("prefs.keyboard_profile_id").and_then(|v| v.parse().ok()) {
            Some(id) => Ok(id),
            None => self.ensure_default_profile(),
        }
    }

    pub fn set_active_profile_id(&self, id: i64) -> Result<(), String> {
        self.set_setting("prefs.keyboard_profile_id", &id.to_string())
    }

    pub fn create_keyboard_profile(&self, name: &str) -> Result<i64, String> {
        self.conn.execute("INSERT OR IGNORE INTO keyboard_profiles (name) VALUES (?1)", params![name]).map_err(|e| e.to_string())?;
        self.conn
            .query_row("SELECT id FROM keyboard_profiles WHERE name = ?1", params![name], |r| r.get(0))
            .map_err(|e| e.to_string())
    }

    pub fn copy_keyboard_bindings(&self, src_id: i64, dst_id: i64) -> Result<(), String> {
        self.conn
            .execute(
                "INSERT OR REPLACE INTO keyboard_bindings (profile_id, feature, chord) \
                 SELECT ?1, feature, chord FROM keyboard_bindings WHERE profile_id = ?2",
                params![dst_id, src_id],
            )
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn delete_keyboard_profile(&self, id: i64) -> Result<(), String> {
        self.conn.execute("DELETE FROM keyboard_bindings WHERE profile_id = ?1", params![id]).map_err(|e| e.to_string())?;
        self.conn.execute("DELETE FROM keyboard_profiles WHERE id = ?1", params![id]).map_err(|e| e.to_string())?;
        Ok(())
    }

    fn ensure_default_profile(&self) -> Result<i64, String> {
        let id = self.create_keyboard_profile("Default")?;
        if self.get_setting("prefs.keyboard_profile_id").is_none() {
            self.set_setting("prefs.keyboard_profile_id", &id.to_string())?;
        }
        Ok(id)
    }

    // ── Keyboard bindings ────────────────────────────────────────────

    pub fn get_keyboard_bindings(&self, profile_id: i64) -> Result<Vec<(String, String)>, String> {
        let mut stmt = self
            .conn
            .prepare("SELECT feature, chord FROM keyboard_bindings WHERE profile_id = ?1")
            .map_err(|e| e.to_string())?;
        let rows = stmt.query_map(params![profile_id], |r| Ok((r.get(0)?, r.get(1)?))).map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())
    }

    pub fn set_keyboard_binding(&self, profile_id: i64, feature: &str, chord: &str) -> Result<(), String> {
        self.conn
            .execute(
                "INSERT OR REPLACE INTO keyboard_bindings (profile_id, feature, chord) VALUES (?1, ?2, ?3)",
                params![profile_id, feature, chord],
            )
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    // ── Autocorrect rules ────────────────────────────────────────────

    fn ensure_autocorrect_table(&self) -> Result<(), String> {
        self.conn
            .execute_batch("CREATE TABLE IF NOT EXISTS autocorrect (trigger_text TEXT PRIMARY KEY, replacement TEXT NOT NULL)")
            .map_err(|e| e.to_string())
    }

    pub fn get_autocorrect_rules(&self) -> Result<Vec<(String, String)>, String> {
        self.ensure_autocorrect_table()?;
        let mut stmt = self
            .conn
            .prepare("SELECT trigger_text, replacement FROM autocorrect ORDER BY trigger_text")
            .map_err(|e| e.to_string())?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())
    }

    pub fn set_autocorrect_rule(&self, trigger: &str, replacement: &str) -> Result<(), String> {
        self.ensure_autocorrect_table()?;
        self.conn
            .execute("INSERT OR REPLACE INTO autocorrect (trigger_text, replacement) VALUES (?1, ?2)", params![trigger, replacement])
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn delete_autocorrect_rule(&self, trigger: &str) -> Result<(), String> {
        self.conn.execute("DELETE FROM autocorrect WHERE trigger_text = ?1", params![trigger]).map_err(|e| e.to_string())?;
        Ok(())
    }

    // ── Speech profiles ──────────────────────────────────────────────

    pub fn get_speech_profiles(&self) -> Result<Vec<SpeechProfile>, String> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, name, engine, voice, rate, volume, is_active, output_device_id, pan, effects \
                 FROM speech_profiles ORDER BY name",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| {
                Ok(SpeechProfile {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    engine: r.get::<_, Option<String>>(2)?.unwrap_or_default(),
                    voice: r.get::<_, Option<String>>(3)?.unwrap_or_default(),
                    rate: r.get::<_, Option<i32>>(4)?.unwrap_or(0),
                    volume: r.get::<_, Option<i32>>(5)?.unwrap_or(100),
                    is_active: r.get::<_, Option<i32>>(6)?.unwrap_or(0) == 1,
                    output_device_id: r.get(7)?,
                    pan: r.get::<_, Option<f64>>(8)?.unwrap_or(0.0) as f32,
                    effects_json: r.get(9)?,
                })
            })
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())
    }

    pub fn get_active_speech_profile(&self) -> Result<Option<SpeechProfile>, String> {
        let profiles = self.get_speech_profiles()?;
        Ok(profiles.iter().find(|p| p.is_active).cloned().or_else(|| profiles.into_iter().next()))
    }

    pub fn upsert_speech_profile(&self, p: &SpeechProfile) -> Result<(), String> {
        if p.is_active {
            self.conn.execute("UPDATE speech_profiles SET is_active = 0", []).map_err(|e| e.to_string())?;
        }
        self.conn
            .execute(
                "INSERT INTO speech_profiles (name, engine, voice, rate, volume, is_active, output_device_id, pan, effects) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9) \
                 ON CONFLICT(name) DO UPDATE SET \
                     engine=excluded.engine, voice=excluded.voice, \
                     rate=excluded.rate, volume=excluded.volume, is_active=excluded.is_active, \
                     output_device_id=excluded.output_device_id, pan=excluded.pan, effects=excluded.effects",
                params![
                    p.name,
                    p.engine,
                    p.voice,
                    p.rate,
                    p.volume,
                    p.is_active as i32,
                    p.output_device_id,
                    p.pan as f64,
                    p.effects_json
                ],
            )
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    /// Real gap closed, user-reported after the initial Speech Profiles
    /// port: C# itself has no rename either (only Save/Delete - `name` is
    /// the table's own unique key, and `upsert_speech_profile` matches
    /// existing rows BY name) - retyping the name box and clicking Save
    /// would silently create an orphan second row rather than renaming
    /// the original. This does a real in-place `UPDATE ... SET name`
    /// against the row's own `id`, so the profile's other settings and
    /// its `element_speech_styles` (keyed by `profile_id`, not name)
    /// stay attached to the same profile.
    pub fn rename_speech_profile(&self, id: i64, new_name: &str) -> Result<(), String> {
        let new_name = new_name.trim();
        if new_name.is_empty() {
            return Err("Enter a profile name.".to_string());
        }
        self.conn
            .execute("UPDATE speech_profiles SET name = ?1 WHERE id = ?2", params![new_name, id])
            .map_err(|e| {
                if e.to_string().to_lowercase().contains("unique") {
                    format!("A profile named \"{new_name}\" already exists.")
                } else {
                    e.to_string()
                }
            })?;
        Ok(())
    }

    pub fn delete_speech_profile(&self, id: i64) -> Result<(), String> {
        self.conn.execute("DELETE FROM speech_profiles WHERE id = ?1", params![id]).map_err(|e| e.to_string())?;
        self.conn.execute("DELETE FROM element_speech_styles WHERE profile_id = ?1", params![id]).map_err(|e| e.to_string())?;
        Ok(())
    }

    // ── Element speech styles ────────────────────────────────────────

    pub fn get_element_speech_styles(&self, profile_id: i64) -> Result<Vec<ElementSpeechStyle>, String> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, element, voice_id, rate, volume, pitch, pan, effects, pause_before_ms, pause_after_ms \
                 FROM element_speech_styles WHERE profile_id = ?1 ORDER BY element",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![profile_id], |r| {
                Ok(ElementSpeechStyle {
                    id: r.get(0)?,
                    profile_id,
                    element: r.get(1)?,
                    voice_id: r.get::<_, Option<String>>(2)?.unwrap_or_default(),
                    rate: r.get::<_, Option<i32>>(3)?.unwrap_or(0),
                    volume: r.get::<_, Option<i32>>(4)?.unwrap_or(100),
                    pitch: r.get::<_, Option<i32>>(5)?.unwrap_or(0),
                    pan: r.get::<_, Option<f64>>(6)?.unwrap_or(0.0) as f32,
                    effects_json: r.get(7)?,
                    pause_before_ms: r.get::<_, Option<i32>>(8)?.unwrap_or(0),
                    pause_after_ms: r.get::<_, Option<i32>>(9)?.unwrap_or(0),
                })
            })
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())
    }

    pub fn get_element_speech_style(&self, profile_id: i64, element: &str) -> Result<Option<ElementSpeechStyle>, String> {
        self.conn
            .query_row(
                "SELECT id, voice_id, rate, volume, pitch, pan, effects, pause_before_ms, pause_after_ms \
                 FROM element_speech_styles WHERE profile_id = ?1 AND element = ?2",
                params![profile_id, element],
                |r| {
                    Ok(ElementSpeechStyle {
                        id: r.get(0)?,
                        profile_id,
                        element: element.to_string(),
                        voice_id: r.get::<_, Option<String>>(1)?.unwrap_or_default(),
                        rate: r.get::<_, Option<i32>>(2)?.unwrap_or(0),
                        volume: r.get::<_, Option<i32>>(3)?.unwrap_or(100),
                        pitch: r.get::<_, Option<i32>>(4)?.unwrap_or(0),
                        pan: r.get::<_, Option<f64>>(5)?.unwrap_or(0.0) as f32,
                        effects_json: r.get(6)?,
                        pause_before_ms: r.get::<_, Option<i32>>(7)?.unwrap_or(0),
                        pause_after_ms: r.get::<_, Option<i32>>(8)?.unwrap_or(0),
                    })
                },
            )
            .optional()
            .map_err(|e| e.to_string())
    }

    #[allow(clippy::too_many_arguments)]
    pub fn upsert_element_speech_style(
        &self,
        profile_id: i64,
        element: &str,
        voice_id: &str,
        rate: i32,
        volume: i32,
        pitch: i32,
        pan: f32,
        effects_json: Option<&str>,
        pause_before_ms: i32,
        pause_after_ms: i32,
    ) -> Result<(), String> {
        self.conn
            .execute(
                "INSERT INTO element_speech_styles (profile_id, element, voice_id, rate, volume, pitch, pan, effects, pause_before_ms, pause_after_ms) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10) \
                 ON CONFLICT(profile_id, element) DO UPDATE SET \
                     voice_id=excluded.voice_id, rate=excluded.rate, \
                     volume=excluded.volume, pitch=excluded.pitch, \
                     pan=excluded.pan, effects=excluded.effects, \
                     pause_before_ms=excluded.pause_before_ms, pause_after_ms=excluded.pause_after_ms",
                params![profile_id, element, voice_id, rate, volume, pitch, pan as f64, effects_json, pause_before_ms, pause_after_ms],
            )
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn delete_element_speech_style(&self, profile_id: i64, element: &str) -> Result<(), String> {
        self.conn
            .execute("DELETE FROM element_speech_styles WHERE profile_id = ?1 AND element = ?2", params![profile_id, element])
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    // ── Custom styles ────────────────────────────────────────────────
    //
    // Real gap closed here (user-reported: "let's do the custom styles
    // now"): the `styles` table above existed in the schema but nothing
    // ever read or wrote it - the Styles Manager dialog's "New" button
    // had no handler at all. Genuinely new relative to C#, not a parity
    // port: C#'s own custom styles live as part of each document's own
    // `Dom.Styles` dictionary (round-tripped through the document file,
    // never the preferences DB) - not viable here, since this Rust
    // port's live editor is a single continuous RichEdit control whose
    // real TOM style API (`ITextPara::SetStyle`/`GetStyle`) only
    // understands a small closed set (Normal + Heading 1-9), with no way
    // to natively tag a paragraph with an arbitrary style name at all
    // (confirmed by reading the actual `windows-rs` RichEdit bindings -
    // `ITextStyleSheet`/`ITextStyle` genuinely don't exist for the
    // classic `msftedit.dll` control this app uses, unlike the separate,
    // much larger RichEdit implementation Office/OneNote use
    // internally). Stored globally instead (available to every
    // document, not scoped to one) and recognized again on reopen via a
    // real formatting-fingerprint match - see `richedit_bridge::
    // get_paragraph_style_ranges_with_custom_styles`'s own doc comment
    // for that half.

    /// All custom styles, alphabetical by name.
    pub fn get_custom_styles(&self) -> Result<Vec<scanmaster_core::dom::Style>, String> {
        let mut stmt = self.conn.prepare("SELECT data FROM styles ORDER BY name").map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![], |r| r.get::<_, String>(0))
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for row in rows {
            let json = row.map_err(|e| e.to_string())?;
            if let Ok(style) = serde_json::from_str::<scanmaster_core::dom::Style>(&json) {
                out.push(style);
            }
        }
        Ok(out)
    }

    pub fn get_custom_style(&self, name: &str) -> Result<Option<scanmaster_core::dom::Style>, String> {
        let json: Option<String> = self.conn
            .query_row("SELECT data FROM styles WHERE name = ?1 COLLATE NOCASE", params![name], |r| r.get(0))
            .optional()
            .map_err(|e| e.to_string())?;
        Ok(json.and_then(|j| serde_json::from_str(&j).ok()))
    }

    pub fn upsert_custom_style(&self, style: &scanmaster_core::dom::Style) -> Result<(), String> {
        let json = serde_json::to_string(style).map_err(|e| e.to_string())?;
        self.conn
            .execute(
                "INSERT INTO styles (name, data) VALUES (?1, ?2) \
                 ON CONFLICT(name) DO UPDATE SET data = excluded.data",
                params![style.name, json],
            )
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn delete_custom_style(&self, name: &str) -> Result<(), String> {
        self.conn.execute("DELETE FROM styles WHERE name = ?1 COLLATE NOCASE", params![name]).map_err(|e| e.to_string())?;
        Ok(())
    }

    // ── Effect presets ───────────────────────────────────────────────

    pub fn get_effect_presets(&self, effect_type: &str) -> Result<Vec<EffectPreset>, String> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, name, params_json FROM effect_presets WHERE effect_type = ?1 ORDER BY name")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![effect_type], |r| {
                Ok(EffectPreset { id: r.get(0)?, effect_type: effect_type.to_string(), name: r.get(1)?, params_json: r.get(2)? })
            })
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())
    }

    pub fn get_effect_preset(&self, effect_type: &str, name: &str) -> Result<Option<EffectPreset>, String> {
        self.conn
            .query_row(
                "SELECT id, params_json FROM effect_presets WHERE effect_type = ?1 AND name = ?2",
                params![effect_type, name],
                |r| Ok(EffectPreset { id: r.get(0)?, effect_type: effect_type.to_string(), name: name.to_string(), params_json: r.get(1)? }),
            )
            .optional()
            .map_err(|e| e.to_string())
    }

    pub fn upsert_effect_preset(&self, effect_type: &str, name: &str, params_json: &str) -> Result<(), String> {
        self.conn
            .execute(
                "INSERT INTO effect_presets (effect_type, name, params_json) VALUES (?1, ?2, ?3) \
                 ON CONFLICT(effect_type, name) DO UPDATE SET params_json = excluded.params_json",
                params![effect_type, name, params_json],
            )
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn delete_effect_preset(&self, effect_type: &str, name: &str) -> Result<(), String> {
        self.conn
            .execute("DELETE FROM effect_presets WHERE effect_type = ?1 AND name = ?2", params![effect_type, name])
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    /// Seeds a starter set of named presets per effect type on first run
    /// only (checked per effect type) - direct port of
    /// `SeedBuiltInEffectPresets`.
    fn seed_built_in_effect_presets(&self) -> Result<(), String> {
        let seed = |effect_type: &str, presets: &[(&str, &str)]| -> Result<(), String> {
            let count: i64 = self
                .conn
                .query_row("SELECT COUNT(*) FROM effect_presets WHERE effect_type = ?1", params![effect_type], |r| r.get(0))
                .map_err(|e| e.to_string())?;
            if count > 0 {
                return Ok(());
            }
            for (name, json) in presets {
                self.upsert_effect_preset(effect_type, name, json)?;
            }
            Ok(())
        };

        seed(
            "Reverb",
            &[
                ("Small Room", r#"{"Mix":0.22,"RoomSize":0.30}"#),
                ("Large Room", r#"{"Mix":0.32,"RoomSize":0.55}"#),
                ("Hall", r#"{"Mix":0.42,"RoomSize":0.72}"#),
                ("Church", r#"{"Mix":0.55,"RoomSize":0.85}"#),
                ("Stadium", r#"{"Mix":0.65,"RoomSize":0.97}"#),
            ],
        )?;
        seed(
            "Echo",
            &[
                ("Slapback", r#"{"DelayMs":90,"Feedback":0.15,"Mix":0.30}"#),
                ("Medium Delay", r#"{"DelayMs":300,"Feedback":0.35,"Mix":0.35}"#),
                ("Long Delay", r#"{"DelayMs":600,"Feedback":0.45,"Mix":0.40}"#),
            ],
        )?;
        seed(
            "Compression",
            &[
                ("Gentle", r#"{"ThresholdDb":-12,"Ratio":2}"#),
                ("Broadcast", r#"{"ThresholdDb":-20,"Ratio":4}"#),
                ("Heavy", r#"{"ThresholdDb":-30,"Ratio":8}"#),
            ],
        )?;
        seed(
            "Chorus",
            &[
                ("Subtle", r#"{"Mix":0.20,"DepthMs":3,"RateHz":0.8,"Feedback":0.10}"#),
                ("Lush", r#"{"Mix":0.50,"DepthMs":6,"RateHz":1.5,"Feedback":0.25}"#),
            ],
        )?;
        seed("Distortion", &[("Warm Drive", r#"{"GainDb":6,"Edge":30}"#), ("Heavy Fuzz", r#"{"GainDb":18,"Edge":80}"#)])?;
        seed(
            "Flanger",
            &[
                ("Subtle Sweep", r#"{"Mix":0.30,"DepthMs":2,"RateHz":0.30,"Feedback":0.20}"#),
                ("Jet Plane", r#"{"Mix":0.60,"DepthMs":5,"RateHz":0.15,"Feedback":0.70}"#),
            ],
        )?;
        seed("Gargle", &[("Robot", r#"{"RateHz":20,"SquareWave":true}"#), ("Underwater", r#"{"RateHz":5,"SquareWave":false}"#)])?;
        seed(
            "Equalizer",
            &[
                ("Flat", r#"{"BassDb":0,"MidDb":0,"TrebleDb":0}"#),
                ("Bass Boost", r#"{"BassDb":8,"MidDb":0,"TrebleDb":0}"#),
                ("Treble Boost", r#"{"BassDb":0,"MidDb":0,"TrebleDb":8}"#),
                ("Telephone", r#"{"BassDb":-12,"MidDb":6,"TrebleDb":-12}"#),
                ("Warm", r#"{"BassDb":3,"MidDb":0,"TrebleDb":-3}"#),
            ],
        )?;
        Ok(())
    }

    // ── Pronunciation dictionary ─────────────────────────────────────

    pub fn get_pronunciation_entries(&self, scope: &str) -> Result<Vec<PronunciationEntry>, String> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, word, replace FROM pronunciation_dict WHERE scope = ?1 ORDER BY word")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![scope], |r| {
                Ok(PronunciationEntry {
                    id: r.get(0)?,
                    scope: scope.to_string(),
                    word: r.get(1)?,
                    phoneme: r.get::<_, Option<String>>(2)?.unwrap_or_default(),
                })
            })
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())
    }

    pub fn upsert_pronunciation(&self, scope: &str, word: &str, phoneme: &str) -> Result<(), String> {
        self.conn
            .execute(
                "INSERT INTO pronunciation_dict (scope, word, replace) VALUES (?1, ?2, ?3) \
                 ON CONFLICT(scope, word) DO UPDATE SET replace=excluded.replace",
                params![scope, word, phoneme],
            )
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn delete_pronunciation(&self, id: i64) -> Result<(), String> {
        self.conn.execute("DELETE FROM pronunciation_dict WHERE id = ?1", params![id]).map_err(|e| e.to_string())?;
        Ok(())
    }

    // ── Saved scanner devices ────────────────────────────────────────

    pub fn get_saved_scanners(&self) -> Result<Vec<SavedScannerRow>, String> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, name, protocol, endpoint, discovered_via, last_seen, is_favorite \
                 FROM scanner_devices ORDER BY is_favorite DESC, name COLLATE NOCASE",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| {
                Ok(SavedScannerRow {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    protocol: r.get(2)?,
                    endpoint: r.get(3)?,
                    discovered_via: r.get(4)?,
                    last_seen: r.get(5)?,
                    is_favorite: r.get::<_, i32>(6)? != 0,
                })
            })
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())
    }

    pub fn upsert_saved_scanner(&self, row: &SavedScannerRow) -> Result<i64, String> {
        let last_seen = row.last_seen.clone().unwrap_or_else(now_iso8601);
        self.conn
            .execute(
                "INSERT INTO scanner_devices (name, protocol, endpoint, discovered_via, last_seen, is_favorite) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6) \
                 ON CONFLICT(protocol, endpoint) DO UPDATE SET \
                     name = excluded.name, \
                     discovered_via = COALESCE(excluded.discovered_via, scanner_devices.discovered_via), \
                     last_seen = excluded.last_seen, \
                     is_favorite = excluded.is_favorite",
                params![row.name, row.protocol, row.endpoint, row.discovered_via, last_seen, row.is_favorite as i32],
            )
            .map_err(|e| e.to_string())?;
        self.conn
            .query_row(
                "SELECT id FROM scanner_devices WHERE protocol = ?1 AND endpoint = ?2",
                params![row.protocol, row.endpoint],
                |r| r.get(0),
            )
            .map_err(|e| e.to_string())
    }

    pub fn delete_saved_scanner(&self, id: i64) -> Result<(), String> {
        self.conn.execute("DELETE FROM scanner_devices WHERE id = ?1", params![id]).map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn touch_saved_scanner(&self, id: i64) -> Result<(), String> {
        self.conn
            .execute("UPDATE scanner_devices SET last_seen = ?1 WHERE id = ?2", params![now_iso8601(), id])
            .map_err(|e| e.to_string())?;
        Ok(())
    }
}

fn now_iso8601() -> String {
    // A real ISO-8601-with-fractional-seconds UTC timestamp, matching the
    // format/precision of C#'s `DateTime.UtcNow.ToString("O")` closely
    // enough for the DB's own sort-by-accessed/last_seen ordering (no
    // external time-formatting crate needed for this one field).
    use std::time::{SystemTime, UNIX_EPOCH};
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    let secs = now.as_secs();
    let millis = now.subsec_millis();
    let days = secs / 86400;
    let secs_of_day = secs % 86400;
    let (h, m, s) = (secs_of_day / 3600, (secs_of_day % 3600) / 60, secs_of_day % 60);
    let (y, mo, d) = civil_from_days(days as i64);
    format!("{y:04}-{mo:02}-{d:02}T{h:02}:{m:02}:{s:02}.{millis:03}Z")
}

/// Howard Hinnant's `civil_from_days` algorithm (days since Unix epoch ->
/// proleptic Gregorian y/m/d) - a small, well-known, dependency-free
/// closed-form conversion, avoiding a chrono/time crate dependency for one
/// timestamp field.
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = (z - era * 146097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

fn encrypt(plaintext: &str) -> Result<String, String> {
    let plain_bytes = plaintext.as_bytes().to_vec();
    unsafe {
        let data_in = CRYPT_INTEGER_BLOB { cbData: plain_bytes.len() as u32, pbData: plain_bytes.as_ptr() as *mut u8 };
        let entropy = CRYPT_INTEGER_BLOB { cbData: SETTINGS_ENTROPY.len() as u32, pbData: SETTINGS_ENTROPY.as_ptr() as *mut u8 };
        let mut out = CRYPT_INTEGER_BLOB::default();
        CryptProtectData(&data_in, None, Some(&entropy), None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out)
            .map_err(|e| format!("DPAPI encrypt failed: {e}"))?;
        let cipher = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        windows::Win32::Foundation::LocalFree(Some(windows::Win32::Foundation::HLOCAL(out.pbData as *mut _)));
        Ok(format!("{ENCRYPTED_PREFIX}{}", base64_encode(&cipher)))
    }
}

fn try_decrypt(stored: &str) -> Option<String> {
    let payload = stored.strip_prefix(ENCRYPTED_PREFIX)?;
    let cipher = base64_decode(payload)?;
    unsafe {
        let cipher_blob = CRYPT_INTEGER_BLOB { cbData: cipher.len() as u32, pbData: cipher.as_ptr() as *mut u8 };
        let entropy = CRYPT_INTEGER_BLOB { cbData: SETTINGS_ENTROPY.len() as u32, pbData: SETTINGS_ENTROPY.as_ptr() as *mut u8 };
        let mut plain_out = CRYPT_INTEGER_BLOB::default();
        CryptUnprotectData(&cipher_blob, None, Some(&entropy), None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut plain_out).ok()?;
        let plain = std::slice::from_raw_parts(plain_out.pbData, plain_out.cbData as usize).to_vec();
        windows::Win32::Foundation::LocalFree(Some(windows::Win32::Foundation::HLOCAL(plain_out.pbData as *mut _)));
        String::from_utf8(plain).ok()
    }
}

// Small dependency-free base64 (standard alphabet, padded) - the settings
// table's own encrypted-value encoding, matching C#'s
// `Convert.ToBase64String`/`Convert.FromBase64String` byte-for-byte.
const B64_ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn base64_encode(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b0 = chunk[0];
        let b1 = *chunk.get(1).unwrap_or(&0);
        let b2 = *chunk.get(2).unwrap_or(&0);
        out.push(B64_ALPHABET[(b0 >> 2) as usize] as char);
        out.push(B64_ALPHABET[(((b0 & 0x03) << 4) | (b1 >> 4)) as usize] as char);
        out.push(if chunk.len() > 1 { B64_ALPHABET[(((b1 & 0x0F) << 2) | (b2 >> 6)) as usize] as char } else { '=' });
        out.push(if chunk.len() > 2 { B64_ALPHABET[(b2 & 0x3F) as usize] as char } else { '=' });
    }
    out
}

fn base64_decode(s: &str) -> Option<Vec<u8>> {
    let val = |c: u8| -> Option<u8> { B64_ALPHABET.iter().position(|&x| x == c).map(|p| p as u8) };
    let clean: Vec<u8> = s.bytes().filter(|&b| b != b'=').collect();
    let mut out = Vec::with_capacity(clean.len() * 3 / 4);
    for chunk in clean.chunks(4) {
        let mut buf = [0u8; 4];
        for (i, &c) in chunk.iter().enumerate() {
            buf[i] = val(c)?;
        }
        out.push((buf[0] << 2) | (buf[1] >> 4));
        if chunk.len() > 2 {
            out.push((buf[1] << 4) | (buf[2] >> 2));
        }
        if chunk.len() > 3 {
            out.push((buf[2] << 6) | buf[3]);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_round_trips_arbitrary_bytes() {
        for data in [vec![], vec![1u8], vec![1, 2], vec![1, 2, 3], vec![1, 2, 3, 4], (0..=255u8).collect::<Vec<_>>()] {
            let encoded = base64_encode(&data);
            let decoded = base64_decode(&encoded).unwrap();
            assert_eq!(decoded, data, "round-trip failed for {data:?}");
        }
    }

    #[test]
    fn custom_styles_round_trip_and_delete_real() {
        let db = PreferencesDb::open_in_memory().unwrap();
        assert!(db.get_custom_styles().unwrap().is_empty());

        let mut quote = scanmaster_core::dom::Style { name: "My Quote".to_string(), ..Default::default() };
        quote.italic = Some(true);
        quote.font_size = Some(24);
        db.upsert_custom_style(&quote).unwrap();

        let all = db.get_custom_styles().unwrap();
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].name, "My Quote");
        assert_eq!(all[0].italic, Some(true));
        assert_eq!(all[0].font_size, Some(24));

        let fetched = db.get_custom_style("my quote").unwrap(); // case-insensitive lookup
        assert_eq!(fetched.map(|s| s.name), Some("My Quote".to_string()));

        // Upsert again with a changed property - real UPDATE, not a
        // second row.
        quote.italic = Some(false);
        db.upsert_custom_style(&quote).unwrap();
        assert_eq!(db.get_custom_styles().unwrap().len(), 1);
        assert_eq!(db.get_custom_styles().unwrap()[0].italic, Some(false));

        db.delete_custom_style("My Quote").unwrap();
        assert!(db.get_custom_styles().unwrap().is_empty());
    }

    #[test]
    fn settings_round_trip_through_real_dpapi_encryption() {
        let db = PreferencesDb::open_in_memory().unwrap();
        db.set_setting("greeting", "hello world").unwrap();
        assert_eq!(db.get_setting("greeting").as_deref(), Some("hello world"));
        // Confirm the stored value on disk/in-DB is genuinely encrypted,
        // not plaintext.
        let raw: String = db.conn.query_row("SELECT value FROM settings WHERE key = 'greeting'", [], |r| r.get(0)).unwrap();
        assert!(raw.starts_with(ENCRYPTED_PREFIX));
        assert!(!raw.contains("hello world"));
    }

    #[test]
    fn legacy_plaintext_settings_are_migrated_on_read() {
        let db = PreferencesDb::open_in_memory().unwrap();
        db.conn.execute("INSERT INTO settings (key, value) VALUES ('legacy', 'plain value')", []).unwrap();
        assert_eq!(db.get_setting("legacy").as_deref(), Some("plain value"));
        let raw: String = db.conn.query_row("SELECT value FROM settings WHERE key = 'legacy'", [], |r| r.get(0)).unwrap();
        assert!(raw.starts_with(ENCRYPTED_PREFIX), "expected legacy row to be migrated to encrypted form");
    }

    #[test]
    fn get_setting_int_and_bool_parse_correctly() {
        let db = PreferencesDb::open_in_memory().unwrap();
        db.set_setting_int("count", 42).unwrap();
        assert_eq!(db.get_setting_int("count", -1), 42);
        assert_eq!(db.get_setting_int("missing", -1), -1);

        db.set_setting_bool("flag", true).unwrap();
        assert!(db.get_setting_bool("flag", false));
        assert!(!db.get_setting_bool("missing_flag", false));
    }

    #[test]
    fn keyboard_profiles_get_a_real_default_seeded_on_first_access() {
        let db = PreferencesDb::open_in_memory().unwrap();
        let profiles = db.get_keyboard_profiles().unwrap();
        assert_eq!(profiles.len(), 1);
        assert_eq!(profiles[0].name, "Default");
        assert_eq!(db.get_active_profile_id().unwrap(), profiles[0].id);
    }

    #[test]
    fn keyboard_bindings_copy_between_profiles() {
        let db = PreferencesDb::open_in_memory().unwrap();
        let src = db.create_keyboard_profile("Source").unwrap();
        let dst = db.create_keyboard_profile("Dest").unwrap();
        db.set_keyboard_binding(src, "Bold", "Ctrl+B").unwrap();
        db.copy_keyboard_bindings(src, dst).unwrap();
        let bindings = db.get_keyboard_bindings(dst).unwrap();
        assert_eq!(bindings, vec![("Bold".to_string(), "Ctrl+B".to_string())]);
    }

    #[test]
    fn autocorrect_rules_round_trip() {
        let db = PreferencesDb::open_in_memory().unwrap();
        db.set_autocorrect_rule("teh", "the").unwrap();
        assert_eq!(db.get_autocorrect_rules().unwrap(), vec![("teh".to_string(), "the".to_string())]);
        db.delete_autocorrect_rule("teh").unwrap();
        assert!(db.get_autocorrect_rules().unwrap().is_empty());
    }

    #[test]
    fn speech_profile_upsert_enforces_single_active_profile() {
        let db = PreferencesDb::open_in_memory().unwrap();
        let p1 = SpeechProfile {
            id: 0,
            name: "A".to_string(),
            engine: "sapi5".to_string(),
            voice: "Zira".to_string(),
            rate: 0,
            volume: 100,
            is_active: true,
            output_device_id: None,
            pan: 0.0,
            effects_json: None,
        };
        let p2 = SpeechProfile { name: "B".to_string(), is_active: true, ..p1.clone() };
        db.upsert_speech_profile(&p1).unwrap();
        db.upsert_speech_profile(&p2).unwrap();

        let profiles = db.get_speech_profiles().unwrap();
        let active: Vec<_> = profiles.iter().filter(|p| p.is_active).collect();
        assert_eq!(active.len(), 1, "expected exactly one active profile, got {active:?}");
        assert_eq!(active[0].name, "B");
    }

    #[test]
    fn rename_speech_profile_updates_in_place_and_rejects_a_duplicate_name() {
        let db = PreferencesDb::open_in_memory().unwrap();
        let p1 = SpeechProfile {
            id: 0, name: "A".to_string(), engine: "sapi5".to_string(), voice: "Zira".to_string(),
            rate: 0, volume: 100, is_active: true, output_device_id: None, pan: 0.0, effects_json: None,
        };
        let p2 = SpeechProfile { name: "B".to_string(), is_active: false, ..p1.clone() };
        db.upsert_speech_profile(&p1).unwrap();
        db.upsert_speech_profile(&p2).unwrap();
        let a_id = db.get_speech_profiles().unwrap().into_iter().find(|p| p.name == "A").unwrap().id;

        db.upsert_element_speech_style(a_id, "Heading 1", "Zira", 3, 100, 0, 0.0, None, 0, 0).unwrap();

        db.rename_speech_profile(a_id, "Renamed A").unwrap();
        let profiles = db.get_speech_profiles().unwrap();
        assert_eq!(profiles.len(), 2, "rename must not create a new row");
        assert!(profiles.iter().any(|p| p.id == a_id && p.name == "Renamed A"));
        // The element style stays attached via profile_id, unaffected by the rename.
        assert!(db.get_element_speech_style(a_id, "Heading 1").unwrap().is_some());

        // Renaming to an already-taken name must fail, not silently merge.
        assert!(db.rename_speech_profile(a_id, "B").is_err());
    }

    #[test]
    fn element_speech_style_upsert_and_delete() {
        let db = PreferencesDb::open_in_memory().unwrap();
        db.upsert_element_speech_style(1, "Heading1", "Zira", 2, 90, -1, 0.3, Some(r#"{"a":1}"#), 200, 300).unwrap();
        let style = db.get_element_speech_style(1, "Heading1").unwrap().unwrap();
        assert_eq!(style.voice_id, "Zira");
        assert_eq!(style.rate, 2);
        assert!((style.pan - 0.3).abs() < 1e-6);
        db.delete_element_speech_style(1, "Heading1").unwrap();
        assert!(db.get_element_speech_style(1, "Heading1").unwrap().is_none());
    }

    #[test]
    fn effect_presets_are_seeded_on_first_open_and_editable() {
        let db = PreferencesDb::open_in_memory().unwrap();
        let reverb_presets = db.get_effect_presets("Reverb").unwrap();
        assert_eq!(reverb_presets.len(), 5);
        assert!(reverb_presets.iter().any(|p| p.name == "Church"));

        db.upsert_effect_preset("Reverb", "My Custom", r#"{"Mix":0.9,"RoomSize":0.9}"#).unwrap();
        assert_eq!(db.get_effect_presets("Reverb").unwrap().len(), 6);
        db.delete_effect_preset("Reverb", "My Custom").unwrap();
        assert_eq!(db.get_effect_presets("Reverb").unwrap().len(), 5);
    }

    #[test]
    fn pronunciation_entries_round_trip() {
        let db = PreferencesDb::open_in_memory().unwrap();
        db.upsert_pronunciation("global", "SQL", "sequel").unwrap();
        let entries = db.get_pronunciation_entries("global").unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].phoneme, "sequel");
        db.delete_pronunciation(entries[0].id).unwrap();
        assert!(db.get_pronunciation_entries("global").unwrap().is_empty());
    }

    #[test]
    fn saved_scanners_upsert_preserves_discovered_via_when_not_overwritten() {
        let db = PreferencesDb::open_in_memory().unwrap();
        let row = SavedScannerRow {
            id: 0,
            name: "Pantum M6550NW".to_string(),
            protocol: "eSCL".to_string(),
            endpoint: "https://192.168.1.50:443".to_string(),
            discovered_via: Some("mDNS".to_string()),
            last_seen: None,
            is_favorite: false,
        };
        let id = db.upsert_saved_scanner(&row).unwrap();

        // Re-upsert with discovered_via = None - COALESCE should keep the
        // original "mDNS" value, matching the C# original's SQL exactly.
        let row2 = SavedScannerRow { discovered_via: None, is_favorite: true, ..row };
        db.upsert_saved_scanner(&row2).unwrap();

        let scanners = db.get_saved_scanners().unwrap();
        assert_eq!(scanners.len(), 1);
        assert_eq!(scanners[0].id, id);
        assert_eq!(scanners[0].discovered_via.as_deref(), Some("mDNS"));
        assert!(scanners[0].is_favorite);
    }
}
