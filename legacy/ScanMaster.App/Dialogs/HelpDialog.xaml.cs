using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Threading.Tasks;
using System.Windows;
using System.Windows.Automation;
using System.Windows.Controls;
using System.Windows.Documents;
using System.Windows.Input;
using System.Windows.Media;
using Microsoft.Web.WebView2.Core;
using ScanMaster.Core;

namespace ScanMaster.App.Dialogs;

// Phase 11 Step 1 (WebView2 feasibility): the content pane was a read-only
// WPF RichTextBox relying on WPF's own UIA TextPattern for screen-reader
// navigation. It is now a WebView2 control rendering real HTML per topic
// (see HelpContentHtmlRenderer) -- specifically to test, against a real
// shipping feature rather than a throwaway sandbox, whether NVDA can read
// WebView2 content hosted in WPF at all. This is a genuinely open question:
// Microsoft's own WebView2Feedback#2330 and microsoft-ui-xaml#8058 report
// WebView2 as completely inaccessible to screen readers under WinUI/MAUI
// hosting, while separate reports describe it working fine under Tauri
// (also raw-HWND hosting, like WPF's HwndHost-based WebView2.Wpf control).
// That contrast is inference, not a verified fact for WPF specifically --
// this port is what actually answers it. If real NVDA testing here fails,
// the broader idea of a WebView2-hosted document editor (the reason this
// investigation started) is dead; the Content_*() methods below are
// deliberately UNCHANGED (still building FlowDocument) so nothing about the
// 78 help topics' actual text risks being mistranscribed by this port --
// HelpContentHtmlRenderer converts the existing FlowDocument structurally.
public partial class HelpDialog : Window
{
    private List<HelpTopic> _allTopics = new();
    private readonly Dictionary<string, HelpTopic> _topicIndex = new();
    private readonly Dictionary<string, TreeViewItem> _treeItemIndex = new();

    private bool _webViewReady;
    private HelpTopic? _pendingTopic;

    private static HelpDialog? _instance;

    public static void ShowHelp(Window owner, string? topicId = null)
    {
        var mainWin = owner is MainWindow mw ? mw : Application.Current.MainWindow;
        if (_instance is null || !_instance.IsLoaded)
        {
            _instance = new HelpDialog(topicId) { Owner = mainWin };
            _instance.Show();
        }
        else
        {
            if (topicId is not null) _instance.NavigateToTopic(topicId);
            _instance.Activate();
        }
    }

    public static void BindF1(Window dialog, string topicId)
    {
        dialog.InputBindings.Add(new KeyBinding(
            new RelayHelpCommand(dialog, topicId), Key.F1, ModifierKeys.None));
    }

    private sealed class RelayHelpCommand : ICommand
    {
        private readonly Window _owner;
        private readonly string _topicId;
        public RelayHelpCommand(Window owner, string topicId) { _owner = owner; _topicId = topicId; }
        public event EventHandler? CanExecuteChanged { add { } remove { } }
        public bool CanExecute(object? parameter) => true;
        public void Execute(object? parameter) => ShowHelp(_owner, _topicId);
    }

    public HelpDialog(string? topicId = null)
    {
        InitializeComponent();
        _allTopics = BuildTopicTree();
        IndexTopics(_allTopics);
        PopulateTree(_allTopics, TopicTree.Items);

        // When focus returns to the bare TreeView (e.g. user Shift-Tabs back from
        // the content pane), re-focus the previously selected item instead of
        // letting WPF default to the first visible item. Screen-reader users
        // shouldn't have to navigate from the top of the tree every time.
        TopicTree.GotFocus += (sender, e) =>
        {
            if (e.OriginalSource != TopicTree) return;
            if (TopicTree.SelectedItem is TreeViewItem tvi)
                tvi.Focus();
        };

        _ = InitializeWebViewAsync();

        if (topicId is not null && _topicIndex.ContainsKey(topicId))
            NavigateToTopic(topicId);
        else
            NavigateToTopic("welcome");
    }

    /// <summary>WebView2 initialization is asynchronous (unlike the old
    /// RichTextBox, which was ready the instant InitializeComponent
    /// returned), so DisplayTopic may be called before CoreWebView2 exists:
    /// the constructor's own initial NavigateToTopic("welcome") call races
    /// this on every launch. The last topic requested before readiness is
    /// remembered in _pendingTopic and displayed once EnsureCoreWebView2Async
    /// completes, rather than silently dropping it.
    ///
    /// UserDataFolder is pointed at AppPaths.UserDataDirectory (the same
    /// convention every other writable ScanMaster artifact already uses:
    /// see AppPaths.cs) rather than WebView2's own default location, which
    /// resolves next to the executable and is not writable in an installed
    /// (Program Files) run without elevation.</summary>
    private async Task InitializeWebViewAsync()
    {
        try
        {
            var userDataFolder = Path.Combine(AppPaths.UserDataDirectory, "webview2");
            var env = await CoreWebView2Environment.CreateAsync(userDataFolder: userDataFolder);
            await ContentViewer.EnsureCoreWebView2Async(env);
            _webViewReady = true;
            if (_pendingTopic is { } topic) DisplayTopic(topic);
        }
        catch (Exception ex)
        {
            // WebView2 Runtime missing, or genuinely can't initialize --
            // surface it plainly rather than leaving a permanently blank
            // pane with no explanation.
            ScanMaster.Core.Logging.AppLogger.Error("Help", ex,
                "WebView2 initialization failed -- help content will not display.");
        }
    }

    private void IndexTopics(List<HelpTopic> topics)
    {
        foreach (var t in topics)
        {
            _topicIndex[t.Id] = t;
            IndexTopics(t.Children);
        }
    }

    private void PopulateTree(List<HelpTopic> topics, ItemCollection parent)
    {
        foreach (var topic in topics)
        {
            var item = new TreeViewItem
            {
                Header = topic.Title,
                Tag = topic
            };
            AutomationProperties.SetName(item, topic.Title);
            parent.Add(item);
            _treeItemIndex[topic.Id] = item;
            PopulateTree(topic.Children, item.Items);
        }
    }

    private void TopicTree_SelectedItemChanged(object sender, RoutedPropertyChangedEventArgs<object> e)
    {
        if (TopicTree.SelectedItem is TreeViewItem tvi && tvi.Tag is HelpTopic topic)
        {
            DisplayTopic(topic);
        }
    }

    private void DisplayTopic(HelpTopic topic)
    {
        if (!_webViewReady)
        {
            // Not ready yet (async init still in flight) -- remember this
            // topic and let InitializeWebViewAsync display it once
            // CoreWebView2 exists, rather than throwing or silently no-oping.
            _pendingTopic = topic;
            return;
        }
        _pendingTopic = null;

        // Content_*() methods are unchanged from the RichTextBox era -- still
        // build a FlowDocument. HelpContentHtmlRenderer converts its
        // structure (Paragraph/List/Bold/Run -- the only shapes any
        // Content_*() helper produces) into real HTML, so none of the 78
        // topics' actual text needed to be retyped for this port.
        var doc = topic.Content is not null
            ? topic.Content()
            : MakeSimpleDoc(topic.Title, "Select a subtopic from the tree for detailed information.");
        string html = HelpContentHtmlRenderer.RenderPage(topic.Title, doc);
        ContentViewer.CoreWebView2.NavigateToString(html);
    }

    public void NavigateToTopic(string topicId)
    {
        if (!_treeItemIndex.TryGetValue(topicId, out var item)) return;

        // Expand parents
        var parent = item.Parent as TreeViewItem;
        while (parent is not null)
        {
            parent.IsExpanded = true;
            parent = parent.Parent as TreeViewItem;
        }

        item.IsSelected = true;
        item.BringIntoView();
    }

    private void SearchBox_KeyUp(object sender, KeyEventArgs e)
    {
        var query = SearchBox.Text.Trim();
        TopicTree.Items.Clear();
        _treeItemIndex.Clear();

        if (string.IsNullOrEmpty(query))
        {
            PopulateTree(_allTopics, TopicTree.Items);
            SearchCount.Text = "";
            return;
        }

        var matches = FindMatches(_allTopics, query);
        PopulateTree(matches, TopicTree.Items);

        int count = CountTopics(matches);
        SearchCount.Text = $"{count} topic{(count == 1 ? "" : "s")} found";
    }

    private int CountTopics(List<HelpTopic> topics)
    {
        int c = 0;
        foreach (var t in topics)
        {
            c++;
            c += CountTopics(t.Children);
        }
        return c;
    }

    private List<HelpTopic> FindMatches(List<HelpTopic> topics, string query)
    {
        var result = new List<HelpTopic>();
        foreach (var t in topics)
        {
            var childMatches = FindMatches(t.Children, query);
            bool selfMatch = t.Title.Contains(query, StringComparison.OrdinalIgnoreCase)
                || t.SearchTerms.Any(s => s.Contains(query, StringComparison.OrdinalIgnoreCase));

            if (selfMatch || childMatches.Count > 0)
            {
                result.Add(new HelpTopic
                {
                    Id = t.Id,
                    Title = t.Title,
                    SearchTerms = t.SearchTerms,
                    Content = t.Content,
                    Children = selfMatch ? t.Children : childMatches
                });
            }
        }
        return result;
    }

    private void Close_Executed(object sender, ExecutedRoutedEventArgs e) => Close();

    // ───────────────────────────────────────────────────────────────
    //  FlowDocument helpers
    // ───────────────────────────────────────────────────────────────

    private static FlowDocument MakeSimpleDoc(string title, string body)
    {
        var doc = NewDoc();
        doc.Blocks.Add(TitleParagraph(title));
        doc.Blocks.Add(BodyParagraph(body));
        return doc;
    }

    private static FlowDocument NewDoc()
    {
        return new FlowDocument
        {
            FontFamily = new FontFamily("Segoe UI"),
            FontSize = 14,
            PagePadding = new Thickness(16)
        };
    }

    private static Paragraph TitleParagraph(string text)
    {
        return new Paragraph(new Run(text))
        {
            FontSize = 20,
            FontWeight = FontWeights.Bold,
            Margin = new Thickness(0, 0, 0, 12)
        };
    }

    private static Paragraph BodyParagraph(string text)
    {
        return new Paragraph(new Run(text))
        {
            Margin = new Thickness(0, 0, 0, 8)
        };
    }

    private static Paragraph BoldBodyParagraph(string boldPart, string rest)
    {
        var p = new Paragraph { Margin = new Thickness(0, 0, 0, 8) };
        p.Inlines.Add(new Bold(new Run(boldPart)));
        p.Inlines.Add(new Run(rest));
        return p;
    }

    private static Paragraph SubheadingParagraph(string text)
    {
        return new Paragraph(new Run(text))
        {
            FontSize = 16,
            FontWeight = FontWeights.Bold,
            Margin = new Thickness(0, 12, 0, 6)
        };
    }

    private static List MakeBulletList(params string[] items)
    {
        var list = new List { MarkerStyle = TextMarkerStyle.Disc, Margin = new Thickness(0, 0, 0, 8) };
        foreach (var item in items)
            list.ListItems.Add(new ListItem(new Paragraph(new Run(item))));
        return list;
    }

    private static List MakeShortcutList(params (string key, string desc)[] items)
    {
        var list = new List { MarkerStyle = TextMarkerStyle.None, Margin = new Thickness(0, 0, 0, 8) };
        foreach (var (key, desc) in items)
        {
            var p = new Paragraph();
            p.Inlines.Add(new Bold(new Run(key)));
            p.Inlines.Add(new Run($" — {desc}"));
            list.ListItems.Add(new ListItem(p));
        }
        return list;
    }

    // ───────────────────────────────────────────────────────────────
    //  Topic tree
    // ───────────────────────────────────────────────────────────────

