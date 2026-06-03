// WIA scanner implementation using late-binding COM (dynamic).
// Works with both WIA.DeviceManager (1.0 automation layer) and WIA.DeviceManager2.
// No pre-generated interop DLL needed — works on any Windows 10+ system.
//
// Threading: all COM operations run inside Task.Run on an STA thread via
// Thread { ApartmentState = STA }.  Results are plain managed values (byte[]).
//
// Network MFP notes:
//   - Transfer format fallback PNG → BMP → JPEG; network MFPs often reject PNG.
//   - On WIA_ERROR_OFFLINE (0x80210005) TestConnectionAsync retries after 3 s.
//   - Items.Count is NOT probed during TestConnection; some network devices restrict
//     item enumeration until a scan is actually initiated.
//   - ScanTimeout is 60 s per page; ADF loops until 0x80210016 or any COM error.

using System;
using System.Collections.Generic;
using System.IO;
using System.Runtime.CompilerServices;
using System.Runtime.InteropServices;
using System.Threading;
using System.Threading.Tasks;

namespace ScanMaster.Core.Scanning;

public class Wia2Scanner : IScannerDevice
{
    private readonly string _deviceId;
    private readonly string _progId;    // "WIA.DeviceManager" or "WIA.DeviceManager2"

    public  string Name     { get; }
    public  string Protocol => _progId == "WIA.DeviceManager2" ? "WIA2" : "WIA1";
    public  bool   IsAvailable => true;

    // ── WIA property IDs ──────────────────────────────────────────────────────
    const int PropXRes     = 6147;  // WIA_IPS_XRES
    const int PropYRes     = 6148;  // WIA_IPS_YRES
    const int PropDataType = 4103;  // WIA_IPA_DATATYPE (0=BW 1=Gray 2=Color)

    // ── Transfer format GUIDs tried in order ─────────────────────────────────
    // Network MFPs often refuse PNG; fall back to BMP then JPEG.
    static readonly (string Guid, string Ext)[] TransferFormats =
    {
        ("{B96B3CAF-0728-11D3-9D7B-0000F81EF32E}", ".png"),
        ("{B96B3CAE-0728-11D3-9D7B-0000F81EF32E}", ".bmp"),
        ("{B96B3CAB-0728-11D3-9D7B-0000F81EF32E}", ".jpg"),
    };

    // ── WIA HRESULT → friendly message ───────────────────────────────────────
    static readonly Dictionary<uint, string> WiaErrors = new()
    {
        [0x80210001] = "General scanner error — power it off and on, then retry.",
        [0x80210003] = "Paper jam detected — clear the jam and retry.",
        [0x80210005] = "Device is offline — check power and network connection, then retry.",
        [0x80210006] = "Scanner is busy — another application may be using it.",
        [0x80210009] = "Scanner cover is open — close it and retry.",
        [0x8021000C] = "Scanner is warming up — wait a moment and retry.",
        [0x80210016] = "ADF paper tray is empty.",
    };

    public Wia2Scanner(string deviceId, string name, string progId)
    {
        _deviceId = deviceId;
        Name      = name;
        _progId   = progId;
    }

    // ── Enumerate ─────────────────────────────────────────────────────────────

    /// <summary>
    /// Enumerate scanner devices from the given WIA COM ProgID.
    /// Safe to call from any thread — creates its own STA thread internally.
    /// </summary>
    public static IEnumerable<IScannerDevice> GetDevices(string progId)
    {
        var result = new List<IScannerDevice>();
        RunSta(() =>
        {
            dynamic? mgr = null;
            try
            {
                var type = Type.GetTypeFromProgID(progId);
                if (type is null) return;
                mgr = Activator.CreateInstance(type);
                if (mgr is null) return;

                var infos = (dynamic)mgr.DeviceInfos;
                int count = (int)infos.Count;
                for (int i = 1; i <= count; i++)
                {
                    try
                    {
                        dynamic info = infos[i];
                        if ((int)info.Type != 1) continue;  // 1 = scanner

                        string id   = (string)info.DeviceID;
                        string name = GetWiaPropertyStr(info.Properties, "Name") ?? id;
                        result.Add(new Wia2Scanner(id, name, progId));
                    }
                    catch { /* skip unreadable device */ }
                }
            }
            catch { /* COM not available or ProgID not registered */ }
            finally
            {
                if (mgr is not null) TryReleaseCom(mgr);
            }
        }, timeout: 10_000);
        return result;
    }

