using System;
using System.Collections.Generic;
using System.Linq;
using System.Windows;
using System.Windows.Controls;
using ScanMaster.Core.Ai;
using ScanMaster.Core.Logging;
using ScanMaster.Core.Ocr;
using ScanMaster.Core.Preferences;

namespace ScanMaster.App.Dialogs;

public partial class PdfImportDialog : Window
{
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

    private readonly (RadioButton rb, string method, string engine)[] _methodMap;

    public PdfImportDialog(int totalPages, int textPages, bool hasActiveDocument = false,
        PreferencesDb? prefs = null, OcrProofreader? proofreader = null)
    {
        _prefs       = prefs;
        _proofreader = proofreader;

        InitializeComponent();
        HelpDialog.BindF1(this, "pdf_import");

        _methodMap = new[]
        {
            (RbAuto,       "auto",  "windows"),
            (RbText,       "text",  ""),
            (RbWindows,    "ocr",   "windows"),
            (RbTesseract,  "ocr",   "tesseract"),
            (RbPaddle,     "ocr",   "paddle"),
            (RbMistralOcr, "ocr",   "mistral-ocr"),
            (RbMathpix,    "ocr",   "mathpix"),
            (RbDatalab,    "ocr",   "datalab"),
            (RbDoctly,     "ocr",   "doctly"),
            (RbTensorlake, "ocr",   "tensorlake"),
        };

        // Disable cloud OCR engines that don't have API keys configured.
        // Local engines (Windows OCR, Tesseract, PaddleOCR) are always available.
        string[] cloudEngines = { "mistral-ocr", "mathpix", "datalab", "doctly", "tensorlake" };
        foreach (var (rb, method, engine) in _methodMap)
        {
            rb.Checked   += Method_Changed;
            rb.Unchecked += Method_Changed;

            if (method != "ocr" || !cloudEngines.Contains(engine))
                continue;

            var ocrEng = OcrDispatcher.GetEngineInstance(engine, prefs);
            if (ocrEng is null || !ocrEng.Available)
            {
                rb.IsEnabled = false;
                rb.Content += " (not configured)";
            }
        }

        int imagePgs = totalPages - textPages;
        InfoLabel.Text =
            $"Found {totalPages} page(s): " +
            $"{textPages} with extractable text, " +
            $"{imagePgs} image-only (scanned).";

        // Smart default
        if (textPages == totalPages)
            RbText.IsChecked = true;
        else if (textPages == 0)
            RbWindows.IsChecked = true;
        else
            RbAuto.IsChecked = true;

        if (!hasActiveDocument)
        {
            RbAppend.IsEnabled = false;
            RbNewDoc.IsChecked = true;
        }

        PopulateLangs();
        ApplyAiDefaults();
        UpdateOcrOptionsPanel();

        Loaded += (_, _) =>
        {
            var selected = _methodMap.FirstOrDefault(m => m.rb.IsChecked == true).rb;
            selected?.Focus();
        };
    }

    // -----------------------------------------------------------------
    // Method radio button changed
    // -----------------------------------------------------------------

    private void Method_Changed(object sender, RoutedEventArgs e)
    {
        UpdateOcrOptionsPanel();
        PopulateLangs();
    }

    private void UpdateOcrOptionsPanel()
    {
        if (OcrOptionsPanel == null) return;
        var sel = SelectedEntry();
        bool isOcr = sel.method == "ocr" || sel.method == "auto";
        OcrOptionsPanel.Visibility = isOcr ? Visibility.Visible : Visibility.Collapsed;
    }

    private (string method, string engine) SelectedEntry()
    {
        foreach (var (rb, method, engine) in _methodMap)
            if (rb.IsChecked == true)
                return (method, engine);
        return ("auto", "windows");
    }

    // -----------------------------------------------------------------
    // Language population
    // -----------------------------------------------------------------

    private void PopulateLangs()
    {
        if (LangCombo == null) return;

        var sel = SelectedEntry();
        var engine = sel.engine;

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
            }
            catch (Exception ex)
            {
                AppLogger.Debug("Import", "Language pack enumerate failed ({0}): {1}", engine, ex.Message);
            }
        }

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

        bool aiOn = _prefs.GetSettingBool("prefs.ai_enabled", false);
        AiProofreadCheck.IsChecked = _prefs.GetSettingBool("prefs.ai_proofread_ocr_default", false);
        AiLayoutCheck.IsChecked    = _prefs.GetSettingBool("prefs.ai_preserve_layout_default", false);
        AiDescribeCheck.IsChecked  = _prefs.GetSettingBool("prefs.ai_describe_images_default", false);
        AiHint.Text = aiOn
            ? "AI assistance uses your configured provider in Preferences → AI."
            : "Configure an AI provider in Preferences → AI to use these options.";
    }

    // -----------------------------------------------------------------
    // OK
    // -----------------------------------------------------------------

    private void Import_Click(object sender, RoutedEventArgs e)
    {
        var sel = SelectedEntry();
        Method    = sel.method;
        OcrEngine = sel.engine;

        OcrLanguage = (LangCombo?.SelectedItem as ComboBoxItem)?.Tag?.ToString()
                   ?? (LangCombo?.SelectedItem as ComboBoxItem)?.Content?.ToString()
                   ?? "en";

        Dpi = int.TryParse(
                  (DpiCombo?.SelectedItem as ComboBoxItem)?.Content?.ToString(), out var d)
              ? d : 300;

        AppendToCurrent  = RbAppend.IsChecked == true;
        AiProofread      = AiProofreadCheck.IsChecked == true;
        AiPreserveLayout = AiLayoutCheck.IsChecked    == true;
        AiDescribeImages = AiDescribeCheck.IsChecked  == true;

        DialogResult = true;
    }
}
