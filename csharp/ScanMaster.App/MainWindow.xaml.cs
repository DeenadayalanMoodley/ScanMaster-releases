using System;
using System.Collections.Generic;
using System.ComponentModel;
using System.IO;
using System.Linq;
using System.Threading;
using System.Threading.Tasks;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Documents;
using System.Windows.Input;
using Microsoft.Win32;
using ScanMaster.App.Dialogs;
using ScanMaster.App.Editor;
using ScanMaster.App.Views;
using ScanMaster.App.Input;
using ScanMaster.App.Printing;
using ScanMaster.Core.Spelling;
using ScanMaster.Core;
using ScanMaster.Core.Dom;
using ScanMaster.Core.Export;
using ScanMaster.Core.Ocr;
using ScanMaster.Core.Preferences;
using ScanMaster.Core.Scanning;
using ScanMaster.Core.Speech;

// Alias DOM types that clash with WPF types
using DomBlock = ScanMaster.Core.Dom.Block;
using DomPage  = ScanMaster.Core.Dom.Page;
using DomRun   = ScanMaster.Core.Dom.Run;

namespace ScanMaster.App;

public partial class MainWindow : Window
{
    // -----------------------------------------------------------------
    // State
    // -----------------------------------------------------------------

    private readonly List<string>       _recentFiles   = new();
    private bool _suppressStyleComboEvent;
    private bool _suppressZoomComboEvent;
    private readonly SpeechManager     _speech        = new();
    private readonly PreferencesDb     _prefs         = new();
    private readonly SpellChecker      _spellChecker  = new();
    private readonly AutocorrectManager _autocorrect  = new();
    private KeyboardManager?           _keyboard;
    private CancellationTokenSource?   _speechCts;
    private FindReplaceDialog?         _findDlg;

    // -----------------------------------------------------------------
    // Commands
    // -----------------------------------------------------------------

    public ICommand NewDocumentCommand   { get; }
    public ICommand OpenCommand          { get; }
    public ICommand SaveCommand          { get; }
    public ICommand SaveAsCommand        { get; }
    public ICommand ExportAsCommand      { get; }
    public ICommand CloseTabCommand      { get; }
    public ICommand PageSetupCommand     { get; }
    public ICommand PrintCommand         { get; }
    public ICommand ExitCommand          { get; }
    public ICommand FindCommand          { get; }
    public ICommand ReplaceCommand       { get; }
    public ICommand WordCountCommand     { get; }
    public ICommand ZoomInCommand        { get; }
    public ICommand ZoomOutCommand       { get; }
    public ICommand ZoomResetCommand     { get; }
    public ICommand InsertPageBreakCommand  { get; }
    public ICommand InsertImageCommand      { get; }
    public ICommand InsertTableCommand      { get; }
    public ICommand InsertDateTimeCommand   { get; }
    public ICommand InsertSymbolCommand     { get; }
    public ICommand InsertSpecialCharCommand{ get; }
    public ICommand ParagraphStyleCommand   { get; }
    public ICommand StylesDialogCommand     { get; }
    public ICommand FontDialogCommand       { get; }
    public ICommand ParagraphDialogCommand  { get; }
    public ICommand ApplyHeadingCommand     { get; }
    public ICommand SpellCheckCommand       { get; }
    public ICommand GrammarCommand          { get; }
    public ICommand AutocorrectCommand      { get; }
    public ICommand SpeechSettingsCommand   { get; }
    public ICommand OcrSettingsCommand      { get; }
    public ICommand PreferencesCommand      { get; }
    public ICommand ScanCommand             { get; }
    public ICommand CameraCommand           { get; }
    public ICommand OcrPageCommand          { get; }
    public ICommand OcrAllCommand           { get; }
    public ICommand SpeakAllCommand         { get; }
    public ICommand SpeakSelectionCommand   { get; }
    public ICommand SpeakStopCommand        { get; }
    public ICommand SpeakWordCommand        { get; }
    public ICommand SpeakLineCommand        { get; }
    public ICommand SpeakParagraphCommand   { get; }
    public ICommand SpeakPageCommand        { get; }
    public ICommand HelpCommand             { get; }
    public ICommand KeyboardHelpCommand     { get; }
    public ICommand AboutCommand            { get; }

    // -----------------------------------------------------------------
    // Construction
    // -----------------------------------------------------------------

