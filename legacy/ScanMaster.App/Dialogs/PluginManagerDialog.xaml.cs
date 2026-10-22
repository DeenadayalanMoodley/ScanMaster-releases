// Plugin Manager — generic install/remove UI for downloadable addons
// (AddonCatalog / AddonManager in ScanMaster.Core). Supertonic is the first
// fully-functional entry (converted from a bundled installer component to
// an on-demand download in v2.16.0); Kokoro and Piper are listed but
// disabled until their engines are wired up in a future release. New
// addons only need a catalog entry — this dialog needs no changes to
// support them, per the "must be expandable" design goal.

using System;
using System.Collections.ObjectModel;
using System.ComponentModel;
using System.Threading;
using System.Windows;
using ScanMaster.App.Controls;
using ScanMaster.Core.Addons;

namespace ScanMaster.App.Dialogs;

public sealed class AddonRow : INotifyPropertyChanged
{
    public AddonDescriptor Addon { get; }
    private AddonStatus _status;
    public AddonStatus Status
    {
        get => _status;
        set { _status = value; PropertyChanged?.Invoke(this, new(nameof(Status))); }
    }

    public AddonRow(AddonDescriptor addon, AddonStatus status)
    {
        Addon  = addon;
        _status = status;
    }

    public event PropertyChangedEventHandler? PropertyChanged;

    public string SizeText => Addon.EstimatedBytes <= 0
        ? "—"
        : $"{Addon.EstimatedBytes / (1024.0 * 1024):F0} MB";

    public string StatusText => Status switch
    {
        AddonStatus.Installed    => "Installed",
        AddonStatus.Available    => "Available",
        AddonStatus.Downloading  => "Downloading…",
        AddonStatus.Error        => "Error",
        AddonStatus.NotAvailable => "Not available yet",
        _                        => "",
    };
}

public partial class PluginManagerDialog : Window
{
    private readonly ObservableCollection<AddonRow> _rows = new();
    private NativeListView<AddonRow> _list = null!;
    private CancellationTokenSource? _cts;

    public PluginManagerDialog()
    {
        InitializeComponent();
        HelpDialog.BindF1(this, "speech_settings");

        _list = new NativeListView<AddonRow>(
            host: AddonListHost,
            source: _rows,
            columns: new (string, int)[]
            {
                ("Name",   220),
                ("Size",   80),
                ("Status", 140),
            },
            rowText: r => new[] { r.Addon.DisplayName, r.SizeText, r.StatusText },
            accessibleName: "Available addons");

        _list.SelectionChanged += _ => UpdateButtons();

        foreach (var addon in AddonCatalog.All)
            _rows.Add(new AddonRow(addon, AddonManager.GetStatus(addon)));

        if (_rows.Count > 0) _list.SelectedIndex = 0;
        UpdateButtons();

        Loaded += (_, _) => AddonListHost.Focus();
    }

    private AddonRow? Selected => _list.GetSelected() is { Count: > 0 } sel ? sel[0] : null;

    private void UpdateButtons()
    {
        var row = Selected;
        DetailText.Text = row is null ? "" : DescribeRow(row);

        bool downloading = row?.Status == AddonStatus.Downloading;
        InstallButton.IsEnabled = row is not null && row.Status == AddonStatus.Available && !downloading;
        RemoveButton.IsEnabled  = row is not null && row.Status == AddonStatus.Installed && !downloading;
        CancelButton.IsEnabled  = downloading;
    }

    private static string DescribeRow(AddonRow row)
    {
        var text = row.Addon.Description;
        if (!string.IsNullOrEmpty(row.Addon.LicenseNote))
            text += "\n\n" + row.Addon.LicenseNote;
        return text;
    }

    private async void Install_Click(object sender, RoutedEventArgs e)
    {
        var row = Selected;
        if (row is null || row.Status != AddonStatus.Available) return;

        row.Status = AddonStatus.Downloading;
        _list.Refresh(row);
        UpdateButtons();
        ProgressPanel.Visibility = Visibility.Visible;
        ProgressLabel.Text = "Starting…";
        ProgressBar.Value = 0;

        _cts = new CancellationTokenSource();
        var progress = new Progress<AddonDownloadProgress>(p =>
        {
            ProgressLabel.Text = $"[{p.FileIndex}/{p.TotalFiles}] {p.FileName} ({p.FilePct:F0}%)";
            ProgressBar.Value = p.OverallPct;
        });

        try
        {
            await AddonManager.InstallAsync(row.Addon, progress, _cts.Token);
            row.Status = AddonStatus.Installed;
            DetailText.Text = $"{row.Addon.DisplayName} installed. Restart speech engine " +
                               "selection in Preferences ▸ Speech to use it.";
        }
        catch (OperationCanceledException)
        {
            row.Status = AddonManager.GetStatus(row.Addon);
        }
        catch (Exception ex)
        {
            row.Status = AddonStatus.Error;
            MessageBox.Show(this, $"Download failed:\n{DescribeException(ex)}", "Plugin Manager",
                MessageBoxButton.OK, MessageBoxImage.Error);
        }
        finally
        {
            _cts = null;
            ProgressPanel.Visibility = Visibility.Collapsed;
            _list.Refresh(row);
            UpdateButtons();
        }
    }

    private void Remove_Click(object sender, RoutedEventArgs e)
    {
        var row = Selected;
        if (row is null || row.Status != AddonStatus.Installed) return;

        var result = MessageBox.Show(this,
            $"Remove {row.Addon.DisplayName}? You can download it again later.",
            "Plugin Manager", MessageBoxButton.YesNo, MessageBoxImage.Question);
        if (result != MessageBoxResult.Yes) return;

        try
        {
            AddonManager.Remove(row.Addon);
            row.Status = AddonManager.GetStatus(row.Addon);
        }
        catch (Exception ex)
        {
            MessageBox.Show(this, $"Could not remove files:\n{ex.Message}", "Plugin Manager",
                MessageBoxButton.OK, MessageBoxImage.Error);
        }
        finally
        {
            _list.Refresh(row);
            UpdateButtons();
        }
    }

    private void CancelDownload_Click(object sender, RoutedEventArgs e) => _cts?.Cancel();

    /// <summary>Walks the full exception chain so SSL/TLS failures — which
    /// .NET reports as a generic "The SSL connection could not be
    /// established, see inner exception." with the actually-useful reason
    /// buried one or two levels down — show something a user (or a support
    /// request) can act on, plus a pointed hint for that specific case.</summary>
    internal static string DescribeException(Exception ex)
    {
        var messages = new System.Collections.Generic.List<string>();
        var cur = ex;
        while (cur is not null)
        {
            if (messages.Count == 0 || cur.Message != messages[^1])
                messages.Add(cur.Message);
            cur = cur.InnerException;
        }
        var text = string.Join("\n→ ", messages);

        bool looksLikeTls = ex is System.Net.Http.HttpRequestException ||
            messages.Exists(m => m.Contains("SSL", StringComparison.OrdinalIgnoreCase) ||
                                  m.Contains("TLS", StringComparison.OrdinalIgnoreCase));
        if (looksLikeTls)
            text += "\n\nThis usually means something between this PC and the download " +
                    "server is interfering with the secure connection — a corporate firewall, " +
                    "antivirus HTTPS scanning, an out-of-date Windows certificate store, or a " +
                    "blocked/filtered site. Try opening the download URL in a web browser on " +
                    "this machine to see if it's reachable at all.";
        return text;
    }
}
