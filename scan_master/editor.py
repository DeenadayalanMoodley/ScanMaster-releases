"""Scan Master rich-text editor widget.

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

# PARAFORMAT2 dwMask bits (Windows SDK RICHEDIT)
_PFM_STARTINDENT    = 0x00000001   # dxStartIndent (twips)
_PFM_RIGHTINDENT    = 0x00000002   # dxRightIndent
_PFM_OFFSET         = 0x00000004   # dxOffset (first-line relative indent)
_PFM_ALIGNMENT      = 0x00000008   # wAlignment
_PFM_TABSTOPS       = 0x00000010   # rgxTabs
_PFM_NUMBERING      = 0x00000020   # wNumbering
_PFM_SPACEBEFORE    = 0x00000040   # dySpaceBefore (twips)
_PFM_SPACEAFTER     = 0x00000080   # dySpaceAfter  (twips)
_PFM_NUMBERINGSTART = 0x00000400   # wNumberingStart (corrected from 0x80)
_PFM_NUMBERINGSTYLE = 0x00002000   # wNumberingStyle

# wAlignment values
_PFA_LEFT    = 1
_PFA_RIGHT   = 2
_PFA_CENTER  = 3
_PFA_JUSTIFY = 4

_PFN_BULLET   = 0x0001
_PFN_ARABIC   = 0x0002
_PFN_LCLETTER = 0x0003
_PFN_UCLETTER = 0x0004
_PFN_LCROMAN  = 0x0005

# CFM_STRIKEOUT / CFE_STRIKEOUT (CHARFORMAT)
_CFM_STRIKEOUT = 0x00000008
_CFE_STRIKEOUT = 0x00000008

# Tab alignment codes (stored in high byte of each rgxTabs entry)
_PFT_LEFT         = 0   # Left-aligned tab (default)
_PFT_RIGHT        = 2   # Right-aligned tab
_PFT_CENTER       = 1   # Centered tab
_PFT_DECIMAL      = 3   # Decimal-aligned tab
_PFT_BAR          = 4   # Bar tab (vertical line marker)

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


class ScanMasterEditor(wx.TextCtrl):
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
        """Apply the named paragraph style from the global StyleRegistry.

        Looks up the style by *name*, builds a :class:`wx.TextAttr` from its
        font/alignment properties, and applies it to the current selection
        (or the whole paragraph when nothing is selected).
        """
        try:
            from scan_master.styles import StyleRegistry
            registry = StyleRegistry()
            registry.apply_style(self, name)
        except Exception:
            pass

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

    def _load_rtf_via_itextdoc(self, rtf_path: str) -> bool:
        """Load an RTF file into RICHEDIT50W via ITextDocument::Open() (COM).

        This is the **only** approach that processes the RTF ``\\stylesheet``
        section so that RICHEDIT50W populates ``UIA_StyleIdAttributeId`` for
        each paragraph — which NVDA reads to announce "heading level N" and
        enable H-key navigation.

        Why not EM_STREAMIN?
            Python ctypes callbacks are not in the Windows CFG (Control Flow
            Guard) bitmap.  riched20.dll terminates the process immediately
            when it attempts an indirect call to a Python callback.

        Why not EM_PASTESPECIAL?
            ``EM_PASTESPECIAL`` treats RTF as a paste *fragment*; RICHEDIT
            strips document-level constructs including ``\\stylesheet`` before
            inserting.  Even if the entire document is selected, the paste path
            never honours the style table.

        This method uses **only COM vtable calls from Python → native code**,
        which is always CFG-safe (CFG only restricts native code → Python).

        Vtable indices (IUnknown 0-2, IDispatch 3-6, ITextDocument 7+):
            [16] Open(VARIANT *pVar, long Flags, long CodePage)
        """
        import os as _os
        import ctypes as _ct

        hwnd = self.GetHandle()
        if not hwnd:
            return False

        _u32 = _ct.WinDLL("user32")
        _u32.SendMessageW.restype  = _ct.c_ssize_t
        _u32.SendMessageW.argtypes = [
            _ct.c_void_p, _ct.c_uint, _ct.c_size_t, _ct.c_void_p
        ]

        # ------------------------------------------------------------------ #
        # Step 1 — obtain IRichEditOle* via EM_GETOLEINTERFACE               #
        # ------------------------------------------------------------------ #
        EM_GETOLEINTERFACE = 0x043C   # WM_USER + 60

        riched_ole = _ct.c_void_p(0)
        _u32.SendMessageW(hwnd, EM_GETOLEINTERFACE, 0, _ct.byref(riched_ole))
        if not riched_ole.value:
            return False

        # Helper: dereference COM object → vtable pointer array.
        def _vtbl(iface_ptr: _ct.c_void_p) -> "_ct.Array[_ct.c_void_p]":
            obj_addr  = iface_ptr.value
            vtbl_addr = _ct.cast(obj_addr, _ct.POINTER(_ct.c_void_p))[0]
            return _ct.cast(vtbl_addr, _ct.POINTER(_ct.c_void_p))

        def _release(iface_ptr: _ct.c_void_p) -> None:
            vtbl = _vtbl(iface_ptr)
            _ct.WINFUNCTYPE(_ct.c_ulong, _ct.c_void_p)(vtbl[2])(iface_ptr.value)

        # ------------------------------------------------------------------ #
        # Step 2 — QueryInterface(IRichEditOle) → ITextDocument             #
        # IID_ITextDocument = {8CC497C0-A1DF-11CE-8098-00AA0047BE5D}        #
        # ------------------------------------------------------------------ #
        class _GUID(_ct.Structure):
            _fields_ = [
                ("Data1", _ct.c_ulong),
                ("Data2", _ct.c_ushort),
                ("Data3", _ct.c_ushort),
                ("Data4", _ct.c_ubyte * 8),
            ]

        iid = _GUID(
            0x8CC497C0, 0xA1DF, 0x11CE,
            (_ct.c_ubyte * 8)(0x80, 0x98, 0x00, 0xAA, 0x00, 0x47, 0xBE, 0x5D),
        )

        vtbl_ole = _vtbl(riched_ole)
        _QI = _ct.WINFUNCTYPE(
            _ct.HRESULT, _ct.c_void_p,
            _ct.POINTER(_GUID), _ct.POINTER(_ct.c_void_p),
        )(vtbl_ole[0])

        itextdoc = _ct.c_void_p(0)
        hr = _QI(riched_ole.value, _ct.byref(iid), _ct.byref(itextdoc))
        _release(riched_ole)

        if hr != 0 or not itextdoc.value:
            return False

        # ------------------------------------------------------------------ #
        # Step 3 — build VARIANT(VT_BSTR) wrapping the RTF file path        #
        # ------------------------------------------------------------------ #
        class _VARIANT(_ct.Structure):
            class _U(_ct.Union):
                _fields_ = [
                    ("bstrVal", _ct.c_void_p),
                    ("_pad",    _ct.c_ulonglong),
                ]
            _fields_ = [
                ("vt",        _ct.c_ushort),
                ("reserved1", _ct.c_ushort),
                ("reserved2", _ct.c_ushort),
                ("reserved3", _ct.c_ushort),
                ("_u",        _U),
            ]

        VT_BSTR = 8
        _oa = _ct.WinDLL("oleaut32")
        _oa.SysAllocString.restype  = _ct.c_void_p
        _oa.SysAllocString.argtypes = [_ct.c_wchar_p]
        _oa.SysFreeString.restype   = None
        _oa.SysFreeString.argtypes  = [_ct.c_void_p]

        bstr = _oa.SysAllocString(rtf_path)
        if not bstr:
            _release(itextdoc)
            return False

        var = _VARIANT()
        var.vt           = VT_BSTR
        var._u.bstrVal   = bstr

        # ------------------------------------------------------------------ #
        # Step 4 — call ITextDocument::Open(pVar, Flags, CodePage)          #
        # vtable index 16 (IUnknown×3 + IDispatch×4 + 9 ITextDocument)      #
        # tomOpenExisting=0x30000  tomRTF=0x20  CP1252=1252                  #
        # ------------------------------------------------------------------ #
        vtbl_doc = _vtbl(itextdoc)
        _Open = _ct.WINFUNCTYPE(
            _ct.HRESULT,
            _ct.c_void_p,           # this
            _ct.POINTER(_VARIANT),  # pVar
            _ct.c_long,             # Flags
            _ct.c_long,             # CodePage
        )(vtbl_doc[16])

        hr = _Open(
            itextdoc.value,
            _ct.byref(var),
            0x30000 | 0x20,   # tomOpenExisting | tomRTF
            1252,
        )

        # ------------------------------------------------------------------ #
        # Step 5 — cleanup                                                    #
        # ------------------------------------------------------------------ #
        _oa.SysFreeString(bstr)
        _release(itextdoc)

        return hr == 0

    def _stream_rtf_at_selection(self, rtf_bytes: bytes) -> bool:
        """Insert RTF at the current selection using the Win32 clipboard.

        Python ctypes callbacks are not registered in Windows' Control Flow
        Guard (CFG) bitmap, so EM_STREAMIN with a Python callback causes
        riched20.dll to terminate the process.  This implementation avoids
        callbacks entirely: it writes RTF to the clipboard and sends
        EM_PASTESPECIAL so the control's own (CFG-safe) paste handler inserts
        the content at the caret or replaces the selection.
        """
        hwnd = self.GetHandle()
        if not hwnd:
            return False

        _k32 = _ctypes.WinDLL("kernel32")
        _u32 = _ctypes.WinDLL("user32")
        _k32.GlobalAlloc.argtypes  = [_ctypes.c_uint, _ctypes.c_size_t]
        _k32.GlobalAlloc.restype   = _ctypes.c_void_p
        _k32.GlobalLock.argtypes   = [_ctypes.c_void_p]
        _k32.GlobalLock.restype    = _ctypes.c_void_p
        _k32.GlobalUnlock.argtypes = [_ctypes.c_void_p]
        _k32.GlobalFree.argtypes   = [_ctypes.c_void_p]
        _u32.RegisterClipboardFormatW.argtypes = [_ctypes.c_wchar_p]
        _u32.RegisterClipboardFormatW.restype  = _ctypes.c_uint
        _u32.OpenClipboard.argtypes   = [_ctypes.c_void_p]
        _u32.EmptyClipboard.argtypes  = []
        _u32.SetClipboardData.argtypes = [_ctypes.c_uint, _ctypes.c_void_p]
        _u32.SetClipboardData.restype  = _ctypes.c_void_p
        _u32.CloseClipboard.argtypes  = []
        _u32.SendMessageW.argtypes = [
            _ctypes.c_void_p, _ctypes.c_uint,
            _ctypes.c_size_t, _ctypes.c_ssize_t,
        ]
        _u32.SendMessageW.restype = _ctypes.c_ssize_t

        CF_RTF          = _u32.RegisterClipboardFormatW("Rich Text Format")
        GMEM_MOVEABLE   = 0x0002
        EM_PASTESPECIAL = 0x0440

        data  = rtf_bytes + b"\x00"
        h_mem = _k32.GlobalAlloc(GMEM_MOVEABLE, len(data))
        if not h_mem:
            return False
        p_mem = _k32.GlobalLock(h_mem)
        if not p_mem:
            _k32.GlobalFree(h_mem)
            return False
        _ctypes.memmove(p_mem, data, len(data))
        _k32.GlobalUnlock(h_mem)

        if not _u32.OpenClipboard(hwnd):
            _k32.GlobalFree(h_mem)
            return False
        _u32.EmptyClipboard()
        ok = bool(_u32.SetClipboardData(CF_RTF, h_mem))
        _u32.CloseClipboard()

        if not ok:
            return False

        _u32.SendMessageW(hwnd, EM_PASTESPECIAL, CF_RTF, 0)
        return True

    # ------------------------------------------------------------------
    # File I/O
    # ------------------------------------------------------------------

    def get_rtf(self) -> str:
        """Return the full document content as an RTF string.

        wx.TextCtrl.LoadFile/SaveFile always treat files as plain text on
        this platform, and EM_STREAMOUT with a Python callback is blocked by
        Windows CFG.  Instead: select-all + WM_COPY puts the rich content on
        the clipboard in "Rich Text Format" which we then read back.
        """
        hwnd = self.GetHandle()
        if not hwnd:
            return ""

        _k32 = _ctypes.WinDLL("kernel32")
        _u32 = _ctypes.WinDLL("user32")
        _k32.GlobalSize.argtypes   = [_ctypes.c_void_p]
        _k32.GlobalSize.restype    = _ctypes.c_size_t
        _k32.GlobalLock.argtypes   = [_ctypes.c_void_p]
        _k32.GlobalLock.restype    = _ctypes.c_void_p
        _k32.GlobalUnlock.argtypes = [_ctypes.c_void_p]
        _u32.RegisterClipboardFormatW.argtypes = [_ctypes.c_wchar_p]
        _u32.RegisterClipboardFormatW.restype  = _ctypes.c_uint
        _u32.OpenClipboard.argtypes   = [_ctypes.c_void_p]
        _u32.GetClipboardData.argtypes = [_ctypes.c_uint]
        _u32.GetClipboardData.restype  = _ctypes.c_void_p
        _u32.CloseClipboard.argtypes  = []
        _u32.SendMessageW.argtypes = [
            _ctypes.c_void_p, _ctypes.c_uint,
            _ctypes.c_size_t, _ctypes.c_ssize_t,
        ]
        _u32.SendMessageW.restype = _ctypes.c_ssize_t

        CF_RTF    = _u32.RegisterClipboardFormatW("Rich Text Format")
        EM_SETSEL = 0x00B1
        WM_COPY   = 0x0301

        # Select all, copy to clipboard, collapse selection back
        pos = self.GetInsertionPoint()
        _u32.SendMessageW(hwnd, EM_SETSEL, 0, -1)
        _u32.SendMessageW(hwnd, WM_COPY,   0,  0)
        self.SetInsertionPoint(pos)

        result = b""
        if _u32.OpenClipboard(hwnd):
            h = _u32.GetClipboardData(CF_RTF)
            if h:
                sz = _k32.GlobalSize(h)
                p  = _k32.GlobalLock(h)
                if p and sz:
                    result = bytes((_ctypes.c_char * sz).from_address(p)).rstrip(b"\x00")
                _k32.GlobalUnlock(h)
            _u32.CloseClipboard()

        return result.decode("latin-1", errors="replace") if result else ""

    def load_rtf(self, rtf: str) -> None:
        """Replace the entire document with *rtf*, preserving ``\\stylesheet``.

        Primary path — ITextDocument::Open() via COM
        ~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~
        Writes the RTF to a temporary ``.rtf`` file, then calls
        ``ITextDocument::Open()`` on the COM interface exposed by
        RICHEDIT50W.  This is equivalent to ``EM_STREAMIN + SF_RTF``
        (full-document load mode) and therefore correctly processes the
        ``\\stylesheet`` section.  RICHEDIT50W then populates
        ``UIA_StyleIdAttributeId`` for every paragraph so that NVDA reads
        style names ("heading level 1", etc.) and exposes H-key navigation.

        Fallback — EM_PASTESPECIAL via clipboard
        ~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~
        Used only when the COM path fails.  ``EM_PASTESPECIAL`` strips
        ``\\stylesheet`` (fragment-paste mode) so UIA styles will not be set,
        but the visual formatting (font size, bold…) is still applied.

        Why not EM_STREAMIN directly?
            Python ctypes callbacks are not in the Windows CFG bitmap.
            riched20.dll terminates the process on the first indirect call.

        Why not LoadFile()?
            wx.TextCtrl.LoadFile() on TE_RICH2 uses SF_TEXT regardless of
            file extension, causing raw RTF control words to appear as text.
        """
        import os as _os
        import tempfile as _tf

        hwnd = self.GetHandle()
        if not hwnd:
            self.Clear()
            self.DiscardEdits()
            return

        rtf_bytes = rtf.encode("latin-1", errors="replace")

        # --- Primary: ITextDocument::Open() ---
        fd, tmp_path = _tf.mkstemp(suffix=".rtf")
        itextdoc_ok = False
        try:
            with _os.fdopen(fd, "wb") as fh:
                fh.write(rtf_bytes)
            itextdoc_ok = self._load_rtf_via_itextdoc(tmp_path)
        except Exception:
            itextdoc_ok = False
        finally:
            try:
                _os.unlink(tmp_path)
            except Exception:
                pass

        if not itextdoc_ok:
            # --- Fallback: select-all + EM_PASTESPECIAL (no stylesheet) ---
            _u32 = _ctypes.WinDLL("user32")
            _u32.SendMessageW.argtypes = [
                _ctypes.c_void_p, _ctypes.c_uint,
                _ctypes.c_size_t, _ctypes.c_ssize_t,
            ]
            _u32.SendMessageW.restype = _ctypes.c_ssize_t
            _u32.SendMessageW(hwnd, 0x00B1, 0, -1)  # EM_SETSEL(0, -1) select all
            self._stream_rtf_at_selection(rtf_bytes)

        self.DiscardEdits()

    def load_dom_page(self, page, styles: dict | None = None) -> None:
        """Load a DOM ``Page`` directly into the editor — no RTF involved.

        Builds plain text from the ``Block``/``Run`` hierarchy, then applies
        character formatting (CHARFORMATW via EM_SETCHARFORMAT) and paragraph
        formatting (PARAFORMAT2 via EM_SETPARAFORMAT) through direct
        RICHEDIT50W API calls.  This gives accurate heading sizes, bold/italic,
        paragraph spacing, and alignment without the round-trip through RTF
        serialisation and parsing.

        Heading styles are rendered correctly because the style object's
        ``font_size`` and ``bold`` are treated as the per-block baseline; run-
        level attributes are OR-ed on top (so a plain run inside Heading 1 is
        still bold and large without requiring the run to carry its own bold
        flag).

        After loading, ``DiscardEdits()`` is called so the control does not
        appear modified.

        Args:
            page:   A ``dom.Page`` object whose ``blocks`` to render.
            styles: ``{name: dom.Style}`` mapping — pass ``doc.dom.styles``.
                    May be ``None``; sensible defaults are used in that case.
        """
        blocks    = getattr(page, "blocks", []) or []
        style_map = styles or {}

        # ------------------------------------------------------------------ #
        # Pass 1 — build plain-text string and formatting tables             #
        # ------------------------------------------------------------------ #
        text_parts: list[str] = []
        # (b_start, b_end, block, style_obj)  — one entry per block
        block_fmt: list[tuple] = []
        # (r_start, r_end, run, style_obj)    — one entry per run with text
        run_fmt: list[tuple] = []
        pos = 0

        for bi, block in enumerate(blocks):
            style_name = getattr(block, "style", "Normal") or "Normal"
            style_obj  = style_map.get(style_name)
            btype      = getattr(block, "block_type", "paragraph") or "paragraph"
            b_start    = pos

            if btype == "image":
                # Render image as an alt-text placeholder line
                alt         = getattr(block, "image_alt", "") or ""
                placeholder = f"[Image: {alt}]" if alt else "[Image]"
                text_parts.append(placeholder)
                run_fmt.append((pos, pos + len(placeholder), None, style_obj))
                pos += len(placeholder)
            else:
                runs = getattr(block, "runs", []) or []
                for run in runs:
                    r_text = getattr(run, "text", "") or ""
                    if r_text:
                        run_fmt.append((pos, pos + len(r_text), run, style_obj))
                        text_parts.append(r_text)
                        pos += len(r_text)

            block_fmt.append((b_start, pos, block, style_obj))

            # Paragraph separator — newline between blocks (not after the last)
            if bi < len(blocks) - 1:
                text_parts.append("\n")
                pos += 1

        plain_text = "".join(text_parts)

        # ------------------------------------------------------------------ #
        # Set content and apply formatting                                     #
        # ------------------------------------------------------------------ #
        self.Freeze()
        try:
            # ChangeValue does NOT fire EVT_TEXT, so dirty tracking is safe.
            self.ChangeValue(plain_text)

            hwnd = self.GetHandle()
            if not hwnd:
                self.DiscardEdits()
                return

            # -------------------------------------------------------------- #
            # Pass 2 — paragraph (block) formatting via PARAFORMAT2          #
            # -------------------------------------------------------------- #
            _ALIGN_MAP = {
                "left":    _PFA_LEFT,
                "right":   _PFA_RIGHT,
                "center":  _PFA_CENTER,
                "centre":  _PFA_CENTER,
                "justify": _PFA_JUSTIFY,
            }

            for (b_start, _b_end, block, style_obj) in block_fmt:
                pf        = _PARAFORMAT2()
                pf.cbSize = _ctypes.sizeof(_PARAFORMAT2)
                pf.dwMask = 0

                # Alignment
                alignment = (
                    getattr(block, "alignment", None)
                    or (getattr(style_obj, "alignment", None) if style_obj else None)
                )
                if alignment:
                    pf.dwMask    |= _PFM_ALIGNMENT
                    pf.wAlignment = _ALIGN_MAP.get(str(alignment).lower(), _PFA_LEFT)

                # Space before / after (twips; 1 pt = 20 tw)
                sb = int(getattr(block, "space_before", 0) or 0)
                if not sb and style_obj:
                    sb = int(getattr(style_obj, "space_before", 0) or 0)
                sa = int(getattr(block, "space_after", 0) or 0)
                if not sa and style_obj:
                    sa = int(getattr(style_obj, "space_after", 0) or 0)
                if sb:
                    pf.dwMask       |= _PFM_SPACEBEFORE
                    pf.dySpaceBefore = sb
                if sa:
                    pf.dwMask      |= _PFM_SPACEAFTER
                    pf.dySpaceAfter = sa

                # Left indent (twips)
                left_indent = int(getattr(block, "indent_left", 0) or 0)
                if left_indent:
                    pf.dwMask       |= _PFM_STARTINDENT
                    pf.dxStartIndent = left_indent

                if pf.dwMask:
                    # Cursor-only (no selection) — EM_SETPARAFORMAT targets the
                    # paragraph that contains the insertion point.
                    self.SetInsertionPoint(b_start)
                    _ctypes.windll.user32.SendMessageW(
                        hwnd, _EM_SETPARAFORMAT, 0, _ctypes.byref(pf)
                    )

            # -------------------------------------------------------------- #
            # Pass 3 — character (run) formatting via CHARFORMATW            #
            # -------------------------------------------------------------- #
            for (r_start, r_end, run, style_obj) in run_fmt:
                if r_start >= r_end:
                    continue

                cf           = _CHARFORMATW()
                cf.cbSize    = _ctypes.sizeof(_CHARFORMATW)
                cf.dwMask    = 0
                cf.dwEffects = 0

                # Bold — style provides the block baseline; run can add it.
                # We OR style + run so a plain Run inside Heading 1 is still
                # bold even when run.bold is False (the dataclass default).
                s_bold = (getattr(style_obj, "bold", False) if style_obj else False) or False
                r_bold = (getattr(run, "bold", False) if run is not None else False) or False
                cf.dwMask |= _CFM_BOLD
                if s_bold or r_bold:
                    cf.dwEffects |= _CFE_BOLD

                # Italic — same OR logic
                s_ital = (getattr(style_obj, "italic", False) if style_obj else False) or False
                r_ital = (getattr(run, "italic", False) if run is not None else False) or False
                cf.dwMask |= _CFM_ITALIC
                if s_ital or r_ital:
                    cf.dwEffects |= _CFE_ITALIC

                # Underline — same OR logic
                s_ul = (getattr(style_obj, "underline", False) if style_obj else False) or False
                r_ul = (getattr(run, "underline", False) if run is not None else False) or False
                cf.dwMask |= _CFM_UNDERLINE
                if s_ul or r_ul:
                    cf.dwEffects |= _CFE_UNDERLINE

                # Strikethrough — run only (styles don't carry strikethrough)
                strike = (getattr(run, "strikethrough", False) if run is not None else False) or False
                cf.dwMask |= _CFM_STRIKEOUT
                if strike:
                    cf.dwEffects |= _CFE_STRIKEOUT

                # Font face — run override, then style, then sensible default
                face = (getattr(run, "font_face", None) if run is not None else None) or None
                if not face and style_obj:
                    face = getattr(style_obj, "font_face", None)
                face = face or "Times New Roman"
                cf.dwMask    |= _CFM_FACE
                cf.szFaceName = face[:31]

                # Font size (points → twips: pt × 20)
                fsize = int((getattr(run, "font_size", 0) if run is not None else 0) or 0)
                if not fsize and style_obj:
                    fsize = int(getattr(style_obj, "font_size", 0) or 0)
                fsize = fsize or 12
                cf.dwMask |= _CFM_SIZE
                cf.yHeight  = fsize * 20

                # Text colour (COLORREF = 0x00BBGGRR)
                colour = (getattr(run, "colour", None) if run is not None else None) or None
                if not colour and style_obj:
                    colour = getattr(style_obj, "colour", None)
                if colour and colour not in ("auto", "automatic", ""):
                    try:
                        if isinstance(colour, str) and colour.startswith("#") and len(colour) == 7:
                            rc = int(colour[1:3], 16)
                            gc = int(colour[3:5], 16)
                            bc = int(colour[5:7], 16)
                            cf.dwMask     |= _CFM_COLOR
                            cf.crTextColor = (bc << 16) | (gc << 8) | rc
                        elif isinstance(colour, (tuple, list)) and len(colour) >= 3:
                            rc, gc, bc = int(colour[0]), int(colour[1]), int(colour[2])
                            cf.dwMask     |= _CFM_COLOR
                            cf.crTextColor = (bc << 16) | (gc << 8) | rc
                        else:
                            cf.dwMask    |= _CFM_COLOR
                            cf.dwEffects |= _CFE_AUTOCOLOR
                    except Exception:
                        cf.dwMask    |= _CFM_COLOR
                        cf.dwEffects |= _CFE_AUTOCOLOR
                else:
                    cf.dwMask    |= _CFM_COLOR
                    cf.dwEffects |= _CFE_AUTOCOLOR

                # Select the run range then apply the character format.
                self.SetSelection(r_start, r_end)
                _ctypes.windll.user32.SendMessageW(
                    hwnd, _EM_SETCHARFORMAT, _SCF_SELECTION, _ctypes.byref(cf)
                )

            # Collapse selection, reset modification flag.
            self.SetInsertionPoint(0)
            self.DiscardEdits()

        finally:
            self.Thaw()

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
    # Navigation helpers
    # ------------------------------------------------------------------

    def go_to_line(self, line_number: int) -> None:
        """Move the caret to the beginning of *line_number* (1-based)."""
        text = self.GetValue()
        lines = text.split('\n')
        n = len(lines)
        idx = max(0, min(line_number - 1, n - 1))
        pos = sum(len(lines[i]) + 1 for i in range(idx))
        pos = min(pos, len(text))
        self.SetInsertionPoint(pos)
        self.ShowPosition(pos)

    # ------------------------------------------------------------------
    # Change Case
    # ------------------------------------------------------------------

    def change_case(self, mode: str) -> None:
        """Transform the case of the selected text.

        *mode* is one of ``"upper"``, ``"lower"``, ``"title"``,
        ``"sentence"``, or ``"toggle"``.  If no text is selected the
        method silently returns.

        Note: this replaces the selection with plain text (formatting is
        not preserved within the replaced range).
        """
        import re as _re
        start, end = self.GetSelection()
        if start == end:
            return
        text = self.GetStringSelection()
        if not text:
            return

        if mode == "upper":
            new_text = text.upper()
        elif mode == "lower":
            new_text = text.lower()
        elif mode == "title":
            new_text = text.title()
        elif mode == "sentence":
            # Lowercase everything, then capitalise after sentence-ending
            # punctuation and at the very start.
            lowered = text.lower()
            new_text = _re.sub(
                r'((?:^|(?<=[.!?])\s+)\S)',
                lambda m: m.group().upper(),
                lowered,
            )
        elif mode == "toggle":
            new_text = text.swapcase()
        else:
            return

        self.Replace(start, end, new_text)

    # ------------------------------------------------------------------
    # Sort lines
    # ------------------------------------------------------------------

    def sort_lines(self, direction: str = "asc",
                   sort_type: str = "alpha") -> None:
        """Sort the selected lines (or all lines if nothing is selected).

        *direction* is ``"asc"`` or ``"desc"``.
        *sort_type* is ``"alpha"`` (case-insensitive) or ``"numeric"``.
        """
        start, end = self.GetSelection()
        if start == end:
            start, end = 0, self.GetLastPosition()

        text = self.GetRange(start, end)
        # Preserve trailing newline if present
        trailing = "\n" if text.endswith("\n") else ""
        if trailing:
            text = text[:-1]

        lines = text.split("\n")

        def _num_key(line: str) -> float:
            stripped = line.strip()
            try:
                return float(stripped)
            except ValueError:
                return float('inf')

        key_fn = _num_key if sort_type == "numeric" else str.casefold
        lines.sort(key=key_fn, reverse=(direction == "desc"))
        self.Replace(start, end, "\n".join(lines) + trailing)

    # ------------------------------------------------------------------
    # Section / column breaks
    # ------------------------------------------------------------------

    def insert_section_break(self) -> bool:
        """Insert an RTF section break (\\sect) at the cursor."""
        return self._stream_rtf_at_selection(b"{\\rtf1\\ansi \\sect\\sectd\\par }")

    def insert_column_break(self) -> bool:
        """Insert an RTF column break (\\column) at the cursor."""
        return self._stream_rtf_at_selection(b"{\\rtf1\\ansi \\column\\par }")

    # ------------------------------------------------------------------
    # Tab stops (PARAFORMAT2)
    # ------------------------------------------------------------------

    def get_tab_stops(self) -> list[tuple[int, int]]:
        """Return the paragraph's current tab stops as a list of (twips, align) tuples.

        *twips* is the tab-stop position (1 inch = 1440 twips).
        *align* is one of the ``_PFT_*`` constants (0=left, 1=center,
        2=right, 3=decimal, 4=bar).
        """
        pf = _PARAFORMAT2()
        pf.cbSize = _ctypes.sizeof(_PARAFORMAT2)
        pf.dwMask = _PFM_TABSTOPS
        _ctypes.windll.user32.SendMessageW(
            self.GetHandle(), _EM_GETPARAFORMAT, 0, _ctypes.byref(pf)
        )
        count = max(0, min(pf.cTabCount, 32))
        return [
            (pf.rgxTabs[i] & 0x00FFFFFF, (pf.rgxTabs[i] >> 24) & 0x0F)
            for i in range(count)
        ]

    def set_tab_stops(self, stops: list[tuple[int, int]]) -> None:
        """Apply *stops* — a list of (twips, align) tuples — to the current paragraph.

        Stops must be in ascending order of position.  The maximum number
        of tab stops supported by RICHEDIT50W is 32.
        """
        pf = _PARAFORMAT2()
        pf.cbSize   = _ctypes.sizeof(_PARAFORMAT2)
        pf.dwMask   = _PFM_TABSTOPS
        pf.cTabCount = min(len(stops), 32)
        for i, (pos, align) in enumerate(stops[:32]):
            pf.rgxTabs[i] = (int(pos) & 0x00FFFFFF) | ((int(align) & 0x0F) << 24)
        _ctypes.windll.user32.SendMessageW(
            self.GetHandle(), _EM_SETPARAFORMAT, 0, _ctypes.byref(pf)
        )

    # ------------------------------------------------------------------
    # Paste helpers
    # ------------------------------------------------------------------

    def paste_plain_text(self) -> None:
        """Paste clipboard text without any formatting."""
        if wx.TheClipboard.Open():
            obj = wx.TextDataObject()
            if wx.TheClipboard.GetData(obj):
                start, end = self.GetSelection()
                if start != end:
                    self.Replace(start, end, obj.GetText())
                else:
                    self.WriteText(obj.GetText())
            wx.TheClipboard.Close()

    def paste_format(self, fmt: wx.DataFormat) -> None:
        """Paste clipboard data in a specific *fmt* format."""
        if fmt == wx.DataFormat(wx.DF_TEXT) or fmt == wx.DataFormat(wx.DF_UNICODETEXT):
            self.paste_plain_text()
            return
        # For RTF: use the existing _stream_rtf_at_selection via clipboard
        if fmt == wx.DataFormat("Rich Text Format"):
            # Already have RTF on clipboard — just send EM_PASTESPECIAL
            hwnd = self.GetHandle()
            if not hwnd:
                return
            import ctypes as _ct
            _u32 = _ct.WinDLL("user32")
            _u32.RegisterClipboardFormatW.argtypes = [_ct.c_wchar_p]
            _u32.RegisterClipboardFormatW.restype  = _ct.c_uint
            _u32.SendMessageW.argtypes = [
                _ct.c_void_p, _ct.c_uint, _ct.c_size_t, _ct.c_ssize_t,
            ]
            _u32.SendMessageW.restype = _ct.c_ssize_t
            CF_RTF = _u32.RegisterClipboardFormatW("Rich Text Format")
            _u32.SendMessageW(hwnd, 0x0440, CF_RTF, 0)  # EM_PASTESPECIAL
            return
        # For bitmap: WM_PASTE (control reads CF_BITMAP / CF_DIB automatically)
        if fmt == wx.DataFormat(wx.DF_BITMAP):
            import ctypes as _ct
            _u32 = _ct.WinDLL("user32")
            _u32.SendMessageW.argtypes = [
                _ct.c_void_p, _ct.c_uint, _ct.c_size_t, _ct.c_ssize_t,
            ]
            _u32.SendMessageW.restype = _ct.c_ssize_t
            _u32.SendMessageW(self.GetHandle(), 0x0302, 0, 0)  # WM_PASTE
            return
        # Fallback: let wx handle it
        self.Paste()

    # ------------------------------------------------------------------
    # Internal event handlers
    # ------------------------------------------------------------------

    def _on_key_down(self, event: wx.KeyEvent) -> None:
        event.Skip()
