using System.Windows;
using System.Windows.Automation;
using System.Windows.Automation.Provider;
using System.Windows.Automation.Text;
using ScanMaster.RichEditSpike.Interop;

namespace ScanMaster.RichEditSpike.Uia;

/// <summary>
/// Stub ITextRangeProvider for the Phase-0 spike -- always represents "the
/// whole document," no real unit-based navigation. The only member that
/// matters for this spike is <see cref="GetAttributeValue"/>: if an AT
/// client (or Accessibility Insights) queries StyleNameAttribute on this
/// range and gets back "SpikeStyle" instead of "not supported," that proves
/// a custom server-side provider CAN answer that attribute -- the thing
/// WPF's built-in RichTextBoxAutomationPeer cannot do (see plan Context).
/// Every other member here is the minimum needed to not throw when walked;
/// real unit/selection/comparison semantics are Phase 3's job, backed by
/// real TOM2 ITextRange2 navigation instead of whole-document text.
/// </summary>
internal sealed class SpikeTextRangeProvider : ITextRangeProvider
{
    private readonly IntPtr _hwnd;
    private readonly Action<string> _log;

    public SpikeTextRangeProvider(IntPtr hwnd, Action<string> log)
    {
        _hwnd = hwnd;
        _log = log;
    }

    public ITextRangeProvider Clone() => new SpikeTextRangeProvider(_hwnd, _log);

    public bool Compare(ITextRangeProvider range) => ReferenceEquals(this, range);

    public int CompareEndpoints(TextPatternRangeEndpoint endpoint, ITextRangeProvider targetRange,
        TextPatternRangeEndpoint targetEndpoint) => 0;

    public void ExpandToEnclosingUnit(TextUnit unit) { }

    public ITextRangeProvider? FindAttribute(int attributeId, object value, bool backward) => null;

    public ITextRangeProvider? FindText(string text, bool backward, bool ignoreCase) => null;

    // UIA_StyleNameAttributeId = 40034. Not exposed as a named field on the
    // managed TextPatternIdentifiers class (confirmed while building this
    // spike -- only the more common attributes like FontNameAttribute have
    // named wrappers), so the raw native attribute ID is used directly. The
    // real Phase 3 implementation should double check this against the
    // Windows SDK's UIAutomationClient.h if the managed surface changes.
    private const int UIA_StyleNameAttributeId = 40034;

    public object GetAttributeValue(int attributeId)
    {
        _log($"GetAttributeValue({attributeId}) called by AT client " +
             $"(UIA_StyleNameAttributeId={UIA_StyleNameAttributeId}).");

        if (attributeId == UIA_StyleNameAttributeId)
        {
            _log("Returning hardcoded StyleName \"SpikeStyle\" -- Check 5 payoff. " +
                 "If NVDA/Inspect shows this, custom StyleName exposure via a server-side " +
                 "provider is confirmed feasible.");
            return "SpikeStyle";
        }
        return AutomationElementIdentifiers.NotSupported;
    }

    public double[] GetBoundingRectangles() => Array.Empty<double>();

    public IRawElementProviderSimple? GetEnclosingElement() => null;

    public string GetText(int maxLength)
    {
        var len = NativeMethods.GetWindowTextLength(_hwnd);
        var sb = new System.Text.StringBuilder(len + 1);
        NativeMethods.GetWindowText(_hwnd, sb, sb.Capacity);
        var text = sb.ToString();
        return maxLength >= 0 && text.Length > maxLength ? text[..maxLength] : text;
    }

    public int Move(TextUnit unit, int count) => 0;

    public int MoveEndpointByUnit(TextPatternRangeEndpoint endpoint, TextUnit unit, int count) => 0;

    public void MoveEndpointByRange(TextPatternRangeEndpoint endpoint, ITextRangeProvider targetRange,
        TextPatternRangeEndpoint targetEndpoint) { }

    public void Select() { }

    public void AddToSelection() { }

    public void RemoveFromSelection() { }

    public void ScrollIntoView(bool alignToTop) { }

    public IRawElementProviderSimple[]? GetChildren() => Array.Empty<IRawElementProviderSimple>();
}
