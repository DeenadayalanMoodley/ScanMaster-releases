// Native RichEdit (msftedit.dll, RICHEDIT50W) editor control -- Phase 1 of
// the plan to replace ScanMaster.App/Editor/ScanMasterRichTextBox.cs (WPF
// FlowDocument/RichTextBox). See the plan's Context section for why:
// WPF's FlowDocument becomes unusably slow past a few thousand blocks
// (documented in DocumentView.xaml.cs), and its RichTextBoxAutomationPeer
// has no extension point for exposing a custom UIA StyleName attribute the
// way Word's document does.
//
// Phase 1 scope only: plain text + basic character formatting (bold,
// italic, underline) + paragraph alignment round-trips through RichEdit's
// Text Object Model (TOM). Deliberately NOT yet implemented (Phase 2):
// heading levels, named paragraph/character styles, images, lists, tables,
// footnotes, live spell check, undo-stack guarding during programmatic
// loads, and the custom UIA provider (Phase 3). This class is not wired
// into MainWindow/DocumentView yet -- it exists standalone so it can be
// exercised and reviewed before any shipping code depends on it.
//
// TOM interop uses `dynamic` (IDispatch late-binding) rather than
// hand-declared [ComImport] interfaces, carried forward from the Phase-0
// spike's approach (ScanMaster.RichEditSpike) for the same reason: TOM's
// ITextRange/ITextFont/ITextPara are large dual interfaces, and getting
// every vtable slot's signature exactly right from memory/documentation
// without exhaustive interactive testing access risks a silent, hard-to-
// diagnose mismatch. This is a conscious, flagged deviation from the plan's
// aspiration to use early-bound interop in the real implementation --
// revisit as a follow-up performance pass once the architecture is proven
// end-to-end. Every TOM member name and constant used below was verified
// against Microsoft's published tom.h documentation this session (not
// recalled from unverified memory) -- see the accompanying commit/session
// notes for the exact values checked (tomAlignLeft=0, tomAlignCenter=1,
// tomAlignRight=2, tomAlignJustify=3, tomTrue=-1, tomFalse=0).

using System.IO;
using System.Runtime.InteropServices;
using System.Windows.Automation;
using System.Windows.Automation.Peers;
using System.Windows.Automation.Provider;
using System.Windows.Interop;
using ScanMaster.App.Editor.RichEdit.Interop;
using ScanMaster.Core.Logging;
using Dom = ScanMaster.Core.Dom;

namespace ScanMaster.App.Editor.RichEdit;

public sealed class ScanMasterRichEditBox : HwndHost
{
    private const int WM_GETOBJECT   = 0x003D;
    private const int WM_LBUTTONDOWN = 0x0201;
    private const int WM_KEYDOWN     = 0x0100;
    private const int WM_SYSKEYDOWN  = 0x0104;
    private const int WM_CONTEXTMENU = 0x007B;
    private const int WM_SETFOCUS    = 0x0007;
    private const int WM_KILLFOCUS   = 0x0008;
    private const int VK_TAB         = 0x09;

    // OBJID_NATIVEOM (winuser.h) -- the object identifier NVDA's own
    // dedicated RichEdit support (NVDAObjects.window.edit.Edit, confirmed
    // via the user's NVDA debug log) uses with AccessibleObjectFromWindow
    // to get the real ITextDocument (TOM) straight from msftedit.dll,
    // separately from the generic UI Automation client-object request.
    // See WM_GETOBJECT's own handling below for why this must NOT be
    // intercepted the same way as everything else.
    private const long OBJID_NATIVEOM = -16;

    // TOM constants (tomConstants, tom.h) -- verified against Microsoft
    // Learn's published enum values this session, not recalled from memory.
    private const int TomFalse       = 0;
    private const int TomTrue        = -1;
    private const int TomAlignLeft    = 0;
    private const int TomAlignCenter  = 1;
    private const int TomAlignRight   = 2;
    private const int TomAlignJustify = 3;

    // ITextPara.Style values for built-in paragraph styles. Headings 1-9 are
    // natively understood by RichEdit/TOM (no custom stylesheet needed) --
    // verified against Microsoft's published tomConstants values this
    // session: tomParaStyleNormal=-1, tomParaStyleHeading1=-2, ...,
    // tomParaStyleHeading9=-10 (level N -> -(N+1)).
    private const int TomParaStyleNormal = -1;
    private static int TomParaStyleHeading(int level) => -(level + 1);

    // Move() unit for "next character-formatting boundary" -- used to walk
    // a paragraph's distinct bold/italic/underline runs on extraction.
    private const int TomCharFormat = 13;

    // TOM's "mixed value" sentinel: reading a Font/Para property over a
    // range/selection spanning differing values returns this instead of
    // tomTrue/tomFalse -- e.g. a selection covering both bold and non-bold
    // text. Verified against Microsoft's tomConstants documentation this
    // session. Used by GetSelectionFormatting for toolbar tri-state (the
    // grayed/indeterminate look a formatting toggle button shows when the
    // selection has mixed formatting).
    private const int TomUndefined = -9999999;

    // ITextPara.ListType values -- verified against Wine's tom.idl this
    // session (a real reimplementation of the same COM contract, used
    // because Microsoft's own docs list the symbol names but not their
    // numeric values). Base numbering-kind values are low bits (1-7);
    // tomListNone is 0 (absent from every list -- confirmed by the "no
    // list" default meaning 0 the same way tomParaStyleNormal/tomFalse do).
    // The three format flags (parentheses/period/plain) are separate high
    // bits ORed with the base kind; only tomListPeriod is used here, since
    // it's the closest match to Word's default "1." numbering and the old
    // WPF editor didn't distinguish beyond ordered-vs-not anyway.
    private const int TomListNone            = 0;
    private const int TomListBullet          = 1;
    private const int TomListNumberAsArabic  = 2;
    private const int TomListNumberAsLCLetter = 3;
    private const int TomListNumberAsUCLetter = 4;
    private const int TomListNumberAsLCRoman  = 5;
    private const int TomListNumberAsUCRoman  = 6;
    private const int TomListPeriod          = 0x20000;
    private const int TomListTypeMask        = 0xFFFF; // isolates the base numbering kind from the format flags

    private IntPtr _richEditHwnd;
    private IRawElementProviderSimple? _uiaProvider;
    private IntPtr _msftEditModule;

    // Named (non-heading) paragraph styles. Confirmed this session (see
    // Microsoft's "About Text Object Model" documentation) that TOM has NO
    // style-sheet/name object model at all -- not even in TOM2 -- so
    // ITextPara.Style is purely a numeric tag mirroring RTF's "\s<n>", with
    // no way to ask RichEdit "what is style index N called". Style NAMES
    // only exist inside an RTF "\stylesheet" text stream, which we're not
    // using. So the index<->name mapping is kept here, app-side, exactly
    // the way heading levels are NOT (those map to RichEdit's own built-in
    // negative style constants and need no bookkeeping at all).
    private readonly Dictionary<string, int> _styleNameToIndex = new();
    private readonly Dictionary<int, string> _styleIndexToName = new();
    private int _nextStyleIndex = 1; // must stay >= 0, clear of the negative heading/normal constants

    // Image blocks (Phase 2). RichEdit has no per-object custom-attribute
    // storage we can piggyback on for alt-text/path metadata, so we track it
    // ourselves, in insertion order, and match it back up on extraction by
    // position: the Nth embedded-object character encountered corresponds to
    // the Nth entry inserted by LoadPage. This assumes images aren't
    // reordered/added/removed by the user between LoadPage and ExtractPage --
    // a real per-object binding (via REOBJECT.dwUser) is a follow-up once the
    // control supports live editing; today LoadPage/ExtractPage only round-
    // trip a freshly loaded page, so order is guaranteed to match.
    private readonly List<ImageMeta> _insertedImages = new();

    // Block indices (into the flat sequence ExtractPages/ExtractPage builds)
    // where page 2, 3, ... start -- page 1 always starts at index 0 so isn't
    // recorded. Populated by LoadPages, consumed by ExtractPages.
    private readonly List<int> _pageBoundaryBlockIndices = new();

    // Phase 6 (continuous-view migration): character offsets (into the same
    // single concatenated buffer) where page 2, 3, ... start -- parallel to
    // _pageBoundaryBlockIndices but in TOM character-offset terms instead of
    // flat block-index terms, since DocumentView's continuous-mode page
    // navigation needs to Select()/scroll to a specific character position,
    // not a block index. Shares the same batch-level granularity caveat as
    // _pageBoundaryBlockIndices: if the first one-or-more blocks of a page
    // are skipped (e.g. blank paragraphs), the recorded offset is that of
    // the first block that actually got emitted, not literally block 0 of
    // that page -- consistent with what ExtractPages already does with the
    // block-index list, not a new inaccuracy.
    private readonly List<int> _pageBoundaryCharOffsets = new();

    /// <summary>Character offsets where page 2, 3, ... of the most recent
    /// <see cref="LoadPages"/> call start (page 1 always starts at offset 0,
    /// so isn't included) -- lets a caller map a page index to a Select()
    /// target without re-deriving it from scratch. Empty if the buffer was
    /// loaded via plain <see cref="LoadPage"/> or never loaded.</summary>
    public IReadOnlyList<int> GetPageBoundaryOffsets() => _pageBoundaryCharOffsets;

    /// <summary>Character offsets (the start of whatever paragraph follows)
    /// where an in-page <c>Dom.BlockType.Break</c> ("page" break) applies its
    /// SpaceBefore visual cue -- populated both by LoadPages (for Break
    /// blocks present in the loaded DOM) and by InsertPageBreakAtCaret (for
    /// live inserts), and consulted by ExtractBlocks to reconstruct the
    /// Break block on the way back out. Tier 2: previously an in-page break
    /// could be loaded/displayed but never round-tripped back to a Dom.Block
    /// at all (a real, flagged gap) -- this closes that gap for both the
    /// load-time and live-insert cases with the same mechanism.</summary>
    private readonly HashSet<int> _inPageBreakOffsets = new();

    private const char WchEmbedding = '￼'; // TOM's plain-text stand-in for an embedded OLE object

    private sealed record ImageMeta(string? ImagePath, string? ImageAlt, int? Width, int? Height, byte[] Bytes);

    // Tables (Phase 2). Same insertion-order positional-matching pattern as
    // images (RichEdit gives no per-table custom-attribute storage either),
    // but matched via literal marker-character parsing on extraction rather
    // than TOM's Move(tomCell)/Move(tomRow) navigation -- this session's own
    // exploratory probe (DebugProbeTableInsertion) found Move(tomCell, 1)
    // returns 0 (doesn't move) from a freshly inserted table's start, and
    // Microsoft's own "RichEdit 8.0 TOM Table Interfaces" blog post
    // documents real edge-case bugs even in basic native row operations --
    // parsing the raw marker sequence ourselves (confirmed via that same
    // probe: each row is U+FFF9,'\r', then one U+0007 cell mark per column,
    // then U+FFFB,'\r', rows back-to-back with no separator) sidesteps that
    // risk entirely, at the cost of only supporting rectangular tables with
    // one plain-text run per cell (no nested blocks/formatting per cell --
    // flagged, not silently dropped).
    private const char TableRowStart = '\uFFF9'; // row-start marker, verified via this session's InsertTable probe
    private const char TableRowEnd   = '\uFFFB'; // row-end marker, verified via this session's InsertTable probe
    private const char TableCellMark = '\u0007'; // BEL -- RichEdit's "cell mark" character, per Microsoft's own TOM table blog post
    private readonly List<(int Rows, int Cols)> _insertedTables = new();

    // Footnote/endnote reference identity (Run.NoteRef). Same insertion-
    // order positional-matching pattern as images/tables -- RichEdit has no
    // per-run custom-attribute storage to hang this on. Unlike images,
    // there's no distinct embedded-object character to key off; instead
    // this piggybacks on Dom.Run's own documented convention (see
    // DomModel.cs's comment on NoteRef: "this run is the in-text marker
    // (rendered superscript)") -- a NoteRef run is ALWAYS superscript by the
    // DOM's own contract, so every superscripted run encountered on
    // extraction is matched, in order, against this queue. Known, flagged
    // gap: a document that also has genuine non-footnote superscript text
    // (e.g. "x²") interleaved with real footnote markers would misattribute
    // NoteRef to the wrong run, since TOM gives no way to tell them apart --
    // narrow enough not to block shipping this, but a real limitation.
    private readonly List<string> _insertedNoteRefs = new();

    /// <summary>Tri-state formatting snapshot for a formatting toolbar --
    /// see <see cref="GetSelectionFormatting"/>. A null bool/string means
    /// the selection has mixed values for that property.</summary>
    public sealed record SelectionFormatting(
        bool? Bold, bool? Italic, bool? Underline, bool? Superscript, bool? Subscript, string? Alignment);

    private int GetOrAddStyleIndex(string styleName)
    {
        if (_styleNameToIndex.TryGetValue(styleName, out var existing)) return existing;
        int index = _nextStyleIndex++;
        _styleNameToIndex[styleName] = index;
        _styleIndexToName[index] = styleName;
        return index;
    }

    public ScanMasterRichEditBox()
    {
        // See ScanMaster.RichEditSpike's README.md / RichEditHwndHost.cs for
        // why all three of these overrides are needed -- verified
        // interactively this session against real focus/Tab/arrow-key bugs.
        Focusable = true;
        GotFocus += (_, _) =>
        {
            if (_richEditHwnd != IntPtr.Zero) NativeMethods.SetFocus(_richEditHwnd);
        };
    }

    protected override HandleRef BuildWindowCore(HandleRef hwndParent)
    {
        _msftEditModule = NativeMethods.LoadLibrary("msftedit.dll");
        if (_msftEditModule == IntPtr.Zero)
            throw new InvalidOperationException(
                $"Failed to load msftedit.dll (Win32 error {Marshal.GetLastWin32Error()}).");

        _richEditHwnd = NativeMethods.CreateWindowEx(
            0,
            NativeMethods.MsftEditWindowClass,
            "",
            NativeMethods.WS_CHILD | NativeMethods.WS_VISIBLE | NativeMethods.WS_VSCROLL |
            NativeMethods.ES_MULTILINE | NativeMethods.ES_AUTOVSCROLL |
            NativeMethods.ES_WANTRETURN | NativeMethods.ES_NOHIDESEL,
            0, 0, 0, 0,
            hwndParent.Handle, IntPtr.Zero, IntPtr.Zero, IntPtr.Zero);

        if (_richEditHwnd == IntPtr.Zero)
            throw new InvalidOperationException(
                $"Failed to create RICHEDIT50W window (Win32 error {Marshal.GetLastWin32Error()}).");

        NativeMethods.SendMessage(_richEditHwnd, NativeMethods.EM_SETTEXTMODE,
            (IntPtr)(NativeMethods.TM_RICHTEXT | NativeMethods.TM_MULTILEVELUNDO | NativeMethods.TM_MULTICODEPAGE),
            IntPtr.Zero);

        // Turn on EN_SELCHANGE notifications, then subclass the PARENT
        // window (hwndParent, a WPF-internal hosting window this control
        // doesn't own) to actually receive them -- see SelectionChanged's
        // own doc comment for the full explanation of why this is needed.
        NativeMethods.SendMessage(_richEditHwnd, NativeMethods.EM_SETEVENTMASK,
            IntPtr.Zero, (IntPtr)NativeMethods.ENM_SELCHANGE);
        SubclassParentForSelChange(hwndParent.Handle);

        // Captured once, before any content is loaded, as the "no override"
        // reset value for FontFace/FontSize when a Dom.Run's own field is
        // null (Phase 7 audit fix). Unlike ForeColor/BackColor, TOM's
        // Font.Name/Font.Size have no tomAutoColor-style "use the default"
        // sentinel, so the real fix is to capture whatever this fresh
        // control's own actual default is and use that as the explicit
        // reset -- otherwise a plain run written right after a custom-font
        // run would silently inherit that font, since RichEdit inherits the
        // previous character's format for newly-inserted text with no
        // explicit override.
        dynamic bootstrapDoc = GetTextDocument();
        dynamic bootstrapRange = bootstrapDoc.Range(0, 0);
        _defaultFontFace = (string)bootstrapRange.Font.Name;
        _defaultFontSize = (float)bootstrapRange.Font.Size;
        // Font.ForeColor has no tomAutoColor "use the default" sentinel the
        // way Font.BackColor's own doc comment (SetSelectionHighlightColor)
        // claims -- setting it to tomAutoColor throws (E_INVALIDARG,
        // discovered via the spike round-trip test, not assumed). Capture
        // this fresh control's own real default text/background color
        // instead, as the explicit reset value for a null Colour/Highlight.
        // BackColor = tomAutoColor also turned out to throw here too, on a
        // freshly-created Range object specifically (unlike
        // SetSelectionHighlightColor's Selection-object usage elsewhere,
        // which was never actually exercised with a null/reset argument by
        // the existing test suite) -- same fix applied for consistency and
        // because it's already proven reliable for ForeColor/Font/Size.
        _defaultForeColorRef = (int)bootstrapRange.Font.ForeColor;
        _defaultBackColorRef = (int)bootstrapRange.Font.BackColor;
        // Same "capture this fresh control's own real default, use it as
        // the explicit reset for a null Dom.Run.Lang" pattern as FontFace/
        // FontSize above (Phase 7 item 6 -- language round-trip was found
        // missing from that same audit pass).
        _defaultLcid = (int)bootstrapRange.Font.LanguageID;

        return new HandleRef(this, _richEditHwnd);
    }

    private string _defaultFontFace = "Segoe UI";
    private float _defaultFontSize = 11f;
    private int _defaultForeColorRef;
    private int _defaultBackColorRef;
    private int _defaultLcid;

    protected override void DestroyWindowCore(HandleRef hwnd)
    {
        UnsubclassParent();
        NativeMethods.DestroyWindow(hwnd.Handle);
        _richEditHwnd = IntPtr.Zero;
    }

    // -----------------------------------------------------------------
    // Live selection-changed sync (Phase 6, the last Tier 2 item). RichEdit
    // delivers EN_SELCHANGE via WM_NOTIFY to the RichEdit's PARENT window,
    // not to _richEditHwnd itself -- this control's own WndProc override
    // below only ever sees messages sent to _richEditHwnd (confirmed by
    // BuildWindowCore returning _richEditHwnd directly as the hosted
    // window), so real Win32 subclassing of hwndParent (a WPF-internal
    // window this control doesn't own) is the only way to catch it. This
    // is a materially different, more invasive technique than anything
    // else in this class -- SetWindowLongPtr installs a new WndProc on a
    // window WPF's own internals also pump messages through, so every
    // unrecognized message is forwarded via CallWindowProc to the ORIGINAL
    // WndProc, never swallowed, to avoid breaking whatever WPF itself
    // needs that window to keep doing.
    // -----------------------------------------------------------------

    /// <summary>Fires whenever the native editor's selection/caret changes
    /// (EN_SELCHANGE). The MainWindow-level status-bar/style-combo sync
    /// that used to only fire on tab-switch for the native editor can now
    /// subscribe here for real live, per-keystroke updates.</summary>
    public event Action? SelectionChanged;

    /// <summary>Fires when the native RichEdit child genuinely loses real
    /// Win32 focus (WM_KILLFOCUS). Real, diagnostically-confirmed need
    /// (not speculative): WPF's own internal focus-settling machinery has
    /// been caught repeatedly stealing native focus back to the top-level
    /// window hwnd (and, once, to an ordinary WPF Button) for a couple of
    /// seconds after every explicit focus request. MainWindow uses this to
    /// trigger its own guarded restore logic -- bounded to a short window
    /// after each explicit request (see MainWindow's own wiring comment
    /// for why an earlier unbounded version was reverted), not for the
    /// entire session.</summary>
    public event Action? NativeFocusLost;

    private IntPtr _parentHwnd = IntPtr.Zero;
    private IntPtr _origParentWndProc = IntPtr.Zero;
    // Keeping the delegate alive in a field is required -- GetFunctionPointerForDelegate
    // hands the CLR marshaler a raw function pointer into this delegate's thunk; if the
    // delegate itself were only a local/temporary, the GC could collect it while native
    // code (SetWindowLongPtr's installed callback) still holds that pointer, corrupting
    // the parent window's message pump the next time any message arrives.
    private NativeMethods.WndProcDelegate? _parentWndProcDelegate;

    private void SubclassParentForSelChange(IntPtr parentHwnd)
    {
        _parentHwnd = parentHwnd;
        _parentWndProcDelegate = ParentWndProc;
        var newProc = Marshal.GetFunctionPointerForDelegate(_parentWndProcDelegate);
        _origParentWndProc = NativeMethods.SetWindowLongPtr(_parentHwnd, NativeMethods.GWLP_WNDPROC, newProc);
    }

    private void UnsubclassParent()
    {
        if (_parentHwnd != IntPtr.Zero && _origParentWndProc != IntPtr.Zero)
            NativeMethods.SetWindowLongPtr(_parentHwnd, NativeMethods.GWLP_WNDPROC, _origParentWndProc);
        _parentHwnd = IntPtr.Zero;
        _origParentWndProc = IntPtr.Zero;
        _parentWndProcDelegate = null;
    }

    private IntPtr ParentWndProc(IntPtr hWnd, int msg, IntPtr wParam, IntPtr lParam)
    {
        if (msg == NativeMethods.WM_NOTIFY && lParam != IntPtr.Zero)
        {
            var hdr = Marshal.PtrToStructure<NativeMethods.NMHDR>(lParam);
            if (hdr.hwndFrom == _richEditHwnd && hdr.code == NativeMethods.EN_SELCHANGE)
            {
                SelectionChanged?.Invoke();
                RaiseUiaSelectionChanged();
            }
        }

        return NativeMethods.CallWindowProc(_origParentWndProc, hWnd, msg, wParam, lParam);
    }

