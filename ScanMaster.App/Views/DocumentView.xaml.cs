using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Threading.Tasks;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Documents;
using System.Windows.Media;
using System.Windows.Media.Imaging;
using ScanMaster.Core;
using ScanMaster.Core.Dom;
using DomPage = ScanMaster.Core.Dom.Page;
using ProseMirrorEditorControl = ScanMaster.App.Editor.ProseMirror.ScanMasterProseMirrorEditor;

namespace ScanMaster.App.Views;

public partial class DocumentView : UserControl
{
    private DocumentModel _model;
    private int           _currentPageIndex = 0;
    private bool          _showImage;
    private bool          _showText  = true;
    // Default to continuous to match the View ▸ Continuous menu (IsChecked="True").
    // AddTab also syncs this to the live menu state when a document opens.
    private bool          _continuous = true;

    /// <summary>
    /// True while the view is programmatically loading page content into the
    /// FlowDocument.  MainWindow.Editor_TextChanged reads this to avoid marking
    /// the document dirty for load-triggered TextChanged events (which are not
    /// the result of user editing).
    /// </summary>
    public bool IsLoadingPage { get; private set; }

    public DocumentModel Model            => _model;

    /// <summary>The native RichEdit editor -- the app's only text editor as
    /// of the Phase 7 cleanup (the old WPF FlowDocument/RichTextBox editor
    /// was removed entirely; both single-page and continuous view modes
    /// render through this control).</summary>
    public Editor.RichEdit.ScanMasterRichEditBox NativeEditor => DocEditorNative;

    /// <summary>Phase 18 Tier 1: the new WebView2/ProseMirror editor. Only
    /// authoritative for content when <see cref="IsContinuous"/> is false --
    /// continuous mode still edits through <see cref="NativeEditor"/> until a
    /// later tier ports it too (deliberate, scoped deviation from the plan's
    /// "NativeEditor repointed at the new editor" wording -- doing that in
    /// one pass would require every one of MainWindow.xaml.cs's ~94
    /// NativeEditor call sites to convert to async simultaneously; tiering
    /// single-page mode first mirrors exactly how the original RichEdit
    /// migration's own Phase 6 landed continuous-mode wiring incrementally).</summary>
    public ProseMirrorEditorControl ProseMirrorEditor => DocEditorProseMirror;

    /// <summary>True when the currently active view mode edits through
    /// <see cref="ProseMirrorEditor"/> rather than <see cref="NativeEditor"/>.</summary>
    public bool UsesProseMirror => !_continuous;

    private Task? _proseMirrorInitTask;

    /// <summary>Awaits (and caches) WebView2/editor-api.js startup. Must
    /// complete before any ProseMirrorEditor method is called -- unlike
    /// ScanMasterRichEditBox's synchronous HwndHost.BuildWindowCore, this is
    /// genuinely async (CoreWebView2Environment creation + navigation).</summary>
    private Task EnsureProseMirrorReadyAsync() => _proseMirrorInitTask ??= DocEditorProseMirror.InitializeAsync();

    // Chains background load/save operations so they never overlap on the
    // same WebView2 instance (two concurrent LoadDocumentAsync/
    // ExtractDocumentAsync calls racing would corrupt whichever finishes
    // second). Callers that need the operation's result to actually be
    // visible before proceeding (Save, Export, tab close) must use the
    // *Async methods directly and await them -- this field only sequences
    // the fire-and-forget synchronous-signature callers (LoadCurrentPage,
    // SaveCurrentPage) that the ~30 existing MainWindow.xaml.cs call sites
    // still use unchanged.
    private Task _pendingEditorOp = Task.CompletedTask;

    public int CurrentPageIndex           => _currentPageIndex;
    public bool IsContinuous              => _continuous;

    public void SetContinuous(bool continuous)
    {
        if (_continuous == continuous) return;
        _continuous = continuous;
        LoadCurrentPage();
        FocusEditor();
    }

