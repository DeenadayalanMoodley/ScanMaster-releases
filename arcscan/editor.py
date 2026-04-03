"""ArcScan rich-text editor widget.

The editor is built on wx.TextCtrl with the wx.TE_RICH2 style, which maps
to the native Windows RICHEDIT50W control.  This is deliberate:

Accessibility rationale
-----------------------
wx.richtext.RichTextCtrl is a fully custom-drawn wxPython control that does
NOT implement ITextProvider (UIA) or IAccessibleText (MSAA).  Screen readers
such as NVDA, JAWS, and Windows Narrator therefore cannot announce characters
as they are typed, track the caret, or read the document content.

wx.TextCtrl with wx.TE_RICH2 uses the native Windows RICHEDIT50W control,
which has built-in UIA Text Pattern (ITextProvider) and MSAA IAccessibleText
support.  Every keystroke is announced, caret movement is tracked, and the
full document is readable by any AT that uses UIA or MSAA.
"""

import wx


# Default zoom scale (1.0 = 100 %).
DEFAULT_ZOOM = 1.0

# Zoom step per keypress / menu action.
ZOOM_STEP = 0.1

# Zoom limits.
ZOOM_MIN = 0.25
ZOOM_MAX = 4.0


class ArcScanEditor(wx.TextCtrl):
    """Native rich-text editing surface backed by RICHEDIT50W on Windows.

    Accessibility notes:
    - wx.TE_RICH2 selects the Windows RICHEDIT50W control, which implements
      ITextProvider (UIA) and IAccessibleText (MSAA).
    - Screen readers announce characters as typed and track caret position.
    - SetName() provides the accessible name announced on focus.
    """

    def __init__(self, parent: wx.Window) -> None:
        style = (
            wx.TE_RICH2       # RICHEDIT50W — full UIA/MSAA text provider
            | wx.TE_MULTILINE  # Multi-line document editing
            | wx.TE_NOHIDESEL  # Keep selection visible when focus leaves
            | wx.WANTS_CHARS   # Ensure all keystrokes arrive at this control
            | wx.VSCROLL
            | wx.HSCROLL
        )
        super().__init__(parent, style=style)

        # Accessible name announced by screen readers when the control
        # receives focus.
        self.SetName("Document Editor")

        self._zoom: float = DEFAULT_ZOOM

        # Wire up internal events.
        self.Bind(wx.EVT_KEY_DOWN, self._on_key_down)

    # ------------------------------------------------------------------
    # Public API
    # ------------------------------------------------------------------

    def new_document(self) -> None:
        """Clear the buffer and reset the modification flag."""
        self.Clear()
        self.DiscardEdits()

    def get_zoom(self) -> float:
        return self._zoom

    def set_zoom(self, level: float) -> None:
        level = max(ZOOM_MIN, min(ZOOM_MAX, level))
        self._zoom = level
        # EM_SETZOOM (0x04E1) is supported by RICHEDIT50W on Windows.
        if wx.Platform == "__WXMSW__":
            import ctypes
            numerator   = int(level * 100)
            denominator = 100
            ctypes.windll.user32.SendMessageW(
                self.GetHandle(), 0x04E1, numerator, denominator
            )

    def zoom_in(self) -> None:
        self.set_zoom(self._zoom + ZOOM_STEP)

    def zoom_out(self) -> None:
        self.set_zoom(self._zoom - ZOOM_STEP)

    def zoom_reset(self) -> None:
        self.set_zoom(DEFAULT_ZOOM)

    # ------------------------------------------------------------------
    # Formatting helpers (used by toolbar and Format menu)
    # ------------------------------------------------------------------

    def apply_bold(self) -> None:
        """Toggle bold on the current selection."""
        self._toggle_font_style(weight_toggle=True)

    def apply_italic(self) -> None:
        """Toggle italic on the current selection."""
        self._toggle_font_style(italic_toggle=True)

    def apply_underline(self) -> None:
        """Toggle underline on the current selection."""
        self._toggle_font_style(underline_toggle=True)

    def apply_heading(self, level: int) -> None:
        """Apply a heading-sized bold font (H1–H6) or body size (0 = Normal)."""
        start, end = self.GetSelection()
        if start == end:
            return
        sizes = {1: 24, 2: 20, 3: 16, 4: 14, 5: 12, 6: 10, 0: 11}
        pt = sizes.get(level, 11)
        attr = wx.TextAttr()
        font: wx.Font
        if self.GetStyle(start, attr):
            font = attr.GetFont()
            if not font.IsOk():
                font = wx.Font(pt, wx.FONTFAMILY_DEFAULT,
                               wx.FONTSTYLE_NORMAL, wx.FONTWEIGHT_NORMAL)
        else:
            font = wx.Font(pt, wx.FONTFAMILY_DEFAULT,
                           wx.FONTSTYLE_NORMAL, wx.FONTWEIGHT_NORMAL)
        font.SetPointSize(pt)
        font.SetWeight(wx.FONTWEIGHT_BOLD if level > 0 else wx.FONTWEIGHT_NORMAL)
        attr.SetFont(font)
        self.SetStyle(start, end, attr)

    def apply_named_style(self, name: str) -> None:
        """No-op: named paragraph styles are not supported by wx.TextCtrl."""

    # ------------------------------------------------------------------
    # File I/O
    # ------------------------------------------------------------------

    def load_file(self, path: str) -> bool:
        """Load an RTF (.rtf) or plain-text file.  Returns True on success."""
        try:
            ok = self.LoadFile(path)
            if ok:
                self.DiscardEdits()
            return ok
        except Exception:
            return False

    def save_file(self, path: str) -> bool:
        """Save as RTF (.rtf) or plain-text.  Returns True on success."""
        try:
            ok = self.SaveFile(path)
            if ok:
                self.DiscardEdits()
            return ok
        except Exception:
            return False

    # ------------------------------------------------------------------
    # Internal helpers
    # ------------------------------------------------------------------

    def _toggle_font_style(
        self,
        weight_toggle: bool = False,
        italic_toggle: bool = False,
        underline_toggle: bool = False,
    ) -> None:
        start, end = self.GetSelection()
        if start == end:
            return
        attr = wx.TextAttr()
        if not self.GetStyle(start, attr):
            return
        font = attr.GetFont()
        if not font.IsOk():
            font = self.GetFont()
        if weight_toggle:
            font.SetWeight(
                wx.FONTWEIGHT_NORMAL
                if font.GetWeight() == wx.FONTWEIGHT_BOLD
                else wx.FONTWEIGHT_BOLD
            )
        if italic_toggle:
            font.SetStyle(
                wx.FONTSTYLE_NORMAL
                if font.GetStyle() == wx.FONTSTYLE_ITALIC
                else wx.FONTSTYLE_ITALIC
            )
        if underline_toggle:
            font.SetUnderlined(not font.GetUnderlined())
        attr.SetFont(font)
        self.SetStyle(start, end, attr)

    # ------------------------------------------------------------------
    # Internal event handlers
    # ------------------------------------------------------------------

    def _on_key_down(self, event: wx.KeyEvent) -> None:
        event.Skip()