    public MainWindow()
    {
        // Wire commands before InitializeComponent so XAML bindings resolve
        NewDocumentCommand    = Cmd(_ => NewDocument());
        OpenCommand           = Cmd(_ => OpenDocument());
        SaveCommand           = Cmd(_ => SaveActiveDocument());
        SaveAsCommand         = Cmd(_ => SaveActiveDocumentAs());
        ExportAsCommand       = Cmd(_ => ExportAs());
        CloseTabCommand       = Cmd(_ => CloseActiveTab());
        PageSetupCommand      = Cmd(_ => ShowPageSetup());
        PrintCommand          = Cmd(_ => PrintDocument());
        ExitCommand           = Cmd(_ => Close());
        FindCommand           = Cmd(_ => ShowFindReplace(replaceMode: false));
        ReplaceCommand        = Cmd(_ => ShowFindReplace(replaceMode: true));
        WordCountCommand      = Cmd(_ => ShowWordCount());
        ZoomInCommand         = Cmd(_ => AdjustZoom(+25));
        ZoomOutCommand        = Cmd(_ => AdjustZoom(-25));
        ZoomResetCommand      = Cmd(_ => SetZoom(100));
        InsertPageBreakCommand   = Cmd(_ => InsertPageBreak());
        InsertImageCommand       = Cmd(_ => InsertImage());
        InsertTableCommand       = Cmd(_ => InsertTable());
        InsertDateTimeCommand    = Cmd(_ => InsertDateTime());
        InsertSymbolCommand      = Cmd(_ => ShowSymbolDialog());
        InsertSpecialCharCommand = Cmd(_ => ShowSymbolDialog());
        ParagraphStyleCommand    = Cmd(_ => ApplyStyleFromCombo());
        StylesDialogCommand      = Cmd(_ => StubDialog("Styles Manager — coming soon"));
        FontDialogCommand        = Cmd(_ => ShowFontDialog());
        ParagraphDialogCommand   = Cmd(_ => ShowParagraphDialog());
        ApplyHeadingCommand      = Cmd(p => ApplyHeading(p as string));
        SpellCheckCommand        = Cmd(_ => ShowSpellCheck());
        GrammarCommand           = Cmd(_ => StubDialog("Grammar — requires LanguageTool server"));
        AutocorrectCommand       = Cmd(_ => ShowAutocorrect());
        SpeechSettingsCommand    = Cmd(_ => ShowSpeechSettings());
        OcrSettingsCommand       = Cmd(_ => ShowPreferences());
        PreferencesCommand       = Cmd(_ => ShowPreferences());
        ScanCommand              = Cmd(_ => ScanDocument());
        CameraCommand            = Cmd(_ => StubDialog("Camera Capture — coming soon"));
        OcrPageCommand           = Cmd(_ => OcrCurrentPage());
        OcrAllCommand            = Cmd(_ => OcrAllPages());
        SpeakAllCommand          = Cmd(_ => SpeakAll());
        SpeakSelectionCommand    = Cmd(_ => SpeakSelection());
        SpeakStopCommand         = Cmd(_ => StopSpeech());
        SpeakWordCommand         = Cmd(_ => SpeakAtCaret(SpeakUnit.Word));
        SpeakLineCommand         = Cmd(_ => SpeakAtCaret(SpeakUnit.Line));
        SpeakParagraphCommand    = Cmd(_ => SpeakAtCaret(SpeakUnit.Paragraph));
        SpeakPageCommand         = Cmd(_ => SpeakAtCaret(SpeakUnit.Page));
        HelpCommand              = Cmd(_ => ShowHelp());
        KeyboardHelpCommand      = Cmd(_ => ShowKeyboardHelp());
        AboutCommand             = Cmd(_ => ShowAbout());

        DataContext = this;
        InitializeComponent();

        ZoomCombo.SelectedIndex = 2; // 100%
        MenuViewText.IsChecked = true;

        // Apply saved speech settings
        _speech.UseEngine(_prefs.GetSetting("prefs.speech_engine") ?? "sapi5");
        var savedVoice = _prefs.GetSetting("prefs.voice");
        if (savedVoice is not null) _speech.SetVoice(savedVoice);
        _speech.SetRate(_prefs.GetSettingInt("prefs.speech_rate", 200));
        _speech.SetVolume(_prefs.GetSettingInt("prefs.speech_volume", 100));

        // Load autocorrect rules and keyboard profile
        _autocorrect.ReloadRules(_prefs);
        _keyboard = new KeyboardManager(_prefs);

        // Load recent files
        foreach (var p in _prefs.GetRecentFiles())
            AddRecentFile(p);

        NewDocument();
    }

    // -----------------------------------------------------------------
    // Active document helpers
    // -----------------------------------------------------------------

    private DocumentView? ActiveView
        => DocumentTabs.SelectedContent as DocumentView;

    private ScanMasterRichTextBox? ActiveEditor
        => ActiveView?.Editor;

    private DocumentModel? ActiveModel
        => ActiveView?.Model;

    // -----------------------------------------------------------------
    // File operations
    // -----------------------------------------------------------------

    private void NewDocument()
    {
        var model = new DocumentModel();
        AddTab(model);
    }

    private void OpenDocument()
    {
        var dlg = new OpenFileDialog
        {
            Title  = "Open Document",
            Filter = "All Supported (*.smdx;*.smf;*.rtf;*.txt;*.docx;*.epub;*.html;*.pdf;*.md)|"
                   + "*.smdx;*.smf;*.rtf;*.txt;*.docx;*.epub;*.html;*.pdf;*.md|"
                   + "Scan Master XML (*.smdx)|*.smdx|"
                   + "Word Document (*.docx)|*.docx|"
                   + "EPUB eBook (*.epub)|*.epub|"
                   + "All files (*.*)|*.*",
        };
        if (dlg.ShowDialog() != true) return;
        OpenFile(dlg.FileName);
    }

    private void OpenFile(string path)
    {
        try
        {
            var model = DocumentModel.Load(path);
            AddTab(model);
            AddRecentFile(path);
        }
        catch (Exception ex)
        {
            MessageBox.Show($"Could not open '{Path.GetFileName(path)}':\n{ex.Message}",
                "Open Error", MessageBoxButton.OK, MessageBoxImage.Error);
        }
    }

    private void SaveActiveDocument()
    {
        var model = ActiveModel;
        if (model is null) return;
        if (model.FilePath is null)  { SaveActiveDocumentAs(); return; }
        SaveModel(model, model.FilePath);
    }

    private void SaveActiveDocumentAs()
    {
        var model = ActiveModel;
        if (model is null) return;
        var dlg = new SaveFileDialog
        {
            Title      = "Save As",
            Filter     = "Scan Master XML (*.smdx)|*.smdx|All files (*.*)|*.*",
            DefaultExt = ".smdx",
            FileName   = model.Title,
        };
        if (dlg.ShowDialog() != true) return;
        SaveModel(model, dlg.FileName);
    }

