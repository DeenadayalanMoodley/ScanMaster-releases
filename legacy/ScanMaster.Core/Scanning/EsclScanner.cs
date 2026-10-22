// eSCL (AirPrint Scan / Mopria) scanner — direct HTTP scanning.
//
// eSCL is a simple REST protocol:
//   GET  /eSCL/ScannerCapabilities  → XML with supported resolutions, color modes
//   GET  /eSCL/ScannerStatus        → XML with current status (Idle, Processing, etc.)
//   POST /eSCL/ScanJobs             → create a scan job, returns Location header with job URI
//   GET  {jobUri}/NextDocument       → download the scanned image
//   DELETE {jobUri}                  → cancel/cleanup the job
//
// This bypasses WIA entirely — no COM, no hanging Connect() calls.
// Discovery: the eSCL endpoint URL is read from the Windows device property
// {48C26F43-6BD1-4A86-AA1D-543FCFD4BD95} property 2 for eSCL SWD devices.
//
// Network scanners in sleep mode may take several seconds to respond to the
// first HTTP request (wake-on-LAN / mDNS re-registration), so we use generous
// timeouts but they're bounded — no infinite hangs like WIA Connect().

using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Net.Http;
using System.Net.Security;
using System.Runtime.CompilerServices;
using System.Text;
using System.Threading;
using System.Threading.Tasks;
using System.Xml.Linq;
using ScanMaster.Core.Logging;

namespace ScanMaster.Core.Scanning;

public class EsclScanner : IScannerDevice
{
    private readonly Uri _baseUri;  // e.g. https://192.168.18.24:443/eSCL

    public string Name     { get; }
    public string Protocol => "eSCL";
    public bool   IsAvailable => true;

    // Cache capabilities after first query
    private EsclCapabilities? _caps;

    // Shared HttpClient with self-signed cert acceptance (scanners use self-signed HTTPS)
    private static readonly HttpClient _http = CreateHttpClient();

    private static HttpClient CreateHttpClient()
    {
        var handler = new HttpClientHandler
        {
            // Scanners use self-signed certs, so we can't require a valid chain.
            // But only accept an untrusted cert when the target is on the local
            // network (private / link-local / loopback or an mDNS .local host) —
            // never for a public host, where a bad cert means a real MITM.
            ServerCertificateCustomValidationCallback = (request, _, _, errors) =>
            {
                if (errors == SslPolicyErrors.None) return true;
                return IsLocalHost(request?.RequestUri?.Host);
            },
            // TLS 1.2+ only — 1.0/1.1 have known weaknesses.
            SslProtocols = System.Security.Authentication.SslProtocols.Tls12
                         | System.Security.Authentication.SslProtocols.Tls13,
        };
        return new HttpClient(handler)
        {
            Timeout = TimeSpan.FromSeconds(30),
        };
    }

    // True when the host is on the local network: a private/link-local/loopback
    // IP literal, or an mDNS ".local" hostname (both typical for LAN scanners).
    private static bool IsLocalHost(string? host)
    {
        if (string.IsNullOrEmpty(host)) return false;
        if (host.EndsWith(".local", StringComparison.OrdinalIgnoreCase)) return true;
        if (!System.Net.IPAddress.TryParse(host, out var ip)) return false;

        if (System.Net.IPAddress.IsLoopback(ip)) return true;

        if (ip.AddressFamily == System.Net.Sockets.AddressFamily.InterNetwork)
        {
            var b = ip.GetAddressBytes();
            return b[0] == 10                                   // 10.0.0.0/8
                || (b[0] == 172 && b[1] >= 16 && b[1] <= 31)    // 172.16.0.0/12
                || (b[0] == 192 && b[1] == 168)                 // 192.168.0.0/16
                || (b[0] == 169 && b[1] == 254);                // 169.254.0.0/16 link-local
        }
        // IPv6 link-local (fe80::/10) and unique-local (fc00::/7).
        return ip.IsIPv6LinkLocal
            || (ip.GetAddressBytes()[0] & 0xFE) == 0xFC;
    }

