"""Scan Master startup splash screen drawn programmatically.

No external image file is needed — the bitmap is created with wx.MemoryDC.
Call :func:`show_splash` once from :class:`~scanmaster.app.ScanMasterApp.OnInit`
before creating the main frame.
"""

from __future__ import annotations

import wx
import wx.adv

_VERSION   = "2.1.0"
_COPYRIGHT = "Copyright © Deenadayalan Moodley 2026. All rights reserved."


def show_splash(duration_ms: int = 2500) -> None:
    """Display the Scan Master splash screen for *duration_ms* milliseconds.

    The screen is shown centre-on-screen and dismissed automatically after the
    given duration.  A single :meth:`wx.App.Yield` call is made so the bitmap
    is painted before the (potentially slow) main-frame construction begins.
    """
    bmp = _make_bitmap()
    splash = wx.adv.SplashScreen(
        bmp,
        wx.adv.SPLASH_CENTRE_ON_SCREEN | wx.adv.SPLASH_TIMEOUT,
        duration_ms,
        None,
    )
    splash.Show()
    wx.GetApp().Yield()


def _make_bitmap() -> wx.Bitmap:
    """Build and return the splash-screen bitmap."""
    W, H = 520, 300
    bmp = wx.Bitmap(W, H)
    dc  = wx.MemoryDC(bmp)

    # Dark background
    dc.SetBackground(wx.Brush(wx.Colour(25, 30, 45)))
    dc.Clear()

    # Top accent bar
    dc.SetPen(wx.TRANSPARENT_PEN)
    dc.SetBrush(wx.Brush(wx.Colour(70, 130, 210)))
    dc.DrawRectangle(0, 0, W, 6)

    # Application title
    dc.SetTextForeground(wx.Colour(210, 225, 255))
    dc.SetFont(wx.Font(42, wx.FONTFAMILY_SWISS, wx.FONTSTYLE_NORMAL,
                       wx.FONTWEIGHT_BOLD))
    title = "Scan Master"
    tw, _ = dc.GetTextExtent(title)
    dc.DrawText(title, (W - tw) // 2, 65)

    # Subtitle
    dc.SetFont(wx.Font(13, wx.FONTFAMILY_SWISS, wx.FONTSTYLE_NORMAL,
                       wx.FONTWEIGHT_NORMAL))
    sub = "Accessible Scanning & Word Processor"
    sw, _ = dc.GetTextExtent(sub)
    dc.DrawText(sub, (W - sw) // 2, 130)

    # Version string
    dc.SetFont(wx.Font(10, wx.FONTFAMILY_SWISS, wx.FONTSTYLE_NORMAL,
                       wx.FONTWEIGHT_NORMAL))
    ver = f"Version {_VERSION}"
    vw, _ = dc.GetTextExtent(ver)
    dc.DrawText(ver, (W - vw) // 2, 165)

    # Copyright footer
    dc.SetTextForeground(wx.Colour(150, 155, 175))
    dc.SetFont(wx.Font(9, wx.FONTFAMILY_SWISS, wx.FONTSTYLE_NORMAL,
                       wx.FONTWEIGHT_NORMAL))
    cw, _ = dc.GetTextExtent(_COPYRIGHT)
    dc.DrawText(_COPYRIGHT, (W - cw) // 2, 250)

    # Bottom accent bar
    dc.SetTextForeground(wx.Colour(210, 225, 255))   # reset colour (harmless)
    dc.SetBrush(wx.Brush(wx.Colour(70, 130, 210)))
    dc.DrawRectangle(0, H - 6, W, 6)

    dc.SelectObject(wx.NullBitmap)
    return bmp
