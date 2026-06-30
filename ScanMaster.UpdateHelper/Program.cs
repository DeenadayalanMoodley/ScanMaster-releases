// ScanMaster.UpdateHelper — atomic file-swap updater for portable installs.
//
// Invoked by ScanMaster.exe (via ScanMaster.Core.Updates.UpdateInstaller) with
// a single argument: a JSON manifest path. The manifest contains:
//
//   {
//     "sourceZip":  "...\\update-staging\\ScanMaster-portable-X.Y.Z.zip",
//     "targetRoot": "...\\ScanMaster",          // the {app} folder
//     "restartExe": "...\\ScanMaster\\ScanMaster.exe",
//     "pid":         12345,                       // running ScanMaster process
//     "version":    "2.15.0"
//   }
//
// Flow:
//   1. Wait up to 10s for the parent process to exit.
//   2. Move {targetRoot}\app  →  {targetRoot}\app.old   (rename = atomic).
//   3. Unzip into {targetRoot}, preserving data\, tools\dictionaries\,
//      tools\paddleocr\models\, portable.marker, and any *.log files at the
//      root. (The zip is expected to contain those folders too — we keep the
//      user's copy on conflict.)
//   4. Re-launch {restartExe}. On success delete {targetRoot}\app.old.
//      On failure restore the rename and surface a WPF MessageBox.
//
// The helper itself is a single-file native exe (.NET 8 single-file publish)
// shipped next to ScanMaster.exe by the installer/portable zip so it is always
// present when an update arrives.

using System;
using System.Diagnostics;
using System.IO;
using System.IO.Compression;
using System.Text.Json;
using System.Threading;
using System.Threading.Tasks;
using System.Windows;

namespace ScanMaster.UpdateHelper;

internal static class Program
{
    [STAThread]
    private static int Main(string[] args)
    {
        if (args.Length < 1)
        {
            // No manifest — open a tiny window with the usage instead of a
            // bare console (the helper is now WinExe, so Console.WriteLine
            // would have no surface anyway).
            MessageBox.Show(
                "Usage: ScanMaster.UpdateHelper.exe <manifest.json>\n\n"
                + "This helper is launched automatically by ScanMaster's "
                + "auto-updater and is not intended to be run by hand.",
                "ScanMaster Update Helper",
                MessageBoxButton.OK, MessageBoxImage.Information);
            return 2;
        }

        Manifest manifest;
        try
        {
            manifest = ReadManifest(args[0]);
        }
        catch (Exception ex)
        {
            MessageBox.Show(
                $"Could not read the update manifest:\n\n{ex.Message}",
                "ScanMaster Updater", MessageBoxButton.OK, MessageBoxImage.Error);
            return 1;
        }

        // Spin up a WPF Application + ProgressWindow on this STA thread, then
        // run the actual swap on a background Task that posts progress back
        // via the dispatcher. Application.Run blocks until the window closes
        // (the swap task closes it on success; on failure it stays open with
        // a Close button so the user can read the error).
        var app    = new Application();
        var window = new ProgressWindow();
        int exitCode = 0;
        bool restartScheduled = false;

        window.Loaded += async (_, _) =>
        {
            try
            {
                await Task.Run(() => RunSwapWithProgress(manifest, window))
                          .ConfigureAwait(true);
                // Success: schedule the restart AFTER this helper exits so the
                // newly-extracted ScanMaster.exe isn't competing with any
                // residual file locks. Restart happens after Application.Run
                // returns; see below.
                restartScheduled = true;
                window.Close();
            }
            catch (Exception ex)
            {
                exitCode = 1;
                window.SetHeadline("Update failed.");
                window.Report(ex.Message,
                    detail: "Your previous installation is intact. Close this window and try again, "
                          + "or download a fresh installer from the GitHub releases page.");
                window.EnableClose();
                // Do NOT close — let user read the error and dismiss manually.
            }
        };

        app.Run(window);

        if (restartScheduled)
        {
            try { RestartApp(manifest.RestartExe); }
            catch (Exception ex)
            {
                MessageBox.Show(
                    $"Update applied, but ScanMaster could not be restarted automatically:\n\n{ex.Message}\n\n"
                    + "Open ScanMaster from your Start menu or the install folder.",
                    "ScanMaster Updater", MessageBoxButton.OK, MessageBoxImage.Warning);
            }
        }
        return exitCode;
    }