    private List<HelpTopic> BuildTopicTree()
    {
        return new List<HelpTopic>
        {
            new() { Id = "welcome", Title = "Welcome to ScanMaster", SearchTerms = new[] { "home", "index", "about", "introduction" }, Content = Content_Welcome },

            new() { Id = "system_requirements", Title = "System Requirements", SearchTerms = new[] { "requirements", "hardware", "windows version", "disk space", "memory", "RAM", "minimum" }, Content = Content_SystemRequirements },

            new() { Id = "getting_started", Title = "Getting Started", SearchTerms = new[] { "begin", "first", "new user", "tutorial" }, Content = Content_GettingStarted, Children = new()
            {
                new() { Id = "creating_documents", Title = "Creating and Opening Documents", SearchTerms = new[] { "new", "open", "create", "file", "import" }, Content = Content_CreatingDocuments },
                new() { Id = "saving_documents", Title = "Saving and Exporting", SearchTerms = new[] { "save", "export", "pdf", "docx", "epub", "format" }, Content = Content_SavingDocuments },
                new() { Id = "navigating", Title = "Navigating the Interface", SearchTerms = new[] { "navigate", "pane", "tab", "F6", "interface", "layout" }, Content = Content_Navigating },
                new() { Id = "printing", Title = "Page Setup and Printing", SearchTerms = new[] { "print", "page setup", "print preview", "margins" }, Content = Content_Printing },
                new() { Id = "batch_convert", Title = "Batch and Split Conversion", SearchTerms = new[] { "batch", "convert", "split", "multiple files" }, Content = Content_BatchConvert },
            }},

            new() { Id = "editing", Title = "Editing Documents", SearchTerms = new[] { "edit", "write", "modify" }, Content = Content_Editing, Children = new()
            {
                new() { Id = "text_editing", Title = "Text Editing", SearchTerms = new[] { "type", "delete", "select", "clipboard", "undo", "redo" }, Content = Content_TextEditing },
                new() { Id = "find_replace", Title = "Find and Replace", SearchTerms = new[] { "find", "replace", "search", "Ctrl+F", "Ctrl+H" }, Content = Content_FindReplace },
                new() { Id = "formatting", Title = "Formatting Text", SearchTerms = new[] { "bold", "italic", "underline", "font", "size", "color" }, Content = Content_Formatting },
                new() { Id = "styles", Title = "Working with Styles", SearchTerms = new[] { "heading", "style", "normal", "paragraph style" }, Content = Content_Styles },
                new() { Id = "tables", Title = "Tables", SearchTerms = new[] { "table", "row", "column", "cell", "grid" }, Content = Content_Tables },
                new() { Id = "lists", Title = "Lists and Numbering", SearchTerms = new[] { "bullet", "number", "list", "ordered", "unordered" }, Content = Content_Lists },
                new() { Id = "images", Title = "Images and Objects", SearchTerms = new[] { "image", "picture", "object", "insert", "alt text" }, Content = Content_Images },
                new() { Id = "headers_footers", Title = "Headers and Footers", SearchTerms = new[] { "header", "footer", "page number" }, Content = Content_HeadersFooters },
                new() { Id = "bookmarks", Title = "Bookmarks", SearchTerms = new[] { "bookmark", "mark", "jump", "F2" }, Content = Content_Bookmarks },
                new() { Id = "comments", Title = "Comments", SearchTerms = new[] { "comment", "review", "annotation", "note" }, Content = Content_Comments },
                new() { Id = "footnotes", Title = "Footnotes and Endnotes", SearchTerms = new[] { "footnote", "endnote", "citation", "reference" }, Content = Content_Footnotes },
                new() { Id = "table_of_contents", Title = "Table of Contents", SearchTerms = new[] { "table of contents", "TOC", "outline" }, Content = Content_TableOfContents },
                new() { Id = "equations", Title = "Equations", SearchTerms = new[] { "equation", "math", "formula", "LaTeX" }, Content = Content_Equations },
                new() { Id = "borders_shading", Title = "Borders and Shading", SearchTerms = new[] { "border", "shading", "highlight background" }, Content = Content_BordersShading },
                new() { Id = "tab_stops", Title = "Tab Stops", SearchTerms = new[] { "tab", "tab stop", "indent" }, Content = Content_TabStops },
                new() { Id = "document_language", Title = "Document Language", SearchTerms = new[] { "language", "proofing", "locale" }, Content = Content_DocumentLanguage },
            }},

            new() { Id = "pages", Title = "Working with Pages", SearchTerms = new[] { "page", "multi-page" }, Content = Content_Pages, Children = new()
            {
                new() { Id = "page_navigation", Title = "Page Navigation", SearchTerms = new[] { "page", "go to", "next", "previous", "Ctrl+PgDn" }, Content = Content_PageNavigation },
                new() { Id = "page_management", Title = "Adding, Deleting, and Reordering Pages", SearchTerms = new[] { "add page", "delete page", "reorder", "move page" }, Content = Content_PageManagement },
            }},

            new() { Id = "scanning", Title = "Scanning and OCR", SearchTerms = new[] { "scan", "OCR", "recognize", "TWAIN" }, Content = Content_Scanning, Children = new()
            {
                new() { Id = "scan_document", Title = "Scanning a Document", SearchTerms = new[] { "scan", "scanner", "TWAIN", "flatbed" }, Content = Content_ScanDocument },
                new() { Id = "scanner_diagnostics", Title = "Scanner Diagnostics", SearchTerms = new[] { "scanner", "diagnostics", "mdns", "bonjour", "airprint", "mopria", "network", "wireless" }, Content = Content_ScannerDiagnostics },
                new() { Id = "camera_capture", Title = "Camera Capture", SearchTerms = new[] { "camera", "webcam", "capture", "photo" }, Content = Content_CameraCapture },
                new() { Id = "ocr_engines", Title = "OCR Engines", SearchTerms = new[] { "OCR", "Tesseract", "PaddleOCR", "Windows OCR", "cloud", "Mistral", "Mathpix" }, Content = Content_OcrEngines },
                new() { Id = "ocr_languages", Title = "OCR Language Packs", SearchTerms = new[] { "language", "pack", "download", "install", "Tesseract" }, Content = Content_OcrLanguages },
                new() { Id = "pdf_import", Title = "Importing PDFs", SearchTerms = new[] { "PDF", "import", "open PDF" }, Content = Content_PdfImport },
            }},

            new() { Id = "ai_features", Title = "AI Features", SearchTerms = new[] { "AI", "artificial intelligence", "machine learning", "LLM" }, Content = Content_AiFeatures, Children = new()
            {
                new() { Id = "ai_proofreading", Title = "AI Proofreading", SearchTerms = new[] { "proofread", "fix", "correct", "OCR errors", "AI" }, Content = Content_AiProofreading },
                new() { Id = "ai_layout", Title = "Layout Preservation", SearchTerms = new[] { "layout", "structure", "heading detection", "AI" }, Content = Content_AiLayout },
                new() { Id = "ai_image_descriptions", Title = "Image Descriptions", SearchTerms = new[] { "alt text", "image description", "describe", "vision", "AI" }, Content = Content_AiImageDescriptions },
                new() { Id = "ai_assistant", Title = "AI Assistant", SearchTerms = new[] { "assistant", "chat", "summarise", "rewrite", "AI" }, Content = Content_AiAssistant },
                new() { Id = "ai_providers", Title = "Configuring AI Providers", SearchTerms = new[] { "OpenAI", "Anthropic", "Gemini", "Mistral", "OpenRouter", "Ollama", "API key", "provider" }, Content = Content_AiProviders },
            }},

            new() { Id = "speech", Title = "Speech and Reading", SearchTerms = new[] { "speech", "read", "voice", "TTS", "speak" }, Content = Content_Speech, Children = new()
            {
                new() { Id = "speech_reading", Title = "Reading Text Aloud", SearchTerms = new[] { "read", "speak", "F5", "read all" }, Content = Content_SpeechReading },
                new() { Id = "speech_navigation", Title = "Speech Navigation", SearchTerms = new[] { "character", "word", "line", "sentence", "paragraph", "speech nav" }, Content = Content_SpeechNavigation },
                new() { Id = "speech_settings", Title = "Speech Settings", SearchTerms = new[] { "rate", "volume", "pitch", "voice", "SAPI" }, Content = Content_SpeechSettings },
                new() { Id = "sapi_tags", Title = "SAPI Tags", SearchTerms = new[] { "SAPI", "tag", "SSML", "pronunciation", "emphasis" }, Content = Content_SapiTags },
                new() { Id = "audio_export", Title = "Saving as Audio", SearchTerms = new[] { "audio", "MP3", "WAV", "export audio", "chapter", "ffmpeg" }, Content = Content_AudioExport },
            }},

            new() { Id = "tools", Title = "Tools", SearchTerms = new[] { "tools", "utility" }, Content = Content_Tools, Children = new()
            {
                new() { Id = "spell_check", Title = "Spell Check", SearchTerms = new[] { "spell", "spelling", "Hunspell", "dictionary" }, Content = Content_SpellCheck },
                new() { Id = "grammar_check", Title = "Grammar Check", SearchTerms = new[] { "grammar", "LanguageTool", "syntax" }, Content = Content_GrammarCheck },
                new() { Id = "dictionary", Title = "Dictionary Lookup", SearchTerms = new[] { "dictionary", "WordNet", "define", "meaning" }, Content = Content_Dictionary },
                new() { Id = "autocorrect", Title = "Autocorrect", SearchTerms = new[] { "autocorrect", "auto", "replace", "typo" }, Content = Content_Autocorrect },
                new() { Id = "clips", Title = "Clips", SearchTerms = new[] { "clips", "snippet", "reusable", "template" }, Content = Content_Clips },
                new() { Id = "word_count", Title = "Word Count", SearchTerms = new[] { "word count", "character count", "statistics" }, Content = Content_WordCount },
                new() { Id = "sort_lines", Title = "Sort Lines", SearchTerms = new[] { "sort", "alphabetize", "order lines" }, Content = Content_SortLines },
                new() { Id = "plugin_manager", Title = "Plugin Manager", SearchTerms = new[] { "plugin", "addon", "download", "Supertonic", "Kokoro", "Piper", "neural voice" }, Content = Content_PluginManager },
            }},

            new() { Id = "accessibility", Title = "Accessibility", SearchTerms = new[] { "accessibility", "a11y", "screen reader", "NVDA" }, Content = Content_Accessibility, Children = new()
            {
                new() { Id = "screen_reader", Title = "Screen Reader Support", SearchTerms = new[] { "NVDA", "JAWS", "screen reader", "UIA" }, Content = Content_ScreenReader },
                new() { Id = "templates", Title = "Accessibility Templates", SearchTerms = new[] { "template", "low vision", "dyslexia", "high contrast" }, Content = Content_Templates },
                new() { Id = "keyboard_navigation", Title = "Keyboard Navigation", SearchTerms = new[] { "keyboard", "Tab", "F6", "focus", "navigate" }, Content = Content_KeyboardNavigation },
                new() { Id = "browse_mode", Title = "Browse Mode", SearchTerms = new[] { "browse mode", "quick nav", "single letter", "H", "T", "L", "Q", "G" }, Content = Content_BrowseMode },
                new() { Id = "heading_lint", Title = "Checking Heading Structure", SearchTerms = new[] { "heading structure", "lint", "skipped level", "outline check" }, Content = Content_HeadingLint },
            }},

            new() { Id = "preferences", Title = "Preferences", SearchTerms = new[] { "preferences", "settings", "options", "configure" }, Content = Content_Preferences, Children = new()
            {
                new() { Id = "general_prefs", Title = "General Settings", SearchTerms = new[] { "general", "startup", "recent", "autosave" }, Content = Content_GeneralPrefs },
                new() { Id = "ai_prefs", Title = "AI Settings", SearchTerms = new[] { "AI", "provider", "API key", "model" }, Content = Content_AiPrefs },
                new() { Id = "ocr_prefs", Title = "OCR Settings", SearchTerms = new[] { "OCR", "engine", "language", "default" }, Content = Content_OcrPrefs },
                new() { Id = "speech_prefs", Title = "Speech Settings", SearchTerms = new[] { "speech", "voice", "rate", "default" }, Content = Content_SpeechPrefs },
            }},

            new() { Id = "keyboard_shortcuts", Title = "Keyboard Shortcuts", SearchTerms = new[] { "shortcut", "hotkey", "key", "binding" }, Content = Content_KeyboardShortcuts, Children = new()
            {
                new() { Id = "file_shortcuts", Title = "File Shortcuts", SearchTerms = new[] { "Ctrl+N", "Ctrl+O", "Ctrl+S", "file" }, Content = Content_FileShortcuts },
                new() { Id = "edit_shortcuts", Title = "Edit Shortcuts", SearchTerms = new[] { "Ctrl+Z", "Ctrl+C", "Ctrl+V", "edit" }, Content = Content_EditShortcuts },
                new() { Id = "format_shortcuts", Title = "Format Shortcuts", SearchTerms = new[] { "Ctrl+B", "Ctrl+I", "bold", "format" }, Content = Content_FormatShortcuts },
                new() { Id = "navigation_shortcuts", Title = "Navigation Shortcuts", SearchTerms = new[] { "Ctrl+PgDn", "F6", "navigate" }, Content = Content_NavigationShortcuts },
                new() { Id = "speech_shortcuts", Title = "Speech Shortcuts", SearchTerms = new[] { "F5", "Ctrl+F5", "speech" }, Content = Content_SpeechShortcuts },
                new() { Id = "scan_shortcuts", Title = "Scan Shortcuts", SearchTerms = new[] { "Ctrl+Shift+Q", "scan" }, Content = Content_ScanShortcuts },
            }},

            new() { Id = "troubleshooting", Title = "Troubleshooting", SearchTerms = new[] { "problem", "error", "fix", "issue", "help" }, Content = Content_Troubleshooting, Children = new()
            {
                new() { Id = "common_issues", Title = "Common Issues", SearchTerms = new[] { "crash", "slow", "freeze", "common" }, Content = Content_CommonIssues },
                new() { Id = "ocr_issues", Title = "OCR Problems", SearchTerms = new[] { "OCR", "bad text", "wrong", "garbled" }, Content = Content_OcrIssues },
                new() { Id = "ai_issues", Title = "AI Connection Issues", SearchTerms = new[] { "AI", "connection", "timeout", "API", "error" }, Content = Content_AiIssues },
            }},
        };
    }

    // ───────────────────────────────────────────────────────────────
    //  Topic content
    // ───────────────────────────────────────────────────────────────

    private FlowDocument Content_Welcome()
    {
        var doc = NewDoc();
        doc.Blocks.Add(TitleParagraph("Welcome to ScanMaster"));
        doc.Blocks.Add(BodyParagraph("ScanMaster is a fully accessible document scanner and word processor designed for users of screen readers such as NVDA. It lets you scan physical documents, perform optical character recognition, edit the resulting text, and export to a wide variety of formats."));
        doc.Blocks.Add(BodyParagraph("Every part of ScanMaster can be operated entirely from the keyboard. You will never need a mouse to use any feature. Screen reader users will find that all controls are properly labelled and all changes are announced."));

        doc.Blocks.Add(SubheadingParagraph("Key capabilities"));
        doc.Blocks.Add(MakeBulletList(
            "Scan documents from TWAIN scanners or a webcam and convert them to editable text with OCR.",
            "Edit documents with a full-featured word processor including styles, tables, lists, images, headers, footers, bookmarks, and comments.",
            "Use AI-powered proofreading to automatically fix OCR errors in scanned text.",
            "Read your documents aloud with configurable speech synthesis, and export them as audio files with chapter markers.",
            "Import and export PDF, DOCX, EPUB, HTML, Markdown, RTF, plain text, and more.",
            "Check spelling with Hunspell and grammar with LanguageTool, entirely offline.",
            "Use AI features including a conversational assistant, layout detection, and automatic image descriptions."
        ));

        doc.Blocks.Add(SubheadingParagraph("Getting help"));
        doc.Blocks.Add(BodyParagraph("Use the topic tree on the left to browse help topics. You can also type in the search box above to filter topics by keyword. Press F1 at any time from the main window to open this help viewer."));
        doc.Blocks.Add(BodyParagraph("Press Escape to close this help window and return to your document."));
        return doc;
    }

