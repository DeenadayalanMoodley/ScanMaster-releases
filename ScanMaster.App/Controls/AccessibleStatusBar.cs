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

    protected override AutomationPeer OnCreateAutomationPeer()
        => new ScanMaster.Accessibility.StatusBarAutomationPeer(this, StatusTextProvider);
}
