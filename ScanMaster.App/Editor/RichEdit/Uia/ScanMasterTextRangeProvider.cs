// Phase 3: real ITextRangeProvider backed by TOM2 character-position
// navigation (via ScanMasterRichEditBox's internal dynamic TOM access --
// same `dynamic`/IDispatch approach used throughout this control, for the
// same reason documented in ScanMasterRichEditBox.cs's header comment).
// Tracks a range as a pair of plain character offsets rather than holding a
// live TOM Range/ITextRange2 object, so a range survives being cloned/
// compared/stored by an AT client without depending on COM object lifetime.
using System.Windows;
using System.Windows.Automation;
using System.Windows.Automation.Provider;
using System.Windows.Automation.Text;

namespace ScanMaster.App.Editor.RichEdit.Uia;

internal sealed class ScanMasterTextRangeProvider : ITextRangeProvider
{
    private readonly ScanMasterRichEditBox _owner;
    private readonly ScanMasterUiaRootProvider _root;
    private int _start;
    private int _end;

    public ScanMasterTextRangeProvider(ScanMasterRichEditBox owner, ScanMasterUiaRootProvider root, int start, int end)
    {
        _owner = owner;
        _root = root;
        _start = Math.Min(start, end);
        _end = Math.Max(start, end);
    }

    // TOM unit constants (tomConstants, tom.h) -- verified against Wine's
    // tom.idl this session (a real reimplementation of the same COM
    // contract; Microsoft's own docs list the symbol names but not their
    // numeric values): tomCharacter=1, tomWord=2, tomParagraph=4,
    // tomCharFormat=13. tomLine/tomSentence exist but aren't mapped here --
    // WPF's TextUnit.Line falls back to Paragraph (RichEdit "lines" are
    // wrapped-display lines, not a stable unit worth exposing yet).
    private const int TomCharacter = 1;
    private const int TomWord      = 2;
    private const int TomParagraph = 4;
    private const int TomStory     = 6;

    // UIA_StyleNameAttributeId. Verified against THREE independent sources
    // this session (Microsoft's own "Text Attribute Identifiers" doc page,
    // a mirrored Windows 10 SDK UIAutomationClient.h, and an independently
    // reconstructed AutoIt constants file) as 40033 -- correcting a real
    // mistake carried in the Phase 0 spike, which used 40034 (that's
    // actually UIA_StyleIdAttributeId, a different, integer-valued
    // attribute). Whatever Accessibility Insights showed during Phase 0's
    // interactive verification with the wrong ID, this is the value that's
    // actually documented to mean StyleName; using it here is a genuine
    // correction, not a guess.
    private const int UiaStyleNameAttributeId = 40033;

    // UIA_StyleIdAttributeId (40034) -- the OTHER attribute from the note
    // above, which turned out to be needed after all, for a completely
    // different reason: Phase 8a's first attempt exposed heading level via
    // UIA_HeadingLevelPropertyId (an ELEMENT property, via
    // GetEnclosingElement) and real NVDA testing confirmed that did NOT
    // work. Root-caused by fetching NVDA's actual source this session
    // (NVDAObjects/UIA/__init__.py's _getFormatFieldHeadings) rather than
    // trusting a search-engine summary a second time: NVDA derives
    // heading-level purely from this TEXT-RANGE attribute --
    // StyleId_Heading1 (70001) through StyleId_Heading9 (70009), verified
    // against Microsoft's own "Style Identifiers" doc page -- gated on the
    // user's "report headings" document-formatting setting, exactly
    // parallel to how StyleName is gated on "report style".
    private const int UiaStyleIdAttributeId = 40034;
    private const int StyleIdHeading1 = 70001;
    private const int StyleIdNormal = 70012;

    // UIA_AnnotationTypesAttributeId (40031) and AnnotationType_Footnote
    // (60010) -- verified against Microsoft's own "Text Attribute
    // Identifiers" and "Annotation Type Identifiers" doc pages this
    // session (Phase 4 NVDA sweep), not guessed. Used so NVDA announces a
    // footnote marker as "footnote 1" instead of just "superscript 1".
    private const int UiaAnnotationTypesAttributeId = 40031;
    private const int AnnotationTypeFootnote = 60010;