    // ── Test connection ───────────────────────────────────────────────────────

    public async Task<(bool Ok, string Message)> TestConnectionAsync(
        CancellationToken ct = default)
    {
        bool ok  = false;
        string msg = "";

        await RunStaAsync(() =>
        {
            dynamic? mgr = null;
            try
            {
                var type = Type.GetTypeFromProgID(_progId);
                if (type is null)
                {
                    msg = $"WIA COM server '{_progId}' is not registered on this system.";
                    return;
                }
                mgr = Activator.CreateInstance(type)!;
                var infos = (dynamic)mgr.DeviceInfos;
                int count = (int)infos.Count;
                for (int i = 1; i <= count; i++)
                {
                    try
                    {
                        dynamic info = infos[i];
                        if ((string)info.DeviceID != _deviceId) continue;

                        // Attempt connection (do NOT probe Items — some network MFPs
                        // restrict item enumeration until a scan is initiated)
                        try
                        {
                            dynamic _ = info.Connect();
                            ok  = true;
                            msg = "Connected — scanner is ready.";
                            return;
                        }
                        catch (COMException ex) when ((uint)ex.HResult == 0x80210005)
                        {
                            // WIA_ERROR_OFFLINE: give the network MFP one extra attempt
                            Thread.Sleep(3_000);
                            try
                            {
                                dynamic _ = info.Connect();
                                ok  = true;
                                msg = "Connected — scanner is ready.";
                                return;
                            }
                            catch (COMException ex2)
                            {
                                msg = FriendlyError(ex2);
                                return;
                            }
                        }
                        catch (COMException ex)
                        {
                            msg = FriendlyError(ex);
                            return;
                        }
                    }
                    catch { /* skip */ }
                }
                msg = "Device not found in WIA device list.";
            }
            catch (Exception ex) { msg = ex.Message; }
            finally { if (mgr is not null) TryReleaseCom(mgr); }
        }, timeoutMs: 35_000, ct: ct);

        return (ok, msg);
    }

    // ── DPI capability query ──────────────────────────────────────────────────

    // Standard DPI values we offer regardless of step size — filter by device min/max.
    static readonly int[] StandardDpiValues =
        { 75, 100, 150, 200, 300, 400, 600, 800, 1200, 1600, 2400 };

    public Task<IReadOnlyList<int>> GetSupportedDpiValuesAsync(CancellationToken ct = default)
        => RunStaAsync<IReadOnlyList<int>>(QueryDpiValues, timeoutMs: 20_000, ct: ct);

    private IReadOnlyList<int> QueryDpiValues()
    {
        dynamic? mgr    = null;
        dynamic? device = null;
        try
        {
            var type = Type.GetTypeFromProgID(_progId);
            if (type is null) return FallbackDpi();
            mgr = Activator.CreateInstance(type)!;

            dynamic infos = mgr.DeviceInfos;
            int count = (int)infos.Count;
            for (int i = 1; i <= count; i++)
            {
                try
                {
                    dynamic info = infos[i];
                    if ((string)info.DeviceID != _deviceId) continue;
                    device = info.Connect();
                    break;
                }
                catch { }
            }
            if (device is null) return FallbackDpi();

            var item = FindScanItem(device);
            return ReadDpiRange(item.Properties);
        }
        catch { return FallbackDpi(); }
        finally
        {
            if (device is not null) TryReleaseCom(device);
            if (mgr    is not null) TryReleaseCom(mgr);
        }
    }