    /// <summary>Real fix for an NVDA regression found during the Phase 4
    /// sweep: NVDA's own caret tracking would silently stop following the
    /// insertion point during Say-All (recoverable only by moving focus
    /// away and back) even though <see cref="SelectionChanged"/> itself
    /// fires correctly on every EN_SELCHANGE. Root cause: this control's
    /// custom UIA provider (Phase 3) never actually told AT clients the
    /// selection changed -- EN_SELCHANGE only drives OUR OWN event, it does
    /// not automatically translate into a UIA notification. Per Microsoft's
    /// own documented contract for custom text providers, a provider must
    /// explicitly raise TextPatternIdentifiers.TextSelectionChangedEvent
    /// whenever the selection moves, including PROGRAMMATIC moves like the
    /// Say-All highlighter's per-word Select() calls (MainWindow.
    /// OnNativeWordBoundary) -- those never went through real keyboard
    /// input, which is likely why NVDA's caret tracking could keep working
    /// for a while via some other incidental signal before drifting out of
    /// sync. Eagerly creates _uiaProvider if it doesn't exist yet (same
    /// reasoning as RaiseUiaFocusChanged below -- don't depend on WM_GETOBJECT
    /// having already happened), then guards on ClientsAreListening (cheap,
    /// avoids the marshaling cost when no AT client is attached).</summary>
    private void RaiseUiaSelectionChanged()
    {
        if (_richEditHwnd == IntPtr.Zero || !AutomationInteropProvider.ClientsAreListening) return;
        _uiaProvider ??= new Uia.ScanMasterUiaRootProvider(this, _richEditHwnd);
        AutomationInteropProvider.RaiseAutomationEvent(
            TextPatternIdentifiers.TextSelectionChangedEvent, _uiaProvider,
            new AutomationEventArgs(TextPatternIdentifiers.TextSelectionChangedEvent));
    }

    /// <summary>Raises focus-changed via the WPF AutomationPeer (not the raw
    /// native provider -- an earlier attempt at the latter made NVDA lose
    /// caret tracking entirely, see git history). This alone is neutral: it
    /// doesn't change what NVDA announces (WPF's built-in
    /// HwndHostAutomationPeer still reports as generic "Pane"), but it's
    /// harmless and eagerly creates _uiaProvider, closing a chicken-and-egg
    /// gap for RaiseUiaSelectionChanged.
    ///
    /// IMPORTANT (Phase 8 NVDA sweep, focus-bug investigation): a whole
    /// session was spent chasing an apparent "editor never gets real focus
    /// on first load, only recoverable by tabbing away and back" bug --
    /// multiple raw-provider-raise variations, timing changes, and a native
    /// SetFocus bypass were all tried and reverted, each confirmed
    /// ineffective via real NVDA/JAWS testing. It turned out the user had
    /// been testing a STALE build the whole time (`dist\ScanMaster\
    /// ScanMaster.exe`, never rebuilt during the session) instead of the
    /// actual Debug build being changed. Once testing the correct binary,
    /// arrow-key reading worked immediately on first focus, no workaround
    /// needed, with NO further code changes beyond what's in this method
    /// today (the peer-only raise, unchanged from before that whole
    /// investigation started) plus the startup call-site cleanup in
    /// App.xaml.cs/MainWindow.FocusActiveEditor (see there). So: this
    /// "WPF/UIA architecture limitation" may never have been real -- or at
    /// least isn't currently reproducible. If it resurfaces, verify which
    /// binary is actually running (path + file timestamp) before
    /// investigating further; that single check was the actual fix this
    /// time.</summary>
    private void RaiseUiaFocusChanged()
    {
        if (_richEditHwnd == IntPtr.Zero) return;
        _uiaProvider ??= new Uia.ScanMasterUiaRootProvider(this, _richEditHwnd);

        var peer = FrameworkElementAutomationPeer.FromElement(this);
        peer?.RaiseAutomationEvent(AutomationEvents.AutomationFocusChanged);
    }

    // OnCreateAutomationPeer => null was tried TWICE (once before the
    // startup focus-timing fix, once after) and made things worse BOTH
    // times -- second attempt landed focus on the page sidebar's ListView
    // ("ScanMaster.exe list"), not just a coincidence of the first attempt's
    // confounding timing bug. Two independent failures with the same change
    // means this approach is wrong, not unlucky -- permanently abandoned,
    // do not retry again without genuinely new information (e.g. a real
    // WinEvent/UIA focus-event trace via AccEvent.exe or Inspect.exe's
    // event log, not more reasoning from source code alone).

    protected override void OnWindowPositionChanged(System.Windows.Rect rcBoundingBox)
    {
        base.OnWindowPositionChanged(rcBoundingBox);
        if (_richEditHwnd != IntPtr.Zero)
            NativeMethods.MoveWindow(_richEditHwnd, 0, 0,
                (int)rcBoundingBox.Width, (int)rcBoundingBox.Height, true);
    }

    protected override IntPtr WndProc(IntPtr hwnd, int msg, IntPtr wParam, IntPtr lParam, ref bool handled)
    {
        if (msg == WM_LBUTTONDOWN && _richEditHwnd != IntPtr.Zero)
            NativeMethods.SetFocus(_richEditHwnd);

        // Same class of bug as RaiseUiaSelectionChanged, at focus time
        // instead of selection-change time: NVDA reported not tracking the
        // caret at all right after ScanMaster starts, only recovering once
        // focus was moved away and back manually. The native child DOES
        // receive real Win32 focus on startup (GotFocus's SetFocus call
        // below fires), but nothing ever told UI Automation clients THIS
        // element became focused -- WM_SETFOCUS on a raw HWND with a custom
        // server-side provider doesn't automatically translate into a UIA
        // focus notification the way it does for standard controls; per
        // Microsoft's documented contract, a custom provider must raise
        // AutomationElementIdentifiers.AutomationFocusChangedEvent itself.
        // Moving focus away and back "fixed" it because THAT focus change
        // (landing on a standard WPF/status-bar element) properly raised a
        // real focus event, resyncing NVDA's tracking as a side effect.
        if (msg == WM_SETFOCUS)
            RaiseUiaFocusChanged();

        if (msg == WM_KILLFOCUS)
            NativeFocusLost?.Invoke();

        if (msg == WM_CONTEXTMENU)
        {
            // A right-click on the native child never reaches WPF's own
            // input/routed-event system at all -- it's real Win32 input
            // delivered straight to the hosted native window, the same
            // fundamental gap that needed the focus/Tab/arrow-key fixes in
            // TranslateAcceleratorCore/TabIntoCore above. A WPF ContextMenu
            // set via the normal ContextMenu property would otherwise never
            // open. RichEdit's own DefWindowProc synthesizes WM_CONTEXTMENU
            // on right-click-up (standard common-control behavior) and again
            // for Shift+F10/the Apps key, so hooking it here covers both
            // mouse and keyboard invocation the same way WPF normally would.
            if (ContextMenu is not null)
            {
                handled = true;
                // lParam == -1 (both halves 0xFFFF) means keyboard-triggered
                // (Shift+F10/Apps key), not a real mouse position -- opening
                // at the actual mouse cursor in that case could land the
                // menu anywhere on screen, nowhere near the caret. Center it
                // on the control instead; MousePoint is correct and exact
                // for the real right-click case.
                bool keyboardTriggered = lParam.ToInt64() == -1;

                // Resolve which character was actually right-clicked (or the
                // caret, for the keyboard case) BEFORE opening the menu, so
                // MainWindow's ContextMenuOpening handler can target the real
                // word under the click rather than always the caret -- same
                // problem the old WPF editor's ContextMenuOpening + args.
                // CursorLeft/Top solved via GetPositionFromPoint.
                if (keyboardTriggered)
                {
                    ContextMenuCharIndex = DebugGetSelection().Start;
                }
                else
                {
                    long raw = lParam.ToInt64();
                    var screenPt = new NativeMethods.POINT { X = (short)(raw & 0xFFFF), Y = (short)((raw >> 16) & 0xFFFF) };
                    var clientPt = screenPt;
                    NativeMethods.ScreenToClient(_richEditHwnd, ref clientPt);
                    ContextMenuCharIndex = (int)NativeMethods.SendMessage(
                        _richEditHwnd, NativeMethods.EM_CHARFROMPOS, IntPtr.Zero, ref clientPt);
                }
                ContextMenuOpening?.Invoke(this, EventArgs.Empty);

                ContextMenu.Placement = keyboardTriggered
                    ? System.Windows.Controls.Primitives.PlacementMode.Center
                    : System.Windows.Controls.Primitives.PlacementMode.MousePoint;
                ContextMenu.PlacementTarget = this;
                ContextMenu.IsOpen = true;
                return IntPtr.Zero;
            }
        }

        if (msg == WM_GETOBJECT && lParam.ToInt64() != OBJID_NATIVEOM)
        {
            // Phase 3: register our own server-side UIA provider instead of
            // falling through to the OS's generic Win32 RichEdit proxy that
            // Phase 0-2 relied on. Confirmed in the Phase 0 spike (Check 5,
            // verified interactively with Accessibility Insights) that
            // AutomationInteropProvider.ReturnRawElementProvider here takes
            // precedence over the generic proxy. This is the actual payoff
            // of the whole native-RichEdit rewrite: a real ITextRangeProvider
            // that can answer UIA_StyleNameAttributeId, which WPF's
            // RichTextBoxAutomationPeer has no extension point for.
            //
            // Real bug found in the Phase 4 NVDA sweep: this used to
            // unconditionally intercept EVERY WM_GETOBJECT, including
            // OBJID_NATIVEOM (Microsoft's own documented mechanism for a
            // control to hand back its "native object model" -- for
            // RichEdit specifically, the real ITextDocument/TOM interface).
            // NVDA's own dedicated RichEdit support module requests exactly
            // that via AccessibleObjectFromWindow(hwnd, OBJID_NATIVEOM, ...)
            // to get list numbering, table structure, and other TOM-only
            // detail that generic UIA text attributes don't cover -- and
            // was getting OUR UIA provider back instead (which doesn't
            // implement ITextDocument), failing with "Unspecified error"
            // (confirmed in the user's own NVDA debug log). Excluding
            // OBJID_NATIVEOM here lets it fall through to base.WndProc,
            // which lets RichEdit's own DefWindowProc answer with the real
            // ITextDocument the way Microsoft's documented technique
            // expects, without touching our own UIA provider registration
            // for every other request (OBJID_CLIENT and friends).
            _uiaProvider ??= new Uia.ScanMasterUiaRootProvider(this, _richEditHwnd);
            handled = true;
            return AutomationInteropProvider.ReturnRawElementProvider(hwnd, wParam, lParam, _uiaProvider);
        }

        return base.WndProc(hwnd, msg, wParam, lParam, ref handled);
    }

    protected override bool TabIntoCore(System.Windows.Input.TraversalRequest request)
    {
        if (_richEditHwnd == IntPtr.Zero) return base.TabIntoCore(request);
        NativeMethods.SetFocus(_richEditHwnd);
        return true;
    }

    protected override bool HasFocusWithinCore()
        => _richEditHwnd != IntPtr.Zero && NativeMethods.GetFocus() == _richEditHwnd;

    /// <summary>Public equivalent of <see cref="HasFocusWithinCore"/> for
    /// callers outside this class (Phase 8 NVDA sweep, Tab-key
    /// investigation) -- checks REAL Win32 focus via GetFocus(), not WPF's
    /// Keyboard.FocusedElement. Confirmed via a real diagnostic log that
    /// Keyboard.FocusedElement is null whenever this control's native child
    /// genuinely has focus (this control's own GotFocus handler sets native
    /// focus directly via SetFocus, bypassing whatever normally keeps WPF's
    /// focus tracking in sync for an HwndHost) -- so any caller checking
    /// "is focus really in the editor" via Keyboard.FocusedElement (e.g.
    /// MainWindow.IsFocusInsideEditor, before this fix) always got a false
    /// negative.</summary>
    public bool HasNativeFocus => HasFocusWithinCore();

    /// <summary>Calls native Win32 SetFocus directly on the RichEdit hwnd,
    /// bypassing WPF's Focus()/GotFocus event chain entirely (Phase 8 NVDA
    /// sweep, focus-bug follow-up). Every other focus path in this control
    /// (GotFocus's own handler, TabIntoCore above) ultimately reaches this
    /// same native call, but only ever as a SIDE EFFECT of a WPF-level
    /// Focus() call succeeding first -- untested until now whether calling
    /// it directly, with no WPF focus-system involvement at all, changes
    /// the startup focus-notification timing bug documented on
    /// RaiseUiaFocusChanged. No-op if the control isn't built yet.</summary>
    public void FocusNative()
    {
        if (_richEditHwnd != IntPtr.Zero) NativeMethods.SetFocus(_richEditHwnd);
    }

    /// <summary>True if the user could Ctrl+Z something right now. Used to
    /// verify LoadPage doesn't leave anything on the undo stack (see
    /// LoadPage's trailing EM_EMPTYUNDOBUFFER call) -- the old WPF
    /// ScanMasterRichTextBox.LoadPage() had a real, unfixed gap here for
    /// single-page mode (continuous-view's own load paths guarded this with
    /// IsUndoEnabled, but LoadPage did not), so a fresh page load could
    /// leave stray undo-stack entries for the load itself.</summary>
    public bool CanUndo =>
        _richEditHwnd != IntPtr.Zero &&
        NativeMethods.SendMessage(_richEditHwnd, NativeMethods.EM_CANUNDO, IntPtr.Zero, IntPtr.Zero) != IntPtr.Zero;

    /// <summary>Word-boundary keys that can trigger autocorrect (see
    /// <see cref="ApplyAutocorrectIfMatch"/>) -- mirrors the old WPF
    /// AutocorrectManager's own trigger set (Space, Return, Tab). Tab is
    /// still omitted here even though it now reaches this control's text
    /// (see TranslateAcceleratorCore's Tab-handling fix) -- adding it as an
    /// autocorrect trigger is a separate, not-yet-requested feature
    /// decision, not a leftover architectural limitation.</summary>
    private const int VK_SPACE  = 0x20;
    private const int VK_RETURN = 0x0D;
    private const int VK_MENU   = 0x12; // Alt

    /// <summary>Set by the host app (mirrors how the old WPF editor was
    /// externally wired to an AutocorrectManager instance) -- this control
    /// deliberately has no dependency on AutocorrectManager/PreferencesDb
    /// itself. Null or empty disables autocorrect entirely.</summary>
    public IReadOnlyDictionary<string, string>? AutocorrectRules { get; set; }

    /// <summary>Raised (best-effort) whenever a keystroke that plausibly
    /// modifies the document reaches the native child. Phase 6: MainWindow's
    /// dirty-tracking (Editor_TextChanged) is wired to the OLD WPF editor's
    /// TextChanged event only -- this control has no equivalent, because
    /// RichEdit's real EN_CHANGE notification is sent via WM_COMMAND to this
    /// control's PARENT hwnd (which WPF/HwndHost owns), not to _richEditHwnd
    /// itself, so this class's own WndProc override can never see it without
    /// additional parent-window subclassing not yet built. This is a
    /// heuristic substitute: it can false-positive (e.g. pressing an
    /// unmodified function key), but the alternative -- never marking the
    /// document dirty for native-editor edits, so "unsaved changes?" never
    /// prompts on close -- is a real data-loss risk, and a false positive is
    /// a far safer failure direction than a false negative here.</summary>
    public event Action? Changed;

    /// <summary>Character index resolved from the most recent WM_CONTEXTMENU
    /// (right-click point for mouse, caret position for Shift+F10/Apps key).
    /// Valid to read only from a <see cref="ContextMenuOpening"/> handler --
    /// see that event's own doc comment.</summary>
    public int ContextMenuCharIndex { get; private set; }

    /// <summary>Raised right before the attached WPF <see cref="ContextMenu"/>
    /// is opened (mouse right-click or Shift+F10/Apps key), after
    /// <see cref="ContextMenuCharIndex"/> has been resolved -- the native-
    /// editor equivalent of the old WPF editor's ContextMenuOpening +
    /// args.CursorLeft/Top pattern, needed because the native child's real
    /// right-click never reaches WPF's own routed-event system (same gap
    /// documented on the WM_CONTEXTMENU handler above).</summary>
    public event EventHandler? ContextMenuOpening;

    private static readonly HashSet<int> NonModifyingVirtualKeys = new()
    {
        0x25, 0x26, 0x27, 0x28,           // Left, Up, Right, Down
        0x24, 0x23, 0x21, 0x22,           // Home, End, Page Up, Page Down
        0x10, 0x11, 0x12, 0x5B, 0x5C,     // Shift, Ctrl, Alt, Win (L/R)
        0x14, 0x90, 0x91,                 // Caps Lock, Num Lock, Scroll Lock
        0x1B, 0x2D,                       // Escape, Insert (toggle only, not itself a modification)
    };

    /// <summary>Arrow/Home/End/PageUp/PageDown -- the same set Editor_
    /// SpeechNavKeyDown (MainWindow.xaml.cs) used to watch for on the old
    /// WPF editor's PreviewKeyDown. A real WPF PreviewKeyDown never fires
    /// for keys the native child's own WndProc already handled (same gap
    /// TranslateAcceleratorCore itself exists to work around), so
    /// MainWindow can't just attach a routed-event handler here the way it
    /// did for the old editor -- this event is the replacement.</summary>
    private static readonly HashSet<int> NavigationVirtualKeys = new()
    {
        0x25, 0x26, 0x27, 0x28, 0x24, 0x23, 0x21, 0x22,
    };

    /// <summary>Fires on every KeyDown for a navigation key (arrows, Home,
    /// End, Page Up/Down) reaching the native child -- lets a caller
    /// interrupt/restart something driven by caret position (e.g. Say-All
    /// speech) when the user navigates during it. See
    /// <see cref="NavigationVirtualKeys"/>'s doc comment for why this exists
    /// instead of a normal routed PreviewKeyDown subscription.</summary>
    public event Action? NavigationKeyPressed;

    protected override bool TranslateAcceleratorCore(ref MSG msg, System.Windows.Input.ModifierKeys modifiers)
    {
        bool isKeyDown = msg.message == WM_KEYDOWN || msg.message == WM_SYSKEYDOWN;
        int vk = (int)msg.wParam;

        // Tab-key insertion (Phase 8 NVDA sweep, Tab-key investigation):
        // this used to return false unconditionally for Tab, ceding it to
        // WPF's own focus-navigation-out. Removing that early return here
        // turned out to be a dead end, confirmed via a real diagnostic log
        // (since removed): this method never actually receives Tab's
        // WM_KEYDOWN at all -- WPF's root HwndSource claims it for its own
        // keyboard-navigation system before the hosted native child's own
        // IKeyboardInputSink.TranslateAccelerator is ever consulted; only
        // the (by-then-irrelevant) WM_KEYUP reaches this override. The real
        // fix lives in MainWindow.MainWindow_PreviewKeyDown, the one place
        // that reliably tunnels Tab's keydown before WPF's navigation
        // claims it -- it explicitly inserts a tab character into this
        // control and marks the event Handled. This method's own Tab
        // handling is now a no-op either way (falls through same as any
        // other key) and is left unguarded rather than restoring the old
        // early-return, since returning false here would have no effect on
        // the keydown that already went elsewhere.

        // Real fix for an NVDA-sweep regression: a bare Alt press/release
        // (VK_MENU, no other key) is how Windows toggles menu-bar focus --
        // that behavior lives in the TOP-LEVEL window's own handling of
        // WM_SYSKEYUP(VK_MENU), not in RichEdit. Forwarding it to the
        // native child via DispatchMessage below (as every other key does)
        // and returning true tells WPF "this accelerator was handled,"
        // which suppresses its own menu-activation entirely -- Alt alone
        // then does nothing, and only Alt+<mnemonic> (which WPF's AccessKey
        // system apparently still catches through a different path) opens a
        // menu, landing focus IN the opened submenu rather than on the menu
        // bar itself (hence needing an extra Escape to reach it normally).
        // Checked for both down and up (msg.message isn't gated on
        // isKeyDown here) since the real trigger is specifically the KEYUP.
        if (vk == VK_MENU) return false;

        // Check-and-replace BEFORE forwarding the boundary keystroke itself,
        // same order as the old WPF AutocorrectManager.CheckAndApply (called
        // on KeyDown, before the RichTextBox processes the key) -- the
        // trigger word is already in the document at this point, and the
        // boundary character (space/newline) is still let through afterward.
        if (isKeyDown && (vk == VK_SPACE || vk == VK_RETURN) && AutocorrectRules is { Count: > 0 })
            ApplyAutocorrectIfMatch(AutocorrectRules);

        if (isKeyDown && NavigationVirtualKeys.Contains(vk))
            NavigationKeyPressed?.Invoke();

        bool isFunctionKey = vk is >= 0x70 and <= 0x87; // F1-F24
        if (isKeyDown && !isFunctionKey && !NonModifyingVirtualKeys.Contains(vk))
            Changed?.Invoke();

        NativeMethods.TranslateMessage(ref msg);
        NativeMethods.DispatchMessage(ref msg);
        return true;
    }

    /// <summary>Native-RichEdit port of the old WPF AutocorrectManager's
    /// CheckAndApply: looks at the word immediately before the caret (up to
    /// 50 chars back, same lookback window), and if it exactly matches an
    /// autocorrect trigger, replaces it in place. Uses TOM's Selection object
    /// (collapsed Start==End) as the caret position -- RichEdit has no
    /// separate "caret position" API distinct from the (possibly zero-length)
    /// current selection. Returns false (no-op) if there's a real selection,
    /// no rules are configured, or the preceding word doesn't match a rule.</summary>
    /// <summary>Test/diagnostic only -- exposes GetHeadingLevelForUia's
    /// mixed-range detection directly (a null return means "mixed", per its
    /// own doc comment) so a spike check can verify the core TomUndefined
    /// assumption this whole Phase 8 heading/style fix rests on, without
    /// needing InternalsVisibleTo or fighting the managed
    /// AutomationTextAttribute.LookupById limitation confirmed elsewhere
    /// this session.</summary>
    public int? DebugGetHeadingLevelForRange(int start, int end) => GetHeadingLevelForUia(start, end);

    /// <summary>Test/diagnostic only -- see DebugGetHeadingLevelForRange.</summary>
    public string? DebugGetStyleNameForRange(int start, int end) => GetStyleNameForUiaRange(start, end);

