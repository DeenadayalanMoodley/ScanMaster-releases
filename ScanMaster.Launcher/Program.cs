// Thin native launcher: sits at the distribution root and starts app\ScanMaster.exe.
// Compiled with NativeAOT → true single-file native exe, no .NET runtime extraction.

using System;
using System.Diagnostics;
using System.IO;
using System.Runtime.InteropServices;

internal static class Program
{
    [STAThread]
    private static int Main(string[] args)
    {
        // Single-file publish: AppContext.BaseDirectory points at the temp
        // extract folder, not the real install directory. Environment.ProcessPath
        // returns the original .exe path (e.g. C:\Program Files\ScanMaster\ScanMaster.exe)
        // even when the host self-extracts to %TEMP%\.net\…, so we resolve
        // app\ScanMaster.exe relative to *that*.
        var procPath = Environment.ProcessPath
            ?? throw new InvalidOperationException("Environment.ProcessPath returned null.");
        var root   = Path.GetDirectoryName(procPath)!.TrimEnd(Path.DirectorySeparatorChar);

        // Promote any *.new files left by the update helper (from a previous
        // upgrade that couldn't overwrite a locked .exe — usually
        // ScanMaster.UpdateHelper.exe when an old in-place caller ran the
        // helper from the install dir). Try once per file; failures are
        // non-fatal (the original is intact, user is no worse off).
        PromoteNewFiles(root);

        var appExe = Path.Combine(root, "app", "ScanMaster.exe");

        if (!File.Exists(appExe))
        {
            NativeMethods.MessageBox(0,
                $"Cannot find application files:\n{appExe}\n\nRe-install ScanMaster.",
                "ScanMaster", 0x10 /* MB_ICONERROR */);
            return 1;
        }

        var psi = new ProcessStartInfo(appExe)
        {
            UseShellExecute  = false,
            WorkingDirectory = root,
        };

        // Forward any command-line arguments (e.g. file paths via shell association).
        foreach (var arg in args)
            psi.ArgumentList.Add(arg);

        using var proc = Process.Start(psi);
        if (proc is null) return 1;
        proc.WaitForExit();
        return proc.ExitCode;
    }

    /// <summary>Renames any *.new file in the install root over its
    /// non-".new" counterpart. The update helper writes .new files when it
    /// can't overwrite a locked .exe; this completes that swap the next
    /// time the launcher starts (after the helper process has exited).</summary>
    private static void PromoteNewFiles(string root)
    {
        try
        {
            foreach (var newPath in Directory.EnumerateFiles(root, "*.new",
                                        SearchOption.TopDirectoryOnly))
            {
                var realPath = newPath.Substring(0, newPath.Length - 4);
                try
                {
                    if (File.Exists(realPath)) File.Delete(realPath);
                    File.Move(newPath, realPath);
                }
                catch
                {
                    // Best-effort: if the real file is still locked (unlikely
                    // — the helper has exited by now), leave .new in place
                    // for the next startup attempt.
                }
            }
        }
        catch
        {
            // Directory enumeration shouldn't fail, but if it does the user
            // can still start the app — they just won't see the upgrade.
        }
    }
}

internal static class NativeMethods
{
    [DllImport("user32.dll", EntryPoint = "MessageBoxW", CharSet = CharSet.Unicode)]
    internal static extern int MessageBox(int hWnd, string text, string caption, uint type);
}
