// Checks the project's GitHub Releases for a newer version of ScanMaster.
//
// Cadence: at most once every 24h (App.xaml.cs schedules CheckAsync on a
// background task after MainWindow.Show()). The user can force a check via
// Help > Check for updates… (bypasses the daily throttle).
//
// Output: an UpdateInfo describing the newest release that is *both* newer
// than the running version and not equal to the user's "ignored" version.
// Null means "no update visible to this user right now".

using System;
using System.Linq;
using System.Net.Http;
using System.Text.Json;
using System.Threading;
using System.Threading.Tasks;
using ScanMaster.Core.Preferences;

namespace ScanMaster.Core.Updates;

public sealed record UpdateInfo(
    Version Version,
    string  TagName,
    string  Notes,
    string? InstallerUrl,
    string? ZipUrl);

/// <summary>Distinguishes "no update because we are current" from "could
/// not check (network failure, rate limit, etc.)" — the v2.15.10 manual
/// check conflated these into a single misleading "you are on the latest
/// version" message.</summary>
public enum CheckStatus { UpToDate, UpdateAvailable, CheckFailed }

public sealed record CheckResult(CheckStatus Status, UpdateInfo? Info, string? Error);

public static class UpdateChecker
{
    public const string LatestReleaseApi =
        "https://api.github.com/repos/DeenadayalanMoodley/ScanMaster-releases/releases/latest";

    private const string LastCheckKey = "update.last_check_utc";
    private const string IgnoredKey   = "update.ignored_version";

    /// <summary>Time since the last network check, or TimeSpan.MaxValue if never.</summary>
    public static TimeSpan TimeSinceLastCheck(PreferencesDb prefs)
    {
        var s = prefs.GetSetting(LastCheckKey);
        if (s is null) return TimeSpan.MaxValue;
        if (!DateTime.TryParse(s, System.Globalization.CultureInfo.InvariantCulture,
            System.Globalization.DateTimeStyles.AssumeUniversal | System.Globalization.DateTimeStyles.AdjustToUniversal,
            out var last)) return TimeSpan.MaxValue;
        return DateTime.UtcNow - last;
    }

    public static void MarkChecked(PreferencesDb prefs)
        => prefs.SetSetting(LastCheckKey,
            DateTime.UtcNow.ToString("O", System.Globalization.CultureInfo.InvariantCulture));

    public static void IgnoreVersion(PreferencesDb prefs, Version v)
        => prefs.SetSetting(IgnoredKey, v.ToString());

    private static Version? GetIgnored(PreferencesDb prefs)
        => Version.TryParse(prefs.GetSetting(IgnoredKey) ?? "", out var v) ? v : null;

    /// <summary>Pads a Version to 4 components so 2.15.10 (revision = -1)
    /// compares equal to 2.15.10.0 instead of less-than. Without this,
    /// `Version.Parse("2.15.10") &lt;= AssemblyVersion("2.15.10.0")` was
    /// TRUE, suppressing legitimate updates of equal semantic version
    /// (the bug behind v2.15.10's "always says latest" report).</summary>
    private static Version Normalize(Version v) =>
        new(v.Major, v.Minor, Math.Max(v.Build, 0), Math.Max(v.Revision, 0));

    /// <summary>Legacy entry point kept for source compat — returns the
    /// UpdateInfo when one is available, null otherwise. Prefer
    /// <see cref="CheckResultAsync"/> which distinguishes UpToDate from
    /// CheckFailed.</summary>
    public static async Task<UpdateInfo?> CheckAsync(PreferencesDb prefs, bool force,
        CancellationToken ct = default)
    {
        var result = await CheckResultAsync(prefs, force, ct).ConfigureAwait(false);
        return result.Info;
    }

    /// <summary>Returns a structured result with UpToDate / UpdateAvailable /
    /// CheckFailed status. Honors the 24h throttle unless
    /// <paramref name="force"/> is true; manual (force) checks also bypass
    /// the ignored-version filter so a previous Ignore-this-version click
    /// can't silence the user's explicit ask.</summary>
    public static async Task<CheckResult> CheckResultAsync(PreferencesDb prefs, bool force,
        CancellationToken ct = default)
    {
        if (!force && TimeSinceLastCheck(prefs) < TimeSpan.FromHours(24))
            return new CheckResult(CheckStatus.UpToDate, null, null);

        try
        {
            using var http = new HttpClient { Timeout = TimeSpan.FromSeconds(15) };
            var ver = System.Reflection.Assembly.GetExecutingAssembly().GetName().Version ?? new Version(0, 0);
            http.DefaultRequestHeaders.UserAgent.ParseAdd($"ScanMaster/{ver}");
            http.DefaultRequestHeaders.Accept.ParseAdd("application/vnd.github+json");

            var json = await http.GetStringAsync(LatestReleaseApi, ct).ConfigureAwait(false);
            MarkChecked(prefs);

            using var doc = JsonDocument.Parse(json);
            var root = doc.RootElement;
            var tag = root.GetProperty("tag_name").GetString() ?? "";
            var body = root.TryGetProperty("body", out var b) ? (b.GetString() ?? "") : "";

            var stripped = tag.TrimStart('v', 'V');
            if (!Version.TryParse(stripped, out var releaseVerRaw))
                return new CheckResult(CheckStatus.CheckFailed,
                    null, $"GitHub returned an unparseable tag: '{tag}'.");

            var releaseVer = Normalize(releaseVerRaw);
            var current    = Normalize(System.Reflection.Assembly.GetExecutingAssembly()
                                            .GetName().Version ?? new Version(0, 0));
            if (releaseVer <= current)
                return new CheckResult(CheckStatus.UpToDate, null, null);

            // Respect user's "ignore this version" choice (unless they ran a
            // manual check — manual overrides ignore).
            if (!force && GetIgnored(prefs) is { } ignoredRaw &&
                Normalize(ignoredRaw) == releaseVer)
                return new CheckResult(CheckStatus.UpToDate, null, null);

            string? installerUrl = null;
            string? zipUrl = null;
            if (root.TryGetProperty("assets", out var assets) && assets.ValueKind == JsonValueKind.Array)
            {
                foreach (var asset in assets.EnumerateArray())
                {
                    var name = asset.TryGetProperty("name", out var n) ? n.GetString() : null;
                    var url  = asset.TryGetProperty("browser_download_url", out var u) ? u.GetString() : null;
                    if (name is null || url is null) continue;
                    if (name.EndsWith(".exe", StringComparison.OrdinalIgnoreCase) &&
                        name.Contains("Setup", StringComparison.OrdinalIgnoreCase))
                        installerUrl = url;
                    else if (name.EndsWith(".zip", StringComparison.OrdinalIgnoreCase))
                        zipUrl = url;
                }
            }

            var info = new UpdateInfo(releaseVer, tag, body, installerUrl, zipUrl);
            return new CheckResult(CheckStatus.UpdateAvailable, info, null);
        }
        catch (Exception ex)
        {
            // Network failure, GitHub rate limit, or malformed JSON — surface
            // the message so the UI can show "couldn't check" instead of the
            // misleading "you are on the latest version".
            return new CheckResult(CheckStatus.CheckFailed, null, ex.Message);
        }
    }
}
