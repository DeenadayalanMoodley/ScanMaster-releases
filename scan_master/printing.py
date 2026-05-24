"""Scan Master print support — ScanMasterPrintout renders RICHEDIT50W content
to a printer DC via EM_FORMATRANGE so all rich-text formatting is preserved.

Usage::

    printout = ScanMasterPrintout(editor.GetHandle(), title, page_data)
    printer  = wx.Printer()
    printer.Print(frame, printout)
"""

import ctypes
import wx

# EM_FORMATRANGE — WM_USER + 57
_EM_FORMATRANGE = 0x0439


class _RECT(ctypes.Structure):
    _fields_ = [
        ("left",   ctypes.c_long),
        ("top",    ctypes.c_long),
        ("right",  ctypes.c_long),
        ("bottom", ctypes.c_long),
    ]


class _CHARRANGE(ctypes.Structure):
    _fields_ = [
        ("cpMin", ctypes.c_long),
        ("cpMax", ctypes.c_long),
    ]


class _FORMATRANGE(ctypes.Structure):
    _fields_ = [
        ("hdc",       ctypes.c_void_p),
        ("hdcTarget", ctypes.c_void_p),
        ("rc",        _RECT),
        ("rcPage",    _RECT),
        ("chrg",      _CHARRANGE),
    ]


_MM_TO_TWIPS = 56.6929   # 1440 twips / inch ÷ 25.4 mm / inch