    // Plain HTTP client for scanners that don't support TLS
    private static readonly HttpClient _httpPlain = new HttpClient
    {
        Timeout = TimeSpan.FromSeconds(30),
    };

    public EsclScanner(string name, Uri baseUri)
    {
        Name = name;
        // Ensure trailing slash so relative URI resolution appends instead of replaces
        var s = baseUri.ToString();
        _baseUri = s.EndsWith('/') ? baseUri : new Uri(s + "/");

        // Build an HTTP fallback URI in case TLS doesn't work
        var builder = new UriBuilder(_baseUri) { Scheme = "http", Port = 80 };
        // If original was on port 443, switch to 80; otherwise keep port and just drop TLS
        if (_baseUri.Port != 443)
            builder.Port = _baseUri.Port;
        _httpBaseUri = builder.Uri;
    }

    private readonly Uri _httpBaseUri; // http:// fallback

    // ── Discovery ─────────────────────────────────────────────────────────────

    /// <summary>
    /// Discover eSCL scanners by inspecting Windows PnP device properties.
    /// The eSCL URL is stored in device property {48C26F43-...} index 2.
    /// </summary>
    public static IReadOnlyList<IScannerDevice> GetDevices()
    {
        var result = new List<IScannerDevice>();
        AppLogger.Info("Scan", "Discovering eSCL devices from PnP properties…");

        try
        {
            // Use PowerShell to query PnP device properties — the eSCL URL is not
            // accessible from plain .NET APIs without P/Invoke to SetupAPI.
            // We use a script block via -EncodedCommand to avoid escaping nightmares.
            var script = @"
Get-PnpDevice -Class Image -Status OK -ErrorAction SilentlyContinue |
  Where-Object { $_.InstanceId -like 'SWD\ESCL\*' } |
  ForEach-Object {
    $id   = $_.InstanceId
    $name = $_.FriendlyName
    $url  = (Get-PnpDeviceProperty -InstanceId $id -KeyName '{48C26F43-6BD1-4A86-AA1D-543FCFD4BD95} 2' -ErrorAction SilentlyContinue).Data
    if ($url) { ""$name|$url"" }
  }
";
            var encodedCmd = Convert.ToBase64String(Encoding.Unicode.GetBytes(script));
            var psi = new System.Diagnostics.ProcessStartInfo
            {
                FileName = "powershell.exe",
                Arguments = $"-NoProfile -NonInteractive -EncodedCommand {encodedCmd}",
                RedirectStandardOutput = true,
                RedirectStandardError  = true,
                UseShellExecute        = false,
                CreateNoWindow         = true,
            };

            using var proc = System.Diagnostics.Process.Start(psi);
            if (proc is null) return result;

            string output = proc.StandardOutput.ReadToEnd();
            proc.WaitForExit(10_000);

            foreach (var line in output.Split('\n', StringSplitOptions.RemoveEmptyEntries))
            {
                var trimmed = line.Trim();
                int sep = trimmed.IndexOf('|');
                if (sep < 0) continue;

                string name = trimmed[..sep].Trim();
                string url  = trimmed[(sep + 1)..].Trim();

                if (Uri.TryCreate(url, UriKind.Absolute, out var uri))
                {
                    AppLogger.Info("Scan", "  eSCL device: '{0}' at {1}", name, url);
                    result.Add(new EsclScanner(name, uri));
                }
            }
        }
        catch (Exception ex)
        {
            AppLogger.Warn("Scan", "eSCL discovery error: {0}", ex.Message);
        }

        AppLogger.Info("Scan", "eSCL discovery complete: {0} device(s).", result.Count);
        return result;
    }

    // ── Test connection ───────────────────────────────────────────────────────

    /// <summary>Whether we've already determined that HTTP (not HTTPS) works.</summary>
    private bool _useHttp;

    /// <summary>Get the effective base URI (HTTPS or HTTP fallback).</summary>
    private Uri EffectiveBase => _useHttp ? _httpBaseUri : _baseUri;

    /// <summary>Get the effective HttpClient (TLS-capable or plain).</summary>
    private HttpClient EffectiveClient => _useHttp ? _httpPlain : _http;

