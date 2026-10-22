// PreferencesDialog — 12-tab preferences.
// Tabs: General, Appearance, Languages, Spelling, Grammar, OCR,
//       Scanning, Speech, Keyboard, Autocorrect, AI, Advanced.
// Uses a left ListBox + right content area (mirrors Python wx.Listbook).

using System;
using System.Collections.Generic;
using System.Linq;
using System.Windows;
using System.Windows.Automation;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Media;
using ScanMaster.Core.Preferences;
using ScanMaster.Core.Speech;
using ScanMaster.Core.Logging;

namespace ScanMaster.App.Dialogs;

public partial class PreferencesDialog : Window
{
    private readonly PreferencesDb _db;
    private readonly SpeechManager _speech;

    // ── Page controls — populated by BuildPages() ──────────────────────────

    // General
    private TextBox   _zoomBox       = null!;
    private TextBox   _linesBox      = null!;
    private CheckBox  _autosaveCheck = null!;
    private TextBox   _autosaveMin   = null!;

    // Languages
    private ComboBox  _docLangCombo  = null!;
    private ComboBox  _docDirCombo   = null!;

    // Appearance
    private RadioButton _themeLight = null!, _themeDark = null!, _themeSystem = null!;
    private RadioButton _tbIcons    = null!, _tbText    = null!, _tbBoth      = null!;
    private CheckBox    _showStatusbar = null!, _showSidebar = null!;

    // Spelling
    private ComboBox  _spellLangCombo   = null!;
    private CheckBox  _spellAsYouType   = null!;

    // Grammar
    private CheckBox  _grammarEnabled   = null!;
    private TextBox   _ltHost           = null!;
    private TextBox   _ltPort           = null!;

    // OCR — ListBox controls (accessible: all items visible, arrow-key navigation)
    private ListBox   _ocrEngineList    = null!;
    private ListBox   _ocrLangList      = null!;

    // Scanning
    private ComboBox  _scanDriverCombo  = null!;
    private ComboBox  _scanOperCombo    = null!;
    private ComboBox  _scanDpiCombo     = null!;
    private ComboBox  _scanColorCombo   = null!;
    private ComboBox  _scanModeCombo    = null!;
    private ComboBox  _scanInsertCombo  = null!;
    private ComboBox  _scanDestCombo    = null!;
    private ComboBox  _scanOcrEngCombo  = null!;
    private ComboBox  _scanOcrLangCombo = null!;
    private CheckBox  _scanBackground   = null!;
    private CheckBox  _scanPreview      = null!;
    private TextBox   _scanMaxAdf       = null!;

    // Scanning — image processing
    private CheckBox  _imgSplitFacing      = null!;
    private CheckBox  _imgCorrectOrient    = null!;
    private CheckBox  _imgDeskew           = null!;
    private CheckBox  _imgStraightenLines  = null!;
    private CheckBox  _imgCorrectRes       = null!;
    private CheckBox  _imgDetectEdges      = null!;
    private CheckBox  _imgWhitenBg         = null!;
    private CheckBox  _imgReduceNoise      = null!;
    private CheckBox  _imgRemoveBlur       = null!;
    private CheckBox  _imgCorrectTrapezoid = null!;
    private CheckBox  _imgFixInverted      = null!;
    private CheckBox  _imgConvertBw        = null!;
    private CheckBox  _imgRemoveColorMarks = null!;

    // Speech
    private ComboBox  _engineCombo      = null!;
    private ComboBox  _chunkGranCombo   = null!;
    private ComboBox  _voiceCombo       = null!;
    private Slider    _rateSlider       = null!;
    private TextBlock _rateLabel        = null!;
    private Slider    _volumeSlider     = null!;
    private CheckBox  _readOnMove       = null!;
    private TextBox   _pauseSentenceBox = null!;
    private TextBox   _pauseParaBox     = null!;
    private CheckBox  _hlWord           = null!;
    private TextBox   _hlWordColour     = null!;
    private CheckBox  _hlSentence       = null!;
    private TextBox   _hlSentenceColour = null!;
    private CheckBox  _hlParagraph      = null!;
    private TextBox   _hlParagraphColour= null!;
    private CheckBox  _trackInsertion   = null!;

    // Keyboard (display only — links to KeyboardManagerDialog)
    private ComboBox  _kbProfileCombo   = null!;

    // Autocorrect
    private CheckBox  _acEnabled        = null!;
    private CheckBox  _acOnSpace        = null!;
    private CheckBox  _acSentenceCase   = null!;

    // AI
    private CheckBox    _aiEnabled            = null!;
    private ComboBox    _aiProvider           = null!;
    private PasswordBox _aiApiKey             = null!;
    private ComboBox    _aiModel              = null!;
    private TextBox     _aiOllamaHost         = null!;
    private StackPanel  _aiOllamaRow          = null!;
    private Button      _aiRefreshModels      = null!;
    private TextBlock   _aiRefreshStatus      = null!;
    private CheckBox    _aiProofreadDefault   = null!;
    private CheckBox    _aiPreserveLayoutDef  = null!;
    private CheckBox    _aiDescribeImagesDef  = null!;
    private TextBlock   _aiVisionWarning      = null!;
    private TextBox     _aiPromptProofread    = null!;
    private TextBox     _aiPromptLayout       = null!;
    private TextBox     _aiPromptImageAlt     = null!;

    // OCR (cloud engine credentials)
    private PasswordBox _ocrMistralKey        = null!;
    private TextBox     _ocrMathpixAppId      = null!;
    private PasswordBox _ocrMathpixAppKey     = null!;
    private PasswordBox _ocrDatalabKey        = null!;
    private PasswordBox _ocrDoctlyKey         = null!;
    private PasswordBox _ocrTensorlakeKey     = null!;

    // Advanced
    private TextBox   _maxRecentBox     = null!;
    private CheckBox  _backupOnSave     = null!;
    private CheckBox  _confirmOverwrite = null!;
    private ComboBox  _logLevelCombo    = null!;

    // Page panels list (parallel with CategoryList items)
    private readonly List<StackPanel> _pages = new();

    // ── Constructor ───────────────────────────────────────────────────────────

    public PreferencesDialog(PreferencesDb db, SpeechManager speech)
    {
        _db     = db;
        _speech = speech;
        InitializeComponent();
        HelpDialog.BindF1(this, "preferences");
        BuildPages();
        LoadSettings();
        CategoryList.SelectedIndex = 0;
        Loaded += (_, _) => CategoryList.Focus();
    }

    // ── Page builder ──────────────────────────────────────────────────────────

    private void BuildPages()
    {
        AddPage("General",     BuildGeneralPage());
        AddPage("Appearance",  BuildAppearancePage());
        AddPage("Languages",   BuildLanguagesPage());
        AddPage("Spelling",    BuildSpellingPage());
        AddPage("Grammar",     BuildGrammarPage());
        AddPage("OCR",         BuildOcrPage());
        AddPage("Cloud OCR",   BuildCloudOcrPage());
        AddPage("Scanning",    BuildScanningPage());
        AddPage("Speech",         BuildSpeechPage());
        AddPage("Effect Presets", BuildEffectPresetsPage());
        AddPage("Keyboard",    BuildKeyboardPage());
        AddPage("Autocorrect", BuildAutocorrectPage());
        AddPage("AI",          BuildAiPage());
        AddPage("Advanced",    BuildAdvancedPage());
    }

    private void AddPage(string title, StackPanel page)
    {
        CategoryList.Items.Add(title);
        page.Visibility = Visibility.Collapsed;
        PageHost.Children.Add(page);
        _pages.Add(page);
    }

    private void CategoryList_SelectionChanged(object sender, SelectionChangedEventArgs e)
    {
        for (int i = 0; i < _pages.Count; i++)
            _pages[i].Visibility = i == CategoryList.SelectedIndex
                ? Visibility.Visible : Visibility.Collapsed;
    }

    // ── Individual pages ──────────────────────────────────────────────────────

    private StackPanel BuildGeneralPage()
    {
        var p = Page();
        p.Children.Add(H("General"));
        p.Children.Add(L("Default _zoom (%):"));
        p.Children.Add(_zoomBox = TB("100", "Default zoom percent", 80));
        p.Children.Add(L("_Lines per page (plain text import):"));
        p.Children.Add(_linesBox = TB("50", "Lines per page", 80));
        var row = Row();
        row.Children.Add(_autosaveCheck = CB("Enable _autosave every", "Enable autosave"));
        row.Children.Add(_autosaveMin   = TB("5", "Autosave interval minutes", 50));
        row.Children.Add(new TextBlock { Text = " min", VerticalAlignment = VerticalAlignment.Center });
        p.Children.Add(row);
        return p;
    }

    private StackPanel BuildAppearancePage()
    {
        var p = Page();
        p.Children.Add(H("Appearance"));
        p.Children.Add(L("Theme:"));
        var tRow = Row();
        tRow.Children.Add(_themeLight  = RB("_Light",  "Light",  "theme"));
        tRow.Children.Add(_themeDark   = RB("_Dark",   "Dark",   "theme"));
        tRow.Children.Add(_themeSystem = RB("_System", "System", "theme"));
        p.Children.Add(tRow);
        p.Children.Add(L("Toolbar style:"));
        var tbRow = Row();
        tbRow.Children.Add(_tbIcons = RB("_Icons only",  "icons", "tb"));
        tbRow.Children.Add(_tbText  = RB("_Text only",   "text",  "tb"));
        tbRow.Children.Add(_tbBoth  = RB("Icons + _Text","both",  "tb"));
        p.Children.Add(tbRow);
        p.Children.Add(_showStatusbar = CB("Show status _bar",  "Show status bar"));
        p.Children.Add(_showSidebar   = CB("Show page side_bar","Show sidebar"));
        return p;
    }

