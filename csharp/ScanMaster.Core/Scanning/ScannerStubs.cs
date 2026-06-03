// WIA 1.0 and TWAIN scanner implementations.
//
// Wia1Scanner: delegates to Wia2Scanner with "WIA.DeviceManager" ProgID (the
// WIA 1.0 automation layer, available on all supported Windows versions).
//
// TwainScanner: TWAIN requires a Win32 message pump and a window HWND.  In WPF,
// the ScanDialog creates the TwainSession on the UI thread and passes its HwndSource.
// NTwain is NOT added yet; this file contains a stub that returns a useful error.
// To enable: add <PackageReference Include="NTwain" Version="4.*" /> to Core.csproj,
// uncomment the NTwain code below, and remove the stub throw.

using System;
using System.Collections.Generic;
using System.Runtime.CompilerServices;
using System.Threading;
using System.Threading.Tasks;

namespace ScanMaster.Core.Scanning;

// ─────────────────────────────────────────────────────────────────────────────
// WIA 1.0 — delegates to Wia2Scanner with the WIA 1.0 automation ProgID
// ─────────────────────────────────────────────────────────────────────────────
public class Wia1Scanner : IScannerDevice
{
    private readonly Wia2Scanner _inner;

    public string Name        => _inner.Name;
    public string Protocol    => "WIA1";
    public bool   IsAvailable => true;

    private Wia1Scanner(Wia2Scanner inner) => _inner = inner;

    public static IEnumerable<IScannerDevice> GetDevices()
    {
        foreach (IScannerDevice d in Wia2Scanner.GetDevices("WIA.DeviceManager"))
        {
            if (d is Wia2Scanner w) yield return new Wia1Scanner(w);
        }
    }

    public Task<(bool Ok, string Message)> TestConnectionAsync(CancellationToken ct = default)
        => _inner.TestConnectionAsync(ct);

    public Task<IReadOnlyList<int>> GetSupportedDpiValuesAsync(CancellationToken ct = default)
        => _inner.GetSupportedDpiValuesAsync(ct);

    public Task<byte[]> ScanPageAsync(ScanOptions options, CancellationToken ct = default)
        => _inner.ScanPageAsync(options, ct);

    public IAsyncEnumerable<byte[]> ScanAdfAsync(ScanOptions options,
        CancellationToken ct = default)
        => _inner.ScanAdfAsync(options, ct);
}

// ─────────────────────────────────────────────────────────────────────────────
// TWAIN — requires NTwain NuGet + UI-thread message pump
// ─────────────────────────────────────────────────────────────────────────────
public class TwainScanner : IScannerDevice
{
    public string Name        { get; }
    public string Protocol    => "TWAIN";
    public bool   IsAvailable => true;

    public TwainScanner(string name) => Name = name;

    public static IEnumerable<IScannerDevice> GetDevices()
    {
        // TODO: Install NTwain NuGet package, then implement:
        //
        //   var session = new TwainSession(
        //       TwainApplicationId.Create(IntPtr.Zero, "ScanMaster", "Anthropic", "1.0",
        //           NTwain.Data.DataGroups.Image));
        //   if (session.Open() == ReturnCode.Success) {
        //       foreach (var src in session.GetSources())
        //           yield return new TwainScanner(src.Name);
        //       session.Close();
        //   }
        //
        // TWAIN requires the TWAIN DSM (twain_32.dll / twaindsm.dll) to be installed.
        // Most scanner vendor packages include it.  If not present, GetDevices returns
        // an empty list so the UI can show "No TWAIN scanners found."
        yield break;
    }

    public Task<(bool Ok, string Message)> TestConnectionAsync(CancellationToken ct = default)
        => Task.FromResult((false,
            "TWAIN support requires the NTwain package. Select WIA Default for now."));

    public Task<IReadOnlyList<int>> GetSupportedDpiValuesAsync(CancellationToken ct = default)
        => Task.FromResult<IReadOnlyList<int>>(
            Array.AsReadOnly(new[] { 75, 150, 200, 300, 600 }));

    public Task<byte[]> ScanPageAsync(ScanOptions options, CancellationToken ct = default)
        => throw new NotSupportedException(
            "TWAIN scanning requires the NTwain NuGet package. " +
            "Add <PackageReference Include=\"NTwain\" Version=\"4.*\" /> to ScanMaster.Core.csproj.");

    public async IAsyncEnumerable<byte[]> ScanAdfAsync(ScanOptions options,
        [EnumeratorCancellation] CancellationToken ct = default)
    {
        throw new NotSupportedException("TWAIN ADF scanning requires NTwain.");
        yield break;
    }
}
