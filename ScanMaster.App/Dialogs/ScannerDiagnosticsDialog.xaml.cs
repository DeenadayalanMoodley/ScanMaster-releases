// ScannerDiagnosticsDialog - probes every scanner backend (WIA, eSCL via PnP,
// eSCL via mDNS, eSCL via subnet sweep, TWAIN, WinRT cameras), reports raw
// capabilities, and saves any discovered eSCL device into the preferences DB
// so it shows up in the regular Scan dialog.

using System;
using System.Collections.Generic;
using System.Collections.ObjectModel;
using System.IO;
using System.Linq;
using System.Threading;
using System.Threading.Tasks;
using System.Windows;
using System.Windows.Automation;
using System.Windows.Controls;
using System.Windows.Input;
using ScanMaster.Core.Logging;
using ScanMaster.Core.Preferences;
using ScanMaster.Core.Scanning;

namespace ScanMaster.App.Dialogs;

public partial class ScannerDiagnosticsDialog : Window
{
    private readonly PreferencesDb _prefs;
    private CancellationTokenSource? _cts;

    public ObservableCollection<DeviceRow> Devices { get; } = new();
    public ObservableCollection<CameraRow> Cameras { get; } = new();

    public ICommand CloseCommand { get; }

    public ScannerDiagnosticsDialog(PreferencesDb prefs)
    {
        _prefs = prefs;
        CloseCommand = new RelayCommand(_ => Close());
        InitializeComponent();
        HelpDialog.BindF1(this, "scanner_diagnostics");
        DeviceGrid.ItemsSource = Devices;
        CameraGrid.ItemsSource = Cameras;
        Loaded += (_, _) => UpdateBackendStatus();
    }

    private void UpdateBackendStatus()
    {
        StatusWia.Text   = "WIA: " + (Wia2Available() ? "OK" : "unavailable");
        StatusTwain.Text = "TWAIN: " + (TwainAvailable() ? "OK" : "unavailable");
        StatusEscl.Text  = "eSCL: HTTP client OK";
        StatusMdns.Text  = "mDNS: " + (EsclMdnsBrowser.CanBindMulticastPort() ? "OK" : "BLOCKED");
        StatusMedia.Text = "WinRT Media: " + (WinRtMediaAvailable() ? "OK" : "unavailable");
    }

    private static bool Wia2Available()
    {
        try
        {
            return Type.GetTypeFromProgID("WIA.DeviceManager") != null
                || Type.GetTypeFromProgID("WIA.DeviceManager2") != null;
        }
        catch { return false; }
    }
    private static bool TwainAvailable()
    {
        try
        {
            var ident = NTwain.Data.TWIdentity.CreateFromAssembly(
                NTwain.Data.DataGroups.Image,
                System.Reflection.Assembly.GetEntryAssembly() ?? typeof(ScannerDiagnosticsDialog).Assembly);
            _ = new NTwain.TwainSession(ident);
            return true;
        }
        catch { return false; }
    }
    private static bool WinRtMediaAvailable()
    {
        try { _ = Windows.Devices.Enumeration.DeviceClass.VideoCapture; return true; }
        catch { return false; }
    }

    private void BtnLocal_Click(object sender, RoutedEventArgs e)
        => RunProbe("Scan local", async ct => await ScanLocalAsync(ct));
    private void BtnMdns_Click(object sender, RoutedEventArgs e)
        => RunProbe("Browse network (mDNS)", async ct => await ScanMdnsAsync(ct));
    private void BtnSubnet_Click(object sender, RoutedEventArgs e)
        => RunProbe("Subnet sweep", async ct => await ScanSubnetAsync(ct));
    private void BtnCamera_Click(object sender, RoutedEventArgs e)
        => RunProbe("Probe cameras", async ct => await ProbeCamerasAsync(ct));
    private void BtnCancel_Click(object sender, RoutedEventArgs e)
        => _cts?.Cancel();

    private async void RunProbe(string title, Func<CancellationToken, Task> work)
    {
        SetProbeButtons(false);
        Progress.IsIndeterminate = true;
        _cts = new CancellationTokenSource();
        Log("=== " + title + " ===");
        try { await work(_cts.Token); }
        catch (OperationCanceledException) { Log("(cancelled)"); }
        catch (Exception ex) { Log("ERROR: " + ex.Message); AppLogger.Error("ScanDiag", ex, title); }
        finally
        {
            Progress.IsIndeterminate = false;
            SetProbeButtons(true);
            _cts?.Dispose(); _cts = null;
        }
    }

    private void SetProbeButtons(bool enabled)
    {
        BtnLocal.IsEnabled = BtnMdns.IsEnabled = BtnSubnet.IsEnabled = BtnCamera.IsEnabled = enabled;
        BtnCancel.IsEnabled = !enabled;
    }

