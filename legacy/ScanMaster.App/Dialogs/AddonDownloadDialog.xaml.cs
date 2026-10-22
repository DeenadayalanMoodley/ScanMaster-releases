using System;
using System.IO;
using System.Threading;
using System.Windows;
using System.Windows.Automation;
using ScanMaster.Core.Addons;

namespace ScanMaster.App.Dialogs;

/// <summary>
/// Modal progress dialog for downloading any Plugin Manager addon (see
/// AddonCatalog). Generalized from the original Supertonic-only dialog so
/// Preferences ▸ Speech can prompt for Kokoro's download too, without
/// duplicating this logic per engine.
/// On close: <see cref="DownloadSucceeded"/> is true if all files were fetched.
/// </summary>
public partial class AddonDownloadDialog : Window
{
    private readonly AddonDescriptor _addon;
    private CancellationTokenSource _cts = new();
    public bool DownloadSucceeded { get; private set; }

    public AddonDownloadDialog(string addonId)
    {
        InitializeComponent();
        _addon = AddonCatalog.Find(addonId) ?? throw new ArgumentException($"Unknown addon '{addonId}'.");
        Title = $"Downloading {_addon.DisplayName}";
        var sizeMb = _addon.EstimatedBytes / (1024.0 * 1024);
        IntroText.Text = $"Downloading {_addon.DisplayName} ({sizeMb:F0} MB)…";
        AutomationProperties.SetName(this, $"Downloading {_addon.DisplayName} dialog");
        Loaded += OnLoaded;
    }

    private async void OnLoaded(object sender, RoutedEventArgs e)
    {
        var progress = new Progress<AddonDownloadProgress>(p =>
        {
            FileLabel.Text    = $"[{p.FileIndex}/{p.TotalFiles}] {Path.GetFileName(p.FileName)}  ({p.FilePct:F0}%)";
            OverallBar.Value  = p.OverallPct;
            AutomationProperties.SetHelpText(OverallBar, $"{p.OverallPct:F0}% complete");
        });

        try
        {
            await AddonManager.InstallAsync(_addon, progress, _cts.Token);
            DownloadSucceeded = true;
            DialogResult = true;
        }
        catch (OperationCanceledException)
        {
            DownloadSucceeded = false;
            DialogResult = false;
        }
        catch (Exception ex)
        {
            MessageBox.Show(
                $"Download failed:\n{PluginManagerDialog.DescribeException(ex)}",
                $"{_addon.DisplayName} Download",
                MessageBoxButton.OK,
                MessageBoxImage.Error);
            DownloadSucceeded = false;
            DialogResult = false;
        }
    }

    private void Cancel_Click(object sender, RoutedEventArgs e)
    {
        _cts.Cancel();
        CancelBtn.IsEnabled = false;
        FileLabel.Text      = "Cancelling…";
    }
}