    private static int MapUnit(TextUnit unit) => unit switch
    {
        TextUnit.Character => TomCharacter,
        TextUnit.Format     => TomCharacter, // no run-boundary Move exposed here; approximated as Character
        TextUnit.Word       => TomWord,
        TextUnit.Line       => TomParagraph, // approximation -- see class header comment
        TextUnit.Paragraph  => TomParagraph,
        TextUnit.Page       => TomParagraph, // RichEdit has no page concept at all (confirmed this session); approximated as Paragraph
        TextUnit.Document   => TomStory,
        _                   => TomCharacter,
    };

    // Real root-cause fix for the NVDA freeze/reading-failure incident this
    // session (evidence: UIAHandler.getNearestWindowHandle hit a COM
    // "Catastrophic failure" on NVDA's own background UIA worker thread,
    // followed by a multi-second freeze-recovery). GetTextDocument() (in
    // ScanMasterRichEditBox) obtains the TOM ITextDocument COM interface via
    // SendMessage(EM_GETOLEINTERFACE) -- a raw COM pointer that is only
    // safe to call on the thread/apartment that owns the RichEdit hwnd
    // (ScanMaster's WPF UI/STA thread). Every method below used to call
    // straight into that `dynamic`/IDispatch access with zero thread
    // marshaling, but UIA server-side provider methods are called by the AT
    // client (NVDA) from ITS OWN thread, not ours -- using a raw
    // apartment-bound COM pointer cross-thread without marshaling is a
    // textbook cause of exactly this kind of catastrophic-failure/freeze.
    // Every method that touches TOM/`_owner`'s dynamic state now marshals
    // onto the owning Dispatcher thread first.
    private T OnUiThread<T>(Func<T> func) =>
        _owner.Dispatcher.CheckAccess() ? func() : _owner.Dispatcher.Invoke(func);

    private void OnUiThread(Action action)
    {
        if (_owner.Dispatcher.CheckAccess()) action();
        else _owner.Dispatcher.Invoke(action);
    }

    public ITextRangeProvider Clone() => new ScanMasterTextRangeProvider(_owner, _root, _start, _end);

    public bool Compare(ITextRangeProvider range) =>
        range is ScanMasterTextRangeProvider other && other._start == _start && other._end == _end;

    public int CompareEndpoints(TextPatternRangeEndpoint endpoint, ITextRangeProvider targetRange,
        TextPatternRangeEndpoint targetEndpoint)
    {
        if (targetRange is not ScanMasterTextRangeProvider other) return 0;
        int a = endpoint == TextPatternRangeEndpoint.Start ? _start : _end;
        int b = targetEndpoint == TextPatternRangeEndpoint.Start ? other._start : other._end;
        return a.CompareTo(b);
    }

    public void ExpandToEnclosingUnit(TextUnit unit) => OnUiThread(() =>
    {
        dynamic textDoc = _owner.GetTextDocumentForUia();
        dynamic range = textDoc.Range(_start, _end);
        range.Expand(MapUnit(unit)); // Expand's [out,retval] delta becomes the dynamic call's return value -- discarded, not needed
        _start = (int)range.Start;
        _end = (int)range.End;
    });

    // Not implemented -- attribute-based search would need to walk every
    // TOM character-format boundary in the document comparing against an
    // arbitrary attribute/value pair. Flagged, not attempted this pass;
    // NVDA's core navigation (arrow keys, Say-All, style announcements)
    // doesn't call FindAttribute.
    public ITextRangeProvider? FindAttribute(int attributeId, object value, bool backward) => null;

