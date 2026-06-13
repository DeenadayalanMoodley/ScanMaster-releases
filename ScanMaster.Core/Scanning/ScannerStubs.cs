// WIA 1.0 and TWAIN scanner implementations.
//
// Wia1Scanner: delegates to Wia2Scanner with "WIA.DeviceManager" ProgID (the
// WIA 1.0 automation layer, available on all supported Windows versions).
//
// TwainScanner: TWAIN scanning using NTwain library.
// TWAIN requires a Win32 message pump.  All TWAIN operations run on a
// dedicated STA thread with its own Dispatcher to pump messages.
// The TwainSession is created, used, and disposed entirely on that thread.

using System;
using System.Collections.Generic;
using System.Drawing;
using System.Drawing.Imaging;
using System.IO;
using System.Runtime.CompilerServices;
using System.Threading;
using System.Threading.Tasks;
using NTwain;
using NTwain.Data;
using ScanMaster.Core.Logging;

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
// TWAIN — uses NTwain library for scanner access
// ─────────────────────────────────────────────────────────────────────────────
public class TwainScanner : IScannerDevice
{
    private readonly string _sourceName;

    public string Name        { get; }
    public string Protocol    => "TWAIN";
    public bool   IsAvailable => true;

    public TwainScanner(string name)
    {
        Name        = name;
        _sourceName = name;
    }

    // ── App identity for TWAIN registration ─────────────────────────────────
    private static TWIdentity CreateAppId()
    {
        return TWIdentity.CreateFromAssembly(DataGroups.Image, typeof(TwainScanner).Assembly);
    }

    /// <summary>
    /// Ensure NTwain uses the legacy twain_32.dll if the newer twaindsm.dll
    /// is not installed.  Called once before any TWAIN session is created.
    /// </summary>
    private static bool _dsmChecked;
    private static void EnsureDsm()
    {
        if (_dsmChecked) return;
        _dsmChecked = true;

        var pi = PlatformInfo.Current;
        AppLogger.Info("Scan", "TWAIN DSM check: PreferNewDSM={0}, DsmExists={1}, ExpectedPath={2}",
            pi.PreferNewDSM, pi.DsmExists, pi.ExpectedDsmPath);

        // If the preferred (new) DSM doesn't exist, tell NTwain to use legacy twain_32.dll.
        // The interface IPlatformInfo declares PreferNewDSM as get/set, but PlatformInfo
        // may not expose the setter publicly — use the interface cast.
        if (!pi.DsmExists && pi.IsWindows)
        {
            AppLogger.Info("Scan", "twaindsm.dll not found, switching to legacy twain_32.dll.");
            try
            {
                ((IPlatformInfo)pi).PreferNewDSM = false;
                AppLogger.Info("Scan", "After switch: DsmExists={0}, ExpectedPath={1}",
                    pi.DsmExists, pi.ExpectedDsmPath);
            }
            catch (Exception ex)
            {
                AppLogger.Warn("Scan", "Could not switch DSM preference: {0}", ex.Message);
            }
        }

        if (!pi.DsmExists)
        {
            AppLogger.Warn("Scan", "No TWAIN DSM found — TWAIN scanning unavailable. " +
                "Install the TWAIN DSM from twain.org or a scanner vendor driver package.");
        }
    }

    // ── Enumerate TWAIN sources ─────────────────────────────────────────────
    public static IEnumerable<IScannerDevice> GetDevices()
    {
        EnsureDsm();

        // If no DSM is available, don't bother trying
        if (!PlatformInfo.Current.DsmExists)
        {
            AppLogger.Info("Scan", "TWAIN DSM not available — skipping enumeration.");
            return Array.Empty<IScannerDevice>();
        }

        var result = new List<IScannerDevice>();
        AppLogger.Info("Scan", "Enumerating TWAIN sources…");

        try
        {
            // TWAIN operations need an STA thread with a message pump
            RunOnStaWithPump(() =>
            {
                var session = new TwainSession(CreateAppId());
                session.Open();
                try
                {
                    foreach (var src in session.GetSources())
                    {
                        AppLogger.Info("Scan", "  TWAIN source: '{0}'", src.Name);
                        result.Add(new TwainScanner(src.Name));
                    }
                }
                finally
                {
                    session.Close();
                }
            }, timeoutMs: 10_000);
        }
        catch (Exception ex)
        {
            AppLogger.Warn("Scan", "TWAIN enumeration failed: {0}", ex.Message);
        }

        AppLogger.Info("Scan", "TWAIN enumeration complete: {0} source(s) found.", result.Count);
        return result;
    }