    // -----------------------------------------------------------------
    // Document-position slider
    // In continuous mode the slider moves the insertion point (caret)
    // through the document by character offset without stealing focus.
    // In single-page mode it falls back to page navigation.
    // -----------------------------------------------------------------

    public void UpdateSlider()
    {
        _suppressSliderEvent = true;
        try
        {
            if (_continuous)
            {
                // Phase 6 (continuous-view migration): character-offset slider
                // now reads the native editor's own document length/caret
                // instead of walking WPF TextPointers. Note this only reflects
                // the caret position at the moment UpdateSlider is CALLED --
                // unlike the old WPF editor, ScanMasterRichEditBox has no
                // SelectionChanged event yet to live-track every keystroke, so
                // the slider updates on explicit navigation (NavigateToPage,
                // tab switch) rather than continuously as the user types.
                // Flagged as a known gap, not silently different behavior.
                int total = DocEditorNative.GetDocumentLengthForUia();
                int cur   = Math.Clamp(DocEditorNative.DebugGetSelection().Start, 0, total);

                PageSlider.Maximum   = Math.Max(1, total);
                PageSlider.IsEnabled = total > 0;
                PageSlider.Value     = cur;
                PageSlider.SmallChange = 1;
                PageSlider.LargeChange = Math.Max(1, total / 20); // ~5% jump per Page key

                // Update the accessible name so NVDA reads position when slider is focused.
                System.Windows.Automation.AutomationProperties.SetName(
                    PageSlider, $"Document position, character {cur} of {total}");
            }
            else
            {
                int count = _model.Dom.Pages.Count;
                PageSlider.Maximum   = Math.Max(0, count - 1);
                PageSlider.IsEnabled = count > 1;
                PageSlider.Value     = _currentPageIndex;
                PageSlider.SmallChange = 1;
                PageSlider.LargeChange = 1;
            }
        }
        finally
        {
            _suppressSliderEvent = false;
        }
    }

    private bool _suppressSliderEvent;

    private void PageSlider_ValueChanged(object sender, System.Windows.RoutedPropertyChangedEventArgs<double> e)
    {
        if (_suppressSliderEvent) return;

        if (_continuous)
        {
            // Move the insertion point without focusing the editor -- Select()
            // moves the real TOM selection but doesn't itself steal WPF focus
            // from the slider (same contract the old TextPointer-based version had).
            int offset = (int)Math.Round(e.NewValue);
            DocEditorNative.Select(offset, offset);
        }
        else
        {
            int target = (int)Math.Round(e.NewValue);
            if (target != _currentPageIndex)
                NavigateToPage(target, focusEditor: false);
        }
    }

    public DocumentView(DocumentModel model)
    {
        InitializeComponent();
        _model = model;

        // An HwndHost's native child window doesn't exist yet at
        // construction time -- BuildWindowCore only runs once WPF actually
        // lays out and renders the control. Calling LoadCurrentPage
        // synchronously here throws "RichEdit control is not built yet."
        // Deferring to Loaded (fires once the full visual tree, including
        // the native child, is realized) fixes this -- caught via this
        // session's own smoke test, not assumed.
        Loaded += DocumentView_Loaded;
    }

    private async void DocumentView_Loaded(object sender, RoutedEventArgs e)
    {
        Loaded -= DocumentView_Loaded;
        // Calls the real async method directly (not the fire-and-forget
        // LoadCurrentPage() wrapper) since this is the one call site with no
        // pre-existing synchronous caller to stay compatible with.
        await LoadCurrentPageAsync();
    }

    // -----------------------------------------------------------------
    // Page navigation
    // -----------------------------------------------------------------

