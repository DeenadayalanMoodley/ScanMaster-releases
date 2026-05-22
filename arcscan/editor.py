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

import ctypes as _ctypes
import wx

# ---------------------------------------------------------------------------
# ctypes helpers for RICHEDIT50W paragraph and character formatting.
# ---------------------------------------------------------------------------
_EM_SETPARAFORMAT = 0x0447   # WM_USER + 71
_EM_GETPARAFORMAT = 0x043D   # WM_USER + 61
_PFM_NUMBERING    = 0x00000020
_PFM_NUMBERINGSTART = 0x00000080
_PFM_NUMBERINGSTYLE = 0x00002000
_PFN_BULLET       = 0x0001
_PFN_ARABIC       = 0x0002
_PFN_LCLETTER     = 0x0003
_PFN_UCLETTER     = 0x0004
_PFN_LCROMAN      = 0x0005

# Character formatting constants (EM_GETCHARFORMAT / EM_SETCHARFORMAT)
_EM_GETCHARFORMAT = 0x043A   # WM_USER + 58
_EM_SETCHARFORMAT = 0x0444   # WM_USER + 68
_SCF_SELECTION    = 0x0001   # Apply to current selection / caret
_CFM_BOLD         = 0x00000001
_CFM_ITALIC       = 0x00000002
_CFM_UNDERLINE    = 0x00000004
_CFM_SIZE         = 0x80000000
_CFM_COLOR        = 0x40000000
_CFM_FACE         = 0x20000000
_CFM_OFFSET       = 0x10000000
_CFM_CHARSET      = 0x08000000
_CFE_BOLD         = 0x00000001
_CFE_ITALIC       = 0x00000002
_CFE_UNDERLINE    = 0x00000004
_CFE_AUTOCOLOR    = 0x40000000

# CHARFORMAT2 extended effects (super/subscript, background colour)
_CFE_SUBSCRIPT    = 0x00010000
_CFE_SUPERSCRIPT  = 0x00020000
_CFM_SUBSCRIPT    = 0x00030000   # mask covers both super + sub
_CFM_BACKCOLOR    = 0x04000000   # CHARFORMAT2 background colour mask


class _CHARFORMATW(_ctypes.Structure):
    """CHARFORMATW — first 12 meaningful fields are cbSize/dwMask/dwEffects.
    The full layout (to match sizeof=92) is declared so cbSize is correct."""
    _fields_ = [
        ("cbSize",          _ctypes.c_uint),
        ("dwMask",          _ctypes.c_uint),
        ("dwEffects",       _ctypes.c_uint),
        ("yHeight",         _ctypes.c_int),
        ("yOffset",         _ctypes.c_int),
        ("crTextColor",     _ctypes.c_uint),
        ("bCharSet",        _ctypes.c_ubyte),
        ("bPitchAndFamily", _ctypes.c_ubyte),
        ("szFaceName",      _ctypes.c_wchar * 32),
    ]


class _CHARFORMAT2W(_ctypes.Structure):
    """CHARFORMAT2W — CHARFORMATW extended with background colour, kerning,
    and super/subscript effect flags.  sizeof = 116 bytes on x64 Windows.

    The explicit ``_pad1`` field ensures the ``crBackColor`` field lands at
    offset 96 (4-byte aligned after sSpacing at offset 94), matching MSVC's
    default struct layout.
    """
    _fields_ = [
        ("cbSize",          _ctypes.c_uint),
        ("dwMask",          _ctypes.c_uint),
        ("dwEffects",       _ctypes.c_uint),
        ("yHeight",         _ctypes.c_int),
        ("yOffset",         _ctypes.c_int),
        ("crTextColor",     _ctypes.c_uint),
        ("bCharSet",        _ctypes.c_ubyte),
        ("bPitchAndFamily", _ctypes.c_ubyte),
        ("szFaceName",      _ctypes.c_wchar * 32),
        ("wWeight",         _ctypes.c_ushort),
        ("sSpacing",        _ctypes.c_short),
        ("_pad1",           _ctypes.c_ubyte * 2),
        ("crBackColor",     _ctypes.c_uint),
        ("lcid",            _ctypes.c_ulong),
        ("dwReserved",      _ctypes.c_ulong),
        ("sStyle",          _ctypes.c_short),
        ("wKerning",        _ctypes.c_ushort),
        ("bUnderlineType",  _ctypes.c_ubyte),
        ("bAnimation",      _ctypes.c_ubyte),
        ("bRevAuthor",      _ctypes.c_ubyte),
        ("bReserved1",      _ctypes.c_ubyte),
    ]

