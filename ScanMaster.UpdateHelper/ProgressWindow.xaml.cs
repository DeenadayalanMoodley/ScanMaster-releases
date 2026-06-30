// Progress window shown by ScanMaster.UpdateHelper.exe during a portable
// auto-update. Replaces the empty console window that earlier versions
// displayed — users had no feedback on whether anything was happening.
//
// Threading: the window is created and shown on the WPF dispatcher thread.
// The actual file-swap runs on a Task.Run; it reports progress back via the
// public Report* methods, each of which marshals onto the dispatcher.

using System;
using System.Windows;

namespace ScanMaster.UpdateHelper;

public partial class ProgressWindow : Window
{
    public ProgressWindow()
    {
        InitializeComponent();
    }

    /// <summary>Replaces the headline ("Updating ScanMaster…") with a custom
    /// string. Used after success / failure to switch to a final state.</summary>
    public void SetHeadline(string text) =>
        Dispatcher.Invoke(() => HeadlineText.Text = text);

    /// <summary>Updates the live-region status line (read by NVDA) and the
    /// progress bar percentage. <paramref name="percent"/> &lt; 0 keeps the
    /// progress bar in its current mode; a value in [0,100] switches it to
    /// determinate and sets the value.</summary>
    public void Report(string status, double percent = -1, string? detail = null)
    {
        Dispatcher.Invoke(() =>
        {
            StatusText.Text = status;
            if (detail is not null) DetailText.Text = detail;
            if (percent >= 0)
            {
                Progress.IsIndeterminate = false;
                Progress.Value = Math.Clamp(percent, 0, 100);
            }
        });
    }

    /// <summary>Switches the progress bar into "marquee" mode for waits with
    /// no measurable progress (e.g. waiting for ScanMaster to exit).</summary>
    public void Indeterminate() =>
        Dispatcher.Invoke(() => Progress.IsIndeterminate = true);

    /// <summary>Shows the Close button and stops the marquee. Called when the
    /// swap finishes (success or failure) so the user can dismiss the window
    /// — particularly important on failure, where the headline carries the
    /// error and the user needs time to read it before closing.</summary>
    public void EnableClose()
    {
        Dispatcher.Invoke(() =>
        {
            Progress.IsIndeterminate = false;
            CloseButton.Visibility   = Visibility.Visible;
            CloseButton.Focus();
        });
    }

    private void CloseButton_Click(object sender, RoutedEventArgs e) => Close();
}
