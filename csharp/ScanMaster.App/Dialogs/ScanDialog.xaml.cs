using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Threading;
using System.Threading.Tasks;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Media.Imaging;
using System.Windows.Threading;
using ScanMaster.Core.Ocr;
using ScanMaster.Core.Scanning;

namespace ScanMaster.App.Dialogs;

public partial class ScanDialog : Window
{
    // ── State machine ─────────────────────────────────────────────────────────
    private enum ScanState { Idle, Scanning, Paused }
    private ScanState _state = ScanState.Idle;

    private readonly List<ScannedPage> _pages = new();
    private CancellationTokenSource? _cts;
    private DispatcherTimer? _countdown;
    private int _countdownSecs;

    // ── Public results ────────────────────────────────────────────────────────
    public IReadOnlyList<ScannedPage> ScannedPages    => _pages.AsReadOnly();
    public string InsertPosition { get; private set; } = "after";
    public bool   NewDocument    { get; private set; }
    public string OperationType  { get; private set; } = "scan-ocr"; // scan|scan-ocr|ocr

    // ── Constructor ───────────────────────────────────────────────────────────

    public ScanDialog(ScanDefaults? defaults = null)
    {
        InitializeComponent();
        Loaded += (_, _) => OnLoaded(defaults);
        Closed += (_, _) => Cleanup();
    }

    private async void OnLoaded(ScanDefaults? defaults)
    {
        ApplyDefaults(defaults);
        await RefreshDevicesAsync();
    }

    private void ApplyDefaults(ScanDefaults? d)
    {
        if (d is null) return;

        SelectComboByTag(DriverCombo, d.Driver);

        // DPI
        foreach (RadioButton rb in FindDpiRadios())
            if (rb.Tag as string == d.Dpi.ToString())
            { rb.IsChecked = true; break; }

        // Colour mode
        foreach (RadioButton rb in FindColourRadios())
            if (rb.Tag as string == d.ColorMode)
            { rb.IsChecked = true; break; }

        // Scan mode
        foreach (RadioButton rb in FindModeRadios())
            if (rb.Tag as string == d.ScanMode)
            { rb.IsChecked = true; break; }

        BackgroundCheck.IsChecked = d.Background;
    }

    // ── Device enumeration ────────────────────────────────────────────────────

    private async Task RefreshDevicesAsync()
    {
        var protocol = SelectedProtocol();
        DeviceCombo.Items.Clear();
        DeviceCombo.IsEnabled = false;
        SetStatus("Looking for scanners…");
        ShowProgress(true);

        try
        {
            var devices = await Task.Run(() => ScannerManager.GetDevices(protocol));
            foreach (var d in devices)
                DeviceCombo.Items.Add(new ComboBoxItem
                {
                    Content = $"{d.Name} ({d.Protocol})",
                    Tag     = d,
                });

            if (DeviceCombo.Items.Count > 0)
            {
                DeviceCombo.SelectedIndex = 0;
                DeviceCombo.IsEnabled = true;
                SetStatus($"{DeviceCombo.Items.Count} scanner(s) found.");
            }
            else
            {
                SetStatus("No scanners found. Connect a scanner and click Refresh.");
                ScanBtn.IsEnabled = false;
            }
        }
        catch (Exception ex)
        {
            SetStatus($"Error enumerating scanners: {ex.Message}");
        }
        finally
        {
            ShowProgress(false);
        }
    }

    private async void Refresh_Click(object sender, RoutedEventArgs e)
    {
        ScanBtn.IsEnabled = true;
        await RefreshDevicesAsync();
    }

    // ── Test connection ───────────────────────────────────────────────────────

    private async void Test_Click(object sender, RoutedEventArgs e)
    {
        var device = SelectedDevice();
        if (device is null) { SetStatus("Select a scanner first."); return; }

        SetStatus("Testing connection…");
        ShowProgress(true);
        try
        {
            using var cts = new CancellationTokenSource(TimeSpan.FromSeconds(35));
            var (ok, msg) = await device.TestConnectionAsync(cts.Token);
            SetStatus(ok ? $"✓ {msg}" : $"✗ {msg}");
        }
        catch (Exception ex) { SetStatus($"Connection test failed: {ex.Message}"); }
        finally { ShowProgress(false); }
    }

    // ── Scan button ───────────────────────────────────────────────────────────