    // ── Test connection ─────────────────────────────────────────────────────
    public Task<(bool Ok, string Message)> TestConnectionAsync(CancellationToken ct = default)
    {
        return Task.Run(() =>
        {
            bool ok = false;
            string msg = "";

            try
            {
                RunOnStaWithPump(() =>
                {
                    var session = new TwainSession(CreateAppId());
                    session.Open();
                    try
                    {
                        var source = FindSource(session);
                        if (source is null)
                        {
                            msg = $"TWAIN source '{_sourceName}' not found.";
                            return;
                        }
                        var rc = source.Open();
                        if (rc == ReturnCode.Success)
                        {
                            ok  = true;
                            msg = "Connected — TWAIN source is ready.";
                            source.Close();
                        }
                        else
                        {
                            msg = $"Failed to open TWAIN source: {rc}";
                        }
                    }
                    finally
                    {
                        session.Close();
                    }
                }, timeoutMs: 20_000);
            }
            catch (Exception ex)
            {
                msg = $"TWAIN connection test failed: {ex.Message}";
            }

            return (ok, msg);
        }, ct);
    }

    // ── DPI values ──────────────────────────────────────────────────────────
    public Task<IReadOnlyList<int>> GetSupportedDpiValuesAsync(CancellationToken ct = default)
    {
        return Task.Run<IReadOnlyList<int>>(() =>
        {
            var dpis = new List<int>();

            try
            {
                RunOnStaWithPump(() =>
                {
                    var session = new TwainSession(CreateAppId());
                    session.Open();
                    try
                    {
                        var source = FindSource(session);
                        if (source is null) return;
                        if (source.Open() != ReturnCode.Success) return;
                        try
                        {
                            var xRes = source.Capabilities.ICapXResolution;
                            if (xRes.CanGet)
                            {
                                var values = xRes.GetValues();
                                if (values != null)
                                {
                                    foreach (var v in values)
                                    {
                                        if (v is TWFix32 fix)
                                        {
                                            int dpi = (int)fix;
                                            if (dpi > 0 && !dpis.Contains(dpi))
                                                dpis.Add(dpi);
                                        }
                                    }
                                }
                            }
                        }
                        catch (Exception ex)
                        {
                            AppLogger.Warn("Scan", "TWAIN DPI query error: {0}", ex.Message);
                        }
                        finally
                        {
                            source.Close();
                        }
                    }
                    finally
                    {
                        session.Close();
                    }
                }, timeoutMs: 15_000);
            }
            catch (Exception ex)
            {
                AppLogger.Warn("Scan", "TWAIN DPI enumeration failed: {0}", ex.Message);
            }

            if (dpis.Count == 0)
                dpis.AddRange(new[] { 75, 150, 200, 300, 600 });
            dpis.Sort();
            return dpis.AsReadOnly();
        }, ct);
    }

