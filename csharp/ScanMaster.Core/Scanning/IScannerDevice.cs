// Scanner device abstraction that hides the protocol (WIA 1, WIA 2, TWAIN).
// All UI code talks to IScannerDevice; the concrete class handles the COM/API details.

using System;
using System.Collections.Generic;
using System.Threading;
using System.Threading.Tasks;

namespace ScanMaster.Core.Scanning;

public interface IScannerDevice
{
    string Name     { get; }
    string Protocol { get; }  // "WIA1" | "WIA2" | "TWAIN"
    bool   IsAvailable { get; }

    /// <summary>Scan a single page and return raw image bytes (PNG or TIFF).</summary>
    Task<byte[]> ScanPageAsync(ScanOptions options, CancellationToken ct = default);

    /// <summary>Scan all pages from ADF and return one byte[] per page.</summary>
    IAsyncEnumerable<byte[]> ScanAdfAsync(ScanOptions options, CancellationToken ct = default);
}

public class ScanOptions
{
    public int    Dpi        { get; init; } = 300;
    public string ColorMode  { get; init; } = "color";   // color | gray | bw
    public string PageSize   { get; init; } = "a4";
    public bool   Duplex     { get; init; }
    public int    Brightness { get; init; }
    public int    Contrast   { get; init; }
}

/// <summary>
/// Discovers all available scanner devices from WIA 1, WIA 2, and TWAIN.
/// </summary>
public static class ScannerManager
{
    public static IReadOnlyList<IScannerDevice> GetDevices()
    {
        var devices = new List<IScannerDevice>();
        devices.AddRange(Wia2Scanner.GetDevices());
        devices.AddRange(Wia1Scanner.GetDevices());
        devices.AddRange(TwainScanner.GetDevices());
        return devices.AsReadOnly();
    }
}