    private static IReadOnlyList<int> ReadDpiRange(dynamic props)
    {
        // WIA_IPS_XRES property describes the supported horizontal resolution.
        // SubType values: 1=Range (SubTypeMin/Max/Step), 2=List (SubTypeValues)
        try
        {
            int count = (int)props.Count;
            for (int i = 1; i <= count; i++)
            {
                try
                {
                    dynamic prop = props[i];
                    if ((int)prop.PropertyID != PropXRes) continue;

                    int subType = (int)prop.SubType;

                    if (subType == 2) // WIA_PROP_LIST
                    {
                        var values  = new List<int>();
                        dynamic list = prop.SubTypeValues;
                        int lcount  = (int)list.Count;
                        for (int j = 1; j <= lcount; j++)
                        {
                            try { values.Add((int)list[j]); } catch { }
                        }
                        if (values.Count > 0)
                        {
                            values.Sort();
                            return values.AsReadOnly();
                        }
                    }
                    else if (subType == 1) // WIA_PROP_RANGE
                    {
                        int min  = (int)prop.SubTypeMin;
                        int max  = (int)prop.SubTypeMax;
                        int step = Math.Max(1, (int)prop.SubTypeStep);

                        // Pick from the standard set: must be in [min, max] and
                        // divisible by step (or step==1).
                        var values = new List<int>();
                        foreach (var dpi in StandardDpiValues)
                        {
                            if (dpi < min || dpi > max) continue;
                            if (step > 1 && (dpi - min) % step != 0) continue;
                            values.Add(dpi);
                        }
                        // Always include the min and max if they're not already in there
                        if (values.Count == 0 || values[0] != min)
                            values.Insert(0, min);
                        if (values[values.Count - 1] != max)
                            values.Add(max);

                        values.Sort();
                        return values.AsReadOnly();
                    }
                }
                catch { }
            }
        }
        catch { }
        return FallbackDpi();
    }

    private static IReadOnlyList<int> FallbackDpi()
        => Array.AsReadOnly(new[] { 75, 150, 200, 300, 600 });

    // ── Single page scan ──────────────────────────────────────────────────────

    public Task<byte[]> ScanPageAsync(ScanOptions options, CancellationToken ct = default)
        => RunStaAsync<byte[]>(() => ScanSync(options), timeoutMs: options.TimeoutSeconds * 1000, ct: ct);

    private byte[] ScanSync(ScanOptions opts)
    {
        dynamic? mgr    = null;
        dynamic? device = null;
        try
        {
            var type = Type.GetTypeFromProgID(_progId)
                ?? throw new InvalidOperationException($"WIA COM server '{_progId}' not registered.");
            mgr = Activator.CreateInstance(type)!;

            dynamic infos = mgr.DeviceInfos;
            int count = (int)infos.Count;
            for (int i = 1; i <= count; i++)
            {
                try
                {
                    dynamic info = infos[i];
                    if ((string)info.DeviceID == _deviceId)
                    { device = info.Connect(); break; }
                }
                catch { }
            }

            if (device is null)
                throw new InvalidOperationException($"Cannot connect to scanner '{Name}'.");

            var item = FindScanItem(device);
            SetPropById(item.Properties, PropXRes,     opts.Dpi);
            SetPropById(item.Properties, PropYRes,     opts.Dpi);
            SetPropById(item.Properties, PropDataType, ColorModeValue(opts.ColorMode));

            return TransferPage(item);
        }
        catch (COMException ex)
        {
            throw new InvalidOperationException(FriendlyError(ex), ex);
        }
        finally
        {
            if (device is not null) TryReleaseCom(device);
            if (mgr    is not null) TryReleaseCom(mgr);
        }
    }

    // ── ADF multi-page scan ───────────────────────────────────────────────────

    public async IAsyncEnumerable<byte[]> ScanAdfAsync(ScanOptions options,
        [EnumeratorCancellation] CancellationToken ct = default)
    {
        int pageCount = 0;
        while (!ct.IsCancellationRequested && pageCount < options.MaxAdfPages)
        {
            byte[]? page = null;
            bool    adfDone = false;
            string? errMsg  = null;

            await RunStaAsync(() =>
            {
                try { page = ScanSync(options); }
                catch (InvalidOperationException ex)
                {
                    // Check underlying COM HRESULT for "paper empty"
                    if (ex.InnerException is COMException cx)
                    {
                        uint hr = (uint)cx.HResult;
                        if (hr == 0x80210016 /* PAPER_EMPTY */ ||
                            hr == 0x80210003 /* PAPER_JAM — some drivers use this for empty */)
                            adfDone = true;
                        else
                            errMsg = ex.Message;
                    }
                    else
                    {
                        adfDone = true;  // generic failure = feeder likely exhausted
                    }
                }
                catch { adfDone = true; }
            }, timeoutMs: options.TimeoutSeconds * 1000, ct: ct);

            if (adfDone || errMsg is not null) yield break;
            if (page is not null)
            {
                yield return page;
                pageCount++;
            }
        }
    }

    // ── Helpers ───────────────────────────────────────────────────────────────

    private static dynamic FindScanItem(dynamic device)
    {
        try
        {
            dynamic items = device.Items;
            int count = (int)items.Count;
            for (int i = 1; i <= count; i++)
            {
                try
                {
                    dynamic item = items[i];
                    if (((int)item.ItemType & 0x10) != 0)  // WIA flag: Image
                        return item;
                }
                catch { }
            }
            return items[1];  // fallback: first item
        }
        catch (Exception ex)
        {
            throw new InvalidOperationException("No scan item found on device.", ex);
        }
    }