    /// <summary>Test/diagnostic only -- exposes the real document Selection
    /// (caret position, or selection extent) for tests that need to verify
    /// it directly rather than through an observable side effect.</summary>
    public (int Start, int End) DebugGetSelection()
    {
        // Same "tolerate being called before the native child exists" reason
        // as GetDocumentLengthForUia -- this is now called from MainWindow-
        // level status-bar/UI-sync code that can run during initial tab
        // construction, not just tests.
        if (_richEditHwnd == IntPtr.Zero) return (0, 0);
        dynamic textDoc = GetTextDocument();
        dynamic selection = textDoc.Selection;
        return ((int)selection.Start, (int)selection.End);
    }

    /// <summary>Exploratory diagnostic only -- NOT production code. Builds
    /// <paramref name="blockCount"/> plain-text paragraphs entirely in C#
    /// (string concatenation, no COM calls) and inserts the WHOLE thing via
    /// a single Range(0,0).Text=... assignment -- one TOM call total, not
    /// one per block. Used to distinguish Phase 5's two live hypotheses for
    /// why LoadPages is slow at huge-doc scale despite the diff-based
    /// skip-unchanged-formatting optimization not helping: (1) per-block
    /// `dynamic`/IDispatch Range() creation overhead -- if true, THIS bulk
    /// insert should be dramatically faster than the same block count via
    /// LoadPages, since Range()-creation count drops from O(blocks) to O(1);
    /// or (2) msftedit.dll's own internal paragraph/piece-table structures
    /// not scaling to huge block counts regardless of call pattern -- if
    /// true, this bulk insert would be slow too, since it still asks
    /// RichEdit to hold the same huge number of paragraphs. Returns
    /// elapsed milliseconds for the insert only (not the C# string building).</summary>
    public long DebugBulkInsertBenchmark(int blockCount)
    {
        var sb = new System.Text.StringBuilder();
        for (int i = 0; i < blockCount; i++)
        {
            if (i > 0) sb.Append('\r');
            sb.Append($"entry-{i}: a short dictionary-style definition text for this synthetic block.");
        }
        string allText = sb.ToString();

        dynamic textDoc = GetTextDocument();
        dynamic clearRange = textDoc.Range(0, int.MaxValue);
        clearRange.Text = "";

        var sw = System.Diagnostics.Stopwatch.StartNew();
        dynamic insertRange = textDoc.Range(0, 0);
        insertRange.Text = allText;
        sw.Stop();

        return sw.ElapsedMilliseconds;
    }

    /// <summary>Exploratory probe only -- NOT production code. Inserts a
    /// 2x2 table via ITextRange2::InsertTable and reports back what
    /// happens: whether it throws, where the range lands afterward, what
    /// the raw text looks like (table cell/row marks are non-printing
    /// control characters, shown here as their hex code points so they're
    /// visible in a log), and how far Move(tomCell, 1) advances. Used to
    /// empirically determine real TOM table navigation behavior before
    /// committing to a production LoadPage/ExtractPage table implementation
    /// -- Microsoft's own "RichEdit 8.0 TOM Table Interfaces" blog post
    /// documents real edge-case bugs even in basic table operations, and
    /// AutoFit's numeric constant values aren't published anywhere findable
    /// this session, so this needs to be verified empirically, not assumed.</summary>
    public string DebugProbeTableInsertion()
    {
        var sb = new System.Text.StringBuilder();
        dynamic textDoc = GetTextDocument();
        dynamic clearRange = textDoc.Range(0, int.MaxValue);
        clearRange.Text = "";

        dynamic insertPoint = textDoc.Range(0, 0);
        try
        {
            insertPoint.InsertTable(2, 2, 0);
            sb.AppendLine("InsertTable(2, 2, 0) succeeded.");
        }
        catch (Exception ex)
        {
            sb.AppendLine($"InsertTable(2, 2, 0) THREW: {ex}");
            return sb.ToString();
        }

        dynamic full = textDoc.Range(0, int.MaxValue);
        string fullText = full.Text ?? "";
        sb.AppendLine($"Full text length after insert: {fullText.Length}");
        sb.Append("Full text code points: ");
        foreach (char c in fullText) sb.Append($"U+{(int)c:X4} ");
        sb.AppendLine();

        dynamic probe = textDoc.Range(0, 0);
        sb.AppendLine($"Range(0,0) right after insert: Start={(int)probe.Start} End={(int)probe.End}");

        try
        {
            dynamic cellProbe = textDoc.Range(0, 0);
            int moved = cellProbe.Move(12 /* tomCell */, 1); // tomCell verified =12 against Wine's tom.idl
            sb.AppendLine($"Move(tomCell, 1) from position 0: moved={moved}, new Start={(int)cellProbe.Start}");
            int moved2 = cellProbe.Move(12, 1);
            sb.AppendLine($"Move(tomCell, 1) again: moved={moved2}, new Start={(int)cellProbe.Start}");
            int moved3 = cellProbe.Move(12, 1);
            sb.AppendLine($"Move(tomCell, 1) again: moved={moved3}, new Start={(int)cellProbe.Start}");
            int moved4 = cellProbe.Move(12, 1);
            sb.AppendLine($"Move(tomCell, 1) again: moved={moved4}, new Start={(int)cellProbe.Start}");
        }
        catch (Exception ex)
        {
            sb.AppendLine($"Move(tomCell, 1) THREW: {ex}");
        }

        try
        {
            dynamic rowProbe = textDoc.Range(0, 0);
            int movedRow = rowProbe.Move(10 /* tomRow */, 1); // tomRow verified =10 against Wine's tom.idl
            sb.AppendLine($"Move(tomRow, 1) from position 0: moved={movedRow}, new Start={(int)rowProbe.Start}");
        }
        catch (Exception ex)
        {
            sb.AppendLine($"Move(tomRow, 1) THREW: {ex}");
        }

        return sb.ToString();
    }

    public bool ApplyAutocorrectIfMatch(IReadOnlyDictionary<string, string> rules)
    {
        if (rules.Count == 0 || _richEditHwnd == IntPtr.Zero) return false;

        dynamic textDoc = GetTextDocument();
        dynamic selection = textDoc.Selection;
        int selStart = (int)selection.Start;
        int selEnd   = (int)selection.End;
        if (selStart != selEnd) return false; // don't autocorrect over a real (non-collapsed) selection
        int caretPos = selEnd;

        int lookBackStart = Math.Max(0, caretPos - 50);
        dynamic lookRange = textDoc.Range(lookBackStart, caretPos);
        string preceding = lookRange.Text ?? "";

        var parts = preceding.TrimEnd().Split(new[] { ' ', '\t', '\n', '\r' }, StringSplitOptions.RemoveEmptyEntries);
        if (parts.Length == 0) return false;

        string lastWord = parts[^1];
        if (!rules.TryGetValue(lastWord, out var replacement)) return false;

        int wordEnd = caretPos;
        int wordStart = wordEnd - lastWord.Length;
        if (wordStart < 0) return false;

        dynamic wordRange = textDoc.Range(wordStart, wordEnd);
        if (wordRange.Text != lastWord) return false; // safety check, mirrors the old code's own guard

        wordRange.Text = replacement;

        int newCaret = wordStart + replacement.Length;
        SelectAndScrollTo(newCaret, newCaret);

        return true;
    }

    // -----------------------------------------------------------------
    // Formatting-toolbar sync (Phase 2). A toolbar toggle button (Bold,
    // Italic, ...) needs two things from the editor: what to show as
    // pressed/unpressed/mixed for the CURRENT selection, and a way to apply
    // a new value TO that selection. Both operate on the live TOM Selection,
    // not an explicit range, matching how a real toolbar always acts on
    // "whatever the user has selected right now." The actual toolbar
    // button-click wiring and pressed-state visuals are MainWindow-level UI
    // work, not attempted here (this control isn't wired into MainWindow's
    // toolbar at all yet, same as everything else flagged as such this
    // session) -- these are the editor-side primitives that wiring would
    // call.
    // -----------------------------------------------------------------

    /// <summary>Tri-state formatting snapshot of the current selection.
    /// A null bool means "mixed" (the selection spans both on and off) --
    /// TOM reports this natively via <see cref="TomUndefined"/> rather than
    /// requiring the caller to walk the selection itself. Alignment is null
    /// under the same mixed condition. A collapsed selection (just a caret,
    /// no highlighted text) still returns a real snapshot -- TOM reports the
    /// formatting that would apply to text typed at that position, exactly
    /// like Word's toolbar reflects the caret's "typing formatting" with
    /// nothing selected.</summary>
    public SelectionFormatting GetSelectionFormatting()
    {
        dynamic textDoc = GetTextDocument();
        dynamic selection = textDoc.Selection;
        dynamic font = selection.Font;
        dynamic para = selection.Para;

        return new SelectionFormatting(
            Bold:        TriState(font.Bold),
            Italic:      TriState(font.Italic),
            Underline:   TriState(font.Underline),
            Superscript: TriState(font.Superscript),
            Subscript:   TriState(font.Subscript),
            Alignment:   (int)para.Alignment switch
            {
                TomUndefined    => null,
                TomAlignRight   => "right",
                TomAlignCenter  => "center",
                TomAlignJustify => "justify",
                _               => "left",
            });
    }

    private static bool? TriState(int tomBoolValue) => tomBoolValue switch
    {
        TomUndefined => null,
        TomTrue      => true,
        _            => false,
    };

    public void SetSelectionBold(bool value)        { dynamic sel = GetTextDocument().Selection; sel.Font.Bold      = value ? TomTrue : TomFalse; }
    public void SetSelectionItalic(bool value)       { dynamic sel = GetTextDocument().Selection; sel.Font.Italic    = value ? TomTrue : TomFalse; }
    public void SetSelectionUnderline(bool value)    { dynamic sel = GetTextDocument().Selection; sel.Font.Underline = value ? TomTrue : TomFalse; }

    /// <summary>Superscript/Subscript are mutually exclusive in RichEdit
    /// (see LoadPage's EmitBlock for the same note) -- setting one true
    /// clears the other automatically, so this doesn't need to touch both.</summary>
    public void SetSelectionSuperscript(bool value)  { dynamic sel = GetTextDocument().Selection; sel.Font.Superscript = value ? TomTrue : TomFalse; }
    public void SetSelectionSubscript(bool value)    { dynamic sel = GetTextDocument().Selection; sel.Font.Subscript   = value ? TomTrue : TomFalse; }

    public void SetSelectionAlignment(string alignment)
    {
        dynamic sel = GetTextDocument().Selection;
        sel.Para.Alignment = alignment switch
        {
            "right"   => TomAlignRight,
            "center"  => TomAlignCenter,
            "justify" => TomAlignJustify,
            _         => TomAlignLeft,
        };
    }

    // -----------------------------------------------------------------
    // Phase 6 (MainWindow feature-parity pass): additional selection
    // formatting -- strikethrough, colors, font name/size -- needed to port
    // MainWindow's Format menu (ShowFontDialog, ApplyColorFromHex,
    // ToggleStrikethrough) off the old WPF editor's TextSelection.
    // ApplyPropertyValue. Same tomTrue/tomFalse pattern as Bold/Italic/etc.
    // -----------------------------------------------------------------

    public bool? GetSelectionStrikethrough()
    {
        dynamic sel = GetTextDocument().Selection;
        return TriState(sel.Font.StrikeThrough);
    }

    public void SetSelectionStrikethrough(bool value)
    { dynamic sel = GetTextDocument().Selection; sel.Font.StrikeThrough = value ? TomTrue : TomFalse; }

    /// <summary>Sets the selection's text color. <paramref name="rgb"/> is a
    /// standard 0xRRGGBB value (as produced by .NET's Color.R/G/B) -- TOM's
    /// ForeColor takes a Win32 COLORREF, which is BGR-ordered, so this
    /// swaps the byte order internally rather than making every caller do
    /// it themselves.</summary>
    public void SetSelectionForegroundColor(int rgb)
    {
        dynamic sel = GetTextDocument().Selection;
        sel.Font.ForeColor = RgbToColorRef(rgb);
    }

    /// <summary>Sets the selection's highlight/background color, or clears
    /// it back to "no highlight" when <paramref name="rgb"/> is null.
    /// tomAutoColor (-9999998) is TOM's documented "use the default"
    /// sentinel for BackColor, verified against Microsoft's tomConstants
    /// this session -- distinct from tomUndefined (-9999999), which means
    /// "mixed" on read, not "none" on write.</summary>
    public void SetSelectionHighlightColor(int? rgb)
    {
        dynamic sel = GetTextDocument().Selection;
        sel.Font.BackColor = rgb.HasValue ? RgbToColorRef(rgb.Value) : TomAutoColor;
    }

    private const int TomAutoColor = -9999998;

    private static int RgbToColorRef(int rgb)
        => ((rgb & 0xFF) << 16) | (rgb & 0x00FF00) | ((rgb >> 16) & 0xFF);

    /// <summary>Inverse of <see cref="RgbToColorRef"/> -- converts a Win32
    /// COLORREF (BGR-ordered, as read back off Font.ForeColor/BackColor)
    /// to a standard 0xRRGGBB value. Returns null for tomAutoColor (no
    /// explicit color set) so callers can round-trip that back to a null
    /// Dom.Run.Colour/Highlight rather than a real color value.</summary>
    private static int? ColorRefToRgb(int colorRef)
        => colorRef == TomAutoColor ? null : ((colorRef & 0xFF) << 16) | (colorRef & 0x00FF00) | ((colorRef >> 16) & 0xFF);

    /// <summary>Parses a Dom.Run/StyleDefinition "#RRGGBB" color string (the
    /// convention used throughout ScanMaster.Core.Dom) into a 0xRRGGBB int.
    /// Returns null on anything that doesn't parse, rather than throwing --
    /// a malformed color string shouldn't fail the whole load.</summary>
    private static int? ParseHexRgb(string? hex)
    {
        if (string.IsNullOrEmpty(hex)) return null;
        var s = hex.TrimStart('#');
        return int.TryParse(s, System.Globalization.NumberStyles.HexNumber,
            System.Globalization.CultureInfo.InvariantCulture, out var v) ? v : null;
    }

    private static string RgbToHex(int rgb) => "#" + rgb.ToString("X6");

    public void SetSelectionFontFamily(string fontName)
    { dynamic sel = GetTextDocument().Selection; sel.Font.Name = fontName; }

    public void SetSelectionFontSize(float points)
    { dynamic sel = GetTextDocument().Selection; sel.Font.Size = points; }

    /// <summary>Sets the selection's paragraph left indent, in twips (1/20
    /// pt -- the same unit already used for SpaceBefore's page-boundary
    /// marker). ITextPara.LeftIndent verified against the same tomConstants
    /// family as SpaceBefore, which this control already writes internally
    /// for page boundaries.</summary>
    public void SetSelectionLeftIndent(int twips)
    { dynamic sel = GetTextDocument().Selection; sel.Para.LeftIndent = twips; }

    public void SetSelectionSpaceBefore(int twips)
    { dynamic sel = GetTextDocument().Selection; sel.Para.SpaceBefore = twips; }

    public void SetSelectionSpaceAfter(int twips)
    { dynamic sel = GetTextDocument().Selection; sel.Para.SpaceAfter = twips; }

    /// <summary>Sets the selection's proofing language via TOM's
    /// ITextFont.LanguageID -- a Win32 LCID (locale ID), NOT an IETF tag
    /// like WPF's Run.LanguageProperty used. .NET's CultureInfo.LCID gives
    /// the conversion for a real language; Word's own documented "do not
    /// check spelling or grammar" convention is LCID 0x0400 (LANG_NONE /
    /// no-proofing), used here for the SkipProofing case -- this specific
    /// LCID's real-world effect (does RichEdit's own spell-check actually
    /// honor it the way Word's does) hasn't been confirmed against a live
    /// NVDA/spell-check session, same "flag genuinely uncertain bits"
    /// discipline as everywhere else this session.</summary>
    public void SetSelectionLanguage(int lcid)
    { dynamic sel = GetTextDocument().Selection; sel.Font.LanguageID = lcid; }

    /// <summary>Reads the selection's LCID back (inverse of
    /// <see cref="SetSelectionLanguage"/>) -- previously missing entirely
    /// (Phase 7 item 6), so ShowLanguageDialog always defaulted rather than
    /// showing the caret's actual current language.</summary>
    public int GetSelectionLanguage()
    { dynamic sel = GetTextDocument().Selection; return (int)sel.Font.LanguageID; }

    public const int NoProofingLcid = 0x0400;

    /// <summary>Converts a Dom.Run.Lang BCP-47 tag to a Win32 LCID for TOM's
    /// Font.LanguageID, falling back to <paramref name="fallback"/> (this
    /// control's own captured default, same pattern as FontFace/FontSize)
    /// for a null/empty tag or one .NET's CultureInfo can't resolve --
    /// a malformed language tag shouldn't fail the whole load, same
    /// discipline as ParseHexRgb.</summary>
    private static int LangToLcid(string? bcp47, int fallback)
    {
        if (string.IsNullOrEmpty(bcp47)) return fallback;
        try { return System.Globalization.CultureInfo.GetCultureInfo(bcp47).LCID; }
        catch (System.Globalization.CultureNotFoundException) { return fallback; }
    }

    /// <summary>Inverse of <see cref="LangToLcid"/> -- converts an LCID read
    /// back off Font.LanguageID to a BCP-47 tag, returning null when it
    /// equals this control's own captured default (no explicit language set)
    /// so callers round-trip that back to a null Dom.Run.Lang rather than
    /// stamping every plain run with an explicit tag that was never really
    /// set by the user, same convention as ColorRefToRgb/fontFace/fontSize.</summary>
    private static string? LcidToLang(int lcid, int defaultLcid)
    {
        if (lcid == defaultLcid || lcid <= 0) return null;
        try { return new System.Globalization.CultureInfo(lcid).Name; }
        catch (System.Globalization.CultureNotFoundException) { return null; }
    }

    /// <summary>Native zoom via EM_SETZOOM (RichEdit 3.0+) -- a real
    /// documented Win32 message (WordPad's own zoom feature uses it), and a
    /// better fit than WPF's LayoutTransform, which is a known-unreliable
    /// way to scale a hosted native HwndHost child's actual rendered
    /// content. wParam/lParam are numerator/denominator (e.g. 200/100 for
    /// 200%); RichEdit's valid range is 1/64 to 64/1. Passing 0/0 resets to
    /// 100% (unzoomed) -- RichEdit's own documented convention, not a
    /// special-cased no-op here.</summary>
    public void SetZoom(int numerator, int denominator)
    {
        if (_richEditHwnd == IntPtr.Zero) return;
        NativeMethods.SendMessage(_richEditHwnd, NativeMethods.EM_SETZOOM, (IntPtr)numerator, (IntPtr)denominator);
    }

    /// <summary>Sets the control's background color via EM_SETBKGNDCOLOR, or
    /// restores the system default when <paramref name="rgb"/> is null. This
    /// is a genuinely non-destructive, control-level property (unlike
    /// <see cref="SetWholeDocumentFontAndColor"/>) -- it doesn't touch the
    /// document's own content/formatting at all, the real RichEdit
    /// equivalent of the old WPF editor's Background property (Phase 7
    /// audit fix, Accessibility Templates).</summary>
    public void SetBackgroundColor(int? rgb)
    {
        if (_richEditHwnd == IntPtr.Zero) return;
        if (rgb.HasValue)
            NativeMethods.SendMessage(_richEditHwnd, NativeMethods.EM_SETBKGNDCOLOR, IntPtr.Zero, (IntPtr)RgbToColorRef(rgb.Value));
        else
            NativeMethods.SendMessage(_richEditHwnd, NativeMethods.EM_SETBKGNDCOLOR, (IntPtr)1, IntPtr.Zero);
    }

    /// <summary>Accessibility Templates (Phase 7 audit fix): unlike WPF's
    /// RichTextBox, RichEdit has no "default/inherited-unless-overridden"
    /// font or foreground color the way FlowDocument did -- every character
    /// always carries an explicit font/color. There is therefore no way to
    /// apply a purely cosmetic "make everything look like this" preset
    /// without it being a real edit. This sweeps Font.Name/Size/ForeColor
    /// across the WHOLE document (Range(0, length), matching the same
    /// "select all, apply formatting" pattern other whole-selection
    /// operations already use) -- a real, undoable (Ctrl+Z), persisted
    /// change, not a view-only setting. Null parameters leave that
    /// attribute untouched.</summary>
    public void SetWholeDocumentFontAndColor(string? fontFace, float? points, int? foreRgb)
    {
        int length = GetDocumentLength();
        if (length == 0) return;
        dynamic range = GetTextDocument().Range(0, length);
        if (fontFace is not null) range.Font.Name = fontFace;
        if (points.HasValue) range.Font.Size = points.Value;
        if (foreRgb.HasValue) range.Font.ForeColor = RgbToColorRef(foreRgb.Value);
    }

    /// <summary>Toggles the native RichEdit control between editable and
    /// read-only via EM_SETREADONLY -- a classic fixed-value Edit-control
    /// message (same family as EM_UNDO/EM_CANUNDO), used by Browse Mode.</summary>
    public bool IsReadOnly
    {
        get => _isReadOnly;
        set
        {
            if (_richEditHwnd == IntPtr.Zero) { _isReadOnly = value; return; }
            NativeMethods.SendMessage(_richEditHwnd, NativeMethods.EM_SETREADONLY, value ? (IntPtr)1 : IntPtr.Zero, IntPtr.Zero);
            _isReadOnly = value;
        }
    }
    private bool _isReadOnly;

    /// <summary>Reads plain text from an arbitrary character range without
    /// touching the real selection -- unlike GetSelectedText, which reads
    /// whatever's currently selected. Used by callers (Say-All, word count,
    /// line/column status) that need to read text without disturbing the
    /// user's actual caret/selection position. <paramref name="end"/> of -1
    /// means "to the end of the document" (mirrors TOM's own int.MaxValue-
    /// clamps-to-end convention already used internally).</summary>
    public string GetTextRange(int start, int end)
    {
        // Same "tolerate not-yet-built" contract as GetDocumentLengthForUia/
        // DebugGetSelection -- read-only status queries used from
        // MainWindow's word-count/Say-All code, which can legitimately run
        // before the native child exists.
        if (_richEditHwnd == IntPtr.Zero) return "";
        dynamic textDoc = GetTextDocument();
        dynamic range = textDoc.Range(start, end < 0 ? int.MaxValue : end);
        return range.Text ?? "";
    }

