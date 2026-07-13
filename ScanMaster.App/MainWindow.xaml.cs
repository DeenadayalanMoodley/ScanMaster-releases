using System;
using System.Collections.Generic;
using System.Collections.ObjectModel;
using System.ComponentModel;
using System.IO;
using System.Linq;
using System.Threading;
using System.Threading.Tasks;
using System.Windows;
using System.Windows.Automation;
using System.Windows.Automation.Peers;
using System.Windows.Controls;
using System.Windows.Documents;
using System.Windows.Input;
using Microsoft.Win32;
using ScanMaster.App.Controls;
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
using ScanMaster.Core.Logging;
using ScanMaster.Core.Clips;
using ScanMaster.App.Speech;

// Alias DOM types that clash with WPF types
using DomBlock = ScanMaster.Core.Dom.Block;
using DomPage  = ScanMaster.Core.Dom.Page;
using DomRun   = ScanMaster.Core.Dom.Run;
using DomNote  = ScanMaster.Core.Dom.Note;

namespace ScanMaster.App;

public partial class MainWindow : Window
{
    // -----------------------------------------------------------------
    // State
    // -----------------------------------------------------------------

    private readonly List<string>        _recentFiles  = new();
    private bool _suppressStyleComboEvent;
    private bool _suppressZoomComboEvent;
    private readonly SpeechManager      _speech       = new();
    private readonly PreferencesDb      _prefs        = new();
    public PreferencesDb PreferencesDb => _prefs;
    private SpellChecker                _spellChecker = null!; // built from prefs in ctor
    private readonly ScanMaster.Core.Spelling.DefinitionService _definitions = new();
    // Full WordNet entry lookup (definitions + synonyms + antonyms + related).
    // Used by the editor context menu's Synonyms/Antonyms submenus and by the
    // Thesaurus shortcut. Shared instance so the lemma index loads only once.
    private readonly ScanMaster.Core.Spelling.WordNetLookup _wordNet = new();
    // Phase 6: session-scoped "ignore" list for the native editor's own
    // spelling-suggestion submenu. Unlike the old WPF editor's Ignore-All
    // (EditingCommands.IgnoreSpellingError, backed by RichTextBox's own
    // internal per-instance ignore state), RichEdit exposes no API to
    // suppress its native red-squiggle rendering per word (Phase 2's own
    // documented limitation) -- this only suppresses OUR suggestion submenu
    // from reoffering the word, the underlying squiggle stays drawn.
    private readonly HashSet<string> _nativeSpellIgnoreWords = new(StringComparer.OrdinalIgnoreCase);
    private readonly ScanMaster.Core.Grammar.LanguageToolServer  _ltServer    = new();
    private readonly AutocorrectManager _autocorrect  = new();
    private readonly CommentStore       _commentStore = new();
    private ClipStore?                  _clipStore;
    private KeyboardManager?            _keyboard;
    private CancellationTokenSource?    _speechCts;
    // Tracks the most recent RobustSpeechStopper.StopAsync. Any new Speak
    // entry-point awaits this (with a 500 ms ceiling) before building a fresh
    // SAPI/WinRT/Supertonic pipeline, so the previous synth's stage-3 Reset()
    // cannot dispose the engine out from under the new pipeline.
    private Task?                       _stopTask;
    private FindReplaceDialog?          _findDlg;
    private string _navigationTarget = "Page";
    // SAPI scale: −10..+10, 0 = normal. Persisted as prefs.speech_rate.
    private int _speechRate   = 0;
    private int _speechVolume = 100;
    private int _speechPitch  = 0;
    private string _activeTemplate = "default";
    private (int PageIndex, int CharPos)? _pageMarker;

    // Browse mode (Phase 5 — single-letter element navigation à la Quill /
    // NVDA browse mode). When ON, the active editor is read-only and bare
    // letter keys (H/T/L/Q/G plus digits 1-6) drive heading/table/list/quote/
    // image navigation. Toggled with Ctrl+Shift+` (OemTilde) or the View
    // menu's "Browse Mode" item.
    private bool _browseMode;

    // Page sidebar: native Win32 ListView hosted via WindowsFormsHost so screen
    // readers get a proper list role and per-row page-number accessible names.
    // Backed by an ObservableCollection mirrored into the native control by
    // the NativeListView<T> helper. See Phase 1 of plan-v2.15.24.
    private readonly ObservableCollection<PageSidebarItem> _pageSidebarItems = new();
    private NativeListView<PageSidebarItem>? _pageSidebar;

    // -----------------------------------------------------------------
    // Commands — File
    // -----------------------------------------------------------------
    public ICommand NewDocumentCommand      { get; }
    public ICommand OpenCommand             { get; }
    public ICommand SaveCommand             { get; }
    public ICommand SaveAsCommand           { get; }
    public ICommand ExportAsCommand         { get; }
    public ICommand BatchDocumentConvertCommand { get; }
    public ICommand SplitAndConvertCommand  { get; }
    public ICommand CloseTabCommand         { get; }
    public ICommand PageSetupCommand        { get; }
    public ICommand PrintPreviewCommand     { get; }
    public ICommand PrintCommand            { get; }
    public ICommand ExitCommand             { get; }
    // Edit — clipboard / undo (explicit routing so they work even when menu has focus)
    public ICommand UndoCommand             { get; }
    public ICommand RedoCommand             { get; }
    public ICommand CutCommand              { get; }
    public ICommand CopyCommand             { get; }
    public ICommand PasteCommand            { get; }
    public ICommand SelectAllCommand        { get; }
    // Edit — find/replace
    public ICommand FindCommand             { get; }
    public ICommand ReplaceCommand          { get; }
    public ICommand PastePlainCommand       { get; }
    public ICommand PasteSpecialCommand     { get; }
    public ICommand GoToPageCommand         { get; }
    public ICommand GoToLineCommand         { get; }
    public ICommand WordCountCommand        { get; }
    public ICommand SelectCurrentPageCommand{ get; }
    public ICommand SelectPrevPageCommand   { get; }
    public ICommand SelectNextPageCommand   { get; }
    public ICommand SelectPageRangeCommand  { get; }
    public ICommand SelectAllPagesCommand   { get; }
    public ICommand SelectMarkedCommand     { get; }
    // View
    public ICommand ZoomInCommand           { get; }
    public ICommand ZoomOutCommand          { get; }
    public ICommand ZoomResetCommand        { get; }
    public ICommand NextDocumentCommand     { get; }
    public ICommand PrevDocumentCommand     { get; }
    // Pane navigation (F6 / Shift+F6)
    public ICommand NextPaneCommand         { get; }
    public ICommand PrevPaneCommand         { get; }
    // Insert
    public ICommand InsertPageBreakCommand  { get; }
    public ICommand InsertImageCommand      { get; }
    public ICommand InsertTableCommand      { get; }
    public ICommand InsertDateTimeCommand   { get; }
    public ICommand InsertSymbolCommand     { get; }
    public ICommand InsertSpecialCharCommand{ get; }
    public ICommand InsertHyperlinkCommand  { get; }
    public ICommand InsertEquationCommand   { get; }
    public ICommand InsertObjectCommand     { get; }
    public ICommand InsertFootnoteCommand   { get; }
    public ICommand InsertEndnoteCommand    { get; }
    public ICommand InsertHeaderFooterCommand { get; }
    public ICommand InsertTocCommand        { get; }
    public ICommand InsertBookmarkCommand   { get; }
    public ICommand NextBookmarkCommand     { get; }
    public ICommand PrevBookmarkCommand     { get; }
    public ICommand ManageBookmarksCommand  { get; }
    // Format
    public ICommand ParagraphStyleCommand   { get; }
    public ICommand StylesDialogCommand     { get; }
    public ICommand ApplyStyleFocusCommand  { get; }
    public ICommand StylesPaneToggleCommand { get; }
    public ICommand ReadStatusBarCommand    { get; }
    public ICommand FontDialogCommand       { get; }
    public ICommand ParagraphDialogCommand  { get; }
    public ICommand StrikethroughCommand    { get; }
    public ICommand SuperscriptCommand      { get; }
    public ICommand SubscriptCommand        { get; }
    public ICommand TextColorCommand        { get; }
    public ICommand HighlightCommand        { get; }
    public ICommand BulletsNumberingCommand { get; }
    public ICommand BordersShadingCommand   { get; }
    public ICommand TabsDialogCommand       { get; }
    public ICommand LanguageCommand         { get; }
    public ICommand ApplyHeadingCommand     { get; }
    // Pages
    public ICommand InsertPageAfterCommand  { get; }
    public ICommand InsertPageBeforeCommand { get; }
    public ICommand CopyPageCommand         { get; }
    public ICommand DeletePageCommand       { get; }
    public ICommand MovePageUpCommand       { get; }
    public ICommand MovePageDownCommand     { get; }
    public ICommand ReorderPagesCommand     { get; }
    public ICommand FirstPageCommand        { get; }
    public ICommand PrevPageCommand         { get; }
    public ICommand NextPageCommand         { get; }
    public ICommand GoToNextTargetCommand   { get; }
    public ICommand GoToPrevTargetCommand   { get; }
    public ICommand LastPageCommand         { get; }
    public ICommand SetPageMarkerCommand    { get; }
    // Speech
    public ICommand SpeakAllCommand         { get; }
    public ICommand SpeakSelectionCommand   { get; }
    public ICommand SpeakStopCommand        { get; }
    public ICommand SpeechPauseCommand      { get; }
    public ICommand SpeakCharCommand        { get; }
    public ICommand SpeakWordCommand        { get; }
    public ICommand SpeakLineCommand        { get; }
    public ICommand SpeakSentenceCommand    { get; }
    public ICommand SpeakParagraphCommand   { get; }
    public ICommand SpeakPageCommand        { get; }
    public ICommand SpeechPrevCharCommand   { get; }
    public ICommand SpeechNextCharCommand   { get; }
    public ICommand SpeechPrevWordCommand   { get; }
    public ICommand SpeechNextWordCommand   { get; }
    public ICommand SpeechPrevLineCommand   { get; }
    public ICommand SpeechNextLineCommand   { get; }
    public ICommand SpeechPrevSentenceCommand { get; }
    public ICommand SpeechNextSentenceCommand { get; }
    public ICommand SpeechPrevParaCommand   { get; }
    public ICommand SpeechNextParaCommand   { get; }
    public ICommand SpeechPrevPageCommand   { get; }
    public ICommand SpeechNextPageCommand   { get; }
    public ICommand SpeechRateUpCommand     { get; }
    public ICommand SpeechRateDownCommand   { get; }
    public ICommand SpeechRateResetCommand  { get; }
    public ICommand SpeechRateSetCommand    { get; }
    public ICommand SpeechVolumeUpCommand   { get; }
    public ICommand SpeechVolumeDownCommand { get; }
    public ICommand SpeechVolumeResetCommand{ get; }
    public ICommand SpeechVolumeSetCommand  { get; }
    public ICommand SpeechPitchUpCommand    { get; }
    public ICommand SpeechPitchDownCommand  { get; }
    public ICommand SpeechPitchResetCommand { get; }
    public ICommand SpeechPitchSetCommand   { get; }
    public ICommand SpeechSettingsCommand   { get; }
    public ICommand SaveAsAudioCommand      { get; }
    public ICommand BatchAudioCommand       { get; }
    // Scan
    public ICommand ScanCommand             { get; }
    public ICommand ScanOnlyCommand         { get; }
    public ICommand ScanAndRecognizeCommand { get; }
    public ICommand RecognizeOnlyCommand    { get; }
    public ICommand ScanBeforeCommand       { get; }
    public ICommand ScanAfterCommand        { get; }
    public ICommand ScanAtBeginCommand      { get; }
    public ICommand ScanAtEndCommand        { get; }
    public ICommand CameraCommand           { get; }
    public ICommand OcrPageCommand          { get; }
    public ICommand OcrAllCommand           { get; }
    public ICommand OcrLanguageManagerCommand { get; }
    public ICommand PluginManagerCommand    { get; }
    // Tools
    public ICommand SpellCheckCommand       { get; }
    public ICommand GrammarCommand          { get; }
    public ICommand DictionaryLookupCommand { get; }
    public ICommand AutocorrectCommand      { get; }
    // Ctrl+Space in the editor: adds an autocorrect entry pre-populated with
    // the word at the caret. Replaces the previous Ctrl+Space (pause speech)
    // binding — F3 still pauses.
    public ICommand AddAutocorrectEntryCommand { get; }
    public ICommand AiAssistantCommand      { get; }
    public ICommand DescribeImageCommand    { get; }
    public ICommand SortLinesCommand        { get; }
    public ICommand ClipsInsertCommand      { get; }
    public ICommand ClipsManageCommand      { get; }
    public ICommand KeyboardManagerCommand  { get; }
    public ICommand ScannerDiagnosticsCommand { get; }
    public ICommand OcrSettingsCommand      { get; }
    public ICommand PreferencesCommand      { get; }
    // Review
    public ICommand CommentInsertCommand    { get; }
    public ICommand CommentNextCommand      { get; }
    public ICommand CommentPrevCommand      { get; }
    public ICommand CommentListCommand      { get; }
    public ICommand HeadingLintCommand      { get; }
    // Heading-level navigation (Phase 4 — Alt+1..6 / Alt+Shift+1..6).
    // Twelve commands rather than one parameterised command because the WPF
    // KeyBinding declarations and the Keyboard Manager profile map cleanly
    // 1-to-1 to ICommand instances; a parameterised command would need
    // CommandParameter wiring in every KeyBinding which is fiddlier and
    // doesn't survive a profile export/import round-trip as cleanly.
    public ICommand Heading1NextCommand     { get; }
    public ICommand Heading2NextCommand     { get; }
    public ICommand Heading3NextCommand     { get; }
    public ICommand Heading4NextCommand     { get; }
    public ICommand Heading5NextCommand     { get; }
    public ICommand Heading6NextCommand     { get; }
    public ICommand Heading1PrevCommand     { get; }
    public ICommand Heading2PrevCommand     { get; }
    public ICommand Heading3PrevCommand     { get; }
    public ICommand Heading4PrevCommand     { get; }
    public ICommand Heading5PrevCommand     { get; }
    public ICommand Heading6PrevCommand     { get; }
    public ICommand ToggleBrowseModeCommand { get; }
    // Help
    public ICommand HelpCommand             { get; }
    public ICommand QuickStartCommand       { get; }
    public ICommand KeyboardHelpCommand     { get; }
    public ICommand ReleaseNotesCommand     { get; }
    public ICommand CheckForUpdatesCommand  { get; }
    public ICommand AboutCommand            { get; }

    // -----------------------------------------------------------------
    // Construction
    // -----------------------------------------------------------------

    public MainWindow()
    {
        // Apply the user's saved log level as early as possible — previously
        // this only happened after the user opened and closed Preferences
        // once in the session (App.xaml.cs's OnStartup hardcodes a verbose
        // bootstrap default before _prefs even exists), so a saved
        // non-default level was silently ignored for the rest of a session
        // that never opened Preferences.
        ApplyLogLevelFromPrefs();

        // Wire commands before InitializeComponent so XAML bindings resolve
        // File
        NewDocumentCommand      = Cmd(_ => NewDocument());
        OpenCommand             = Cmd(_ => OpenDocument());
        SaveCommand             = Cmd(_ => SaveActiveDocument());
        SaveAsCommand           = Cmd(_ => SaveActiveDocumentAs());
        ExportAsCommand         = Cmd(_ => ExportAs());
        BatchDocumentConvertCommand = Cmd(_ => ShowBatchDocumentConvert());
        SplitAndConvertCommand  = Cmd(_ => ShowSplitAndConvert());
        CloseTabCommand         = Cmd(_ => CloseActiveTab());
        PageSetupCommand        = Cmd(_ => ShowPageSetup());
        PrintPreviewCommand     = Cmd(_ => ShowPrintPreview());
        PrintCommand            = Cmd(_ => PrintDocument());
        ExitCommand             = Cmd(_ => Close());
        // Edit — clipboard / undo, routed to the native editor's own thin
        // Win32-message wrappers. Dead-code cleanup: the old "fall back to
        // ActiveEditor (the WPF editor) if RouteEditCommandToNativeEditor
        // returns false" branch was removed -- that method only ever
        // returns false when ActiveView itself is null, in which case
        // ActiveEditor is null too, so the fallback could never actually
        // execute anything.
        UndoCommand      = Cmd(_ => RouteEditCommandToNativeEditor(e => e.Undo()));
        RedoCommand      = Cmd(_ => RouteEditCommandToNativeEditor(e => e.Redo()));
        CutCommand       = Cmd(_ => RouteEditCommandToNativeEditor(e => e.Cut()));
        CopyCommand      = Cmd(_ => RouteEditCommandToNativeEditor(e => e.Copy()));
        PasteCommand     = Cmd(_ => RouteEditCommandToNativeEditor(e => e.Paste()));
        SelectAllCommand = Cmd(_ => RouteEditCommandToNativeEditor(e => e.SelectAll()));
        // Edit — find/replace
        FindCommand             = Cmd(_ => ShowFindReplace(replaceMode: false));
        ReplaceCommand          = Cmd(_ => ShowFindReplace(replaceMode: true));
        PastePlainCommand       = Cmd(_ => PastePlainText());
        PasteSpecialCommand     = Cmd(_ => ShowPasteSpecial());
        GoToPageCommand         = Cmd(_ => ShowGoToPage());
        GoToLineCommand         = Cmd(_ => ShowGoToLine());
        WordCountCommand        = Cmd(_ => ShowWordCount());
        SelectCurrentPageCommand= Cmd(_ => SelectPage(SelectPageMode.Current));
        SelectPrevPageCommand   = Cmd(_ => SelectPage(SelectPageMode.Previous));
        SelectNextPageCommand   = Cmd(_ => SelectPage(SelectPageMode.Next));
        SelectPageRangeCommand  = Cmd(_ => SelectPage(SelectPageMode.Range));
        SelectAllPagesCommand   = Cmd(_ => SelectPage(SelectPageMode.All));
        SelectMarkedCommand     = Cmd(_ => SelectPage(SelectPageMode.Marked));
        // View
        ZoomInCommand           = Cmd(_ => AdjustZoom(+25));
        ZoomOutCommand          = Cmd(_ => AdjustZoom(-25));
        ZoomResetCommand        = Cmd(_ => SetZoom(100));
        NextDocumentCommand     = Cmd(_ => CycleTab(+1));
        PrevDocumentCommand     = Cmd(_ => CycleTab(-1));
        NextPaneCommand         = Cmd(_ => CyclePane(+1));
        PrevPaneCommand         = Cmd(_ => CyclePane(-1));
        // Insert
        InsertPageBreakCommand  = Cmd(_ => InsertPageBreak());
        InsertImageCommand      = Cmd(_ => InsertImage());
        InsertTableCommand      = Cmd(_ => InsertTable());
        InsertDateTimeCommand   = Cmd(_ => InsertDateTime());
        InsertSymbolCommand     = Cmd(_ => ShowSymbolDialog());
        InsertSpecialCharCommand= Cmd(_ => ShowSymbolDialog());
        InsertHyperlinkCommand  = Cmd(_ => InsertHyperlink());
        InsertEquationCommand   = Cmd(_ => InsertEquation());
        InsertObjectCommand     = Cmd(_ => ShowInsertObject());
        InsertFootnoteCommand   = Cmd(_ => InsertNote("Footnote"));
        InsertEndnoteCommand    = Cmd(_ => InsertNote("Endnote"));
        InsertHeaderFooterCommand= Cmd(_ => ShowHeaderFooter());
        InsertTocCommand        = Cmd(_ => InsertTableOfContents());
        InsertBookmarkCommand   = Cmd(_ => BookmarkInsert());
        NextBookmarkCommand     = Cmd(_ => BookmarkNavigate(+1));
        PrevBookmarkCommand     = Cmd(_ => BookmarkNavigate(-1));
        ManageBookmarksCommand  = Cmd(_ => BookmarkManage());
        // Format
        ParagraphStyleCommand   = Cmd(_ => ApplyStyleFromCombo());
        StylesDialogCommand     = Cmd(_ => ShowStylesManager());
        ApplyStyleFocusCommand  = Cmd(_ => FocusStyleCombo());
        StylesPaneToggleCommand = Cmd(_ => { MenuStylesPane.IsChecked = !MenuStylesPane.IsChecked; ToggleStylesPane(); });
        ReadStatusBarCommand    = Cmd(_ => ReadStatusBar());
        FontDialogCommand       = Cmd(_ => ShowFontDialog());
        ParagraphDialogCommand  = Cmd(_ => ShowParagraphDialog());
        StrikethroughCommand    = Cmd(_ => ToggleStrikethrough());
        SuperscriptCommand      = Cmd(_ => ToggleBaseline(BaselineAlignment.Superscript));
        SubscriptCommand        = Cmd(_ => ToggleBaseline(BaselineAlignment.Subscript));
        TextColorCommand        = Cmd(_ => ChooseTextColor());
        HighlightCommand        = Cmd(_ => ChooseHighlight());
        BulletsNumberingCommand = Cmd(_ => ShowBulletsNumbering());
        BordersShadingCommand   = Cmd(_ => ShowBordersShading());
        TabsDialogCommand       = Cmd(_ => ShowTabsDialog());
        LanguageCommand         = Cmd(_ => ShowLanguageDialog());
        ApplyHeadingCommand     = Cmd(p => ApplyHeading(p as string));
        // Pages
        InsertPageAfterCommand  = Cmd(_ => PageInsertAfter());
        InsertPageBeforeCommand = Cmd(_ => PageInsertBefore());
        CopyPageCommand         = Cmd(_ => PageCopy());
        DeletePageCommand       = Cmd(_ => PageDelete());
        MovePageUpCommand       = Cmd(_ => PageMove(-1));
        MovePageDownCommand     = Cmd(_ => PageMove(+1));
        ReorderPagesCommand     = Cmd(_ => PageReorder());
        FirstPageCommand        = Cmd(_ => GoToPage(0));
        // Next/Previous Page must ALWAYS move by page, regardless of any
        // GoTo-tab Browse-By target the user picked in the Find/Replace
        // dialog. The Browse-By behavior lives on the separate
        // GoToNextTargetCommand / GoToPrevTargetCommand below so dialog
        // state can never silently retarget the page-navigation chords.
        PrevPageCommand         = Cmd(_ => GoToPage((ActiveView?.CurrentPageIndex ?? 0) - 1));
        NextPageCommand         = Cmd(_ => GoToPage((ActiveView?.CurrentPageIndex ?? 0) + 1));
        GoToNextTargetCommand   = Cmd(_ => NavigateBy(_navigationTarget, +1));
        GoToPrevTargetCommand   = Cmd(_ => NavigateBy(_navigationTarget, -1));
        LastPageCommand         = Cmd(_ => GoToPage((ActiveModel?.Dom.Pages.Count ?? 1) - 1));
        SetPageMarkerCommand    = Cmd(_ => SetPageMarker());
        // Speech
        SpeakAllCommand         = Cmd(_ => SpeakAll());
        SpeakSelectionCommand   = Cmd(_ => SpeakSelection());
        SpeakStopCommand        = Cmd(_ => StopSpeech());
        SpeechPauseCommand      = Cmd(_ => PauseSpeech());
        SpeakCharCommand        = Cmd(_ => SpeakAtCaret(SpeakUnit.Char));
        SpeakWordCommand        = Cmd(_ => SpeakAtCaret(SpeakUnit.Word));
        SpeakLineCommand        = Cmd(_ => SpeakAtCaret(SpeakUnit.Line));
        SpeakSentenceCommand    = Cmd(_ => SpeakAtCaret(SpeakUnit.Sentence));
        SpeakParagraphCommand   = Cmd(_ => SpeakAtCaret(SpeakUnit.Paragraph));
        SpeakPageCommand        = Cmd(_ => SpeakAtCaret(SpeakUnit.Page));
        SpeechPrevCharCommand   = Cmd(_ => NavigateAndSpeak(NavigateUnit.PrevChar));
        SpeechNextCharCommand   = Cmd(_ => NavigateAndSpeak(NavigateUnit.NextChar));
        SpeechPrevWordCommand   = Cmd(_ => NavigateAndSpeak(NavigateUnit.PrevWord));
        SpeechNextWordCommand   = Cmd(_ => NavigateAndSpeak(NavigateUnit.NextWord));
        SpeechPrevLineCommand   = Cmd(_ => NavigateAndSpeak(NavigateUnit.PrevLine));
        SpeechNextLineCommand   = Cmd(_ => NavigateAndSpeak(NavigateUnit.NextLine));
        SpeechPrevSentenceCommand= Cmd(_ => NavigateAndSpeak(NavigateUnit.PrevSentence));
        SpeechNextSentenceCommand= Cmd(_ => NavigateAndSpeak(NavigateUnit.NextSentence));
        SpeechPrevParaCommand   = Cmd(_ => NavigateAndSpeak(NavigateUnit.PrevPara));
        SpeechNextParaCommand   = Cmd(_ => NavigateAndSpeak(NavigateUnit.NextPara));
        SpeechPrevPageCommand   = Cmd(_ => SpeechNavigatePage(-1));
        SpeechNextPageCommand   = Cmd(_ => SpeechNavigatePage(+1));
        SpeechRateUpCommand     = Cmd(_ => AdjustSpeechRate(+10));
        SpeechRateDownCommand   = Cmd(_ => AdjustSpeechRate(-10));
        SpeechRateResetCommand  = Cmd(_ => ResetSpeechRate());
        SpeechRateSetCommand    = Cmd(_ => SetAbsoluteSpeechRate());
        SpeechVolumeUpCommand   = Cmd(_ => AdjustSpeechVolume(+10));
        SpeechVolumeDownCommand = Cmd(_ => AdjustSpeechVolume(-10));
        SpeechVolumeResetCommand= Cmd(_ => ResetSpeechVolume());
        SpeechVolumeSetCommand  = Cmd(_ => SetAbsoluteSpeechVolume());
        SpeechPitchUpCommand    = Cmd(_ => AdjustSpeechPitch(+10));
        SpeechPitchDownCommand  = Cmd(_ => AdjustSpeechPitch(-10));
        SpeechPitchResetCommand = Cmd(_ => ResetSpeechPitch());
        SpeechPitchSetCommand   = Cmd(_ => SetAbsoluteSpeechPitch());
        SpeechSettingsCommand   = Cmd(_ => ShowSpeechSettings());
        SaveAsAudioCommand      = Cmd(_ => SaveAsAudio());
        BatchAudioCommand       = Cmd(_ => BatchConvertAudio());
        // Scan
        ScanCommand             = Cmd(_ => ScanDocument());
        ScanOnlyCommand         = Cmd(_ => ScanWithMode("scan_only"));
        ScanAndRecognizeCommand = Cmd(_ => ScanWithMode("scan_recognize"));
        RecognizeOnlyCommand    = Cmd(_ => ScanWithMode("recognize_only"));
        ScanBeforeCommand       = Cmd(_ => ScanAtPosition("before"));
        ScanAfterCommand        = Cmd(_ => ScanAtPosition("after"));
        ScanAtBeginCommand      = Cmd(_ => ScanAtPosition("begin"));
        ScanAtEndCommand        = Cmd(_ => ScanAtPosition("end"));
        CameraCommand           = Cmd(_ => ShowCameraCapture());
        OcrPageCommand          = Cmd(_ => OcrCurrentPage());
        OcrAllCommand           = Cmd(_ => OcrAllPages());
        OcrLanguageManagerCommand= Cmd(_ => ShowOcrLanguageManager());
        PluginManagerCommand    = Cmd(_ => ShowPluginManager());
        // Tools
        SpellCheckCommand       = Cmd(_ => ShowSpellCheck());
        GrammarCommand          = Cmd(_ => ShowGrammarCheck());
        DictionaryLookupCommand = Cmd(_ => ShowDictionaryLookup());
        AutocorrectCommand      = Cmd(_ => ShowAutocorrect());
        AddAutocorrectEntryCommand = Cmd(_ => AddAutocorrectFromCaret());
        AiAssistantCommand      = Cmd(_ => ShowAiAssistant());
        DescribeImageCommand    = Cmd(_ => { if (ActiveView?.NativeEditor is { } ed) DescribeImageAtCaret(ed); });
        SortLinesCommand        = Cmd(_ => SortLines());
        ClipsInsertCommand      = Cmd(_ => ShowClipsInsert());
        ClipsManageCommand      = Cmd(_ => ShowClipsManage());
        KeyboardManagerCommand  = Cmd(_ => ShowKeyboardManager());
        ScannerDiagnosticsCommand = Cmd(_ => ShowScannerDiagnostics());
        OcrSettingsCommand      = Cmd(_ => ShowPreferences());
        PreferencesCommand      = Cmd(_ => ShowPreferences());
        // Review
        CommentInsertCommand    = Cmd(_ => InsertComment());
        CommentNextCommand      = Cmd(_ => NavigateComment(forward: true));
        CommentPrevCommand      = Cmd(_ => NavigateComment(forward: false));
        CommentListCommand      = Cmd(_ => ShowCommentsManager());
        HeadingLintCommand      = Cmd(_ => ShowHeadingLint());
        Heading1NextCommand     = Cmd(_ => NavigateByHeadingLevel(1, +1));
        Heading2NextCommand     = Cmd(_ => NavigateByHeadingLevel(2, +1));
        Heading3NextCommand     = Cmd(_ => NavigateByHeadingLevel(3, +1));
        Heading4NextCommand     = Cmd(_ => NavigateByHeadingLevel(4, +1));
        Heading5NextCommand     = Cmd(_ => NavigateByHeadingLevel(5, +1));
        Heading6NextCommand     = Cmd(_ => NavigateByHeadingLevel(6, +1));
        Heading1PrevCommand     = Cmd(_ => NavigateByHeadingLevel(1, -1));
        Heading2PrevCommand     = Cmd(_ => NavigateByHeadingLevel(2, -1));
        Heading3PrevCommand     = Cmd(_ => NavigateByHeadingLevel(3, -1));
        Heading4PrevCommand     = Cmd(_ => NavigateByHeadingLevel(4, -1));
        Heading5PrevCommand     = Cmd(_ => NavigateByHeadingLevel(5, -1));
        Heading6PrevCommand     = Cmd(_ => NavigateByHeadingLevel(6, -1));
        ToggleBrowseModeCommand = Cmd(_ => ToggleBrowseMode());
        // Help
        HelpCommand             = Cmd(_ => Dialogs.HelpDialog.ShowHelp(this));
        ReleaseNotesCommand     = Cmd(_ => Dialogs.ReleaseNotesDialog.Show(this));
        CheckForUpdatesCommand  = Cmd(_ => CheckForUpdatesManual());
        QuickStartCommand       = Cmd(_ => Dialogs.HelpDialog.ShowHelp(this, "getting_started"));
        KeyboardHelpCommand     = Cmd(_ => Dialogs.HelpDialog.ShowHelp(this, "keyboard_shortcuts"));
        AboutCommand            = Cmd(_ => ShowAbout());

        DataContext = this;
        InitializeComponent();

        // Phase 6: EditingCommands.ToggleBold/Italic/Underline are bound
        // directly in XAML (toolbar ToggleButtons, Edit-menu MenuItems).
        // ScanMasterRichEditBox is an HwndHost with no built-in
        // CommandBindings of its own (unlike WPF's RichTextBox), so these
        // Window-level bindings are what actually handle them -- both view
        // modes route to the native editor as of the continuous-view
        // migration, so there's no other CommandBinding closer to the
        // focused element to yield to. Keyboard shortcuts for these do NOT
        // need this -- they reach RichEdit natively via
        // TranslateAcceleratorCore's raw-message pass-through before WPF's
        // own accelerator system ever sees them.
        CommandBindings.Add(new CommandBinding(EditingCommands.ToggleBold,
            (_, __) => ToggleNativeEditorFormat(f => f.Bold, v => ActiveView!.NativeEditor.SetSelectionBold(v)),
            (_, e) => e.CanExecute = ActiveView is not null));
        CommandBindings.Add(new CommandBinding(EditingCommands.ToggleItalic,
            (_, __) => ToggleNativeEditorFormat(f => f.Italic, v => ActiveView!.NativeEditor.SetSelectionItalic(v)),
            (_, e) => e.CanExecute = ActiveView is not null));
        CommandBindings.Add(new CommandBinding(EditingCommands.ToggleUnderline,
            (_, __) => ToggleNativeEditorFormat(f => f.Underline, v => ActiveView!.NativeEditor.SetSelectionUnderline(v)),
            (_, e) => e.CanExecute = ActiveView is not null));

        // Wire the page sidebar to its native Win32 ListView host. Navigation
        // is on Enter / double-click only — arrow-keying through pages just
        // changes the selection (NVDA reads each page label) without yanking
        // the editor around. The SelectionChanged event on the helper is left
        // unsubscribed; we only use it implicitly via the suppression flag for
        // programmatic SelectedIndex updates from RefreshPageSidebar().
        _pageSidebar = new NativeListView<PageSidebarItem>(
            host: PageSidebarHost,
            source: _pageSidebarItems,
            columns: new (string, int)[] { ("Page", 140) },
            rowText: it => new[] { it.Label ?? "" },
            accessibleName: "Pages");
        _pageSidebar.ItemActivated += item =>
        {
            // Route through GoToPage so the status bar, slider, and speech
            // resume all fire — a direct NavigateToPage left StatusPage.Text
            // stuck on the previous page until the next arrow-key move.
            if (item is not null) GoToPage(item.Index);
        };

        // OutlinePanel calls DocumentView.NavigateToPage directly (so it can
        // keep focus in the tree during arrow-key preview). It fires
        // PageNavigated so we can refresh the status bar / sidebar selection
        // after the jump — without this hookup, the outline could take the
        // editor 500 pages away while StatusPage.Text was still "Page 1 of N".
        OutlinePanelCtrl.PageNavigated += pageIndex =>
        {
            UpdateStatusPage();
            if (_pageSidebar is { } lv && pageIndex >= 0 && pageIndex < _pageSidebarItems.Count)
                lv.SelectedIndex = pageIndex;
            ActiveView?.UpdateSlider();
        };

        ZoomCombo.SelectedIndex = 2; // 100%
        MenuViewText.IsChecked = true;

        // Compose all status-bar TextBlocks into one UIA Name so NVDA+End
        // (Report Status Bar) reads a useful single line instead of silence.
        // The Name is recomputed on every UIA query via this delegate, and
        // NotifyStatusChanged() below pushes a Name-property change event
        // when any TextBlock is updated.
        MainStatusBar.StatusTextProvider = ComposeStatusBarText;
        HookStatusBarTextChanges();

        // Build the spell checker from the saved language (default English).
        ReloadSpellChecker();

        // Apply saved speech settings. Source-of-truth priority (v2.15.31):
        //   1. The ACTIVE speech profile in speech_profiles (canonical — this
        //      is what the Speech Settings dialog manages).
        //   2. Legacy prefs.speech_* keys (only if no active profile exists,
        //      e.g. fresh install before the dialog has ever been opened).
        // Prior versions read only the prefs.* keys, so a profile saved via
        // the dialog's "Save" button (without subsequently clicking "OK")
        // never took effect on restart. Reading the profile here makes it
        // authoritative.
        //
        // One-time migration from the pre-v2.15.11 dual-key scheme is still
        // applied so legacy WPM values get normalised.
        _speechRate   = MigrateSpeechRatePrefIfNeeded();
        _speechVolume = _prefs.GetSettingInt("prefs.speech_volume",  100);
        var activeProfile = _prefs.GetActiveSpeechProfile();
        string engine;
        string? savedVoice;
        if (activeProfile is not null)
        {
            engine        = string.IsNullOrEmpty(activeProfile.Engine) ? "sapi5" : activeProfile.Engine;
            savedVoice    = string.IsNullOrEmpty(activeProfile.Voice)  ? null    : activeProfile.Voice;
            _speechRate   = Math.Clamp(activeProfile.Rate,  -10, 10);
            _speechVolume = Math.Clamp(activeProfile.Volume,  0, 100);
            // Keep prefs.* in sync so any code path that still reads the
            // legacy keys sees the same values.
            _prefs.SetSetting("prefs.speech_engine", engine);
            if (savedVoice is not null) _prefs.SetSetting("prefs.voice", savedVoice);
            _prefs.SetSetting("prefs.speech_rate",   _speechRate);
            _prefs.SetSetting("prefs.speech_volume", _speechVolume);
        }
        else
        {
            engine     = _prefs.GetSetting("prefs.speech_engine") ?? "sapi5";
            savedVoice = _prefs.GetSetting("prefs.voice");
        }
        _speech.UseEngine(engine);
        if (savedVoice is not null) _speech.SetVoice(savedVoice);
        _speech.SetRate(_speechRate);
        _speech.SetVolume(_speechVolume);
        var savedGran = (ScanMaster.Core.Speech.SpeechChunkGranularity)
            _prefs.GetSettingInt("prefs.speech_chunk_granularity",
                (int)ScanMaster.Core.Speech.SpeechChunkGranularity.Sentence);
        _speech.ChunkGranularity = savedGran;
        _speech.SpeakCompleted += OnSpeechCompleted;
        UpdateSpeechStatus();
        AppLogger.Info("Speech",
            "Engine={0}  Voice={1}  Rate={2}  Volume={3}  Chunk={4}  Source={5}",
            engine, savedVoice ?? "(default)", _speechRate, _speechVolume, savedGran,
            activeProfile is null ? "prefs" : $"profile \"{activeProfile.Name}\"");

        // Initialise clip store
        _clipStore = new ClipStore(AppDomain.CurrentDomain.BaseDirectory);

        // Load autocorrect rules and keyboard profile
        _autocorrect.ReloadRules(_prefs);
        _keyboard = new KeyboardManager(_prefs, _prefs.GetActiveProfileId());
        Dialogs.HelpDialog.KeyboardManager = _keyboard;
        ApplyKeyboardBindings();
        AppLogger.Info("Keyboard", "Profile id={0} loaded with {1} binding(s)",
            _prefs.GetActiveProfileId(), _keyboard.AllBindings.Count);

        // Load recent files
        foreach (var p in _prefs.GetRecentFiles())
            AddRecentFile(p);

        // NVDA's "report status bar" walks the status bar's children for text.
        // We deliberately do NOT also expose a composed Name on the bar itself;
        // doing so caused NVDA+End to read the full status TWICE (once from the
        // Name, then again from each child item).

        // Styles task pane wiring.
        StylesPaneCtrl.ApplyStyleRequested  += name => { ApplyNamedStyle(name); ActiveView?.NativeEditor.Focus(); };
        StylesPaneCtrl.EditStyleRequested   += EditStyleFromPane;
        StylesPaneCtrl.DeleteStyleRequested += DeleteStyleFromPane;

        NewDocument();
    }

