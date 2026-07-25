// Phase 8e: the real per-embedded-image UIA element, created on demand
// (same "cheap, position-based, created per-query" pattern
// ScanMasterParagraphElementProvider/ScanMasterTextRangeProvider already
// use) by ScanMasterTextRangeProvider.GetChildren() -- the actual
// mechanism NVDA uses to discover embedded pictures within a text range
// during Say-All/browse-mode reading, confirmed against NVDA's own
// source (UIATextInfo._getTextWithFieldsForUIARange calls exactly
// ITextRangeProvider.GetChildren() to find embedded objects). That
// method was a hard stub returning an empty array before this, which is
// the direct, confirmed reason images were never announced at all --
// not a missing Name on the object, a missing CHILD ELEMENT for NVDA to
// ever ask a Name of in the first place.
using System.Windows;
using System.Windows.Automation;
using System.Windows.Automation.Provider;

namespace ScanMaster.App.Editor.RichEdit.Uia;

internal sealed class ScanMasterImageElementProvider : IRawElementProviderSimple, IRawElementProviderFragment
{
    private readonly ScanMasterRichEditBox _owner;
    private readonly ScanMasterUiaRootProvider _root;
    private readonly int _position;
    private readonly string _name;

    public ScanMasterImageElementProvider(ScanMasterRichEditBox owner, ScanMasterUiaRootProvider root,
        int position, string? altText)
    {
        _owner = owner;
        _root = root;
        _position = position;
        // A missing/blank alt text still gets announced as "graphic" via
        // ControlType.Image alone (NVDA's own default for an unnamed
        // image control) -- a plain "Image" name here is just a slightly
        // more informative fallback than leaving Name empty.
        _name = string.IsNullOrWhiteSpace(altText) ? "Image" : altText!;
    }

    // ---- IRawElementProviderSimple ----

    public ProviderOptions ProviderOptions => ProviderOptions.ServerSideProvider;

    public object? GetPatternProvider(int patternId) => null;

    public object? GetPropertyValue(int propertyId)
    {
        if (propertyId == AutomationElementIdentifiers.ControlTypeProperty.Id) return ControlType.Image.Id;
        if (propertyId == AutomationElementIdentifiers.IsControlElementProperty.Id) return true;
        if (propertyId == AutomationElementIdentifiers.IsContentElementProperty.Id) return true;
        if (propertyId == AutomationElementIdentifiers.NameProperty.Id) return _name;
        return null;
    }

    public IRawElementProviderSimple? HostRawElementProvider => null;

    // ---- IRawElementProviderFragment ----

    // Approximation: reports the whole control's rect, same documented
    // approximation ScanMasterParagraphElementProvider/ScanMasterUiaRootProvider
    // already use -- real per-glyph/per-object bounding rects aren't
    // needed for the stated goal (announcing that an image exists, with
    // its alt text).
    public Rect BoundingRectangle => _root.BoundingRectangle;

    public IRawElementProviderFragmentRoot FragmentRoot => _root;

    public object[]? GetChildren() => null;

    public IRawElementProviderSimple[]? GetEmbeddedFragmentRoots() => null;

    public int[]? GetRuntimeId() =>
        new[] { AutomationInteropProvider.AppendRuntimeId, _position };

    public IRawElementProviderFragment? Navigate(NavigateDirection direction) =>
        direction == NavigateDirection.Parent ? _root : null;

    public void SetFocus() { }
}
