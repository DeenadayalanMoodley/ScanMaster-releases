// EsclSubnetProbe — last-resort scanner discovery via subnet HTTP sweep.
//
// When mDNS is blocked (Windows firewall, separate VLAN, sleeping scanner) but
// the user knows the scanner is "somewhere on the local network", this brute-forces
// every IPv4 host on every active /24 interface, probing common eSCL ports for
// /eSCL/ScannerCapabilities. Slow but reliable.
//
// Only RFC1918 / link-local subnets are scanned — never the public Internet.
// User-initiated only (a button on the diagnostics dialog), never automatic.

using System;
using System.Collections.Concurrent;
using System.Collections.Generic;
using System.Linq;
using System.Net.NetworkInformation;
using System.Net.Sockets;
using System.Threading;
using System.Threading.Tasks;
using System.Xml.Linq;
using ScanMaster.Core.Logging;

namespace ScanMaster.Core.Scanning;

public static class EsclSubnetProbe
{
    private static readonly int[] CommonPorts = { 80, 443, 8080, 8443 };

    public static async Task<IReadOnlyList<DiscoveredEsclDevice>> SweepAsync(
        TimeSpan perHostTimeout,
        IProgress<string>? log = null,
        CancellationToken ct = default)
    {
        var found = new ConcurrentBag<DiscoveredEsclDevice>();
        var subnets = EnumerateLocalSubnets().ToList();
        if (subnets.Count == 0)
        {
            log?.Report("[sweep] no local IPv4 subnets found.");
            return Array.Empty<DiscoveredEsclDevice>();
        }

        log?.Report($"[sweep] scanning {subnets.Count} subnet(s): {string.Join(", ", subnets)}");

        using var http = EsclHttpFactory.CreateTlsTolerant(perHostTimeout);
        using var sem  = new SemaphoreSlim(32);

        int totalHosts = 0, responded = 0;
        var tasks = new List<Task>();

        foreach (var subnet in subnets)
        {
            // /24 -> 254 candidate hosts (.1 .. .254)
            for (int host = 1; host <= 254; host++)
            {
                if (ct.IsCancellationRequested) break;
                totalHosts++;
                var ipBytes = subnet.GetAddressBytes();
                ipBytes[3] = (byte)host;
                var ip = new System.Net.IPAddress(ipBytes);

                await sem.WaitAsync(ct).ConfigureAwait(false);
                tasks.Add(Task.Run(async () =>
                {
                    try
                    {
                        foreach (var port in CommonPorts)
                        {
                            foreach (var scheme in new[] { "http", "https" })
                            {
                                if (ct.IsCancellationRequested) return;
                                if (scheme == "https" && port != 443 && port != 8443) continue;
                                if (scheme == "http"  && port != 80  && port != 8080) continue;

                                var capsUri = new Uri($"{scheme}://{ip}:{port}/eSCL/ScannerCapabilities");
                                try
                                {
                                    var resp = await http.GetAsync(capsUri, ct).ConfigureAwait(false);
                                    if (!resp.IsSuccessStatusCode) continue;
                                    var xml = await resp.Content.ReadAsStringAsync(ct).ConfigureAwait(false);
                                    if (string.IsNullOrWhiteSpace(xml)) continue;

                                    string name = TryParseMakeAndModel(xml) ?? ip.ToString();
                                    var baseUri = new Uri($"{scheme}://{ip}:{port}/eSCL/");
                                    found.Add(new DiscoveredEsclDevice(name, baseUri, null, null, "subnet"));
                                    log?.Report($"[sweep] FOUND '{name}' at {baseUri}");
                                    AppLogger.Info("ScanDiag", "subnet sweep: '{0}' at {1}", name, baseUri);
                                    Interlocked.Increment(ref responded);
                                    return;
                                }
                                catch { /* unreachable / timeout / not eSCL — move on */ }
                            }
                        }
                    }
                    finally { sem.Release(); }
                }, ct));
            }
        }

        try { await Task.WhenAll(tasks).ConfigureAwait(false); }
        catch (OperationCanceledException) { }

        log?.Report($"[sweep] done; {responded}/{totalHosts} hosts responded with eSCL");
        return found.ToList();
    }

    private static string? TryParseMakeAndModel(string xml)
    {
        try
        {
            var doc = XDocument.Parse(xml);
            var ns = doc.Root?.GetDefaultNamespace() ?? XNamespace.None;
            return doc.Descendants(ns + "MakeAndModel").FirstOrDefault()?.Value;
        }
        catch { return null; }
    }

    private static IEnumerable<System.Net.IPAddress> EnumerateLocalSubnets()
    {
        foreach (var nic in NetworkInterface.GetAllNetworkInterfaces())
        {
            if (nic.OperationalStatus != OperationalStatus.Up) continue;
            if (nic.NetworkInterfaceType == NetworkInterfaceType.Loopback) continue;
            if (nic.NetworkInterfaceType == NetworkInterfaceType.Tunnel)   continue;

            foreach (var addr in nic.GetIPProperties().UnicastAddresses)
            {
                if (addr.Address.AddressFamily != AddressFamily.InterNetwork) continue;
                if (!EsclHttpFactory.IsLocalHost(addr.Address.ToString())) continue;
                // Yield the /24 base (zero the last octet)
                var bytes = addr.Address.GetAddressBytes();
                bytes[3] = 0;
                yield return new System.Net.IPAddress(bytes);
            }
        }
    }
}
