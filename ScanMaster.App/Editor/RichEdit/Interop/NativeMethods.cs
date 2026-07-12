using System.Runtime.InteropServices;

namespace ScanMaster.App.Editor.RichEdit.Interop;

/// <summary>
/// Win32/TOM interop surface for the native RichEdit editor
/// (<see cref="ScanMasterRichEditBox"/>). Carried forward from the Phase-0
/// spike (ScanMaster.RichEditSpike\Interop\NativeMethods.cs), which verified
/// every one of these calls against the real in-box msftedit.dll on this
/// machine. See that project's README.md for the verification log.
/// </summary>
internal static class NativeMethods
{
    public const string MsftEditWindowClass = "RICHEDIT50W";

    public const int EM_GETOLEINTERFACE = 0x043C; // WM_USER + 60
    public const int EM_SETTEXTMODE     = 0x044E; // WM_USER + 78
    public const int TM_RICHTEXT        = 0x0002;
    public const int TM_MULTILEVELUNDO  = 0x0004;
    public const int TM_MULTICODEPAGE   = 0x0008;

    // Classic Edit-control messages (fixed low values, not WM_USER-relative
    // -- these predate RichEdit and are defined directly in winuser.h).
    // Verified against Microsoft's published EM_EMPTYUNDOBUFFER doc page +
    // multiple independent header-derived bindings this session.
    public const int EM_CANUNDO         = 0x00C6;
    public const int EM_EMPTYUNDOBUFFER = 0x00CD;

    // Image insertion (Phase 2): RichEdit has no TOM API to embed a picture
    // directly. The documented technique (Microsoft KB Q220844 "HOWTO:
    // Insert a Bitmap Into RTF Document Using RichEdit Control") is to put
    // the bitmap on the clipboard as CF_BITMAP and send WM_PASTE -- RichEdit's
    // *default* OLE callback (no custom IRichEditOleCallback needed) already
    // knows how to wrap CF_BITMAP into an embedded static-picture object.
    // Verified against Microsoft Learn's "How to Use OLE in Rich Edit
    // Controls" doc this session. WM_PASTE = 0x0302 is a classic Edit-control
    // message (not RichEdit-specific, fixed low value predating WM_USER).
    public const int WM_PASTE  = 0x0302;
    public const uint CF_BITMAP = 2;

    [DllImport("user32.dll")]
    public static extern bool OpenClipboard(IntPtr hWndNewOwner);

    [DllImport("user32.dll")]
    public static extern bool CloseClipboard();

    [DllImport("user32.dll")]
    public static extern bool EmptyClipboard();

    [DllImport("user32.dll")]
    public static extern IntPtr SetClipboardData(uint uFormat, IntPtr hMem);

    [DllImport("gdi32.dll")]
    public static extern bool DeleteObject(IntPtr hObject);

    // OleGetClipboard/OleSetClipboard round-trip the *entire* clipboard
    // contents (any format, not just CF_BITMAP) as a single opaque
    // IDataObject pointer -- the standard, documented way for an app to
    // temporarily use the clipboard for a paste operation without clobbering
    // whatever the user actually had copied. Save before, restore after.
    [DllImport("ole32.dll")]
    public static extern int OleGetClipboard(out IntPtr dataObject);

    [DllImport("ole32.dll")]
    public static extern int OleSetClipboard(IntPtr dataObject);

    // Native live spell check (Phase 2): msftedit.dll can draw the OS's own
    // red-squiggle spell-check underlines without any custom code, but only
    // once Text Services Framework (TSF) integration is turned on. Verified
    // against Microsoft's "RichEdit Spell Checking, Autocorrection and
    // Prediction" blog post and the Windows 10 SDK's richedit.h this session
    // -- these are NOT WM_USER-relative like most RichEdit messages assume,
    // so each was checked individually rather than derived by pattern.
    public const int EM_SETEDITSTYLE   = 0x04CC; // WM_USER + 204
    public const int EM_GETEDITSTYLE   = 0x04CD; // WM_USER + 205
    public const int EM_SETLANGOPTIONS = 0x0478; // WM_USER + 120
    public const int EM_GETLANGOPTIONS = 0x0479; // WM_USER + 121

    public const int SES_USECTF          = 0x00010000;
    public const int SES_CTFALLOWEMBED   = 0x00200000;
    public const int SES_CTFALLOWSMARTTAG = 0x00400000;
    public const int SES_CTFALLOWPROOFING = 0x00800000;

    public const int IMF_SPELLCHECKING = 0x0800;

    // Forcing a full-document recheck (ScanMasterRichEditBox.ForceSpellRecheck)
    // uses plain window messages instead of TOM's ITextRange.Cut/Paste --
    // Cut's [out, optional] VARIANT* parameter can't be late-bound through
    // `dynamic`/IDispatch without a real argument, so this sidesteps that
    // entirely. WM_CUT is a classic fixed-value Edit-control message; the
    // selection needs EM_EXSETSEL (not EM_SETSEL) because RichEdit's
    // character positions can exceed EM_SETSEL's 16-bit-friendly WPARAM/LPARAM
    // pair -- EM_EXSETSEL takes a CHARRANGE by pointer instead.
    public const int WM_CUT       = 0x0300;
    public const int EM_EXSETSEL  = 0x0437; // WM_USER + 55

    // Find/Replace (Phase 2): scrolls the caret/selection into view after
    // EM_EXSETSEL. Unlike most RichEdit messages this predates RichEdit --
    // it's a classic Edit-control message with a fixed low value, not
    // WM_USER-relative. Verified against Microsoft's published EM_SCROLLCARET
    // doc page this session (value confirmed as decimal 183 = 0x00B7).
    public const int EM_SCROLLCARET = 0x00B7;

    [StructLayout(LayoutKind.Sequential)]
    public struct CHARRANGE
    {
        public int cpMin;
        public int cpMax;
    }

    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    public static extern IntPtr SendMessage(IntPtr hwnd, int msg, IntPtr wParam, ref CHARRANGE lParam);

    public const int WS_CHILD   = 0x40000000;
    public const int WS_VISIBLE = 0x10000000;
    public const int WS_VSCROLL = 0x00200000;
    public const int ES_MULTILINE   = 0x0004;
    public const int ES_AUTOVSCROLL = 0x0040;
    public const int ES_WANTRETURN  = 0x1000;
    public const int ES_NOHIDESEL   = 0x0100;

    // Well-known TOM/RichEdit IIDs, verified against Microsoft's tom.h
    // documentation during the Phase-0 spike (not recalled from unverified
    // memory).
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
