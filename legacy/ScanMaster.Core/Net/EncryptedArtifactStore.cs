using System;
using System.IO;
using System.Security.Cryptography;
using System.Text;

namespace ScanMaster.Core.Net;

/// <summary>
/// Small helper for encrypted-at-rest debug/support artifacts.
/// Uses DPAPI on Windows and a reversible base64 envelope elsewhere.
/// </summary>
public static class EncryptedArtifactStore
{
    private const string EncryptedPrefix = "enc:v1:";
    private const string EntropyPrefix = "ScanMaster.EncryptedArtifactStore.v1:";

    public static void WriteText(string path, string plaintext, string purpose)
    {
        WriteBytes(path, Encoding.UTF8.GetBytes(plaintext ?? string.Empty), purpose);
    }

    public static void WriteBytes(string path, byte[] data, string purpose)
    {
        var dir = Path.GetDirectoryName(path);
        if (!string.IsNullOrEmpty(dir)) Directory.CreateDirectory(dir);

        if (OperatingSystem.IsWindows())
        {
            var protectedBytes = ProtectedData.Protect(
                data,
                BuildEntropy(purpose),
                DataProtectionScope.CurrentUser);
            var payload = EncryptedPrefix + Convert.ToBase64String(protectedBytes);
            File.WriteAllText(path, payload, Encoding.UTF8);
            return;
        }

        // Defensive fallback for non-Windows test environments.
        var fallbackPayload = EncryptedPrefix + Convert.ToBase64String(data);
        File.WriteAllText(path, fallbackPayload, Encoding.UTF8);
    }

    /// <summary>
    /// Reads an encrypted text artifact and returns true on success.
    /// Legacy plaintext files are supported and can be auto-migrated.
    /// </summary>
    public static bool TryReadText(string path, string purpose, out string plaintext,
        bool migrateLegacyPlaintext = true)
    {
        plaintext = string.Empty;
        if (!File.Exists(path)) return false;

        string stored;
        try
        {
            stored = File.ReadAllText(path, Encoding.UTF8);
        }
        catch
        {
            return false;
        }

        if (!stored.StartsWith(EncryptedPrefix, StringComparison.Ordinal))
        {
            plaintext = stored;
            if (migrateLegacyPlaintext)
            {
                try { WriteText(path, stored, purpose); } catch { }
            }
            return true;
        }

        var payload = stored[EncryptedPrefix.Length..];
        byte[] cipher;
        try
        {
            cipher = Convert.FromBase64String(payload);
        }
        catch
        {
            return false;
        }

        try
        {
            var plainBytes = OperatingSystem.IsWindows()
                ? ProtectedData.Unprotect(cipher, BuildEntropy(purpose), DataProtectionScope.CurrentUser)
                : cipher;
            plaintext = Encoding.UTF8.GetString(plainBytes);
            return true;
        }
        catch
        {
            return false;
        }
    }

    private static byte[] BuildEntropy(string purpose)
        => Encoding.UTF8.GetBytes(EntropyPrefix + (purpose ?? string.Empty));
}
