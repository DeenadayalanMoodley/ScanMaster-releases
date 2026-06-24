using System;
using System.IO;
using Microsoft.Data.Sqlite;
using ScanMaster.Core.Preferences;

namespace ScanMaster.Tests;

public class PreferencesDbSecurityTests
{
    [Fact]
    public void SetSetting_EncryptsValueAtRest_AndRoundTrips()
    {
        var dbPath = Path.Combine(Path.GetTempPath(), $"sm_prefs_{Guid.NewGuid():N}.db");
        try
        {
            using (var db = new PreferencesDb(dbPath))
            {
                db.SetSetting("prefs.test.secret", "my-secret-value");
                var value = db.GetSetting("prefs.test.secret");
                Assert.Equal("my-secret-value", value);
            }

            using var conn = new SqliteConnection($"Data Source={dbPath}");
            conn.Open();
            using var cmd = conn.CreateCommand();
            cmd.CommandText = "SELECT value FROM settings WHERE key = $k";
            cmd.Parameters.AddWithValue("$k", "prefs.test.secret");
            var raw = cmd.ExecuteScalar() as string;

            Assert.NotNull(raw);
            Assert.StartsWith("enc:v1:", raw!, StringComparison.Ordinal);
            Assert.DoesNotContain("my-secret-value", raw!, StringComparison.Ordinal);
        }
        finally
        {
            try
            {
                if (File.Exists(dbPath)) File.Delete(dbPath);
            }
            catch
            {
                // Best-effort cleanup for Windows file-lock timing in tests.
            }
        }
    }

    [Fact]
    public void GetSetting_MigratesLegacyPlaintextRow_ToEncrypted()
    {
        var dbPath = Path.Combine(Path.GetTempPath(), $"sm_prefs_{Guid.NewGuid():N}.db");
        try
        {
            using (var db = new PreferencesDb(dbPath))
            {
                // Ensure schema exists, then inject a legacy plaintext row.
            }

            using (var conn = new SqliteConnection($"Data Source={dbPath}"))
            {
                conn.Open();
                using var upsert = conn.CreateCommand();
                upsert.CommandText = "INSERT OR REPLACE INTO settings (key, value) VALUES ($k, $v)";
                upsert.Parameters.AddWithValue("$k", "prefs.test.legacy");
                upsert.Parameters.AddWithValue("$v", "legacy-plain");
                upsert.ExecuteNonQuery();
            }

            using (var db = new PreferencesDb(dbPath))
            {
                var migratedValue = db.GetSetting("prefs.test.legacy");
                Assert.Equal("legacy-plain", migratedValue);
            }

            using var verify = new SqliteConnection($"Data Source={dbPath}");
            verify.Open();
            using var cmd = verify.CreateCommand();
            cmd.CommandText = "SELECT value FROM settings WHERE key = $k";
            cmd.Parameters.AddWithValue("$k", "prefs.test.legacy");
            var raw = cmd.ExecuteScalar() as string;

            Assert.NotNull(raw);
            Assert.StartsWith("enc:v1:", raw!, StringComparison.Ordinal);
            Assert.DoesNotContain("legacy-plain", raw!, StringComparison.Ordinal);
        }
        finally
        {
            try
            {
                if (File.Exists(dbPath)) File.Delete(dbPath);
            }
            catch
            {
                // Best-effort cleanup for Windows file-lock timing in tests.
            }
        }
    }
}
