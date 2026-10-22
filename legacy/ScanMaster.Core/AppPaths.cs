// Central path resolver for ScanMaster.
//
// Two install shapes are supported:
//
//   Portable:     {HomeDirectory}\app\, {HomeDirectory}\tools\, etc.
//                 {HomeDirectory}\portable.marker  (sentinel dropped by the installer)
//                 User data (prefs DB, logs, caches) lives at HomeDirectory too
//                 — the folder is fully user-writable, so we keep everything together.
//
//   Installed:    Same on-disk layout under {HomeDirectory} (typically Program Files),
//                 BUT without portable.marker. {HomeDirectory} is UAC-protected for
//                 standard users, so any writable artifact (prefs DB, downloaded
//                 tessdata, debug logs, update cache) lives under {UserDataDirectory}
//                 = %LocalAppData%\ScanMaster\.
//
// Read-only assets (tools\, help\, bundled CHANGELOG.md) always live under
// HomeDirectory regardless of mode.

using System;
using System.IO;

namespace ScanMaster.Core;

public static class AppPaths
{
    public const string PortableMarkerName = "portable.marker";

    /// <summary>The install root: contains app\, tools\, help\.</summary>
    public static string HomeDirectory { get; } = FindHome();

    /// <summary>True when running from a portable install (portable.marker present).</summary>
    public static bool IsPortable { get; } = File.Exists(
        Path.Combine(HomeDirectory, PortableMarkerName));

    /// <summary>Where user-writable files (prefs DB, logs, caches) live.
    /// Portable → HomeDirectory. Installed → %LocalAppData%\ScanMaster\.</summary>
    public static string UserDataDirectory { get; } = ResolveUserData();

    private static string FindHome()
    {
        var appBase = AppContext.BaseDirectory.TrimEnd(Path.DirectorySeparatorChar);

        // Check if this is the app\ subfolder: parent must have tools\ or help\.
        var parent = Path.GetFullPath(Path.Combine(appBase, ".."));
        if (Directory.Exists(Path.Combine(parent, "tools")) ||
            Directory.Exists(Path.Combine(parent, "help")) ||
            File.Exists(Path.Combine(parent, "ScanMaster.bat")) ||
            File.Exists(Path.Combine(parent, PortableMarkerName)))
            return parent;

        // Fall back: running in-place (debug / standalone)
        return appBase;
    }

    private static string ResolveUserData()
    {
        if (IsPortable) return HomeDirectory;

        var dir = Path.Combine(
            Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData),
            "ScanMaster");
        try { Directory.CreateDirectory(dir); }
        catch { /* falls back to HomeDirectory below if CreateDirectory throws */ }

