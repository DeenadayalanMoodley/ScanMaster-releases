using System;
using System.Collections.Generic;
using System.IO;
using System.Threading;
using System.Threading.Tasks;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Media.Imaging;
using ScanMaster.Core.Scanning;

namespace ScanMaster.App.Dialogs;

public partial class ScanDialog : Window
{
    private readonly IReadOnlyList<IScannerDevice> _devices;
    private CancellationTokenSource? _cts;

    /// <summary>Scanned page image bytes (PNG/TIFF); null if cancelled.</summary>
    public List<byte[]> ScannedPages { get; } = new();
    public bool RunOcr => OcrCheck.IsChecked == true;

    public ScanDialog(IReadOnlyList<IScannerDevice> devices)
    {
        _devices = devices;
        InitializeComponent();
        Loaded += OnLoaded;
        Closed += OnClosed;
    }

    private void OnLoaded(object sender, RoutedEventArgs e)
    {
        foreach (var d in _devices)
            DeviceCombo.Items.Add(new ComboBoxItem { Content = $"{d.Name} ({d.Protocol})", Tag = d });
        if (DeviceCombo.Items.Count > 0) DeviceCombo.SelectedIndex = 0;
        if (_devices.Count == 0)
        {
            StatusLabel.Text = "No scanner found. Connect a scanner and reopen this dialog.";
            ScanBtn.IsEnabled = false;
        }
    }

    private async void Scan_Click(object sender, RoutedEventArgs e)
    {
        if (DeviceCombo.SelectedItem is not ComboBoxItem { Tag: IScannerDevice device }) return;

        var dpi       = int.TryParse((DpiCombo.SelectedItem as ComboBoxItem)?.Tag as string, out var d) ? d : 300;
        var colour    = (ColourCombo.SelectedItem as ComboBoxItem)?.Tag as string ?? "color";
        var useAdf    = AdfCheck.IsChecked == true;
        var opts      = new ScanOptions { Dpi = dpi, ColorMode = colour, Duplex = false };

        ScanBtn.IsEnabled  = false;
        Progress.Visibility = Visibility.Visible;
        StatusLabel.Text   = "Scanning…";
        _cts               = new CancellationTokenSource();
        ScannedPages.Clear();

        try
        {
            if (useAdf)
            {
                await foreach (var page in device.ScanAdfAsync(opts, _cts.Token))
                {
                    ScannedPages.Add(page);
                    ShowPreview(page);
                    StatusLabel.Text = $"Scanned {ScannedPages.Count} page(s)…";
                }
            }
            else
            {
                var bytes = await device.ScanPageAsync(opts, _cts.Token);
                ScannedPages.Add(bytes);
                ShowPreview(bytes);
            }

            StatusLabel.Text = $"Done — {ScannedPages.Count} page(s) scanned.";
            DialogResult = ScannedPages.Count > 0;
        }
        catch (OperationCanceledException)
        {
            StatusLabel.Text = "Cancelled.";
        }
        catch (Exception ex)
        {
            StatusLabel.Text = $"Error: {ex.Message}";
            MessageBox.Show(ex.Message, "Scan Error", MessageBoxButton.OK, MessageBoxImage.Error);
        }
        finally
        {
            ScanBtn.IsEnabled   = true;
            Progress.Visibility = Visibility.Collapsed;
        }
    }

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
            PreviewImage.Source = bmp;
        }
        catch { }
    }

    private void OnClosed(object? sender, EventArgs e) => _cts?.Cancel();
}