    private StackPanel BuildLanguagesPage()
    {
        var p = Page();
        p.Children.Add(H("Languages"));

        // Default document (content / proofing) language applied to new documents.
        p.Children.Add(L("Default document _language:"));
        _docLangCombo = new ComboBox { Width = 220, HorizontalAlignment = HorizontalAlignment.Left, Margin = Gap };
        AutomationProperties.SetName(_docLangCombo, "Default document language");
        foreach (var (tag, name) in DocLanguages())
            _docLangCombo.Items.Add(new ComboBoxItem { Content = name, Tag = tag });
        p.Children.Add(_docLangCombo);

        // Default writing direction applied to new documents.
        p.Children.Add(L("Default writing _direction:"));
        _docDirCombo = new ComboBox { Width = 220, HorizontalAlignment = HorizontalAlignment.Left, Margin = Gap };
        AutomationProperties.SetName(_docDirCombo, "Default writing direction");
        foreach (var (tag, name) in new[]
        {
            ("ltr",  "Left-to-right"),
            ("rtl",  "Right-to-left"),
            ("auto", "Automatic (detect per paragraph)"),
        })
            _docDirCombo.Items.Add(new ComboBoxItem { Content = name, Tag = tag });
        p.Children.Add(_docDirCombo);

        p.Children.Add(new TextBlock
        {
            Text = "Spell-check language is on the Spelling tab; OCR languages are on the OCR tab.\n" +
                   "The application interface is currently English only.",
            TextWrapping = TextWrapping.Wrap, Foreground = Brushes.Gray,
            FontStyle = FontStyles.Italic, Margin = new Thickness(0, 12, 0, 0),
        });
        return p;
    }

    private StackPanel BuildSpellingPage()
    {
        var p = Page();
        p.Children.Add(H("Spelling"));
        p.Children.Add(L("Spell-check _language:"));
        _spellLangCombo = new ComboBox { Width = 200, HorizontalAlignment = HorizontalAlignment.Left, Margin = Gap };
        AutomationProperties.SetName(_spellLangCombo, "Spell check language");
        foreach (var (tag, name) in DocLanguages())
            _spellLangCombo.Items.Add(new ComboBoxItem { Content = name, Tag = tag });
        p.Children.Add(_spellLangCombo);
        p.Children.Add(_spellAsYouType = CB("Spell-check as you _type", "Spell check as you type"));
        return p;
    }

    private StackPanel BuildGrammarPage()
    {
        var p = Page();
        p.Children.Add(H("Grammar"));
        p.Children.Add(_grammarEnabled = CB("Enable _grammar check (requires LanguageTool)", "Enable grammar check"));
        p.Children.Add(L("LanguageTool _host:"));
        p.Children.Add(_ltHost = TB("localhost", "LanguageTool host", 200));
        p.Children.Add(L("_Port:"));
        p.Children.Add(_ltPort = TB("8081", "LanguageTool port", 80));
        return p;
    }

    private StackPanel BuildOcrPage()
    {
        var p = Page();
        p.Children.Add(H("OCR"));

        // ── Engine — ListBox (local + cloud engines). Arrow-key navigation. ──
        p.Children.Add(L("Default OCR _engine:"));
        _ocrEngineList = new ListBox
        {
            Width                 = 320,
            HorizontalAlignment   = HorizontalAlignment.Left,
            Margin                = Gap,
            SelectionMode         = SelectionMode.Single,
            Height                = 168,   // ~8 items
        };
        AutomationProperties.SetName(_ocrEngineList, "Default OCR engine");
        foreach (var (t, n) in new[]
        {
            (ScanMaster.Core.Ocr.OcrDispatcher.KeyWindows,    "Windows OCR (built-in)"),
            (ScanMaster.Core.Ocr.OcrDispatcher.KeyTesseract,  "Tesseract"),
            (ScanMaster.Core.Ocr.OcrDispatcher.KeyPaddle,     "PaddleOCR"),
            (ScanMaster.Core.Ocr.OcrDispatcher.KeyMistral,    "Mistral OCR (cloud)"),
            (ScanMaster.Core.Ocr.OcrDispatcher.KeyMathpix,    "Mathpix (cloud)"),
            (ScanMaster.Core.Ocr.OcrDispatcher.KeyDatalab,    "Datalab Marker (cloud — coming soon)"),
            (ScanMaster.Core.Ocr.OcrDispatcher.KeyDoctly,     "Doctly.ai (cloud — coming soon)"),
            (ScanMaster.Core.Ocr.OcrDispatcher.KeyTensorlake, "Tensorlake (cloud — coming soon)"),
            (ScanMaster.Core.Ocr.OcrDispatcher.KeyLlmVision,  "AI Vision (uses AI provider)"),
        })
        {
            _ocrEngineList.Items.Add(new ListBoxItem
            {
                Content = n,
                Tag     = t,
                Padding = new Thickness(6, 3, 6, 3),
            });
        }
        _ocrEngineList.SelectionChanged += (_, _) =>
            RefreshOcrLangList(_ocrEngineList, _ocrLangList);
        p.Children.Add(_ocrEngineList);

        // Cloud OCR credentials live on the dedicated "Cloud OCR" tab.
        p.Children.Add(new TextBlock
        {
            Text       = "Cloud engine API keys are on the Cloud OCR tab.",
            Foreground = Brushes.Gray,
            FontStyle  = FontStyles.Italic,
            Margin     = new Thickness(0, 4, 0, 4),
        });

        // ── Language — scrollable ListBox (shows installed packs for selected engine) ─
        p.Children.Add(L("Default OCR _language:"));
        _ocrLangList = new ListBox
        {
            Width               = 260,
            HorizontalAlignment = HorizontalAlignment.Left,
            Margin              = Gap,
            SelectionMode       = SelectionMode.Single,
            Height              = 160,    // ~8 items; scrollbar appears automatically
        };
        AutomationProperties.SetName(_ocrLangList, "Default OCR language");
        p.Children.Add(_ocrLangList);

        // ── Manage packs button ───────────────────────────────────────────────────
        var manageBtn = new Button
        {
            Content             = "Manage Language _Packs…",
            HorizontalAlignment = HorizontalAlignment.Left,
            Margin              = Gap,
        };
        AutomationProperties.SetName(manageBtn, "Manage language packs");
        manageBtn.Click += (_, _) =>
        {
            new LanguagePacksDialog { Owner = this }.ShowDialog();
            RefreshOcrLangList(_ocrEngineList, _ocrLangList);
        };
        p.Children.Add(manageBtn);

        p.Children.Add(new TextBlock
        {
            Text       = "Scan DPI and driver settings are on the Scanning tab.",
            Foreground = Brushes.Gray,
            Margin     = Gap,
            FontStyle  = FontStyles.Italic,
        });
        return p;
    }

    private StackPanel BuildCloudOcrPage()
    {
        var p = Page();
        p.Children.Add(H("Cloud OCR"));
        p.Children.Add(new TextBlock
        {
            Text       = "API keys for the cloud OCR engines. The key is stored locally in your "
                       + "preferences database and sent only to the named provider's endpoint.",
            TextWrapping = TextWrapping.Wrap,
            Foreground = Brushes.Gray,
            FontStyle  = FontStyles.Italic,
            Margin     = new Thickness(0, 0, 0, 8),
        });

        // Mistral OCR
        p.Children.Add(H2("Mistral OCR"));
        p.Children.Add(L("API _key:"));
        _ocrMistralKey = new PasswordBox { Width = 360, HorizontalAlignment = HorizontalAlignment.Left, Margin = Gap };
        AutomationProperties.SetName(_ocrMistralKey, "Mistral OCR API key");
        p.Children.Add(_ocrMistralKey);

        // Mathpix (two-field auth)
        p.Children.Add(H2("Mathpix"));
        p.Children.Add(L("App _ID:"));
        _ocrMathpixAppId = TB("", "Mathpix App ID", 360);
        p.Children.Add(_ocrMathpixAppId);
        p.Children.Add(L("App k_ey:"));
        _ocrMathpixAppKey = new PasswordBox { Width = 360, HorizontalAlignment = HorizontalAlignment.Left, Margin = Gap };
        AutomationProperties.SetName(_ocrMathpixAppKey, "Mathpix App Key");
        p.Children.Add(_ocrMathpixAppKey);

        // Datalab
        p.Children.Add(H2("Datalab Marker"));
        p.Children.Add(L("API ke_y:"));
        _ocrDatalabKey = new PasswordBox { Width = 360, HorizontalAlignment = HorizontalAlignment.Left, Margin = Gap };
        AutomationProperties.SetName(_ocrDatalabKey, "Datalab API key");
        p.Children.Add(_ocrDatalabKey);

        // Doctly
        p.Children.Add(H2("Doctly.ai"));
        p.Children.Add(L("API key:"));
        _ocrDoctlyKey = new PasswordBox { Width = 360, HorizontalAlignment = HorizontalAlignment.Left, Margin = Gap };
        AutomationProperties.SetName(_ocrDoctlyKey, "Doctly API key");
        p.Children.Add(_ocrDoctlyKey);

        // Tensorlake
        p.Children.Add(H2("Tensorlake"));
        p.Children.Add(L("AP_I key:"));
        _ocrTensorlakeKey = new PasswordBox { Width = 360, HorizontalAlignment = HorizontalAlignment.Left, Margin = Gap };
        AutomationProperties.SetName(_ocrTensorlakeKey, "Tensorlake API key");
        p.Children.Add(_ocrTensorlakeKey);

        // AI Vision OCR (reuses the AI tab's provider/model/key — no extra fields here)
        p.Children.Add(H2("AI Vision OCR"));
        p.Children.Add(new TextBlock
        {
            Text       = "The 'AI Vision' OCR engine reuses the provider, model, and API key "
                       + "you configure on the AI tab. Pick a vision-capable model "
                       + "(e.g. llava, qwen2-vl on Ollama; gpt-4o, claude-3.5-sonnet, gemini-1.5-pro) "
                       + "to enable image-to-text via the AI provider.",
            TextWrapping = TextWrapping.Wrap,
            Margin       = new Thickness(0, 0, 0, 8),
        });
        return p;
    }

