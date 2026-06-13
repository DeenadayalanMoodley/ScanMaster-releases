// ODT exporter via Pandoc subprocess.
// Converts SMDX XML → Pandoc HTML → ODT.
// Requires Pandoc to be installed or bundled in tools/pandoc.exe.

using System;
using System.Diagnostics;
using System.IO;
using ScanMaster.Core.Dom;
using ScanMaster.Core.Format;

namespace ScanMaster.Core.Export;

public class OdtExporter : IExporter
{
    public void Export(Document doc, string path, ExportOptions? options = null)
    {
        var pandoc = FindPandoc();
        if (!IsPandocAvailable(pandoc))
            throw new InvalidOperationException(
                "Pandoc is required for ODT export. " +
                "Download from https://pandoc.org or place pandoc.exe in tools/.");

        // Write the document to a temp SMDX file, then convert via Pandoc
        var tmpSmdx = Path.GetTempFileName() + ".smdx";
        try
        {
            SmdxWriter.WriteFile(doc, tmpSmdx);

            // Write an intermediate HTML file (Pandoc reads HTML better than custom XML)
            var tmpHtml = Path.GetTempFileName() + ".html";
            try
            {
                new HtmlExporter().Export(doc, tmpHtml);
                RunPandoc(pandoc, tmpHtml, path, "odt");
            }
            finally
            {
                if (File.Exists(tmpHtml)) File.Delete(tmpHtml);
            }
        }
        finally
        {
            if (File.Exists(tmpSmdx)) File.Delete(tmpSmdx);
        }
    }

    private static void RunPandoc(string pandoc, string input, string output, string format)
    {
        var psi = new ProcessStartInfo(pandoc)
        {
            UseShellExecute       = false,
            RedirectStandardError = true,
            CreateNoWindow        = true,
        };
        // ArgumentList quotes each argument independently — robust against odd
        // characters in the temp file paths.
        psi.ArgumentList.Add(input);
        psi.ArgumentList.Add("-f");
        psi.ArgumentList.Add("html");
        psi.ArgumentList.Add("-t");
        psi.ArgumentList.Add(format);
        psi.ArgumentList.Add("-o");
        psi.ArgumentList.Add(output);

        using var proc = Process.Start(psi)
            ?? throw new InvalidOperationException("Failed to start Pandoc");

        var stderr = proc.StandardError.ReadToEnd();
        proc.WaitForExit(60_000);

        if (proc.ExitCode != 0)
            throw new InvalidOperationException($"Pandoc error ({proc.ExitCode}): {stderr}");
    }

    private static bool IsPandocAvailable(string pandoc)
    {
        try
        {
            using var p = Process.Start(new ProcessStartInfo(pandoc, "--version")
            {
                UseShellExecute        = false,
                RedirectStandardOutput = true,
                CreateNoWindow         = true,
            });
            p?.WaitForExit(5_000);
            return p?.ExitCode == 0;
        }
        catch { return false; }
    }

    private static string FindPandoc()
    {
        var bundled = AppPaths.FindTool("pandoc");
        return File.Exists(bundled) ? bundled : "pandoc";
    }
}
