// Batch Document Convert — successor to v2.15.11's Export As menu item, which
// was just a duplicate of Save As. Takes any number of input documents (file
// or folder, optionally recursive), converts each to the chosen output format
// via the same ImportDispatcher + ExportDispatcher pipeline ScanMaster
// already uses everywhere else, and reports per-file progress in the list.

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
using ScanMaster.Core.Export;
using ScanMaster.Core.Import;
using ScanMaster.Core.Preferences;

namespace ScanMaster.App.Dialogs;

public partial class BatchDocumentConvertDialog : Window
{
    /// <summary>Row model for the file ListView. <see cref="Status"/> is a
    /// notifying property so background workers can update it without
    /// rebuilding the row.</summary>
    public sealed class ConvertItem : INotifyPropertyChanged
    {
        public string FullPath { get; init; } = "";
        public string Name     => Path.GetFileName(FullPath);
        public string Folder   => Path.GetDirectoryName(FullPath) ?? "";
        public string SizeText { get; init; } = "";

        private string _status = "Pending";
        public string Status
        {
            get => _status;
            set { if (_status == value) return; _status = value;
                  PropertyChanged?.Invoke(this, new PropertyChangedEventArgs(nameof(Status))); }
        }
        public event PropertyChangedEventHandler? PropertyChanged;

        // Default rendering + screen-reader announcement uses
        // "<filename> — <status>" so the user knows both the file and how
        // far along it is without column headers.
        public override string ToString() => $"{Name} — {Status}";
    }

    /// <summary>Output format choice — display name + file extension. We
    /// expose all formats <see cref="ExportDispatcher"/> can produce.</summary>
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

    private static readonly string[] InputExtensions =
    {
        ".smdx", ".docx", ".epub", ".pdf", ".html", ".htm",
        ".txt",  ".rtf",  ".md",   ".odt", ".doc",  ".chm",
    };

    private readonly PreferencesDb _prefs;
    private readonly ObservableCollection<ConvertItem> _items = new();
    private CancellationTokenSource? _cts;
    private bool _running;

    public BatchDocumentConvertDialog(PreferencesDb prefs)
    {
        InitializeComponent();
        HelpDialog.BindF1(this, "batch_document_convert");
        _prefs = prefs;

        FormatCombo.ItemsSource = FormatChoices;
        FormatCombo.SelectedIndex = 0;

        FileList.ItemsSource = _items;

        RecursiveCheck.IsChecked = prefs.GetSettingInt("prefs.batch_doc_recursive", 1) != 0;
        RecursiveCheck.Checked   += (_, _) => _prefs.SetSetting("prefs.batch_doc_recursive", "1");
        RecursiveCheck.Unchecked += (_, _) => _prefs.SetSetting("prefs.batch_doc_recursive", "0");

        OutputBox.Text = prefs.GetSetting("prefs.batch_doc_output_dir") ?? "";

        Loaded += (_, _) => Dispatcher.BeginInvoke(
            new Action(() => { FileList.Focus(); System.Windows.Input.Keyboard.Focus(FileList); }),
            System.Windows.Threading.DispatcherPriority.Input);
    }