    private async void Scan_Click(object sender, RoutedEventArgs e)
    {
        if (_state == ScanState.Scanning) return;

        var device = SelectedDevice();
        if (device is null && !IsRecognizeOnly())
        { SetStatus("Select a scanner device first."); return; }

        if (IsRecognizeOnly())
        {
            // Recognize Only: just close with result flag — caller runs OCR runner
            OperationType = "ocr";
            DialogResult  = true;
            return;
        }

        _pages.Clear();
        _cts   = new CancellationTokenSource();
        _state = ScanState.Scanning;

        var opts = BuildOptions();

        SetButtonState(scanning: true);
        SetStatus("Scanning…");
        ShowProgress(true);

        OperationType = IsScanAndOcr() ? "scan-ocr" : "scan";

        try
        {
            var mode = SelectedScanMode();
            switch (mode)
            {
                case "single":
                    await DoScanSingleAsync(device!, opts);
                    InsertPosition = SelectedInsertPosition();
                    NewDocument    = DestNew.IsChecked == true;
                    if (_pages.Count > 0) DialogResult = true;
                    break;

                case "adf":
                    await DoScanAdfAsync(device!, opts);
                    if (_pages.Count > 0)
                    {
                        InsertPosition = SelectedInsertPosition();
                        NewDocument    = DestNew.IsChecked == true;
                        DialogResult   = true;
                    }
                    break;

                case "manual":
                    await DoScanManualFirstAsync(device!, opts);
                    // Wait for user to click Done — don't set DialogResult yet
                    break;

                case "timed":
                    StartTimedScan(device!, opts);
                    break;
            }
        }
        catch (OperationCanceledException)
        {
            SetStatus("Scan cancelled.");
        }
        catch (Exception ex)
        {
            SetStatus($"Scan error: {ex.Message}");
            MessageBox.Show(ex.Message, "Scan Error", MessageBoxButton.OK, MessageBoxImage.Error);
        }
        finally
        {
            if (_state == ScanState.Scanning)
            {
                _state = ScanState.Idle;
                SetButtonState(scanning: false);
                ShowProgress(false);
            }
        }
    }

    // ── Scan modes ────────────────────────────────────────────────────────────

    private async Task DoScanSingleAsync(IScannerDevice device, ScanOptions opts)
    {
        var bytes = await device.ScanPageAsync(opts, _cts!.Token);
        var page  = await OcrPageAsync(bytes, opts);
        _pages.Add(page);
        ShowPreview(bytes);
        SetStatus($"Done — 1 page scanned.");
    }

    private async Task DoScanAdfAsync(IScannerDevice device, ScanOptions opts)
    {
        await foreach (var bytes in device.ScanAdfAsync(opts, _cts!.Token))
        {
            var page = await OcrPageAsync(bytes, opts);
            _pages.Add(page);
            ShowPreview(bytes);
            PageCountLabel.Text = $"Page {_pages.Count}";
            SetStatus($"ADF — {_pages.Count} page(s) scanned…");
        }
        SetStatus($"ADF complete — {_pages.Count} page(s) scanned.");
        PageCountLabel.Text = $"{_pages.Count} page(s)";
    }

    private async Task DoScanManualFirstAsync(IScannerDevice device, ScanOptions opts)
    {
        var bytes = await device.ScanPageAsync(opts, _cts!.Token);
        var page  = await OcrPageAsync(bytes, opts);
        _pages.Add(page);
        ShowPreview(bytes);
        PageCountLabel.Text = $"{_pages.Count} page(s)";
        SetStatus($"{_pages.Count} page(s) scanned. Click 'Scan Next Page' or 'Done'.");

        _state = ScanState.Paused;
        SetButtonState(scanning: false);
        ShowProgress(false);
        ScanNextBtn.Visibility = Visibility.Visible;
        DoneBtn.Visibility     = Visibility.Visible;
        ScanBtn.IsEnabled      = false;
    }

    private async void ScanNext_Click(object sender, RoutedEventArgs e)
    {
        var device = SelectedDevice();
        if (device is null) return;
        if (_cts is null || _cts.IsCancellationRequested)
            _cts = new CancellationTokenSource();

        _state = ScanState.Scanning;
        SetButtonState(scanning: true);
        ShowProgress(true);
        ScanNextBtn.IsEnabled = false;
        DoneBtn.IsEnabled     = false;

        try
        {
            var opts  = BuildOptions();
            var bytes = await device.ScanPageAsync(opts, _cts.Token);
            var page  = await OcrPageAsync(bytes, opts);
            _pages.Add(page);
            ShowPreview(bytes);
            PageCountLabel.Text = $"{_pages.Count} page(s)";
            SetStatus($"{_pages.Count} page(s) scanned. Click 'Scan Next Page' or 'Done'.");
        }
        catch (OperationCanceledException) { SetStatus("Cancelled."); }
        catch (Exception ex)
        {
            SetStatus($"Scan error: {ex.Message}");
            MessageBox.Show(ex.Message, "Scan Error", MessageBoxButton.OK, MessageBoxImage.Error);
        }
        finally
        {
            _state = ScanState.Paused;
            ShowProgress(false);
            ScanNextBtn.IsEnabled = true;
            DoneBtn.IsEnabled     = true;
        }
    }