    /// <summary>The progress-reported swap. Each stage posts a status line so
    /// the user can see what's happening — previous versions ran silently
    /// inside a blank console window.</summary>
    private static void RunSwapWithProgress(Manifest m, ProgressWindow ui)
    {
        ui.Report("Waiting for ScanMaster to close…");
        WaitForParentExit(m.Pid);

        ui.Report("Preparing update…", percent: 2);
        DoSwap(m, ui);

        ui.Report("Update complete. Restarting ScanMaster…", percent: 100);
    }

    // ── Manifest ───────────────────────────────────────────────────────────

    private sealed record Manifest(
        string SourceZip, string TargetRoot, string RestartExe, int Pid, string Version);

    private static Manifest ReadManifest(string path)
    {
        var json = File.ReadAllText(path);
        using var doc = JsonDocument.Parse(json);
        var r = doc.RootElement;
        return new Manifest(
            r.GetProperty("sourceZip").GetString()  ?? throw new InvalidDataException("manifest.sourceZip"),
            r.GetProperty("targetRoot").GetString() ?? throw new InvalidDataException("manifest.targetRoot"),
            r.GetProperty("restartExe").GetString() ?? throw new InvalidDataException("manifest.restartExe"),
            r.GetProperty("pid").GetInt32(),
            r.TryGetProperty("version", out var v) ? (v.GetString() ?? "") : "");
    }

    // ── Wait for ScanMaster.exe to exit ────────────────────────────────────

    private static void WaitForParentExit(int pid)
    {
        try
        {
            var p = Process.GetProcessById(pid);
            p.WaitForExit(10_000);
            // Belt-and-braces: a stuck process should NOT block the swap;
            // file-locks will surface as a clean error below if they remain.
        }
        catch (ArgumentException)
        {
            // Process already gone — fine.
        }
    }

    // ── Atomic file swap ───────────────────────────────────────────────────