    // ── Single page scan ────────────────────────────────────────────────────
    public Task<byte[]> ScanPageAsync(ScanOptions options, CancellationToken ct = default)
    {
        return Task.Run(() =>
        {
            byte[]? imageBytes = null;
            string? error = null;

            RunOnStaWithPump(() =>
            {
                var session = new TwainSession(CreateAppId());
                session.Open();
                try
                {
                    var source = FindSource(session);
                    if (source is null)
                        throw new InvalidOperationException(
                            $"TWAIN source '{_sourceName}' not found.");

                    if (source.Open() != ReturnCode.Success)
                        throw new InvalidOperationException(
                            $"Failed to open TWAIN source '{_sourceName}'.");

                    try
                    {
                        // Configure scan settings
                        ConfigureSource(source, options);

                        // Set up transfer event handler
                        var tcs = new TaskCompletionSource<byte[]>();
                        var images = new List<byte[]>();

                        session.TransferReady += (s, e) =>
                        {
                            AppLogger.Info("Scan", "TWAIN: Transfer ready.");
                        };

                        session.DataTransferred += (s, e) =>
                        {
                            AppLogger.Info("Scan", "TWAIN: Data transferred.");
                            try
                            {
                                if (e.NativeData != IntPtr.Zero)
                                {
                                    var bmp = DibToBitmap(e.NativeData);
                                    if (bmp is not null)
                                    {
                                        using var ms = new MemoryStream();
                                        bmp.Save(ms, ImageFormat.Png);
                                        bmp.Dispose();
                                        images.Add(ms.ToArray());
                                    }
                                }
                            }
                            catch (Exception ex)
                            {
                                AppLogger.Error("Scan", ex, "TWAIN image conversion error");
                            }
                        };

                        session.TransferError += (s, e) =>
                        {
                            AppLogger.Error("Scan", "TWAIN transfer error: {0}", e.Exception?.Message ?? "unknown");
                            error = e.Exception?.Message ?? "TWAIN transfer error.";
                        };

                        session.SourceDisabled += (s, e) =>
                        {
                            AppLogger.Info("Scan", "TWAIN: Source disabled (transfer complete).");
                        };

                        // Enable source in transferOnly mode (no TWAIN UI)
                        var enableRc = source.Enable(SourceEnableMode.NoUI, false, IntPtr.Zero);
                        if (enableRc != ReturnCode.Success)
                        {
                            throw new InvalidOperationException(
                                $"Failed to enable TWAIN source: {enableRc}");
                        }

                        // Pump messages until transfer completes or timeout
                        var deadline = DateTime.UtcNow.AddSeconds(options.TimeoutSeconds);
                        while (session.State >= 5 && DateTime.UtcNow < deadline)
                        {
                            if (!PumpMessage())
                                Thread.Sleep(10);
                        }

                        if (images.Count > 0)
                            imageBytes = images[0];
                        else if (error is null)
                            error = "No image received from scanner.";
                    }
                    finally
                    {
                        source.Close();
                    }
                }
                finally
                {
                    session.Close();
                }
            }, timeoutMs: (options.TimeoutSeconds + 10) * 1000);

            if (imageBytes is not null)
                return imageBytes;

            throw new InvalidOperationException(
                error ?? "TWAIN scan failed — no image received.");
        }, ct);
    }

    // ── ADF multi-page scan ─────────────────────────────────────────────────
    public async IAsyncEnumerable<byte[]> ScanAdfAsync(ScanOptions options,
        [EnumeratorCancellation] CancellationToken ct = default)
    {
        // For TWAIN ADF, scan pages one at a time
        int pageCount = 0;
        while (!ct.IsCancellationRequested && pageCount < options.MaxAdfPages)
        {
            byte[]? page = null;
            try
            {
                page = await ScanPageAsync(options, ct);
            }
            catch
            {
                // Any error during ADF scanning means feeder is likely empty
                break;
            }

            if (page is null) break;
            yield return page;
            pageCount++;
        }
    }

    // ── Helpers ──────────────────────────────────────────────────────────────

    private DataSource? FindSource(TwainSession session)
    {
        foreach (var src in session.GetSources())
        {
            if (src.Name == _sourceName)
                return src;
        }
        return null;
    }

    private static void ConfigureSource(DataSource source, ScanOptions options)
    {
        try
        {
            // Resolution
            var xRes = source.Capabilities.ICapXResolution;
            if (xRes.CanSet)
                xRes.SetValue(new TWFix32 { Whole = (short)options.Dpi });

            var yRes = source.Capabilities.ICapYResolution;
            if (yRes.CanSet)
                yRes.SetValue(new TWFix32 { Whole = (short)options.Dpi });
        }
        catch (Exception ex)
        {
            AppLogger.Warn("Scan", "TWAIN: Could not set resolution: {0}", ex.Message);
        }

        try
        {
            // Pixel type (color mode)
            var pixType = source.Capabilities.ICapPixelType;
            if (pixType.CanSet)
            {
                var twainPixelType = options.ColorMode.ToLowerInvariant() switch
                {
                    "color"     => PixelType.RGB,
                    "bw"        => PixelType.BlackWhite,
                    "grayscale" => PixelType.Gray,
                    _           => PixelType.Gray,
                };
                pixType.SetValue(twainPixelType);
            }
        }
        catch (Exception ex)
        {
            AppLogger.Warn("Scan", "TWAIN: Could not set pixel type: {0}", ex.Message);
        }
    }

