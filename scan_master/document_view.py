"""DocumentView — one AuiNotebook tab containing an image panel and editor.

Each open document is displayed in a DocumentView.  The view owns an
:class:`~scan_master.document.ScanMasterDocument` and is responsible for:

- Displaying the current page image (in :class:`ImagePanel`).
- Displaying and editing the current page RTF (in :class:`~scan_master.editor.ScanMasterEditor`).
- Switching view modes: ``"image"`` / ``"text"`` / ``"both"`` / ``"continuous"``.
- Navigating between pages (saving RTF to the outgoing page, loading into the
  incoming page).

Continuous mode
---------------
When ``VIEW_CONTINUOUS`` is active, all pages are concatenated into a single
editor buffer separated by form-feed characters (``\\x0c``).  RICHEDIT50W
renders each form feed as a full-width horizontal page-break line with no
text label, which is silent to screen readers and visually unambiguous.

:attr:`_page_offsets` maps each 0-based page index to the character position
where that page's text begins in the combined buffer.  :meth:`go_to_page` in
continuous mode simply moves the cursor to the corresponding offset rather
than reloading the editor.  When the user switches back to a single-page mode,
:meth:`_save_from_continuous` splits the buffer at the form-feed characters and
writes each section back to the corresponding :class:`~scan_master.document.DocumentPage`.
"""

from __future__ import annotations

import io
import re

import wx

from scan_master.editor   import ScanMasterEditor
from scan_master.document import ScanMasterDocument, BLANK_RTF

# View mode constants
VIEW_IMAGE      = "image"
VIEW_TEXT       = "text"
VIEW_BOTH       = "both"
VIEW_CONTINUOUS = "continuous"

# Form-feed (U+000C) is used as the page-boundary separator in continuous mode.
# RICHEDIT50W renders \x0c as a full-width horizontal page-break line.
_SEP_RE = re.compile(r'\x0c')