    /// <summary>Total character count in the buffer -- public wrapper
    /// around the same length RichEdit itself reports, for callers outside
    /// the Uia namespace (word count, Say-All, the continuous-view
    /// position slider) that need it but shouldn't reach for the `internal`
    /// GetDocumentLengthForUia seam meant for the UIA provider classes.</summary>
    public int GetDocumentLength() => GetDocumentLengthForUia();

    /// <summary>Client-area Y coordinate of the character at
    /// <paramref name="position"/>, as actually laid out by RichEdit.
    /// Diagnostic/regression seam, not used by the app itself: the
    /// oversized-image caret-navigation bug (see PasteImageAtCaret's own
    /// comment) passed every DOM round-trip and UIA check that existed at
    /// the time, because nothing measured real RENDERED layout -- the whole
    /// failure was that one line's height dwarfed the viewport. Comparing
    /// this value either side of an embedded image is what lets a headless
    /// test assert an image can't occupy an absurd amount of vertical space
    /// again.</summary>
    public int GetCharYPosition(int position)
    {
        if (_richEditHwnd == IntPtr.Zero) return 0;
        var pt = new NativeMethods.POINT();
        NativeMethods.SendMessage(_richEditHwnd, NativeMethods.EM_POSFROMCHAR, ref pt, (IntPtr)position);
        return pt.Y;
    }

    /// <summary>Height in pixels of the control's visible client area --
    /// the yardstick the image-size regression guard measures against
    /// (an image taller than the viewport is what broke arrow-key
    /// navigation).</summary>
    public int GetClientHeight()
    {
        if (_richEditHwnd == IntPtr.Zero) return 0;
        return NativeMethods.GetClientRect(_richEditHwnd, out var rect) ? rect.Bottom - rect.Top : 0;
    }

    /// <summary>Width in pixels of the control's visible client area --
    /// the same yardstick <see cref="ScaleBitmapToFit"/> scales against.</summary>
    public int GetClientWidth()
    {
        if (_richEditHwnd == IntPtr.Zero) return 0;
        return NativeMethods.GetClientRect(_richEditHwnd, out var rect) ? rect.Right - rect.Left : 0;
    }

    /// <summary>Replaces the current selection with <paramref name="text"/>,
    /// or inserts it at the collapsed caret if there's no selection --
    /// the single primitive behind MainWindow's repeated "replace selection
    /// or insert at caret" idiom (SAPI tags, AI Assistant, dictionary word
    /// insert, clips, date/time, symbols). Leaves the caret collapsed
    /// immediately after the inserted text, matching how a real text
    /// editor's insert/paste always behaves.</summary>
    public void InsertTextAtCaret(string text)
    {
        dynamic textDoc = GetTextDocument();
        dynamic sel = textDoc.Selection;
        sel.Text = text;
        // Selection.Text = ... expands the selection to span the inserted
        // text (see ApplyAutocorrectIfMatch's own doc comment on this same
        // TOM behavior) -- collapse to the end so the caret lands after the
        // insert, matching real typing/paste.
        sel.Collapse(TomFalse); // tomEnd/tomFalse = 0 -> collapse to end, same as ForceSpellRecheck's usage
    }

    // -----------------------------------------------------------------
    // TOM access
    // -----------------------------------------------------------------

    /// <summary>Reaches the RichEdit instance's ITextDocument via
    /// EM_GETOLEINTERFACE + QueryInterface, wrapped as `dynamic` for
    /// IDispatch late-binding (see the class header comment for why).
    /// Throws if the control isn't built yet or TOM isn't reachable.</summary>
    private dynamic GetTextDocument()
    {
        if (_richEditHwnd == IntPtr.Zero)
            throw new InvalidOperationException("RichEdit control is not built yet.");

        IntPtr lparam = IntPtr.Zero;
        NativeMethods.SendMessage(_richEditHwnd, NativeMethods.EM_GETOLEINTERFACE, IntPtr.Zero, ref lparam);
        if (lparam == IntPtr.Zero)
            throw new InvalidOperationException("EM_GETOLEINTERFACE returned no IRichEditOle*.");

        try
        {
            var iidTextDocument = NativeMethods.IID_ITextDocument;
            int hr = Marshal.QueryInterface(lparam, ref iidTextDocument, out IntPtr pTextDoc);
            if (hr != 0 || pTextDoc == IntPtr.Zero)
                throw new InvalidOperationException($"QueryInterface(IID_ITextDocument) failed, hr=0x{hr:X8}.");
            try
            {
                return Marshal.GetObjectForIUnknown(pTextDoc);
            }
            finally
            {
                Marshal.Release(pTextDoc);
            }
        }
        finally
        {
            Marshal.Release(lparam);
        }
    }

    // -----------------------------------------------------------------
    // Internal seams for the Phase 3 UIA provider (ScanMaster.App.Editor.
    // RichEdit.Uia). Kept internal rather than public -- these expose raw
    // TOM access that only the provider classes (same assembly) need;
    // nothing outside this control should be reaching into TOM directly.
    // -----------------------------------------------------------------

    internal IntPtr RichEditHwnd => _richEditHwnd;

    internal dynamic GetTextDocumentForUia() => GetTextDocument();

    /// <summary>Document length in characters, excluding RichEdit's
    /// implicit trailing paragraph mark (consistent with how ExtractBlocks
    /// trims it) -- the natural "end of document" position for UIA
    /// purposes.</summary>
    internal int GetDocumentLengthForUia()
    {
        // Read-only status query -- tolerate being called before the native
        // child exists (e.g. UpdateSlider/RefreshPageSidebar can run
        // synchronously during initial tab construction, before WPF has
        // laid out the HwndHost and BuildWindowCore has run) rather than
        // throwing. Caught via this session's own startup smoke test: a
        // fresh document's very first AddTab call hit exactly this path.
        if (_richEditHwnd == IntPtr.Zero) return 0;
        dynamic textDoc = GetTextDocument();
        dynamic full = textDoc.Range(0, int.MaxValue);
        string text = full.Text ?? "";
        return text.Length > 0 && text[^1] == '\r' ? text.Length - 1 : text.Length;
    }

    /// <summary>Resolves the DOM style name (e.g. "Normal", "Heading 2",
    /// "Quote") of the paragraph containing <paramref name="position"/> --
    /// the actual payoff this whole rewrite exists for: UIA_StyleNameAttributeId
    /// exposure via a real server-side provider, which WPF's RichTextBoxAutomationPeer
    /// cannot do (see the plan's Context section). Single-position caret
    /// lookup only -- see GetStyleNameForUiaRange for the range-aware,
    /// mixed-detecting variant GetAttributeValue actually needs.</summary>
    internal string GetStyleNameForUia(int position)
    {
        dynamic textDoc = GetTextDocument();
        dynamic range = textDoc.Range(position, position);
        int style = range.Para.Style;
        var (isHeading, headingLevel, domStyle, _) = ResolveStyle(style);
        return isHeading ? $"Heading {headingLevel}" : domStyle;
    }

    /// <summary>Real root-cause fix for BOTH StyleName and heading-level
    /// never actually being announced by NVDA (confirmed broken by real
    /// testing, for StyleName since before this session and for
    /// UIA_StyleIdAttributeId's first implementation attempt). Root-caused
    /// by reading NVDA's own source this session
    /// (NVDAObjects/UIA/__init__.py's _getTextWithFields_text): NVDA's very
    /// FIRST call for a Say-All/formatted read is GetAttributeValue over the
    /// ENTIRE document range in one go; only if that call reports the
    /// attribute as MIXED does NVDA split into smaller units (paragraph,
    /// then finer) and retry. The earlier implementations of this method
    /// (and GetStyleNameForUia, when called from GetAttributeValue) always
    /// opened a DEGENERATE range at just <c>start</c>, so they NEVER
    /// reported "mixed" -- NVDA asked about the whole document, silently
    /// got back whatever paragraph 0 happened to be, and never split
    /// further to discover the real per-paragraph boundaries. Real fix:
    /// read Para.Style off the actual [start,end) range. TOM itself already
    /// knows how to report "this property varies across the range" -- it
    /// returns TomUndefined (-9999999), the exact same sentinel
    /// GetSelectionFormatting()/TriState() already rely on for toolbar
    /// mixed-state detection -- so no manual per-paragraph walk is needed
    /// here either. A null return here means "mixed"; the caller
    /// (ScanMasterTextRangeProvider.GetAttributeValue) converts that to
    /// TextPatternIdentifiers.MixedAttributeValue, the real UIA sentinel
    /// (verified against dotnet/wpf's own TextPatternIdentifiers.cs this
    /// session) that tells NVDA to subdivide and ask again.</summary>
    internal int? GetHeadingLevelForUia(int start, int end)
    {
        dynamic textDoc = GetTextDocument();
        dynamic range = textDoc.Range(start, end);
        int style = range.Para.Style;
        if (style == TomUndefined) return null; // mixed across the range -- let NVDA subdivide
        var (isHeading, headingLevel, _, _) = ResolveStyle(style);
        return isHeading ? headingLevel : 0;
    }

    /// <summary>The StyleName equivalent of <see cref="GetHeadingLevelForUia"/>
    /// -- same real root-cause fix (mixed-range detection via TomUndefined),
    /// same reason: GetStyleNameForUia's degenerate-range single-position
    /// read never reported "mixed" either, which is very likely why
    /// StyleName announcement was already confirmed broken before this
    /// session started. Used only by ScanMasterTextRangeProvider.
    /// GetAttributeValue; GetStyleNameForUia itself stays as the
    /// single-position caret lookup for its other callers (GetStyleNameAtCaret,
    /// GetEnclosingParagraphInfoForUia), which don't need mixed-detection.</summary>
    internal string? GetStyleNameForUiaRange(int start, int end)
    {
        dynamic textDoc = GetTextDocument();
        dynamic range = textDoc.Range(start, end);
        int style = range.Para.Style;
        if (style == TomUndefined) return null;
        var (isHeading, headingLevel, domStyle, _) = ResolveStyle(style);
        return isHeading ? $"Heading {headingLevel}" : domStyle;
    }

    /// <summary>Phase 8a: resolves the real per-paragraph info a UIA
    /// fragment element needs for the paragraph enclosing
    /// <paramref name="position"/> -- the on-demand replacement for
    /// ScanMasterTextRangeProvider.GetEnclosingElement() unconditionally
    /// returning the flat document root. Confirmed via real NVDA-source
    /// research this session (nvda/source/NVDAObjects/UIA/__init__.py's
    /// UIATextInfo.getTextWithFields) that NVDA's browse-mode/Say-All text
    /// walker reads HeadingLevel/ControlType off exactly this element, not
    /// off the document root -- this is the single highest-leverage fix in
    /// the whole Phase 8 sweep. Deliberately resolved fresh per query
    /// (Expand to the tomParagraph unit, same TomParagraph=4 constant
    /// ScanMasterTextRangeProvider.MapUnit already uses) rather than a
    /// persistent cached index, so there's no staleness to manage after an
    /// edit -- Phase 8c/8d's list/table work may still add a real index for
    /// sibling/child enumeration, but heading-level resolution alone
    /// doesn't need one.</summary>
    internal (int ParaStart, int ParaEnd, int HeadingLevel, string StyleName) GetEnclosingParagraphInfoForUia(int position)
    {
        const int TomParagraphUnit = 4; // verified against Wine's tom.idl, see ScanMasterTextRangeProvider.TomParagraph
        dynamic textDoc = GetTextDocument();
        dynamic range = textDoc.Range(position, position);
        range.Expand(TomParagraphUnit);
        int paraStart = (int)range.Start;
        int paraEnd = (int)range.End;
        int style = range.Para.Style;
        var (isHeading, headingLevel, domStyle, _) = ResolveStyle(style);
        return (paraStart, paraEnd, isHeading ? headingLevel : 0, isHeading ? $"Heading {headingLevel}" : domStyle);
    }

    /// <summary>Phase 4 NVDA sweep: backs UIA_AnnotationTypesAttributeId
    /// (AnnotationType_Footnote) for ScanMasterTextRangeProvider.
    /// GetAttributeValue -- NVDA was announcing a footnote marker as just
    /// "superscript 1" instead of "footnote 1". Uses the same superscript
    /// check as everywhere else in this control that identifies footnote
    /// markers (Dom.Run.NoteRef's own documented convention: a footnote
    /// marker run IS the superscripted in-text reference by definition,
    /// already relied on by ExtractRuns/InsertNoteRefAtCaret) -- a real,
    /// already-accepted approximation in this codebase, not a new one:
    /// genuine non-footnote superscript text (e.g. a formula's "x squared")
    /// would also report as a footnote here, same narrow, documented
    /// limitation as the DOM round-trip's own NoteRef-matching queue.</summary>
    internal bool IsRangeSuperscriptForUia(int start, int end)
    {
        if (start == end) return false;
        dynamic textDoc = GetTextDocument();
        dynamic range = textDoc.Range(start, end);
        return range.Font.Superscript == TomTrue;
    }

    /// <summary>Phase 7 item 6 / Phase 8 groundwork: backs
    /// TextPatternIdentifiers.CultureAttribute for
    /// ScanMasterTextRangeProvider.GetAttributeValue -- lets NVDA
    /// automatically switch its synthesizer's speech language for a
    /// multi-lingual document. Reads Font.LanguageID off the real
    /// [start,end) range (same mixed-range fix as GetHeadingLevelForUia/
    /// GetStyleNameForUiaRange -- a degenerate single-position read here
    /// would have the identical "never reports mixed, NVDA never
    /// subdivides" bug for multi-lingual documents).</summary>
    internal int? GetLcidForUia(int start, int end)
    {
        dynamic textDoc = GetTextDocument();
        dynamic range = textDoc.Range(start, end);
        int lcid = range.Font.LanguageID;
        return lcid == TomUndefined ? null : lcid;
    }

    /// <summary>Public wrapper around <see cref="GetStyleNameForUia"/> for
    /// non-UIA callers (Phase 6: MainWindow's style-combo-box sync) that
    /// need the same "what style is the caret in" answer -- reads the
    /// current selection's start position.</summary>
    public string GetStyleNameAtCaret()
    {
        // Same "tolerate not-yet-built" contract as the other read-only
        // status accessors (GetDocumentLengthForUia/DebugGetSelection/
        // GetTextRange) -- MainWindow's tab-selection handler can call this
        // synchronously (via GetActiveEditorStyleName) before the native
        // child exists, since WPF's TabControl auto-selects the first item
        // added to it as a side effect of Items.Add, which can run before
        // that tab's own content has been laid out.
        if (_richEditHwnd == IntPtr.Zero) return "Normal";
        dynamic textDoc = GetTextDocument();
        dynamic selection = textDoc.Selection;
        return GetStyleNameForUia((int)selection.Start);
    }

    /// <summary>Applies a heading level (1-9) or removes heading formatting
    /// (level 0 -> Normal) to every paragraph touched by the current
    /// selection. Mirrors the heading-style logic already used internally
    /// by EmitBlock/EmitSimpleBlockBatch when loading a Dom.Page, but as a
    /// live, selection-driven operation for Phase 6's toolbar/menu wiring.</summary>
    public void SetSelectionHeadingLevel(int level)
    {
        dynamic textDoc = GetTextDocument();
        dynamic selection = textDoc.Selection;
        selection.Para.Style = level > 0 ? TomParaStyleHeading(Math.Clamp(level, 1, 9)) : TomParaStyleNormal;
    }

    /// <summary>Applies a named (non-heading) paragraph style -- e.g. Quote,
    /// Code, or a custom style from Document.Styles -- to every paragraph
    /// touched by the current selection. See GetOrAddStyleIndex's own
    /// comment for why this is an app-owned index rather than something TOM
    /// can resolve by name itself.</summary>
    public void SetSelectionParagraphStyleName(string name)
    {
        dynamic textDoc = GetTextDocument();
        dynamic selection = textDoc.Selection;
        selection.Para.Style = string.IsNullOrEmpty(name) || name == "Normal"
            ? TomParaStyleNormal
            : GetOrAddStyleIndex(name);
    }

    // -----------------------------------------------------------------
    // Phase 6: menu-level Undo/Redo/Cut/Copy/Paste/SelectAll. MainWindow's
    // Edit menu commands call ActiveEditor?.Undo()/.Cut()/etc. directly --
    // WPF RichTextBox provides these for free, an HwndHost does not. Thin
    // wrappers over the classic Edit-control/RichEdit messages, same
    // pattern as ForceSpellRecheck's WM_CUT/WM_PASTE use. Keyboard shortcuts
    // for these (Ctrl+Z/X/C/V/A) are NOT wired through these methods -- they
    // reach RichEdit natively via TranslateAcceleratorCore's raw-message
    // pass-through (see that override's own comment) and don't need this.
    // -----------------------------------------------------------------

    public void Undo() => NativeMethods.SendMessage(_richEditHwnd, NativeMethods.EM_UNDO, IntPtr.Zero, IntPtr.Zero);
    public void Redo() => NativeMethods.SendMessage(_richEditHwnd, NativeMethods.EM_REDO, IntPtr.Zero, IntPtr.Zero);
    public void Cut()  => NativeMethods.SendMessage(_richEditHwnd, NativeMethods.WM_CUT, IntPtr.Zero, IntPtr.Zero);
    public void Copy() => NativeMethods.SendMessage(_richEditHwnd, NativeMethods.WM_COPY, IntPtr.Zero, IntPtr.Zero);
    public void Paste() => NativeMethods.SendMessage(_richEditHwnd, NativeMethods.WM_PASTE, IntPtr.Zero, IntPtr.Zero);

    public void SelectAll()
    {
        var range = new NativeMethods.CHARRANGE { cpMin = 0, cpMax = -1 };
        NativeMethods.SendMessage(_richEditHwnd, NativeMethods.EM_EXSETSEL, IntPtr.Zero, ref range);
    }

    /// <summary>Test/diagnostic only -- simulates a real user edit (append
    /// text at the end, going through TOM the same way typed input would
    /// be recorded) so callers can verify undo-stack behavior without a
    /// live keyboard. Deliberately does NOT call EmptyUndoBuffer, unlike
    /// LoadPage, so this edit IS expected to be undoable afterward.</summary>
    public void DebugAppendText(string text)
    {
        dynamic textDoc = GetTextDocument();
        dynamic range = textDoc.Range(int.MaxValue, int.MaxValue);
        range.Text = text;

        // Setting .Text on a range expands it to span the newly inserted
        // text (Start stays at the insertion point, End moves past it) --
        // it does NOT collapse to a caret-like point by itself. Collapse to
        // the end before moving the real document Selection there, or
        // Select() would select the whole just-typed span instead of
        // leaving a plain caret, which is what real typing always does and
        // what callers like ApplyAutocorrectIfMatch (reading the caret via
        // textDoc.Selection) depend on. Found via this session's autocorrect
        // round-trip test: without Collapse, Selection.Start stayed at 0.
        range.Collapse(TomFalse); // tomEnd/tomFalse = 0 -> collapse to end (verified against Microsoft's ITextRange::Collapse doc)
        range.Select();
    }

    /// <summary>Embeds an image at the given text position by putting it on
    /// the clipboard as CF_BITMAP and sending WM_PASTE -- RichEdit's default
    /// OLE handling (no custom IRichEditOleCallback needed) turns a pasted
    /// CF_BITMAP into an embedded static-picture object by itself. Confirmed
    /// against Microsoft's documented technique (KB Q220844 / "How to Use
    /// OLE in Rich Edit Controls") this session; there is no TOM API to embed
    /// a picture directly. Saves and restores the user's real clipboard
    /// contents around the operation via OleGetClipboard/OleSetClipboard so
    /// this doesn't clobber whatever they actually had copied.</summary>
    // Real, confirmed root cause of NVDA still not announcing an image even
    // after v2.21.3's GetChildren() fix (this session): pasting a bitmap at
    // its full native pixel size (no scaling) can make its paragraph's line
    // height dramatically larger than the visible editing area. Verified via
    // direct TOM Range.Move(Paragraph,1), which correctly reaches such a
    // paragraph, versus simulated real arrow-key input, which got
    // permanently stuck on the paragraph immediately before it and could
    // never move the caret onto the image's own line at all -- so NVDA,
    // which only announces content the caret actually stops on, never had a
    // chance to.
    //
    // The image must fit the viewport in BOTH axes. A first version of this
    // fix capped width to the client width but height to a fixed 1400px
    // constant, which left portrait images (the common case for a book
    // illustration -- and the exact shape originally reported) still several
    // times taller than the viewport: a 900x2400 source came out 525x1400
    // against a 486px-tall client area, so the dead zone survived. Caught by
    // the spike's image-size regression guard, which was itself only trusted
    // after confirming it FAILS when the scaling is disabled.
    private const int MaxPastedImageWidthFallback  = 700;
    private const int MaxPastedImageHeightFallback = 500;
    private const int ViewportMargin = 40;

    private System.Drawing.Bitmap ScaleBitmapToFit(System.Drawing.Bitmap source)
    {
        if (Environment.GetEnvironmentVariable("SCANMASTER_DISABLE_IMAGE_SCALING") == "1")
            return (System.Drawing.Bitmap)source.Clone(); // regression-guard self-test only
        int maxWidth  = MaxPastedImageWidthFallback;
        int maxHeight = MaxPastedImageHeightFallback;
        if (NativeMethods.GetClientRect(_richEditHwnd, out var rect))
        {
            int clientWidth  = rect.Right - rect.Left;
            int clientHeight = rect.Bottom - rect.Top;
            if (clientWidth  > 100) maxWidth  = Math.Max(100, clientWidth  - ViewportMargin);
            if (clientHeight > 100) maxHeight = Math.Max(100, clientHeight - ViewportMargin);
        }

        // Fit inside BOTH bounds, preserving aspect ratio -- take whichever
        // axis is more constraining. Scaling on width alone is what left
        // portrait images taller than the viewport.
        double scale = 1.0;
        if (source.Width  > maxWidth)  scale = Math.Min(scale, maxWidth  / (double)source.Width);
        if (source.Height > maxHeight) scale = Math.Min(scale, maxHeight / (double)source.Height);

        if (scale >= 1.0) return (System.Drawing.Bitmap)source.Clone();

        int newWidth = Math.Max(1, (int)(source.Width * scale));
        int newHeight = Math.Max(1, (int)(source.Height * scale));
        var scaled = new System.Drawing.Bitmap(newWidth, newHeight);
        using (var g = System.Drawing.Graphics.FromImage(scaled))
        {
            g.InterpolationMode = System.Drawing.Drawing2D.InterpolationMode.HighQualityBicubic;
            g.DrawImage(source, 0, 0, newWidth, newHeight);
        }
        return scaled;
    }

