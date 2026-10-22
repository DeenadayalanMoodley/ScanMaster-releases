using System;
using System.Collections.Generic;
using System.Collections.ObjectModel;
using System.IO;
using System.Linq;
using System.Threading;
using System.Threading.Tasks;
using System.Windows;
using Microsoft.Win32;
using ScanMaster.App.Controls;
using ScanMaster.Core.Audio;
using ScanMaster.Core.Import;
using ScanMaster.Core.Preferences;
using ScanMaster.Core.Speech;

namespace ScanMaster.App.Dialogs;

public partial class BatchAudioDialog : Window
{
    /// <summary>Row model for the ListView. Filename, parent folder, and a
    /// human-readable size — enough for the user to disambiguate same-named
    /// files coming from different directories. <see cref="FullPath"/> is
    /// the stable identifier we use to deduplicate.</summary>
    public sealed class BatchAudioItem
    {
        public string FullPath { get; init; } = "";
        public string Name     => Path.GetFileName(FullPath);
        public string Folder   => Path.GetDirectoryName(FullPath) ?? "";
        public string SizeText { get; init; } = "";

        // Default rendering + screen-reader announcement uses the bare
        // filename. Without this override WPF falls back to the full
        // CLR type name (`BatchAudioDialog+BatchAudioItem`), which is
        // what users reported seeing instead of the file name.
        public override string ToString() => Name;
    }

    private readonly PreferencesDb _prefs;
    private readonly ObservableCollection<BatchAudioItem> _items = new();
    private NativeListView<BatchAudioItem> _fileList = null!;
    private CancellationTokenSource? _cts;
    private bool _running;

    private static readonly string[] SupportedExtensions =
    {
        ".smdx", ".docx", ".epub", ".pdf", ".html", ".htm",
        ".txt",  ".rtf",  ".md",   ".odt", ".doc",  ".chm",
    };

    public BatchAudioDialog(SpeechManager speech, PreferencesDb prefs)
    {
        InitializeComponent();
        HelpDialog.BindF1(this, "audio_export");
        _prefs = prefs;
        Options.Initialize(speech, prefs);
        _fileList = new NativeListView<BatchAudioItem>(
            host: FileListHost,
            source: _items,
            columns: new[] { ("File", 360), ("Folder", 220), ("Size", 80) },
            rowText: it => new[] { it.Name, it.Folder, it.SizeText },
            accessibleName: "Selected book files");

        // Persist the recursive checkbox so the user's last preference sticks.
        RecursiveCheck.IsChecked = prefs.GetSettingInt("prefs.batch_audio_recursive", 1) != 0;
        RecursiveCheck.Checked   += (_, _) => _prefs.SetSetting("prefs.batch_audio_recursive", "1");
        RecursiveCheck.Unchecked += (_, _) => _prefs.SetSetting("prefs.batch_audio_recursive", "0");

        // Focus the list on open — it's the natural first interaction. Even
        // when empty, NVDA announces "Selected book files, list" so the user
        // knows where they are. Input priority lets WPF finish constructing
        // the visual tree before we grab focus.
        Loaded += (_, _) => Dispatcher.BeginInvoke(
            new Action(() => { FileListHost.Focus(); _fileList.Native.Focus(); }),
            System.Windows.Threading.DispatcherPriority.Input);
    }

    private void AddFiles_Click(object sender, RoutedEventArgs e)
    {
        var dlg = new OpenFileDialog
        {
            Title       = "Add books",
            Multiselect = true,
            Filter      = "Documents (*.smdx;*.docx;*.epub;*.pdf;*.html;*.htm;*.txt;*.rtf;*.md;*.odt;*.doc;*.chm)|"
                        + "*.smdx;*.docx;*.epub;*.pdf;*.html;*.htm;*.txt;*.rtf;*.md;*.odt;*.doc;*.chm|"
                        + "All files (*.*)|*.*",
        };
        if (dlg.ShowDialog(this) != true) return;
        foreach (var f in dlg.FileNames) AddPath(f);
    }