class _PARAFORMAT2(_ctypes.Structure):
    _fields_ = [
        ("cbSize",           _ctypes.c_uint),
        ("dwMask",           _ctypes.c_uint),
        ("wNumbering",       _ctypes.c_ushort),
        ("wEffects",         _ctypes.c_ushort),
        ("dxStartIndent",    _ctypes.c_long),
        ("dxRightIndent",    _ctypes.c_long),
        ("dxOffset",         _ctypes.c_long),
        ("wAlignment",       _ctypes.c_ushort),
        ("cTabCount",        _ctypes.c_short),
        ("rgxTabs",          _ctypes.c_long * 32),
        ("dySpaceBefore",    _ctypes.c_long),
        ("dySpaceAfter",     _ctypes.c_long),
        ("dyLineSpacing",    _ctypes.c_long),
        ("sStyle",           _ctypes.c_short),
        ("bLineSpacingRule", _ctypes.c_ubyte),
        ("bOutlineLevel",    _ctypes.c_ubyte),
        ("wShadingWeight",   _ctypes.c_ushort),
        ("wShadingStyle",    _ctypes.c_ushort),
        ("wNumberingStart",  _ctypes.c_ushort),
        ("wNumberingStyle",  _ctypes.c_ushort),
        ("wNumberingTab",    _ctypes.c_ushort),
        ("wBorderSpace",     _ctypes.c_ushort),
        ("wBorderWidth",     _ctypes.c_ushort),
        ("wBorders",         _ctypes.c_ushort),
    ]


