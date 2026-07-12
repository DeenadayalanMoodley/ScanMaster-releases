using System.Runtime.InteropServices;
using System.Windows.Automation.Provider;
using System.Windows.Interop;
using ScanMaster.RichEditSpike.Uia;

namespace ScanMaster.RichEditSpike.Interop;

/// <summary>
/// Hosts a native RICHEDIT50W (msftedit.dll) window as a WPF HwndHost child.
/// Phase-0 spike only -- see ScanMaster.RichEditSpike\README.md. Not part of
/// the shipping app; validates five feasibility questions from
/// docs\plan-richedit-editor.md before any real editor rewrite starts.
/// </summary>
internal sealed class RichEditHwndHost : HwndHost
{
    private const int WM_GETOBJECT   = 0x003D;
    private const int WM_LBUTTONDOWN = 0x0201;

    public RichEditHwndHost()
    {
        // WPF's own logical-focus tracking doesn't automatically follow OS
        // focus into a hosted native child window. Marking this host
        // Focusable and forwarding its WPF GotFocus to a native SetFocus
        // call (plus the WM_LBUTTONDOWN forward below, in case the click
        // lands on the HwndHost's own placeholder before the child paints)
        // is the standard belt-and-braces fix for "clicking the control
        // doesn't let you type into it" with WPF-hosted native edit controls.
        Focusable = true;
        GotFocus += (_, _) =>
        {
            if (_richEditHwnd != IntPtr.Zero) NativeMethods.SetFocus(_richEditHwnd);
        };
    }

    private IntPtr _richEditHwnd;
    private IntPtr _msftEditModule;
    private SpikeTextProvider? _uiaProvider;

    /// <summary>Log sink so the host WPF window can show what happened,
    /// since this spike has no other way to surface COM/HRESULT failures.</summary>
    public Action<string> Log { get; set; } = _ => { };

    protected override HandleRef BuildWindowCore(HandleRef hwndParent)
    {
        // msftedit.dll must be loaded before CreateWindowEx will resolve the
        // RICHEDIT50W window class -- it's not registered by default the way
        // the legacy RichEdit 2.0 class (loaded transitively via comctl32)
        // sometimes is.
        _msftEditModule = NativeMethods.LoadLibrary("msftedit.dll");
        if (_msftEditModule == IntPtr.Zero)
        {
            Log("FAIL: LoadLibrary(\"msftedit.dll\") returned NULL -- " +
                $"Win32 error {Marshal.GetLastWin32Error()}. Check 1 (host RICHEDIT50W) cannot proceed.");
            return new HandleRef(this, IntPtr.Zero);
        }
        Log("OK: msftedit.dll loaded.");

        _richEditHwnd = NativeMethods.CreateWindowEx(
            0,
            NativeMethods.MsftEditWindowClass,
            "",
            NativeMethods.WS_CHILD | NativeMethods.WS_VISIBLE | NativeMethods.WS_VSCROLL |
            NativeMethods.WS_BORDER | NativeMethods.ES_MULTILINE | NativeMethods.ES_AUTOVSCROLL |
            NativeMethods.ES_WANTRETURN,
            0, 0, 600, 400,
            hwndParent.Handle, IntPtr.Zero, IntPtr.Zero, IntPtr.Zero);

        if (_richEditHwnd == IntPtr.Zero)
        {
            Log("FAIL: CreateWindowEx(RICHEDIT50W) returned NULL -- " +
                $"Win32 error {Marshal.GetLastWin32Error()}. Check 1 (host RICHEDIT50W) FAILED.");
            return new HandleRef(this, IntPtr.Zero);
        }
        Log("OK (Check 1): RICHEDIT50W child window created, hwnd=0x" + _richEditHwnd.ToString("X"));

        // Enable rich-text mode + multi-level undo before any content is
        // set -- EM_SETTEXTMODE only takes effect while the control is empty.
        NativeMethods.SendMessage(_richEditHwnd, NativeMethods.EM_SETTEXTMODE,
            (IntPtr)(NativeMethods.TM_RICHTEXT | NativeMethods.TM_MULTILEVELUNDO | NativeMethods.TM_MULTICODEPAGE),
            IntPtr.Zero);

        return new HandleRef(this, _richEditHwnd);
    }

    protected override void DestroyWindowCore(HandleRef hwnd)
    {
        NativeMethods.DestroyWindow(hwnd.Handle);
        _richEditHwnd = IntPtr.Zero;
    }