    // Report the window's client area (not the full window rect) as the UIA
    // bounding rectangle so NVDA+End's bottom-left hit-test lands on the status
    // bar. See Controls/MainWindowAutomationPeer.cs.
    protected override System.Windows.Automation.Peers.AutomationPeer OnCreateAutomationPeer()
        => new ScanMaster.App.Controls.MainWindowAutomationPeer(this);

    private string ComposeStatusText()
        => string.Join(", ", new[]
            { StatusPage.Text, StatusLineCol.Text, StatusStyle.Text, StatusWords.Text, StatusSpeech.Text, StatusFile.Text }
            .Where(t => !string.IsNullOrWhiteSpace(t)));

    /// <summary>Speak the composed status text — an in-app fallback for NVDA+End
    /// that works regardless of the screen reader's status-bar heuristics.</summary>
    private void ReadStatusBar()
    {
        var text = ComposeStatusText();
        _ = _speech.SpeakAsync(string.IsNullOrWhiteSpace(text) ? "Status bar empty" : text);
    }

    private void EditStyleFromPane(string? styleName)
    {
        var model = ActiveModel;
        if (model is null) return;
        var dlg = new StylesDialog(model.Dom.Styles, styleName) { Owner = this };
        if (dlg.ShowDialog() == true && dlg.Applied)
        {
            model.ReplaceDocument(model.Dom with { Styles = dlg.ResultStyles });
            RefreshStylesPane();
            StatusFile.Text = "Styles updated.";
        }
    }

