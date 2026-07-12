// Phase 3: the real (non-spike) server-side UIA provider for
// ScanMasterRichEditBox. Carried forward from ScanMaster.RichEditSpike's
// SpikeTextProvider (Phase 0, verified interactively with Accessibility
// Insights that a provider registered this way overrides the OS's generic
// Win32 RichEdit proxy), but backed by real TOM navigation instead of a
// single hardcoded style -- see ScanMasterTextRangeProvider for the actual
// text-range implementation.
//
// Deliberately flat: this exposes one document-level element with
// ITextProvider, not a tree of per-paragraph elements. That's enough for
// UIA_StyleNameAttributeId (a TEXT-RANGE attribute, read via
// ITextRangeProvider.GetAttributeValue -- the actual motivating goal of this
// whole rewrite, see the plan's Context section) but NOT enough for
// UIA_HeadingLevelPropertyId, which turned out to be an ELEMENT PROPERTY
// (30173, confirmed against Microsoft's own "Automation Element Property
// Identifiers" page this session), not a text attribute -- exposing it
// correctly would need each heading paragraph to be its own navigable
// IRawElementProviderFragment child, a materially bigger increment than
// StyleName, and is deliberately deferred as a flagged follow-up rather than
// attempted here.
using System.Windows;
using System.Windows.Automation;
using System.Windows.Automation.Provider;
using ScanMaster.App.Editor.RichEdit.Interop;

namespace ScanMaster.App.Editor.RichEdit.Uia;

internal sealed class ScanMasterUiaRootProvider :
    IRawElementProviderSimple, IRawElementProviderFragment, IRawElementProviderFragmentRoot, ITextProvider
{
    private readonly ScanMasterRichEditBox _owner;
    private readonly IntPtr _hwnd;

    public ScanMasterUiaRootProvider(ScanMasterRichEditBox owner, IntPtr hwnd)
    {
        _owner = owner;
        _hwnd = hwnd;
    }

    // ---- IRawElementProviderSimple ----

    public ProviderOptions ProviderOptions => ProviderOptions.ServerSideProvider;

    public object? GetPatternProvider(int patternId) =>
        patternId == TextPatternIdentifiers.Pattern.Id ? this : null;

    public object? GetPropertyValue(int propertyId)
    {
        if (propertyId == AutomationElementIdentifiers.ControlTypeProperty.Id) return ControlType.Document.Id;
        if (propertyId == AutomationElementIdentifiers.IsControlElementProperty.Id) return true;
        if (propertyId == AutomationElementIdentifiers.IsContentElementProperty.Id) return true;
        if (propertyId == AutomationElementIdentifiers.NameProperty.Id) return "Document";
        if (propertyId == AutomationElementIdentifiers.IsTextPatternAvailableProperty.Id) return true;
        if (propertyId == AutomationElementIdentifiers.IsKeyboardFocusableProperty.Id) return true;
        if (propertyId == AutomationElementIdentifiers.HasKeyboardFocusProperty.Id)
            return NativeMethods.GetFocus() == _hwnd;
        return null;
    }

    public IRawElementProviderSimple? HostRawElementProvider =>
        AutomationInteropProvider.HostProviderFromHandle(_hwnd);

    // ---- IRawElementProviderFragment ----

    public Rect BoundingRectangle
    {
        get
        {
            NativeMethods2.GetWindowRect(_hwnd, out var r);
            return new Rect(r.Left, r.Top, Math.Max(0, r.Right - r.Left), Math.Max(0, r.Bottom - r.Top));
        }
    }

    public IRawElementProviderFragmentRoot FragmentRoot => this;

    // No per-paragraph child elements (see class comment) -- a flat
    // document, same limitation as HeadingLevel's element-property gap.
    public object[]? GetChildren() => null;

    public IRawElementProviderSimple[]? GetEmbeddedFragmentRoots() => null;

    public int[]? GetRuntimeId() => null; // let the framework assign one from the hwnd

    public IRawElementProviderFragment? Navigate(NavigateDirection direction) => null;

    public void SetFocus() => NativeMethods.SetFocus(_hwnd);

    // ---- IRawElementProviderFragmentRoot ----

    public IRawElementProviderFragment? ElementProviderFromPoint(double x, double y) => this;

    public IRawElementProviderFragment? GetFocus() => this;

    // ---- ITextProvider ----

    public ITextRangeProvider[] GetSelection()
    {
        var (start, end) = _owner.DebugGetSelection();
        return new ITextRangeProvider[] { new ScanMasterTextRangeProvider(_owner, this, start, end) };
    }

    // Approximation: the whole document is reported as "visible" rather
    // than doing real viewport hit-testing -- flagged, not a full
    // implementation. NVDA/Narrator's most common operations (caret
    // tracking, Say-All, style/heading announcements) don't depend on this
    // being scroll-accurate.
    public ITextRangeProvider[] GetVisibleRanges() => new[] { DocumentRange };

    public ITextRangeProvider? RangeFromChild(IRawElementProviderSimple childElement) => DocumentRange;

    // Approximation: real point-to-text-offset hit-testing isn't
    // implemented (would need TOM's EM_CHARFROMPOS or similar) -- flagged.
    public ITextRangeProvider? RangeFromPoint(Point screenLocation) => DocumentRange;

    public ITextRangeProvider DocumentRange =>
        new ScanMasterTextRangeProvider(_owner, this, 0, _owner.GetDocumentLengthForUia());

    public SupportedTextSelection SupportedTextSelection => SupportedTextSelection.Single;
}

internal static class NativeMethods2
{
    [System.Runtime.InteropServices.DllImport("user32.dll")]
    public static extern bool GetWindowRect(IntPtr hwnd, out RECT rect);

    [System.Runtime.InteropServices.StructLayout(System.Runtime.InteropServices.LayoutKind.Sequential)]
    public struct RECT { public int Left, Top, Right, Bottom; }
}