    // Refreshes the language ListBox to show installed packs for the selected engine.
    // Used by the OCR preferences page.
    private static void RefreshOcrLangList(ListBox engList, ListBox langList)
    {
        var engine = (engList.SelectedItem as ListBoxItem)?.Tag as string ?? "windows";
        var saved  = (langList.SelectedItem as ListBoxItem)?.Tag as string ?? string.Empty;
        var packs  = new ScanMaster.Core.Ocr.LanguagePackManager().GetInstalledPacks(engine);
        langList.Items.Clear();
        foreach (var pack in packs)
            langList.Items.Add(new ListBoxItem
            {
                Content = $"{pack.DisplayName} ({pack.Code})",
                Tag     = pack.Code,
                Padding = new Thickness(6, 3, 6, 3),
            });
        SelectListByTag(langList, saved);
        if (langList.SelectedItem is null && langList.Items.Count > 0)
            langList.SelectedIndex = 0;
    }

    // Refreshes the language ComboBox for the Scanning page (still uses ComboBox).
    private static void RefreshOcrLangCombo(ComboBox engCombo, ComboBox langCombo)
    {
        var engine = (engCombo.SelectedItem as ComboBoxItem)?.Tag as string ?? "windows";
        var saved  = (langCombo.SelectedItem as ComboBoxItem)?.Tag as string ?? langCombo.Text;
        var packs  = new ScanMaster.Core.Ocr.LanguagePackManager().GetInstalledPacks(engine);
        langCombo.Items.Clear();
        foreach (var pack in packs)
            langCombo.Items.Add(new ComboBoxItem
            {
                Content = $"{pack.DisplayName} ({pack.Code})",
                Tag     = pack.Code,
            });
        SelectComboByTag(langCombo, saved);
        if (langCombo.SelectedItem is null && langCombo.Items.Count > 0)
            langCombo.SelectedIndex = 0;
    }

    private StackPanel BuildScanningPage()
    {
        var p = Page();
        p.Children.Add(H("Scanning"));

        p.Children.Add(L("Default _driver:"));
        _scanDriverCombo = Combo("Default scanner driver", 240,
            ("wia-default", "WIA Default (recommended)"),
            ("wia1",        "WIA 1.0 (legacy devices)"),
            ("wia2",        "WIA 2.0"),
            ("twain",       "TWAIN"));
        p.Children.Add(_scanDriverCombo);

        p.Children.Add(L("Default _operation:"));
        _scanOperCombo = Combo("Default operation", 220,
            ("scan",     "Scan Only"),
            ("scan-ocr", "Scan and Recognize"),
            ("ocr",      "Recognize Only"));
        p.Children.Add(_scanOperCombo);

        p.Children.Add(L("Default _DPI:"));
        _scanDpiCombo = Combo("Default scan DPI", 130,
            ("75",  "75 DPI"),
            ("150", "150 DPI"),
            ("300", "300 DPI"),
            ("600", "600 DPI"));
        p.Children.Add(_scanDpiCombo);

        p.Children.Add(L("Default _colour mode:"));
        _scanColorCombo = Combo("Default colour mode", 180,
            ("color",     "Colour"),
            ("grayscale", "Grayscale"),
            ("bw",        "Black and White"));
        p.Children.Add(_scanColorCombo);

        p.Children.Add(L("Default scan _mode:"));
        _scanModeCombo = Combo("Default scan mode", 220,
            ("single", "Single Page"),
            ("adf",    "ADF Multi-Page"),
            ("manual", "Manual Multi-Page"),
            ("timed",  "Timed"));
        p.Children.Add(_scanModeCombo);

        p.Children.Add(L("Default _insert position:"));
        _scanInsertCombo = Combo("Default insert position", 200,
            ("after",  "After current page"),
            ("before", "Before current page"),
            ("begin",  "At beginning"),
            ("end",    "At end"));
        p.Children.Add(_scanInsertCombo);

        p.Children.Add(L("Default _destination:"));
        _scanDestCombo = Combo("Default destination", 180,
            ("current", "Current document"),
            ("new",     "New document"));
        p.Children.Add(_scanDestCombo);

        p.Children.Add(Sep());
        p.Children.Add(H2("OCR defaults (when 'Scan and Recognize' is selected)"));

        p.Children.Add(L("Default OCR _engine:"));
        _scanOcrEngCombo = Combo("Default OCR engine for scanning", 220,
            ("windows",   "Windows OCR (built-in)"),
            ("tesseract", "Tesseract"),
            ("paddle",    "PaddleOCR"));
        _scanOcrEngCombo.SelectionChanged += (_, _) => RefreshOcrLangCombo(_scanOcrEngCombo, _scanOcrLangCombo);
        p.Children.Add(_scanOcrEngCombo);

        p.Children.Add(L("Default OCR _language:"));
        _scanOcrLangCombo = new ComboBox { Width = 220, HorizontalAlignment = HorizontalAlignment.Left,
            Margin = Gap, IsEditable = true };
        AutomationProperties.SetName(_scanOcrLangCombo, "Default OCR language for scanning");
        p.Children.Add(_scanOcrLangCombo);

        p.Children.Add(Sep());

        p.Children.Add(_scanBackground = CB("Scan in _background by default", "Scan in background by default"));
        p.Children.Add(_scanPreview    = CB("Show _preview during scan",       "Show preview during scan"));

        var maxRow = Row();
        maxRow.Children.Add(new Label { Content = "Max _ADF pages:", Padding = new Thickness(0),
            VerticalAlignment = VerticalAlignment.Center, Margin = new Thickness(0,0,8,0) });
        maxRow.Children.Add(_scanMaxAdf = TB("50", "Max ADF pages", 60));
        p.Children.Add(maxRow);

        p.Children.Add(Sep());
        p.Children.Add(H2("Image Processing"));

        p.Children.Add(_imgSplitFacing      = CB("Split _facing pages",             "Split facing pages"));
        p.Children.Add(_imgCorrectOrient     = CB("Correct page _orientation",       "Correct page orientation"));
        p.Children.Add(_imgDeskew            = CB("_Deskew images",                  "Deskew images"));
        p.Children.Add(_imgStraightenLines   = CB("Straighten _text lines",          "Straighten text lines"));
        p.Children.Add(_imgCorrectRes        = CB("Correct image _resolution",       "Correct image resolution"));
        p.Children.Add(_imgDetectEdges       = CB("Detect page _edges",              "Detect page edges"));
        p.Children.Add(_imgWhitenBg          = CB("_Whiten background",              "Whiten background"));
        p.Children.Add(_imgReduceNoise       = CB("Reduce ISO _noise",               "Reduce ISO noise"));
        p.Children.Add(_imgRemoveBlur        = CB("Remove _motion blur",             "Remove motion blur"));
        p.Children.Add(_imgCorrectTrapezoid  = CB("Correct tra_pezoid distortions",  "Correct trapezoid distortions"));
        p.Children.Add(_imgFixInverted       = CB("Fix _inverted colors",            "Fix inverted colors"));
        p.Children.Add(_imgConvertBw         = CB("Convert to _black and white",     "Convert to black and white"));
        p.Children.Add(_imgRemoveColorMarks  = CB("Remove _color marks",             "Remove color marks"));

        return p;
    }

    // Helper: build a ComboBox from (tag, display) pairs
    private static ComboBox Combo(string automationName, double width,
        params (string Tag, string Name)[] items)
    {
        var cb = new ComboBox { Width = width, HorizontalAlignment = HorizontalAlignment.Left, Margin = new Thickness(0,0,0,8) };
        AutomationProperties.SetName(cb, automationName);
        foreach (var (tag, name) in items)
            cb.Items.Add(new ComboBoxItem { Content = name, Tag = tag });
        if (cb.Items.Count > 0) cb.SelectedIndex = 0;
        return cb;
    }