    private FlowDocument Content_SystemRequirements()
    {
        var doc = NewDoc();
        doc.Blocks.Add(TitleParagraph("System Requirements"));
        doc.Blocks.Add(BodyParagraph("ScanMaster is a self-contained Windows application. It bundles its own .NET runtime, so there is nothing else to install first."));

        doc.Blocks.Add(SubheadingParagraph("Operating system"));
        doc.Blocks.Add(MakeBulletList(
            "Windows version — Windows 10, version 2004 (build 19041) or later, including Windows 11.",
            "Architecture — 64-bit (x64) only. Runs on x64-compatible ARM64 devices via emulation, but there is no native ARM64 build.",
            "Screen readers — works with Narrator, NVDA, and JAWS."
        ));

        doc.Blocks.Add(SubheadingParagraph("Disk space"));
        doc.Blocks.Add(MakeBulletList(
            "Installer download — approximately 900 MB.",
            "Installed footprint — roughly 1–3 GB, depending on which optional OCR language packs, dictionaries, and grammar-checking components you choose during setup.",
            "Portable ZIP — approximately 1.2 GB unpacked.",
            "Optional neural voices — Supertonic, Kokoro, and Piper (on-device neural text-to-speech) are downloaded separately via the Plugin Manager and add roughly 170–450 MB each, not included in the numbers above."
        ));

        doc.Blocks.Add(SubheadingParagraph("Memory (RAM)"));
        doc.Blocks.Add(MakeBulletList(
            "Minimum — 8 GB.",
            "Recommended — 16 GB or more if you plan to use the on-device neural speech engines (Supertonic, Kokoro, or Piper), especially for exporting long documents to audio, which loads full voice models into memory."
        ));

        doc.Blocks.Add(SubheadingParagraph("Processor and graphics"));
        doc.Blocks.Add(BodyParagraph("ScanMaster runs entirely on the CPU. Optical character recognition (Tesseract, PaddleOCR) and the on-device neural speech engines all use CPU-based inference — no graphics card or GPU driver is required or used."));

        doc.Blocks.Add(SubheadingParagraph("Administrator rights"));
        doc.Blocks.Add(BodyParagraph("The standard installer requests administrator rights to install into Program Files and register a Start Menu shortcut. If you don't have administrator rights, or prefer not to touch the system, choose the portable install option instead — it runs from any writable folder, including a USB drive, with no registry changes and no elevation needed."));

        doc.Blocks.Add(SubheadingParagraph("Other bundled components"));
        doc.Blocks.Add(BodyParagraph("Everything below is bundled or downloaded automatically — none of it needs to be installed separately."));
        doc.Blocks.Add(MakeBulletList(
            "Offline grammar checking — LanguageTool, bundled with its own small Java runtime (Temurin 17). You do not need Java installed separately.",
            "Audio export — uses a bundled copy of ffmpeg for every audio format except WAV."
        ));
        return doc;
    }

    private FlowDocument Content_GettingStarted()
    {
        var doc = NewDoc();
        doc.Blocks.Add(TitleParagraph("Getting Started"));
        doc.Blocks.Add(BodyParagraph("This section covers the basics of using ScanMaster: creating and opening documents, saving your work, and finding your way around the interface. If you are new to ScanMaster, start here."));

        doc.Blocks.Add(SubheadingParagraph("Your first steps"));
        doc.Blocks.Add(MakeBulletList(
            "Press Ctrl+N to create a new blank document and start typing.",
            "Press Ctrl+O to open an existing file in any supported format.",
            "Use Ctrl+Shift+Q to scan a paper document with your scanner.",
            "Press Ctrl+S to save your work at any time.",
            "Press F6 to move between the editor, page list, styles pane, and navigation pane."
        ));
        doc.Blocks.Add(BodyParagraph("Expand the subtopics below for detailed information on each of these tasks."));
        return doc;
    }

    private FlowDocument Content_CreatingDocuments()
    {
        var doc = NewDoc();
        doc.Blocks.Add(TitleParagraph("Creating and Opening Documents"));

        doc.Blocks.Add(SubheadingParagraph("Creating a new document"));
        doc.Blocks.Add(BodyParagraph("Press Ctrl+N to create a new blank document. A new tab will open in the editor with an empty page. The cursor is placed at the beginning of the document and you can start typing immediately."));
        doc.Blocks.Add(BodyParagraph("ScanMaster supports multiple open documents at once. Each document opens in its own tab. Use Ctrl+Tab to move to the next document tab and Ctrl+Shift+Tab to move to the previous one."));

        doc.Blocks.Add(SubheadingParagraph("Opening an existing document"));
        doc.Blocks.Add(BodyParagraph("Press Ctrl+O to open a file. The standard Windows Open dialog will appear. ScanMaster can open files in the following formats:"));
        doc.Blocks.Add(MakeBulletList(
            "SMF — ScanMaster's native format, which preserves all features including pages, styles, images, and comments.",
            "PDF — PDF files can be imported with optional OCR and AI processing.",
            "DOCX — Microsoft Word documents.",
            "EPUB — E-book files.",
            "HTML — Web pages.",
            "Markdown — Markdown-formatted text files.",
            "RTF — Rich Text Format files.",
            "TXT — Plain text files.",
            "CHM — Compiled HTML Help files.",
            "ZIP — ZIP archives containing supported file types. ScanMaster will show a picker so you can choose which file to open."
        ));

        doc.Blocks.Add(SubheadingParagraph("Recent documents"));
        doc.Blocks.Add(BodyParagraph("The File menu shows a list of recently opened documents at the bottom. You can use this to quickly reopen files you have worked on before without navigating through the Open dialog."));
        return doc;
    }

    private FlowDocument Content_SavingDocuments()
    {
        var doc = NewDoc();
        doc.Blocks.Add(TitleParagraph("Saving and Exporting"));

        doc.Blocks.Add(SubheadingParagraph("Saving your document"));
        doc.Blocks.Add(BodyParagraph("Press Ctrl+S to save your document. If the document has not been saved before, you will be prompted to choose a file name and location. ScanMaster's native format is SMF, which preserves all document features including multiple pages, styles, images, bookmarks, and comments."));
        doc.Blocks.Add(BodyParagraph("Press Ctrl+Shift+S to save a copy with a different name or in a different format."));

        doc.Blocks.Add(SubheadingParagraph("Exporting to other formats"));
        doc.Blocks.Add(BodyParagraph("When you choose Save As (Ctrl+Shift+S), you can select from the following export formats:"));
        doc.Blocks.Add(MakeBulletList(
            "PDF — Portable Document Format, ideal for sharing with others.",
            "DOCX — Microsoft Word format, for use in Word or other word processors.",
            "EPUB — E-book format, suitable for reading on e-book devices.",
            "HTML — Web page format.",
            "Markdown — Lightweight markup for use in plain text editors or websites.",
            "RTF — Rich Text Format, widely compatible.",
            "TXT — Plain text with no formatting."
        ));

        doc.Blocks.Add(SubheadingParagraph("Printing"));
        doc.Blocks.Add(BodyParagraph("Press Ctrl+P to print your document. The standard Windows Print dialog will appear, where you can select a printer and configure print settings."));
        return doc;
    }

    private FlowDocument Content_Navigating()
    {
        var doc = NewDoc();
        doc.Blocks.Add(TitleParagraph("Navigating the Interface"));
        doc.Blocks.Add(BodyParagraph("ScanMaster has a multi-pane interface. The main panes are the document editor, the page sidebar, the styles pane, and the navigation pane. You can move between these panes using F6 (forward) and Shift+F6 (backward)."));

        doc.Blocks.Add(SubheadingParagraph("Panes"));
        doc.Blocks.Add(MakeBulletList(
            "Editor — The main editing area where you type and edit your document text. This is where you spend most of your time.",
            "Page sidebar — A list of all pages in your document. Use this to navigate between pages or manage page order.",
            "Styles pane — Shows available paragraph styles such as Heading 1, Heading 2, Normal, and others. Select a style to apply it to the current paragraph.",
            "Navigation pane — Shows the document outline based on headings, allowing you to jump to different sections quickly."
        ));

        doc.Blocks.Add(SubheadingParagraph("Tabs"));
        doc.Blocks.Add(BodyParagraph("When you have multiple documents open, each appears in a separate tab. Use Ctrl+Tab to switch to the next tab and Ctrl+Shift+Tab for the previous one. Press Ctrl+W to close the current tab."));

        doc.Blocks.Add(SubheadingParagraph("Status bar"));
        doc.Blocks.Add(BodyParagraph("The status bar at the bottom of the window shows the current page number, word count, and other status information. Screen readers can read the status bar using their standard status bar reading command (NVDA+End in NVDA)."));
        return doc;
    }

    private FlowDocument Content_Printing()
    {
        var doc = NewDoc();
        doc.Blocks.Add(TitleParagraph("Page Setup and Printing"));
        doc.Blocks.Add(BodyParagraph("The File menu has two commands for printing your document."));

        doc.Blocks.Add(SubheadingParagraph("Page Setup"));
        doc.Blocks.Add(BodyParagraph("File > Page Setup opens a dialog where you can choose the paper size, orientation (portrait or landscape), and page margins used when printing."));

        doc.Blocks.Add(SubheadingParagraph("Print Preview"));
        doc.Blocks.Add(BodyParagraph("File > Print Preview shows how your document will look when printed, using the current page setup. From there you can print directly."));

        doc.Blocks.Add(SubheadingParagraph("Printing"));
        doc.Blocks.Add(BodyParagraph("Press Ctrl+P, or choose File > Print, to open the standard Windows print dialog and send the document to a printer."));
        return doc;
    }

    private FlowDocument Content_BatchConvert()
    {
        var doc = NewDoc();
        doc.Blocks.Add(TitleParagraph("Batch and Split Conversion"));
        doc.Blocks.Add(BodyParagraph("Two File menu commands help when you need to convert many documents at once, or break one large document into pieces."));

        doc.Blocks.Add(SubheadingParagraph("Batch Document Convert"));
        doc.Blocks.Add(BodyParagraph("File > Batch Document Convert lets you select a whole folder — or a list of individual files — and convert every one of them to a chosen output format (such as DOCX, PDF, or EPUB) in one operation, without opening each file individually."));

        doc.Blocks.Add(SubheadingParagraph("Split and Convert"));
        doc.Blocks.Add(BodyParagraph("File > Split and Convert takes a single large document and splits it into several smaller output files — for example, one file per chapter or per a chosen number of pages — converting each piece as it goes."));
        return doc;
    }

    private FlowDocument Content_Editing()
    {
        var doc = NewDoc();
        doc.Blocks.Add(TitleParagraph("Editing Documents"));
        doc.Blocks.Add(BodyParagraph("ScanMaster includes a full-featured word processor. You can type, edit, format text, work with styles, insert tables and images, and use all the editing tools you would expect from a modern word processor. Every feature is accessible via keyboard shortcuts."));
        doc.Blocks.Add(BodyParagraph("Expand the subtopics in the tree to learn about specific editing features."));
        return doc;
    }

    private FlowDocument Content_TextEditing()
    {
        var doc = NewDoc();
        doc.Blocks.Add(TitleParagraph("Text Editing"));
        doc.Blocks.Add(BodyParagraph("ScanMaster provides standard text editing capabilities. You can type, select, cut, copy, paste, and undo changes just as you would in any word processor."));

        doc.Blocks.Add(SubheadingParagraph("Basic editing shortcuts"));
        doc.Blocks.Add(MakeShortcutList(
            ("Ctrl+Z", "Undo the last action."),
            ("Ctrl+Y", "Redo the last undone action."),
            ("Ctrl+X", "Cut the selected text to the clipboard."),
            ("Ctrl+C", "Copy the selected text to the clipboard."),
            ("Ctrl+V", "Paste from the clipboard, preserving formatting."),
            ("Ctrl+Shift+V", "Paste as plain text, stripping all formatting."),
            ("Ctrl+A", "Select all text in the current page.")
        ));

        doc.Blocks.Add(SubheadingParagraph("Selecting text"));
        doc.Blocks.Add(BodyParagraph("Hold Shift while pressing arrow keys to select text. Shift+Home selects to the beginning of the line, and Shift+End selects to the end. Shift+Ctrl+Home selects to the start of the document, and Shift+Ctrl+End selects to the end."));

        doc.Blocks.Add(SubheadingParagraph("Changing case"));
        doc.Blocks.Add(BodyParagraph("Select text and press Shift+F3 to cycle through uppercase, lowercase, and title case."));

        doc.Blocks.Add(SubheadingParagraph("Inserting special content"));
        doc.Blocks.Add(MakeShortcutList(
            ("Ctrl+K", "Insert a hyperlink at the current position."),
            ("Alt+Shift+D", "Insert the current date and time."),
            ("Ctrl+Alt+M", "Insert a comment at the current position.")
        ));
        return doc;
    }

    private FlowDocument Content_FindReplace()
    {
        var doc = NewDoc();
        doc.Blocks.Add(TitleParagraph("Find and Replace"));

        doc.Blocks.Add(SubheadingParagraph("Finding text"));
        doc.Blocks.Add(BodyParagraph("Press Ctrl+F to open the Find and Replace dialog. Type your search text in the Find field and press Enter to find the next occurrence. The dialog will announce when it finds a match and when it reaches the end of the document."));

        doc.Blocks.Add(SubheadingParagraph("Replacing text"));
        doc.Blocks.Add(BodyParagraph("Press Ctrl+H to open the Find and Replace dialog with the Replace field focused. Enter the text to find and the replacement text. Use the Replace button to replace the current match, or Replace All to replace every occurrence in the document at once."));

        doc.Blocks.Add(SubheadingParagraph("Go to Page"));
        doc.Blocks.Add(BodyParagraph("Press Ctrl+G to open the Go to Page dialog. Type a page number and press Enter to jump directly to that page."));
        return doc;
    }

    private FlowDocument Content_Formatting()
    {
        var doc = NewDoc();
        doc.Blocks.Add(TitleParagraph("Formatting Text"));
        doc.Blocks.Add(BodyParagraph("ScanMaster supports rich text formatting including bold, italic, underline, font changes, text size, superscript, and subscript."));

        doc.Blocks.Add(SubheadingParagraph("Character formatting shortcuts"));
        doc.Blocks.Add(MakeShortcutList(
            ("Ctrl+B", "Toggle bold on the selected text."),
            ("Ctrl+I", "Toggle italic on the selected text."),
            ("Ctrl+U", "Toggle underline on the selected text."),
            ("Ctrl+=", "Toggle subscript."),
            ("Ctrl+Shift+=", "Toggle superscript.")
        ));

        doc.Blocks.Add(SubheadingParagraph("Font dialog"));
        doc.Blocks.Add(BodyParagraph("For more formatting options, open the Font dialog from the Format menu. Here you can change the font family, size, colour, and other character properties. All controls in the dialog are labelled for screen reader access."));

        doc.Blocks.Add(SubheadingParagraph("Text colour and highlight"));
        doc.Blocks.Add(BodyParagraph("Format > Text Color changes the colour of the selected text. Format > Highlight applies a background highlight colour behind the selected text, similar to a highlighter pen."));

        doc.Blocks.Add(SubheadingParagraph("Change case"));
        doc.Blocks.Add(BodyParagraph("The Format > Change Case submenu converts the selected text to UPPERCASE, lowercase, Title Case, or Sentence case without retyping it."));

        doc.Blocks.Add(SubheadingParagraph("Symbols and special characters"));
        doc.Blocks.Add(BodyParagraph("Insert > Symbol opens a dialog for inserting characters that aren't on your keyboard, such as accented letters, currency signs, or mathematical symbols."));

        doc.Blocks.Add(SubheadingParagraph("Paragraph formatting"));
        doc.Blocks.Add(BodyParagraph("Open the Paragraph dialog from the Format menu to adjust alignment, indentation, and spacing. You can set left, right, and first-line indentation, as well as spacing before and after paragraphs. Format > Tabs and Format > Borders and Shading offer further, more specialised paragraph formatting — see their own help topics."));

        doc.Blocks.Add(SubheadingParagraph("Zoom"));
        doc.Blocks.Add(MakeShortcutList(
            ("Ctrl++", "Zoom in (increase text size on screen)."),
            ("Ctrl+-", "Zoom out (decrease text size on screen)."),
            ("Ctrl+0", "Reset to normal zoom level.")
        ));
        return doc;
    }