    private void ExportAs()
    {
        var model = ActiveModel;
        if (model is null) return;
        var dlg = new SaveFileDialog
        {
            Title      = "Export As",
            Filter     = "Word Document (*.docx)|*.docx|"
                       + "EPUB eBook (*.epub)|*.epub|"
                       + "HTML (*.html)|*.html|"
                       + "Plain Text (*.txt)|*.txt|"
                       + "Rich Text Format (*.rtf)|*.rtf|"
                       + "Markdown (*.md)|*.md|"
                       + "PDF (*.pdf)|*.pdf|"
                       + "All files (*.*)|*.*",
            DefaultExt = ".docx",
            FileName   = model.Title,
        };
        if (dlg.ShowDialog() != true) return;
        try
        {
            // Flush current page to DOM before exporting
            if (ActiveView is { } v)
            {
                var page  = v.Editor.ExtractPage(v.CurrentPageIndex + 1);
                var pages = new List<DomPage>(model.Dom.Pages) { [v.CurrentPageIndex] = page };
                model.ReplaceDocument(model.Dom with { Pages = pages });
            }
            ExportDispatcher.ExportFile(model.Dom, dlg.FileName);
            StatusFile.Text = $"Exported: {Path.GetFileName(dlg.FileName)}";
        }
        catch (Exception ex)
        {
            MessageBox.Show($"Export failed:\n{ex.Message}", "Export Error",
                MessageBoxButton.OK, MessageBoxImage.Error);
        }
    }

    private void SaveModel(DocumentModel model, string path)
    {
        // Flush current editor content into the DOM first
        if (ActiveView is { } view)
        {
            var page = view.Editor.ExtractPage(view.CurrentPageIndex + 1);
            var pages = new List<DomPage>(model.Dom.Pages)
            {
                [view.CurrentPageIndex] = page
            };
            model.ReplaceDocument(model.Dom with { Pages = pages });
        }

        try
        {
            model.Save(path);
            UpdateTitle();
            StatusFile.Text = $"Saved: {Path.GetFileName(path)}";
            AddRecentFile(path);
        }
        catch (Exception ex)
        {
            MessageBox.Show($"Could not save:\n{ex.Message}",
                "Save Error", MessageBoxButton.OK, MessageBoxImage.Error);
        }
    }

    // -----------------------------------------------------------------
    // Tab management
    // -----------------------------------------------------------------

    private void AddTab(DocumentModel model)
    {
        var view = new DocumentView(model);
        view.Editor.SelectionChanged += Editor_SelectionChanged;
        view.Editor.TextChanged      += Editor_TextChanged;
        view.Editor.KeyDown          += Editor_KeyDown;

        var header = new TabItemHeader(model);
        var item   = new TabItem { Header = header, Content = view };
        DocumentTabs.Items.Add(item);
        DocumentTabs.SelectedItem = item;
        view.Editor.Focus();
        UpdateTitle();
        RefreshPageSidebar();
    }

    private void CloseActiveTab()
    {
        if (DocumentTabs.SelectedItem is not TabItem item) return;
        if (item.Content is DocumentView { Model: { IsDirty: true } model })
        {
            var r = MessageBox.Show($"'{model.Title}' has unsaved changes. Save before closing?",
                "Unsaved Changes",
                MessageBoxButton.YesNoCancel, MessageBoxImage.Question);
            if (r == MessageBoxResult.Cancel) return;
            if (r == MessageBoxResult.Yes) SaveModel(model, model.FilePath ?? string.Empty);
        }
        DocumentTabs.Items.Remove(item);
        if (DocumentTabs.Items.Count == 0) NewDocument();
    }

    // -----------------------------------------------------------------
    // Heading / style application
    // -----------------------------------------------------------------

    private void ApplyHeading(string? level)
    {
        if (ActiveEditor?.CaretPosition?.Paragraph is not Paragraph para) return;
        var styleName = level switch
        {
            "1" => "Heading 1",
            "2" => "Heading 2",
            "3" => "Heading 3",
            "4" => "Heading 4",
            "5" => "Heading 5",
            "6" => "Heading 6",
            _   => "Normal",
        };
        var lvl = int.TryParse(level, out var n) && n > 0 ? n : 0;
        para.SetValue(ScanMasterRichTextBox.HeadingLevelProperty, lvl);
        para.SetValue(ScanMasterRichTextBox.StyleNameProperty, styleName);
        if (TryFindResource(styleName) is System.Windows.Style s) para.Style = s;
        UpdateStyleCombo(styleName);
    }

    // -----------------------------------------------------------------
    // Zoom
    // -----------------------------------------------------------------

    private int _zoomPct = 100;

    private void AdjustZoom(int delta) => SetZoom(_zoomPct + delta);

    private void SetZoom(int pct)
    {
        _zoomPct = Math.Clamp(pct, 25, 400);
        if (ActiveEditor is { } ed)
        {
            ed.LayoutTransform = new System.Windows.Media.ScaleTransform(_zoomPct / 100.0, _zoomPct / 100.0);
        }
        _suppressZoomComboEvent = true;
        ZoomCombo.Text = $"{_zoomPct}%";
        _suppressZoomComboEvent = false;
    }

    // -----------------------------------------------------------------
    // Insert operations
    // -----------------------------------------------------------------

    private void InsertPageBreak()
    {
        if (ActiveEditor is null) return;
        var para = new Paragraph();
        para.BreakPageBefore = true;
        // Insert after caret paragraph
        ActiveEditor.CaretPosition?.Paragraph?.SiblingBlocks.InsertAfter(
            ActiveEditor.CaretPosition.Paragraph, para);
    }

    private void InsertImage()
    {
        var dlg = new OpenFileDialog
        {
            Title  = "Insert Image",
            Filter = "Images (*.png;*.jpg;*.jpeg;*.bmp;*.gif)|*.png;*.jpg;*.jpeg;*.bmp;*.gif|All files|*.*",
        };
        if (dlg.ShowDialog() != true) return;

        var img = new System.Windows.Controls.Image();
        var src = new System.Windows.Media.Imaging.BitmapImage(new Uri(dlg.FileName));
        img.Source = src;
        img.MaxWidth = 600;
        img.Stretch = System.Windows.Media.Stretch.Uniform;

        var container = new BlockUIContainer(img);
        ActiveEditor?.Document?.Blocks?.Add(container);
    }

