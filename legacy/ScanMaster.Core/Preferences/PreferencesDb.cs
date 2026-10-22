// SQLite-backed preferences store.
// Mirrors scan_master/db.py. Uses Microsoft.Data.Sqlite NuGet package.
// Same schema as the Python version so existing scan_master.db files load cleanly.

using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Security.Cryptography;
using System.Text;
using Microsoft.Data.Sqlite;

namespace ScanMaster.Core.Preferences;

public record KeyboardProfile(int Id, string Name);

public record SpeechProfile(int Id, string Name, string Engine, string Voice,
    int Rate, int Volume, bool IsActive,
    string? OutputDeviceId = null, float Pan = 0f, string? EffectsJson = null);

public record ElementSpeechStyle(int Id, int ProfileId, string Element,
    string VoiceId, int Rate, int Volume, int Pitch,
    float Pan = 0f, string? EffectsJson = null);

/// <summary>A named, editable parameter set for one effect type (e.g.
/// effect_type="Reverb", name="Church"). ParamsJson deserializes to that
/// effect's own record (ReverbParams, EchoParams, ...) — see
/// ScanMaster.Core.Speech.EffectPresetResolver for the effect_type ↔
/// record-type mapping.</summary>
public record EffectPreset(int Id, string EffectType, string Name, string ParamsJson);

public record PronunciationEntry(int Id, string Scope, string Word, string Phoneme);

public sealed class PreferencesDb : IDisposable
{
    private const string EncryptedPrefix = "enc:v1:";
    private static readonly byte[] SettingsEntropy = Encoding.UTF8.GetBytes(
        "ScanMaster.PreferencesDb.Settings.v1");

    private readonly SqliteConnection _conn;

    // Default path: portable -> install folder; installed -> %LocalAppData%\ScanMaster\.
    public static readonly string DefaultPath = AppPaths.PreferencesDbPath;

    public PreferencesDb(string? dbPath = null)
    {
        // First-launch migration of any pre-v2.15 DB sitting next to the exe.
        if (dbPath is null) AppPaths.MigrateLegacyPreferencesDb();
        dbPath ??= DefaultPath;
        // Ensure the directory exists so SqliteConnection.Open() doesn't fail on
        // a freshly-installed system before the cache folder has been touched.
        try
        {
            var dir = Path.GetDirectoryName(dbPath);
            if (!string.IsNullOrEmpty(dir)) Directory.CreateDirectory(dir);
        }
        catch { /* surfaces below as a connection error if it actually matters */ }

        _conn = new SqliteConnection($"Data Source={dbPath}");
        _conn.Open();
        InitSchema();
    }

    // -----------------------------------------------------------------
    // Schema
    // -----------------------------------------------------------------