    private void StartTimedScan(IScannerDevice device, ScanOptions opts)
    {
        if (!int.TryParse(TimedSeconds.Text.Trim(), out int secs) || secs < 1)
            secs = 10;
        _countdownSecs = secs;

        // Trigger first scan immediately then schedule repeats
        _ = DoScanTimedPageAsync(device, opts);
    }

    private async Task DoScanTimedPageAsync(IScannerDevice device, ScanOptions opts)
    {
        try
        {
            var bytes = await device.ScanPageAsync(opts, _cts!.Token);
            var page  = await OcrPageAsync(bytes, opts);
            _pages.Add(page);
            ShowPreview(bytes);
            PageCountLabel.Text = $"{_pages.Count} page(s)";

            // Start countdown for next page
            int remaining = _countdownSecs;
            SetStatus($"Page {_pages.Count} scanned. Next in {remaining}s…");
            ShowProgress(false);

            _countdown = new DispatcherTimer { Interval = TimeSpan.FromSeconds(1) };
            _countdown.Tick += (_, _) =>
            {
                remaining--;
                if (remaining > 0)
                {
                    SetStatus($"Page {_pages.Count} scanned. Next in {remaining}s…");
                }
                else
                {
                    _countdown?.Stop();
                    _countdown = null;
                    ShowProgress(true);
                    SetStatus("Scanning…");
                    _ = DoScanTimedPageAsync(device, opts);
                }
            };
            _countdown.Start();
        }
        catch (OperationCanceledException)
        {
            _countdown?.Stop();
            SetStatus($"Timed scan stopped — {_pages.Count} page(s) scanned.");
            _state = ScanState.Idle;
            SetButtonState(scanning: false);
            ShowProgress(false);
            if (_pages.Count > 0)
            {
                DoneBtn.Visibility = Visibility.Visible;
                ScanBtn.IsEnabled  = false;
            }
        }
        catch (Exception ex)
        {
            _countdown?.Stop();
            SetStatus($"Scan error: {ex.Message}");
            _state = ScanState.Idle;
            SetButtonState(scanning: false);
            ShowProgress(false);
        }
    }

    // ── Done / Cancel ─────────────────────────────────────────────────────────

    private void Done_Click(object sender, RoutedEventArgs e)
    {
        InsertPosition = SelectedInsertPosition();
        NewDocument    = DestNew.IsChecked == true;
        DialogResult   = _pages.Count > 0;
    }

    private void Cancel_Click(object sender, RoutedEventArgs e)
    {
        if (_state == ScanState.Scanning)
        {
            _cts?.Cancel();
            _countdown?.Stop();
            CancelBtn.Content = "Cancelling…";
            CancelBtn.IsEnabled = false;
        }
        else
        {
            DialogResult = false;
        }
    }

    // ── OCR ───────────────────────────────────────────────────────────────────

    private async Task<ScannedPage> OcrPageAsync(byte[] bytes, ScanOptions opts)
    {
        if (!IsScanAndOcr()) return new ScannedPage(bytes);
        try
        {
            var engine   = OcrDispatcher.GetEngine(SelectedOcrEngine());
            var language = OcrLangBox.Text.Trim();
            if (string.IsNullOrEmpty(language)) language = "en";
            var result = await engine.RecognizeAsync(bytes, language);
            return new ScannedPage(bytes, result.Text);
        }
        catch { return new ScannedPage(bytes); }
    }

    // ── UI helpers ────────────────────────────────────────────────────────────

    private void ShowPreview(byte[] bytes)
    {
        try
        {
            using var ms  = new MemoryStream(bytes);
            var bmp = new BitmapImage();
            bmp.BeginInit();
            bmp.StreamSource = ms;
            bmp.CacheOption  = BitmapCacheOption.OnLoad;
            bmp.EndInit();
            bmp.Freeze();
            PreviewImage.Source = bmp;
            PreviewLabel.Visibility = Visibility.Collapsed;
        }
        catch { }
    }

    private void SetStatus(string text)
    {
        StatusLabel.Text = text;
    }

    private void ShowProgress(bool show)
    {
        ProgressBar.Visibility = show ? Visibility.Visible : Visibility.Collapsed;
    }

    private void SetButtonState(bool scanning)
    {
        ScanBtn.IsEnabled    = !scanning;
        CancelBtn.Content    = scanning ? "Cancel Scan" : "Cancel";
        CancelBtn.IsEnabled  = true;
    }

    // ── Mode / driver change handlers ─────────────────────────────────────────

    private async void Driver_SelectionChanged(object sender, SelectionChangedEventArgs e)
    {
        if (!IsLoaded) return;
        ScanBtn.IsEnabled = true;
        await RefreshDevicesAsync();
    }