    private StackPanel BuildSpeechPage()
    {
        var p = Page();
        p.Children.Add(H("Speech"));

        p.Children.Add(L("Speech _engine:"));
        _engineCombo = new ComboBox { Width = 260, HorizontalAlignment = HorizontalAlignment.Left, Margin = Gap };
        AutomationProperties.SetName(_engineCombo, "Speech engine");
        _engineCombo.Items.Add(new ComboBoxItem { Content = "SAPI5 (System voices)",       Tag = "sapi5" });
        _engineCombo.Items.Add(new ComboBoxItem { Content = "WinRT (Neural voices)",        Tag = "winrt" });
        _engineCombo.Items.Add(new ComboBoxItem { Content = "Supertonic (On-device neural)",Tag = "supertonic" });
        _engineCombo.Items.Add(new ComboBoxItem { Content = "Kokoro (On-device neural)",    Tag = "kokoro" });
        _engineCombo.Items.Add(new ComboBoxItem { Content = "Piper (On-device neural)",     Tag = "piper" });
        _engineCombo.SelectionChanged += EngineCombo_SelectionChanged;
        p.Children.Add(_engineCombo);

        p.Children.Add(L("Chunk _granularity:"));
        _chunkGranCombo = new ComboBox { Width = 200, HorizontalAlignment = HorizontalAlignment.Left, Margin = Gap };
        AutomationProperties.SetName(_chunkGranCombo, "Chunk granularity");
        foreach (var (label, tag) in new[]
        {
            ("Sentence (default)", "4"),
            ("Character",          "1"),
            ("Word",               "2"),
            ("Line",               "3"),
            ("Paragraph",          "5"),
            ("Page",               "6"),
            ("Section",            "7"),
        })
            _chunkGranCombo.Items.Add(new ComboBoxItem { Content = label, Tag = tag });
        p.Children.Add(_chunkGranCombo);

        p.Children.Add(L("_Voice:"));
        _voiceCombo = new ComboBox { Width = 320, HorizontalAlignment = HorizontalAlignment.Left, Margin = Gap };
        AutomationProperties.SetName(_voiceCombo, "Voice");
        p.Children.Add(_voiceCombo);

        p.Children.Add(L("_Rate (−10 = slowest, 0 = normal, +10 = fastest):"));
        _rateSlider = new Slider { Minimum=-10, Maximum=10, Value=0, Width=300, HorizontalAlignment=HorizontalAlignment.Left, TickFrequency=1, IsSnapToTickEnabled=true, Margin=Gap };
        AutomationProperties.SetName(_rateSlider, "Speech rate, negative ten is slowest, zero is normal, positive ten is fastest");
        _rateLabel  = new TextBlock { Text="0", Margin=Gap };
        _rateSlider.ValueChanged += (_, e) => _rateLabel.Text = ((int)e.NewValue).ToString("+#;-#;0");
        p.Children.Add(_rateSlider);
        p.Children.Add(_rateLabel);

        p.Children.Add(L("_Volume (%):"));
        _volumeSlider = new Slider { Minimum=0, Maximum=100, Value=100, Width=300, HorizontalAlignment=HorizontalAlignment.Left, TickFrequency=10, IsSnapToTickEnabled=true, Margin=Gap };
        AutomationProperties.SetName(_volumeSlider, "Speech volume");
        p.Children.Add(_volumeSlider);

        p.Children.Add(_readOnMove = CB("Read _aloud when caret moves", "Read on caret move"));

        var pRow1 = Row();
        pRow1.Children.Add(new TextBlock { Text = "Pause after sentence:", VerticalAlignment = VerticalAlignment.Center, Margin = new Thickness(0,0,6,0) });
        pRow1.Children.Add(_pauseSentenceBox = TB("0", "Pause after sentence ms", 60));
        pRow1.Children.Add(new TextBlock { Text = " ms", VerticalAlignment = VerticalAlignment.Center });
        p.Children.Add(pRow1);

        var pRow2 = Row();
        pRow2.Children.Add(new TextBlock { Text = "Pause after paragraph:", VerticalAlignment = VerticalAlignment.Center, Margin = new Thickness(0,0,6,0) });
        pRow2.Children.Add(_pauseParaBox = TB("0", "Pause after paragraph ms", 60));
        pRow2.Children.Add(new TextBlock { Text = " ms", VerticalAlignment = VerticalAlignment.Center });
        p.Children.Add(pRow2);

        var openBtn = new Button { Content = "Open _Speech Settings…", HorizontalAlignment = HorizontalAlignment.Left, Padding = new Thickness(8,2,8,2), Margin = Gap };
        openBtn.Click += (_, _) =>
            MessageBox.Show("Open Speech Settings via the Speech menu.", "Speech Settings",
                MessageBoxButton.OK, MessageBoxImage.Information);
        p.Children.Add(openBtn);

        // Highlighting group
        p.Children.Add(Sep());
        p.Children.Add(H2("Highlighting"));

        p.Children.Add(ColourRow(ref _hlWord,      ref _hlWordColour,      "Highlight _word",      "#FFFF00"));
        p.Children.Add(ColourRow(ref _hlSentence,  ref _hlSentenceColour,  "Highlight _sentence",  "#FFF0A0"));
        p.Children.Add(ColourRow(ref _hlParagraph, ref _hlParagraphColour, "Highlight _paragraph", "#E8F4FF"));
        p.Children.Add(_trackInsertion = CB("_Track insertion pointer with speech", "Track insertion pointer"));

        return p;
    }

    private void EngineCombo_SelectionChanged(object sender, System.Windows.Controls.SelectionChangedEventArgs e)
    {
        var engineTag = GetComboTag(_engineCombo);
        if (engineTag != "supertonic" && engineTag != "kokoro" && engineTag != "piper") return;

        var addon = ScanMaster.Core.Addons.AddonCatalog.Find(engineTag)!;
        if (ScanMaster.Core.Addons.AddonManager.GetStatus(addon) == ScanMaster.Core.Addons.AddonStatus.Installed)
            return;

        // Models not yet downloaded — prompt the user
        var sizeMb = addon.EstimatedBytes / (1024.0 * 1024);
        var result = MessageBox.Show(
            $"{addon.DisplayName} requires downloading ~{sizeMb:F0} MB of neural model files.\n\n" +
            $"Once downloaded they are stored in the speech\\{engineTag} folder beside the application.\n\n" +
            "Download now?",
            $"{addon.DisplayName} Models Required",
            MessageBoxButton.YesNo,
            MessageBoxImage.Question);

        if (result != MessageBoxResult.Yes)
        {
            // Revert selection to SAPI5
            SelectComboByTag(_engineCombo, "sapi5");
            return;
        }

        var dlg = new AddonDownloadDialog(engineTag) { Owner = this };
        dlg.ShowDialog();

        if (!dlg.DownloadSucceeded)
        {
            // Download failed or cancelled — revert
            SelectComboByTag(_engineCombo, "sapi5");
        }
        else
        {
            // Refresh voice list now that models are present
            PopulateVoices();
        }
    }

    private StackPanel BuildKeyboardPage()
    {
        var p = Page();
        p.Children.Add(H("Keyboard"));
        p.Children.Add(L("Active _profile:"));
        _kbProfileCombo = new ComboBox { Width = 220, HorizontalAlignment = HorizontalAlignment.Left, Margin = Gap };
        AutomationProperties.SetName(_kbProfileCombo, "Keyboard profile");
        foreach (var prof in _db.GetKeyboardProfiles())
            _kbProfileCombo.Items.Add(new ComboBoxItem { Content = prof.Name, Tag = prof.Id.ToString() });
        SelectComboByTag(_kbProfileCombo, _db.GetActiveProfileId().ToString());
        p.Children.Add(_kbProfileCombo);
        var btn = new Button { Content = "Open _Keyboard Manager…", HorizontalAlignment = HorizontalAlignment.Left,
            Padding = new Thickness(8,2,8,2), Margin = Gap };
        btn.Click += (_, _) => MessageBox.Show("Open the Keyboard Manager via Tools → Keyboard Manager.", "Keyboard Manager", MessageBoxButton.OK, MessageBoxImage.Information);
        p.Children.Add(btn);
        return p;
    }

    private StackPanel BuildAutocorrectPage()
    {
        var p = Page();
        p.Children.Add(H("Autocorrect"));
        p.Children.Add(_acEnabled      = CB("Enable _autocorrect",                "Enable autocorrect"));
        p.Children.Add(_acOnSpace      = CB("Autocorrect on _space",               "Autocorrect on space"));
        p.Children.Add(_acSentenceCase = CB("Auto _sentence case after full stop", "Auto sentence case"));

        var manageBtn = new Button
        {
            Content             = "_Manage entries…",
            HorizontalAlignment = HorizontalAlignment.Left,
            Padding             = new Thickness(8, 2, 8, 2),
            Margin              = new Thickness(0, 10, 0, 0),
        };
        AutomationProperties.SetName(manageBtn, "Manage autocorrect entries");
        manageBtn.Click += (_, _) =>
            new AutocorrectDialog(_db, new ScanMaster.App.Input.AutocorrectManager(_db)) { Owner = this }
                .ShowDialog();
        p.Children.Add(manageBtn);
        return p;
    }

    private StackPanel BuildAiPage()
    {
        var p = Page();
        p.Children.Add(H("AI"));
        p.Children.Add(_aiEnabled = CB("Enable AI _features", "Enable AI features"));

        // Provider
        p.Children.Add(L("_Provider:"));
        _aiProvider = new ComboBox { Width = 220, HorizontalAlignment = HorizontalAlignment.Left, Margin = Gap };
        AutomationProperties.SetName(_aiProvider, "AI provider");
        foreach (var prov in ScanMaster.Core.Ai.AiProviderRegistry.All)
            _aiProvider.Items.Add(new ComboBoxItem { Content = prov.DisplayName, Tag = prov.Key });
        _aiProvider.SelectionChanged += (_, _) => OnAiProviderChanged();
        p.Children.Add(_aiProvider);

        // API key
        p.Children.Add(L("API _key:"));
        _aiApiKey = new PasswordBox { Width = 360, HorizontalAlignment = HorizontalAlignment.Left, Margin = Gap };
        AutomationProperties.SetName(_aiApiKey, "API key");
        // Save the previous provider's key on change so per-provider storage round-trips.
        _aiApiKey.LostFocus += (_, _) => StashCurrentProviderKey();
        p.Children.Add(_aiApiKey);

        // Ollama host (only visible when Ollama selected)
        _aiOllamaRow = new StackPanel { Orientation = Orientation.Vertical };
        _aiOllamaRow.Children.Add(L("Ollama _host:"));
        _aiOllamaRow.Children.Add(_aiOllamaHost = TB("http://localhost:11434", "Ollama host URL", 360));
        p.Children.Add(_aiOllamaRow);

        // Model — editable ComboBox so the user can type a custom model name.
        p.Children.Add(L("_Model:"));
        var modelRow = Row();
        _aiModel = new ComboBox
        {
            Width = 280,
            IsEditable = true,
            HorizontalAlignment = HorizontalAlignment.Left,
            Margin = new Thickness(0, 0, 8, 0),
        };
        AutomationProperties.SetName(_aiModel, "AI model");
        modelRow.Children.Add(_aiModel);
        _aiRefreshModels = new Button { Content = "_Refresh models", Width = 120 };
        AutomationProperties.SetName(_aiRefreshModels, "Refresh the list of available models");
        _aiRefreshModels.Click += async (_, _) => await RefreshAiModelsAsync();
        modelRow.Children.Add(_aiRefreshModels);
        p.Children.Add(modelRow);
        _aiRefreshStatus = new TextBlock
        {
            Margin = new Thickness(0, 0, 0, 8),
            Foreground = Brushes.Gray,
            FontStyle = FontStyles.Italic,
            TextWrapping = TextWrapping.Wrap,
        };
        AutomationProperties.SetName(_aiRefreshStatus, "Model list status");
        AutomationProperties.SetLiveSetting(_aiRefreshStatus, AutomationLiveSetting.Polite);
        p.Children.Add(_aiRefreshStatus);

        // Post-OCR defaults
        p.Children.Add(H2("Post-OCR defaults"));
        p.Children.Add(_aiProofreadDefault  = CB("Run AI _proofread after OCR by default",
            "Run AI proofread after OCR by default"));
        p.Children.Add(_aiPreserveLayoutDef = CB("Preserve exact _layout when proofreading",
            "Preserve exact layout when proofreading"));
        p.Children.Add(_aiDescribeImagesDef = CB("_Describe embedded images",
            "Describe embedded images with AI"));
        _aiVisionWarning = new TextBlock
        {
            Foreground = Brushes.DarkOrange,
            FontStyle  = FontStyles.Italic,
            TextWrapping = TextWrapping.Wrap,
            Margin = new Thickness(0, 0, 0, 8),
            Visibility = Visibility.Collapsed,
        };
        AutomationProperties.SetName(_aiVisionWarning, "Vision capability warning");
        AutomationProperties.SetLiveSetting(_aiVisionWarning, AutomationLiveSetting.Polite);
        p.Children.Add(_aiVisionWarning);
        _aiDescribeImagesDef.Checked   += (_, _) => UpdateVisionWarning();
        _aiDescribeImagesDef.Unchecked += (_, _) => UpdateVisionWarning();

        // Advanced (collapsed) — custom prompts
        var advExpander = new Expander
        {
            Header = "Advanced — custom prompts",
            Margin = new Thickness(0, 8, 0, 0),
            IsExpanded = false,
        };
        AutomationProperties.SetName(advExpander, "Advanced custom prompts");
        var advPanel = new StackPanel { Margin = new Thickness(4, 4, 4, 4) };
        advPanel.Children.Add(L("Proofread prompt:"));
        advPanel.Children.Add(_aiPromptProofread = MultiTB("Proofread prompt override"));
        advPanel.Children.Add(L("Layout-preserving extra:"));
        advPanel.Children.Add(_aiPromptLayout    = MultiTB("Layout-preserving prompt override"));
        advPanel.Children.Add(L("Image alt-text prompt:"));
        advPanel.Children.Add(_aiPromptImageAlt  = MultiTB("Image alt-text prompt override"));
        advExpander.Content = advPanel;
        p.Children.Add(advExpander);

        return p;
    }