    /// <param name="focusEditor">
    /// When true (default) keyboard focus moves to the editor after navigation —
    /// the normal behaviour for command-driven page jumps.
    /// Pass false when navigating from the position slider or the Navigation panel
    /// so those controls keep focus and the user can keep browsing without tabbing back.
    /// </param>
    public void NavigateToPage(int pageIndex, bool focusEditor = true)
    {
        IsLoadingPage = true;
        try
        {
            if (_continuous)
            {
                // Phase 6 (continuous-view migration): the whole document is
                // already loaded into the native editor (LoadContinuousView
                // loads every page in one LoadPages call, no windowed
                // buffering) -- navigating to a page is just moving the
                // selection to that page's recorded boundary offset, no
                // reload/extend step needed.
                ScrollToPageInContinuousView(pageIndex);
                _currentPageIndex = pageIndex;
            }
            else
            {
                SaveCurrentPage();
                _currentPageIndex = pageIndex;
                LoadCurrentPage();  // sets/clears IsLoadingPage internally too
                if (focusEditor) FocusEditor();
            }
            UpdateSlider();
        }
        finally
        {
            IsLoadingPage = false;
        }
    }

    /// <summary>
    /// Scrolls the editor to the first paragraph whose plain text matches
    /// <paramref name="headingText"/> (case-insensitive).  Call this after
    /// <see cref="NavigateToPage"/> so the page content is already in the
    /// FlowDocument.  Silently does nothing if the text is not found.
    /// </summary>
    public void ScrollToHeading(string headingText, bool moveCaret = true)
    {
        if (string.IsNullOrWhiteSpace(headingText)) return;
        var target = headingText.Trim();

        // Phase 6 (continuous-view migration): native-editor equivalent of
        // the old per-paragraph exact-text walk. FindNext does a substring
        // search rather than exact-whole-paragraph-text equality -- headingText
        // always comes from that same heading's own text (the outline panel
        // built it from the DOM), so a literal, non-regex, case-sensitive
        // search landing on the first match is a reliable enough proxy in
        // practice, though in principle a heading whose exact text also
        // appears earlier as a substring of body text could match the wrong
        // spot. The old moveCaret=false "preview without disturbing the real
        // caret" distinction has no native-editor equivalent yet (Select()
        // always moves the real TOM selection) -- outline arrow-key browsing
        // will now move the real caret on every keystroke instead of just
        // scrolling a preview into view; flagged as a simplification, not
        // silently dropped.
        var found = DocEditorNative.FindNext(target, matchCase: true, wholeWord: false,
            useRegex: false, fromPosition: 0, wrapAround: false);
        if (found is not null)
            DocEditorNative.Select(found.Value.Start, found.Value.End);
    }

    private void SetActiveEditorVisibility()
    {
        DocEditorNative.Visibility = _showText && _continuous ? Visibility.Visible : Visibility.Collapsed;
        DocEditorProseMirror.Visibility = _showText && !_continuous ? Visibility.Visible : Visibility.Collapsed;
    }

    /// <summary>Fire-and-forget wrapper kept for the ~30 existing
    /// MainWindow.xaml.cs call sites that call this synchronously and don't
    /// need to await the result (page navigation, PDF append/import).
    /// Chained through <see cref="_pendingEditorOp"/> so overlapping calls
    /// don't race the same WebView2 instance. Callers that DO need the load
    /// to have actually completed before proceeding should await
    /// <see cref="LoadCurrentPageAsync"/> directly instead.</summary>
    public void LoadCurrentPage()
    {
        _pendingEditorOp = LoadCurrentPageChainedAsync();
    }

    private async Task LoadCurrentPageChainedAsync()
    {
        var previous = _pendingEditorOp;
        try { await previous; } catch { /* a prior operation's own failure is its concern, not this one's */ }
        await LoadCurrentPageAsync();
    }

    public async Task LoadCurrentPageAsync()
    {
        IsLoadingPage = true;
        try
        {
            SetActiveEditorVisibility();

            if (_continuous)
            {
                LoadContinuousView();
                return;
            }

            if (_model.Dom.Pages.Count == 0) return;
            var page = _model.Dom.Pages[_currentPageIndex];
            await EnsureProseMirrorReadyAsync();
            // A single-page Document wraps the one page so Metadata/PageLayout/
            // Styles/Notes (document-level side data the mapper needs) stay
            // correct -- ProseMirrorDocMapper only carries Pages through the
            // live doc tree itself.
            var singlePageDoc = _model.Dom with { Pages = new List<DomPage> { page } };
            await DocEditorProseMirror.LoadDocumentAsync(singlePageDoc);
            LoadPageImage(page);
            RefreshNotesPanel();
        }
        finally
        {
            IsLoadingPage = false;
        }
    }

