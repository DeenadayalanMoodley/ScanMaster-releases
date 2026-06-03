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
        // Non-single-file publish: AppContext.BaseDirectory is the real exe directory.
        var root   = AppContext.BaseDirectory.TrimEnd(Path.DirectorySeparatorChar);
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
