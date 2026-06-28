// A StatusBar that advertises the UIA StatusBar control type via a custom
// AutomationPeer, so NVDA's "report status bar" command (NVDA+End) can find it.
//
// See ScanMaster.Accessibility.StatusBarAutomationPeer for the rationale.

using System;
using System.Windows.Automation.Peers;

namespace ScanMaster.App.Controls;

public class AccessibleStatusBar : System.Windows.Controls.Primitives.StatusBar
{
    /// <summary>
    /// Optional callback returning the composed live status text. When set, the
    /// automation peer reports it as the status bar's UIA Name so NVDA+End reads
    /// the full current status.
    /// </summary>
    public Func<string>? StatusTextProvider { get; set; }

    private ScanMaster.Accessibility.StatusBarAutomationPeer? _peer;

    protected override AutomationPeer OnCreateAutomationPeer()
    {
        _peer = new ScanMaster.Accessibility.StatusBarAutomationPeer(this, StatusTextProvider);
        return _peer;
    }

    /// <summary>Tells UIA listeners (NVDA, JAWS, Narrator) that the composed
    /// status text has changed. Call this whenever any of the underlying
    /// TextBlocks have their Text reassigned. Without this, NVDA+End reads
    /// the cached value from the previous Name-property fetch.</summary>
    public void NotifyStatusChanged()
    {
        _peer?.RaiseStatusUpdated();
    }

    /// <summary>Forces NVDA to re-resolve the status bar in the UIA tree.
    /// Call after a document load or any window-level layout change that
    /// could have displaced the StatusBar element from the screen reader's
    /// cached traversal path.</summary>
    public void RefreshAccessibilityRegistration()
    {
        _peer?.RaiseStructureRefresh();
    }
}