    /// <summary>Pixel dimensions of the most recently embedded image, AFTER
    /// scaling -- i.e. the size RichEdit was actually handed. Diagnostic
    /// seam for the image-size regression guard: measuring the resulting
    /// LAYOUT instead turned out to be useless, because EM_POSFROMCHAR
    /// clamps to the viewport and so reports an identical height for a
    /// 2400px, 3200px or 5000px image alike -- a guard built on it passed
    /// even with the scaling fix completely disabled. This value is the
    /// thing the fix actually controls, so it's the thing worth
    /// asserting on.</summary>
    public (int Width, int Height) LastEmbeddedImagePixelSize { get; private set; }

    private void PasteImageAtCaret(dynamic textDoc, int position, byte[] imageBytes)
    {
        using var loaded = new System.Drawing.Bitmap(new MemoryStream(imageBytes));
        using var bitmap = ScaleBitmapToFit(loaded);
        LastEmbeddedImagePixelSize = (bitmap.Width, bitmap.Height);
        IntPtr hBitmap = bitmap.GetHbitmap();

        dynamic caret = textDoc.Range(position, position);
        caret.Select();

        int hr = NativeMethods.OleGetClipboard(out IntPtr savedClipboard);
        try
        {
            // OpenClipboard commonly fails transiently -- another process
            // (a clipboard manager, Windows' own clipboard history, even
            // another thread in this same app) can hold it open for a few
            // milliseconds. Confirmed as a real, reproducible failure this
            // session (bulk EPUB import silently dropping every image whose
            // paste happened to race one of these), not a hypothetical --
            // retry a handful of times with a short backoff before giving up,
            // the same instinct as any other transient-resource-contention
            // API (compare the update helper's own file-lock retry).
            bool opened = false;
            for (int attempt = 1; attempt <= 5 && !opened; attempt++)
            {
                opened = NativeMethods.OpenClipboard(_richEditHwnd);
                if (!opened && attempt < 5) System.Threading.Thread.Sleep(15 * attempt);
            }
            if (!opened)
                throw new InvalidOperationException(
                    $"Failed to open clipboard for image insertion after 5 attempts (Win32 error {Marshal.GetLastWin32Error()}).");
            try
            {
                NativeMethods.EmptyClipboard();
                if (NativeMethods.SetClipboardData(NativeMethods.CF_BITMAP, hBitmap) == IntPtr.Zero)
                    throw new InvalidOperationException(
                        $"SetClipboardData(CF_BITMAP) failed (Win32 error {Marshal.GetLastWin32Error()}).");
                hBitmap = IntPtr.Zero; // ownership transferred to the clipboard on success
            }
            finally
            {
                NativeMethods.CloseClipboard();
            }

            NativeMethods.SendMessage(_richEditHwnd, NativeMethods.WM_PASTE, IntPtr.Zero, IntPtr.Zero);
        }
        finally
        {
            if (hBitmap != IntPtr.Zero) NativeMethods.DeleteObject(hBitmap); // only if we still own it (failure path)
            if (hr == 0 && savedClipboard != IntPtr.Zero)
            {
                NativeMethods.OleSetClipboard(savedClipboard);
                Marshal.Release(savedClipboard);
            }
        }
    }

    // -----------------------------------------------------------------
    // Live image insert + alt-text editing (Tier 2). Reuses PasteImageAtCaret
    // (the same clipboard/WM_PASTE technique LoadPages uses) and the same
    // insertion-order positional-matching pattern _insertedImages already
    // relies on -- a LIVE insert has to land its new ImageMeta at the right
    // INDEX (not just appended), since extraction dequeues this list in
    // left-to-right document order.
    // -----------------------------------------------------------------

    /// <summary>Inserts an image at the caret (replacing the current
    /// selection if non-collapsed, matching normal paste/insert behavior).
    /// <paramref name="altText"/>/<paramref name="width"/>/<paramref name="height"/>
    /// travel with the image through ExtractPage/ExtractPages the same way
    /// LoadPages-inserted images' metadata does -- no DOM-level ImageData
    /// bookkeeping needed by the caller; extraction generates its own stable
    /// key and writes the bytes into its imageData out-param, same as any
    /// other embedded image.</summary>
    public void InsertImageAtCaret(byte[] imageBytes, string? altText, int? width, int? height)
    {
        dynamic textDoc = GetTextDocument();
        dynamic selection = textDoc.Selection;
        int pos = (int)selection.Start;

        int imagesBefore = CountEmbeddingsBefore(pos);
        PasteImageAtCaret(textDoc, pos, imageBytes);
        _insertedImages.Insert(imagesBefore, new ImageMeta(null, altText, width, height, imageBytes));
    }

    /// <summary>Returns the ordinal index (into the insertion-order image
    /// list), current alt text, and raw bytes of the image at/immediately
    /// before the caret -- or null if the caret isn't on/adjacent to an
    /// embedded image. Thin wrapper over <see cref="GetImageAt"/> using the
    /// live selection's start as the position.</summary>
    public (int Index, string? AltText, byte[] Bytes)? GetImageAtCaret()
    {
        dynamic textDoc = GetTextDocument();
        dynamic selection = textDoc.Selection;
        return GetImageAt((int)selection.Start);
    }

    /// <summary>Same as <see cref="GetImageAtCaret"/> but against an
    /// explicit character position rather than the live caret/selection --
    /// used by the context menu's image-describe visibility check, where
    /// the right-click point (<see cref="ContextMenuCharIndex"/>) isn't
    /// necessarily where the real caret currently sits. Checks the
    /// character right at the position first, then the one just before it,
    /// since RichEdit's caret naturally sits immediately after an object
    /// once the user has navigated onto it.</summary>
    public (int Index, string? AltText, byte[] Bytes)? GetImageAt(int position)
    {
        string fullText = GetTextRange(0, -1);
        int checkPos = position < fullText.Length && fullText[position] == WchEmbedding ? position
                     : position > 0 && fullText[position - 1] == WchEmbedding ? position - 1
                     : -1;
        if (checkPos < 0) return null;

        int index = CountEmbeddingsBefore(checkPos, fullText);
        if (index >= _insertedImages.Count) return null;

        var meta = _insertedImages[index];
        return (index, meta.ImageAlt, meta.Bytes);
    }

    /// <summary>Updates the alt text of the image at <paramref name="index"/>
    /// (as returned by <see cref="GetImageAtCaret"/>) -- takes effect the
    /// next time the document is extracted (Save/Export), same as every
    /// other native-editor mutation in this pass. Known gap, not silently
    /// dropped: this does NOT change what a screen reader announces for the
    /// image LIVE in the current session -- RichEdit's embedded OLE picture
    /// objects have no accessible Name this codebase controls yet (Phase
    /// 3's custom UIA provider doesn't expose per-embedded-object identity),
    /// unlike the old WPF editor's real `AutomationProperties.SetName` on
    /// its `Image` control.</summary>
    public void SetImageAltTextAt(int index, string altText)
    {
        if (index < 0 || index >= _insertedImages.Count) return;
        _insertedImages[index] = _insertedImages[index] with { ImageAlt = altText };
    }

    private int CountEmbeddingsBefore(int position, string? fullText = null)
        => CountMarkerBefore(position, WchEmbedding, fullText);

    // -----------------------------------------------------------------
    // Live footnote/endnote insert (Tier 2). Same insertion-order
    // positional-matching problem as images/tables, but harder: extraction
    // (ExtractRuns) doesn't dequeue _insertedNoteRefs per embedded-object
    // character -- it dequeues one entry per SUPERSCRIPTED coalesced RUN
    // TRANSITION (a new run starts whenever bold/italic/underline/
    // superscript/subscript differ from the immediately preceding run,
    // reset at each paragraph boundary), exactly mirroring ExtractRuns'
    // own tomCharFormat-boundary-walk logic. Getting this count wrong would
    // silently misattribute footnote text to the wrong in-text marker -- a
    // real content-correctness bug, not just a missing convenience, so this
    // replicates ExtractRuns' exact algorithm rather than approximating it.
    // -----------------------------------------------------------------

    /// <summary>Inserts a footnote/endnote in-text marker (a superscripted
    /// number) at the caret, tracked at the correct ordinal position in
    /// _insertedNoteRefs so ExtractRuns' queue-based matching finds it in
    /// the right place on the next Save/Export. Verified via the spike
    /// project's own live-insert check (not just reasoned about): a naive
    /// first attempt inserted the new marker immediately adjacent to an
    /// existing one and the round-trip test caught a REAL, deeper issue --
    /// not a counting bug, but that ExtractRuns' own coalescing merges two
    /// immediately-adjacent same-formatted superscript runs into ONE run,
    /// so only one NoteRef survives extraction when a live-inserted marker
    /// sits with zero characters between it and an existing one. This is a
    /// genuine, narrow limitation of the coalescing-based extraction model
    /// itself (not fixed this pass -- would need extraction to also treat a
    /// NoteRef boundary as a coalescing break, not just the 5 format
    /// flags), flagged here rather than silently risking data loss in that
    /// specific adjacent-marker edge case. Confirmed correct for the
    /// realistic case (inserting where real body text separates markers).</summary>
    public void InsertNoteRefAtCaret(string noteId, string displayNumber)
    {
        dynamic textDoc = GetTextDocument();
        dynamic selection = textDoc.Selection;
        int pos = (int)selection.Start;

        int refsBefore = CountSuperscriptRunTransitionsBefore(pos);

        selection.Text = displayNumber;
        // Selection.Text = ... expands to span the inserted text (same TOM
        // behavior ApplyAutocorrectIfMatch/InsertTextAtCaret already
        // document) -- exactly the range that needs Superscript applied.
        selection.Font.Superscript = TomTrue;
        selection.Collapse(TomFalse);

        _insertedNoteRefs.Insert(refsBefore, noteId);
    }

    /// <summary>Counts superscripted coalesced-run transitions in [0,
    /// position) using the SAME tomCharFormat-boundary-walk + 5-flag
    /// coalescing logic as ExtractRuns (bold/italic/underline/superscript/
    /// subscript must ALL match the previous segment to be a continuation,
    /// not a new run) -- deliberately NOT a simplified "count superscript
    /// characters" approximation, since ExtractRuns' queue consumption is
    /// keyed on RUN transitions, not characters. Resets the "last run"
    /// state at each paragraph boundary, matching ExtractRuns being called
    /// fresh per paragraph. Known, flagged limitation shared with the rest
    /// of this control's table handling: doesn't account for table-cell
    /// internal structure, so a footnote counted across a table boundary
    /// could misalign -- narrow enough not to block this, matching the
    /// same class of caveat already accepted for tables/images.</summary>
    private int CountSuperscriptRunTransitionsBefore(int position)
    {
        dynamic textDoc = GetTextDocument();
        dynamic probe = textDoc.Range(0, 0);
        string fullText = GetTextRange(0, -1);
        int limit = Math.Min(position, fullText.Length);

        int count = 0;
        int paraStart = 0;
        while (paraStart < limit)
        {
            int paraEnd = fullText.IndexOf('\r', paraStart);
            if (paraEnd < 0 || paraEnd > limit) paraEnd = limit;

            bool? lastBold = null, lastItalic = null, lastUnderline = null, lastSuper = null, lastSub = null;
            int segStart = paraStart;
            int guard = 0;
            while (segStart < paraEnd)
            {
                if (++guard > fullText.Length + 4) break; // safety net, mirrors ExtractRuns' own guard

                probe.SetRange(segStart, segStart);
                probe.Move(TomCharFormat, 1);
                int segEnd = (int)probe.Start;
                if (segEnd <= segStart || segEnd > paraEnd) segEnd = paraEnd;

                probe.SetRange(segStart, segEnd);
                bool bold        = probe.Font.Bold        == TomTrue;
                bool italic      = probe.Font.Italic      == TomTrue;
                bool underline   = probe.Font.Underline   == TomTrue;
                bool superscript = probe.Font.Superscript == TomTrue;
                bool subscript   = probe.Font.Subscript   == TomTrue;

                bool isContinuation = lastBold == bold && lastItalic == italic && lastUnderline == underline
                    && lastSuper == superscript && lastSub == subscript;
                if (!isContinuation && superscript) count++;

                lastBold = bold; lastItalic = italic; lastUnderline = underline;
                lastSuper = superscript; lastSub = subscript;
                segStart = segEnd;
            }

            paraStart = paraEnd + 1;
        }
        return count;
    }

    // -----------------------------------------------------------------
    // Live table insert (Tier 2). Reuses InsertTable + the same marker-
    // character skeleton EmitTable already parses on extraction (row-start
    // U+FFF9, one cell mark U+0007 per column, row-end U+FFFB, each row
    // ending in its own '\r') -- verified live via the spike project before
    // being considered done, not just reasoned about, since InsertTable's
    // real edge-case bugs (documented in Microsoft's own "RichEdit 8.0 TOM
    // Table Interfaces" post) were exactly why EmitTable's bulk-load path
    // already avoids relying on TOM's own cell/row navigation.
    // -----------------------------------------------------------------

    /// <summary>Inserts a rows x cols table at the caret, with optional
    /// initial cell text (row-major, ragged rows tolerated the same way
    /// EmitTable already tolerates them on load -- short rows just leave
    /// their remaining cells empty). Tracked in _insertedTables at the
    /// correct ordinal position for ExtractBlocks' marker-based dequeue,
    /// same insertion-order pattern as images.</summary>
    public void InsertTableAtCaret(int rows, int cols, IReadOnlyList<IReadOnlyList<string>>? cellText = null)
    {
        dynamic textDoc = GetTextDocument();
        dynamic selection = textDoc.Selection;
        int pos = (int)selection.Start;

        int tablesBefore = CountMarkerBefore(pos, TableRowStart);

        dynamic insertPoint = textDoc.Range(pos, pos);
        insertPoint.InsertTable(cols, rows, 0);
        _insertedTables.Insert(tablesBefore, (rows, cols));

        if (cellText is not null)
        {
            // Reverse-order write (last row first, last cell within a row
            // first) so each write only shifts positions AFTER itself --
            // same technique EmitTable/ReplaceAll already use for the same
            // reason: positions for cells not yet processed stay valid.
            int rowSkeletonLen = cols + 4;
            for (int r = rows - 1; r >= 0; r--)
            {
                if (r >= cellText.Count) continue;
                var rowData = cellText[r];
                int rowStart = pos + r * rowSkeletonLen;
                for (int c = Math.Min(cols, rowData.Count) - 1; c >= 0; c--)
                {
                    string text = rowData[c];
                    if (string.IsNullOrEmpty(text)) continue;
                    int cellMarkPos = rowStart + 2 + c;
                    dynamic cellRange = textDoc.Range(cellMarkPos, cellMarkPos);
                    cellRange.Text = text;
                }
            }
        }

        int finalRowSkeletonLen = cols + 4;
        int totalCellChars = 0;
        if (cellText is not null)
            for (int r = 0; r < Math.Min(rows, cellText.Count); r++)
                for (int c = 0; c < Math.Min(cols, cellText[r].Count); c++)
                    totalCellChars += cellText[r][c]?.Length ?? 0;
        int newPos = pos + rows * finalRowSkeletonLen + totalCellChars;
        SelectAndScrollTo(newPos, newPos);
    }

    private int CountMarkerBefore(int position, char marker, string? fullText = null)
    {
        fullText ??= GetTextRange(0, -1);
        int count = 0;
        int limit = Math.Min(position, fullText.Length);
        for (int i = 0; i < limit; i++) if (fullText[i] == marker) count++;
        return count;
    }

    /// <summary>Inserts an in-page page break at the caret -- a real,
    /// round-trippable Dom.BlockType.Break ("page"), not just a visual cue.
    /// Splits the current paragraph at the caret (unless the caret is
    /// already at a clean paragraph start, in which case no split is
    /// needed -- avoiding the empty-navigable-paragraph NVDA regression
    /// this whole codebase is careful about elsewhere), applies the same
    /// SpaceBefore visual marker LoadPages/EmitBlock already use for page
    /// boundaries, and records the position in _inPageBreakOffsets so
    /// ExtractBlocks reconstructs the Break block on the next Save/Export.</summary>
    public void InsertPageBreakAtCaret()
    {
        dynamic textDoc = GetTextDocument();
        dynamic selection = textDoc.Selection;
        int pos = (int)selection.Start;

        string fullText = GetTextRange(0, -1);
        bool atParagraphStart = pos == 0 || (pos <= fullText.Length && fullText[pos - 1] == '\r');

        if (!atParagraphStart)
        {
            dynamic ins = textDoc.Range(pos, pos);
            ins.Text = "\r";
            pos += 1;
        }

        dynamic paraRange = textDoc.Range(pos, pos);
        paraRange.Para.SpaceBefore = PageBoundarySpaceBeforeTwips;

        _inPageBreakOffsets.Add(pos);

        // Phase 4 NVDA sweep: matches LoadPages/EmitBlock's own real
        // form-feed insertion for the same reason -- a live-inserted break
        // needs the same perceivable signal as one loaded from a saved
        // document, not just an invisible SpaceBefore nudge.
        dynamic ffRange = textDoc.Range(pos, pos);
        ffRange.Text = "\f";
        pos += 1;

        SelectAndScrollTo(pos, pos);
    }

    // -----------------------------------------------------------------
    // Live spell check (Phase 2). Unlike WPF's SpellCheck.IsEnabled, this is
    // entirely native: RichEdit 8 (msftedit.dll) can draw the OS's own
    // red-squiggle underlines itself, via the Text Services Framework, once
    // asked to. There is deliberately no custom owner-draw/adorner here.
    // -----------------------------------------------------------------

    /// <summary>Turns RichEdit's native (OS-integrated) live spell check on
    /// or off. Confirmed via research this session: RichEdit has no API to
    /// query *which* words are flagged (Microsoft's own words: "it doesn't
    /// have APIs to return those properties") -- it only draws the squiggle.
    /// Real per-word spelling-error UIA exposure for NVDA is therefore not
    /// available from RichEdit itself and stays a Phase 3+ open question,
    /// same as StyleName.</summary>
    public void SetLiveSpellCheck(bool enabled)
    {
        if (_richEditHwnd == IntPtr.Zero) return;

        // Turn on Text Services Framework integration -- required before
        // IMF_SPELLCHECKING has any effect. EM_SETEDITSTYLE is a masked
        // set: wParam = flags to set, lParam = which bits the call touches.
        const int sesMask = NativeMethods.SES_USECTF | NativeMethods.SES_CTFALLOWEMBED |
                             NativeMethods.SES_CTFALLOWSMARTTAG | NativeMethods.SES_CTFALLOWPROOFING;
        NativeMethods.SendMessage(_richEditHwnd, NativeMethods.EM_SETEDITSTYLE, (IntPtr)sesMask, (IntPtr)sesMask);

        int langFlags = enabled ? NativeMethods.IMF_SPELLCHECKING : 0;
        NativeMethods.SendMessage(_richEditHwnd, NativeMethods.EM_SETLANGOPTIONS, IntPtr.Zero, (IntPtr)langFlags);

        if (enabled) ForceSpellRecheck();
    }

    public bool IsLiveSpellCheckEnabled =>
        _richEditHwnd != IntPtr.Zero &&
        ((int)NativeMethods.SendMessage(_richEditHwnd, NativeMethods.EM_GETLANGOPTIONS, IntPtr.Zero, IntPtr.Zero)
            & NativeMethods.IMF_SPELLCHECKING) != 0;

    /// <summary>RichEdit only spell-checks text as it is typed, not text
    /// already present when spell check is switched on -- confirmed via
    /// Microsoft's own blog comments on the RichEdit 8 spell-check post,
    /// which document the workaround used here: cut then paste the whole
    /// range so RichEdit treats the existing content as freshly typed.
    /// Uses plain WM_CUT/WM_PASTE window messages rather than TOM's
    /// ITextRange.Cut/Paste -- Cut's [out, optional] VARIANT* parameter
    /// can't be late-bound through `dynamic`/IDispatch without a real
    /// argument to receive it, which the runtime binder rejects. Cut/Paste
    /// goes through the real system clipboard, so this is wrapped in the
    /// same OleGetClipboard/OleSetClipboard save-restore used by image
    /// insertion, and the resulting undo-stack entry is cleared afterward
    /// so toggling spell check on is never itself undoable.</summary>
    private void ForceSpellRecheck()
    {
        // Select only the real content, NOT RichEdit's implicit trailing
        // paragraph mark (every buffer ends with one -- see ExtractPage's
        // own comment on this). Selecting/cutting/pasting cpMax=-1 (the
        // documented "select to end" shorthand) was found, via this
        // session's round-trip test, to cut+paste that implicit mark along
        // with the real content and leave behind one genuine extra empty
        // paragraph afterward -- excluding it from the selection avoids
        // that entirely.
        dynamic textDoc = GetTextDocument();
        dynamic probeRange = textDoc.Range(0, int.MaxValue);
        string fullText = probeRange.Text ?? "";
        if (fullText.Length <= 1) return; // empty document (or just the implicit mark) -- nothing to recheck

        var fullRange = new NativeMethods.CHARRANGE { cpMin = 0, cpMax = fullText.Length - 1 };
        NativeMethods.SendMessage(_richEditHwnd, NativeMethods.EM_EXSETSEL, IntPtr.Zero, ref fullRange);

        int hr = NativeMethods.OleGetClipboard(out IntPtr savedClipboard);
        try
        {
            NativeMethods.SendMessage(_richEditHwnd, NativeMethods.WM_CUT, IntPtr.Zero, IntPtr.Zero);
            NativeMethods.SendMessage(_richEditHwnd, NativeMethods.WM_PASTE, IntPtr.Zero, IntPtr.Zero);
        }
        finally
        {
            if (hr == 0 && savedClipboard != IntPtr.Zero)
            {
                NativeMethods.OleSetClipboard(savedClipboard);
                Marshal.Release(savedClipboard);
            }
        }

        NativeMethods.SendMessage(_richEditHwnd, NativeMethods.EM_EMPTYUNDOBUFFER, IntPtr.Zero, IntPtr.Zero);
    }

