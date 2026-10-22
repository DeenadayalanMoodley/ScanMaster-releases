// Downloads and applies an UpdateInfo.
//
// Installed mode → grab the Setup-*.exe and launch Inno Setup silently with
//   /CLOSEAPPLICATIONS /RESTARTAPPLICATIONS so it shuts the running app down,
//   swaps files, and restarts it. PreferencesDb lives in %LocalAppData% so it
//   survives the upgrade untouched.
//
// Portable mode  → grab the zip, then hand off to ScanMaster.UpdateHelper.exe
//   (a tiny single-file exe shipped alongside ScanMaster.exe) which waits for
//   our process to exit, atomically swaps app\ with the new contents, preserves
//   data\, tools\dictionaries\, tools\paddle-models\, portable.marker, and any
//   *.log files, then re-launches ScanMaster.exe.

using System;
using System.Diagnostics;
using System.IO;
using System.Net.Http;
using System.Text.Json;
using System.Threading;
using System.Threading.Tasks;

namespace ScanMaster.Core.Updates;

public static class UpdateInstaller
{
    /// <summary>Downloads the right asset for the current install mode and
    /// launches the appropriate updater. The caller should shut down the WPF
    /// app after this method returns.</summary>
    public static async Task<bool> RunAsync(UpdateInfo info, IProgress<double>? progress = null,
        CancellationToken ct = default)
    {
        if (AppPaths.IsPortable)
            return await RunPortableAsync(info, progress, ct).ConfigureAwait(false);
        return await RunInstalledAsync(info, progress, ct).ConfigureAwait(false);
    }

    // ── Installed mode (Inno Setup silent install) ─────────────────────────

    private static async Task<bool> RunInstalledAsync(UpdateInfo info,
        IProgress<double>? progress, CancellationToken ct)
    {
        if (string.IsNullOrEmpty(info.InstallerUrl)) return false;
        var temp = Path.Combine(Path.GetTempPath(),
            $"ScanMaster-Setup-{info.Version}.exe");
        if (!await DownloadAsync(info.InstallerUrl, temp, progress, ct).ConfigureAwait(false))
            return false;

        // /SILENT (not /VERYSILENT) so the user still sees progress; the
        // app-close/restart flags handle the running instance for us.
        Process.Start(new ProcessStartInfo
        {
            FileName  = temp,
            Arguments = "/SILENT /CLOSEAPPLICATIONS /RESTARTAPPLICATIONS",
            UseShellExecute = true,
        });
        return true;
    }

    // ── Portable mode (helper.exe atomic swap) ─────────────────────────────

    private static async Task<bool> RunPortableAsync(UpdateInfo info,
        IProgress<double>? progress, CancellationToken ct)
    {
        if (string.IsNullOrEmpty(info.ZipUrl)) return false;

        var staging = Path.Combine(AppPaths.HomeDirectory, "..", "update-staging");
        staging = Path.GetFullPath(staging);
        Directory.CreateDirectory(staging);
        var zipPath = Path.Combine(staging, $"ScanMaster-portable-{info.Version}.zip");

        if (!await DownloadAsync(info.ZipUrl, zipPath, progress, ct).ConfigureAwait(false))
            return false;

        var manifestPath = Path.Combine(staging, "manifest.json");
        var manifest = new
        {
            sourceZip   = zipPath,
            targetRoot  = AppPaths.HomeDirectory,
            restartExe  = Path.Combine(AppPaths.HomeDirectory, "ScanMaster.exe"),
            pid         = Process.GetCurrentProcess().Id,
            version     = info.Version.ToString(),
        };
        await File.WriteAllTextAsync(manifestPath,
            JsonSerializer.Serialize(manifest, new JsonSerializerOptions { WriteIndented = true }),
            ct).ConfigureAwait(false);

        var helper = Path.Combine(AppPaths.HomeDirectory, "ScanMaster.UpdateHelper.exe");
        if (!File.Exists(helper))
        {
            // The helper ships next to ScanMaster.exe in v2.15+ builds. If it's
            // missing (e.g. upgrading from a pre-v2.15 portable), tell the
            // caller so it can fall back to a manual-download message.
            throw new FileNotFoundException(
                "ScanMaster.UpdateHelper.exe not found alongside the main exe — manual update required.",
                helper);
        }

        // Copy the helper to a temp location BEFORE launching it. The helper's
        // job is to unzip the new portable bundle on top of the install
        // directory, and the new bundle contains a fresh
        // ScanMaster.UpdateHelper.exe — but Windows refuses to overwrite a
        // running .exe. Running the helper from %TEMP% leaves the install-dir
        // copy unlocked and freely replaceable.
        var tempHelper = Path.Combine(Path.GetTempPath(),
            $"ScanMaster.UpdateHelper.{info.Version}.exe");
        try
        {
            File.Copy(helper, tempHelper, overwrite: true);
        }
        catch (Exception ex)
        {
            throw new IOException(
                $"Could not stage update helper to {tempHelper}: {ex.Message}", ex);
        }

        Process.Start(new ProcessStartInfo
        {
            FileName  = tempHelper,
            Arguments = $"\"{manifestPath}\"",
            UseShellExecute = false,
            WorkingDirectory = staging,
        });
        return true;
    }

    // ── Shared download with simple progress ───────────────────────────────

    private static async Task<bool> DownloadAsync(string url, string dest,
        IProgress<double>? progress, CancellationToken ct)
    {
        try
        {
            using var http = new HttpClient { Timeout = TimeSpan.FromMinutes(10) };
            http.DefaultRequestHeaders.UserAgent.ParseAdd("ScanMaster-Updater/1.0");

            using var resp = await http.GetAsync(url, HttpCompletionOption.ResponseHeadersRead, ct)
                .ConfigureAwait(false);
            resp.EnsureSuccessStatusCode();

            var total = resp.Content.Headers.ContentLength ?? -1L;
            var received = 0L;
            await using var input  = await resp.Content.ReadAsStreamAsync(ct).ConfigureAwait(false);
            await using var output = File.Create(dest);

            var buf = new byte[81920];
            int n;
            while ((n = await input.ReadAsync(buf, ct).ConfigureAwait(false)) > 0)
            {
                await output.WriteAsync(buf.AsMemory(0, n), ct).ConfigureAwait(false);
                received += n;
                if (total > 0) progress?.Report((double)received / total);
            }
            return true;
        }
        catch
        {
            try { if (File.Exists(dest)) File.Delete(dest); } catch { }
            return false;
        }
    }
}