    private static TextBox MultiTB(string name)
    {
        var tb = new TextBox
        {
            AcceptsReturn = true,
            TextWrapping  = TextWrapping.Wrap,
            Height        = 60,
            HorizontalAlignment = HorizontalAlignment.Stretch,
            VerticalScrollBarVisibility = ScrollBarVisibility.Auto,
            Margin = Gap,
        };
        AutomationProperties.SetName(tb, name);
        return tb;
    }

    private string _aiCurrentProviderForKey = string.Empty;

    private void UpdateVisionWarning()
    {
        if (_aiVisionWarning is null || _aiDescribeImagesDef is null || _aiProvider is null) return;
        if (_aiDescribeImagesDef.IsChecked != true)
        {
            _aiVisionWarning.Visibility = Visibility.Collapsed;
            return;
        }
        var key = GetComboTag(_aiProvider);
        var provider = key is null ? null : ScanMaster.Core.Ai.AiProviderRegistry.Get(key);
        if (provider is null || !provider.SupportsVision)
        {
            _aiVisionWarning.Text = "The selected provider does not advertise vision support — " +
                "Describe-images calls may fail unless you choose a vision-capable model.";
            _aiVisionWarning.Visibility = Visibility.Visible;
        }
        else
        {
            _aiVisionWarning.Text = $"{provider.DisplayName} supports vision — pick a vision-capable model in the list above.";
            _aiVisionWarning.Visibility = Visibility.Visible;
        }
    }

    private void OnAiProviderChanged()
    {
        // Stash whatever's in the key box under the previously selected provider.
        StashCurrentProviderKey();

        var key = GetComboTag(_aiProvider) ?? ScanMaster.Core.Ai.AiProviderKeys.OpenAi;
        _aiCurrentProviderForKey = key;

        // Hydrate the API-key field from the per-provider stored key.
        _aiApiKey.Password = _db.GetSetting($"prefs.ai_api_key_{key}") ?? string.Empty;

        // Show/hide Ollama host row.
        var provider = ScanMaster.Core.Ai.AiProviderRegistry.Get(key);
        _aiOllamaRow.Visibility = provider?.RequiresBaseUrl == true ? Visibility.Visible : Visibility.Collapsed;

        // Clear model list (user must Refresh to populate for the new provider).
        _aiModel.Items.Clear();
        _aiModel.Text = _db.GetSetting("prefs.ai_model") ?? string.Empty;
        _aiRefreshStatus.Text = "Click Refresh to fetch this provider's models.";
        UpdateVisionWarning();
    }

    private void StashCurrentProviderKey()
    {
        if (string.IsNullOrEmpty(_aiCurrentProviderForKey)) return;
        _db.SetSetting($"prefs.ai_api_key_{_aiCurrentProviderForKey}",
            _aiApiKey.Password?.Trim() ?? string.Empty);
    }

    // Display suffix appended to model IDs known to be usable at no cost — see
    // IsFreeModel for the per-provider rules. Kept as a constant so both the
    // populate path and the strip-on-save path stay in sync.
    private const string FreeSuffix = "— free";

    /// <summary>Provider-aware "is this model billed?" heuristic. Only returns
    /// true when we can determine "free" with certainty:
    /// <list type="bullet">
    ///   <item><description><b>OpenRouter</b> tags free models with a
    ///     <c>:free</c> suffix in the model id — authoritative.</description></item>
    ///   <item><description><b>Ollama</b> (local) — every model runs on the
    ///     user's own machine; nothing to bill.</description></item>
    /// </list>
    /// All other providers return false so we don't mislabel paid tiers as
    /// free (e.g. Anthropic + OpenAI never have free API tiers; Gemini's free
    /// tier depends on the key's project quotas, not the model id).</summary>
    private static bool IsFreeModel(string providerKey, string modelId)
    {
        if (string.IsNullOrEmpty(modelId)) return false;
        if (string.Equals(providerKey, ScanMaster.Core.Ai.AiProviderKeys.OpenRouter,
                          StringComparison.OrdinalIgnoreCase))
            return modelId.EndsWith(":free", StringComparison.OrdinalIgnoreCase);
        if (string.Equals(providerKey, ScanMaster.Core.Ai.AiProviderKeys.Ollama,
                          StringComparison.OrdinalIgnoreCase))
            return true;
        return false;
    }

    /// <summary>Removes the display-only "— free" suffix so the raw model id
    /// (which is what every provider's API expects) round-trips through
    /// _aiModel.Text without corruption.</summary>
    private static string StripFreeSuffix(string s)
    {
        if (string.IsNullOrEmpty(s)) return s ?? string.Empty;
        var idx = s.IndexOf("  " + FreeSuffix, StringComparison.Ordinal);
        return idx < 0 ? s.Trim() : s.Substring(0, idx).Trim();
    }

    /// <summary>Finds the item in the combo that matches <paramref name="rawId"/>
    /// (with or without the display suffix) so the previously-selected model
    /// stays selected after a Refresh.</summary>
    private static string ReattachFreeSuffix(System.Collections.IList items, string rawId)
    {
        if (string.IsNullOrEmpty(rawId)) return rawId ?? string.Empty;
        foreach (var it in items)
        {
            if (it is string s && string.Equals(StripFreeSuffix(s), rawId, StringComparison.Ordinal))
                return s;
        }
        return rawId;
    }

    private async System.Threading.Tasks.Task RefreshAiModelsAsync()
    {
        var key = GetComboTag(_aiProvider) ?? ScanMaster.Core.Ai.AiProviderKeys.OpenAi;
        var provider = ScanMaster.Core.Ai.AiProviderRegistry.Get(key);
        if (provider is null)
        {
            _aiRefreshStatus.Text = "Unknown provider.";
            return;
        }
        if (provider.RequiresApiKey && string.IsNullOrWhiteSpace(_aiApiKey.Password))
        {
            _aiRefreshStatus.Text = "Enter an API key first.";
            return;
        }

        var cfg = new ScanMaster.Core.Ai.AiProviderConfig(
            ApiKey: _aiApiKey.Password,
            BaseUrl: provider.RequiresBaseUrl ? _aiOllamaHost.Text.Trim() : null,
            Model: _aiModel.Text.Trim());

        _aiRefreshModels.IsEnabled = false;
        _aiRefreshStatus.Text = $"Fetching models from {provider.DisplayName}…";
        try
        {
            var models = await provider.ListModelsAsync(cfg).ConfigureAwait(true);
            var keepText = StripFreeSuffix(_aiModel.Text);
            _aiModel.Items.Clear();
            int freeCount = 0;
            foreach (var m in models)
            {
                var isFree = IsFreeModel(key, m);
                if (isFree) freeCount++;
                _aiModel.Items.Add(isFree ? $"{m}  {FreeSuffix}" : m);
            }
            _aiModel.Text = string.IsNullOrEmpty(keepText) && models.Count > 0
                ? (string)_aiModel.Items[0]!
                : ReattachFreeSuffix(_aiModel.Items, keepText);
            _aiRefreshStatus.Text = freeCount > 0
                ? $"Loaded {models.Count} model(s) ({freeCount} free) at {DateTime.Now:HH:mm:ss}."
                : $"Loaded {models.Count} model(s) at {DateTime.Now:HH:mm:ss}.";
        }
        catch (Exception ex)
        {
            AppLogger.Warn("AI", "Refresh models failed: {0}", ex.Message);
            _aiRefreshStatus.Text = $"Failed: {ex.Message}";
        }
        finally
        {
            _aiRefreshModels.IsEnabled = true;
            // Move focus to the models combo so the user can pick immediately
            // without groping back to it. Deferred to Input priority so it
            // lands AFTER the button's re-enable + status-label re-render,
            // otherwise WPF may bounce focus back to whatever it was on when
            // the click handler entered.
            Dispatcher.BeginInvoke(new Action(() =>
            {
                _aiModel.Focus();
                Keyboard.Focus(_aiModel);
            }), System.Windows.Threading.DispatcherPriority.Input);
        }
    }

