"""Scan Master custom status bar — five fields."""

import wx


# Field indices — keep in sync with _setup_fields().
FIELD_STATUS   = 0   # "Ready" / "Saved" / filename
FIELD_POSITION = 1   # "Ln 1, Col 1"
FIELD_WORDS    = 2   # "Words: 0"
FIELD_PAGE     = 3   # "Page 1 of 1"
FIELD_ZOOM     = 4   # "100%"


class ScanMasterStatusBar(wx.StatusBar):
    """Five-field status bar for Scan Master.

    Fields (left to right):
      0 — Document status / path
      1 — Cursor position (line, column)
      2 — Word count
      3 — Page indicator (current / total)
      4 — Zoom level

    Accessibility notes:
    - wx.StatusBar fields are exposed to MSAA/UIA on Windows.
    - Field widths are set proportionally so text is not clipped.
    - SetStatusText() updates the accessible value immediately.
    """

    def __init__(self, parent: wx.Window) -> None:
        super().__init__(parent, style=wx.STB_SIZEGRIP)
        self._setup_fields()

    def _setup_fields(self) -> None:
        self.SetFieldsCount(5)
        # Proportional (-N) and fixed (positive px) widths:
        # Status bar takes the most space; zoom is narrow.
        self.SetStatusWidths([-2, 150, 110, 100, 70])
        self.set_status("Ready")
        self.set_position(1, 1)
        self.set_word_count(0)
        self.set_page(1, 1)
        self.set_zoom(100)

    # ------------------------------------------------------------------
    # Public setters
    # ------------------------------------------------------------------

    def set_status(self, text: str) -> None:
        self.SetStatusText(text, FIELD_STATUS)

    def set_position(self, line: int, col: int) -> None:
        self.SetStatusText(f"Ln {line}, Col {col}", FIELD_POSITION)

    def set_word_count(self, count: int) -> None:
        self.SetStatusText(f"Words: {count}", FIELD_WORDS)

    def set_page(self, current: int, total: int) -> None:
        self.SetStatusText(f"Page {current} of {total}", FIELD_PAGE)

    def set_zoom(self, percent: int) -> None:
        self.SetStatusText(f"{percent}%", FIELD_ZOOM)
