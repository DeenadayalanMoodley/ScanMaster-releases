// Manages a bundled, offline LanguageTool HTTP server (the engine LibreOffice uses).
// Launches tools\jre\bin\java.exe on tools\languagetool\languagetool-server.jar, waits
// for readiness, reuses the running instance, and kills it on shutdown. Degrades
// gracefully (EnsureStartedAsync returns false) when the bundle or Java is missing.

using System;
using System.Diagnostics;
using System.IO;
using System.Net.Http;
using System.Threading;
using System.Threading.Tasks;
using ScanMaster.Core.Logging;

namespace ScanMaster.Core.Grammar;

public sealed class LanguageToolServer : IDisposable
{
    private static readonly HttpClient _probe = new() { Timeout = TimeSpan.FromSeconds(3) };
    private Process? _proc;
    private int _port;

    public static string JavaExe   => Path.Combine(AppPaths.HomeDirectory, "tools", "jre", "bin", "java.exe");
    public static string ServerJar => Path.Combine(AppPaths.HomeDirectory, "tools", "languagetool", "languagetool-server.jar");

    /// <summary>True when the bundled JRE and LanguageTool server jar are present.</summary>
    public bool IsInstalled => File.Exists(JavaExe) && File.Exists(ServerJar);

    public string Url => $"http://127.0.0.1:{_port}/v2/check";

    /// <summary>Starts the local server (or reuses a healthy one) and returns true once
    /// it answers requests. Returns false if the bundle is missing or it won't start.</summary>
    public async Task<bool> EnsureStartedAsync(int port, CancellationToken ct = default)
    {
        if (!IsInstalled) return false;

        if (_proc is { HasExited: false } && _port == port && await IsReadyAsync(port, ct))
            return true;

        Shutdown();
        _port = port;

        var psi = new ProcessStartInfo
        {
            FileName               = JavaExe,
            UseShellExecute        = false,
            CreateNoWindow         = true,
            RedirectStandardOutput = true,
            RedirectStandardError  = true,
            WorkingDirectory       = Path.GetDirectoryName(ServerJar)!,
        };
        psi.ArgumentList.Add("-cp");
        psi.ArgumentList.Add(ServerJar);
        psi.ArgumentList.Add("org.languagetool.server.HTTPServer");
        psi.ArgumentList.Add("--port");
        psi.ArgumentList.Add(port.ToString());
        psi.ArgumentList.Add("--allow-origin");
        psi.ArgumentList.Add("*");

        try
        {
            _proc = Process.Start(psi);
            if (_proc is null) return false;
            _proc.OutputDataReceived += (_, e) => { if (e.Data is not null) AppLogger.Debug("Grammar", e.Data); };
            _proc.ErrorDataReceived  += (_, e) => { if (e.Data is not null) AppLogger.Debug("Grammar", e.Data); };
            _proc.BeginOutputReadLine();
            _proc.BeginErrorReadLine();
        }
        catch (Exception ex)
        {
            AppLogger.Warn("Grammar", "LanguageTool start failed: {0}", ex.Message);
            return false;
        }

        var deadline = DateTime.UtcNow.AddSeconds(40);
        while (DateTime.UtcNow < deadline)
        {
            if (ct.IsCancellationRequested || _proc.HasExited) return false;
            if (await IsReadyAsync(port, ct)) return true;
            try { await Task.Delay(500, ct); } catch (OperationCanceledException) { return false; }
        }
        return false;
    }

    private static async Task<bool> IsReadyAsync(int port, CancellationToken ct)
    {
        try
        {
            using var r = await _probe.GetAsync($"http://127.0.0.1:{port}/v2/languages", ct);
            return r.IsSuccessStatusCode;
        }
        catch { return false; }
    }

    public void Shutdown()
    {
        try { if (_proc is { HasExited: false }) _proc.Kill(entireProcessTree: true); }
        catch { /* already gone */ }
        _proc?.Dispose();
        _proc = null;
    }

    public void Dispose() => Shutdown();
}
