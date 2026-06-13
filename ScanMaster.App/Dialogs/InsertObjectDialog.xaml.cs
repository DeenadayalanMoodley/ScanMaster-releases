using System;
using System.IO;
using System.Windows;
using System.Windows.Controls;
using Microsoft.Win32;

namespace ScanMaster.App.Dialogs;

public partial class InsertObjectDialog : Window
{
    /// <summary>What was inserted: "file", "hr", "datetime", "pagenum", "filename".</summary>
    public string InsertType { get; private set; } = "";

    /// <summary>For file insertion — the path to insert.</summary>
    public string? FilePath { get; private set; }

    /// <summary>For file insertion — whether to link (true) or embed (false).</summary>
    public bool LinkToFile { get; private set; }

    /// <summary>For file insertion — the bytes of the file (if embedding image).</summary>
    public byte[]? FileBytes { get; private set; }

    public InsertObjectDialog()
    {
        InitializeComponent();
    }

    private void Browse_Click(object sender, RoutedEventArgs e)
    {
        var dlg = new OpenFileDialog
        {
            Title  = "Select File to Insert",
            Filter = "Images (*.png;*.jpg;*.jpeg;*.bmp;*.gif)|*.png;*.jpg;*.jpeg;*.bmp;*.gif|"
                   + "Text files (*.txt;*.md;*.html)|*.txt;*.md;*.html|"
                   + "All files (*.*)|*.*",
        };
        if (dlg.ShowDialog() == true)
            FilePathBox.Text = dlg.FileName;
    }

    private void Insert_Click(object sender, RoutedEventArgs e)
    {
        // Check if inserting from file or special
        var path = FilePathBox.Text.Trim();
        if (!string.IsNullOrEmpty(path))
        {
            if (!File.Exists(path))
            {
                MessageBox.Show("File not found.", "Insert Object",
                    MessageBoxButton.OK, MessageBoxImage.Warning);
                return;
            }
            InsertType = "file";
            FilePath   = path;
            LinkToFile = LinkCheck.IsChecked == true;

            // Read file bytes for embedding
            if (!LinkToFile)
            {
                try { FileBytes = File.ReadAllBytes(path); }
                catch (Exception ex)
                {
                    MessageBox.Show($"Cannot read file: {ex.Message}", "Error",
                        MessageBoxButton.OK, MessageBoxImage.Error);
                    return;
                }
            }
            DialogResult = true;
            return;
        }

        // Special insert
        if (SpecialList.SelectedItem is ListBoxItem item && item.Tag is string tag)
        {
            InsertType = tag;
            DialogResult = true;
            return;
        }

        StatusText.Text = "Select a file or a special element to insert.";
    }
}