    public async Task<(bool Ok, string Message)> TestConnectionAsync(
        CancellationToken ct = default)
    {
        AppLogger.Info("Scan", "eSCL TestConnection: {0}", _baseUri);

        // Try HTTPS first, then fall back to HTTP
        var bases = _useHttp
            ? new[] { (_httpBaseUri, _httpPlain, "HTTP") }
            : new[] { (_baseUri, _http, "HTTPS"), (_httpBaseUri, _httpPlain, "HTTP") };

        foreach (var (baseUri, client, scheme) in bases)
        {
            try
            {
                using var cts = CancellationTokenSource.CreateLinkedTokenSource(ct);
                cts.CancelAfter(TimeSpan.FromSeconds(10));

                var statusUri = new Uri(baseUri, "ScannerStatus");
                AppLogger.Info("Scan", "eSCL GET {0} ({1})", statusUri, scheme);
                var resp = await client.GetAsync(statusUri, cts.Token);

                if (!resp.IsSuccessStatusCode)
                {
                    var msg = $"Scanner returned HTTP {(int)resp.StatusCode}.";
                    AppLogger.Warn("Scan", msg);
                    return (false, msg);
                }

                var xml = await resp.Content.ReadAsStringAsync(cts.Token);
                AppLogger.Info("Scan", "eSCL ScannerStatus response ({0} chars).", xml.Length);

                // Parse status
                var doc = XDocument.Parse(xml);
                var ns  = doc.Root?.GetDefaultNamespace() ?? XNamespace.None;
                var state = doc.Descendants(ns + "State").FirstOrDefault()?.Value ?? "Unknown";

                // Remember which scheme worked
                if (scheme == "HTTP" && !_useHttp)
                {
                    AppLogger.Info("Scan", "eSCL: HTTPS failed, using HTTP fallback for this scanner.");
                    _useHttp = true;
                }

                AppLogger.Info("Scan", "eSCL scanner state: {0}", state);
                return (true, $"Connected — scanner is {state}.");
            }
            catch (Exception ex) when (ex is HttpRequestException || ex is TaskCanceledException)
            {
                AppLogger.Warn("Scan", "eSCL {0} failed: {1}", scheme, ex.Message);
                // Try next scheme
                continue;
            }
            catch (Exception ex)
            {
                AppLogger.Error("Scan", ex, "eSCL TestConnection error ({0})", scheme);
                continue;
            }
        }

        return (false, "Cannot reach scanner via HTTPS or HTTP. Check that the scanner is powered on and connected to the network.");
    }

    // ── DPI query ─────────────────────────────────────────────────────────────

    public async Task<IReadOnlyList<int>> GetSupportedDpiValuesAsync(
        CancellationToken ct = default)
    {
        try
        {
            var caps = await GetCapabilitiesAsync(ct);
            if (caps.SupportedResolutions.Count > 0)
                return caps.SupportedResolutions;
        }
        catch (Exception ex)
        {
            AppLogger.Warn("Scan", "eSCL capability query failed: {0}", ex.Message);
        }
        return Array.AsReadOnly(new[] { 75, 150, 200, 300, 600 });
    }

    // ── Single page scan ──────────────────────────────────────────────────────

    public async Task<byte[]> ScanPageAsync(ScanOptions options, CancellationToken ct = default)
    {
        AppLogger.Info("Scan", "eSCL ScanPage: DPI={0} Color={1}", options.Dpi, options.ColorMode);

        using var cts = CancellationTokenSource.CreateLinkedTokenSource(ct);
        cts.CancelAfter(TimeSpan.FromSeconds(options.TimeoutSeconds));

        // 1. Create scan job
        var jobUri = await CreateScanJobAsync(options, cts.Token);
        AppLogger.Info("Scan", "eSCL scan job created: {0}", jobUri);

        // 2. Poll for completion and download image
        var imageBytes = await DownloadScanResultAsync(jobUri, cts.Token);
        AppLogger.Info("Scan", "eSCL scan complete: {0} bytes.", imageBytes.Length);

        // 3. Cleanup job (best-effort)
        try { await EffectiveClient.DeleteAsync(jobUri, CancellationToken.None); }
        catch { }

        return imageBytes;
    }