    private FlowDocument Content_Styles()
    {
        var doc = NewDoc();
        doc.Blocks.Add(TitleParagraph("Working with Styles"));
        doc.Blocks.Add(BodyParagraph("Styles let you apply consistent formatting to your document and create a logical structure with headings. This structure is especially important for accessibility, as screen readers use headings to navigate long documents."));

        doc.Blocks.Add(SubheadingParagraph("Applying styles"));
        doc.Blocks.Add(MakeShortcutList(
            ("Ctrl+1", "Apply Heading 1 style to the current paragraph."),
            ("Ctrl+2", "Apply Heading 2 style."),
            ("Ctrl+3", "Apply Heading 3 style."),
            ("Ctrl+0", "Apply Normal style (body text).")
        ));
        doc.Blocks.Add(BodyParagraph("You can also apply styles from the Styles pane. Press F6 to cycle to the Styles pane, then use the arrow keys to select a style and press Enter to apply it to the current paragraph."));

        doc.Blocks.Add(SubheadingParagraph("Available styles"));
        doc.Blocks.Add(BodyParagraph("ScanMaster includes heading styles from Heading 1 through Heading 6, plus Normal for body text. When you apply heading styles, the document outline in the Navigation pane updates automatically, allowing you to jump between sections."));

        doc.Blocks.Add(SubheadingParagraph("Styles and speech"));
        doc.Blocks.Add(BodyParagraph("ScanMaster can associate different speech profiles with different styles. For example, you might configure headings to be read at a slower rate or with a different voice. Configure this in the Speech Settings."));
        return doc;
    }

    private FlowDocument Content_Tables()
    {
        var doc = NewDoc();
        doc.Blocks.Add(TitleParagraph("Tables"));
        doc.Blocks.Add(BodyParagraph("ScanMaster lets you create and edit tables in your documents. Tables are fully accessible to screen readers, which announce row and column positions as you navigate."));

        doc.Blocks.Add(SubheadingParagraph("Inserting a table"));
        doc.Blocks.Add(BodyParagraph("Go to the Insert menu and choose Table. The Table dialog will open where you can specify the number of rows and columns. Press Enter to insert the table at the current cursor position."));

        doc.Blocks.Add(SubheadingParagraph("Navigating within a table"));
        doc.Blocks.Add(BodyParagraph("Once inside a table, press Tab to move to the next cell and Shift+Tab to move to the previous cell. Arrow keys move within the text of a cell. Your screen reader will announce the row and column number as you move between cells."));

        doc.Blocks.Add(SubheadingParagraph("Editing tables"));
        doc.Blocks.Add(BodyParagraph("Right-click or use the context menu key while inside a table to access options for inserting or deleting rows and columns, merging cells, and adjusting table properties."));
        return doc;
    }

    private FlowDocument Content_Lists()
    {
        var doc = NewDoc();
        doc.Blocks.Add(TitleParagraph("Lists and Numbering"));
        doc.Blocks.Add(BodyParagraph("You can create bulleted and numbered lists in your documents. Lists help organize information and are properly conveyed by screen readers."));

        doc.Blocks.Add(SubheadingParagraph("Creating a list"));
        doc.Blocks.Add(BodyParagraph("Open the Format menu and choose Bullets and Numbering to open the list dialog. Select whether you want a bulleted list, a numbered list, or a lettered list, and choose a style. Press Enter to apply the list format to the current paragraph."));

        doc.Blocks.Add(SubheadingParagraph("Working with list items"));
        doc.Blocks.Add(BodyParagraph("Press Enter at the end of a list item to create a new item. Press Enter on an empty list item to end the list and return to normal paragraph format. Use Tab to increase the indentation level (creating a nested list) and Shift+Tab to decrease it."));
        return doc;
    }

    private FlowDocument Content_Images()
    {
        var doc = NewDoc();
        doc.Blocks.Add(TitleParagraph("Images and Objects"));
        doc.Blocks.Add(BodyParagraph("ScanMaster can include images in your documents. When documents are scanned, the original scanned page images are preserved alongside the OCR text. You can also insert images from files."));

        doc.Blocks.Add(SubheadingParagraph("Inserting an image"));
        doc.Blocks.Add(BodyParagraph("Go to the Insert menu and choose Object to open the Insert Object dialog. Browse for an image file and provide alt text that describes the image content. The alt text is important for accessibility, as screen readers will read it when the user encounters the image."));

        doc.Blocks.Add(SubheadingParagraph("AI image descriptions"));
        doc.Blocks.Add(BodyParagraph("If you have an AI provider configured, ScanMaster can automatically generate descriptive alt text for images using AI vision capabilities. See the AI Features section for details."));

        doc.Blocks.Add(SubheadingParagraph("Image navigation"));
        doc.Blocks.Add(BodyParagraph("Screen readers will announce images as you move through the document text. The alt text you provide is what the screen reader will read. Images without alt text will be announced as unlabelled images."));
        return doc;
    }

    private FlowDocument Content_HeadersFooters()
    {
        var doc = NewDoc();
        doc.Blocks.Add(TitleParagraph("Headers and Footers"));
        doc.Blocks.Add(BodyParagraph("Headers and footers appear at the top and bottom of each page when the document is printed or exported to PDF."));

        doc.Blocks.Add(SubheadingParagraph("Editing headers and footers"));
        doc.Blocks.Add(BodyParagraph("Open the Insert menu and choose Header and Footer to open the Header and Footer dialog. You can enter text for the header and footer sections. Use the available placeholders to insert automatic fields:"));
        doc.Blocks.Add(MakeBulletList(
            "Page number — inserts the current page number.",
            "Total pages — inserts the total number of pages.",
            "Date — inserts the current date.",
            "Document title — inserts the file name."
        ));
        doc.Blocks.Add(BodyParagraph("Headers and footers support left, centre, and right alignment so you can position content across the top or bottom of each page."));
        return doc;
    }

    private FlowDocument Content_Bookmarks()
    {
        var doc = NewDoc();
        doc.Blocks.Add(TitleParagraph("Bookmarks"));
        doc.Blocks.Add(BodyParagraph("Bookmarks let you mark positions in your document so you can quickly jump back to them later. This is especially useful in long documents."));

        doc.Blocks.Add(SubheadingParagraph("Adding a bookmark"));
        doc.Blocks.Add(BodyParagraph("Place your cursor where you want to create a bookmark. Open the Insert menu and choose Bookmark, or use the Bookmarks dialog. Give your bookmark a descriptive name so you can identify it later."));

        doc.Blocks.Add(SubheadingParagraph("Navigating bookmarks"));
        doc.Blocks.Add(MakeShortcutList(
            ("Ctrl+F2", "Jump to the next bookmark in the document."),
            ("Shift+F2", "Jump to the previous bookmark.")
        ));

        doc.Blocks.Add(SubheadingParagraph("Managing bookmarks"));
        doc.Blocks.Add(BodyParagraph("Open the Manage Bookmarks dialog from the Insert menu to see a list of all bookmarks. From here you can jump to any bookmark, rename it, or delete it."));
        return doc;
    }

    private FlowDocument Content_Comments()
    {
        var doc = NewDoc();
        doc.Blocks.Add(TitleParagraph("Comments"));
        doc.Blocks.Add(BodyParagraph("Comments let you add notes and annotations to your document without changing the document text. They are useful for review and collaboration."));

        doc.Blocks.Add(SubheadingParagraph("Adding a comment"));
        doc.Blocks.Add(BodyParagraph("Place your cursor where you want to attach a comment, or select the text you want to comment on. Press Ctrl+Alt+M or choose Insert Comment from the menu. Type your comment in the dialog that appears and press Enter to add it."));

        doc.Blocks.Add(SubheadingParagraph("Viewing comments"));
        doc.Blocks.Add(BodyParagraph("Open the Comments dialog from the Review menu to see all comments in the document. The dialog shows the comment text, the author, the date, and the text that the comment is attached to. You can navigate between comments and delete them from this dialog."));

        doc.Blocks.Add(SubheadingParagraph("Screen reader support"));
        doc.Blocks.Add(BodyParagraph("When your cursor passes through text that has a comment attached, the screen reader will announce that a comment is present. Use the Comments dialog to read the full comment text."));
        return doc;
    }

    private FlowDocument Content_Footnotes()
    {
        var doc = NewDoc();
        doc.Blocks.Add(TitleParagraph("Footnotes and Endnotes"));
        doc.Blocks.Add(BodyParagraph("Footnotes and endnotes let you add supplementary notes or citations that appear separately from the main body text — footnotes at the bottom of a page, endnotes gathered at the end of the document."));

        doc.Blocks.Add(SubheadingParagraph("Inserting a note"));
        doc.Blocks.Add(BodyParagraph("Place your cursor where the note reference should appear, then choose Insert > Footnote or Insert > Endnote. The reference marker is inserted as superscript text at the caret."));

        doc.Blocks.Add(SubheadingParagraph("Screen reader support"));
        doc.Blocks.Add(BodyParagraph("Note reference markers are real superscript characters, so a screen reader reading through the document will announce them the same way it announces any other superscript text."));
        return doc;
    }

    private FlowDocument Content_TableOfContents()
    {
        var doc = NewDoc();
        doc.Blocks.Add(TitleParagraph("Table of Contents"));
        doc.Blocks.Add(BodyParagraph("ScanMaster can build a table of contents automatically from the headings already in your document."));

        doc.Blocks.Add(SubheadingParagraph("Inserting a table of contents"));
        doc.Blocks.Add(BodyParagraph("Place your cursor where you want the table of contents to appear, then choose Insert > Table of Contents. ScanMaster scans every page for Heading 1 through Heading 6 paragraphs and inserts one entry per heading, indented to match its heading level."));
        doc.Blocks.Add(BodyParagraph("Because the table of contents is built from your document's existing headings, keeping your heading levels consistent (see Working with Styles) produces a cleaner table of contents."));
        return doc;
    }

    private FlowDocument Content_Equations()
    {
        var doc = NewDoc();
        doc.Blocks.Add(TitleParagraph("Equations"));
        doc.Blocks.Add(BodyParagraph("Choose Insert > Equation to type a mathematical expression, either as plain text or LaTeX-style notation (for example, x^2 + y^2 = z^2). The expression is inserted at the caret in a math-oriented font."));
        doc.Blocks.Add(BodyParagraph("Equations are inserted as regular formatted text — there is currently no dedicated equation-editor object, and no special \"Equation:\" announcement for screen readers, so a note describing the equation in surrounding text is helpful if the notation itself would be hard to follow by ear."));
        return doc;
    }

    private FlowDocument Content_BordersShading()
    {
        var doc = NewDoc();
        doc.Blocks.Add(TitleParagraph("Borders and Shading"));
        doc.Blocks.Add(BodyParagraph("Format > Borders and Shading opens a dialog for adding a background shading colour behind the selected text."));
        doc.Blocks.Add(BodyParagraph("Note: only shading (a background colour behind text) is supported. The document editor's underlying text engine has no way to draw a paragraph border, so border styles offered in the dialog do not have a visible effect — the status bar will say so if you pick one."));
        return doc;
    }

    private FlowDocument Content_TabStops()
    {
        var doc = NewDoc();
        doc.Blocks.Add(TitleParagraph("Tab Stops"));
        doc.Blocks.Add(BodyParagraph("Format > Tabs opens a dialog for setting a custom tab stop position for the selected paragraph(s), in inches from the left margin."));
        doc.Blocks.Add(BodyParagraph("This is a basic implementation: only the first (leftmost) tab stop you set is actually applied, using the paragraph's left-indent — it is not a full multi-stop tab ruler."));
        return doc;
    }

    private FlowDocument Content_DocumentLanguage()
    {
        var doc = NewDoc();
        doc.Blocks.Add(TitleParagraph("Document Language"));
        doc.Blocks.Add(BodyParagraph("Format > Language lets you tag the selected text with a specific language, or mark it to be skipped by spell check and grammar check entirely (useful for quoted foreign-language text, code samples, or proper nouns)."));
        doc.Blocks.Add(BodyParagraph("The language you choose also feeds screen readers' automatic language switching, so NVDA and JAWS can switch to the correct pronunciation when reading a passage tagged with a different language than the rest of the document."));
        return doc;
    }

    private FlowDocument Content_Pages()
    {
        var doc = NewDoc();
        doc.Blocks.Add(TitleParagraph("Working with Pages"));
        doc.Blocks.Add(BodyParagraph("ScanMaster documents can have multiple pages. Each page is a separate editing area. Pages are commonly created when scanning multi-page documents or importing PDFs, but you can also add pages manually."));
        doc.Blocks.Add(BodyParagraph("Expand the subtopics below for details on navigating and managing pages."));
        return doc;
    }

    private FlowDocument Content_PageNavigation()
    {
        var doc = NewDoc();
        doc.Blocks.Add(TitleParagraph("Page Navigation"));
        doc.Blocks.Add(BodyParagraph("When your document has multiple pages, you can move between them using the following shortcuts:"));

        doc.Blocks.Add(MakeShortcutList(
            ("Ctrl+Page Down", "Go to the next page."),
            ("Ctrl+Page Up", "Go to the previous page."),
            ("Ctrl+G", "Open the Go to Page dialog to jump to a specific page number.")
        ));

        doc.Blocks.Add(SubheadingParagraph("Page sidebar"));
        doc.Blocks.Add(BodyParagraph("Press F6 to cycle to the page sidebar. This is a list of all pages in your document. Use the up and down arrow keys to select a page and press Enter to navigate to it. Each page is announced by its number and any title or label it has."));
        return doc;
    }

