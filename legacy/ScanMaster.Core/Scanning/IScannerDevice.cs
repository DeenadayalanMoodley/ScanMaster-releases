// Scanner device abstraction that hides the protocol (WIA 1, WIA 2, TWAIN).
// All UI code talks to IScannerDevice; the concrete class handles the COM/API details.

using System;
using System.Collections.Generic;
using System.Threading;
using System.Threading.Tasks;

namespace ScanMaster.Core.Scanning;

public enum ScannerProtocol { WiaDefault, Wia1, Wia2, Twain, Escl }

public interface IScannerDevice
{
    string Name     { get; }
    string Protocol { get; }  // "WIA1" | "WIA2" | "TWAIN"
    bool   IsAvailable { get; }

    /// <summary>Test connectivity without scanning. Returns (ok, friendlyMessage).</summary>
    Task<(bool Ok, string Message)> TestConnectionAsync(CancellationToken ct = default);

    /// <summary>
    /// Returns the DPI values supported by this device, sorted ascending.
    /// Falls back to a standard set if the device does not report capabilities.
    /// </summary>
    Task<IReadOnlyList<int>> GetSupportedDpiValuesAsync(CancellationToken ct = default);

    /// <summary>Scan a single page and return raw image bytes (PNG/BMP/JPEG).</summary>
    Task<byte[]> ScanPageAsync(ScanOptions options, CancellationToken ct = default);

    /// <summary>Scan all pages from ADF and return one byte[] per page.</summary>
    IAsyncEnumerable<byte[]> ScanAdfAsync(ScanOptions options, CancellationToken ct = default);
}

public class ScanOptions
{
    public int    Dpi           { get; init; } = 300;
    public string ColorMode     { get; init; } = "grayscale"; // color | grayscale | bw
    public string PageSize      { get; init; } = "a4";
    public bool   Duplex        { get; init; }
    public int    Brightness    { get; init; }
    public int    Contrast      { get; init; }
    public string Driver        { get; init; } = "wia-default"; // wia-default|wia1|wia2|twain
    public int    TimeoutSeconds { get; init; } = 60;
    public int    MaxAdfPages   { get; init; } = 50;
}

/// <summary>
/// Result of a scan operation — image bytes plus any OCR text extracted.
/// </summary>
public record ScannedPage(byte[] ImageBytes, string OcrText = "");

/// <summary>
/// Default values loaded from preferences and passed to ScanDialog on open.
/// </summary>
public record ScanDefaults(
    string Driver        = "wia-default",
    int    Dpi           = 300,
    string ColorMode     = "grayscale",
    string ScanMode      = "single",
    bool   Background    = false,
    bool   ShowPreview   = true,
    int    MaxAdfPages   = 50,
    string Operation     = "scan-ocr",  // scan | scan-ocr | ocr
    string InsertPos     = "after",     // after | before | begin | end
    bool   NewDocument   = false,
    string OcrEngine     = "windows",   // windows | tesseract | paddle
    string OcrLang       = "en"
);

/// <summary>
/// Discovers scanner devices from WIA 1, WIA 2, or TWAIN based on the requested protocol.
/// All discovery methods are safe to call from a background thread.
/// </summary>
public static class ScannerManager
{
    /// <summary>Discover devices, optionally including saved entries from preferences.</summary>
    public static IReadOnlyList<IScannerDevice> GetDevices(
        ScanMaster.Core.Preferences.PreferencesDb? prefs,
        ScannerProtocol protocol = ScannerProtocol.WiaDefault)
    {
        var combined = new List<IScannerDevice>();
        combined.AddRange(GetDevices(protocol));
        // Merge in saved eSCL entries (manual/mDNS/subnet-discovered) for the
        // ESCL or WiaDefault filter so they show up in the Scan dialog dropdown.
        if (prefs is not null && (protocol == ScannerProtocol.Escl || protocol == ScannerProtocol.WiaDefault))
        {
            try
            {
                foreach (var row in prefs.GetSavedScanners())
                {
                    if (!string.Equals(row.Protocol, "eSCL", StringComparison.OrdinalIgnoreCase)) continue;
                    if (!Uri.TryCreate(row.Endpoint, UriKind.Absolute, out var uri)) continue;
                    if (combined.Any(d => d.Protocol == "eSCL" && d.Name == row.Name)) continue;
                    combined.Add(new EsclScanner(row.Name, uri));
                }
            }
            catch { /* preferences read failed; surface no extras */ }
        }
        return combined.AsReadOnly();
    }

    public static IReadOnlyList<IScannerDevice> GetDevices(
        ScannerProtocol protocol = ScannerProtocol.WiaDefault)
    {
        var devices = new List<IScannerDevice>();
        switch (protocol)
        {
            case ScannerProtocol.WiaDefault:
                // Try WIA.DeviceManager (1.0 automation layer) first — most reliable
                devices.AddRange(Wia2Scanner.GetDevices("WIA.DeviceManager"));
                if (devices.Count == 0)
                    devices.AddRange(Wia2Scanner.GetDevices("WIA.DeviceManager2"));
                break;

            case ScannerProtocol.Wia1:
                devices.AddRange(Wia2Scanner.GetDevices("WIA.DeviceManager"));
                break;

            case ScannerProtocol.Wia2:
                devices.AddRange(Wia2Scanner.GetDevices("WIA.DeviceManager2"));
                break;

            case ScannerProtocol.Twain:
                devices.AddRange(TwainScanner.GetDevices());
                break;

            case ScannerProtocol.Escl:
                devices.AddRange(EsclScanner.GetDevices());
                break;
        }
        return devices.AsReadOnly();
    }

    public static ScannerProtocol ParseProtocol(string tag) => tag switch
    {
        "wia1"  => ScannerProtocol.Wia1,
        "wia2"  => ScannerProtocol.Wia2,
        "twain" => ScannerProtocol.Twain,
        "escl"  => ScannerProtocol.Escl,
        _       => ScannerProtocol.WiaDefault,
    };
}