    protected override IntPtr WndProc(IntPtr hwnd, int msg, IntPtr wParam, IntPtr lParam, ref bool handled)
    {
        if (msg == WM_LBUTTONDOWN && _richEditHwnd != IntPtr.Zero)
        {
            // Belt-and-braces: RichEdit's own WndProc normally calls
            // SetFocus(self) on WM_LBUTTONDOWN as standard Win32 Edit-control
            // behavior, so this should be redundant -- but if WPF's own
            // input handling intercepts the click before it reaches the
            // native child (a known source of "hosted control looks right
            // but won't accept keystrokes" bugs), this makes sure focus
            // moves regardless. Does not set handled=true, so the click
            // still reaches RichEdit's own WndProc afterward.
            NativeMethods.SetFocus(_richEditHwnd);
        }

        if (msg == WM_GETOBJECT)
        {
            // Check 5: register our own server-side UIA provider and let
            // AutomationInteropProvider hand it back to the requesting AT
            // client (Inspect.exe / NVDA / Narrator). If Accessibility
            // Insights subsequently shows SpikeTextProvider instead of the
            // OS's generic RichEdit Win32 proxy, the override worked.
            _uiaProvider ??= new SpikeTextProvider(_richEditHwnd, msg => Log("[UIA] " + msg));
            handled = true;
            return AutomationInteropProvider.ReturnRawElementProvider(hwnd, wParam, lParam, _uiaProvider);
        }
        return base.WndProc(hwnd, msg, wParam, lParam, ref handled);
    }

    protected override void OnWindowPositionChanged(System.Windows.Rect rcBoundingBox)
    {
        base.OnWindowPositionChanged(rcBoundingBox);
        if (_richEditHwnd != IntPtr.Zero)
            NativeMethods.MoveWindow(_richEditHwnd, 0, 0,
                (int)rcBoundingBox.Width, (int)rcBoundingBox.Height, true);
    }

    // The real bug behind "can't Tab/click into the hosted RichEdit box":
    // HwndHost implements IKeyboardInputSink for WPF<->Win32 focus
    // interop, but its default TabIntoCore/HasFocusWithinCore do nothing
    // control-specific -- they have no way to know which native child
    // (there could be a whole native subtree) should receive focus when
    // Tab moves into this host, or what "focus is within this host" even
    // means. The WM_LBUTTONDOWN forward added earlier only helps if the
    // click reaches our WndProc before RichEdit's own default handling
    // already claims focus; it does nothing for Tab-key navigation, which
    // is the standard way an AT/keyboard user would reach this control --
    // exactly what was reported. This is the actual fix.
    protected override bool TabIntoCore(System.Windows.Input.TraversalRequest request)
    {
        if (_richEditHwnd == IntPtr.Zero) return base.TabIntoCore(request);
        NativeMethods.SetFocus(_richEditHwnd);
        Log("[Focus] TabIntoCore: forwarded native SetFocus to the RichEdit hwnd.");
        return true;
    }

    protected override bool HasFocusWithinCore()
        => _richEditHwnd != IntPtr.Zero && NativeMethods.GetFocus() == _richEditHwnd;

    private const int WM_KEYDOWN    = 0x0100;
    private const int WM_SYSKEYDOWN = 0x0104;
    private const int VK_TAB        = 0x09;

    // The second reported bug: arrow keys (and Home/End/PageUp/Down) kicked
    // focus out of the control entirely instead of moving the caret. Root
    // cause: WPF's top-level HwndSource routes every raw keyboard message
    // through the IKeyboardInputSink.TranslateAccelerator chain BEFORE the
    // native child's own WndProc ever sees it, specifically so WPF's own
    // Tab/arrow-key directional-navigation logic (KeyboardNavigation) gets
    // first refusal. HwndHost's default TranslateAcceleratorCore returns
    // false ("not handled, treat as navigation"), so arrow keys were being
    // interpreted as "move focus to the next control in that direction"
    // instead of ever reaching RichEdit's own arrow-key caret handling.
    // Fixing this means explicitly re-dispatching the raw message to the
    // native child ourselves for anything that isn't Tab (Tab is left alone
    // so the user can still leave the control deliberately).
    protected override bool TranslateAcceleratorCore(ref System.Windows.Interop.MSG msg, System.Windows.Input.ModifierKeys modifiers)
    {
        bool isTab = (msg.message == WM_KEYDOWN || msg.message == WM_SYSKEYDOWN) && (int)msg.wParam == VK_TAB;
        if (isTab)
            return false; // let WPF's normal Tab navigation move focus out

        NativeMethods.TranslateMessage(ref msg);
        NativeMethods.DispatchMessage(ref msg);
        return true;
    }