    // -----------------------------------------------------------------
    // Find/Replace (Phase 2). Operates on the full plain text via TOM
    // (Range.Text), then selects/scrolls to matches via classic Edit-control
    // messages (EM_EXSETSEL + EM_SCROLLCARET). Matching itself is done with
    // .NET Regex rather than RichEdit's own EM_FINDTEXTEX -- that message
    // only supports plain substring search, with no whole-word/regex option,
    // and this control already has the full text in memory for every other
    // operation, so there's no reason to round-trip through the native
    // search instead.
    // -----------------------------------------------------------------

    private static System.Text.RegularExpressions.Regex? BuildFindRegex(
        string pattern, bool matchCase, bool wholeWord, bool useRegex)
    {
        if (string.IsNullOrEmpty(pattern)) return null;
        try
        {
            string p = useRegex ? pattern : System.Text.RegularExpressions.Regex.Escape(pattern);
            if (wholeWord) p = $@"\b(?:{p})\b";
            var opts = matchCase
                ? System.Text.RegularExpressions.RegexOptions.None
                : System.Text.RegularExpressions.RegexOptions.IgnoreCase;
            return new System.Text.RegularExpressions.Regex(p, opts);
        }
        catch (ArgumentException)
        {
            return null; // invalid regex typed by the user -- treat as "no matches" rather than throwing
        }
    }

    /// <summary>Finds the next match starting at <paramref name="fromPosition"/>
    /// and selects + scrolls to it in the control (so the caret and viewport
    /// land on the match the same way the old WPF Find/Replace dialog did via
    /// <c>editor.Selection.Select(...)</c>). Wraps around to the start of the
    /// document if nothing is found after <paramref name="fromPosition"/> and
    /// <paramref name="wrapAround"/> is true. Returns null if the pattern is
    /// empty/invalid or nothing matches anywhere in the document.</summary>
    public (int Start, int End)? FindNext(string pattern, bool matchCase, bool wholeWord, bool useRegex,
        int fromPosition, bool wrapAround = true)
    {
        var regex = BuildFindRegex(pattern, matchCase, wholeWord, useRegex);
        if (regex is null) return null;

        dynamic textDoc = GetTextDocument();
        dynamic fullRange = textDoc.Range(0, int.MaxValue);
        string fullText = fullRange.Text ?? "";
        if (fullText.Length == 0) return null;

        int searchFrom = Math.Clamp(fromPosition, 0, fullText.Length);
        var match = regex.Match(fullText, searchFrom);
        if (!match.Success && wrapAround && searchFrom > 0)
            match = regex.Match(fullText, 0);
        if (!match.Success) return null;

        SelectAndScrollTo(match.Index, match.Index + match.Length);
        return (match.Index, match.Index + match.Length);
    }

    /// <summary>Replaces every match with <paramref name="replacement"/> and
    /// returns the number of replacements made. Applies replacements via TOM
    /// range writes in reverse document order (last match first) so earlier
    /// match positions stay valid as later-in-document matches are replaced
    /// -- replacing forward would shift every position after the first
    /// replacement by the length delta. Text outside a match keeps its
    /// existing formatting untouched; the replacement text itself takes on
    /// whatever formatting was already at that position, same as typing over
    /// a selection would.</summary>
    public int ReplaceAll(string pattern, string replacement, bool matchCase, bool wholeWord, bool useRegex)
    {
        var regex = BuildFindRegex(pattern, matchCase, wholeWord, useRegex);
        if (regex is null) return 0;

        dynamic textDoc = GetTextDocument();
        dynamic fullRange = textDoc.Range(0, int.MaxValue);
        string fullText = fullRange.Text ?? "";
        if (fullText.Length == 0) return 0;

        var matches = regex.Matches(fullText);
        if (matches.Count == 0) return 0;

        for (int i = matches.Count - 1; i >= 0; i--)
        {
            var m = matches[i];
            dynamic matchRange = textDoc.Range(m.Index, m.Index + m.Length);
            matchRange.Text = useRegex ? m.Result(replacement) : replacement;
        }

        return matches.Count;
    }

    /// <summary>Replaces the current selection with <paramref name="replacement"/>
    /// if -- and only if -- the selection's own text is itself a match for
    /// <paramref name="pattern"/> (the same "Replace" button contract the old
    /// WPF Find/Replace dialog used: replace only what's already selected and
    /// already matches, otherwise leave it alone). Returns false (no-op) if
    /// the selection is empty or doesn't match, in which case the caller is
    /// expected to fall back to FindNext instead.</summary>
    public bool ReplaceSelectionIfMatches(string pattern, string replacement, bool matchCase, bool wholeWord, bool useRegex)
    {
        var regex = BuildFindRegex(pattern, matchCase, wholeWord, useRegex);
        if (regex is null) return false;

        var (start, end) = DebugGetSelection();
        if (start >= end) return false;

        dynamic textDoc = GetTextDocument();
        dynamic selRange = textDoc.Range(start, end);
        string selText = selRange.Text ?? "";

        var m = regex.Match(selText);
        if (!m.Success || m.Index != 0 || m.Length != selText.Length) return false;

        selRange.Text = useRegex ? m.Result(replacement) : replacement;
        return true;
    }

    /// <summary>Returns the plain text currently selected, or "" if the
    /// selection is collapsed (a caret with no extent).</summary>
    public string GetSelectedText()
    {
        var (start, end) = DebugGetSelection();
        if (start >= end) return "";
        dynamic textDoc = GetTextDocument();
        dynamic selRange = textDoc.Range(start, end);
        return selRange.Text ?? "";
    }

    /// <summary>Word-boundary rule matching the old WPF editor's GetWordRangeAt
    /// (MainWindow.xaml.cs) exactly: letters, digits, apostrophe, and hyphen,
    /// so "don't" and "well-known" are single words -- kept in sync
    /// deliberately since both feed the same spelling/thesaurus context-menu
    /// logic.</summary>
    private static bool IsWordChar(char c) => char.IsLetterOrDigit(c) || c == '\'' || c == '-' || c == '’';

    /// <summary>Returns the word containing character offset
    /// <paramref name="position"/>, or null if that position isn't inside a
    /// word. Native-editor equivalent of the old WPF editor's GetWordRangeAt
    /// -- there, TextPointer boundaries did the walking; here it's plain
    /// string indexing since this control already keeps the full text in
    /// memory for every other Find/Replace operation.</summary>
    public (int Start, int End, string Text)? GetWordAt(int position)
    {
        dynamic textDoc = GetTextDocument();
        dynamic fullRange = textDoc.Range(0, int.MaxValue);
        string fullText = fullRange.Text ?? "";
        if (fullText.Length == 0) return null;

        int pos = Math.Clamp(position, 0, fullText.Length - 1);
        if (!IsWordChar(fullText[pos]))
        {
            // Right on a word/non-word boundary (e.g. right after the last
            // letter) -- try one character back, matching how a caret
            // sitting just past a word should still resolve to that word.
            if (pos > 0 && IsWordChar(fullText[pos - 1])) pos--;
            else return null;
        }

        int start = pos;
        while (start > 0 && IsWordChar(fullText[start - 1])) start--;
        int end = pos + 1;
        while (end < fullText.Length && IsWordChar(fullText[end])) end++;

        return (start, end, fullText.Substring(start, end - start));
    }

    /// <summary>Replaces the text in [start, end) with <paramref name="text"/>,
    /// unconditionally -- unlike ReplaceSelectionIfMatches, this doesn't check
    /// against a pattern first. Used by the context menu's spelling-suggestion
    /// and synonym/antonym replacement, which already know exactly which word
    /// they're targeting (resolved via GetWordAt) rather than re-deriving it
    /// from a Find pattern.</summary>
    public void ReplaceRange(int start, int end, string text)
    {
        dynamic textDoc = GetTextDocument();
        dynamic range = textDoc.Range(start, end);
        range.Text = text;
    }

    /// <summary>Sets the real document Selection to the given range and
    /// scrolls it into view. Public because both a toolbar's "act on
    /// whatever is currently selected" flow and tests need a way to move
    /// the selection programmatically -- FindNext/ForceSpellRecheck use the
    /// same underlying mechanism internally.</summary>
    public void Select(int start, int end) => SelectAndScrollTo(start, end);

    private void SelectAndScrollTo(int start, int end)
    {
        var range = new NativeMethods.CHARRANGE { cpMin = start, cpMax = end };
        NativeMethods.SendMessage(_richEditHwnd, NativeMethods.EM_EXSETSEL, IntPtr.Zero, ref range);
        NativeMethods.SendMessage(_richEditHwnd, NativeMethods.EM_SCROLLCARET, IntPtr.Zero, IntPtr.Zero);
    }

    // -----------------------------------------------------------------
    // Load a Page DOM into the editor. Phase 2 adds: heading levels 1-9 and
    // named non-heading paragraph styles (Quote, Code, Title, custom) via
    // ITextPara.Style -- headings use RichEdit's built-in negative style
    // constants, named styles use an app-owned positive index (see
    // GetOrAddStyleIndex; TOM has no queryable style-NAME mechanism at all,
    // confirmed this session). Character-level formatting (bold/italic/
    // underline) is NOT derived from the named style here -- each Dom.Run
    // already carries its own final, resolved Bold/Italic/Underline values
    // (however those were determined upstream when the DOM was built), so
    // Para.Style is purely a round-trip identity tag, not a visual-formatting
    // driver. Still not implemented: images, lists, tables, footnotes --
    // those blocks are skipped rather than silently corrupting the round-trip.
    // -----------------------------------------------------------------

    public void LoadPage(Dom.Page page, Dictionary<string, byte[]>? imageData = null)
        => LoadPages(new List<Dom.Page> { page }, imageData);

    // Extra ITextPara.SpaceBefore (twips) applied to the first paragraph of
    // page 2+ in a multi-page load, instead of an empty separator paragraph.
    // Mirrors DocumentView.xaml.cs's ApplyPageBoundary finding for the old
    // WPF editor: an empty navigable paragraph is a real screen-reader
    // regression (NVDA stops on it, then double-announces the following
    // heading) -- TOM's SpaceBefore gives a visual gap with no such
    // navigable stop. 240 twips = 12pt, matching the old editor's ~10px cue.
    private const int PageBoundarySpaceBeforeTwips = 240;

    // Set by EmitBlock when it consumes a Dom.BlockType.Break("page") and
    // consumed by the very next real block it emits (see EmitBlock's Break
    // handling comment for why this folds into the next block instead of
    // emitting a paragraph of its own).
    private int _pendingBreakSpaceBeforeTwips;

    // Set by EmitTable after a successful table insertion. Unlike every
    // other block kind, a table already ends in its own trailing "\r" (part
    // of InsertTable's own row-terminator structure, TableRowEnd + '\r' --
    // confirmed via this session's DebugProbeTableInsertion exploratory
    // probe), so the NEXT block emitted must NOT also prepend the usual
    // inter-block "\r" separator -- doing both was a real bug found via the
    // round-trip test: it left a genuine extra empty paragraph between the
    // table and whatever followed it.
    private bool _skipSeparatorBeforeNextBlock;

    // Performance (Phase 5): a 150,000-block real-world repro case (the
    // documented CHANGELOG.md v2.13.1 dictionary EPUB) measured LoadPages at
    // ~5.5 minutes -- dramatically WORSE than the old WPF FlowDocument
    // editor's "tens of seconds" for the same shape, not better. Root cause:
    // every Font/Para property SET is a `dynamic`/IDispatch call (DLR call-
    // site binding + COM marshaling overhead per call), and the original
    // code unconditionally wrote Bold/Italic/Underline/Superscript/
    // Subscript/Style/Alignment/ListType on every single run and paragraph
    // even when the value was identical to what was already just written
    // moments before -- extremely common for real documents, which are
    // mostly long runs of identically-formatted plain text. These two
    // fields track what was actually last WRITTEN (not assumed/guessed --
    // they start null, so the very first run/paragraph in a LoadPages call
    // always gets an explicit, unconditional set) so a set can be skipped
    // when the desired value already matches. This relies on RichEdit
    // paragraphs inheriting the previous paragraph's Para properties by
    // default (standard rich-text-editor behavior, same as pressing Enter
    // in Word continuing the current paragraph's style) -- verified by
    // re-running the full existing round-trip test suite after this change
    // with zero regressions, not merely assumed.
    private RunFormatState? _lastWrittenRunFormat;
    private ParaFormatState? _lastWrittenParaFormat;

    // Colour/Highlight/FontFace/FontSize added in the Phase 7 audit fix --
    // previously only Bold/Italic/Underline/Superscript/Subscript were
    // tracked/written, silently dropping strikethrough/color/highlight/font
    // face/size on load (and, symmetrically, on extraction -- see
    // ExtractRuns) even though Dom.Run and real DOCX imports carry them.
    private readonly record struct RunFormatState(bool Bold, bool Italic, bool Underline, bool Superscript,
        bool Subscript, bool Strikethrough, int? Colour, int? Highlight, string FontFace, float FontSize, int Lcid);
    private readonly record struct ParaFormatState(int Style, int Alignment, int ListType);

    /// <summary>Loads one or more DOM pages back-to-back into a single
    /// RichEdit buffer, tracking where each page's content starts (see
    /// <see cref="_pageBoundaryBlockIndices"/>) so <see cref="ExtractPages"/>
    /// can split it back apart later. This is the native-RichEdit
    /// replacement for DocumentView.xaml.cs's continuous-view buffering
    /// (RenderPageRange et al) at the single-control level -- the windowed
    /// load/unload-as-you-scroll behavior those methods also do is a
    /// DocumentView-level integration concern, not implemented here yet
    /// (this control isn't wired into DocumentView regardless).</summary>
    public void LoadPages(IReadOnlyList<Dom.Page> pages, Dictionary<string, byte[]>? imageData = null)
    {
        dynamic textDoc = GetTextDocument();

        // Clear existing content.
        dynamic clearRange = textDoc.Range(0, int.MaxValue);
        clearRange.Text = "";

        _insertedImages.Clear();
        _insertedTables.Clear();
        _insertedNoteRefs.Clear();
        _pageBoundaryBlockIndices.Clear();
        _pageBoundaryCharOffsets.Clear();
        _inPageBreakOffsets.Clear();
        _pendingBreakSpaceBeforeTwips = 0;
        _skipSeparatorBeforeNextBlock = false;
        _lastWrittenRunFormat = null;
        _lastWrittenParaFormat = null;

        int paraStart = 0;
        bool firstBlockOverall = true;
        int blockIndex = 0;

        for (int p = 0; p < pages.Count; p++)
        {
            var blocks = pages[p].Blocks;
            bool firstBlockOfThisPage = true;
            int i = 0;

            while (i < blocks.Count)
            {
                if (IsSimpleBlockKind(blocks[i].BlockKind))
                {
                    int batchStart = i;
                    bool hadPendingBreak = _pendingBreakSpaceBeforeTwips > 0;
                    while (i < blocks.Count && IsSimpleBlockKind(blocks[i].BlockKind)) i++;

                    int emittedInBatch = EmitSimpleBlockBatch(textDoc, blocks, batchStart, i,
                        ref paraStart, ref firstBlockOverall,
                        p > 0 && firstBlockOfThisPage,
                        out int batchFirstBlockStart);

                    if (emittedInBatch > 0)
                    {
                        if (p > 0 && firstBlockOfThisPage)
                        {
                            _pageBoundaryBlockIndices.Add(blockIndex);
                            _pageBoundaryCharOffsets.Add(batchFirstBlockStart);
                        }
                        if (hadPendingBreak) _inPageBreakOffsets.Add(batchFirstBlockStart);
                        firstBlockOfThisPage = false;
                        blockIndex += emittedInBatch;
                    }
                    continue;
                }

                bool hadPendingBreakForBlock = _pendingBreakSpaceBeforeTwips > 0;
                bool emitted;
                int blockFirstBlockStart;
                try
                {
                    emitted = EmitBlock(textDoc, blocks[i], imageData, ref paraStart, ref firstBlockOverall,
                        (p > 0 && firstBlockOfThisPage) ? PageBoundarySpaceBeforeTwips : 0,
                        out blockFirstBlockStart);
                }
                catch (Exception ex)
                {
                    // Defense in depth, not just EmitTable's own targeted fix:
                    // TOM/COM calls reached via dynamic/IDispatch are a
                    // documented source of unpredictable native failures
                    // throughout this class. A single malformed block should
                    // never be able to crash the whole app (see EmitTable's
                    // own doc comment for a real, confirmed example) -- skip
                    // just this block and keep loading the rest of the
                    // document rather than losing everything.
                    AppLogger.Warn("Editor",
                        "LoadPages: emitting block kind={0} (index {1}) threw {2} -- skipping this block.",
                        blocks[i].BlockKind, blockIndex, ex.Message);
                    emitted = false;
                    blockFirstBlockStart = -1;
                }

                if (emitted)
                {
                    if (p > 0 && firstBlockOfThisPage)
                    {
                        _pageBoundaryBlockIndices.Add(blockIndex);
                        _pageBoundaryCharOffsets.Add(blockFirstBlockStart);
                    }
                    if (hadPendingBreakForBlock) _inPageBreakOffsets.Add(blockFirstBlockStart);
                    firstBlockOfThisPage = false;
                    blockIndex++;
                }
                i++;
            }
        }

        // Clear the undo buffer so this programmatic load is never itself
        // undoable -- RichEdit records every Range.Text/.Font/.Para write
        // above as an undo unit the same as it would for real typing, with
        // no separate "IsUndoEnabled" switch to suppress that. This is the
        // TOM/RichEdit equivalent of a real, previously-unfixed gap in the
        // old WPF ScanMasterRichTextBox.LoadPage() (which had no such guard
        // at all for single-page mode). Sending EM_EMPTYUNDOBUFFER after
        // the load is simpler than WPF's IsUndoEnabled dance: one message,
        // not a wrap-every-mutation-site pattern.
        NativeMethods.SendMessage(_richEditHwnd, NativeMethods.EM_EMPTYUNDOBUFFER, IntPtr.Zero, IntPtr.Zero);
    }

    private static bool IsSimpleBlockKind(Dom.BlockType kind) => kind is Dom.BlockType.Paragraph
        or Dom.BlockType.Heading or Dom.BlockType.Quote or Dom.BlockType.Code or Dom.BlockType.List;