    private void DeleteStyleFromPane(string styleName)
    {
        var model = ActiveModel;
        if (model is null) return;
        if (ScanMaster.Core.Dom.BuiltinStyles.All.Any(s => string.Equals(s.Name, styleName, StringComparison.OrdinalIgnoreCase)))
        {
            MessageBox.Show(this, $"The built-in style \"{styleName}\" cannot be deleted.",
                "Delete Style", MessageBoxButton.OK, MessageBoxImage.Information);
            return;
        }
        if (MessageBox.Show(this, $"Delete the style \"{styleName}\"?", "Delete Style",
                MessageBoxButton.YesNo, MessageBoxImage.Question) != MessageBoxResult.Yes)
            return;
        var styles = new Dictionary<string, ScanMaster.Core.Dom.Style>(model.Dom.Styles, StringComparer.OrdinalIgnoreCase);
        styles.Remove(styleName);
        model.ReplaceDocument(model.Dom with { Styles = styles });
        RefreshStylesPane();
        StatusFile.Text = $"Deleted style: {styleName}";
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

    /// <summary>Phase 6: flushes whatever's in the currently active editor
    /// back into the DOM model, in place, before Save/Export/SplitAndConvert/
    /// SaveAsAudio read model.Dom. Real bug found and fixed earlier in Phase
    /// 6: these call sites used to read `view.Editor.ExtractPage(...)`
    /// directly, which is ALWAYS the OLD (WPF) editor -- stale/empty now
    /// that both view modes edit through the native editor, so this would
    /// silently discard the user's real edits. Continuous mode extracts the
    /// WHOLE document via ExtractPages (the native editor holds the complete
    /// concatenated buffer, not a windowed subset, since the continuous-view
    /// migration retired windowed buffering); single-page mode extracts just
    /// the current page and replaces that one index, as before.</summary>
    private static void FlushActiveEditorToDom(DocumentModel model, DocumentView view)
    {
        if (view.IsContinuous)
        {
            var pages = view.NativeEditor.ExtractPages(out var imageData);
            model.ReplaceDocument(model.Dom with { Pages = pages, ImageData = imageData });
        }
        else
        {
            // Tier 2 fix: use the imageData-out overload -- the no-out-param
            // version silently dropped any image inserted into the live
            // document (bytes extract fine in memory, never reach
            // model.Dom.ImageData), same bug just fixed in DocumentView.
            // SaveCurrentPage.
            var page  = view.NativeEditor.ExtractPage(out var imageData, view.CurrentPageIndex + 1);
            var pages = new List<DomPage>(model.Dom.Pages) { [view.CurrentPageIndex] = page };
            var mergedImageData = new Dictionary<string, byte[]>(model.Dom.ImageData);
            foreach (var (key, bytes) in imageData) mergedImageData[key] = bytes;
            model.ReplaceDocument(model.Dom with { Pages = pages, ImageData = mergedImageData });
        }
    }

    /// <summary>Phase 6: backs the Bold/Italic/Underline CommandBindings
    /// registered in the constructor. Toggle semantics: a mixed (null) or
    /// false selection turns the attribute ON; a uniformly-true selection
    /// turns it OFF -- matches how a ToggleButton bound to EditingCommands.
    /// ToggleBold behaves for the old WPF editor.</summary>
    private void ToggleNativeEditorFormat(
        Func<Editor.RichEdit.ScanMasterRichEditBox.SelectionFormatting, bool?> current, Action<bool> apply)
    {
        var view = ActiveView;
        if (view is null) return;
        bool isOn = current(view.NativeEditor.GetSelectionFormatting()) ?? false;
        apply(!isOn);
    }

    /// <summary>Phase 6: runs <paramref name="action"/> against the active
    /// view's native editor and returns true; false only when there's no
    /// active view at all. As of the continuous-view migration both view
    /// modes edit through the native editor, so this always routes there
    /// now rather than falling through to the old WPF-editor code path.</summary>
    private bool RouteEditCommandToNativeEditor(Action<Editor.RichEdit.ScanMasterRichEditBox> action)
    {
        var view = ActiveView;
        if (view is null) return false;
        action(view.NativeEditor);
        return true;
    }

    /// <summary>Phase 6: the current caret's style name from the active
    /// view's native editor -- both view modes edit through it as of the
    /// continuous-view migration.</summary>
    private string GetActiveEditorStyleName()
    {
        var view = ActiveView;
        if (view is null) return "Normal";
        return view.NativeEditor.GetStyleNameAtCaret();
    }

    // -----------------------------------------------------------------
    // File operations
    // -----------------------------------------------------------------

    private void NewDocument()
    {
        var model = new DocumentModel();

        // Apply the configured default document language / writing direction.
        var lang = _prefs.GetSetting("prefs.default_doc_lang") ?? "en";
        var dir  = _prefs.GetSetting("prefs.default_direction") ?? "ltr";
        // Seed the new document's PageLayout from the user's persisted
        // Page Setup defaults so paper size / orientation / margins survive
        // across sessions.
        model.ReplaceDocument(model.Dom with
        {
            Metadata   = model.Dom.Metadata with { Lang = lang },
            Pages      = model.Dom.Pages.Select(pg => pg with { Lang = lang, Direction = dir }).ToList(),
            PageLayout = PageSetupDialog.LoadDefaults(_prefs),
        });

        AddTab(model);
    }

    private void OpenDocument()
    {
        var dlg = new OpenFileDialog
        {
            Title  = "Open Document",
            Filter =
                "All Supported (*.smdx;*.smf;*.docx;*.epub;*.chm;*.rtf;*.txt;*.html;*.htm;*.pdf;*.md;*.odt;*.zip)|"
              + "*.smdx;*.smf;*.docx;*.epub;*.chm;*.rtf;*.txt;*.html;*.htm;*.pdf;*.md;*.odt;*.zip|"
              + "Scan Master XML (*.smdx)|*.smdx|"
              + "Legacy Scan Master (*.smf)|*.smf|"
              + "Word Document (*.docx;*.doc)|*.docx;*.doc|"
              + "EPUB eBook (*.epub)|*.epub|"
              + "Windows Help (*.chm)|*.chm|"
              + "Rich Text Format (*.rtf)|*.rtf|"
              + "Plain Text (*.txt)|*.txt|"
              + "HTML (*.html;*.htm)|*.html;*.htm|"
              + "PDF (*.pdf)|*.pdf|"
              + "Markdown (*.md)|*.md|"
              + "OpenDocument Text (*.odt)|*.odt|"
              + "ZIP Archive (*.zip)|*.zip|"
              + "All files (*.*)|*.*",
        };
        if (dlg.ShowDialog() != true) return;
        OpenFile(dlg.FileName);
    }

    // OpenFile is fire-and-forget (called from event handlers and menu items).
    // The actual import runs on a thread-pool thread so the UI stays responsive
    // even for slow formats (Pandoc, large EPUB, CHM decompile, etc.).
    private void OpenFile(string path) => _ = OpenFileAsync(path);

    private async Task OpenFileAsync(string path)
    {
        var sw = System.Diagnostics.Stopwatch.StartNew();
        AppLogger.Info("Import", "Opening file: {0}", path);
        var ext = System.IO.Path.GetExtension(path).ToLowerInvariant();

        // PDF and ZIP have their own dialogs / logic and handle UI themselves.
        if (ext == ".pdf") { OpenPdf(path); return; }
        if (ext == ".zip") { OpenZip(path); return; }

        // All other formats: import on a background thread so the UI stays
        // responsive.  CHM decompile and Pandoc can take several seconds.
        StatusFile.Text = $"Opening {System.IO.Path.GetFileName(path)}…";
        try
        {
            var dom = await Task.Run(
                () => ScanMaster.Core.Import.ImportDispatcher.ImportFile(path));

            AppLogger.Info("Import", "Import complete in {0}ms — {1} page(s), building view…",
                sw.ElapsedMilliseconds, dom.Pages.Count);

            var model = new DocumentModel(dom, path);
            AddTab(model);
            AddRecentFile(path);
            MaybeShowNavigationPanel(dom);
            AppLogger.Info("Import", "Opened {0} — {1} page(s) in {2}ms total",
                System.IO.Path.GetFileName(path), dom.Pages.Count, sw.ElapsedMilliseconds);
        }
        catch (Exception ex)
        {
            AppLogger.Error("Import", ex, "Failed to open: {0}", path);
            MessageBox.Show($"Could not open '{System.IO.Path.GetFileName(path)}':\n{ex.Message}",
                "Open Error", MessageBoxButton.OK, MessageBoxImage.Error);
        }
        finally
        {
            StatusFile.Text = "Ready";
        }
    }

    /// <summary>
    /// Auto-reveals the Navigation panel when opening a document that has an
    /// explicit TOC (EPUB, CHM) or contains heading blocks (DOCX, HTML, etc.).
    /// Does nothing if the panel is already visible.
    /// </summary>
    private void MaybeShowNavigationPanel(Document dom)
    {
        // Cheap heuristic: if there's no explicit TOC we'd otherwise scan all blocks
        // for a heading. Cap the scan at a few thousand blocks so opening a huge
        // headingless doc doesn't stall on this short-circuit lookup itself.
        bool hasStructure = dom.TableOfContents is { Count: > 0 } || HasAnyHeading(dom, scanLimit: 5000);

        if (!hasStructure) return;
        if (MenuOutline.IsChecked) return;

        MenuOutline.IsChecked = true;
        MainGrid.ColumnDefinitions[4].Width = new GridLength(220);
        OutlineSplitter.IsEnabled = true;
        RefreshOutlinePanel();
    }

    private static bool HasAnyHeading(Document dom, int scanLimit)
    {
        int seen = 0;
        for (int pi = 0; pi < dom.Pages.Count; pi++)
            foreach (var b in dom.Pages[pi].Blocks)
            {
                if (b.BlockKind == BlockType.Heading) return true;
                if (++seen >= scanLimit) return false;
            }
        return false;
    }

    private void OpenPdf(string path)
    {
        // Check how many pages have text vs image content
        var (totalPages, textPages) = ScanMaster.Core.Import.ScannedPdfImporter.CheckText(path);
        if (totalPages == 0)
        {
            MessageBox.Show($"Could not read PDF:\n{System.IO.Path.GetFileName(path)}",
                "Open Error", MessageBoxButton.OK, MessageBoxImage.Error);
            return;
        }

        // Pass whether a document is open so the dialog can enable/disable Append
        bool hasActiveDoc = ActiveModel is not null;
        ScanMaster.Core.Ai.OcrProofreader proofreader;
        Dialogs.PdfImportDialog importDlg;

        try
        {
            proofreader = new ScanMaster.Core.Ai.OcrProofreader(_prefs);
            importDlg = new Dialogs.PdfImportDialog(totalPages, textPages, hasActiveDoc,
                _prefs, proofreader) { Owner = this };
            if (importDlg.ShowDialog() != true) return;
        }
        catch (Exception ex)
        {
            AppLogger.Error("Import", ex, "PDF import dialog failed: {0}", ex.Message);
            MessageBox.Show($"PDF import dialog error:\n{ex.Message}", "Error",
                MessageBoxButton.OK, MessageBoxImage.Error);
            return;
        }

        var opts = new ScanMaster.Core.Import.ImportOptions
        {
            PdfMethod     = importDlg.Method,
            OcrEngine     = importDlg.OcrEngine,
            OcrLang       = importDlg.OcrLanguage,
            Dpi           = importDlg.Dpi,
            PreferencesDb = _prefs,
        };

        var fileName    = System.IO.Path.GetFileName(path);
        var progressDlg = new Dialogs.PdfProgressDialog(fileName, totalPages) { Owner = this };
        var appendMode  = importDlg.AppendToCurrent && ActiveModel is not null;

        // Capture the append target BEFORE the dialog opens (user may switch tabs).
        var appendTarget     = appendMode ? ActiveModel : null;
        var appendTargetView = appendMode ? ActiveView  : null;

        bool wantAi = (importDlg.AiProofread || importDlg.AiPreserveLayout || importDlg.AiDescribeImages)
                      && proofreader is not null;
        bool isTextExtract = importDlg.Method == "text";
        progressDlg.PhaseLabel = isTextExtract ? "Extracting page" : "Recognising page";

        // Assign OnLoaded so the import task starts only after the dialog is fully
        // rendered and the modal loop is running. Starting Task.Run before ShowDialog()
        // causes a race: Complete() can call DialogResult=true before the window is
        // shown, which throws InvalidOperationException on some page counts.
        progressDlg.OnLoaded = () => _ = Task.Run(async () =>
        {
            try
            {
                Document dom;
                if (isTextExtract)
                {
                    dom = new ScanMaster.Core.Import.PdfImporter().Import(
                        path, opts,
                        progress: (cur, tot) =>
                            Dispatcher.InvokeAsync(() => progressDlg.Report(cur, tot)));
                }
                else
                {
                    var importer = new ScanMaster.Core.Import.ScannedPdfImporter();
                    dom = importer.Import(
                        path, opts,
                        progress: (cur, tot) =>
                            Dispatcher.InvokeAsync(() => progressDlg.Report(cur, tot)),
                        onPage:   null,
                        ct:       progressDlg.Cts.Token);
                }

                // AI post-processing runs inside the same background task so
                // the progress dialog stays open with per-page feedback.
                if (wantAi)
                {
                    dom = await ApplyAiPostProcessingAsync(dom, importDlg, proofreader!,
                        progressDlg, progressDlg.Cts.Token);
                }

                Dispatcher.InvokeAsync(() => progressDlg.Complete(dom));
            }
            catch (OperationCanceledException)
            {
                // User clicked Cancel — dialog already closed itself.
            }
            catch (Exception ex)
            {
                AppLogger.Error("Import", ex, "PDF import failed: {0}", path);
                Dispatcher.InvokeAsync(() =>
                {
                    if (!progressDlg.Cts.IsCancellationRequested)
                        progressDlg.Close();
                    MessageBox.Show($"PDF import failed:\n{ex.Message}",
                        "Import Error", MessageBoxButton.OK, MessageBoxImage.Error);
                });
            }
        });

        // ShowDialog blocks until Complete() sets DialogResult=true or Cancel is clicked.
        if (progressDlg.ShowDialog() != true)
        {
            StatusFile.Text = "Ready";
            return;
        }

        var result = progressDlg.ImportedDocument!;

        if (appendMode && appendTarget is not null)
        {
            // Flush unsaved edits before modifying the DOM.
            bool replacingBlank = appendTarget.FilePath is null && !appendTarget.IsDirty;
            if (!replacingBlank)
                appendTargetView?.SaveCurrentPage();

            AppendPdfToCurrentDocument(result, path, appendTarget, appendTargetView);
        }
        else
        {
            OpenNewPdfTab(result, path);
        }
    }

    /// <summary>Applies AI post-processing (proofread / layout / describe) to an
    /// imported PDF document.  Runs on a background thread and reports per-page
    /// progress through the progress dialog so the UI stays responsive.</summary>
    private async Task<Document> ApplyAiPostProcessingAsync(
        Document dom, Dialogs.PdfImportDialog dlg,
        ScanMaster.Core.Ai.OcrProofreader proofreader,
        Dialogs.PdfProgressDialog progressDlg, CancellationToken ct)
    {
        var ocrLang  = dlg.OcrLanguage;
        int total    = dom.Pages.Count;
        var newPages = new List<DomPage>(total);

        for (int i = 0; i < total; i++)
        {
            ct.ThrowIfCancellationRequested();
            var page = dom.Pages[i];
            int pageNum = i + 1;

            // Reconstruct the original OCR text from blocks
            var plainText = string.Join("\n", page.Blocks
                .Select(b => string.Join(" ", b.Runs.Select(r => r.Text))));

            byte[]? pageImage = null;
            if (page.ImagePath is not null && dom.ImageData.TryGetValue(page.ImagePath, out var bytes))
                pageImage = bytes;

            var payload = new ScanMaster.Core.Ai.OcrPagePayload(
                Text: plainText,
                Markdown: null,
                PageImage: pageImage);

            var opts = new ScanMaster.Core.Ai.ProofreadOptions(
                FixErrors: dlg.AiProofread,
                PreserveLayout: dlg.AiPreserveLayout,
                DescribeImages: dlg.AiDescribeImages,
                Language: ocrLang);

            // Report which phase we're in
            string phase = dlg.AiProofread ? "Proofreading page"
                         : dlg.AiPreserveLayout ? "Processing layout page"
                         : "Describing images page";
            Dispatcher.InvokeAsync(() => progressDlg.ReportPhase(phase, pageNum, total));

            ScanMaster.Core.Ai.ProofreadResult result;
            try
            {
                result = await proofreader.ProofreadAsync(payload, opts, ct);
            }
            catch (Exception ex)
            {
                AppLogger.Warn("Import", "AI processing page {0} failed: {1}", pageNum, ex.Message);
                newPages.Add(page);
                continue;
            }

            // Rebuild the page with processed content and image alt
            var blocks = new List<DomBlock>();
            if (result.StructuredBlocks is { Count: > 0 })
            {
                blocks.AddRange(result.StructuredBlocks);
            }
            else if (!string.IsNullOrEmpty(result.Text))
            {
                foreach (var line in result.Text.Split('\n'))
                {
                    blocks.Add(new DomBlock
                    {
                        Runs = new List<DomRun>
                        {
                            new DomRun { Text = line.TrimEnd() }
                        }
                    });
                }
            }

            var newPage = page with
            {
                Blocks   = blocks,
                ImageAlt = result.ImageAlts is { Count: > 0 }
                    ? string.Join(" ", result.ImageAlts).Trim()
                    : null,
            };
            newPages.Add(newPage);
        }

        return dom with { Pages = newPages };
    }

    // Loads a fully-imported PDF document into a new tab and focuses the editor.
    private void OpenNewPdfTab(Document dom, string path)
    {
        var model = new DocumentModel(dom, path);
        AddTab(model);
        // Capture the view IMMEDIATELY after AddTab selects the new tab.
        var newView = ActiveView;
        AddRecentFile(path);
        UpdateTitle();

        var err = dom.Metadata.Description;
        StatusFile.Text = string.IsNullOrEmpty(err)
            ? $"Opened — {dom.Pages.Count} page{(dom.Pages.Count == 1 ? "" : "s")}."
            : $"Opened with warnings — {err}. See ocr_debug.log.enc.";

        // Load the first page (continuous: first 50-page chunk; single-page: page 1).
        newView?.LoadCurrentPage();

        // Build the sidebar at idle time so the editor is interactive first.
        Dispatcher.BeginInvoke(new Action(() =>
        {
            RefreshPageSidebar();
            newView?.FocusEditor();
        }), System.Windows.Threading.DispatcherPriority.ContextIdle);
    }

    // Appends a fully-imported PDF document into the current document.
    private void AppendPdfToCurrentDocument(Document dom, string path,
        DocumentModel? targetModel = null, Views.DocumentView? targetView = null)
    {
        targetModel ??= ActiveModel;
        targetView  ??= ActiveView;
        if (targetModel is null) return;

        bool replacingBlank = targetModel.FilePath is null && !targetModel.IsDirty;
        int  originalCount  = replacingBlank ? 0 : targetModel.Dom.Pages.Count;

        var newPages = replacingBlank
            ? dom.Pages.ToList()
            : new List<DomPage>(targetModel.Dom.Pages).Concat(dom.Pages).ToList();

        var newMeta = replacingBlank
            ? targetModel.Dom.Metadata with { Title = Path.GetFileNameWithoutExtension(path) }
            : targetModel.Dom.Metadata;

        var combined = targetModel.Dom with { Pages = newPages, Metadata = newMeta };
        targetModel.ReplaceDocument(combined);
        targetModel.MarkDirty();

        targetView?.LoadCurrentPage();
        if (dom.Pages.Count > 0)
            targetView?.NavigateToPage(originalCount);

        if (targetModel == ActiveModel)
        {
            UpdateTitle();
            if (DocumentTabs.SelectedItem is TabItem ti && ti.Header is TabItemHeader hdr)
                hdr.Refresh();
        }

        var err = dom.Metadata.Description;
        StatusFile.Text = string.IsNullOrEmpty(err)
            ? $"Imported {dom.Pages.Count} page{(dom.Pages.Count == 1 ? "" : "s")}. " +
              $"Document now has {combined.Pages.Count} pages."
                        : $"Imported {dom.Pages.Count} pages — {err}. See ocr_debug.log.enc.";

        Dispatcher.BeginInvoke(new Action(() =>
        {
            if (targetModel == ActiveModel) RefreshPageSidebar();
            targetView?.FocusEditor();
        }), System.Windows.Threading.DispatcherPriority.ContextIdle);
    }

    private void OpenZip(string zipPath)
    {
        // Let ZipImporter handle self-describing formats (EPUB, SMDX, SMF) transparently
        bool isSelfDescribing;
        try
        {
            using var peek = System.IO.Compression.ZipFile.OpenRead(zipPath);
            isSelfDescribing =
                peek.GetEntry("META-INF/container.xml") is not null ||
                peek.GetEntry("document.xml")          is not null ||
                peek.GetEntry("metadata.xml")          is not null;
        }
        catch (Exception ex)
        {
            MessageBox.Show($"Could not open '{Path.GetFileName(zipPath)}':\n{ex.Message}",
                "Open Error", MessageBoxButton.OK, MessageBoxImage.Error);
            return;
        }

        if (isSelfDescribing)
        {
            StatusFile.Text = $"Opening {Path.GetFileName(zipPath)}…";
            var dom   = ScanMaster.Core.Import.ImportDispatcher.ImportFile(zipPath);
            var model = new DocumentModel(dom, zipPath);
            AddTab(model);
            AddRecentFile(zipPath);
            StatusFile.Text = "Ready";
            return;
        }

        // Show picker for all other ZIPs
        var entries = ScanMaster.Core.Import.ZipImporter.GetImportableEntries(zipPath);
        if (entries.Count == 0)
        {
            MessageBox.Show(
                $"No supported files found inside '{Path.GetFileName(zipPath)}'.\n\n" +
                "Supported: .docx .doc .rtf .txt .html .pdf .epub .md .odt .smdx .smf .chm",
                "Open Error", MessageBoxButton.OK, MessageBoxImage.Error);
            return;
        }

        var picker = new Dialogs.ZipPickerDialog(zipPath, entries) { Owner = this };
        if (picker.ShowDialog() != true || picker.SelectedEntry is null) return;

        var tmpDir = Path.Combine(Path.GetTempPath(), Path.GetRandomFileName());
        Directory.CreateDirectory(tmpDir);
        try
        {
            string tmpFile;
            using (var zip = System.IO.Compression.ZipFile.OpenRead(zipPath))
            {
                var entry = zip.GetEntry(picker.SelectedEntry)
                    ?? throw new FileNotFoundException($"Entry not found: {picker.SelectedEntry}");
                tmpFile = Path.Combine(tmpDir, Path.GetFileName(picker.SelectedEntry));
                using (var fs = File.Create(tmpFile))
                using (var es = entry.Open())
                    es.CopyTo(fs);
            }

            var ext = Path.GetExtension(tmpFile).ToLowerInvariant();
            if (ext == ".pdf")
            {
                // PDF import dialog needs the actual file path; temp file is valid until cleanup
                OpenPdf(tmpFile);
            }
            else
            {
                StatusFile.Text = $"Opening {picker.SelectedEntry}…";
                var dom   = ScanMaster.Core.Import.ImportDispatcher.ImportFile(tmpFile);
                var model = new DocumentModel(dom, zipPath);
                AddTab(model);
                AddRecentFile(zipPath);
                AppLogger.Info("Import", "Opened {0}/{1} — {2} page(s)",
                    Path.GetFileName(zipPath), picker.SelectedEntry, dom.Pages.Count);
                StatusFile.Text = "Ready";
            }
        }
        catch (Exception ex)
        {
            AppLogger.Error("Import", ex, "Failed to open from ZIP: {0}", picker.SelectedEntry);
            StatusFile.Text = "Ready";
            MessageBox.Show($"Could not open '{picker.SelectedEntry}':\n{ex.Message}",
                "Open Error", MessageBoxButton.OK, MessageBoxImage.Error);
        }
        finally
        {
            try { Directory.Delete(tmpDir, recursive: true); } catch { }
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
            Filter     = "Scan Master XML (*.smdx)|*.smdx|"
                       + "Word Document (*.docx)|*.docx|"
                       + "EPUB eBook (*.epub)|*.epub|"
                       + "HTML (*.html)|*.html|"
                       + "Plain Text (*.txt)|*.txt|"
                       + "Rich Text Format (*.rtf)|*.rtf|"
                       + "Markdown (*.md)|*.md|"
                       + "OpenDocument Text (*.odt)|*.odt|"
                       + "PDF (*.pdf)|*.pdf|"
                       + "All files (*.*)|*.*",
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
                       + "OpenDocument Text (*.odt)|*.odt|"
                       + "PDF (*.pdf)|*.pdf|"
                       + "All files (*.*)|*.*",
            DefaultExt = ".docx",
            FileName   = model.Title,
        };
        if (dlg.ShowDialog() != true) return;
        try
        {
            // Flush current page to DOM before exporting
            if (ActiveView is { } v) FlushActiveEditorToDom(model, v);
            ExportDispatcher.ExportFile(model.Dom, dlg.FileName);
            StatusFile.Text = $"Exported: {Path.GetFileName(dlg.FileName)}";
        }
        catch (Exception ex)
        {
            MessageBox.Show($"Export failed:\n{ex.Message}", "Export Error",
                MessageBoxButton.OK, MessageBoxImage.Error);
        }
    }

    private void ShowBatchDocumentConvert()
    {
        var dlg = new BatchDocumentConvertDialog(_prefs) { Owner = this };
        dlg.ShowDialog();
    }

    private void ShowSplitAndConvert()
    {
        var model = ActiveModel;
        if (model is null)
        {
            MessageBox.Show(this, "Open a document first.", "Split and Convert",
                MessageBoxButton.OK, MessageBoxImage.Information);
            return;
        }
        // Flush the current visible page to DOM so the splitter sees the
        // user's latest edits (matches the ExportAs pattern).
        if (ActiveView is { } v) FlushActiveEditorToDom(model, v);
        var dlg = new SplitAndConvertDialog(model.Dom, model.Title, _prefs) { Owner = this };
        dlg.ShowDialog();
    }

    private void SaveModel(DocumentModel model, string path)
    {
        // Guarantee .smdx extension even if the save dialog omitted it.
        if (string.IsNullOrEmpty(Path.GetExtension(path)))
            path = Path.ChangeExtension(path, ".smdx");

        AppLogger.Info("Save", "Saving: {0}", path);

        // Flush current editor content into the DOM first
        if (ActiveView is { } view) FlushActiveEditorToDom(model, view);

        var ext = Path.GetExtension(path).ToLowerInvariant();
        try
        {
            if (ext == ".smdx")
            {
                // Native format — update the model's path and dirty state
                model.Save(path);
                AppLogger.Info("Save", "Saved: {0}", path);
                UpdateTitle();
            }
            else
            {
                // Non-native format — export via dispatcher (no path/dirty update)
                ScanMaster.Core.Export.ExportDispatcher.ExportFile(model.Dom, path);
                AppLogger.Info("Save", "Exported via Save As: {0}", path);
            }
            StatusFile.Text = $"Saved: {Path.GetFileName(path)}";
            AddRecentFile(path);
        }
        catch (Exception ex)
        {
            AppLogger.Error("Save", ex, "Failed to save: {0}", path);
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
        view.SetContinuous(MenuContinuous.IsChecked);
        view.Editor.SelectionChanged += Editor_SelectionChanged;
        view.Editor.TextChanged      += Editor_TextChanged;
        // Editor_KeyDown (old-editor autocorrect via _autocorrect.CheckAndApply)
        // is NOT wired to the native editor -- superseded, not unported: the
        // native editor already runs its own autocorrect check inside
        // TranslateAcceleratorCore, driven by the AutocorrectRules property
        // set further down in this method.
        view.NativeEditor.NavigationKeyPressed += () => Editor_SpeechNavKeyDown(view.NativeEditor);
        view.Editor.ContextMenu       = BuildEditorContextMenu(view.Editor);
        view.NativeEditor.ContextMenu = BuildNativeEditorContextMenu(view.NativeEditor);

        // Phase 6: the native editor has no TextChanged equivalent (see
        // ScanMasterRichEditBox.Changed's own doc comment for why) -- this
        // is what dirty-marks the document for native-editor edits so
        // CloseActiveTab's "unsaved changes?" prompt actually fires instead
        // of silently discarding work.
        view.NativeEditor.Changed += () =>
        {
            if (view.IsLoadingPage) return;
            model.MarkDirty();
            UpdateTitle();
            UpdateWordCountStatus();
        };

        // Phase 6: real live, per-keystroke status-bar/style-combo sync for
        // the native editor -- previously only updated on tab switch (via
        // GetActiveEditorStyleName), since ScanMasterRichEditBox had no
        // selection-changed event at all until this pass's parent-window
        // WM_NOTIFY/EN_SELCHANGE subclassing. Guarded against firing for a
        // background (non-active) tab's editor, and against firing during
        // a programmatic page load (caret moves to the start as part of
        // loading, which isn't a real user navigation event).
        view.NativeEditor.SelectionChanged += () =>
        {
            if (view.IsLoadingPage) return;
            if (ActiveView != view) return;
            UpdateLineColumn();
            UpdateStyleCombo(GetActiveEditorStyleName());
        };

        // Phase 6 (continuous-view migration): the old editor's
        // StyleAtCaretChanged manual-announcement mechanism is retired now
        // that BOTH view modes use the native editor, whose own UIA provider
        // (Phase 3) is what's meant to expose style/heading info to NVDA --
        // there's no longer a "which editor is really active" ambiguity to
        // guard against, and no live content in the old editor to read from.

        var header = new TabItemHeader(model);
        var item   = new TabItem { Header = header, Content = view };
        DocumentTabs.Items.Add(item);
        DocumentTabs.SelectedItem = item;
        view.NativeEditor.Focus();
        UpdateTitle();
        RefreshPageSidebar();

        var on    = _prefs.GetSettingBool("prefs.spell_as_you_type", false);
        var bcp47 = ScanMaster.Core.Lang.LangTags.ToBcp47(_prefs.GetSetting("prefs.spell_lang") ?? "en");
        view.Editor.SetLiveSpellCheck(on, bcp47);
        view.NativeEditor.SetLiveSpellCheck(on);

        view.NativeEditor.AutocorrectRules =
            _prefs.GetSettingBool("prefs.autocorrect_enabled", true) ? _autocorrect.Rules : null;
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
        var view = ActiveView;
        if (view is null) return;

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

        view.NativeEditor.SetSelectionHeadingLevel(lvl);
        UpdateStyleCombo(styleName);
    }

    // -----------------------------------------------------------------
    // Zoom
    // -----------------------------------------------------------------

    private int _zoomPct = 100;

    private void AdjustZoom(int delta) => SetZoom(_zoomPct + delta);

    /// <summary>Phase 6: uses the native editor's own EM_SETZOOM (see
    /// ScanMasterRichEditBox.SetZoom's doc comment for why this is a better
    /// fit than the old code's WPF LayoutTransform -- LayoutTransform is a
    /// known-unreliable way to scale a hosted HwndHost child's actual
    /// rendered native content, not just an arbitrary style choice being
    /// replaced).</summary>
    private void SetZoom(int pct)
    {
        _zoomPct = Math.Clamp(pct, 25, 400);
        ActiveView?.NativeEditor.SetZoom(_zoomPct, 100);
        _suppressZoomComboEvent = true;
        ZoomCombo.Text = $"{_zoomPct}%";
        _suppressZoomComboEvent = false;
    }

    // -----------------------------------------------------------------
    // Insert operations
    // -----------------------------------------------------------------

    /// <summary>Phase 6 (Tier 2): ported to ScanMasterRichEditBox.
    /// InsertPageBreakAtCaret, which closes a real, previously-flagged gap
    /// along the way -- an in-page break can now round-trip back to a real
    /// Dom.BlockType.Break on Save/Export, not just render a visual cue
    /// that's silently lost on the next extraction.</summary>
    private void InsertPageBreak()
    {
        var editor = ActiveView?.NativeEditor;
        if (editor is null) return;
        editor.InsertPageBreakAtCaret();
        ActiveModel?.MarkDirty();
    }

    /// <summary>Phase 6 (Tier 2): ported to ScanMasterRichEditBox.
    /// InsertImageAtCaret. Unlike the old WPF version, there's no separate
    /// DOM-level ImageData bookkeeping needed here -- the native editor's
    /// own extraction (ExtractPage/ExtractPages) generates a stable key and
    /// writes the bytes into its own imageData out-param automatically,
    /// same as any other embedded image, so this method is actually
    /// simpler than the WPF original, not just a like-for-like port.</summary>
    private void InsertImage()
    {
        var editor = ActiveView?.NativeEditor;
        if (editor is null) return;

        var dlg = new OpenFileDialog
        {
            Title  = "Insert Image",
            Filter = "Images (*.png;*.jpg;*.jpeg;*.bmp;*.gif)|*.png;*.jpg;*.jpeg;*.bmp;*.gif|All files|*.*",
        };
        if (dlg.ShowDialog() != true) return;

        byte[] bytes;
        try { bytes = File.ReadAllBytes(dlg.FileName); }
        catch (Exception ex)
        {
            MessageBox.Show($"Could not read the image:\n{ex.Message}", "Insert Image",
                MessageBoxButton.OK, MessageBoxImage.Error);
            return;
        }

        // Decode once to capture the natural pixel size (still needed for
        // the DOM's ImageWidth/ImageHeight fields even though the native
        // editor itself doesn't need this to insert the image).
        int width, height;
        try
        {
            var src = new System.Windows.Media.Imaging.BitmapImage();
            src.BeginInit();
            src.CacheOption  = System.Windows.Media.Imaging.BitmapCacheOption.OnLoad;
            src.StreamSource = new MemoryStream(bytes);
            src.EndInit();
            width = src.PixelWidth;
            height = src.PixelHeight;
        }
        catch (Exception ex)
        {
            MessageBox.Show($"'{dlg.FileName}' doesn't look like a valid image:\n{ex.Message}",
                "Insert Image", MessageBoxButton.OK, MessageBoxImage.Error);
            return;
        }

        var alt = Path.GetFileNameWithoutExtension(dlg.FileName);
        editor.InsertImageAtCaret(bytes, alt, width, height);
        ActiveModel?.MarkDirty();
    }

    /// <summary>Phase 6 (Tier 2): ported to ScanMasterRichEditBox.
    /// InsertTableAtCaret -- verified via the spike project's own live-insert
    /// check (mid-document insertion, not just appended at the end) before
    /// being wired in here, not just reasoned about; a real off-by-one bug
    /// was caught and fixed in the spike TEST itself along the way (not the
    /// production code), giving confidence the underlying primitive's own
    /// row/cell position math is correct.</summary>
    private void InsertTable()
    {
        var editor = ActiveView?.NativeEditor;
        if (editor is null) return;
        var dlg = new TableDialog { Owner = this };
        if (dlg.ShowDialog() != true) return;

        editor.InsertTableAtCaret(dlg.Rows, dlg.Cols);
        ActiveModel?.MarkDirty();
    }

    private void InsertDateTime()
    {
        var editor = ActiveView?.NativeEditor;
        if (editor is null) return;
        editor.InsertTextAtCaret(DateTime.Now.ToString("f"));
    }

    // -----------------------------------------------------------------
    // Find / Replace
    // -----------------------------------------------------------------

    private void NavigateBy(string target, int direction)
    {
        switch (target?.ToLowerInvariant())
        {
            case "bookmark":
                BookmarkNavigate(direction); break;
            case "comment":
                if (direction > 0) CommentNextCommand.Execute(null);
                else                CommentPrevCommand.Execute(null);
                break;
            case "heading 1": case "heading 2": case "heading 3":
            case "heading 4": case "heading 5": case "heading 6":
                NavigateByHeadingLevel(int.Parse(target.Substring(8)), direction); break;
            case "page":
            default:
                GoToPage((ActiveView?.CurrentPageIndex ?? 0) + direction); break;
        }
    }

    private void NavigateByHeadingLevel(int level, int direction)
    {
        var model = ActiveModel;
        var view  = ActiveView;
        if (model is null || view is null) return;
        var pages = model.Dom.Pages;
        int pageCount = pages.Count;
        if (pageCount == 0) return;

        int curPage = view.CurrentPageIndex;
        // Walk DOM (page index, block index) for matching headings.
        // Forward: start at next page after caret, wrapping disabled.
        // Backward: walk pages before caret in reverse.
        int targetPage = -1;
        if (direction > 0)
        {
            // Check remaining blocks on current page first (if a heading lies below caret).
            // For simplicity we jump to the FIRST heading on a later page.
            for (int pi = curPage + 1; pi < pageCount; pi++)
            {
                if (PageHasHeading(pages[pi], level)) { targetPage = pi; break; }
            }
        }
        else
        {
            for (int pi = curPage - 1; pi >= 0; pi--)
            {
                if (PageHasHeading(pages[pi], level)) { targetPage = pi; break; }
            }
        }
        if (targetPage < 0)
        {
            StatusFile.Text = direction > 0
                ? "No more Heading " + level + " after this point."
                : "No more Heading " + level + " before this point.";
            return;
        }
        GoToPage(targetPage);
        // After navigation, place caret on the first matching heading paragraph
        // in the rendered editor. Defer so the page render completes first.
        Dispatcher.BeginInvoke(new Action(() =>
        {
            var editor = ActiveView?.NativeEditor;
            if (editor is null) return;
            var wantedStyle = "Heading " + level;
            foreach (var (start, _, styleName) in editor.GetParagraphStyleRanges())
            {
                if (styleName.Equals(wantedStyle, StringComparison.OrdinalIgnoreCase))
                {
                    editor.Select(start, start);
                    editor.Focus();
                    StatusFile.Text = "Heading " + level + " on page " + (targetPage + 1);
                    return;
                }
            }
        }), System.Windows.Threading.DispatcherPriority.Input);
    }

    private static bool PageHasHeading(ScanMaster.Core.Dom.Page page, int level)
    {
        foreach (var b in page.Blocks)
            if (b.BlockKind == ScanMaster.Core.Dom.BlockType.Heading && b.Level == level)
                return true;
        return false;
    }

    /// <summary>Walks the visual + logical tree from the currently focused
    /// element upward, looking for a <see cref="ScanMasterRichTextBox"/>.
    /// Used by <see cref="MainWindow_PreviewKeyDown"/> to decide whether Tab
    /// should be blocked (non-editor panes) or let through (editor, where
    /// Tab inserts a tab stop).</summary>
    private static bool IsFocusInsideEditor()
    {
        var current = Keyboard.FocusedElement as DependencyObject;
        while (current is not null)
        {
            if (current is ScanMasterRichTextBox or Editor.RichEdit.ScanMasterRichEditBox) return true;
            current = System.Windows.Media.VisualTreeHelper.GetParent(current)
                   ?? LogicalTreeHelper.GetParent(current);
        }
        return false;
    }

    // ── Browse mode (Phase 5) ─────────────────────────────────────────────────

    /// <summary>Toggle browse mode. In browse mode the active editor is
    /// read-only and bare letter keys navigate elements (H heading, T table,
    /// L list, Q quote, G image, 1-6 heading at that level). Shift+letter
    /// jumps backward. Toggled with Ctrl+Shift+`.</summary>
    private void ToggleBrowseMode()
    {
        _browseMode = !_browseMode;
        ApplyBrowseModeToActiveEditor();
        if (MenuBrowseMode is not null) MenuBrowseMode.IsChecked = _browseMode;
        StatusFile.Text = _browseMode
            ? "Browse mode on — H heading, T table, L list, Q quote, G image, 1-6 heading level. "
              + "Shift+letter jumps backward. Ctrl+Shift+` to exit."
            : "Browse mode off — editing resumed.";
    }

    /// <summary>Apply the current browse-mode state to the active editor.
    /// Called on toggle and on tab-switch so a freshly-activated tab inherits
    /// the read-only state.</summary>
    private void ApplyBrowseModeToActiveEditor()
    {
        if (ActiveView?.NativeEditor is { } ed) ed.IsReadOnly = _browseMode;
    }

    /// <summary>If browse mode is on, intercept the matching key chord and
    /// drive the relevant navigator. Returns true when the key was consumed.
    /// Called at the very top of <see cref="MainWindow_PreviewKeyDown"/> so
    /// the editor never sees the key.</summary>
    private bool HandleBrowseModeKey(KeyEventArgs e)
    {
        if (!_browseMode) return false;
        var mods = Keyboard.Modifiers;
        if ((mods & (ModifierKeys.Control | ModifierKeys.Alt | ModifierKeys.Windows)) != 0)
            return false; // Let normal Ctrl/Alt chords through (incl. toggle itself).

        int dir = (mods & ModifierKeys.Shift) != 0 ? -1 : +1;
        switch (e.Key)
        {
            case Key.H:  NavigateByAnyHeading(dir); break;
            case Key.T:  NavigateByBlockKind(ScanMaster.Core.Dom.BlockType.Table, dir, "table"); break;
            case Key.L:  NavigateByBlockKind(ScanMaster.Core.Dom.BlockType.List,  dir, "list");  break;
            case Key.Q:  NavigateByBlockKind(ScanMaster.Core.Dom.BlockType.Quote, dir, "quote"); break;
            case Key.G:  NavigateByBlockKind(ScanMaster.Core.Dom.BlockType.Image, dir, "image"); break;
            case Key.D1: NavigateByHeadingLevel(1, dir); break;
            case Key.D2: NavigateByHeadingLevel(2, dir); break;
            case Key.D3: NavigateByHeadingLevel(3, dir); break;
            case Key.D4: NavigateByHeadingLevel(4, dir); break;
            case Key.D5: NavigateByHeadingLevel(5, dir); break;
            case Key.D6: NavigateByHeadingLevel(6, dir); break;
            default: return false;
        }
        e.Handled = true;
        return true;
    }

    /// <summary>Find the next/previous page containing any heading (regardless
    /// of level) and navigate to it.</summary>
    private void NavigateByAnyHeading(int direction)
        => NavigateByBlockKind(ScanMaster.Core.Dom.BlockType.Heading, direction, "heading");

    /// <summary>Generic "find next/previous page that contains a block of this
    /// kind" walker. Mirrors the page-by-page approach used by
    /// <see cref="NavigateByHeadingLevel"/> — keeps navigation cost O(pages)
    /// without needing to materialise per-block indices.</summary>
    private void NavigateByBlockKind(ScanMaster.Core.Dom.BlockType kind, int direction,
        string label)
    {
        var model = ActiveModel;
        var view  = ActiveView;
        if (model is null || view is null) return;
        var pages = model.Dom.Pages;
        if (pages.Count == 0) return;

        int cur = view.CurrentPageIndex;
        int target = -1;
        if (direction > 0)
        {
            for (int pi = cur + 1; pi < pages.Count; pi++)
                if (PageHasBlockOfKind(pages[pi], kind)) { target = pi; break; }
        }
        else
        {
            for (int pi = cur - 1; pi >= 0; pi--)
                if (PageHasBlockOfKind(pages[pi], kind)) { target = pi; break; }
        }
        if (target < 0)
        {
            StatusFile.Text = direction > 0
                ? $"No more {label} after this point."
                : $"No more {label} before this point.";
            return;
        }
        GoToPage(target);
        StatusFile.Text = $"{char.ToUpper(label[0]) + label.Substring(1)} on page {target + 1}";
    }

    private static bool PageHasBlockOfKind(ScanMaster.Core.Dom.Page page,
        ScanMaster.Core.Dom.BlockType kind)
    {
        foreach (var b in page.Blocks)
            if (b.BlockKind == kind) return true;
        return false;
    }

    private void GoToNamedTarget(string type, string value)
    {
        if (string.IsNullOrWhiteSpace(value)) { NavigateBy(type, +1); return; }
        switch (type?.ToLowerInvariant())
        {
            case "page":
                if (int.TryParse(value.Trim(), out var n))
                    GoToPage(Math.Max(0, n - 1));
                break;
            default:
                NavigateBy(type, +1); break;
        }
    }

        private void ShowFindReplace(bool replaceMode)
    {
        if (ActiveView is null) return;

        if (_findDlg is null || !_findDlg.IsVisible)
        {
            _findDlg = new FindReplaceDialog(ActiveView, replaceMode) { Owner = this };
            _findDlg.NavTypeChanged = t => { _navigationTarget = t; StatusFile.Text = "Browsing by: " + t; };
            _findDlg.GoToTarget    = GoToNamedTarget;
            _findDlg.GoToNext      = t => NavigateBy(t, +1);
            _findDlg.GoToPrev      = t => NavigateBy(t, -1);
            // Reset Browse-By target when the dialog closes so the next session
            // doesn't inherit a stale "Heading 1" / "Bookmark" / etc choice.
            // Defence in depth: NextPage/PrevPage already ignore the field, but
            // this keeps the StatusFile text and any future Browse-By feature
            // from being confused by leftover state.
            _findDlg.Closed += (_, __) =>
            {
                _navigationTarget = "Page";
            };
            _findDlg.Show();
        }
        else
        {
            _findDlg.SetReplaceMode(replaceMode);
            _findDlg.Activate();
        }
    }

    // -----------------------------------------------------------------
    // Word count
    // -----------------------------------------------------------------

    private async void ShowWordCount()
    {
        var model = ActiveModel;
        if (model is null) return;

        var prevStatus = StatusFile.Text;
        StatusFile.Text = "Counting words…";
        try
        {
            var dom = model.Dom;
            int words = await Task.Run(() => CountWords(dom));
            MessageBox.Show($"Words: {words:N0}", "Word Count",
                MessageBoxButton.OK, MessageBoxImage.Information);
        }
        finally
        {
            StatusFile.Text = prevStatus;
        }
    }

    private static readonly char[] _wordSeparators = { ' ', '\t', '\n', '\r' };
    private static int CountWords(Core.Dom.Document dom)
    {
        int words = 0;
        for (int pi = 0; pi < dom.Pages.Count; pi++)
            foreach (var block in dom.Pages[pi].Blocks)
                foreach (var run in block.Runs)
                    words += run.Text.Split(_wordSeparators,
                        StringSplitOptions.RemoveEmptyEntries).Length;
        return words;
    }

    // -----------------------------------------------------------------
    // Preferences
    // -----------------------------------------------------------------

    /// <summary>Reads prefs.log_level (falling back to the pre-v2.15.44
    /// prefs.debug_logging bool for an existing user who hasn't touched the
    /// new combo yet) and applies it to AppLogger.MinLevel.</summary>
    private void ApplyLogLevelFromPrefs()
    {
        var tag = _prefs.GetSetting("prefs.log_level")
            ?? (_prefs.GetSettingBool("prefs.debug_logging", false) ? "debug" : "info");
        AppLogger.MinLevel = AppLogger.LevelFromTag(tag);
    }

    private void ShowPreferences()
    {
        var dlg = new PreferencesDialog(_prefs, _speech) { Owner = this };
        if (dlg.ShowDialog() == true)
        {
            // Apply zoom
            var zoom = _prefs.GetSettingInt("prefs.default_zoom", 100);
            SetZoom(zoom);

            // Apply log level (PreferencesDialog.SaveSettings already applied
            // it directly, but re-derive from the persisted setting here too
            // as a belt-and-braces reapplication).
            ApplyLogLevelFromPrefs();

            // Spell-check language / as-you-type may have changed.
            ReloadSpellChecker();
            ApplyLiveSpellCheckToAllEditors();

            // Autocorrect enabled/disabled may have changed.
            ApplyAutocorrectToAllEditors();

            // Rebuild keyboard profile if changed
            var profileId = _prefs.GetActiveProfileId();
            if (_keyboard?.ActiveProfileId != profileId)
            {
                _keyboard ??= new KeyboardManager(_prefs, profileId);
                _keyboard.Reload(profileId);
                ApplyKeyboardBindings();
            }
        }
    }

    // -----------------------------------------------------------------
    // Scan
    // -----------------------------------------------------------------

    private void ScanDocument()
    {
        var defaults = new ScanDefaults(
            Driver:      _prefs.GetSetting("prefs.scan_driver")      ?? "wia-default",
            Dpi:         _prefs.GetSettingInt("prefs.scan_dpi",      300),
            ColorMode:   _prefs.GetSetting("prefs.scan_color_mode")  ?? "grayscale",
            ScanMode:    _prefs.GetSetting("prefs.scan_mode")        ?? "single",
            Background:  _prefs.GetSettingBool("prefs.scan_background",  false),
            ShowPreview: _prefs.GetSettingBool("prefs.scan_preview",     true),
            MaxAdfPages: _prefs.GetSettingInt("prefs.scan_max_adf_pages", 50),
            Operation:   _prefs.GetSetting("prefs.scan_operation")   ?? "scan-ocr",
            InsertPos:   _prefs.GetSetting("prefs.scan_insert_pos")  ?? "after",
            NewDocument: _prefs.GetSetting("prefs.scan_destination") == "new",
            OcrEngine:   _prefs.GetSetting("prefs.scan_ocr_engine")  ?? "windows",
            OcrLang:     _prefs.GetSetting("prefs.scan_ocr_lang")    ?? "en"
        );

        var dlg = new ScanDialog(defaults, _prefs, new ScanMaster.Core.Ai.OcrProofreader(_prefs)) { Owner = this };
        if (dlg.ShowDialog() != true) return;

        if (dlg.OperationType == "ocr")
        {
            OcrAllPages();
            return;
        }

        if (dlg.ScannedPages.Count == 0) return;

        if (dlg.NewDocument) NewDocument();

        for (int i = 0; i < dlg.ScannedPages.Count; i++)
        {
            var md   = dlg.PageMarkdowns[i];
            var alt  = dlg.PageImageAlts[i] is { Count: > 0 } alts ? string.Join(" ", alts).Trim() : null;
            var text = md ?? dlg.ScannedPages[i].OcrText;
            var pos  = dlg.NewDocument ? "end" : dlg.InsertPosition;
            InsertScannedPage(dlg.ScannedPages[i].ImageBytes, text, pos,
                isMarkdown: md is not null,
                imageAlt:   alt);
        }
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

    private void InsertScannedPage(byte[] imageBytes, string ocrText = "", string position = "end",
        bool isMarkdown = false, string? imageAlt = null)
    {
        var model = ActiveModel;
        if (model is null) return;

        var imgKey    = $"images/scan_{DateTime.UtcNow:yyyyMMddHHmmss}.png";
        var imageData = new Dictionary<string, byte[]>(model.Dom.ImageData) { [imgKey] = imageBytes };

        // Build page content. When Markdown is provided (layout-preserve mode), route
        // through MarkdownImporter so headings/lists/tables become real DOM blocks.
        // Otherwise fall back to one paragraph per line.
        var blocks = new List<DomBlock>();
        if (isMarkdown && !string.IsNullOrWhiteSpace(ocrText))
        {
            blocks.AddRange(ScanMaster.Core.Import.MarkdownImporter.ParseToBlocks(ocrText));
        }
        else if (!string.IsNullOrWhiteSpace(ocrText))
        {
            foreach (var line in ocrText.Split('\n'))
            {
                blocks.Add(new DomBlock
                {
                    Runs = new List<DomRun> { new DomRun { Text = line.TrimEnd() } }
                });
            }
        }

        var newPage = new DomPage
        {
            Number    = model.Dom.Pages.Count + 1,
            ImagePath = imgKey,
            ImageAlt  = string.IsNullOrWhiteSpace(imageAlt) ? null : imageAlt,
            Blocks    = blocks,
        };

        // Calculate insertion index from position
        var curIdx  = ActiveView?.CurrentPageIndex ?? (model.Dom.Pages.Count - 1);
        int insertAt = position switch
        {
            "before" => curIdx,
            "begin"  => 0,
            "after"  => curIdx + 1,
            _        => model.Dom.Pages.Count,   // "end" or default
        };
        insertAt = Math.Clamp(insertAt, 0, model.Dom.Pages.Count);

        var pages = new List<DomPage>(model.Dom.Pages);
        pages.Insert(insertAt, newPage);
        // Renumber pages
        for (int i = 0; i < pages.Count; i++)
            pages[i] = pages[i] with { Number = i + 1 };

        var updated = model.Dom with { Pages = pages, ImageData = imageData };
        model.ReplaceDocument(updated);
        model.MarkDirty();
        RefreshPageSidebar();
        ActiveView?.NavigateToPage(insertAt);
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

    /// <summary>Phase 6: ported to the native editor's own selection-formatting
    /// setters (added this pass -- SetSelectionFontFamily/FontSize/
    /// ForegroundColor/Strikethrough alongside the existing Bold/Italic/
    /// Underline). One real gap: FontDialog's constructor takes a WPF Run to
    /// pre-fill the dialog with the selection's CURRENT font/size/color --
    /// there's no cheap way to build one from the native editor's TOM state,
    /// so the dialog opens with its defaults instead of the selection's
    /// actual current formatting. Flagged, not silently wrong (every field
    /// the user actually sets is still applied correctly).</summary>
    private void ShowFontDialog()
    {
        var editor = ActiveView?.NativeEditor;
        if (editor is null) return;
        var dlg = new FontDialog(null) { Owner = this };
        if (dlg.ShowDialog() != true) return;

        var (selStart, selEnd) = editor.DebugGetSelection();
        if (selStart >= selEnd) return;

        if (dlg.Bold       is not null) editor.SetSelectionBold(dlg.Bold.Value);
        if (dlg.Italic     is not null) editor.SetSelectionItalic(dlg.Italic.Value);
        if (dlg.FontFace   is not null) editor.SetSelectionFontFamily(dlg.FontFace);
        if (dlg.FontSizeHp is not null) editor.SetSelectionFontSize((float)(dlg.FontSizeHp.Value / 2.0));
        if (dlg.Colour     is not null && ParseBrush(dlg.Colour) is System.Windows.Media.SolidColorBrush b)
            editor.SetSelectionForegroundColor((b.Color.R << 16) | (b.Color.G << 8) | b.Color.B);
        if (dlg.Underline == true) editor.SetSelectionUnderline(true);
        if (dlg.Strikethrough == true) editor.SetSelectionStrikethrough(true);
    }

    /// <summary>Phase 6: alignment + indent/spacing all ported to the native
    /// editor (SetSelectionAlignment from Phase 2; SetSelectionLeftIndent/
    /// SpaceBefore/SpaceAfter added this pass). dlg.IndentLeft/SpaceBefore/
    /// SpaceAfter are already in twips -- confirmed from the old WPF code's
    /// own conversion (`/ 15.0` to get DIPs, and 1 twip = 1/15 DIP at 96
    /// DPI), so no unit conversion is needed going into the twips-based
    /// native setters. ParagraphDialog opens with its defaults rather than
    /// the caret paragraph's real current values -- same "dialog can't be
    /// pre-filled from native state yet" gap as ShowFontDialog.</summary>
    private void ShowParagraphDialog()
    {
        var editor = ActiveView?.NativeEditor;
        if (editor is null) return;
        var dlg = new ParagraphDialog(null) { Owner = this };
        if (dlg.ShowDialog() != true) return;

        editor.SetSelectionAlignment(dlg.Alignment switch
        {
            "center"  => "center",
            "right"   => "right",
            "justify" => "justify",
            _         => "left",
        });
        if (dlg.IndentLeft  > 0) editor.SetSelectionLeftIndent(dlg.IndentLeft);
        if (dlg.SpaceBefore > 0) editor.SetSelectionSpaceBefore(dlg.SpaceBefore);
        if (dlg.SpaceAfter  > 0) editor.SetSelectionSpaceAfter(dlg.SpaceAfter);
    }

    private void ShowSymbolDialog()
    {
        var editor = ActiveView?.NativeEditor;
        if (editor is null) return;
        var dlg = new SymbolDialog { Owner = this };
        if (dlg.ShowDialog() != true || string.IsNullOrEmpty(dlg.SelectedChar)) return;
        editor.InsertTextAtCaret(dlg.SelectedChar);
    }

    /// <summary>Phase 6 (Tier 2): SpellCheckDialog rewritten against the
    /// native editor's own character-offset API -- see that dialog's own
    /// class-level doc comment for the full explanation.</summary>
    private void ShowSpellCheck()
    {
        var editor = ActiveView?.NativeEditor;
        if (editor is null) return;
        if (!_spellChecker.Available)
        {
            MessageBox.Show(
                $"Spell-check dictionary for '{_spellChecker.Language}' was not found.\n\n" +
                $"Expected under:\n{SpellChecker.DefaultDictionaryRoot}\\{_spellChecker.Language}\\\n\n" +
                "Install the matching .aff/.dic files, or choose a different spell-check language " +
                "in Preferences ▸ Spelling.",
                "Spell Check", MessageBoxButton.OK, MessageBoxImage.Information);
            return;
        }
        var dlg = new SpellCheckDialog(editor, _spellChecker, _speech, _prefs) { Owner = this };
        dlg.Show();
    }

    /// <summary>(Re)builds the spell checker from the saved spell-check language
    /// (prefs.spell_lang, default "en"). Called at startup and after Preferences change.</summary>
    private void ReloadSpellChecker()
    {
        var lang = _prefs.GetSetting("prefs.spell_lang") ?? "en";
        _spellChecker = new SpellChecker(lang);
    }

    /// <summary>Applies the live (as-you-type) spell-check setting + language to every
    /// open editor. Driven by prefs.spell_as_you_type and prefs.spell_lang.</summary>
    private void ApplyLiveSpellCheckToAllEditors()
    {
        var on    = _prefs.GetSettingBool("prefs.spell_as_you_type", false);
        var bcp47 = ScanMaster.Core.Lang.LangTags.ToBcp47(_prefs.GetSetting("prefs.spell_lang") ?? "en");
        foreach (var obj in DocumentTabs.Items)
            if (obj is TabItem { Content: DocumentView dv })
            {
                dv.Editor.SetLiveSpellCheck(on, bcp47);
                dv.NativeEditor.SetLiveSpellCheck(on);
            }
    }

    /// <summary>Phase 6: wires AutocorrectManager's rules into the native
    /// editor. Unlike the old editor (which re-checks the "autocorrect
    /// enabled" preference live on every keystroke in Editor_KeyDown --
    /// AutocorrectManager.CheckAndApply is called from there directly),
    /// ScanMasterRichEditBox's own TranslateAcceleratorCore triggers
    /// ApplyAutocorrectIfMatch automatically whenever its AutocorrectRules
    /// property is set and non-empty -- so "disabled" is represented by
    /// setting AutocorrectRules to null rather than by a per-keystroke
    /// check. _autocorrect.Rules is the SAME live Dictionary instance
    /// AutocorrectManager mutates in place (AddRule/RemoveRule/ReloadRules
    /// all write into it directly), so assigning the reference once per tab
    /// keeps it in sync automatically -- no need to re-assign after the
    /// Autocorrect dialog adds/removes entries, only when the enabled
    /// toggle itself changes (Preferences).</summary>
    private void ApplyAutocorrectToAllEditors()
    {
        var enabled = _prefs.GetSettingBool("prefs.autocorrect_enabled", true);
        foreach (var obj in DocumentTabs.Items)
            if (obj is TabItem { Content: DocumentView dv })
                dv.NativeEditor.AutocorrectRules = enabled ? _autocorrect.Rules : null;
    }

    private void ShowAutocorrect(string? initialTrigger = null)
    {
        var dlg = new Dialogs.AutocorrectDialog(_prefs, _autocorrect, initialTrigger) { Owner = this };
        dlg.ShowDialog();
    }

    /// <summary>Ctrl+Space handler: opens the Autocorrect dialog pre-populated
    /// with the word at the caret so the user can type the replacement and
    /// press Enter. Selection wins over caret-word if there's a range
    /// selected. Falls back to the standard Autocorrect dialog with no
    /// pre-filled trigger when there's no editor / no word.</summary>
    private void AddAutocorrectFromCaret()
    {
        var editor = ActiveView?.NativeEditor;
        string? trigger = null;
        if (editor is not null)
        {
            var (selStart, selEnd) = editor.DebugGetSelection();
            trigger = selStart < selEnd
                ? editor.GetTextRange(selStart, selEnd).Trim()
                : editor.GetWordAt(selStart)?.Text;
        }
        ShowAutocorrect(string.IsNullOrWhiteSpace(trigger) ? null : trigger);
    }

    // Builds a fresh context menu for an editor: standard edit commands, AutoCorrect
    // entries, and the SAPI Tags submenu. A new instance is required per editor — a
    // single ContextMenu can't be shared across multiple tab editors. Opens on
    // right-click and on Shift+F10 / the Apps key (WPF handles both for ContextMenu).
    private System.Windows.Controls.ContextMenu BuildEditorContextMenu(ScanMasterRichTextBox editor)
    {
        var menu = new System.Windows.Controls.ContextMenu();
        AutomationProperties.SetName(menu, "Editor context menu");

        // Standard editing items. We *do not* use `Command = ApplicationCommands.X`
        // because WPF then sets `IsEnabled = false` whenever CanExecute is
        // false, and NVDA's menu navigation in some configurations skips
        // disabled items entirely — users reported Cut/Copy/Paste being
        // silently unreachable when there was nothing to act on. Instead
        // we keep every item enabled, use Click handlers that probe the
        // underlying RoutedCommand for safety, and let the keyboard
        // shortcuts (Ctrl+X/C/V, Ctrl+Z/Y, Ctrl+A) provide the no-op
        // behaviour for the "nothing to act on" case.
        MenuItem StdEdit(string header, RoutedUICommand command, string name)
        {
            var mi = new MenuItem { Header = header, IsEnabled = true };
            AutomationProperties.SetName(mi, name);
            mi.Click += (_, _) =>
            {
                if (command.CanExecute(null, editor))
                    command.Execute(null, editor);
            };
            return mi;
        }
        MenuItem Action(string header, RoutedEventHandler onClick, string name)
        {
            var mi = new MenuItem { Header = header };
            mi.Click += onClick;
            AutomationProperties.SetName(mi, name);
            return mi;
        }

        menu.Items.Add(StdEdit("_Undo",       ApplicationCommands.Undo,      "Undo"));
        menu.Items.Add(StdEdit("_Redo",       ApplicationCommands.Redo,      "Redo"));
        menu.Items.Add(new Separator());
        menu.Items.Add(StdEdit("Cu_t",        ApplicationCommands.Cut,       "Cut"));
        menu.Items.Add(StdEdit("_Copy",       ApplicationCommands.Copy,      "Copy"));
        menu.Items.Add(StdEdit("_Paste",      ApplicationCommands.Paste,     "Paste"));
        menu.Items.Add(StdEdit("Select _All", ApplicationCommands.SelectAll, "Select all"));
        menu.Items.Add(new Separator());

        var addSel = Action("_Add selection to AutoCorrect…",
            (_, _) => ShowAutocorrect(editor.Selection?.Text?.Trim() is { Length: > 0 } s ? s : null),
            "Add selection to AutoCorrect");
        menu.Items.Add(addSel);
        menu.Items.Add(Action("AutoCorrect _Options…", (_, _) => ShowAutocorrect(), "AutoCorrect options"));
        menu.Items.Add(new Separator());

        // Styles submenu - lists every style in the active document.
        // We capture the editor selection on menu open so it survives the
        // right-click + menu navigation; we restore the captured range
        // before applying the style.
        var stylesSub = new MenuItem { Header = "St_yles" };
        AutomationProperties.SetName(stylesSub, "Styles submenu");
        // WPF needs at least one item for the submenu indicator to show and for
        // SubmenuOpened to fire reliably.
        stylesSub.Items.Add(new MenuItem { Header = "(Loading…)", IsEnabled = false });

        // Captured at ContextMenuOpening time, well before any caret motion
        // a sub-menu click could cause.
        TextPointer? selStart = null;
        TextPointer? selEnd = null;
        editor.ContextMenuOpening += (_, _) =>
        {
            try
            {
                if (editor.Selection is { IsEmpty: false } sel)
                {
                    selStart = sel.Start;
                    selEnd   = sel.End;
                }
                else { selStart = selEnd = editor.CaretPosition; }
            }
            catch { selStart = selEnd = null; }
        };

        stylesSub.SubmenuOpened += (_, _) =>
        {
            stylesSub.Items.Clear();
            var model = ActiveModel;
            if (model is null) { stylesSub.Items.Add(new MenuItem { Header = "(No document)", IsEnabled = false }); return; }
            var names = model.Dom.Styles.Keys
                .OrderBy(k => k, StringComparer.OrdinalIgnoreCase)
                .ToList();
            if (names.Count == 0)
            {
                stylesSub.Items.Add(new MenuItem { Header = "(No styles)", IsEnabled = false });
                return;
            }
            foreach (var name in names)
            {
                var captured = name;
                var mi = new MenuItem { Header = name };
                AutomationProperties.SetName(mi, "Apply style " + name);
                if (_keyboard is not null)
                    mi.InputGestureText = ChordToDisplay(_keyboard.GetChord("style." + name));
                mi.Click += (_, _) =>
                {
                    // Defer until after the menu has fully closed and focus has
                    // returned to the editor.
                    editor.Dispatcher.BeginInvoke(new Action(() =>
                    {
                        try
                        {
                            editor.Focus();
                            if (selStart is not null && selEnd is not null)
                                editor.Selection.Select(selStart, selEnd);
                        }
                        catch { }
                        ApplyNamedStyle(captured);
                    }), System.Windows.Threading.DispatcherPriority.Input);
                };
                stylesSub.Items.Add(mi);
            }
        };
        menu.Items.Add(stylesSub);
        menu.Items.Add(new Separator());

        var sapi = new MenuItem { Header = "S_API Tags" };
        AutomationProperties.SetName(sapi, "SAPI tags submenu");
        sapi.Items.Add(Action("_Voice…",     SapiVoice_Click,    "Insert SAPI voice tag"));
        sapi.Items.Add(Action("_Rate…",      SapiRate_Click,     "Insert SAPI rate tag"));
        sapi.Items.Add(Action("V_olume…",    SapiVolume_Click,   "Insert SAPI volume tag"));
        sapi.Items.Add(Action("_Pitch…",     SapiPitch_Click,    "Insert SAPI pitch tag"));
        sapi.Items.Add(Action("_Silence…",   SapiSilence_Click,  "Insert SAPI silence tag"));
        sapi.Items.Add(Action("_Emphasis…",  SapiEmphasis_Click, "Insert SAPI emphasis tag"));
        sapi.Items.Add(Action("Spell _Out…", SapiSpell_Click,    "Insert SAPI spell-out tag"));
        sapi.Items.Add(new Separator());
        sapi.Items.Add(Action("Rate (_Absolute)…",   SapiRateAbs_Click,   "Insert SAPI absolute rate tag"));
        sapi.Items.Add(Action("Pitch (Absolu_te)…",  SapiPitchAbs_Click,  "Insert SAPI absolute pitch tag"));
        sapi.Items.Add(Action("Vo_lume (Relative)…", SapiVolumeRel_Click, "Insert SAPI relative volume tag"));
        menu.Items.Add(sapi);

        // Phase 6 (Tier 2): "Describe Image with AI" removed from THIS
        // (old-editor) context menu -- this menu never actually opens for
        // real users any more (the old editor is permanently hidden/
        // unfocused since the continuous-view migration), and the feature
        // now lives on the native editor via the Format menu's
        // DescribeImageCommand instead. Enable "Add selection" only when
        // there is a selection at open time.
        menu.Opened += (_, _) =>
        {
            addSel.IsEnabled = editor.Selection?.IsEmpty == false;
        };

        // Inject Word-style spelling suggestions (with offline meanings) at the top
        // each time the menu opens over a misspelled word.
        editor.ContextMenuOpening += (_, args) => InjectSpellingSuggestions(editor, menu, args);

        return menu;
    }

    // Phase 6: native-editor context menu. Deliberately smaller than
    // BuildEditorContextMenu -- SAPI tag insertion (InsertSapiTag) and
    // Describe-Image-with-AI both reach into WPF TextPointer/Run APIs
    // (CaretPosition.InsertTextInRun, Image element lookup) with no RichEdit
    // equivalent built yet, so they're left off rather than faked. Standard
    // edit commands, AutoCorrect, Styles, and spelling/thesaurus suggestions
    // all have real native-editor backing and are included.
    private System.Windows.Controls.ContextMenu BuildNativeEditorContextMenu(Editor.RichEdit.ScanMasterRichEditBox editor)
    {
        var menu = new System.Windows.Controls.ContextMenu();
        AutomationProperties.SetName(menu, "Editor context menu");

        MenuItem NativeAction(string header, Action onClick, string name)
        {
            var mi = new MenuItem { Header = header };
            mi.Click += (_, _) => onClick();
            AutomationProperties.SetName(mi, name);
            return mi;
        }

        menu.Items.Add(NativeAction("_Undo",       () => editor.Undo(),      "Undo"));
        menu.Items.Add(NativeAction("_Redo",       () => editor.Redo(),      "Redo"));
        menu.Items.Add(new Separator());
        menu.Items.Add(NativeAction("Cu_t",        () => editor.Cut(),       "Cut"));
        menu.Items.Add(NativeAction("_Copy",       () => editor.Copy(),      "Copy"));
        menu.Items.Add(NativeAction("_Paste",      () => editor.Paste(),     "Paste"));
        menu.Items.Add(NativeAction("Select _All", () => editor.SelectAll(), "Select all"));
        menu.Items.Add(new Separator());

        var addSel = NativeAction("_Add selection to AutoCorrect…",
            () => ShowAutocorrect(editor.GetSelectedText().Trim() is { Length: > 0 } s ? s : null),
            "Add selection to AutoCorrect");
        menu.Items.Add(addSel);
        menu.Items.Add(NativeAction("AutoCorrect _Options…", () => ShowAutocorrect(), "AutoCorrect options"));
        menu.Items.Add(new Separator());

        // Styles submenu -- reuses ApplyNamedStyle, which already branches on
        // ActiveView.IsContinuous to target the right editor (Phase 6).
        var stylesSub = new MenuItem { Header = "St_yles" };
        AutomationProperties.SetName(stylesSub, "Styles submenu");
        stylesSub.Items.Add(new MenuItem { Header = "(Loading…)", IsEnabled = false });
        stylesSub.SubmenuOpened += (_, _) =>
        {
            stylesSub.Items.Clear();
            var model = ActiveModel;
            if (model is null) { stylesSub.Items.Add(new MenuItem { Header = "(No document)", IsEnabled = false }); return; }
            var names = model.Dom.Styles.Keys
                .OrderBy(k => k, StringComparer.OrdinalIgnoreCase)
                .ToList();
            if (names.Count == 0)
            {
                stylesSub.Items.Add(new MenuItem { Header = "(No styles)", IsEnabled = false });
                return;
            }
            foreach (var name in names)
            {
                var captured = name;
                var mi = new MenuItem { Header = name };
                AutomationProperties.SetName(mi, "Apply style " + name);
                if (_keyboard is not null)
                    mi.InputGestureText = ChordToDisplay(_keyboard.GetChord("style." + name));
                mi.Click += (_, _) =>
                {
                    editor.Dispatcher.BeginInvoke(new Action(() =>
                    {
                        try { editor.Focus(); } catch { }
                        ApplyNamedStyle(captured);
                    }), System.Windows.Threading.DispatcherPriority.Input);
                };
                stylesSub.Items.Add(mi);
            }
        };
        menu.Items.Add(stylesSub);
        menu.Items.Add(new Separator());

        // Image context menu — Describe with AI (Tier 2, was deferred at the
        // context-menu pass; now built via GetImageAtCaret's caret-position
        // check, the same primitive the Format-menu command uses). Visible
        // only when the caret/right-click point is on an embedded image.
        var imageSep = new Separator { Tag = "image-sep" };
        menu.Items.Add(imageSep);
        var describeImg = NativeAction("Describe _Image with AI…",
            () => DescribeImageAtCaret(editor, editor.ContextMenuCharIndex),
            "Describe image with AI and update alt text");
        describeImg.Tag = "image-describe";
        menu.Items.Add(describeImg);

        menu.Opened += (_, _) =>
        {
            addSel.IsEnabled = editor.GetSelectedText().Length > 0;

            // The right-click point is resolved via ContextMenuCharIndex
            // (same mechanism the spelling-suggestion section uses) so this
            // targets the actually-clicked image, not just wherever the
            // caret happened to be left from the last edit.
            bool onImage = editor.GetImageAt(editor.ContextMenuCharIndex) is not null;
            describeImg.Visibility = onImage ? Visibility.Visible : Visibility.Collapsed;
            imageSep.Visibility    = onImage ? Visibility.Visible : Visibility.Collapsed;
        };

        // Inject Word-style spelling suggestions + Synonyms/Antonyms at the
        // word under the right-click point (or caret for Shift+F10/Apps key),
        // resolved via editor.ContextMenuCharIndex -- the native equivalent
        // of the old editor's ContextMenuOpening + args.CursorLeft/Top.
        editor.ContextMenuOpening += (_, _) => InjectNativeSpellingSuggestions(editor, menu);

        return menu;
    }

    /// <summary>Native-editor equivalent of InjectSpellingSuggestions.
    /// RichEdit itself can't report which words it considers misspelled
    /// (Phase 2's documented limitation), so "misspelled" here is decided by
    /// the app's own offline Hunspell checker (_spellChecker) instead of a
    /// native error object -- functionally the same check SpellCheckDialog
    /// already uses elsewhere.</summary>
    private void InjectNativeSpellingSuggestions(Editor.RichEdit.ScanMasterRichEditBox editor,
        System.Windows.Controls.ContextMenu menu)
    {
        for (int i = menu.Items.Count - 1; i >= 0; i--)
            if (menu.Items[i] is FrameworkElement fe && (fe.Tag as string) == SpellDynamicTag)
                menu.Items.RemoveAt(i);

        var wordInfo = editor.GetWordAt(editor.ContextMenuCharIndex);
        if (wordInfo is null) return;
        var (wordStart, wordEnd, word) = wordInfo.Value;

        int insert = 0;

        // ── 1. Spelling suggestions for a misspelled word ──────────────────
        if (_spellChecker.Available && !_nativeSpellIgnoreWords.Contains(word) && !_spellChecker.Check(word))
        {
            var suggestions = _spellChecker.Suggest(word);
            if (suggestions.Count == 0)
            {
                var none = new MenuItem { Header = "(No spelling suggestions)", IsEnabled = false, Tag = SpellDynamicTag };
                AutomationProperties.SetName(none, "No spelling suggestions");
                menu.Items.Insert(insert++, none);
            }
            else
            {
                foreach (var s in suggestions)
                {
                    var meaning = _definitions.ShortMeaning(s);
                    var mi = new MenuItem
                    {
                        Header = meaning is null ? s : $"{s}  —  {meaning}",
                        Tag    = SpellDynamicTag,
                    };
                    AutomationProperties.SetName(mi, meaning is null ? s : $"{s}, {meaning}");
                    var choice = s;
                    mi.Click += (_, _) => editor.ReplaceRange(wordStart, wordEnd, choice);
                    menu.Items.Insert(insert++, mi);
                }
            }

            var ignoreAll = new MenuItem { Header = "_Ignore All", Tag = SpellDynamicTag };
            AutomationProperties.SetName(ignoreAll, "Ignore all");
            var ignoreWord = word;
            ignoreAll.Click += (_, _) => _nativeSpellIgnoreWords.Add(ignoreWord);
            menu.Items.Insert(insert++, ignoreAll);

            menu.Items.Insert(insert++, new Separator { Tag = SpellDynamicTag });
        }

        // ── 2. Thesaurus (Synonyms / Antonyms) for the word at cursor ──────
        if (_wordNet.Available)
        {
            var entry = _wordNet.Lookup(word);
            if (entry is not null)
            {
                insert = AddThesaurusSubmenuNative(menu, insert, "Synony_ms",
                    entry.Senses.SelectMany(s => s.Synonyms)
                                .Where(w => !string.Equals(w, word, StringComparison.OrdinalIgnoreCase)),
                    wordStart, wordEnd, editor);
                insert = AddThesaurusSubmenuNative(menu, insert, "Anton_yms",
                    entry.Senses.SelectMany(s => s.Antonyms),
                    wordStart, wordEnd, editor);

                var thesaurusLauncher = new MenuItem { Header = $"_Thesaurus for \"{word}\"…", Tag = SpellDynamicTag };
                AutomationProperties.SetName(thesaurusLauncher, $"Open Thesaurus for {word}");
                var lookupWord = word;
                thesaurusLauncher.Click += (_, _) =>
                    Dialogs.DictionaryDialog.Show(this, lookupWord, onInsert: InsertWordAtCaret, prefs: _prefs);
                menu.Items.Insert(insert++, thesaurusLauncher);

                menu.Items.Insert(insert, new Separator { Tag = SpellDynamicTag });
            }
        }
    }

    private int AddThesaurusSubmenuNative(System.Windows.Controls.ContextMenu menu,
        int insertAt, string header, IEnumerable<string> candidates,
        int wordStart, int wordEnd, Editor.RichEdit.ScanMasterRichEditBox editor)
    {
        var seen = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
        var items = new List<string>();
        foreach (var raw in candidates)
        {
            var clean = raw.Replace('_', ' ').Trim();
            if (clean.Length == 0) continue;
            if (seen.Add(clean)) items.Add(clean);
            if (items.Count >= 15) break;
        }
        if (items.Count == 0) return insertAt;

        var sub = new MenuItem { Header = header, Tag = SpellDynamicTag };
        AutomationProperties.SetName(sub,
            $"{header.Replace("_", "")}, {items.Count} item{(items.Count == 1 ? "" : "s")}");
        foreach (var word in items)
        {
            var mi = new MenuItem { Header = word };
            AutomationProperties.SetName(mi, word);
            var replacement = word;
            mi.Click += (_, _) =>
            {
                editor.ReplaceRange(wordStart, wordEnd, replacement);
                editor.Focus();
            };
            sub.Items.Add(mi);
        }
        menu.Items.Insert(insertAt, sub);
        return insertAt + 1;
    }

    private const string SpellDynamicTag = "__spellDynamic__";

    /// <summary>Rebuilds the dynamic spelling + thesaurus section of an editor's
    /// context menu based on the word at the right-click point (or the caret
    /// for the Apps key / Shift+F10). Two sections are surfaced:
    /// <list type="bullet">
    /// <item>If the word is misspelled (WPF's native spelling error matches the
    /// on-screen squiggle): Hunspell suggestions, each annotated with the
    /// WordNet "short meaning"; plus an Ignore-All entry.</item>
    /// <item>If WordNet has an entry for the word at the cursor (whether or
    /// not it's misspelled): a Synonyms submenu and an Antonyms submenu — up
    /// to 15 each — that replace the word on click, plus a Thesaurus… launcher
    /// that opens the full Dictionary dialog for richer browsing.</item>
    /// </list></summary>
    private void InjectSpellingSuggestions(ScanMasterRichTextBox editor,
        System.Windows.Controls.ContextMenu menu, ContextMenuEventArgs args)
    {
        // Remove any spelling / thesaurus items added on a previous open.
        for (int i = menu.Items.Count - 1; i >= 0; i--)
            if (menu.Items[i] is FrameworkElement fe && (fe.Tag as string) == SpellDynamicTag)
                menu.Items.RemoveAt(i);

        // Resolve the target text position: mouse point for right-click, caret for keyboard.
        TextPointer? pos = null;
        if (args.CursorLeft >= 0 && args.CursorTop >= 0)
            pos = editor.GetPositionFromPoint(new Point(args.CursorLeft, args.CursorTop), true);
        pos ??= editor.CaretPosition;
        if (pos is null) return;

        int insert = 0;

        // ── 1. Spelling suggestions for a misspelled word ──────────────────
        var error = editor.GetSpellingError(pos)
                    ?? (pos.GetNextContextPosition(LogicalDirection.Backward) is { } p2
                        ? editor.GetSpellingError(p2) : null);
        if (error is not null)
        {
            var suggestions = error.Suggestions.ToList();
            if (suggestions.Count == 0)
            {
                var none = new MenuItem { Header = "(No spelling suggestions)", IsEnabled = false, Tag = SpellDynamicTag };
                AutomationProperties.SetName(none, "No spelling suggestions");
                menu.Items.Insert(insert++, none);
            }
            else
            {
                foreach (var s in suggestions)
                {
                    var meaning = _definitions.ShortMeaning(s);
                    var mi = new MenuItem
                    {
                        Header = meaning is null ? s : $"{s}  —  {meaning}",
                        Tag    = SpellDynamicTag,
                    };
                    AutomationProperties.SetName(mi, meaning is null ? s : $"{s}, {meaning}");
                    var choice = s;
                    mi.Click += (_, _) => error.Correct(choice);
                    menu.Items.Insert(insert++, mi);
                }
            }

            var ignoreAll = new MenuItem
            {
                Header = "_Ignore All",
                Command = EditingCommands.IgnoreSpellingError,
                CommandTarget = editor,
                Tag = SpellDynamicTag,
            };
            AutomationProperties.SetName(ignoreAll, "Ignore all");
            menu.Items.Insert(insert++, ignoreAll);

            menu.Items.Insert(insert++, new Separator { Tag = SpellDynamicTag });
        }

        // ── 2. Thesaurus (Synonyms / Antonyms) for the word at cursor ──────
        // Runs whether or not the word is misspelled — useful for picking an
        // alternative phrasing on a perfectly-spelled word. Capped at 15 per
        // list so the submenu stays scannable; the full set is in the
        // Thesaurus… dialog item below.
        if (_wordNet.Available)
        {
            var range = GetWordRangeAt(pos);
            if (range is not null && !string.IsNullOrWhiteSpace(range.Text))
            {
                var wordRange = range;
                var word = wordRange.Text;
                var entry = _wordNet.Lookup(word);
                if (entry is not null)
                {
                    insert = AddThesaurusSubmenu(menu, insert, "Synony_ms",
                        entry.Senses.SelectMany(s => s.Synonyms)
                                    .Where(w => !string.Equals(w, word, StringComparison.OrdinalIgnoreCase)),
                        wordRange, editor);
                    insert = AddThesaurusSubmenu(menu, insert, "Anton_yms",
                        entry.Senses.SelectMany(s => s.Antonyms),
                        wordRange, editor);

                    var thesaurusLauncher = new MenuItem
                    {
                        Header = $"_Thesaurus for \"{word}\"…",
                        Tag    = SpellDynamicTag,
                    };
                    AutomationProperties.SetName(thesaurusLauncher,
                        $"Open Thesaurus for {word}");
                    var lookupWord = word;
                    thesaurusLauncher.Click += (_, _) =>
                        Dialogs.DictionaryDialog.Show(this, lookupWord, onInsert: InsertWordAtCaret, prefs: _prefs);
                    menu.Items.Insert(insert++, thesaurusLauncher);

                    menu.Items.Insert(insert, new Separator { Tag = SpellDynamicTag });
                }
            }
        }
    }

    /// <summary>Builds a synonyms / antonyms submenu (capped at 15 entries,
    /// deduplicated case-insensitively, underscores replaced with spaces for
    /// readability) and inserts it at the given position. Returns the next
    /// insert index. Returns the original index unchanged when there are no
    /// candidate words — avoids an empty "Synonyms" submenu cluttering the
    /// menu.</summary>
    private int AddThesaurusSubmenu(System.Windows.Controls.ContextMenu menu,
        int insertAt, string header, IEnumerable<string> candidates,
        TextRange wordRange, ScanMasterRichTextBox editor)
    {
        var seen = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
        var items = new List<string>();
        foreach (var raw in candidates)
        {
            var clean = raw.Replace('_', ' ').Trim();
            if (clean.Length == 0) continue;
            if (seen.Add(clean)) items.Add(clean);
            if (items.Count >= 15) break;
        }
        if (items.Count == 0) return insertAt;

        var sub = new MenuItem { Header = header, Tag = SpellDynamicTag };
        AutomationProperties.SetName(sub,
            $"{header.Replace("_", "")}, {items.Count} item{(items.Count == 1 ? "" : "s")}");
        foreach (var word in items)
        {
            var mi = new MenuItem { Header = word };
            AutomationProperties.SetName(mi, word);
            var replacement = word;
            mi.Click += (_, _) =>
            {
                wordRange.Text = replacement;
                editor.Focus();
            };
            sub.Items.Add(mi);
        }
        menu.Items.Insert(insertAt, sub);
        return insertAt + 1;
    }

    /// <summary>Returns the TextRange covering the word that contains
    /// <paramref name="pos"/>, or null when the position isn't inside a word.
    /// Word characters are letters, digits, apostrophe, and hyphen — matching
    /// what users expect (so "don't" and "well-known" are single words).</summary>
    private static TextRange? GetWordRangeAt(TextPointer pos)
    {
        static bool IsWordChar(char c)
            => char.IsLetterOrDigit(c) || c == '\'' || c == '-' || c == '’';

        // Walk left to find word start. Step one character at a time using
        // forward-direction text reads (the TextRange between adjacent
        // pointers carries the visible character).
        var start = pos;
        while (true)
        {
            var prev = start.GetPositionAtOffset(-1, LogicalDirection.Backward);
            if (prev is null) break;
            var ch = new TextRange(prev, start).Text;
            if (ch.Length == 0 || !IsWordChar(ch[0])) break;
            start = prev;
        }

        var end = pos;
        while (true)
        {
            var next = end.GetPositionAtOffset(1, LogicalDirection.Forward);
            if (next is null) break;
            var ch = new TextRange(end, next).Text;
            if (ch.Length == 0 || !IsWordChar(ch[0])) break;
            end = next;
        }

        if (start.CompareTo(end) >= 0) return null;
        var range = new TextRange(start, end);
        return string.IsNullOrWhiteSpace(range.Text) ? null : range;
    }

    private void ShowSpeechSettings()
    {
        // Pass the active document's style names so a speech profile can be made per style.
        var styleNames = ActiveModel?.Dom.Styles.Keys;
        var dlg = new SpeechSettingsDialog(_prefs, _speech, styleNames) { Owner = this };
        if (dlg.ShowDialog() == true)
        {
            // SpeechSettingsDialog persists prefs.speech_rate on the SAPI scale.
            _speechRate   = Math.Clamp(_prefs.GetSettingInt("prefs.speech_rate", 0), -10, 10);
            _speechVolume = _prefs.GetSettingInt("prefs.speech_volume", 100);
            UpdateSpeechStatus();
        }
    }

    // -----------------------------------------------------------------
    // Audio export
    // -----------------------------------------------------------------

    private void SaveAsAudio()
    {
        var model = ActiveModel;
        if (model is null) return;

        // Flush the current page into the DOM so the export sees the latest edits.
        if (ActiveView is { } v) FlushActiveEditorToDom(model, v);

        var dlg = new AudioExportDialog(_speech, _prefs) { Owner = this };
        if (dlg.ShowDialog() != true || dlg.Result is null) return;
        var opt = dlg.Result;

        string baseName = string.IsNullOrWhiteSpace(model.Title) ? "audiobook" : model.Title;

        // Choose the output location.
        if (opt.SplitMode is ScanMaster.Core.Audio.AudioSplitMode.SeparateFilesByHeading
                          or ScanMaster.Core.Audio.AudioSplitMode.SeparateFilesByPageCount)
        {
            var folder = new OpenFolderDialog { Title = "Choose output folder for chapter files" };
            if (folder.ShowDialog(this) != true) return;
            opt = opt with { OutputDirectory = folder.FolderName, BaseName = baseName };
        }
        else
        {
            var ext = ScanMaster.Core.Audio.AudioFormatInfo.Extension(opt.Format);
            var save = new SaveFileDialog
            {
                Title      = "Save as Audio",
                FileName   = baseName + ext,
                DefaultExt = ext,
                Filter     = $"{opt.Format} audio (*{ext})|*{ext}|All files (*.*)|*.*",
            };
            if (save.ShowDialog(this) != true) return;
            opt = opt with { OutputPath = save.FileName, BaseName = baseName };
        }

        RunAudioExport(model.Dom, opt);
    }

    private async void RunAudioExport(ScanMaster.Core.Dom.Document doc,
        ScanMaster.Core.Audio.AudioExportOptions opt)
    {
        var resolver = AudioExportSupport.BuildResolver(opt, _prefs);
        var cts = new CancellationTokenSource();
        StatusFile.Text = "Exporting audio…";

        try
        {
            await Task.Run(() =>
            {
                // ProcessPriorityScope's IDisposable contract guarantees the
                // original priority is restored on every exit path — including
                // unhandled exceptions and scheduling failures that the older
                // explicit try/finally could miss.
                var tuning = ScanMaster.Core.Audio.PriorityTuning.Resolve(opt.Priority);
                using var _priorityScope = ScanMaster.Core.Audio.ProcessPriorityScope.Apply(tuning);

                var exporter = new ScanMaster.Core.Audio.AudioExporter();
                var progress = new Progress<ScanMaster.Core.Audio.AudioExportProgress>(p =>
                    Dispatcher.Invoke(() =>
                        StatusFile.Text = $"Audio: {p.Stage} ({p.Current}/{p.Total})"));
                exporter.Export(doc, opt, resolver, progress, cts.Token);
            }, cts.Token);

            StatusFile.Text = "Audio export complete.";
        }
        catch (Exception ex)
        {
            AppLogger.Error("Audio", "Export failed: {0}", ex.Message);
            StatusFile.Text = "Audio export failed.";
            MessageBox.Show(this, $"Audio export failed:\n{ex.Message}", "Audio Export",
                MessageBoxButton.OK, MessageBoxImage.Error);
        }
        finally
        {
            cts.Dispose();
        }
    }

    private void BatchConvertAudio()
    {
        var dlg = new BatchAudioDialog(_speech, _prefs) { Owner = this };
        dlg.ShowDialog();
    }

    private void PrintDocument()
    {
        var model = ActiveModel;
        if (model is null) return;
        try
        {
            DocumentPrinter.Print(model.Dom, model.Title,
                Application.Current.Resources.MergedDictionaries[0]);
        }
        finally
        {
            // The system PrintDialog steals focus and doesn't always return it
            // when it closes — leaving the menubar unresponsive to clicks and
            // Alt-shortcuts until the user clicks the window manually. Force
            // activation back to MainWindow so input routing resumes
            // immediately.
            RestoreInputFocus();
        }
    }

    /// <summary>Re-activates the main window and moves keyboard focus into
    /// the active editor. Called after modal Win32/system dialogs (Print,
    /// scanner UI, etc.) that can leave WPF's input chain in a broken state
    /// where Alt-key menu activation no longer works.
    ///
    /// We run the activation twice (Input priority then ContextIdle) because
    /// a single pass at Input priority is sometimes too early — the OS hasn't
    /// finished tearing down the modal dialog's HWND, so SetForegroundWindow
    /// silently no-ops. The second pass at ContextIdle runs after WPF's
    /// post-layout cleanup and reliably restores keyboard input.</summary>
    private void RestoreInputFocus()
    {
        void DoRestore()
        {
            try
            {
                // Force WPF's keyboard focus chain to acknowledge the main
                // window before we move focus into a specific child. Without
                // this the Alt key sometimes "sticks" — the menu bar refuses
                // to activate until the user clicks the window.
                Activate();
                System.Windows.Input.Keyboard.ClearFocus();
                System.Windows.Input.FocusManager.SetFocusedElement(this, this);

                if (ActiveView?.NativeEditor is { } ed)
                {
                    ed.Focus();
                    System.Windows.Input.Keyboard.Focus(ed);
                }
                else
                {
                    System.Windows.Input.Keyboard.Focus(this);
                }
            }
            catch { /* defensive — never let focus-restore throw */ }
        }

        Dispatcher.BeginInvoke(new Action(DoRestore),
            System.Windows.Threading.DispatcherPriority.Input);
        Dispatcher.BeginInvoke(new Action(DoRestore),
            System.Windows.Threading.DispatcherPriority.ContextIdle);
    }

    private void ShowPageSetup()
    {
        // Edits the active document's PageLayout. With no active document we
        // still surface the dialog so the user can change global defaults
        // (paper size, orientation, margins) for new documents.
        var current = ActiveModel?.Dom.PageLayout
                      ?? PageSetupDialog.LoadDefaults(_prefs);
        var dlg = new PageSetupDialog(current, _prefs) { Owner = this };
        if (dlg.ShowDialog() != true) return;

        var newLayout = dlg.Result;
        if (ActiveModel is { } model)
        {
            // Document.PageLayout is init-only; replace via the model's
            // ReplaceDocument(...) and mark dirty so the next save persists it.
            model.ReplaceDocument(model.Dom with { PageLayout = newLayout });
            model.MarkDirty();
        }
    }

    // -----------------------------------------------------------------
    // Help system
    // -----------------------------------------------------------------

    // Help is now provided by the built-in HelpDialog (F1 / Help menu).

    // -----------------------------------------------------------------
    // View — toolbar / statusbar toggles
    // -----------------------------------------------------------------

    private void MenuStdToolbar_Click(object sender, RoutedEventArgs e)
        => StandardToolbar.Visibility = MenuStdToolbar.IsChecked
            ? Visibility.Visible : Visibility.Collapsed;

    private void MenuFmtToolbar_Click(object sender, RoutedEventArgs e)
        => FormattingToolbar.Visibility = MenuFmtToolbar.IsChecked
            ? Visibility.Visible : Visibility.Collapsed;

    private void MenuStatusBar_Click(object sender, RoutedEventArgs e)
        => MainStatusBar.Visibility = MenuStatusBar.IsChecked
            ? Visibility.Visible : Visibility.Collapsed;

    // -----------------------------------------------------------------
    // Edit — Paste Special, Go to Page, Selection
    // -----------------------------------------------------------------

    private void ShowPasteSpecial()
    {
        var editor = ActiveView?.NativeEditor;
        if (editor is null) return;
        var formats = new List<string>();
        if (Clipboard.ContainsText())            formats.Add("Plain Text");
        if (Clipboard.ContainsData(DataFormats.Rtf)) formats.Add("Rich Text (RTF)");
        if (Clipboard.ContainsImage())           formats.Add("Bitmap Image");
        if (formats.Count == 0) { MessageBox.Show("Nothing on the clipboard.", "Paste Special"); return; }

        var dlg = new Dialogs.InputDialog(
            $"Select format to paste:\n{string.Join("\n", formats.Select((f, i) => $"  {i+1}. {f}"))}",
            "Paste Special", "1");
        if (dlg.ShowDialog() != true) return;
        if (!int.TryParse(dlg.Value, out var idx) || idx < 1 || idx > formats.Count) return;

        var chosen = formats[idx - 1];
        if (chosen == "Plain Text") PastePlainText();
        // Rich Text / Bitmap Image both go through the native editor's own
        // WM_PASTE -- RichEdit's default OLE callback already knows how to
        // handle both formats (the same mechanism the Phase 2 image-insertion
        // work relies on), so there's no separate "paste as RTF" vs "paste as
        // bitmap" native call needed the way WPF's ApplicationCommands.Paste
        // routed command implied.
        else editor.Paste();
    }

    private void ShowGoToPage()
    {
        var model = ActiveModel;
        if (model is null) return;
        var dlg = new Dialogs.InputDialog(
            $"Go to page (1 – {model.Dom.Pages.Count}):", "Go to Page",
            (ActiveView!.CurrentPageIndex + 1).ToString());
        if (dlg.ShowDialog() != true) return;
        if (int.TryParse(dlg.Value, out var n))
            GoToPage(Math.Clamp(n - 1, 0, model.Dom.Pages.Count - 1));
    }

    private enum SelectPageMode { Current, Previous, Next, Range, All, Marked }

    private void SelectPage(SelectPageMode mode)
    {
        // In continuous view the editor holds all pages; just show an informative message
        // for page-level selection modes that don't map directly to a text range.
        switch (mode)
        {
            case SelectPageMode.All:
                ActiveView?.NativeEditor.SelectAll();
                break;
            case SelectPageMode.Current:
            case SelectPageMode.Previous:
            case SelectPageMode.Next:
            case SelectPageMode.Range:
            case SelectPageMode.Marked:
                MessageBox.Show(
                    $"Page-level selection ({mode}) is not available in continuous view.\n\n"
                    + "Use Ctrl+A to select all text, or click and drag to select a range.",
                    "Selection", MessageBoxButton.OK, MessageBoxImage.Information);
                break;
        }
    }

    // -----------------------------------------------------------------
    // Threading helpers
    // -----------------------------------------------------------------

    /// <summary>
    /// Runs <paramref name="action"/> on a dedicated STA background thread.
    /// WinRT PDF APIs (Windows.Data.Pdf) require STA; Task.Run uses MTA thread-pool
    /// threads which cause silent failures in WinRT rendering.
    /// </summary>
    private static void RunOnStaThread(Action action)
    {
        var thread = new System.Threading.Thread(() => action())
        {
            IsBackground = true,
        };
        thread.SetApartmentState(System.Threading.ApartmentState.STA);
        thread.Start();
    }

    // -----------------------------------------------------------------
    // View — tab cycling
    // -----------------------------------------------------------------

    private void CycleTab(int direction)
    {
        int count = DocumentTabs.Items.Count;
        if (count <= 1) return;
        int next = (DocumentTabs.SelectedIndex + direction + count) % count;
        DocumentTabs.SelectedIndex = next;
    }

    // -----------------------------------------------------------------
    // Pane navigation — F6 / Shift+F6
    // Cycle: Editor → Page sidebar → Document slider → Navigation panel → Status bar → Editor
    // Navigation panel only appears in the cycle when it is visible.
    // -----------------------------------------------------------------

    private int _paneIndex = 0; // tracks which pane is "active" in the cycle

    private void CyclePane(int direction)
    {
        // Collect focusable pane elements in order.
        // Navigation panel is null (excluded) when the panel is hidden.
        var view = ActiveView;
        System.Windows.UIElement?[] panes =
        {
            view?.NativeEditor,                                              // 0 — document editor
            PageSidebarHost,                                                // 1 — page list (native Win32 ListView)
            view?.PageSlider,                                               // 2 — document position slider
            MenuOutline.IsChecked ? OutlinePanelCtrl.NavigationTree : null, // 3 — navigation/TOC panel
            MenuStylesPane.IsChecked ? StylesPaneCtrl.StyleListControl : null, // 4 — styles pane
            FormattingToolbar,                                              // 5 — toolbar
            MainStatusBar,                                                  // 6 — status bar
        };

        // Remove null entries (e.g. when no document is open, or nav panel is hidden)
        var valid = panes.Where(p => p is not null).ToArray();
        if (valid.Length == 0) return;

        _paneIndex = (_paneIndex + direction + valid.Length) % valid.Length;
        var target = valid[_paneIndex];
        target!.Focus();
        // WindowsFormsHost takes WPF focus but the embedded native control needs
        // an extra Focus() call to actually receive keyboard input. Without
        // this, arrow keys on the page sidebar would be eaten by the host.
        if (target == PageSidebarHost) _pageSidebar?.Native.Focus();

        // Announce focus to NVDA via automation name so screen readers know where we are
        var navTree = MenuOutline.IsChecked ? OutlinePanelCtrl.NavigationTree : null;
        var stylesList = MenuStylesPane.IsChecked ? StylesPaneCtrl.StyleListControl : null;
        var name = target switch
        {
            _ when target == view?.NativeEditor => "Document editor",
            _ when target == PageSidebarHost   => "Page list",
            _ when target == view?.PageSlider  => "Document position slider",
            _ when target == navTree           => "Navigation panel",
            _ when target == stylesList        => "Styles pane",
            _ when target == FormattingToolbar => "Toolbar",
            _                                  => "Status bar",
        };
        StatusFile.Text = name;
        // Immediately restore "Ready" so the announcement doesn't persist
        Dispatcher.InvokeAsync(() => StatusFile.Text = "Ready",
            System.Windows.Threading.DispatcherPriority.Background);
    }

    // -----------------------------------------------------------------
    // Insert — footnote/endnote helper, header/footer
    // -----------------------------------------------------------------

    /// <summary>Phase 6 (Tier 2): ported to ScanMasterRichEditBox.
    /// InsertNoteRefAtCaret, which does the hard part (correctly assigning
    /// the note's insertion-order position for ExtractRuns' queue-based
    /// matching -- see that method's own doc comment). No accessible
    /// name/tooltip equivalent exists yet on the native editor (same class
    /// of gap as image alt-text and InsertEquation -- no per-run custom
    /// accessible-name control built), flagged not silently dropped.</summary>
    private void InsertNote(string kind)
    {
        var editor = ActiveView?.NativeEditor;
        var model  = ActiveModel;
        if (editor is null || model is null) return;
        var dlg = new Dialogs.InputDialog($"Enter {kind} text:", $"Insert {kind}", "");
        if (dlg.ShowDialog() != true || string.IsNullOrWhiteSpace(dlg.Value)) return;

        var kindKey = kind.ToLowerInvariant();              // "footnote" | "endnote"
        var id      = $"note-{Guid.NewGuid():N}";
        var number  = model.Dom.Notes.Count(n => n.Kind == kindKey) + 1;
        var text    = dlg.Value.Trim();

        // Record the note as a real DOM object (navigable + exportable).
        model.Dom.Notes.Add(new DomNote
        {
            Id   = id,
            Kind = kindKey,
            Runs = new List<DomRun> { new() { Text = text } },
        });

        editor.InsertNoteRefAtCaret(id, number.ToString());

        model.MarkDirty();
        ActiveView?.RefreshNotesPanel();
        UpdateTitle();
    }

    // Inserts a mathematical expression as readable text. Rather than a visual
    // equation editor (which a screen reader cannot voice), the user types a
    // plain-text / LaTeX-style expression that NVDA/JAWS read verbatim — and it
    // round-trips and exports as ordinary text. The marker carries an accessible
    // "Equation: ..." name so it is announced as an equation, not loose text.
    /// <summary>Phase 6 (Tier 2): the DOM has no "this run is an equation"
    /// flag either (same finding as InsertHyperlink) -- the old code's own
    /// comment already says it "round-trips and exports as ordinary text,"
    /// so the native port just inserts plain text with the Cambria Math
    /// font applied to it. No accessible "Equation: ..." name/tooltip
    /// equivalent exists on the native editor (same gap as image alt-text
    /// -- no per-run custom accessible-name control built yet), flagged
    /// not silently dropped.</summary>
    private void InsertEquation()
    {
        var editor = ActiveView?.NativeEditor;
        if (editor is null) return;
        var dlg = new Dialogs.InputDialog(
            "Enter equation (plain text or LaTeX, e.g. x^2 + y^2 = z^2):",
            "Insert Equation", "");
        if (dlg.ShowDialog() != true || string.IsNullOrWhiteSpace(dlg.Value)) return;

        var expr = dlg.Value.Trim();
        int start = editor.DebugGetSelection().Start;
        editor.InsertTextAtCaret(expr);
        editor.Select(start, start + expr.Length);
        editor.SetSelectionFontFamily("Cambria Math");
        editor.Select(start + expr.Length, start + expr.Length);
        ActiveModel?.MarkDirty();
    }

    private void ShowHeaderFooter()
    {
        if (ActiveModel is null || ActiveView is null) return;
        var page = ActiveModel.Dom.Pages.Count > ActiveView.CurrentPageIndex
            ? ActiveModel.Dom.Pages[ActiveView.CurrentPageIndex]
            : null;
        if (page is null) return;
        var dlg = new Dialogs.HeaderFooterDialog(page) { Owner = this };
        if (dlg.ShowDialog() == true)
        {
            ActiveModel.MarkDirty();
            UpdateTitle();
        }
    }

    // -----------------------------------------------------------------
    // Format — superscript/subscript, color, bullets, borders, tabs, language
    // -----------------------------------------------------------------

    private void ToggleBaseline(BaselineAlignment alignment)
    {
        var editor = ActiveView?.NativeEditor;
        if (editor is null) return;
        var (selStart, selEnd) = editor.DebugGetSelection();
        if (selStart >= selEnd) return;

        var fmt = editor.GetSelectionFormatting();
        if (alignment == BaselineAlignment.Superscript)
            editor.SetSelectionSuperscript(fmt.Superscript != true);
        else if (alignment == BaselineAlignment.Subscript)
            editor.SetSelectionSubscript(fmt.Subscript != true);
    }

    private void ChooseTextColor() => ApplyColorFromHex(foreground: true);
    private void ChooseHighlight() => ApplyColorFromHex(foreground: false);

    private void ApplyColorFromHex(bool foreground)
    {
        var editor = ActiveView?.NativeEditor;
        if (editor is null) return;
        var prop  = foreground ? "text colour" : "highlight colour";
        var dlg   = new Dialogs.InputDialog($"Enter {prop} as hex (e.g. #FF0000 for red):",
            foreground ? "Text Color" : "Highlight", "#000000");
        if (dlg.ShowDialog() != true) return;
        try
        {
            var brush = (System.Windows.Media.SolidColorBrush)
                new System.Windows.Media.BrushConverter().ConvertFrom(dlg.Value)!;
            int rgb = (brush.Color.R << 16) | (brush.Color.G << 8) | brush.Color.B;
            if (foreground) editor.SetSelectionForegroundColor(rgb);
            else editor.SetSelectionHighlightColor(rgb);
        }
        catch
        {
            MessageBox.Show($"'{dlg.Value}' is not a valid colour. Use #RRGGBB format.",
                "Color", MessageBoxButton.OK, MessageBoxImage.Warning);
        }
    }

    private void ShowBulletsNumbering()
    {
        var editor = ActiveView?.NativeEditor;
        if (editor is null) return;
        var dlg = new Dialogs.BulletsNumberingDialog { Owner = this };
        if (dlg.ShowDialog() != true) return;

        var styleName = dlg.IsOrdered switch
        {
            null  => "Normal",
            false => "List Bullet",
            true  => "List Number",
        };
        editor.SetSelectionParagraphStyleName(styleName);
    }

    /// <summary>Phase 6 (Tier 2): real paragraph borders confirmed NOT
    /// possible via TOM, not just unverified -- Microsoft's own
    /// documentation for ITextPara2::GetBorders states "Not implemented"
    /// verbatim, and no ITextPara2 shading method exists at all (only
    /// table-ROW cell shading, a distinct, irrelevant feature), confirmed
    /// via direct research this pass. So: the border half of this feature
    /// is dropped (there's no working native mechanism to build it against
    /// at all -- not a case of "didn't get to it"), and the shading half is
    /// ported to the selection's highlight/background COLOR
    /// (SetSelectionHighlightColor, built in Tier 1) -- a real, working
    /// substitute for "paragraph shading," applied to the current
    /// selection rather than the whole paragraph (TOM has no
    /// paragraph-wide background fill, only character-range BackColor).</summary>
    private void ShowBordersShading()
    {
        var editor = ActiveView?.NativeEditor;
        if (editor is null) return;

        var dlg = new BordersShadingDialog { Owner = this };
        dlg.SetFromParagraph(new Thickness(0), null, null);
        if (dlg.ShowDialog() != true) return;

        if (!string.IsNullOrEmpty(dlg.ShadingFill))
        {
            try
            {
                var brush = (System.Windows.Media.SolidColorBrush)
                    new System.Windows.Media.BrushConverter().ConvertFromString(dlg.ShadingFill)!;
                int rgb = (brush.Color.R << 16) | (brush.Color.G << 8) | brush.Color.B;
                editor.SetSelectionHighlightColor(rgb);
            }
            catch { }
        }
        else
        {
            editor.SetSelectionHighlightColor(null);
        }

        if (dlg.BorderStyle != "none")
        {
            StatusFile.Text = "Borders aren't supported by the new editor "
                + "(RichEdit's paragraph border API is a documented no-op) -- shading was applied.";
        }
    }

    /// <summary>Phase 6: ported to the native editor's LeftIndent (twips),
    /// same crude "first tab stop only" approximation the old WPF code
    /// already used (its own comment: "For a basic implementation, set
    /// TextIndent from the first tab stop") -- not a fidelity regression,
    /// RichEdit's real SetTabStops COM method (array-typed parameters) is
    /// higher-risk to call correctly via `dynamic`/IDispatch than this
    /// pass's effort budget covers, same category of tradeoff as the
    /// table-insertion work choosing raw marker-character parsing over
    /// TOM's buggier navigation API. Dialog can't be pre-filled from native
    /// state yet (no way to read the current LeftIndent back into
    /// TabsDialog.SetTabStops) -- same gap as ShowFontDialog/
    /// ShowParagraphDialog.</summary>
    private void ShowTabsDialog()
    {
        var editor = ActiveView?.NativeEditor;
        if (editor is null) return;

        var dlg = new TabsDialog { Owner = this };
        dlg.SetTabStops(new List<TabsDialog.TabStop>());
        if (dlg.ShowDialog() != true) return;

        if (dlg.TabStops.Count > 0)
        {
            var first = dlg.TabStops.OrderBy(t => t.PositionInches).First();
            editor.SetSelectionLeftIndent((int)Math.Round(first.PositionInches * 1440)); // 1 inch = 1440 twips
        }
        else
        {
            editor.SetSelectionLeftIndent(0);
        }
    }

    /// <summary>Phase 6: ported to TOM's ITextFont.LanguageID (a Win32 LCID)
    /// instead of WPF's IETF-tag-based Run.LanguageProperty -- see
    /// ScanMasterRichEditBox.SetSelectionLanguage's own doc comment for the
    /// conversion and the flagged uncertainty around whether RichEdit's
    /// spell-check actually honors the "no proofing" LCID the way Word's
    /// does. Dialog can't be pre-filled with the selection's current
    /// language yet (no LanguageID getter added this pass) -- same
    /// "opens with defaults" gap as the other Format-menu dialogs ported
    /// this session.</summary>
    private void ShowLanguageDialog()
    {
        var editor = ActiveView?.NativeEditor;
        if (editor is null) return;

        var dlg = new LanguageDialog(null) { Owner = this };
        if (dlg.ShowDialog() != true) return;

        if (dlg.SkipProofing)
        {
            editor.SetSelectionLanguage(Editor.RichEdit.ScanMasterRichEditBox.NoProofingLcid);
        }
        else if (dlg.SelectedLanguage is not null)
        {
            try
            {
                int lcid = System.Globalization.CultureInfo.GetCultureInfo(dlg.SelectedLanguage).LCID;
                editor.SetSelectionLanguage(lcid);
            }
            catch (System.Globalization.CultureNotFoundException)
            {
                // Unrecognized IETF tag -- leave the selection's language untouched
                // rather than writing a garbage LCID.
            }
        }
    }

    // -----------------------------------------------------------------
    // Pages — page marker
    // -----------------------------------------------------------------

    private void SetPageMarker()
    {
        if (ActiveView is null) return;
        _pageMarker = (ActiveView.CurrentPageIndex, 0);
        StatusFile.Text = $"Marker set at page {ActiveView.CurrentPageIndex + 1}";
    }

    // -----------------------------------------------------------------
    // Speech — pause, navigation, pitch
    // -----------------------------------------------------------------

    private enum SpeechState { Idle, Speaking, Paused }
    private SpeechState _speechState = SpeechState.Idle;
    private bool _continuousReading; // true when Ctrl+F5 "Read All" is active

    private void PauseSpeech()
    {
        switch (_speechState)
        {
            case SpeechState.Speaking:
                _speech.Pause();
                _speechState = SpeechState.Paused;
                break;
            case SpeechState.Paused:
                _speech.Resume();
                _speechState = SpeechState.Speaking;
                break;
        }
    }

    private enum NavigateUnit
    {
        PrevChar, NextChar,
        PrevWord, NextWord,
        PrevLine, NextLine,
        PrevSentence, NextSentence,
        PrevPara, NextPara,
    }

    private void NavigateAndSpeak(NavigateUnit unit)
    {
        var editor = ActiveView?.NativeEditor;
        if (editor is null) return;

        bool forward = unit is NavigateUnit.NextChar or NavigateUnit.NextWord or NavigateUnit.NextLine
            or NavigateUnit.NextSentence or NavigateUnit.NextPara;
        var speakUnit = unit switch
        {
            NavigateUnit.PrevChar or NavigateUnit.NextChar         => SpeakUnit.Char,
            NavigateUnit.PrevWord or NavigateUnit.NextWord         => SpeakUnit.Word,
            NavigateUnit.PrevLine or NavigateUnit.NextLine         => SpeakUnit.Line,
            NavigateUnit.PrevSentence or NavigateUnit.NextSentence => SpeakUnit.Sentence,
            NavigateUnit.PrevPara or NavigateUnit.NextPara         => SpeakUnit.Paragraph,
            _ => SpeakUnit.Word,
        };
        // Line/Sentence/Paragraph are all approximated as "the enclosing
        // RichEdit paragraph" -- same approximation SpeakAtCaret already
        // uses, since RichEdit has no wrapped-display-line or sentence
        // concept to query natively.
        var moveUnit = speakUnit switch
        {
            SpeakUnit.Char => NativeMoveUnit.Char,
            SpeakUnit.Word => NativeMoveUnit.Word,
            _              => NativeMoveUnit.Paragraph,
        };
        int newCaret = MoveNativeCaret(editor, moveUnit, forward);
        editor.Select(newCaret, newCaret);
        SpeakAtCaret(speakUnit);
    }

    private enum NativeMoveUnit { Char, Word, Paragraph }

    /// <summary>Computes the caret offset one unit forward/backward from the
    /// current caret, using plain-text scanning (RichEdit has no native
    /// "move by word/paragraph" TOM API exposed -- the same text-offset
    /// approach GetWordAt/FindNext already use elsewhere in this control).</summary>
    private static int MoveNativeCaret(Editor.RichEdit.ScanMasterRichEditBox editor, NativeMoveUnit unit, bool forward)
    {
        string full = editor.GetTextRange(0, -1);
        int caret = editor.DebugGetSelection().Start;

        switch (unit)
        {
            case NativeMoveUnit.Char:
                return Math.Clamp(caret + (forward ? 1 : -1), 0, full.Length);

            case NativeMoveUnit.Word:
            {
                if (forward)
                {
                    int i = caret;
                    while (i < full.Length && char.IsLetterOrDigit(full[i])) i++;
                    while (i < full.Length && !char.IsLetterOrDigit(full[i])) i++;
                    return i;
                }
                else
                {
                    int i = Math.Max(0, caret - 1);
                    while (i > 0 && !char.IsLetterOrDigit(full[i])) i--;
                    while (i > 0 && char.IsLetterOrDigit(full[i - 1])) i--;
                    return i;
                }
            }

            default: // Paragraph (also used as the Line/Sentence approximation)
                if (forward)
                {
                    int idx = full.IndexOf('\r', Math.Min(caret, full.Length));
                    return idx < 0 ? full.Length : idx + 1;
                }
                else
                {
                    int idx = full.LastIndexOf('\r', Math.Max(0, Math.Min(caret, full.Length) - 1));
                    if (idx < 0) return 0;
                    int prevIdx = full.LastIndexOf('\r', Math.Max(0, idx - 1));
                    return prevIdx + 1;
                }
        }
    }

    private void SpeechNavigatePage(int direction)
    {
        GoToPage((ActiveView?.CurrentPageIndex ?? 0) + direction);
        SpeakAtCaret(SpeakUnit.Page);
    }

    private void AdjustSpeechPitch(int delta)
    {
        _speechPitch = Math.Clamp(_speechPitch + delta, -100, 100);
        UpdateSpeechStatus();
        StatusFile.Text = $"Speech pitch: {_speechPitch:+0;-0;0}";
    }

    private void ResetSpeechPitch() { _speechPitch = 0; UpdateSpeechStatus(); }

    private void SetAbsoluteSpeechPitch()
    {
        var dlg = new Dialogs.InputDialog("Enter pitch offset (−100 to +100):", "Set Pitch",
            _speechPitch.ToString());
        if (dlg.ShowDialog() == true && int.TryParse(dlg.Value, out var v))
            AdjustSpeechPitch(v - _speechPitch);
    }

    private void SetAbsoluteSpeechRate()
    {
        var dlg = new Dialogs.InputDialog("Enter speech rate (−10 to +10, 0 = normal):",
            "Set Rate", _speechRate.ToString());
        if (dlg.ShowDialog() == true && int.TryParse(dlg.Value, out var v))
        {
            _speechRate = Math.Clamp(v, -10, 10);
            _speech.SetRate(_speechRate);
            _prefs.SetSetting("prefs.speech_rate", _speechRate.ToString());
            UpdateSpeechStatus();
        }
    }

    private void SetAbsoluteSpeechVolume()
    {
        var dlg = new Dialogs.InputDialog("Enter volume (0–100):", "Set Volume",
            _speechVolume.ToString());
        if (dlg.ShowDialog() == true && int.TryParse(dlg.Value, out var v))
        {
            _speechVolume = Math.Clamp(v, 0, 100);
            _speech.SetVolume(_speechVolume);
            _prefs.SetSetting("prefs.speech_volume", _speechVolume.ToString());
            UpdateSpeechStatus();
        }
    }

    // -----------------------------------------------------------------
    // Scan — mode and position wrappers
    // -----------------------------------------------------------------

    private string _scanMode     = "scan_recognize"; // default
    private string _scanPosition = "after";

    private void ScanWithMode(string mode)
    {
        _scanMode = mode;
        ScanDocument();
    }

    private void ScanAtPosition(string position)
    {
        _scanPosition = position;
        ScanDocument();
    }

    private void ShowOcrLanguageManager()
    {
        var dlg = new OcrLanguageManagerDialog(AppDomain.CurrentDomain.BaseDirectory) { Owner = this };
        dlg.ShowDialog();
    }

    private void ShowPluginManager()
    {
        var dlg = new PluginManagerDialog { Owner = this };
        dlg.ShowDialog();
    }

    // -----------------------------------------------------------------
    // Tools — dictionary lookup
    // -----------------------------------------------------------------

    private void ShowDictionaryLookup()
    {
        var editor = ActiveView?.NativeEditor;
        string? word = null;
        if (editor is not null)
        {
            var (selStart, selEnd) = editor.DebugGetSelection();
            word = selStart < selEnd
                ? editor.GetTextRange(selStart, selEnd).Trim()
                : editor.GetWordAt(selStart)?.Text;
        }

        // Offline WordNet first — falls back to Merriam-Webster only if the
        // bundled WordNet folder is missing (older portable installs without
        // the "wordnet" component).
        var lookup = new ScanMaster.Core.Spelling.WordNetLookup();
        if (lookup.Available)
        {
            DictionaryDialog.Show(this, word, onInsert: InsertWordAtCaret, prefs: _prefs);
            return;
        }

        if (string.IsNullOrWhiteSpace(word))
        {
            MessageBox.Show("Place the cursor on a word or select text to look up.",
                "Dictionary Lookup", MessageBoxButton.OK, MessageBoxImage.Information);
            return;
        }
        var url = $"https://www.merriam-webster.com/dictionary/{Uri.EscapeDataString(word)}";
        System.Diagnostics.Process.Start(new System.Diagnostics.ProcessStartInfo(url) { UseShellExecute = true });
    }

    private void InsertWordAtCaret(string word)
    {
        var editor = ActiveView?.NativeEditor;
        if (editor is null || string.IsNullOrEmpty(word)) return;
        // Replace the selection (or insert at caret) and re-focus so the user
        // can keep typing without clicking back into the editor.
        editor.InsertTextAtCaret(word);
        editor.Focus();
    }

    private async void CheckForUpdatesManual()
    {
        // Manual check — bypasses the 24h throttle. Clear any stale ignore
        // first: an "Ignore this version" click from a previous session
        // should never silence an explicit user request.
        _prefs.SetSetting("update.ignored_version", "");

        Mouse.OverrideCursor = Cursors.Wait;
        ScanMaster.Core.Updates.CheckResult result;
        try
        {
            result = await ScanMaster.Core.Updates.UpdateChecker
                .CheckResultAsync(_prefs, force: true);
        }
        finally { Mouse.OverrideCursor = null; }

        var current = System.Reflection.Assembly.GetExecutingAssembly().GetName().Version;
        switch (result.Status)
        {
            case ScanMaster.Core.Updates.CheckStatus.UpdateAvailable when result.Info is not null:
                var dlg = new Dialogs.UpdateDialog(_prefs, result.Info) { Owner = this };
                dlg.Show();
                break;

            case ScanMaster.Core.Updates.CheckStatus.UpToDate:
                MessageBox.Show(this,
                    $"You are on the latest version (v{current}).",
                    "ScanMaster", MessageBoxButton.OK, MessageBoxImage.Information);
                break;

            case ScanMaster.Core.Updates.CheckStatus.CheckFailed:
            default:
                // Log the full error to scanmaster.log so a user pasting the
                // log into a bug report shows the real cause. The MessageBox
                // body still includes the short error string so a quick eye
                // scan reveals the issue without opening the log.
                ScanMaster.Core.Logging.AppLogger.Warn("Update",
                    "Manual check failed: {0}", result.Error ?? "(no message)");
                MessageBox.Show(this,
                    "Could not check for updates.\n\n" +
                    "Details: " + (result.Error ?? "(no further detail)") +
                    "\n\nYou can download the latest version manually from\n" +
                    "https://github.com/DeenadayalanMoodley/ScanMaster-releases/releases",
                    "ScanMaster", MessageBoxButton.OK, MessageBoxImage.Warning);
                break;
        }
    }

    private ScannerDiagnosticsDialog? _scanDiagDlg;
    private void ShowScannerDiagnostics()
    {
        if (_scanDiagDlg is null || !_scanDiagDlg.IsVisible)
        {
            _scanDiagDlg = new ScannerDiagnosticsDialog(_prefs) { Owner = this };
            _scanDiagDlg.Show();
        }
        else { _scanDiagDlg.Activate(); }
    }

    private void ShowKeyboardManager()
    {
        _keyboard ??= new KeyboardManager(_prefs, _prefs.GetActiveProfileId());
        var styleFeatures = GetCurrentDocumentStyleFeatures();
        var dlg = new Dialogs.KeyboardManagerDialog(_prefs, _keyboard, styleFeatures) { Owner = this };
        dlg.BindingsChanged += ApplyKeyboardBindings;
        dlg.ShowDialog();
        dlg.BindingsChanged -= ApplyKeyboardBindings;
    }

    // Build dynamic FeatureDefinitions for the active document's quick styles
    // so they appear in the Keyboard Manager tree and can be bound to keys.
    private System.Collections.Generic.List<Input.FeatureDefinition> GetCurrentDocumentStyleFeatures()
    {
        var list = new System.Collections.Generic.List<Input.FeatureDefinition>();
        var model = ActiveModel;
        if (model is null) return list;
        foreach (var s in model.Dom.Styles.Values
                     .Where(s => s.QuickStyle && !s.Hidden)
                     .OrderBy(s => s.Name, StringComparer.OrdinalIgnoreCase))
        {
            list.Add(new Input.FeatureDefinition(
                "style." + s.Name, "", "Apply style: " + s.Name, "Styles"));
        }
        return list;
    }

    // ── SAPI tag insertion ────────────────────────────────────────────────────

    // Tag for dynamically injected style menu items so we can clear and refresh.
    private const string DynamicStyleTag = "__styleDynamic__";

    private void StylesSubmenu_Opened(object sender, RoutedEventArgs e)
    {
        if (sender is not MenuItem submenu) return;
        // Remove any previously injected style items.
        for (int i = submenu.Items.Count - 1; i >= 0; i--)
        {
            if (submenu.Items[i] is FrameworkElement fe && (fe.Tag as string) == DynamicStyleTag)
                submenu.Items.RemoveAt(i);
        }
        var model = ActiveModel;
        if (model is null) return;
        var styleNames = model.Dom.Styles.Values
            .Where(s => s.QuickStyle && !s.Hidden)
            .Select(s => s.Name)
            .Where(n => !IsBuiltInHeadingStyle(n))
            .OrderBy(n => n, StringComparer.OrdinalIgnoreCase)
            .ToList();
        if (styleNames.Count == 0) return;
        var sep = new Separator { Tag = DynamicStyleTag };
        submenu.Items.Add(sep);
        foreach (var name in styleNames)
        {
            var captured = name;
            var mi = new MenuItem { Header = name, Tag = DynamicStyleTag };
            AutomationProperties.SetName(mi, "Apply style " + name);
            if (_keyboard is not null)
                mi.InputGestureText = ChordToDisplay(_keyboard.GetChord("style." + name));
            mi.Click += (_, _) => { ApplyNamedStyle(captured); ActiveView?.NativeEditor.Focus(); };
            submenu.Items.Add(mi);
        }
    }

    private static bool IsBuiltInHeadingStyle(string name)
    {
        if (string.Equals(name, "Normal", StringComparison.OrdinalIgnoreCase)) return true;
        if (name.StartsWith("Heading ", StringComparison.OrdinalIgnoreCase) && name.Length == 9 &&
            char.IsDigit(name[8])) return true;
        return false;
    }

    private void SapiVoice_Click   (object s, RoutedEventArgs e) => InsertSapiTag(Dialogs.SapiTagType.Voice);
    private void SapiRate_Click    (object s, RoutedEventArgs e) => InsertSapiTag(Dialogs.SapiTagType.Rate);
    private void SapiVolume_Click  (object s, RoutedEventArgs e) => InsertSapiTag(Dialogs.SapiTagType.Volume);
    private void SapiPitch_Click   (object s, RoutedEventArgs e) => InsertSapiTag(Dialogs.SapiTagType.Pitch);
    private void SapiSilence_Click (object s, RoutedEventArgs e) => InsertSapiTag(Dialogs.SapiTagType.Silence);
    private void SapiEmphasis_Click(object s, RoutedEventArgs e) => InsertSapiTag(Dialogs.SapiTagType.Emphasis);
    private void SapiSpell_Click   (object s, RoutedEventArgs e) => InsertSapiTag(Dialogs.SapiTagType.Spell);
    private void SapiRateAbs_Click  (object s, RoutedEventArgs e) => InsertSapiTag(Dialogs.SapiTagType.RateAbs);
    private void SapiPitchAbs_Click (object s, RoutedEventArgs e) => InsertSapiTag(Dialogs.SapiTagType.PitchAbs);
    private void SapiVolumeRel_Click(object s, RoutedEventArgs e) => InsertSapiTag(Dialogs.SapiTagType.VolumeRel);

    // Find next/previous quoted text in the editor and select it.
    // Handles ", ', curly quotes ("...""...""..."), and «». Selecting the
    // quoted text lets the user assign a per-character voice via the Styles
    // pane or SAPI voice tag.
    private void FindNextQuoted_Click(object s, RoutedEventArgs e) => FindQuoted(forward: true);
    private void FindPrevQuoted_Click(object s, RoutedEventArgs e) => FindQuoted(forward: false);

    private static readonly System.Text.RegularExpressions.Regex QuotedRx =
        new System.Text.RegularExpressions.Regex(
            @"[\u201c\u201d][^\u201c\u201d
]+[\u201c\u201d]|\u00ab[^\u00bb
]+\u00bb|""[^""
]+""|[\u2018\u2019][^\u2018\u2019
]+[\u2018\u2019]",
            System.Text.RegularExpressions.RegexOptions.Compiled);

    private void FindQuoted(bool forward)
    {
        var editor = ActiveView?.NativeEditor;
        if (editor is null) return;
        int length = editor.GetDocumentLength();
        if (length == 0) return;
        var text = editor.GetTextRange(0, length);
        if (string.IsNullOrEmpty(text)) return;

        var (selStart, selEnd) = editor.DebugGetSelection();
        int caretOffset = forward ? selEnd : selStart;

        var matches = QuotedRx.Matches(text);
        System.Text.RegularExpressions.Match? target = null;
        if (forward)
        {
            foreach (System.Text.RegularExpressions.Match m in matches)
                if (m.Index >= caretOffset) { target = m; break; }
        }
        else
        {
            foreach (System.Text.RegularExpressions.Match m in matches)
                if (m.Index + m.Length < caretOffset) target = m; else break;
        }
        if (target is null)
        {
            StatusFile.Text = forward ? "No more quoted text." : "No earlier quoted text.";
            return;
        }

        editor.Select(target.Index, target.Index + target.Length);
        editor.Focus();
        StatusFile.Text = $"Quoted: {target.Value}";
    }

    private void InsertSapiTag(Dialogs.SapiTagType tagType)
    {
        var editor = ActiveView?.NativeEditor;
        if (editor is null) return;

        // Pre-fill dialog with selected text (if any).
        var selectedText = editor.GetSelectedText();

        var dlg = new Dialogs.SapiTagDialog(tagType, selectedText) { Owner = this };
        if (dlg.ShowDialog() != true || string.IsNullOrEmpty(dlg.Result)) return;

        editor.InsertTextAtCaret(dlg.Result);

        ActiveModel?.MarkDirty();
        AppLogger.Info("SapiTag", "Inserted {0} tag", tagType);
    }

    // Map feature names to their ICommand so we can rebuild InputBindings dynamically.
    private Dictionary<string, ICommand> BuildFeatureCommandMap() => new()
    {
        ["file.new"]             = NewDocumentCommand,
        ["file.open"]            = OpenCommand,
        ["file.save"]            = SaveCommand,
        ["file.save_as"]         = SaveAsCommand,
        ["file.export_as"]       = ExportAsCommand,
        ["file.close_tab"]       = CloseTabCommand,
        ["file.print"]           = PrintCommand,
        ["file.print_preview"]   = PrintPreviewCommand,
        ["file.page_setup"]      = PageSetupCommand,
        ["edit.undo"]            = UndoCommand,
        ["edit.redo"]            = RedoCommand,
        ["edit.cut"]             = CutCommand,
        ["edit.copy"]            = CopyCommand,
        ["edit.paste"]           = PasteCommand,
        ["edit.paste_plain"]     = PastePlainCommand,
        ["edit.select_all"]      = SelectAllCommand,
        ["edit.find"]            = FindCommand,
        ["edit.replace"]         = ReplaceCommand,
        ["edit.goto_page"]       = GoToPageCommand,
        ["tools.word_count"]     = WordCountCommand,
        ["view.zoom_in"]         = ZoomInCommand,
        ["view.zoom_out"]        = ZoomOutCommand,
        ["view.zoom_reset"]      = ZoomResetCommand,
        ["view.next_document"]   = NextDocumentCommand,
        ["view.prev_document"]   = PrevDocumentCommand,
        ["view.next_pane"]       = NextPaneCommand,
        ["view.prev_pane"]       = PrevPaneCommand,
        ["insert.page_break"]    = InsertPageBreakCommand,
        ["insert.image"]         = InsertImageCommand,
        ["insert.table"]         = InsertTableCommand,
        ["insert.datetime"]      = InsertDateTimeCommand,
        ["insert.bookmark"]      = InsertBookmarkCommand,
        ["insert.next_bookmark"] = NextBookmarkCommand,
        ["insert.prev_bookmark"] = PrevBookmarkCommand,
        ["format.bold"]          = ApplyHeadingCommand, // handled separately below
        ["format.italic"]        = ApplyHeadingCommand,
        ["format.underline"]     = ApplyHeadingCommand,
        ["format.strikethrough"] = StrikethroughCommand,
        ["format.superscript"]   = SuperscriptCommand,
        ["format.subscript"]     = SubscriptCommand,
        ["format.font"]          = FontDialogCommand,
        ["format.paragraph"]     = ParagraphDialogCommand,
        ["format.styles"]        = StylesDialogCommand,
        ["format.apply_style"]   = ApplyStyleFocusCommand,
        ["format.bullets"]       = BulletsNumberingCommand,
        ["view.styles_pane"]     = StylesPaneToggleCommand,
        ["view.read_status_bar"] = ReadStatusBarCommand,
        ["pages.first"]          = FirstPageCommand,
        ["pages.prev"]           = PrevPageCommand,
        ["pages.next"]           = NextPageCommand,
        ["pages.last"]           = LastPageCommand,
        ["pages.insert_after"]   = InsertPageAfterCommand,
        ["pages.insert_before"]  = InsertPageBeforeCommand,
        ["pages.delete"]         = DeletePageCommand,
        ["pages.move_up"]        = MovePageUpCommand,
        ["pages.move_down"]      = MovePageDownCommand,
        ["speech.read_all"]      = SpeakAllCommand,
        ["speech.read_selection"]= SpeakSelectionCommand,
        ["speech.stop"]          = SpeakStopCommand,
        ["speech.pause"]         = SpeechPauseCommand,
        ["speech.read_word"]     = SpeakWordCommand,
        ["speech.read_line"]     = SpeakLineCommand,
        ["speech.read_sentence"] = SpeakSentenceCommand,
        ["speech.read_paragraph"]= SpeakParagraphCommand,
        ["speech.read_page"]     = SpeakPageCommand,
        ["speech.settings"]      = SpeechSettingsCommand,
        ["speech.save_as_audio"] = SaveAsAudioCommand,
        ["speech.batch_audio"]   = BatchAudioCommand,
        ["scan.scan"]            = ScanCommand,
        ["scan.camera"]          = CameraCommand,
        ["scan.ocr_page"]        = OcrPageCommand,
        ["scan.ocr_all"]         = OcrAllCommand,
        ["tools.spell_check"]    = SpellCheckCommand,
        ["tools.grammar"]        = GrammarCommand,
        ["tools.dictionary"]     = DictionaryLookupCommand,
        ["format.describe_image"]= DescribeImageCommand,
        ["tools.autocorrect"]    = AutocorrectCommand,
        ["tools.autocorrect_add"]= AddAutocorrectEntryCommand,
        ["tools.keyboard_manager"]= KeyboardManagerCommand,
        ["tools.scanner_diagnostics"] = ScannerDiagnosticsCommand,
        ["tools.preferences"]    = PreferencesCommand,
        ["tools.sort_lines"]     = SortLinesCommand,
        ["review.comment_insert"]= CommentInsertCommand,
        ["review.comment_next"]  = CommentNextCommand,
        ["review.comment_prev"]  = CommentPrevCommand,
        ["review.comment_list"]  = CommentListCommand,
        ["review.heading_lint"]  = HeadingLintCommand,
        ["navigate.heading_1_next"] = Heading1NextCommand,
        ["navigate.heading_2_next"] = Heading2NextCommand,
        ["navigate.heading_3_next"] = Heading3NextCommand,
        ["navigate.heading_4_next"] = Heading4NextCommand,
        ["navigate.heading_5_next"] = Heading5NextCommand,
        ["navigate.heading_6_next"] = Heading6NextCommand,
        ["navigate.heading_1_prev"] = Heading1PrevCommand,
        ["navigate.heading_2_prev"] = Heading2PrevCommand,
        ["navigate.heading_3_prev"] = Heading3PrevCommand,
        ["navigate.heading_4_prev"] = Heading4PrevCommand,
        ["navigate.heading_5_prev"] = Heading5PrevCommand,
        ["navigate.heading_6_prev"] = Heading6PrevCommand,
        ["navigate.toggle_browse_mode"] = ToggleBrowseModeCommand,
        ["help.manual"]          = HelpCommand,
        ["help.keyboard"]        = KeyboardHelpCommand,
        ["help.release_notes"]   = ReleaseNotesCommand,
        ["help.check_for_updates"] = CheckForUpdatesCommand,
        ["help.about"]           = AboutCommand,

        // ----- features that were registered in FeatureRegistry but missing from this map -----
        ["file.exit"]                 = ExitCommand,
        ["edit.goto_line"]            = GoToLineCommand,
        ["edit.paste_special"]        = PasteSpecialCommand,
        ["edit.select_all_pages"]     = SelectAllPagesCommand,
        ["edit.select_current_page"]  = SelectCurrentPageCommand,
        ["edit.select_marked"]        = SelectMarkedCommand,
        ["edit.select_next_page"]     = SelectNextPageCommand,
        ["edit.select_page_range"]    = SelectPageRangeCommand,
        ["edit.select_prev_page"]     = SelectPrevPageCommand,
        ["format.borders"]            = BordersShadingCommand,
        ["format.highlight"]          = HighlightCommand,
        ["format.language"]           = LanguageCommand,
        ["format.tabs"]               = TabsDialogCommand,
        ["format.text_color"]         = TextColorCommand,
        ["insert.endnote"]            = InsertEndnoteCommand,
        ["insert.equation"]           = InsertEquationCommand,
        ["insert.footnote"]           = InsertFootnoteCommand,
        ["insert.header_footer"]      = InsertHeaderFooterCommand,
        ["insert.hyperlink"]          = InsertHyperlinkCommand,
        ["insert.manage_bookmarks"]   = ManageBookmarksCommand,
        ["insert.object"]             = InsertObjectCommand,
        ["insert.symbol"]             = InsertSymbolCommand,
        ["insert.toc"]                = InsertTocCommand,
        ["pages.copy"]                = CopyPageCommand,
        ["pages.reorder"]             = ReorderPagesCommand,
        ["pages.set_marker"]          = SetPageMarkerCommand,
        ["scan.after"]                = ScanAfterCommand,
        ["scan.at_begin"]             = ScanAtBeginCommand,
        ["scan.at_end"]               = ScanAtEndCommand,
        ["scan.before"]               = ScanBeforeCommand,
        ["scan.ocr_languages"]        = OcrLanguageManagerCommand,
        ["tools.plugin_manager"]      = PluginManagerCommand,
        ["scan.recognize"]            = RecognizeOnlyCommand,
        ["scan.scan_and_recognize"]   = ScanAndRecognizeCommand,
        ["scan.scan_only"]            = ScanOnlyCommand,
        ["speech.next_char"]          = SpeechNextCharCommand,
        ["speech.next_line"]          = SpeechNextLineCommand,
        ["speech.next_paragraph"]     = SpeechNextParaCommand,
        ["speech.next_sentence"]      = SpeechNextSentenceCommand,
        ["speech.next_word"]          = SpeechNextWordCommand,
        ["speech.prev_char"]          = SpeechPrevCharCommand,
        ["speech.prev_line"]          = SpeechPrevLineCommand,
        ["speech.prev_paragraph"]     = SpeechPrevParaCommand,
        ["speech.prev_sentence"]      = SpeechPrevSentenceCommand,
        ["speech.prev_word"]          = SpeechPrevWordCommand,
        ["speech.read_char"]          = SpeakCharCommand,
        ["speech.rate_up"]            = SpeechRateUpCommand,
        ["speech.rate_down"]          = SpeechRateDownCommand,
        ["speech.rate_reset"]         = SpeechRateResetCommand,
        ["speech.pitch_up"]           = SpeechPitchUpCommand,
        ["speech.pitch_down"]         = SpeechPitchDownCommand,
        ["speech.pitch_reset"]        = SpeechPitchResetCommand,
        ["speech.volume_up"]          = SpeechVolumeUpCommand,
        ["speech.volume_down"]        = SpeechVolumeDownCommand,
        ["speech.volume_reset"]       = SpeechVolumeResetCommand,
        ["tools.ai_assistant"]        = AiAssistantCommand,
        ["tools.clips_insert"]        = ClipsInsertCommand,
        ["tools.clips_manage"]        = ClipsManageCommand,
        // Missing entries picked up by the KeyboardManager audit (v2.15.33):
        ["file.batch_document_convert"] = BatchDocumentConvertCommand,
        ["file.split_and_convert"]      = SplitAndConvertCommand,
        ["help.quick_start"]            = QuickStartCommand,
        ["speech.next_page"]            = SpeechNextPageCommand,
        ["speech.prev_page"]            = SpeechPrevPageCommand,
    };

    private void ApplyKeyboardBindings()
    {
        if (_keyboard is null) return;

        // Remove all previously added dynamic KeyBindings (EditingCommands for
        // bold/italic/underline which still go through InputBindings).
        var toRemove = InputBindings.OfType<KeyBinding>().ToList();
        foreach (var kb in toRemove) InputBindings.Remove(kb);

        // Bold / Italic / Underline must route as EditingCommands so the
        // RichTextBox handles them correctly (with undo, caret etc.).
        foreach (var feature in new[] { "format.bold", "format.italic", "format.underline" })
        {
            var chord = _keyboard.GetChord(feature);
            if (string.IsNullOrEmpty(chord)) continue;
            var gesture = KeyboardManager.ParseChord(chord);
            if (gesture is null) continue;
            var editCmd = feature switch
            {
                "format.bold"      => EditingCommands.ToggleBold,
                "format.italic"    => EditingCommands.ToggleItalic,
                "format.underline" => EditingCommands.ToggleUnderline,
                _                  => null,
            };
            if (editCmd is null) continue;
            InputBindings.Add(new KeyBinding(editCmd, gesture));
        }

        // All other features are dispatched via PreviewKeyDown (see
        // MainWindow_PreviewKeyDown), so no InputBindings needed for them.

        if (IsLoaded)
            SyncMenuShortcuts();
        else
            Loaded += (_, _) => SyncMenuShortcuts();

        // Bindings may not have resolved at first Loaded; re-sync each time the
        // user opens a top-level menu so the gesture text is always accurate.
        if (MainMenu is not null)
        {
            foreach (var child in MainMenu.Items)
                if (child is MenuItem topLevel)
                    topLevel.SubmenuOpened += (_, _) => SyncMenuShortcuts();
        }
    }

    // ----------------------------------------------------------------
    // Push current KeyboardManager bindings into every MenuItem's
    // InputGestureText so the menus always show the user's actual
    // chord (including overrides from Keyboard Manager).
    // ----------------------------------------------------------------
    private void SyncMenuShortcuts()
    {
        if (_keyboard is null) { AppLogger.Info("MenuSync", "abort: _keyboard is null"); return; }
        var cmdMap = BuildFeatureCommandMap();
        var cmdToFeature = new Dictionary<ICommand, string>();
        foreach (var (feat, cmd) in cmdMap)
        {
            if (cmd is null) continue;
            cmdToFeature[cmd] = feat;
        }
        if (MainMenu is null) { AppLogger.Info("MenuSync", "abort: MainMenu is null"); return; }
        int total = 0, matched = 0, applied = 0, nullCmd = 0;
        foreach (var item in EnumerateMenuItems(MainMenu))
        {
            total++;
            string headerStr = item.Header?.ToString() ?? "(no header)";
            if (item.Command is null) { nullCmd++; continue; }
            string? feature = null;
            if (item.Command == ApplyHeadingCommand && item.CommandParameter is string p)
                feature = p == "0" ? "format.normal" : $"format.heading{p}";
            else if (cmdToFeature.TryGetValue(item.Command, out var f))
                feature = f;
            if (feature is null)
            {
                AppLogger.Info("MenuSync", "  unmapped: {0} cmd={1}", headerStr, item.Command.GetType().Name);
                continue;
            }
            matched++;
            var chord = _keyboard.GetChord(feature);
            if (!string.IsNullOrEmpty(chord))
            {
                var disp = ChordToDisplay(chord);
                item.InputGestureText = disp;
                // Expose via UIA AcceleratorKey so NVDA / JAWS / Narrator announce
                // the shortcut. WPF wires InputGestureText to the visual template
                // but does NOT always push it into AutomationProperties, especially
                // when set after Loaded - screen readers then announce the menu
                // item without its shortcut.
                System.Windows.Automation.AutomationProperties.SetAcceleratorKey(item, disp);
                applied++;
                AppLogger.Info("MenuSync", "  set: {0} feature={1} chord={2} disp={3}", headerStr, feature, chord, disp);
            }
            else
            {
                AppLogger.Info("MenuSync", "  empty chord: {0} feature={1}", headerStr, feature);
            }
        }
        AppLogger.Info("MenuSync", "summary: total={0} matched={1} applied={2} nullCmd={3}", total, matched, applied, nullCmd);
    }

    private static IEnumerable<MenuItem> EnumerateMenuItems(ItemsControl root)
    {
        foreach (var child in root.Items)
        {
            if (child is MenuItem mi)
            {
                yield return mi;
                foreach (var sub in EnumerateMenuItems(mi)) yield return sub;
            }
        }
    }

    private void ApplyChordToMenuItem(MenuItem mi, Dictionary<ICommand, string> cmdToFeature)
    {
        if (_keyboard is null) return;
        string? feature = null;

        // Heading commands share one ICommand with a string parameter "0".."6".
        if (mi.Command == ApplyHeadingCommand && mi.CommandParameter is string p)
        {
            feature = p == "0" ? "format.normal" : $"format.heading{p}";
        }
        else if (mi.Command is ICommand c && cmdToFeature.TryGetValue(c, out var f))
        {
            feature = f;
        }

        if (feature is null) return;
        var chord = _keyboard.GetChord(feature);
        // Do not blank out the static InputGestureText (set in XAML) when no
        // chord is bound; many menu items have no default chord, and clearing
        // their gesture would hide useful info for ones we DID set in XAML.
        if (!string.IsNullOrEmpty(chord))
            mi.InputGestureText = ChordToDisplay(chord);
    }

    private static string ChordToDisplay(string chord)
    {
        if (string.IsNullOrEmpty(chord)) return string.Empty;
        // Friendly substitutions for chord parts produced by KeyboardManager.
        return chord
            .Replace("OemPlus",  "=")
            .Replace("OemMinus", "-")
            .Replace("OemComma", ",")
            .Replace("OemPeriod", ".")
            .Replace("OemSlash", "/")
            .Replace("OemSemicolon", ";")
            .Replace("OemOpenBrackets",  "[")
            .Replace("OemCloseBrackets", "]")
            .Replace("PageUp",   "PgUp")
            .Replace("PageDown", "PgDn")
            .Replace("D0", "0").Replace("D1", "1").Replace("D2", "2")
            .Replace("D3", "3").Replace("D4", "4").Replace("D5", "5")
            .Replace("D6", "6").Replace("D7", "7").Replace("D8", "8").Replace("D9", "9");
    }

    // Handles ALL custom keyboard shortcuts via the tunnelling PreviewKeyDown
    // event.  This fires before any focused child (e.g. RichTextBox) can
    // consume the key, so page-navigation and speech commands work regardless
    // of where focus is.
    private void MainWindow_PreviewKeyDown(object sender, KeyEventArgs e)
    {
        // Browse mode (Phase 5) consumes bare H/T/L/Q/G/1-6 (and Shift+ for
        // reverse) before any other key dispatch. Returns true when handled.
        if (HandleBrowseModeKey(e)) return;

        // F6 owns pane switching. Block Tab / Shift+Tab from ESCAPING the
        // current pane in every non-editor pane — the user must press F6 to
        // move between the page sidebar, editor, scrollbar, outline, styles
        // pane, toolbar, and status bar. Editor is exempt: Tab there inserts
        // a tab stop (handled in ScanMasterRichTextBox.OnPreviewKeyDown,
        // which fires AFTER this tunnel handler when focus is inside the
        // editor — we deliberately let it through by not marking Handled).
        if (e.Key == Key.Tab && !IsFocusInsideEditor())
        {
            e.Handled = true;
            return;
        }

        if (_keyboard is null) return;

        var chord   = KeyboardManager.BuildChord(e);
        var feature = _keyboard.Dispatch(e);
        AppLogger.Debug("Key", "PreviewKeyDown chord='{0}'  feature='{1}'", chord, feature ?? "(none)");

        if (feature is null) return;

        // Bold / Italic / Underline are handled by InputBindings → EditingCommands.
        // Don't intercept them here or they'll fire twice.
        if (feature is "format.bold" or "format.italic" or "format.underline") return;

        var map = BuildFeatureCommandMap();
        ICommand? cmd  = null;
        object?   param = null;

        if (feature.StartsWith("format.heading") &&
            int.TryParse(feature.Last().ToString(), out var lvl))
        {
            cmd   = ApplyHeadingCommand;
            param = lvl.ToString();
        }
        else if (feature == "format.normal")
        {
            cmd   = ApplyHeadingCommand;
            param = "0";
        }
        else if (feature.StartsWith("style.", StringComparison.OrdinalIgnoreCase))
        {
            var name = feature.Substring("style.".Length);
            ApplyNamedStyle(name);
            e.Handled = true;
            return;
        }
        else
        {
            map.TryGetValue(feature, out cmd);
        }

        AppLogger.Debug("Key", "  → cmd={0}  param={1}", cmd?.GetType().Name ?? "null", param ?? "(null)");

        if (cmd is null) return;
        if (!cmd.CanExecute(param)) return;

        e.Handled = true;
        cmd.Execute(param);
        AppLogger.Debug("Key", "  → executed");
    }

    private void ApplyStyleFromCombo()
    {
        var name = (StyleCombo.SelectedItem as string) ?? StyleCombo.Text;
        ApplyNamedStyle(name);
    }

    /// <summary>
    /// Apply a named style to the editor. Paragraph styles (and linked styles
    /// with no in-paragraph selection) apply to the paragraph; character styles
    /// (and linked styles with a selection) apply to the selected runs.
    /// </summary>
    public void ApplyNamedStyle(string? name)
    {
        var model = ActiveModel;
        var view  = ActiveView;
        if (model is null || view is null || string.IsNullOrWhiteSpace(name)) return;

        // Resolve the style; unknown typed names are ignored.
        if (!model.Dom.Styles.TryGetValue(name, out var styleDef)) return;
        name = styleDef.Name; // normalise casing

        var editor = view.NativeEditor;
        var (selStart, selEnd) = editor.DebugGetSelection();
        bool hasSelection = selStart != selEnd;

        // Phase 7 audit fix: character/linked styles are now applied by
        // pushing the style's own Bold/Italic/Underline/FontFace/FontSize/
        // Colour directly onto the selection via the same setters the
        // Format menu already uses -- reusing the Phase 7 character-format
        // round-trip fix (ExtractRuns now reads these back), so unlike the
        // old "not supported yet" placeholder, this now actually persists.
        // Known, deliberately-accepted narrower parity than paragraph
        // styles: TOM has no per-character "style identity" slot the way
        // ITextPara.Style gives paragraphs, so the STYLE NAME itself does
        // not round-trip -- re-extracting produces a Dom.Run with the right
        // visual formatting but no record that it came from this named
        // style (same class of gap as Phase 2's already-accepted Quote/Code
        // block-kind gap).
        if (styleDef.StyleType == "character" || (styleDef.StyleType == "linked" && hasSelection))
        {
            if (styleDef.Bold.HasValue)      editor.SetSelectionBold(styleDef.Bold.Value);
            if (styleDef.Italic.HasValue)    editor.SetSelectionItalic(styleDef.Italic.Value);
            if (styleDef.Underline.HasValue) editor.SetSelectionUnderline(styleDef.Underline.Value);
            if (!string.IsNullOrEmpty(styleDef.FontFace)) editor.SetSelectionFontFamily(styleDef.FontFace);
            if (styleDef.FontSize.HasValue)  editor.SetSelectionFontSize(styleDef.FontSize.Value / 2f);
            if (!string.IsNullOrEmpty(styleDef.Colour) && ParseHexRgbForStyle(styleDef.Colour) is { } rgb)
                editor.SetSelectionForegroundColor(rgb);
            model.MarkDirty();
            StatusFile.Text = $"Applied character style: {name} (formatting only -- style name isn't tracked).";
            return;
        }

        var lvl = name.StartsWith("Heading ") && int.TryParse(name[8..], out var n) ? n : 0;
        if (lvl > 0) editor.SetSelectionHeadingLevel(lvl);
        else editor.SetSelectionParagraphStyleName(name);
        model.MarkDirty();
        StatusFile.Text = $"Applied style: {name}";
    }

    private static int? ParseHexRgbForStyle(string hex)
    {
        var s = hex.TrimStart('#');
        return int.TryParse(s, System.Globalization.NumberStyles.HexNumber,
            System.Globalization.CultureInfo.InvariantCulture, out var v) ? v : null;
    }

    /// <summary>Populate the Apply-Styles combo from the active document's styles
    /// (Recommended set), preserving the current text.</summary>
    private void PopulateStyleCombo()
    {
        _suppressStyleComboEvent = true;
        var current = StyleCombo.Text;
        StyleCombo.Items.Clear();
        var dom = ActiveModel?.Dom;
        if (dom is not null)
        {
            foreach (var s in dom.Styles.Values
                         .Where(s => s.QuickStyle && !s.Hidden)
                         .OrderBy(s => s.Name, StringComparer.OrdinalIgnoreCase))
                StyleCombo.Items.Add(s.Name);
        }
        StyleCombo.Text = current;
        _suppressStyleComboEvent = false;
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
        var ver = System.Reflection.Assembly.GetExecutingAssembly().GetName().Version;
        string version = ver is null ? "" : $"{ver.Major}.{ver.Minor}.{ver.Build}";

        // Locate the bundled LICENSE file (next to ScanMaster.exe, or in repo root
        // when running from source).
        string licenseText = "License file not found.";
        foreach (var candidate in new[]
        {
            System.IO.Path.Combine(AppDomain.CurrentDomain.BaseDirectory, "LICENSE"),
            System.IO.Path.Combine(AppDomain.CurrentDomain.BaseDirectory, "..", "LICENSE"),
            System.IO.Path.Combine(AppDomain.CurrentDomain.BaseDirectory, "..", "..", "..", "LICENSE"),
        })
        {
            try { if (System.IO.File.Exists(candidate)) { licenseText = System.IO.File.ReadAllText(candidate); break; } }
            catch { }
        }

        var win = new Window
        {
            Title = "About ScanMaster",
            Width = 560, Height = 520,
            Owner = this,
            WindowStartupLocation = WindowStartupLocation.CenterOwner,
            ShowInTaskbar = false,
        };
        AutomationProperties.SetName(win, "About ScanMaster");

        var root = new DockPanel { Margin = new Thickness(12) };

        var header = new StackPanel { Margin = new Thickness(0, 0, 0, 8) };
        header.Children.Add(new TextBlock { Text = "ScanMaster", FontSize = 18, FontWeight = FontWeights.Bold });
        header.Children.Add(new TextBlock { Text = $"Version {version}" });
        header.Children.Add(new TextBlock { Text = "Accessible word processor for Windows. C# / WPF / .NET 8.", Margin = new Thickness(0, 4, 0, 0), TextWrapping = TextWrapping.Wrap });
        header.Children.Add(new TextBlock { Text = "Copyright © 2026 Deenadayalan Moodley.", Margin = new Thickness(0, 4, 0, 0) });
        DockPanel.SetDock(header, Dock.Top);
        root.Children.Add(header);

        // A copyable "ScanMaster <version>" row so users can paste exact build info into a bug report.
        var versionPanel = new DockPanel { Margin = new Thickness(0, 4, 0, 8) };
        var versionLabel = new TextBlock { Text = "_App name & version: ", VerticalAlignment = VerticalAlignment.Center, Margin = new Thickness(0, 0, 6, 0) };
        DockPanel.SetDock(versionLabel, Dock.Left);
        versionPanel.Children.Add(versionLabel);
        var copyBtn = new Button { Content = "Cop_y", MinWidth = 70, Margin = new Thickness(6, 0, 0, 0), Padding = new Thickness(8, 2, 8, 2) };
        AutomationProperties.SetName(copyBtn, "Copy app name and version to clipboard");
        var versionText = "ScanMaster " + version;
        var versionBox = new TextBox
        {
            Text = versionText,
            IsReadOnly = true,
            IsReadOnlyCaretVisible = true,
            IsTabStop = true,
            TabIndex = 1,
            FontFamily = new System.Windows.Media.FontFamily("Consolas"),
        };
        AutomationProperties.SetName(versionBox, "App name and version, read-only");
        versionLabel.SetValue(System.Windows.Controls.Label.TargetProperty, versionBox);
        copyBtn.TabIndex = 2;
        // Order matters: in a DockPanel, Tab walks children in declaration
        // order, so add versionBox first, then copyBtn, to make focus flow
        // Version → Copy without relying on TabIndex alone.
        DockPanel.SetDock(copyBtn, Dock.Right);
        versionPanel.Children.Add(versionBox);
        versionPanel.Children.Add(copyBtn);
        copyBtn.Click += (_, _) =>
        {
            try { Clipboard.SetText(versionText); }
            catch { }
        };
        DockPanel.SetDock(versionPanel, Dock.Top);
        root.Children.Add(versionPanel);

        var licenseLabel = new TextBlock { Text = "License (MIT):", FontWeight = FontWeights.SemiBold, Margin = new Thickness(0, 4, 0, 4) };
        DockPanel.SetDock(licenseLabel, Dock.Top);
        root.Children.Add(licenseLabel);

        var btnPanel = new StackPanel { Orientation = Orientation.Horizontal, HorizontalAlignment = HorizontalAlignment.Right, Margin = new Thickness(0, 8, 0, 0) };
        var okBtn = new Button { Content = "_Close", IsDefault = true, IsCancel = true, MinWidth = 80, Padding = new Thickness(8, 2, 8, 2), TabIndex = 4 };
        AutomationProperties.SetName(okBtn, "Close About dialog");
        okBtn.Click += (_, _) => win.Close();
        btnPanel.Children.Add(okBtn);
        DockPanel.SetDock(btnPanel, Dock.Bottom);
        root.Children.Add(btnPanel);

        var licenseBox = new TextBox
        {
            Text = licenseText,
            IsReadOnly = true,
            IsReadOnlyCaretVisible = true,
            IsTabStop = true,
            TabIndex = 3,
            AcceptsReturn = true,
            VerticalScrollBarVisibility = ScrollBarVisibility.Auto,
            HorizontalScrollBarVisibility = ScrollBarVisibility.Auto,
            FontFamily = new System.Windows.Media.FontFamily("Consolas"),
            TextWrapping = TextWrapping.Wrap,
        };
        AutomationProperties.SetName(licenseBox, "Copyright and license text, read-only");
        root.Children.Add(licenseBox);

        // Focus the version textbox once layout settles — Input priority gives
        // WPF time to construct visual peers so NVDA announces the first stop.
        win.Loaded += (_, _) => win.Dispatcher.BeginInvoke(
            new Action(() => { versionBox.Focus(); versionBox.SelectAll(); }),
            System.Windows.Threading.DispatcherPriority.Input);

        win.Content = root;
        win.ShowDialog();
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
        StyleCombo.SelectedItem = null;
        for (int i = 0; i < StyleCombo.Items.Count; i++)
        {
            if (StyleCombo.Items[i] as string == styleName)
            {
                StyleCombo.SelectedIndex = i;
                break;
            }
        }
        // Keep the editable text in sync even when the style is not in the list.
        StyleCombo.Text = styleName;
        // Mirror the current style into the Styles pane (without applying).
        StylesPaneCtrl.HighlightStyle(styleName);
        // StatusStyle.Text is owned by the StyleAtCaretChanged live-region handler.
        // Setting it here would double-fire the assertive live region on every keypress.
        _suppressStyleComboEvent = false;
    }

    private void RefreshPageSidebar()
    {
        _pageSidebarItems.Clear();
        var model = ActiveModel;
        if (model is null) return;
        for (int i = 0; i < model.Dom.Pages.Count; i++)
        {
            _pageSidebarItems.Add(new PageSidebarItem
            {
                Label = $"Page {i + 1}",
                Index = i,
            });
        }
        if (model.Dom.Pages.Count > 0 && _pageSidebar is { } lv)
            lv.SelectedIndex = ActiveView?.CurrentPageIndex ?? 0;
        StatusPage.Text = $"Page {(ActiveView?.CurrentPageIndex ?? 0) + 1} of {model.Dom.Pages.Count}";
        ActiveView?.UpdateSlider();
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
        // Check for unsaved changes first (may cancel the close).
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

        AppLogger.Info("App", "Window closing — releasing resources");

        // Stop speech immediately on the UI thread (fast).
        try { _speech.Stop(); }
        catch (Exception ex) { AppLogger.Warn("Speech", ex, "Stop() threw during shutdown"); }

        // Dispose speech engines on a background thread — COM/WinRT cleanup
        // can block for several seconds if we do it on the UI thread.
        var speechRef = _speech;
        var thread = new System.Threading.Thread(() =>
        {
            try   { speechRef.Dispose(); }
            catch (Exception ex) { AppLogger.Warn("Speech", ex, "Dispose() threw during shutdown"); }
        }) { IsBackground = true, Name = "SpeechDispose" };
        thread.Start();
        // Give it up to 2 s; if it hasn't finished we let the process exit anyway.
        thread.Join(TimeSpan.FromSeconds(2));

        try { _prefs.Dispose(); }
        catch (Exception ex) { AppLogger.Warn("Prefs", ex, "Prefs.Dispose() threw during shutdown"); }

        AppLogger.Shutdown();

        // Ensure the process exits cleanly even if any background thread
        // is still blocked (e.g. a hung COM call).
        System.Threading.ThreadPool.QueueUserWorkItem(_ =>
        {
            System.Threading.Thread.Sleep(500);
            Environment.Exit(0);
        });
    }

    private void DocumentTabs_SelectionChanged(object sender, SelectionChangedEventArgs e)
    {
        UpdateTitle();
        RefreshPageSidebar();
        RefreshOutlinePanel();
        RefreshStylesPane();
        UpdateWordCountStatus();
        // Newly-active editor inherits browse-mode state (read-only when on).
        ApplyBrowseModeToActiveEditor();
        UpdateStyleCombo(GetActiveEditorStyleName());
        // Re-assert the StatusBar's place in the UIA tree. Without this NVDA+End
        // goes silent after the first document is opened — the editor's
        // RichTextBoxAutomationPeer shadows the StatusBar in NVDA's cached
        // traversal until something forces a structure-changed event.
        Dispatcher.BeginInvoke(new Action(() => MainStatusBar.RefreshAccessibilityRegistration()),
            System.Windows.Threading.DispatcherPriority.ContextIdle);
    }

    private void Editor_SelectionChanged(object sender, RoutedEventArgs e)
    {
        UpdateLineColumn();
        if (ActiveView is null) return;
        UpdateStyleCombo(GetActiveEditorStyleName());
    }

    /// <summary>Updates the status bar's line/column indicator from the
    /// caret. Native-editor port: RichEdit paragraphs (delimited by '\r')
    /// stand in for "line" the same way the rest of this pass approximates
    /// line/paragraph (RichEdit has no wrapped-display-line concept to
    /// query), and column counts characters from that paragraph's start --
    /// no separate "invisible style label run" concept exists in the
    /// native editor's plain-text model, so the old code's ImageAltRunTag
    /// exclusion has no equivalent to port (nothing to exclude).</summary>
    private void UpdateLineColumn()
    {
        var ed = ActiveView?.NativeEditor;
        if (ed is null) return;

        string full = ed.GetTextRange(0, -1);
        int caret = Math.Clamp(ed.DebugGetSelection().Start, 0, full.Length);

        int line = 1;
        int lineStart = 0;
        for (int i = 0; i < caret; i++)
            if (full[i] == '\r') { line++; lineStart = i + 1; }

        int col = caret - lineStart + 1;
        StatusLineCol.Text = $"Line {line}, Col {col}";
    }

    private void Editor_TextChanged(object sender, TextChangedEventArgs e)
    {
        // Do not mark dirty for TextChanged events fired by programmatic page
        // loads (LoadCurrentPage, NavigateToPage).  Only user typing should dirty
        // the document.  DocumentView.IsLoadingPage is true during those loads.
        if (ActiveView?.IsLoadingPage != true)
            ActiveModel?.MarkDirty();
        UpdateTitle();
        UpdateWordCountStatus();
    }

    /// <summary>Updates the status-bar word count from the active editor's
    /// current page (lightweight estimate, not the async full-document count
    /// from ShowWordCount()). Called on text change AND on tab switch/close so
    /// the count never lingers from a document that's no longer active.</summary>
    private void UpdateWordCountStatus()
    {
        if (ActiveView?.NativeEditor is { } ed)
        {
            var text = ed.GetTextRange(0, -1);
            var wc = text.Split(new[] { ' ', '\t', '\n', '\r' },
                StringSplitOptions.RemoveEmptyEntries).Length;
            StatusWords.Text = $"{wc} word{(wc == 1 ? "" : "s")}";
        }
        else
        {
            StatusWords.Text = "0 words";
        }
    }

    private void StyleCombo_SelectionChanged(object sender, SelectionChangedEventArgs e)
    {
        if (_suppressStyleComboEvent) return;
        if (StyleCombo.SelectedItem is string styleName)
            ApplyNamedStyle(styleName);
    }

    private void StyleCombo_KeyDown(object sender, KeyEventArgs e)
    {
        if (e.Key == Key.Enter)
        {
            ApplyNamedStyle((StyleCombo.SelectedItem as string) ?? StyleCombo.Text);
            ActiveView?.NativeEditor.Focus();
            e.Handled = true;
        }
    }

    /// <summary>Raises a UIA notification so NVDA speaks <paramref name="text"/>.
    /// Same pattern as App.xaml.cs's global spacebar announcement — WPF's
    /// RichTextBox doesn't expose the UIA StyleName text attribute the way
    /// Word's document does, so NVDA's own "Report style" formatting-change
    /// detection (which reads that attribute off the caret's text range) has
    /// nothing to key off in this control today, and a manual notification
    /// is the only way to get named-style changes spoken at all. That's also
    /// exactly why this can't honour NVDA's "Report style" checkbox the way
    /// Word does — this bypasses that setting by design, not by bug, and
    /// making it truly setting-aware would need a custom ITextRangeProvider
    /// exposing UIA_StyleNameAttributeId (a real follow-up; WPF's RichTextBox
    /// automation peer wraps a sealed internal TextRangeAdaptor that doesn't
    /// support adding attributes).
    ///
    /// AutomationNotificationProcessing.CurrentThenMostRecent (not
    /// MostRecent) so this queues behind whatever NVDA is already speaking
    /// instead of interrupting it — MostRecent was cutting off in-progress
    /// NVDA speech (e.g. mid-sentence Say-All output, typed-character echo)
    /// every time the caret crossed a style boundary.</summary>
    private static void AnnounceToScreenReader(UIElement element, string text)
    {
        try
        {
            var peer = UIElementAutomationPeer.FromElement(element)
                    ?? UIElementAutomationPeer.CreatePeerForElement(element);
            peer?.RaiseNotificationEvent(
                AutomationNotificationKind.Other,
                AutomationNotificationProcessing.CurrentThenMostRecent,
                text,
                "editor.style");
        }
        catch
        {
            // RaiseNotificationEvent throws on Windows < 10 1809 — swallow.
        }
    }

    /// <summary>Move focus to the Apply-Styles combo (Word's Ctrl+Shift+S).</summary>
    private void FocusStyleCombo()
    {
        StyleCombo.Focus();
        StyleCombo.IsDropDownOpen = true;
    }

    private void ZoomCombo_SelectionChanged(object sender, SelectionChangedEventArgs e)
    {
        if (_suppressZoomComboEvent) return;
        var text = (ZoomCombo.SelectedItem as ComboBoxItem)?.Content as string ?? ZoomCombo.Text;
        text = text.TrimEnd('%');
        if (int.TryParse(text, out var pct)) SetZoom(pct);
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
        => MainGrid.ColumnDefinitions[0].Width = MenuSidebar.IsChecked ? new GridLength(160) : new GridLength(0);

    private void MenuOutline_Click(object sender, RoutedEventArgs e)
    {
        if (MenuOutline.IsChecked)
        {
            MainGrid.ColumnDefinitions[4].Width = new GridLength(220);
            OutlineSplitter.IsEnabled = true;
            RefreshOutlinePanel();
        }
        else
        {
            MainGrid.ColumnDefinitions[4].Width = new GridLength(0);
            OutlineSplitter.IsEnabled = false;
        }
    }

    private void MenuContinuous_Click(object sender, RoutedEventArgs e)
    {
        if (ActiveView is not { } view) return;
        view.SetContinuous(MenuContinuous.IsChecked);
    }

    private void MenuStylesPane_Click(object sender, RoutedEventArgs e) => ToggleStylesPane();

    private void ToggleStylesPane()
    {
        var show = MenuStylesPane.IsChecked;
        MainGrid.ColumnDefinitions[6].Width = show ? new GridLength(220) : new GridLength(0);
        StylesSplitter.IsEnabled = show;
        if (show) StylesPaneCtrl.Refresh(ActiveModel?.Dom);
    }

    private void RefreshStylesPane()
    {
        if (MenuStylesPane.IsChecked)
            StylesPaneCtrl.Refresh(ActiveModel?.Dom);
        PopulateStyleCombo();
    }

    private void RefreshOutlinePanel()
    {
        if (!MenuOutline.IsChecked) return;
        OutlinePanelCtrl.SetDocumentView(ActiveView);
        OutlinePanelCtrl.Refresh(ActiveModel?.Dom);
    }

    // -----------------------------------------------------------------
    // Print Preview
    // -----------------------------------------------------------------

    private void ShowPrintPreview()
    {
        var model = ActiveModel;
        if (model is null) return;
        var styles = Application.Current.Resources.MergedDictionaries.Count > 0
            ? Application.Current.Resources.MergedDictionaries[0]
            : null;
        var dlg = new Dialogs.PrintPreviewDialog(model.Dom, model.Title, styles)
        {
            Owner = this,
            WindowStartupLocation = WindowStartupLocation.CenterOwner,
        };
        dlg.ShowDialog();
    }

    // -----------------------------------------------------------------
    // Accessibility Templates
    // -----------------------------------------------------------------

    private void TemplateMenuItem_Click(object sender, RoutedEventArgs e)
    {
        if (sender is not MenuItem mi) return;
        var tag = mi.Tag as string ?? "default";
        _activeTemplate = tag;

        // Uncheck all template items
        TmplDefault.IsChecked     = false;
        TmplLowVision.IsChecked   = false;
        TmplDyslexia.IsChecked    = false;
        TmplHighContrast.IsChecked = false;
        TmplScreenReader.IsChecked = false;
        mi.IsChecked = true;

        ApplyTemplate(tag);
    }

    // Phase 7 audit fix: RichEdit has no "view-only, doesn't touch content"
    // font/foreground concept the way WPF FlowDocument's inherited
    // FontFamily/Foreground did (every character in RichEdit always carries
    // an explicit font/color) -- so unlike the old editor, applying a
    // template here is a REAL edit: it uses SetWholeDocumentFontAndColor
    // (Font.Name/Size/ForeColor swept across Range(0, length)), which is
    // undoable via Ctrl+Z and persists in the saved document unless
    // reverted. Background color has a genuine non-destructive equivalent
    // (EM_SETBKGNDCOLOR) and is applied via SetBackgroundColor instead.
    // WPF FontSize is in device-independent 1/96" units; RichEdit's
    // Font.Size is in real points (1/72"), hence the *0.75 conversion below.
    private void ApplyTemplate(string tag)
    {
        var editor = ActiveView?.NativeEditor;
        if (editor is null) return;
        var model = ActiveModel;

        string name;
        switch (tag)
        {
            case "low_vision":
                editor.SetWholeDocumentFontAndColor("Arial", 20 * 0.75f, 0x000000);
                editor.SetBackgroundColor(0xFFFFFF);
                name = "Low Vision";
                break;

            case "dyslexia":
                // OpenDyslexic if installed; fall back to a rounded sans-serif
                editor.SetWholeDocumentFontAndColor("OpenDyslexic, Comic Sans MS, Arial Rounded MT Bold", 15 * 0.75f, 0x000000);
                editor.SetBackgroundColor(0xFFFBD0); // cream
                name = "Dyslexia";
                break;

            case "high_contrast":
                editor.SetWholeDocumentFontAndColor("Segoe UI", 14 * 0.75f, 0xFFFFFF);
                editor.SetBackgroundColor(0x000000);
                name = "High Contrast";
                break;

            case "screen_reader":
                // Simplified: no fancy colours, no decorative elements
                editor.SetWholeDocumentFontAndColor("Segoe UI", 13 * 0.75f, 0x000000);
                editor.SetBackgroundColor(0xFFFFFF);
                name = "Screen Reader";
                break;

            default: // "default"
                editor.SetWholeDocumentFontAndColor("Times New Roman", 12 * 0.75f, 0x000000);
                editor.SetBackgroundColor(null);
                name = "Default";
                break;
        }

        model?.MarkDirty();
        StatusFile.Text = $"Applied {name} template — undo with Ctrl+Z.";
    }

    // -----------------------------------------------------------------
    // Edit — Paste Plain Text / Go to Line
    // -----------------------------------------------------------------

    private void PastePlainText()
    {
        var editor = ActiveView?.NativeEditor;
        if (editor is null) return;
        if (!Clipboard.ContainsText()) return;
        var text = Clipboard.GetText(TextDataFormat.UnicodeText);
        editor.InsertTextAtCaret(text);
    }

    // "Line" here means paragraph (a run of text between '\r's), same unit
    // RichEdit's own buffer uses -- unlike the old WPF version, which counted
    // rendered/wrapped display lines via TextPointer.GetLineStartPosition.
    // RichEdit exposes no wrapped-display-line API, so this is a deliberate,
    // narrower-but-still-useful approximation, not a silently dropped feature.
    private void ShowGoToLine()
    {
        var editor = ActiveView?.NativeEditor;
        if (editor is null) return;
        var dlg = new GoToLineDialog { Owner = this };
        if (dlg.ShowDialog() != true) return;
        int line = dlg.LineNumber;
        if (line < 1) return;

        int length = editor.GetDocumentLength();
        var text = editor.GetTextRange(0, length);
        int offset = 0;
        int currentLine = 1;
        while (currentLine < line)
        {
            int idx = text.IndexOf('\r', offset);
            if (idx < 0) { offset = text.Length; break; }
            offset = idx + 1;
            currentLine++;
        }
        editor.Select(offset, offset);
        editor.Focus();
    }

    // -----------------------------------------------------------------
    // Insert — Hyperlink, Table of Contents
    // -----------------------------------------------------------------

    /// <summary>Phase 6 (Tier 2): inserts the display text at the caret via
    /// InsertTextAtCaret -- NOT a full port, a deliberately scoped-down one.
    /// Real research finding, not assumed: `ScanMaster.Core.Dom.Run` has NO
    /// hyperlink/URL field at all, so even the OLD WPF `Hyperlink` inline
    /// never actually round-tripped through Save/Load either -- it only
    /// ever existed transiently in the live FlowDocument, silently
    /// discarded on save/reopen. Given that low existing bar, matching
    /// parity just means the display text lands in the document. Real
    /// click-to-navigate needs RichEdit's CFE_LINK character effect +
    /// EN_LINK notification (ENM_LINK event mask, WM_NOTIFY handling) --
    /// genuine new subsystem work, not a quick primitive, so it's left
    /// deferred rather than guessed at.</summary>
    private void InsertHyperlink()
    {
        var editor = ActiveView?.NativeEditor;
        if (editor is null) return;
        var dlg = new Dialogs.HyperlinkDialog { Owner = this };
        if (dlg.ShowDialog() != true) return;

        var uri = dlg.Url;
        var displayText = string.IsNullOrWhiteSpace(dlg.DisplayText)
            ? uri
            : dlg.DisplayText;

        editor.InsertTextAtCaret(displayText);
    }

    // Opens a document-controlled URL via the shell, but only for known-safe
    // schemes. Other schemes (file:, javascript:, custom protocol handlers, …)
    // are confirmed with the user first, since launching them with
    // UseShellExecute can run arbitrary local handlers.
    private void LaunchUriSafely(Uri uri)
    {
        if (uri is null) return;
        var scheme = uri.Scheme.ToLowerInvariant();
        var allowed = scheme is "http" or "https" or "mailto";
        if (!allowed)
        {
            var ok = MessageBox.Show(
                $"This link uses the '{scheme}' scheme, which can run programs or open " +
                $"local files on your computer:\n\n{uri.AbsoluteUri}\n\nOpen it anyway?",
                "Open Link", MessageBoxButton.YesNo, MessageBoxImage.Warning,
                MessageBoxResult.No);
            if (ok != MessageBoxResult.Yes) return;
        }
        try
        {
            System.Diagnostics.Process.Start(
                new System.Diagnostics.ProcessStartInfo(uri.AbsoluteUri) { UseShellExecute = true });
        }
        catch (Exception ex)
        {
            MessageBox.Show($"Could not open the link:\n{ex.Message}", "Open Link",
                MessageBoxButton.OK, MessageBoxImage.Error);
        }
    }

    /// <summary>Phase 6 (Tier 2): ported to the native editor as plain
    /// paragraphs (one per line, '\r'-delimited) with real per-entry indent
    /// via the new SetSelectionLeftIndent (twips -- 1 DIP = 15 twips, same
    /// conversion ShowParagraphDialog already established) instead of WPF
    /// Paragraph.Margin/FontWeight objects.</summary>
    private void InsertTableOfContents()
    {
        var model = ActiveModel;
        var editor = ActiveView?.NativeEditor;
        if (model is null || editor is null) return;

        // Gather all heading blocks across all pages
        var entries = new List<(int Level, string Text, int PageNum)>();
        for (int pi = 0; pi < model.Dom.Pages.Count; pi++)
        {
            foreach (var block in model.Dom.Pages[pi].Blocks)
            {
                if (block.BlockKind != ScanMaster.Core.Dom.BlockType.Heading) continue;
                var text = string.Concat(block.Runs.Select(r => r.Text)).Trim();
                if (!string.IsNullOrEmpty(text))
                    entries.Add((block.Level, text, pi + 1));
            }
        }

        if (entries.Count == 0)
        {
            MessageBox.Show("No headings found in the document. Add Heading 1–6 paragraphs first.",
                "Table of Contents", MessageBoxButton.OK, MessageBoxImage.Information);
            return;
        }

        int start = editor.DebugGetSelection().Start;
        const string headingText = "Table of Contents";
        var sb = new System.Text.StringBuilder();
        sb.Append(headingText).Append('\r');
        foreach (var (level, text, page) in entries)
            sb.Append($"{text}  —  p.{page}").Append('\r');
        editor.InsertTextAtCaret(sb.ToString());

        editor.Select(start, start + headingText.Length);
        editor.SetSelectionBold(true);
        editor.SetSelectionFontSize(16f);

        int pos = start + headingText.Length + 1;
        foreach (var (level, text, page) in entries)
        {
            string line = $"{text}  —  p.{page}";
            editor.Select(pos, pos + line.Length);
            editor.SetSelectionLeftIndent((int)((level - 1) * 20.0 * 15));
            pos += line.Length + 1;
        }
        editor.Select(pos, pos);
        model.MarkDirty();
        RefreshOutlinePanel();
    }

    // -----------------------------------------------------------------
    // Format — Change Case, Strikethrough
    // -----------------------------------------------------------------

    private void ChangeCase_Click(object sender, RoutedEventArgs e)
    {
        if (sender is not MenuItem mi) return;
        var editor = ActiveView?.NativeEditor;
        if (editor is null) return;
        var (selStart, selEnd) = editor.DebugGetSelection();
        if (selStart >= selEnd) return;

        var text    = editor.GetTextRange(selStart, selEnd);
        var newText = (mi.Tag as string) switch
        {
            "upper"    => text.ToUpper(),
            "lower"    => text.ToLower(),
            "title"    => System.Globalization.CultureInfo.CurrentCulture.TextInfo.ToTitleCase(text.ToLower()),
            "toggle"   => new string(text.Select(c => char.IsUpper(c) ? char.ToLower(c) : char.ToUpper(c)).ToArray()),
            "sentence" => char.ToUpper(text[0]) + text[1..].ToLower(),
            _          => text,
        };
        editor.ReplaceRange(selStart, selEnd, newText);
    }

    private void ToggleStrikethrough()
    {
        var editor = ActiveView?.NativeEditor;
        if (editor is null) return;
        var (selStart, selEnd) = editor.DebugGetSelection();
        if (selStart >= selEnd) return;

        bool hasStrike = editor.GetSelectionStrikethrough() == true;
        editor.SetSelectionStrikethrough(!hasStrike);
    }

    // -----------------------------------------------------------------
    // Speech Rate / Volume
    // -----------------------------------------------------------------

    // Speech rate is stored, displayed, and applied on the SAPI scale
    // (−10..+10, 0 = normal) end-to-end. Engines map this to their native
    // ranges internally (SAPI5 direct, WinRT 0.5–4.0, Supertonic 0.5–3.0).

    private void AdjustSpeechRate(int delta)
    {
        _speechRate = Math.Clamp(_speechRate + delta, -10, 10);
        ApplyRateToSpeechAndPrefs(_speechRate);
        UpdateSpeechStatus();
    }

    private void ResetSpeechRate()
    {
        _speechRate = 0;
        ApplyRateToSpeechAndPrefs(_speechRate);
        UpdateSpeechStatus();
    }

    private void ApplyRateToSpeechAndPrefs(int sapiRate)
    {
        _speech.SetRate(sapiRate);
        _prefs.SetSetting("prefs.speech_rate", sapiRate.ToString());
        // prefs.speech_sapi_rate is no longer used — single source of truth
        // is prefs.speech_rate, always on the SAPI scale.
    }

    private void AdjustSpeechVolume(int delta)
    {
        _speechVolume = Math.Clamp(_speechVolume + delta, 0, 100);
        _speech.SetVolume(_speechVolume);
        _prefs.SetSetting("prefs.speech_volume", _speechVolume.ToString());
        UpdateSpeechStatus();
    }

    private void ResetSpeechVolume()
    {
        _speechVolume = 100;
        _speech.SetVolume(_speechVolume);
        _prefs.SetSetting("prefs.speech_volume", _speechVolume.ToString());
        UpdateSpeechStatus();
    }

    private void UpdateSpeechStatus()
        => StatusSpeech.Text = $"Rate:{_speechRate:+#;-#;0}  Vol:{_speechVolume}%";

    /// <summary>One-time migration of the pre-v2.15.11 speech-rate storage scheme:
    /// reads prefs.speech_rate (was WPM) and prefs.speech_sapi_rate (the SAPI
    /// scale value when SAPI5 was active), and rewrites prefs.speech_rate as
    /// the single source of truth on the SAPI scale (−10..+10). The legacy
    /// SAPI key is removed so future reads see only one value.</summary>
    private int MigrateSpeechRatePrefIfNeeded()
    {
        // If prefs.speech_sapi_rate exists, it was the canonical SAPI value
        // for SAPI5 — prefer it and clear the dead key.
        var sapiRaw = _prefs.GetSetting("prefs.speech_sapi_rate");
        if (sapiRaw is not null && int.TryParse(sapiRaw, out var sapiVal))
        {
            sapiVal = Math.Clamp(sapiVal, -10, 10);
            _prefs.SetSetting("prefs.speech_rate", sapiVal.ToString());
            _prefs.SetSetting("prefs.speech_sapi_rate", "");
            return sapiVal;
        }
        // Otherwise read prefs.speech_rate. If it's already in [-10,+10],
        // it's a SAPI value. If it's outside that range, it's a legacy WPM
        // value (50–600 in older builds) — convert and rewrite.
        var raw = _prefs.GetSetting("prefs.speech_rate");
        if (raw is null) return 0;
        if (!int.TryParse(raw, out var v)) return 0;
        if (v >= -10 && v <= 10) return v;
        // Legacy WPM → SAPI: invert (sapi-1..+1 -> wpm 175..225) approximately
        // using the previous (wpm-200)/25 formula. Clamp the result.
        int converted = Math.Clamp((v - 200) / 25, -10, 10);
        _prefs.SetSetting("prefs.speech_rate", converted.ToString());
        return converted;
    }

    // -----------------------------------------------------------------
    // Page management
    // -----------------------------------------------------------------

    private void PageInsertAfter()
    {
        var model = ActiveModel; var view = ActiveView;
        if (model is null || view is null) return;
        view.SaveCurrentPage();
        model.InsertPageAfter(view.CurrentPageIndex);
        RefreshPageSidebar();
        RefreshOutlinePanel();
        view.NavigateToPage(view.CurrentPageIndex + 1);
        UpdateStatusPage();
    }

    private void PageInsertBefore()
    {
        var model = ActiveModel; var view = ActiveView;
        if (model is null || view is null) return;
        view.SaveCurrentPage();
        model.InsertPageBefore(view.CurrentPageIndex);
        RefreshPageSidebar();
        RefreshOutlinePanel();
        view.NavigateToPage(view.CurrentPageIndex);
        UpdateStatusPage();
    }

    private void PageCopy()
    {
        var model = ActiveModel; var view = ActiveView;
        if (model is null || view is null) return;
        view.SaveCurrentPage();
        model.CopyPage(view.CurrentPageIndex);
        RefreshPageSidebar();
        view.NavigateToPage(view.CurrentPageIndex + 1);
        UpdateStatusPage();
    }

    private void PageDelete()
    {
        var model = ActiveModel; var view = ActiveView;
        if (model is null || view is null) return;
        if (model.Dom.Pages.Count == 1)
        {
            // Last page: blank it instead of removing
            MessageBox.Show("Cannot delete the only page. The page content has been cleared.",
                "Delete Page", MessageBoxButton.OK, MessageBoxImage.Information);
            view.NativeEditor.LoadPage(new DomPage { Number = 1, Blocks = new List<ScanMaster.Core.Dom.Block>() });
            view.SaveCurrentPage();
            return;
        }
        view.SaveCurrentPage();
        int idx = view.CurrentPageIndex;
        model.DeletePage(idx);
        RefreshPageSidebar();
        RefreshOutlinePanel();
        view.NavigateToPage(Math.Min(idx, model.Dom.Pages.Count - 1));
        UpdateStatusPage();
    }

    private void PageMove(int delta)
    {
        var model = ActiveModel; var view = ActiveView;
        if (model is null || view is null) return;
        view.SaveCurrentPage();
        int idx = view.CurrentPageIndex;
        if (delta < 0) model.MovePageUp(idx);
        else           model.MovePageDown(idx);
        int newIdx = Math.Clamp(idx + delta, 0, model.Dom.Pages.Count - 1);
        RefreshPageSidebar();
        view.NavigateToPage(newIdx);
        UpdateStatusPage();
        UpdateTitle();
    }

    private void PageReorder()
    {
        var model = ActiveModel; var view = ActiveView;
        if (model is null || view is null) return;
        view.SaveCurrentPage();
        var dlg = new Dialogs.PageReorderDialog(model.Dom.Pages) { Owner = this };
        if (dlg.ShowDialog() != true) return;
        model.ReorderPages(dlg.NewOrder);
        RefreshPageSidebar();
        RefreshOutlinePanel();
        view.NavigateToPage(0);
        UpdateStatusPage();
        UpdateTitle();
    }

    private void GoToPage(int index)
    {
        var model = ActiveModel; var view = ActiveView;
        if (model is null || view is null) return;
        int clamped = Math.Clamp(index, 0, model.Dom.Pages.Count - 1);
        if (clamped == view.CurrentPageIndex) return;

        bool wasSpeaking = _speechState == SpeechState.Speaking;
        bool wasContinuous = _continuousReading;
        if (wasSpeaking) StopSpeech(robust: false);

        view.SaveCurrentPage();
        view.NavigateToPage(clamped);
        UpdateStatusPage();

        // Resume reading from the top of the new page (caret is placed there by NavigateToPage).
        if (wasSpeaking)
        {
            _continuousReading = wasContinuous;
            Dispatcher.InvokeAsync(() =>
            {
                if (ActiveView?.NativeEditor is { } ed) StartSpeakFromCaretNative(ed);
            }, System.Windows.Threading.DispatcherPriority.Background);
        }
    }

    private void UpdateStatusPage()
    {
        if (ActiveModel is not { } m || ActiveView is not { } v) return;
        StatusPage.Text = $"Page {v.CurrentPageIndex + 1} of {m.Dom.Pages.Count}";
    }

    // -----------------------------------------------------------------
    // Tools — Sort Lines
    // -----------------------------------------------------------------

    private void SortLines()
    {
        var editor = ActiveView?.NativeEditor;
        if (editor is null) return;
        var (start, end) = editor.DebugGetSelection();
        if (start == end)
        {
            MessageBox.Show("Select the lines you want to sort first.",
                "Sort Lines", MessageBoxButton.OK, MessageBoxImage.Information);
            return;
        }

        var dlg = new Dialogs.SortLinesDialog { Owner = this };
        if (dlg.ShowDialog() != true) return;

        var text  = editor.GetTextRange(start, end);
        var lines = text.Split('\r').ToList();

        var sorted = dlg.Ascending
            ? lines.OrderBy(l => l, dlg.CaseSensitive
                ? StringComparer.Ordinal
                : StringComparer.OrdinalIgnoreCase)
            : lines.OrderByDescending(l => l, dlg.CaseSensitive
                ? StringComparer.Ordinal
                : StringComparer.OrdinalIgnoreCase);

        editor.ReplaceRange(start, end, string.Join("\r", sorted));
    }

    // -----------------------------------------------------------------
    // Bookmarks
    // -----------------------------------------------------------------

    // Bookmarks stored in prefs as JSON: list of {name, page, docTitle}
    // Key: "bookmarks.<docTitle>"

    private List<(string Name, int Page)> GetBookmarks()
    {
        var key  = $"bookmarks.{ActiveModel?.Title ?? ""}";
        var json = _prefs.GetSetting(key);
        if (string.IsNullOrEmpty(json)) return new();
        try
        {
            return System.Text.Json.JsonSerializer.Deserialize<List<BookmarkEntry>>(json)
                       ?.Select(e => (e.Name, e.Page)).ToList()
                   ?? new();
        }
        catch { return new(); }
    }

    private void SaveBookmarks(List<(string Name, int Page)> bms)
    {
        var key     = $"bookmarks.{ActiveModel?.Title ?? ""}";
        var entries = bms.Select(b => new BookmarkEntry { Name = b.Name, Page = b.Page });
        var json    = System.Text.Json.JsonSerializer.Serialize(entries);
        _prefs.SetSetting(key, json);
    }

    // -----------------------------------------------------------------
    // Status-bar UIA wiring — composed Name for NVDA+End
    // -----------------------------------------------------------------

    private string ComposeStatusBarText()
    {
        // Join the visible TextBlocks with em-dashes so the result reads as a
        // single status line. Skip blank fields so a fresh document doesn't
        // produce "Page 1 of 1 —  —  — Normal — 0 words —  — Ready".
        var parts = new System.Collections.Generic.List<string>(6);
        void Add(System.Windows.Controls.TextBlock? tb)
        {
            var t = tb?.Text;
            if (!string.IsNullOrWhiteSpace(t)) parts.Add(t!.Trim());
        }
        Add(StatusPage);
        Add(StatusLineCol);
        Add(StatusStyle);
        Add(StatusWords);
        Add(StatusSpeech);
        Add(StatusFile);
        return string.Join(" — ", parts);
    }

    private void HookStatusBarTextChanges()
    {
        // Push a UIA Name-property change event whenever any underlying status
        // TextBlock has its Text reassigned, so NVDA+End re-fetches and reads
        // the new composed line.
        var boxes = new[] { StatusPage, StatusLineCol, StatusStyle, StatusWords, StatusSpeech, StatusFile };
        foreach (var tb in boxes)
        {
            if (tb is null) continue;
            var dp = System.ComponentModel.DependencyPropertyDescriptor.FromProperty(
                System.Windows.Controls.TextBlock.TextProperty, typeof(System.Windows.Controls.TextBlock));
            dp.AddValueChanged(tb, (_, __) => MainStatusBar.NotifyStatusChanged());
        }
    }

    private void BookmarkInsert()
    {
        if (ActiveModel is null || ActiveView is null) return;
        var name = PromptString("Bookmark name:", "Insert Bookmark", $"Bookmark {GetBookmarks().Count + 1}");
        if (name is null) return;
        var bms = GetBookmarks();
        bms.Add((name, ActiveView.CurrentPageIndex));
        SaveBookmarks(bms);
    }

    private void BookmarkNavigate(int direction)
    {
        if (ActiveView is null) return;
        var bms = GetBookmarks();
        if (bms.Count == 0) { MessageBox.Show("No bookmarks in this document.", "Bookmarks"); return; }
        int cur  = ActiveView.CurrentPageIndex;
        int next = direction > 0
            ? bms.FirstOrDefault(b => b.Page > cur).Page
            : bms.LastOrDefault( b => b.Page < cur).Page;
        GoToPage(next);
    }

    private void BookmarkManage()
    {
        if (ActiveModel is null || ActiveView is null) return;
        var bms = GetBookmarks();
        var dlg = new Dialogs.ManageBookmarksDialog(bms) { Owner = this };
        if (dlg.ShowDialog() != true) return;
        SaveBookmarks(dlg.Bookmarks.ToList());
    }

    private static string? PromptString(string message, string title, string defaultValue)
    {
        var dlg = new Dialogs.InputDialog(message, title, defaultValue);
        return dlg.ShowDialog() == true ? dlg.Value : null;
    }

    private record BookmarkEntry
    {
        public string Name { get; init; } = string.Empty;
        public int    Page { get; init; }
    }

    // -----------------------------------------------------------------
    // Speech
    // -----------------------------------------------------------------

    private enum SpeakUnit { Char, Word, Line, Sentence, Paragraph, Page }

    private void SpeakAll()
    {
        switch (_speechState)
        {
            case SpeechState.Speaking:
                // Already speaking — pause.
                _speech.Pause();
                _speechState = SpeechState.Paused;
                return;

            case SpeechState.Paused:
                // Paused — resume.
                _speech.Resume();
                _speechState = SpeechState.Speaking;
                return;

            default:
                // Idle — read the entire document from the beginning, across all pages.
                StartSpeakEntireDocument();
                break;
        }
    }

    /// <summary>
    /// Reads the entire document from page 0 to the last page.  Navigates to
    /// page 0 first, builds the full text from the DOM, and speaks it.  The
    /// highlighter tracks words on the current page's editor.
    /// </summary>
    private void StartSpeakEntireDocument()
    {
        var view = ActiveView;
        if (view?.Model is null) return;

        _continuousReading = true;

        // Navigate to page 0 and start reading from the top.
        view.NavigateToPage(0, focusEditor: true);

        // Small delay to let the page render, then start speech.
        Dispatcher.InvokeAsync(() =>
        {
            var editor = ActiveView?.NativeEditor;
            if (editor is null) return;

            // Move caret to document start.
            editor.Select(0, 0);
            StartSpeakFromCaretNative(editor);
        }, System.Windows.Threading.DispatcherPriority.Background);
    }

    private void SpeakSelection()
    {
        switch (_speechState)
        {
            case SpeechState.Speaking:
                _speech.Pause();
                _speechState = SpeechState.Paused;
                return;
            case SpeechState.Paused:
                _speech.Resume();
                _speechState = SpeechState.Speaking;
                return;
        }

        var editor = ActiveView?.NativeEditor;
        if (editor is null) return;
        var (selStart, selEnd) = editor.DebugGetSelection();
        var sel = selStart < selEnd ? editor.GetTextRange(selStart, selEnd) : "";
        if (string.IsNullOrWhiteSpace(sel))
        {
            // No selection — read from cursor to end, continuing across pages.
            _continuousReading = true;
            StartSpeakFromCaretNative(editor);
            return;
        }
        AttachHighlighterNative(editor, selStart);
        _speechState = SpeechState.Speaking;
        FireAndForgetSpeak(() => _speech.SpeakAsync(sel));
    }

    private void StopSpeech(bool robust = true)
    {
        _continuousReading = false;
        _speechCts?.Cancel();
        if (robust)
        {
            // Three-stage stop: best-effort Stop, then second Stop, then full
            // Reset if the engine is still producing audio after 300 ms. Some
            // SAPI / WinRT / Supertonic states ignore the first Stop call
            // mid-prompt. We capture the task so the next Speak can await it
            // before building a new pipeline — otherwise the stage-3 Reset
            // can dispose the synth out from under the new pipeline's
            // attached event handlers, leaking subscriptions across cycles
            // and making subsequent Stop/Start feel sluggish.
            _stopTask = ScanMaster.Core.Speech.RobustSpeechStopper.StopAsync(_speech.ActiveEngine);
        }
        else
        {
            // Restart paths should avoid delayed Reset races from async robust stop.
            _speech.Stop();
        }
        // Real bug fixed here (found during dead-code cleanup, not just a
        // style fix): this called the OLD SpeechHighlighter's Detach() --
        // but that class has been fully superseded by the native
        // AttachHighlighterNative/DetachNativeHighlighter pair since Tier 1
        // (nothing calls SpeechHighlighter.Attach any more, so its Detach
        // here was always a no-op). Because DetachNativeHighlighter was
        // never called from StopSpeech, the NATIVE highlighter's
        // WordBoundary/SpeakCompleted subscriptions were never cleaned up
        // on a plain Stop -- a real leak/stale-state bug, not just an
        // aesthetic one.
        DetachNativeHighlighter();
        _speechState = SpeechState.Idle;
    }

    /// <summary>Awaits an in-flight RobustSpeechStopper with a 500 ms ceiling
    /// (300 ms is the worst-case stage-3 latency; 500 ms is safe headroom).
    /// Returning before the stop has fully settled is OK — RobustSpeechStopper
    /// only escalates further if the engine is still producing audio, so a
    /// timeout-fall-through here means the engine is already quiet.</summary>
    private async Task WaitForPreviousStopAsync()
    {
        var t = _stopTask;
        if (t is null || t.IsCompleted) return;
        try { await Task.WhenAny(t, Task.Delay(500)).ConfigureAwait(true); }
        catch { /* RobustSpeechStopper swallows its own exceptions; no rethrow needed */ }
    }

    private void OnSpeechCompleted()
    {
        _speechState = SpeechState.Idle;

        if (!_continuousReading) return;

        // Auto-advance to the next page and continue reading.
        Dispatcher.InvokeAsync(() =>
        {
            var view = ActiveView;
            if (view?.Model is null) { _continuousReading = false; return; }

            int next = view.CurrentPageIndex + 1;
            if (next >= view.Model.Dom.Pages.Count)
            {
                _continuousReading = false; // reached end of document
                return;
            }

            view.NavigateToPage(next, focusEditor: true);
            Dispatcher.InvokeAsync(() =>
            {
                var editor = ActiveView?.NativeEditor;
                if (editor is null) { _continuousReading = false; return; }
                editor.Select(0, 0);
                StartSpeakFromCaretNative(editor);
            }, System.Windows.Threading.DispatcherPriority.Background);
        });
    }

    /// <summary>
    /// Stops any current speech and immediately starts reading from the caret
    /// position of <paramref name="editor"/> to the end of the document.
    /// Per-element voice / rate overrides (configured in Speech Settings) are
    /// applied: headings use their configured voice and rate, normal text uses
    /// the default. Native-editor port of the old WPF StartSpeakFromCaretAsync
    /// -- both view modes edit through the native editor as of the
    /// continuous-view migration.
    /// </summary>
    private void StartSpeakFromCaretNative(Editor.RichEdit.ScanMasterRichEditBox editor)
    {
        // Preserve _continuousReading across the stop — StopSpeech clears it,
        // but we may be auto-advancing pages or restarting from a new caret.
        bool wasContinuous = _continuousReading;
        StopSpeech(robust: false);
        _continuousReading = wasContinuous;

        int startPos = editor.DebugGetSelection().Start;
        string fullText = editor.GetTextRange(startPos, -1);
        if (string.IsNullOrWhiteSpace(fullText)) return;

        var styledBlocks = BuildStyledBlocksNative(editor, startPos);

        AttachHighlighterNative(editor, startPos);
        _speechState = SpeechState.Speaking;
        // If the text contains SAPI 5 XML tags (inserted via the SAPI Tags menu),
        // route through plain SpeakAsync so the SAPI->SSML converter runs and the
        // tags drive prosody/voice changes instead of being spoken literally.
        if (ScanMaster.Core.Speech.SpeechTagHelper_Public.ContainsSapiTags(fullText))
            FireAndForgetSpeak(() => _speech.SpeakAsync(fullText));
        else
            FireAndForgetSpeak(() => _speech.SpeakStyledAsync(fullText, styledBlocks));
    }

    /// <summary>
    /// Native-editor equivalent of the old WPF BuildStyledBlocks. Reuses
    /// ScanMasterRichEditBox.GetParagraphStyleRanges() (built in Phase 2) for
    /// exact per-paragraph offsets, rather than the old code's text-search
    /// heuristic (IndexOf-ing each paragraph's own text back into the full
    /// string to recover its offset) -- an improvement enabled by the native
    /// editor already tracking real character offsets, not a like-for-like
    /// port.
    /// </summary>
    private IReadOnlyList<ScanMaster.Core.Speech.StyledTextBlock> BuildStyledBlocksNative(
        Editor.RichEdit.ScanMasterRichEditBox editor, int startFrom)
    {
        var profile = _prefs.GetActiveSpeechProfile();
        if (profile is null) return Array.Empty<ScanMaster.Core.Speech.StyledTextBlock>();

        var blocks = new List<ScanMaster.Core.Speech.StyledTextBlock>();
        foreach (var (rStart, rEnd, styleName) in editor.GetParagraphStyleRanges())
        {
            if (rEnd <= startFrom) continue;
            int clippedStart = Math.Max(rStart, startFrom);
            int relStart = clippedStart - startFrom;
            int relEnd   = rEnd - startFrom;
            if (relEnd <= relStart) continue;

            var elemStyle = _prefs.GetElementSpeechStyle(profile.Id, styleName);
            if (elemStyle is null) continue;

            var voice = string.IsNullOrEmpty(elemStyle.VoiceId) ? null : elemStyle.VoiceId;
            int? rate = elemStyle.Rate != 0 ? elemStyle.Rate : null;
            if (voice is null && rate is null) continue;

            blocks.Add(new ScanMaster.Core.Speech.StyledTextBlock(relStart, relEnd, voice, rate));
        }
        return blocks;
    }

    // -----------------------------------------------------------------
    // Native-editor speech highlighting. Simpler than the old WPF
    // SpeechHighlighter (Speech/SpeechHighlighter.cs, no longer called from
    // here): that class built an O(N) TextPointer[] map so word-boundary
    // character offsets could be resolved to FlowDocument positions, then
    // applied a background-color TextRange for word/sentence highlighting
    // independently and simultaneously. The native editor's offsets ARE
    // already character positions (no map needed), and this uses the
    // control's own real selection as the highlight -- visually simpler
    // (one highlight layer, not independent word+sentence colors) but needs
    // no bespoke rendering. Sentence-level highlighting and
    // paragraph-level highlighting are not separately implemented; word
    // (or, if word highlighting is off, just caret tracking) is what
    // actually renders. Flagged simplification, not silently dropped.
    // -----------------------------------------------------------------

    private Editor.RichEdit.ScanMasterRichEditBox? _nativeHighlightEditor;
    private int _nativeHighlightBaseOffset;

    private void AttachHighlighterNative(Editor.RichEdit.ScanMasterRichEditBox editor, int startFrom = 0)
    {
        DetachNativeHighlighter();
        _nativeHighlightEditor = editor;
        _nativeHighlightBaseOffset = startFrom;
        _speech.WordBoundary     += OnNativeWordBoundary;
        _speech.SpeakCompleted   += OnNativeSpeakCompleted;
    }

    private void DetachNativeHighlighter()
    {
        if (_nativeHighlightEditor is null) return;
        _speech.WordBoundary   -= OnNativeWordBoundary;
        _speech.SpeakCompleted -= OnNativeSpeakCompleted;
        _nativeHighlightEditor = null;
    }

    private void OnNativeWordBoundary(int offset, int len, string word)
    {
        var opts = BuildHighlightOptions();
        if (!opts.HighlightWord && !opts.TrackInsertionPoint) return;
        var editor = _nativeHighlightEditor;
        if (editor is null) return;
        editor.Dispatcher.InvokeAsync(() =>
        {
            if (_nativeHighlightEditor != editor) return;
            int start = _nativeHighlightBaseOffset + offset;
            int end   = opts.HighlightWord ? start + len : start;
            editor.Select(start, end);
        }, System.Windows.Threading.DispatcherPriority.Background);
    }

    private void OnNativeSpeakCompleted() => DetachNativeHighlighter();

    private SpeechHighlightOptions BuildHighlightOptions()
        => new(
            HighlightWord       : _prefs.GetSettingBool("prefs.speech_highlight_word",       true),
            HighlightSentence   : _prefs.GetSettingBool("prefs.speech_highlight_sentence",   false),
            HighlightParagraph  : _prefs.GetSettingBool("prefs.speech_highlight_paragraph",  false),
            WordColour          : _prefs.GetSetting("prefs.speech_highlight_word_colour")      ?? "#FFFF00",
            SentenceColour      : _prefs.GetSetting("prefs.speech_highlight_sentence_colour") ?? "#FFF0A0",
            ParagraphColour     : _prefs.GetSetting("prefs.speech_highlight_paragraph_colour")?? "#E8F4FF",
            TrackInsertionPoint : _prefs.GetSettingBool("prefs.speech_track_insertion",       true)
        );

    private void SpeakAtCaret(SpeakUnit unit)
    {
        var editor = ActiveView?.NativeEditor;
        if (editor is null) return;
        int caret = editor.DebugGetSelection().Start;
        int total = editor.GetDocumentLength();

        string text = unit switch
        {
            SpeakUnit.Char      => editor.GetTextRange(caret, Math.Min(caret + 1, total)),
            SpeakUnit.Word      => editor.GetWordAt(caret)?.Text ?? "",
            SpeakUnit.Line      => GetParagraphAtCaretNative(editor, caret),
            SpeakUnit.Sentence  => GetParagraphAtCaretNative(editor, caret), // approximation, same as the old code
            SpeakUnit.Paragraph => GetParagraphAtCaretNative(editor, caret),
            SpeakUnit.Page      => editor.GetTextRange(0, -1),
            _ => string.Empty,
        };
        if (!string.IsNullOrWhiteSpace(text))
        {
            AttachHighlighterNative(editor);
            _speechState = SpeechState.Speaking;
            FireAndForgetSpeak(() => _speech.SpeakAsync(text));
        }
    }

    /// <summary>RichEdit paragraphs (delimited by '\r') are the native
    /// equivalent of the old code's GetLineAtCaret -- RichEdit has no
    /// wrapped-display-line concept to query, same "Line" ~= "paragraph"
    /// approximation the old code already used for Sentence.</summary>
    private static string GetParagraphAtCaretNative(Editor.RichEdit.ScanMasterRichEditBox editor, int caret)
    {
        string full = editor.GetTextRange(0, -1);
        int start = full.LastIndexOf('\r', Math.Max(0, Math.Min(caret, full.Length) - 1)) + 1;
        int end   = full.IndexOf('\r', Math.Min(caret, full.Length));
        if (end < 0) end = full.Length;
        return start < end ? full.Substring(start, end - start) : "";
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

    private void FireAndForget(Task task) => FireAndForgetSpeak(() => task);

    /// <summary>Schedules a Speak operation that waits for any pending Stop
    /// to settle before invoking the speak factory. Use this instead of
    /// FireAndForget(task) so the task isn't materialised (and the engine
    /// pipeline isn't attached) until the previous synth tear-down is done.</summary>
    private void FireAndForgetSpeak(Func<Task> speakFactory)
    {
        _speechCts?.Cancel();
        _speechCts = new CancellationTokenSource();
        _ = Dispatcher.InvokeAsync(async () =>
        {
            try
            {
                await WaitForPreviousStopAsync();
                var task = speakFactory();
                await task.ContinueWith(t =>
                {
                    if (t.IsFaulted)
                        Dispatcher.Invoke(() =>
                            StatusFile.Text = $"Speech error: {t.Exception?.InnerException?.Message}");
                });
            }
            catch (Exception ex)
            {
                StatusFile.Text = $"Speech error: {ex.Message}";
            }
        });
    }

    private void Editor_KeyDown(object sender, System.Windows.Input.KeyEventArgs e)
    {
        if (_prefs.GetSettingBool("prefs.autocorrect_enabled", true) && sender is ScanMasterRichTextBox rtb)
            _autocorrect.CheckAndApply(rtb, e);
    }

    /// <summary>Interrupts speech and restarts it from the new caret when
    /// the user navigates with arrow/Home/End/PageUp/PageDown during
    /// Say-All. Wired to the native editor's NavigationKeyPressed event
    /// (see that event's own doc comment for why a normal WPF
    /// PreviewKeyDown subscription doesn't work here) instead of the old
    /// WPF editor's PreviewKeyDown.</summary>
    private void Editor_SpeechNavKeyDown(Editor.RichEdit.ScanMasterRichEditBox editor)
    {
        if (_speechState != SpeechState.Speaking) return;

        // NavigationKeyPressed fires from TranslateAcceleratorCore just
        // BEFORE the raw key message is re-dispatched to RichEdit, so the
        // caret hasn't moved yet at this point. Stop speech now, and defer
        // the restart to Background priority -- by the time that runs,
        // TranslateAcceleratorCore's synchronous DispatchMessage call (and
        // therefore RichEdit's own caret-move handling) has completed.
        _speech.Stop();
        DetachNativeHighlighter();
        _speechState = SpeechState.Idle;
        Dispatcher.InvokeAsync(() =>
        {
            if (ActiveView?.NativeEditor == editor) StartSpeakFromCaretNative(editor);
        }, System.Windows.Threading.DispatcherPriority.Background);
    }

    // -----------------------------------------------------------------
    // Utilities
    // -----------------------------------------------------------------

    private static ICommand Cmd(Action<object?> exec)
        => new RelayCommand(exec);

    // -----------------------------------------------------------------
    // Insert Object
    // -----------------------------------------------------------------

    /// <summary>Phase 6 (Tier 2): ported to the native editor. "hr" (horizontal
    /// rule) is a real approximation, flagged not silently changed: TOM's
    /// paragraph border API was never verified against real documentation
    /// this session (same reason ShowBordersShading stays deferred), so
    /// rather than guess at it, a plain-text Unicode box-drawing rule is
    /// inserted instead of a real bordered paragraph -- visually different
    /// from the old WPF version, but a real accessible horizontal
    /// separator, not a silently dropped feature.</summary>
    private void ShowInsertObject()
    {
        var editor = ActiveView?.NativeEditor;
        if (editor is null) return;

        var dlg = new InsertObjectDialog { Owner = this };
        if (dlg.ShowDialog() != true) return;

        switch (dlg.InsertType)
        {
            case "file":
                if (dlg.FilePath is not null)
                {
                    var ext = Path.GetExtension(dlg.FilePath).ToLowerInvariant();
                    if (ext is ".png" or ".jpg" or ".jpeg" or ".bmp" or ".gif")
                    {
                        try
                        {
                            var bytes = File.ReadAllBytes(dlg.FilePath);
                            var src = new System.Windows.Media.Imaging.BitmapImage();
                            src.BeginInit();
                            src.CacheOption  = System.Windows.Media.Imaging.BitmapCacheOption.OnLoad;
                            src.StreamSource = new MemoryStream(bytes);
                            src.EndInit();
                            var alt = Path.GetFileNameWithoutExtension(dlg.FilePath);
                            editor.InsertImageAtCaret(bytes, alt, src.PixelWidth, src.PixelHeight);
                            ActiveModel?.MarkDirty();
                        }
                        catch (Exception ex)
                        {
                            MessageBox.Show($"Cannot read image: {ex.Message}",
                                "Insert Object", MessageBoxButton.OK, MessageBoxImage.Error);
                        }
                    }
                    else
                    {
                        // Text-based files: insert content
                        try
                        {
                            var text = File.ReadAllText(dlg.FilePath);
                            editor.InsertTextAtCaret(text);
                        }
                        catch (Exception ex)
                        {
                            MessageBox.Show($"Cannot read file: {ex.Message}",
                                "Insert Object", MessageBoxButton.OK, MessageBoxImage.Error);
                        }
                    }
                }
                break;
            case "hr":
                editor.InsertTextAtCaret("\r" + new string('─', 40) + "\r");
                break;
            case "datetime":
                editor.InsertTextAtCaret(DateTime.Now.ToString("f"));
                break;
            case "pagenum":
                editor.InsertTextAtCaret("[Page #]");
                break;
            case "filename":
                var name = ActiveModel?.FilePath is not null ? Path.GetFileName(ActiveModel.FilePath) : "(untitled)";
                editor.InsertTextAtCaret(name);
                break;
        }
    }

    // -----------------------------------------------------------------
    // Styles Manager
    // -----------------------------------------------------------------

    private void ShowStylesManager()
    {
        var model = ActiveModel;
        if (model is null) return;

        var dlg = new StylesDialog(model.Dom.Styles) { Owner = this };
        if (dlg.ShowDialog() == true && dlg.Applied)
        {
            model.ReplaceDocument(model.Dom with { Styles = dlg.ResultStyles });
            RefreshStylesPane();
            StatusFile.Text = "Styles updated.";
        }
    }

    // -----------------------------------------------------------------
    // Camera Capture
    // -----------------------------------------------------------------

    private void ShowCameraCapture()
    {
        var editor = ActiveView?.NativeEditor;
        if (editor is null) return;

        var dlg = new CameraCaptureDialog(_prefs, new ScanMaster.Core.Ai.OcrProofreader(_prefs)) { Owner = this };
        if (dlg.ShowDialog() != true || dlg.CapturedImage is not { } imageBytes) return;

        // If OCR produced text, insert it as a scanned page (preserving Markdown
        // structure when present). The captured frame's AI alt-text rides along.
        // InsertScannedPage operates on the DOM model directly, not the editor,
        // so it needed no changes for this port.
        var text = dlg.OcrMarkdown ?? dlg.OcrText;
        if (!string.IsNullOrWhiteSpace(text))
        {
            InsertScannedPage(imageBytes, text, "after",
                isMarkdown: dlg.OcrMarkdown is not null,
                imageAlt:   dlg.WholeImageAlt);
            StatusFile.Text = "Camera image inserted with OCR text.";
            return;
        }

        // Otherwise fall back to inserting the raw image at the caret.
        try
        {
            var src = new System.Windows.Media.Imaging.BitmapImage();
            src.BeginInit();
            src.CacheOption  = System.Windows.Media.Imaging.BitmapCacheOption.OnLoad;
            src.StreamSource = new MemoryStream(imageBytes);
            src.EndInit();
            editor.InsertImageAtCaret(imageBytes, dlg.WholeImageAlt, src.PixelWidth, src.PixelHeight);
            ActiveModel?.MarkDirty();
        }
        catch (Exception ex)
        {
            MessageBox.Show($"Could not insert the captured image:\n{ex.Message}",
                "Camera Capture", MessageBoxButton.OK, MessageBoxImage.Error);
            return;
        }
        StatusFile.Text = string.IsNullOrEmpty(dlg.WholeImageAlt)
            ? "Camera image inserted."
            : "Camera image inserted with AI alt-text.";
    }

    // -----------------------------------------------------------------
    // Grammar Check
    // -----------------------------------------------------------------

    /// <summary>Phase 6 (Tier 2): ported to the native editor. Simpler than
    /// the old version, not just swapped -- no DocumentTextMap needed at all
    /// (see GrammarDialog's own class-level doc comment for why), and
    /// whole-doc vs. selection-only checking unify into one code path via
    /// baseOffset instead of two separate branches.</summary>
    private async void ShowGrammarCheck()
    {
        var editor = ActiveView?.NativeEditor;
        if (editor is null) return;

        var (selStart, selEnd) = editor.DebugGetSelection();
        bool hasSelection = selStart < selEnd;
        int baseOffset = hasSelection ? selStart : 0;
        var text = hasSelection ? editor.GetTextRange(selStart, selEnd) : editor.GetTextRange(0, -1);

        if (string.IsNullOrWhiteSpace(text))
        {
            MessageBox.Show("No text to check.", "Grammar", MessageBoxButton.OK, MessageBoxImage.Information);
            return;
        }

        var port = _prefs.GetSettingInt("prefs.lt_port", 8081);
        var lang = ScanMaster.Core.Lang.LangTags.ToLanguageToolCode(
            _prefs.GetSetting("prefs.spell_lang") ?? "en");

        StatusFile.Text = "Starting grammar engine...";
        var started = await _ltServer.EnsureStartedAsync(port);
        var serverUrl = started
            ? _ltServer.Url
            : (_prefs.GetSetting("prefs.grammar_server") ?? "https://api.languagetool.org/v2/check");
        StatusFile.Text = started ? "Grammar engine ready." : "Grammar engine offline — using fallback.";

        var dlg = new GrammarDialog(text, lang, serverUrl, editor, baseOffset) { Owner = this };

        if (dlg.ShowDialog() == true && dlg.AppliedFixes.Count > 0)
        {
            // Apply in reverse order so earlier offsets stay valid as later
            // (higher-offset) edits change text length.
            foreach (var (offset, length, replacement) in
                     dlg.AppliedFixes.OrderByDescending(f => f.Offset))
            {
                editor.ReplaceRange(baseOffset + offset, baseOffset + offset + length, replacement);
            }

            StatusFile.Text = $"Applied {dlg.AppliedFixes.Count} grammar fix(es).";
        }
    }

    protected override void OnClosed(EventArgs e)
    {
        try { _ltServer.Shutdown(); } catch { /* best effort */ }
        base.OnClosed(e);
    }

    // -----------------------------------------------------------------
    // AI Assistant
    // -----------------------------------------------------------------

    // -----------------------------------------------------------------
    // Format → Describe Image with AI
    //
    // Looks up the image paragraph at the caret (or directly above/below it),
    // pulls its bytes from the active document's ImageData map, calls the
    // configured AI vision provider, and writes the returned description into
    // the image's alt-text field on three layers so subsequent reads pick it
    // up: (1) the WPF paragraph's ImageAlt attached property, (2) the
    // transparent in-flow alt run that NVDA reads, and (3) the underlying DOM
    // Block when the document is extracted back to the model on save.
    // -----------------------------------------------------------------

    /// <summary>Phase 6 (Tier 2): native-editor port via
    /// ScanMasterRichEditBox.GetImageAtCaret. Only used by the "Describe
    /// Image with AI" menu command now -- the native context menu's own
    /// image-describe entry stays deferred (flagged back in the
    /// context-menu pass) since it needs its own visibility-toggle wiring,
    /// not just this caret check.</summary>
    private static bool IsCaretOnImage(Editor.RichEdit.ScanMasterRichEditBox editor)
        => editor.GetImageAtCaret() is not null;

    /// <summary><paramref name="position"/> lets the context menu target
    /// the actual right-click point (<c>ContextMenuCharIndex</c>) rather
    /// than the live caret -- a right-click doesn't reliably move RichEdit's
    /// real selection onto the clicked image the way a left-click does, so
    /// relying on <c>GetImageAtCaret</c> alone risked describing the wrong
    /// (or no) image. The Format-menu command passes null, meaning "use the
    /// real caret."</summary>
    private async void DescribeImageAtCaret(Editor.RichEdit.ScanMasterRichEditBox editor, int? position = null)
    {
        var found = position is int p ? editor.GetImageAt(p) : editor.GetImageAtCaret();
        if (found is null)
        {
            MessageBox.Show(this,
                "Place the cursor on an image first.",
                "Describe Image", MessageBoxButton.OK, MessageBoxImage.Information);
            return;
        }
        var (imageIndex, _, imageBytes) = found.Value;

        var model = ActiveModel;
        if (model is null) return;

        // Resolve the configured AI vision provider. Same plumbing the OCR
        // proofreader uses; surface a clear error if it isn't ready.
        var providerKey = _prefs.GetSetting("prefs.ai_provider") ?? ScanMaster.Core.Ai.AiProviderKeys.OpenAi;
        var provider = ScanMaster.Core.Ai.AiProviderRegistry.Get(providerKey);
        if (provider is null || !provider.SupportsVision)
        {
            MessageBox.Show(this,
                $"The current AI provider ({providerKey}) does not support image input. " +
                "Open Preferences ▸ AI and choose a vision-capable provider " +
                "(OpenAI GPT-4o, Anthropic Claude, Google Gemini, etc.).",
                "Describe Image", MessageBoxButton.OK, MessageBoxImage.Information);
            return;
        }
        var cfg = new ScanMaster.Core.Ai.AiProviderConfig(
            ApiKey:  _prefs.GetSetting($"prefs.ai_api_key_{providerKey}"),
            BaseUrl: providerKey == ScanMaster.Core.Ai.AiProviderKeys.Ollama
                ? (_prefs.GetSetting("prefs.ai_ollama_host") ?? "http://localhost:11434")
                : null,
            Model:   _prefs.GetSetting("prefs.ai_model") ?? "");
        if (provider.RequiresApiKey && string.IsNullOrWhiteSpace(cfg.ApiKey))
        {
            MessageBox.Show(this,
                $"{provider.DisplayName} API key not configured. Open Preferences ▸ AI.",
                "Describe Image", MessageBoxButton.OK, MessageBoxImage.Information);
            return;
        }

        // Three-phase progress announcements so a screen-reader user knows
        // (a) the request was sent, (b) the response arrived, (c) the alt
        // text is in place. NVDA picks them up via the AccessibleStatusBar
        // change notification wired in HookStatusBarTextChanges.
        StatusFile.Text = "Sending image for description";
        MainStatusBar.NotifyStatusChanged();
        Mouse.OverrideCursor = Cursors.Wait;

        string description;
        try
        {
            var prompt = _prefs.GetSetting("prefs.ai_image_alt_prompt")
                ?? "Write a clear, detailed accessibility description of this image suitable "
                  + "for a blind reader. State what the image shows, the key visual elements, "
                  + "any visible text verbatim, and the context. Avoid phrases like "
                  + "\"this image shows\" — describe directly. Keep it 1–3 sentences.";
            var req = new ScanMaster.Core.Ai.AiCompletionRequest(
                SystemPrompt: prompt,
                UserPrompt:   "Describe this image.",
                Temperature:  0.2,
                MaxTokens:    512);
            description = (await provider.CompleteWithImagesAsync(req, new[] { imageBytes }, cfg)
                                          .ConfigureAwait(true)).Trim();
            StatusFile.Text = "Receiving description";
            MainStatusBar.NotifyStatusChanged();
        }
        catch (Exception ex)
        {
            Mouse.OverrideCursor = null;
            StatusFile.Text = "Describe image failed.";
            MainStatusBar.NotifyStatusChanged();
            MessageBox.Show(this,
                "AI vision call failed:\n\n" + ex.Message,
                "Describe Image", MessageBoxButton.OK, MessageBoxImage.Error);
            return;
        }
        finally
        {
            Mouse.OverrideCursor = null;
        }

        if (string.IsNullOrWhiteSpace(description))
        {
            StatusFile.Text = "AI returned no description.";
            MainStatusBar.NotifyStatusChanged();
            return;
        }

        // Phase 6 (Tier 2): ScanMasterRichEditBox.SetImageAltTextAt updates
        // the native editor's own image metadata, which the next Save/
        // Export will extract into the DOM -- there's no separate "also
        // poke the DOM directly" step needed the way the old WPF code's
        // UpdateDomImageAlt was, since single-page/continuous Save both
        // already re-extract on every save. Explicitly flagged, not
        // silently missing: unlike the old code's real, immediate UIA
        // `AutomationProperties.SetName` update (layer 2 of its 3-layer
        // apply), this does NOT change what a screen reader announces for
        // the image LIVE in the current session -- see SetImageAltTextAt's
        // own doc comment for why (no native per-object accessible-name
        // control exists yet).
        editor.SetImageAltTextAt(imageIndex, description);
        model.MarkDirty();

        StatusFile.Text = "Image description done";
        MainStatusBar.NotifyStatusChanged();
    }

    private void ShowAiAssistant()
    {
        var editor = ActiveView?.NativeEditor;
        if (editor is null) return;

        var (selStart, selEnd) = editor.DebugGetSelection();
        bool hasSelection = selStart < selEnd;
        var text = hasSelection ? editor.GetTextRange(selStart, selEnd) : editor.GetTextRange(0, -1);

        var dlg = new AiAssistantDialog(text, _prefs) { Owner = this };
        if (dlg.ShowDialog() == true && dlg.ResultText is not null)
        {
            if (dlg.ReplaceMode && hasSelection)
                editor.ReplaceRange(selStart, selEnd, dlg.ResultText);
            else
                editor.InsertTextAtCaret(dlg.ResultText);
            StatusFile.Text = "AI text inserted.";
        }
    }

    // -----------------------------------------------------------------
    // Clips
    // -----------------------------------------------------------------

    private void ShowClipsInsert()
    {
        if (_clipStore is null || ActiveView is null) return;
        var dlg = new ClipsDialog(_clipStore) { Owner = this, InsertMode = true };
        dlg.InsertRequested += text =>
        {
            ActiveView?.NativeEditor.InsertTextAtCaret(text);
            StatusFile.Text = "Clip inserted.";
        };
        dlg.ShowDialog();
    }

    private void ShowClipsManage()
    {
        if (_clipStore is null) return;
        var dlg = new ClipsDialog(_clipStore) { Owner = this };
        dlg.InsertRequested += text =>
        {
            ActiveView?.NativeEditor.InsertTextAtCaret(text);
            StatusFile.Text = "Clip inserted.";
        };
        dlg.ShowDialog();
    }

    // -----------------------------------------------------------------
    // Comments
    // -----------------------------------------------------------------

    private void InsertComment()
    {
        var editor = ActiveView?.NativeEditor;
        var view = ActiveView;
        if (editor is null || view is null) return;

        var (start, end) = editor.DebugGetSelection();
        var anchorText = start == end ? "" : editor.GetSelectedText().Trim();
        if (anchorText.Length > 100) anchorText = anchorText[..97] + "...";

        var dlg = new InputDialog("Enter comment:", "Insert Comment") { Owner = this };
        if (dlg.ShowDialog() != true || string.IsNullOrWhiteSpace(dlg.Value)) return;

        var comment = new Comment
        {
            Text       = dlg.Value,
            PageIndex  = view.CurrentPageIndex,
            BlockIndex = 0, // simplified — could calculate from caret position
            AnchorText = string.IsNullOrEmpty(anchorText) ? "(no selection)" : anchorText,
        };
        _commentStore.Add(comment);

        // Highlight the selection with a comment background
        if (start != end)
        {
            var ly = System.Windows.Media.Colors.LightYellow;
            int lightYellow = (ly.R << 16) | (ly.G << 8) | ly.B;
            editor.SetSelectionHighlightColor(lightYellow);
        }

        StatusFile.Text = $"Comment added ({_commentStore.Count} total).";
    }

    private void NavigateComment(bool forward)
    {
        var view = ActiveView;
        if (view is null) return;

        var comment = forward
            ? _commentStore.NextAfter(view.CurrentPageIndex, 0)
            : _commentStore.PrevBefore(view.CurrentPageIndex, 0);

        if (comment is null)
        {
            MessageBox.Show("No comments in the document.", "Comments",
                MessageBoxButton.OK, MessageBoxImage.Information);
            return;
        }

        GoToPage(comment.PageIndex);
        StatusFile.Text = $"Comment by {comment.Author}: {comment.Text}";
    }

    private void ShowCommentsManager()
    {
        var dlg = new CommentsDialog(_commentStore) { Owner = this };
        dlg.GoToRequested += comment =>
        {
            GoToPage(comment.PageIndex);
            StatusFile.Text = $"Comment: {comment.Text}";
        };
        dlg.ShowDialog();
    }

    private void ShowHeadingLint()
    {
        var dom = ActiveModel?.Dom;
        if (dom is null || dom.Pages.Count == 0)
        {
            MessageBox.Show(this, "Open a document first.",
                "Check Heading Structure",
                MessageBoxButton.OK, MessageBoxImage.Information);
            return;
        }
        var dlg = new HeadingLintDialog(dom) { Owner = this };
        dlg.GoToRequested += issue =>
        {
            GoToPage(issue.PageIndex);
            StatusFile.Text = $"Heading H{issue.Level} on page {issue.PageIndex + 1}: {issue.Title}";
        };
        dlg.ShowDialog();
    }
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
    public string? Label { get; init; }
    public int     Index { get; init; }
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
