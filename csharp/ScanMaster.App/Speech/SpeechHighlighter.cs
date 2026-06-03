// SpeechHighlighter — highlights the current word / sentence / paragraph
// in a WPF RichTextBox as SAPI5 speaks it.
//
// Approach (mirrors Python scan_master/speech_engine.py):
//   1. Before speech starts, extract plain text from the FlowDocument and build
//      a TextPointer[] array: _pointers[i] = FlowDocument position matching
//      plain-text character index i.  This gives O(1) offset → TextPointer lookup.
//   2. Subscribe to SpeechManager.WordBoundary / SentenceBoundary.
//   3. On each event, apply a coloured background to the corresponding TextRange.
//   4. On Detach or speech completion, clear all highlights.
//
// All methods are called on the WPF UI thread.

using System;
using System.Windows;
using System.Windows.Documents;
using System.Windows.Media;
using System.Windows.Threading;
using ScanMaster.App.Editor;
using ScanMaster.Core.Logging;
using ScanMaster.Core.Speech;

namespace ScanMaster.App.Speech;

public class SpeechHighlighter
{
    private ScanMasterRichTextBox? _editor;
    private SpeechManager?         _speech;
    private SpeechHighlightOptions _opts = SpeechHighlightOptions.Default;

    // Cached plain-text and pointer map
    private string        _plainText   = string.Empty;
    private TextPointer[] _pointers    = Array.Empty<TextPointer>();

    // Brushes (rebuilt on Attach when options change)
    private Brush _wordBrush      = Brushes.Yellow;
    private Brush _sentenceBrush  = new SolidColorBrush(Color.FromRgb(0xFF, 0xF0, 0xA0));
    private Brush _paragraphBrush = new SolidColorBrush(Color.FromRgb(0xE8, 0xF4, 0xFF));

    // Last highlighted ranges (to clear on next word)
    private TextRange? _lastWordRange;
    private TextRange? _lastSentenceRange;

    // ── Public API ────────────────────────────────────────────────────────────

    public void Attach(ScanMasterRichTextBox editor, SpeechManager speech,
                       SpeechHighlightOptions opts, TextPointer? startFrom = null)
    {
        Detach(); // clear any previous attachment

        _editor = editor;
        _speech = speech;
        _opts   = opts;

        _wordBrush      = ParseBrush(opts.WordColour)      ?? Brushes.Yellow;
        _sentenceBrush  = ParseBrush(opts.SentenceColour)  ?? Brushes.LightYellow;
        _paragraphBrush = ParseBrush(opts.ParagraphColour) ?? Brushes.AliceBlue;

        if (opts.HighlightWord || opts.HighlightSentence || opts.HighlightParagraph || opts.TrackInsertionPoint)
            BuildPointerMap(editor.Document, startFrom);

        speech.WordBoundary     += OnWordBoundary;
        speech.SentenceBoundary += OnSentenceBoundary;
        speech.SpeakCompleted   += OnSpeakCompleted;

        AppLogger.Debug("Highlight", "Attached — {0} chars, word={1} sentence={2} track={3}",
            _plainText.Length, opts.HighlightWord, opts.HighlightSentence, opts.TrackInsertionPoint);
    }

    public void Detach()
    {
        if (_speech is not null)
        {
            _speech.WordBoundary     -= OnWordBoundary;
            _speech.SentenceBoundary -= OnSentenceBoundary;
            _speech.SpeakCompleted   -= OnSpeakCompleted;
        }
        ClearHighlights();
        _editor    = null;
        _speech    = null;
        _pointers  = Array.Empty<TextPointer>();
        _plainText = string.Empty;
    }

    // ── Event handlers ────────────────────────────────────────────────────────

    // SAPI fires BookmarkReached on the UI thread via SpeechSynthesizer._asyncWorkerUI
    // at DispatcherPriority.Normal (9).  Doing TextRange.ApplyPropertyValue +
    // CaretPosition = ptr at Normal priority starves user Input events (priority 5),
    // making the app completely unresponsive.  Re-post at Background (4) so
    // keyboard and mouse input are always processed first.

    private void OnWordBoundary(int offset, int len, string word)
    {
        AppLogger.Debug("Highlight", "WordBoundary offset={0} len={1} word={2}", offset, len, word);
        if (_editor is null) return;
        _editor.Dispatcher.InvokeAsync(() =>
        {
            if (_editor is null) return;
            if (_opts.HighlightWord)
            {
                ClearRange(ref _lastWordRange);
                _lastWordRange = ApplyHighlight(offset, len, _wordBrush);
            }
            if (_opts.TrackInsertionPoint)
            {
                var ptr = PointerAt(offset);
                if (ptr is not null)
                    _editor.CaretPosition = ptr;
            }
        }, DispatcherPriority.Background);
    }

