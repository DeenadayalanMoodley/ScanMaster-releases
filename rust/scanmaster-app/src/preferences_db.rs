//! SQLite-backed preferences store - Rust port of
//! `legacy/ScanMaster.Core/Preferences/PreferencesDb.cs`, via `rusqlite` (bundled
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

#![allow(dead_code)]

use rusqlite::{params, Connection, OptionalExtension};
use scanmaster_core::audio_effects::{
    ChorusParams, CompressionParams, DistortionParams, EchoParams, EqualizerParams, FlangerParams,
    GargleParams, ReverbParams, VoiceEffectSettings,
};
use windows::Win32::Security::Cryptography::{
    CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
};

const ENCRYPTED_PREFIX: &str = "enc:v1:";
/// Settings of a portable copy: AES-256-GCM with a key kept in the
/// database itself, so they can be read on any computer the copy is
/// taken to. (`enc:v1:` is Windows DPAPI, which only the same Windows user
/// on the same computer can read.)
const PORTABLE_PREFIX: &str = "enc:p1:";
const SETTINGS_ENTROPY: &[u8] = b"ScanMaster.PreferencesDb.Settings.v1";
/// Set once the saved rates and pitches are in units (see `migrate_speech_units`).
const SPEECH_UNITS_KEY: &str = "prefs.speech_units";

/// The 22 real typed columns `speech_profiles`/`element_speech_styles`
/// carry for `VoiceEffectSettings` - real gap closed here (user-reported:
/// "should we not have a table for each effect... why are we using a
/// json file to store the effects"): a NULL value in a given effect's
/// first-listed column means that effect is off; a non-NULL value means
/// it's on (other columns for that effect fall back to that effect's own
/// `Default` if somehow NULL while the first isn't, which normal writes
/// through `write_effects_columns` never produce). Order here MUST match
/// `effects_from_row`'s `base + N` offsets and every SELECT that reads
/// these columns.
const EFFECT_COLUMNS: [(&str, &str); 22] = [
    ("reverb_mix", "REAL"), ("reverb_room_size", "REAL"),
    ("echo_delay_ms", "REAL"), ("echo_feedback", "REAL"), ("echo_mix", "REAL"),
    ("compression_threshold_db", "REAL"), ("compression_ratio", "REAL"),
    ("chorus_mix", "REAL"), ("chorus_depth_ms", "REAL"), ("chorus_rate_hz", "REAL"), ("chorus_feedback", "REAL"),
    ("distortion_gain_db", "REAL"), ("distortion_edge", "REAL"),
    ("flanger_mix", "REAL"), ("flanger_depth_ms", "REAL"), ("flanger_rate_hz", "REAL"), ("flanger_feedback", "REAL"),
    ("gargle_rate_hz", "REAL"), ("gargle_square_wave", "INTEGER"),
    ("eq_bass_db", "REAL"), ("eq_mid_db", "REAL"), ("eq_treble_db", "REAL"),
];

/// Reconstructs a `VoiceEffectSettings` from 22 sequential columns of a
/// query result, starting at `base` - the reader half of
/// `PreferencesDb::write_effects_columns`.
fn effects_from_row(row: &rusqlite::Row, base: usize) -> rusqlite::Result<VoiceEffectSettings> {
    let reverb_mix: Option<f64> = row.get(base)?;
    let reverb_room: Option<f64> = row.get(base + 1)?;
    let echo_delay: Option<f64> = row.get(base + 2)?;
    let echo_feedback: Option<f64> = row.get(base + 3)?;
    let echo_mix: Option<f64> = row.get(base + 4)?;
    let comp_threshold: Option<f64> = row.get(base + 5)?;
    let comp_ratio: Option<f64> = row.get(base + 6)?;
    let chorus_mix: Option<f64> = row.get(base + 7)?;
    let chorus_depth: Option<f64> = row.get(base + 8)?;
    let chorus_rate: Option<f64> = row.get(base + 9)?;
    let chorus_feedback: Option<f64> = row.get(base + 10)?;
    let dist_gain: Option<f64> = row.get(base + 11)?;
    let dist_edge: Option<f64> = row.get(base + 12)?;
    let flanger_mix: Option<f64> = row.get(base + 13)?;
    let flanger_depth: Option<f64> = row.get(base + 14)?;
    let flanger_rate: Option<f64> = row.get(base + 15)?;
    let flanger_feedback: Option<f64> = row.get(base + 16)?;
    let gargle_rate: Option<f64> = row.get(base + 17)?;
    let gargle_square: Option<f64> = row.get(base + 18)?;
    let eq_bass: Option<f64> = row.get(base + 19)?;
    let eq_mid: Option<f64> = row.get(base + 20)?;
    let eq_treble: Option<f64> = row.get(base + 21)?;

    Ok(VoiceEffectSettings {
        reverb: reverb_mix.map(|mix| ReverbParams { mix: mix as f32, room_size: reverb_room.unwrap_or(0.5) as f32 }),
        echo: echo_delay.map(|delay_ms| EchoParams {
            delay_ms: delay_ms as f32,
            feedback: echo_feedback.unwrap_or(0.35) as f32,
            mix: echo_mix.unwrap_or(0.3) as f32,
        }),
        compression: comp_threshold.map(|threshold_db| CompressionParams { threshold_db: threshold_db as f32, ratio: comp_ratio.unwrap_or(3.0) as f32 }),
        chorus: chorus_mix.map(|mix| ChorusParams {
            mix: mix as f32,
            depth_ms: chorus_depth.unwrap_or(4.0) as f32,
            rate_hz: chorus_rate.unwrap_or(1.0) as f32,
            feedback: chorus_feedback.unwrap_or(0.15) as f32,
        }),
        distortion: dist_gain.map(|gain_db| DistortionParams { gain_db: gain_db as f32, edge: dist_edge.unwrap_or(30.0) as f32 }),
        flanger: flanger_mix.map(|mix| FlangerParams {
            mix: mix as f32,
            depth_ms: flanger_depth.unwrap_or(2.5) as f32,
            rate_hz: flanger_rate.unwrap_or(0.3) as f32,
            feedback: flanger_feedback.unwrap_or(0.4) as f32,
        }),
        gargle: gargle_rate.map(|rate_hz| GargleParams { rate_hz: rate_hz as f32, square_wave: gargle_square.unwrap_or(1.0) != 0.0 }),
        equalizer: eq_bass.map(|bass_db| EqualizerParams { bass_db: bass_db as f32, mid_db: eq_mid.unwrap_or(0.0) as f32, treble_db: eq_treble.unwrap_or(0.0) as f32 }),
    })
}

/// A named, reusable preset for one effect type - one row per preset,
/// with real typed columns for that effect's own params (see
/// `PreferencesDb::get_reverb_presets` and its 7 siblings). Generic over
/// the effect's own params struct so all 8 CRUD blocks share one result
/// shape.
#[derive(Debug, Clone, PartialEq)]
pub struct NamedPreset<T> {
    pub id: i64,
    pub name: String,
    pub params: T,
}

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
    pub effects: VoiceEffectSettings,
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
    pub effects: VoiceEffectSettings,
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
    /// The portable copy's settings key; `None` for an installed copy.
    portable_key: Option<[u8; 32]>,
}

impl PreferencesDb {
    pub fn open(db_path: &std::path::Path) -> Result<Self, String> {
        if let Some(dir) = db_path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let conn = Connection::open(db_path).map_err(|e| format!("failed to open preferences DB: {e}"))?;
        let mut db = Self { conn, portable_key: None };
        db.init_schema()?;
        // A portable copy keeps its database next to `portable.marker`.
        let portable = db_path.parent().is_some_and(|dir| dir.join("portable.marker").exists());
        if portable {
            db.make_portable()?;
        } else {
            db.adopt_portable_settings();
        }
        db.migrate_speech_units();
        Ok(db)
    }