    /// <summary>
    /// Check 2 + Check 4: reach TOM via EM_GETOLEINTERFACE, confirm
    /// ITextDocument2 is queryable (Check 2), then insert text and set
    /// paragraph/character formatting via the plain (v1) TOM interfaces,
    /// read it back, and report whether it round-tripped (Check 4).
    ///
    /// Uses `dynamic` (IDispatch late-binding) rather than hand-declared
    /// [ComImport] interfaces for ITextDocument/ITextRange/ITextFont/
    /// ITextPara -- those are large dual interfaces; getting every vtable
    /// slot's signature exactly right from memory risks a silent, hard-to-
    /// diagnose mismatch. Late-binding by member name is slower but far
    /// lower-risk for a feasibility spike. The real Phase 1 implementation
    /// should use generated/verified interop (e.g. a .tlb-based interop
    /// assembly or carefully cross-checked ComImport declarations) for
    /// performance.
    /// </summary>
    public void RunTomChecks()
    {
        if (_richEditHwnd == IntPtr.Zero)
        {
            Log("SKIP: no RichEdit hwnd (Check 1 already failed).");
            return;
        }

        IntPtr pOleUnknown = IntPtr.Zero;
        try
        {
            IntPtr lparam = IntPtr.Zero;
            NativeMethods.SendMessage(_richEditHwnd, NativeMethods.EM_GETOLEINTERFACE, IntPtr.Zero, ref lparam);
            pOleUnknown = lparam;
            if (pOleUnknown == IntPtr.Zero)
            {
                Log("FAIL: EM_GETOLEINTERFACE returned no IRichEditOle*. Checks 2 & 4 cannot proceed.");
                return;
            }
            Log("OK: EM_GETOLEINTERFACE returned an IRichEditOle*.");

            var iidTextDocument = NativeMethods.IID_ITextDocument;
            int hr = Marshal.QueryInterface(pOleUnknown, ref iidTextDocument, out IntPtr pTextDoc);
            if (hr != 0 || pTextDoc == IntPtr.Zero)
            {
                Log($"FAIL: QueryInterface(IID_ITextDocument) hr=0x{hr:X8}. Checks 2 & 4 cannot proceed.");
                return;
            }

            try
            {
                // Check 2: is ITextDocument2 (TOM2) queryable at all?
                var iidTextDocument2 = NativeMethods.IID_ITextDocument2;
                int hr2 = Marshal.QueryInterface(pTextDoc, ref iidTextDocument2, out IntPtr pTextDoc2);
                if (hr2 == 0 && pTextDoc2 != IntPtr.Zero)
                {
                    Log("PASS (Check 2): ITextDocument2 (TOM2) is queryable from this RichEdit instance.");
                    Marshal.Release(pTextDoc2);
                }
                else
                {
                    Log($"FAIL (Check 2): QueryInterface(IID_ITextDocument2) hr=0x{hr2:X8}. " +
                        "TOM2 not available -- re-verify IID_ITextDocument2 against the current Windows " +
                        "SDK's tom.h before concluding the platform doesn't support it.");
                }

                // Check 4: insert + format text via TOM v1, read it back.
                dynamic textDoc = Marshal.GetObjectForIUnknown(pTextDoc);
                dynamic range = textDoc.Range(0, 0);
                range.Text = "Spike paragraph one.\rSpike paragraph two.\r";

                dynamic boldRange = textDoc.Range(0, 20);
                boldRange.Font.Bold = -1; // tomTrue
                bool boldReadBack = boldRange.Font.Bold == -1;

                dynamic para = boldRange.Para;
                para.Alignment = 3; // tomAlignRight
                bool alignReadBack = para.Alignment == 3;

                var lenBuf = new System.Text.StringBuilder(NativeMethods.GetWindowTextLength(_richEditHwnd) + 1);
                NativeMethods.GetWindowText(_richEditHwnd, lenBuf, lenBuf.Capacity);
                var windowText = lenBuf.ToString();

                if (boldReadBack && alignReadBack && windowText.Contains("Spike paragraph one."))
                    Log("PASS (Check 4): TOM insert/format/read-back round-tripped correctly. " +
                        $"Window text after insert: \"{windowText.Replace("\r", "\\r")}\"");
                else
                    Log("FAIL (Check 4): TOM round-trip mismatch -- " +
                        $"bold={boldReadBack} align={alignReadBack} text=\"{windowText}\"");
            }
            finally
            {
                Marshal.Release(pTextDoc);
            }
        }
        catch (Exception ex)
        {
            Log($"FAIL: exception during TOM checks: {ex}");
        }
        finally
        {
            if (pOleUnknown != IntPtr.Zero) Marshal.Release(pOleUnknown);
        }
    }
}
