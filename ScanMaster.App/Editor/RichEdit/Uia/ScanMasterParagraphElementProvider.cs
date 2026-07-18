// Phase 8a: the first real per-paragraph UIA element, created on demand
// (not pre-built/cached for the whole document -- same "cheap, position-
// based, created per-query" pattern ScanMasterTextRangeProvider already
// uses) whenever ScanMasterTextRangeProvider.GetEnclosingElement() needs to
// answer for a specific paragraph instead of the flat document root.
//
// Scope for this pass is deliberately narrow: heading-level exposure via
// UIA_HeadingLevelPropertyId (30173, an ELEMENT property -- confirmed via
// Microsoft's "Automation Element Property Identifiers" page this session
// -- which is why ScanMasterUiaRootProvider's flat single-element design,
// sufficient for the text-range-level UIA_StyleNameAttributeId, was never
// enough for this). List/table-cell/image sub-classes of this same idea are
// Phase 8c/8d/8e follow-ups, not attempted here.
using System.Windows;
using System.Windows.Automation;
using System.Windows.Automation.Provider;

namespace ScanMaster.App.Editor.RichEdit.Uia;

internal sealed class ScanMasterParagraphElementProvider : IRawElementProviderSimple, IRawElementProviderFragment
{
    private readonly ScanMasterRichEditBox _owner;
    private readonly ScanMasterUiaRootProvider _root;
    private readonly int _paraStart;
    private readonly int _headingLevel; // 0 = not a heading
    private readonly string _styleName;

    // UIA_HeadingLevelPropertyId (30173) and the HeadingLevel enumeration's
    // numeric values (HeadingLevelNone=80050 .. HeadingLevel9=80059) --
    // verified against Microsoft's own "Automation Element Property
    // Identifiers" documentation this session, not guessed.
    private const int UiaHeadingLevelPropertyId = 30173;
    private const int UiaHeadingLevelNone = 80050;

    public ScanMasterParagraphElementProvider(ScanMasterRichEditBox owner, ScanMasterUiaRootProvider root,
        int paraStart, int headingLevel, string styleName)
    {
        _owner = owner;
        _root = root;
        _paraStart = paraStart;
        _headingLevel = headingLevel;
        _styleName = styleName;
    }

    // ---- IRawElementProviderSimple ----

    public ProviderOptions ProviderOptions => ProviderOptions.ServerSideProvider;

    public object? GetPatternProvider(int patternId) => null;

    public object? GetPropertyValue(int propertyId)
    {
        if (propertyId == AutomationElementIdentifiers.ControlTypeProperty.Id) return ControlType.Text.Id;
        if (propertyId == AutomationElementIdentifiers.IsControlElementProperty.Id) return true;
        if (propertyId == AutomationElementIdentifiers.IsContentElementProperty.Id) return true;
        if (propertyId == AutomationElementIdentifiers.NameProperty.Id) return _styleName;
        if (propertyId == UiaHeadingLevelPropertyId)
            return UiaHeadingLevelNone + _headingLevel; // None=80050, Level1=80051 .. Level9=80059
        return null;
    }

    public IRawElementProviderSimple? HostRawElementProvider => null;

    // ---- IRawElementProviderFragment ----

    // Approximation: reports the whole control's rect, same documented
    // approximation ScanMasterUiaRootProvider/ScanMasterTextRangeProvider
    // already use elsewhere -- real per-paragraph glyph rects aren't needed
    // for heading-level announcement, the stated goal of this pass.
    public Rect BoundingRectangle => _root.BoundingRectangle;

    public IRawElementProviderFragmentRoot FragmentRoot => _root;

    // No child enumeration yet -- this element is a leaf for Phase 8a's
    // narrow scope (heading-level exposure via GetEnclosingElement only).
    // Real sibling/child Navigate() support (needed for NVDA's Elements
    // List / object navigation, not just inline reading) is Phase 8c/8d
    // territory once list/table grouping exists to navigate through.
    public object[]? GetChildren() => null;

    public IRawElementProviderSimple[]? GetEmbeddedFragmentRoots() => null;

    public int[]? GetRuntimeId() =>
        new[] { AutomationInteropProvider.AppendRuntimeId, _paraStart };

    public IRawElementProviderFragment? Navigate(NavigateDirection direction) =>
        direction == NavigateDirection.Parent ? _root : null;

    public void SetFocus() { }
}
