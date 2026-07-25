using System;
using System.Windows;
using System.Windows.Documents;
using ScanMaster.Core.Preferences;
using ScanMaster.Core.Updates;

namespace ScanMaster.App.Dialogs;

/// <summary>
/// Shown when a newer release is available — either after the daily background
/// check (App.xaml.cs) or in response to Help &gt; Check for updates… (manual,
/// always-shows even if no new version exists).
/// </summary>
public partial class UpdateDialog : Window
{
    private readonly PreferencesDb _prefs;
    private readonly UpdateInfo    _info;

    public UpdateDialog(PreferencesDb prefs, UpdateInfo info)
    {
        _prefs = prefs;
        _info  = info;
        InitializeComponent();

        // GetEntryAssembly() returns the running ScanMaster.exe; we don't
        // want GetExecutingAssembly() because that resolves to whichever
        // assembly this code is JIT-compiled into, which has historically
        // been wrong (Core.dll's default 1.0.0.0).
        var current = (System.Reflection.Assembly.GetEntryAssembly()
                       ?? System.Reflection.Assembly.GetExecutingAssembly())
                      .GetName().Version ?? new Version(0, 0);

        CurrentVersionBox.Text = $"v{current.Major}.{current.Minor}.{current.Build}";
        NewVersionBox.Text     = $"v{info.Version.Major}.{info.Version.Minor}.{info.Version.Build}";

        RenderNotes(info.Notes);

        // Focus the Current version box. NVDA announces
        // "Current version, edit, v…" — the first thing the user hears
        // is the version they're on, then Tab walks through the rest of
        // the dialog. We deliberately *don't* focus a radio button here:
        // the app-wide GotKeyboardFocus auto-check would flip the
        // selection away from the safer default "Remind me later".
        Loaded += (_, __) =>
        {
            Dispatcher.BeginInvoke(new Action(() =>
            {
                CurrentVersionBox.Focus();
                CurrentVersionBox.SelectAll();
            }), System.Windows.Threading.DispatcherPriority.Input);
        };
    }

    private void RenderNotes(string markdownBody)
    {
        var doc = new FlowDocument
        {
            FontFamily = new System.Windows.Media.FontFamily("Segoe UI"),
            FontSize   = 13,
        };
        if (string.IsNullOrWhiteSpace(markdownBody))
        {
            doc.Blocks.Add(new Paragraph(new Run(
                "(No release notes published — visit the GitHub Releases page for details.)")));
        }
        else
        {
            // The GitHub release body is plain Markdown — render line-by-line as
            // paragraphs / list items. We use the same lightweight renderer the
            // ReleaseNotesDialog uses for CHANGELOG bullets.
            foreach (var rawLine in markdownBody.Replace("\r\n", "\n").Split('\n'))
            {
                var line = rawLine.TrimEnd();
                if (line.Length == 0)
                {
                    doc.Blocks.Add(new Paragraph { Margin = new Thickness(0, 2, 0, 2) });
                    continue;
                }
                var p = new Paragraph { Margin = new Thickness(0, 1, 0, 1) };
                if (line.StartsWith("### ")) AppendBold(p, line[4..]);
                else if (line.StartsWith("## ")) AppendBold(p, line[3..]);
                else if (line.StartsWith("- ") || line.StartsWith("* "))
                    AppendInline(p, "• " + line[2..]);
                else AppendInline(p, line);
                doc.Blocks.Add(p);
            }
        }
        NotesBox.Document = doc;
    }

    private static void AppendBold(Paragraph p, string text)
        => p.Inlines.Add(new Bold(new Run(text)) { FontSize = 14 });

    private static void AppendInline(Paragraph p, string text)
    {
        // Same loop-progress invariant as ReleaseNotesDialog.AppendInline:
        // start the IndexOfAny search at i+1 so a stray '*' or '`' can never
        // freeze the dialog by returning the same position twice.
        int i = 0;
        while (i < text.Length)
        {
            if (i + 1 < text.Length && text[i] == '*' && text[i + 1] == '*')
            {
                int end = text.IndexOf("**", i + 2, StringComparison.Ordinal);
                if (end < 0) { p.Inlines.Add(new Run(text[i..])); return; }
                p.Inlines.Add(new Bold(new Run(text[(i + 2)..end])));
                i = end + 2;
                continue;
            }
            if (text[i] == '`')
            {
                int end = text.IndexOf('`', i + 1);
                if (end < 0) { p.Inlines.Add(new Run(text[i..])); return; }
                p.Inlines.Add(new Run(text[(i + 1)..end])
                {
                    FontFamily = new System.Windows.Media.FontFamily("Consolas, Courier New"),
                });
                i = end + 1;
                continue;
            }
            int next = text.IndexOfAny(new[] { '*', '`' }, i + 1);
            if (next < 0) { p.Inlines.Add(new Run(text[i..])); return; }
            p.Inlines.Add(new Run(text[i..next]));
            i = next;
        }
    }

    private async void OkButton_Click(object sender, RoutedEventArgs e)
    {
        if (RemindLaterRadio.IsChecked == true)
        {
            UpdateChecker.MarkChecked(_prefs); // resets 24h window
            Close();
            return;
        }
        if (IgnoreRadio.IsChecked == true)
        {
            UpdateChecker.IgnoreVersion(_prefs, _info.Version);
            Close();
            return;
        }

        // Resolve unsaved changes BEFORE starting the download/hand-off. Once
        // the update helper (portable) or Inno's /CLOSEAPPLICATIONS
        // (installed) is launched below, it's already waiting for this
        // process to exit — if we let the ordinary close-time "Save before
        // exiting?" prompt fire *after* that hand-off and the user picks
        // Cancel, the app never closes and the in-flight update is stuck
        // forever with no way to retry.
        if (Owner is MainWindow mainWindow)
        {
            if (!mainWindow.ConfirmDirtyDocumentsForClose())
                return; // user cancelled — leave the update dialog open, no download started
            mainWindow.MarkCloseConfirmedByUpdateFlow();
        }

        // Update now — download + hand off.
        OkButton.IsEnabled = false;
        ProgressBar.Visibility = Visibility.Visible;
        var progress = new Progress<double>(v => ProgressBar.Value = v * 100.0);
        try
        {
            var ok = await UpdateInstaller.RunAsync(_info, progress);
            if (ok)
            {
                // Hand-off is in flight — close the WPF app so the helper / Inno
                // setup can swap files.
                Application.Current.Shutdown();
            }
            else
            {
                MessageBox.Show(this,
                    "Could not download the update. Please try again later.",
                    "ScanMaster", MessageBoxButton.OK, MessageBoxImage.Warning);
                OkButton.IsEnabled = true;
                ProgressBar.Visibility = Visibility.Collapsed;
            }
        }
        catch (Exception ex)
        {
            MessageBox.Show(this, ex.Message, "ScanMaster",
                MessageBoxButton.OK, MessageBoxImage.Error);
            OkButton.IsEnabled = true;
            ProgressBar.Visibility = Visibility.Collapsed;
        }
    }

    private void CancelButton_Click(object sender, RoutedEventArgs e) => Close();
}
