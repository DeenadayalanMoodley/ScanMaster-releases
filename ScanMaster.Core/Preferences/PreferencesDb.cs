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
    string? OutputDeviceId = null, float Pan = 0f);

public record ElementSpeechStyle(int Id, int ProfileId, string Element,
    string VoiceId, int Rate, int Volume, int Pitch);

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
        ");

        // Migrations — ADD COLUMN is idempotent via try/catch (SQLite errors if
        // the column already exists, which we can safely ignore).
        TryExecute("ALTER TABLE speech_profiles ADD COLUMN is_active INTEGER DEFAULT 0");
        TryExecute("ALTER TABLE speech_profiles ADD COLUMN output_device_id TEXT DEFAULT NULL");
        TryExecute("ALTER TABLE speech_profiles ADD COLUMN pan REAL DEFAULT 0");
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
        cmd.CommandText = "SELECT id, name, engine, voice, rate, volume, is_active, output_device_id, pan FROM speech_profiles ORDER BY name";
        using var r = cmd.ExecuteReader();
        var list = new List<SpeechProfile>();
        while (r.Read())
        {
            // is_active/output_device_id/pan may be absent on older DB files
            // (migrations add them, but reader FieldCount tells us if the
            // column was actually returned).
            bool isActive = r.FieldCount > 6 && !r.IsDBNull(6) && r.GetInt32(6) == 1;
            string? outputDeviceId = r.FieldCount > 7 && !r.IsDBNull(7) ? r.GetString(7) : null;
            float pan = r.FieldCount > 8 && !r.IsDBNull(8) ? (float)r.GetDouble(8) : 0f;
            list.Add(new SpeechProfile(r.GetInt32(0), r.GetString(1),
                r.IsDBNull(2) ? "" : r.GetString(2),
                r.IsDBNull(3) ? "" : r.GetString(3),
                r.IsDBNull(4) ? 0  : r.GetInt32(4),
                r.IsDBNull(5) ? 100: r.GetInt32(5),
                isActive, outputDeviceId, pan));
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
            INSERT INTO speech_profiles (name, engine, voice, rate, volume, is_active, output_device_id, pan)
            VALUES ($n, $e, $v, $r, $vol, $a, $dev, $pan)
            ON CONFLICT(name) DO UPDATE SET
                engine=excluded.engine, voice=excluded.voice,
                rate=excluded.rate, volume=excluded.volume, is_active=excluded.is_active,
                output_device_id=excluded.output_device_id, pan=excluded.pan";
        cmd.Parameters.AddWithValue("$n",   p.Name);
        cmd.Parameters.AddWithValue("$e",   p.Engine);
        cmd.Parameters.AddWithValue("$v",   p.Voice);
        cmd.Parameters.AddWithValue("$r",   p.Rate);
        cmd.Parameters.AddWithValue("$vol", p.Volume);
        cmd.Parameters.AddWithValue("$a",   p.IsActive ? 1 : 0);
        cmd.Parameters.AddWithValue("$dev", (object?)p.OutputDeviceId ?? DBNull.Value);
        cmd.Parameters.AddWithValue("$pan", p.Pan);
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
        cmd.CommandText = "SELECT id, element, voice_id, rate, volume, pitch FROM element_speech_styles WHERE profile_id = $p ORDER BY element";
        cmd.Parameters.AddWithValue("$p", profileId);
        using var r = cmd.ExecuteReader();
        var list = new List<ElementSpeechStyle>();
        while (r.Read())
            list.Add(new ElementSpeechStyle(r.GetInt32(0), profileId, r.GetString(1),
                r.IsDBNull(2) ? "" : r.GetString(2),
                r.IsDBNull(3) ? 0  : r.GetInt32(3),
                r.IsDBNull(4) ? 100: r.GetInt32(4),
                r.IsDBNull(5) ? 0  : r.GetInt32(5)));
        return list;
    }

    public ElementSpeechStyle? GetElementSpeechStyle(int profileId, string element)
    {
        using var cmd = _conn.CreateCommand();
        cmd.CommandText = "SELECT id, voice_id, rate, volume, pitch FROM element_speech_styles WHERE profile_id = $p AND element = $e";
        cmd.Parameters.AddWithValue("$p", profileId);
        cmd.Parameters.AddWithValue("$e", element);
        using var r = cmd.ExecuteReader();
        if (!r.Read()) return null;
        return new ElementSpeechStyle(r.GetInt32(0), profileId, element,
            r.IsDBNull(1) ? "" : r.GetString(1),
            r.IsDBNull(2) ? 0  : r.GetInt32(2),
            r.IsDBNull(3) ? 100: r.GetInt32(3),
            r.IsDBNull(4) ? 0  : r.GetInt32(4));
    }

    public void UpsertElementSpeechStyle(int profileId, string element,
        string voiceId, int rate, int volume, int pitch)
    {
        using var cmd = _conn.CreateCommand();
        cmd.CommandText = @"
            INSERT INTO element_speech_styles (profile_id, element, voice_id, rate, volume, pitch)
            VALUES ($p, $e, $v, $r, $vol, $pit)
            ON CONFLICT(profile_id, element) DO UPDATE SET
                voice_id=excluded.voice_id, rate=excluded.rate,
                volume=excluded.volume, pitch=excluded.pitch";
        cmd.Parameters.AddWithValue("$p",   profileId);
        cmd.Parameters.AddWithValue("$e",   element);
        cmd.Parameters.AddWithValue("$v",   voiceId);
        cmd.Parameters.AddWithValue("$r",   rate);
        cmd.Parameters.AddWithValue("$vol", volume);
        cmd.Parameters.AddWithValue("$pit", pitch);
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
