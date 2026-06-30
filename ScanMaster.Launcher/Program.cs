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
}

internal static class NativeMethods
{
    [DllImport("user32.dll", EntryPoint = "MessageBoxW", CharSet = CharSet.Unicode)]
    internal static extern int MessageBox(int hWnd, string text, string caption, uint type);
}
