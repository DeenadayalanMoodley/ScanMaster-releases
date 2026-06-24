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

    /// <summary>Returns the latest release if it is strictly newer than the
    /// currently running version AND not on the user's ignore list. Honors the
    /// 24h throttle unless <paramref name="force"/> is true.</summary>
    public static async Task<UpdateInfo?> CheckAsync(PreferencesDb prefs, bool force,
        CancellationToken ct = default)
    {
        if (!force && TimeSinceLastCheck(prefs) < TimeSpan.FromHours(24))
            return null;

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
            if (!Version.TryParse(stripped, out var releaseVer)) return null;

            var current = System.Reflection.Assembly.GetExecutingAssembly().GetName().Version ?? new Version(0, 0);
            if (releaseVer <= current) return null;

            // Respect user's "ignore this version" choice (unless they ran a
            // manual check — manual overrides ignore).
            if (!force && GetIgnored(prefs) is { } ignored && ignored == releaseVer)
                return null;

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

            return new UpdateInfo(releaseVer, tag, body, installerUrl, zipUrl);
        }
        catch
        {
            // Network failure, GitHub rate limit, or malformed JSON — silent.
            return null;
        }
    }
}