    /// <summary>Performance (Phase 5): the batched replacement for calling
    /// EmitBlock once per "simple" block (Paragraph/Heading/Quote/Code/List
    /// -- i.e. everything that's just Runs + paragraph-level properties, no
    /// image/table/break complexity). A 150,000-block real-world repro case
    /// (CHANGELOG.md v2.13.1's dictionary EPUB) measured the old one-Range()
    /// -call-per-block approach at ~5.5 minutes; a throwaway diagnostic
    /// (DebugBulkInsertBenchmark) found a SINGLE Range(0,0).Text=... call
    /// inserting the equivalent amount of text took 2.5 seconds -- roughly
    /// 130x faster, conclusively pointing to per-block `dynamic`/IDispatch
    /// Range() creation as the real bottleneck, not msftedit.dll's own
    /// paragraph-handling. This method applies that finding: it builds the
    /// WHOLE batch's plain text (all separators + all runs' text) in pure
    /// C# first, writes it via ONE Range().Text call, then makes a second
    /// pass applying character/paragraph formatting only where the
    /// diff-based tracking (_lastWrittenRunFormat/_lastWrittenParaFormat,
    /// already established for the same reason) says it actually changed --
    /// for a batch of identically-formatted plain paragraphs (the common
    /// case, and exactly what the 150,000-block benchmark exercises), that
    /// second pass costs close to nothing. Image/Table/Break blocks are
    /// deliberately NOT batched -- they're comparatively rare in real
    /// documents and each needs its own genuinely different TOM operation
    /// (InsertTable, PasteImageAtCaret) that doesn't fit a bulk-text model;
    /// they still go through the original EmitBlock path.</summary>
    private int EmitSimpleBlockBatch(dynamic textDoc, IReadOnlyList<Dom.Block> blocks, int rangeStart, int rangeEndExclusive,
        ref int paraStart, ref bool firstBlockOverall, bool pageBoundaryOnFirst, out int firstBlockStart)
    {
        firstBlockStart = -1;
        var sb = new System.Text.StringBuilder();
        var spans = new List<(Dom.Block Block, int BlockStart, int BlockEnd, List<(Dom.Run Run, int Start, int End)> Runs)>();

        bool needLeadingSep = !firstBlockOverall && !_skipSeparatorBeforeNextBlock;
        int pos = paraStart;
        int emittedCount = 0;

        for (int i = rangeStart; i < rangeEndExclusive; i++)
        {
            var block = blocks[i];

            if (emittedCount > 0 || needLeadingSep)
            {
                sb.Append('\r');
                pos += 1;
            }
            needLeadingSep = false;

            int blockStart = pos;

            // Same form-feed insertion as EmitBlock's non-batch path (see
            // its own comment) -- only for the batch's first block, and
            // only if this batch starts right after a page break. Reads
            // _pendingBreakSpaceBeforeTwips non-destructively here (Pass 3
            // below, at bi==0, still does the real consume-and-clear for
            // the SpaceBefore side of this, matching the pre-existing
            // pattern where this field is checked at two points).
            if (emittedCount == 0 && _pendingBreakSpaceBeforeTwips > 0)
            {
                sb.Append('\f');
                pos += 1;
            }

            var runSpans = new List<(Dom.Run, int, int)>();
            foreach (var run in block.Runs)
            {
                if (string.IsNullOrEmpty(run.Text)) continue;
                int runStart = pos;
                sb.Append(run.Text);
                pos += run.Text.Length;
                runSpans.Add((run, runStart, pos));

                if (!string.IsNullOrEmpty(run.NoteRef))
                    _insertedNoteRefs.Add(run.NoteRef);
            }
            spans.Add((block, blockStart, pos, runSpans));
            emittedCount++;
        }

        if (emittedCount == 0) return 0;

        firstBlockStart = spans[0].BlockStart;

        if (sb.Length > 0)
        {
            dynamic insertRange = textDoc.Range(paraStart, paraStart);
            insertRange.Text = sb.ToString();
        }
        firstBlockOverall = false;
        _skipSeparatorBeforeNextBlock = false;

        // Every run/paragraph in this batch was created SIMULTANEOUSLY by
        // the single bulk Text= write above, not one-at-a-time the way
        // EmitBlock's per-block loop does it -- so none of them inherit
        // from EACH OTHER the way real sequential typing would. They all
        // start from the SAME ambient format: whatever was actually last
        // written before this batch began. Diffing against a per-item
        // *running* tracker (as if each block's newly-applied format fed
        // into the next) is therefore wrong and was a real bug caught by
        // the round-trip test: two adjacent bullet-list blocks with
        // identical desired ListType -- block 1 got its ListType written,
        // block 2's write was wrongly skipped as "unchanged from block 1,"
        // but block 2's ACTUAL live state was still the pre-batch ambient
        // (no list), not block 1's just-applied value, so it silently
        // extracted back as a plain Paragraph. Fixed by comparing every
        // item in the batch against the SAME fixed ambient snapshot, not a
        // value that updates as the batch is processed.
        var ambientRunFormat = _lastWrittenRunFormat;
        var ambientParaFormat = _lastWrittenParaFormat;

        // Pass 2: character formatting, each run diffed against the fixed
        // batch-ambient value (see comment above -- NOT a running tracker).
        RunFormatState? lastAppliedRunFormat = null;
        foreach (var (_, _, _, runSpans) in spans)
        {
            foreach (var (run, runStart, runEnd) in runSpans)
            {
                bool wantSuperscript = run.Superscript || !string.IsNullOrEmpty(run.NoteRef);
                bool wantSubscript = !wantSuperscript && run.Subscript;
                var wantFormat = new RunFormatState(run.Bold, run.Italic, run.Underline, wantSuperscript, wantSubscript,
                    run.Strikethrough, run.Colour is { } c1 ? ParseHexRgb(c1) : null,
                    run.Highlight is { } h1 ? ParseHexRgb(h1) : null,
                    run.FontFace ?? _defaultFontFace, run.FontSize.HasValue ? run.FontSize.Value / 2f : _defaultFontSize,
                    LangToLcid(run.Lang, _defaultLcid));

                if (ambientRunFormat != wantFormat)
                {
                    dynamic fmtRange = textDoc.Range(runStart, runEnd);
                    fmtRange.Font.Bold        = wantFormat.Bold        ? TomTrue : TomFalse;
                    fmtRange.Font.Italic      = wantFormat.Italic      ? TomTrue : TomFalse;
                    fmtRange.Font.Underline   = wantFormat.Underline   ? TomTrue : TomFalse;
                    fmtRange.Font.StrikeThrough = wantFormat.Strikethrough ? TomTrue : TomFalse;
                    fmtRange.Font.ForeColor   = wantFormat.Colour.HasValue    ? RgbToColorRef(wantFormat.Colour.Value)    : _defaultForeColorRef;
                    fmtRange.Font.BackColor   = wantFormat.Highlight.HasValue ? RgbToColorRef(wantFormat.Highlight.Value) : _defaultBackColorRef;
                    fmtRange.Font.Name        = wantFormat.FontFace;
                    fmtRange.Font.Size        = wantFormat.FontSize;
                    fmtRange.Font.LanguageID  = wantFormat.Lcid;
                    if (wantFormat.Superscript)    fmtRange.Font.Superscript = TomTrue;
                    else if (wantFormat.Subscript) fmtRange.Font.Subscript   = TomTrue;
                    else { fmtRange.Font.Superscript = TomFalse; fmtRange.Font.Subscript = TomFalse; }
                }
                lastAppliedRunFormat = wantFormat;
            }
        }
        if (lastAppliedRunFormat is not null) _lastWrittenRunFormat = lastAppliedRunFormat;

        // Pass 3: paragraph formatting, each block diffed against the fixed
        // batch-ambient value (same reasoning as Pass 2), plus the page-
        // boundary SpaceBefore marker on the batch's first block when this
        // batch starts a new page.
        ParaFormatState? lastAppliedParaFormat = null;
        for (int bi = 0; bi < spans.Count; bi++)
        {
            var (block, blockStart, blockEnd, _) = spans[bi];

            int wantStyle = block.BlockKind == Dom.BlockType.Heading
                ? TomParaStyleHeading(Math.Clamp(block.Level, 1, 9))
                : !string.IsNullOrEmpty(block.Style) && block.Style != "Normal"
                    ? GetOrAddStyleIndex(block.Style)
                    : TomParaStyleNormal;

            int wantAlignment = block.Alignment switch
            {
                "right"   => TomAlignRight,
                "center"  => TomAlignCenter,
                "justify" => TomAlignJustify,
                _         => TomAlignLeft,
            };

            int wantListType = block.BlockKind == Dom.BlockType.List
                ? (block.IsOrdered ? ListStyleToTomBase(block.ListStyle) | TomListPeriod : TomListBullet)
                : TomListNone;

            var wantPara = new ParaFormatState(wantStyle, wantAlignment, wantListType);

            int extraSpaceBeforeTwips = 0;
            if (bi == 0)
            {
                if (pageBoundaryOnFirst) extraSpaceBeforeTwips = PageBoundarySpaceBeforeTwips;
                if (_pendingBreakSpaceBeforeTwips > 0)
                {
                    extraSpaceBeforeTwips = Math.Max(extraSpaceBeforeTwips, _pendingBreakSpaceBeforeTwips);
                    _pendingBreakSpaceBeforeTwips = 0;
                }
            }

            bool needParaRange = ambientParaFormat != wantPara || extraSpaceBeforeTwips > 0
                || block.BlockKind == Dom.BlockType.List;
            if (needParaRange)
            {
                dynamic paraRange = textDoc.Range(blockStart, blockEnd);
                if (ambientParaFormat != wantPara)
                {
                    paraRange.Para.Style = wantStyle;
                    paraRange.Para.Alignment = wantAlignment;
                    paraRange.Para.ListType = wantListType;
                }
                if (extraSpaceBeforeTwips > 0)
                    paraRange.Para.SpaceBefore = extraSpaceBeforeTwips;
                if (block.BlockKind == Dom.BlockType.List)
                    paraRange.Para.ListStart = block.ListStart > 0 ? block.ListStart : 1;
            }
            lastAppliedParaFormat = wantPara;
        }
        if (lastAppliedParaFormat is not null) _lastWrittenParaFormat = lastAppliedParaFormat;

        paraStart = pos;
        return emittedCount;
    }

    /// <summary>Emits one DOM block at the current write position, advancing
    /// <paramref name="paraStart"/> past it (and inserting a leading "\r"
    /// separator first, unless this is the very first block in the whole
    /// buffer). Returns false for block kinds Phase 2 doesn't support yet
    /// (Lists/Tables/Breaks) or an image block with no resolvable bytes --
    /// those are skipped rather than corrupting the round-trip, and the
    /// caller should NOT treat them as "the first block of a page" for
    /// page-boundary-marker purposes.</summary>
    private bool EmitBlock(dynamic textDoc, Dom.Block block, Dictionary<string, byte[]>? imageData,
        ref int paraStart, ref bool firstBlockOverall, int extraSpaceBeforeTwips, out int firstBlockStart)
    {
        firstBlockStart = -1;
        if (block.BlockKind == Dom.BlockType.Image)
        {
            byte[]? bytes = null;
            if (block.ImagePath is not null)
            {
                if (imageData?.TryGetValue(block.ImagePath, out var data) == true)
                    bytes = data;
                else if (System.IO.File.Exists(block.ImagePath))
                    bytes = System.IO.File.ReadAllBytes(block.ImagePath);
            }
            if (bytes is null || bytes.Length == 0)
                return false; // nothing resolvable to embed -- skip rather than corrupt the round-trip

            if (!firstBlockOverall && !_skipSeparatorBeforeNextBlock)
            {
                dynamic imgSep = textDoc.Range(paraStart, paraStart);
                imgSep.Text = "\r";
                paraStart += 1;
            }
            firstBlockOverall = false;
            _skipSeparatorBeforeNextBlock = false;
            firstBlockStart = paraStart;

            // A failed paste (e.g. clipboard contention that survives
            // PasteImageAtCaret's own retry loop) must not make the image
            // vanish from the document with zero trace -- that's a real,
            // confirmed accessibility bug: NVDA users get no indication an
            // image was ever there at all, and sighted users see nothing
            // either. Degrade to a real, readable text placeholder instead
            // (same instinct as EmitTable's own "[Table could not be
            // loaded]" fallback), carrying the alt text through if there is
            // any so the description survives even when the picture itself
            // couldn't be embedded.
            bool imagePasted = false;
            try
            {
                PasteImageAtCaret(textDoc, paraStart, bytes);
                imagePasted = true;
            }
            catch (Exception ex)
            {
                AppLogger.Warn("Editor",
                    "PasteImageAtCaret failed at position {0}: {1} -- inserting text placeholder instead.",
                    paraStart, ex.Message);
            }

            int insertedLength;
            if (imagePasted)
            {
                _insertedImages.Add(new ImageMeta(block.ImagePath, block.ImageAlt, block.ImageWidth, block.ImageHeight, bytes));
                insertedLength = 1; // the embedded object occupies exactly one character position
            }
            else
            {
                string placeholder = string.IsNullOrWhiteSpace(block.ImageAlt)
                    ? "[Image could not be loaded]"
                    : $"[Image: {block.ImageAlt}]";
                dynamic placeholderRange = textDoc.Range(paraStart, paraStart);
                placeholderRange.Text = placeholder;
                insertedLength = placeholder.Length;
            }

            if (extraSpaceBeforeTwips > 0)
            {
                dynamic imgParaRange = textDoc.Range(paraStart, paraStart + insertedLength);
                imgParaRange.Para.SpaceBefore = extraSpaceBeforeTwips;
            }

            paraStart += insertedLength;
            return true;
        }

        if (block.BlockKind == Dom.BlockType.Break)
        {
            // RichEdit has no concept of pages at all -- it's a continuous-
            // flow engine, unlike Word (confirmed this session; there is no
            // TOM equivalent of PFA_PAGEBREAKBEFORE). Section/column breaks
            // are genuinely unsupported and skipped. A "page" break WITHIN
            // a single loaded Dom.Page, though, is semantically identical to
            // the boundary BETWEEN two Dom.Pages that LoadPages already
            // handles -- both mean "a new page starts here" -- so it reuses
            // the exact same SpaceBefore marker instead of a second
            // mechanism, by folding its extra spacing into the NEXT emitted
            // block rather than emitting a paragraph of its own (a Break
            // block has no text/runs -- emitting an empty paragraph for it
            // would reintroduce the "empty separator paragraph" NVDA
            // regression this whole approach exists to avoid).
            if (block.BreakType == "page") _pendingBreakSpaceBeforeTwips = PageBoundarySpaceBeforeTwips;
            return false; // consumes no buffer position of its own
        }

        if (block.BlockKind == Dom.BlockType.Table)
            return EmitTable(textDoc, block, ref paraStart, ref firstBlockOverall, out firstBlockStart);

        if (block.BlockKind is not (Dom.BlockType.Paragraph or Dom.BlockType.Heading
            or Dom.BlockType.Quote or Dom.BlockType.Code or Dom.BlockType.List))
            return false; // genuinely unsupported block kinds -- none remain as of Phase 2's table support

        bool hadPendingBreak = _pendingBreakSpaceBeforeTwips > 0;
        if (hadPendingBreak)
        {
            extraSpaceBeforeTwips = Math.Max(extraSpaceBeforeTwips, _pendingBreakSpaceBeforeTwips);
            _pendingBreakSpaceBeforeTwips = 0;
        }

        if (!firstBlockOverall && !_skipSeparatorBeforeNextBlock)
        {
            dynamic sep = textDoc.Range(paraStart, paraStart);
            sep.Text = "\r";
            paraStart += 1;
        }
        firstBlockOverall = false;
        _skipSeparatorBeforeNextBlock = false;

        int blockTextStart = paraStart;
        firstBlockStart = blockTextStart;

        // Phase 4 NVDA sweep: page breaks previously had no perceivable
        // signal at all -- purely an invisible Para.SpaceBefore nudge, so
        // NVDA never announced anything at a page-break position. Inserts
        // a real ASCII form-feed (U+000C), matching the classic plain-text
        // page-break convention Notepad/WordPad and NVDA's own text
        // handling already recognize, as the paragraph's own first
        // character. ExtractBlocks strips it back out symmetrically at
        // this exact offset (using the same _inPageBreakOffsets set that
        // already tracks where a Break block belongs), so it never leaks
        // into the round-tripped Dom.Run text.
        if (hadPendingBreak)
        {
            dynamic ffRange = textDoc.Range(paraStart, paraStart);
            ffRange.Text = "\f";
            paraStart += 1;
        }

        foreach (var run in block.Runs)
        {
            if (string.IsNullOrEmpty(run.Text)) continue;

            dynamic runRange = textDoc.Range(paraStart, paraStart);
            runRange.Text = run.Text;
            int runEnd = paraStart + run.Text.Length;

            // NoteRef forces Superscript regardless of the run's own
            // Superscript value -- per Dom.Run's own documented convention
            // (DomModel.cs), a footnote/endnote marker run IS the
            // superscripted in-text reference by definition.
            bool wantSuperscript = run.Superscript || !string.IsNullOrEmpty(run.NoteRef);
            bool wantSubscript = !wantSuperscript && run.Subscript; // mutually exclusive, see below
            var wantFormat = new RunFormatState(run.Bold, run.Italic, run.Underline, wantSuperscript, wantSubscript,
                run.Strikethrough, run.Colour is { } c2 ? ParseHexRgb(c2) : null,
                run.Highlight is { } h2 ? ParseHexRgb(h2) : null,
                run.FontFace ?? _defaultFontFace, run.FontSize.HasValue ? run.FontSize.Value / 2f : _defaultFontSize,
                LangToLcid(run.Lang, _defaultLcid));

            // Performance (Phase 5): skip the whole Font.* write when it's
            // identical to what was already just written for the previous
            // run -- see _lastWrittenRunFormat's own comment for why this
            // is safe and the measured motivation.
            if (_lastWrittenRunFormat != wantFormat)
            {
                dynamic fmtRange = textDoc.Range(paraStart, runEnd);
                fmtRange.Font.Bold        = wantFormat.Bold        ? TomTrue : TomFalse;
                fmtRange.Font.Italic      = wantFormat.Italic      ? TomTrue : TomFalse;
                fmtRange.Font.Underline   = wantFormat.Underline   ? TomTrue : TomFalse;
                fmtRange.Font.StrikeThrough = wantFormat.Strikethrough ? TomTrue : TomFalse;
                fmtRange.Font.ForeColor   = wantFormat.Colour.HasValue    ? RgbToColorRef(wantFormat.Colour.Value)    : _defaultForeColorRef;
                fmtRange.Font.BackColor   = wantFormat.Highlight.HasValue ? RgbToColorRef(wantFormat.Highlight.Value) : _defaultBackColorRef;
                fmtRange.Font.Name        = wantFormat.FontFace;
                fmtRange.Font.Size        = wantFormat.FontSize;
                fmtRange.Font.LanguageID  = wantFormat.Lcid;

                // Superscript/Subscript are mutually exclusive in RichEdit
                // (the underlying CFE_SUPERSCRIPT/CFE_SUBSCRIPT character-
                // format flags can't both be set) -- set only whichever is
                // actually true, rather than writing both unconditionally,
                // to avoid relying on which one "wins" when both are
                // written back to back.
                if (wantFormat.Superscript)    fmtRange.Font.Superscript = TomTrue;
                else if (wantFormat.Subscript) fmtRange.Font.Subscript   = TomTrue;
                else { fmtRange.Font.Superscript = TomFalse; fmtRange.Font.Subscript = TomFalse; }

                _lastWrittenRunFormat = wantFormat;
            }

            if (!string.IsNullOrEmpty(run.NoteRef))
                _insertedNoteRefs.Add(run.NoteRef);

            paraStart = runEnd;
        }

        // A block with no non-empty runs still occupies a real (empty)
        // paragraph -- unlike the Lists/Tables/Breaks case above, this DOES
        // count as an emitted block, so treat blockTextStart == paraStart
        // (nothing written) as "emit an empty paragraph", not "skip".
        dynamic paraRange = textDoc.Range(blockTextStart, paraStart);

        int wantStyle = block.BlockKind == Dom.BlockType.Heading
            ? TomParaStyleHeading(Math.Clamp(block.Level, 1, 9))
            : !string.IsNullOrEmpty(block.Style) && block.Style != "Normal"
                ? GetOrAddStyleIndex(block.Style)
                : TomParaStyleNormal;

        int wantAlignment = block.Alignment switch
        {
            "right"   => TomAlignRight,
            "center"  => TomAlignCenter,
            "justify" => TomAlignJustify,
            _         => TomAlignLeft,
        };

        int wantListType = block.BlockKind == Dom.BlockType.List
            ? (block.IsOrdered ? ListStyleToTomBase(block.ListStyle) | TomListPeriod : TomListBullet)
            : TomListNone;

        var wantPara = new ParaFormatState(wantStyle, wantAlignment, wantListType);

        // Performance (Phase 5): skip the whole Para.* write when it's
        // identical to what was already just written for the previous
        // paragraph -- see _lastWrittenParaFormat's own comment for why
        // this is safe (relies on new paragraphs inheriting the previous
        // paragraph's properties, standard rich-text-editor behavior,
        // verified via the full regression suite after this change) and the
        // measured motivation. extraSpaceBeforeTwips (the page-boundary
        // marker) and List's own ListStart are deliberately NOT part of the
        // diff -- both are rare enough (once per page/list, not once per
        // paragraph) that always setting them costs nothing measurable.
        if (_lastWrittenParaFormat != wantPara)
        {
            // Style must be applied BEFORE explicit formatting overrides
            // like Alignment -- applying a paragraph style resets other
            // paragraph properties to that style's defaults, so setting
            // Alignment first and Style second silently discarded the
            // alignment (found via the Phase 2 round-trip test: right/
            // center alignment came back as "left" only on blocks where
            // Style was applied after Alignment).
            paraRange.Para.Style = wantStyle;
            paraRange.Para.Alignment = wantAlignment;
            paraRange.Para.ListType = wantListType;
            _lastWrittenParaFormat = wantPara;
        }

        if (extraSpaceBeforeTwips > 0)
            paraRange.Para.SpaceBefore = extraSpaceBeforeTwips;

        if (block.BlockKind == Dom.BlockType.List)
            paraRange.Para.ListStart = block.ListStart > 0 ? block.ListStart : 1;

        return true;
    }

    private static int ListStyleToTomBase(string listStyle) => listStyle switch
    {
        "lcletter" => TomListNumberAsLCLetter,
        "ucletter" => TomListNumberAsUCLetter,
        "lcroman"  => TomListNumberAsLCRoman,
        "ucroman"  => TomListNumberAsUCRoman,
        _          => TomListNumberAsArabic,
    };

    private static string TomBaseToListStyle(int baseType) => baseType switch
    {
        TomListNumberAsLCLetter => "lcletter",
        TomListNumberAsUCLetter => "ucletter",
        TomListNumberAsLCRoman  => "lcroman",
        TomListNumberAsUCRoman  => "ucroman",
        _                       => "arabic",
    };

    /// <summary>Inserts a rectangular table via ITextRange2::InsertTable and
    /// fills in each cell's plain text. Scoped deliberately: only the FIRST
    /// run of the first block in each source cell is used as that cell's
    /// text -- nested blocks/multi-run formatting per cell are a known,
    /// flagged gap, not a silent corruption (Dom.Block.TableRows' full
    /// `List&lt;List&lt;List&lt;Block&gt;&gt;&gt;` nesting supports far more
    /// than this). Non-rectangular input (rows with fewer cells than the
    /// widest row) gets padded to the table's column count with empty
    /// cells -- also flagged, not silently corrupting adjacent content.
    /// See the class-level comment above <see cref="_insertedTables"/> for
    /// why this parses raw marker characters instead of trusting TOM's own
    /// cell/row Move navigation.</summary>
    private bool EmitTable(dynamic textDoc, Dom.Block block, ref int paraStart, ref bool firstBlockOverall, out int firstBlockStart)
    {
        firstBlockStart = -1;
        if (block.TableRows is null || block.TableRows.Count == 0) return false;

        int rows = block.TableRows.Count;
        int cols = 0;
        foreach (var row in block.TableRows) cols = Math.Max(cols, row.Count);
        if (cols == 0) return false;

        if (!firstBlockOverall && !_skipSeparatorBeforeNextBlock)
        {
            dynamic sep = textDoc.Range(paraStart, paraStart);
            sep.Text = "\r";
            paraStart += 1;
        }
        firstBlockOverall = false;
        _skipSeparatorBeforeNextBlock = false;

        int tableStart = paraStart;
        firstBlockStart = tableStart;
        dynamic insertPoint = textDoc.Range(tableStart, tableStart);

        // Real, diagnostically-confirmed crash: RichEdit's TOM InsertTable
        // (a COM call reached only via dynamic/IDispatch, per this class's
        // established fragility) has been observed to throw a raw
        // COMException (E_FAIL) for a real, otherwise-unremarkable
        // DOCX-imported table -- unhandled, this propagated all the way up
        // through WPF's dispatcher and terminated the whole process
        // (IsTerminating=True), destroying whatever else the user had open.
        // The exact row/col combination that triggers it isn't understood
        // yet (RichEdit gives no useful diagnostic beyond E_FAIL), so rather
        // than guess at a root-cause workaround, degrade to a plain-text
        // placeholder for just this table -- a real, visible, honest
        // indication that a table failed to load, instead of silently
        // losing the whole document or crashing the app.
        try
        {
            insertPoint.InsertTable(cols, rows, 0);
        }
        catch (Exception ex)
        {
            AppLogger.Warn("Editor",
                "EmitTable: InsertTable({0} cols, {1} rows) threw {2} -- inserting placeholder instead of crashing.",
                cols, rows, ex.Message);
            dynamic fallback = textDoc.Range(tableStart, tableStart);
            string placeholder = "[Table could not be loaded]";
            fallback.Text = placeholder;
            paraStart = tableStart + placeholder.Length;
            _skipSeparatorBeforeNextBlock = false;
            return true;
        }

        // Pristine per-row skeleton length is always cols+4: TableRowStart,
        // '\r', one TableCellMark per column, TableRowEnd, '\r' -- confirmed
        // via this session's DebugProcessTableInsertion probe. Cell text is
        // written in reverse (last row first, last cell within a row first)
        // so each write only shifts positions AFTER itself in the buffer --
        // positions for cells not yet processed (earlier in the buffer)
        // stay valid throughout, the same reverse-order technique ReplaceAll
        // already uses for the same reason.
        int rowSkeletonLen = cols + 4;
        int totalInserted = 0;
        try
        {
            for (int r = rows - 1; r >= 0; r--)
            {
                int rowStart = tableStart + r * rowSkeletonLen;
                var rowData = block.TableRows[r];
                for (int c = Math.Min(cols, rowData.Count) - 1; c >= 0; c--)
                {
                    string cellText = ExtractFirstRunText(rowData[c]);
                    if (string.IsNullOrEmpty(cellText)) continue;

                    int cellMarkPos = rowStart + 2 + c;
                    dynamic cellRange = textDoc.Range(cellMarkPos, cellMarkPos);
                    cellRange.Text = cellText;
                    totalInserted += cellText.Length;
                }
            }
        }
        catch (Exception ex)
        {
            // The table SKELETON is already in the document at this point
            // (InsertTable above succeeded) -- a failure here means some
            // cell text couldn't be written, not that nothing was inserted.
            // Log and keep going with whatever cell text did make it in,
            // rather than losing the whole table or crashing.
            AppLogger.Warn("Editor",
                "EmitTable: writing cell text threw {0} -- keeping the table skeleton as-is.", ex.Message);
        }

        _insertedTables.Add((rows, cols));
        paraStart = tableStart + rows * rowSkeletonLen + totalInserted;

        // The table's own last row already ends in "\r" (TableRowEnd + '\r'
        // -- part of InsertTable's own structure), so whatever block comes
        // next must skip its usual leading separator, or an extra empty
        // paragraph appears between the table and the following content.
        _skipSeparatorBeforeNextBlock = true;

        return true;
    }