    // Approximation: searches from this range's start using the same
    // Regex-based FindNext ScanMasterRichEditBox.FindNext already uses for
    // the app's own Find/Replace dialog, then verifies the match falls
    // within this range's own bounds -- a real implementation would scope
    // the search itself, and backward search isn't implemented at all
    // (falls through to a forward search). Flagged, not a full
    // implementation.
    public ITextRangeProvider? FindText(string text, bool backward, bool ignoreCase) => OnUiThread(() =>
    {
        var match = _owner.FindNext(text, matchCase: !ignoreCase, wholeWord: false, useRegex: false,
            fromPosition: _start, wrapAround: false);
        if (match is null || match.Value.Start < _start || match.Value.End > _end) return null;
        return (ITextRangeProvider?)new ScanMasterTextRangeProvider(_owner, _root, match.Value.Start, match.Value.End);
    });

    // Real root-cause fix (verified against NVDA's own source AND against
    // dotnet/wpf's own TextPatternIdentifiers.cs this session): every
    // attribute below MUST report TextPatternIdentifiers.MixedAttributeValue
    // when it varies across [_start, _end), not just answer using the value
    // at _start. NVDA's very first formatted-read call queries the attribute
    // over the WHOLE DOCUMENT range; if that doesn't come back "mixed",
    // NVDA never subdivides to discover per-paragraph boundaries at all --
    // this is very likely why StyleName announcement was already broken
    // before this session, and why the first UIA_StyleIdAttributeId
    // (heading) attempt didn't work either. See GetHeadingLevelForUia's own
    // header comment in ScanMasterRichEditBox.cs for the full story.
    public object GetAttributeValue(int attributeId) => OnUiThread(() =>
    {
        if (attributeId == UiaStyleNameAttributeId)
            return _owner.GetStyleNameForUiaRange(_start, _end) ?? (object)TextPatternIdentifiers.MixedAttributeValue;
        if (attributeId == UiaAnnotationTypesAttributeId)
            return _owner.IsRangeSuperscriptForUia(_start, _end)
                ? new int[] { AnnotationTypeFootnote }
                : Array.Empty<int>();
        if (attributeId == UiaStyleIdAttributeId)
        {
            int? headingLevel = _owner.GetHeadingLevelForUia(_start, _end);
            if (headingLevel is null) return TextPatternIdentifiers.MixedAttributeValue;
            return headingLevel > 0 ? StyleIdHeading1 + (headingLevel.Value - 1) : StyleIdNormal;
        }
        if (attributeId == TextPatternIdentifiers.CultureAttribute.Id)
        {
            int? lcid = _owner.GetLcidForUia(_start, _end);
            return lcid is null ? TextPatternIdentifiers.MixedAttributeValue : lcid.Value;
        }
        return AutomationElementIdentifiers.NotSupported;
    });

    // Approximation: returns the whole control's bounding rectangle rather
    // than the actual glyph-level rectangles for this specific range (would
    // need TOM's GetPoint/character-position-to-screen-coordinate mapping).
    // Flagged -- NVDA's focus-highlight/magnifier-follow features would be
    // imprecise with this, but core reading/navigation doesn't depend on it.
    public double[] GetBoundingRectangles()
    {
        var r = _root.BoundingRectangle;
        return new[] { r.X, r.Y, r.Width, r.Height };
    }

    // Phase 8a: previously always returned the flat document root, which is
    // why UIA_HeadingLevelPropertyId (an ELEMENT property, unlike the
    // text-range-level StyleName attribute) never had anywhere real to be
    // read from. Confirmed via real NVDA-source research this session
    // (UIATextInfo.getTextWithFields) that NVDA's browse-mode/Say-All text
    // walker calls exactly this method per attribute-uniform text chunk to
    // find the owning element and read ControlType/HeadingLevel off it --
    // so this is the single highest-leverage fix for heading announcement.
    public IRawElementProviderSimple? GetEnclosingElement() => OnUiThread(() =>
    {
        var (paraStart, _, headingLevel, styleName) = _owner.GetEnclosingParagraphInfoForUia(_start);
        return (IRawElementProviderSimple?)new ScanMasterParagraphElementProvider(_owner, _root, paraStart, headingLevel, styleName);
    });

    public string GetText(int maxLength) => OnUiThread(() =>
    {
        dynamic textDoc = _owner.GetTextDocumentForUia();
        dynamic range = textDoc.Range(_start, _end);
        string text = range.Text ?? "";
        return maxLength >= 0 && text.Length > maxLength ? text[..maxLength] : text;
    });

