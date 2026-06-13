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
        if (!string.IsNullOrWhiteSpace(dynamic)) return dynamic!;
        return base.GetNameCore();
    }

    // Status bars are not keyboard-interactive content; report them as content
    // so review cursors and the status-bar command can still reach them.
    protected override bool IsControlElementCore() => true;
}
