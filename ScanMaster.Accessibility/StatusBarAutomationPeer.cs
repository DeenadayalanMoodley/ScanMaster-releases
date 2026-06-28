// Custom AutomationPeer for the application status bar.
//
// NVDA's "report status bar" command (NVDA+End) locates the status bar by
// taking the foreground window's last child and checking that its UIA control
// type is StatusBar.  A stock WPF StatusBar does not reliably advertise that
// control type, so NVDA cannot find it.  This peer forces the control type to
// StatusBar and exposes the composed live status text as its Name.

using System;
using System.Windows;
using System.Windows.Automation.Peers;

namespace ScanMaster.Accessibility;

public class StatusBarAutomationPeer : FrameworkElementAutomationPeer
{
    private readonly Func<string>? _nameProvider;
    private string _lastReported = string.Empty;

    public StatusBarAutomationPeer(FrameworkElement owner, Func<string>? nameProvider = null)
        : base(owner)
    {
        _nameProvider = nameProvider;
    }

    protected override AutomationControlType GetAutomationControlTypeCore()
        => AutomationControlType.StatusBar;

    protected override string GetClassNameCore() => "StatusBar";

    protected override string GetNameCore()
    {
        var dynamic = _nameProvider?.Invoke();
        if (!string.IsNullOrWhiteSpace(dynamic))
        {
            _lastReported = dynamic!;
            return dynamic!;
        }
        return base.GetNameCore();
    }

    // Status bars are not keyboard-interactive content; report them as content
    // so review cursors and the status-bar command can still reach them.
    protected override bool IsControlElementCore() => true;

    /// <summary>Notifies UIA listeners that the status text has changed so
    /// NVDA+End / VoiceOver report-status pick up the new composed line.
    /// Called whenever any of the underlying TextBlocks change.</summary>
    public void RaiseStatusUpdated()
    {
        var current = _nameProvider?.Invoke() ?? string.Empty;
        if (string.Equals(current, _lastReported, System.StringComparison.Ordinal)) return;
        RaisePropertyChangedEvent(
            System.Windows.Automation.AutomationElementIdentifiers.NameProperty,
            _lastReported, current);
        _lastReported = current;
    }

    /// <summary>Re-asserts the status bar's presence in the UIA tree by
    /// raising a structure-changed (logical-children-invalidated) event.
    /// NVDA+End locates the status bar by walking the foreground window's
    /// last child; after a document loads the editor's
    /// <c>RichTextBoxAutomationPeer</c> can take precedence in NVDA's
    /// traversal cache, leaving the status bar unreachable until the next
    /// structure change. Call this after any layout pass that alters the
    /// main window tree (document open, tab switch, layout reset).</summary>
    public void RaiseStructureRefresh()
    {
        // Bumping the Name property is the cheapest cross-UIA-client way to
        // force NVDA to refresh its cached element pointer. We pair it with
        // a layout-invalidated event so the AccessibleObject tree is rebuilt.
        var current = _nameProvider?.Invoke() ?? string.Empty;
        RaisePropertyChangedEvent(
            System.Windows.Automation.AutomationElementIdentifiers.NameProperty,
            "", current);
        _lastReported = current;
        RaiseAutomationEvent(AutomationEvents.StructureChanged);
    }
}