    private void InsertTable()
    {
        if (ActiveEditor is null) return;
        var dlg = new TableDialog { Owner = this };
        if (dlg.ShowDialog() != true) return;

        var table = new Table();
        for (int c = 0; c < dlg.Cols; c++) table.Columns.Add(new TableColumn());
        var rg = new TableRowGroup();
        table.RowGroups.Add(rg);
        for (int r = 0; r < dlg.Rows; r++)
        {
            var row = new TableRow();
            rg.Rows.Add(row);
            for (int c = 0; c < dlg.Cols; c++)
                row.Cells.Add(new TableCell(new Paragraph())
                {
                    BorderBrush     = System.Windows.Media.Brushes.Gray,
                    BorderThickness = new Thickness(0.5),
                    Padding         = new Thickness(4),
                });
        }
        ActiveEditor.Document?.Blocks?.Add(table);
    }

    private void InsertDateTime()
    {
        if (ActiveEditor is null) return;
        ActiveEditor.CaretPosition?.InsertTextInRun(DateTime.Now.ToString("f"));
    }

    // -----------------------------------------------------------------
    // Find / Replace
    // -----------------------------------------------------------------

    private void ShowFindReplace(bool replaceMode)
    {
        if (ActiveEditor is null) return;

        if (_findDlg is null || !_findDlg.IsVisible)
        {
            _findDlg = new FindReplaceDialog(ActiveEditor) { Owner = this };
            _findDlg.Show();
        }
        else
        {
            _findDlg.Activate();
        }
    }

    // -----------------------------------------------------------------
    // Word count
    // -----------------------------------------------------------------

    private void ShowWordCount()
    {
        var model = ActiveModel;
        if (model is null) return;
        int words = 0;
        foreach (var page in model.Dom.Pages)
            foreach (var block in page.Blocks)
                foreach (var run in block.Runs)
                    words += run.Text.Split(new[] { ' ', '\t', '\n', '\r' },
                        StringSplitOptions.RemoveEmptyEntries).Length;
        MessageBox.Show($"Words: {words}", "Word Count", MessageBoxButton.OK, MessageBoxImage.Information);
    }

    // -----------------------------------------------------------------
    // Preferences
    // -----------------------------------------------------------------

    private void ShowPreferences()
    {
        var dlg = new PreferencesDialog(_prefs, _speech) { Owner = this };
        if (dlg.ShowDialog() == true)
        {
            // Apply new zoom to active editor
            var zoom = _prefs.GetSettingInt("prefs.default_zoom", 100);
            SetZoom(zoom);
        }
    }

    // -----------------------------------------------------------------
    // Scan
    // -----------------------------------------------------------------

    private void ScanDocument()
    {
        var devices = ScannerManager.GetDevices();
        var dlg     = new ScanDialog(devices) { Owner = this };
        if (dlg.ShowDialog() != true || dlg.ScannedPages.Count == 0) return;

        foreach (var bytes in dlg.ScannedPages)
            InsertScannedPage(bytes);

        if (dlg.RunOcr && dlg.ScannedPages.Count > 0)
            OcrAllPages();
        return;
    }

    private async void ScanDocument_Legacy()
    {
        var devices = ScannerManager.GetDevices();
        if (devices.Count == 0)
        {
            MessageBox.Show(
                "No scanner found.\n\nMake sure your scanner is connected and drivers are installed.",
                "No Scanner", MessageBoxButton.OK, MessageBoxImage.Information);
            return;
        }

        IScannerDevice scanner;
        if (devices.Count == 1)
        {
            scanner = devices[0];
        }
        else
        {
            // Let user pick
            var pick = ShowDevicePicker(devices);
            if (pick is null) return;
            scanner = pick;
        }

        var opts = new ScanOptions
        {
            Dpi       = _prefs.GetSettingInt("prefs.scan_dpi", 300),
            ColorMode = "color",
        };

        StatusFile.Text = $"Scanning with {scanner.Name}…";
        try
        {
            var cts   = new CancellationTokenSource();
            var bytes = await scanner.ScanPageAsync(opts, cts.Token);
            InsertScannedPage(bytes);
            StatusFile.Text = "Scan complete.";
        }
        catch (Exception ex)
        {
            StatusFile.Text = "Scan failed.";
            MessageBox.Show($"Scan error:\n{ex.Message}", "Scan Error",
                MessageBoxButton.OK, MessageBoxImage.Error);
        }
    }

    private void InsertScannedPage(byte[] imageBytes)
    {
        var model = ActiveModel;
        if (model is null) return;

        var imgKey = $"images/scan_{DateTime.UtcNow:yyyyMMddHHmmss}.png";
        var imageData = new Dictionary<string, byte[]>(model.Dom.ImageData) { [imgKey] = imageBytes };

        var newPage = new DomPage
        {
            Number    = model.Dom.Pages.Count + 1,
            ImagePath = imgKey,
            Blocks    = new(),
        };

        var pages   = new List<DomPage>(model.Dom.Pages) { newPage };
        var updated = model.Dom with { Pages = pages, ImageData = imageData };
        model.ReplaceDocument(updated);
        model.MarkDirty();
        RefreshPageSidebar();
        ActiveView?.NavigateToPage(pages.Count - 1);
        UpdateTitle();
    }

    private static IScannerDevice? ShowDevicePicker(IReadOnlyList<IScannerDevice> devices)
    {
        // Simple combo-box dialog
        var dlg   = new Window
        {
            Title  = "Select Scanner",
            Width  = 360, Height = 150,
            WindowStartupLocation = WindowStartupLocation.CenterScreen,
            ResizeMode = ResizeMode.NoResize,
        };
        var panel = new StackPanel { Margin = new Thickness(12) };
        panel.Children.Add(new TextBlock { Text = "Choose scanner:", Margin = new Thickness(0,0,0,8) });
        var combo = new ComboBox { ItemsSource = devices.Select(d => d.Name).ToList(), SelectedIndex = 0 };
        panel.Children.Add(combo);
        var okBtn = new Button { Content = "OK", Width = 80, HorizontalAlignment = HorizontalAlignment.Right,
                                 Margin = new Thickness(0,12,0,0), IsDefault = true };
        okBtn.Click += (_, _) => { dlg.DialogResult = true; };
        panel.Children.Add(okBtn);
        dlg.Content = panel;
        return dlg.ShowDialog() == true ? devices[combo.SelectedIndex] : null;
    }

