using System;
using System.IO;
using System.Linq;
using System.Windows;
using System.Windows.Controls;
using Microsoft.Win32;

namespace ScanMaster.App.Dialogs;

public partial class OcrLanguageManagerDialog : Window
{
    private readonly string _tessdataDir;

    public OcrLanguageManagerDialog(string baseDir)
    {
        InitializeComponent();
        HelpDialog.BindF1(this, "ocr_languages");

        _tessdataDir = Path.Combine(baseDir, "tools", "tesseract", "tessdata");
        TessdataPath.Text = _tessdataDir;

        Loaded += (_, _) => RefreshLanguages();
    }

    private record LangItem(string Code, string FileName, string Size);

    private void RefreshLanguages()
    {
        LanguageList.Items.Clear();

        if (!Directory.Exists(_tessdataDir))
        {
            StatusText.Text = "Tessdata directory does not exist. It will be created when you add a language.";
            return;
        }

        var files = Directory.GetFiles(_tessdataDir, "*.traineddata");
        foreach (var file in files.OrderBy(f => f))
        {
            var info = new FileInfo(file);
            var code = Path.GetFileNameWithoutExtension(file);
            var size = info.Length > 1_048_576
                ? $"{info.Length / 1_048_576.0:F1} MB"
                : $"{info.Length / 1024.0:F0} KB";

            LanguageList.Items.Add(new LangItem(code, info.Name, size));
        }

        StatusText.Text = files.Length == 0
            ? "No language packs installed. Add .traineddata files to use Tesseract OCR."
            : $"{files.Length} language pack(s) installed.";
    }

    private void LanguageList_SelectionChanged(object sender, SelectionChangedEventArgs e)
    {
        RemoveBtn.IsEnabled = LanguageList.SelectedItem is not null;
    }

    private void OpenFolder_Click(object sender, RoutedEventArgs e)
    {
        try
        {
            Directory.CreateDirectory(_tessdataDir);
            System.Diagnostics.Process.Start(new System.Diagnostics.ProcessStartInfo
            {
                FileName = _tessdataDir,
                UseShellExecute = true,
            });
        }
        catch (Exception ex)
        {
            MessageBox.Show($"Cannot open folder: {ex.Message}", "Error",
                MessageBoxButton.OK, MessageBoxImage.Error);
        }
    }

    private void AddFile_Click(object sender, RoutedEventArgs e)
    {
        var dlg = new OpenFileDialog
        {
            Title  = "Add Tesseract Language Pack",
            Filter = "Tesseract traineddata (*.traineddata)|*.traineddata|All files|*.*",
            Multiselect = true,
        };
        if (dlg.ShowDialog() != true) return;

        try
        {
            Directory.CreateDirectory(_tessdataDir);
            int count = 0;
            foreach (var file in dlg.FileNames)
            {
                var dest = Path.Combine(_tessdataDir, Path.GetFileName(file));
                File.Copy(file, dest, overwrite: true);
                count++;
            }
            StatusText.Text = $"Added {count} language pack(s).";
            RefreshLanguages();
        }
        catch (Exception ex)
        {
            MessageBox.Show($"Failed to copy: {ex.Message}", "Error",
                MessageBoxButton.OK, MessageBoxImage.Error);
        }
    }

    private void Remove_Click(object sender, RoutedEventArgs e)
    {
        if (LanguageList.SelectedItem is not LangItem item) return;

        if (MessageBox.Show($"Remove language pack '{item.Code}'?", "Confirm",
                MessageBoxButton.YesNo, MessageBoxImage.Question) != MessageBoxResult.Yes)
            return;

        try
        {
            var path = Path.Combine(_tessdataDir, item.FileName);
            File.Delete(path);
            RefreshLanguages();
        }
        catch (Exception ex)
        {
            MessageBox.Show($"Cannot remove: {ex.Message}", "Error",
                MessageBoxButton.OK, MessageBoxImage.Error);
        }
    }
}