    private void InitSchema()
    {
        Execute(@"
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
        ");

        // Migrations — ADD COLUMN is idempotent via try/catch (SQLite errors if
        // the column already exists, which we can safely ignore).
        TryExecute("ALTER TABLE speech_profiles ADD COLUMN is_active INTEGER DEFAULT 0");
        TryExecute("ALTER TABLE speech_profiles ADD COLUMN output_device_id TEXT DEFAULT NULL");
        TryExecute("ALTER TABLE speech_profiles ADD COLUMN pan REAL DEFAULT 0");
        // Stored as JSON (ScanMaster.Core.Speech.EffectSelection.ToJson/
        // FromJson: per-effect enabled flag + preset name, NOT raw
        // parameters — the actual numeric parameters live in effect_presets
        // and are resolved by name at apply time, so editing a preset in
        // Preferences updates every profile/style that references it).
        TryExecute("ALTER TABLE speech_profiles ADD COLUMN effects TEXT DEFAULT NULL");
        TryExecute("ALTER TABLE element_speech_styles ADD COLUMN pan REAL DEFAULT 0");
        TryExecute("ALTER TABLE element_speech_styles ADD COLUMN effects TEXT DEFAULT NULL");

        SeedBuiltInEffectPresets();
    }

    // -----------------------------------------------------------------
    // Settings
    // -----------------------------------------------------------------

    public string? GetSetting(string key)
    {
        using var cmd = _conn.CreateCommand();
        cmd.CommandText = "SELECT value FROM settings WHERE key = $k";
        cmd.Parameters.AddWithValue("$k", key);

        var raw = cmd.ExecuteScalar() as string;
        if (raw is null) return null;

        // Legacy rows (pre-encryption) are auto-migrated when read.
        if (!raw.StartsWith(EncryptedPrefix, StringComparison.Ordinal))
        {
            try { SetSetting(key, raw); } catch { /* best-effort migration */ }
            return raw;
        }

        return TryDecrypt(raw, out var plain) ? plain : null;
    }

    public int GetSettingInt(string key, int fallback = 0)
        => int.TryParse(GetSetting(key), out var v) ? v : fallback;

    public bool GetSettingBool(string key, bool fallback = false)
    {
        var v = GetSetting(key);
        return v is null ? fallback : v == "1" || v.Equals("true", StringComparison.OrdinalIgnoreCase);
    }

    public void SetSetting(string key, string value)
    {
        var encrypted = Encrypt(value ?? string.Empty);
        using var cmd = _conn.CreateCommand();
        cmd.CommandText = "INSERT OR REPLACE INTO settings (key, value) VALUES ($k, $v)";
        cmd.Parameters.AddWithValue("$k", key);
        cmd.Parameters.AddWithValue("$v", encrypted);
        cmd.ExecuteNonQuery();
    }

    public void SetSetting(string key, int value)    => SetSetting(key, value.ToString());
    public void SetSetting(string key, bool value)   => SetSetting(key, value ? "1" : "0");

    private static string Encrypt(string plaintext)
    {
        var plainBytes = Encoding.UTF8.GetBytes(plaintext);

        // WPF ScanMaster is a Windows app; use DPAPI so only this Windows user
        // can decrypt settings at rest.
        if (OperatingSystem.IsWindows())
        {
            var cipherBytes = ProtectedData.Protect(
                plainBytes, SettingsEntropy, DataProtectionScope.CurrentUser);
            return EncryptedPrefix + Convert.ToBase64String(cipherBytes);
        }

        // Defensive fallback for non-Windows test environments.
        return EncryptedPrefix + Convert.ToBase64String(plainBytes);
    }

    private static bool TryDecrypt(string stored, out string plaintext)
    {
        plaintext = string.Empty;

        if (!stored.StartsWith(EncryptedPrefix, StringComparison.Ordinal))
            return false;

        var payload = stored[EncryptedPrefix.Length..];
        byte[] bytes;
        try
        {
            bytes = Convert.FromBase64String(payload);
        }
        catch
        {
            return false;
        }

        try
        {
            var plainBytes = OperatingSystem.IsWindows()
                ? ProtectedData.Unprotect(bytes, SettingsEntropy, DataProtectionScope.CurrentUser)
                : bytes;
            plaintext = Encoding.UTF8.GetString(plainBytes);
            return true;
        }
        catch
        {
            return false;
        }
    }

    // -----------------------------------------------------------------
    // Recent files
    // -----------------------------------------------------------------

    public List<string> GetRecentFiles(int max = 20)
    {
        using var cmd = _conn.CreateCommand();
        cmd.CommandText = $"SELECT path FROM recent_files ORDER BY accessed DESC LIMIT {max}";
        using var reader = cmd.ExecuteReader();
        var result = new List<string>();
        while (reader.Read()) result.Add(reader.GetString(0));
        return result;
    }

    public void AddRecentFile(string path)
    {
        using var cmd = _conn.CreateCommand();
        cmd.CommandText = @"
            INSERT OR REPLACE INTO recent_files (path, accessed)
            VALUES ($p, $t)";
        cmd.Parameters.AddWithValue("$p", path);
        cmd.Parameters.AddWithValue("$t", DateTime.UtcNow.ToString("O"));
        cmd.ExecuteNonQuery();
    }

    // -----------------------------------------------------------------
    // Keyboard profiles
    // -----------------------------------------------------------------

    public List<KeyboardProfile> GetKeyboardProfiles()
    {
        EnsureDefaultProfile();
        using var cmd = _conn.CreateCommand();
        cmd.CommandText = "SELECT id, name FROM keyboard_profiles ORDER BY id";
        using var r = cmd.ExecuteReader();
        var list = new List<KeyboardProfile>();
        while (r.Read()) list.Add(new KeyboardProfile(r.GetInt32(0), r.GetString(1)));
        return list;
    }

    public int GetActiveProfileId()
    {
        var raw = GetSetting("prefs.keyboard_profile_id");
        return raw is not null && int.TryParse(raw, out var id) ? id : EnsureDefaultProfile();
    }

    public void SetActiveProfileId(int id)
        => SetSetting("prefs.keyboard_profile_id", id);

    public int CreateKeyboardProfile(string name)
    {
        using var cmd = _conn.CreateCommand();
        cmd.CommandText = "INSERT OR IGNORE INTO keyboard_profiles (name) VALUES ($n)";
        cmd.Parameters.AddWithValue("$n", name);
        cmd.ExecuteNonQuery();
        using var cmd2 = _conn.CreateCommand();
        cmd2.CommandText = "SELECT id FROM keyboard_profiles WHERE name = $n";
        cmd2.Parameters.AddWithValue("$n", name);
        return Convert.ToInt32(cmd2.ExecuteScalar() ?? 0);
    }

    public void CopyKeyboardBindings(int srcId, int dstId)
    {
        using var cmd = _conn.CreateCommand();
        cmd.CommandText = @"
            INSERT OR REPLACE INTO keyboard_bindings (profile_id, feature, chord)
            SELECT $dst, feature, chord FROM keyboard_bindings WHERE profile_id = $src";
        cmd.Parameters.AddWithValue("$dst", dstId);
        cmd.Parameters.AddWithValue("$src", srcId);
        cmd.ExecuteNonQuery();
    }

    public void DeleteKeyboardProfile(int id)
    {
        using var cmd = _conn.CreateCommand();
        cmd.CommandText = "DELETE FROM keyboard_bindings WHERE profile_id = $id";
        cmd.Parameters.AddWithValue("$id", id);
        cmd.ExecuteNonQuery();
        using var cmd2 = _conn.CreateCommand();
        cmd2.CommandText = "DELETE FROM keyboard_profiles WHERE id = $id";
        cmd2.Parameters.AddWithValue("$id", id);
        cmd2.ExecuteNonQuery();
    }

    private int EnsureDefaultProfile()
    {
        int id = CreateKeyboardProfile("Default");
        var cur = GetSetting("prefs.keyboard_profile_id");
        if (cur is null) SetSetting("prefs.keyboard_profile_id", id);
        return id;
    }

    // -----------------------------------------------------------------
    // Keyboard bindings
    // -----------------------------------------------------------------

    public List<(string Feature, string Chord)> GetKeyboardBindings(int profileId = 1)
    {
        using var cmd = _conn.CreateCommand();
        cmd.CommandText = "SELECT feature, chord FROM keyboard_bindings WHERE profile_id = $p";
        cmd.Parameters.AddWithValue("$p", profileId);
        using var reader = cmd.ExecuteReader();
        var result = new List<(string, string)>();
        while (reader.Read()) result.Add((reader.GetString(0), reader.GetString(1)));
        return result;
    }

    public void SetKeyboardBinding(int profileId, string feature, string chord)
    {
        using var cmd = _conn.CreateCommand();
        cmd.CommandText = @"
            INSERT OR REPLACE INTO keyboard_bindings (profile_id, feature, chord)
            VALUES ($p, $f, $c)";
        cmd.Parameters.AddWithValue("$p", profileId);
        cmd.Parameters.AddWithValue("$f", feature);
        cmd.Parameters.AddWithValue("$c", chord);
        cmd.ExecuteNonQuery();
    }

    // -----------------------------------------------------------------
    // Autocorrect rules
    // -----------------------------------------------------------------

    public List<(string Trigger, string Replacement)> GetAutocorrectRules()
    {
        // Ensure table exists
        Execute(@"CREATE TABLE IF NOT EXISTS autocorrect (
            trigger_text TEXT PRIMARY KEY,
            replacement  TEXT NOT NULL
        )");
        using var cmd = _conn.CreateCommand();
        cmd.CommandText = "SELECT trigger_text, replacement FROM autocorrect ORDER BY trigger_text";
        using var reader = cmd.ExecuteReader();
        var result = new List<(string, string)>();
        while (reader.Read()) result.Add((reader.GetString(0), reader.GetString(1)));
        return result;
    }

    public void SetAutocorrectRule(string trigger, string replacement)
    {
        Execute(@"CREATE TABLE IF NOT EXISTS autocorrect (
            trigger_text TEXT PRIMARY KEY,
            replacement  TEXT NOT NULL
        )");
        using var cmd = _conn.CreateCommand();
        cmd.CommandText = "INSERT OR REPLACE INTO autocorrect (trigger_text, replacement) VALUES ($t, $r)";
        cmd.Parameters.AddWithValue("$t", trigger);
        cmd.Parameters.AddWithValue("$r", replacement);
        cmd.ExecuteNonQuery();
    }

    public void DeleteAutocorrectRule(string trigger)
    {
        using var cmd = _conn.CreateCommand();
        cmd.CommandText = "DELETE FROM autocorrect WHERE trigger_text = $t";
        cmd.Parameters.AddWithValue("$t", trigger);
        cmd.ExecuteNonQuery();
    }

    // -----------------------------------------------------------------
    // Speech profiles
    // -----------------------------------------------------------------

    public List<SpeechProfile> GetSpeechProfiles()
    {
        using var cmd = _conn.CreateCommand();
        cmd.CommandText = "SELECT id, name, engine, voice, rate, volume, is_active, output_device_id, pan, effects FROM speech_profiles ORDER BY name";
        using var r = cmd.ExecuteReader();
        var list = new List<SpeechProfile>();
        while (r.Read())
        {
            // is_active/output_device_id/pan/effects may be absent on older
            // DB files (migrations add them, but reader FieldCount tells us
            // if the column was actually returned).
            bool isActive = r.FieldCount > 6 && !r.IsDBNull(6) && r.GetInt32(6) == 1;
            string? outputDeviceId = r.FieldCount > 7 && !r.IsDBNull(7) ? r.GetString(7) : null;
            float pan = r.FieldCount > 8 && !r.IsDBNull(8) ? (float)r.GetDouble(8) : 0f;
            string? effectsJson = r.FieldCount > 9 && !r.IsDBNull(9) ? r.GetString(9) : null;
            list.Add(new SpeechProfile(r.GetInt32(0), r.GetString(1),
                r.IsDBNull(2) ? "" : r.GetString(2),
                r.IsDBNull(3) ? "" : r.GetString(3),
                r.IsDBNull(4) ? 0  : r.GetInt32(4),
                r.IsDBNull(5) ? 100: r.GetInt32(5),
                isActive, outputDeviceId, pan, effectsJson));
        }
        return list;
    }

    public SpeechProfile? GetActiveSpeechProfile()
        => GetSpeechProfiles().FirstOrDefault(p => p.IsActive)
           ?? GetSpeechProfiles().FirstOrDefault();

    public void UpsertSpeechProfile(SpeechProfile p)
    {
        if (p.IsActive)
        {
            using var clear = _conn.CreateCommand();
            clear.CommandText = "UPDATE speech_profiles SET is_active = 0";
            clear.ExecuteNonQuery();
        }
        using var cmd = _conn.CreateCommand();
        cmd.CommandText = @"
            INSERT INTO speech_profiles (name, engine, voice, rate, volume, is_active, output_device_id, pan, effects)
            VALUES ($n, $e, $v, $r, $vol, $a, $dev, $pan, $fx)
            ON CONFLICT(name) DO UPDATE SET
                engine=excluded.engine, voice=excluded.voice,
                rate=excluded.rate, volume=excluded.volume, is_active=excluded.is_active,
                output_device_id=excluded.output_device_id, pan=excluded.pan, effects=excluded.effects";
        cmd.Parameters.AddWithValue("$n",   p.Name);
        cmd.Parameters.AddWithValue("$e",   p.Engine);
        cmd.Parameters.AddWithValue("$v",   p.Voice);
        cmd.Parameters.AddWithValue("$r",   p.Rate);
        cmd.Parameters.AddWithValue("$vol", p.Volume);
        cmd.Parameters.AddWithValue("$a",   p.IsActive ? 1 : 0);
        cmd.Parameters.AddWithValue("$dev", (object?)p.OutputDeviceId ?? DBNull.Value);
        cmd.Parameters.AddWithValue("$pan", p.Pan);
        cmd.Parameters.AddWithValue("$fx",  (object?)p.EffectsJson ?? DBNull.Value);
        cmd.ExecuteNonQuery();
    }

    public void DeleteSpeechProfile(int id)
    {
        using var cmd = _conn.CreateCommand();
        cmd.CommandText = "DELETE FROM speech_profiles WHERE id = $id";
        cmd.Parameters.AddWithValue("$id", id);
        cmd.ExecuteNonQuery();
        // also remove associated element styles
        using var cmd2 = _conn.CreateCommand();
        cmd2.CommandText = "DELETE FROM element_speech_styles WHERE profile_id = $id";
        cmd2.Parameters.AddWithValue("$id", id);
        cmd2.ExecuteNonQuery();
    }

    // -----------------------------------------------------------------
    // Element speech styles
    // -----------------------------------------------------------------

    public List<ElementSpeechStyle> GetElementSpeechStyles(int profileId)
    {
        using var cmd = _conn.CreateCommand();
        cmd.CommandText = "SELECT id, element, voice_id, rate, volume, pitch, pan, effects FROM element_speech_styles WHERE profile_id = $p ORDER BY element";
        cmd.Parameters.AddWithValue("$p", profileId);
        using var r = cmd.ExecuteReader();
        var list = new List<ElementSpeechStyle>();
        while (r.Read())
        {
            // pan/effects may be absent on older DB files.
            float pan = r.FieldCount > 6 && !r.IsDBNull(6) ? (float)r.GetDouble(6) : 0f;
            string? effectsJson = r.FieldCount > 7 && !r.IsDBNull(7) ? r.GetString(7) : null;
            list.Add(new ElementSpeechStyle(r.GetInt32(0), profileId, r.GetString(1),
                r.IsDBNull(2) ? "" : r.GetString(2),
                r.IsDBNull(3) ? 0  : r.GetInt32(3),
                r.IsDBNull(4) ? 100: r.GetInt32(4),
                r.IsDBNull(5) ? 0  : r.GetInt32(5),
                pan, effectsJson));
        }
        return list;
    }

    public ElementSpeechStyle? GetElementSpeechStyle(int profileId, string element)
    {
        using var cmd = _conn.CreateCommand();
        cmd.CommandText = "SELECT id, voice_id, rate, volume, pitch, pan, effects FROM element_speech_styles WHERE profile_id = $p AND element = $e";
        cmd.Parameters.AddWithValue("$p", profileId);
        cmd.Parameters.AddWithValue("$e", element);
        using var r = cmd.ExecuteReader();
        if (!r.Read()) return null;
        float pan = r.FieldCount > 5 && !r.IsDBNull(5) ? (float)r.GetDouble(5) : 0f;
        string? effectsJson = r.FieldCount > 6 && !r.IsDBNull(6) ? r.GetString(6) : null;
        return new ElementSpeechStyle(r.GetInt32(0), profileId, element,
            r.IsDBNull(1) ? "" : r.GetString(1),
            r.IsDBNull(2) ? 0  : r.GetInt32(2),
            r.IsDBNull(3) ? 100: r.GetInt32(3),
            r.IsDBNull(4) ? 0  : r.GetInt32(4),
            pan, effectsJson);
    }

    public void UpsertElementSpeechStyle(int profileId, string element,
        string voiceId, int rate, int volume, int pitch,
        float pan = 0f, string? effectsJson = null)
    {
        using var cmd = _conn.CreateCommand();
        cmd.CommandText = @"
            INSERT INTO element_speech_styles (profile_id, element, voice_id, rate, volume, pitch, pan, effects)
            VALUES ($p, $e, $v, $r, $vol, $pit, $pan, $fx)
            ON CONFLICT(profile_id, element) DO UPDATE SET
                voice_id=excluded.voice_id, rate=excluded.rate,
                volume=excluded.volume, pitch=excluded.pitch,
                pan=excluded.pan, effects=excluded.effects";
        cmd.Parameters.AddWithValue("$p",   profileId);
        cmd.Parameters.AddWithValue("$e",   element);
        cmd.Parameters.AddWithValue("$v",   voiceId);
        cmd.Parameters.AddWithValue("$r",   rate);
        cmd.Parameters.AddWithValue("$vol", volume);
        cmd.Parameters.AddWithValue("$pit", pitch);
        cmd.Parameters.AddWithValue("$pan", pan);
        cmd.Parameters.AddWithValue("$fx",  (object?)effectsJson ?? DBNull.Value);
        cmd.ExecuteNonQuery();
    }

    public void DeleteElementSpeechStyle(int profileId, string element)
    {
        using var cmd = _conn.CreateCommand();
        cmd.CommandText = "DELETE FROM element_speech_styles WHERE profile_id = $p AND element = $e";
        cmd.Parameters.AddWithValue("$p", profileId);
        cmd.Parameters.AddWithValue("$e", element);
        cmd.ExecuteNonQuery();
    }

    // -----------------------------------------------------------------
    // Effect presets — named, editable parameter sets per effect type
    // (Reverb "Church", Echo "Slapback", ...). Speech profiles / element
    // styles reference these by name (see EffectSelection in
    // ScanMaster.Core.Speech.VoiceEffects.cs); the actual numeric
    // parameters always come from here, resolved fresh at apply time.
    // -----------------------------------------------------------------

    public List<EffectPreset> GetEffectPresets(string effectType)
    {
        using var cmd = _conn.CreateCommand();
        cmd.CommandText = "SELECT id, name, params_json FROM effect_presets WHERE effect_type = $t ORDER BY name";
        cmd.Parameters.AddWithValue("$t", effectType);
        using var r = cmd.ExecuteReader();
        var list = new List<EffectPreset>();
        while (r.Read())
            list.Add(new EffectPreset(r.GetInt32(0), effectType, r.GetString(1), r.GetString(2)));
        return list;
    }

    public EffectPreset? GetEffectPreset(string effectType, string name)
    {
        using var cmd = _conn.CreateCommand();
        cmd.CommandText = "SELECT id, params_json FROM effect_presets WHERE effect_type = $t AND name = $n";
        cmd.Parameters.AddWithValue("$t", effectType);
        cmd.Parameters.AddWithValue("$n", name);
        using var r = cmd.ExecuteReader();
        if (!r.Read()) return null;
        return new EffectPreset(r.GetInt32(0), effectType, name, r.GetString(1));
    }

    public void UpsertEffectPreset(string effectType, string name, string paramsJson)
    {
        using var cmd = _conn.CreateCommand();
        cmd.CommandText = @"
            INSERT INTO effect_presets (effect_type, name, params_json)
            VALUES ($t, $n, $p)
            ON CONFLICT(effect_type, name) DO UPDATE SET params_json = excluded.params_json";
        cmd.Parameters.AddWithValue("$t", effectType);
        cmd.Parameters.AddWithValue("$n", name);
        cmd.Parameters.AddWithValue("$p", paramsJson);
        cmd.ExecuteNonQuery();
    }

    public void DeleteEffectPreset(string effectType, string name)
    {
        using var cmd = _conn.CreateCommand();
        cmd.CommandText = "DELETE FROM effect_presets WHERE effect_type = $t AND name = $n";
        cmd.Parameters.AddWithValue("$t", effectType);
        cmd.Parameters.AddWithValue("$n", name);
        cmd.ExecuteNonQuery();
    }

    /// <summary>Seeds a starter set of named presets per effect type on
    /// first run only (checked per effect type, so a user who deletes every
    /// preset of one type doesn't get it silently re-seeded on next
    /// launch, but a NEW effect type added in a later version — e.g. this
    /// one shipping 5 new effect types at once — still gets its own
    /// starter presets even on an existing install).</summary>
    private void SeedBuiltInEffectPresets()
    {
        void Seed(string effectType, params (string name, string json)[] presets)
        {
            using var check = _conn.CreateCommand();
            check.CommandText = "SELECT COUNT(*) FROM effect_presets WHERE effect_type = $t";
            check.Parameters.AddWithValue("$t", effectType);
            var count = Convert.ToInt64(check.ExecuteScalar());
            if (count > 0) return;
            foreach (var (name, json) in presets)
                UpsertEffectPreset(effectType, name, json);
        }

        Seed("Reverb",
            ("Small Room", """{"Mix":0.22,"RoomSize":0.30}"""),
            ("Large Room", """{"Mix":0.32,"RoomSize":0.55}"""),
            ("Hall",       """{"Mix":0.42,"RoomSize":0.72}"""),
            ("Church",     """{"Mix":0.55,"RoomSize":0.85}"""),
            ("Stadium",    """{"Mix":0.65,"RoomSize":0.97}"""));

        Seed("Echo",
            ("Slapback",     """{"DelayMs":90,"Feedback":0.15,"Mix":0.30}"""),
            ("Medium Delay", """{"DelayMs":300,"Feedback":0.35,"Mix":0.35}"""),
            ("Long Delay",   """{"DelayMs":600,"Feedback":0.45,"Mix":0.40}"""));

        Seed("Compression",
            ("Gentle",    """{"ThresholdDb":-12,"Ratio":2}"""),
            ("Broadcast", """{"ThresholdDb":-20,"Ratio":4}"""),
            ("Heavy",     """{"ThresholdDb":-30,"Ratio":8}"""));

        Seed("Chorus",
            ("Subtle", """{"Mix":0.20,"DepthMs":3,"RateHz":0.8,"Feedback":0.10}"""),
            ("Lush",   """{"Mix":0.50,"DepthMs":6,"RateHz":1.5,"Feedback":0.25}"""));

        Seed("Distortion",
            ("Warm Drive", """{"GainDb":6,"Edge":30}"""),
            ("Heavy Fuzz", """{"GainDb":18,"Edge":80}"""));

        Seed("Flanger",
            ("Subtle Sweep", """{"Mix":0.30,"DepthMs":2,"RateHz":0.30,"Feedback":0.20}"""),
            ("Jet Plane",    """{"Mix":0.60,"DepthMs":5,"RateHz":0.15,"Feedback":0.70}"""));

        Seed("Gargle",
            ("Robot",       """{"RateHz":20,"SquareWave":true}"""),
            ("Underwater",  """{"RateHz":5,"SquareWave":false}"""));

        Seed("Equalizer",
            ("Flat",          """{"BassDb":0,"MidDb":0,"TrebleDb":0}"""),
            ("Bass Boost",    """{"BassDb":8,"MidDb":0,"TrebleDb":0}"""),
            ("Treble Boost",  """{"BassDb":0,"MidDb":0,"TrebleDb":8}"""),
            ("Telephone",     """{"BassDb":-12,"MidDb":6,"TrebleDb":-12}"""),
            ("Warm",          """{"BassDb":3,"MidDb":0,"TrebleDb":-3}"""));
    }

    // -----------------------------------------------------------------
    // Pronunciation dictionary
    // -----------------------------------------------------------------

    public List<PronunciationEntry> GetPronunciationEntries(string scope)
    {
        using var cmd = _conn.CreateCommand();
        cmd.CommandText = "SELECT id, word, replace FROM pronunciation_dict WHERE scope = $s ORDER BY word";
        cmd.Parameters.AddWithValue("$s", scope);
        using var r = cmd.ExecuteReader();
        var list = new List<PronunciationEntry>();
        while (r.Read())
            list.Add(new PronunciationEntry(r.GetInt32(0), scope,
                r.GetString(1), r.IsDBNull(2) ? "" : r.GetString(2)));
        return list;
    }

    public void UpsertPronunciation(string scope, string word, string phoneme)
    {
        using var cmd = _conn.CreateCommand();
        cmd.CommandText = @"
            INSERT INTO pronunciation_dict (scope, word, replace) VALUES ($s, $w, $p)
            ON CONFLICT(scope, word) DO UPDATE SET replace=excluded.replace";
        cmd.Parameters.AddWithValue("$s", scope);
        cmd.Parameters.AddWithValue("$w", word);
        cmd.Parameters.AddWithValue("$p", phoneme);
        cmd.ExecuteNonQuery();
    }

    public void DeletePronunciation(int id)
    {
        using var cmd = _conn.CreateCommand();
        cmd.CommandText = "DELETE FROM pronunciation_dict WHERE id = $id";
        cmd.Parameters.AddWithValue("$id", id);
        cmd.ExecuteNonQuery();
    }

    // -----------------------------------------------------------------
    // Helpers
    // -----------------------------------------------------------------

    private void Execute(string sql)
    {
        using var cmd = _conn.CreateCommand();
        cmd.CommandText = sql;
        cmd.ExecuteNonQuery();
    }

    private void TryExecute(string sql)
    {
        try { Execute(sql); } catch { /* ignore — column already exists or unsupported */ }
    }

    // -----------------------------------------------------------------
    // Saved scanner devices (populated by Scanner Diagnostics tool)
    // -----------------------------------------------------------------

    public List<SavedScannerRow> GetSavedScanners()
    {
        var rows = new List<SavedScannerRow>();
        using var cmd = _conn.CreateCommand();
        cmd.CommandText = "SELECT id, name, protocol, endpoint, discovered_via, last_seen, is_favorite FROM scanner_devices ORDER BY is_favorite DESC, name COLLATE NOCASE";
        using var r = cmd.ExecuteReader();
        while (r.Read())
        {
            rows.Add(new SavedScannerRow(
                r.GetInt32(0), r.GetString(1), r.GetString(2), r.GetString(3),
                r.IsDBNull(4) ? null : r.GetString(4),
                r.IsDBNull(5) ? null : r.GetString(5),
                r.GetInt32(6) != 0));
        }
        return rows;
    }

    public int UpsertSavedScanner(SavedScannerRow row)
    {
        using var cmd = _conn.CreateCommand();
        cmd.CommandText = @"
            INSERT INTO scanner_devices (name, protocol, endpoint, discovered_via, last_seen, is_favorite)
            VALUES ($name, $proto, $end, $via, $seen, $fav)
            ON CONFLICT(protocol, endpoint) DO UPDATE SET
                name = excluded.name,
                discovered_via = COALESCE(excluded.discovered_via, scanner_devices.discovered_via),
                last_seen = excluded.last_seen,
                is_favorite = excluded.is_favorite;
            SELECT id FROM scanner_devices WHERE protocol = $proto AND endpoint = $end;";
        cmd.Parameters.AddWithValue("$name", row.Name);
        cmd.Parameters.AddWithValue("$proto", row.Protocol);
        cmd.Parameters.AddWithValue("$end", row.Endpoint);
        cmd.Parameters.AddWithValue("$via", (object?)row.DiscoveredVia ?? DBNull.Value);
        cmd.Parameters.AddWithValue("$seen", row.LastSeen ?? DateTime.UtcNow.ToString("O"));
        cmd.Parameters.AddWithValue("$fav", row.IsFavorite ? 1 : 0);
        var result = cmd.ExecuteScalar();
        return result is long l ? (int)l : Convert.ToInt32(result ?? 0);
    }

    public void DeleteSavedScanner(int id)
    {
        using var cmd = _conn.CreateCommand();
        cmd.CommandText = "DELETE FROM scanner_devices WHERE id = $id";
        cmd.Parameters.AddWithValue("$id", id);
        cmd.ExecuteNonQuery();
    }

    public void TouchSavedScanner(int id)
    {
        using var cmd = _conn.CreateCommand();
        cmd.CommandText = "UPDATE scanner_devices SET last_seen = $now WHERE id = $id";
        cmd.Parameters.AddWithValue("$now", DateTime.UtcNow.ToString("O"));
        cmd.Parameters.AddWithValue("$id", id);
        cmd.ExecuteNonQuery();
    }

    // -----------------------------------------------------------------
    // Helpers
    // -----------------------------------------------------------------

    public void Dispose() => _conn.Dispose();
}

public sealed record SavedScannerRow(
    int     Id,
    string  Name,
    string  Protocol,    // WIA1 | WIA2 | eSCL | TWAIN
    string  Endpoint,    // eSCL: full base URL; WIA/TWAIN: device id
    string? DiscoveredVia,
    string? LastSeen,
    bool    IsFavorite);
