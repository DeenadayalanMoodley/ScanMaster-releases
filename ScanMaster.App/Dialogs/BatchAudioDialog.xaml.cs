using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Threading;
using System.Threading.Tasks;
using System.Windows;
using Microsoft.Win32;
using ScanMaster.Core.Audio;
using ScanMaster.Core.Import;
using ScanMaster.Core.Preferences;
using ScanMaster.Core.Speech;

namespace ScanMaster.App.Dialogs;

public partial class BatchAudioDialog : Window
{
    private readonly PreferencesDb _prefs;
    private CancellationTokenSource? _cts;
    private bool _running;

    public BatchAudioDialog(SpeechManager speech, PreferencesDb prefs)
    {
        InitializeComponent();
        HelpDialog.BindF1(this, "audio_export");
        _prefs = prefs;
        Options.Initialize(speech, prefs);
    }

    private void Add_Click(object sender, RoutedEventArgs e)
    {
        var dlg = new OpenFileDialog
        {
            Title    = "Add books",
            Multiselect = true,
            Filter   = "Documents (*.smdx;*.docx;*.epub;*.pdf;*.html;*.htm;*.txt;*.rtf;*.md;*.odt;*.doc;*.chm)|"
                     + "*.smdx;*.docx;*.epub;*.pdf;*.html;*.htm;*.txt;*.rtf;*.md;*.odt;*.doc;*.chm|"
                     + "All files (*.*)|*.*",
        };
        if (dlg.ShowDialog(this) != true) return;
        foreach (var f in dlg.FileNames)
            if (!FileList.Items.Contains(f)) FileList.Items.Add(f);
    }

    private void Remove_Click(object sender, RoutedEventArgs e)
    {
        foreach (var item in FileList.SelectedItems.Cast<object>().ToList())
            FileList.Items.Remove(item);
    }

    private void Browse_Click(object sender, RoutedEventArgs e)
    {
        var dlg = new OpenFolderDialog { Title = "Choose output folder" };
        if (dlg.ShowDialog(this) == true) OutputBox.Text = dlg.FolderName;
    }

    private async void Convert_Click(object sender, RoutedEventArgs e)
    {
        if (_running) return;

        var files = FileList.Items.Cast<string>().ToList();
        if (files.Count == 0)
        {
            MessageBox.Show(this, "Add at least one book to convert.", "Batch Convert",
                MessageBoxButton.OK, MessageBoxImage.Information);
            return;
        }
        if (string.IsNullOrWhiteSpace(OutputBox.Text) || !Directory.Exists(OutputBox.Text))
        {
            MessageBox.Show(this, "Choose a valid output folder.", "Batch Convert",
                MessageBoxButton.OK, MessageBoxImage.Information);
            return;
        }
        var error = Options.Validate();
        if (error is not null)
        {
            MessageBox.Show(this, error, "Batch Convert", MessageBoxButton.OK, MessageBoxImage.Warning);
            return;
        }

        var optsTemplate = Options.BuildOptions();
        var resolver     = AudioExportSupport.BuildResolver(optsTemplate, _prefs);
        string outDir    = OutputBox.Text;

        _cts = new CancellationTokenSource();
        var ct = _cts.Token;
        SetRunning(true);

        int total = files.Count;
        var failures = new List<string>();

        // Same priority-throttle dance the single-document export uses. Declared
        // outside the try so the finally below can restore the original priority
        // even if Task.Run itself throws before the inner finally runs.
        var tuning   = PriorityTuning.Resolve(optsTemplate.Priority);
        var proc     = System.Diagnostics.Process.GetCurrentProcess();
        var prevProc = proc.PriorityClass;
        try { proc.PriorityClass = tuning.ProcClass; } catch { }

        try
        {
            await Task.Run(() =>
            {
                var prevThread = System.Threading.Thread.CurrentThread.Priority;
                System.Threading.Thread.CurrentThread.Priority = tuning.ThreadPrio;
                try {
                var exporter = new AudioExporter();
                for (int i = 0; i < files.Count; i++)
                {
                    ct.ThrowIfCancellationRequested();
                    string file = files[i];
                    string baseName = Path.GetFileNameWithoutExtension(file);
                    int fileIndex = i;

                    void Report(string stage, double frac)
                        => Dispatcher.Invoke(() =>
                        {
                            Progress.Value = (fileIndex + frac) / total * 100.0;
                            StatusText.Text = $"[{fileIndex + 1}/{total}] {baseName}: {stage}";
                        });

                    try
                    {
                        Report("Loading", 0);
                        var doc = ImportDispatcher.ImportFile(file);

                        var opt = optsTemplate with
                        {
                            BaseName        = baseName,
                            OutputDirectory = optsTemplate.SplitMode == AudioSplitMode.SeparateFilesByHeading
                                              ? Path.Combine(outDir, Sanitize(baseName))
                                              : outDir,
                            OutputPath      = optsTemplate.SplitMode == AudioSplitMode.SeparateFilesByHeading
                                              ? null
                                              : Path.Combine(outDir, Sanitize(baseName) + AudioFormatInfo.Extension(optsTemplate.Format)),
                        };

                        var progress = new Progress<AudioExportProgress>(p =>
                        {
                            double frac = p.Total > 0 ? (double)p.Current / p.Total : 0;
                            Report(p.Stage, frac);
                        });

                        exporter.Export(doc, opt, resolver, progress, ct);
                    }
                    catch (OperationCanceledException) { throw; }
                    catch (Exception ex)
                    {
                        failures.Add($"{baseName}: {ex.Message}");
                    }
                }
                }
                finally { System.Threading.Thread.CurrentThread.Priority = prevThread; }
            }, ct);

            StatusText.Text = failures.Count == 0
                ? $"Done — converted {total} book(s)."
                : $"Finished with {failures.Count} error(s).";
            if (failures.Count > 0)
                MessageBox.Show(this, string.Join("\n", failures), "Batch Convert — errors",
                    MessageBoxButton.OK, MessageBoxImage.Warning);
        }
        catch (OperationCanceledException)
        {
            StatusText.Text = "Cancelled.";
        }
        finally
        {
            try { proc.PriorityClass = prevProc; } catch { }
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
        ConvertButton.IsEnabled = !running;
        CloseButton.Content = running ? "_Stop" : "C_lose";
        Options.IsEnabled = !running;
    }

    private static string Sanitize(string name)
    {
        var invalid = Path.GetInvalidFileNameChars();
        var clean = new string(name.Select(c => invalid.Contains(c) ? '_' : c).ToArray()).Trim();
        return string.IsNullOrWhiteSpace(clean) ? "book" : clean;
    }
}