    private FlowDocument Content_PageManagement()
    {
        var doc = NewDoc();
        doc.Blocks.Add(TitleParagraph("Adding, Deleting, and Reordering Pages"));

        doc.Blocks.Add(SubheadingParagraph("Adding pages"));
        doc.Blocks.Add(BodyParagraph("Open the Page menu to add new blank pages. You can insert a page before or after the current page."));

        doc.Blocks.Add(SubheadingParagraph("Deleting pages"));
        doc.Blocks.Add(BodyParagraph("Open the Page menu and choose Delete Page to remove the current page. You will be asked to confirm before the page is deleted. If your document has only one page, it cannot be deleted."));

        doc.Blocks.Add(SubheadingParagraph("Reordering pages"));
        doc.Blocks.Add(MakeShortcutList(
            ("Ctrl+Shift+Up", "Move the current page up (earlier in the document)."),
            ("Ctrl+Shift+Down", "Move the current page down (later in the document).")
        ));
        doc.Blocks.Add(BodyParagraph("You can also open the Page Reorder dialog from the Page menu for a more detailed reordering interface, where you can move pages to specific positions."));
        return doc;
    }

    private FlowDocument Content_Scanning()
    {
        var doc = NewDoc();
        doc.Blocks.Add(TitleParagraph("Scanning and OCR"));
        doc.Blocks.Add(BodyParagraph("ScanMaster can acquire images from TWAIN-compatible scanners and webcams, then convert them to editable text using optical character recognition (OCR). This section covers all aspects of scanning, OCR, and PDF import."));
        doc.Blocks.Add(BodyParagraph("Expand the subtopics below for details on each feature."));
        return doc;
    }

    private FlowDocument Content_ScanDocument()
    {
        var doc = NewDoc();
        doc.Blocks.Add(TitleParagraph("Scanning a Document"));
        doc.Blocks.Add(BodyParagraph("Press Ctrl+Shift+Q to open the Scan dialog. This connects to your TWAIN-compatible scanner and lets you acquire page images."));

        doc.Blocks.Add(SubheadingParagraph("Scan dialog"));
        doc.Blocks.Add(BodyParagraph("The Scan dialog lets you choose your scanner source and configure scan settings. You can select colour mode (colour, greyscale, or black and white), resolution, and paper size. Once configured, press the Scan button to acquire a page."));

        doc.Blocks.Add(SubheadingParagraph("Multi-page scanning"));
        doc.Blocks.Add(BodyParagraph("After scanning one page, you can scan additional pages. Each scanned page is added as a new page in your document. The scanner will return to ready state between pages so you can place the next sheet."));

        doc.Blocks.Add(SubheadingParagraph("OCR after scanning"));
        doc.Blocks.Add(BodyParagraph("After scanning, OCR is performed automatically to convert the scanned image into editable text. The original scanned image is preserved alongside the text. You can choose which OCR engine and language to use in the Scan dialog or in Preferences."));

        doc.Blocks.Add(SubheadingParagraph("AI post-processing"));
        doc.Blocks.Add(BodyParagraph("If you have AI features enabled, you can turn on AI proofreading, layout preservation, and image description directly in the Scan dialog. These options appear as checkboxes in the dialog and are applied automatically after OCR completes."));
        return doc;
    }

    private FlowDocument Content_CameraCapture()
    {
        var doc = NewDoc();
        doc.Blocks.Add(TitleParagraph("Camera Capture"));
        doc.Blocks.Add(BodyParagraph("Press Ctrl+Shift+C to open the Camera Capture dialog. This lets you use a webcam or connected camera to photograph documents and perform OCR on the captured images."));

        doc.Blocks.Add(SubheadingParagraph("Using camera capture"));
        doc.Blocks.Add(BodyParagraph("The Camera Capture dialog shows a live preview from your camera. Press the Capture button to take a photograph. The captured image will be processed with OCR and added as a new page in your document."));
        doc.Blocks.Add(BodyParagraph("Camera capture is useful when you do not have a flatbed scanner available. For best results, ensure the document is well-lit and the camera is held steady above the page."));

        doc.Blocks.Add(SubheadingParagraph("Tips for good captures"));
        doc.Blocks.Add(MakeBulletList(
            "Use even, bright lighting to avoid shadows.",
            "Hold the camera parallel to the page to minimise distortion.",
            "Ensure the entire page is within the camera frame.",
            "Keep the camera steady while capturing."
        ));
        return doc;
    }

    private FlowDocument Content_OcrEngines()
    {
        var doc = NewDoc();
        doc.Blocks.Add(TitleParagraph("OCR Engines"));
        doc.Blocks.Add(BodyParagraph("ScanMaster supports multiple OCR engines. You can switch between them depending on your needs. Local engines work offline, while cloud engines require an internet connection but may produce better results for complex layouts."));

        doc.Blocks.Add(SubheadingParagraph("Local engines"));
        doc.Blocks.Add(MakeBulletList(
            "Windows OCR — Built into Windows. Supports languages installed through Windows Settings. Good general-purpose accuracy with no additional setup required.",
            "Tesseract — An open-source OCR engine with wide language support. Language packs can be downloaded from the OCR Language Packs manager. Provides good accuracy for most printed text.",
            "PaddleOCR — A high-accuracy engine developed by Baidu. Particularly strong with dense text and non-Latin scripts."
        ));

        doc.Blocks.Add(SubheadingParagraph("Cloud engines"));
        doc.Blocks.Add(MakeBulletList(
            "Mistral OCR — Uses the Mistral AI platform for document OCR. Excellent for complex layouts with tables and figures.",
            "Mathpix — Specialises in mathematical and scientific documents. Excels at recognising equations, formulas, and technical notation.",
            "Datalab — Cloud OCR service with strong multilingual support.",
            "Doctly — Document-focused OCR with layout-aware text extraction.",
            "Tensorlake — Cloud OCR engine with high accuracy for printed and handwritten text."
        ));

        doc.Blocks.Add(SubheadingParagraph("Choosing an engine"));
        doc.Blocks.Add(BodyParagraph("For most documents, Windows OCR or Tesseract will work well. Use cloud engines when you need higher accuracy, particularly for documents with complex layouts, tables, mathematical notation, or poor print quality. Cloud engines require an API key, which you can configure in Preferences."));
        return doc;
    }

    private FlowDocument Content_OcrLanguages()
    {
        var doc = NewDoc();
        doc.Blocks.Add(TitleParagraph("OCR Language Packs"));
        doc.Blocks.Add(BodyParagraph("OCR engines need language-specific data to recognise text. ScanMaster includes an OCR Language Manager that lets you download and install language packs for Tesseract."));

        doc.Blocks.Add(SubheadingParagraph("Managing language packs"));
        doc.Blocks.Add(BodyParagraph("Open the OCR Language Manager from the Scan menu. The dialog shows a list of available languages. Select a language and press the Download button to install it. Once installed, the language will appear in the OCR language selection dropdown."));

        doc.Blocks.Add(SubheadingParagraph("Windows OCR languages"));
        doc.Blocks.Add(BodyParagraph("Windows OCR uses language packs installed through Windows Settings. To add a language for Windows OCR, open Windows Settings, go to Time and Language, then Language and Region, and install the language you need. The OCR capability is included with most language packs."));

        doc.Blocks.Add(SubheadingParagraph("Setting the default language"));
        doc.Blocks.Add(BodyParagraph("You can set the default OCR language in Preferences under OCR Settings. This is the language that will be selected automatically when you scan a new document."));
        return doc;
    }

    private FlowDocument Content_PdfImport()
    {
        var doc = NewDoc();
        doc.Blocks.Add(TitleParagraph("Importing PDFs"));
        doc.Blocks.Add(BodyParagraph("ScanMaster can import PDF files, extracting text and images from each page. When you open a PDF file, the PDF Import dialog appears with several options."));

        doc.Blocks.Add(SubheadingParagraph("Import modes"));
        doc.Blocks.Add(MakeBulletList(
            "Text extraction — Extracts text that is already embedded in the PDF. This is fast and works well for PDFs created from digital sources (such as Word documents or web pages).",
            "OCR — Performs optical character recognition on each page image. Use this for scanned PDFs that contain images of text rather than actual text.",
            "Cloud OCR — Sends pages to a cloud OCR engine for higher accuracy. Requires an internet connection and a configured API key."
        ));

        doc.Blocks.Add(SubheadingParagraph("AI options"));
        doc.Blocks.Add(BodyParagraph("The PDF Import dialog includes checkboxes for AI post-processing features:"));
        doc.Blocks.Add(MakeBulletList(
            "AI Proofread — Uses an AI model to fix OCR errors in the extracted text.",
            "AI Layout — Uses AI to detect and preserve document structure such as headings, lists, and tables.",
            "AI Describe Images — Uses AI vision to generate alt text for images found in the PDF."
        ));

        doc.Blocks.Add(SubheadingParagraph("Page range"));
        doc.Blocks.Add(BodyParagraph("You can import all pages or specify a page range. For large PDFs, importing a subset of pages can save time."));

        doc.Blocks.Add(SubheadingParagraph("Progress"));
        doc.Blocks.Add(BodyParagraph("During import, a progress dialog shows which page is being processed and the current step (extracting, OCR, AI processing). The progress is announced to screen readers as it updates."));
        return doc;
    }

    private FlowDocument Content_AiFeatures()
    {
        var doc = NewDoc();
        doc.Blocks.Add(TitleParagraph("AI Features"));
        doc.Blocks.Add(BodyParagraph("ScanMaster integrates with large language models to provide intelligent features that enhance OCR results, describe images, and assist with writing. All AI features are optional and require a configured AI provider with a valid API key."));
        doc.Blocks.Add(BodyParagraph("Expand the subtopics below to learn about each AI feature in detail."));

        doc.Blocks.Add(SubheadingParagraph("Privacy note"));
        doc.Blocks.Add(BodyParagraph("When you use cloud AI features, the text or images being processed are sent to the AI provider's servers. If you use Ollama, processing happens entirely on your local machine. Review the privacy policy of your chosen provider if you are working with sensitive documents."));
        return doc;
    }

    private FlowDocument Content_AiProofreading()
    {
        var doc = NewDoc();
        doc.Blocks.Add(TitleParagraph("AI Proofreading"));
        doc.Blocks.Add(BodyParagraph("AI Proofreading uses a large language model to fix errors introduced by OCR. This is particularly helpful for scanned documents where OCR may misread characters, split words incorrectly, or introduce garbled text."));

        doc.Blocks.Add(SubheadingParagraph("How it works"));
        doc.Blocks.Add(BodyParagraph("When AI proofreading is enabled, the OCR text is sent to the configured AI provider after recognition. The AI model reads the text, identifies likely OCR errors (such as confused characters, broken words, or missing punctuation), and returns a corrected version. The corrected text replaces the original OCR output."));

        doc.Blocks.Add(SubheadingParagraph("When to use it"));
        doc.Blocks.Add(MakeBulletList(
            "Documents with poor print quality or unusual fonts where OCR accuracy is low.",
            "Older or degraded documents where characters may be partially obscured.",
            "Any scanned document where you want the highest possible text accuracy."
        ));

        doc.Blocks.Add(SubheadingParagraph("Enabling AI proofreading"));
        doc.Blocks.Add(BodyParagraph("In the Scan dialog, PDF Import dialog, or Camera Capture dialog, check the AI Proofread checkbox. You must have an AI provider configured in Preferences for this option to work."));
        return doc;
    }

    private FlowDocument Content_AiLayout()
    {
        var doc = NewDoc();
        doc.Blocks.Add(TitleParagraph("Layout Preservation"));
        doc.Blocks.Add(BodyParagraph("AI Layout Preservation analyses scanned pages and detects the document structure, including headings, subheadings, paragraphs, lists, and tables. It then applies the appropriate styles to the recognised text, creating a properly structured document."));

        doc.Blocks.Add(SubheadingParagraph("How it works"));
        doc.Blocks.Add(BodyParagraph("The AI model receives the OCR text along with context about its position on the page. It identifies structural elements and returns the text with appropriate markup. ScanMaster then applies heading styles, creates lists, and formats tables to match the original document layout."));

        doc.Blocks.Add(SubheadingParagraph("Benefits"));
        doc.Blocks.Add(MakeBulletList(
            "Headings are properly tagged so screen readers can navigate by heading level.",
            "Lists are preserved as actual lists rather than lines of text with dashes.",
            "Tables are reconstructed as accessible table structures.",
            "The document navigation pane is automatically populated with the detected heading structure."
        ));

        doc.Blocks.Add(SubheadingParagraph("Enabling layout preservation"));
        doc.Blocks.Add(BodyParagraph("Check the AI Layout checkbox in the Scan dialog, PDF Import dialog, or Camera Capture dialog. This feature works best when combined with AI Proofreading."));
        return doc;
    }

    private FlowDocument Content_AiImageDescriptions()
    {
        var doc = NewDoc();
        doc.Blocks.Add(TitleParagraph("Image Descriptions"));
        doc.Blocks.Add(BodyParagraph("AI Image Description uses vision-capable AI models to analyse images in your documents and generate descriptive alt text. This makes images accessible to screen reader users by providing a text description of what the image shows."));

        doc.Blocks.Add(SubheadingParagraph("How it works"));
        doc.Blocks.Add(BodyParagraph("When enabled, ScanMaster sends each image to the AI provider's vision model. The model analyses the image content and returns a natural-language description. This description is stored as the image's alt text, which screen readers will read when the user encounters the image."));

        doc.Blocks.Add(SubheadingParagraph("Types of descriptions"));
        doc.Blocks.Add(BodyParagraph("The AI generates descriptions appropriate to the content: photographs get descriptions of the scene, charts and graphs get descriptions of the data they show, diagrams get descriptions of the elements and their relationships, and decorative images are identified as such."));

        doc.Blocks.Add(SubheadingParagraph("Enabling image descriptions"));
        doc.Blocks.Add(BodyParagraph("Check the AI Describe Images checkbox in the Scan dialog, PDF Import dialog, or Camera Capture dialog. The AI provider must support vision capabilities (most modern models do)."));
        return doc;
    }

