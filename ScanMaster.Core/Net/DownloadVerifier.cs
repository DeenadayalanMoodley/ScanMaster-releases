// Integrity verification for downloaded model / language-pack files.
//
// Two layers of defence:
//   1. Pinned hashes — when we ship a known-good SHA-256 for a file, the
//      downloaded bytes MUST match it or the file is rejected. This is the real
//      defence against a compromised or MITM'd CDN.
//   2. Server-advertised hash — content-addressed stores (Hugging Face / GitHub
//      LFS) expose the blob's SHA-256 in the ETag / X-Linked-ETag header. When
//      no pinned hash exists we still verify the written bytes against what the
//      server claims, which catches truncation and in-flight corruption.
//
// A file that matches neither (no pin, no usable header) is allowed through but
// its computed hash is logged, so a maintainer can pin it later.

using System;
using System.IO;
using System.Linq;
using System.Net.Http.Headers;
using System.Security.Cryptography;
using ScanMaster.Core.Logging;

namespace ScanMaster.Core.Net;

public static class DownloadVerifier
{
    /// <summary>Lower-case hex SHA-256 of a file on disk.</summary>
    public static string Sha256Hex(string path)
    {
        using var sha = SHA256.Create();
        using var fs  = File.OpenRead(path);
        return Convert.ToHexString(sha.ComputeHash(fs)).ToLowerInvariant();
    }

    /// <summary>
    /// Returns the SHA-256 a content-addressed store advertises for the blob via
    /// ETag / X-Linked-ETag, or null if the headers don't carry one.
    /// </summary>
    public static string? ServerAdvertisedSha256(HttpResponseHeaders headers)
    {
        foreach (var name in new[] { "X-Linked-ETag", "ETag" })
        {
            if (!headers.TryGetValues(name, out var values)) continue;
            foreach (var raw in values)
            {
                var v = raw.Trim().TrimStart('W', '/').Trim('"');
                if (v.StartsWith("sha256:", StringComparison.OrdinalIgnoreCase))
                    v = v["sha256:".Length..];
                if (IsSha256Hex(v)) return v.ToLowerInvariant();
            }
        }
        return null;
    }

    /// <summary>
    /// Verifies <paramref name="path"/> against an expected hash. The pinned hash
    /// (if any) takes priority; otherwise the server-advertised hash is used.
    /// On mismatch the file is deleted and an exception is thrown. When no
    /// expected hash is available the computed hash is logged and the file kept.
    /// </summary>
    public static void Verify(string path, string? pinnedSha256, string? serverSha256, string label)
    {
        var expected = !string.IsNullOrWhiteSpace(pinnedSha256) ? pinnedSha256 : serverSha256;
        var actual   = Sha256Hex(path);

        if (string.IsNullOrWhiteSpace(expected))
        {
            AppLogger.Info("Download", "No expected hash for {0}; computed sha256={1}", label, actual);
            return;
        }

        if (!string.Equals(actual, expected.Trim(), StringComparison.OrdinalIgnoreCase))
        {
            try { File.Delete(path); } catch { /* best-effort cleanup */ }
            throw new InvalidDataException(
                $"Integrity check failed for {label}: expected SHA-256 {expected}, got {actual}. " +
                "The download was rejected and deleted.");
        }
    }

    private static bool IsSha256Hex(string s)
        => s.Length == 64 && s.All(Uri.IsHexDigit);
}
