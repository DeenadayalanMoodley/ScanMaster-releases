// Batch Document Convert — tabbed layout modelled on the user-supplied
// "Convert Text Files to Audio Files" reference dialog. Tab 1 hosts the
// file list, output folder, format, and the "save in same folder as
// input" toggle. Tab 2 holds the less-common options (recursive add,
// open when done, overwrite without asking). Status + Convert/Close
// live outside the TabControl so they're always visible.

using System;
using System.Collections.Generic;
using System.Collections.ObjectModel;
using System.ComponentModel;
using System.Diagnostics;
using System.IO;
using System.Linq;
using System.Threading;
using System.Threading.Tasks;
using System.Windows;
using Microsoft.Win32;
using ScanMaster.App.Controls;
using ScanMaster.Core.Export;
using ScanMaster.Core.Import;
using ScanMaster.Core.Preferences;

namespace ScanMaster.App.Dialogs;

public partial class BatchDocumentConvertDialog : Window
{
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

        public override string ToString() => $"{Name} — {Status}";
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

    private static readonly string[] InputExtensions =
    {
        ".smdx", ".docx", ".epub", ".pdf", ".html", ".htm",
        ".txt",  ".rtf",  ".md",   ".odt", ".doc",  ".chm",
    };

    private const int FolderHistoryMax = 8;
    private const string FolderHistoryKey = "prefs.batch_doc_folder_history";

    private readonly PreferencesDb _prefs;
    private readonly ObservableCollection<ConvertItem> _items = new();
    private NativeListView<ConvertItem> _fileList = null!;
    private CancellationTokenSource? _cts;
    private bool _running;

    public BatchDocumentConvertDialog(PreferencesDb prefs)
    {
        InitializeComponent();
        HelpDialog.BindF1(this, "batch_document_convert");
        _prefs = prefs;

        FormatCombo.ItemsSource   = FormatChoices;
        FormatCombo.SelectedIndex = 0;

        // Native Win32 SysListView32 in Details view — "File" + "Status"
        // columns; PropertyChanged on ConvertItem.Status keeps the
        // second column live during conversion.
        _fileList = new NativeListView<ConvertItem>(
            host: FileListHost,
            source: _items,
            columns: new[] { ("File", 380), ("Status", 200) },
            rowText: it => new[] { it.Name, it.Status },
            accessibleName: "Source document files");

        // Restore the recent-folders history into the editable combo. The
        // most-recently-used folder (head of the list) becomes the
        // initially-selected entry so the common case — "convert into the
        // same place I used last time" — is one click away.
        OutputCombo.ItemsSource = LoadFolderHistory();
        if (OutputCombo.Items.Count > 0)
            OutputCombo.SelectedIndex = 0;

        // Restore tab-2 toggles from prefs.
        RecursiveCheck.IsChecked    = _prefs.GetSettingInt("prefs.batch_doc_recursive", 1) != 0;
        OpenWhenDoneCheck.IsChecked = _prefs.GetSettingInt("prefs.batch_doc_open_done", 0) != 0;
        OverwriteCheck.IsChecked    = _prefs.GetSettingInt("prefs.batch_doc_overwrite", 0) != 0;

        RecursiveCheck.Checked      += (_, _) => _prefs.SetSetting("prefs.batch_doc_recursive", "1");
        RecursiveCheck.Unchecked    += (_, _) => _prefs.SetSetting("prefs.batch_doc_recursive", "0");
        OpenWhenDoneCheck.Checked   += (_, _) => _prefs.SetSetting("prefs.batch_doc_open_done", "1");
        OpenWhenDoneCheck.Unchecked += (_, _) => _prefs.SetSetting("prefs.batch_doc_open_done", "0");
        OverwriteCheck.Checked      += (_, _) => _prefs.SetSetting("prefs.batch_doc_overwrite", "1");
        OverwriteCheck.Unchecked    += (_, _) => _prefs.SetSetting("prefs.batch_doc_overwrite", "0");

        SameFolderCheck.IsChecked = _prefs.GetSettingInt("prefs.batch_doc_same_folder", 0) != 0;
        UpdateSameFolderEnablement();

        Loaded += (_, _) => Dispatcher.BeginInvoke(
            new Action(() =>
            {
                // The native SysListView32 lives inside WindowsFormsHost.
                // To give it real keyboard focus we have to drive the
                // WinForms control directly — FocusManager on the WPF
                // side can only focus the host, not the hosted HWND.
                FileListHost.Focus();
                _fileList.Native.Focus();
            }),
            System.Windows.Threading.DispatcherPriority.Input);
    }

    // ── Folder history ─────────────────────────────────────────────────────────

    private List<string> LoadFolderHistory()
    {
        var raw = _prefs.GetSetting(FolderHistoryKey) ?? "";
        return raw
            .Split('\n', StringSplitOptions.RemoveEmptyEntries | StringSplitOptions.TrimEntries)
            .Where(Directory.Exists)
            .Take(FolderHistoryMax)
            .ToList();
    }