    /// <summary>First non-empty run's text from the first block in a table
    /// cell's nested block list -- see EmitTable's own comment on why only
    /// this much of a cell's content is round-tripped for now.</summary>
    private static string ExtractFirstRunText(List<Dom.Block> cellBlocks)
    {
        foreach (var b in cellBlocks)
            foreach (var r in b.Runs)
                if (!string.IsNullOrEmpty(r.Text))
                    return r.Text;
        return "";
    }

    // -----------------------------------------------------------------
    // Extract the current RichEdit content back into a Page DOM.
    // Phase 2: heading level 1-9 read back from ITextPara.Style, and real
    // multi-run-per-paragraph extraction via TOM's tomCharFormat Move unit
    // (walks to the next point where character formatting changes) instead
    // of Phase 1's one-run-per-paragraph simplification.
    // -----------------------------------------------------------------

    public Dom.Page ExtractPage(int pageNumber = 1)
        => ExtractPage(out _, pageNumber);

    /// <summary>Same as <see cref="ExtractPage(int)"/>, additionally handing
    /// back any embedded images' raw bytes (keyed the same way
    /// <c>Dom.Document.ImageData</c> is) so callers can round-trip them.</summary>
    public Dom.Page ExtractPage(out Dictionary<string, byte[]> imageData, int pageNumber = 1)
    {
        var blocks = ExtractBlocks(out imageData);
        return new Dom.Page { Number = pageNumber, Blocks = blocks };
    }

    /// <summary>Splits the current buffer back into separate DOM pages using
    /// the boundaries <see cref="LoadPages"/> recorded, undoing the
    /// single-buffer concatenation used to render multiple pages without an
    /// empty separator paragraph between them. If the buffer was loaded via
    /// plain <see cref="LoadPage"/> (or never loaded), this returns a single
    /// page, same as <see cref="ExtractPage(int)"/>.</summary>
    public List<Dom.Page> ExtractPages(out Dictionary<string, byte[]> imageData)
    {
        var blocks = ExtractBlocks(out imageData);
        var pages = new List<Dom.Page>();

        int start = 0;
        int pageNumber = 1;
        foreach (int boundary in _pageBoundaryBlockIndices)
        {
            pages.Add(new Dom.Page { Number = pageNumber++, Blocks = blocks.GetRange(start, boundary - start) });
            start = boundary;
        }
        pages.Add(new Dom.Page { Number = pageNumber, Blocks = blocks.GetRange(start, blocks.Count - start) });

        return pages;
    }

    private List<Dom.Block> ExtractBlocks(out Dictionary<string, byte[]> imageData)
    {
        imageData = new Dictionary<string, byte[]>();
        var imageQueue = new Queue<ImageMeta>(_insertedImages);
        var tableQueue = new Queue<(int Rows, int Cols)>(_insertedTables);
        var noteRefQueue = new Queue<string>(_insertedNoteRefs);

        dynamic textDoc = GetTextDocument();
        dynamic fullRange = textDoc.Range(0, int.MaxValue);
        string fullText = fullRange.Text ?? "";

        var blocks = new List<Dom.Block>();

        // RichEdit's internal text buffer always ends with an implicit
        // trailing paragraph mark (even for a single-paragraph document,
        // Range.Text ends in "\r") -- trim exactly that one trailing '\r'
        // up front so every '\r' remaining in scanText is a REAL paragraph
        // separator, with no special-casing needed later. Scanned index-by-
        // index rather than a single scanText.Split('\r') (Phase 1/2's
        // original approach) because a table's internal '\r's (inside each
        // row, between TableRowStart and TableRowEnd) are NOT paragraph
        // separators between DOM blocks -- a blind split would shred every
        // table into a pile of bogus micro-paragraphs. Everything BETWEEN
        // tables still uses exactly the same per-paragraph logic as before;
        // only how paragraph boundaries are found changed.
        string scanText = fullText.Length > 0 && fullText[^1] == '\r' ? fullText[..^1] : fullText;

        // Performance (Phase 5): reuse ONE TOM Range object across every
        // paragraph/segment instead of creating a fresh one via
        // textDoc.Range(...) each time -- the same root cause and fix as
        // LoadPages/EmitSimpleBlockBatch's own bulk-insert rewrite. A
        // 150,000-block repro case measured this loop (with a fresh
        // Range() per paragraph, plus ExtractRuns creating more per
        // character-format segment) at ~5 minutes; SetRange(start,end) on
        // an already-obtained range object mutates it in place (no new COM
        // object, and a monomorphic `dynamic` call site -- the same
        // receiver type every time -- caches far better than a callsite
        // that sees a brand-new object each call).
        dynamic paraProbe = textDoc.Range(0, 0);

        int offset = 0;
        while (true)
        {
            if (offset < scanText.Length && scanText[offset] == TableRowStart && tableQueue.Count > 0)
            {
                var meta = tableQueue.Dequeue();
                blocks.Add(ParseTableAt(scanText, ref offset, meta.Rows, meta.Cols));
                if (offset >= scanText.Length) break; // the table was the last real content
                continue;
            }

            int nl = scanText.IndexOf('\r', offset);
            int end = nl < 0 ? scanText.Length : nl;
            string paraText = scanText.Substring(offset, end - offset);
            int start = offset;
            offset = end + 1;

            // Reconstruct an in-page page break as its own Dom.Block, right
            // before whatever paragraph it precedes -- see _inPageBreakOffsets'
            // own doc comment for why this exists (previously a break could be
            // loaded/displayed but never round-tripped back out at all).
            if (_inPageBreakOffsets.Contains(start))
            {
                blocks.Add(new Dom.Block { BlockKind = Dom.BlockType.Break, BreakType = "page" });

                // Phase 4 NVDA sweep: the paragraph immediately after a break
                // starts with a real inserted form-feed character (see
                // EmitBlock/EmitSimpleBlockBatch's own comments on why) --
                // strip it back out here, symmetrically, so it never leaks
                // into the round-tripped Dom.Run text. Advancing `start` to
                // match keeps it aligned with the shortened paraText for the
                // ExtractRuns call below.
                if (paraText.Length > 0 && paraText[0] == '\f')
                {
                    paraText = paraText[1..];
                    start += 1;
                }
            }

            if (paraText.Length == 0)
            {
                blocks.Add(new Dom.Block { Runs = new List<Dom.Run>() });
            }

            else if (paraText.Length == 1 && paraText[0] == WchEmbedding && imageQueue.Count > 0)
            {
                var meta = imageQueue.Dequeue();
                string key = meta.ImagePath ?? $"embedded-image-{blocks.Count}";
                imageData[key] = meta.Bytes;
                blocks.Add(new Dom.Block
                {
                    BlockKind   = Dom.BlockType.Image,
                    ImagePath   = key,
                    ImageAlt    = meta.ImageAlt,
                    ImageWidth  = meta.Width,
                    ImageHeight = meta.Height,
                });
            }
            else
            {
                paraProbe.SetRange(start, end);
                int alignment = paraProbe.Para.Alignment;
                int style     = paraProbe.Para.Style;
                int listType  = paraProbe.Para.ListType;
                var (isHeading, headingLevel, styleName, _) = ResolveStyle(style);

                bool isList = !isHeading && listType != TomListNone;
                int listBase = listType & TomListTypeMask;

                blocks.Add(new Dom.Block
                {
                    BlockKind = isHeading ? Dom.BlockType.Heading : isList ? Dom.BlockType.List : Dom.BlockType.Paragraph,
                    Level     = headingLevel,
                    Style     = styleName,
                    Alignment = alignment switch
                    {
                        TomAlignRight   => "right",
                        TomAlignCenter  => "center",
                        TomAlignJustify => "justify",
                        _               => "left",
                    },
                    IsOrdered = isList && listBase != TomListBullet,
                    ListStyle = isList && listBase != TomListBullet ? TomBaseToListStyle(listBase) : "bullet",
                    ListStart = isList ? (int)paraProbe.Para.ListStart : 1,
                    Runs = ExtractRuns(paraProbe, textDoc, start, end, paraText, noteRefQueue),
                });
            }

            if (nl < 0) break;
        }

        return blocks;
    }

    /// <summary>Parses one table's raw marker sequence starting at
    /// <paramref name="offset"/> (which must be a TableRowStart character),
    /// advancing <paramref name="offset"/> past the whole table. See
    /// EmitTable/the class-level comment above <see cref="_insertedTables"/>
    /// for the confirmed marker layout this relies on: per row,
    /// [TableRowStart]['\r'][TableCellMark]*cols[TableRowEnd]['\r'], rows
    /// back-to-back with no separator between them.</summary>
    private static Dom.Block ParseTableAt(string fullText, ref int offset, int rows, int cols)
    {
        var tableRows = new List<List<List<Dom.Block>>>();

        for (int r = 0; r < rows; r++)
        {
            offset += 2; // skip TableRowStart + '\r'
            var rowCells = new List<List<Dom.Block>>();
            for (int c = 0; c < cols; c++)
            {
                int cellMarkPos = fullText.IndexOf(TableCellMark, offset);
                if (cellMarkPos < 0) cellMarkPos = fullText.Length; // defensive -- shouldn't happen for a well-formed table
                string cellText = fullText.Substring(offset, cellMarkPos - offset);
                rowCells.Add(new List<Dom.Block>
                {
                    new() { Runs = string.IsNullOrEmpty(cellText) ? new List<Dom.Run>() : new List<Dom.Run> { new() { Text = cellText } } },
                });
                offset = cellMarkPos + 1; // past this cell's mark
            }
            tableRows.Add(rowCells);
            offset += 2; // skip TableRowEnd + '\r'
        }

        return new Dom.Block { BlockKind = Dom.BlockType.Table, TableRows = tableRows };
    }

    /// <summary>Resolves a raw <c>ITextPara.Style</c> value into the pieces
    /// callers need: whether it's a heading and at what level, the DOM
    /// <c>Block.Style</c> value (matches the old WPF editor: "Normal" for
    /// headings, the app-owned name for a named style, "Normal" otherwise),
    /// and the style name used for per-style speech-profile lookup (the old
    /// WPF editor's synthesized "Heading N" for headings, matching what
    /// SpeechSettingsDialog offers -- see ScanMasterRichTextBox.BuildParagraph's
    /// own comment on this exact convention -- otherwise the same as
    /// Block.Style).</summary>
    private (bool IsHeading, int HeadingLevel, string DomStyle, string SpeechStyle) ResolveStyle(int style)
    {
        bool isHeading = style <= TomParaStyleHeading(1) && style >= TomParaStyleHeading(9);
        int headingLevel = isHeading ? -style - 1 : 1;
        string domStyle = !isHeading && style > 0 && _styleIndexToName.TryGetValue(style, out var name)
            ? name
            : "Normal";
        string speechStyle = isHeading ? $"Heading {headingLevel}" : domStyle;
        return (isHeading, headingLevel, domStyle, speechStyle);
    }

    /// <summary>Per-paragraph style-name ranges for speech-profile lookup --
    /// the native-RichEdit equivalent of MainWindow.xaml.cs's BuildStyledBlocks,
    /// which walks WPF FlowDocument paragraphs and reads a StyleName attached
    /// property. Callers combine this with Preferences.GetElementSpeechStyle
    /// to build voice/rate overrides for Say-All, same as today; wiring that
    /// call site up is a MainWindow/Speech-level integration task, not
    /// attempted here (this control isn't wired into MainWindow yet
    /// regardless).</summary>
    public IReadOnlyList<(int Start, int End, string StyleName)> GetParagraphStyleRanges()
    {
        dynamic textDoc = GetTextDocument();
        dynamic fullRange = textDoc.Range(0, int.MaxValue);
        string fullText = fullRange.Text ?? "";

        var paraTexts = fullText.Split('\r');
        if (paraTexts.Length > 1 && paraTexts[^1].Length == 0)
            paraTexts = paraTexts[..^1];

        var result = new List<(int, int, string)>();
        int offset = 0;
        foreach (var paraText in paraTexts)
        {
            int start = offset;
            int end   = offset + paraText.Length;
            offset = end + 1;

            if (paraText.Length == 0 || (paraText.Length == 1 && paraText[0] == WchEmbedding))
                continue; // empty paragraphs and images have no speech-profile style of their own

            dynamic paraRange = textDoc.Range(start, end);
            int style = paraRange.Para.Style;
            var (_, _, _, speechStyle) = ResolveStyle(style);
            result.Add((start, end, speechStyle));
        }

        return result;
    }

    /// <summary>Walks a paragraph's text via TOM's tomCharFormat Move unit
    /// and coalesces the resulting segments into one Dom.Run per contiguous
    /// span of uniform bold/italic/underline. tomCharFormat boundaries are
    /// noisier than just those three attributes -- found via the Phase 2
    /// round-trip test, which showed a plain heading "A Level 2 Heading"
    /// splitting into three segments ("A Level ", "2 ", "Heading") despite
    /// identical bold/italic/underline throughout, almost certainly RichEdit's
    /// automatic font/charset substitution around the digit. Since Dom.Run
    /// only tracks bold/italic/underline (not raw TOM format identity), the
    /// fix is to treat tomCharFormat boundaries as candidate split points
    /// only, merging adjacent segments whose bold/italic/underline are equal
    /// rather than emitting a Dom.Run per raw TOM boundary. Falls back to a
    /// single whole-paragraph run (Phase 1's behavior) if tomCharFormat
    /// navigation throws or behaves unexpectedly.</summary>
    private List<Dom.Run> ExtractRuns(dynamic probe, dynamic textDoc, int paraStart, int paraEnd, string paraText, Queue<string> noteRefQueue)
    {
        try
        {
            var runs = new List<Dom.Run>();
            int segStart = paraStart;
            int guard = 0; // safety net against an infinite loop if Move never advances

            // Performance (Phase 5): reuses the CALLER's already-obtained
            // range object (ExtractBlocks' paraProbe) for both the
            // tomCharFormat boundary walk and the Font.* reads at each
            // segment, via SetRange, instead of creating two fresh Range()
            // objects per segment (the original approach) -- same fix and
            // motivation as ExtractBlocks' own paraProbe reuse.
            while (segStart < paraEnd)
            {
                if (++guard > paraText.Length + 4)
                    throw new InvalidOperationException("tomCharFormat walk did not converge.");

                probe.SetRange(segStart, segStart);
                probe.Move(TomCharFormat, 1);
                int segEnd = (int)probe.Start;
                if (segEnd <= segStart || segEnd > paraEnd) segEnd = paraEnd;

                probe.SetRange(segStart, segEnd);
                bool bold          = probe.Font.Bold          == TomTrue;
                bool italic        = probe.Font.Italic        == TomTrue;
                bool underline     = probe.Font.Underline     == TomTrue;
                bool superscript   = probe.Font.Superscript   == TomTrue;
                bool subscript     = probe.Font.Subscript     == TomTrue;
                bool strikethrough = probe.Font.StrikeThrough == TomTrue;
                // Phase 7 audit fix: previously only Bold/Italic/Underline/
                // Superscript/Subscript were read back here at all --
                // Strikethrough/color/highlight/font face/size were silently
                // dropped on every save, even for content imported from a
                // real DOCX that had them (DocxImporter.cs populates these
                // Dom.Run fields). ForeColor/BackColor equal to tomAutoColor
                // (no explicit color set) round-trip to null, matching how
                // LoadPage/LoadPages write them; font face/size equal to
                // this control's own captured default (see _defaultFontFace/
                // _defaultFontSize) also round-trip to null rather than
                // stamping every plain run with an explicit "Segoe UI 11pt"
                // that was never really set by the user.
                int    readForeColorRef = (int)probe.Font.ForeColor;
                int    readBackColorRef = (int)probe.Font.BackColor;
                int?   colour    = readForeColorRef == _defaultForeColorRef ? null : ColorRefToRgb(readForeColorRef);
                int?   highlight = readBackColorRef == _defaultBackColorRef ? null : ColorRefToRgb(readBackColorRef);
                string readFace  = (string)probe.Font.Name;
                float  readSize  = (float)probe.Font.Size;
                string? fontFace = readFace == _defaultFontFace ? null : readFace;
                int?    fontSize = readSize == _defaultFontSize ? null : (int)Math.Round(readSize * 2f);
                string? colourHex    = colour.HasValue    ? RgbToHex(colour.Value)    : null;
                string? highlightHex = highlight.HasValue ? RgbToHex(highlight.Value) : null;
                int     readLcid = (int)probe.Font.LanguageID;
                string? lang     = LcidToLang(readLcid, _defaultLcid);
                var segText      = paraText.Substring(segStart - paraStart, segEnd - segStart);

                var last = runs.Count > 0 ? runs[^1] : null;
                if (last is not null && last.Bold == bold && last.Italic == italic && last.Underline == underline
                    && last.Superscript == superscript && last.Subscript == subscript
                    && last.Strikethrough == strikethrough && last.Colour == colourHex
                    && last.Highlight == highlightHex && last.FontFace == fontFace && last.FontSize == fontSize
                    && last.Lang == lang)
                {
                    // Continuing the same coalesced run -- NOT a new
                    // footnote-marker run, so the queue isn't touched again;
                    // `with` naturally carries over whatever NoteRef (if
                    // any) was already assigned when this run started.
                    runs[^1] = last with { Text = last.Text + segText };
                }
                else
                {
                    // A superscripted run is matched, in order, against the
                    // note-ref queue (see the class-level comment above
                    // _insertedNoteRefs for the DOM convention this relies
                    // on and its known limitation). Non-superscript runs and
                    // superscript runs once the queue is exhausted get
                    // NoteRef=null, i.e. plain formatting.
                    string? noteRef = superscript && noteRefQueue.Count > 0 ? noteRefQueue.Dequeue() : null;
                    runs.Add(new Dom.Run
                    {
                        Text = segText, Bold = bold, Italic = italic, Underline = underline,
                        Superscript = superscript, Subscript = subscript, NoteRef = noteRef,
                        Strikethrough = strikethrough, Colour = colourHex, Highlight = highlightHex,
                        FontFace = fontFace, FontSize = fontSize, Lang = lang,
                    });
                }

                segStart = segEnd;
            }

            return runs.Count > 0 ? runs : new List<Dom.Run> { new() { Text = paraText } };
        }
        catch
        {
            // Fallback: whole-paragraph uniform formatting (Phase 1 behavior).
            dynamic paraRange = textDoc.Range(paraStart, paraEnd);
            int bold          = paraRange.Font.Bold;
            int italic        = paraRange.Font.Italic;
            int underline     = paraRange.Font.Underline;
            int strikethrough = paraRange.Font.StrikeThrough;
            int  readForeColorRef = (int)paraRange.Font.ForeColor;
            int  readBackColorRef = (int)paraRange.Font.BackColor;
            int? colour    = readForeColorRef == _defaultForeColorRef ? null : ColorRefToRgb(readForeColorRef);
            int? highlight = readBackColorRef == _defaultBackColorRef ? null : ColorRefToRgb(readBackColorRef);
            string readFace = (string)paraRange.Font.Name;
            float  readSize = (float)paraRange.Font.Size;
            int    readLcid = (int)paraRange.Font.LanguageID;
            return new List<Dom.Run>
            {
                new()
                {
                    Text      = paraText,
                    Bold      = bold      == TomTrue,
                    Italic    = italic    == TomTrue,
                    Underline = underline == TomTrue,
                    Strikethrough = strikethrough == TomTrue,
                    Colour    = colour.HasValue    ? RgbToHex(colour.Value)    : null,
                    Highlight = highlight.HasValue ? RgbToHex(highlight.Value) : null,
                    FontFace  = readFace == _defaultFontFace ? null : readFace,
                    FontSize  = readSize == _defaultFontSize ? null : (int)Math.Round(readSize * 2f),
                    Lang      = LcidToLang(readLcid, _defaultLcid),
                },
            };
        }
    }
}