    /// The speech rate and pitch used to be whole steps (-10..10); they are now units of 1 % (-50..50, five to a step, see
    /// `speech_levels`). A database from before has its saved rates and pitches (the reading rate, the profiles' rates, and
    /// every element style's rate and pitch) multiplied by five, once.
    fn migrate_speech_units(&self) {
        if self.get_setting(SPEECH_UNITS_KEY).is_some() {
            return;
        }
        let times = scanmaster_core::speech_levels::UNITS_PER_STEP;
        let _ = self.conn.execute("UPDATE speech_profiles SET rate = rate * ?1 WHERE rate IS NOT NULL", params![times]);
        let _ = self.conn.execute("UPDATE element_speech_styles SET rate = rate * ?1 WHERE rate IS NOT NULL", params![times]);
        let _ = self.conn.execute("UPDATE element_speech_styles SET pitch = pitch * ?1 WHERE pitch IS NOT NULL", params![times]);
        for key in ["prefs.speech_rate", "prefs.speech_sapi_rate"] {
            if let Some(steps) = self.get_setting(key).and_then(|v| v.parse::<i32>().ok()) {
                let _ = self.set_setting_int(key, scanmaster_core::speech_levels::from_steps(steps));
            }
        }
        let _ = self.set_setting(SPEECH_UNITS_KEY, "1");
    }

