// Stub scanner implementations.
//
// WIA 2.0 — Windows Vista+
//   Add COM reference: Windows Script Host Object Model → select WIA 2.0 type library
//   or use 'Interop.WIA' NuGet package (WIA COM automation).
//   CLSID: {A1F2C5A8-3D42-4C6B-9E3B-1E76B1AD38F1} (WiaDevMgr2)
//
// WIA 1.0 — Windows XP legacy
//   Add COM reference to 'Wia.dll' (regsvr32 wia.dll on XP machines).
//   For modern Windows, WIA 1 is still accessible via its older CLSID.
//
// TWAIN 2.x — legacy scanners without WIA drivers
//   Add 'NTwain' NuGet package (https://www.nuget.org/packages/NTwain)
//   or P/Invoke twain_32.dll / twaindsm.dll directly.
//   NTwain wraps the TWAIN DSM and exposes a managed API.

using System;
using System.Collections.Generic;
using System.Runtime.CompilerServices;
using System.Threading;
using System.Threading.Tasks;

namespace ScanMaster.Core.Scanning;

// -------------------------------------------------------------------------
// WIA 2.0
// -------------------------------------------------------------------------
public class Wia2Scanner : IScannerDevice
{
    public string Name      { get; }
    public string Protocol  => "WIA2";
    public bool   IsAvailable => true;

    public Wia2Scanner(string name) => Name = name;

    public static IEnumerable<IScannerDevice> GetDevices()
    {
        // TODO: enumerate via WIA DeviceManager
        // var mgr = new WIA.DeviceManager();
        // foreach (WIA.DeviceInfo info in mgr.DeviceInfos)
        //     if (info.Type == WIA.WiaDeviceType.ScannerDeviceType)
        //         yield return new Wia2Scanner(info.Properties["Name"].get_Value());
        yield break;
    }

    public Task<byte[]> ScanPageAsync(ScanOptions options, CancellationToken ct = default)
        => throw new NotImplementedException(
            "WIA 2.0: Add 'Interop.WIA' NuGet package and implement via WIA.DeviceManager.");

    public async IAsyncEnumerable<byte[]> ScanAdfAsync(ScanOptions options,
        [EnumeratorCancellation] CancellationToken ct = default)
    {
        yield break;
    }
}

// -------------------------------------------------------------------------
// WIA 1.0 (legacy)
// -------------------------------------------------------------------------
public class Wia1Scanner : IScannerDevice
{
    public string Name     { get; }
    public string Protocol => "WIA1";
    public bool   IsAvailable => true;

    public Wia1Scanner(string name) => Name = name;

    public static IEnumerable<IScannerDevice> GetDevices()
    {
        // TODO: enumerate via WIA 1.0 COM (Wia.dll / WiaAut.dll)
        yield break;
    }

    public Task<byte[]> ScanPageAsync(ScanOptions options, CancellationToken ct = default)
        => throw new NotImplementedException(
            "WIA 1.0: Add COM reference to Wia.dll and implement via WiaDevMgr.");

    public async IAsyncEnumerable<byte[]> ScanAdfAsync(ScanOptions options,
        [EnumeratorCancellation] CancellationToken ct = default)
    {
        yield break;
    }
}

// -------------------------------------------------------------------------
// TWAIN 2.x
// -------------------------------------------------------------------------
public class TwainScanner : IScannerDevice
{
    public string Name     { get; }
    public string Protocol => "TWAIN";
    public bool   IsAvailable => true;

    public TwainScanner(string name) => Name = name;

    public static IEnumerable<IScannerDevice> GetDevices()
    {
        // TODO: enumerate via NTwain
        // var session = new TwainSession(TwainApplicationId.Create(...));
        // session.Open(); foreach (var src in session.GetSources()) yield return new TwainScanner(src.Name);
        yield break;
    }

    public Task<byte[]> ScanPageAsync(ScanOptions options, CancellationToken ct = default)
        => throw new NotImplementedException(
            "TWAIN: Add 'NTwain' NuGet package and implement via TwainSession.Open().");

    public async IAsyncEnumerable<byte[]> ScanAdfAsync(ScanOptions options,
        [EnumeratorCancellation] CancellationToken ct = default)
    {
        yield break;
    }
}
