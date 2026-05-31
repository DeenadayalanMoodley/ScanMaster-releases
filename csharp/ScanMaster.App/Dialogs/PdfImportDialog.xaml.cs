using System.Collections.Generic;
using System.Windows;
using System.Windows.Controls;
using ScanMaster.Core.Import;
using ScanMaster.Core.Ocr;

namespace ScanMaster.App.Dialogs;

public partial class PdfImportDialog : Window
{
    // Results exposed after ShowDialog() == true
    public string Method      { get; private set; } = "auto";   // auto|text|windows|tesseract|paddle
    public string OcrLanguage { get; private set; } = "en";
    public int    Dpi         { get; private set; } = 150;
    public bool   AppendToCurrent { get; private set; }

    public PdfImportDialog(int totalPages, int textPages, bool hasActiveDocument = false)
    {
        InitializeComponent();

        int imagePgs = totalPages - textPages;
        InfoLabel.Text =
            $"Found {totalPages} page(s):  " +
            $"{textPages} with extractable text,  " +
            $"{imagePgs} image-based (scanned).";

        // Smart default method
        if (textPages == totalPages)
            RbText.IsChecked = true;
        else if (textPages == 0)
            RbWindowsOcr.IsChecked = true;
        else
            RbAuto.IsChecked = true;

        // Disable "Append to current" when no document is open
        if (!hasActiveDocument)
        {
            RbAppend.IsEnabled = false;
            RbNewDoc.IsChecked = true;
        }

        // Populate OCR language list
        PopulateLangs();
        UpdateOcrPanel();
    }

    // -----------------------------------------------------------------
    // Language population
    // -----------------------------------------------------------------

    private void PopulateLangs()
    {
        // Always include common languages; supplement with installed Tesseract langs
        var langs = new List<string> { "en", "af", "ar", "de", "es", "fr",
            "it", "nl", "pt", "ru", "zh", "ja", "ko" };

        try
        {
            var tess = new TesseractOcrEngine();
            if (tess.Available)
            {
                var tessLangs = TesseractOcrEngine.ListLanguages();
                foreach (var l in tessLangs)
                    if (!langs.Contains(l)) langs.Add(l);
            }
        }
        catch { }

        foreach (var l in langs)
            LangCombo.Items.Add(new ComboBoxItem { Content = l });

        LangCombo.SelectedIndex = 0;
    }

    // -----------------------------------------------------------------
    // Show/hide OCR options panel
    // -----------------------------------------------------------------

    private void OcrMethod_Checked(object sender, RoutedEventArgs e)   => UpdateOcrPanel();
    private void OcrMethod_Unchecked(object sender, RoutedEventArgs e) => UpdateOcrPanel();

    private void UpdateOcrPanel()
    {
        bool ocrActive = RbWindowsOcr.IsChecked == true
                      || RbTesseract.IsChecked   == true
                      || RbPaddle.IsChecked      == true;
        OcrOptionsPanel.IsEnabled = ocrActive;
        OcrOptionsPanel.Opacity   = ocrActive ? 1.0 : 0.4;
    }

    // -----------------------------------------------------------------
    // OK
    // -----------------------------------------------------------------

    private void Import_Click(object sender, RoutedEventArgs e)
    {
        Method = RbText.IsChecked      == true ? "text"
               : RbWindowsOcr.IsChecked== true ? "windows"
               : RbTesseract.IsChecked == true ? "tesseract"
               : RbPaddle.IsChecked    == true ? "paddle"
               :                                  "auto";

        OcrLanguage = (LangCombo.SelectedItem as ComboBoxItem)?.Content?.ToString() ?? "en";
        Dpi         = int.TryParse((DpiCombo.SelectedItem as ComboBoxItem)?.Content?.ToString(), out var d)
                      ? d : 150;
        AppendToCurrent = RbAppend.IsChecked == true;
        DialogResult    = true;
    }
}