    // ── ADF multi-page scan ───────────────────────────────────────────────────

    public async IAsyncEnumerable<byte[]> ScanAdfAsync(ScanOptions options,
        [EnumeratorCancellation] CancellationToken ct = default)
    {
        // eSCL ADF: create a job with InputSource=Feeder, then retrieve pages
        // until the scanner returns 404 (no more pages).
        AppLogger.Info("Scan", "eSCL ADF scan starting.");

        using var cts = CancellationTokenSource.CreateLinkedTokenSource(ct);
        cts.CancelAfter(TimeSpan.FromSeconds(options.TimeoutSeconds * options.MaxAdfPages));

        var jobUri = await CreateScanJobAsync(options, cts.Token, inputSource: "Feeder");
        AppLogger.Info("Scan", "eSCL ADF job created: {0}", jobUri);

        int pageCount = 0;
        while (pageCount < options.MaxAdfPages && !cts.IsCancellationRequested)
        {
            byte[]? imageBytes = null;
            bool done = false;

            try
            {
                imageBytes = await DownloadScanResultAsync(jobUri, cts.Token);
                if (imageBytes.Length == 0) done = true;
            }
            catch (HttpRequestException ex) when (ex.StatusCode == System.Net.HttpStatusCode.NotFound)
            {
                AppLogger.Info("Scan", "eSCL ADF: no more pages (404).");
                done = true;
            }
            catch (Exception ex)
            {
                AppLogger.Info("Scan", "eSCL ADF ended: {0}", ex.Message);
                done = true;
            }

            if (done || imageBytes is null) break;

            AppLogger.Info("Scan", "eSCL ADF page {0}: {1} bytes.", pageCount + 1, imageBytes.Length);
            yield return imageBytes;
            pageCount++;
        }

        // Cleanup
        try { await EffectiveClient.DeleteAsync(jobUri, CancellationToken.None); }
        catch { }

        AppLogger.Info("Scan", "eSCL ADF complete: {0} page(s).", pageCount);
    }

    // ── eSCL protocol helpers ─────────────────────────────────────────────────

    private async Task<EsclCapabilities> GetCapabilitiesAsync(CancellationToken ct)
    {
        if (_caps is not null) return _caps;

        var uri  = new Uri(EffectiveBase, "ScannerCapabilities");
        var resp = await EffectiveClient.GetAsync(uri, ct);
        resp.EnsureSuccessStatusCode();
        var xml = await resp.Content.ReadAsStringAsync(ct);

        var doc = XDocument.Parse(xml);
        var ns  = doc.Root?.GetDefaultNamespace() ?? XNamespace.None;

        // Parse supported resolutions
        var resolutions = new List<int>();
        foreach (var res in doc.Descendants(ns + "DiscreteResolution"))
        {
            var xRes = res.Element(ns + "XResolution")?.Value;
            if (int.TryParse(xRes, out int dpi) && dpi > 0 && !resolutions.Contains(dpi))
                resolutions.Add(dpi);
        }
        resolutions.Sort();

        // Parse color modes
        var colorModes = doc.Descendants(ns + "ColorMode")
            .Select(e => e.Value)
            .Distinct()
            .ToList();

        _caps = new EsclCapabilities(resolutions.AsReadOnly(), colorModes.AsReadOnly());
        AppLogger.Info("Scan", "eSCL capabilities: DPIs=[{0}] Colors=[{1}]",
            string.Join(",", resolutions), string.Join(",", colorModes));
        return _caps;
    }

