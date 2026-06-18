using System;
using System.Diagnostics;
using System.Threading;
using System.Windows;
using System.Windows.Threading;
using ScanMaster.Core.Dom;

namespace ScanMaster.App.Dialogs;

public partial class PdfProgressDialog : Window
{
    private readonly int _total;
    private readonly Stopwatch _stopwatch = Stopwatch.StartNew();
    private readonly DispatcherTimer _timer;

    // Exposed so MainWindow can cancel the background import.
    public CancellationTokenSource Cts { get; } = new();

    // Set by Complete(); MainWindow reads this after ShowDialog() returns true.
    public Document? ImportedDocument { get; private set; }

    // MainWindow assigns this before ShowDialog(). It is invoked from Loaded so
    // the OCR task does not start until the dialog is fully visible. This prevents
    // a race where Complete() sets DialogResult=true before ShowDialog() opens.
    public Action? OnLoaded { get; set; }

    public PdfProgressDialog(string fileName, int totalPages)
    {
        InitializeComponent();
        _total = totalPages;
        FileNameLabel.Text  = fileName;
        ProgressBar.Maximum = totalPages > 0 ? totalPages : 1;

        // Set all labels immediately so they're visible from the first render frame.
        PageLabel.Text    = $"Recognising page 0 / {totalPages}";
        ElapsedLabel.Text = "Elapsed: 0:00";
        EtaLabel.Text     = "Remaining: calculating…";

        // Loaded fires after the window is rendered and the modal loop has started —
        // safe to kick off the background task here.
        Loaded += (_, _) =>
        {
            CancelBtn.Focus();
            RefreshTimeLabels(0, _total);
            OnLoaded?.Invoke();
        };

        // Tick every second to keep elapsed / ETA current while OCR is running.
        _timer = new DispatcherTimer { Interval = TimeSpan.FromSeconds(1) };
        _timer.Tick += (_, _) => RefreshTimeLabels(ProgressBar.Value, _total);
        _timer.Start();
    }

    // Called from MainWindow via Dispatcher.InvokeAsync after each OCR page completes.
    public void Report(int current, int total)
    {
        PageLabel.Text = $"Recognising page {current} / {total}";
        ProgressBar.Value = current;
        RefreshTimeLabels(current, total);
    }

    public void ReportPhase(string phase, int current, int total)
    {
        PageLabel.Text = $"{phase} {current} / {total}";
        ProgressBar.Maximum = total > 0 ? total : 1;
        ProgressBar.Value = current;
        RefreshTimeLabels(current, total);
    }

    // Called from MainWindow via Dispatcher.Invoke when the import finishes successfully.
    public void Complete(Document doc)
    {
        if (Cts.IsCancellationRequested)
            return; // user cancelled just before the last page finished

        _timer.Stop();
        ImportedDocument = doc;
        PageLabel.Text = $"Done — {doc.Pages.Count} page{(doc.Pages.Count == 1 ? "" : "s")} recognised.";
        ProgressBar.Value = _total;
        ElapsedLabel.Text = $"Elapsed: {FormatTime(_stopwatch.Elapsed)}";
        EtaLabel.Text = "Complete";
        DialogResult = true;
    }

    private void Cancel_Click(object sender, RoutedEventArgs e)
    {
        Cts.Cancel();
        _timer.Stop();
        DialogResult = false;
    }

    protected override void OnClosed(EventArgs e)
    {
        _timer.Stop();
        base.OnClosed(e);
    }

    // ------------------------------------------------------------------

    private void RefreshTimeLabels(double current, int total)
    {
        var elapsed = _stopwatch.Elapsed;
        ElapsedLabel.Text = $"Elapsed: {FormatTime(elapsed)}";

        if (current > 0 && total > 0)
        {
            double fraction  = current / (double)total;
            var    estTotal  = TimeSpan.FromSeconds(elapsed.TotalSeconds / fraction);
            var    remaining = estTotal - elapsed;
            EtaLabel.Text = remaining.TotalSeconds > 0
                ? $"Remaining: {FormatTime(remaining)}"
                : "Remaining: almost done…";
        }
        else
        {
            EtaLabel.Text = "Remaining: calculating…";
        }
    }

    private static string FormatTime(TimeSpan t)
    {
        if (t.TotalHours >= 1)
            return $"{(int)t.TotalHours}:{t.Minutes:D2}:{t.Seconds:D2}";
        return $"{(int)t.TotalMinutes}:{t.Seconds:D2}";
    }
}