    private StackPanel BuildAdvancedPage()
    {
        var p = Page();
        p.Children.Add(H("Advanced"));
        var rr = Row();
        rr.Children.Add(new TextBlock { Text = "Max _recent files:", VerticalAlignment = VerticalAlignment.Center, Margin = new Thickness(0,0,6,0) });
        rr.Children.Add(_maxRecentBox = TB("10", "Max recent files", 60));
        p.Children.Add(rr);
        p.Children.Add(_backupOnSave     = CB("_Backup on save",         "Backup on save"));
        p.Children.Add(_confirmOverwrite = CB("_Confirm file overwrite", "Confirm overwrite"));
        p.Children.Add(L("_Log level:"));
        _logLevelCombo = Combo("Log level", 320,
            ("off",     "No logging"),
            ("info",    "Info (default)"),
            ("debug",   "Debug"),
            ("iotrace", "Input/Output (verbose, for troubleshooting)"));
        p.Children.Add(_logLevelCombo);
        return p;
    }

    // ── Load / Save ───────────────────────────────────────────────────────────

    private void LoadSettings()
    {
        // General
        _zoomBox.Text    = _db.GetSettingInt("prefs.default_zoom",    100).ToString();
        _linesBox.Text   = _db.GetSettingInt("prefs.lines_per_page",   50).ToString();
        _autosaveCheck.IsChecked = _db.GetSettingBool("prefs.autosave",  false);
        _autosaveMin.Text        = _db.GetSettingInt("prefs.autosave_interval", 5).ToString();

        // Languages
        SelectComboByTag(_docLangCombo, _db.GetSetting("prefs.default_doc_lang") ?? "en");
        SelectComboByTag(_docDirCombo,  _db.GetSetting("prefs.default_direction") ?? "ltr");

        // Appearance
        SetRadio(_db.GetSetting("prefs.theme") ?? "system", _themeLight, _themeDark, _themeSystem);
        SetRadio(_db.GetSetting("prefs.toolbar_style") ?? "both", _tbIcons, _tbText, _tbBoth);
        _showStatusbar.IsChecked = _db.GetSettingBool("prefs.show_statusbar", true);
        _showSidebar.IsChecked   = _db.GetSettingBool("prefs.show_sidebar",   true);

        // Spelling
        SelectComboByTag(_spellLangCombo, _db.GetSetting("prefs.spell_lang") ?? "en");
        _spellAsYouType.IsChecked = _db.GetSettingBool("prefs.spell_as_you_type", false);

        // Grammar
        _grammarEnabled.IsChecked = _db.GetSettingBool("prefs.grammar_enabled", false);
        _ltHost.Text = _db.GetSetting("prefs.lt_host") ?? "localhost";
        _ltPort.Text = _db.GetSettingInt("prefs.lt_port", 8081).ToString();

        // OCR
        SelectListByTag(_ocrEngineList, _db.GetSetting("prefs.ocr_engine") ?? "windows");
        RefreshOcrLangList(_ocrEngineList, _ocrLangList);
        SelectListByTag(_ocrLangList, _db.GetSetting("prefs.ocr_lang") ?? "en");

        // Scanning
        SelectComboByTag(_scanDriverCombo, _db.GetSetting("prefs.scan_driver")      ?? "wia-default");
        SelectComboByTag(_scanOperCombo,   _db.GetSetting("prefs.scan_operation")   ?? "scan-ocr");
        SelectComboByTag(_scanDpiCombo,    _db.GetSettingInt("prefs.scan_dpi", 300).ToString());
        SelectComboByTag(_scanColorCombo,  _db.GetSetting("prefs.scan_color_mode")  ?? "grayscale");
        SelectComboByTag(_scanModeCombo,   _db.GetSetting("prefs.scan_mode")        ?? "single");
        SelectComboByTag(_scanInsertCombo, _db.GetSetting("prefs.scan_insert_pos")  ?? "after");
        SelectComboByTag(_scanDestCombo,   _db.GetSetting("prefs.scan_destination") ?? "current");
        SelectComboByTag(_scanOcrEngCombo, _db.GetSetting("prefs.scan_ocr_engine")  ?? "windows");
        RefreshOcrLangCombo(_scanOcrEngCombo, _scanOcrLangCombo);
        SelectComboByTag(_scanOcrLangCombo, _db.GetSetting("prefs.scan_ocr_lang") ?? "en");
        _scanBackground.IsChecked = _db.GetSettingBool("prefs.scan_background", false);
        _scanPreview.IsChecked    = _db.GetSettingBool("prefs.scan_preview",    true);
        _scanMaxAdf.Text          = _db.GetSettingInt("prefs.scan_max_adf_pages", 50).ToString();

        // Scanning — image processing
        _imgSplitFacing.IsChecked      = _db.GetSettingBool("prefs.scan_split_facing",      false);
        _imgCorrectOrient.IsChecked    = _db.GetSettingBool("prefs.scan_correct_orient",    false);
        _imgDeskew.IsChecked           = _db.GetSettingBool("prefs.scan_deskew",            false);
        _imgStraightenLines.IsChecked  = _db.GetSettingBool("prefs.scan_straighten_lines",  false);
        _imgCorrectRes.IsChecked       = _db.GetSettingBool("prefs.scan_correct_res",       false);
        _imgDetectEdges.IsChecked      = _db.GetSettingBool("prefs.scan_detect_edges",      false);
        _imgWhitenBg.IsChecked         = _db.GetSettingBool("prefs.scan_whiten_bg",         false);
        _imgReduceNoise.IsChecked      = _db.GetSettingBool("prefs.scan_reduce_noise",      false);
        _imgRemoveBlur.IsChecked       = _db.GetSettingBool("prefs.scan_remove_blur",       false);
        _imgCorrectTrapezoid.IsChecked = _db.GetSettingBool("prefs.scan_correct_trapezoid", false);
        _imgFixInverted.IsChecked      = _db.GetSettingBool("prefs.scan_fix_inverted",      false);
        _imgConvertBw.IsChecked        = _db.GetSettingBool("prefs.scan_convert_bw",        false);
        _imgRemoveColorMarks.IsChecked = _db.GetSettingBool("prefs.scan_remove_color_marks",false);

        // Speech
        SelectComboByTag(_engineCombo, _db.GetSetting("prefs.speech_engine") ?? "sapi5");
        SelectComboByTag(_chunkGranCombo,
            _db.GetSettingInt("prefs.speech_chunk_granularity", 4).ToString());
        PopulateVoices();
        _rateSlider.Value   = Math.Clamp(_db.GetSettingInt("prefs.speech_rate", 0), -10, 10);
        _volumeSlider.Value = _db.GetSettingInt("prefs.speech_volume", 100);
        _readOnMove.IsChecked      = _db.GetSettingBool("prefs.speech_read_on_move", false);
        _pauseSentenceBox.Text     = _db.GetSettingInt("prefs.speech_pause_sentence",   0).ToString();
        _pauseParaBox.Text         = _db.GetSettingInt("prefs.speech_pause_paragraph",  0).ToString();
        _hlWord.IsChecked          = _db.GetSettingBool("prefs.speech_highlight_word",      true);
        _hlWordColour.Text         = _db.GetSetting("prefs.speech_highlight_word_colour")      ?? "#FFFF00";
        _hlSentence.IsChecked      = _db.GetSettingBool("prefs.speech_highlight_sentence",  false);
        _hlSentenceColour.Text     = _db.GetSetting("prefs.speech_highlight_sentence_colour") ?? "#FFF0A0";
        _hlParagraph.IsChecked     = _db.GetSettingBool("prefs.speech_highlight_paragraph", false);
        _hlParagraphColour.Text    = _db.GetSetting("prefs.speech_highlight_paragraph_colour") ?? "#E8F4FF";
        _trackInsertion.IsChecked  = _db.GetSettingBool("prefs.speech_track_insertion",  true);

        // Autocorrect
        _acEnabled.IsChecked      = _db.GetSettingBool("prefs.autocorrect_enabled",       true);
        _acOnSpace.IsChecked      = _db.GetSettingBool("prefs.autocorrect_on_space",       true);
        _acSentenceCase.IsChecked = _db.GetSettingBool("prefs.autocorrect_sentence_case", false);

        // AI
        _aiEnabled.IsChecked    = _db.GetSettingBool("prefs.ai_enabled", false);
        var savedProv = _db.GetSetting("prefs.ai_provider") ?? ScanMaster.Core.Ai.AiProviderKeys.OpenAi;
        SelectComboByTag(_aiProvider, savedProv);
        _aiCurrentProviderForKey = savedProv;
        // Hydrate API key: per-provider first, then legacy fallback (migrated below in SaveSettings).
        _aiApiKey.Password      = _db.GetSetting($"prefs.ai_api_key_{savedProv}")
                                  ?? _db.GetSetting("prefs.ai_api_key")
                                  ?? string.Empty;
        _aiOllamaHost.Text      = _db.GetSetting("prefs.ai_ollama_host")   ?? "http://localhost:11434";
        _aiModel.Items.Clear();
        var savedModel = _db.GetSetting("prefs.ai_model") ?? string.Empty;
        if (!string.IsNullOrEmpty(savedModel)) _aiModel.Items.Add(savedModel);
        _aiModel.Text = savedModel;
        var provider = ScanMaster.Core.Ai.AiProviderRegistry.Get(savedProv);
        _aiOllamaRow.Visibility = provider?.RequiresBaseUrl == true ? Visibility.Visible : Visibility.Collapsed;
        _aiRefreshStatus.Text = "Click Refresh to fetch this provider's models.";
        _aiProofreadDefault.IsChecked   = _db.GetSettingBool("prefs.ai_proofread_ocr_default",     false);
        _aiPreserveLayoutDef.IsChecked  = _db.GetSettingBool("prefs.ai_preserve_layout_default",   false);
        _aiDescribeImagesDef.IsChecked  = _db.GetSettingBool("prefs.ai_describe_images_default",   false);
        _aiPromptProofread.Text = _db.GetSetting("prefs.ai_proofread_prompt") ?? string.Empty;
        _aiPromptLayout.Text    = _db.GetSetting("prefs.ai_layout_prompt")    ?? string.Empty;
        _aiPromptImageAlt.Text  = _db.GetSetting("prefs.ai_image_alt_prompt") ?? string.Empty;
        UpdateVisionWarning();

        // OCR — cloud engine credentials
        _ocrMistralKey.Password    = _db.GetSetting("prefs.ocr_mistral_apikey")    ?? string.Empty;
        _ocrMathpixAppId.Text      = _db.GetSetting("prefs.ocr_mathpix_appid")     ?? string.Empty;
        _ocrMathpixAppKey.Password = _db.GetSetting("prefs.ocr_mathpix_appkey")    ?? string.Empty;
        _ocrDatalabKey.Password    = _db.GetSetting("prefs.ocr_datalab_apikey")    ?? string.Empty;
        _ocrDoctlyKey.Password     = _db.GetSetting("prefs.ocr_doctly_apikey")     ?? string.Empty;
        _ocrTensorlakeKey.Password = _db.GetSetting("prefs.ocr_tensorlake_apikey") ?? string.Empty;

        // Advanced
        _maxRecentBox.Text         = _db.GetSettingInt("prefs.max_recent_files", 10).ToString();
        _backupOnSave.IsChecked    = _db.GetSettingBool("prefs.backup_on_save",    false);
        _confirmOverwrite.IsChecked= _db.GetSettingBool("prefs.confirm_overwrite", true);
        // Fall back to the old bool (pre-v2.15.44) if the new setting was
        // never saved, so an existing user's choice isn't silently reset.
        var savedLogLevel = _db.GetSetting("prefs.log_level")
            ?? (_db.GetSettingBool("prefs.debug_logging", false) ? "debug" : "info");
        SelectComboByTag(_logLevelCombo, savedLogLevel);
    }

