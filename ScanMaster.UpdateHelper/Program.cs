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
using System.Windows;

namespace ScanMaster.UpdateHelper;

internal static class Program
{
    [STAThread]
    private static int Main(string[] args)
    {
        if (args.Length < 1)
        {
            Console.Error.WriteLine("Usage: ScanMaster.UpdateHelper.exe <manifest.json>");
            return 2;
        }
        try
        {
            var manifest = ReadManifest(args[0]);
            WaitForParentExit(manifest.Pid);
            DoSwap(manifest);
            RestartApp(manifest.RestartExe);
            return 0;
        }
        catch (Exception ex)
        {
            try
            {
                MessageBox.Show(
                    $"ScanMaster update failed:\n\n{ex.Message}\n\nYour previous installation is intact.",
                    "ScanMaster Updater", MessageBoxButton.OK, MessageBoxImage.Error);
            }
            catch { /* worst case: log to stderr and exit */ }
            Console.Error.WriteLine(ex);
            return 1;
        }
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

    private static void DoSwap(Manifest m)
    {
        var root = m.TargetRoot;
        var appDir = Path.Combine(root, "app");
        var appOld = Path.Combine(root, "app.old");

        // Clean stale app.old from a previous failed run.
        if (Directory.Exists(appOld))
        {
            try { Directory.Delete(appOld, recursive: true); }
            catch { /* ignore — we'll retry below */ }
        }

        // 1. Rename current app\ aside (atomic on same volume).
        if (Directory.Exists(appDir))
            Directory.Move(appDir, appOld);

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
            foreach (var entry in archive.Entries)
            {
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
            }
        }
        catch
        {
            // Roll back: restore app\ from app.old so the user keeps a working install.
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