    /// <summary>Fire-and-forget wrapper, same rationale as
    /// <see cref="LoadCurrentPage"/>. Save/Export/tab-close call
    /// <see cref="SaveCurrentPageAsync"/> directly instead, since those
    /// callers read <c>Model.Dom</c> immediately afterward and a
    /// fire-and-forget save could still be in flight.</summary>
    public void SaveCurrentPage()
    {
        _pendingEditorOp = SaveCurrentPageChainedAsync();
    }

    private async Task SaveCurrentPageChainedAsync()
    {
        var previous = _pendingEditorOp;
        try { await previous; } catch { /* a prior operation's own failure is its concern, not this one's */ }
        await SaveCurrentPageAsync();
    }

    /// <summary>Extracts and saves the current page (single-page mode) or the
    /// whole document (continuous mode, via <see cref="SaveContinuousView"/>)
    /// back into the DOM model.</summary>
    public async Task SaveCurrentPageAsync()
    {
        if (_continuous) { SaveContinuousView(); return; }
        if (_model.Dom.Pages.Count == 0) return;
        await EnsureProseMirrorReadyAsync();
        // Tier 1 scope note: images aren't wired through ProseMirrorEditor
        // yet (that's Tier 2 -- InsertImageAtCaretAsync exists but nothing
        // calls it from MainWindow's Insert Image command in single-page
        // mode today), so unlike the RichEdit path's imageData out-param
        // merge, ImageData is carried forward unchanged here rather than
        // replaced with the extracted (currently always-empty) dictionary --
        // ProseMirrorDocMapper doesn't round-trip Document.ImageData at all
        // (confirmed while fixing the Phase 17 content-array bug: it isn't
        // part of ToJson's wrapper), so extractedDoc.ImageData is never
        // populated regardless.
        var metadataSource = _model.Dom with { Pages = new List<DomPage> { _model.Dom.Pages[_currentPageIndex] } };
        var extractedDoc = await DocEditorProseMirror.ExtractDocumentAsync(metadataSource);
        var extractedPage = extractedDoc.Pages[0];
        var pages = new List<DomPage>(_model.Dom.Pages) { [_currentPageIndex] = extractedPage };
        // Preserve the existing dirty state: ReplaceDocument clears dirty, so
        // if the model was already dirty (user typed something) we restore that.
        // We do NOT unconditionally MarkDirty here — page navigation alone must
        // not dirty a document the user has not edited.
        bool wasDirty = _model.IsDirty;
        _model.ReplaceDocument(_model.Dom with { Pages = pages });
        if (wasDirty) _model.MarkDirty();
    }

    /// <summary>Applies the live-spellcheck and autocorrect-rules settings
    /// once the ProseMirror editor is actually ready -- called fire-and-forget
    /// from MainWindow.AddTab, which (unlike RichEdit's synchronous
    /// HwndHost.BuildWindowCore) can't just set these properties immediately
    /// after construction.</summary>
    public async Task ConfigureProseMirrorEditorAsync(bool liveSpellCheck, IReadOnlyDictionary<string, string>? autocorrectRules)
    {
        await EnsureProseMirrorReadyAsync();
        await DocEditorProseMirror.SetLiveSpellCheckAsync(liveSpellCheck);
        await DocEditorProseMirror.SetAutocorrectRulesAsync(autocorrectRules ?? new Dictionary<string, string>());
    }

    // -----------------------------------------------------------------
    // Continuous view (Phase 6: migrated to the native RichEdit editor)
    // -----------------------------------------------------------------