    // -----------------------------------------------------------------
    // OCR
    // -----------------------------------------------------------------

    private async void OcrCurrentPage()
    {
        var model = ActiveModel;
        var view  = ActiveView;
        if (model is null || view is null) return;

        var page = model.Dom.Pages.Count > view.CurrentPageIndex
            ? model.Dom.Pages[view.CurrentPageIndex]
            : null;

        if (page?.ImagePath is null ||
            !model.Dom.ImageData.TryGetValue(page.ImagePath, out var imgBytes))
        {
            MessageBox.Show("No scanned image on this page.",
                "OCR", MessageBoxButton.OK, MessageBoxImage.Information);
            return;
        }

        StatusFile.Text = "Running OCR…";
        try
        {
            var engine    = OcrDispatcher.GetEngine(_prefs.GetSetting("prefs.ocr_engine") ?? "windows");
            var lang      = _prefs.GetSetting("prefs.ocr_lang") ?? "en";
            var result    = await engine.RecognizeAsync(imgBytes, lang);

            // Insert OCR text as paragraphs
            var blocks = result.Text
                .Split('\n', System.StringSplitOptions.RemoveEmptyEntries)
                .Select(line => new DomBlock
                {
                    BlockKind = BlockType.Paragraph,
                    Style     = "Normal",
                    Runs      = new() { new DomRun { Text = line } },
                })
                .ToList();

            var pages = new List<DomPage>(model.Dom.Pages);
            pages[view.CurrentPageIndex] = pages[view.CurrentPageIndex] with { Blocks = blocks };
            model.ReplaceDocument(model.Dom with { Pages = pages });
            model.MarkDirty();
            view.LoadCurrentPage();
            StatusFile.Text = $"OCR complete — {blocks.Count} paragraphs.";
        }
        catch (Exception ex)
        {
            StatusFile.Text = "OCR failed.";
            MessageBox.Show($"OCR error:\n{ex.Message}", "OCR Error",
                MessageBoxButton.OK, MessageBoxImage.Error);
        }
    }

    private async void OcrAllPages()
    {
        var model = ActiveModel;
        if (model is null) return;

        var engine = OcrDispatcher.GetEngine(_prefs.GetSetting("prefs.ocr_engine") ?? "windows");
        var lang   = _prefs.GetSetting("prefs.ocr_lang") ?? "en";
        var pages  = new List<DomPage>(model.Dom.Pages);
        int done   = 0;

        for (int i = 0; i < pages.Count; i++)
        {
            var page = pages[i];
            if (page.ImagePath is null ||
                !model.Dom.ImageData.TryGetValue(page.ImagePath, out var imgBytes))
                continue;

            StatusFile.Text = $"OCR page {i + 1} of {pages.Count}…";
            try
            {
                var result = await engine.RecognizeAsync(imgBytes, lang);
                var blocks = result.Text
                    .Split('\n', System.StringSplitOptions.RemoveEmptyEntries)
                    .Select(line => new DomBlock
                    {
                        BlockKind = BlockType.Paragraph,
                        Style     = "Normal",
                        Runs      = new() { new DomRun { Text = line } },
                    })
                    .ToList();
                pages[i] = page with { Blocks = blocks };
                done++;
            }
            catch { /* skip unreadable pages */ }
        }

        model.ReplaceDocument(model.Dom with { Pages = pages });
        model.MarkDirty();
        ActiveView?.LoadCurrentPage();
        RefreshPageSidebar();
        StatusFile.Text = $"OCR complete — {done} pages processed.";
    }

    // -----------------------------------------------------------------
    // Font dialog
    // -----------------------------------------------------------------

    private void ShowFontDialog()
    {
        if (ActiveEditor is null) return;
        var currentRun = ActiveEditor.Selection.Start
            .GetAdjacentElement(LogicalDirection.Forward) as System.Windows.Documents.Run;
        var dlg = new FontDialog(currentRun) { Owner = this };
        if (dlg.ShowDialog() != true) return;

        var sel = ActiveEditor.Selection;
        if (!sel.IsEmpty)
        {
            if (dlg.Bold      is not null) sel.ApplyPropertyValue(TextElement.FontWeightProperty,
                dlg.Bold.Value ? FontWeights.Bold : FontWeights.Normal);
            if (dlg.Italic    is not null) sel.ApplyPropertyValue(TextElement.FontStyleProperty,
                dlg.Italic.Value ? FontStyles.Italic : FontStyles.Normal);
            if (dlg.FontFace  is not null) sel.ApplyPropertyValue(TextElement.FontFamilyProperty,
                new System.Windows.Media.FontFamily(dlg.FontFace));
            if (dlg.FontSizeHp is not null) sel.ApplyPropertyValue(TextElement.FontSizeProperty,
                dlg.FontSizeHp.Value / 2.0);
            if (dlg.Colour    is not null) sel.ApplyPropertyValue(TextElement.ForegroundProperty,
                ParseBrush(dlg.Colour));
            if (dlg.Underline == true)
                sel.ApplyPropertyValue(Inline.TextDecorationsProperty, TextDecorations.Underline);
            if (dlg.Strikethrough == true)
                sel.ApplyPropertyValue(Inline.TextDecorationsProperty, TextDecorations.Strikethrough);
        }
    }