    private void OnSentenceBoundary(int offset, int len)
    {
        if (_editor is null || !_opts.HighlightSentence) return;
        _editor.Dispatcher.InvokeAsync(() =>
        {
            ClearRange(ref _lastSentenceRange);
            _lastSentenceRange = ApplyHighlight(offset, len, _sentenceBrush);
        }, DispatcherPriority.Background);
    }

    private void OnSpeakCompleted()
    {
        _editor?.Dispatcher.InvokeAsync(ClearHighlights, DispatcherPriority.Background);
        AppLogger.Debug("Highlight", "SpeakCompleted — highlights cleared");
    }

    // ── Highlight logic ───────────────────────────────────────────────────────

    private TextRange? ApplyHighlight(int offset, int len, Brush brush)
    {
        if (_editor is null || offset < 0 || len <= 0) return null;
        var start = PointerAt(offset);
        var end   = PointerAt(offset + len);
        if (start is null || end is null) return null;
        try
        {
            var range = new TextRange(start, end);
            range.ApplyPropertyValue(TextElement.BackgroundProperty, brush);
            return range;
        }
        catch (Exception ex)
        {
            AppLogger.Debug("Highlight", "ApplyHighlight failed: {0}", ex.Message);
            return null;
        }
    }

    private void ClearHighlights()
    {
        ClearRange(ref _lastWordRange);
        ClearRange(ref _lastSentenceRange);
    }

    private static void ClearRange(ref TextRange? range)
    {
        if (range is null) return;
        try { range.ApplyPropertyValue(TextElement.BackgroundProperty, DependencyProperty.UnsetValue); }
        catch { /* range may be invalid if document was replaced */ }
        range = null;
    }

    // ── Pointer map ───────────────────────────────────────────────────────────

    private void BuildPointerMap(FlowDocument doc, TextPointer? startFrom = null)
    {
        // Extract plain text and build a parallel TextPointer[] array so that
        // _pointers[i] is the document position for _plainText[i].
        //
        // startFrom lets callers start from mid-document (e.g. current caret) so
        // word-boundary offsets emitted by the speech engine map to the right
        // document positions when reading from a non-zero start.
        //
        // O(N) algorithm: within each text run we advance a `pos` pointer one
        // character at a time via GetPositionAtOffset(1).  The previous code
        // called GetPositionAtOffset(i) inside the inner loop which is O(i) per
        // call, making the whole method O(N²) and freezing the UI for large docs.

        var start  = startFrom?.GetInsertionPosition(LogicalDirection.Forward) ?? doc.ContentStart;
        _plainText = new TextRange(start, doc.ContentEnd).Text;
        _pointers  = new TextPointer[_plainText.Length + 1];

        int charIdx = 0;
        var cur = start;

        while (cur is not null && cur.CompareTo(doc.ContentEnd) < 0)
        {
            if (cur.GetPointerContext(LogicalDirection.Forward) == TextPointerContext.Text)
            {
                // Walk through each character in this run, advancing pos by 1
                // each step — O(1) per character, O(N) total.
                var runText = cur.GetTextInRun(LogicalDirection.Forward);
                var pos = cur;
                for (int i = 0; i < runText.Length && charIdx < _pointers.Length - 1; i++)
                {
                    _pointers[charIdx++] = pos;
                    pos = pos.GetPositionAtOffset(1, LogicalDirection.Forward) ?? pos;
                }
            }

            cur = cur.GetNextContextPosition(LogicalDirection.Forward);
        }

        // Fill remaining slots (paragraph separators and sentinel) with ContentEnd
        for (int i = charIdx; i < _pointers.Length; i++)
            _pointers[i] = doc.ContentEnd;

        AppLogger.Debug("Highlight", "PointerMap built: {0} pointers for {1} chars",
            charIdx, _plainText.Length);
    }

    private TextPointer? PointerAt(int index)
    {
        if (_pointers.Length == 0) return null;
        index = Math.Clamp(index, 0, _pointers.Length - 1);
        return _pointers[index];
    }

    // ── Utility ───────────────────────────────────────────────────────────────

    private static Brush? ParseBrush(string? hex)
    {
        if (string.IsNullOrEmpty(hex)) return null;
        try
        {
            var colour = (Color)ColorConverter.ConvertFromString(hex);
            return new SolidColorBrush(colour);
        }
        catch { return null; }
    }
}
