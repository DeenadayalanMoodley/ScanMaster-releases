using System;
using System.Collections.Generic;
using System.Linq;
using System.Threading;
using System.Windows;
using System.Windows.Controls;
using ScanMaster.Core.Ai;
using ScanMaster.Core.Import;
using ScanMaster.Core.Logging;
using ScanMaster.Core.Ocr;
using ScanMaster.Core.Preferences;

namespace ScanMaster.App.Dialogs;

public partial class PdfImportDialog : Window
{
    // Results exposed after ShowDialog() == true
    public string Method             { get; private set; } = "auto";
    public string OcrEngine          { get; private set; } = "windows";
    public string OcrLanguage        { get; private set; } = "en";
    public int    Dpi                { get; private set; } = 300;
    public bool   AppendToCurrent    { get; private set; }
    public bool   AiProofread        { get; private set; }
    public bool   AiPreserveLayout   { get; private set; }
    public bool   AiDescribeImages   { get; private set; }

    private readonly PreferencesDb? _prefs;
    private readonly OcrProofreader? _proofreader;

    public PdfImportDialog(int totalPages, int textPages, bool hasActiveDocument = false,
        PreferencesDb? prefs = null, OcrProofreader? proofreader = null)
    {
        _prefs       = prefs;
        _proofreader = proofreader;

        try
        {
            try
            {
                InitializeComponent();
            }
            catch (Exception ex)
            {
                AppLogger.Error("PdfImportDialog", ex, "InitializeComponent failed");
                throw;
            }

            int imagePgs = totalPages - textPages;
            if (InfoLabel != null)
                InfoLabel.Text =
                    $"Found {totalPages} page(s): " +
                    $"{textPages} with extractable text, " +
                    $"{imagePgs} image-only (scanned).";

            // Smart default method
            if (textPages == totalPages && RbText != null)
                RbText.IsChecked = true;
            else if (textPages == 0 && RbOcr != null)
                RbOcr.IsChecked = true;
            else if (RbAuto != null)
                RbAuto.IsChecked = true;

            // Disable Append when no document is open
            if (!hasActiveDocument && RbAppend != null && RbNewDoc != null)
            {
                RbAppend.IsEnabled = false;
                RbNewDoc.IsChecked = true;
            }

            PopulateLangs();
            ApplyAiDefaults();
            UpdateOcrPanel();

            Loaded += (_, _) =>
            {
                // Focus on a visible control; can't focus on hidden OcrEngineCombo
                if (RbText != null && RbText.IsChecked == true) RbText.Focus();
                else if (RbOcr != null) RbOcr.Focus();
            };
        }
        catch (Exception ex)
        {
            AppLogger.Error("PdfImportDialog", ex, "Constructor failed: {0}", ex.Message);
            throw new InvalidOperationException($"PdfImportDialog constructor failed: {ex.Message}", ex);
        }
    }

    // -----------------------------------------------------------------
    // Language population — changes per selected OCR engine
    // -----------------------------------------------------------------

    private void PopulateLangs()
    {
        if (OcrEngineCombo == null || LangCombo == null) return;

        var engine = (OcrEngineCombo.SelectedItem as ComboBoxItem)?.Tag as string ?? "windows";

        LangCombo.Items.Clear();

        if (engine is "windows" or "tesseract" or "paddle")
        {
            try
            {
                var mgr = new LanguagePackManager();
                var packs = engine == "windows"
                    ? mgr.GetWindowsPacks()
                    : mgr.GetInstalledPacks(engine);

                foreach (var p in packs)
                    LangCombo.Items.Add(new ComboBoxItem
                    {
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

        // Fallback: combo still empty. Use a minimal common set.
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

        // Select English; fall back to first item.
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
    // AI defaults
    // -----------------------------------------------------------------

    private void ApplyAiDefaults()
    {
        if (_prefs is null) return;
        if (AiProofreadCheck == null || AiLayoutCheck == null || AiDescribeCheck == null || AiHint == null) return;

        bool aiOn = _prefs.GetSettingBool("prefs.ai_enabled", false);
        AiProofreadCheck.IsChecked = aiOn && _prefs.GetSettingBool("prefs.ai_proofread_ocr_default", false);
        AiLayoutCheck.IsChecked    = aiOn && _prefs.GetSettingBool("prefs.ai_preserve_layout_default", false);
        AiDescribeCheck.IsChecked  = aiOn && _prefs.GetSettingBool("prefs.ai_describe_images_default", false);
        AiProofreadCheck.IsEnabled = aiOn;
        AiLayoutCheck.IsEnabled    = aiOn;
        AiDescribeCheck.IsEnabled  = aiOn;
        AiHint.Text = aiOn
            ? "AI assistance uses your configured provider in Preferences → AI."
            : "Enable AI in Preferences → AI to use these options.";
    }

    // -----------------------------------------------------------------
    // Show/hide OCR options panel
    // -----------------------------------------------------------------

    private void OcrMethod_Checked(object sender, RoutedEventArgs e)
    {
        UpdateOcrPanel();
        PopulateLangs();
    }

    private void OcrMethod_Unchecked(object sender, RoutedEventArgs e) => UpdateOcrPanel();

    private void OcrEngine_Changed(object sender, SelectionChangedEventArgs e)
    {
        PopulateLangs();
    }

    private void UpdateOcrPanel()
    {
        if (RbOcr == null || RbAuto == null || OcrEnginePanel == null) return;
        // Show OCR engine panel when either OCR or Auto is selected
        // (Auto may decide to use OCR at runtime, so user needs to configure which engine to use)
        bool ocrActive = (RbOcr.IsChecked == true) || (RbAuto.IsChecked == true);
        OcrEnginePanel.Visibility = ocrActive ? Visibility.Visible : Visibility.Collapsed;
    }

    // -----------------------------------------------------------------
    // OK
    // -----------------------------------------------------------------

    private void Import_Click(object sender, RoutedEventArgs e)
    {
        Method = (RbText?.IsChecked == true) ? "text"
               : (RbOcr?.IsChecked == true) ? "ocr"
               :                              "auto";

        OcrEngine = (OcrEngineCombo?.SelectedItem as ComboBoxItem)?.Tag?.ToString() ?? "windows";

        OcrLanguage = (LangCombo?.SelectedItem as ComboBoxItem)?.Tag?.ToString()
                   ?? (LangCombo?.SelectedItem as ComboBoxItem)?.Content?.ToString()
                   ?? "en";

        Dpi = int.TryParse(
                  (DpiCombo?.SelectedItem as ComboBoxItem)?.Content?.ToString(), out var d)
              ? d : 300;

        AppendToCurrent = (RbAppend?.IsChecked == true);
        AiProofread     = (AiProofreadCheck?.IsChecked == true);
        AiPreserveLayout= (AiLayoutCheck?.IsChecked == true);
        AiDescribeImages= (AiDescribeCheck?.IsChecked == true);

        DialogResult    = true;
    }
}