    private FlowDocument Content_AiAssistant()
    {
        var doc = NewDoc();
        doc.Blocks.Add(TitleParagraph("AI Assistant"));
        doc.Blocks.Add(BodyParagraph("The AI Assistant is a conversational interface that lets you interact with an AI model about your document. You can ask it to summarise text, simplify language, rewrite content, answer questions about the document, or perform other text tasks."));

        doc.Blocks.Add(SubheadingParagraph("Opening the AI Assistant"));
        doc.Blocks.Add(BodyParagraph("Open the AI Assistant from the Tools menu. The dialog shows the current AI provider and model at the top, a set of quick action buttons, a text input area for your prompt, and a response area."));

        doc.Blocks.Add(SubheadingParagraph("Quick actions"));
        doc.Blocks.Add(MakeBulletList(
            "Summarise — Creates a concise summary of selected text or the entire document.",
            "Simplify — Rewrites text in simpler, easier-to-understand language.",
            "Expand — Elaborates on the selected text, adding detail.",
            "Formal — Rewrites text in a more formal tone.",
            "Translate — Translates text to another language."
        ));

        doc.Blocks.Add(SubheadingParagraph("Custom prompts"));
        doc.Blocks.Add(BodyParagraph("You can type any instruction in the prompt box. The AI will process your request using the selected text (or the entire document if nothing is selected) as context. The response appears in the result area, and you can choose to insert it into your document or copy it to the clipboard."));
        return doc;
    }

    private FlowDocument Content_AiProviders()
    {
        var doc = NewDoc();
        doc.Blocks.Add(TitleParagraph("Configuring AI Providers"));
        doc.Blocks.Add(BodyParagraph("To use AI features, you must configure at least one AI provider. ScanMaster supports multiple providers, allowing you to choose based on your preferences for quality, speed, cost, or privacy."));

        doc.Blocks.Add(SubheadingParagraph("Supported providers"));
        doc.Blocks.Add(MakeBulletList(
            "OpenAI — Provides GPT models. Requires an API key from platform.openai.com.",
            "Anthropic — Provides Claude models. Requires an API key from console.anthropic.com.",
            "Google Gemini — Provides Gemini models. Requires an API key from Google AI Studio.",
            "Mistral — Provides Mistral models. Requires an API key from console.mistral.ai.",
            "OpenRouter — A proxy that provides access to many models from different providers through a single API key. Get your key from openrouter.ai.",
            "Ollama — Runs models locally on your computer. No API key needed. Install Ollama from ollama.com and download models to use them offline with full privacy."
        ));

        doc.Blocks.Add(SubheadingParagraph("Setting up a provider"));
        doc.Blocks.Add(BodyParagraph("Open Preferences from the Edit menu, then go to the AI tab. Select a provider from the dropdown, enter your API key, and choose a model. Press the Test button to verify that the connection works."));

        doc.Blocks.Add(SubheadingParagraph("Using Ollama for privacy"));
        doc.Blocks.Add(BodyParagraph("If you want to keep all processing on your local machine, use Ollama. Install it, download a model (such as llama3 or mistral), and configure ScanMaster to use Ollama as its provider. No data will be sent to external servers."));
        return doc;
    }

    private FlowDocument Content_Speech()
    {
        var doc = NewDoc();
        doc.Blocks.Add(TitleParagraph("Speech and Reading"));
        doc.Blocks.Add(BodyParagraph("ScanMaster includes a built-in speech synthesis engine that can read your documents aloud using SAPI 5 voices. This is separate from your screen reader and gives you direct control over how document text is read, including the ability to navigate by character, word, sentence, and paragraph."));
        doc.Blocks.Add(BodyParagraph("Expand the subtopics below for details on reading, navigation, settings, and audio export."));
        return doc;
    }

    private FlowDocument Content_SpeechReading()
    {
        var doc = NewDoc();
        doc.Blocks.Add(TitleParagraph("Reading Text Aloud"));
        doc.Blocks.Add(BodyParagraph("ScanMaster can read your document text aloud using the built-in speech engine. This is independent of your screen reader, giving you a dedicated reading experience with full control over speed, voice, and navigation."));

        doc.Blocks.Add(SubheadingParagraph("Reading shortcuts"));
        doc.Blocks.Add(MakeShortcutList(
            ("Ctrl+F5", "Read All — Read the entire document from the beginning."),
            ("F5", "Read from Cursor — Start reading from the current cursor position."),
            ("Escape", "Stop — Stop reading immediately."),
            ("Ctrl+Space", "Pause or Resume — Pause reading and resume from where you stopped.")
        ));

        doc.Blocks.Add(SubheadingParagraph("Reading behaviour"));
        doc.Blocks.Add(BodyParagraph("When reading aloud, ScanMaster highlights the current word or sentence being spoken. The cursor follows the reading position. If you have per-style speech profiles configured, headings and other styled text will be read with different voice settings."));
        return doc;
    }

    private FlowDocument Content_SpeechNavigation()
    {
        var doc = NewDoc();
        doc.Blocks.Add(TitleParagraph("Speech Navigation"));
        doc.Blocks.Add(BodyParagraph("ScanMaster provides fine-grained speech navigation that lets you move through the document and hear text at different levels of granularity. This is especially useful for reviewing scanned text word by word or character by character."));

        doc.Blocks.Add(SubheadingParagraph("Navigation shortcuts"));
        doc.Blocks.Add(MakeShortcutList(
            ("Alt+Right", "Next character — Move to and speak the next character."),
            ("Alt+Left", "Previous character — Move to and speak the previous character."),
            ("Ctrl+Alt+Right", "Next word — Move to and speak the next word."),
            ("Ctrl+Alt+Left", "Previous word — Move to and speak the previous word."),
            ("Alt+Down", "Next line — Move to and speak the next line."),
            ("Alt+Up", "Previous line — Move to and speak the previous line."),
            ("Ctrl+Shift+]", "Next sentence — Move to and speak the next sentence."),
            ("Ctrl+Shift+[", "Previous sentence — Move to and speak the previous sentence."),
            ("Ctrl+Shift+}", "Next paragraph — Move to and speak the next paragraph."),
            ("Ctrl+Shift+{", "Previous paragraph — Move to and speak the previous paragraph.")
        ));

        doc.Blocks.Add(SubheadingParagraph("Using speech navigation for proofreading"));
        doc.Blocks.Add(BodyParagraph("Speech navigation is particularly useful for proofreading scanned documents. By stepping through text word by word or character by character, you can catch OCR errors that might be missed when reading at full speed."));
        return doc;
    }

    private FlowDocument Content_SpeechSettings()
    {
        var doc = NewDoc();
        doc.Blocks.Add(TitleParagraph("Speech Settings"));
        doc.Blocks.Add(BodyParagraph("You can customise how ScanMaster reads text aloud, including the voice, speed, volume, and pitch."));

        doc.Blocks.Add(SubheadingParagraph("Adjusting speech on the fly"));
        doc.Blocks.Add(MakeShortcutList(
            ("Ctrl+]", "Increase speech rate."),
            ("Ctrl+[", "Decrease speech rate."),
            ("Ctrl+Shift+]", "Increase volume."),
            ("Ctrl+Shift+[", "Decrease volume."),
            ("Ctrl+Alt+]", "Increase pitch."),
            ("Ctrl+Alt+[", "Decrease pitch.")
        ));

        doc.Blocks.Add(SubheadingParagraph("Speech Settings dialog"));
        doc.Blocks.Add(BodyParagraph("Open the Speech Settings dialog from the Speech menu for detailed configuration. Here you can:"));
        doc.Blocks.Add(MakeBulletList(
            "Select a SAPI 5 voice from those installed on your system.",
            "Set the default rate, volume, and pitch.",
            "Configure per-style speech profiles, so headings are read with different settings than body text.",
            "Set up speech pronunciation rules for special words or abbreviations."
        ));

        doc.Blocks.Add(SubheadingParagraph("Per-style speech profiles"));
        doc.Blocks.Add(BodyParagraph("You can assign different speech settings to different paragraph styles. For example, you might want headings to be read more slowly and at a higher pitch to distinguish them from body text. Configure this in the Speech Settings dialog under the Profiles tab."));
        return doc;
    }

    private FlowDocument Content_SapiTags()
    {
        var doc = NewDoc();
        doc.Blocks.Add(TitleParagraph("SAPI Tags"));
        doc.Blocks.Add(BodyParagraph("SAPI tags are special markers you can insert into your document to control how the speech engine pronounces or emphasises specific words or phrases. They are similar to SSML tags used in other speech systems."));

        doc.Blocks.Add(SubheadingParagraph("Inserting SAPI tags"));
        doc.Blocks.Add(BodyParagraph("Open the SAPI Tag dialog from the Insert menu. Select the type of tag you want to insert, configure its properties, and press Insert. The tag is embedded in the document text and is not visible when printing or exporting, but it affects how the speech engine reads the text."));

        doc.Blocks.Add(SubheadingParagraph("Common tag types"));
        doc.Blocks.Add(MakeBulletList(
            "Pronunciation — Specifies how a word should be pronounced (useful for proper nouns, abbreviations, or technical terms).",
            "Emphasis — Adds emphasis to a word or phrase.",
            "Rate — Changes the speech rate for a section of text.",
            "Volume — Changes the volume for a section of text.",
            "Pitch — Changes the pitch for a section of text.",
            "Pause — Inserts a timed pause in the speech output."
        ));
        return doc;
    }

    private FlowDocument Content_AudioExport()
    {
        var doc = NewDoc();
        doc.Blocks.Add(TitleParagraph("Saving as Audio"));
        doc.Blocks.Add(BodyParagraph("ScanMaster can export your document as an audio file, creating a spoken version of the text using the configured speech engine. This is useful for creating audio books from scanned documents or for listening to documents on the go."));

        doc.Blocks.Add(SubheadingParagraph("Exporting audio"));
        doc.Blocks.Add(BodyParagraph("Open the Audio Export dialog from the File menu. Configure the following options:"));
        doc.Blocks.Add(MakeBulletList(
            "Voice — Select the SAPI 5 voice to use for the recording.",
            "Output format — Choose between WAV (uncompressed) or MP3 (compressed, requires ffmpeg).",
            "Chapter markers — When enabled, each page or heading becomes a chapter in the audio file. MP3 files use ID3 chapter tags.",
            "Rate, volume, and pitch — Set the speech parameters for the recording."
        ));

        doc.Blocks.Add(SubheadingParagraph("Batch export"));
        doc.Blocks.Add(BodyParagraph("The Batch Audio dialog lets you export multiple documents as audio files at once. Select a folder of documents and ScanMaster will process them one by one, creating an audio file for each."));

        doc.Blocks.Add(SubheadingParagraph("ffmpeg requirement"));
        doc.Blocks.Add(BodyParagraph("MP3 export requires ffmpeg to be installed on your system. ScanMaster will prompt you to download ffmpeg if it is not found. WAV export works without any additional software."));
        return doc;
    }

    private FlowDocument Content_Tools()
    {
        var doc = NewDoc();
        doc.Blocks.Add(TitleParagraph("Tools"));
        doc.Blocks.Add(BodyParagraph("ScanMaster includes several tools to help you improve and manage your documents. These include spell check, grammar check, dictionary lookup, autocorrect, clips for reusable text, and word count. Expand the subtopics below for details on each tool."));
        return doc;
    }

    private FlowDocument Content_SpellCheck()
    {
        var doc = NewDoc();
        doc.Blocks.Add(TitleParagraph("Spell Check"));
        doc.Blocks.Add(BodyParagraph("ScanMaster includes a built-in spell checker powered by Hunspell. It works entirely offline and supports many languages."));

        doc.Blocks.Add(SubheadingParagraph("Running spell check"));
        doc.Blocks.Add(BodyParagraph("Open Spell Check from the Tools menu. The spell check dialog will find the next misspelled word and present it in context. The dialog announces the misspelled word, the sentence it appears in, and a list of suggestions."));

        doc.Blocks.Add(SubheadingParagraph("Spell check actions"));
        doc.Blocks.Add(MakeBulletList(
            "Change — Replace the misspelled word with the selected suggestion.",
            "Change All — Replace all occurrences of the misspelled word throughout the document.",
            "Ignore — Skip this occurrence and continue checking.",
            "Ignore All — Skip all occurrences of this word in the current session.",
            "Add to Dictionary — Add the word to your personal dictionary so it will not be flagged in the future."
        ));

        doc.Blocks.Add(SubheadingParagraph("Accessibility"));
        doc.Blocks.Add(BodyParagraph("The spell check dialog is fully accessible. The misspelled word, context, and suggestions are all announced by the screen reader. You can navigate the suggestion list with arrow keys and press Enter to accept a suggestion."));
        return doc;
    }

    private FlowDocument Content_GrammarCheck()
    {
        var doc = NewDoc();
        doc.Blocks.Add(TitleParagraph("Grammar Check"));
        doc.Blocks.Add(BodyParagraph("ScanMaster includes grammar checking powered by LanguageTool, which runs locally on your machine with a bundled Java runtime. No internet connection is required."));

        doc.Blocks.Add(SubheadingParagraph("Running grammar check"));
        doc.Blocks.Add(BodyParagraph("Open Grammar Check from the Tools menu. LanguageTool will analyse your document and present each issue one by one. For each issue, the dialog shows the problematic text, an explanation of the grammar rule, and suggested corrections."));

        doc.Blocks.Add(SubheadingParagraph("Grammar check actions"));
        doc.Blocks.Add(MakeBulletList(
            "Accept — Apply the suggested correction.",
            "Ignore — Skip this issue.",
            "Ignore Rule — Ignore all issues of this type for the current session."
        ));

        doc.Blocks.Add(SubheadingParagraph("First-time setup"));
        doc.Blocks.Add(BodyParagraph("When you run grammar check for the first time, ScanMaster may need to download the LanguageTool components and bundled Java runtime. This is a one-time download. After that, grammar checking works entirely offline."));
        return doc;
    }

    private FlowDocument Content_Dictionary()
    {
        var doc = NewDoc();
        doc.Blocks.Add(TitleParagraph("Dictionary Lookup"));
        doc.Blocks.Add(BodyParagraph("ScanMaster includes a built-in dictionary powered by WordNet. You can look up the definition, synonyms, and related words for any word in your document."));

        doc.Blocks.Add(SubheadingParagraph("Looking up a word"));
        doc.Blocks.Add(BodyParagraph("Select a word in your document or place your cursor on it, then open Dictionary from the Tools menu. The dictionary dialog will show the word's definitions organised by part of speech (noun, verb, adjective, etc.), along with synonyms and example sentences where available."));

        doc.Blocks.Add(SubheadingParagraph("Offline use"));
        doc.Blocks.Add(BodyParagraph("The dictionary works entirely offline using the bundled WordNet database. No internet connection is needed."));
        return doc;
    }