    private void ShowParagraphDialog()
    {
        if (ActiveEditor?.CaretPosition?.Paragraph is not Paragraph para) return;
        var dlg = new ParagraphDialog(para) { Owner = this };
        if (dlg.ShowDialog() != true) return;

        para.TextAlignment = dlg.Alignment switch
        {
            "center"  => TextAlignment.Center,
            "right"   => TextAlignment.Right,
            "justify" => TextAlignment.Justify,
            _         => TextAlignment.Left,
        };
        if (dlg.IndentLeft  > 0) para.Margin = new Thickness(dlg.IndentLeft / 15.0, para.Margin.Top, para.Margin.Right, para.Margin.Bottom);
        if (dlg.SpaceBefore > 0) para.Margin = new Thickness(para.Margin.Left, dlg.SpaceBefore / 15.0, para.Margin.Right, para.Margin.Bottom);
        if (dlg.SpaceAfter  > 0) para.Margin = new Thickness(para.Margin.Left, para.Margin.Top, para.Margin.Right, dlg.SpaceAfter / 15.0);
    }

    private void ShowSymbolDialog()
    {
        if (ActiveEditor is null) return;
        var dlg = new SymbolDialog { Owner = this };
        if (dlg.ShowDialog() != true || string.IsNullOrEmpty(dlg.SelectedChar)) return;
        ActiveEditor.CaretPosition?.InsertTextInRun(dlg.SelectedChar);
    }

    private void ShowSpellCheck()
    {
        if (ActiveEditor is null) return;
        var dlg = new SpellCheckDialog(ActiveEditor, _spellChecker) { Owner = this };
        dlg.Show();
    }

    private void ShowAutocorrect()
    {
        _autocorrect.ReloadRules(_prefs);
        var rules = _autocorrect.Rules;
        var lines = string.Join("\n", rules.Select(kv => $"{kv.Key} → {kv.Value}"));
        MessageBox.Show(
            string.IsNullOrEmpty(lines)
                ? "No autocorrect rules configured.\nAdd rules to the autocorrect table in scan_master.db."
                : $"Active rules:\n{lines}",
            "Autocorrect", MessageBoxButton.OK, MessageBoxImage.Information);
    }

    private void ShowSpeechSettings()
    {
        var dlg = new SpeechSettingsDialog(_prefs, _speech) { Owner = this };
        dlg.ShowDialog();
    }

    private void PrintDocument()
    {
        var model = ActiveModel;
        if (model is null) return;
        DocumentPrinter.Print(model.Dom, model.Title,
            Application.Current.Resources.MergedDictionaries[0]);
    }

    private void ShowPageSetup()
    {
        var dlg = new System.Windows.Controls.PrintDialog();
        dlg.ShowDialog();
    }

    private void ShowHelp()
    {
        // Open bundled help HTML if present, otherwise show message
        var helpPath = System.IO.Path.Combine(AppContext.BaseDirectory, "help", "index.html");
        if (System.IO.File.Exists(helpPath))
            System.Diagnostics.Process.Start(new System.Diagnostics.ProcessStartInfo(helpPath)
                { UseShellExecute = true });
        else
            StubDialog("Help — place HTML files in tools/help/ directory");
    }

    private void ShowKeyboardHelp()
    {
        _keyboard ??= new KeyboardManager(_prefs);
        var sb = new System.Text.StringBuilder();
        sb.AppendLine("Keyboard Shortcuts\n");
        foreach (var f in ScanMaster.App.Input.FeatureRegistry.All)
        {
            var chord = _keyboard.GetChord(f.Name);
            sb.AppendLine($"{chord,-20} {f.Description}");
        }
        MessageBox.Show(sb.ToString(), "Keyboard Shortcuts",
            MessageBoxButton.OK, MessageBoxImage.Information);
    }

    private void ApplyStyleFromCombo()
    {
        if (StyleCombo.SelectedItem is ComboBoxItem ci && ci.Content is string name)
        {
            if (ActiveEditor?.CaretPosition?.Paragraph is Paragraph para)
            {
                var lvl = name.StartsWith("Heading ") && int.TryParse(name[8..], out var n) ? n : 0;
                para.SetValue(ScanMasterRichTextBox.HeadingLevelProperty, lvl);
                para.SetValue(ScanMasterRichTextBox.StyleNameProperty, name);
                if (TryFindResource(name) is System.Windows.Style s) para.Style = s;
            }
        }
    }

    private static System.Windows.Media.SolidColorBrush ParseBrush(string hex)
    {
        try { return new System.Windows.Media.SolidColorBrush(
            (System.Windows.Media.Color)System.Windows.Media.ColorConverter.ConvertFromString(hex)); }
        catch { return System.Windows.Media.Brushes.Black; }
    }

    // -----------------------------------------------------------------
    // About
    // -----------------------------------------------------------------

    private void ShowAbout()
    {
        MessageBox.Show(
            "ScanMaster\nAccessible word processor for Windows\n\n" +
            "C# / WPF / .NET 8",
            "About ScanMaster", MessageBoxButton.OK, MessageBoxImage.Information);
    }

    // -----------------------------------------------------------------
    // Status bar helpers
    // -----------------------------------------------------------------

    private void UpdateTitle()
    {
        var model = ActiveModel;
        if (model is null) { Title = "ScanMaster"; return; }
        Title = model.IsDirty
            ? $"*{model.Title} — ScanMaster"
            : $"{model.Title} — ScanMaster";
    }

    private void UpdateStyleCombo(string styleName)
    {
        _suppressStyleComboEvent = true;
        for (int i = 0; i < StyleCombo.Items.Count; i++)
        {
            if (StyleCombo.Items[i] is ComboBoxItem ci && ci.Content as string == styleName)
            {
                StyleCombo.SelectedIndex = i;
                break;
            }
        }
        StatusStyle.Text = styleName;
        _suppressStyleComboEvent = false;
    }

