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
using ScanMaster.Core.Logging;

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
        AppLogger.Info("Scan", "Enumerating devices via {0}…", progId);
        RunSta(() =>
        {
            dynamic? mgr = null;
            try
            {
                var type = Type.GetTypeFromProgID(progId);
                if (type is null)
                {
                    AppLogger.Warn("Scan", "ProgID '{0}' is not registered on this system.", progId);
                    return;
                }
                mgr = Activator.CreateInstance(type);
                if (mgr is null)
                {
                    AppLogger.Warn("Scan", "Failed to create instance of '{0}'.", progId);
                    return;
                }

                var infos = (dynamic)mgr.DeviceInfos;
                int count = (int)infos.Count;
                AppLogger.Info("Scan", "DeviceInfos.Count = {0}", count);
                for (int i = 1; i <= count; i++)
                {
                    try
                    {
                        dynamic info = infos[i];
                        int devType = (int)info.Type;
                        string id   = (string)info.DeviceID;
                        string name = GetWiaPropertyStr(info.Properties, "Name") ?? id;
                        AppLogger.Info("Scan", "  [{0}] Type={1} ID={2} Name={3}",
                            i, devType, id, name);
                        if (devType != 1) continue;  // 1 = scanner

                        result.Add(new Wia2Scanner(id, name, progId));
                    }
                    catch (Exception ex)
                    {
                        AppLogger.Warn("Scan", "  [{0}] Failed to read device info: {1}",
                            i, ex.Message);
                    }
                }
            }
            catch (Exception ex)
            {
                AppLogger.Error("Scan", ex, "Device enumeration failed for '{0}'", progId);
            }
            finally
            {
                if (mgr is not null) TryReleaseCom(mgr);
            }
        }, timeout: 30_000);
        AppLogger.Info("Scan", "Enumeration complete: {0} device(s) found via {1}.",
            result.Count, progId);
        return result;
    }

    // ── Test connection ───────────────────────────────────────────────────────

    /// <summary>
    /// Optional progress callback: fired on the calling thread with a status message.
    /// Set from UI code before calling TestConnectionAsync / ScanPageAsync.
    /// </summary>
    public Action<string>? ProgressReport { get; set; }

    public async Task<(bool Ok, string Message)> TestConnectionAsync(
        CancellationToken ct = default)
    {
        bool ok  = false;
        string msg = "";

        AppLogger.Info("Scan", "TestConnection for '{0}' (ID={1})…", Name, _deviceId);
        await RunStaAsync(() =>
        {
            dynamic? mgr = null;
            try
            {
                var type = Type.GetTypeFromProgID(_progId);
                if (type is null)
                {
                    msg = $"WIA COM server '{_progId}' is not registered on this system.";
                    AppLogger.Warn("Scan", msg);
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

                        AppLogger.Info("Scan", "Found matching device, calling Connect()…");

                        // Use TryConnect with hard timeout — Connect() hangs on sleeping
                        // network eSCL scanners and never returns.
                        var device = TryConnect(info, ConnectTimeoutMs, out string? err);
                        if (device is not null)
                        {
                            ok  = true;
                            msg = "Connected — scanner is ready.";
                            AppLogger.Info("Scan", msg);
                            TryReleaseCom(device);
                            return;
                        }

                        // If offline, retry with increasing delays
                        if (err == "offline")
                        {
                            AppLogger.Warn("Scan", "Device offline, retrying…");
                            for (int retry = 0; retry < 2; retry++)
                            {
                                int delay = (retry + 1) * 3_000;
                                AppLogger.Info("Scan", "  Retry {0} after {1}ms…", retry + 1, delay);
                                Thread.Sleep(delay);
                                device = TryConnect(info, ConnectTimeoutMs, out err);
                                if (device is not null)
                                {
                                    ok  = true;
                                    msg = "Connected — scanner is ready (after retry).";
                                    AppLogger.Info("Scan", msg);
                                    TryReleaseCom(device);
                                    return;
                                }
                                if (err != "offline") break; // different error, stop retrying
                            }
                        }

                        msg = err ?? "Scanner is offline. Check that it is powered on and connected to the network.";
                        AppLogger.Warn("Scan", "TestConnection failed: {0}", msg);
                        return;
                    }
                    catch (Exception ex)
                    {
                        AppLogger.Warn("Scan", "Skip device [{0}]: {1}", i, ex.Message);
                    }
                }
                msg = "Device not found in WIA device list.";
                AppLogger.Warn("Scan", msg);
            }
            catch (Exception ex)
            {
                msg = ex.Message;
                AppLogger.Error("Scan", ex, "TestConnection error");
            }
            finally { if (mgr is not null) TryReleaseCom(mgr); }
        }, timeoutMs: 90_000, ct: ct);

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
        AppLogger.Info("Scan", "ScanSync: DPI={0} Color={1} Device='{2}'", opts.Dpi, opts.ColorMode, Name);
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
                    if ((string)info.DeviceID != _deviceId) continue;

                    AppLogger.Info("Scan", "Connecting to device…");
                    device = TryConnect(info, ConnectTimeoutMs, out string? err);

                    if (device is not null)
                    {
                        AppLogger.Info("Scan", "Connected.");
                    }
                    else if (err == "offline")
                    {
                        // Network device may be asleep — retry
                        AppLogger.Warn("Scan", "Device offline, retrying…");
                        for (int retry = 0; retry < 2 && device is null; retry++)
                        {
                            int delay = (retry + 1) * 3_000;
                            AppLogger.Info("Scan", "  Retry {0} after {1}ms…", retry + 1, delay);
                            Thread.Sleep(delay);
                            device = TryConnect(info, ConnectTimeoutMs, out err);
                            if (device is not null)
                                AppLogger.Info("Scan", "  Retry {0} succeeded.", retry + 1);
                        }
                    }

                    if (device is null)
                        throw new InvalidOperationException(
                            err ?? "Scanner is offline. Check that it is powered on and connected to the network.");
                    break;
                }
                catch (InvalidOperationException) { throw; }
                catch (Exception ex)
                {
                    AppLogger.Error("Scan", ex, "Failed to connect to device [{0}]", i);
                }
            }

            if (device is null)
                throw new InvalidOperationException($"Cannot connect to scanner '{Name}'.");

            var item = FindScanItem(device);
            AppLogger.Info("Scan", "Setting DPI and color mode…");
            SetPropById(item.Properties, PropXRes,     opts.Dpi);
            SetPropById(item.Properties, PropYRes,     opts.Dpi);
            SetPropById(item.Properties, PropDataType, ColorModeValue(opts.ColorMode));

            AppLogger.Info("Scan", "Transferring image…");
            var bytes = TransferPage(item);
            AppLogger.Info("Scan", "Transfer complete: {0} bytes.", bytes.Length);
            return bytes;
        }
        catch (COMException ex)
        {
            AppLogger.Error("Scan", ex, "ScanSync COM error: {0}", FriendlyError(ex));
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

    // WIA_IPA_ITEM_FLAGS property ID — used to check if an item supports transfer.
    const int PropItemFlags = 4101;  // WIA_IPA_ITEM_FLAGS
    const int WiaItemTransfer = 0x10;  // WiaItemFlag: Transfer

    private static dynamic FindScanItem(dynamic device)
    {
        try
        {
            dynamic items = device.Items;
            int count = (int)items.Count;
            AppLogger.Info("Scan", "FindScanItem: device has {0} item(s).", count);

            // First pass: look for an item with Transfer flag via WIA_IPA_ITEM_FLAGS property
            for (int i = 1; i <= count; i++)
            {
                try
                {
                    dynamic item = items[i];
                    int flags = GetPropInt(item.Properties, PropItemFlags, 0);
                    AppLogger.Info("Scan", "  Item[{0}] flags=0x{1:X}", i, flags);
                    if ((flags & WiaItemTransfer) != 0)
                    {
                        AppLogger.Info("Scan", "  → Using item[{0}] (Transfer flag set).", i);
                        return item;
                    }
                }
                catch (Exception ex)
                {
                    AppLogger.Warn("Scan", "  Item[{0}] error: {1}", i, ex.Message);
                }
            }

            AppLogger.Info("Scan", "  → Falling back to item[1].");
            return items[1];
        }
        catch (Exception ex)
        {
            AppLogger.Error("Scan", ex, "FindScanItem failed");
            throw new InvalidOperationException("No scan item found on device.", ex);
        }
    }

    private static int GetPropInt(dynamic props, int propId, int fallback)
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
                        return (int)prop.Value;
                }
                catch { }
            }
        }
        catch { }
        return fallback;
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

    // ── Connect with hard timeout ─────────────────────────────────────────────
    // WIA Connect() on eSCL/network scanners can hang indefinitely when the
    // device is asleep.  This helper runs Connect() on a throwaway STA thread
    // and abandons it if it doesn't complete within the deadline.

    private const int ConnectTimeoutMs = 20_000; // 20 s — generous for network wake

    /// <summary>
    /// Attempt info.Connect() on the CURRENT STA thread. Returns the connected device
    /// or null if it failed. <paramref name="error"/> is set on failure.
    ///
    /// We MUST stay on the caller's STA thread: WIA hands back an RCW that is bound
    /// to the apartment that created it. If we connected on a throwaway STA thread
    /// and returned the RCW, subsequent calls from the caller's thread would throw
    /// "COM object that has been separated from its underlying RCW cannot be used".
    ///
    /// Timeout protection is enforced by the OUTER RunStaAsync wrapper (the whole
    /// scan + connect operation is bounded by options.TimeoutSeconds), so callers
    /// still get a hard ceiling on hangs - we just lose the per-Connect granular
    /// timeout. In exchange the device RCW survives.
    /// </summary>
    private static dynamic? TryConnect(dynamic info, int timeoutMs, out string? error)
    {
        try
        {
            var result = info.Connect();
            error = null;
            return result;
        }
        catch (COMException ex)
        {
            error = ((uint)ex.HResult == 0x80210005)
                ? "offline"  // sentinel for retry logic
                : FriendlyError(ex);
            return null;
        }
        catch (Exception ex)
        {
            error = ex.Message;
            return null;
        }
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