    private void AddFolder_Click(object sender, RoutedEventArgs e)
    {
        var dlg = new OpenFolderDialog { Title = "Add all supported documents from folder" };
        if (dlg.ShowDialog(this) != true) return;

        bool recursive = RecursiveCheck.IsChecked == true;
        var opt = recursive ? SearchOption.AllDirectories : SearchOption.TopDirectoryOnly;
        try
        {
            int added = 0;
            foreach (var path in Directory.EnumerateFiles(dlg.FolderName, "*.*", opt))
            {
                if (!SupportedExtensions.Contains(Path.GetExtension(path), StringComparer.OrdinalIgnoreCase))
                    continue;
                if (AddPath(path)) added++;
            }
            StatusText.Text = added == 0
                ? "No supported documents found in that folder."
                : $"Added {added} file(s) from folder.";
        }
        catch (Exception ex)
        {
            MessageBox.Show(this, "Could not scan folder:\n\n" + ex.Message,
                "Add folder", MessageBoxButton.OK, MessageBoxImage.Warning);
        }
    }

    private bool AddPath(string fullPath)
    {
        if (_items.Any(i => string.Equals(i.FullPath, fullPath, StringComparison.OrdinalIgnoreCase)))
            return false;
        string sizeText;
        try
        {
            var bytes = new FileInfo(fullPath).Length;
            sizeText = bytes < 1024 ? $"{bytes} B"
                     : bytes < 1024 * 1024 ? $"{bytes / 1024.0:F1} KB"
                                           : $"{bytes / (1024.0 * 1024):F1} MB";
        }
        catch { sizeText = "?"; }
        _items.Add(new BatchAudioItem { FullPath = fullPath, SizeText = sizeText });
        return true;
    }

    private void Remove_Click(object sender, RoutedEventArgs e)
    {
        foreach (var item in _fileList.GetSelected().ToList())
            _items.Remove(item);
    }

    private void RemoveAll_Click(object sender, RoutedEventArgs e)
    {
        _items.Clear();
    }

    private void MoveUp_Click(object sender, RoutedEventArgs e)
        => MoveSelection(-1);

    private void MoveDown_Click(object sender, RoutedEventArgs e)
        => MoveSelection(+1);

    private void MoveSelection(int delta)
    {
        // Move every selected row by one slot in the requested direction.
        // For Up we walk top-to-bottom (so an item never collides with another
        // selected item above it); for Down we walk bottom-to-top.
        var selected = _fileList.GetSelected().ToList();
        if (selected.Count == 0) return;
        var ordered = delta < 0
            ? selected.OrderBy(i => _items.IndexOf(i))
            : selected.OrderByDescending(i => _items.IndexOf(i));
        foreach (var item in ordered)
        {
            int idx = _items.IndexOf(item);
            int next = idx + delta;
            if (next < 0 || next >= _items.Count) continue;
            _items.Move(idx, next);
        }
        // Preserve the selection across the move so the user can keep pressing
        // the button to walk a chunk through the list.
        _fileList.SetSelected(selected);
    }

    private void Browse_Click(object sender, RoutedEventArgs e)
    {
        var dlg = new OpenFolderDialog { Title = "Choose output folder" };
        if (dlg.ShowDialog(this) == true) OutputBox.Text = dlg.FolderName;
    }

    private async void Convert_Click(object sender, RoutedEventArgs e)
    {
        if (_running) return;

        var files = _items.Select(i => i.FullPath).ToList();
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

        var tuning = PriorityTuning.Resolve(optsTemplate.Priority);
        using var _priorityScope = ProcessPriorityScope.Apply(tuning);

        try
        {
            await Task.Run(() =>
            {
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

                        bool separateFiles = optsTemplate.SplitMode is AudioSplitMode.SeparateFilesByHeading
                                                                     or AudioSplitMode.SeparateFilesByPageCount;
                        var opt = optsTemplate with
                        {
                            BaseName        = baseName,
                            OutputDirectory = separateFiles
                                              ? Path.Combine(outDir, Sanitize(baseName))
                                              : outDir,
                            OutputPath      = separateFiles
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
