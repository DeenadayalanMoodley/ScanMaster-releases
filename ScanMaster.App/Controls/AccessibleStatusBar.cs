// A StatusBar that advertises the UIA StatusBar control type via a custom
// AutomationPeer, so NVDA's "report status bar" command (NVDA+End) can find it.
//
// See ScanMaster.Accessibility.StatusBarAutomationPeer for the rationale.

using System;
using System.Linq;
using System.Windows;
using System.Windows.Automation.Peers;
using System.Windows.Controls;
using System.Windows.Controls.Primitives;
using System.Windows.Input;

namespace ScanMaster.App.Controls;

public class AccessibleStatusBar : System.Windows.Controls.Primitives.StatusBar
{
    public AccessibleStatusBar()
    {
        // Hard-contain arrow-key navigation. Setting
        // KeyboardNavigation.DirectionalNavigation="Contained" in XAML does
        // NOT hold for a StatusBar subclass — WPF still leaks Left/Right out
        // to sibling panes (Navigation treeview, Styles combo). We intercept
        // the arrow keys in PreviewKeyDown, walk our own StatusBarItems, and
        // mark the event handled so nothing else sees it.
        PreviewKeyDown += OnStatusBarPreviewKeyDown;
    }

    private void OnStatusBarPreviewKeyDown(object sender, KeyEventArgs e)
    {
        // Only handle bare arrow / Home / End (no modifiers). Ctrl+Arrow etc.
        // are legitimate application shortcuts and must pass through.
        if (Keyboard.Modifiers != ModifierKeys.None) return;

        // Up/Down on a horizontal status bar are meaningless, but WPF would
        // still route them to sibling panes if we let them through. Consume
        // them without moving so focus stays put.
        if (e.Key is Key.Up or Key.Down)
        {
            e.Handled = true;
            return;
        }

        int direction = e.Key switch
        {
            Key.Right =>  1,
            Key.Left  => -1,
            Key.Home  =>  int.MinValue,
            Key.End   =>  int.MaxValue,
            _         =>  0,
        };
        if (direction == 0) return;

        var items = Items.OfType<StatusBarItem>().ToList();
        if (items.Count == 0) { e.Handled = true; return; }

        // Find where focus currently sits (item level OR any descendant).
        int currentIndex = -1;
        var focused = Keyboard.FocusedElement as DependencyObject;
        for (int i = 0; i < items.Count && focused is not null; i++)
        {
            if (items[i] == focused || IsDescendantOf(focused, items[i]))
            {
                currentIndex = i;
                break;
            }
        }

        int nextIndex = direction switch
        {
            int.MinValue => 0,
            int.MaxValue => items.Count - 1,
            _ => currentIndex < 0
                ? (direction > 0 ? 0 : items.Count - 1)
                : Math.Clamp(currentIndex + direction, 0, items.Count - 1),
        };

        items[nextIndex].Focus();
        Keyboard.Focus(items[nextIndex]);
        e.Handled = true;
    }

    private static bool IsDescendantOf(DependencyObject node, DependencyObject ancestor)
    {
        var walk = node;
        while (walk is not null)
        {
            if (walk == ancestor) return true;
            walk = System.Windows.Media.VisualTreeHelper.GetParent(walk)
                ?? LogicalTreeHelper.GetParent(walk);
        }
        return false;
    }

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