    private async Task ScanLocalAsync(CancellationToken ct)
    {
        Log("Enumerating WIA...");
        var wia = await Task.Run(() => ScannerManager.GetDevices(_prefs, ScannerProtocol.WiaDefault), ct);
        foreach (var d in wia) AddDevice(d, "pnp");

        Log("Enumerating TWAIN...");
        try
        {
            var twain = await Task.Run(() => ScannerManager.GetDevices(ScannerProtocol.Twain), ct);
            foreach (var d in twain) AddDevice(d, "pnp");
        }
        catch (Exception ex) { Log("TWAIN failed: " + ex.Message); }

        Log("Enumerating eSCL (Windows PnP)...");
        var escl = await Task.Run(() => ScannerManager.GetDevices(ScannerProtocol.Escl), ct);
        foreach (var d in escl) AddDevice(d, "pnp");

        Log("Local probe complete: " + Devices.Count + " device(s) total.");
    }

    private async Task ScanMdnsAsync(CancellationToken ct)
    {
        var progress = new Progress<string>(Log);
        var hits = await EsclMdnsBrowser.BrowseAsync(TimeSpan.FromSeconds(8), progress, ct);
        foreach (var hit in hits) AddDiscovered(hit);
    }

    private async Task ScanSubnetAsync(CancellationToken ct)
    {
        var progress = new Progress<string>(Log);
        var hits = await EsclSubnetProbe.SweepAsync(TimeSpan.FromSeconds(2), progress, ct);
        foreach (var hit in hits) AddDiscovered(hit);
    }

    private async Task ProbeCamerasAsync(CancellationToken ct)
    {
        Cameras.Clear();
        var devices = await Windows.Devices.Enumeration.DeviceInformation
            .FindAllAsync(Windows.Devices.Enumeration.DeviceClass.VideoCapture);
        Log("Found " + devices.Count + " camera device(s).");
        foreach (var dev in devices)
        {
            string modes = "(could not query)";
            try
            {
                using var mc = new Windows.Media.Capture.MediaCapture();
                var settings = new Windows.Media.Capture.MediaCaptureInitializationSettings
                {
                    VideoDeviceId = dev.Id,
                    StreamingCaptureMode = Windows.Media.Capture.StreamingCaptureMode.Video,
                };
                await mc.InitializeAsync(settings);
                var profiles = mc.VideoDeviceController
                    .GetAvailableMediaStreamProperties(Windows.Media.Capture.MediaStreamType.VideoRecord)
                    .OfType<Windows.Media.MediaProperties.VideoEncodingProperties>()
                    .Select(p => p.Width + "x" + p.Height + " @ " +
                                 (p.FrameRate.Numerator / Math.Max(1u, p.FrameRate.Denominator)) + "fps " + p.Subtype)
                    .Distinct()
                    .Take(8);
                modes = string.Join(", ", profiles);
            }
            catch (Exception ex) { modes = "(busy or unauthorised) " + ex.Message; }
            Cameras.Add(new CameraRow { Name = dev.Name, DeviceId = dev.Id, Modes = modes });
            Log("  Camera " + dev.Name + ": " + modes);
        }
    }

    private void AddDevice(IScannerDevice d, string via)
    {
        if (Devices.Any(r => r.Name == d.Name && r.Protocol == d.Protocol)) return;
        Devices.Add(new DeviceRow
        {
            Name = d.Name, Protocol = d.Protocol, Endpoint = d.Name,
            DiscoveredVia = via, Capabilities = "(double-click to query)",
            IsSaved = false, Device = d,
        });
        Log("  + " + d.Protocol + ": " + d.Name);
    }

    private void AddDiscovered(DiscoveredEsclDevice hit)
    {
        if (Devices.Any(r => r.Endpoint == hit.BaseUri.ToString())) return;
        var device = new EsclScanner(hit.Name, hit.BaseUri);
        Devices.Add(new DeviceRow
        {
            Name = hit.Name, Protocol = "eSCL", Endpoint = hit.BaseUri.ToString(),
            DiscoveredVia = hit.Source, Capabilities = "(double-click to query)",
            IsSaved = false, Device = device,
        });
    }

    private async void DeviceGrid_DoubleClick(object sender, MouseButtonEventArgs e)
    {
        if (DeviceGrid.SelectedItem is DeviceRow row) await TestDeviceAsync(row);
    }

    // Enter key runs the connection test (keyboard alternative to double-click).
    private async void DeviceGrid_KeyDown(object sender, KeyEventArgs e)
    {
        if (e.Key == Key.Enter && DeviceGrid.SelectedItem is DeviceRow row)
        {
            e.Handled = true;
            await TestDeviceAsync(row);
        }
    }

    private async void MenuTest_Click(object sender, RoutedEventArgs e)
    {
        if (DeviceGrid.SelectedItem is DeviceRow row) await TestDeviceAsync(row);
    }

