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
    // Diagnostic log lives in %TEMP% so users can retrieve it after a failed
    // update — the user-visible progress window truncates long errors and
    // dismissing the dialog loses them entirely. Every stage of the swap
    // appends here so we can reconstruct where it hung.
    private static readonly string LogPath = Path.Combine(
        Path.GetTempPath(), $"scanmaster-update-{DateTime.Now:yyyyMMdd-HHmmss}.log");

    private static void Log(string line)
    {
        try
        {
            File.AppendAllText(LogPath,
                $"{DateTime.Now:HH:mm:ss.fff}  {line}{Environment.NewLine}");
        }
        catch { /* logging is best-effort; never fail the update over a log write */ }
    }

    [STAThread]
    private static int Main(string[] args)
    {
        Log($"UpdateHelper starting.  args=[{string.Join(", ", args)}]");
        Log($"ProcessPath={Environment.ProcessPath ?? "(null)"}");
        Log($"CWD={Environment.CurrentDirectory}");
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
            Log($"Manifest read OK. version={manifest.Version} pid={manifest.Pid} " +
                $"sourceZip={manifest.SourceZip} targetRoot={manifest.TargetRoot}");
        }
        catch (Exception ex)
        {
            Log($"ReadManifest FAILED: {ex}");
            MessageBox.Show(
                $"Could not read the update manifest:\n\n{ex.Message}\n\nLog: {LogPath}",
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
                Log($"Update FAILED: {ex}");
                // Defensive UI: an exception with an empty Message used to
                // leave the progress window looking blank ("close button, no
                // message"). Always compose SOMETHING readable, and always
                // point the user at the log file so we can diagnose later.
                var message = string.IsNullOrWhiteSpace(ex.Message)
                    ? $"{ex.GetType().Name} (no message provided)"
                    : ex.Message;
                if (ex.InnerException is { } inner && !string.IsNullOrWhiteSpace(inner.Message))
                    message += $"\n\nCause: {inner.Message}";
                try { window.SetHeadline("Update failed."); } catch { }
                try
                {
                    window.Report(message,
                        detail: "Your previous installation is intact. Close this window and try again, "
                              + "or download a fresh installer from the GitHub releases page.\n"
                              + $"Diagnostic log: {LogPath}");
                }
                catch { }
                try { window.EnableClose(); } catch { }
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
        Log("Waiting for parent to exit.");
        WaitForParentExit(m.Pid);
        Log("Parent exited (or wait elapsed).");

        ui.Report("Preparing update…", percent: 2);
        DoSwap(m, ui);
        Log("DoSwap returned.");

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
        Log($"DoSwap start. root={root}");

        // Pre-flight free-space check: the swap needs headroom for both the
        // extracted new dist AND the app.old copy kept aside for rollback.
        // v2.15.35 users hit a silent hang when the drive filled mid-extract;
        // catching it here surfaces a clear message BEFORE we touch anything.
        ui?.Report("Checking free disk space…", percent: 1);
        EnsureFreeSpace(m.SourceZip, root);

        // Clean stale app.old from a previous failed run.
        if (Directory.Exists(appOld))
        {
            ui?.Report("Removing leftover app.old from a previous run…");
            Log("Deleting stale app.old.");
            try { Directory.Delete(appOld, recursive: true); }
            catch (Exception ex) { Log($"Delete app.old failed (non-fatal): {ex.Message}"); }
        }

        // 1. Rename current app\ aside (atomic on same volume).
        if (Directory.Exists(appDir))
        {
            ui?.Report("Renaming current app folder aside…", percent: 4);
            Log($"Renaming {appDir} → {appOld}");
            // ScanMaster.exe's own shutdown (Window_Closing) can still be
            // releasing file handles for a moment after WaitForParentExit
            // returns (process-exited != every handle closed instantly on
            // Windows, especially with an AV scanner in the mix) — retry a
            // few times with a short backoff before surfacing a hard error,
            // rather than failing on the very first transient lock.
            const int maxAttempts = 6; // ~1+2+3+4+5 = 15s of extra headroom
            for (int attempt = 1; ; attempt++)
            {
                try { Directory.Move(appDir, appOld); break; }
                catch (Exception ex) when (attempt < maxAttempts)
                {
                    Log($"Directory.Move attempt {attempt} failed, retrying: {ex.Message}");
                    Thread.Sleep(attempt * 1000);
                }
                catch (Exception ex)
                {
                    // Most common cause: install lives under Program Files and
                    // the helper is not elevated. Surface a targeted message
                    // instead of a raw "Access is denied" (which looks like a bug).
                    Log($"Directory.Move FAILED after {attempt} attempts: {ex}");
                    throw new InvalidOperationException(
                        $"Could not rename the current app folder aside.\n\n" +
                        $"This usually means ScanMaster is installed to a protected " +
                        $"location (e.g. Program Files) and the updater is not running " +
                        $"as administrator, OR another program is holding a file open " +
                        $"in the app folder.\n\nOriginal error: {ex.Message}", ex);
                }
            }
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
        catch (Exception ex)
        {
            // Roll back: restore app\ from app.old so the user keeps a working install.
            Log($"Extract FAILED: {ex}");
            ui?.Report("Update failed; rolling back to previous version…");
            try
            {
                if (Directory.Exists(appDir)) Directory.Delete(appDir, recursive: true);
                if (Directory.Exists(appOld)) Directory.Move(appOld, appDir);
                Log("Rollback complete.");
            }
            catch (Exception rex) { Log($"Rollback failed (non-fatal): {rex.Message}"); }
            throw;
        }

        // 3. Success — delete the saved-aside copy. Failure here is non-fatal
        //    (the user just has an extra folder; next launch can clean it up).
        ui?.Report("Cleaning up previous version…", percent: 95);
        try { if (Directory.Exists(appOld)) Directory.Delete(appOld, recursive: true); }
        catch { /* leave it; harmless */ }
    }

    /// <summary>Refuses to start the swap when the target drive lacks room
    /// for the extracted update PLUS a safety buffer for the app.old
    /// rollback copy. Sums the uncompressed sizes of every entry in the
    /// update zip and compares against `DriveInfo.AvailableFreeSpace`.
    /// Throws a targeted InvalidOperationException that Main's catch block
    /// surfaces to the progress window — the previous silent stall left
    /// users staring at a frozen 16% bar with no diagnosis.</summary>
    private static void EnsureFreeSpace(string sourceZip, string targetRoot)
    {
        long uncompressed;
        try
        {
            using var archive = ZipFile.OpenRead(sourceZip);
            uncompressed = 0;
            foreach (var e in archive.Entries) uncompressed += e.Length;
        }
        catch (Exception ex)
        {
            // Couldn't read the zip — let the extraction path throw a better
            // error when it tries. Not fatal here.
            Log($"Free-space check: couldn't read zip ({ex.Message}); skipping.");
            return;
        }

        // Need room for the fresh extraction (uncompressed size) plus 10%
        // margin for temp/index files that WPF layout / SQLite VACUUM etc.
        // may create on first run. app.old is already on-disk (rename, not
        // copy) so no extra allocation for the rollback aside itself.
        long required = (long)(uncompressed * 1.10);

        long available;
        try
        {
            var driveRoot = Path.GetPathRoot(Path.GetFullPath(targetRoot))
                ?? throw new InvalidOperationException("Cannot resolve target drive.");
            available = new DriveInfo(driveRoot).AvailableFreeSpace;
        }
        catch (Exception ex)
        {
            Log($"Free-space check: couldn't query drive ({ex.Message}); skipping.");
            return;
        }

        Log($"Free-space check: required={FormatGb(required)} available={FormatGb(available)}");
        if (available < required)
        {
            throw new InvalidOperationException(
                $"Not enough free disk space to install the update.\n\n" +
                $"The update needs about {FormatGb(required)} of free space on " +
                $"the drive containing your ScanMaster install, but only " +
                $"{FormatGb(available)} is available.\n\n" +
                $"Free up some space (empty the Recycle Bin, delete unused " +
                $"files, uninstall large applications) and try the update again. " +
                $"Your existing installation is untouched.");
        }
    }

    private static string FormatGb(long bytes)
        => $"{bytes / 1024.0 / 1024.0 / 1024.0:F2} GB";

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