    /// <summary>Loads every page of the document into the native editor in
    /// one <c>LoadPages</c> call -- no windowed buffering. This replaces the
    /// old WPF FlowDocument architecture's bounded page buffer
    /// (_contBufferStart/End, ExtendContinuousBuffer, ReloadBufferAtPage),
    /// which existed specifically to work around FlowDocument's roughly-
    /// quadratic layout cost. Phase 5's own performance measurements found
    /// the native editor loads a 150,000-block document in ~2.7 seconds
    /// (vs. the old editor's 5.5 minutes for the same shape) -- windowing is
    /// no longer solving a real problem, so it's retired rather than
    /// ported. The huge-doc auto-downgrade-to-single-page-mode this method
    /// used to apply (HugeDocPageThreshold/HugeDocBlockThreshold) is gone
    /// for the same reason.</summary>
    private void LoadContinuousView()
    {
        var sw = System.Diagnostics.Stopwatch.StartNew();
        DocEditorNative.LoadPages(_model.Dom.Pages, _model.Dom.ImageData);
        RefreshNotesPanel();
        FocusEditor();
        Core.Logging.AppLogger.Info("Render", "LoadContinuousView (native): {0} pages loaded in {1}ms",
            _model.Dom.Pages.Count, sw.ElapsedMilliseconds);
    }

    // Defer focus so it fires after menu-close / button-release focus returns
    // that WPF dispatches synchronously after command handlers complete.
    public void FocusEditor()
        => Dispatcher.BeginInvoke(
            new Action(() =>
            {
                if (!_showText) return;
                if (_continuous) { DocEditorNative.Focus(); return; }
                // Two-step, same shape as RichEdit's own Phase 0/1 focus fix:
                // WPF-level .Focus() first (so IsKeyboardFocusWithin-based
                // heuristics elsewhere see the right element), then push real
                // focus into the hosted WebView2 content -- fire-and-forget
                // since FocusEditor's own signature stays synchronous for its
                // ~15 existing callers.
                DocEditorProseMirror.Focus();
                if (_proseMirrorInitTask is { IsCompletedSuccessfully: true })
                    _ = DocEditorProseMirror.FocusNativeAsync();
            }),
            System.Windows.Threading.DispatcherPriority.Input);

    /// <summary>Extracts the whole document back from the native editor's
    /// single concatenated buffer via <c>ExtractPages</c> (which un-splits it
    /// using the page-boundary offsets <c>LoadPages</c> recorded). Real
    /// extraction, unlike the old WPF architecture's continuous-mode save
    /// (which never attempted per-page extraction at all and just marked the
    /// document dirty so the user knew to fall back to single-page mode to
    /// actually save) -- now possible because ExtractPages already exists
    /// and continuous mode always holds the complete document, not a
    /// windowed subset.</summary>
    private void SaveContinuousView()
    {
        if (_model.Dom.Pages.Count == 0) return;
        var extractedPages = DocEditorNative.ExtractPages(out var imageData);
        bool wasDirty = _model.IsDirty;
        _model.ReplaceDocument(_model.Dom with { Pages = extractedPages, ImageData = imageData });
        if (wasDirty) _model.MarkDirty();
    }

    /// <summary>Moves the native editor's selection to the start of
    /// <paramref name="pageIndex"/>, using the character offsets
    /// <c>LoadPages</c> recorded (page 0 always starts at offset 0).</summary>
    private void ScrollToPageInContinuousView(int pageIndex)
    {
        var offsets = DocEditorNative.GetPageBoundaryOffsets();
        int target = pageIndex <= 0 ? 0
            : pageIndex - 1 < offsets.Count ? offsets[pageIndex - 1]
            : offsets.Count > 0 ? offsets[^1] : 0;

        DocEditorNative.Select(target, target);

        // Only transfer focus if the editor doesn't already have it.
        // Re-focusing causes NVDA to re-read the current line, producing
        // a duplicate speech announcement of the heading text.
        if (!DocEditorNative.IsKeyboardFocusWithin)
            FocusEditor();
    }

    // -----------------------------------------------------------------
    // Notes panel (footnotes / endnotes)
    // -----------------------------------------------------------------

