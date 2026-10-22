// EsclMdnsBrowser — actively browses the local network for AirPrint Scan
// (_uscan._tcp, _uscans._tcp) and Mopria (_ipp._tcp, _privet._tcp) advertisements
// so users can connect to wireless scanners that Windows has NOT auto-paired via PnP.
//
// This is the missing path that made network scanners invisible to ScanMaster
// before v2.14: the old code only enumerated SWD\ESCL\* PnP entries created by
// the Windows AirPrint driver, so a perfectly healthy scanner on the LAN was
// dead to the app unless the user had first added it through Windows Settings.

using System;
using System.Collections.Generic;
using System.Linq;
using System.Net.Http;
using System.Threading;
using System.Threading.Tasks;
using ScanMaster.Core.Logging;
using Zeroconf;

namespace ScanMaster.Core.Scanning;

/// <summary>A scanner endpoint discovered by mDNS or subnet probe.</summary>
public sealed record DiscoveredEsclDevice(
    string Name,
    Uri    BaseUri,
    string? Manufacturer,
    string? Model,
    string  Source);   // "mdns" | "subnet" | "pnp" | "manual"

public static class EsclMdnsBrowser
{
    private static readonly string[] EsclServiceTypes =
    {
        "_uscan._tcp.local.",     // AirPrint Scan, plain
        "_uscans._tcp.local.",    // AirPrint Scan, TLS
        "_ipp._tcp.local.",       // IPP (some scanners advertise eSCL here)
        "_privet._tcp.local.",    // Google Cloud Print legacy
    };

    /// <summary>
    /// Browse the local network for eSCL-capable scanners. Returns every reachable
    /// endpoint that responded; never throws — surface errors via <paramref name="log"/>.
    /// </summary>
    public static async Task<IReadOnlyList<DiscoveredEsclDevice>> BrowseAsync(
        TimeSpan timeout,
        IProgress<string>? log = null,
        CancellationToken ct = default)
    {
        var results = new List<DiscoveredEsclDevice>();
        log?.Report($"[mDNS] starting browse, timeout {timeout.TotalSeconds:0}s");
        AppLogger.Info("ScanDiag", "mDNS browse starting; services=[{0}]",
            string.Join(",", EsclServiceTypes));

        IReadOnlyList<IZeroconfHost> hosts;
        try
        {
            hosts = await ZeroconfResolver.ResolveAsync(EsclServiceTypes, timeout, 2, 2000,
                cancellationToken: ct);
        }
        catch (Exception ex)
        {
            log?.Report($"[mDNS] FAILED to bind UDP 5353 (often the Windows firewall blocks it): {ex.Message}");
            AppLogger.Warn("ScanDiag", "mDNS bind failed: {0}", ex.Message);
            return results;
        }

        log?.Report($"[mDNS] received {hosts.Count} host response(s)");

        using var http = EsclHttpFactory.CreateTlsTolerant(TimeSpan.FromSeconds(5));

        foreach (var host in hosts)
        {
            foreach (var svc in host.Services)
            {
                string svcType = svc.Key ?? "?";
                if (svc.Value is not IService entry) continue;

                int port = entry.Port;
                string addr = host.IPAddress;
                if (string.IsNullOrEmpty(addr) || port <= 0) continue;

                // TXT attributes — eSCL endpoints carry rs= (root path) and ty= (type).
                string root = "eSCL";
                foreach (var propSet in entry.Properties)
                    if (propSet.TryGetValue("rs", out var rs) && !string.IsNullOrEmpty(rs))
                        root = rs.Trim('/');

                bool isTls = svcType.Contains("uscans", StringComparison.OrdinalIgnoreCase);
                string scheme = isTls ? "https" : "http";
                var baseUri = new Uri($"{scheme}://{addr}:{port}/{root}/");

                // For _ipp._tcp / _privet._tcp, validate by probing ScannerCapabilities.
                bool needsProbe = svcType.Contains("ipp") || svcType.Contains("privet");
                if (needsProbe)
                {
                    try
                    {
                        var capsUri = new Uri(baseUri, "ScannerCapabilities");
                        var resp = await http.GetAsync(capsUri, ct).ConfigureAwait(false);
                        if (!resp.IsSuccessStatusCode)
                        {
                            log?.Report($"[mDNS] {host.DisplayName} via {svcType} at {capsUri} - HTTP {(int)resp.StatusCode}, skipping (not eSCL-capable)");
                            continue;
                        }
                    }
                    catch (Exception ex)
                    {
                        log?.Report($"[mDNS] {host.DisplayName} probe via {svcType} failed: {ex.Message}");
                        continue;
                    }
                }

                string name = host.DisplayName ?? addr;
                results.Add(new DiscoveredEsclDevice(name, baseUri, null, null, "mdns"));
                log?.Report($"[mDNS] FOUND '{name}' via {svcType} at {baseUri}");
                AppLogger.Info("ScanDiag", "mDNS device: '{0}' via {1} at {2}",
                    name, svcType, baseUri);
            }
        }

        // De-dupe by base URI (a scanner often advertises on multiple service types).
        var deduped = results
            .GroupBy(d => d.BaseUri.ToString(), StringComparer.OrdinalIgnoreCase)
            .Select(g => g.First())
            .ToList();
        log?.Report($"[mDNS] done; {deduped.Count} unique device(s)");
        return deduped;
    }

    /// <summary>Quick check: can we open UDP 5353? Used by the diagnostics dialog's status row.</summary>
    public static bool CanBindMulticastPort()
    {
        try
        {
            using var udp = new System.Net.Sockets.UdpClient(5353,
                System.Net.Sockets.AddressFamily.InterNetwork);
            return true;
        }
        catch { return false; }
    }
}