    private FlowDocument Content_Autocorrect()
    {
        var doc = NewDoc();
        doc.Blocks.Add(TitleParagraph("Autocorrect"));
        doc.Blocks.Add(BodyParagraph("Autocorrect automatically fixes common typing errors as you type. It can also expand abbreviations into full text."));

        doc.Blocks.Add(SubheadingParagraph("Managing autocorrect entries"));
        doc.Blocks.Add(BodyParagraph("Open the Autocorrect dialog from the Tools menu. Here you can:"));
        doc.Blocks.Add(MakeBulletList(
            "View the list of current autocorrect entries.",
            "Add new entries by typing the trigger text and the replacement text.",
            "Edit existing entries.",
            "Delete entries you no longer need."
        ));

        doc.Blocks.Add(SubheadingParagraph("How autocorrect works"));
        doc.Blocks.Add(BodyParagraph("When you type a word that matches an autocorrect trigger and press Space, Enter, or punctuation, ScanMaster automatically replaces it with the correction. For example, if you have an entry that replaces \"teh\" with \"the\", typing \"teh \" will instantly correct it."));
        return doc;
    }

    private FlowDocument Content_Clips()
    {
        var doc = NewDoc();
        doc.Blocks.Add(TitleParagraph("Clips"));
        doc.Blocks.Add(BodyParagraph("Clips are reusable text snippets that you can insert into your documents quickly. Use clips for frequently used phrases, addresses, signatures, boilerplate text, or any text you find yourself typing repeatedly."));

        doc.Blocks.Add(SubheadingParagraph("Managing clips"));
        doc.Blocks.Add(BodyParagraph("Open the Clips dialog from the Tools menu. Here you can:"));
        doc.Blocks.Add(MakeBulletList(
            "View all your saved clips.",
            "Create a new clip by giving it a name and entering the text content.",
            "Edit or delete existing clips.",
            "Insert a clip into the current document at the cursor position."
        ));

        doc.Blocks.Add(SubheadingParagraph("Using clips"));
        doc.Blocks.Add(BodyParagraph("To insert a clip, open the Clips dialog, select the clip you want, and press the Insert button. The clip text will be inserted at the current cursor position in your document."));
        return doc;
    }

    private FlowDocument Content_WordCount()
    {
        var doc = NewDoc();
        doc.Blocks.Add(TitleParagraph("Word Count"));
        doc.Blocks.Add(BodyParagraph("The Word Count dialog shows statistics about your document."));

        doc.Blocks.Add(SubheadingParagraph("Available statistics"));
        doc.Blocks.Add(MakeBulletList(
            "Word count — The total number of words in the document or selection.",
            "Character count — The total number of characters, with and without spaces.",
            "Line count — The number of lines of text.",
            "Paragraph count — The number of paragraphs.",
            "Page count — The number of pages in the document."
        ));

        doc.Blocks.Add(SubheadingParagraph("Opening word count"));
        doc.Blocks.Add(BodyParagraph("Open Word Count from the Tools menu. If you have text selected, the dialog shows statistics for the selection. Otherwise, it shows statistics for the entire document. The word count is also shown in the status bar at the bottom of the main window."));
        return doc;
    }

    private FlowDocument Content_SortLines()
    {
        var doc = NewDoc();
        doc.Blocks.Add(TitleParagraph("Sort Lines"));
        doc.Blocks.Add(BodyParagraph("Tools > Sort Lines reorders a selection of lines alphabetically."));

        doc.Blocks.Add(SubheadingParagraph("Using it"));
        doc.Blocks.Add(BodyParagraph("Select the lines you want to sort first — Sort Lines has nothing to do if nothing is selected. Then choose Tools > Sort Lines. In the dialog, choose ascending or descending order, and whether the sort should be case-sensitive."));
        return doc;
    }

    private FlowDocument Content_PluginManager()
    {
        var doc = NewDoc();
        doc.Blocks.Add(TitleParagraph("Plugin Manager"));
        doc.Blocks.Add(BodyParagraph("Tools > Plugin Manager is where you download optional add-ons that aren't part of the base install — most importantly, the on-device neural text-to-speech voices."));

        doc.Blocks.Add(SubheadingParagraph("Neural voices"));
        doc.Blocks.Add(BodyParagraph("Three neural speech engines are available as downloadable plugins: Supertonic, Kokoro, and Piper. Each produces more natural-sounding speech than the standard SAPI voices, runs entirely on your CPU with no internet connection needed once downloaded, and adds roughly 170–450 MB to your installation. See System Requirements for the disk-space and memory implications."));
        doc.Blocks.Add(BodyParagraph("After downloading a voice through the Plugin Manager, it becomes available alongside your other installed voices in Speech Settings."));

        doc.Blocks.Add(SubheadingParagraph("Managing plugins"));
        doc.Blocks.Add(BodyParagraph("The Plugin Manager list shows every available add-on, whether it is currently installed, and its approximate download size. Select a plugin and use the Install or Remove button to manage it."));
        return doc;
    }

    private FlowDocument Content_Accessibility()
    {
        var doc = NewDoc();
        doc.Blocks.Add(TitleParagraph("Accessibility"));
        doc.Blocks.Add(BodyParagraph("ScanMaster is designed from the ground up for accessibility. Every feature can be operated entirely from the keyboard, and all interface elements are properly labelled for screen readers. This section covers the accessibility features in detail."));
        doc.Blocks.Add(BodyParagraph("Expand the subtopics below for information about screen reader support, accessibility templates, and keyboard navigation."));
        return doc;
    }

    private FlowDocument Content_ScreenReader()
    {
        var doc = NewDoc();
        doc.Blocks.Add(TitleParagraph("Screen Reader Support"));
        doc.Blocks.Add(BodyParagraph("ScanMaster is optimised for use with NVDA and other screen readers that support UI Automation (UIA). All controls have proper automation names, roles, and states."));

        doc.Blocks.Add(SubheadingParagraph("What your screen reader will announce"));
        doc.Blocks.Add(MakeBulletList(
            "All buttons, menus, and controls are labelled with descriptive names.",
            "Dialog boxes announce their title and purpose when they open.",
            "Status changes (such as save confirmation, OCR progress, and spell check results) are announced via live regions.",
            "The status bar can be read with the screen reader's status bar command (NVDA+End in NVDA).",
            "Tables in the editor report row and column positions as you navigate.",
            "Style changes (such as applying Heading 1) are announced.",
            "Images announce their alt text description."
        ));

        doc.Blocks.Add(SubheadingParagraph("Tips for screen reader users"));
        doc.Blocks.Add(MakeBulletList(
            "Use F6 and Shift+F6 to move between panes rather than Tab, which moves within a pane.",
            "Use the navigation pane (cycle to it with F6) to jump between headings in the document.",
            "When scanning or importing, listen for the progress announcements to know when processing is complete.",
            "Use speech navigation shortcuts (Alt+arrows, Ctrl+Alt+arrows) for detailed text review alongside your screen reader."
        ));
        return doc;
    }

    private FlowDocument Content_Templates()
    {
        var doc = NewDoc();
        doc.Blocks.Add(TitleParagraph("Accessibility Templates"));
        doc.Blocks.Add(BodyParagraph("ScanMaster includes accessibility templates that adjust the display settings to suit different visual and reading needs. These templates change how the document is displayed on screen but do not alter the document content."));

        doc.Blocks.Add(SubheadingParagraph("Available templates"));
        doc.Blocks.Add(MakeBulletList(
            "Default — Standard display with default fonts and colours.",
            "Low Vision — Uses larger fonts and higher contrast for users with partial sight.",
            "Dyslexia — Uses a dyslexia-friendly font with increased spacing to improve readability.",
            "High Contrast — Uses maximum contrast colours (typically light text on a dark background) for users who need very high contrast.",
            "Screen Reader — Optimised for screen reader users, focusing on structure and accessibility over visual presentation."
        ));

        doc.Blocks.Add(SubheadingParagraph("Applying a template"));
        doc.Blocks.Add(BodyParagraph("Open the View menu and choose an accessibility template. The display will change immediately. You can switch between templates at any time without affecting the document content."));
        return doc;
    }

    private FlowDocument Content_KeyboardNavigation()
    {
        var doc = NewDoc();
        doc.Blocks.Add(TitleParagraph("Keyboard Navigation"));
        doc.Blocks.Add(BodyParagraph("ScanMaster is designed for complete keyboard control. You never need a mouse to access any feature."));

        doc.Blocks.Add(SubheadingParagraph("Navigating the main interface"));
        doc.Blocks.Add(MakeShortcutList(
            ("F6", "Move to the next pane (editor, page sidebar, styles pane, navigation pane)."),
            ("Shift+F6", "Move to the previous pane."),
            ("Ctrl+Tab", "Switch to the next document tab."),
            ("Ctrl+Shift+Tab", "Switch to the previous document tab."),
            ("Alt or F10", "Activate the menu bar. Use arrow keys to navigate menus."),
            ("Escape", "Close the current dialog or cancel the current operation.")
        ));

        doc.Blocks.Add(SubheadingParagraph("Within dialogs"));
        doc.Blocks.Add(BodyParagraph("Use Tab and Shift+Tab to move between controls within a dialog. Enter activates the default button, and Escape closes the dialog. All controls are labelled with access keys (indicated by underlined letters) that you can activate with Alt+letter."));

        doc.Blocks.Add(SubheadingParagraph("Custom keyboard shortcuts"));
        doc.Blocks.Add(BodyParagraph("You can customise keyboard shortcuts using the Keyboard Manager dialog, available from the Tools menu. This lets you reassign any command to a different key combination."));
        return doc;
    }

    private FlowDocument Content_BrowseMode()
    {
        var doc = NewDoc();
        doc.Blocks.Add(TitleParagraph("Browse Mode"));
        doc.Blocks.Add(BodyParagraph("Browse Mode is a read-focused navigation mode, similar to a screen reader's own browse mode in a web page, that lets you jump between structural elements of a document using single, unmodified letter keys — no menu required."));

        doc.Blocks.Add(SubheadingParagraph("Turning it on"));
        doc.Blocks.Add(BodyParagraph("Press Ctrl+Shift+` (the backtick/grave key), or check View > Browse Mode, to toggle Browse Mode on or off for the active document. While Browse Mode is on, the document editor becomes read-only and the letter keys below take over — normal typing shortcuts (Ctrl combinations) still work as usual."));

        doc.Blocks.Add(SubheadingParagraph("Quick navigation keys"));
        doc.Blocks.Add(BodyParagraph("Press a key to jump forward to the next matching element; hold Shift and press the same key to jump backward to the previous one."));
        doc.Blocks.Add(MakeShortcutList(
            ("H", "Next/previous heading, of any level."),
            ("1 through 6", "Next/previous heading at that specific level."),
            ("T", "Next/previous table."),
            ("L", "Next/previous list."),
            ("Q", "Next/previous block quote."),
            ("G", "Next/previous graphic (image).")
        ));
        return doc;
    }

    private FlowDocument Content_HeadingLint()
    {
        var doc = NewDoc();
        doc.Blocks.Add(TitleParagraph("Checking Heading Structure"));
        doc.Blocks.Add(BodyParagraph("Review > Check Heading Structure scans your document's headings for structural problems that make a document harder to navigate with a screen reader — for example, jumping from a Heading 1 straight to a Heading 3 with no Heading 2 in between, or a document with no headings at all."));

        doc.Blocks.Add(SubheadingParagraph("Using the checker"));
        doc.Blocks.Add(BodyParagraph("Open Review > Check Heading Structure with a document open. The dialog lists every issue it finds, with the page number and the heading text involved. Select an issue and use the Go To button to jump straight to it in the document."));
        return doc;
    }

    private FlowDocument Content_Preferences()
    {
        var doc = NewDoc();
        doc.Blocks.Add(TitleParagraph("Preferences"));
        doc.Blocks.Add(BodyParagraph("Open Preferences from the Edit menu to configure ScanMaster's behaviour. The Preferences dialog has several tabs covering different categories of settings. Expand the subtopics below for details on each category."));
        return doc;
    }

    private FlowDocument Content_GeneralPrefs()
    {
        var doc = NewDoc();
        doc.Blocks.Add(TitleParagraph("General Settings"));
        doc.Blocks.Add(BodyParagraph("The General tab in Preferences covers basic application behaviour."));

        doc.Blocks.Add(SubheadingParagraph("Available settings"));
        doc.Blocks.Add(MakeBulletList(
            "Startup behaviour — Choose whether to create a new blank document on startup, reopen the last document, or show the recent files list.",
            "Recent files — Set the maximum number of recent files shown in the File menu.",
            "Autosave — Enable automatic saving at a configurable interval to protect against data loss.",
            "Default file format — Choose the default format for saving new documents (SMF, DOCX, TXT, etc.).",
            "Accessibility template — Select the default display template to use when ScanMaster starts."
        ));
        return doc;
    }

    private FlowDocument Content_AiPrefs()
    {
        var doc = NewDoc();
        doc.Blocks.Add(TitleParagraph("AI Settings"));
        doc.Blocks.Add(BodyParagraph("The AI tab in Preferences lets you configure your AI provider for proofreading, layout detection, image descriptions, and the AI assistant."));

        doc.Blocks.Add(SubheadingParagraph("Configuring a provider"));
        doc.Blocks.Add(MakeBulletList(
            "Provider — Select from OpenAI, Anthropic, Gemini, Mistral, OpenRouter, or Ollama.",
            "API Key — Enter your API key for the selected cloud provider. Not needed for Ollama.",
            "Model — Choose which model to use. Different models have different capabilities, speed, and cost.",
            "Base URL — For custom API endpoints or self-hosted instances.",
            "Test — Press the Test button to verify that your configuration works."
        ));

        doc.Blocks.Add(SubheadingParagraph("Default AI options"));
        doc.Blocks.Add(BodyParagraph("You can set the default state of AI checkboxes (Proofread, Layout, Describe Images) that appear in the Scan, Camera Capture, and PDF Import dialogs. This saves you from having to enable them manually each time."));
        return doc;
    }