    /// <summary>
    /// Rebuilds the read-only Notes pane from the document's footnotes and
    /// endnotes. Reads <see cref="Document.Notes"/> directly so it stays correct
    /// without flushing the live editor. Call after a note is inserted or the
    /// page changes. Hides the pane when there are no notes.
    /// </summary>
    public void RefreshNotesPanel()
    {
        NotesList.Items.Clear();
        var notes = _model.Dom.Notes;
        if (notes is null || notes.Count == 0)
        {
            NotesPanel.Visibility = Visibility.Collapsed;
            return;
        }

        int footnoteNo = 0, endnoteNo = 0;
        foreach (var note in notes)
        {
            var label = note.Kind == "endnote"
                ? $"Endnote {++endnoteNo}: {note.Text}"
                : $"Footnote {++footnoteNo}: {note.Text}";

            var item = new ListBoxItem
            {
                Content = new TextBlock { Text = label, TextWrapping = TextWrapping.Wrap },
                HorizontalContentAlignment = HorizontalAlignment.Stretch,
            };
            System.Windows.Automation.AutomationProperties.SetName(item, label);
            NotesList.Items.Add(item);
        }
        NotesPanel.Visibility = Visibility.Visible;
    }

    // -----------------------------------------------------------------
    // Image panel
    // -----------------------------------------------------------------

    private void LoadPageImage(DomPage page)
    {
        if (page.ImagePath is null || _model.Dom.ImageData is null ||
            !_model.Dom.ImageData.TryGetValue(page.ImagePath, out var bytes))
        {
            PageImage.Source = null;
            return;
        }
        PageImage.Source = LoadBitmapFromBytes(bytes);
        // Page-level alt-text (AI-generated). NVDA reads it as the image's name.
        if (!string.IsNullOrWhiteSpace(page.ImageAlt))
            System.Windows.Automation.AutomationProperties.SetName(PageImage, page.ImageAlt);
        else
            System.Windows.Automation.AutomationProperties.SetName(PageImage, "Scanned page image");
    }

    // -----------------------------------------------------------------
    // View mode
    // -----------------------------------------------------------------

    public void SetViewMode(ViewMode mode)
    {
        _showImage  = mode is ViewMode.Image or ViewMode.Both;
        _showText   = mode is ViewMode.Text  or ViewMode.Both or ViewMode.Continuous;
        _continuous = mode == ViewMode.Continuous;

        // Star-sized (1*, against the editor column's 2*), not a fixed pixel
        // width -- a fixed width doesn't scale with window size and can
        // starve the editor column down to a sliver on a narrower window,
        // wrapping text to one character per line (confirmed via a real
        // repro this session: UIA measured the editor at just 246px wide
        // against a fixed 350px image column on a modest window; a smaller
        // window makes this materially worse). MinWidth on the editor
        // column (see DocumentView.xaml) is the backstop for extreme cases.
        DocGrid.ColumnDefinitions[0].Width = _showImage
            ? new GridLength(1, GridUnitType.Star)
            : new GridLength(0);
        ImageSplitter.Visibility = _showImage && _showText ? Visibility.Visible : Visibility.Collapsed;
        // Editor visibility (both DocEditor and DocEditorNative) is set by
        // LoadCurrentPage -> SetActiveEditorVisibility below, which respects
        // both _showText and _continuous together.

        LoadCurrentPage();

        if (_showText)
            FocusEditor();
    }

    // -----------------------------------------------------------------
    // Helpers
    // -----------------------------------------------------------------

    private static BitmapImage LoadBitmapFromBytes(byte[] bytes)
    {
        using var ms = new MemoryStream(bytes);
        var bmp = new BitmapImage();
        bmp.BeginInit();
        bmp.StreamSource = ms;
        bmp.CacheOption  = BitmapCacheOption.OnLoad;
        bmp.EndInit();
        bmp.Freeze();
        return bmp;
    }
}

public enum ViewMode { Text, Image, Both, Continuous }
