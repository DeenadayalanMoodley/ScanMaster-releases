using System;
using System.Collections.Generic;
using System.ComponentModel;
using System.Diagnostics;
using System.Linq;
using System.Runtime.CompilerServices;
using System.Threading;
using System.Threading.Tasks;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Input;
using ScanMaster.Core.Ocr;

namespace ScanMaster.App.Dialogs;

// ── Per-row view model ────────────────────────────────────────────────────

public class LanguagePackViewModel : INotifyPropertyChanged
{
    public string Engine      { get; init; } = "";
    public string Code        { get; init; } = "";
    public string DisplayName { get; init; } = "";

    private LanguagePackStatus _status;
    public LanguagePackStatus Status
    {
        get => _status;
        set
        {
            _status = value;
            Fire(); Fire(nameof(StatusText)); Fire(nameof(LabelText));
            Fire(nameof(IsAvailable)); Fire(nameof(IsInstalled));
            Fire(nameof(IsNotInstalled)); Fire(nameof(IsDownloading));
        }
    }

    private double _progress;
    public double Progress
    {
        get => _progress;
        set { _progress = value; Fire(); Fire(nameof(StatusText)); Fire(nameof(LabelText)); }
    }

    private bool _isChecked;
    public bool IsChecked
    {
        get => _isChecked;
        set { _isChecked = value; Fire(); }
    }

    // Full label shown inside each ListBox CheckBox item.
    // Includes name, code and current status so screen readers read everything.
    public string LabelText => $"{DisplayName} ({Code})  —  {StatusText}";

    public string StatusText => Status switch
    {
        LanguagePackStatus.Installed   => "✓ Installed",
        LanguagePackStatus.Downloading => $"Downloading {Progress:P0}",
        LanguagePackStatus.Error       => "Error",
        _                              => "Available",
    };

    public bool IsAvailable    => Status == LanguagePackStatus.Available || Status == LanguagePackStatus.Error;
    public bool IsInstalled    => Status == LanguagePackStatus.Installed;
    public bool IsNotInstalled => Status != LanguagePackStatus.Installed;
    public bool IsDownloading  => Status == LanguagePackStatus.Downloading;

    public event PropertyChangedEventHandler? PropertyChanged;
    private void Fire([CallerMemberName] string? n = null)
        => PropertyChanged?.Invoke(this, new PropertyChangedEventArgs(n));
}

// ── Dialog ────────────────────────────────────────────────────────────────

public partial class LanguagePacksDialog : Window
{
    private readonly LanguagePackManager _mgr = new();
    private CancellationTokenSource      _cts = new();

    public LanguagePacksDialog()
    {
        InitializeComponent();

        // Space key on a focused ListBox item toggles its checkbox without
        // requiring the user to Tab inside the item template first.
        TessList.PreviewKeyDown   += ToggleCheckOnSpace;
        PaddleList.PreviewKeyDown += ToggleCheckOnSpace;

        Loaded  += async (_, _) => await RefreshAllAsync();
        Closing += (_, _) => _cts.Cancel();
    }

    // ── Space-key toggle ──────────────────────────────────────────────────

    private static void ToggleCheckOnSpace(object sender, KeyEventArgs e)
    {
        if (e.Key == Key.Space
            && sender is ListBox lb
            && lb.SelectedItem is LanguagePackViewModel vm)
        {
            vm.IsChecked = !vm.IsChecked;
            e.Handled = true;   // prevent ListBox from also toggling selection
        }
    }

    // ── Initial load ─────────────────────────────────────────────────────

    private async Task RefreshAllAsync()
    {
        RefreshWindows();
        await RefreshTesseractAsync();
        RefreshPaddle();
    }

    // ── Windows OCR ──────────────────────────────────────────────────────

    private void RefreshWindows()
    {
        WinList.Items.Clear();
        foreach (var p in _mgr.GetWindowsPacks())
            WinList.Items.Add(new LanguagePackViewModel
            {
                Engine = p.Engine, Code = p.Code,
                DisplayName = p.DisplayName, Status = p.Status,
            });
    }

    private void WinRefresh_Click(object s, RoutedEventArgs e) => RefreshWindows();