    private static byte[] TransferPage(dynamic item)
    {
        foreach (var (guid, ext) in TransferFormats)
        {
            string? tmp = null;
            try
            {
                dynamic imgFile = item.Transfer(guid);
                tmp = Path.GetTempFileName() + ext;
                imgFile.SaveFile(tmp);
                var bytes = File.ReadAllBytes(tmp);
                return bytes;
            }
            catch { /* try next format */ }
            finally
            {
                if (tmp is not null) try { File.Delete(tmp); } catch { }
            }
        }
        throw new InvalidOperationException(
            "Image transfer failed — no supported format accepted by the scanner.");
    }

    private static void SetPropById(dynamic props, int propId, object value)
    {
        try
        {
            int count = (int)props.Count;
            for (int i = 1; i <= count; i++)
            {
                try
                {
                    dynamic prop = props[i];
                    if ((int)prop.PropertyID == propId)
                    { prop.Value = value; return; }
                }
                catch { }
            }
        }
        catch { /* property not supported — ignore */ }
    }

    private static string? GetWiaPropertyStr(dynamic props, string name)
    {
        try
        {
            int count = (int)props.Count;
            for (int i = 1; i <= count; i++)
            {
                try
                {
                    dynamic prop = props[i];
                    if ((string)prop.Name == name)
                        return prop.Value?.ToString();
                }
                catch { }
            }
        }
        catch { }
        return null;
    }

    private static int ColorModeValue(string mode) => mode.ToLowerInvariant() switch
    {
        "color"     => 2,
        "bw"        => 0,
        "grayscale" => 1,
        _           => 1,
    };

    private static string FriendlyError(COMException ex)
    {
        uint hr = (uint)ex.HResult;
        if (WiaErrors.TryGetValue(hr, out var msg)) return msg;
        return $"WIA error 0x{hr:X8}: {ex.Message}";
    }

    private static void TryReleaseCom(object obj)
    {
        try { Marshal.ReleaseComObject(obj); } catch { }
    }

    // ── STA thread helpers ────────────────────────────────────────────────────

    private static void RunSta(Action action, int timeout = 30_000)
    {
        Exception? ex = null;
        var t = new Thread(() =>
        {
            try { action(); }
            catch (Exception e) { ex = e; }
        });
        t.SetApartmentState(ApartmentState.STA);
        t.IsBackground = true;
        t.Start();
        t.Join(timeout);
        if (ex is not null) throw ex;
    }

    private static Task RunStaAsync(Action action, int timeoutMs = 60_000,
        CancellationToken ct = default)
    {
        var tcs = new TaskCompletionSource<bool>(
            TaskCreationOptions.RunContinuationsAsynchronously);
        var t = new Thread(() =>
        {
            try
            {
                action();
                tcs.TrySetResult(true);
            }
            catch (Exception ex) { tcs.TrySetException(ex); }
        });
        t.SetApartmentState(ApartmentState.STA);
        t.IsBackground = true;
        t.Start();
        ct.Register(() => tcs.TrySetCanceled());
        var timeout = Task.Delay(timeoutMs, CancellationToken.None)
            .ContinueWith(_ => tcs.TrySetException(
                new TimeoutException($"Scanner operation timed out after {timeoutMs / 1000}s.")));
        _ = timeout;
        return tcs.Task;
    }

    private static Task<T> RunStaAsync<T>(Func<T> func, int timeoutMs = 60_000,
        CancellationToken ct = default)
    {
        var tcs = new TaskCompletionSource<T>(
            TaskCreationOptions.RunContinuationsAsynchronously);
        var t = new Thread(() =>
        {
            try { tcs.TrySetResult(func()); }
            catch (Exception ex) { tcs.TrySetException(ex); }
        });
        t.SetApartmentState(ApartmentState.STA);
        t.IsBackground = true;
        t.Start();
        ct.Register(() => tcs.TrySetCanceled());
        var timeout = Task.Delay(timeoutMs, CancellationToken.None)
            .ContinueWith(_ => tcs.TrySetException(
                new TimeoutException($"Scanner operation timed out after {timeoutMs / 1000}s.")));
        _ = timeout;
        return tcs.Task;
    }
}