def _rtf_escape(text: str) -> str:
    """Escape a plain-text string for embedding inside an RTF fragment."""
    result = []
    for ch in text:
        if ch == "\\":
            result.append("\\\\")
        elif ch == "{":
            result.append("\\{")
        elif ch == "}":
            result.append("\\}")
        elif ch == "\n":
            result.append("\\par ")
        elif ord(ch) > 127:
            result.append(f"\\u{ord(ch)}?")
        elif ord(ch) >= 32:
            result.append(ch)
    return "".join(result)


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
        # EM_SETZOOM (0x04E1) — native RICHEDIT50W zoom message.
        _ctypes.windll.user32.SendMessageW(
            self.GetHandle(), 0x04E1, int(level * 100), 100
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

    def apply_strikethrough(self) -> None:
        """Toggle strikethrough on the current selection."""
        start, end = self.GetSelection()
        if start == end:
            return
        attr = wx.TextAttr()
        if not self.GetStyle(start, attr):
            return
        new_attr = wx.TextAttr()
        new_attr.SetFontStrikethrough(not attr.GetFontStrikethrough())
        self.SetStyle(start, end, new_attr)

    def apply_superscript(self) -> None:
        """Toggle superscript on the current selection or typing format."""
        self._toggle_cf2_effect(_CFE_SUPERSCRIPT)

    def apply_subscript(self) -> None:
        """Toggle subscript on the current selection or typing format."""
        self._toggle_cf2_effect(_CFE_SUBSCRIPT)

    def is_superscript(self) -> bool:
        return bool(self._get_cf2_effects() & _CFE_SUPERSCRIPT)

    def is_subscript(self) -> bool:
        return bool(self._get_cf2_effects() & _CFE_SUBSCRIPT)

    def apply_text_colour(self, colour: wx.Colour) -> None:
        """Set the text colour for the current selection or typing format."""
        cf = _CHARFORMATW()
        cf.cbSize   = _ctypes.sizeof(_CHARFORMATW)
        cf.dwMask   = _CFM_COLOR
        cf.crTextColor = (colour.Blue() << 16) | (colour.Green() << 8) | colour.Red()
        _ctypes.windll.user32.SendMessageW(
            self.GetHandle(), _EM_SETCHARFORMAT, _SCF_SELECTION, _ctypes.byref(cf)
        )

    def reset_text_colour(self) -> None:
        """Reset text colour to automatic (the default foreground colour)."""
        cf = _CHARFORMATW()
        cf.cbSize  = _ctypes.sizeof(_CHARFORMATW)
        cf.dwMask  = _CFM_COLOR
        cf.dwEffects = _CFE_AUTOCOLOR
        _ctypes.windll.user32.SendMessageW(
            self.GetHandle(), _EM_SETCHARFORMAT, _SCF_SELECTION, _ctypes.byref(cf)
        )

    def apply_highlight_colour(self, colour: wx.Colour) -> None:
        """Set the background (highlight) colour for the selection via CHARFORMAT2W."""
        cf2 = _CHARFORMAT2W()
        cf2.cbSize      = _ctypes.sizeof(_CHARFORMAT2W)
        cf2.dwMask      = _CFM_BACKCOLOR
        cf2.crBackColor = (colour.Blue() << 16) | (colour.Green() << 8) | colour.Red()
        _ctypes.windll.user32.SendMessageW(
            self.GetHandle(), _EM_SETCHARFORMAT, _SCF_SELECTION, _ctypes.byref(cf2)
        )

    def apply_font(self, font: wx.Font) -> None:
        """Apply *font* to the current selection, or set as typing default if nothing is selected."""
        start, end = self.GetSelection()
        attr = wx.TextAttr()
        attr.SetFont(font)
        if start == end:
            self.SetDefaultStyle(attr)
        else:
            self.SetStyle(start, end, attr)

    def apply_alignment(self, alignment: int) -> None:
        """Set paragraph alignment for the selection or the current paragraph."""
        start, end = self.GetSelection()
        if start == end:
            start, end = self.get_paragraph_range()
        attr = wx.TextAttr()
        attr.SetAlignment(alignment)
        if start == end:
            self.SetDefaultStyle(attr)
        else:
            self.SetStyle(start, end, attr)

    def apply_paragraph_spacing(self, before: int, after: int, line: int) -> None:
        """Set paragraph spacing on the selection or the current paragraph."""
        start, end = self.GetSelection()
        if start == end:
            start, end = self.get_paragraph_range()
        attr = wx.TextAttr()
        attr.SetParagraphSpacingBefore(before)
        attr.SetParagraphSpacingAfter(after)
        attr.SetLineSpacing(line)
        if start == end:
            self.SetDefaultStyle(attr)
        else:
            self.SetStyle(start, end, attr)

    def apply_indent(self, left: int, right: int, first: int) -> None:
        """Set paragraph indentation on the selection or the current paragraph."""
        start, end = self.GetSelection()
        if start == end:
            start, end = self.get_paragraph_range()
        attr = wx.TextAttr()
        attr.SetLeftIndent(left, first)
        attr.SetRightIndent(right)
        if start == end:
            self.SetDefaultStyle(attr)
        else:
            self.SetStyle(start, end, attr)

    def apply_bullets(self) -> None:
        """Apply bullet-list formatting to the selection via EM_SETPARAFORMAT."""
        self._send_paraformat(enable=True)

    def remove_bullets(self) -> None:
        """Remove bullet-list formatting from the selection via EM_SETPARAFORMAT."""
        self._send_paraformat(enable=False)

    def has_bullets(self) -> bool:
        """Return True if the paragraph at the cursor currently has bullet formatting."""
        pf = _PARAFORMAT2()
        pf.cbSize = _ctypes.sizeof(_PARAFORMAT2)
        _ctypes.windll.user32.SendMessageW(
            self.GetHandle(), _EM_GETPARAFORMAT, 0, _ctypes.byref(pf)
        )
        return bool(pf.dwMask & _PFM_NUMBERING) and pf.wNumbering == _PFN_BULLET

    def apply_numbering(self, style: int = _PFN_ARABIC) -> None:
        """Apply numbered-list formatting to the selection or current paragraph."""
        pf            = _PARAFORMAT2()
        pf.cbSize     = _ctypes.sizeof(_PARAFORMAT2)
        pf.dwMask     = _PFM_NUMBERING | _PFM_NUMBERINGSTART
        pf.wNumbering = style
        pf.wNumberingStart = 1
        _ctypes.windll.user32.SendMessageW(
            self.GetHandle(), _EM_SETPARAFORMAT, 0, _ctypes.byref(pf)
        )

    def remove_numbering(self) -> None:
        """Remove any bullet / numbered-list formatting from the selection."""
        pf            = _PARAFORMAT2()
        pf.cbSize     = _ctypes.sizeof(_PARAFORMAT2)
        pf.dwMask     = _PFM_NUMBERING
        pf.wNumbering = 0
        _ctypes.windll.user32.SendMessageW(
            self.GetHandle(), _EM_SETPARAFORMAT, 0, _ctypes.byref(pf)
        )

    def has_numbering(self) -> bool:
        """Return True if the cursor paragraph is a numbered list."""
        pf = _PARAFORMAT2()
        pf.cbSize = _ctypes.sizeof(_PARAFORMAT2)
        _ctypes.windll.user32.SendMessageW(
            self.GetHandle(), _EM_GETPARAFORMAT, 0, _ctypes.byref(pf)
        )
        return (
            bool(pf.dwMask & _PFM_NUMBERING)
            and pf.wNumbering not in (0, _PFN_BULLET)
        )

    def get_numbering_style(self) -> int:
        """Return the current paragraph numbering style (0 = none, see PFN_* constants)."""
        pf = _PARAFORMAT2()
        pf.cbSize = _ctypes.sizeof(_PARAFORMAT2)
        _ctypes.windll.user32.SendMessageW(
            self.GetHandle(), _EM_GETPARAFORMAT, 0, _ctypes.byref(pf)
        )
        return pf.wNumbering if bool(pf.dwMask & _PFM_NUMBERING) else 0

    def insert_page_break(self) -> bool:
        """Insert a page-break control word at the current cursor position."""
        return self._stream_rtf_at_selection(b"{\\rtf1\\ansi \\page\\par }")

    def insert_footnote_rtf(self, text: str) -> bool:
        """Insert an RTF footnote at the current cursor position."""
        escaped = _rtf_escape(text)
        rtf = f"{{\\rtf1\\ansi {{\\footnote \\pard \\plain {escaped}}}}}"
        return self._stream_rtf_at_selection(rtf.encode("ascii", errors="replace"))

    def insert_endnote_rtf(self, text: str) -> bool:
        """Insert an RTF endnote (\\ftnalt) at the current cursor position."""
        escaped = _rtf_escape(text)
        rtf = f"{{\\rtf1\\ansi {{\\footnote\\ftnalt \\pard \\plain {escaped}}}}}"
        return self._stream_rtf_at_selection(rtf.encode("ascii", errors="replace"))

    def get_char_attr(self) -> wx.TextAttr:
        """Return wx.TextAttr at the current cursor position."""
        pos  = self.GetInsertionPoint()
        attr = wx.TextAttr()
        self.GetStyle(pos, attr)
        return attr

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
    # Find and Replace (Phase 4)
    # ------------------------------------------------------------------

    def find_text(self, find_str: str, flags: int = wx.FR_DOWN) -> bool:
        """Search for *find_str*; select the match and return True if found.

        *flags* is a bitmask of ``wx.FR_DOWN`` (0x1), ``wx.FR_MATCHCASE``
        (0x4), and ``wx.FR_WHOLEWORD`` (0x2) — the same values fired by
        ``wx.FindReplaceDialog`` events.

        When searching forward (``FR_DOWN``), the search starts from the end
        of the current selection.  When searching backward, it starts from the
        start of the selection.  Wraps around automatically if no match is
        found before the document edge.

        Returns True if a match was found and selected.
        """
        import re as _re

        text = self.GetValue()
        if not text or not find_str:
            return False

        forward    = bool(flags & wx.FR_DOWN)
        match_case = bool(flags & wx.FR_MATCHCASE)
        whole_word = bool(flags & wx.FR_WHOLEWORD)

        pattern = _re.escape(find_str)
        if whole_word:
            pattern = r"\b" + pattern + r"\b"
        re_flags = 0 if match_case else _re.IGNORECASE

        try:
            rx = _re.compile(pattern, re_flags)
        except _re.error:
            return False

        sel_start, sel_end = self.GetSelection()

        if forward:
            # Start after the end of the current selection.
            matches = list(rx.finditer(text, sel_end))
            if not matches:
                # Wrap: search from the beginning.
                matches = list(rx.finditer(text, 0))
            if not matches:
                return False
            m = matches[0]
        else:
            # Search backwards: find all matches before current selection start.
            matches = list(rx.finditer(text, 0, sel_start))
            if not matches:
                # Wrap: search from the end.
                matches = list(rx.finditer(text))
            if not matches:
                return False
            m = matches[-1]

        self.SetSelection(m.start(), m.end())
        self.ShowPosition(m.start())
        return True

    def replace_selection(self, replacement: str) -> None:
        """Replace the current selection with *replacement*.

        Does nothing if there is no selection.
        """
        start, end = self.GetSelection()
        if start == end:
            return
        self.Replace(start, end, replacement)

    def replace_all(self, find_str: str, replacement: str,
                    flags: int = wx.FR_DOWN) -> int:
        """Replace every occurrence of *find_str* with *replacement*.

        Uses individual ``Replace()`` calls from end to start so positions
        remain valid and RICHEDIT50W's built-in undo history is preserved
        (the whole operation is undoable in a single Ctrl+Z).

        Returns the number of replacements made.
        """
        import re as _re

        text = self.GetValue()
        if not text or not find_str:
            return 0

        match_case = bool(flags & wx.FR_MATCHCASE)
        whole_word = bool(flags & wx.FR_WHOLEWORD)

        pattern = _re.escape(find_str)
        if whole_word:
            pattern = r"\b" + pattern + r"\b"
        re_flags = 0 if match_case else _re.IGNORECASE

        try:
            rx      = _re.compile(pattern, re_flags)
            matches = list(rx.finditer(text))
        except _re.error:
            return 0

        if not matches:
            return 0

        # Replace from end to start so earlier offsets remain valid.
        for m in reversed(matches):
            self.Replace(m.start(), m.end(), replacement)

        return len(matches)

    # ------------------------------------------------------------------
    # Rich content insertion (Phase 3)
    # ------------------------------------------------------------------

    def insert_table(self, rows: int, cols: int, header: bool) -> bool:
        """Insert a native RICHEDIT50W table via EM_STREAMIN + correctly-formed RTF.

        Each cell is a real RICHEDIT table cell exposed via UIA TableItem pattern,
        so screen readers (NVDA, JAWS, Narrator) announce row N, column N as the
        user presses Tab / Shift+Tab to navigate between cells.

        RTF table structure (one row)::

            \\trowd\\trgaph108\\trleft0
            [per column: \\cellx<right_edge_in_twips>]
            [per cell:   \\pard\\intbl [content]\\cell]
            \\row

        All rows are followed by ``\\pard`` to exit table mode.
        """
        cell_w = 1440   # 1440 twips = 1 inch per column

        # NOTE: border specifications (\clbrdrt etc.) are intentionally omitted.
        # Chained per-column border specs before \cellx trigger a crash in
        # RICHEDIT50W's RTF parser when streamed via EM_STREAMIN+SFF_SELECTION.
        # Borders can be applied programmatically after insertion if needed.
        def _col_defs() -> str:
            # Column definitions: repeated identically for every row.
            return "".join(
                f"\\cellx{(c + 1) * cell_w}" for c in range(cols)
            )

        def _make_row(row_idx: int) -> str:
            is_head = header and row_idx == 0
            # \\trowd resets row defaults; \\trgaph = half-gap between cells.
            row_start = f"\\trowd\\trgaph108\\trleft0{_col_defs()}"
            cells = ""
            for c in range(cols):
                label = (
                    f"Head {c + 1}" if is_head else f"R{row_idx + 1}C{c + 1}"
                )
                if is_head:
                    # \\pard resets paragraph props; \\intbl marks cell content;
                    # \\b / \\b0 apply bold; \\cell ends the cell.
                    cells += f"\\pard\\intbl\\b {label}\\b0\\cell"
                else:
                    cells += f"\\pard\\intbl {label}\\cell"
            return row_start + cells + "\\row"

        all_rows = "".join(_make_row(r) for r in range(rows))
        # Wrap in a minimal complete RTF document.  \\pard after the rows exits
        # table mode so subsequent typing is normal paragraph text.
        rtf_doc = "{\\rtf1\\ansi " + all_rows + "\\pard}"
        return self._stream_rtf_at_selection(rtf_doc.encode("ascii"))

    def insert_image(self, path: str) -> bool:
        """Insert an image at the current caret position as an inline OLE picture.

        Loads the image with ``wx.Image`` (handles BMP, PNG, JPEG, GIF, TIFF and
        more without external dependencies), places it on the Windows clipboard
        as CF_DIB, then sends WM_PASTE (0x0302) to the RICHEDIT50W HWND.
        RICHEDIT50W reads CF_DIB from the clipboard and embeds the bitmap as an
        inline OLE picture object at the current caret/selection.

        The EM_STREAMIN path is deliberately avoided for images: hex-encoding
        pixel data as a ``\\pngblip`` RTF ``\\pict`` block produces payloads
        that are hundreds of kilobytes for typical images, which overflows
        RICHEDIT50W's internal RTF parser buffer in ``SFF_SELECTION`` mode and
        terminates the process with an access violation.
        """
        try:
            wx_img = wx.Image(path, wx.BITMAP_TYPE_ANY)
            if not wx_img.IsOk():
                return False

            bmp = wx_img.ConvertToBitmap()
            if not bmp.IsOk():
                return False

            # Place on clipboard as CF_DIB (device-independent bitmap).
            # wx.BitmapDataObject sets both CF_BITMAP and CF_DIB.
            if not wx.TheClipboard.Open():
                return False
            wx.TheClipboard.SetData(wx.BitmapDataObject(bmp))
            wx.TheClipboard.Close()

            # WM_PASTE: RICHEDIT50W reads CF_DIB and embeds the image as an
            # OLE picture at the caret.  A private WinDLL binding with
            # argtypes prevents 32-bit truncation of HWND / LPARAM on x64.
            _u32 = _ctypes.WinDLL("user32")
            _u32.SendMessageW.argtypes = [
                _ctypes.c_void_p,   # HWND
                _ctypes.c_uint,     # Msg
                _ctypes.c_size_t,   # wParam
                _ctypes.c_ssize_t,  # lParam
            ]
            _u32.SendMessageW.restype = _ctypes.c_ssize_t
            _u32.SendMessageW(self.GetHandle(), 0x0302, 0, 0)  # WM_PASTE
            return True
        except Exception:
            return False

    def _stream_rtf_at_selection(self, rtf_bytes: bytes) -> bool:
        """Insert *rtf_bytes* into the editor at the current selection via EM_STREAMIN.

        Uses ``SFF_SELECTION | SF_RTF`` so the RTF is inserted at the caret
        (or replaces the selection) without touching the rest of the document.

        A private ``WinDLL`` instance is used with explicit ``argtypes`` on
        every Win32 call.  Without ``argtypes``, ctypes defaults to passing
        arguments as ``c_int`` (32-bit), which truncates 64-bit pointer values
        on x64 Windows — including the ``LPARAM`` (``EDITSTREAM *``) passed to
        ``SendMessageW`` and the ``HGLOBAL`` value returned by ``GlobalAlloc``.
        Truncating that pointer makes RICHEDIT50W dereference garbage, causing
        the process-terminating access violation that was observed previously.
        """
        _EM_STREAMIN   = 0x0449   # WM_USER + 73
        _SF_RTF        = 0x0002
        _SFF_SELECTION = 0x8000

        # Private DLL binding; does not mutate the globally-shared windll objects.
        _u32 = _ctypes.WinDLL("user32")
        _u32.SendMessageW.argtypes = [
            _ctypes.c_void_p,   # HWND
            _ctypes.c_uint,     # UINT  uMsg
            _ctypes.c_size_t,   # WPARAM (pointer-sized unsigned)
            _ctypes.c_void_p,   # LPARAM — pointer to EDITSTREAM struct
        ]
        _u32.SendMessageW.restype = _ctypes.c_ssize_t

        # EDITSTREAMCALLBACK:
        #   __stdcall DWORD fn(DWORD_PTR dwCookie, LPBYTE pbBuff, LONG cb, LONG *pcb)
        _EDITSTREAMCALLBACK = _ctypes.WINFUNCTYPE(
            _ctypes.c_ulong,                      # return: DWORD (0 = no error)
            _ctypes.c_void_p,                     # DWORD_PTR dwCookie
            _ctypes.c_void_p,                     # LPBYTE pbBuff  (raw address)
            _ctypes.c_long,                       # LONG cb
            _ctypes.POINTER(_ctypes.c_long),      # LONG *pcb
        )

        state = {"offset": 0}

        def _callback(cookie, buf, cb, pcb):
            # Wrap entire body: Python 3.12 terminates the process for any
            # unhandled exception that escapes a WINFUNCTYPE thunk.
            try:
                remaining = len(rtf_bytes) - state["offset"]
                to_copy   = max(0, min(cb, remaining))
                if to_copy > 0 and buf:   # buf is None when RICHEDIT passes NULL
                    chunk = rtf_bytes[state["offset"]: state["offset"] + to_copy]
                    _ctypes.memmove(buf, chunk, to_copy)
                    state["offset"] += to_copy
                else:
                    to_copy = 0
                pcb[0] = to_copy
                return 0
            except Exception:
                try:
                    pcb[0] = 0
                except Exception:
                    pass
                return 1   # non-zero → RICHEDIT sets dwError and stops streaming

        cb_func = _EDITSTREAMCALLBACK(_callback)

        # EDITSTREAM layout on x64 Windows (LLP64 / sizeof = 24):
        #   offset  0 : DWORD_PTR dwCookie    → c_void_p            (8 bytes)
        #   offset  8 : DWORD     dwError     → c_ulong             (4 bytes)
        #   offset 12 : [4 bytes natural padding for 8-byte pointer alignment]
        #   offset 16 : pfnCallback           → _EDITSTREAMCALLBACK (8 bytes)
        class _EDITSTREAM(_ctypes.Structure):
            _fields_ = [
                ("dwCookie",    _ctypes.c_void_p),
                ("dwError",     _ctypes.c_ulong),
                ("pfnCallback", _EDITSTREAMCALLBACK),
            ]

        es = _EDITSTREAM()
        es.dwCookie    = 0
        es.pfnCallback = cb_func   # ctypes keeps cb_func alive through the struct

        # byref(es) passes the address of es as a c_void_p — correct for LPARAM.
        _u32.SendMessageW(
            self.GetHandle(),
            _EM_STREAMIN,
            _SF_RTF | _SFF_SELECTION,
            _ctypes.byref(es),
        )
        return es.dwError == 0

    # ------------------------------------------------------------------
    # File I/O
    # ------------------------------------------------------------------

    def get_rtf(self) -> str:
        """Stream out the full document as an RTF string via EM_STREAMOUT.

        Returns an empty string on failure.
        """
        _EM_STREAMOUT = 0x044A   # WM_USER + 74
        _SF_RTF = 0x0002

        buf = bytearray()

        _EDITSTREAMCALLBACK = _ctypes.WINFUNCTYPE(
            _ctypes.c_ulong,
            _ctypes.c_void_p,   # dwCookie
            _ctypes.c_void_p,   # pbBuff  — address of data from RICHEDIT
            _ctypes.c_long,     # cb      — bytes written into pbBuff
            _ctypes.POINTER(_ctypes.c_long),  # pcb — bytes we consumed
        )

        def _callback(cookie, pbuf, cb, pcb):
            try:
                if pbuf and cb > 0:
                    raw = (_ctypes.c_char * cb).from_address(pbuf)
                    buf.extend(bytes(raw))
                pcb[0] = cb
                return 0
            except Exception:
                try:
                    pcb[0] = 0
                except Exception:
                    pass
                return 1

        cb_func = _EDITSTREAMCALLBACK(_callback)

        class _EDITSTREAM(_ctypes.Structure):
            _fields_ = [
                ("dwCookie",    _ctypes.c_void_p),
                ("dwError",     _ctypes.c_ulong),
                ("pfnCallback", _EDITSTREAMCALLBACK),
            ]

        es = _EDITSTREAM()
        es.dwCookie    = 0
        es.pfnCallback = cb_func

        _u32 = _ctypes.WinDLL("user32")
        _u32.SendMessageW.argtypes = [
            _ctypes.c_void_p,
            _ctypes.c_uint,
            _ctypes.c_size_t,
            _ctypes.c_void_p,
        ]
        _u32.SendMessageW.restype = _ctypes.c_ssize_t

        _u32.SendMessageW(
            self.GetHandle(),
            _EM_STREAMOUT,
            _SF_RTF,
            _ctypes.byref(es),
        )

        return buf.decode("latin-1", errors="replace")

    def load_rtf(self, rtf: str) -> None:
        """Replace the entire document with *rtf* via EM_STREAMIN.

        Unlike :meth:`_stream_rtf_at_selection`, this replaces the whole
        document (no ``SFF_SELECTION`` flag) and clears the undo history.
        """
        _EM_STREAMIN = 0x0449   # WM_USER + 73
        _SF_RTF = 0x0002

        rtf_bytes = rtf.encode("latin-1", errors="replace")

        _EDITSTREAMCALLBACK = _ctypes.WINFUNCTYPE(
            _ctypes.c_ulong,
            _ctypes.c_void_p,
            _ctypes.c_void_p,
            _ctypes.c_long,
            _ctypes.POINTER(_ctypes.c_long),
        )

        state = {"offset": 0}

        def _callback(cookie, buf, cb, pcb):
            try:
                remaining = len(rtf_bytes) - state["offset"]
                to_copy   = max(0, min(cb, remaining))
                if to_copy > 0 and buf:
                    chunk = rtf_bytes[state["offset"]: state["offset"] + to_copy]
                    _ctypes.memmove(buf, chunk, to_copy)
                    state["offset"] += to_copy
                else:
                    to_copy = 0
                pcb[0] = to_copy
                return 0
            except Exception:
                try:
                    pcb[0] = 0
                except Exception:
                    pass
                return 1

        cb_func = _EDITSTREAMCALLBACK(_callback)

        class _EDITSTREAM(_ctypes.Structure):
            _fields_ = [
                ("dwCookie",    _ctypes.c_void_p),
                ("dwError",     _ctypes.c_ulong),
                ("pfnCallback", _EDITSTREAMCALLBACK),
            ]

        es = _EDITSTREAM()
        es.dwCookie    = 0
        es.pfnCallback = cb_func

        _u32 = _ctypes.WinDLL("user32")
        _u32.SendMessageW.argtypes = [
            _ctypes.c_void_p,
            _ctypes.c_uint,
            _ctypes.c_size_t,
            _ctypes.c_void_p,
        ]
        _u32.SendMessageW.restype = _ctypes.c_ssize_t

        _u32.SendMessageW(
            self.GetHandle(),
            _EM_STREAMIN,
            _SF_RTF,
            _ctypes.byref(es),
        )
        self.DiscardEdits()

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

    def _get_cf2_effects(self) -> int:
        """Read dwEffects from EM_GETCHARFORMAT(SCF_SELECTION) using CHARFORMAT2W."""
        cf2 = _CHARFORMAT2W()
        cf2.cbSize = _ctypes.sizeof(_CHARFORMAT2W)
        _ctypes.windll.user32.SendMessageW(
            self.GetHandle(), _EM_GETCHARFORMAT, _SCF_SELECTION, _ctypes.byref(cf2)
        )
        return cf2.dwEffects

    def _toggle_cf2_effect(self, effect_flag: int) -> None:
        """Toggle a CHARFORMAT2W dwEffects bit on the current selection."""
        cf2 = _CHARFORMAT2W()
        cf2.cbSize = _ctypes.sizeof(_CHARFORMAT2W)
        _ctypes.windll.user32.SendMessageW(
            self.GetHandle(), _EM_GETCHARFORMAT, _SCF_SELECTION, _ctypes.byref(cf2)
        )
        new_cf2 = _CHARFORMAT2W()
        new_cf2.cbSize  = _ctypes.sizeof(_CHARFORMAT2W)
        new_cf2.dwMask  = _CFM_SUBSCRIPT   # covers both CFE_SUBSCRIPT | CFE_SUPERSCRIPT
        if not (cf2.dwEffects & effect_flag):
            new_cf2.dwEffects = effect_flag
        # else dwEffects = 0 → clear the effect
        _ctypes.windll.user32.SendMessageW(
            self.GetHandle(), _EM_SETCHARFORMAT, _SCF_SELECTION, _ctypes.byref(new_cf2)
        )

    def get_paragraph_range(self) -> tuple[int, int]:
        """Return (start, end) character positions for the current paragraph."""
        pos  = self.GetInsertionPoint()
        text = self.GetValue()
        start = text.rfind('\n', 0, pos)
        start = 0 if start == -1 else start + 1
        end   = text.find('\n', pos)
        end   = len(text) if end == -1 else end
        return start, end

    def _send_paraformat(self, enable: bool) -> None:
        """Send EM_SETPARAFORMAT to set or clear bullet numbering."""
        pf           = _PARAFORMAT2()
        pf.cbSize    = _ctypes.sizeof(_PARAFORMAT2)
        pf.dwMask    = _PFM_NUMBERING
        pf.wNumbering = _PFN_BULLET if enable else 0
        _ctypes.windll.user32.SendMessageW(
            self.GetHandle(), _EM_SETPARAFORMAT, 0, _ctypes.byref(pf)
        )

    def is_bold(self) -> bool:
        return bool(self._get_cf_effects() & _CFE_BOLD)

    def is_italic(self) -> bool:
        return bool(self._get_cf_effects() & _CFE_ITALIC)

    def is_underline(self) -> bool:
        return bool(self._get_cf_effects() & _CFE_UNDERLINE)

    def _get_cf_effects(self) -> int:
        """Read dwEffects from EM_GETCHARFORMAT(SCF_SELECTION).

        Returns the character effects flags for the current selection or
        (when nothing is selected) the current typing format at the caret.
        This is the authoritative RICHEDIT50W way to query bold/italic/underline
        state — it is correct at end-of-document, after explicit format toggles,
        and after cursor movement into differently-styled text.
        """
        cf = _CHARFORMATW()
        cf.cbSize = _ctypes.sizeof(_CHARFORMATW)
        _ctypes.windll.user32.SendMessageW(
            self.GetHandle(), _EM_GETCHARFORMAT, _SCF_SELECTION, _ctypes.byref(cf)
        )
        return cf.dwEffects

    def _toggle_font_style(
        self,
        weight_toggle: bool = False,
        italic_toggle: bool = False,
        underline_toggle: bool = False,
    ) -> None:
        start, end = self.GetSelection()
        has_selection = start != end

        if has_selection:
            # Apply to the explicit selection via wx SetStyle.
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
        else:
            # No selection: toggle the current typing char format via
            # EM_SETCHARFORMAT(SCF_SELECTION).  This updates RICHEDIT50W's
            # internal current char format so that EM_GETCHARFORMAT(SCF_SELECTION)
            # immediately reflects the new state — wx's SetDefaultStyle does not.
            effects = self._get_cf_effects()
            cf = _CHARFORMATW()
            cf.cbSize = _ctypes.sizeof(_CHARFORMATW)
            if weight_toggle:
                cf.dwMask |= _CFM_BOLD
                if not bool(effects & _CFE_BOLD):
                    cf.dwEffects |= _CFE_BOLD
            if italic_toggle:
                cf.dwMask |= _CFM_ITALIC
                if not bool(effects & _CFE_ITALIC):
                    cf.dwEffects |= _CFE_ITALIC
            if underline_toggle:
                cf.dwMask |= _CFM_UNDERLINE
                if not bool(effects & _CFE_UNDERLINE):
                    cf.dwEffects |= _CFE_UNDERLINE
            _ctypes.windll.user32.SendMessageW(
                self.GetHandle(), _EM_SETCHARFORMAT, _SCF_SELECTION,
                _ctypes.byref(cf)
            )

    # ------------------------------------------------------------------
    # Internal event handlers
    # ------------------------------------------------------------------

    def _on_key_down(self, event: wx.KeyEvent) -> None:
        event.Skip()
