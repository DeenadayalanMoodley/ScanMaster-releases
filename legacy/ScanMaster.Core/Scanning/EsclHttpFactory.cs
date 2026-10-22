// EsclHttpFactory — shared HttpClient construction for eSCL scanners and probes.
//
// Scanners use self-signed HTTPS certificates, so we relax certificate validation —
// but ONLY for hosts on the local network (private / link-local / loopback IPs and
// mDNS .local hostnames). A bad cert from a public host would be a real MITM attack
// and is still rejected.
//
// Both EsclScanner (single-device protocol driver) and the discovery code
// (EsclMdnsBrowser, EsclSubnetProbe) use this factory so policy stays consistent.

using System;
using System.Net.Http;
using System.Net.Security;

namespace ScanMaster.Core.Scanning;

public static class EsclHttpFactory
{
    /// <summary>An HTTPS-capable HttpClient that tolerates self-signed certs on local hosts.</summary>
    public static HttpClient CreateTlsTolerant(TimeSpan? timeout = null)
    {
        var handler = new HttpClientHandler
        {
            ServerCertificateCustomValidationCallback = (request, _, _, errors) =>
            {
                if (errors == SslPolicyErrors.None) return true;
                return IsLocalHost(request?.RequestUri?.Host);
            },
            SslProtocols = System.Security.Authentication.SslProtocols.Tls12
                         | System.Security.Authentication.SslProtocols.Tls13,
        };
        return new HttpClient(handler)
        {
            Timeout = timeout ?? TimeSpan.FromSeconds(30),
        };
    }

    /// <summary>A plain HTTP-only client (for scanners that do not speak TLS).</summary>
    public static HttpClient CreatePlain(TimeSpan? timeout = null)
        => new HttpClient { Timeout = timeout ?? TimeSpan.FromSeconds(30) };

    /// <summary>
    /// True when the host is on the local network: a private/link-local/loopback
    /// IP literal, or an mDNS ".local" hostname (both typical for LAN scanners).
    /// </summary>
    public static bool IsLocalHost(string? host)
    {
        if (string.IsNullOrEmpty(host)) return false;
        if (host.EndsWith(".local", StringComparison.OrdinalIgnoreCase)) return true;
        if (!System.Net.IPAddress.TryParse(host, out var ip)) return false;
        if (System.Net.IPAddress.IsLoopback(ip)) return true;
        if (ip.AddressFamily == System.Net.Sockets.AddressFamily.InterNetwork)
        {
            var b = ip.GetAddressBytes();
            return b[0] == 10
                || (b[0] == 172 && b[1] >= 16 && b[1] <= 31)
                || (b[0] == 192 && b[1] == 168)
                || (b[0] == 169 && b[1] == 254);
        }
        return ip.IsIPv6LinkLocal
            || (ip.GetAddressBytes()[0] & 0xFE) == 0xFC;
    }
}
