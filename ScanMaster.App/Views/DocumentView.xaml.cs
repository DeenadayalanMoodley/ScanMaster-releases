using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Documents;
using System.Windows.Media;
using System.Windows.Media.Imaging;
using ScanMaster.App.Editor;
using ScanMaster.Core;
using ScanMaster.Core.Dom;
using DomPage = ScanMaster.Core.Dom.Page;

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

    // Continuous-view page buffer.  Only pages [_contBufferStart, _contBufferEnd) are
    // rendered into the FlowDocument at any time.  Incremental navigation extends the
    // window forward; large jumps discard the current window and reload around the target.
    private int           _contBufferStart = 0;
    private int           _contBufferEnd   = 0;
    private const int     ContPageBuffer   = 50; // pages per chunk
    private const int     ContExtendAt     = 10; // extend forward when within this many pages of the loaded edge

    // Cap initial render size by block count, not page count, because WPF's
    // FlowDocument layout is roughly quadratic in block count and dense dictionary
    // pages can hold 150+ blocks each. Past ~1000 blocks the editor's first layout
    // pass starts to take seconds; past ~3000 it freezes for tens of seconds.
    private const int     MaxBufferedBlocks = 800;
    private const int     MaxBufferedPages  = 30;
    // Documents with more than this many DOM pages — OR this many total blocks —
    // auto-open in single-page mode instead of continuous. Continuous mode fights
    // WPF's FlowDocument layout for dense docs no matter how clever the
    // virtualization. Dictionaries with 10 000+ blocks fail this test even when
    // the page count is modest.
    private const int     HugeDocPageThreshold  = 200;
    private const int     HugeDocBlockThreshold = 5000;

    // Per loaded DOM page (in order from _contBufferStart), the number of FlowDocument
    // Blocks that page contributed. BuildFlowParagraph may skip empty paragraphs and
    // certain break blocks, so DOM block count ≠ FD block count.
    private readonly List<int> _pageFdBlockCounts = new();

    public DocumentModel Model            => _model;
    public ScanMasterRichTextBox Editor   => DocEditor;
    public int CurrentPageIndex           => _currentPageIndex;
    public bool IsContinuous              => _continuous;

    /// <summary>Fired when the caret moves into a paragraph with a new style.
    /// First argument is the announcement string, e.g. "Heading level 1" or
    /// "Normal"; second is true for headings (already announced natively).</summary>
    public event Action<string, bool>? StyleAtCaretChanged;

    public void SetContinuous(bool continuous)
    {
        // Refuse continuous mode for huge documents — WPF FlowDocument layout
        // can't handle thousands of blocks responsively. LoadCurrentPage applies
        // the same auto-downgrade for consistency.
        if (continuous && IsHugeDoc(_model.Dom))
            continuous = false;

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
                var doc   = DocEditor.Document;
                int total = doc.ContentStart.GetOffsetToPosition(doc.ContentEnd);
                int cur   = 0;
                try { cur = doc.ContentStart.GetOffsetToPosition(DocEditor.CaretPosition); }
                catch { /* caret may be invalid during load */ }

                PageSlider.Maximum   = Math.Max(1, total);
                PageSlider.IsEnabled = total > 0;
                PageSlider.Value     = Math.Max(0, Math.Min(cur, total));
                PageSlider.SmallChange = 1;
                PageSlider.LargeChange = Math.Max(1, total / 20); // ~5% jump per Page key

                // Update the accessible name so NVDA reads position when slider is focused.
                System.Windows.Automation.AutomationProperties.SetName(
                    PageSlider, $"Document position, character {Math.Max(0, cur)} of {total}");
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
            // Move the insertion point without focusing the editor.
            int offset = (int)Math.Round(e.NewValue);
            var doc = DocEditor.Document;
            var pos = doc.ContentStart.GetPositionAtOffset(offset, LogicalDirection.Forward);
            if (pos is null) return;

            // Set caret — this does NOT steal focus from the slider.
            DocEditor.CaretPosition = pos;

            // Scroll so the new position is visible without focusing the editor.
            pos.Paragraph?.BringIntoView();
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
        DocEditor.SetDocumentStyles(Application.Current.Resources.MergedDictionaries[0]);

        // Keep the position slider in sync with the caret as the user navigates.
        // Background priority so rapid keystrokes don't freeze the UI.
        DocEditor.SelectionChanged += (_, _) =>
            Dispatcher.InvokeAsync(UpdateSlider,
                System.Windows.Threading.DispatcherPriority.Background);

        // Forward the editor's style-at-caret event to any subscriber
        // (MainWindow will attach the live-region announcer here).
        DocEditor.StyleAtCaretChanged += (a, isHeading) => StyleAtCaretChanged?.Invoke(a, isHeading);

        LoadCurrentPage();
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
                int total = _model.Dom.Pages.Count;

                if (pageIndex >= _contBufferEnd || pageIndex < _contBufferStart)
                {
                    // Target is outside the loaded window — cold reload.
                    ReloadBufferAtPage(pageIndex);
                }
                else
                {
                    // Extend forward if close to the loaded edge.
                    while (pageIndex >= _contBufferEnd - ContExtendAt &&
                           _contBufferEnd < total)
                    {
                        ExtendContinuousBuffer();
                    }
                }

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
        var fd     = DocEditor.Document;

        foreach (System.Windows.Documents.Block block in fd.Blocks)
        {
            if (block is not Paragraph para) continue;
            var text = new TextRange(para.ContentStart, para.ContentEnd).Text.Trim();
            if (string.Equals(text, target, StringComparison.OrdinalIgnoreCase))
            {
                para.BringIntoView();
                // Only move the caret when the caller actually wants focus to
                // land in the editor — setting CaretPosition forces a Focus()
                // on the RichTextBox, which is why arrow-key navigation in the
                // outline tree used to lose focus to the editor after every
                // keystroke.
                if (moveCaret)
                {
                    var pos = para.ContentStart.GetInsertionPosition(LogicalDirection.Forward);
                    if (pos is not null) DocEditor.CaretPosition = pos;
                }
                return;
            }
        }
    }

    public void LoadCurrentPage()
    {
        IsLoadingPage = true;
        try
        {
            // Auto-switch to single-page mode for huge docs. WPF's FlowDocument
            // can't keep up with continuous mode past a few thousand blocks total,
            // and dictionaries / huge EPUBs blow past that on the first scroll.
            if (_continuous && IsHugeDoc(_model.Dom))
            {
                Core.Logging.AppLogger.Info("Render",
                    "Auto-disabling continuous mode for huge doc ({0} pages, >{1} pages or >{2} blocks)",
                    _model.Dom.Pages.Count, HugeDocPageThreshold, HugeDocBlockThreshold);
                _continuous = false;
            }

            if (_continuous)   { LoadContinuousView(); return; }
            if (_model.Dom.Pages.Count == 0) return;
            var page = _model.Dom.Pages[_currentPageIndex];
            DocEditor.LoadPage(page, _model.Dom.Styles, _model.Dom.Notes, _model.Dom.ImageData);
            LoadPageImage(page);
            RefreshNotesPanel();
        }
        finally
        {
            IsLoadingPage = false;
        }
    }

    /// <summary>
    /// Incrementally appends one page's content to the current view without
    /// rebuilding the entire FlowDocument.  Used by the streaming OCR import.
    /// Only renders within the initial buffer cap; later pages load on demand.
    /// </summary>
    public void AppendPageToView(DomPage page)
    {
        if (!_continuous) return;
        // _contBufferStart is always 0 during streaming OCR (called right after import).
        if (_contBufferEnd - _contBufferStart >= MaxBufferedPages) return; // buffer full — load on demand

        var fd = DocEditor.Document;
        bool prevUndo = DocEditor.IsUndoEnabled;
        DocEditor.IsUndoEnabled = false;
        try
        {
            bool pageBoundary = fd.Blocks.Count > 0;
            bool firstOfPage  = true;
            int  perPage      = 0;
            foreach (var block in page.Blocks)
            {
                var para = BuildFlowParagraph(block);
                if (para is null) continue;
                if (pageBoundary && firstOfPage)
                    ApplyPageBoundary(para);
                firstOfPage = false;
                fd.Blocks.Add(para);
                perPage++;
            }
            _pageFdBlockCounts.Add(perPage);
            _contBufferEnd++;
        }
        finally { DocEditor.IsUndoEnabled = prevUndo; }
    }

    public void SaveCurrentPage()
    {
        if (_continuous) { SaveContinuousView(); return; }
        if (_model.Dom.Pages.Count == 0) return;
        var extractedPage = DocEditor.ExtractPage(_currentPageIndex + 1);
        var pages = new List<DomPage>(_model.Dom.Pages) { [_currentPageIndex] = extractedPage };
        // Preserve the existing dirty state: ReplaceDocument clears dirty, so
        // if the model was already dirty (user typed something) we restore that.
        // We do NOT unconditionally MarkDirty here — page navigation alone must
        // not dirty a document the user has not edited.
        bool wasDirty = _model.IsDirty;
        _model.ReplaceDocument(_model.Dom with { Pages = pages });
        if (wasDirty) _model.MarkDirty();
    }

    // -----------------------------------------------------------------
    // Continuous view with lazy page buffer
    // -----------------------------------------------------------------

    private void LoadContinuousView()
    {
        var sw = System.Diagnostics.Stopwatch.StartNew();
        DocEditor.ResetStyleTracking();

        // Reuse the existing FlowDocument object rather than replacing it.
        // Replacing DocEditor.Document invalidates NVDA's ITextProvider reference,
        // causing the screen reader to lose caret tracking after the first switch.
        var fd = DocEditor.Document;
        // Disable undo during the programmatic document load so the user's undo stack
        // starts empty (otherwise Ctrl+Z would walk back through every Block insertion).
        bool prevUndo = DocEditor.IsUndoEnabled;
        DocEditor.IsUndoEnabled = false;
        try
        {
            fd.Blocks.Clear();
            _pageFdBlockCounts.Clear();
            fd.FontFamily = new FontFamily("Times New Roman");
            fd.FontSize   = 12;

            int totalPages = _model.Dom.Pages.Count;
            int initialEnd = DecideWindowEnd(0, totalPages);
            Core.Logging.AppLogger.Info("Render", "LoadContinuousView: {0} total pages, rendering first {1}",
                totalPages, initialEnd);
            _contBufferStart = 0;
            _contBufferEnd   = 0;
            RenderPageRange(fd, 0, initialEnd, addLeadingSeparator: false);
            _contBufferEnd   = initialEnd;
        }
        finally { DocEditor.IsUndoEnabled = prevUndo; }

        var firstTextPos = fd.ContentStart.GetInsertionPosition(LogicalDirection.Forward);
        if (firstTextPos is not null)
            DocEditor.CaretPosition = firstTextPos;

        RefreshNotesPanel();
        FocusEditor();
        Core.Logging.AppLogger.Info("Render", "LoadContinuousView complete in {0}ms", sw.ElapsedMilliseconds);
    }

    // Returns true if the document is large enough that WPF FlowDocument continuous
    // mode would freeze. Checks page count first (cheap); falls back to a block-count
    // scan that short-circuits as soon as the threshold is crossed.
    private static bool IsHugeDoc(Core.Dom.Document dom)
    {
        if (dom.Pages.Count > HugeDocPageThreshold) return true;
        int blocks = 0;
        for (int i = 0; i < dom.Pages.Count; i++)
        {
            blocks += dom.Pages[i].Blocks.Count;
            if (blocks > HugeDocBlockThreshold) return true;
        }
        return false;
    }

    // Returns the exclusive upper page index such that pages [from..end) fit under
    // both MaxBufferedBlocks and MaxBufferedPages. Always returns at least from+1
    // so the buffer is non-empty.
    private int DecideWindowEnd(int from, int totalPages)
    {
        if (from >= totalPages) return Math.Min(from + 1, totalPages);
        int end = from;
        int blocks = 0;
        for (; end < totalPages && end - from < MaxBufferedPages; end++)
        {
            int pageBlocks = _model.Dom.Pages[end].Blocks.Count;
            if (end > from && blocks + pageBlocks > MaxBufferedBlocks) break;
            blocks += pageBlocks;
        }
        return Math.Max(from + 1, end);
    }

    // Appends pages [from, to) to an existing FlowDocument.
    // addLeadingSeparator=true when appending to a non-empty document.
    // Appends pages [from..to) at the end of the FlowDocument and records
    // per-page FD block counts in _pageFdBlockCounts so we can trim accurately later.
    private void RenderPageRange(FlowDocument fd, int from, int to, bool addLeadingSeparator)
    {
        var sw = System.Diagnostics.Stopwatch.StartNew();
        bool needSep = addLeadingSeparator;
        int  total   = _model.Dom.Pages.Count;
        int  blockCount = 0;
        for (int i = from; i < to && i < total; i++)
        {
            bool pageBoundary = needSep;
            needSep = true;

            bool firstOfPage = true;
            int  perPage     = 0;
            foreach (var block in _model.Dom.Pages[i].Blocks)
            {
                var para = BuildFlowParagraph(block);
                if (para is null) continue;
                if (pageBoundary && firstOfPage)
                    ApplyPageBoundary(para);
                firstOfPage = false;
                fd.Blocks.Add(para);
                perPage++;
            }
            _pageFdBlockCounts.Add(perPage);
            blockCount += perPage;
        }
        Core.Logging.AppLogger.Info("Render", "RenderPageRange [{0}..{1}) — {2} blocks in {3}ms",
            from, to, blockCount, sw.ElapsedMilliseconds);
    }


    // Visually marks a page boundary on the first block of a page (a top rule),
    // instead of inserting an empty separator paragraph that a screen reader would
    // stop on and that makes the following heading announce twice.
    private static void ApplyPageBoundary(System.Windows.Documents.Block block)
    {
        block.BorderBrush     = Brushes.Gray;
        block.BorderThickness = new Thickness(0, 1, 0, 0);
        block.Padding         = new Thickness(block.Padding.Left, 10, block.Padding.Right, block.Padding.Bottom);
        block.Margin          = new Thickness(block.Margin.Left, 10, block.Margin.Right, block.Margin.Bottom);
    }

    // Loads the next buffer chunk and appends it to the FlowDocument.
    // Appends one chunk of pages forward. Used by NavigateToPage when the user
    // moves the caret close to the loaded edge. We don't auto-trim — for huge
    // docs we auto-select single-page mode in SetContinuous instead.
    private void ExtendContinuousBuffer()
    {
        int total = _model.Dom.Pages.Count;
        if (_contBufferEnd >= total) return;

        int chunkSize = Math.Min(5, total - _contBufferEnd);
        int newEnd    = _contBufferEnd + chunkSize;
        Core.Logging.AppLogger.Debug("Render", "ExtendContinuousBuffer: appending pages [{0}..{1})",
            _contBufferEnd, newEnd);
        RenderPageRange(DocEditor.Document, _contBufferEnd, newEnd, addLeadingSeparator: true);
        _contBufferEnd = newEnd;

        UpdateSlider();
    }

    // Discards the current buffer and loads a fresh small window centred on pageIndex.
    // Used for large jumps so only a bounded number of pages are rendered synchronously
    // regardless of how far the user jumped. Rebuilding into an empty FlowDocument is
    // dramatically faster than incremental append/remove on a populated one.
    private void ReloadBufferAtPage(int pageIndex)
    {
        int total = _model.Dom.Pages.Count;
        if (total == 0) return;
        pageIndex = Math.Clamp(pageIndex, 0, total - 1);

        // Window starts a few pages before the target (for back-context) and grows
        // forward under the block cap.
        int leadBefore = Math.Min(3, pageIndex);
        int newStart   = pageIndex - leadBefore;
        int newEnd     = DecideWindowEnd(newStart, total);

        Core.Logging.AppLogger.Info("Render", "ReloadBufferAtPage({0}): rendering [{1}..{2})",
            pageIndex, newStart, newEnd);
        DocEditor.ResetStyleTracking();
        var fd = DocEditor.Document;
        bool prevUndo = DocEditor.IsUndoEnabled;
        DocEditor.IsUndoEnabled = false;
        try
        {
            fd.Blocks.Clear();
            _pageFdBlockCounts.Clear();
            _contBufferStart = newStart;
            _contBufferEnd   = newStart;
            RenderPageRange(fd, newStart, newEnd, addLeadingSeparator: false);
            _contBufferEnd   = newEnd;
        }
        finally { DocEditor.IsUndoEnabled = prevUndo; }

        UpdateSlider();
    }

    private System.Windows.Documents.Block? BuildFlowParagraph(Core.Dom.Block b)
    {
        // Skip empty/whitespace-only text paragraphs in continuous view. An empty
        // navigable paragraph makes the screen reader's UIA line walk overrun into the
        // next paragraph, so the following line (often a heading) is announced twice.
        // Inter-paragraph spacing comes from paragraph styles/margins, not blank lines.
        if (b.BlockKind is BlockType.Paragraph or BlockType.Quote or BlockType.Code &&
            b.Runs.All(r => string.IsNullOrWhiteSpace(r.Text)))
            return null;

        // Mirror ScanMasterRichTextBox.LoadPage but inline here for continuous view.
        switch (b.BlockKind)
        {
            case BlockType.Paragraph:
            case BlockType.Heading:
            case BlockType.Quote:
            case BlockType.Code:
            {
                var para      = new Paragraph();
                var styleName = b.BlockKind == BlockType.Heading
                    ? $"Heading {b.Level}" : b.Style;

                // Apply the named WPF paragraph style (font size, weight, etc.)
                var res = Application.Current.TryFindResource(styleName);
                if (res is System.Windows.Style st) para.Style = st;

                // Tag the paragraph so the automation peer can report heading level
                // to NVDA/JAWS (UIA StyleId) and so style extraction round-trips.
                if (b.BlockKind == BlockType.Heading)
                    para.SetValue(ScanMasterRichTextBox.HeadingLevelProperty, b.Level);
                para.SetValue(ScanMasterRichTextBox.StyleNameProperty, styleName);

                para.TextAlignment = b.Alignment switch
                {
                    "center"  => TextAlignment.Center,
                    "right"   => TextAlignment.Right,
                    "justify" => TextAlignment.Justify,
                    _         => TextAlignment.Left,
                };

                // Invisible leading label for named (non-heading) styles —
                // mirrors ScanMasterRichTextBox.BuildParagraph so the
                // continuous view announces styles the same way the
                // paginated editor does. See StyleLabelFor for why headings
                // are excluded (already handled via the AutomationPeer).
                var label = ScanMasterRichTextBox.StyleLabelFor(b.BlockKind, styleName);
                if (label is not null)
                    para.Inlines.Add(ScanMasterRichTextBox.MakeStyleLabelRun(label));

                foreach (var run in b.Runs)
                {
                    var wr = new System.Windows.Documents.Run(run.Text);
                    if (run.Bold)   wr.FontWeight = FontWeights.Bold;
                    if (run.Italic) wr.FontStyle  = FontStyles.Italic;
                    para.Inlines.Add(wr);
                }
                return para;
            }
            case BlockType.Image:
                // Render via the shared helper so images carry a screen-reader-
                // announced caption (even when the bytes can't be loaded).
                return ScanMasterRichTextBox.CreateImageBlock(b, ResolveImageSource(b.ImagePath));
            case BlockType.Break when b.BreakType == "page":
                // In continuous view a form-feed page-break paragraph is redundant
                // (page boundaries are shown by the top border on each page's first
                // block) and, being an empty navigable line, it makes the screen
                // reader announce the following heading twice. Skip it.
                return null;

            default:
                return null;
        }
    }

    /// <summary>Resolves an image block's source from the document's embedded image
    /// data (keyed by Block.ImagePath), falling back to a file path on disk.</summary>
    private System.Windows.Media.ImageSource? ResolveImageSource(string? imagePath)
    {
        if (string.IsNullOrEmpty(imagePath)) return null;
        try
        {
            byte[]? bytes = null;
            if (_model.Dom.ImageData?.TryGetValue(imagePath, out var b) == true && b.Length > 0)
                bytes = b;
            else if (System.IO.File.Exists(imagePath))
                bytes = System.IO.File.ReadAllBytes(imagePath);
            if (bytes is null) return null;

            var bmp = new System.Windows.Media.Imaging.BitmapImage();
            bmp.BeginInit();
            bmp.CacheOption  = System.Windows.Media.Imaging.BitmapCacheOption.OnLoad;
            bmp.StreamSource = new System.IO.MemoryStream(bytes);
            bmp.EndInit();
            bmp.Freeze();
            return bmp;
        }
        catch
        {
            return null;   // unreadable/corrupt image
        }
    }

    // Defer focus so it fires after menu-close / button-release focus returns
    // that WPF dispatches synchronously after command handlers complete.
    private void FocusEditor()
        => Dispatcher.BeginInvoke(
            new Action(() => DocEditor.Focus()),
            System.Windows.Threading.DispatcherPriority.Input);

    private void SaveContinuousView()
    {
        // In continuous view we don't extract per-page — too complex for now.
        // Mark dirty so the user knows to save explicitly.
        _model.MarkDirty();
    }

    private void ScrollToPageInContinuousView(int pageIndex)
    {
        // Collect all blocks so we can find the first content paragraph
        // of the target page (i.e. the block just after the Nth gray separator).
        var blocks = DocEditor.Document.Blocks.ToList();

        // The FlowDocument starts at _contBufferStart, so separator N in the document
        // corresponds to the boundary between pages (_contBufferStart + N - 1) and
        // (_contBufferStart + N).  The target's local index is (pageIndex - _contBufferStart).
        int localIndex = pageIndex - _contBufferStart;

        Paragraph? target = null;

        if (localIndex <= 0)
        {
            // First page in the buffer — first non-separator paragraph in the document.
            target = blocks.OfType<Paragraph>()
                           .FirstOrDefault(p => p.Background != Brushes.Gray);
        }
        else
        {
            int separatorCount = 0;
            bool pastSeparator = false;
            foreach (var fb in blocks)
            {
                if (!pastSeparator)
                {
                    if (fb is Paragraph sep && sep.Background == Brushes.Gray)
                    {
                        separatorCount++;
                        if (separatorCount == localIndex)
                            pastSeparator = true;
                    }
                }
                else
                {
                    // First content paragraph after the separator.
                    if (fb is Paragraph cp)
                    {
                        target = cp;
                        break;
                    }
                }
            }
        }

        if (target is null) return;

        // Move the caret — scrolls the RichTextBox to the new position and
        // triggers OnSelectionChanged so style/heading is announced.
        var insertPos = target.ContentStart.GetInsertionPosition(LogicalDirection.Forward);
        if (insertPos is not null)
            DocEditor.CaretPosition = insertPos;

        target.BringIntoView();

        // Only transfer focus if the editor doesn't already have it.
        // Re-focusing causes NVDA to re-read the current line, producing
        // a duplicate speech announcement of the heading text.
        if (!DocEditor.IsKeyboardFocusWithin)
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

        DocGrid.ColumnDefinitions[0].Width = _showImage ? new GridLength(350) : new GridLength(0);
        ImageSplitter.Visibility = _showImage && _showText ? Visibility.Visible : Visibility.Collapsed;
        DocEditor.Visibility = _showText ? Visibility.Visible : Visibility.Collapsed;

        LoadCurrentPage();

        if (_showText)
            FocusEditor();
    }

    // -----------------------------------------------------------------
    // Page thumbnails (RenderTargetBitmap)
    // -----------------------------------------------------------------

    /// <summary>
    /// Renders the current page content to a 120×160 thumbnail bitmap.
    /// Call this after LoadCurrentPage() while the editor is visible.
    /// </summary>
    public BitmapSource? RenderThumbnail(int width = 120, int height = 160)
    {
        if (!IsLoaded || !IsVisible) return null;
        try
        {
            // Scale editor content to thumbnail size
            double scaleX = width  / ActualWidth;
            double scaleY = height / ActualHeight;
            double scale  = Math.Min(scaleX, scaleY);

            var rtb = new RenderTargetBitmap(
                (int)(ActualWidth * scale),
                (int)(ActualHeight * scale),
                96 * scale, 96 * scale,
                PixelFormats.Pbgra32);

            var transform = new ScaleTransform(scale, scale);
            var drawingVisual = new DrawingVisual();
            using (var dc = drawingVisual.RenderOpen())
            {
                var vb = new VisualBrush(DocEditor)
                {
                    Stretch = Stretch.None,
                    AlignmentX = AlignmentX.Left,
                    AlignmentY = AlignmentY.Top,
                };
                dc.DrawRectangle(vb, null,
                    new Rect(0, 0, ActualWidth * scale, ActualHeight * scale));
            }
            rtb.Render(drawingVisual);
            rtb.Freeze();
            return rtb;
        }
        catch { return null; }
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