    private void RefreshPageSidebar()
    {
        // Simple text-only page list for now; thumbnail rendering is Phase 3b
        PageSidebar.Items.Clear();
        var model = ActiveModel;
        if (model is null) return;
        for (int i = 0; i < model.Dom.Pages.Count; i++)
        {
            PageSidebar.Items.Add(new PageSidebarItem
            {
                Label     = $"Page {i + 1}",
                Thumbnail = null,
                Index     = i,
            });
        }
        if (model.Dom.Pages.Count > 0)
            PageSidebar.SelectedIndex = ActiveView?.CurrentPageIndex ?? 0;
        StatusPage.Text = $"Page {(ActiveView?.CurrentPageIndex ?? 0) + 1} of {model.Dom.Pages.Count}";
    }

    // -----------------------------------------------------------------
    // Recent files
    // -----------------------------------------------------------------

    private void AddRecentFile(string path)
    {
        _recentFiles.Remove(path);
        _recentFiles.Insert(0, path);
        if (_recentFiles.Count > 20) _recentFiles.RemoveAt(20);
        try { _prefs.AddRecentFile(path); } catch { /* non-fatal */ }
        RebuildRecentFilesMenu();
    }

    private void RebuildRecentFilesMenu()
    {
        RecentFilesMenu.Items.Clear();
        foreach (var p in _recentFiles)
        {
            var item = new MenuItem { Header = Path.GetFileName(p), ToolTip = p };
            item.Click += (_, _) => OpenFile(p);
            RecentFilesMenu.Items.Add(item);
        }
        if (_recentFiles.Count == 0)
            RecentFilesMenu.Items.Add(new MenuItem { Header = "(none)", IsEnabled = false });
    }

    // -----------------------------------------------------------------
    // Event handlers
    // -----------------------------------------------------------------

    private void Window_Closing(object sender, CancelEventArgs e)
    {
        _speech.Stop();
        _speech.Dispose();
        _prefs.Dispose();

        foreach (TabItem ti in DocumentTabs.Items)
        {
            if (ti.Content is DocumentView { Model: { IsDirty: true } model })
            {
                var r = MessageBox.Show($"'{model.Title}' has unsaved changes. Save before exiting?",
                    "Unsaved Changes", MessageBoxButton.YesNoCancel, MessageBoxImage.Question);
                if (r == MessageBoxResult.Cancel) { e.Cancel = true; return; }
                if (r == MessageBoxResult.Yes) SaveModel(model, model.FilePath ?? string.Empty);
            }
        }
    }

    private void DocumentTabs_SelectionChanged(object sender, SelectionChangedEventArgs e)
    {
        UpdateTitle();
        RefreshPageSidebar();
        var para = ActiveEditor?.CaretPosition?.Paragraph;
        var styleName = para?.GetValue(ScanMasterRichTextBox.StyleNameProperty) as string ?? "Normal";
        UpdateStyleCombo(styleName);
    }

    private void Editor_SelectionChanged(object sender, RoutedEventArgs e)
    {
        var para = ActiveEditor?.CaretPosition?.Paragraph;
        if (para is null) return;
        var styleName = para.GetValue(ScanMasterRichTextBox.StyleNameProperty) as string ?? "Normal";
        UpdateStyleCombo(styleName);
    }

    private void Editor_TextChanged(object sender, TextChangedEventArgs e)
    {
        ActiveModel?.MarkDirty();
        UpdateTitle();
        // Update word count in status bar (lightweight estimate from current page)
        if (ActiveEditor is { } ed)
        {
            var text = new System.Windows.Documents.TextRange(
                ed.Document.ContentStart, ed.Document.ContentEnd).Text;
            var wc = text.Split(new[] { ' ', '\t', '\n', '\r' },
                StringSplitOptions.RemoveEmptyEntries).Length;
            StatusWords.Text = $"{wc} word{(wc == 1 ? "" : "s")}";
        }
    }

    private void StyleCombo_SelectionChanged(object sender, SelectionChangedEventArgs e)
    {
        if (_suppressStyleComboEvent) return;
        if (StyleCombo.SelectedItem is not ComboBoxItem ci) return;
        var styleName = ci.Content as string ?? "Normal";
        if (ActiveEditor?.CaretPosition?.Paragraph is Paragraph para)
        {
            var lvl = styleName.StartsWith("Heading ") && int.TryParse(styleName[8..], out var n) ? n : 0;
            para.SetValue(ScanMasterRichTextBox.HeadingLevelProperty, lvl);
            para.SetValue(ScanMasterRichTextBox.StyleNameProperty, styleName);
            if (TryFindResource(styleName) is System.Windows.Style s) para.Style = s;
        }
        StatusStyle.Text = styleName;
    }

    private void ZoomCombo_SelectionChanged(object sender, SelectionChangedEventArgs e)
    {
        if (_suppressZoomComboEvent) return;
        var text = (ZoomCombo.SelectedItem as ComboBoxItem)?.Content as string ?? ZoomCombo.Text;
        text = text.TrimEnd('%');
        if (int.TryParse(text, out var pct)) SetZoom(pct);
    }

    private void PageSidebar_SelectionChanged(object sender, SelectionChangedEventArgs e)
    {
        if (PageSidebar.SelectedItem is PageSidebarItem item && ActiveView is { } view)
            view.NavigateToPage(item.Index);
    }

    private void MenuViewText_Click(object sender, RoutedEventArgs e)
    {
        MenuViewText.IsChecked = true; MenuViewImage.IsChecked = false; MenuViewBoth.IsChecked = false;
        ActiveView?.SetViewMode(ViewMode.Text);
    }
    private void MenuViewImage_Click(object sender, RoutedEventArgs e)
    {
        MenuViewText.IsChecked = false; MenuViewImage.IsChecked = true; MenuViewBoth.IsChecked = false;
        ActiveView?.SetViewMode(ViewMode.Image);
    }
    private void MenuViewBoth_Click(object sender, RoutedEventArgs e)
    {
        MenuViewText.IsChecked = false; MenuViewImage.IsChecked = false; MenuViewBoth.IsChecked = true;
        ActiveView?.SetViewMode(ViewMode.Both);
    }

