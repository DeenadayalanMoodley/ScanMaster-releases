using System.Windows;
using System.Windows.Automation;
using System.Windows.Automation.Provider;
using System.Windows.Automation.Text;
using ScanMaster.RichEditSpike.Interop;

namespace ScanMaster.RichEditSpike.Uia;

/// <summary>
/// Minimal server-side UIA provider for the Phase-0 spike. Only enough is
/// implemented to prove two things (Check 5):
///   1. Registering this via AutomationInteropProvider.ReturnRawElementProvider
///      in RichEditHwndHost.WndProc actually takes effect -- i.e. it
///      overrides whatever the OS's generic Win32 RichEdit proxy would have
///      returned, confirmed externally with Inspect.exe / Accessibility
///      Insights (this program cannot see that itself -- see README.md).
///   2. GetAttributeValue can return a custom StyleName -- the actual point
///      of the whole exercise. This spike hardcodes "SpikeStyle" for a
///      fixed range rather than reading anything real from RichEdit; the
///      real Phase 3 implementation reads app-tracked per-paragraph style
///      metadata instead.
///
/// Everything else on ITextRangeProvider is stubbed with the minimum needed
/// to not throw when an AT client (or Inspect.exe) walks the tree -- NOT a
/// complete implementation. That's Phase 3's job.
/// </summary>
internal sealed class SpikeTextProvider :
    IRawElementProviderSimple, IRawElementProviderFragment, IRawElementProviderFragmentRoot, ITextProvider
{
    private readonly IntPtr _hwnd;
    private readonly Action<string> _log;

    public SpikeTextProvider(IntPtr hwnd, Action<string> log)
    {
        _hwnd = hwnd;
        _log = log;
    }

    // ---- IRawElementProviderSimple ----

    public ProviderOptions ProviderOptions => ProviderOptions.ServerSideProvider;

    public object? GetPatternProvider(int patternId)
    {
        _log($"GetPatternProvider({patternId}) called by AT client.");
        if (patternId == TextPatternIdentifiers.Pattern.Id)
            return this;
        return null;
    }

    public object? GetPropertyValue(int propertyId)
    {
        if (propertyId == AutomationElementIdentifiers.ControlTypeProperty.Id)
            return ControlType.Document.Id;
        if (propertyId == AutomationElementIdentifiers.IsControlElementProperty.Id)
            return true;
        if (propertyId == AutomationElementIdentifiers.IsContentElementProperty.Id)
            return true;
        if (propertyId == AutomationElementIdentifiers.NameProperty.Id)
            return "ScanMaster RichEdit Spike";
        if (propertyId == AutomationElementIdentifiers.IsTextPatternAvailableProperty.Id)
            return true;
        return null;
    }

    public IRawElementProviderSimple? HostRawElementProvider =>
        AutomationInteropProvider.HostProviderFromHandle(_hwnd);

    // ---- IRawElementProviderFragment ----

    public Rect BoundingRectangle
    {
        get
        {
            NativeMethodsForRect.GetWindowRect(_hwnd, out var r);
            return new Rect(r.Left, r.Top, r.Right - r.Left, r.Bottom - r.Top);
        }
    }

    public IRawElementProviderFragmentRoot FragmentRoot => this;

    public object[]? GetChildren() => null;

    public IRawElementProviderSimple[]? GetEmbeddedFragmentRoots() => null;

    public int[]? GetRuntimeId() => null; // let the framework assign one from the hwnd

    public IRawElementProviderFragment? Navigate(NavigateDirection direction) => null;

    public void SetFocus() { }

    // ---- IRawElementProviderFragmentRoot ----

    public IRawElementProviderFragment? ElementProviderFromPoint(double x, double y) => this;

    public IRawElementProviderFragment? GetFocus() => this;

    // ---- ITextProvider ----

    public ITextRangeProvider[] GetSelection() => new ITextRangeProvider[] { new SpikeTextRangeProvider(_hwnd, _log) };

    public ITextRangeProvider[] GetVisibleRanges() => new ITextRangeProvider[] { new SpikeTextRangeProvider(_hwnd, _log) };

    public ITextRangeProvider? RangeFromChild(IRawElementProviderSimple childElement) => new SpikeTextRangeProvider(_hwnd, _log);

    public ITextRangeProvider? RangeFromPoint(Point screenLocation) => new SpikeTextRangeProvider(_hwnd, _log);

    public ITextRangeProvider DocumentRange
    {
        get
        {
            _log("ITextProvider.DocumentRange requested.");
            return new SpikeTextRangeProvider(_hwnd, _log);
        }
    }

    public SupportedTextSelection SupportedTextSelection => SupportedTextSelection.Single;
}

internal static class NativeMethodsForRect
{
    [System.Runtime.InteropServices.DllImport("user32.dll")]
    public static extern bool GetWindowRect(IntPtr hwnd, out RECT rect);

    [System.Runtime.InteropServices.StructLayout(System.Runtime.InteropServices.LayoutKind.Sequential)]
    public struct RECT { public int Left, Top, Right, Bottom; }
}
