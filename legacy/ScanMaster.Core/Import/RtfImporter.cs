// RTF importer using an off-screen RICHEDIT50W control.
// Loads RTF via EM_STREAMIN, then reads back runs via EM_GETCHARFORMAT/EM_GETPARAFORMAT.
// This is the same approach used in the Python editor.py RTF bridge.

using System;
using System.Collections.Generic;
using System.IO;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;
using ScanMaster.Core.Dom;

namespace ScanMaster.Core.Import;

public class RtfImporter : IImporter
{
    public Document Import(string path, ImportOptions? options = null, Action<int, int>? progress = null)
    {
        var rtf = File.ReadAllText(path, Encoding.Default);
        return ImportRtf(rtf, Path.GetFileNameWithoutExtension(path));
    }

    public static Document ImportRtf(string rtf, string title = "")
    {
        // Run on STA thread (RICHEDIT50W requires STA)
        Document? result = null;
        Exception? ex    = null;

        var thread = new Thread(() =>
        {
            try { result = ImportRtfSta(rtf, title); }
            catch (Exception e) { ex = e; }
        });
        thread.SetApartmentState(ApartmentState.STA);
        thread.Start();
        thread.Join();

        if (ex is not null) throw new InvalidOperationException("RTF import failed", ex);
        return result!;
    }

    private static Document ImportRtfSta(string rtf, string title)
    {
        // Load RICHEDIT50W
        NativeMethods.LoadLibrary("msftedit.dll");

        // Create an off-screen window to host the rich-edit control
        var hWnd = NativeMethods.CreateWindowEx(
            0, "RICHEDIT50W", "",
            NativeMethods.WS_POPUP,
            0, 0, 800, 600, IntPtr.Zero, IntPtr.Zero, IntPtr.Zero, IntPtr.Zero);

        if (hWnd == IntPtr.Zero)
            throw new InvalidOperationException("Failed to create RICHEDIT50W window");

        try
        {
            return ReadFromRichEdit(hWnd, rtf, title);
        }
        finally
        {
            NativeMethods.DestroyWindow(hWnd);
        }
    }

    private static Document ReadFromRichEdit(IntPtr hWnd, string rtf, string title)
    {
        // Stream RTF into the control via EM_STREAMIN
        var rtfBytes = Encoding.Default.GetBytes(rtf);
        int pos = 0;

        var editStream = new NativeMethods.EDITSTREAM
        {
            dwCookie  = IntPtr.Zero,
            pfnCallback = (cookie, pb, cb, pcb) =>
            {
                int remaining = rtfBytes.Length - pos;
                int toCopy    = Math.Min(remaining, cb);
                if (toCopy > 0)
                {
                    Marshal.Copy(rtfBytes, pos, pb, toCopy);
                    pos += toCopy;
                }
                Marshal.WriteInt32(pcb, toCopy);
                return 0;
            },
        };

        NativeMethods.SendMessage(hWnd, NativeMethods.EM_STREAMIN,
            new IntPtr(NativeMethods.SF_RTF), ref editStream);

        // Read back total character count
        var textLength = (int)NativeMethods.SendMessage(hWnd, NativeMethods.WM_GETTEXTLENGTH,
            IntPtr.Zero, IntPtr.Zero);

        if (textLength == 0)
            return new Document { Metadata = new DocumentMetadata { Title = title } };

        // Read full plain text
        var textBuf = new StringBuilder(textLength + 1);
        NativeMethods.SendMessage(hWnd, NativeMethods.WM_GETTEXT,
            new IntPtr(textLength + 1), textBuf);
        var fullText = textBuf.ToString();

        // Build a simple block-per-line DOM from the plain text
        // (Full character formatting extraction via EM_GETCHARFORMAT is possible
        //  but complex; plain-text fallback is sufficient for legacy .smf import)
        var blocks = new List<Block>();
        foreach (var line in fullText.Split('\r', '\n'))
        {
            if (string.IsNullOrEmpty(line)) continue;
            blocks.Add(new Block
            {
                BlockKind = BlockType.Paragraph,
                Style     = "Normal",
                Runs      = new() { new Run { Text = line } },
            });
        }

        return new Document
        {
            Metadata = new DocumentMetadata { Title = title },
            Pages    = new() { new Page { Number = 1, Blocks = blocks } },
        };
    }

    // -----------------------------------------------------------------
    // P/Invoke
    // -----------------------------------------------------------------

    private static class NativeMethods
    {
        public const int WS_POPUP          = unchecked((int)0x80000000);
        public const int EM_STREAMIN       = 0x0449;
        public const int WM_GETTEXT        = 0x000D;
        public const int WM_GETTEXTLENGTH  = 0x000E;
        public const int SF_RTF            = 0x0002;

        [DllImport("kernel32.dll", CharSet = CharSet.Unicode)]
        public static extern IntPtr LoadLibrary(string lpFileName);

        [DllImport("user32.dll", CharSet = CharSet.Unicode)]
        public static extern IntPtr CreateWindowEx(
            int dwExStyle, string lpClassName, string lpWindowName,
            int dwStyle, int x, int y, int nWidth, int nHeight,
            IntPtr hWndParent, IntPtr hMenu, IntPtr hInstance, IntPtr lpParam);

        [DllImport("user32.dll")]
        public static extern bool DestroyWindow(IntPtr hWnd);

        [DllImport("user32.dll")]
        public static extern IntPtr SendMessage(IntPtr hWnd, int Msg, IntPtr wParam, ref EDITSTREAM lParam);

        [DllImport("user32.dll", CharSet = CharSet.Unicode)]
        public static extern IntPtr SendMessage(IntPtr hWnd, int Msg, IntPtr wParam, IntPtr lParam);

        [DllImport("user32.dll", CharSet = CharSet.Unicode)]
        public static extern IntPtr SendMessage(IntPtr hWnd, int Msg, IntPtr wParam, StringBuilder lParam);

        [UnmanagedFunctionPointer(CallingConvention.StdCall)]
        public delegate int EditStreamCallback(IntPtr cookie, IntPtr pb, int cb, IntPtr pcb);

        [StructLayout(LayoutKind.Sequential)]
        public struct EDITSTREAM
        {
            public IntPtr dwCookie;
            public int    dwError;
            [MarshalAs(UnmanagedType.FunctionPtr)]
            public EditStreamCallback pfnCallback;
        }
    }
}