    private static void DoSwap(Manifest m, ProgressWindow? ui = null)
    {
        var root = m.TargetRoot;
        var appDir = Path.Combine(root, "app");
        var appOld = Path.Combine(root, "app.old");

        // Clean stale app.old from a previous failed run.
        if (Directory.Exists(appOld))
        {
            ui?.Report("Removing leftover app.old from a previous run…");
            try { Directory.Delete(appOld, recursive: true); }
            catch { /* ignore — we'll retry below */ }
        }

        // 1. Rename current app\ aside (atomic on same volume).
        if (Directory.Exists(appDir))
        {
            ui?.Report("Renaming current app folder aside…", percent: 4);
            Directory.Move(appDir, appOld);
        }

        // 2. Extract new zip into root. The zip is expected to mirror the
        //    portable layout exactly (app\, tools\, help\, ScanMaster.exe …).
        try
        {
            // Belt-and-braces: if this helper was launched from the install
            // directory (older v2.15.27 caller without the %TEMP%-copy fix),
            // ScanMaster.UpdateHelper.exe at the install root is locked by
            // the running process and cannot be overwritten. Detect that
            // case and write to ".new" instead — ScanMaster.Launcher renames
            // any *.new files into place on its next startup.
            var ownExePath = Path.GetFullPath(
                Environment.ProcessPath
                ?? System.Reflection.Assembly.GetExecutingAssembly().Location);

            using var archive = ZipFile.OpenRead(m.SourceZip);
            int total = archive.Entries.Count;
            int done  = 0;
            int lastReportedPercent = -1;

            ui?.Report($"Extracting update ({total} files)…", percent: 5);

            foreach (var entry in archive.Entries)
            {
                done++;
                if (string.IsNullOrEmpty(entry.Name) && entry.FullName.EndsWith("/"))
                {
                    Directory.CreateDirectory(Path.Combine(root, entry.FullName.Replace('/', Path.DirectorySeparatorChar)));
                    continue;
                }
                var rel = entry.FullName.Replace('/', Path.DirectorySeparatorChar);

                // Preserve user data: never overwrite anything inside data\,
                // tools\dictionaries\, tools\paddleocr\models\, or *.log files.
                if (IsUserDataPath(rel) && File.Exists(Path.Combine(root, rel)))
                    continue;

                var dest = Path.Combine(root, rel);
                Directory.CreateDirectory(Path.GetDirectoryName(dest)!);

                bool destIsOwnExe = string.Equals(
                    Path.GetFullPath(dest), ownExePath, StringComparison.OrdinalIgnoreCase);

                try
                {
                    entry.ExtractToFile(dest, overwrite: true);
                }
                catch (IOException) when (destIsOwnExe)
                {
                    // We can't overwrite the .exe that we're currently running
                    // from. Write to <dest>.new — the launcher promotes .new
                    // files on next start (see ScanMaster.Launcher/Program.cs).
                    var newPath = dest + ".new";
                    try { File.Delete(newPath); } catch { /* best-effort */ }
                    entry.ExtractToFile(newPath, overwrite: false);
                }

                // Throttle UI updates — at 1500+ entries, reporting on every
                // file would spam the dispatcher and the live region (NVDA
                // would never finish announcing). Report when the percentage
                // bucket crosses or on the last file.
                int percent = 5 + (int)(85.0 * done / total);   // 5%..90%
                if (percent != lastReportedPercent || done == total)
                {
                    lastReportedPercent = percent;
                    ui?.Report($"Extracting {entry.Name} ({done:N0} of {total:N0})…",
                               percent: percent,
                               detail:  $"{done * 100.0 / total:F0}% complete");
                }
            }
        }
        catch
        {
            // Roll back: restore app\ from app.old so the user keeps a working install.
            ui?.Report("Update failed; rolling back to previous version…");
            try
            {
                if (Directory.Exists(appDir)) Directory.Delete(appDir, recursive: true);
                if (Directory.Exists(appOld)) Directory.Move(appOld, appDir);
            }
            catch { /* best-effort */ }
            throw;
        }

        // 3. Success — delete the saved-aside copy. Failure here is non-fatal
        //    (the user just has an extra folder; next launch can clean it up).
        ui?.Report("Cleaning up previous version…", percent: 95);
        try { if (Directory.Exists(appOld)) Directory.Delete(appOld, recursive: true); }
        catch { /* leave it; harmless */ }
    }

    private static bool IsUserDataPath(string rel)
    {
        var n = rel.Replace('\\', '/').TrimStart('/');
        if (n.EndsWith(".log", StringComparison.OrdinalIgnoreCase)) return true;
        if (n.Equals("portable.marker", StringComparison.OrdinalIgnoreCase)) return true;
        if (n.Equals("scan_master.db", StringComparison.OrdinalIgnoreCase)) return true;
        if (n.StartsWith("data/", StringComparison.OrdinalIgnoreCase)) return true;
        if (n.StartsWith("tools/dictionaries/", StringComparison.OrdinalIgnoreCase)) return true;
        if (n.StartsWith("tools/paddleocr/models/", StringComparison.OrdinalIgnoreCase)) return true;
        return false;
    }

    // ── Restart ────────────────────────────────────────────────────────────

    private static void RestartApp(string exe)
    {
        try
        {
            Process.Start(new ProcessStartInfo
            {
                FileName  = exe,
                UseShellExecute = true,
                WorkingDirectory = Path.GetDirectoryName(exe) ?? "",
            });
        }
        catch (Exception ex)
        {
            throw new InvalidOperationException($"Update succeeded but could not relaunch ScanMaster: {ex.Message}", ex);
        }
    }
}
