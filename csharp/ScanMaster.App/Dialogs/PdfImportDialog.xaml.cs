using System.Collections.Generic;
using System.Linq;
using System.Windows;
using System.Windows.Controls;
using ScanMaster.Core.Import;
using ScanMaster.Core.Ocr;

namespace ScanMaster.App.Dialogs;

public partial class PdfImportDialog : Window
{
    // Results exposed after ShowDialog() == true
    public string Method         { get; private set; } = "auto";
    public string OcrLanguage    { get; private set; } = "en";
    public int    Dpi            { get; private set; } = 300;
    public bool   AppendToCurrent { get; private set; }

    public PdfImportDialog(int totalPages, int textPages, bool hasActiveDocument = false)
    {
        InitializeComponent();

        int imagePgs = totalPages - textPages;
        InfoLabel.Text =
            $"Found {totalPages} page(s): " +
            $"{textPages} with extractable text, " +
            $"{imagePgs} image-only (scanned).";

        // Smart default method
        if (textPages == totalPages)
            RbText.IsChecked = true;
        else if (textPages == 0)
            RbWindowsOcr.IsChecked = true;
        else
            RbAuto.IsChecked = true;

        // Disable Append when no document is open
        if (!hasActiveDocument)
        {
            RbAppend.IsEnabled = false;
            RbNewDoc.IsChecked = true;
        }

        PopulateLangs();
        UpdateOcrPanel();
    }

    // -----------------------------------------------------------------
    // Language population — changes per selected OCR engine
    // -----------------------------------------------------------------

    private void PopulateLangs()
    {
        LangCombo.Items.Clear();
        var langs = GetLanguagesForCurrentEngine();
        foreach (var l in langs)
            LangCombo.Items.Add(new ComboBoxItem { Content = l, Tag = l });

        // Select English if available, otherwise first item
        int enIdx = langs.IndexOf("en");
        LangCombo.SelectedIndex = enIdx >= 0 ? enIdx : 0;
    }

    private List<string> GetLanguagesForCurrentEngine()
    {
        if (RbWindowsOcr.IsChecked == true)
            return GetWindowsOcrLanguages();

        if (RbTesseract.IsChecked == true)
            return GetTesseractLanguages();

        if (RbPaddle.IsChecked == true)
            return GetPaddleLanguages();

        // Auto / Text — return a common set
        return new List<string> { "en", "af", "ar", "de", "es", "fr", "it",
                                   "ja", "ko", "nl", "pt", "ru", "zh" };
    }

    private static List<string> GetWindowsOcrLanguages()
    {
        try
        {
            // AvailableRecognizerLanguages lists the language packs installed for Windows OCR.
            var result = new List<string>();
            foreach (var lang in Windows.Media.Ocr.OcrEngine.AvailableRecognizerLanguages)
            {
                var bcp47 = lang.LanguageTag.Split('-')[0].ToLowerInvariant();
                if (!result.Contains(bcp47))
                    result.Add(bcp47);
            }
            return result.Count > 0 ? result : new List<string> { "en" };
        }
        catch { return new List<string> { "en" }; }
    }

    private static List<string> GetTesseractLanguages()
    {
        try
        {
            // Map Tesseract 3-letter codes to BCP-47 for display
            var codes = TesseractOcrEngine.ListLanguages();
            return codes.Select(TessCodeToBcp47).Distinct().OrderBy(l => l).ToList();
        }
        catch { return new List<string> { "en" }; }
    }

    private static string TessCodeToBcp47(string tessCode) => tessCode switch
    {
        "eng" => "en", "afr" => "af", "ara" => "ar",
        "chi_sim" or "chi_tra" => "zh",
        "hrv" => "hr", "ces" => "cs", "dan" => "da", "nld" => "nl",
        "fin" => "fi", "fra" => "fr", "deu" => "de", "ell" => "el",
        "heb" => "he", "hun" => "hu", "ind" => "id", "ita" => "it",
        "jpn" => "ja", "kor" => "ko", "msa" => "ms", "nor" => "nb",
        "pol" => "pl", "por" => "pt", "ron" => "ro", "rus" => "ru",
        "slk" => "sk", "slv" => "sl", "spa" => "es", "swe" => "sv",
        "tgl" => "tl", "tha" => "th", "tur" => "tr", "ukr" => "uk",
        "vie" => "vi",
        _ => tessCode,
    };

    private static List<string> GetPaddleLanguages() =>
        new() { "en", "ch", "japan", "korean", "french", "german",
                "es", "pt", "ru", "ar" };

    // -----------------------------------------------------------------
    // Show/hide OCR options panel
    // -----------------------------------------------------------------

    private void OcrMethod_Checked(object sender, RoutedEventArgs e)
    {
        UpdateOcrPanel();
        PopulateLangs(); // refresh languages for the newly selected engine
    }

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

        OcrLanguage = (LangCombo.SelectedItem as ComboBoxItem)?.Tag?.ToString()
                   ?? (LangCombo.SelectedItem as ComboBoxItem)?.Content?.ToString()
                   ?? "en";

        Dpi = int.TryParse(
                  (DpiCombo.SelectedItem as ComboBoxItem)?.Content?.ToString(), out var d)
              ? d : 300;

        AppendToCurrent = RbAppend.IsChecked == true;
        DialogResult    = true;
    }
}