    private void RememberFolder(string path)
    {
        if (string.IsNullOrWhiteSpace(path) || !Directory.Exists(path)) return;

        // Most-recently-used at the head. De-dupe case-insensitively because
        // Windows paths are case-insensitive and we don't want C:\Foo and
        // C:\foo treated as two entries.
        var list = LoadFolderHistory();
        list.RemoveAll(p => string.Equals(p, path, StringComparison.OrdinalIgnoreCase));
        list.Insert(0, path);
        if (list.Count > FolderHistoryMax) list = list.Take(FolderHistoryMax).ToList();

        _prefs.SetSetting(FolderHistoryKey, string.Join("\n", list));
        OutputCombo.ItemsSource = list;
        OutputCombo.SelectedIndex = 0;
    }

    // ── Same-folder mode ───────────────────────────────────────────────────────

    private void SameFolderCheck_Changed(object sender, RoutedEventArgs e)
    {
        UpdateSameFolderEnablement();
        _prefs.SetSetting("prefs.batch_doc_same_folder",
            SameFolderCheck.IsChecked == true ? "1" : "0");
    }

    private void UpdateSameFolderEnablement()
    {
        bool same = SameFolderCheck?.IsChecked == true;
        if (OutputCombo  != null) OutputCombo.IsEnabled  = !same;
        if (BrowseButton != null) BrowseButton.IsEnabled = !same;
    }

    // ── File list buttons ──────────────────────────────────────────────────────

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
        foreach (var item in _fileList.GetSelected().ToList())
            _items.Remove(item);
    }

    private void RemoveAll_Click(object sender, RoutedEventArgs e) => _items.Clear();

    private void MoveUp_Click(object sender, RoutedEventArgs e)   => MoveSelection(-1);
    private void MoveDown_Click(object sender, RoutedEventArgs e) => MoveSelection(+1);

    private void MoveSelection(int delta)
    {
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
        _fileList.SetSelected(selected);
    }

    private void Browse_Click(object sender, RoutedEventArgs e)
    {
        var dlg = new OpenFolderDialog { Title = "Choose output folder" };
        if (dlg.ShowDialog(this) == true)
        {
            OutputCombo.Text = dlg.FolderName;
            RememberFolder(dlg.FolderName);
        }
    }

    // ── Convert ────────────────────────────────────────────────────────────────

    private async void Convert_Click(object sender, RoutedEventArgs e)
    {
        if (_running) return;

        if (_items.Count == 0)
        {
            MessageBox.Show(this, "Add at least one file to convert.", "Batch Convert",
                MessageBoxButton.OK, MessageBoxImage.Information);
            return;
        }
        if (FormatCombo.SelectedItem is not FormatChoice fmt) return;

        bool sameFolder = SameFolderCheck.IsChecked == true;
        string outDir   = OutputCombo.Text?.Trim() ?? "";

        if (!sameFolder)
        {
            if (string.IsNullOrWhiteSpace(outDir) || !Directory.Exists(outDir))
            {
                MessageBox.Show(this, "Choose a valid output folder.", "Batch Convert",
                    MessageBoxButton.OK, MessageBoxImage.Information);
                return;
            }
            RememberFolder(outDir);
        }

        string ext         = fmt.Ext.TrimStart('.');
        bool   overwrite   = OverwriteCheck.IsChecked == true;
        bool   openWhenDone = OpenWhenDoneCheck.IsChecked == true;

        _cts = new CancellationTokenSource();
        var ct = _cts.Token;
        SetRunning(true);

        var items   = _items.ToList();
        int total   = items.Count;
        int failures = 0;
        // Track output folders so "open when finished" can launch Explorer
        // at the right place even in same-folder mode (which spreads
        // outputs across multiple folders).
        var touchedDirs = new HashSet<string>(StringComparer.OrdinalIgnoreCase);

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
                        var doc      = ImportDispatcher.ImportFile(item.FullPath);
                        string baseName = Path.GetFileNameWithoutExtension(item.FullPath);
                        string thisDir  = sameFolder
                                          ? (Path.GetDirectoryName(item.FullPath) ?? outDir)
                                          : outDir;
                        string outPath  = ChooseOutputPath(thisDir, baseName, ext, overwrite);
                        ExportDispatcher.ExportFile(doc, outPath);
                        touchedDirs.Add(thisDir);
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

            // Open the first touched folder in Explorer if requested. We
            // don't open multiple windows even when same-folder mode hit
            // many directories — one is enough to confirm "things landed".
            if (openWhenDone && failures < total && touchedDirs.Count > 0)
            {
                try { Process.Start(new ProcessStartInfo("explorer.exe", touchedDirs.First()) { UseShellExecute = true }); }
                catch { /* shell rejected the path — ignore, status already shown */ }
            }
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

    /// <summary>Resolves the output filename, honouring the
    /// "Overwrite existing files" preference. When unchecked and a clash
    /// exists, returns `name (1).ext`, `name (2).ext`, … until a free
    /// slot is found.</summary>
    private static string ChooseOutputPath(string dir, string baseName, string ext, bool overwrite)
    {
        string clean = Sanitize(baseName);
        string first = Path.Combine(dir, clean + "." + ext);
        if (overwrite || !File.Exists(first)) return first;

        for (int n = 1; n < 1000; n++)
        {
            string candidate = Path.Combine(dir, $"{clean} ({n}).{ext}");
            if (!File.Exists(candidate)) return candidate;
        }
        // Pathological: 1000 collisions. Fall back to overwriting first.
        return first;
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