    private void AddFiles_Click(object sender, RoutedEventArgs e)
    {
        var dlg = new OpenFileDialog
        {
            Title       = "Add documents",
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
        var dlg = new OpenFolderDialog { Title = "Add all documents from folder" };
        if (dlg.ShowDialog(this) != true) return;

        bool recursive = RecursiveCheck.IsChecked == true;
        var opt = recursive ? SearchOption.AllDirectories : SearchOption.TopDirectoryOnly;
        try
        {
            int added = 0;
            foreach (var path in Directory.EnumerateFiles(dlg.FolderName, "*.*", opt))
            {
                if (!InputExtensions.Contains(Path.GetExtension(path), StringComparer.OrdinalIgnoreCase))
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
        _items.Add(new ConvertItem { FullPath = fullPath, SizeText = sizeText });
        return true;
    }

    private void Remove_Click(object sender, RoutedEventArgs e)
    {
        foreach (var item in FileList.SelectedItems.Cast<ConvertItem>().ToList())
            _items.Remove(item);
    }

    private void RemoveAll_Click(object sender, RoutedEventArgs e) => _items.Clear();

    private void MoveUp_Click(object sender, RoutedEventArgs e)   => MoveSelection(-1);
    private void MoveDown_Click(object sender, RoutedEventArgs e) => MoveSelection(+1);

    private void MoveSelection(int delta)
    {
        var selected = FileList.SelectedItems.Cast<ConvertItem>().ToList();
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
        FileList.SelectedItems.Clear();
        foreach (var item in selected) FileList.SelectedItems.Add(item);
    }

    private void Browse_Click(object sender, RoutedEventArgs e)
    {
        var dlg = new OpenFolderDialog { Title = "Choose output folder" };
        if (dlg.ShowDialog(this) == true) OutputBox.Text = dlg.FolderName;
    }

    private async void Convert_Click(object sender, RoutedEventArgs e)
    {
        if (_running) return;

        if (_items.Count == 0)
        {
            MessageBox.Show(this, "Add at least one file to convert.", "Batch Convert",
                MessageBoxButton.OK, MessageBoxImage.Information);
            return;
        }
        if (string.IsNullOrWhiteSpace(OutputBox.Text) || !Directory.Exists(OutputBox.Text))
        {
            MessageBox.Show(this, "Choose a valid output folder.", "Batch Convert",
                MessageBoxButton.OK, MessageBoxImage.Information);
            return;
        }
        if (FormatCombo.SelectedItem is not FormatChoice fmt) return;

        _prefs.SetSetting("prefs.batch_doc_output_dir", OutputBox.Text);

        string outDir = OutputBox.Text;
        string ext    = fmt.Ext.TrimStart('.');

        _cts = new CancellationTokenSource();
        var ct = _cts.Token;
        SetRunning(true);

        var items = _items.ToList();
        int total = items.Count;
        int failures = 0;

        try
        {
            await Task.Run(() =>
            {
                for (int i = 0; i < items.Count; i++)
                {
                    ct.ThrowIfCancellationRequested();
                    var item = items[i];
                    int idx = i;

                    Dispatcher.Invoke(() =>
                    {
                        item.Status = "Converting…";
                        StatusText.Text = $"[{idx + 1}/{total}] {item.Name}";
                        Progress.Value = idx / (double)total * 100.0;
                    });

                    try
                    {
                        var doc = ImportDispatcher.ImportFile(item.FullPath);
                        // Always keep the original filename, swapping only the
                        // extension to the chosen output format.
                        string baseName = Path.GetFileNameWithoutExtension(item.FullPath);
                        string outPath  = Path.Combine(outDir, Sanitize(baseName) + "." + ext);
                        ExportDispatcher.ExportFile(doc, outPath);
                        Dispatcher.Invoke(() => item.Status = "Done");
                    }
                    catch (OperationCanceledException) { throw; }
                    catch (Exception ex)
                    {
                        Interlocked.Increment(ref failures);
                        Dispatcher.Invoke(() => item.Status = "Failed: " + Trim(ex.Message));
                    }
                }
            }, ct);

            Progress.Value = 100;
            StatusText.Text = failures == 0
                ? $"Done — converted {total} file(s)."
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
        ConvertButton.IsEnabled = !running;
        CloseButton.Content = running ? "_Stop" : "C_lose";
    }

    private static string Sanitize(string name)
    {
        var invalid = Path.GetInvalidFileNameChars();
        var clean = new string(name.Select(c => invalid.Contains(c) ? '_' : c).ToArray()).Trim();
        return string.IsNullOrWhiteSpace(clean) ? "out" : clean;
    }

    private static string Trim(string s) =>
        s.Length <= 60 ? s : s.Substring(0, 57) + "…";
}
