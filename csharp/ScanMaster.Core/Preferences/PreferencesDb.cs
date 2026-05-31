// SQLite-backed preferences store.
// Mirrors scan_master/db.py. Uses Microsoft.Data.Sqlite NuGet package.
// Same schema as the Python version so existing scan_master.db files load cleanly.

using System;
using System.Collections.Generic;
using System.IO;
using Microsoft.Data.Sqlite;

namespace ScanMaster.Core.Preferences;

public sealed class PreferencesDb : IDisposable
{
    private readonly SqliteConnection _conn;

    // Default path: alongside the EXE (portable, no registry)
    public static readonly string DefaultPath =
        Path.Combine(AppContext.BaseDirectory, "scan_master.db");

    public PreferencesDb(string? dbPath = null)
    {
        dbPath ??= DefaultPath;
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
                volume      INTEGER
            );
            CREATE TABLE IF NOT EXISTS pronunciation_dict (
                id       INTEGER PRIMARY KEY,
                scope    TEXT,
                word     TEXT,
                replace  TEXT
            );
            CREATE TABLE IF NOT EXISTS recent_files (
                path       TEXT PRIMARY KEY,
                accessed   TEXT
            );
        ");
    }

    // -----------------------------------------------------------------
    // Settings
    // -----------------------------------------------------------------

    public string? GetSetting(string key)
    {
        using var cmd = _conn.CreateCommand();
        cmd.CommandText = "SELECT value FROM settings WHERE key = $k";
        cmd.Parameters.AddWithValue("$k", key);
        return cmd.ExecuteScalar() as string;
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
        using var cmd = _conn.CreateCommand();
        cmd.CommandText = "INSERT OR REPLACE INTO settings (key, value) VALUES ($k, $v)";
        cmd.Parameters.AddWithValue("$k", key);
        cmd.Parameters.AddWithValue("$v", value);
        cmd.ExecuteNonQuery();
    }

    public void SetSetting(string key, int value)    => SetSetting(key, value.ToString());
    public void SetSetting(string key, bool value)   => SetSetting(key, value ? "1" : "0");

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
    // Helpers
    // -----------------------------------------------------------------

    private void Execute(string sql)
    {
        using var cmd = _conn.CreateCommand();
        cmd.CommandText = sql;
        cmd.ExecuteNonQuery();
    }

    public void Dispose() => _conn.Dispose();
}
