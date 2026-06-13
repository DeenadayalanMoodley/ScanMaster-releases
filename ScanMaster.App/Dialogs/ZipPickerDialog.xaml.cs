using System.Collections.Generic;
using System.IO;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Input;

namespace ScanMaster.App.Dialogs;

public partial class ZipPickerDialog : Window
{
    public string? SelectedEntry { get; private set; }

    private record FileItem(string Entry, string DisplayName, string Icon);

    private static readonly Dictionary<string, string> ExtIcons = new()
    {
        [".docx"] = "📄", [".doc"]  = "📄",
        [".rtf"]  = "📄", [".txt"]  = "📄",
        [".pdf"]  = "📕", [".epub"] = "📗",
        [".html"] = "🌐", [".htm"]  = "🌐",
        [".md"]   = "📝", [".odt"]  = "📄",
        [".smdx"] = "📁", [".smf"]  = "📁",
        [".chm"]  = "📚",
    };

    public ZipPickerDialog(string zipPath, IReadOnlyList<string> entries)
    {
        InitializeComponent();
        Title = $"Open from ZIP — {Path.GetFileName(zipPath)}";
        DescLabel.Text = $"Select a file to open from '{Path.GetFileName(zipPath)}':";

        foreach (var entry in entries)
        {
            var ext = Path.GetExtension(entry).ToLowerInvariant();
            var icon = ExtIcons.TryGetValue(ext, out var ic) ? ic : "📄";
            FileList.Items.Add(new FileItem(entry, entry, icon));
        }

        if (FileList.Items.Count > 0)
            FileList.SelectedIndex = 0;

        FileList.Focus();
    }

    private void Open_Click(object sender, RoutedEventArgs e) => TryConfirm();

    private void FileList_DoubleClick(object sender, MouseButtonEventArgs e)
    {
        if (FileList.SelectedItem is not null)
            TryConfirm();
    }

    private void Cancel_Click(object sender, RoutedEventArgs e) => DialogResult = false;

    private void TryConfirm()
    {
        if (FileList.SelectedItem is FileItem item)
        {
            SelectedEntry = item.Entry;
            DialogResult  = true;
        }
    }
}