    private void SaveSettings()
    {
        // General
        if (int.TryParse(_zoomBox.Text,  out var z) && z is >= 25  and <= 400) _db.SetSetting("prefs.default_zoom",    z);
        if (int.TryParse(_linesBox.Text, out var l) && l > 0)                  _db.SetSetting("prefs.lines_per_page",  l);
        _db.SetSetting("prefs.autosave", _autosaveCheck.IsChecked == true);
        if (int.TryParse(_autosaveMin.Text, out var am)) _db.SetSetting("prefs.autosave_interval", am);

        // Languages
        _db.SetSetting("prefs.default_doc_lang",  GetComboTag(_docLangCombo) ?? "en");
        _db.SetSetting("prefs.default_direction", GetComboTag(_docDirCombo)  ?? "ltr");

        // Appearance
        _db.SetSetting("prefs.theme",         GetRadio(_themeLight, "light", _themeDark, "dark", _themeSystem, "system"));
        _db.SetSetting("prefs.toolbar_style",  GetRadio(_tbIcons,   "icons", _tbText,   "text",  _tbBoth,     "both"));
        _db.SetSetting("prefs.show_statusbar", _showStatusbar.IsChecked == true);
        _db.SetSetting("prefs.show_sidebar",   _showSidebar.IsChecked   == true);

        // Spelling
        _db.SetSetting("prefs.spell_lang",         GetComboTag(_spellLangCombo) ?? "en");
        _db.SetSetting("prefs.spell_as_you_type",  _spellAsYouType.IsChecked == true);

        // Grammar
        _db.SetSetting("prefs.grammar_enabled", _grammarEnabled.IsChecked == true);
        _db.SetSetting("prefs.lt_host",         _ltHost.Text.Trim());
        if (int.TryParse(_ltPort.Text, out var port)) _db.SetSetting("prefs.lt_port", port);

        // OCR
        _db.SetSetting("prefs.ocr_engine", GetListTag(_ocrEngineList) ?? "windows");
        _db.SetSetting("prefs.ocr_lang",   GetListTag(_ocrLangList)   ?? "en");

        // Scanning
        _db.SetSetting("prefs.scan_driver",      GetComboTag(_scanDriverCombo) ?? "wia-default");
        _db.SetSetting("prefs.scan_operation",   GetComboTag(_scanOperCombo)   ?? "scan-ocr");
        if (int.TryParse(GetComboTag(_scanDpiCombo), out var scanDpi)) _db.SetSetting("prefs.scan_dpi", scanDpi);
        _db.SetSetting("prefs.scan_color_mode",  GetComboTag(_scanColorCombo)  ?? "grayscale");
        _db.SetSetting("prefs.scan_mode",        GetComboTag(_scanModeCombo)   ?? "single");
        _db.SetSetting("prefs.scan_insert_pos",  GetComboTag(_scanInsertCombo) ?? "after");
        _db.SetSetting("prefs.scan_destination", GetComboTag(_scanDestCombo)   ?? "current");
        _db.SetSetting("prefs.scan_ocr_engine",  GetComboTag(_scanOcrEngCombo) ?? "windows");
        _db.SetSetting("prefs.scan_ocr_lang",    GetComboTag(_scanOcrLangCombo) ?? _scanOcrLangCombo.Text.Trim());
        _db.SetSetting("prefs.scan_background",  _scanBackground.IsChecked == true);
        _db.SetSetting("prefs.scan_preview",     _scanPreview.IsChecked    == true);
        if (int.TryParse(_scanMaxAdf.Text, out var maxAdf)) _db.SetSetting("prefs.scan_max_adf_pages", maxAdf);

        // Scanning — image processing
        _db.SetSetting("prefs.scan_split_facing",       _imgSplitFacing.IsChecked      == true);
        _db.SetSetting("prefs.scan_correct_orient",     _imgCorrectOrient.IsChecked    == true);
        _db.SetSetting("prefs.scan_deskew",             _imgDeskew.IsChecked           == true);
        _db.SetSetting("prefs.scan_straighten_lines",   _imgStraightenLines.IsChecked  == true);
        _db.SetSetting("prefs.scan_correct_res",        _imgCorrectRes.IsChecked       == true);
        _db.SetSetting("prefs.scan_detect_edges",       _imgDetectEdges.IsChecked      == true);
        _db.SetSetting("prefs.scan_whiten_bg",          _imgWhitenBg.IsChecked         == true);
        _db.SetSetting("prefs.scan_reduce_noise",       _imgReduceNoise.IsChecked      == true);
        _db.SetSetting("prefs.scan_remove_blur",        _imgRemoveBlur.IsChecked       == true);
        _db.SetSetting("prefs.scan_correct_trapezoid",  _imgCorrectTrapezoid.IsChecked == true);
        _db.SetSetting("prefs.scan_fix_inverted",       _imgFixInverted.IsChecked      == true);
        _db.SetSetting("prefs.scan_convert_bw",         _imgConvertBw.IsChecked        == true);
        _db.SetSetting("prefs.scan_remove_color_marks", _imgRemoveColorMarks.IsChecked == true);

        // Speech — stop any ongoing speech before switching engine to avoid deadlocks
        _speech.Stop();
        var engine = GetComboTag(_engineCombo) ?? "sapi5";
        _db.SetSetting("prefs.speech_engine", engine);
        _speech.UseEngine(engine);
        string? voice = null;
        if (_voiceCombo.SelectedItem is ComboBoxItem vi && vi.Content is string vn)
        { voice = vn; _db.SetSetting("prefs.voice", vn); _speech.SetVoice(vn); }
        var rate   = (int)_rateSlider.Value;
        var volume = (int)_volumeSlider.Value;
        _db.SetSetting("prefs.speech_rate",   rate);   _speech.SetRate(rate);
        _db.SetSetting("prefs.speech_volume", volume); _speech.SetVolume(volume);

        // Real fix: this block used to only write the legacy prefs.speech_*
        // keys, but MainWindow's startup logic (since v2.15.31) treats the
        // ACTIVE speech_profiles row as authoritative and overrides these
        // legacy keys with it whenever one exists -- so a voice/engine/rate
        // change made here took effect for the current session only and was
        // silently reverted on the next restart. Updating the active profile
        // (the same table SpeechSettingsDialog.Ok_Click writes to) keeps
        // both dialogs consistent with the single source of truth.
        var activeProfile = _db.GetActiveSpeechProfile();
        var updatedProfile = new ScanMaster.Core.Preferences.SpeechProfile(
            activeProfile?.Id ?? 0,
            activeProfile?.Name ?? "Default",
            engine,
            voice ?? activeProfile?.Voice ?? "",
            rate,
            volume,
            true,
            // This dialog has no output-device/pan/effects controls of its
            // own -- carry the existing profile's values through unchanged
            // rather than letting the record's defaults (null/0) silently
            // wipe a device/effect the user picked in Speech Settings.
            activeProfile?.OutputDeviceId,
            activeProfile?.Pan ?? 0f,
            activeProfile?.EffectsJson);
        _db.UpsertSpeechProfile(updatedProfile);
        _db.SetSetting("prefs.speech_read_on_move", _readOnMove.IsChecked == true);
        if (int.TryParse(_pauseSentenceBox.Text, out var ps)) _db.SetSetting("prefs.speech_pause_sentence",  ps);
        if (int.TryParse(_pauseParaBox.Text,     out var pp)) _db.SetSetting("prefs.speech_pause_paragraph", pp);
        _db.SetSetting("prefs.speech_highlight_word",               _hlWord.IsChecked      == true);
        _db.SetSetting("prefs.speech_highlight_word_colour",        _hlWordColour.Text.Trim());
        _db.SetSetting("prefs.speech_highlight_sentence",           _hlSentence.IsChecked  == true);
        _db.SetSetting("prefs.speech_highlight_sentence_colour",    _hlSentenceColour.Text.Trim());
        _db.SetSetting("prefs.speech_highlight_paragraph",          _hlParagraph.IsChecked == true);
        _db.SetSetting("prefs.speech_highlight_paragraph_colour",   _hlParagraphColour.Text.Trim());
        _db.SetSetting("prefs.speech_track_insertion",              _trackInsertion.IsChecked == true);

        if (GetComboTag(_chunkGranCombo) is string gs && int.TryParse(gs, out int gran))
        {
            _db.SetSetting("prefs.speech_chunk_granularity", gran);
            _speech.ChunkGranularity = (ScanMaster.Core.Speech.SpeechChunkGranularity)gran;
        }

        // Autocorrect
        _db.SetSetting("prefs.autocorrect_enabled",       _acEnabled.IsChecked      == true);
        _db.SetSetting("prefs.autocorrect_on_space",      _acOnSpace.IsChecked      == true);
        _db.SetSetting("prefs.autocorrect_sentence_case", _acSentenceCase.IsChecked == true);

        // AI
        var providerKey = GetComboTag(_aiProvider) ?? ScanMaster.Core.Ai.AiProviderKeys.OpenAi;
        _db.SetSetting("prefs.ai_enabled",      _aiEnabled.IsChecked == true);
        _db.SetSetting("prefs.ai_provider",     providerKey);
        // Per-provider API key — the active provider's box is saved here; other
        // providers' keys were stashed by OnAiProviderChanged when the user switched.
        // Trim: pasted keys often carry a trailing newline which makes providers
        // return 401 with an opaque body ("none of the models returned responses").
        _db.SetSetting($"prefs.ai_api_key_{providerKey}", _aiApiKey.Password?.Trim() ?? string.Empty);
        // Strip the display-only "— free" suffix — every provider's API
        // expects the raw model id.
        _db.SetSetting("prefs.ai_model",        StripFreeSuffix(_aiModel.Text));
        _db.SetSetting("prefs.ai_ollama_host",  _aiOllamaHost.Text.Trim());
        _db.SetSetting("prefs.ai_proofread_ocr_default",   _aiProofreadDefault.IsChecked   == true);
        _db.SetSetting("prefs.ai_preserve_layout_default", _aiPreserveLayoutDef.IsChecked  == true);
        _db.SetSetting("prefs.ai_describe_images_default", _aiDescribeImagesDef.IsChecked  == true);
        _db.SetSetting("prefs.ai_proofread_prompt", _aiPromptProofread.Text.Trim());
        _db.SetSetting("prefs.ai_layout_prompt",    _aiPromptLayout.Text.Trim());
        _db.SetSetting("prefs.ai_image_alt_prompt", _aiPromptImageAlt.Text.Trim());

        // OCR — cloud engine credentials. PasswordBox doesn't trim, and a
        // trailing newline pasted in from a credential manager will cause the
        // provider to reject every request (Mathpix in particular returns
        // HTTP 200 with an error body for stray-character keys → "203 blank
        // pages" before the engine-side throw was added).
        _db.SetSetting("prefs.ocr_mistral_apikey",    _ocrMistralKey.Password.Trim());
        _db.SetSetting("prefs.ocr_mathpix_appid",     _ocrMathpixAppId.Text.Trim());
        _db.SetSetting("prefs.ocr_mathpix_appkey",    _ocrMathpixAppKey.Password.Trim());
        _db.SetSetting("prefs.ocr_datalab_apikey",    _ocrDatalabKey.Password.Trim());
        _db.SetSetting("prefs.ocr_doctly_apikey",     _ocrDoctlyKey.Password.Trim());
        _db.SetSetting("prefs.ocr_tensorlake_apikey", _ocrTensorlakeKey.Password.Trim());

        // Advanced
        if (int.TryParse(_maxRecentBox.Text, out var mr)) _db.SetSetting("prefs.max_recent_files", mr);
        _db.SetSetting("prefs.backup_on_save",    _backupOnSave.IsChecked     == true);
        _db.SetSetting("prefs.confirm_overwrite", _confirmOverwrite.IsChecked == true);
        var logLevelTag = GetComboTag(_logLevelCombo) ?? "info";
        _db.SetSetting("prefs.log_level", logLevelTag);
        AppLogger.MinLevel = AppLogger.LevelFromTag(logLevelTag);

        // Keyboard — profile selection
        if (_kbProfileCombo.SelectedItem is ComboBoxItem kbItem
            && int.TryParse(kbItem.Tag as string, out var pid))
            _db.SetActiveProfileId(pid);
    }

