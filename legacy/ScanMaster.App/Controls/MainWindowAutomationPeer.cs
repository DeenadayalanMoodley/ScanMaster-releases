// Automation peer for the main window that reports its bounding rectangle as the
// CLIENT area rather than the full window rectangle.
//
// Why: NVDA's "report status bar" command (NVDA+End) locates the status bar by
// hit-testing the bottom-left pixel of the foreground window's bounding
// rectangle, then walking up the ancestry for a StatusBar-role element
// (see ScanMaster.Accessibility.StatusBarAutomationPeer and api.getStatusBar()).
//
// A WPF window's reported bounding rectangle is the full window rect, whose
// bottom-left pixel falls inside the ~8px invisible resize border (non-client
// area).  Hit-testing there returns the window/pane, not the status bar, so the
// walk-up never finds it.  Reporting the client area instead places that
// bottom-left pixel squarely on the status bar, so NVDA finds it.

using System;
using System.Runtime.InteropServices;
using System.Windows;
using System.Windows.Automation.Peers;
using System.Windows.Interop;

namespace ScanMaster.App.Controls;

public class MainWindowAutomationPeer : WindowAutomationPeer
{
    private readonly Window _window;

    public MainWindowAutomationPeer(Window owner) : base(owner) => _window = owner;

    protected override Rect GetBoundingRectangleCore()
    {
        try
        {
            var hwnd = new WindowInteropHelper(_window).Handle;
            if (hwnd != IntPtr.Zero &&
                GetClientRect(hwnd, out var rc) &&
                ClientToScreen(hwnd, ref rc.Left) &&     // top-left
                ClientToScreen(hwnd, ref rc.Right))      // bottom-right
            {
                double w = rc.Right.X - rc.Left.X;
                double h = rc.Right.Y - rc.Left.Y;
                if (w > 0 && h > 0)
                    return new Rect(rc.Left.X, rc.Left.Y, w, h);
            }
        }
        catch
        {
            // Fall through to the default (full window) rectangle on any failure.
        }
        return base.GetBoundingRectangleCore();
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct POINT { public int X; public int Y; }

    // RECT laid out as two POINTs so ClientToScreen can convert each corner.
    [StructLayout(LayoutKind.Sequential)]
    private struct RECT { public POINT Left; public POINT Right; }

    [DllImport("user32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static extern bool GetClientRect(IntPtr hWnd, out RECT lpRect);

    [DllImport("user32.dll")]
    [return: MarshalAs(UnmanagedType.Bool)]
    private static extern bool ClientToScreen(IntPtr hWnd, ref POINT lpPoint);
}
