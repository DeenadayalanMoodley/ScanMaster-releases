using System;
using System.Collections.Generic;
using System.Linq;
using System.Windows;
using System.Windows.Controls;
using ScanMaster.Core.Import;
using ScanMaster.Core.Logging;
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
        Loaded += (_, _) => (RbText.IsChecked == true ? RbText
                           : RbWindowsOcr.IsChecked == true ? RbWindowsOcr
                           : RbAuto).Focus();
    }

    // -----------------------------------------------------------------
    // Language population — changes per selected OCR engine
    // -----------------------------------------------------------------

    private void PopulateLangs()
    {
        var engine = RbWindowsOcr.IsChecked == true ? "windows"
                   : RbTesseract.IsChecked  == true ? "tesseract"
                   : RbPaddle.IsChecked     == true ? "paddle"
                   :                                   "windows";

        LangCombo.Items.Clear();

        if (RbWindowsOcr.IsChecked == true || RbTesseract.IsChecked == true || RbPaddle.IsChecked == true)
        {
            try
            {
                var mgr = new LanguagePackManager();

                // For Windows OCR: show ALL known languages (installed + available).
                // The installed-only filter relies on exact BCP-47 tag matching which
                // can miss some packs (e.g. "en" vs "en-US"). Showing all lets the
                // user pick the right language; Windows will report if it isn't present.
                var packs = engine == "windows"
                    ? mgr.GetWindowsPacks()
                    : mgr.GetInstalledPacks(engine);

                foreach (var p in packs)
                    LangCombo.Items.Add(new ComboBoxItem
                    {
                        // DisplayName for Tesseract is plain "English" (not "English (eng)")
                        // so we always append the code here for clarity.
                        Content = $"{p.DisplayName} ({p.Code})",
                        Tag     = p.Code,
                    });

                AppLogger.Debug("Import", "Language combo populated: engine={0} count={1}",
                    engine, LangCombo.Items.Count);
            }
            catch (Exception ex)
            {
                AppLogger.Debug("Import", "Language pack enumerate failed ({0}): {1}", engine, ex.Message);
            }
        }

        // Fallback: combo still empty (no engine selected, or scan of pack dir failed).
        // Use a minimal common set so the combo is never blank.
        if (LangCombo.Items.Count == 0)
        {
            foreach (var (code, name) in new (string, string)[] {
                ("eng", "English"), ("fra", "French"),   ("deu", "German"),
                ("spa", "Spanish"), ("ita", "Italian"),  ("por", "Portuguese"),
                ("rus", "Russian"), ("chi_sim", "Chinese (Simplified)"),
                ("jpn", "Japanese"),("kor", "Korean"),   ("ara", "Arabic") })
            {
                LangCombo.Items.Add(new ComboBoxItem { Content = $"{name} ({code})", Tag = code });
            }
        }

        // Select English (by any of its common codes); fall back to first item.
        int enIdx = -1;
        for (int i = 0; i < LangCombo.Items.Count; i++)
        {
            var tag = (LangCombo.Items[i] as ComboBoxItem)?.Tag as string ?? "";
            if (tag.Equals("en",    StringComparison.OrdinalIgnoreCase) ||
                tag.Equals("eng",   StringComparison.OrdinalIgnoreCase) ||
                tag.Equals("en-US", StringComparison.OrdinalIgnoreCase) ||
                tag.Equals("en-GB", StringComparison.OrdinalIgnoreCase))
            {
                enIdx = i;
                break;
            }
        }
        LangCombo.SelectedIndex = enIdx >= 0 ? enIdx : 0;
    }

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