    /// An installed copy given a portable copy's database (copied over by hand): its settings are
    /// `enc:p1:`, readable only with the key kept in the database. They are converted to this
    /// computer's own protection, so the API keys and other settings come across, and the key is
    /// removed once nothing needs it.
    fn adopt_portable_settings(&mut self) {
        let Ok(key) = self.conn.query_row("SELECT key FROM portable_secret WHERE id = 1", [], |r| r.get::<_, Vec<u8>>(0)) else { return };
        let Ok(key) = <[u8; 32]>::try_from(key) else { return };
        let rows: Vec<(String, String)> = {
            let Ok(mut stmt) = self.conn.prepare("SELECT key, value FROM settings WHERE value LIKE 'enc:p1:%'") else { return };
            let Ok(found) = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))) else { return };
            found.filter_map(Result::ok).collect()
        };
        let mut all_converted = true;
        for (name, raw) in rows {
            match portable_decrypt(&key, &raw) {
                Some(plain) => match encrypt(&plain) {
                    Ok(sealed) if self.conn.execute("UPDATE settings SET value = ?2 WHERE key = ?1", params![name, sealed]).is_ok() => {}
                    _ => all_converted = false,
                },
                None => all_converted = false,
            }
        }
        if all_converted {
            let _ = self.conn.execute_batch("DROP TABLE IF EXISTS portable_secret;");
        }
    }

    pub fn open_in_memory() -> Result<Self, String> {
        let conn = Connection::open_in_memory().map_err(|e| e.to_string())?;
        let db = Self { conn, portable_key: None };
        db.init_schema()?;
        let _ = db.set_setting(SPEECH_UNITS_KEY, "1");
        Ok(db)
    }

    /// Makes this a portable copy's database: settings (API keys included)
    /// are stored so that any computer can read them. API keys entered on
    /// one computer used to read back as blank on any other, and saving
    /// Preferences there then wrote the blanks over them. Settings this
    /// computer can still read are converted now.
    fn make_portable(&mut self) -> Result<(), String> {
        self.conn
            .execute_batch("CREATE TABLE IF NOT EXISTS portable_secret (id INTEGER PRIMARY KEY CHECK (id = 1), key BLOB NOT NULL);")
            .map_err(|e| e.to_string())?;
        let fresh: [u8; 32] = rand::random();
        self.conn
            .execute("INSERT OR IGNORE INTO portable_secret (id, key) VALUES (1, ?1)", params![fresh.to_vec()])
            .map_err(|e| e.to_string())?;
        let key: Vec<u8> = self.conn.query_row("SELECT key FROM portable_secret WHERE id = 1", [], |r| r.get(0)).map_err(|e| e.to_string())?;
        self.portable_key = Some(key.try_into().map_err(|_| "bad portable settings key".to_string())?);
        let machine_bound: Vec<(String, String)> = {
            let mut stmt = self
                .conn
                .prepare("SELECT key, value FROM settings WHERE value LIKE 'enc:v1:%' OR value NOT LIKE 'enc:%'")
                .map_err(|e| e.to_string())?;
            let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?.unwrap_or_default()))).map_err(|e| e.to_string())?;
            rows.filter_map(Result::ok).collect()
        };
        for (key, raw) in machine_bound {
            // Ones encrypted on another computer stay as they are; that
            // computer converts them when the copy next runs there.
            let plain = if raw.starts_with(ENCRYPTED_PREFIX) { try_decrypt(&raw) } else { Some(raw) };
            if let Some(plain) = plain {
                let _ = self.set_setting(&key, &plain);
            }
        }
        Ok(())
    }

    /// The stored value of `raw` in plain text, or `None` when this
    /// computer can't read it.
    fn decrypt_stored(&self, raw: &str) -> Option<String> {
        if raw.starts_with(PORTABLE_PREFIX) {
            return portable_decrypt(self.portable_key.as_ref()?, raw);
        }
        try_decrypt(raw)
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
            CREATE TABLE IF NOT EXISTS sound_effect_presets (
                name      TEXT NOT NULL PRIMARY KEY COLLATE NOCASE,
                settings  TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS effect_presets (
                id           INTEGER PRIMARY KEY,
                effect_type  TEXT NOT NULL,
                name         TEXT NOT NULL,
                params_json  TEXT NOT NULL,
                UNIQUE(effect_type, name)
            );
            CREATE TABLE IF NOT EXISTS reverb_presets (
                id        INTEGER PRIMARY KEY,
                name      TEXT NOT NULL UNIQUE,
                mix       REAL NOT NULL,
                room_size REAL NOT NULL
            );
            CREATE TABLE IF NOT EXISTS echo_presets (
                id        INTEGER PRIMARY KEY,
                name      TEXT NOT NULL UNIQUE,
                delay_ms  REAL NOT NULL,
                feedback  REAL NOT NULL,
                mix       REAL NOT NULL
            );
            CREATE TABLE IF NOT EXISTS compression_presets (
                id            INTEGER PRIMARY KEY,
                name          TEXT NOT NULL UNIQUE,
                threshold_db  REAL NOT NULL,
                ratio         REAL NOT NULL
            );
            CREATE TABLE IF NOT EXISTS chorus_presets (
                id        INTEGER PRIMARY KEY,
                name      TEXT NOT NULL UNIQUE,
                mix       REAL NOT NULL,
                depth_ms  REAL NOT NULL,
                rate_hz   REAL NOT NULL,
                feedback  REAL NOT NULL
            );
            CREATE TABLE IF NOT EXISTS distortion_presets (
                id        INTEGER PRIMARY KEY,
                name      TEXT NOT NULL UNIQUE,
                gain_db   REAL NOT NULL,
                edge      REAL NOT NULL
            );
            CREATE TABLE IF NOT EXISTS flanger_presets (
                id        INTEGER PRIMARY KEY,
                name      TEXT NOT NULL UNIQUE,
                mix       REAL NOT NULL,
                depth_ms  REAL NOT NULL,
                rate_hz   REAL NOT NULL,
                feedback  REAL NOT NULL
            );
            CREATE TABLE IF NOT EXISTS gargle_presets (
                id           INTEGER PRIMARY KEY,
                name         TEXT NOT NULL UNIQUE,
                rate_hz      REAL NOT NULL,
                square_wave  INTEGER NOT NULL
            );
            CREATE TABLE IF NOT EXISTS equalizer_presets (
                id         INTEGER PRIMARY KEY,
                name       TEXT NOT NULL UNIQUE,
                bass_db    REAL NOT NULL,
                mid_db     REAL NOT NULL,
                treble_db  REAL NOT NULL
            );
        "#,
            )
            .map_err(|e| format!("failed to init schema: {e}"))?;

        // Migrations - ADD COLUMN errors (already exists) are ignored,
        // matching the C# original's TryExecute.
        // The dictionary's scopes used to be a fixed list: SAPI 5 spelt in capitals, and a language
        // that nothing ever offered a way to match. Entries move to the scopes the dialog uses now.
        let _ = self.conn.execute("UPDATE OR IGNORE pronunciation_dict SET scope = 'engine:sapi5' WHERE scope = 'engine:SAPI5'", []);
        let _ = self.conn.execute("UPDATE OR IGNORE pronunciation_dict SET scope = 'global' WHERE scope LIKE 'language:%'", []);
        let _ = self.conn.execute("ALTER TABLE speech_profiles ADD COLUMN is_active INTEGER DEFAULT 0", []);
        let _ = self.conn.execute("ALTER TABLE speech_profiles ADD COLUMN output_device_id TEXT DEFAULT NULL", []);
        let _ = self.conn.execute("ALTER TABLE speech_profiles ADD COLUMN pan REAL DEFAULT 0", []);
        // `effects` (a JSON blob) is superseded by the 22 real typed
        // columns below - real gap closed here (user-reported: "should we
        // not have a table for each effect... why are we using a json
        // file to store the effects"). The column itself is kept (never
        // dropped, matching this file's own additive-migration
        // convention) purely as a one-time migration source for any row
        // saved by the previous, JSON-only version of this feature - see
        // `migrate_legacy_effects_column`.
        let _ = self.conn.execute("ALTER TABLE speech_profiles ADD COLUMN effects TEXT DEFAULT NULL", []);
        let _ = self.conn.execute("ALTER TABLE element_speech_styles ADD COLUMN pan REAL DEFAULT 0", []);
        let _ = self.conn.execute("ALTER TABLE element_speech_styles ADD COLUMN effects TEXT DEFAULT NULL", []);
        for table in ["speech_profiles", "element_speech_styles"] {
            for (col, sql_type) in EFFECT_COLUMNS {
                let _ = self.conn.execute(&format!("ALTER TABLE {table} ADD COLUMN {col} {sql_type} DEFAULT NULL"), []);
            }
        }
        // Real gap closed here (user-reported: "in the speech elements
        // panel, we need to have a pause before and a pause after each
        // element") - genuinely new, not a C# parity port: C#'s own
        // `ElementSpeechStyle` has no equivalent field at all.
        let _ = self.conn.execute("ALTER TABLE element_speech_styles ADD COLUMN pause_before_ms INTEGER DEFAULT 0", []);
        let _ = self.conn.execute("ALTER TABLE element_speech_styles ADD COLUMN pause_after_ms INTEGER DEFAULT 0", []);

        self.migrate_legacy_effects_column("speech_profiles")?;
        self.migrate_legacy_effects_column("element_speech_styles")?;

        self.seed_built_in_effect_presets()?;
        self.seed_built_in_typed_effect_presets()?;
        Ok(())
    }

    /// One-time migration: copies any pre-existing `effects` JSON blob
    /// (written by the version of this feature that stored effects as a
    /// single JSON column) into the 22 real typed columns added above,
    /// then clears the old column so this never re-runs for that row -
    /// without that clear, a later edit made through the new column-based
    /// path would be silently overwritten back to the stale JSON snapshot
    /// on the next app start.
    fn migrate_legacy_effects_column(&self, table: &str) -> Result<(), String> {
        let mut stmt = self
            .conn
            .prepare(&format!("SELECT id, effects FROM {table} WHERE effects IS NOT NULL"))
            .map_err(|e| e.to_string())?;
        let rows: Vec<(i64, String)> = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .map_err(|e| e.to_string())?
            .collect::<Result<_, _>>()
            .map_err(|e| e.to_string())?;
        drop(stmt);
        for (id, json) in rows {
            let effects = VoiceEffectSettings::from_json(Some(&json));
            self.write_effects_columns(table, id, &effects)?;
            self.conn.execute(&format!("UPDATE {table} SET effects = NULL WHERE id = ?1"), params![id]).map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    /// Writes the 22 typed effect columns for one existing row by id -
    /// used only by `migrate_legacy_effects_column` (the normal
    /// create/update paths go through `upsert_speech_profile`/
    /// `upsert_element_speech_style`, which set these columns as part of
    /// their own single INSERT ... ON CONFLICT).
    fn write_effects_columns(&self, table: &str, id: i64, e: &VoiceEffectSettings) -> Result<(), String> {
        let sql = format!(
            "UPDATE {table} SET \
                reverb_mix=?1, reverb_room_size=?2, \
                echo_delay_ms=?3, echo_feedback=?4, echo_mix=?5, \
                compression_threshold_db=?6, compression_ratio=?7, \
                chorus_mix=?8, chorus_depth_ms=?9, chorus_rate_hz=?10, chorus_feedback=?11, \
                distortion_gain_db=?12, distortion_edge=?13, \
                flanger_mix=?14, flanger_depth_ms=?15, flanger_rate_hz=?16, flanger_feedback=?17, \
                gargle_rate_hz=?18, gargle_square_wave=?19, \
                eq_bass_db=?20, eq_mid_db=?21, eq_treble_db=?22 \
             WHERE id = ?23"
        );
        self.conn
            .execute(
                &sql,
                params![
                    e.reverb.map(|x| x.mix as f64), e.reverb.map(|x| x.room_size as f64),
                    e.echo.map(|x| x.delay_ms as f64), e.echo.map(|x| x.feedback as f64), e.echo.map(|x| x.mix as f64),
                    e.compression.map(|x| x.threshold_db as f64), e.compression.map(|x| x.ratio as f64),
                    e.chorus.map(|x| x.mix as f64), e.chorus.map(|x| x.depth_ms as f64), e.chorus.map(|x| x.rate_hz as f64), e.chorus.map(|x| x.feedback as f64),
                    e.distortion.map(|x| x.gain_db as f64), e.distortion.map(|x| x.edge as f64),
                    e.flanger.map(|x| x.mix as f64), e.flanger.map(|x| x.depth_ms as f64), e.flanger.map(|x| x.rate_hz as f64), e.flanger.map(|x| x.feedback as f64),
                    e.gargle.map(|x| x.rate_hz as f64), e.gargle.map(|x| if x.square_wave { 1.0 } else { 0.0 }),
                    e.equalizer.map(|x| x.bass_db as f64), e.equalizer.map(|x| x.mid_db as f64), e.equalizer.map(|x| x.treble_db as f64),
                    id,
                ],
            )
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    // ── Settings ─────────────────────────────────────────────────────

    pub fn get_setting(&self, key: &str) -> Option<String> {
        let raw: Option<String> =
            self.conn.query_row("SELECT value FROM settings WHERE key = ?1", params![key], |r| r.get(0)).optional().ok().flatten();
        let raw = raw?;

        if !raw.starts_with("enc:") {
            // Legacy rows (pre-encryption) are auto-migrated when read.
            let _ = self.set_setting(key, &raw);
            return Some(raw);
        }
        self.decrypt_stored(&raw)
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
        // A value this computer can't read (saved on another computer) shows
        // as blank; saving that blank back must not wipe it.
        if value.is_empty() {
            let raw: Option<String> =
                self.conn.query_row("SELECT value FROM settings WHERE key = ?1", params![key], |r| r.get(0)).optional().ok().flatten();
            if raw.is_some_and(|raw| raw.starts_with("enc:") && self.decrypt_stored(&raw).is_none()) {
                return Ok(());
            }
        }
        let encrypted = match &self.portable_key {
            Some(k) => portable_encrypt(k, value)?,
            None => encrypt(value)?,
        };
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
                "SELECT id, name, engine, voice, rate, volume, is_active, output_device_id, pan, \
                 reverb_mix, reverb_room_size, echo_delay_ms, echo_feedback, echo_mix, \
                 compression_threshold_db, compression_ratio, \
                 chorus_mix, chorus_depth_ms, chorus_rate_hz, chorus_feedback, \
                 distortion_gain_db, distortion_edge, \
                 flanger_mix, flanger_depth_ms, flanger_rate_hz, flanger_feedback, \
                 gargle_rate_hz, gargle_square_wave, eq_bass_db, eq_mid_db, eq_treble_db \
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
                    effects: effects_from_row(r, 9)?,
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
        let e = &p.effects;
        self.conn
            .execute(
                "INSERT INTO speech_profiles (name, engine, voice, rate, volume, is_active, output_device_id, pan, \
                     reverb_mix, reverb_room_size, echo_delay_ms, echo_feedback, echo_mix, \
                     compression_threshold_db, compression_ratio, \
                     chorus_mix, chorus_depth_ms, chorus_rate_hz, chorus_feedback, \
                     distortion_gain_db, distortion_edge, \
                     flanger_mix, flanger_depth_ms, flanger_rate_hz, flanger_feedback, \
                     gargle_rate_hz, gargle_square_wave, eq_bass_db, eq_mid_db, eq_treble_db) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?23, ?24, ?25, ?26, ?27, ?28, ?29, ?30) \
                 ON CONFLICT(name) DO UPDATE SET \
                     engine=excluded.engine, voice=excluded.voice, \
                     rate=excluded.rate, volume=excluded.volume, is_active=excluded.is_active, \
                     output_device_id=excluded.output_device_id, pan=excluded.pan, \
                     reverb_mix=excluded.reverb_mix, reverb_room_size=excluded.reverb_room_size, \
                     echo_delay_ms=excluded.echo_delay_ms, echo_feedback=excluded.echo_feedback, echo_mix=excluded.echo_mix, \
                     compression_threshold_db=excluded.compression_threshold_db, compression_ratio=excluded.compression_ratio, \
                     chorus_mix=excluded.chorus_mix, chorus_depth_ms=excluded.chorus_depth_ms, chorus_rate_hz=excluded.chorus_rate_hz, chorus_feedback=excluded.chorus_feedback, \
                     distortion_gain_db=excluded.distortion_gain_db, distortion_edge=excluded.distortion_edge, \
                     flanger_mix=excluded.flanger_mix, flanger_depth_ms=excluded.flanger_depth_ms, flanger_rate_hz=excluded.flanger_rate_hz, flanger_feedback=excluded.flanger_feedback, \
                     gargle_rate_hz=excluded.gargle_rate_hz, gargle_square_wave=excluded.gargle_square_wave, \
                     eq_bass_db=excluded.eq_bass_db, eq_mid_db=excluded.eq_mid_db, eq_treble_db=excluded.eq_treble_db",
                params![
                    p.name, p.engine, p.voice, p.rate, p.volume, p.is_active as i32, p.output_device_id, p.pan as f64,
                    e.reverb.map(|x| x.mix as f64), e.reverb.map(|x| x.room_size as f64),
                    e.echo.map(|x| x.delay_ms as f64), e.echo.map(|x| x.feedback as f64), e.echo.map(|x| x.mix as f64),
                    e.compression.map(|x| x.threshold_db as f64), e.compression.map(|x| x.ratio as f64),
                    e.chorus.map(|x| x.mix as f64), e.chorus.map(|x| x.depth_ms as f64), e.chorus.map(|x| x.rate_hz as f64), e.chorus.map(|x| x.feedback as f64),
                    e.distortion.map(|x| x.gain_db as f64), e.distortion.map(|x| x.edge as f64),
                    e.flanger.map(|x| x.mix as f64), e.flanger.map(|x| x.depth_ms as f64), e.flanger.map(|x| x.rate_hz as f64), e.flanger.map(|x| x.feedback as f64),
                    e.gargle.map(|x| x.rate_hz as f64), e.gargle.map(|x| if x.square_wave { 1.0 } else { 0.0 }),
                    e.equalizer.map(|x| x.bass_db as f64), e.equalizer.map(|x| x.mid_db as f64), e.equalizer.map(|x| x.treble_db as f64),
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
                "SELECT id, element, voice_id, rate, volume, pitch, pan, \
                 reverb_mix, reverb_room_size, echo_delay_ms, echo_feedback, echo_mix, \
                 compression_threshold_db, compression_ratio, \
                 chorus_mix, chorus_depth_ms, chorus_rate_hz, chorus_feedback, \
                 distortion_gain_db, distortion_edge, \
                 flanger_mix, flanger_depth_ms, flanger_rate_hz, flanger_feedback, \
                 gargle_rate_hz, gargle_square_wave, eq_bass_db, eq_mid_db, eq_treble_db, \
                 pause_before_ms, pause_after_ms \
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
                    effects: effects_from_row(r, 7)?,
                    pause_before_ms: r.get::<_, Option<i32>>(29)?.unwrap_or(0),
                    pause_after_ms: r.get::<_, Option<i32>>(30)?.unwrap_or(0),
                })
            })
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())
    }

    pub fn get_element_speech_style(&self, profile_id: i64, element: &str) -> Result<Option<ElementSpeechStyle>, String> {
        self.conn
            .query_row(
                "SELECT id, voice_id, rate, volume, pitch, pan, \
                 reverb_mix, reverb_room_size, echo_delay_ms, echo_feedback, echo_mix, \
                 compression_threshold_db, compression_ratio, \
                 chorus_mix, chorus_depth_ms, chorus_rate_hz, chorus_feedback, \
                 distortion_gain_db, distortion_edge, \
                 flanger_mix, flanger_depth_ms, flanger_rate_hz, flanger_feedback, \
                 gargle_rate_hz, gargle_square_wave, eq_bass_db, eq_mid_db, eq_treble_db, \
                 pause_before_ms, pause_after_ms \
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
                        effects: effects_from_row(r, 6)?,
                        pause_before_ms: r.get::<_, Option<i32>>(28)?.unwrap_or(0),
                        pause_after_ms: r.get::<_, Option<i32>>(29)?.unwrap_or(0),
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
        effects: &VoiceEffectSettings,
        pause_before_ms: i32,
        pause_after_ms: i32,
    ) -> Result<(), String> {
        let e = effects;
        self.conn
            .execute(
                "INSERT INTO element_speech_styles (profile_id, element, voice_id, rate, volume, pitch, pan, \
                     reverb_mix, reverb_room_size, echo_delay_ms, echo_feedback, echo_mix, \
                     compression_threshold_db, compression_ratio, \
                     chorus_mix, chorus_depth_ms, chorus_rate_hz, chorus_feedback, \
                     distortion_gain_db, distortion_edge, \
                     flanger_mix, flanger_depth_ms, flanger_rate_hz, flanger_feedback, \
                     gargle_rate_hz, gargle_square_wave, eq_bass_db, eq_mid_db, eq_treble_db, \
                     pause_before_ms, pause_after_ms) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?23, ?24, ?25, ?26, ?27, ?28, ?29, ?30, ?31) \
                 ON CONFLICT(profile_id, element) DO UPDATE SET \
                     voice_id=excluded.voice_id, rate=excluded.rate, \
                     volume=excluded.volume, pitch=excluded.pitch, pan=excluded.pan, \
                     reverb_mix=excluded.reverb_mix, reverb_room_size=excluded.reverb_room_size, \
                     echo_delay_ms=excluded.echo_delay_ms, echo_feedback=excluded.echo_feedback, echo_mix=excluded.echo_mix, \
                     compression_threshold_db=excluded.compression_threshold_db, compression_ratio=excluded.compression_ratio, \
                     chorus_mix=excluded.chorus_mix, chorus_depth_ms=excluded.chorus_depth_ms, chorus_rate_hz=excluded.chorus_rate_hz, chorus_feedback=excluded.chorus_feedback, \
                     distortion_gain_db=excluded.distortion_gain_db, distortion_edge=excluded.distortion_edge, \
                     flanger_mix=excluded.flanger_mix, flanger_depth_ms=excluded.flanger_depth_ms, flanger_rate_hz=excluded.flanger_rate_hz, flanger_feedback=excluded.flanger_feedback, \
                     gargle_rate_hz=excluded.gargle_rate_hz, gargle_square_wave=excluded.gargle_square_wave, \
                     eq_bass_db=excluded.eq_bass_db, eq_mid_db=excluded.eq_mid_db, eq_treble_db=excluded.eq_treble_db, \
                     pause_before_ms=excluded.pause_before_ms, pause_after_ms=excluded.pause_after_ms",
                params![
                    profile_id, element, voice_id, rate, volume, pitch, pan as f64,
                    e.reverb.map(|x| x.mix as f64), e.reverb.map(|x| x.room_size as f64),
                    e.echo.map(|x| x.delay_ms as f64), e.echo.map(|x| x.feedback as f64), e.echo.map(|x| x.mix as f64),
                    e.compression.map(|x| x.threshold_db as f64), e.compression.map(|x| x.ratio as f64),
                    e.chorus.map(|x| x.mix as f64), e.chorus.map(|x| x.depth_ms as f64), e.chorus.map(|x| x.rate_hz as f64), e.chorus.map(|x| x.feedback as f64),
                    e.distortion.map(|x| x.gain_db as f64), e.distortion.map(|x| x.edge as f64),
                    e.flanger.map(|x| x.mix as f64), e.flanger.map(|x| x.depth_ms as f64), e.flanger.map(|x| x.rate_hz as f64), e.flanger.map(|x| x.feedback as f64),
                    e.gargle.map(|x| x.rate_hz as f64), e.gargle.map(|x| if x.square_wave { 1.0 } else { 0.0 }),
                    e.equalizer.map(|x| x.bass_db as f64), e.equalizer.map(|x| x.mid_db as f64), e.equalizer.map(|x| x.treble_db as f64),
                    pause_before_ms, pause_after_ms,
                ],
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
            if let Ok(mut style) = serde_json::from_str::<scanmaster_core::dom::Style>(&json) {
                scanmaster_core::builtin_styles::repair_legacy_size(&mut style);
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
        Ok(json.and_then(|j| serde_json::from_str::<scanmaster_core::dom::Style>(&j).ok()).map(|mut s| {
            scanmaster_core::builtin_styles::repair_legacy_size(&mut s);
            s
        }))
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

    // ── Sound effect presets (imported; see `effect_presets`) ────────

    /// (name, settings), A to Z. A row that can't be read is left out.
    pub fn get_sound_effect_presets(&self) -> Result<Vec<(String, VoiceEffectSettings)>, String> {
        let mut stmt = self.conn.prepare("SELECT name, settings FROM sound_effect_presets ORDER BY name").map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
            .map_err(|e| e.to_string())?;
        let rows = rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())?;
        Ok(rows.into_iter().map(|(n, j)| (n, VoiceEffectSettings::from_json(Some(&j)))).filter(|(_, s)| !s.is_no_op()).collect())
    }

    pub fn upsert_sound_effect_preset(&self, name: &str, settings: &VoiceEffectSettings) -> Result<(), String> {
        let json = settings.to_json().ok_or("the preset turns no effect on")?;
        self.conn
            .execute(
                "INSERT INTO sound_effect_presets (name, settings) VALUES (?1, ?2) \
                 ON CONFLICT(name) DO UPDATE SET settings = excluded.settings",
                params![name, json],
            )
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn delete_sound_effect_preset(&self, name: &str) -> Result<(), String> {
        self.conn.execute("DELETE FROM sound_effect_presets WHERE name = ?1", params![name]).map_err(|e| e.to_string())?;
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

    // ── Typed effect presets (one real table per effect type) ─────────
    // Real gap closed here (user-reported: "should we not have a table
    // for each effect... each row will be a preset" - a follow-up on the
    // effects_json/DB-storage question above): supersedes the generic
    // `effect_presets`/`EffectPreset` pair above for any NEW preset
    // work. That old pair is kept as-is, unused, for backward
    // compatibility with an older binary that might still read it -
    // never dropped, matching this file's own additive-only convention.

    pub fn get_reverb_presets(&self) -> Result<Vec<NamedPreset<ReverbParams>>, String> {
        let mut stmt = self.conn.prepare("SELECT id, name, mix, room_size FROM reverb_presets ORDER BY name").map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| Ok(NamedPreset { id: r.get(0)?, name: r.get(1)?, params: ReverbParams { mix: r.get::<_, f64>(2)? as f32, room_size: r.get::<_, f64>(3)? as f32 } }))
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())
    }

    pub fn upsert_reverb_preset(&self, name: &str, p: &ReverbParams) -> Result<(), String> {
        self.conn
            .execute(
                "INSERT INTO reverb_presets (name, mix, room_size) VALUES (?1, ?2, ?3) \
                 ON CONFLICT(name) DO UPDATE SET mix=excluded.mix, room_size=excluded.room_size",
                params![name, p.mix as f64, p.room_size as f64],
            )
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn delete_reverb_preset(&self, name: &str) -> Result<(), String> {
        self.conn.execute("DELETE FROM reverb_presets WHERE name = ?1", params![name]).map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn get_echo_presets(&self) -> Result<Vec<NamedPreset<EchoParams>>, String> {
        let mut stmt = self.conn.prepare("SELECT id, name, delay_ms, feedback, mix FROM echo_presets ORDER BY name").map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| {
                Ok(NamedPreset { id: r.get(0)?, name: r.get(1)?, params: EchoParams { delay_ms: r.get::<_, f64>(2)? as f32, feedback: r.get::<_, f64>(3)? as f32, mix: r.get::<_, f64>(4)? as f32 } })
            })
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())
    }

    pub fn upsert_echo_preset(&self, name: &str, p: &EchoParams) -> Result<(), String> {
        self.conn
            .execute(
                "INSERT INTO echo_presets (name, delay_ms, feedback, mix) VALUES (?1, ?2, ?3, ?4) \
                 ON CONFLICT(name) DO UPDATE SET delay_ms=excluded.delay_ms, feedback=excluded.feedback, mix=excluded.mix",
                params![name, p.delay_ms as f64, p.feedback as f64, p.mix as f64],
            )
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn delete_echo_preset(&self, name: &str) -> Result<(), String> {
        self.conn.execute("DELETE FROM echo_presets WHERE name = ?1", params![name]).map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn get_compression_presets(&self) -> Result<Vec<NamedPreset<CompressionParams>>, String> {
        let mut stmt = self.conn.prepare("SELECT id, name, threshold_db, ratio FROM compression_presets ORDER BY name").map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| Ok(NamedPreset { id: r.get(0)?, name: r.get(1)?, params: CompressionParams { threshold_db: r.get::<_, f64>(2)? as f32, ratio: r.get::<_, f64>(3)? as f32 } }))
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())
    }

    pub fn upsert_compression_preset(&self, name: &str, p: &CompressionParams) -> Result<(), String> {
        self.conn
            .execute(
                "INSERT INTO compression_presets (name, threshold_db, ratio) VALUES (?1, ?2, ?3) \
                 ON CONFLICT(name) DO UPDATE SET threshold_db=excluded.threshold_db, ratio=excluded.ratio",
                params![name, p.threshold_db as f64, p.ratio as f64],
            )
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn delete_compression_preset(&self, name: &str) -> Result<(), String> {
        self.conn.execute("DELETE FROM compression_presets WHERE name = ?1", params![name]).map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn get_chorus_presets(&self) -> Result<Vec<NamedPreset<ChorusParams>>, String> {
        let mut stmt = self.conn.prepare("SELECT id, name, mix, depth_ms, rate_hz, feedback FROM chorus_presets ORDER BY name").map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| {
                Ok(NamedPreset {
                    id: r.get(0)?, name: r.get(1)?,
                    params: ChorusParams { mix: r.get::<_, f64>(2)? as f32, depth_ms: r.get::<_, f64>(3)? as f32, rate_hz: r.get::<_, f64>(4)? as f32, feedback: r.get::<_, f64>(5)? as f32 },
                })
            })
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())
    }

    pub fn upsert_chorus_preset(&self, name: &str, p: &ChorusParams) -> Result<(), String> {
        self.conn
            .execute(
                "INSERT INTO chorus_presets (name, mix, depth_ms, rate_hz, feedback) VALUES (?1, ?2, ?3, ?4, ?5) \
                 ON CONFLICT(name) DO UPDATE SET mix=excluded.mix, depth_ms=excluded.depth_ms, rate_hz=excluded.rate_hz, feedback=excluded.feedback",
                params![name, p.mix as f64, p.depth_ms as f64, p.rate_hz as f64, p.feedback as f64],
            )
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn delete_chorus_preset(&self, name: &str) -> Result<(), String> {
        self.conn.execute("DELETE FROM chorus_presets WHERE name = ?1", params![name]).map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn get_distortion_presets(&self) -> Result<Vec<NamedPreset<DistortionParams>>, String> {
        let mut stmt = self.conn.prepare("SELECT id, name, gain_db, edge FROM distortion_presets ORDER BY name").map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| Ok(NamedPreset { id: r.get(0)?, name: r.get(1)?, params: DistortionParams { gain_db: r.get::<_, f64>(2)? as f32, edge: r.get::<_, f64>(3)? as f32 } }))
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())
    }

    pub fn upsert_distortion_preset(&self, name: &str, p: &DistortionParams) -> Result<(), String> {
        self.conn
            .execute(
                "INSERT INTO distortion_presets (name, gain_db, edge) VALUES (?1, ?2, ?3) \
                 ON CONFLICT(name) DO UPDATE SET gain_db=excluded.gain_db, edge=excluded.edge",
                params![name, p.gain_db as f64, p.edge as f64],
            )
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn delete_distortion_preset(&self, name: &str) -> Result<(), String> {
        self.conn.execute("DELETE FROM distortion_presets WHERE name = ?1", params![name]).map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn get_flanger_presets(&self) -> Result<Vec<NamedPreset<FlangerParams>>, String> {
        let mut stmt = self.conn.prepare("SELECT id, name, mix, depth_ms, rate_hz, feedback FROM flanger_presets ORDER BY name").map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| {
                Ok(NamedPreset {
                    id: r.get(0)?, name: r.get(1)?,
                    params: FlangerParams { mix: r.get::<_, f64>(2)? as f32, depth_ms: r.get::<_, f64>(3)? as f32, rate_hz: r.get::<_, f64>(4)? as f32, feedback: r.get::<_, f64>(5)? as f32 },
                })
            })
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())
    }

    pub fn upsert_flanger_preset(&self, name: &str, p: &FlangerParams) -> Result<(), String> {
        self.conn
            .execute(
                "INSERT INTO flanger_presets (name, mix, depth_ms, rate_hz, feedback) VALUES (?1, ?2, ?3, ?4, ?5) \
                 ON CONFLICT(name) DO UPDATE SET mix=excluded.mix, depth_ms=excluded.depth_ms, rate_hz=excluded.rate_hz, feedback=excluded.feedback",
                params![name, p.mix as f64, p.depth_ms as f64, p.rate_hz as f64, p.feedback as f64],
            )
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn delete_flanger_preset(&self, name: &str) -> Result<(), String> {
        self.conn.execute("DELETE FROM flanger_presets WHERE name = ?1", params![name]).map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn get_gargle_presets(&self) -> Result<Vec<NamedPreset<GargleParams>>, String> {
        let mut stmt = self.conn.prepare("SELECT id, name, rate_hz, square_wave FROM gargle_presets ORDER BY name").map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| Ok(NamedPreset { id: r.get(0)?, name: r.get(1)?, params: GargleParams { rate_hz: r.get::<_, f64>(2)? as f32, square_wave: r.get::<_, i64>(3)? != 0 } }))
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())
    }

    pub fn upsert_gargle_preset(&self, name: &str, p: &GargleParams) -> Result<(), String> {
        self.conn
            .execute(
                "INSERT INTO gargle_presets (name, rate_hz, square_wave) VALUES (?1, ?2, ?3) \
                 ON CONFLICT(name) DO UPDATE SET rate_hz=excluded.rate_hz, square_wave=excluded.square_wave",
                params![name, p.rate_hz as f64, p.square_wave as i32],
            )
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn delete_gargle_preset(&self, name: &str) -> Result<(), String> {
        self.conn.execute("DELETE FROM gargle_presets WHERE name = ?1", params![name]).map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn get_equalizer_presets(&self) -> Result<Vec<NamedPreset<EqualizerParams>>, String> {
        let mut stmt = self.conn.prepare("SELECT id, name, bass_db, mid_db, treble_db FROM equalizer_presets ORDER BY name").map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| {
                Ok(NamedPreset { id: r.get(0)?, name: r.get(1)?, params: EqualizerParams { bass_db: r.get::<_, f64>(2)? as f32, mid_db: r.get::<_, f64>(3)? as f32, treble_db: r.get::<_, f64>(4)? as f32 } })
            })
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())
    }

    pub fn upsert_equalizer_preset(&self, name: &str, p: &EqualizerParams) -> Result<(), String> {
        self.conn
            .execute(
                "INSERT INTO equalizer_presets (name, bass_db, mid_db, treble_db) VALUES (?1, ?2, ?3, ?4) \
                 ON CONFLICT(name) DO UPDATE SET bass_db=excluded.bass_db, mid_db=excluded.mid_db, treble_db=excluded.treble_db",
                params![name, p.bass_db as f64, p.mid_db as f64, p.treble_db as f64],
            )
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn delete_equalizer_preset(&self, name: &str) -> Result<(), String> {
        self.conn.execute("DELETE FROM equalizer_presets WHERE name = ?1", params![name]).map_err(|e| e.to_string())?;
        Ok(())
    }

    /// Seeds the same starter presets `seed_built_in_effect_presets`
    /// seeds into the legacy generic table, but into the new typed
    /// tables - same values, same names, real typed columns instead of a
    /// JSON blob. Each table is seeded independently (guarded by its own
    /// `COUNT(*) == 0` check) so deleting every preset of one effect type
    /// doesn't cause it to be silently reseeded on the next app start,
    /// matching the legacy seeder's own per-effect-type guard.
    fn seed_built_in_typed_effect_presets(&self) -> Result<(), String> {
        let is_empty = |table: &str| -> Result<bool, String> {
            let count: i64 = self.conn.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0)).map_err(|e| e.to_string())?;
            Ok(count == 0)
        };

        if is_empty("reverb_presets")? {
            self.upsert_reverb_preset("Small Room", &ReverbParams { mix: 0.22, room_size: 0.30 })?;
            self.upsert_reverb_preset("Large Room", &ReverbParams { mix: 0.32, room_size: 0.55 })?;
            self.upsert_reverb_preset("Hall", &ReverbParams { mix: 0.42, room_size: 0.72 })?;
            self.upsert_reverb_preset("Church", &ReverbParams { mix: 0.55, room_size: 0.85 })?;
            self.upsert_reverb_preset("Stadium", &ReverbParams { mix: 0.65, room_size: 0.97 })?;
        }
        if is_empty("echo_presets")? {
            self.upsert_echo_preset("Slapback", &EchoParams { delay_ms: 90.0, feedback: 0.15, mix: 0.30 })?;
            self.upsert_echo_preset("Medium Delay", &EchoParams { delay_ms: 300.0, feedback: 0.35, mix: 0.35 })?;
            self.upsert_echo_preset("Long Delay", &EchoParams { delay_ms: 600.0, feedback: 0.45, mix: 0.40 })?;
        }
        if is_empty("compression_presets")? {
            self.upsert_compression_preset("Gentle", &CompressionParams { threshold_db: -12.0, ratio: 2.0 })?;
            self.upsert_compression_preset("Broadcast", &CompressionParams { threshold_db: -20.0, ratio: 4.0 })?;
            self.upsert_compression_preset("Heavy", &CompressionParams { threshold_db: -30.0, ratio: 8.0 })?;
        }
        if is_empty("chorus_presets")? {
            self.upsert_chorus_preset("Subtle", &ChorusParams { mix: 0.20, depth_ms: 3.0, rate_hz: 0.8, feedback: 0.10 })?;
            self.upsert_chorus_preset("Lush", &ChorusParams { mix: 0.50, depth_ms: 6.0, rate_hz: 1.5, feedback: 0.25 })?;
        }
        if is_empty("distortion_presets")? {
            self.upsert_distortion_preset("Warm Drive", &DistortionParams { gain_db: 6.0, edge: 30.0 })?;
            self.upsert_distortion_preset("Heavy Fuzz", &DistortionParams { gain_db: 18.0, edge: 80.0 })?;
        }
        if is_empty("flanger_presets")? {
            self.upsert_flanger_preset("Subtle Sweep", &FlangerParams { mix: 0.30, depth_ms: 2.0, rate_hz: 0.30, feedback: 0.20 })?;
            self.upsert_flanger_preset("Jet Plane", &FlangerParams { mix: 0.60, depth_ms: 5.0, rate_hz: 0.15, feedback: 0.70 })?;
        }
        if is_empty("gargle_presets")? {
            self.upsert_gargle_preset("Robot", &GargleParams { rate_hz: 20.0, square_wave: true })?;
            self.upsert_gargle_preset("Underwater", &GargleParams { rate_hz: 5.0, square_wave: false })?;
        }
        if is_empty("equalizer_presets")? {
            self.upsert_equalizer_preset("Flat", &EqualizerParams { bass_db: 0.0, mid_db: 0.0, treble_db: 0.0 })?;
            self.upsert_equalizer_preset("Bass Boost", &EqualizerParams { bass_db: 8.0, mid_db: 0.0, treble_db: 0.0 })?;
            self.upsert_equalizer_preset("Treble Boost", &EqualizerParams { bass_db: 0.0, mid_db: 0.0, treble_db: 8.0 })?;
            self.upsert_equalizer_preset("Telephone", &EqualizerParams { bass_db: -12.0, mid_db: 6.0, treble_db: -12.0 })?;
            self.upsert_equalizer_preset("Warm", &EqualizerParams { bass_db: 3.0, mid_db: 0.0, treble_db: -3.0 })?;
        }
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

    /// Every entry in every scope, for the speech engines to apply.
    pub fn all_pronunciation_entries(&self) -> Result<Vec<scanmaster_core::pronunciation::Entry>, String> {
        let mut stmt = self.conn.prepare("SELECT scope, word, replace FROM pronunciation_dict").map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| {
                Ok(scanmaster_core::pronunciation::Entry {
                    scope: r.get::<_, Option<String>>(0)?.unwrap_or_default(),
                    word: r.get::<_, Option<String>>(1)?.unwrap_or_default(),
                    replacement: r.get::<_, Option<String>>(2)?.unwrap_or_default(),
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

fn portable_encrypt(key: &[u8; 32], plaintext: &str) -> Result<String, String> {
    use aes_gcm::aead::{Aead, KeyInit};
    let cipher = aes_gcm::Aes256Gcm::new(aes_gcm::Key::<aes_gcm::Aes256Gcm>::from_slice(key));
    let nonce: [u8; 12] = rand::random();
    let sealed = cipher
        .encrypt(aes_gcm::Nonce::from_slice(&nonce), plaintext.as_bytes())
        .map_err(|_| "settings encryption failed".to_string())?;
    let mut out = nonce.to_vec();
    out.extend(sealed);
    Ok(format!("{PORTABLE_PREFIX}{}", base64_encode(&out)))
}

fn portable_decrypt(key: &[u8; 32], stored: &str) -> Option<String> {
    use aes_gcm::aead::{Aead, KeyInit};
    let data = base64_decode(stored.strip_prefix(PORTABLE_PREFIX)?)?;
    if data.len() < 12 {
        return None;
    }
    let cipher = aes_gcm::Aes256Gcm::new(aes_gcm::Key::<aes_gcm::Aes256Gcm>::from_slice(key));
    let plain = cipher.decrypt(aes_gcm::Nonce::from_slice(&data[..12]), &data[12..]).ok()?;
    String::from_utf8(plain).ok()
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

    /// A portable copy's settings: readable from the database alone (no
    /// DPAPI, so on any computer), settings saved before are converted, and
    /// a value saved on another computer is never wiped by a blank.
    #[test]
    fn rates_and_pitches_saved_in_steps_become_units_once() {
        let dir = std::env::temp_dir().join(format!("sm_units_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("scan_master.db");
        {
            // A database as 2.57 and before left it: steps, and no mark.
            let db = PreferencesDb::open(&path).unwrap();
            db.conn.execute("INSERT INTO speech_profiles (name, engine, voice, rate, volume, is_active, effects) VALUES ('p', 'sapi5', 'v', 2, 100, 1, '{}')", []).unwrap();
            let pid: i64 = db.conn.query_row("SELECT id FROM speech_profiles WHERE name = 'p'", [], |r| r.get(0)).unwrap();
            db.conn.execute("INSERT INTO element_speech_styles (profile_id, element, voice_id, rate, volume, pitch, pan) VALUES (?1, 'Heading 1', '', -3, 100, 4, 0.0)", params![pid]).unwrap();
            db.set_setting_int("prefs.speech_rate", 3).unwrap();
            db.set_setting_int("prefs.speech_sapi_rate", -1).unwrap();
            db.conn.execute("DELETE FROM settings WHERE key = 'prefs.speech_units'", []).unwrap();
        }
        for _ in 0..2 {
            // Opened twice: converted the first time, left alone the second.
            let db = PreferencesDb::open(&path).unwrap();
            let rate: i32 = db.conn.query_row("SELECT rate FROM speech_profiles WHERE name = 'p'", [], |r| r.get(0)).unwrap();
            let (srate, spitch): (i32, i32) = db.conn.query_row("SELECT rate, pitch FROM element_speech_styles WHERE element = 'Heading 1'", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
            assert_eq!((rate, srate, spitch), (10, -15, 20));
            assert_eq!(db.get_setting_int("prefs.speech_rate", 0), 15);
            assert_eq!(db.get_setting_int("prefs.speech_sapi_rate", 0), -5);
        }
    }

    #[test]
    fn a_portable_database_copied_into_an_installed_copy_keeps_its_keys() {
        let dir = std::env::temp_dir().join(format!("sm_adopt_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("scan_master.db");
        std::fs::write(dir.join("portable.marker"), "portable").unwrap();
        {
            let db = PreferencesDb::open(&path).unwrap();
            db.set_setting("prefs.ai_api_key_openai", "sk-test-123").unwrap();
            db.set_setting("prefs.speech_engine", "kokoro").unwrap();
        }
        // The installed copy: no portable.marker beside the database.
        std::fs::remove_file(dir.join("portable.marker")).unwrap();
        {
            let db = PreferencesDb::open(&path).unwrap();
            assert_eq!(db.get_setting("prefs.ai_api_key_openai").as_deref(), Some("sk-test-123"));
            assert_eq!(db.get_setting("prefs.speech_engine").as_deref(), Some("kokoro"));
            let raw: String = db.conn.query_row("SELECT value FROM settings WHERE key = 'prefs.ai_api_key_openai'", [], |r| r.get(0)).unwrap();
            assert!(raw.starts_with(ENCRYPTED_PREFIX), "now this computer's own protection: {raw}");
            let left: i64 = db.conn.query_row("SELECT COUNT(*) FROM sqlite_master WHERE name = 'portable_secret'", [], |r| r.get(0)).unwrap();
            assert_eq!(left, 0, "the portable key is removed once nothing needs it");
        }
        // And it opens the same the next time.
        assert_eq!(PreferencesDb::open(&path).unwrap().get_setting("prefs.ai_api_key_openai").as_deref(), Some("sk-test-123"));
    }

    #[test]
    fn portable_settings_travel_with_the_database() {
        let dir = std::env::temp_dir().join(format!("sm_portable_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("scan_master.db");
        {
            // Saved as an installed copy would (DPAPI), plus one from "another computer".
            let db = PreferencesDb::open(&path).unwrap();
            db.set_setting("prefs.ai_api_key_openai", "sk-test-123").unwrap();
            db.conn.execute("INSERT INTO settings (key, value) VALUES ('prefs.ai_api_key_gemini', 'enc:v1:AAAAAAAAAAAAAAAA')", []).unwrap();
        }
        std::fs::write(dir.join("portable.marker"), "portable").unwrap();
        {
            let db = PreferencesDb::open(&path).unwrap();
            let raw: String = db.conn.query_row("SELECT value FROM settings WHERE key = 'prefs.ai_api_key_openai'", [], |r| r.get(0)).unwrap();
            assert!(raw.starts_with(PORTABLE_PREFIX), "converted: {raw}");
            assert_eq!(db.get_setting("prefs.ai_api_key_openai").as_deref(), Some("sk-test-123"));
            // Unreadable here: reads as nothing, and a blank doesn't replace it.
            assert_eq!(db.get_setting("prefs.ai_api_key_gemini"), None);
            db.set_setting("prefs.ai_api_key_gemini", "").unwrap();
            let raw: String = db.conn.query_row("SELECT value FROM settings WHERE key = 'prefs.ai_api_key_gemini'", [], |r| r.get(0)).unwrap();
            assert_eq!(raw, "enc:v1:AAAAAAAAAAAAAAAA");
            db.set_setting("prefs.ai_api_key_anthropic", "sk-ant-9").unwrap();
        }
        // Readable with nothing but the database (what another computer has).
        let conn = Connection::open(&path).unwrap();
        let key: Vec<u8> = conn.query_row("SELECT key FROM portable_secret WHERE id = 1", [], |r| r.get(0)).unwrap();
        let raw: String = conn.query_row("SELECT value FROM settings WHERE key = 'prefs.ai_api_key_anthropic'", [], |r| r.get(0)).unwrap();
        assert_eq!(portable_decrypt(&key.try_into().unwrap(), &raw).as_deref(), Some("sk-ant-9"));
        drop(conn);
        let _ = std::fs::remove_dir_all(&dir);
    }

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
            effects: Default::default(),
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
            rate: 0, volume: 100, is_active: true, output_device_id: None, pan: 0.0, effects: Default::default(),
        };
        let p2 = SpeechProfile { name: "B".to_string(), is_active: false, ..p1.clone() };
        db.upsert_speech_profile(&p1).unwrap();
        db.upsert_speech_profile(&p2).unwrap();
        let a_id = db.get_speech_profiles().unwrap().into_iter().find(|p| p.name == "A").unwrap().id;

        db.upsert_element_speech_style(a_id, "Heading 1", "Zira", 3, 100, 0, 0.0, &Default::default(), 0, 0).unwrap();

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
        let effects = VoiceEffectSettings { reverb: Some(ReverbParams { mix: 0.4, room_size: 0.6 }), ..Default::default() };
        db.upsert_element_speech_style(1, "Heading1", "Zira", 2, 90, -1, 0.3, &effects, 200, 300).unwrap();
        let style = db.get_element_speech_style(1, "Heading1").unwrap().unwrap();
        assert_eq!(style.voice_id, "Zira");
        assert_eq!(style.rate, 2);
        assert!((style.pan - 0.3).abs() < 1e-6);
        assert_eq!(style.effects, effects, "real typed effect columns must round-trip, not just the plain fields");
        assert_eq!(style.pause_before_ms, 200);
        assert_eq!(style.pause_after_ms, 300);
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
    fn typed_effect_presets_are_seeded_with_real_columns_and_editable() {
        let db = PreferencesDb::open_in_memory().unwrap();
        let reverb = db.get_reverb_presets().unwrap();
        assert_eq!(reverb.len(), 5);
        let church = reverb.iter().find(|p| p.name == "Church").expect("Church preset must be seeded");
        assert!((church.params.mix - 0.55).abs() < 1e-6);
        assert!((church.params.room_size - 0.85).abs() < 1e-6);

        db.upsert_reverb_preset("My Custom", &ReverbParams { mix: 0.9, room_size: 0.9 }).unwrap();
        assert_eq!(db.get_reverb_presets().unwrap().len(), 6);
        db.delete_reverb_preset("My Custom").unwrap();
        assert_eq!(db.get_reverb_presets().unwrap().len(), 5);

        // Spot-check the other 7 tables seeded too, without re-asserting
        // every field - `effect_presets_are_seeded_on_first_open_and_editable`
        // above already covers the full CRUD cycle for one table; this
        // just confirms all 8 typed tables actually got their starter
        // rows, not just Reverb.
        assert_eq!(db.get_echo_presets().unwrap().len(), 3);
        assert_eq!(db.get_compression_presets().unwrap().len(), 3);
        assert_eq!(db.get_chorus_presets().unwrap().len(), 2);
        assert_eq!(db.get_distortion_presets().unwrap().len(), 2);
        assert_eq!(db.get_flanger_presets().unwrap().len(), 2);
        assert_eq!(db.get_gargle_presets().unwrap().len(), 2);
        assert_eq!(db.get_equalizer_presets().unwrap().len(), 5);
    }

    /// Simulates a DB written by the previous, JSON-only version of this
    /// feature (a raw `effects` column value, new typed columns still
    /// NULL) and confirms `migrate_legacy_effects_column` - run
    /// automatically by `init_schema` on open - carries it forward into
    /// the real typed columns exactly once, real gap-fix regression test
    /// for the "should we not have a table for each effect" schema
    /// change (protects real user data like a profile saved by the
    /// previous version, not just fresh ones).
    #[test]
    fn legacy_json_effects_column_migrates_to_typed_columns_exactly_once() {
        let db = PreferencesDb::open_in_memory().unwrap();
        db.conn
            .execute(
                "INSERT INTO speech_profiles (name, engine, voice, rate, volume, is_active, effects) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params!["Legacy", "sapi5", "Zira", 0, 100, 1, r#"{"reverb":null,"echo":{"delay_ms":250.0,"feedback":0.35,"mix":0.3},"compression":null,"chorus":null,"distortion":null,"flanger":null,"gargle":null,"equalizer":null}"#],
            )
            .unwrap();

        // Re-running the migration (as a fresh `open` on the same file
        // would) must be a no-op now that the old column has been
        // cleared - not re-derive-and-overwrite, which would silently
        // discard any edit made through the new column-based path since.
        db.migrate_legacy_effects_column("speech_profiles").unwrap();
        let profile = db.get_speech_profiles().unwrap().into_iter().find(|p| p.name == "Legacy").unwrap();
        assert_eq!(profile.effects.echo, Some(EchoParams { delay_ms: 250.0, feedback: 0.35, mix: 0.3 }), "legacy JSON echo settings must survive the migration");
        assert!(profile.effects.reverb.is_none());

        db.upsert_speech_profile(&SpeechProfile { effects: VoiceEffectSettings::default(), ..profile.clone() }).unwrap();
        db.migrate_legacy_effects_column("speech_profiles").unwrap();
        let after = db.get_speech_profiles().unwrap().into_iter().find(|p| p.name == "Legacy").unwrap();
        assert!(after.effects.is_no_op(), "a real edit through the new columns must not be stomped by a stale re-migration of the (now-cleared) legacy JSON");
    }

    /// The entries of every scope are read for the speech engines, and the scopes the dialog offered
    /// before (SAPI 5 in capitals, a language) move to the ones it offers now.
    #[test]
    fn pronunciation_entries_of_every_scope_are_read_and_old_scopes_move() {
        let dir = std::env::temp_dir().join(format!("sm_pron_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("scan_master.db");
        {
            let db = PreferencesDb::open(&path).unwrap();
            db.upsert_pronunciation("engine:SAPI5", "Nguyen", "win").unwrap();
            db.upsert_pronunciation("language:en-US", "SQL", "sequel").unwrap();
            db.upsert_pronunciation("voice:kokoro|af_bella", "Kokoro", "ko-koro").unwrap();
        }
        let db = PreferencesDb::open(&path).unwrap();
        let mut all: Vec<(String, String)> = db.all_pronunciation_entries().unwrap().into_iter().map(|e| (e.scope, e.word)).collect();
        all.sort();
        assert_eq!(
            all,
            vec![
                ("engine:sapi5".to_string(), "Nguyen".to_string()),
                ("global".to_string(), "SQL".to_string()),
                ("voice:kokoro|af_bella".to_string(), "Kokoro".to_string()),
            ]
        );
        drop(db);
        let _ = std::fs::remove_dir_all(&dir);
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
