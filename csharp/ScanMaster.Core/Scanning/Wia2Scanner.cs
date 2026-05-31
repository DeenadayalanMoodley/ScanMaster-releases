// WIA 2.0 scanner implementation using late-binding COM (dynamic).
// No pre-generated interop DLL needed; works on any Windows 10+ system
// where wiaaut.dll is registered (it always is on Windows 10/11).
//
// ProgIDs used:
//   WIA.DeviceManager  — enumerates devices
//   WIA.DeviceInfo     — device metadata
//   WIA.Device         — connected scanner
//   WIA.Item           — scan item
//   WIA.ImageFile      — result image

using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Runtime.CompilerServices;
using System.Runtime.InteropServices;
using System.Threading;
using System.Threading.Tasks;

namespace ScanMaster.Core.Scanning;

public class Wia2Scanner : IScannerDevice
{
    // WIA DeviceInfo stored at construction; connection opened per-scan
    private readonly string _deviceId;
    public  string Name     { get; }
    public  string Protocol => "WIA2";
    public  bool   IsAvailable => true;

    public Wia2Scanner(string deviceId, string name)
    {
        _deviceId = deviceId;
        Name      = name;
    }

    // -----------------------------------------------------------------
    // Enumerate
    // -----------------------------------------------------------------

    public static IEnumerable<IScannerDevice> GetDevices()
    {
        dynamic? mgr = null;
        try
        {
            var type = Type.GetTypeFromProgID("WIA.DeviceManager")
                ?? throw new COMException("WIA.DeviceManager not registered");
            mgr = Activator.CreateInstance(type);
            if (mgr is null) yield break;

            var infos = (dynamic)mgr.DeviceInfos;
            for (int i = 1; i <= (int)infos.Count; i++)
            {
                dynamic info = infos[i];
                // DeviceType: 1 = scanner
                if ((int)info.Type != 1) continue;

                string id   = (string)info.DeviceID;
                string name = GetWiaProperty(info.Properties, "Name") ?? id;
                yield return new Wia2Scanner(id, name);
            }
        }
        finally
        {
            if (mgr is not null)
                Marshal.ReleaseComObject(mgr);
        }
    }

    // -----------------------------------------------------------------
    // Scan
    // -----------------------------------------------------------------

    public async Task<byte[]> ScanPageAsync(ScanOptions options, CancellationToken ct = default)
    {
        return await Task.Run(() => ScanSync(options), ct);
    }

    private byte[] ScanSync(ScanOptions options)
    {
        dynamic? mgr    = null;
        dynamic? device = null;
        try
        {
            var type = Type.GetTypeFromProgID("WIA.DeviceManager")!;
            mgr = Activator.CreateInstance(type)!;

            device = ((dynamic)mgr.DeviceInfos).Item(_deviceId)?.Connect()
                ?? throw new InvalidOperationException($"Cannot connect to scanner '{Name}'");

            // Find the flat-bed or ADF item (first WIA item of type Image)
            var item = GetScanItem(device);

            // Set DPI and color mode properties
            SetWiaProperty(item.Properties, "Horizontal Resolution", options.Dpi);
            SetWiaProperty(item.Properties, "Vertical Resolution",   options.Dpi);
            SetWiaProperty(item.Properties, "Current Intent",
                options.ColorMode == "bw" ? 4 : options.ColorMode == "gray" ? 2 : 1);

            // Perform transfer — returns WIA.ImageFile
            dynamic imgFile = ((dynamic)item).Transfer();

            // Save to temp file and read bytes
            var tmp = Path.GetTempFileName() + ".bmp";
            imgFile.SaveFile(tmp);
            var bytes = File.ReadAllBytes(tmp);
            File.Delete(tmp);
            return bytes;
        }
        finally
        {
            if (device is not null) Marshal.ReleaseComObject(device);
            if (mgr    is not null) Marshal.ReleaseComObject(mgr);
        }
    }

    public async IAsyncEnumerable<byte[]> ScanAdfAsync(ScanOptions options,
        [EnumeratorCancellation] CancellationToken ct = default)
    {
        // Feed pages until WIA throws "out of paper" error
        while (!ct.IsCancellationRequested)
        {
            byte[]? page = null;
            try { page = await ScanPageAsync(options, ct); }
            catch (COMException ex) when ((uint)ex.HResult == 0x80210003)
            {
                // WIA_ERROR_PAPER_EMPTY — ADF exhausted
                yield break;
            }
            if (page is not null) yield return page;
        }
    }

    // -----------------------------------------------------------------
    // Helpers
    // -----------------------------------------------------------------

    private static dynamic GetScanItem(dynamic device)
    {
        var items = (dynamic)device.Items;
        for (int i = 1; i <= (int)items.Count; i++)
        {
            dynamic item = items[i];
            // WIA item type flags: 0x10 = Image
            if (((int)item.ItemType & 0x10) != 0)
                return item;
        }
        // Fall back to first item
        return items[1];
    }

    private static string? GetWiaProperty(dynamic props, string name)
    {
        try
        {
            for (int i = 1; i <= (int)props.Count; i++)
            {
                dynamic prop = props[i];
                if ((string)prop.Name == name)
                    return prop.Value?.ToString();
            }
        }
        catch { /* ignore */ }
        return null;
    }

    private static void SetWiaProperty(dynamic props, string name, object value)
    {
        try
        {
            for (int i = 1; i <= (int)props.Count; i++)
            {
                dynamic prop = props[i];
                if ((string)prop.Name == name)
                { prop.Value = value; return; }
            }
        }
        catch { /* property not supported — silently ignore */ }
    }
}