    private void MenuSidebar_Click(object sender, RoutedEventArgs e)
        => SidebarCol.Width = MenuSidebar.IsChecked ? new GridLength(160) : new GridLength(0);

    private void TemplateMenuItem_Click(object sender, RoutedEventArgs e)
        => StubDialog($"Template: {(sender as MenuItem)?.Tag} — coming soon");

    // -----------------------------------------------------------------
    // Speech
    // -----------------------------------------------------------------

    private enum SpeakUnit { Word, Line, Paragraph, Page }

    private void SpeakAll()
    {
        var model = ActiveModel;
        if (model is null) return;
        var text = AllDocumentText(model);
        FireAndForget(_speech.SpeakAsync(text));
    }

    private void SpeakSelection()
    {
        if (ActiveEditor is null) return;
        var sel = new TextRange(
            ActiveEditor.Selection.Start,
            ActiveEditor.Selection.End).Text;
        if (string.IsNullOrWhiteSpace(sel)) { SpeakAll(); return; }
        FireAndForget(_speech.SpeakAsync(sel));
    }

    private void StopSpeech()
    {
        _speechCts?.Cancel();
        _speech.Stop();
    }

    private void SpeakAtCaret(SpeakUnit unit)
    {
        if (ActiveEditor?.CaretPosition is not TextPointer pos) return;
        string text = unit switch
        {
            SpeakUnit.Word      => GetWordAtCaret(pos),
            SpeakUnit.Line      => GetLineAtCaret(pos),
            SpeakUnit.Paragraph => pos.Paragraph?.ContentStart is { } ps
                                   ? new TextRange(ps, pos.Paragraph.ContentEnd).Text
                                   : string.Empty,
            SpeakUnit.Page      => ActiveModel is { } m && ActiveView is { } v
                                   ? PageText(m, v.CurrentPageIndex)
                                   : string.Empty,
            _ => string.Empty,
        };
        if (!string.IsNullOrWhiteSpace(text))
            FireAndForget(_speech.SpeakAsync(text));
    }

    private static string GetWordAtCaret(TextPointer pos)
    {
        var start = pos.GetPositionAtOffset(-50, LogicalDirection.Backward) ?? pos.DocumentStart;
        var end   = pos.GetPositionAtOffset( 50, LogicalDirection.Forward)  ?? pos.DocumentEnd;
        var txt   = new TextRange(start, end).Text;
        // Find the word under cursor by splitting and taking the middle token
        var words = txt.Split(new[] { ' ', '\t', '\n', '\r' }, StringSplitOptions.RemoveEmptyEntries);
        return words.FirstOrDefault() ?? string.Empty;
    }

    private static string GetLineAtCaret(TextPointer pos)
    {
        var lineStart = pos.GetLineStartPosition(0) ?? pos.DocumentStart;
        var lineEnd   = lineStart.GetLineStartPosition(1) ?? pos.DocumentEnd;
        return new TextRange(lineStart, lineEnd).Text;
    }

    private static string AllDocumentText(DocumentModel model)
    {
        var sb = new System.Text.StringBuilder();
        foreach (var page in model.Dom.Pages)
            foreach (var block in page.Blocks)
            {
                foreach (var run in block.Runs) sb.Append(run.Text);
                sb.AppendLine();
            }
        return sb.ToString();
    }

    private static string PageText(DocumentModel model, int pageIdx)
    {
        if (pageIdx < 0 || pageIdx >= model.Dom.Pages.Count) return string.Empty;
        var sb = new System.Text.StringBuilder();
        foreach (var block in model.Dom.Pages[pageIdx].Blocks)
        {
            foreach (var run in block.Runs) sb.Append(run.Text);
            sb.AppendLine();
        }
        return sb.ToString();
    }

    private void FireAndForget(Task task)
    {
        _speechCts?.Cancel();
        _speechCts = new CancellationTokenSource();
        task.ContinueWith(t =>
        {
            if (t.IsFaulted)
                Dispatcher.Invoke(() =>
                    StatusFile.Text = $"Speech error: {t.Exception?.InnerException?.Message}");
        });
    }

    private void Editor_KeyDown(object sender, System.Windows.Input.KeyEventArgs e)
    {
        if (_prefs.GetSettingBool("prefs.autocorrect", true) && sender is ScanMasterRichTextBox rtb)
            _autocorrect.CheckAndApply(rtb, e);
    }

    // -----------------------------------------------------------------
    // Utilities
    // -----------------------------------------------------------------

    private static ICommand Cmd(Action<object?> exec)
        => new RelayCommand(exec);

    private static void StubDialog(string name)
        => MessageBox.Show($"{name} — will be implemented in a future phase.",
            name, MessageBoxButton.OK, MessageBoxImage.Information);
}

// ---------------------------------------------------------------------------
// Minimal ICommand relay
// ---------------------------------------------------------------------------

public class RelayCommand : ICommand
{
    private readonly Action<object?> _execute;
    public RelayCommand(Action<object?> execute) => _execute = execute;
    public bool CanExecute(object? p) => true;
    public void Execute(object? p) => _execute(p);
    public event EventHandler? CanExecuteChanged;
}

// ---------------------------------------------------------------------------
// Page sidebar item
// ---------------------------------------------------------------------------

public class PageSidebarItem
{
    public string? Label     { get; init; }
    public object? Thumbnail { get; init; }
    public int     Index     { get; init; }
}

// ---------------------------------------------------------------------------
// Tab header — shows title + optional dirty marker
// ---------------------------------------------------------------------------

public class TabItemHeader : TextBlock
{
    private readonly DocumentModel _model;
    public TabItemHeader(DocumentModel m)
    {
        _model = m;
        Refresh();
    }
    public void Refresh() => Text = _model.IsDirty ? $"*{_model.Title}" : _model.Title;
}
