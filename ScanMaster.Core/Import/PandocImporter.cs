// Pandoc-backed importer for ODT, DOC, and CHM.
// Runs Pandoc as a subprocess: pandoc <input> -t html -o <temp.html>
// then delegates to HtmlImporter.

using System;
using System.Diagnostics;
using System.IO;
using ScanMaster.Core.Dom;

namespace ScanMaster.Core.Import;

public class PandocImporter : IImporter
{
    private readonly string _format;

    public PandocImporter(string format) => _format = format;

    public Document Import(string path, ImportOptions? options = null, Action<int, int>? progress = null)
    {
        if (!IsPandocAvailable())
            throw new InvalidOperationException(
                "Pandoc is not installed or not on PATH. " +
                "Download from https://pandoc.org/installing.html " +
                "or place pandoc.exe in the tools/ directory.");

        var tmpHtml = Path.GetTempFileName() + ".html";
        try
        {
            RunPandoc(path, tmpHtml);
            var html  = File.ReadAllText(tmpHtml, System.Text.Encoding.UTF8);
            var title = Path.GetFileNameWithoutExtension(path);
            return HtmlImporter.ImportHtml(html, title);
        }
        finally
        {
            if (File.Exists(tmpHtml)) File.Delete(tmpHtml);
        }
    }

    // -----------------------------------------------------------------
    // Pandoc subprocess
    // -----------------------------------------------------------------

    private static void RunPandoc(string inputPath, string outputPath)
    {
        var pandoc = FindPandoc();
        var psi    = new ProcessStartInfo(pandoc)
        {
            UseShellExecute        = false,
            RedirectStandardError  = true,
            CreateNoWindow         = true,
        };
        // ArgumentList quotes each argument independently, so paths containing
        // spaces, quotes, or other shell-significant characters are passed safely.
        psi.ArgumentList.Add(inputPath);
        psi.ArgumentList.Add("-t");
        psi.ArgumentList.Add("html5");
        psi.ArgumentList.Add("--no-highlight");
        psi.ArgumentList.Add("-o");
        psi.ArgumentList.Add(outputPath);

        using var proc = Process.Start(psi)
            ?? throw new InvalidOperationException("Failed to start Pandoc");

        // ReadToEnd() MUST be started asynchronously before WaitForExit().
        // Reading synchronously first would block forever if the process hangs,
        // because the stream only closes when the process exits.
        var stderrTask = proc.StandardError.ReadToEndAsync();
        bool exited    = proc.WaitForExit(60_000); // 60 s timeout

        if (!exited)
        {
            try { proc.Kill(entireProcessTree: true); } catch { /* best-effort */ }
            throw new TimeoutException("Pandoc did not complete within 60 seconds.");
        }

        var stderr = stderrTask.GetAwaiter().GetResult();

        if (proc.ExitCode != 0)
            throw new InvalidOperationException(
                $"Pandoc exited with code {proc.ExitCode}: {stderr}");

        if (!File.Exists(outputPath))
            throw new InvalidOperationException("Pandoc did not produce output file.");
    }

    private static bool IsPandocAvailable()
    {
        try
        {
            using var p = Process.Start(new ProcessStartInfo(FindPandoc(), "--version")
            {
                UseShellExecute       = false,
                RedirectStandardOutput = true,
                CreateNoWindow        = true,
            });
            p?.WaitForExit(5_000);
            return p?.ExitCode == 0;
        }
        catch { return false; }
    }

    private static string FindPandoc() => AppPaths.FindTool("pandoc");
}