class ScanMasterPrintout(wx.Printout):
    """wx.Printout subclass that renders RICHEDIT50W content via EM_FORMATRANGE.

    Renders the full rich-text document (character and paragraph formatting,
    tables, images) to any printer or preview DC without converting to plain
    text first.

    Accessibility notes:
    - All text content is sent to the printer as vector text, not as a bitmap,
      so screen-reader braille embossers and accessible PDF drivers receive it.
    """

    def __init__(
        self,
        editor_hwnd: int,
        title: str = "Document",
        page_data: wx.PageSetupDialogData | None = None,
    ) -> None:
        super().__init__(title)
        self._hwnd      = editor_hwnd
        self._page_data = page_data
        self._page_starts: list[int] = [0]
        self._total_pages: int = 1

    # ------------------------------------------------------------------
    # wx.Printout interface
    # ------------------------------------------------------------------

    def GetPageInfo(self):  # type: ignore[override]
        return (1, self._total_pages, 1, self._total_pages)

    def HasPage(self, page: int) -> bool:  # type: ignore[override]
        return 1 <= page <= self._total_pages

    def OnPreparePrinting(self) -> None:  # type: ignore[override]
        self._calculate_page_breaks()

    def OnPrintPage(self, page: int) -> bool:  # type: ignore[override]
        dc = self.GetDC()
        if dc is None:
            return False
        try:
            self._render_page(dc, page)
        except Exception:
            pass
        finally:
            self._free_cache()
        return True

    # ------------------------------------------------------------------
    # Margin helpers
    # ------------------------------------------------------------------

    def _margins_twips(self) -> tuple[int, int, int, int]:
        """Return (left, top, right, bottom) margins in twips."""
        if self._page_data:
            tl = self._page_data.GetMarginTopLeft()
            br = self._page_data.GetMarginBottomRight()
            return (
                max(720, int(tl.x * _MM_TO_TWIPS)),
                max(720, int(tl.y * _MM_TO_TWIPS)),
                max(720, int(br.x * _MM_TO_TWIPS)),
                max(720, int(br.y * _MM_TO_TWIPS)),
            )
        return 1440, 1440, 1440, 1440   # 1-inch fallback margins

    # ------------------------------------------------------------------
    # Page geometry
    # ------------------------------------------------------------------

    def _page_rects(self, hdc: int, is_screen: bool) -> tuple[_RECT, _RECT]:
        """Return (render_rect, page_rect) in twips for *hdc*."""
        gdi32 = ctypes.WinDLL("gdi32")
        LOGPIXELSX    = 88
        LOGPIXELSY    = 90
        PHYSICALWIDTH  = 110
        PHYSICALHEIGHT = 111

        dpi_x = int(gdi32.GetDeviceCaps(hdc, LOGPIXELSX)) or 96
        dpi_y = int(gdi32.GetDeviceCaps(hdc, LOGPIXELSY)) or 96

        if is_screen:
            page_w_tw = 11906   # A4 width  in twips (210 mm)
            page_h_tw = 16838   # A4 height in twips (297 mm)
        else:
            pw = int(gdi32.GetDeviceCaps(hdc, PHYSICALWIDTH))
            ph = int(gdi32.GetDeviceCaps(hdc, PHYSICALHEIGHT))
            page_w_tw = int(pw * 1440 / dpi_x)
            page_h_tw = int(ph * 1440 / dpi_y)

        left, top, right, bottom = self._margins_twips()
        rc      = _RECT(left, top, page_w_tw - right, page_h_tw - bottom)
        rc_page = _RECT(0, 0, page_w_tw, page_h_tw)
        return rc, rc_page

    # ------------------------------------------------------------------
    # EM_FORMATRANGE helpers
    # ------------------------------------------------------------------

    def _send_formatrange(
        self, hdc: int, rc: _RECT, rc_page: _RECT,
        cp_min: int, cp_max: int, render: bool
    ) -> int:
        fr = _FORMATRANGE()
        fr.hdc        = hdc
        fr.hdcTarget  = hdc
        fr.rc         = _RECT(rc.left, rc.top, rc.right, rc.bottom)
        fr.rcPage     = rc_page
        fr.chrg.cpMin = cp_min
        fr.chrg.cpMax = cp_max

        u32 = ctypes.WinDLL("user32")
        u32.SendMessageW.argtypes = [
            ctypes.c_void_p, ctypes.c_uint,
            ctypes.c_size_t, ctypes.c_void_p,
        ]
        u32.SendMessageW.restype = ctypes.c_ssize_t
        return int(u32.SendMessageW(
            self._hwnd,
            _EM_FORMATRANGE,
            1 if render else 0,
            ctypes.byref(fr),
        ))

    def _free_cache(self) -> None:
        u32 = ctypes.WinDLL("user32")
        u32.SendMessageW.argtypes = [
            ctypes.c_void_p, ctypes.c_uint,
            ctypes.c_size_t, ctypes.c_void_p,
        ]
        u32.SendMessageW.restype = ctypes.c_ssize_t
        u32.SendMessageW(self._hwnd, _EM_FORMATRANGE, 0, None)

    def _get_text_length(self) -> int:
        u32 = ctypes.WinDLL("user32")
        u32.SendMessageW.argtypes = [
            ctypes.c_void_p, ctypes.c_uint,
            ctypes.c_size_t, ctypes.c_void_p,
        ]
        u32.SendMessageW.restype = ctypes.c_ssize_t
        return int(u32.SendMessageW(self._hwnd, 0x000E, 0, None))  # WM_GETTEXTLENGTH

    # ------------------------------------------------------------------
    # Page-break calculation
    # ------------------------------------------------------------------

    def _calculate_page_breaks(self) -> None:
        """Lay out the document on a screen DC to find page-break offsets."""
        u32 = ctypes.WinDLL("user32")
        u32.GetDesktopWindow.restype = ctypes.c_void_p
        u32.GetDC.argtypes  = [ctypes.c_void_p]
        u32.GetDC.restype   = ctypes.c_void_p
        u32.ReleaseDC.argtypes = [ctypes.c_void_p, ctypes.c_void_p]

        desktop = u32.GetDesktopWindow()
        screen_hdc = u32.GetDC(desktop)
        if not screen_hdc:
            return

        try:
            rc, rc_page = self._page_rects(screen_hdc, is_screen=True)
            text_len    = self._get_text_length()
            if text_len <= 0:
                return

            page_starts = [0]
            cp = 0
            while cp < text_len:
                next_cp = self._send_formatrange(
                    screen_hdc, rc, rc_page, cp, -1, render=False
                )
                if next_cp <= cp:
                    break
                cp = next_cp
                if cp < text_len:
                    page_starts.append(cp)

            self._page_starts  = page_starts
            self._total_pages  = max(1, len(page_starts))
        finally:
            self._free_cache()
            u32.ReleaseDC(desktop, screen_hdc)

    # ------------------------------------------------------------------
    # Page rendering
    # ------------------------------------------------------------------

    def _render_page(self, dc: wx.DC, page: int) -> None:
        """Render page *page* (1-based) onto *dc* using EM_FORMATRANGE."""
        hdc = dc.GetHandle()
        if not hdc:
            return

        rc, rc_page = self._page_rects(hdc, is_screen=False)
        cp_min = self._page_starts[page - 1] if page - 1 < len(self._page_starts) else 0
        cp_max = (
            self._page_starts[page]
            if page < len(self._page_starts)
            else -1
        )
        self._send_formatrange(hdc, rc, rc_page, cp_min, cp_max, render=True)