    public int Move(TextUnit unit, int count) => OnUiThread(() =>
    {
        if (count == 0) return 0;
        dynamic textDoc = _owner.GetTextDocumentForUia();
        dynamic range = textDoc.Range(_start, _start);
        int moved = range.Move(MapUnit(unit), count);
        _start = (int)range.Start;
        _end = _start;
        return moved;
    });

    public int MoveEndpointByUnit(TextPatternRangeEndpoint endpoint, TextUnit unit, int count) => OnUiThread(() =>
    {
        if (count == 0) return 0;
        dynamic textDoc = _owner.GetTextDocumentForUia();
        int pos = endpoint == TextPatternRangeEndpoint.Start ? _start : _end;
        dynamic range = textDoc.Range(pos, pos);
        int moved = range.Move(MapUnit(unit), count);
        int newPos = (int)range.Start;

        if (endpoint == TextPatternRangeEndpoint.Start)
        {
            _start = newPos;
            if (_start > _end) _end = _start;
        }
        else
        {
            _end = newPos;
            if (_end < _start) _start = _end;
        }
        return moved;
    });

    public void MoveEndpointByRange(TextPatternRangeEndpoint endpoint, ITextRangeProvider targetRange,
        TextPatternRangeEndpoint targetEndpoint)
    {
        if (targetRange is not ScanMasterTextRangeProvider other) return;
        int newPos = targetEndpoint == TextPatternRangeEndpoint.Start ? other._start : other._end;

        if (endpoint == TextPatternRangeEndpoint.Start)
        {
            _start = newPos;
            if (_start > _end) _end = _start;
        }
        else
        {
            _end = newPos;
            if (_end < _start) _start = _end;
        }
    }

    public void Select() => OnUiThread(() => _owner.Select(_start, _end));

    // RichEdit only supports a single selection (SupportedTextSelection.Single,
    // matching ScanMasterUiaRootProvider.SupportedTextSelection), so per the
    // UIA spec these should throw rather than silently no-op.
    public void AddToSelection() => throw new InvalidOperationException("Multiple selection is not supported.");
    public void RemoveFromSelection() => throw new InvalidOperationException("Multiple selection is not supported.");

    // Not implemented -- scrolling to an arbitrary range without also
    // moving the real selection isn't available from this control's
    // current primitives (EM_SCROLLCARET only scrolls to the CURRENT
    // selection). Flagged rather than faked with a selection-moving
    // side effect an AT client wouldn't expect from a pure scroll request.
    public void ScrollIntoView(bool alignToTop) { }

    // The real, confirmed root-cause fix for images never being announced
    // by NVDA at all (this was a hard stub returning empty). Verified
    // against NVDA's own source this session (UIATextInfo's
    // _getTextWithFieldsForUIARange, which calls exactly
    // ITextRangeProvider.GetChildren() to discover embedded objects within
    // a text range during Say-All/browse-mode reading) -- not guessed.
    // Scans the range's own plain text for RichEdit's WCH_EMBEDDING
    // placeholder character (U+FFFC), reusing the already-built
    // insertion-order image lookup (ScanMasterRichEditBox.GetImageAt,
    // built for the context-menu "Describe Image" feature) rather than
    // adding a second bookkeeping mechanism.
    private const char EmbeddedObjectChar = '￼';

    public IRawElementProviderSimple[]? GetChildren() => OnUiThread(() =>
    {
        string text = _owner.GetTextRange(_start, _end);
        if (text.IndexOf(EmbeddedObjectChar) < 0) return Array.Empty<IRawElementProviderSimple>();

        var children = new List<IRawElementProviderSimple>();
        for (int i = 0; i < text.Length; i++)
        {
            if (text[i] != EmbeddedObjectChar) continue;
            int absolutePos = _start + i;
            if (_owner.GetImageAt(absolutePos) is { } img)
                children.Add(new ScanMasterImageElementProvider(_owner, _root, absolutePos, img.AltText));
        }
        return children.ToArray();
    });
}