def _rtf_to_plain(rtf: str) -> str:
    """Strip RTF markup and return plain text.

    Handles the full RTF character set:
    - Header groups ``{\\fonttbl…}``, ``{\\colortbl…}``, ``{\\stylesheet…}``,
      ``{\\info…}`` are removed entirely before content extraction so that
      font names and other metadata do not appear in the output.
    - Control words (``\\word`` and ``\\word N``) including uppercase letters
    - Hex escapes (``\\'HH``) decoded to latin-1 characters
    - ``\\par``, ``\\line``, ``\\page``, ``\\sect``, ``\\column`` → newline
    - Nested groups ``{…}``

    This is used only for continuous-view display and plain-text extraction;
    it is not a round-trip RTF serialiser.
    """
    if not rtf or not rtf.strip().startswith('{'):
        return rtf or ""
    try:
        # 0. Remove non-content header groups that would otherwise leak
        #    text into the output (fonttbl, colortbl, stylesheet, info).
        #    These groups occur at the top of the RTF and contain metadata
        #    rather than readable content.  We strip them by finding balanced
        #    {…} groups whose first token matches a known header keyword.
        text = rtf
        _HEADER_KEYWORDS = re.compile(
            r"^\{\\(?:fonttbl|colortbl|stylesheet|info|pict|object|"
            r"datastore|header|footer|headerl|headerr|headerf|"
            r"footerl|footerr|footerf|\*\\[a-zA-Z]+)\b",
            re.S,
        )
        # Iteratively strip top-level {header...} groups
        out_chars: list[str] = []
        i, n = 0, len(text)
        while i < n:
            if text[i] == '{':
                # Peek ahead: is this a header group to skip?
                if _HEADER_KEYWORDS.match(text[i:]):
                    depth = 0
                    j = i
                    while j < n:
                        if text[j] == '{':
                            depth += 1
                        elif text[j] == '}':
                            depth -= 1
                            if depth == 0:
                                i = j + 1
                                break
                        j += 1
                    else:
                        i = j
                    continue
            out_chars.append(text[i])
            i += 1
        text = "".join(out_chars)

        # 1. Decode hex character escapes \\'XX → latin-1 character
        text = re.sub(r"\\'([0-9a-fA-F]{2})",
                      lambda m: chr(int(m.group(1), 16)), text)
        # 2. Paragraph / line / page / section / column breaks → newline
        text = re.sub(r"\\(?:par|line|page|sect|column)\b\s?",
                      "\n", text, flags=re.IGNORECASE)
        # 3. Drop all remaining control words (handles both lower and UPPER).
        #    Use [ \t]? instead of \s? so that newlines inserted in step 2
        #    are not accidentally consumed when they immediately follow a
        #    control word (e.g. \b0\n would otherwise lose the \n).
        text = re.sub(r"\\[a-zA-Z]+[-\d]*[ \t]?", "", text)
        # 4. Drop lone control symbols (\\*, \\;, etc.)
        text = re.sub(r"\\[^a-zA-Z\r\n]", "", text)
        # 5. Drop all braces (RTF group delimiters)
        text = text.replace("{", "").replace("}", "")
        # 6. Collapse runs of spaces/tabs on a single line
        text = re.sub(r"[ \t]+", " ", text)
        # 7. Collapse more than two consecutive newlines to a paragraph break
        text = re.sub(r"\n{3,}", "\n\n", text)
        return text.strip()
    except Exception:
        return rtf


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
    """One tab in the ``wx.aui.AuiNotebook`` — displays one :class:`~scan_master.document.ScanMasterDocument`.

    Layout (VIEW_BOTH)::

        DocumentView (wx.Panel)
        └─ wx.BoxSizer (vertical)
           ├─ ImagePanel   (proportion=1, hidden when VIEW_TEXT)
           └─ ScanMasterEditor (proportion=2, hidden when VIEW_IMAGE)

    In ``VIEW_TEXT`` mode only the editor is visible.
    In ``VIEW_IMAGE`` mode only the image panel is visible.
    In ``VIEW_BOTH`` mode both are stacked vertically.
    """

    def __init__(
        self,
        parent: wx.Window,
        document: ScanMasterDocument | None = None,
    ) -> None:
        super().__init__(parent)
        self._document: ScanMasterDocument = document or ScanMasterDocument()
        self._view_mode: str = VIEW_TEXT
        self._loading: bool = False       # guards re-entrant EVT_TEXT during page load
        self._page_offsets: list[int] = []  # continuous mode: char offset of each page

        self._build_ui()
        self._load_current_page()

    # ------------------------------------------------------------------
    # UI construction
    # ------------------------------------------------------------------

    def _build_ui(self) -> None:
        self._image_panel = ImagePanel(self)
        self._editor      = ScanMasterEditor(self)

        self._content_sizer = wx.BoxSizer(wx.VERTICAL)
        self._content_sizer.Add(self._image_panel, 1, wx.EXPAND)
        self._content_sizer.Add(self._editor,      2, wx.EXPAND)
        self.SetSizer(self._content_sizer)

        # Start in TEXT mode (image panel hidden).
        self._content_sizer.Show(self._image_panel, False)

    # ------------------------------------------------------------------
    # Public API
    # ------------------------------------------------------------------

    def get_editor(self) -> ScanMasterEditor:
        return self._editor

    def get_document(self) -> ScanMasterDocument:
        return self._document

    def get_view_mode(self) -> str:
        return self._view_mode

    def set_view_mode(self, mode: str) -> None:
        """Switch between ``"image"``, ``"text"``, ``"both"``, and ``"continuous"`` view modes."""
        if mode not in (VIEW_IMAGE, VIEW_TEXT, VIEW_BOTH, VIEW_CONTINUOUS):
            return

        # Leaving continuous mode — flush edits back to individual pages.
        if self._view_mode == VIEW_CONTINUOUS and mode != VIEW_CONTINUOUS:
            self._save_from_continuous()

        self._view_mode = mode
        s = self._content_sizer

        if mode == VIEW_CONTINUOUS:
            # Continuous: only the editor is visible; image panel hidden.
            s.Show(self._image_panel, False)
            s.Show(self._editor,      True)
            self.Layout()
            self._build_continuous_content()
            return

        if mode == VIEW_TEXT:
            s.Show(self._image_panel, False)
            s.Show(self._editor,      True)
        elif mode == VIEW_IMAGE:
            s.Show(self._image_panel, True)
            s.Show(self._editor,      False)
        else:  # VIEW_BOTH
            s.Show(self._image_panel, True)
            s.Show(self._editor,      True)
        self.Layout()

    def go_to_page(self, index: int) -> None:
        """Save the current page, then switch to page *index* (0-based).

        In ``VIEW_CONTINUOUS`` mode the editor content is not reloaded; the
        cursor is moved to the character offset where that page begins.
        """
        n = len(self._document.pages)
        if n == 0 or not (0 <= index < n):
            return

        if self._view_mode == VIEW_CONTINUOUS:
            self._document.current_page_index = index
            if index < len(self._page_offsets):
                self._editor.SetInsertionPoint(self._page_offsets[index])
            return

        if index == self._document.current_page_index:
            return
        self._save_current_page()
        self._document.current_page_index = index
        self._load_current_page()

    def save_current_page(self) -> None:
        """Flush editor RTF content into the current :class:`~scan_master.document.DocumentPage`."""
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
        # Only capture changes when the user has actually modified the content.
        # IsModified() is False after load_rtf() / load_dom_page() (both call
        # DiscardEdits()), so this prevents the document being marked dirty
        # solely because RICHEDIT's internal RTF representation differs from
        # the stored page.rtf_content.
        if not self._editor.IsModified():
            return
        try:
            rtf = self._editor.get_rtf()
            if rtf and rtf.strip() and rtf != page.rtf_content:
                page.rtf_content = rtf
                page.is_dirty    = True
                # Sync the DOM page node if the document has a DOM.
                self._sync_dom_from_rtf(page, rtf)
        except Exception:
            pass

    def _sync_dom_from_rtf(self, page, rtf: str) -> None:
        """Parse *rtf* and update the corresponding DOM ``Page`` node.

        Called after RTF content changes so that :attr:`~scan_master.document.ScanMasterDocument.dom`
        stays in sync with the editor.  Silently skipped when no DOM is attached.
        """
        doc = self._document
        if doc.dom is None:
            return
        try:
            from scan_master import dom as dom_module
            page_idx = doc.current_page_index
            if page_idx < len(doc.dom.pages):
                dom_page = dom_module.page_from_rtf(rtf, page_number=page_idx + 1)
                # Preserve layout / image / header / footer from existing DOM page
                existing = doc.dom.pages[page_idx]
                dom_page.layout     = existing.layout
                dom_page.image_path = existing.image_path
                dom_page.header     = existing.header
                dom_page.footer     = existing.footer
                dom_page.lang       = existing.lang
                doc.dom.pages[page_idx] = dom_page
        except Exception:
            pass   # DOM sync is best-effort; do not disrupt editor operation

    def _load_current_page(self) -> None:
        self._loading = True
        try:
            page = self._document.current_page
            if page is None:
                self._editor.load_rtf(BLANK_RTF)
                self._image_panel.set_image(None)
                return

            doc = self._document
            loaded_via_dom = False

            # When the document has a DOM, render directly via the
            # EM_SETCHARFORMAT / EM_SETPARAFORMAT path.  This gives accurate
            # heading sizes, bold/italic, and paragraph spacing without going
            # through RTF serialisation and re-parsing.
            if doc.dom is not None:
                page_idx = doc.current_page_index
                if page_idx < len(doc.dom.pages):
                    try:
                        self._editor.load_dom_page(
                            doc.dom.pages[page_idx], doc.dom.styles
                        )
                        loaded_via_dom = True
                    except Exception:
                        pass   # Fall through to RTF path

            if not loaded_via_dom:
                # RTF path — used for non-DOM documents (.rtf, plain files …)
                rtf = self._get_rtf_for_page(page)
                self._editor.load_rtf(rtf or BLANK_RTF)

            self._image_panel.set_image(page.image)
        finally:
            self._loading = False
        # Place the cursor at the beginning of the newly-loaded page so
        # that a screen reader starts reading from the top.
        wx.CallAfter(self._editor.SetInsertionPoint, 0)

    def _get_rtf_for_page(self, page) -> str:
        """Return RTF content for *page*, regenerating from DOM if needed.

        For documents opened from ``.smdx`` the RTF may be generated on-demand
        from the DOM so that any changes made via DOM APIs are reflected.
        """
        doc = self._document
        if doc.dom is not None:
            page_idx = doc.current_page_index
            if page_idx < len(doc.dom.pages):
                try:
                    from scan_master import dom as dom_module
                    image_data = getattr(doc.dom, "image_data", {})
                    return dom_module.page_to_rtf(
                        doc.dom.pages[page_idx], doc.dom.styles,
                        image_data=image_data,
                    )
                except Exception:
                    pass   # fall through to stored RTF
        return page.rtf_content or BLANK_RTF

    # ------------------------------------------------------------------
    # Continuous document view helpers
    # ------------------------------------------------------------------

    def _build_continuous_content(self) -> None:
        """Concatenate all pages into one editor buffer with separators.

        Populates :attr:`_page_offsets` with the character offset of the
        first character of each page inside the combined string.
        """
        self._page_offsets = []
        total = len(self._document.pages)
        parts: list[str] = []
        offset = 0

        for idx, page in enumerate(self._document.pages):
            self._page_offsets.append(offset)
            text = _rtf_to_plain(page.rtf_content)
            # Separator between pages: form feed renders as a page-break line in RICHEDIT.
            sep = "\x0c" if idx < total - 1 else ""
            segment = text + sep
            parts.append(segment)
            offset += len(segment)

        combined = "".join(parts)
        self._editor.SetValue(combined)
        # Move cursor to the current page's offset
        cur = self._document.current_page_index
        if cur < len(self._page_offsets):
            self._editor.SetInsertionPoint(self._page_offsets[cur])

    def _save_from_continuous(self) -> None:
        """Split the continuous editor buffer back into individual pages.

        Each section between page-separator markers is written back to the
        corresponding :class:`~scan_master.document.DocumentPage` as plain text.
        Silently ignores any mismatch in page counts.
        """
        combined = self._editor.GetValue()
        # Split at the separator markers
        segments = _SEP_RE.split(combined)
        for idx, segment in enumerate(segments):
            if idx >= len(self._document.pages):
                break
            page = self._document.pages[idx]
            text = segment.strip()
            if text != _rtf_to_plain(page.rtf_content).strip():
                # Wrap plain text in minimal RTF for storage
                escaped = text.replace('\\', '\\\\').replace('{', '\\{').replace('}', '\\}')
                page.rtf_content = (
                    r'{\rtf1\ansi\deff0{\fonttbl{\f0\froman\fcharset0 Times New Roman;}}'
                    r'{\f0\fs24 ' + escaped.replace('\n', r'\par ') + r'}}'
                )
                page.is_dirty = True
