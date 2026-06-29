// Split and Convert — slices the active document into multiple smaller
// documents using DocumentSplitter, then writes each slice via
// ExportDispatcher. Documents only — audio output goes through the
// dedicated Batch Convert to Audio dialog.

using System;
using System.Collections.Generic;
using System.Collections.ObjectModel;
using System.ComponentModel;
using System.IO;
using System.Linq;
using System.Threading;
using System.Threading.Tasks;
using System.Windows;
using Microsoft.Win32;
using ScanMaster.App.Controls;
using ScanMaster.Core.Documents;
using ScanMaster.Core.Dom;
using ScanMaster.Core.Export;
using ScanMaster.Core.Preferences;

namespace ScanMaster.App.Dialogs;

public partial class SplitAndConvertDialog : Window
{
    public sealed class SliceRow : INotifyPropertyChanged
    {
        public int    Index  { get; init; }
        public string Title  { get; init; } = "";
        public int    Blocks { get; init; }
        public int    Words  { get; init; }

        private string _status = "Planned";
        public string Status
        {
            get => _status;
            set { if (_status == value) return; _status = value;
                  PropertyChanged?.Invoke(this, new PropertyChangedEventArgs(nameof(Status))); }
        }
        public event PropertyChangedEventHandler? PropertyChanged;

        public Document Document { get; init; } = new();
    }

    private sealed record FormatChoice(string Label, string Ext)
    {
        public override string ToString() => Label;
    }

    private static readonly FormatChoice[] FormatChoices =
    {
        new("Word Document (.docx)",  ".docx"),
        new("EPUB eBook (.epub)",     ".epub"),
        new("PDF (.pdf)",             ".pdf"),
        new("HTML (.html)",           ".html"),
        new("Plain Text (.txt)",      ".txt"),
        new("Rich Text Format (.rtf)",".rtf"),
        new("Markdown (.md)",         ".md"),
        new("OpenDocument (.odt)",    ".odt"),
        new("ScanMaster (.smdx)",     ".smdx"),
    };

    private readonly Document       _source;
    private readonly string         _sourceBaseName;
    private readonly PreferencesDb  _prefs;
    private readonly ObservableCollection<SliceRow> _rows = new();
    private NativeListView<SliceRow> _previewList = null!;
    private CancellationTokenSource? _cts;
    private bool _running;

    public SplitAndConvertDialog(Document source, string sourceTitle, PreferencesDb prefs)
    {
        InitializeComponent();
        HelpDialog.BindF1(this, "split_and_convert");
        _source = source;
        _sourceBaseName = SanitiseStem(sourceTitle);
        _prefs = prefs;

        HeadingLevelCombo.ItemsSource = Enumerable.Range(1, 6).ToList();
        HeadingLevelCombo.SelectedItem = 1;

        FormatCombo.ItemsSource = FormatChoices;
        FormatCombo.SelectedIndex = 0;

        _previewList = new NativeListView<SliceRow>(
            host: PreviewListHost,
            source: _rows,
            columns: new[] { ("#", 50), ("Title", 320), ("Blocks", 80), ("Words", 80), ("Status", 140) },
            rowText: r => new[] { r.Index.ToString(), r.Title, r.Blocks.ToString(), r.Words.ToString(), r.Status },
            accessibleName: "Planned splits");
        OutputBox.Text = prefs.GetSetting("prefs.split_output_dir") ?? "";

        Loaded += (_, _) =>
        {
            Dispatcher.BeginInvoke(new Action(() => ModeHeading.Focus()),
                System.Windows.Threading.DispatcherPriority.Input);
            UpdateEnablement();
        };
    }

    private void Mode_Changed(object sender, RoutedEventArgs e) => UpdateEnablement();

    private void UpdateEnablement()
    {
        // Guard: WPF fires Checked on the default-checked radio during
        // InitializeComponent() — *before* the other named fields have been
        // wired up, which NREs and crashes the app. Skip until all controls
        // are present; Loaded re-runs this once the tree is complete.
        if (HeadingLevelCombo is null || RegexBox is null ||
            PagesBox is null || WordsBox is null) return;

        HeadingLevelCombo.IsEnabled = HeadingLevelCombo.IsTabStop = ModeHeading.IsChecked == true;
        RegexBox.IsEnabled          = RegexBox.IsTabStop          = ModeRegex.IsChecked   == true;
        PagesBox.IsEnabled          = PagesBox.IsTabStop          = ModePages.IsChecked   == true;
        WordsBox.IsEnabled          = WordsBox.IsTabStop          = ModeWords.IsChecked   == true;
    }

    private SplitStrategy BuildStrategy()
    {
        if (ModeHeading.IsChecked == true)
            return new SplitStrategy(SplitMode.HeadingLevel,
                HeadingLevel: (int)(HeadingLevelCombo.SelectedItem ?? 1));
        if (ModeSection.IsChecked == true)
            return new SplitStrategy(SplitMode.SectionBreak);
        if (ModeVolume.IsChecked == true)
            return new SplitStrategy(SplitMode.Volume);
        if (ModeRegex.IsChecked == true)
            return new SplitStrategy(SplitMode.Regex, Pattern: RegexBox.Text ?? "");
        if (ModePages.IsChecked == true)
            return new SplitStrategy(SplitMode.EveryNPages,
                PageInterval: int.TryParse(PagesBox.Text, out var p) ? p : 50);
        if (ModeWords.IsChecked == true)
            return new SplitStrategy(SplitMode.EveryNWords,
                WordInterval: int.TryParse(WordsBox.Text, out var w) ? w : 5000);
        return new SplitStrategy(SplitMode.HeadingLevel);
    }

