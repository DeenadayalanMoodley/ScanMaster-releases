using System;
using System.Threading;
using System.Windows;
using System.Windows.Automation;
using ScanMaster.Core.Speech;

namespace ScanMaster.App.Dialogs;

/// <summary>
/// Modal progress dialog for downloading Supertonic ONNX model assets.
/// On close: <see cref="DownloadSucceeded"/> is true if all files were fetched.
/// </summary>
public partial class SupertonicDownloadDialog : Window
{
    private CancellationTokenSource _cts = new();
    public bool DownloadSucceeded { get; private set; }

    public SupertonicDownloadDialog()
    {
        InitializeComponent();
        Loaded += OnLoaded;
    }

    private async void OnLoaded(object sender, RoutedEventArgs e)
    {
        var progress = new Progress<SupertonicDownloadProgress>(p =>
        {
            FileLabel.Text    = $"[{p.FileIndex}/{p.TotalFiles}] {p.FileName}  ({p.FilePct:F0}%)";
            OverallBar.Value  = p.OverallPct;
            AutomationProperties.SetHelpText(OverallBar, $"{p.OverallPct:F0}% complete");
        });

        try
        {
            await SupertonicModelDownloader.DownloadAsync(progress, _cts.Token);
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
                $"Download failed:\n{ex.Message}",
                "Supertonic Download",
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
