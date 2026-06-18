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
using ScanMaster.Core.Ai;
using ScanMaster.Core.Logging;
using ScanMaster.Core.Ocr;
using ScanMaster.Core.Preferences;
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

    // Preferred DPI — remembered across device switches so the user's choice sticks
    private int _preferredDpi = 300;

    // ── Public results ────────────────────────────────────────────────────────
    public IReadOnlyList<ScannedPage> ScannedPages    => _pages.AsReadOnly();
    public string InsertPosition { get; private set; } = "after";
    public bool   NewDocument    { get; private set; }
    public string OperationType  { get; private set; } = "scan-ocr"; // scan|scan-ocr|ocr

    // AI flags + Markdown/alt-text outputs (read by MainWindow after dialog OK).
    public bool AiProofread       => AiProofreadCheck?.IsChecked == true;
    public bool AiPreserveLayout  => AiLayoutCheck?.IsChecked    == true;
    public bool AiDescribeImages  => AiDescribeCheck?.IsChecked  == true;
    public IReadOnlyList<string?> PageMarkdowns => _pageMarkdowns.AsReadOnly();
    public IReadOnlyList<IReadOnlyList<string>?> PageImageAlts => _pageImageAlts.AsReadOnly();
    private readonly List<string?> _pageMarkdowns = new();
    private readonly List<IReadOnlyList<string>?> _pageImageAlts = new();

    private readonly PreferencesDb? _prefs;
    private readonly OcrProofreader? _proofreader;

    // ── Constructor ───────────────────────────────────────────────────────────

    public ScanDialog(ScanDefaults? defaults = null,
        PreferencesDb? prefs = null,
        OcrProofreader? proofreader = null)
    {
        _prefs       = prefs;
        _proofreader = proofreader;
        InitializeComponent();
        Loaded += (_, _) => OnLoaded(defaults);
        Closed += (_, _) => Cleanup();
    }

    private async void OnLoaded(ScanDefaults? defaults)
    {
        PopulateOcrLanguages(SelectedOcrEngine());
        ApplyDefaults(defaults);
        ApplyAiDefaults();
        SyncOperationVisibility();
        await RefreshDevicesAsync();
        OperationCombo.Focus();
    }

    private void ApplyAiDefaults()
    {
        if (_prefs is null) return;
        bool aiOn = _prefs.GetSettingBool("prefs.ai_enabled", false);
        AiProofreadCheck.IsChecked = aiOn && _prefs.GetSettingBool("prefs.ai_proofread_ocr_default", false);
        AiLayoutCheck.IsChecked    = aiOn && _prefs.GetSettingBool("prefs.ai_preserve_layout_default", false);
        AiDescribeCheck.IsChecked  = aiOn && _prefs.GetSettingBool("prefs.ai_describe_images_default", false);
        AiProofreadCheck.IsEnabled = aiOn;
        AiLayoutCheck.IsEnabled    = aiOn;
        AiDescribeCheck.IsEnabled  = aiOn;
        AiHint.Text = aiOn
            ? "AI assistance uses your configured provider in Preferences → AI."
            : "Enable AI in Preferences → AI to use these options.";
    }

    private void ApplyDefaults(ScanDefaults? d)
    {
        if (d is null) return;

        SelectComboByTag(DriverCombo,    d.Driver);
        SelectComboByTag(OperationCombo, d.Operation);
        SelectComboByTag(ColourCombo,    d.ColorMode);
        SelectComboByTag(OcrEngineCombo, d.OcrEngine);
        if (!SelectComboByTag(OcrLangCombo, d.OcrLang))
            OcrLangCombo.Text = d.OcrLang;

        _preferredDpi = d.Dpi;

        SelectComboByTag(ScanModeCombo, d.ScanMode);

        SelectComboByTag(InsertCombo, d.InsertPos);

        // Destination
        SelectComboByTag(DestCombo, d.NewDocument ? "new" : "current");

        BackgroundCheck.IsChecked = d.Background;
    }

    // ── Device enumeration ────────────────────────────────────────────────────

    private async Task RefreshDevicesAsync()
    {
        var protocol = SelectedProtocol();
        DeviceCombo.Items.Clear();
        DeviceCombo.IsEnabled = false;
        ResetDpiCombo();
        SetStatus("Looking for scanners…");
        ShowProgress(true);

        try
        {
            AppLogger.Info("Scan", "RefreshDevices: protocol={0}", protocol);
            var devices = await Task.Run(() => ScannerManager.GetDevices(protocol));
            AppLogger.Info("Scan", "RefreshDevices: got {0} device(s)", devices.Count);
            foreach (var d in devices)
            {
                AppLogger.Info("Scan", "  Device: '{0}' Protocol={1}", d.Name, d.Protocol);
                DeviceCombo.Items.Add(new ComboBoxItem
                {
                    Content = $"{d.Name} ({d.Protocol})",
                    Tag     = d,
                });
            }

            if (DeviceCombo.Items.Count > 0)
            {
                DeviceCombo.IsEnabled = true;
                DeviceCombo.SelectedIndex = 0;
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
            AppLogger.Error("Scan", ex, "Error enumerating scanners");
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

    // ── DPI capability query ──────────────────────────────────────────────────

    private void ResetDpiCombo()
    {
        DpiCombo.Items.Clear();
        DpiCombo.Items.Add(new ComboBoxItem { Content = "300 DPI", Tag = 300 });
        DpiCombo.SelectedIndex = 0;
    }

    private async Task PopulateDpiComboAsync(IScannerDevice device)
    {
        DpiCombo.IsEnabled = false;
        DpiCombo.Items.Clear();
        DpiCombo.Items.Add(new ComboBoxItem { Content = "Querying…", Tag = 0 });
        DpiCombo.SelectedIndex = 0;

        IReadOnlyList<int> dpis;
        try
        {
            using var cts = new CancellationTokenSource(TimeSpan.FromSeconds(20));
            dpis = await device.GetSupportedDpiValuesAsync(cts.Token);
        }
        catch
        {
            dpis = new[] { 75, 150, 200, 300, 600 };
        }

        DpiCombo.Items.Clear();
        int selectIdx = 0;
        for (int i = 0; i < dpis.Count; i++)
        {
            var dpi = dpis[i];
            DpiCombo.Items.Add(new ComboBoxItem { Content = $"{dpi} DPI", Tag = dpi });
            if (dpi == _preferredDpi) selectIdx = i;
        }

        // If preferred DPI wasn't in the list, pick the closest value
        if (dpis.Count > 0 && (DpiCombo.SelectedIndex < 0 || selectIdx == 0))
        {
            selectIdx = 0;
            int closest = int.MaxValue;
            for (int i = 0; i < dpis.Count; i++)
            {
                int diff = Math.Abs(dpis[i] - _preferredDpi);
                if (diff < closest) { closest = diff; selectIdx = i; }
            }
        }

        DpiCombo.SelectedIndex = selectIdx;
        DpiCombo.IsEnabled = true;
    }

    // Track DPI selection changes so _preferredDpi stays in sync
    private void DpiCombo_SelectionChanged(object sender, SelectionChangedEventArgs e)
    {
        if (DpiCombo.SelectedItem is ComboBoxItem { Tag: int dpi } && dpi > 0)
            _preferredDpi = dpi;
    }

    // ── Test connection ───────────────────────────────────────────────────────

    private async void Test_Click(object sender, RoutedEventArgs e)
    {
        var device = SelectedDevice();
        if (device is null) { SetStatus("Select a scanner first."); return; }

        TestBtn.IsEnabled = false;
        ScanBtn.IsEnabled = false;
        SetStatus("Testing connection — contacting scanner…");
        ShowProgress(true);

        // Show elapsed time so the user knows it's working
        int elapsed = 0;
        var timer = new DispatcherTimer { Interval = TimeSpan.FromSeconds(1) };
        timer.Tick += (_, _) =>
        {
            elapsed++;
            if (elapsed < 5)
                SetStatus("Testing connection — contacting scanner…");
            else if (elapsed < 20)
                SetStatus($"Testing connection — waiting for scanner to respond ({elapsed}s)…");
            else
                SetStatus($"Testing connection — scanner may be asleep, still trying ({elapsed}s)…");
        };
        timer.Start();

        try
        {
            using var cts = new CancellationTokenSource(TimeSpan.FromSeconds(90));
            var (ok, msg) = await device.TestConnectionAsync(cts.Token);
            SetStatus(ok ? $"✓ {msg}" : $"✗ {msg}");
        }
        catch (TimeoutException) { SetStatus("✗ Connection test timed out — scanner did not respond."); }
        catch (OperationCanceledException) { SetStatus("✗ Connection test cancelled."); }
        catch (Exception ex) { SetStatus($"✗ Connection test failed: {ex.Message}"); }
        finally
        {
            timer.Stop();
            ShowProgress(false);
            TestBtn.IsEnabled = true;
            ScanBtn.IsEnabled = true;
        }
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
            OperationType = "ocr";
            DialogResult  = true;
            return;
        }

        _pages.Clear();
        _cts   = new CancellationTokenSource();
        _state = ScanState.Scanning;

        var opts = BuildOptions();

        TestBtn.IsEnabled = false;
        SetButtonState(scanning: true);
        SetStatus("Scanning — connecting to scanner…");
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
                    NewDocument    = IsNewDocument();
                    if (_pages.Count > 0) DialogResult = true;
                    break;

                case "adf":
                    await DoScanAdfAsync(device!, opts);
                    if (_pages.Count > 0)
                    {
                        InsertPosition = SelectedInsertPosition();
                        NewDocument    = IsNewDocument();
                        DialogResult   = true;
                    }
                    break;

                case "manual":
                    await DoScanManualFirstAsync(device!, opts);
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
            TestBtn.IsEnabled = true;
        }
    }

    // ── Scan modes ────────────────────────────────────────────────────────────

    private async Task DoScanSingleAsync(IScannerDevice device, ScanOptions opts)
    {
        var bytes = await device.ScanPageAsync(opts, _cts!.Token);
        var page  = await OcrPageAsync(bytes, opts);
        _pages.Add(page);
        ShowPreview(bytes);
        SetStatus("Done — 1 page scanned.");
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

            int remaining = _countdownSecs;
            SetStatus($"Page {_pages.Count} scanned. Next in {remaining}s…");
            ShowProgress(false);

            _countdown = new DispatcherTimer { Interval = TimeSpan.FromSeconds(1) };
            _countdown.Tick += (_, _) =>
            {
                remaining--;
                if (remaining > 0)
                    SetStatus($"Page {_pages.Count} scanned. Next in {remaining}s…");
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
        NewDocument    = IsNewDocument();
        DialogResult   = _pages.Count > 0;
    }

    private void Cancel_Click(object sender, RoutedEventArgs e)
    {
        if (_state == ScanState.Scanning)
        {
            _cts?.Cancel();
            _countdown?.Stop();
            CancelBtn.Content   = "Cancelling…";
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
        if (!IsScanAndOcr())
        {
            _pageMarkdowns.Add(null);
            _pageImageAlts.Add(null);
            return new ScannedPage(bytes);
        }
        try
        {
            var engine = _prefs is not null
                ? OcrDispatcher.GetEngine(SelectedOcrEngine(), _prefs)
                : OcrDispatcher.GetEngine(SelectedOcrEngine());
            var language = SelectedOcrLanguage();
            if (string.IsNullOrEmpty(language)) language = "en";

            var result = await engine.RecognizeAsync(bytes, language);
            var text     = result.Text;
            string?  markdown = null;
            IReadOnlyList<string>? alts = null;

            // Cloud OCR engines that emit Markdown (Mistral OCR, Datalab, Doctly,
            // Tensorlake) pass it through here as the page text — preserve it so
            // layout-aware insertion can route through MarkdownImporter.
            if (engine.Name is "Mistral OCR" or "Datalab (Marker)" or "Doctly.ai" or "Tensorlake")
                markdown = text;

            if (_proofreader is not null && (AiProofread || AiPreserveLayout || AiDescribeImages))
            {
                var prevStatus = StatusLabel.Text;
                StatusLabel.Text = AiDescribeImages ? "Calling AI… (proofread + image descriptions)" : "Calling AI proofread…";
                try
                {
                    var payload = new OcrPagePayload(text, markdown, PageImage: bytes);
                    var options = new ProofreadOptions(
                        FixErrors:      AiProofread,
                        PreserveLayout: AiPreserveLayout,
                        DescribeImages: AiDescribeImages,
                        Language:       language);
                    var r = await _proofreader.ProofreadAsync(payload, options);
                    text     = r.Text;
                    markdown = r.Markdown ?? markdown;
                    alts     = r.ImageAlts;
                }
                catch (Exception ex) { AppLogger.Warn("AI", "Proofread failed: {0}", ex.Message); }
                finally { StatusLabel.Text = prevStatus; }
            }

            _pageMarkdowns.Add(markdown);
            _pageImageAlts.Add(alts);
            return new ScannedPage(bytes, text);
        }
        catch
        {
            _pageMarkdowns.Add(null);
            _pageImageAlts.Add(null);
            return new ScannedPage(bytes);
        }
    }

    // ── UI helpers ────────────────────────────────────────────────────────────

    private void ShowPreview(byte[] bytes)
    {
        try
        {
            using var ms = new MemoryStream(bytes);
            var bmp = new BitmapImage();
            bmp.BeginInit();
            bmp.StreamSource = ms;
            bmp.CacheOption  = BitmapCacheOption.OnLoad;
            bmp.EndInit();
            bmp.Freeze();
            PreviewImage.Source     = bmp;
            PreviewLabel.Visibility = Visibility.Collapsed;
        }
        catch { }
    }

    private void SetStatus(string text)          => StatusLabel.Text = text;
    private void ShowProgress(bool show)
        => ProgressBar.Visibility = show ? Visibility.Visible : Visibility.Collapsed;

    private void SetButtonState(bool scanning)
    {
        ScanBtn.IsEnabled   = !scanning;
        CancelBtn.Content   = scanning ? "Cancel Scan" : "Cancel";
        CancelBtn.IsEnabled = true;
    }

    // ── Event handlers ────────────────────────────────────────────────────────

    private async void Driver_SelectionChanged(object sender, SelectionChangedEventArgs e)
    {
        if (!IsLoaded) return;
        ScanBtn.IsEnabled = true;
        await RefreshDevicesAsync();
    }

    private async void Device_SelectionChanged(object sender, SelectionChangedEventArgs e)
    {
        if (!IsLoaded) return;
        var device = SelectedDevice();
        if (device is not null)
            await PopulateDpiComboAsync(device);
        else
            ResetDpiCombo();
    }

    private void OpType_Changed(object sender, SelectionChangedEventArgs e)
    {
        if (!IsLoaded) return;
        SyncOperationVisibility();
    }

    private void SyncOperationVisibility()
    {
        OcrGroup.Visibility    = IsScanOnly()      ? Visibility.Collapsed : Visibility.Visible;
        InsertGroup.Visibility = IsRecognizeOnly() ? Visibility.Collapsed : Visibility.Visible;
        ResGroup.Visibility    = IsRecognizeOnly() ? Visibility.Collapsed : Visibility.Visible;
        ScanBtn.Content        = IsRecognizeOnly() ? "_Recognize…"        : "_Scan";
    }

    private void OcrEngine_Changed(object sender, SelectionChangedEventArgs e)
    {
        if (!IsLoaded) return;
        PopulateOcrLanguages(SelectedOcrEngine());
    }

    private void Mode_Changed(object sender, SelectionChangedEventArgs e)
    {
        if (!IsLoaded) return;
        ScanNextBtn.Visibility = Visibility.Collapsed;
        DoneBtn.Visibility     = Visibility.Collapsed;
        TimedPanel.Visibility  = SelectedScanMode() == "timed"
            ? Visibility.Visible : Visibility.Collapsed;
    }

    private void Cleanup()
    {
        _cts?.Cancel();
        _cts?.Dispose();
        _countdown?.Stop();
    }

    // ── Control value readers ─────────────────────────────────────────────────

    private IScannerDevice? SelectedDevice()
        => (DeviceCombo.SelectedItem as ComboBoxItem)?.Tag as IScannerDevice;

    private ScannerProtocol SelectedProtocol()
    {
        var tag = (DriverCombo.SelectedItem as ComboBoxItem)?.Tag as string ?? "wia-default";
        return ScannerManager.ParseProtocol(tag);
    }

    private string SelectedScanMode()
        => (ScanModeCombo.SelectedItem as ComboBoxItem)?.Tag as string ?? "single";

    private string SelectedInsertPosition()
        => (InsertCombo.SelectedItem as ComboBoxItem)?.Tag as string ?? "after";

    private bool IsNewDocument()
        => (DestCombo.SelectedItem as ComboBoxItem)?.Tag as string == "new";

    private string SelectedOcrEngine()
        => (OcrEngineCombo.SelectedItem as ComboBoxItem)?.Tag as string ?? "windows";

    private string SelectedOperation()
        => (OperationCombo.SelectedItem as ComboBoxItem)?.Tag as string ?? "scan-ocr";

    private bool IsRecognizeOnly() => SelectedOperation() == "ocr";
    private bool IsScanOnly()      => SelectedOperation() == "scan";
    private bool IsScanAndOcr()    => SelectedOperation() == "scan-ocr";

    private ScanOptions BuildOptions()
    {
        var dpi    = DpiCombo.SelectedItem is ComboBoxItem { Tag: int d } && d > 0 ? d : _preferredDpi;
        var colour = (ColourCombo.SelectedItem as ComboBoxItem)?.Tag as string ?? "grayscale";
        return new ScanOptions { Dpi = dpi, ColorMode = colour };
    }

    // ── OCR language data ─────────────────────────────────────────────────────

    // ── OCR language population (dynamic — from installed packs) ─────────────

    private void PopulateOcrLanguages(string engine)
    {
        var prev  = SelectedOcrLanguage();
        var packs = new ScanMaster.Core.Ocr.LanguagePackManager().GetInstalledPacks(engine);

        OcrLangCombo.Items.Clear();
        foreach (var pack in packs)
            OcrLangCombo.Items.Add(new ComboBoxItem
                { Content = pack.DisplayName, Tag = pack.Code });

        // Fallback: preserve typed code when no packs are installed
        if (OcrLangCombo.Items.Count == 0 && !string.IsNullOrEmpty(prev))
            OcrLangCombo.Items.Add(new ComboBoxItem { Content = prev, Tag = prev });

        if (!SelectComboByTag(OcrLangCombo, prev) && OcrLangCombo.Items.Count > 0)
            OcrLangCombo.SelectedIndex = 0;

        if (OcrLangHint is not null)
            OcrLangHint.Visibility = packs.Count < 2 ? Visibility.Visible : Visibility.Collapsed;
    }

    private string SelectedOcrLanguage()
    {
        if (OcrLangCombo?.SelectedItem is ComboBoxItem { Tag: string tag })
            return tag;
        var text = OcrLangCombo?.Text.Trim() ?? "";
        return string.IsNullOrEmpty(text) ? "en" : text;
    }

    private static bool SelectComboByTag(ComboBox combo, string tag)
    {
        foreach (ComboBoxItem item in combo.Items)
            if (item.Tag as string == tag)
            { combo.SelectedItem = item; return true; }
        return false;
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
