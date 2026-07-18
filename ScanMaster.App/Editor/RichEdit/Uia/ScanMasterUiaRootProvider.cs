// Phase 3: the real (non-spike) server-side UIA provider for
// ScanMasterRichEditBox. Carried forward from ScanMaster.RichEditSpike's
// SpikeTextProvider (Phase 0, verified interactively with Accessibility
// Insights that a provider registered this way overrides the OS's generic
// Win32 RichEdit proxy), but backed by real TOM navigation instead of a
// single hardcoded style -- see ScanMasterTextRangeProvider for the actual
// text-range implementation.
//
// Root element stays flat for GetChildren()/Navigate() (still returns null
// -- no sibling/child enumeration yet, see ScanMasterParagraphElementProvider's
// own header comment for why that's fine for Phase 8a's narrow scope). BUT
// ScanMasterTextRangeProvider.GetEnclosingElement() no longer returns THIS
// root unconditionally -- it now resolves a real per-paragraph
// ScanMasterParagraphElementProvider on demand (Phase 8a), which is what
// actually backs UIA_HeadingLevelPropertyId (30173, an ELEMENT property,
// confirmed against Microsoft's own "Automation Element Property
// Identifiers" page -- unlike UIA_StyleNameAttributeId, a TEXT-RANGE
// attribute this root element's ITextProvider already answered directly).
// Real sibling/child Navigate() support (for NVDA's Elements List / object
// navigation, not just inline reading) is Phase 8c/8d/8e territory once
// list/table/image grouping exists to navigate through.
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

    // Real root-cause fix for this session's NVDA freeze/reading-failure
    // incident: NVDA calls provider methods from its own background UIA
    // worker thread, not ScanMaster's WPF UI/STA thread that actually owns
    // _hwnd and its TOM COM apartment. Any method here that touches
    // _owner's `dynamic`/TOM state (obtained via SendMessage(EM_GETOLEINTERFACE)
    // -- a raw, apartment-bound COM pointer) or other UI-thread-owned WPF/
    // Win32 state now marshals onto the owning Dispatcher thread first --
    // see ScanMasterTextRangeProvider's matching header comment for the
    // full evidence trail (a COM "Catastrophic failure" inside
    // UIAHandler.getNearestWindowHandle, walking this exact fragment tree).
    private T OnUiThread<T>(Func<T> func) =>
        _owner.Dispatcher.CheckAccess() ? func() : _owner.Dispatcher.Invoke(func);

    public IRawElementProviderSimple? HostRawElementProvider =>
        OnUiThread(() => AutomationInteropProvider.HostProviderFromHandle(_hwnd));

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

    public void SetFocus() => OnUiThread(() => NativeMethods.SetFocus(_hwnd));

    // ---- IRawElementProviderFragmentRoot ----

    public IRawElementProviderFragment? ElementProviderFromPoint(double x, double y) => this;

    public IRawElementProviderFragment? GetFocus() => this;

    // ---- ITextProvider ----

    public ITextRangeProvider[] GetSelection() => OnUiThread(() =>
    {
        var (start, end) = _owner.DebugGetSelection();
        return new ITextRangeProvider[] { new ScanMasterTextRangeProvider(_owner, this, start, end) };
    });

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
        OnUiThread(() => (ITextRangeProvider)new ScanMasterTextRangeProvider(_owner, this, 0, _owner.GetDocumentLengthForUia()));

    public SupportedTextSelection SupportedTextSelection => SupportedTextSelection.Single;
}

internal static class NativeMethods2
{
    [System.Runtime.InteropServices.DllImport("user32.dll")]
    public static extern bool GetWindowRect(IntPtr hwnd, out RECT rect);

    [System.Runtime.InteropServices.StructLayout(System.Runtime.InteropServices.LayoutKind.Sequential)]
    public struct RECT { public int Left, Top, Right, Bottom; }
}
