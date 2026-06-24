// Tiny helper for the "make Tab key work the moment a dialog opens" problem.
//
// WPF Window.Show() / ShowDialog() does NOT give keyboard focus to any child
// on its own — focus sits on the window itself, so a screen-reader user has
// to press Tab one or more times before anything reads, and a sighted user
// sees no caret/highlight. The fix every dialog needs is the same three
// lines: hook Loaded, dispatch at Input priority (so the focus survives
// WPF's window activation pass), call Focus() + Keyboard.Focus().
//
// Usage from any Window ctor — after InitializeComponent:
//     this.FocusOnLoaded(SomeNamedControl);

using System;
using System.Windows;
using System.Windows.Input;
using System.Windows.Threading;

namespace ScanMaster.App.Dialogs;

public static class WindowFocusHelper
{
    /// <summary>Schedule <paramref name="target"/> to receive keyboard focus
    /// once <paramref name="window"/>'s Loaded event has fired AND WPF's
    /// activation pass has completed.</summary>
    public static void FocusOnLoaded(this Window window, FrameworkElement target)
    {
        if (window is null) throw new ArgumentNullException(nameof(window));
        if (target is null) return;

        window.Loaded += (_, __) =>
        {
            window.Dispatcher.BeginInvoke(new Action(() =>
            {
                target.Focus();
                Keyboard.Focus(target);
            }), DispatcherPriority.Input);
        };
    }
}