        // If the LocalAppData folder genuinely can't be created (very unusual),
        // fall back to HomeDirectory so the app at least starts.
        return Directory.Exists(dir) ? dir : HomeDirectory;
    }

    /// <summary>Preferences database path.</summary>
    /// <remarks>
    /// Lives under <see cref="UserDataDirectory"/> so an installed-mode user can write
    /// to it without UAC elevation. A one-time migration runs on first access via
    /// <see cref="MigrateLegacyPreferencesDb"/> to move any pre-v2.15 portable DB.
    /// </remarks>
    public static string PreferencesDbPath
        => Path.Combine(UserDataDirectory, "scan_master.db");

    /// <summary>Cache directory for downloaded artifacts (release notes, update zips, etc.).</summary>
    public static string CacheDirectory
    {
        get
        {
            var dir = Path.Combine(UserDataDirectory, "cache");
            try { Directory.CreateDirectory(dir); } catch { }
            return dir;
        }
    }

    /// <summary>Log file path (rotated by AppLogger).</summary>
    public static string LogFilePath
        => Path.Combine(UserDataDirectory, "scanmaster.log");

    /// <summary>Help pages directory (bundled, read-only).</summary>
    public static string HelpDirectory
        => Path.Combine(HomeDirectory, "help");

    /// <summary>One-time migration of a pre-v2.15 prefs DB sitting in HomeDirectory.
    /// Safe to call multiple times; only runs if the target is missing and the source
    /// exists and is non-empty. Called from PreferencesDb.DefaultPath access.</summary>
    public static void MigrateLegacyPreferencesDb()
    {
        try
        {
            var legacy = Path.Combine(HomeDirectory, "scan_master.db");
            var target = PreferencesDbPath;
            if (string.Equals(legacy, target, StringComparison.OrdinalIgnoreCase)) return;
            if (!File.Exists(legacy)) return;
            if (File.Exists(target)) return;

            Directory.CreateDirectory(Path.GetDirectoryName(target)!);
            File.Copy(legacy, target);

            // Best-effort: copy WAL/SHM sidecars if present so an in-progress transaction
            // from a previous session isn't dropped.
            foreach (var suffix in new[] { "-wal", "-shm" })
            {
                var src = legacy + suffix;
                if (File.Exists(src)) File.Copy(src, target + suffix, overwrite: true);
            }
        }
        catch
        {
            // Migration is best-effort; PreferencesDb will create a fresh DB if this fails.
        }
    }

    /// <summary>Locate an optional external tool (pandoc, tesseract, …).
    /// Search order:
    ///   1. tools\&lt;name&gt;\&lt;name&gt;.exe       (dedicated subfolder — preferred)
    ///   2. tools\&lt;name&gt;.exe              (flat layout)
    ///   3. &lt;name&gt;  (system PATH — callers must handle FileNotFoundException)</summary>
    public static string FindTool(string name)
    {
        var toolsDir = Path.Combine(HomeDirectory, "tools");

        var subFolder = Path.Combine(toolsDir, name, $"{name}.exe");
        if (File.Exists(subFolder)) return subFolder;

        var flat = Path.Combine(toolsDir, $"{name}.exe");
        if (File.Exists(flat)) return flat;

        return name;
    }

    /// <summary>Tesseract tessdata directory. Bundled traineddata files ship under
    /// HomeDirectory; user-downloaded packs go to UserDataDirectory in installed mode
    /// (see <see cref="WritableTessDataDirectory"/>). Callers should fall back to the
    /// writable copy if a language is missing under the bundled one.</summary>
    public static string TessDataDirectory
        => Path.Combine(HomeDirectory, "tools", "tesseract", "tessdata");

    /// <summary>User-writable tessdata folder for languages downloaded post-install
    /// (e.g. via the in-app Language Pack Manager). Same as TessDataDirectory in
    /// portable mode. In installed mode, bundled traineddata files from
    /// <see cref="TessDataDirectory"/> are mirrored here on first access so the
    /// Tesseract engine can be initialised against a single unified directory.</summary>
    public static string WritableTessDataDirectory
    {
        get
        {
            if (IsPortable) return TessDataDirectory;
            var dir = Path.Combine(UserDataDirectory, "tessdata");
            try
            {
                Directory.CreateDirectory(dir);
                MirrorBundledTessdataOnce(dir);
            }
            catch { /* best-effort */ }
            return dir;
        }
    }

    private static volatile bool _tessdataMirrored;
    private static void MirrorBundledTessdataOnce(string writable)
    {
        if (_tessdataMirrored) return;
        _tessdataMirrored = true;

        if (!Directory.Exists(TessDataDirectory)) return;
        if (string.Equals(writable, TessDataDirectory, StringComparison.OrdinalIgnoreCase)) return;

        // Mirror configs/ + tessconfigs/ once (subdirs Tesseract reads at init).
        foreach (var sub in new[] { "configs", "tessconfigs" })
        {
            var src = Path.Combine(TessDataDirectory, sub);
            var dst = Path.Combine(writable, sub);
            if (Directory.Exists(src) && !Directory.Exists(dst))
            {
                try
                {
                    Directory.CreateDirectory(dst);
                    foreach (var f in Directory.GetFiles(src))
                        File.Copy(f, Path.Combine(dst, Path.GetFileName(f)), overwrite: false);
                }
                catch { }
            }
        }

        // Hardlink (or copy) each bundled *.traineddata into the writable dir if missing.
        foreach (var src in Directory.GetFiles(TessDataDirectory, "*.traineddata"))
        {
            var name = Path.GetFileName(src);
            var dst = Path.Combine(writable, name);
            if (File.Exists(dst)) continue;
            try
            {
                if (!TryCreateHardLink(dst, src))
                    File.Copy(src, dst, overwrite: false);
            }
            catch { /* skip — engine init will surface a real error if needed */ }
        }
    }

    [System.Runtime.InteropServices.DllImport("Kernel32.dll",
        CharSet = System.Runtime.InteropServices.CharSet.Unicode, SetLastError = true)]
    private static extern bool CreateHardLinkW(string lpFileName, string lpExistingFileName, IntPtr reserved);

    private static bool TryCreateHardLink(string dst, string src)
    {
        try { return CreateHardLinkW(dst, src, IntPtr.Zero); }
        catch { return false; }
    }

    public static string DictionaryDirectory(string lang)
        => Path.Combine(HomeDirectory, "tools", "dictionaries", lang);

    public static string PaddleOcrDirectory
        => Path.Combine(HomeDirectory, "tools", "paddleocr");

    public static string PaddleModelCacheDirectory
        => Path.Combine(PaddleOcrDirectory, "models");
}
