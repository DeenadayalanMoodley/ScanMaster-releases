using System;
using System.IO;
using ScanMaster.Core;
using ScanMaster.Core.Logging;

namespace ScanMaster.App;

/// <summary>Installs a small NVDA appModule (a Python plugin NVDA loads
/// per-process) into the user's NVDA profile, so NVDA uses its UIA-based
/// text reader for ScanMaster's editor instead of NVDA's built-in
/// RICHEDIT50W window-class handling.
///
/// IMPORTANT, found via a real failed install attempt (not assumed):
/// %APPDATA%\nvda\appModules\ -- this class's first version's install
/// target -- is a DEAD location in current NVDA versions. NVDA's own
/// source (config/__init__.py's initConfigPath, referencing changes #9238/
/// #10014) explicitly says "code from these directories is no longer
/// loaded" and actively tries to DELETE that folder as legacy cruft on
/// every startup. The real, current location is NVDA's "Developer
/// Scratchpad Directory" (%APPDATA%\nvda\scratchpad\appModules\), which
/// NVDA only loads from when the user has enabled
/// Preferences > Settings > Advanced > "Enable loading custom code from
/// Developer Scratchpad Directory" (config key development.enableScratchpadDir,
/// off by default). This scratchpad mechanism is explicitly documented by
/// NVDA itself as being for add-on development/testing, NOT end-user
/// distribution -- confirmed via NVDA's own getScratchpadDir() docstring
/// ("while being developed"). A real shipped fix should package this as a
/// proper NVDA add-on (.nvda-addon with a manifest.ini), installed through
/// NVDA's own add-on installation flow, which is the officially supported
/// end-user mechanism -- that packaging work is a deliberate follow-up, not
/// done here; this class currently targets the scratchpad path so the
/// underlying appModule fix (isGoodUIAWindow/chooseNVDAObjectOverlayClasses)
/// can actually be verified with real NVDA testing first.
///
/// Real, source-verified root cause (Phase 8 NVDA sweep): NVDA has a
/// hardcoded rule (source/NVDAObjects/window/__init__.py) that ANY window
/// with class name "RICHEDIT50W" -- which ScanMaster's native RichEdit
/// editor genuinely is -- gets wrapped in NVDA's own built-in RichEdit50
/// object class, regardless of whether that window also answers
/// WM_GETOBJECT with a real, richer custom UIA provider (ScanMaster's own
/// ScanMasterUiaRootProvider/ScanMasterTextRangeProvider). RichEdit50's own
/// TextInfo reads formatting straight from the classic Text Object Model
/// (TOM) via ITextDocument, and that code path (confirmed by reading NVDA's
/// own source this session) has no concept of heading level or named
/// paragraph style at all -- it only supports alignment, font name/size,
/// bold/italic/underline/strikethrough, super/subscript, links, color, and
/// language. This means NVDA never even asks ScanMaster's custom UIA
/// provider about heading/style during normal reading, no matter how
/// completely that provider answers -- confirmed as the real reason
/// heading/style announcement kept failing across multiple UIA-side fix
/// attempts.
///
/// The appModule (Resources/NvdaAppModule/scanmaster.py) removes RichEdit50
/// from NVDA's object class list for ScanMaster's editor window
/// specifically, ONLY when NVDA's own UIA object class is also present for
/// that same window (i.e., only when ScanMaster's custom UIA provider
/// genuinely registered itself) -- a plain RichEdit50-classed window with
/// no real UIA backing is left completely alone.</summary>
internal static class NvdaAppModuleInstaller
{
    private const string AppModuleFileName = "scanmaster.py";

    /// <summary>Best-effort, non-blocking, never throws out to the caller --
    /// same defensive contract as the background update checker this is
    /// modeled after. Does nothing if NVDA's profile directory can't be
    /// found (NVDA never installed/run on this machine) or if the bundled
    /// source file is missing (a broken/incomplete install).</summary>
    public static void TryInstall()
    {
        try
        {
            string sourcePath = Path.Combine(AppPaths.HomeDirectory, "Resources", "NvdaAppModule", AppModuleFileName);
            if (!File.Exists(sourcePath))
            {
                AppLogger.Debug("NvdaAppModule", "Bundled appModule source not found at {0} -- skipping install.", sourcePath);
                return;
            }

            string? nvdaProfileDir = FindNvdaProfileDirectory();
            if (nvdaProfileDir is null)
            {
                AppLogger.Debug("NvdaAppModule", "NVDA profile directory not found -- NVDA likely never installed/run on this machine, skipping.");
                return;
            }

            // Clean up the dead-location file a previous ScanMaster version
            // may have written (see this class's header comment) -- it does
            // nothing there and blocks NVDA's own startup cleanup of that
            // folder ("Failed to remove old plugins dir... Directory not
            // empty", confirmed in a real nvda.log this session).
            try
            {
                string stalePath = Path.Combine(nvdaProfileDir, "appModules", AppModuleFileName);
                if (File.Exists(stalePath)) File.Delete(stalePath);
            }
            catch (Exception ex)
            {
                AppLogger.Debug("NvdaAppModule", "Could not remove stale dead-location file: {0}", ex.Message);
            }

            // "scratchpad" is real and required -- see this class's header
            // comment. NOT %APPDATA%\nvda\appModules directly (a dead
            // location NVDA no longer loads code from).
            string appModulesDir = Path.Combine(nvdaProfileDir, "scratchpad", "appModules");
            Directory.CreateDirectory(appModulesDir);
            string targetPath = Path.Combine(appModulesDir, AppModuleFileName);

            string sourceContent = File.ReadAllText(sourcePath);
            if (File.Exists(targetPath) && File.ReadAllText(targetPath) == sourceContent)
            {
                AppLogger.Debug("NvdaAppModule", "Already up to date at {0}.", targetPath);
                return;
            }

            File.WriteAllText(targetPath, sourceContent);
            AppLogger.Info("NvdaAppModule", "Installed/updated NVDA appModule at {0} -- restart NVDA for it to take effect.", targetPath);
        }
        catch (Exception ex)
        {
            // Never let a failure here affect ScanMaster's own startup --
            // this is a pure best-effort accessibility enhancement for NVDA
            // users specifically, not a required part of the app working.
            AppLogger.Warn("NvdaAppModule", "Failed to install NVDA appModule: {0}", ex.Message);
        }
    }

    /// <summary>NVDA's profile directory is normally %APPDATA%\nvda (the
    /// same default profile path NVDA itself uses when the user hasn't
    /// configured a custom/portable profile location) -- verified against
    /// NVDA's own config.ConfigManager default this session. Only returns
    /// it if the directory already exists, which is a reasonable proxy for
    /// "NVDA has actually run on this machine" without needing to detect
    /// the NVDA process/installation directly.</summary>
    private static string? FindNvdaProfileDirectory()
    {
        string candidate = Path.Combine(
            Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData), "nvda");
        return Directory.Exists(candidate) ? candidate : null;
    }
}