    /// <summary>
    /// Convert a Windows DIB (device-independent bitmap) pointer to a System.Drawing.Bitmap.
    /// TWAIN native transfer returns a handle to a DIB in memory.
    /// </summary>
    private static Bitmap? DibToBitmap(IntPtr dibPtr)
    {
        try
        {
            // The DIB starts with a BITMAPINFOHEADER
            // Use GDI+ to create a bitmap from the DIB data
            var bmp = new Bitmap(Image.FromHbitmap(IntPtr.Zero)); // placeholder

            // Better approach: use stream-based conversion
            // Write BMP file header + DIB data, then load as Bitmap
            int headerSize = System.Runtime.InteropServices.Marshal.ReadInt32(dibPtr, 0);
            int width      = System.Runtime.InteropServices.Marshal.ReadInt32(dibPtr, 4);
            int height     = System.Runtime.InteropServices.Marshal.ReadInt32(dibPtr, 8);
            short planes   = System.Runtime.InteropServices.Marshal.ReadInt16(dibPtr, 12);
            short bitCount = System.Runtime.InteropServices.Marshal.ReadInt16(dibPtr, 14);

            if (width <= 0 || height <= 0 || width > 20000 || Math.Abs(height) > 20000)
                return null;

            int colorTableSize = 0;
            if (bitCount <= 8)
                colorTableSize = (1 << bitCount) * 4; // RGBQUAD entries

            int imageSize = System.Runtime.InteropServices.Marshal.ReadInt32(dibPtr, 20);
            if (imageSize == 0)
            {
                int stride = ((width * bitCount + 31) / 32) * 4;
                imageSize = stride * Math.Abs(height);
            }

            int dibSize = headerSize + colorTableSize + imageSize;

            // Build a BMP file in memory: 14-byte file header + DIB
            int fileSize = 14 + dibSize;
            var fileData = new byte[fileSize];

            // BMP file header
            fileData[0] = (byte)'B';
            fileData[1] = (byte)'M';
            BitConverter.GetBytes(fileSize).CopyTo(fileData, 2);
            BitConverter.GetBytes(14 + headerSize + colorTableSize).CopyTo(fileData, 10);

            // Copy DIB data
            System.Runtime.InteropServices.Marshal.Copy(dibPtr, fileData, 14, dibSize);

            bmp.Dispose(); // dispose the placeholder

            using var ms = new MemoryStream(fileData);
            return new Bitmap(ms);
        }
        catch (Exception ex)
        {
            AppLogger.Warn("Scan", "DibToBitmap failed: {0}", ex.Message);
            return null;
        }
    }

    // ── STA thread with message pump ────────────────────────────────────────

    private static void RunOnStaWithPump(Action action, int timeoutMs = 30_000)
    {
        Exception? error = null;
        var done = new ManualResetEventSlim(false);

        var thread = new Thread(() =>
        {
            try
            {
                action();
            }
            catch (Exception ex) { error = ex; }
            finally { done.Set(); }
        });
        thread.SetApartmentState(ApartmentState.STA);
        thread.IsBackground = true;
        thread.Start();

        if (!done.Wait(timeoutMs))
            throw new TimeoutException($"TWAIN operation timed out after {timeoutMs / 1000}s.");

        if (error is not null)
            throw error;
    }

    /// <summary>
    /// Pump a single Win32 message. Returns true if a message was processed.
    /// </summary>
    private static bool PumpMessage()
    {
        if (PeekMessage(out var msg, IntPtr.Zero, 0, 0, 1)) // PM_REMOVE
        {
            TranslateMessage(ref msg);
            DispatchMessage(ref msg);
            return true;
        }
        return false;
    }

    // ── P/Invoke for message pump ───────────────────────────────────────────

    [System.Runtime.InteropServices.StructLayout(System.Runtime.InteropServices.LayoutKind.Sequential)]
    private struct MSG
    {
        public IntPtr hwnd;
        public uint   message;
        public IntPtr wParam;
        public IntPtr lParam;
        public uint   time;
        public int    pt_x;
        public int    pt_y;
    }

    [System.Runtime.InteropServices.DllImport("user32.dll")]
    private static extern bool PeekMessage(out MSG lpMsg, IntPtr hWnd,
        uint wMsgFilterMin, uint wMsgFilterMax, uint wRemoveMsg);

    [System.Runtime.InteropServices.DllImport("user32.dll")]
    private static extern bool TranslateMessage(ref MSG lpMsg);

    [System.Runtime.InteropServices.DllImport("user32.dll")]
    private static extern IntPtr DispatchMessage(ref MSG lpMsg);
}
