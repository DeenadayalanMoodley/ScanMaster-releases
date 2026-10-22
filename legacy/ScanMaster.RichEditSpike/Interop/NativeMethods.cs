using System.Runtime.InteropServices;

namespace ScanMaster.RichEditSpike.Interop;

/// <summary>
/// Minimal Win32 P/Invoke surface for the Phase-0 spike: loading msftedit.dll,
/// creating a RICHEDIT50W child window, and the handful of EM_* messages
/// needed to reach the Text Object Model (TOM) and round-trip plain text.
/// Deliberately does NOT declare typed COM interfaces for TOM (ITextDocument,
/// ITextRange, etc.) -- those are dual (IDispatch-derived) interfaces with
/// huge, easy-to-mis-transcribe vtables. Instead the spike gets the raw
/// IUnknown* via EM_GETOLEINTERFACE, QueryInterfaces for the well-known IIDs
/// below (verified against public Microsoft documentation, not recalled from
/// memory), then wraps the result as a `dynamic` COM object and calls TOM
/// members by name via IDispatch late-binding -- far lower risk than hand
/// -transcribing ~90 ITextRange vtable slots for a feasibility spike.
/// </summary>
internal static class NativeMethods
{
    public const string MsftEditWindowClass = "RICHEDIT50W";

    // EM_GETOLEINTERFACE: wParam unused, lParam = IUnknown** (receives an
    // AddRef'd IRichEditOle*). https://learn.microsoft.com/windows/win32/controls/em-getoleinterface
    public const int EM_GETOLEINTERFACE = 0x043C; // WM_USER + 60
    public const int EM_SETTEXTMODE     = 0x044E; // WM_USER + 78
    public const int TM_RICHTEXT        = 0x0002;
    public const int TM_MULTILEVELUNDO  = 0x0004;
    public const int TM_MULTICODEPAGE   = 0x0008;

    public const int WS_CHILD  = 0x40000000;
    public const int WS_VISIBLE = 0x10000000;
    public const int WS_VSCROLL = 0x00200000;
    public const int WS_BORDER  = 0x00800000;
    public const int ES_MULTILINE = 0x0004;
    public const int ES_AUTOVSCROLL = 0x0040;
    public const int ES_WANTRETURN = 0x1000;

    // Well-known TOM/RichEdit IIDs, verified against Microsoft's tom.h
    // documentation (not recalled from unverified memory -- see the plan's
    // research notes for the sources checked this session).
    public static readonly Guid IID_ITextDocument  = new("8CC497C0-A1DF-11CE-8098-00AA0047BE5D");
    public static readonly Guid IID_ITextDocument2 = new("01C25500-4268-11D1-883A-3C8B00C10000");

    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    public static extern IntPtr LoadLibrary(string dllPath);

    [DllImport("user32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    public static extern IntPtr CreateWindowEx(
        int exStyle, string className, string windowName, int style,
        int x, int y, int width, int height,
        IntPtr parent, IntPtr menu, IntPtr hInstance, IntPtr param);

    [DllImport("user32.dll")]
    public static extern bool DestroyWindow(IntPtr hwnd);

    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    public static extern IntPtr SendMessage(IntPtr hwnd, int msg, IntPtr wParam, IntPtr lParam);

    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    public static extern IntPtr SendMessage(IntPtr hwnd, int msg, IntPtr wParam, ref IntPtr lParam);

    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    public static extern int GetWindowText(IntPtr hwnd, System.Text.StringBuilder text, int maxCount);

    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    public static extern int GetWindowTextLength(IntPtr hwnd);

    [DllImport("user32.dll")]
    public static extern bool MoveWindow(IntPtr hwnd, int x, int y, int w, int h, bool repaint);

    [DllImport("user32.dll")]
    public static extern IntPtr SetFocus(IntPtr hwnd);

    [DllImport("user32.dll")]
    public static extern IntPtr GetFocus();

    [DllImport("user32.dll")]
    public static extern bool TranslateMessage(ref System.Windows.Interop.MSG msg);

    [DllImport("user32.dll")]
    public static extern IntPtr DispatchMessage(ref System.Windows.Interop.MSG msg);
}