    // ── Voices ────────────────────────────────────────────────────────────────

    private void PopulateVoices()
    {
        var saved = _db.GetSetting("prefs.voice") ?? string.Empty;
        _voiceCombo.Items.Clear();
        foreach (var v in _speech.GetVoices())
        {
            var item = new ComboBoxItem { Content = v.Name, ToolTip = $"{v.Language} — {v.Engine}" };
            _voiceCombo.Items.Add(item);
            if (v.Name == saved) _voiceCombo.SelectedItem = item;
        }
        if (_voiceCombo.SelectedItem is null && _voiceCombo.Items.Count > 0)
            _voiceCombo.SelectedIndex = 0;
    }

    // ── OK ────────────────────────────────────────────────────────────────────

    private void Ok_Click(object sender, RoutedEventArgs e)
    {
        SaveSettings();
        DialogResult = true;
    }

    // ── UI control helpers ────────────────────────────────────────────────────

    private static readonly Thickness Gap = new(0, 0, 0, 8);

    private static StackPanel Page() => new() { Orientation = Orientation.Vertical };
    private static StackPanel Row()  => new() { Orientation = Orientation.Horizontal, Margin = Gap };

    private static TextBlock H(string text) => new()
        { Text = text, FontSize = 14, FontWeight = FontWeights.SemiBold, Margin = new Thickness(0,0,0,10) };

    private static TextBlock H2(string text) => new()
        { Text = text, FontWeight = FontWeights.SemiBold, Margin = new Thickness(0,6,0,6) };

    private static Label L(string text) => new()
        { Content = text, Padding = new Thickness(0), Margin = new Thickness(0,4,0,2) };

    private static Separator Sep() => new() { Margin = new Thickness(0,8,0,8) };

    private static TextBox TB(string def, string name, double width) =>
        new TextBox
        {
            Text = def, Width = width, HorizontalAlignment = HorizontalAlignment.Left,
            Padding = new Thickness(4,2,4,2), Margin = Gap,
        }.Also(tb => AutomationProperties.SetName(tb, name));

    private static CheckBox CB(string content, string name) =>
        new CheckBox { Content = content, Margin = Gap }
            .Also(cb => AutomationProperties.SetName(cb, name));

    private static RadioButton RB(string content, string tag, string group) =>
        new RadioButton
        {
            Content = content, GroupName = group, Tag = tag,
            Margin = new Thickness(0, 0, 12, 0), VerticalAlignment = VerticalAlignment.Center,
        };

    // Returns a horizontal row with a CheckBox + colour TextBox
    private StackPanel ColourRow(ref CheckBox cb, ref TextBox tb, string label, string defColour)
    {
        var row = Row();
        cb = CB(label, label);
        cb.Margin = new Thickness(0, 0, 10, 0);
        row.Children.Add(cb);
        tb = TB(defColour, label + " colour", 80);
        tb.Margin = new Thickness(0);
        row.Children.Add(tb);
        return row;
    }

    private static void SelectComboByTag(ComboBox combo, string tag)
    {
        foreach (ComboBoxItem item in combo.Items)
            if (item.Tag as string == tag) { combo.SelectedItem = item; return; }
        if (combo.Items.Count > 0) combo.SelectedIndex = 0;
    }

    private static string? GetComboTag(ComboBox combo)
        => (combo.SelectedItem as ComboBoxItem)?.Tag as string;

    private static void SelectListByTag(ListBox list, string tag)
    {
        foreach (ListBoxItem item in list.Items)
            if (item.Tag as string == tag) { list.SelectedItem = item; return; }
        if (list.Items.Count > 0) list.SelectedIndex = 0;
    }

    private static string? GetListTag(ListBox list)
        => (list.SelectedItem as ListBoxItem)?.Tag as string;

    private static void SetRadio(string value, params object[] pairs)
    {
        // pairs: rb1, "tag1", rb2, "tag2", ...
        for (int i = 0; i < pairs.Length - 1; i += 2)
        {
            if (pairs[i] is RadioButton rb && pairs[i + 1] is string tag)
                rb.IsChecked = tag.Equals(value, StringComparison.OrdinalIgnoreCase);
        }
    }

    private static string GetRadio(params object[] pairs)
    {
        for (int i = 0; i < pairs.Length - 1; i += 2)
            if (pairs[i] is RadioButton { IsChecked: true } && pairs[i + 1] is string tag)
                return tag;
        return pairs.Length >= 2 && pairs[1] is string def ? def : string.Empty;
    }

    // ── Language list ─────────────────────────────────────────────────────────

    private static IEnumerable<(string tag, string name)> DocLanguages() => new[]
    {
        ("en",    "English"),
        ("en-US", "English (US)"),
        ("en-GB", "English (UK)"),
        ("af",    "Afrikaans"),
        ("ar",    "Arabic"),
        ("zh",    "Chinese"),
        ("fr",    "French"),
        ("de",    "German"),
        ("hi",    "Hindi"),
        ("it",    "Italian"),
        ("ja",    "Japanese"),
        ("ko",    "Korean"),
        ("nl",    "Dutch"),
        ("pl",    "Polish"),
        ("pt",    "Portuguese"),
        ("ru",    "Russian"),
        ("es",    "Spanish"),
        ("sv",    "Swedish"),
        ("tr",    "Turkish"),
    };
}

// ── Extension helper (avoids nested method calls) ─────────────────────────────
internal static class ControlExt
{
    internal static T Also<T>(this T self, Action<T> configure) { configure(self); return self; }
}