    private async Task<Uri> CreateScanJobAsync(ScanOptions options, CancellationToken ct,
        string inputSource = "Platen")
    {
        // Map our color mode to eSCL ColorMode
        string esclColor = options.ColorMode.ToLowerInvariant() switch
        {
            "color"     => "RGB24",
            "bw"        => "BlackAndWhite1",
            "grayscale" => "Grayscale8",
            _           => "Grayscale8",
        };

        // Map to eSCL document format — prefer JPEG for reliability
        string docFormat = "image/jpeg";

        var scanSettings = $@"<?xml version=""1.0"" encoding=""UTF-8""?>
<scan:ScanSettings xmlns:scan=""http://schemas.hp.com/imaging/escl/2011/05/03""
                   xmlns:pwg=""http://www.pwg.org/schemas/2010/12/sm"">
    <pwg:Version>2.0</pwg:Version>
    <scan:Intent>Document</scan:Intent>
    <pwg:ScanRegions>
        <pwg:ScanRegion>
            <pwg:ContentRegionUnits>escl:ThreeHundredthsOfInches</pwg:ContentRegionUnits>
            <pwg:XOffset>0</pwg:XOffset>
            <pwg:YOffset>0</pwg:YOffset>
            <pwg:Width>{options.Dpi * 85 / 10}</pwg:Width>
            <pwg:Height>{options.Dpi * 110 / 10}</pwg:Height>
        </pwg:ScanRegion>
    </pwg:ScanRegions>
    <pwg:InputSource>{inputSource}</pwg:InputSource>
    <scan:ColorMode>{esclColor}</scan:ColorMode>
    <scan:XResolution>{options.Dpi}</scan:XResolution>
    <scan:YResolution>{options.Dpi}</scan:YResolution>
    <pwg:DocumentFormat>{docFormat}</pwg:DocumentFormat>
</scan:ScanSettings>";

        AppLogger.Info("Scan", "eSCL creating scan job: DPI={0} Color={1} Input={2}",
            options.Dpi, esclColor, inputSource);

        var content = new StringContent(scanSettings, Encoding.UTF8, "text/xml");
        var jobsUri = new Uri(EffectiveBase, "ScanJobs");
        AppLogger.Info("Scan", "eSCL POST {0}", jobsUri);
        var resp    = await EffectiveClient.PostAsync(jobsUri, content, ct);

        if (resp.StatusCode != System.Net.HttpStatusCode.Created &&
            !resp.IsSuccessStatusCode)
        {
            var body = await resp.Content.ReadAsStringAsync(ct);
            throw new InvalidOperationException(
                $"Scanner rejected scan request: HTTP {(int)resp.StatusCode}. {body}");
        }

        // The Location header contains the job URI
        var location = resp.Headers.Location;
        if (location is null)
        {
            // Some scanners return the URL in the response body or as a relative path
            // Try to construct from the base URI
            throw new InvalidOperationException(
                "Scanner did not return a job location. The scan may not have started.");
        }

        // Make absolute if relative
        if (!location.IsAbsoluteUri)
            location = new Uri(EffectiveBase, location);

        return location;
    }

    private async Task<byte[]> DownloadScanResultAsync(Uri jobUri, CancellationToken ct)
    {
        var docUri = new Uri(jobUri, jobUri.AbsolutePath.TrimEnd('/') + "/NextDocument");

        // Poll until the document is ready (scanner may still be scanning)
        for (int attempt = 0; attempt < 30; attempt++)
        {
            try
            {
                var resp = await EffectiveClient.GetAsync(docUri, ct);

                if (resp.StatusCode == System.Net.HttpStatusCode.ServiceUnavailable)
                {
                    // Scanner is still processing
                    AppLogger.Info("Scan", "eSCL: scanner still processing, waiting…");
                    await Task.Delay(1000, ct);
                    continue;
                }

                if (resp.StatusCode == System.Net.HttpStatusCode.NotFound)
                    throw new HttpRequestException("No document available.", null,
                        System.Net.HttpStatusCode.NotFound);

                resp.EnsureSuccessStatusCode();
                return await resp.Content.ReadAsByteArrayAsync(ct);
            }
            catch (HttpRequestException) { throw; }
            catch (TaskCanceledException) { throw; }
            catch
            {
                await Task.Delay(1000, ct);
            }
        }

        throw new TimeoutException("Timed out waiting for scanner to produce image.");
    }

    private record EsclCapabilities(
        IReadOnlyList<int> SupportedResolutions,
        IReadOnlyList<string> ColorModes);
}