    private async Task TestDeviceAsync(DeviceRow row)
    {
        Log("[test] " + row.Protocol + " " + row.Name + ": connecting...");
        var (ok, msg) = await row.Device.TestConnectionAsync();
        Log("[test] -> " + (ok ? "OK" : "FAIL") + " - " + msg);
        if (ok)
        {
            try
            {
                var dpis = await row.Device.GetSupportedDpiValuesAsync();
                row.Capabilities = "DPI: " + string.Join(", ", dpis);
                Log("[test]   supported DPIs: " + row.Capabilities);
                RefreshGrid();
            }
            catch (Exception ex) { Log("[test] capability query failed: " + ex.Message); }
        }
        MessageBox.Show(msg, "Scanner test - " + row.Name,
            MessageBoxButton.OK, ok ? MessageBoxImage.Information : MessageBoxImage.Warning);
    }

    private void MenuSave_Click(object sender, RoutedEventArgs e)
    {
        if (DeviceGrid.SelectedItem is not DeviceRow row) return;
        if (row.Protocol != "eSCL")
        {
            MessageBox.Show("Only eSCL devices can be saved across sessions.");
            return;
        }
        var id = _prefs.UpsertSavedScanner(new SavedScannerRow(
            0, row.Name, row.Protocol, row.Endpoint, row.DiscoveredVia,
            DateTime.UtcNow.ToString("O"), false));
        row.IsSaved = true;
        RefreshGrid();
        Log("[save] " + row.Name + " saved to preferences (id=" + id + ").");
    }

    private void MenuRemove_Click(object sender, RoutedEventArgs e)
    {
        if (DeviceGrid.SelectedItem is not DeviceRow row) return;
        var matching = _prefs.GetSavedScanners()
            .FirstOrDefault(s => s.Protocol == row.Protocol && s.Endpoint == row.Endpoint);
        if (matching is null) { Log("[remove] " + row.Name + " was not saved."); return; }
        _prefs.DeleteSavedScanner(matching.Id);
        row.IsSaved = false;
        RefreshGrid();
        Log("[remove] " + row.Name + " removed from preferences.");
    }

    private void MenuCopyUrl_Click(object sender, RoutedEventArgs e)
    {
        if (DeviceGrid.SelectedItem is not DeviceRow row) return;
        try { Clipboard.SetText(row.Endpoint); Log("[copy] " + row.Endpoint + " copied to clipboard."); }
        catch (Exception ex) { Log("[copy] failed: " + ex.Message); }
    }

    private void RefreshGrid() => DeviceGrid.Items.Refresh();

    private void Log(string line)
    {
        var ts = DateTime.Now.ToString("HH:mm:ss.fff");
        Dispatcher.BeginInvoke(new Action(() =>
        {
            LogBox.AppendText(ts + " " + line + Environment.NewLine);
            LogBox.ScrollToEnd();
        }));
        AppLogger.Info("ScanDiag", line);
    }

    private void BtnCopyLog_Click(object sender, RoutedEventArgs e)
    {
        try { Clipboard.SetText(LogBox.Text); MessageBox.Show("Log copied to clipboard."); }
        catch (Exception ex) { MessageBox.Show("Copy failed: " + ex.Message); }
    }

    private void BtnSaveLog_Click(object sender, RoutedEventArgs e)
    {
        var dlg = new Microsoft.Win32.SaveFileDialog
        {
            FileName = "scanner-diagnostics-" + DateTime.Now.ToString("yyyyMMdd-HHmmss") + ".log",
            Filter = "Log files (*.log)|*.log|Text files (*.txt)|*.txt|All files (*.*)|*.*",
        };
        if (dlg.ShowDialog() == true)
        {
            File.WriteAllText(dlg.FileName, LogBox.Text);
            Log("Log saved to " + dlg.FileName);
        }
    }

    private void BtnClearLog_Click(object sender, RoutedEventArgs e) => LogBox.Clear();
    private void BtnClose_Click(object sender, RoutedEventArgs e) => Close();
}

public sealed class DeviceRow : System.ComponentModel.INotifyPropertyChanged
{
    public string Name { get; set; } = "";
    public string Protocol { get; set; } = "";
    public string Endpoint { get; set; } = "";
    public string DiscoveredVia { get; set; } = "";
    private string _capabilities = "";
    public string Capabilities
    {
        get => _capabilities;
        set { _capabilities = value; PropertyChanged?.Invoke(this, new(nameof(Capabilities))); }
    }
    private bool _saved;
    public bool IsSaved
    {
        get => _saved;
        set { _saved = value; PropertyChanged?.Invoke(this, new(nameof(IsSaved))); }
    }
    public IScannerDevice Device { get; set; } = null!;
    public event System.ComponentModel.PropertyChangedEventHandler? PropertyChanged;
}

public sealed class CameraRow
{
    public string Name { get; set; } = "";
    public string DeviceId { get; set; } = "";
    public string Modes { get; set; } = "";
}

file class RelayCommand : ICommand
{
    private readonly Action<object?> _exec;
    public RelayCommand(Action<object?> exec) => _exec = exec;
    public bool CanExecute(object? p) => true;
    public void Execute(object? p) => _exec(p);
    public event EventHandler? CanExecuteChanged;
}
