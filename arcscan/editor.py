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

# ---------------------------------------------------------------------------
# Windows-only ctypes helpers for paragraph formatting via RICHEDIT50W.
# PARAFORMAT2 is defined once here and reused by apply_bullets, remove_bullets,
# and has_bullets.  The entire block is guarded by platform so it is never
# evaluated on Linux/macOS.
# ---------------------------------------------------------------------------
if wx.Platform == "__WXMSW__":
    import ctypes as _ctypes

    _EM_SETPARAFORMAT = 0x0447   # WM_USER + 71
    _EM_GETPARAFORMAT = 0x043D   # WM_USER + 61
    _PFM_NUMBERING    = 0x00000020
    _PFN_BULLET       = 0x0001

    # Character formatting constants (EM_GETCHARFORMAT / EM_SETCHARFORMAT)
    _EM_GETCHARFORMAT = 0x043A   # WM_USER + 58
    _EM_SETCHARFORMAT = 0x0444   # WM_USER + 68
    _SCF_SELECTION    = 0x0001   # Apply to current selection / caret
    _CFM_BOLD         = 0x00000001
    _CFM_ITALIC       = 0x00000002
    _CFM_UNDERLINE    = 0x00000004
    _CFE_BOLD         = 0x00000001
    _CFE_ITALIC       = 0x00000002
    _CFE_UNDERLINE    = 0x00000004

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
        if wx.Platform != "__WXMSW__":
            return
        self._send_paraformat(enable=True)

    def remove_bullets(self) -> None:
        """Remove bullet-list formatting from the selection via EM_SETPARAFORMAT."""
        if wx.Platform != "__WXMSW__":
            return
        self._send_paraformat(enable=False)

    def has_bullets(self) -> bool:
        """Return True if the paragraph at the cursor currently has bullet formatting."""
        if wx.Platform != "__WXMSW__":
            return False
        pf = _PARAFORMAT2()
        pf.cbSize = _ctypes.sizeof(_PARAFORMAT2)
        _ctypes.windll.user32.SendMessageW(
            self.GetHandle(), _EM_GETPARAFORMAT, 0, _ctypes.byref(pf)
        )
        return bool(pf.dwMask & _PFM_NUMBERING) and pf.wNumbering == _PFN_BULLET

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
        """Return True if the current caret/selection character format is bold."""
        if wx.Platform == "__WXMSW__":
            return bool(self._get_cf_effects() & _CFE_BOLD)
        f = self.get_char_attr().GetFont()
        return f.IsOk() and f.GetWeight() == wx.FONTWEIGHT_BOLD

    def is_italic(self) -> bool:
        """Return True if the current caret/selection character format is italic."""
        if wx.Platform == "__WXMSW__":
            return bool(self._get_cf_effects() & _CFE_ITALIC)
        f = self.get_char_attr().GetFont()
        return f.IsOk() and f.GetStyle() == wx.FONTSTYLE_ITALIC

    def is_underline(self) -> bool:
        """Return True if the current caret/selection character format is underlined."""
        if wx.Platform == "__WXMSW__":
            return bool(self._get_cf_effects() & _CFE_UNDERLINE)
        f = self.get_char_attr().GetFont()
        return f.IsOk() and f.GetUnderlined()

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
            if wx.Platform == "__WXMSW__":
                # No selection: toggle the current typing char format via
                # EM_SETCHARFORMAT(SCF_SELECTION).  This updates RICHEDIT50W's
                # internal current char format so that EM_GETCHARFORMAT(SCF_SELECTION)
                # immediately reflects the new state — wx's SetDefaultStyle does not.
                effects = self._get_cf_effects()
                cf = _CHARFORMATW()
                cf.cbSize = _ctypes.sizeof(_CHARFORMATW)
                if weight_toggle:
                    cf.dwMask |= _CFM_BOLD
                    new_bold = not bool(effects & _CFE_BOLD)
                    if new_bold:
                        cf.dwEffects |= _CFE_BOLD
                if italic_toggle:
                    cf.dwMask |= _CFM_ITALIC
                    new_italic = not bool(effects & _CFE_ITALIC)
                    if new_italic:
                        cf.dwEffects |= _CFE_ITALIC
                if underline_toggle:
                    cf.dwMask |= _CFM_UNDERLINE
                    new_underline = not bool(effects & _CFE_UNDERLINE)
                    if new_underline:
                        cf.dwEffects |= _CFE_UNDERLINE
                _ctypes.windll.user32.SendMessageW(
                    self.GetHandle(), _EM_SETCHARFORMAT, _SCF_SELECTION,
                    _ctypes.byref(cf)
                )
            else:
                # Non-Windows fallback.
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
                self.SetDefaultStyle(attr)

    # ------------------------------------------------------------------
    # Internal event handlers
    # ------------------------------------------------------------------

    def _on_key_down(self, event: wx.KeyEvent) -> None:
        event.Skip()