    // Single button — opens Windows language settings so the user can install packs.
    private void WinOpenSettings_Click(object s, RoutedEventArgs e)
        => Process.Start(new ProcessStartInfo(LanguagePackManager.WindowsSettingsUri)
           { UseShellExecute = true });

    // ── Tesseract ─────────────────────────────────────────────────────────

    private async Task RefreshTesseractAsync()
    {
        SetTessButtons(false);
        ShowProgress(true, "Fetching Tesseract language list from GitHub…");
        TessList.Items.Clear();
        try
        {
            var packs = await _mgr.GetTesseractPacksAsync(_cts.Token);
            foreach (var p in packs)
                AddTessItem(new LanguagePackViewModel
                {
                    Engine      = p.Engine,
                    Code        = p.Code,
                    DisplayName = p.DisplayName,
                    Status      = p.Status,
                });
            ShowProgress(false, $"{TessList.Items.Count} language(s) listed.");
        }
        catch (OperationCanceledException) { ShowProgress(false, "Cancelled."); }
        catch (Exception ex)               { ShowProgress(false, $"Could not fetch list: {ex.Message}"); }
        TessRefreshBtn.IsEnabled = true;
        UpdateTessDownloadButtons();
    }

    private async void TessRefresh_Click(object s, RoutedEventArgs e)
        => await RefreshTesseractAsync();

    // Downloads every item the user has checked (that is still available/errored).
    private async void TessDownloadChecked_Click(object s, RoutedEventArgs e)
    {
        var vms = TessList.Items.Cast<LanguagePackViewModel>()
                          .Where(vm => vm.IsChecked && vm.IsAvailable)
                          .ToList();
        if (vms.Count == 0)
        {
            ShowProgress(false, "No checked languages available to download.");
            return;
        }
        SetTessButtons(false);
        foreach (var vm in vms)
            await DownloadTesseractAsync(vm);
        TessRefreshBtn.IsEnabled = true;
        UpdateTessDownloadButtons();
    }

    // Downloads every available language regardless of checked state.
    private async void TessDownAll_Click(object s, RoutedEventArgs e)
    {
        var vms = TessList.Items.Cast<LanguagePackViewModel>()
                          .Where(vm => vm.IsAvailable)
                          .ToList();
        SetTessButtons(false);
        foreach (var vm in vms)
            await DownloadTesseractAsync(vm);
        TessRefreshBtn.IsEnabled = true;
        UpdateTessDownloadButtons();
    }

    private async Task DownloadTesseractAsync(LanguagePackViewModel vm)
    {
        vm.Status   = LanguagePackStatus.Downloading;
        vm.Progress = 0;
        var progress = new Progress<double>(v =>
            Dispatcher.Invoke(() => { vm.Progress = v; UpdateStatus(vm); }));
        try
        {
            await _mgr.DownloadTesseractPackAsync(vm.Code, progress, _cts.Token);
            vm.Status    = LanguagePackStatus.Installed;
            vm.IsChecked = false;
            ShowProgress(false, $"Downloaded: {vm.DisplayName}");
        }
        catch (OperationCanceledException) { vm.Status = LanguagePackStatus.Available; ShowProgress(false, "Cancelled."); }
        catch (Exception ex)               { vm.Status = LanguagePackStatus.Error;     ShowProgress(false, $"Download failed: {ex.Message}"); }
    }

    // Adds a VM to the Tesseract list and subscribes it so button state
    // updates immediately whenever IsChecked or Status changes.
    private void AddTessItem(LanguagePackViewModel vm)
    {
        vm.PropertyChanged += (_, _) => UpdateTessDownloadButtons();
        TessList.Items.Add(vm);
    }

    // Download All — enabled when any item is available (not all installed).
    // Download Checked — enabled when at least one checked item is available.
    private void UpdateTessDownloadButtons()
    {
        var items = TessList.Items.Cast<LanguagePackViewModel>().ToList();
        TessDownAllBtn.IsEnabled     = items.Any(vm => vm.IsAvailable);
        TessDownCheckedBtn.IsEnabled = items.Any(vm => vm.IsChecked && vm.IsAvailable);
    }

