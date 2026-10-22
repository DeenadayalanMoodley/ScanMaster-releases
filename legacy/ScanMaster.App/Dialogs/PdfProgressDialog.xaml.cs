using System;
using System.Diagnostics;
using System.Threading;
using System.Windows;
using System.Windows.Automation;
using System.Windows.Automation.Peers;
using System.Windows.Threading;
using ScanMaster.Core.Dom;

namespace ScanMaster.App.Dialogs;

public partial class PdfProgressDialog : Window
{
    private readonly int _total;
    private readonly Stopwatch _stopwatch = Stopwatch.StartNew();
    private readonly DispatcherTimer _timer;
    private int _lastAnnouncedPage;

    // Exposed so MainWindow can cancel the background import.
    public CancellationTokenSource Cts { get; } = new();

    // Set by Complete(); MainWindow reads this after ShowDialog() returns true.
    public Document? ImportedDocument { get; private set; }

    // MainWindow assigns this before ShowDialog(). It is invoked from Loaded so
    // the OCR task does not start until the dialog is fully visible. This prevents
    // a race where Complete() sets DialogResult=true before ShowDialog() opens.
    public Action? OnLoaded { get; set; }

    public string PhaseLabel { get; set; } = "Recognising page";

    public PdfProgressDialog(string fileName, int totalPages)
    {
        InitializeComponent();
        _total = totalPages;
        FileNameLabel.Text  = fileName;
        ProgressBar.Maximum = totalPages > 0 ? totalPages : 1;

        PageLabel.Text    = $"Preparing page 0 / {totalPages}";
        ElapsedLabel.Text = "Elapsed: 0:00";
        EtaLabel.Text     = "Remaining: calculating…";

        Loaded += (_, _) =>
        {
            CancelBtn.Focus();
            RefreshTimeLabels(0, _total);
            OnLoaded?.Invoke();
        };

        _timer = new DispatcherTimer { Interval = TimeSpan.FromSeconds(1) };
        _timer.Tick += (_, _) =>
        {
            RefreshTimeLabels(ProgressBar.Value, _total);
            UpdateAccessibleNames();
        };
        _timer.Start();
    }

    public void Report(int current, int total)
    {
        PageLabel.Text = $"{PhaseLabel} {current} / {total}";
        ProgressBar.Value = current;
        RefreshTimeLabels(current, total);
        UpdateAccessibleNames();
        AnnounceProgress(current, total);
    }

    public void ReportPhase(string phase, int current, int total)
    {
        PageLabel.Text = $"{phase} {current} / {total}";
        ProgressBar.Maximum = total > 0 ? total : 1;
        ProgressBar.Value = current;
        _lastAnnouncedPage = 0;
        RefreshTimeLabels(current, total);
        UpdateAccessibleNames();
        AnnounceProgress(current, total);
    }

    public void Complete(Document doc)
    {
        if (Cts.IsCancellationRequested)
            return;

        _timer.Stop();
        ImportedDocument = doc;
        var text = $"Done — {doc.Pages.Count} page{(doc.Pages.Count == 1 ? "" : "s")} imported.";
        PageLabel.Text = text;
        ProgressBar.Value = _total;
        ElapsedLabel.Text = $"Elapsed: {FormatTime(_stopwatch.Elapsed)}";
        EtaLabel.Text = "Complete";
        UpdateAccessibleNames();
        RaiseLiveRegion(PageLabel);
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

    private void UpdateAccessibleNames()
    {
        AutomationProperties.SetName(PageLabel, PageLabel.Text);
        AutomationProperties.SetName(ElapsedLabel, ElapsedLabel.Text);
        AutomationProperties.SetName(EtaLabel, EtaLabel.Text);
    }

    private void AnnounceProgress(int current, int total)
    {
        // Announce every 10 pages (or every page for small documents) so
        // NVDA isn't overwhelmed with speech on large PDFs.
        int interval = total <= 20 ? 1 : 10;
        if (current == 1 || current == total || current - _lastAnnouncedPage >= interval)
        {
            _lastAnnouncedPage = current;
            RaiseLiveRegion(PageLabel);
        }
    }

    private static void RaiseLiveRegion(UIElement element)
    {
        var peer = UIElementAutomationPeer.FromElement(element)
                ?? UIElementAutomationPeer.CreatePeerForElement(element);
        peer?.RaiseAutomationEvent(AutomationEvents.LiveRegionChanged);
    }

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