    private void Preview_Click(object sender, RoutedEventArgs e)
    {
        try
        {
            var slices = DocumentSplitter.Split(_source, BuildStrategy());
            _rows.Clear();
            for (int i = 0; i < slices.Count; i++)
            {
                var slice = slices[i];
                int blocks = slice.Document.Pages.Sum(p => p.Blocks.Count);
                int words  = slice.Document.Pages
                    .SelectMany(p => p.Blocks)
                    .Sum(b => CountWords(string.Concat(b.Runs.Select(r => r.Text))));
                _rows.Add(new SliceRow
                {
                    Index    = i + 1,
                    Title    = slice.Title,
                    Blocks   = blocks,
                    Words    = words,
                    Document = slice.Document,
                });
            }
            StatusText.Text = $"Preview: {_rows.Count} slice(s).";
        }
        catch (Exception ex)
        {
            MessageBox.Show(this, "Preview failed:\n\n" + ex.Message,
                "Split and Convert", MessageBoxButton.OK, MessageBoxImage.Warning);
        }
    }

    private void Browse_Click(object sender, RoutedEventArgs e)
    {
        var dlg = new OpenFolderDialog { Title = "Choose output folder" };
        if (dlg.ShowDialog(this) == true) OutputBox.Text = dlg.FolderName;
    }

    private async void Run_Click(object sender, RoutedEventArgs e)
    {
        if (_running) return;

        if (_rows.Count == 0) Preview_Click(sender, e);
        if (_rows.Count == 0)
        {
            MessageBox.Show(this, "Splitting produced no slices.", "Split and Convert",
                MessageBoxButton.OK, MessageBoxImage.Information);
            return;
        }
        if (string.IsNullOrWhiteSpace(OutputBox.Text) || !Directory.Exists(OutputBox.Text))
        {
            MessageBox.Show(this, "Choose a valid output folder.", "Split and Convert",
                MessageBoxButton.OK, MessageBoxImage.Information);
            return;
        }
        if (FormatCombo.SelectedItem is not FormatChoice fmt) return;

        _prefs.SetSetting("prefs.split_output_dir", OutputBox.Text);

        string outDir  = OutputBox.Text;
        string pattern = string.IsNullOrWhiteSpace(PatternBox.Text)
                       ? "{name} - part {nn}.{ext}" : PatternBox.Text;
        string ext     = fmt.Ext.TrimStart('.');

        _cts = new CancellationTokenSource();
        var ct = _cts.Token;
        SetRunning(true);

        var rows = _rows.ToList();
        int total = rows.Count;
        int failures = 0;

        try
        {
            await Task.Run(() =>
            {
                for (int i = 0; i < rows.Count; i++)
                {
                    ct.ThrowIfCancellationRequested();
                    var row = rows[i];
                    int idx = i;
                    Dispatcher.Invoke(() =>
                    {
                        row.Status = "Writing…";
                        StatusText.Text = $"[{idx + 1}/{total}] {row.Title}";
                        Progress.Value = idx / (double)total * 100.0;
                    });
                    try
                    {
                        string fileName = pattern
                            .Replace("{name}",  _sourceBaseName)
                            .Replace("{title}", SanitiseStem(row.Title))
                            .Replace("{nn}",    (idx + 1).ToString("D2"))
                            .Replace("{n}",     (idx + 1).ToString())
                            .Replace("{ext}",   ext);
                        if (!fileName.Contains('.')) fileName += "." + ext;
                        string outPath = Path.Combine(outDir, SanitiseFile(fileName));
                        ExportDispatcher.ExportFile(row.Document, outPath);
                        Dispatcher.Invoke(() => row.Status = "Done");
                    }
                    catch (OperationCanceledException) { throw; }
                    catch (Exception ex)
                    {
                        Interlocked.Increment(ref failures);
                        Dispatcher.Invoke(() => row.Status = "Failed: " + Trim(ex.Message));
                    }
                }
            }, ct);

            Progress.Value = 100;
            StatusText.Text = failures == 0
                ? $"Done — wrote {total} file(s)."
                : $"Finished with {failures} error(s).";
        }
        catch (OperationCanceledException)
        {
            StatusText.Text = "Cancelled.";
        }
        finally
        {
            SetRunning(false);
            _cts?.Dispose();
            _cts = null;
        }
    }

    private void Close_Click(object sender, RoutedEventArgs e)
    {
        if (_running) { _cts?.Cancel(); return; }
        DialogResult = false;
    }

    private void SetRunning(bool running)
    {
        _running = running;
        PreviewButton.IsEnabled = !running;
        RunButton.IsEnabled = !running;
        CloseButton.Content = running ? "_Stop" : "C_lose";
    }

    private static string SanitiseStem(string raw)
    {
        var clean = SanitiseFile(raw);
        var noExt = Path.GetFileNameWithoutExtension(clean);
        return string.IsNullOrWhiteSpace(noExt) ? "document" : noExt;
    }

    private static string SanitiseFile(string raw)
    {
        var invalid = Path.GetInvalidFileNameChars();
        var clean = new string(raw.Select(c => invalid.Contains(c) ? '_' : c).ToArray()).Trim();
        return string.IsNullOrWhiteSpace(clean) ? "part" : clean;
    }

    private static string Trim(string s) =>
        s.Length <= 60 ? s : s.Substring(0, 57) + "…";

    private static int CountWords(string text)
    {
        int count = 0;
        bool inWord = false;
        foreach (var c in text)
        {
            bool isSpace = char.IsWhiteSpace(c);
            if (!isSpace && !inWord) { count++; inWord = true; }
            else if (isSpace) inWord = false;
        }
        return count;
    }
}