    private FlowDocument Content_OcrPrefs()
    {
        var doc = NewDoc();
        doc.Blocks.Add(TitleParagraph("OCR Settings"));
        doc.Blocks.Add(BodyParagraph("The OCR tab in Preferences lets you configure the default OCR engine and language."));

        doc.Blocks.Add(SubheadingParagraph("Available settings"));
        doc.Blocks.Add(MakeBulletList(
            "Default OCR engine — Choose which OCR engine to use by default (Windows OCR, Tesseract, or PaddleOCR).",
            "Default language — Select the default language for OCR recognition.",
            "Cloud OCR — Configure API keys for cloud OCR services (Mistral OCR, Mathpix, Datalab, Doctly, Tensorlake).",
            "Post-processing — Configure options for text cleaning after OCR, such as removing line breaks within paragraphs."
        ));
        return doc;
    }

    private FlowDocument Content_SpeechPrefs()
    {
        var doc = NewDoc();
        doc.Blocks.Add(TitleParagraph("Speech Settings"));
        doc.Blocks.Add(BodyParagraph("The Speech tab in Preferences lets you configure the default voice and speech parameters."));

        doc.Blocks.Add(SubheadingParagraph("Available settings"));
        doc.Blocks.Add(MakeBulletList(
            "Default voice — Select a SAPI 5 voice from those installed on your system.",
            "Rate — Set the default speech rate.",
            "Volume — Set the default speech volume.",
            "Pitch — Set the default speech pitch.",
            "Per-style profiles — Configure different voice settings for different paragraph styles (such as reading headings at a different rate).",
            "Auto-read on page change — Enable automatic reading when you navigate to a new page."
        ));
        return doc;
    }

    // Set by MainWindow at startup so help shortcuts can be rendered from
    // the user's actual KeyboardManager bindings (not stale defaults).
    public static ScanMaster.App.Input.KeyboardManager? KeyboardManager { get; set; }

    private static string LookupChord(string featureName)
    {
        if (KeyboardManager is not null)
        {
            var c = KeyboardManager.GetChord(featureName);
            if (!string.IsNullOrEmpty(c)) return FormatChord(c);
        }
        var def = ScanMaster.App.Input.FeatureRegistry.Find(featureName);
        return string.IsNullOrEmpty(def?.DefaultChord) ? "(unassigned)" : FormatChord(def!.DefaultChord);
    }

    private static string FormatChord(string chord)
    {
        return chord
            .Replace("OemPlus",  "=").Replace("OemMinus", "-")
            .Replace("OemComma", ",").Replace("OemPeriod", ".")
            .Replace("OemSlash", "/").Replace("OemSemicolon", ";")
            .Replace("OemOpenBrackets", "[").Replace("OemCloseBrackets", "]")
            .Replace("PageUp", "PgUp").Replace("PageDown", "PgDn")
            .Replace("D0","0").Replace("D1","1").Replace("D2","2").Replace("D3","3")
            .Replace("D4","4").Replace("D5","5").Replace("D6","6").Replace("D7","7")
            .Replace("D8","8").Replace("D9","9");
    }

    // Render every feature in a category as a shortcut list using current bindings.
    private FlowDocument BuildShortcutDoc(string title, string category)
    {
        var doc = NewDoc();
        doc.Blocks.Add(TitleParagraph(title));
        if (KeyboardManager is null)
            doc.Blocks.Add(BodyParagraph("Showing default shortcuts. Open Tools ▸ Keyboard Manager to customise."));
        else
            doc.Blocks.Add(BodyParagraph("Shortcuts reflect your current Keyboard Manager bindings."));
        var entries = ScanMaster.App.Input.FeatureRegistry.All
            .Where(f => string.Equals(f.Category, category, System.StringComparison.OrdinalIgnoreCase))
            .OrderBy(f => f.Description, System.StringComparer.OrdinalIgnoreCase)
            .Select(f => (LookupChord(f.Name), f.Description + "."))
            .ToArray();
        if (entries.Length == 0)
        {
            doc.Blocks.Add(BodyParagraph("No shortcuts in this category."));
            return doc;
        }
        doc.Blocks.Add(MakeShortcutList(entries));
        return doc;
    }

    private FlowDocument Content_KeyboardShortcuts()
    {
        var doc = NewDoc();
        doc.Blocks.Add(TitleParagraph("Keyboard Shortcuts"));
        doc.Blocks.Add(BodyParagraph("ScanMaster provides extensive keyboard shortcuts for all features. Below is an overview. Expand the subtopics for shortcuts organised by category."));
        doc.Blocks.Add(BodyParagraph("You can customise any keyboard shortcut using the Keyboard Manager, available from the Tools menu."));
        return doc;
    }

    private FlowDocument Content_FileShortcuts()
        => BuildShortcutDoc("File Shortcuts", "File");

    private FlowDocument Content_EditShortcuts()
        => BuildShortcutDoc("Edit Shortcuts", "Edit");

    private FlowDocument Content_FormatShortcuts()
        => BuildShortcutDoc("Format Shortcuts", "Format");

    private FlowDocument Content_NavigationShortcuts()
        => BuildShortcutDoc("Navigation Shortcuts", "Pages");

    private FlowDocument Content_SpeechShortcuts()
        => BuildShortcutDoc("Speech Shortcuts", "Speech");

    private FlowDocument Content_ScanShortcuts()
        => BuildShortcutDoc("Scan Shortcuts", "Scan");

    private FlowDocument Content_Troubleshooting()
    {
        var doc = NewDoc();
        doc.Blocks.Add(TitleParagraph("Troubleshooting"));
        doc.Blocks.Add(BodyParagraph("This section covers common problems and their solutions. If you are experiencing an issue with ScanMaster, check the subtopics below for guidance."));
        doc.Blocks.Add(BodyParagraph("Expand the subtopics to find solutions for common issues, OCR problems, and AI connection issues."));
        return doc;
    }

    private FlowDocument Content_CommonIssues()
    {
        var doc = NewDoc();
        doc.Blocks.Add(TitleParagraph("Common Issues"));

        doc.Blocks.Add(SubheadingParagraph("ScanMaster is slow or unresponsive"));
        doc.Blocks.Add(MakeBulletList(
            "If working with a large document (many pages or large images), give ScanMaster time to process. Large documents require more memory.",
            "Documents with more than 200 pages or 5,000 blocks (typical for dictionaries and large EPUBs) open in single-page mode automatically — continuous mode would stall WPF's text layout. Use View ▸ Continuous to override per document.",
            "Close other applications to free up system resources.",
            "If the application becomes unresponsive during OCR or AI processing, wait for the operation to complete. Progress is shown in the progress dialog.",
            "Try saving your document, closing it, and reopening it."
        ));

        doc.Blocks.Add(SubheadingParagraph("Document does not save correctly"));
        doc.Blocks.Add(MakeBulletList(
            "Ensure you have write permission to the folder where you are saving.",
            "If saving to a network drive, check your network connection.",
            "Try saving to a different location, such as your Documents folder.",
            "Use Save As (Ctrl+Shift+S) to save with a new file name."
        ));

        doc.Blocks.Add(SubheadingParagraph("Speech does not work"));
        doc.Blocks.Add(MakeBulletList(
            "Ensure you have at least one SAPI 5 voice installed on your system. Windows includes several voices by default.",
            "Check the Speech Settings to make sure a voice is selected.",
            "Try increasing the volume in Speech Settings.",
            "Check that your system audio is working and the volume is not muted."
        ));

        doc.Blocks.Add(SubheadingParagraph("Screen reader does not announce some elements"));
        doc.Blocks.Add(MakeBulletList(
            "Ensure you are using NVDA or another screen reader that supports UI Automation.",
            "Try pressing F6 to move to a different pane and then back.",
            "Restart your screen reader if it seems out of sync with the application."
        ));
        return doc;
    }

    private FlowDocument Content_OcrIssues()
    {
        var doc = NewDoc();
        doc.Blocks.Add(TitleParagraph("OCR Problems"));

        doc.Blocks.Add(SubheadingParagraph("OCR produces garbled or incorrect text"));
        doc.Blocks.Add(MakeBulletList(
            "Check that the correct language is selected for OCR. If the document is in French but the OCR language is set to English, results will be poor.",
            "Try a different OCR engine. Tesseract, PaddleOCR, and Windows OCR may produce different results on the same document.",
            "For scanned documents, higher scan resolution (300 DPI or above) generally produces better OCR results.",
            "Enable AI Proofreading to automatically fix OCR errors.",
            "Try a cloud OCR engine (such as Mistral OCR or Mathpix) for difficult documents."
        ));

        doc.Blocks.Add(SubheadingParagraph("OCR does not recognise the language"));
        doc.Blocks.Add(MakeBulletList(
            "Open the OCR Language Manager and download the language pack for Tesseract.",
            "For Windows OCR, install the language through Windows Settings under Time and Language.",
            "PaddleOCR supports many languages but may need specific model files."
        ));

        doc.Blocks.Add(SubheadingParagraph("OCR is very slow"));
        doc.Blocks.Add(MakeBulletList(
            "Cloud OCR engines require a network connection and may be slow on poor connections.",
            "Large pages with high resolution take longer to process.",
            "PaddleOCR may be slower than Windows OCR on some systems. Try switching engines.",
            "For multi-page documents, OCR runs on each page sequentially. Be patient with large documents."
        ));

        doc.Blocks.Add(SubheadingParagraph("Scanner is not detected"));
        doc.Blocks.Add(MakeBulletList(
            "Ensure your scanner is connected and powered on.",
            "Check that TWAIN drivers are installed for your scanner. Visit the manufacturer's website for the latest drivers.",
            "Try disconnecting and reconnecting the scanner.",
            "Restart ScanMaster after connecting the scanner."
        ));
        return doc;
    }

    private FlowDocument Content_AiIssues()
    {
        var doc = NewDoc();
        doc.Blocks.Add(TitleParagraph("AI Connection Issues"));

        doc.Blocks.Add(SubheadingParagraph("AI features return an error"));
        doc.Blocks.Add(MakeBulletList(
            "Check that your API key is entered correctly in Preferences under the AI tab.",
            "Use the Test button in Preferences to verify the connection works.",
            "Make sure you have an internet connection (not needed for Ollama).",
            "Check that your API key has not expired or exceeded its usage quota.",
            "If using OpenRouter, ensure your account has credits remaining."
        ));

        doc.Blocks.Add(SubheadingParagraph("AI responses are slow"));
        doc.Blocks.Add(MakeBulletList(
            "AI processing time depends on the length of the text being processed and the model you are using.",
            "Larger models (such as GPT-4 or Claude Opus) are slower but more accurate. Smaller models (GPT-4o-mini, Claude Haiku) are faster.",
            "Check your internet connection speed.",
            "If using Ollama locally, ensure your computer has sufficient RAM and a capable GPU for the model you are running."
        ));

        doc.Blocks.Add(SubheadingParagraph("AI proofreading changes the meaning of text"));
        doc.Blocks.Add(MakeBulletList(
            "AI proofreading is designed to fix OCR errors, not to rewrite content. However, it may occasionally misinterpret unusual text.",
            "Review the proofread text carefully. You can undo AI changes with Ctrl+Z.",
            "Try a different AI model if one model consistently produces poor results.",
            "For specialised or technical text, consider using a larger, more capable model."
        ));

        doc.Blocks.Add(SubheadingParagraph("Ollama connection refused"));
        doc.Blocks.Add(MakeBulletList(
            "Ensure Ollama is running. Start it by launching the Ollama application or running 'ollama serve' in a command prompt.",
            "Check that Ollama is listening on the default port (11434). The base URL in Preferences should be http://localhost:11434.",
            "Ensure you have downloaded at least one model (for example, run 'ollama pull llama3' in a command prompt)."
        ));
        return doc;
    }
    private FlowDocument Content_ScannerDiagnostics()
    {
        var doc = NewDoc();
        doc.Blocks.Add(TitleParagraph("Scanner Diagnostics"));
        doc.Blocks.Add(BodyParagraph("Open from Tools > Scanner Diagnostics. This dialog probes every scanner backend on your machine and the local network, reports their capabilities, and saves any discovered network scanner so the regular Scan dialog can use it later."));

        doc.Blocks.Add(SubheadingParagraph("Why this exists"));
        doc.Blocks.Add(BodyParagraph("The standard Scan dialog only finds scanners Windows has already paired (WIA + eSCL PnP) and any TWAIN driver you have installed. A brand-new AirPrint or Mopria scanner sitting on the same Wi-Fi will be invisible until you pair it through Windows Settings. Scanner Diagnostics talks to the network directly so it works regardless."));

        doc.Blocks.Add(SubheadingParagraph("Discovery buttons"));
        doc.Blocks.Add(MakeBulletList(
            "Scan local: enumerates WIA, TWAIN, and any eSCL device already paired via Windows PnP.",
            "Browse network (mDNS): sends multicast queries for _uscan._tcp, _uscans._tcp, _ipp._tcp, _privet._tcp on the LAN. This is how AirPrint and Mopria scanners advertise themselves. If Windows firewall blocks UDP 5353 the dialog reports it.",
            "Subnet sweep: brute-force probe of every IPv4 host on each active /24 interface, hitting /eSCL/ScannerCapabilities on ports 80, 443, 8080, 8443. Slower but works when mDNS is blocked.",
            "Probe cameras: enumerates WinRT video-capture devices (webcams, document cameras) and reports their supported resolutions and frame rates.",
            "Cancel: stops the running probe."
        ));

        doc.Blocks.Add(SubheadingParagraph("Acting on a discovered scanner"));
        doc.Blocks.Add(MakeBulletList(
            "Double-click a row to test the connection and query the supported DPIs.",
            "Right-click for Save / Remove / Copy endpoint URL / Test connection.",
            "Saved eSCL scanners appear in the regular Scan dialog dropdown next time you open it."
        ));

        doc.Blocks.Add(SubheadingParagraph("Log pane"));
        doc.Blocks.Add(BodyParagraph("Every probe step is logged with a timestamp. Use Copy to put the log on the clipboard, or Save to file for support. The same lines are also written to scanmaster.log under the application data folder."));
        return doc;
    }

}

public class HelpTopic
{
    public string Id { get; init; } = "";
    public string Title { get; init; } = "";
    public string[] SearchTerms { get; init; } = Array.Empty<string>();
    public List<HelpTopic> Children { get; init; } = new();
    public Func<FlowDocument>? Content { get; init; }

}