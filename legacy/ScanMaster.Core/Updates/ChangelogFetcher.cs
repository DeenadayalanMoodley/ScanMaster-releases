// Fetches the latest CHANGELOG.md from the project's main branch on GitHub for
// the Release Notes dialog's "Refresh from GitHub" button.
//
// The bundled copy (shipped in {app}\help\CHANGELOG.md by the installer, or at
// the repo root in dev builds) is the fallback so the dialog is useful offline.

using System;
using System.IO;
using System.Net.Http;
using System.Threading;
using System.Threading.Tasks;

namespace ScanMaster.Core.Updates;

public static class ChangelogFetcher
{
    // GitHub raw URL: main branch, project root.
    public const string Url =
        "https://raw.githubusercontent.com/DeenadayalanMoodley/ScanMaster-releases/main/CHANGELOG.md";

    private static string CachePath
        => Path.Combine(AppPaths.CacheDirectory, "CHANGELOG-remote.md");

    /// <summary>The bundled CHANGELOG that ships with the installer.
    /// Returns the dev-tree copy when running from a build folder.</summary>
    public static string? FindBundledChangelog()
    {
        var candidates = new[]
        {
            Path.Combine(AppPaths.HelpDirectory, "CHANGELOG.md"),     // installed: {app}\help\
            Path.Combine(AppPaths.HomeDirectory, "CHANGELOG.md"),     // dev / portable root
            Path.Combine(AppPaths.HomeDirectory, "..", "CHANGELOG.md"),
        };
        foreach (var c in candidates)
        {
            try { if (File.Exists(c)) return Path.GetFullPath(c); }
            catch { }
        }
        return null;
    }

    public static string? CachedChangelogPath
        => File.Exists(CachePath) ? CachePath : null;

    /// <summary>Returns the freshest local source for the dialog to parse on open.
    /// Prefers the cache when it is newer than the bundled file; otherwise
    /// returns the bundled path.</summary>
    public static string? GetBestAvailable()
    {
        var bundled = FindBundledChangelog();
        var cached  = CachedChangelogPath;
        if (cached is null) return bundled;
        if (bundled is null) return cached;
        try
        {
            return File.GetLastWriteTimeUtc(cached) >= File.GetLastWriteTimeUtc(bundled)
                ? cached : bundled;
        }
        catch { return bundled; }
    }

    /// <summary>Downloads the latest CHANGELOG.md from GitHub and writes it to the
    /// per-user cache. Returns the path on success, null on network failure.</summary>
    public static async Task<string?> FetchAsync(CancellationToken ct = default)
    {
        try
        {
            using var http = new HttpClient { Timeout = TimeSpan.FromSeconds(20) };
            http.DefaultRequestHeaders.UserAgent.ParseAdd(
                "ScanMaster/" + (System.Reflection.Assembly.GetExecutingAssembly()
                    .GetName().Version?.ToString() ?? "0.0"));
            var body = await http.GetStringAsync(Url, ct).ConfigureAwait(false);
            if (string.IsNullOrWhiteSpace(body)) return null;
            Directory.CreateDirectory(Path.GetDirectoryName(CachePath)!);
            await File.WriteAllTextAsync(CachePath, body, ct).ConfigureAwait(false);
            return CachePath;
        }
        catch
        {
            return null;
        }
    }
}