    private void SetTessButtons(bool enabled)
    {
        TessRefreshBtn.IsEnabled     = enabled;
        TessDownCheckedBtn.IsEnabled = enabled;
        TessDownAllBtn.IsEnabled     = enabled;
    }

    // ── PaddleOCR ─────────────────────────────────────────────────────────

    private void RefreshPaddle()
    {
        PaddleList.Items.Clear();
        foreach (var p in _mgr.GetPaddlePacks())
            AddPaddleItem(new LanguagePackViewModel
            {
                Engine      = p.Engine,
                Code        = p.Code,
                DisplayName = p.DisplayName,
                Status      = p.Status,
            });
        UpdatePaddleDownloadButtons();
    }

    // Downloads every item the user has checked (that is still available/errored).
    private async void PaddleDownloadChecked_Click(object s, RoutedEventArgs e)
    {
        var vms = PaddleList.Items.Cast<LanguagePackViewModel>()
                            .Where(vm => vm.IsChecked && vm.IsAvailable)
                            .ToList();
        if (vms.Count == 0)
        {
            ShowProgress(false, "No checked models available to download.");
            return;
        }
        SetPaddleButtons(false);
        foreach (var vm in vms)
            await DownloadPaddleAsync(vm);
        UpdatePaddleDownloadButtons();
    }

    // Downloads every available model regardless of checked state.
    private async void PaddleDownAll_Click(object s, RoutedEventArgs e)
    {
        var vms = PaddleList.Items.Cast<LanguagePackViewModel>()
                            .Where(vm => vm.IsAvailable)
                            .ToList();
        SetPaddleButtons(false);
        foreach (var vm in vms)
            await DownloadPaddleAsync(vm);
        UpdatePaddleDownloadButtons();
    }

    private async Task DownloadPaddleAsync(LanguagePackViewModel vm)
    {
        vm.Status   = LanguagePackStatus.Downloading;
        vm.Progress = 0;
        var progress = new Progress<double>(v =>
            Dispatcher.Invoke(() => { vm.Progress = v; UpdateStatus(vm); }));
        try
        {
            await _mgr.DownloadPaddlePackAsync(vm.Code, progress, _cts.Token);
            vm.Status    = LanguagePackStatus.Installed;
            vm.IsChecked = false;
            ShowProgress(false, $"Downloaded: {vm.DisplayName}");
        }
        catch (OperationCanceledException) { vm.Status = LanguagePackStatus.Available; ShowProgress(false, "Cancelled."); }
        catch (Exception ex)               { vm.Status = LanguagePackStatus.Error;     ShowProgress(false, $"Download failed: {ex.Message}"); }
    }

    // Adds a VM to the PaddleOCR list and subscribes it so button state
    // updates immediately whenever IsChecked or Status changes.
    private void AddPaddleItem(LanguagePackViewModel vm)
    {
        vm.PropertyChanged += (_, _) => UpdatePaddleDownloadButtons();
        PaddleList.Items.Add(vm);
    }

    private void UpdatePaddleDownloadButtons()
    {
        var items = PaddleList.Items.Cast<LanguagePackViewModel>().ToList();
        PaddleDownAllBtn.IsEnabled     = items.Any(vm => vm.IsAvailable);
        PaddleDownCheckedBtn.IsEnabled = items.Any(vm => vm.IsChecked && vm.IsAvailable);
    }

    private void SetPaddleButtons(bool enabled)
    {
        PaddleDownCheckedBtn.IsEnabled = enabled;
        PaddleDownAllBtn.IsEnabled     = enabled;
    }

    // ── Helpers ───────────────────────────────────────────────────────────

    private void ShowProgress(bool show, string? status = null)
    {
        OverallProgress.Visibility = show ? Visibility.Visible : Visibility.Collapsed;
        if (status is not null) StatusLabel.Text = status;
    }

    private void UpdateStatus(LanguagePackViewModel vm)
    {
        if (vm.IsDownloading)
            StatusLabel.Text = $"Downloading {vm.DisplayName}… {vm.Progress:P0}";
    }

    private void Close_Click(object s, RoutedEventArgs e) => Close();
}
