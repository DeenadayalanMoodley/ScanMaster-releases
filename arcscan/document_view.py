"""DocumentView — one AuiNotebook tab containing an image panel and editor.

Each open document is displayed in a DocumentView.  The view owns an
:class:`~arcscan.document.ArcScanDocument` and is responsible for:

- Displaying the current page image (in :class:`ImagePanel`).
- Displaying and editing the current page RTF (in :class:`~arcscan.editor.ArcScanEditor`).
- Switching view modes: ``"image"`` / ``"text"`` / ``"both"``.
- Navigating between pages (saving RTF to the outgoing page, loading into the
  incoming page).
"""

from __future__ import annotations

import io

import wx

from arcscan.editor   import ArcScanEditor
from arcscan.document import ArcScanDocument, BLANK_RTF

# View mode constants
VIEW_IMAGE = "image"
VIEW_TEXT  = "text"
VIEW_BOTH  = "both"


class ImagePanel(wx.ScrolledWindow):
    """Scrolled panel that displays a single PIL image or a placeholder."""

    def __init__(self, parent: wx.Window) -> None:
        super().__init__(parent, style=wx.BORDER_NONE)
        self._bmp: wx.Bitmap | None = None
        self.SetBackgroundColour(wx.Colour(48, 48, 48))
        self.SetScrollRate(10, 10)
        self.SetName("Scanned Image")
        self.Bind(wx.EVT_PAINT, self._on_paint)

    def set_image(self, pil_image) -> None:
        """Display *pil_image* (a PIL.Image) or clear the panel if ``None``."""
        if pil_image is None:
            self._bmp = None
            self.SetVirtualSize(0, 0)
            self.Refresh()
            return
        try:
            buf = io.BytesIO()
            pil_image.save(buf, format="PNG")
            buf.seek(0)
            wx_img = wx.Image(buf, type=wx.BITMAP_TYPE_PNG)
            if wx_img.IsOk():
                self._bmp = wx_img.ConvertToBitmap()
                self.SetVirtualSize(self._bmp.GetWidth(), self._bmp.GetHeight())
            else:
                self._bmp = None
                self.SetVirtualSize(0, 0)
        except Exception:
            self._bmp = None
            self.SetVirtualSize(0, 0)
        self.Refresh()

    def _on_paint(self, _event: wx.PaintEvent) -> None:
        dc = wx.PaintDC(self)
        self.DoPrepareDC(dc)
        if self._bmp is not None and self._bmp.IsOk():
            dc.DrawBitmap(self._bmp, 0, 0, False)
        else:
            dc.SetTextForeground(wx.Colour(160, 160, 160))
            dc.DrawLabel(
                "No image for this page",
                self.GetClientRect(),
                wx.ALIGN_CENTER,
            )


class DocumentView(wx.Panel):
    """One tab in the ``wx.aui.AuiNotebook`` — displays one :class:`~arcscan.document.ArcScanDocument`.

    Layout (VIEW_BOTH)::

        DocumentView (wx.Panel)
        └─ wx.BoxSizer (vertical)
           ├─ ImagePanel   (proportion=1, hidden when VIEW_TEXT)
           └─ ArcScanEditor (proportion=2, hidden when VIEW_IMAGE)

    In ``VIEW_TEXT`` mode only the editor is visible.
    In ``VIEW_IMAGE`` mode only the image panel is visible.
    In ``VIEW_BOTH`` mode both are stacked vertically.
    """

    def __init__(
        self,
        parent: wx.Window,
        document: ArcScanDocument | None = None,
    ) -> None:
        super().__init__(parent)
        self._document: ArcScanDocument = document or ArcScanDocument()
        self._view_mode: str = VIEW_TEXT
        self._loading: bool = False   # guards re-entrant EVT_TEXT during page load

        self._build_ui()
        self._load_current_page()

    # ------------------------------------------------------------------
    # UI construction
    # ------------------------------------------------------------------

    def _build_ui(self) -> None:
        self._image_panel = ImagePanel(self)
        self._editor      = ArcScanEditor(self)

        self._content_sizer = wx.BoxSizer(wx.VERTICAL)
        self._content_sizer.Add(self._image_panel, 1, wx.EXPAND)
        self._content_sizer.Add(self._editor,      2, wx.EXPAND)
        self.SetSizer(self._content_sizer)

        # Start in TEXT mode (image panel hidden).
        self._content_sizer.Show(self._image_panel, False)

    # ------------------------------------------------------------------
    # Public API
    # ------------------------------------------------------------------

    def get_editor(self) -> ArcScanEditor:
        return self._editor

    def get_document(self) -> ArcScanDocument:
        return self._document

    def get_view_mode(self) -> str:
        return self._view_mode

    def set_view_mode(self, mode: str) -> None:
        """Switch between ``"image"``, ``"text"``, and ``"both"`` view modes."""
        if mode not in (VIEW_IMAGE, VIEW_TEXT, VIEW_BOTH):
            return
        self._view_mode = mode
        s = self._content_sizer
        if mode == VIEW_TEXT:
            s.Show(self._image_panel, False)
            s.Show(self._editor,      True)
        elif mode == VIEW_IMAGE:
            s.Show(self._image_panel, True)
            s.Show(self._editor,      False)
        else:
            s.Show(self._image_panel, True)
            s.Show(self._editor,      True)
        self.Layout()

    def go_to_page(self, index: int) -> None:
        """Save the current page, then switch to page *index* (0-based)."""
        n = len(self._document.pages)
        if n == 0 or not (0 <= index < n):
            return
        if index == self._document.current_page_index:
            return
        self._save_current_page()
        self._document.current_page_index = index
        self._load_current_page()

    def save_current_page(self) -> None:
        """Flush editor RTF content into the current :class:`~arcscan.document.DocumentPage`."""
        self._save_current_page()

    def update_page_content(self) -> None:
        """Reload the current page from the document model (discards editor edits)."""
        self._load_current_page()

    # ------------------------------------------------------------------
    # Internal helpers
    # ------------------------------------------------------------------

    def _save_current_page(self) -> None:
        if self._loading:
            return
        page = self._document.current_page
        if page is None:
            return
        try:
            rtf = self._editor.get_rtf()
            if rtf and rtf.strip() and rtf != page.rtf_content:
                page.rtf_content = rtf
                page.is_dirty    = True
        except Exception:
            pass

    def _load_current_page(self) -> None:
        self._loading = True
        try:
            page = self._document.current_page
            if page is None:
                self._editor.load_rtf(BLANK_RTF)
                self._image_panel.set_image(None)
                return
            self._editor.load_rtf(page.rtf_content or BLANK_RTF)
            self._image_panel.set_image(page.image)
        finally:
            self._loading = False
