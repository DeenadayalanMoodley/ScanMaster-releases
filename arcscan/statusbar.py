"""ArcScan custom status bar."""

import wx


# Field indices — keep in sync with _setup_fields().
FIELD_STATUS   = 0   # "Ready" / "Modified" / filename
FIELD_POSITION = 1   # "Ln 1, Col 1"
FIELD_WORDS    = 2   # "Words: 0"
FIELD_ZOOM     = 3   # "100%"


class ArcScanStatusBar(wx.StatusBar):
    """Four-field status bar for ArcScan.

    Fields (left to right):
      0 — Document status / path
      1 — Cursor position (line, column)
      2 — Word count
      3 — Zoom level

    Accessibility notes:
    - wx.StatusBar fields are exposed to MSAA/UIA on Windows.
    - Field widths are set proportionally so text is not clipped.
    - SetStatusText() calls on any field update the accessible value
      immediately; no custom IAccessible override is needed.
    """

    def __init__(self, parent: wx.Window) -> None:
        super().__init__(parent, style=wx.STB_SIZEGRIP)
        self._setup_fields()

    def _setup_fields(self) -> None:
        self.SetFieldsCount(4)
        # Widths: -2 = 2 parts, -1 = 1 part, fixed 120 px, fixed 80 px
        self.SetStatusWidths([-2, 150, 120, 80])
        self.set_status("Ready")
        self.set_position(1, 1)
        self.set_word_count(0)
        self.set_zoom(100)

    # ------------------------------------------------------------------
    # Public setters — each updates exactly one field
    # ------------------------------------------------------------------

    def set_status(self, text: str) -> None:
        self.SetStatusText(text, FIELD_STATUS)

    def set_position(self, line: int, col: int) -> None:
        self.SetStatusText(f"Ln {line}, Col {col}", FIELD_POSITION)

    def set_word_count(self, count: int) -> None:
        self.SetStatusText(f"Words: {count}", FIELD_WORDS)

    def set_zoom(self, percent: int) -> None:
        self.SetStatusText(f"{percent}%", FIELD_ZOOM)