    private void OpType_Changed(object sender, RoutedEventArgs e)
    {
        if (!IsLoaded) return;
        bool showOcr = !IsRecognizeOnly() && !IsScanOnly();
        OcrGroup.Visibility    = showOcr ? Visibility.Visible : Visibility.Collapsed;
        InsertGroup.Visibility = IsRecognizeOnly() ? Visibility.Collapsed : Visibility.Visible;
        ResGroup.Visibility    = IsRecognizeOnly() ? Visibility.Collapsed : Visibility.Visible;
        ScanBtn.Content        = IsRecognizeOnly() ? "_Recognize…" : "_Scan";
    }

    private void Mode_Changed(object sender, RoutedEventArgs e)
    {
        if (!IsLoaded) return;
        // Reset manual/timed UI state
        ScanNextBtn.Visibility = Visibility.Collapsed;
        DoneBtn.Visibility     = Visibility.Collapsed;
    }

    private void Cleanup()
    {
        _cts?.Cancel();
        _cts?.Dispose();
        _countdown?.Stop();
    }

    // ── Helpers to read control values ────────────────────────────────────────

    private IScannerDevice? SelectedDevice()
        => (DeviceCombo.SelectedItem as ComboBoxItem)?.Tag as IScannerDevice;

    private ScannerProtocol SelectedProtocol()
    {
        var tag = (DriverCombo.SelectedItem as ComboBoxItem)?.Tag as string ?? "wia-default";
        return ScannerManager.ParseProtocol(tag);
    }

    private string SelectedScanMode()
        => FindModeRadios().FirstOrDefault(r => r.IsChecked == true)?.Tag as string ?? "single";

    private string SelectedInsertPosition()
    {
        var panels = InsertGroup.Content as StackPanel;
        if (panels is null) return "after";
        foreach (RadioButton rb in panels.Children.OfType<RadioButton>())
            if (rb.IsChecked == true) return rb.Tag as string ?? "after";
        return "after";
    }

    private string SelectedOcrEngine()
        => (OcrEngineCombo.SelectedItem as ComboBoxItem)?.Tag as string ?? "windows";

    private bool IsRecognizeOnly() => OpOcr.IsChecked == true;
    private bool IsScanOnly()      => OpScan.IsChecked == true;
    private bool IsScanAndOcr()    => OpScanOcr.IsChecked == true;

    private ScanOptions BuildOptions()
    {
        var dpi = FindDpiRadios()
            .Where(r => r.IsChecked == true)
            .Select(r => int.TryParse(r.Tag as string, out int v) ? v : 300)
            .FirstOrDefault(300);

        var colour = FindColourRadios()
            .Where(r => r.IsChecked == true)
            .Select(r => r.Tag as string ?? "grayscale")
            .FirstOrDefault("grayscale");

        return new ScanOptions
        {
            Dpi       = dpi,
            ColorMode = colour,
        };
    }

    private IEnumerable<RadioButton> FindDpiRadios()
        => (FindName("ResGroup") as GroupBox)?.Content is StackPanel sp
            ? sp.Children.OfType<RadioButton>()
            : Enumerable.Empty<RadioButton>();

    private IEnumerable<RadioButton> FindColourRadios()
    {
        // Walk visual tree for GroupBox with "Colour Mode" header
        foreach (var gb in GetDescendants<GroupBox>(this))
            if (gb.Header?.ToString() == "Colour Mode" && gb.Content is StackPanel sp)
                return sp.Children.OfType<RadioButton>();
        return Enumerable.Empty<RadioButton>();
    }

    private IEnumerable<RadioButton> FindModeRadios()
    {
        foreach (var gb in GetDescendants<GroupBox>(this))
            if (gb.Header?.ToString() == "Scan Mode" && gb.Content is StackPanel sp)
                return sp.Children.OfType<RadioButton>()
                    .Concat(sp.Children.OfType<StackPanel>()
                        .SelectMany(s => s.Children.OfType<RadioButton>()));
        return Enumerable.Empty<RadioButton>();
    }

    private static void SelectComboByTag(ComboBox combo, string tag)
    {
        foreach (ComboBoxItem item in combo.Items)
            if (item.Tag as string == tag)
            { combo.SelectedItem = item; return; }
    }

    private static IEnumerable<T> GetDescendants<T>(DependencyObject parent) where T : DependencyObject
    {
        if (parent is null) yield break;
        var queue = new Queue<DependencyObject>();
        queue.Enqueue(parent);
        while (queue.Count > 0)
        {
            var current = queue.Dequeue();
            int count = System.Windows.Media.VisualTreeHelper.GetChildrenCount(current);
            for (int i = 0; i < count; i++)
            {
                var child = System.Windows.Media.VisualTreeHelper.GetChild(current, i);
                if (child is T t) yield return t;
                queue.Enqueue(child);
            }
        }
    }
}
