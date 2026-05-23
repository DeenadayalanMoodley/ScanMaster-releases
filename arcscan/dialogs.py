"""ArcScan custom dialogs.

ParagraphDialog        -- paragraph alignment, indent, and spacing settings.
StylesDialog           -- manage named styles (list all, create, edit, delete).
StyleEditDialog        -- sub-dialog for creating or editing a single style.
TableDialog            -- table dimensions before insertion (Phase 3).
HyperlinkDialog        -- display text and URL for hyperlink insertion (Phase 3).
SymbolDialog           -- Unicode symbol/character picker (Phase 3).
NoteDialog             -- footnote / endnote text entry (Phase 3).
WordCountDialog        -- document statistics (Phase 4).
SpellCheckDialog       -- interactive spell checker via pyenchant (Phase 4).
PreferencesDialog      -- application preferences with General and Spelling tabs (Phase 4).
HeaderFooterDialog     -- document header and footer text (Phase FMT).
BulletsNumberingDialog -- choose bullet or numbered list style (Phase FMT).
SpeechSettingsDialog   -- SAPI voice tree, rate/volume, profiles, pronunciation dict (Phase SPEECH).
"""

import os
import threading
import urllib.request

import wx

from arcscan.styles import StyleRegistry, BUILTIN_NAMES


# ---------------------------------------------------------------------------
# ParagraphDialog
# ---------------------------------------------------------------------------

class ParagraphDialog(wx.Dialog):
    """Dialog for setting paragraph alignment, indentation, and spacing.

    Pre-populated from the ``wx.TextAttr`` passed at construction.
    After the user clicks OK, retrieve settings via:
        - ``get_alignment()``
        - ``get_indent()``   → (left, right, first_line)
        - ``get_spacing()``  → (before, after, line)

    Accessibility notes:
    - Every spinner has a preceding StaticText label and SetName().
    - Radio buttons use wx.RB_GROUP so the group is announced as a set.
    - All controls are reached by Tab in logical order.
    """

    def __init__(self, parent: wx.Window, attr: wx.TextAttr) -> None:
        super().__init__(
            parent,
            title="Paragraph",
            style=wx.DEFAULT_DIALOG_STYLE | wx.RESIZE_BORDER,
        )
        self._init_controls(attr)
        self._layout()
        self.Fit()
        self.SetMinSize(self.GetSize())
        self.CenterOnParent()
        wx.CallAfter(self._rb_left.SetFocus)

    # ------------------------------------------------------------------
    # Construction
    # ------------------------------------------------------------------

    def _init_controls(self, attr: wx.TextAttr) -> None:
        # --- Alignment section -----------------------------------------
        # Child controls are parented to their StaticBox (not the dialog) so
        # that the Windows GROUPBOX control does not render over them in
        # wxPython 4.2+ on Windows.
        self._align_box  = wx.StaticBox(self, label="Alignment")
        self._rb_left    = wx.RadioButton(self._align_box, label="&Left",      style=wx.RB_GROUP)
        self._rb_centre  = wx.RadioButton(self._align_box, label="&Centre")
        self._rb_right   = wx.RadioButton(self._align_box, label="&Right")
        self._rb_justify = wx.RadioButton(self._align_box, label="&Justified")

        alignment = (
            attr.GetAlignment()
            if attr.HasAlignment()
            else wx.TEXT_ALIGNMENT_LEFT
        )
        _align_rb_map = {
            wx.TEXT_ALIGNMENT_LEFT:      self._rb_left,
            wx.TEXT_ALIGNMENT_CENTRE:    self._rb_centre,
            wx.TEXT_ALIGNMENT_RIGHT:     self._rb_right,
            wx.TEXT_ALIGNMENT_JUSTIFIED: self._rb_justify,
        }
        _align_rb_map.get(alignment, self._rb_left).SetValue(True)

        # --- Indent section --------------------------------------------
        self._indent_box = wx.StaticBox(self, label="Indent")

        left_val  = attr.GetLeftIndent()    if attr.HasLeftIndent()    else 0
        right_val = attr.GetRightIndent()   if attr.HasRightIndent()   else 0
        first_val = attr.GetLeftSubIndent() if attr.HasLeftIndent()    else 0

        self._lbl_left  = wx.StaticText(self._indent_box, label="&Left:")
        self._spin_left = wx.SpinCtrl(self._indent_box, min=0, max=10000, initial=left_val)
        self._spin_left.SetName("Indent Left")

        self._lbl_right  = wx.StaticText(self._indent_box, label="&Right:")
        self._spin_right = wx.SpinCtrl(self._indent_box, min=0, max=10000, initial=right_val)
        self._spin_right.SetName("Indent Right")

        self._lbl_first  = wx.StaticText(self._indent_box, label="&First line:")
        self._spin_first = wx.SpinCtrl(self._indent_box, min=-10000, max=10000, initial=first_val)
        self._spin_first.SetName("Indent First Line")

        # --- Spacing section ------------------------------------------
        self._spacing_box = wx.StaticBox(self, label="Spacing")

        before_val = attr.GetParagraphSpacingBefore() if attr.HasParagraphSpacingBefore() else 0
        after_val  = attr.GetParagraphSpacingAfter()  if attr.HasParagraphSpacingAfter()  else 0
        line_val   = attr.GetLineSpacing()             if attr.HasLineSpacing()            else 0

        self._lbl_before  = wx.StaticText(self._spacing_box, label="&Before:")
        self._spin_before = wx.SpinCtrl(self._spacing_box, min=0, max=10000, initial=before_val)
        self._spin_before.SetName("Spacing Before")

        self._lbl_after  = wx.StaticText(self._spacing_box, label="&After:")
        self._spin_after = wx.SpinCtrl(self._spacing_box, min=0, max=10000, initial=after_val)
        self._spin_after.SetName("Spacing After")

        self._lbl_line  = wx.StaticText(self._spacing_box, label="&Line:")
        self._spin_line = wx.SpinCtrl(self._spacing_box, min=0, max=10000, initial=line_val)
        self._spin_line.SetName("Line Spacing")

    def _layout(self) -> None:
        outer = wx.BoxSizer(wx.VERTICAL)

        # Alignment row
        align_sizer = wx.StaticBoxSizer(self._align_box, wx.HORIZONTAL)
        for rb in (self._rb_left, self._rb_centre, self._rb_right, self._rb_justify):
            align_sizer.Add(rb, 0, wx.ALL, 6)
        outer.Add(align_sizer, 0, wx.EXPAND | wx.ALL, 8)

        # Indent grid
        indent_sizer = wx.StaticBoxSizer(self._indent_box, wx.VERTICAL)
        ig = wx.FlexGridSizer(rows=3, cols=2, vgap=6, hgap=8)
        ig.AddGrowableCol(1, 1)
        ig.Add(self._lbl_left,   0, wx.ALIGN_CENTER_VERTICAL)
        ig.Add(self._spin_left,  1, wx.EXPAND)
        ig.Add(self._lbl_right,  0, wx.ALIGN_CENTER_VERTICAL)
        ig.Add(self._spin_right, 1, wx.EXPAND)
        ig.Add(self._lbl_first,  0, wx.ALIGN_CENTER_VERTICAL)
        ig.Add(self._spin_first, 1, wx.EXPAND)
        indent_sizer.Add(ig, 1, wx.EXPAND | wx.ALL, 6)
        outer.Add(indent_sizer, 0, wx.EXPAND | wx.LEFT | wx.RIGHT | wx.BOTTOM, 8)

        # Spacing grid
        spacing_sizer = wx.StaticBoxSizer(self._spacing_box, wx.VERTICAL)
        sg = wx.FlexGridSizer(rows=3, cols=2, vgap=6, hgap=8)
        sg.AddGrowableCol(1, 1)
        sg.Add(self._lbl_before,  0, wx.ALIGN_CENTER_VERTICAL)
        sg.Add(self._spin_before, 1, wx.EXPAND)
        sg.Add(self._lbl_after,   0, wx.ALIGN_CENTER_VERTICAL)
        sg.Add(self._spin_after,  1, wx.EXPAND)
        sg.Add(self._lbl_line,    0, wx.ALIGN_CENTER_VERTICAL)
        sg.Add(self._spin_line,   1, wx.EXPAND)
        spacing_sizer.Add(sg, 1, wx.EXPAND | wx.ALL, 6)
        outer.Add(spacing_sizer, 0, wx.EXPAND | wx.LEFT | wx.RIGHT | wx.BOTTOM, 8)

        # Standard OK / Cancel
        outer.Add(self.CreateButtonSizer(wx.OK | wx.CANCEL), 0, wx.EXPAND | wx.ALL, 8)
        self.SetSizer(outer)
        outer.SetMinSize(wx.Size(380, -1))

    # ------------------------------------------------------------------
    # Result accessors
    # ------------------------------------------------------------------

    def get_alignment(self) -> int:
        """Return the selected wx.TEXT_ALIGNMENT_* constant."""
        if self._rb_centre.GetValue():
            return wx.TEXT_ALIGNMENT_CENTRE
        if self._rb_right.GetValue():
            return wx.TEXT_ALIGNMENT_RIGHT
        if self._rb_justify.GetValue():
            return wx.TEXT_ALIGNMENT_JUSTIFIED
        return wx.TEXT_ALIGNMENT_LEFT

    def get_indent(self) -> tuple[int, int, int]:
        """Return (left, right, first_line) indent values."""
        return (
            self._spin_left.GetValue(),
            self._spin_right.GetValue(),
            self._spin_first.GetValue(),
        )

    def get_spacing(self) -> tuple[int, int, int]:
        """Return (before, after, line) spacing values."""
        return (
            self._spin_before.GetValue(),
            self._spin_after.GetValue(),
            self._spin_line.GetValue(),
        )


# ---------------------------------------------------------------------------
# StyleEditDialog  (sub-dialog used by StylesDialog)
# ---------------------------------------------------------------------------

class StyleEditDialog(wx.Dialog):
    """Sub-dialog for creating or editing a single named style."""

    _ALIGN_LABELS = ["Left", "Centre", "Right", "Justified"]
    # Maps choice index → wx.TEXT_ALIGNMENT_* value.
    _ALIGN_IDX_TO_VAL = {0: 1, 1: 2, 2: 3, 3: 4}
    # Maps wx.TEXT_ALIGNMENT_* value → choice index.
    _ALIGN_VAL_TO_IDX = {1: 0, 2: 1, 3: 2, 4: 3}

    def __init__(
        self,
        parent: wx.Window,
        style: dict | None = None,
        name_editable: bool = True,
    ) -> None:
        title = "Edit Style" if style else "New Style"
        super().__init__(parent, title=title, style=wx.DEFAULT_DIALOG_STYLE)
        self._init_controls(style or {}, name_editable)
        self._layout()
        self.Fit()
        self.SetMinSize(self.GetSize())
        self.CenterOnParent()
        wx.CallAfter(self._txt_name.SetFocus)

    def _init_controls(self, style: dict, name_editable: bool) -> None:
        self._lbl_name = wx.StaticText(self, label="Style &name:")
        self._txt_name = wx.TextCtrl(self, value=style.get("name", ""))
        self._txt_name.SetName("Style Name")
        self._txt_name.Enable(name_editable)

        font_names = sorted(wx.FontEnumerator.GetFacenames())
        self._lbl_face = wx.StaticText(self, label="&Font:")
        self._cb_face  = wx.ComboBox(
            self,
            value=style.get("font_face", "Times New Roman"),
            choices=font_names,
            style=wx.CB_DROPDOWN,
        )
        self._cb_face.SetName("Font Face")

        self._lbl_size = wx.StaticText(self, label="&Size:")
        self._sp_size  = wx.SpinCtrl(
            self, min=1, max=999, initial=style.get("font_size", 12)
        )
        self._sp_size.SetName("Font Size")

        self._chk_bold      = wx.CheckBox(self, label="&Bold")
        self._chk_italic    = wx.CheckBox(self, label="&Italic")
        self._chk_underline = wx.CheckBox(self, label="&Underline")
        self._chk_bold.SetValue(style.get("bold",      False))
        self._chk_italic.SetValue(style.get("italic",   False))
        self._chk_underline.SetValue(style.get("underline", False))

        self._lbl_align = wx.StaticText(self, label="&Alignment:")
        self._ch_align  = wx.Choice(self, choices=self._ALIGN_LABELS)
        self._ch_align.SetName("Alignment")
        self._ch_align.SetSelection(
            self._ALIGN_VAL_TO_IDX.get(style.get("alignment", 1), 0)
        )

    def _layout(self) -> None:
        grid = wx.FlexGridSizer(rows=0, cols=2, vgap=6, hgap=8)
        grid.AddGrowableCol(1, 1)
        grid.Add(self._lbl_name,  0, wx.ALIGN_CENTER_VERTICAL)
        grid.Add(self._txt_name,  1, wx.EXPAND)
        grid.Add(self._lbl_face,  0, wx.ALIGN_CENTER_VERTICAL)
        grid.Add(self._cb_face,   1, wx.EXPAND)
        grid.Add(self._lbl_size,  0, wx.ALIGN_CENTER_VERTICAL)
        grid.Add(self._sp_size,   1, wx.EXPAND)
        grid.Add(self._lbl_align, 0, wx.ALIGN_CENTER_VERTICAL)
        grid.Add(self._ch_align,  1, wx.EXPAND)

        chk_row = wx.BoxSizer(wx.HORIZONTAL)
        chk_row.Add(self._chk_bold,      0, wx.RIGHT, 8)
        chk_row.Add(self._chk_italic,    0, wx.RIGHT, 8)
        chk_row.Add(self._chk_underline, 0)
        grid.Add(wx.StaticText(self, label=""), 0)
        grid.Add(chk_row, 0)

        outer = wx.BoxSizer(wx.VERTICAL)
        outer.Add(grid, 0, wx.EXPAND | wx.ALL, 12)
        outer.Add(self.CreateButtonSizer(wx.OK | wx.CANCEL), 0, wx.EXPAND | wx.ALL, 8)
        self.SetSizer(outer)
        outer.SetMinSize(wx.Size(360, -1))

    def get_style_dict(self) -> dict:
        """Return the style data as a plain dict."""
        return {
            "name":      self._txt_name.GetValue().strip(),
            "font_face": self._cb_face.GetValue().strip(),
            "font_size": self._sp_size.GetValue(),
            "bold":      self._chk_bold.GetValue(),
            "italic":    self._chk_italic.GetValue(),
            "underline": self._chk_underline.GetValue(),
            "alignment": self._ALIGN_IDX_TO_VAL.get(self._ch_align.GetSelection(), 1),
        }


# ---------------------------------------------------------------------------
# StylesDialog
# ---------------------------------------------------------------------------

class StylesDialog(wx.Dialog):
    """Dialog for managing named ArcScan styles.

    Displays all built-in and user styles from a ``StyleRegistry``.

    - Select a style and click OK to apply it to the current selection.
    - New: opens ``StyleEditDialog`` to create a new user style.
    - Edit: opens ``StyleEditDialog`` pre-populated with the selected style
      (built-in styles are shown read-only in Edit mode).
    - Delete: removes the selected user style (built-ins cannot be deleted).

    Accessibility notes:
    - ListBox is labelled via SetName(); each item is a plain style name.
    - New/Edit/Delete buttons are enabled/disabled according to selection state.
    - Keyboard-only workflow: arrow keys in ListBox, Tab to buttons, Enter to activate.
    """

    def __init__(
        self,
        parent: wx.Window,
        registry: StyleRegistry,
        current_style: str = "Normal",
    ) -> None:
        super().__init__(
            parent,
            title="Styles",
            style=wx.DEFAULT_DIALOG_STYLE | wx.RESIZE_BORDER,
        )
        self._registry = registry
        self._init_controls(current_style)
        self._layout()
        self.Fit()
        self.SetMinSize(wx.Size(380, 300))
        self.CenterOnParent()
        wx.CallAfter(self._list.SetFocus)

    # ------------------------------------------------------------------
    # Construction
    # ------------------------------------------------------------------

    def _init_controls(self, current_style: str) -> None:
        self._list = wx.ListBox(self, style=wx.LB_SINGLE)
        self._list.SetName("Styles")
        self._refresh_list(current_style)

        self._btn_new    = wx.Button(self, label="&New...")
        self._btn_edit   = wx.Button(self, label="&Edit...")
        self._btn_delete = wx.Button(self, label="&Delete")

        self._list.Bind(wx.EVT_LISTBOX,   self._on_selection)
        self._btn_new.Bind(wx.EVT_BUTTON,    self._on_new)
        self._btn_edit.Bind(wx.EVT_BUTTON,   self._on_edit)
        self._btn_delete.Bind(wx.EVT_BUTTON, self._on_delete)

        self._update_buttons()

    def _layout(self) -> None:
        btn_col = wx.BoxSizer(wx.VERTICAL)
        btn_col.Add(self._btn_new,    0, wx.EXPAND | wx.BOTTOM, 4)
        btn_col.Add(self._btn_edit,   0, wx.EXPAND | wx.BOTTOM, 4)
        btn_col.Add(self._btn_delete, 0, wx.EXPAND)

        row = wx.BoxSizer(wx.HORIZONTAL)
        row.Add(self._list,   1, wx.EXPAND | wx.RIGHT, 8)
        row.Add(btn_col,      0, wx.ALIGN_TOP)

        outer = wx.BoxSizer(wx.VERTICAL)
        outer.Add(row, 1, wx.EXPAND | wx.ALL, 8)
        outer.Add(self.CreateButtonSizer(wx.OK | wx.CANCEL), 0, wx.EXPAND | wx.ALL, 8)
        self.SetSizer(outer)

    # ------------------------------------------------------------------
    # Internal helpers
    # ------------------------------------------------------------------

    def _refresh_list(self, select_name: str = "") -> None:
        self._list.Clear()
        for name in self._registry.get_names():
            self._list.Append(name)
        target = select_name or ""
        idx = self._list.FindString(target)
        if idx != wx.NOT_FOUND:
            self._list.SetSelection(idx)
        elif self._list.GetCount():
            self._list.SetSelection(0)

    def _update_buttons(self) -> None:
        sel        = self._list.GetStringSelection()
        is_builtin = (not sel) or self._registry.is_builtin(sel)
        self._btn_edit.Enable(bool(sel))
        self._btn_delete.Enable(bool(sel) and not is_builtin)

    # ------------------------------------------------------------------
    # Event handlers
    # ------------------------------------------------------------------

    def _on_selection(self, _event: wx.Event) -> None:
        self._update_buttons()

    def _on_new(self, _event: wx.Event) -> None:
        dlg = StyleEditDialog(self, name_editable=True)
        if dlg.ShowModal() == wx.ID_OK:
            style = dlg.get_style_dict()
            if not style["name"]:
                wx.MessageBox(
                    "Style name cannot be empty.",
                    "New Style",
                    wx.OK | wx.ICON_WARNING,
                    self,
                )
                dlg.Destroy()
                return
            try:
                self._registry.add_style(style)
                self._refresh_list(style["name"])
                self._update_buttons()
            except ValueError as exc:
                wx.MessageBox(str(exc), "New Style", wx.OK | wx.ICON_WARNING, self)
        dlg.Destroy()

    def _on_edit(self, _event: wx.Event) -> None:
        name = self._list.GetStringSelection()
        if not name:
            return
        style = self._registry.get_style(name)
        if style is None:
            return
        is_builtin = self._registry.is_builtin(name)
        dlg = StyleEditDialog(self, style, name_editable=False)
        if dlg.ShowModal() == wx.ID_OK:
            if is_builtin:
                wx.MessageBox(
                    "Built-in styles cannot be edited.",
                    "Edit Style",
                    wx.OK | wx.ICON_INFORMATION,
                    self,
                )
            else:
                updated       = dlg.get_style_dict()
                updated["name"] = name   # preserve original name
                self._registry.update_style(updated)
                self._refresh_list(name)
                self._update_buttons()
        dlg.Destroy()

    def _on_delete(self, _event: wx.Event) -> None:
        name = self._list.GetStringSelection()
        if not name or self._registry.is_builtin(name):
            return
        result = wx.MessageBox(
            f'Delete style "{name}"?',
            "Delete Style",
            wx.YES_NO | wx.ICON_QUESTION,
            self,
        )
        if result == wx.YES:
            self._registry.delete_style(name)
            self._refresh_list()
            self._update_buttons()

    # ------------------------------------------------------------------
    # Result accessor
    # ------------------------------------------------------------------

    def get_selected_style(self) -> str:
        """Return the name of the currently selected style, or an empty string."""
        return self._list.GetStringSelection()


# ---------------------------------------------------------------------------
# TableDialog  (Phase 3)
# ---------------------------------------------------------------------------

class TableDialog(wx.Dialog):
    """Dialog for specifying table dimensions before insertion.

    The user picks the number of rows and columns.  An optional header-row
    checkbox marks the first row as a column-header row (bold text).

    Accessibility notes:
    - Every spinner has a preceding ``StaticText`` label and ``SetName()``.
    - Controls are reachable by Tab in logical order.
    - ``CreateButtonSizer`` produces correct OK/Cancel IDs for MSAA/UIA.
    """

    def __init__(self, parent: wx.Window) -> None:
        super().__init__(
            parent,
            title="Insert Table",
            style=wx.DEFAULT_DIALOG_STYLE,
        )
        self._init_controls()
        self._layout()
        self.Fit()
        self.SetMinSize(self.GetSize())
        self.CenterOnParent()
        wx.CallAfter(self._sp_rows.SetFocus)

    def _init_controls(self) -> None:
        self._lbl_rows = wx.StaticText(self, label="&Rows:")
        self._sp_rows  = wx.SpinCtrl(self, min=1, max=100, initial=3)
        self._sp_rows.SetName("Number of Rows")

        self._lbl_cols = wx.StaticText(self, label="&Columns:")
        self._sp_cols  = wx.SpinCtrl(self, min=1, max=26, initial=3)
        self._sp_cols.SetName("Number of Columns")

        self._chk_header = wx.CheckBox(self, label="First row is a &header row")
        self._chk_header.SetName("Header Row")
        self._chk_header.SetValue(True)

    def _layout(self) -> None:
        grid = wx.FlexGridSizer(rows=2, cols=2, vgap=6, hgap=8)
        grid.AddGrowableCol(1, 1)
        grid.Add(self._lbl_rows, 0, wx.ALIGN_CENTER_VERTICAL)
        grid.Add(self._sp_rows,  1, wx.EXPAND)
        grid.Add(self._lbl_cols, 0, wx.ALIGN_CENTER_VERTICAL)
        grid.Add(self._sp_cols,  1, wx.EXPAND)

        outer = wx.BoxSizer(wx.VERTICAL)
        outer.Add(grid,              0, wx.EXPAND | wx.ALL, 12)
        outer.Add(self._chk_header,  0, wx.LEFT | wx.RIGHT | wx.BOTTOM, 12)
        outer.Add(self.CreateButtonSizer(wx.OK | wx.CANCEL), 0, wx.EXPAND | wx.ALL, 8)
        self.SetSizer(outer)
        outer.SetMinSize(wx.Size(260, -1))

    def get_rows(self) -> int:
        """Return the chosen row count."""
        return self._sp_rows.GetValue()

    def get_cols(self) -> int:
        """Return the chosen column count."""
        return self._sp_cols.GetValue()

    def has_header(self) -> bool:
        """Return True if the user wants the first row treated as a header."""
        return self._chk_header.GetValue()


# ---------------------------------------------------------------------------
# HyperlinkDialog  (Phase 3)
# ---------------------------------------------------------------------------

class HyperlinkDialog(wx.Dialog):
    """Dialog for inserting or editing a hyperlink.

    Prompts for display text and the URL.  When the editor already has a
    selection, ``display_text`` is pre-populated from it.

    Accessibility notes:
    - Both text controls have descriptive labels and ``SetName()`` values.
    - Tab order: Display Text → URL → OK → Cancel.
    """

    def __init__(
        self, parent: wx.Window, display_text: str = "", url: str = "https://"
    ) -> None:
        super().__init__(
            parent,
            title="Insert Hyperlink",
            style=wx.DEFAULT_DIALOG_STYLE,
        )
        self._init_controls(display_text, url)
        self._layout()
        self.Fit()
        self.SetMinSize(self.GetSize())
        self.CenterOnParent()
        wx.CallAfter(self._txt_text.SetFocus)

    def _init_controls(self, display_text: str, url: str) -> None:
        self._lbl_text = wx.StaticText(self, label="&Display text:")
        self._txt_text = wx.TextCtrl(self, value=display_text)
        self._txt_text.SetName("Display Text")

        self._lbl_url = wx.StaticText(self, label="&URL:")
        self._txt_url = wx.TextCtrl(self, value=url)
        self._txt_url.SetName("URL")

    def _layout(self) -> None:
        grid = wx.FlexGridSizer(rows=2, cols=2, vgap=6, hgap=8)
        grid.AddGrowableCol(1, 1)
        grid.Add(self._lbl_text, 0, wx.ALIGN_CENTER_VERTICAL)
        grid.Add(self._txt_text, 1, wx.EXPAND)
        grid.Add(self._lbl_url,  0, wx.ALIGN_CENTER_VERTICAL)
        grid.Add(self._txt_url,  1, wx.EXPAND)

        outer = wx.BoxSizer(wx.VERTICAL)
        outer.Add(grid, 0, wx.EXPAND | wx.ALL, 12)
        outer.Add(self.CreateButtonSizer(wx.OK | wx.CANCEL), 0, wx.EXPAND | wx.ALL, 8)
        self.SetSizer(outer)
        outer.SetMinSize(wx.Size(380, -1))

    def get_display_text(self) -> str:
        """Return the display text the user entered (stripped)."""
        return self._txt_text.GetValue().strip()

    def get_url(self) -> str:
        """Return the URL the user entered (stripped)."""
        return self._txt_url.GetValue().strip()


# ---------------------------------------------------------------------------
# SymbolDialog  (Phase 3)
# ---------------------------------------------------------------------------

class SymbolDialog(wx.Dialog):
    """Dialog for picking and inserting a Unicode symbol or special character.

    Presents a scrollable grid of characters from the selected Unicode block.
    The user selects a block from a drop-down, clicks a character cell, and
    presses OK (or double-clicks) to insert it.

    Accessibility notes:
    - The character grid uses a ``wx.ListCtrl`` in report view so individual
      cells are exposed to UIA/MSAA via ``IAccessibleTable``.
    - The code-point and character-name fields below the grid update when a
      cell is selected, giving screen reader users the information without
      requiring them to read the grid visually.
    - Every interactive control has a label or ``SetName()``.
    """

    # Unicode blocks exposed in the UI.  Each entry is (label, first, last).
    _BLOCKS: list[tuple[str, int, int]] = [
        ("Basic Latin (ASCII)",             0x0020, 0x007E),
        ("Latin-1 Supplement",              0x00A0, 0x00FF),
        ("Latin Extended-A",                0x0100, 0x017F),
        ("General Punctuation",             0x2000, 0x206F),
        ("Currency Symbols",                0x20A0, 0x20CF),
        ("Letterlike Symbols",              0x2100, 0x214F),
        ("Arrows",                          0x2190, 0x21FF),
        ("Mathematical Operators",          0x2200, 0x22FF),
        ("Miscellaneous Technical",         0x2300, 0x23FF),
        ("Box Drawing",                     0x2500, 0x257F),
        ("Geometric Shapes",                0x25A0, 0x25FF),
        ("Miscellaneous Symbols",           0x2600, 0x26FF),
        ("Dingbats",                        0x2700, 0x27BF),
        ("Greek and Coptic",                0x0370, 0x03FF),
        ("Cyrillic",                        0x0400, 0x04FF),
        ("Hebrew",                          0x0590, 0x05FF),
        ("Arabic",                          0x0600, 0x06FF),
    ]

    _COLS = 16   # characters per row in the grid

    def __init__(self, parent: wx.Window) -> None:
        super().__init__(
            parent,
            title="Insert Symbol",
            style=wx.DEFAULT_DIALOG_STYLE | wx.RESIZE_BORDER,
        )
        self._selected_char: str = ""
        self._current_chars: list[str] = []
        self._init_controls()
        self._layout()
        self.Fit()
        self.SetMinSize(wx.Size(480, 360))
        self.CenterOnParent()
        self._populate_grid(0)
        wx.CallAfter(self._cb_block.SetFocus)

    # ------------------------------------------------------------------
    def _init_controls(self) -> None:
        block_labels = [b[0] for b in self._BLOCKS]

        self._lbl_block = wx.StaticText(self, label="&Character set:")
        self._cb_block  = wx.Choice(self, choices=block_labels)
        self._cb_block.SetName("Character Set")
        self._cb_block.SetSelection(0)
        self._cb_block.Bind(wx.EVT_CHOICE, self._on_block_changed)

        # Character grid — ListCtrl in report (table) view.
        self._grid = wx.ListCtrl(
            self,
            style=wx.LC_REPORT | wx.LC_SINGLE_SEL | wx.BORDER_SIMPLE,
        )
        self._grid.SetName("Character Grid")
        for col in range(self._COLS):
            self._grid.InsertColumn(col, "", width=28)
        # EVT_LEFT_DOWN + HitTestSubItem is used instead of EVT_LIST_ITEM_SELECTED
        # because LC_REPORT mode selects entire rows, not cells.  GetColumn() on
        # a LIST_ITEM_SELECTED event always returns 0 regardless of which column
        # was clicked, so only the first character of every row would be inserted.
        self._grid.Bind(wx.EVT_LEFT_DOWN,             self._on_grid_click)
        self._grid.Bind(wx.EVT_LIST_ITEM_ACTIVATED,   self._on_char_activated)

        self._lbl_info = wx.StaticText(
            self,
            label="No character selected",
            style=wx.ST_NO_AUTORESIZE,
        )
        self._lbl_info.SetName("Selected Character Info")

    def _layout(self) -> None:
        block_row = wx.BoxSizer(wx.HORIZONTAL)
        block_row.Add(self._lbl_block, 0, wx.ALIGN_CENTER_VERTICAL | wx.RIGHT, 6)
        block_row.Add(self._cb_block,  1, wx.EXPAND)

        outer = wx.BoxSizer(wx.VERTICAL)
        outer.Add(block_row,  0, wx.EXPAND | wx.ALL, 8)
        outer.Add(self._grid, 1, wx.EXPAND | wx.LEFT | wx.RIGHT, 8)
        outer.Add(self._lbl_info, 0, wx.EXPAND | wx.ALL, 8)
        outer.Add(self.CreateButtonSizer(wx.OK | wx.CANCEL), 0, wx.EXPAND | wx.ALL, 8)
        self.SetSizer(outer)

    # ------------------------------------------------------------------
    def _populate_grid(self, block_idx: int) -> None:
        self._grid.DeleteAllItems()
        self._selected_char = ""
        self._lbl_info.SetLabel("No character selected")

        _, first, last = self._BLOCKS[block_idx]
        chars: list[str] = []
        for cp in range(first, last + 1):
            try:
                ch = chr(cp)
                chars.append(ch)
            except (ValueError, OverflowError):
                pass
        self._current_chars = chars

        # Fill the grid row-by-row.
        for row_idx in range(0, len(chars), self._COLS):
            row_chars = chars[row_idx: row_idx + self._COLS]
            item = self._grid.InsertItem(self._grid.GetItemCount(), row_chars[0])
            for col, ch in enumerate(row_chars[1:], start=1):
                self._grid.SetItem(item, col, ch)

    def _on_block_changed(self, event: wx.CommandEvent) -> None:
        self._populate_grid(event.GetSelection())

    def _on_grid_click(self, event: wx.MouseEvent) -> None:
        """Identify the exact cell (row, col) that was clicked via HitTestSubItem."""
        row, _flags, col = self._grid.HitTestSubItem(event.GetPosition())
        if row >= 0 and col >= 0:
            flat_idx = row * self._COLS + col
            if 0 <= flat_idx < len(self._current_chars):
                ch = self._current_chars[flat_idx]
                self._selected_char = ch
                import unicodedata as _ud
                try:
                    name = _ud.name(ch)
                except ValueError:
                    name = "(no name)"
                self._lbl_info.SetLabel(f"U+{ord(ch):04X}  {ch!r}  {name}")
        event.Skip()   # allow ListCtrl to handle row selection highlight

    def _on_char_activated(self, event: wx.ListEvent) -> None:
        """Close with OK on double-click or Enter; _selected_char was set on click."""
        if self._selected_char:
            self.EndModal(wx.ID_OK)

    # ------------------------------------------------------------------
    def get_character(self) -> str:
        """Return the selected character, or an empty string if none selected."""
        return self._selected_char


# ---------------------------------------------------------------------------
# NoteDialog  (Phase 3 — shared by Footnote and Endnote insertion)
# ---------------------------------------------------------------------------

class NoteDialog(wx.Dialog):
    """Dialog for entering the text of a footnote or endnote.

    Used by both Insert > Footnote and Insert > Endnote.  The ``note_type``
    argument controls the dialog title and the label shown to the user.

    Because RICHEDIT50W does not natively support footnote/endnote objects
    the note text is inserted inline as a parenthetical annotation:
        [Footnote: <text>]  or  [Endnote: <text>]

    Accessibility notes:
    - The text area has a preceding label and a descriptive ``SetName()``.
    - Tab order: Note Text area → OK → Cancel.
    """

    def __init__(
        self,
        parent: wx.Window,
        note_type: str = "Footnote",   # "Footnote" or "Endnote"
    ) -> None:
        super().__init__(
            parent,
            title=f"Insert {note_type}",
            style=wx.DEFAULT_DIALOG_STYLE | wx.RESIZE_BORDER,
        )
        self._note_type = note_type
        self._init_controls()
        self._layout()
        self.Fit()
        self.SetMinSize(wx.Size(380, 200))
        self.CenterOnParent()
        wx.CallAfter(self._txt_note.SetFocus)   # focus already set correctly

    def _init_controls(self) -> None:
        self._lbl_note = wx.StaticText(self, label=f"&{self._note_type} text:")
        self._txt_note = wx.TextCtrl(
            self,
            style=wx.TE_MULTILINE | wx.TE_PROCESS_ENTER,
        )
        self._txt_note.SetName(f"{self._note_type} Text")

    def _layout(self) -> None:
        outer = wx.BoxSizer(wx.VERTICAL)
        outer.Add(self._lbl_note, 0, wx.EXPAND | wx.ALL, 8)
        outer.Add(self._txt_note, 1, wx.EXPAND | wx.LEFT | wx.RIGHT | wx.BOTTOM, 8)
        outer.Add(self.CreateButtonSizer(wx.OK | wx.CANCEL), 0, wx.EXPAND | wx.ALL, 8)
        self.SetSizer(outer)

    def get_note_text(self) -> str:
        """Return the note text the user entered (stripped)."""
        return self._txt_note.GetValue().strip()


# ---------------------------------------------------------------------------
# WordCountDialog  (Phase 4)
# ---------------------------------------------------------------------------

class WordCountDialog(wx.Dialog):
    """Modal dialog displaying document statistics.

    Shows word count, character counts (with and without spaces),
    paragraph count, and line count.

    Accessibility notes:
    - All value labels use ``SetName()`` with a plain description so screen
      readers announce the statistic name alongside its value.
    - The single OK button is reached by Tab and activated by Enter.
    """

    def __init__(self, parent: wx.Window, text: str) -> None:
        super().__init__(parent, title="Word Count",
                         style=wx.DEFAULT_DIALOG_STYLE)
        self._init_controls(text)
        self._layout()
        self.Fit()
        self.SetMinSize(self.GetSize())
        self.CenterOnParent()
        wx.CallAfter(self.FindWindowById(wx.ID_OK).SetFocus)

    # ------------------------------------------------------------------

    @staticmethod
    def _compute(text: str) -> dict:
        """Return a dict of document statistics computed from *text*."""
        words      = len(text.split()) if text.strip() else 0
        chars_sp   = len(text)
        chars_nosp = sum(1 for c in text if not c.isspace())
        lines      = (text.count("\n") + 1) if text else 0
        paras      = len([p for p in text.split("\n") if p.strip()])
        paras      = paras or (1 if text.strip() else 0)
        return {
            "words":      words,
            "chars_sp":   chars_sp,
            "chars_nosp": chars_nosp,
            "lines":      lines,
            "paras":      paras,
        }

    def _init_controls(self, text: str) -> None:
        stats = self._compute(text)
        rows = [
            ("&Words:",                           str(stats["words"])),
            ("&Characters (with spaces):",         str(stats["chars_sp"])),
            ("Characters (w&ithout spaces):",      str(stats["chars_nosp"])),
            ("&Lines:",                            str(stats["lines"])),
            ("&Paragraphs:",                       str(stats["paras"])),
        ]
        self._rows: list[tuple[wx.StaticText, wx.StaticText]] = []
        for label, value in rows:
            lbl = wx.StaticText(self, label=label)
            val = wx.StaticText(self, label=value,
                                style=wx.ALIGN_RIGHT | wx.ST_NO_AUTORESIZE)
            val.SetName(label.replace("&", "").replace(":", "").strip())
            self._rows.append((lbl, val))

    def _layout(self) -> None:
        grid = wx.FlexGridSizer(rows=len(self._rows), cols=2, vgap=6, hgap=20)
        grid.AddGrowableCol(1, 1)
        for lbl, val in self._rows:
            grid.Add(lbl, 0, wx.ALIGN_CENTER_VERTICAL)
            grid.Add(val, 1, wx.ALIGN_CENTER_VERTICAL | wx.ALIGN_RIGHT)

        outer = wx.BoxSizer(wx.VERTICAL)
        outer.Add(grid, 0, wx.EXPAND | wx.ALL, 16)
        outer.Add(self.CreateButtonSizer(wx.OK), 0, wx.EXPAND | wx.ALL, 8)
        self.SetSizer(outer)
        outer.SetMinSize(wx.Size(300, -1))


# ---------------------------------------------------------------------------
# SpellCheckDialog  (Phase 4)
# ---------------------------------------------------------------------------

class SpellCheckDialog(wx.Dialog):
    """Interactive spell-check dialog backed by pyenchant.

    Iterates through misspelled words in document order.  The user can:
    - **Ignore** the current word once.
    - **Ignore All** all occurrences of the current word in this session.
    - **Add to Dictionary** to add the word to the personal word list.
    - **Change** the current occurrence to the text in the Change-to field.
    - **Change All** every occurrence of the word in the document.

    Accessibility notes:
    - Every control has a preceding label or ``SetName()``.
    - The misspelled word is reflected in the main editor selection so screen
      readers can read the word in its surrounding context by navigating the
      editor (the dialog is modal but the editor is still readable via AT).
    - Suggestions list is announced as a list; arrow keys work on it.
    - Tab order: Misspelled Word → Context → Suggestions → Change-to →
      Ignore → Ignore All → Add → Change → Change All → Close.
    """

    def __init__(self, parent: wx.Window, editor: wx.TextCtrl) -> None:
        super().__init__(parent, title="Spell Check",
                         style=wx.DEFAULT_DIALOG_STYLE | wx.RESIZE_BORDER)
        self._editor    = editor
        self._ignore_all: set[str] = set()
        self._dict      = None
        self._errors: list[tuple[str, int, int]] = []   # (word, start, end)
        self._err_idx: int = 0

        self._init_controls()
        self._layout()
        self.Fit()
        self.SetMinSize(wx.Size(460, 340))
        self.CenterOnParent()

        if self._load_dict():
            self._find_errors()
            wx.CallAfter(self._show_current)
        else:
            # _load_dict already showed an error message; close gracefully.
            wx.CallAfter(self.EndModal, wx.ID_CANCEL)

    # ------------------------------------------------------------------
    # Initialisation
    # ------------------------------------------------------------------

    def _load_dict(self) -> bool:
        """Try to create an enchant.Dict; return True on success."""
        try:
            import enchant  # noqa: F401 — checked below
        except ImportError:
            wx.MessageBox(
                "pyenchant is not installed.\n"
                "Run:  pip install pyenchant\n\n"
                "You may also need Aspell or Hunspell dictionaries for your language.",
                "Spell Check",
                wx.OK | wx.ICON_WARNING,
                self,
            )
            return False

        import enchant  # type: ignore[import]

        # Try to find a usable dictionary.  Fall back through common locales.
        for lang in ("en_US", "en_GB", "en"):
            try:
                self._dict = enchant.Dict(lang)
                return True
            except enchant.errors.DictNotFoundError:
                continue
        # Last resort: ask enchant for the default
        try:
            self._dict = enchant.Dict()
            return True
        except Exception:
            pass

        wx.MessageBox(
            "No spelling dictionary is available.\n"
            "Install an Aspell or Hunspell dictionary for your language\n"
            "(e.g.  aspell-en  on Linux, or Aspell-en on Windows).",
            "Spell Check",
            wx.OK | wx.ICON_WARNING,
            self,
        )
        return False

    def _find_errors(self) -> None:
        """Scan the document and rebuild ``self._errors``."""
        import re
        text = self._editor.GetValue()
        self._errors  = []
        self._err_idx = 0
        for m in re.finditer(r"[A-Za-z']+", text):
            word = m.group().strip("'")
            if (
                word
                and len(word) > 1
                and word not in self._ignore_all
                and not self._dict.check(word)
            ):
                self._errors.append((word, m.start(), m.end()))

    def _init_controls(self) -> None:
        self._lbl_word    = wx.StaticText(self, label="Not in dictionary:")
        self._txt_word    = wx.TextCtrl(self, style=wx.TE_READONLY)
        self._txt_word.SetName("Misspelled Word")

        self._lbl_ctx     = wx.StaticText(self, label="In context:")
        self._txt_ctx     = wx.TextCtrl(
            self, style=wx.TE_READONLY | wx.TE_MULTILINE, size=(-1, 54)
        )
        self._txt_ctx.SetName("Word in Context")

        self._lbl_sugg    = wx.StaticText(self, label="&Suggestions:")
        self._lst_sugg    = wx.ListBox(self, style=wx.LB_SINGLE)
        self._lst_sugg.SetName("Spelling Suggestions")

        self._lbl_change  = wx.StaticText(self, label="Change &to:")
        self._txt_change  = wx.TextCtrl(self)
        self._txt_change.SetName("Change To")

        self._btn_ignore     = wx.Button(self, label="&Ignore")
        self._btn_ignore_all = wx.Button(self, label="Ignore &All")
        self._btn_add        = wx.Button(self, label="A&dd to Dictionary")
        self._btn_change     = wx.Button(self, label="&Change")
        self._btn_change_all = wx.Button(self, label="Change A&ll")
        self._btn_close      = wx.Button(self, wx.ID_CANCEL, label="&Close")

        self._lst_sugg.Bind(wx.EVT_LISTBOX,  self._on_sugg_selected)
        self._btn_ignore.Bind(wx.EVT_BUTTON,     lambda _e: self._advance())
        self._btn_ignore_all.Bind(wx.EVT_BUTTON, self._on_ignore_all)
        self._btn_add.Bind(wx.EVT_BUTTON,        self._on_add)
        self._btn_change.Bind(wx.EVT_BUTTON,     self._on_change)
        self._btn_change_all.Bind(wx.EVT_BUTTON, self._on_change_all)
        self._btn_close.Bind(wx.EVT_BUTTON,
                             lambda _e: self.EndModal(wx.ID_CANCEL))

    def _layout(self) -> None:
        word_row = wx.BoxSizer(wx.HORIZONTAL)
        word_row.Add(self._lbl_word, 0, wx.ALIGN_CENTER_VERTICAL | wx.RIGHT, 6)
        word_row.Add(self._txt_word, 1, wx.EXPAND)

        change_row = wx.BoxSizer(wx.HORIZONTAL)
        change_row.Add(self._lbl_change, 0,
                       wx.ALIGN_CENTER_VERTICAL | wx.RIGHT, 6)
        change_row.Add(self._txt_change, 1, wx.EXPAND)

        btn_col = wx.BoxSizer(wx.VERTICAL)
        for btn in (self._btn_ignore, self._btn_ignore_all, self._btn_add,
                    self._btn_change, self._btn_change_all, self._btn_close):
            btn_col.Add(btn, 0, wx.EXPAND | wx.BOTTOM, 4)

        left = wx.BoxSizer(wx.VERTICAL)
        left.Add(word_row,        0, wx.EXPAND | wx.BOTTOM, 6)
        left.Add(self._lbl_ctx,   0, wx.BOTTOM, 2)
        left.Add(self._txt_ctx,   0, wx.EXPAND | wx.BOTTOM, 6)
        left.Add(self._lbl_sugg,  0, wx.BOTTOM, 2)
        left.Add(self._lst_sugg,  1, wx.EXPAND | wx.BOTTOM, 6)
        left.Add(change_row,      0, wx.EXPAND)

        main_row = wx.BoxSizer(wx.HORIZONTAL)
        main_row.Add(left,    1, wx.EXPAND | wx.RIGHT, 8)
        main_row.Add(btn_col, 0, wx.ALIGN_TOP)

        outer = wx.BoxSizer(wx.VERTICAL)
        outer.Add(main_row, 1, wx.EXPAND | wx.ALL, 8)
        self.SetSizer(outer)

    # ------------------------------------------------------------------
    # Navigation helpers
    # ------------------------------------------------------------------

    def _show_current(self) -> None:
        """Display the current error and populate suggestions."""
        # Skip any errors that now belong to the ignore-all set.
        while self._err_idx < len(self._errors):
            if self._errors[self._err_idx][0] in self._ignore_all:
                self._err_idx += 1
            else:
                break

        if self._err_idx >= len(self._errors):
            wx.MessageBox(
                "Spell check complete.",
                "Spell Check",
                wx.OK | wx.ICON_INFORMATION,
                self,
            )
            self.EndModal(wx.ID_OK)
            return

        word, start, end = self._errors[self._err_idx]
        # Highlight the misspelled word in the editor.
        self._editor.SetSelection(start, end)

        self._txt_word.SetValue(word)

        text  = self._editor.GetValue()
        ctx_s = max(0, start - 40)
        ctx_e = min(len(text), end + 40)
        self._txt_ctx.SetValue(text[ctx_s:ctx_e])

        try:
            sugg = (self._dict.suggest(word) or [])[:8]
        except Exception:
            sugg = []

        self._lst_sugg.Clear()
        for s in sugg:
            self._lst_sugg.Append(s)

        if sugg:
            self._lst_sugg.SetSelection(0)
            self._txt_change.SetValue(sugg[0])
        else:
            self._txt_change.SetValue(word)

        self._txt_word.SetFocus()

    def _advance(self) -> None:
        """Move past the current error and show the next one."""
        self._err_idx += 1
        self._show_current()

    # ------------------------------------------------------------------
    # Event handlers
    # ------------------------------------------------------------------

    def _on_sugg_selected(self, _event: wx.Event) -> None:
        sel = self._lst_sugg.GetStringSelection()
        if sel:
            self._txt_change.SetValue(sel)

    def _on_ignore_all(self, _event: wx.Event) -> None:
        if self._err_idx < len(self._errors):
            self._ignore_all.add(self._errors[self._err_idx][0])
        self._advance()

    def _on_add(self, _event: wx.Event) -> None:
        if self._err_idx < len(self._errors):
            word = self._errors[self._err_idx][0]
            try:
                self._dict.add(word)
            except Exception:
                pass
            # Treat as no longer misspelled for the rest of this session.
            self._ignore_all.add(word)
        self._advance()

    def _on_change(self, _event: wx.Event) -> None:
        if self._err_idx >= len(self._errors):
            return
        replacement = self._txt_change.GetValue()
        if not replacement:
            return
        word, start, end = self._errors[self._err_idx]
        self._editor.Replace(start, end, replacement)
        # Adjust stored positions of subsequent errors by the length delta.
        delta = len(replacement) - len(word)
        if delta:
            updated = []
            for i, (w, s, e) in enumerate(self._errors):
                if i <= self._err_idx:
                    updated.append((w, s, e))
                else:
                    updated.append((w, s + delta, e + delta))
            self._errors = updated
        self._advance()

    def _on_change_all(self, _event: wx.Event) -> None:
        if self._err_idx >= len(self._errors):
            return
        word        = self._errors[self._err_idx][0]
        replacement = self._txt_change.GetValue()
        if not replacement:
            return
        # Replace all occurrences (whole word, case-sensitive).
        self._editor.replace_all(
            word, replacement, wx.FR_MATCHCASE | wx.FR_WHOLEWORD
        )
        # Re-scan from scratch so all positions are accurate.
        self._find_errors()
        self._show_current()


# ---------------------------------------------------------------------------
# PreferencesDialog  (Phase 4)
# ---------------------------------------------------------------------------

class PreferencesDialog(wx.Dialog):
    """Application preferences dialog.

    Organised as a two-page Notebook:

    - **General** tab: default document font (``wx.FontPickerCtrl``),
      autosave interval in minutes (0 = disabled).
    - **Spelling** tab: spell-check language selection.

    Settings are written to the supplied ``wx.Config`` instance when
    ``save_prefs()`` is called (typically on ``wx.ID_OK``).

    Config keys (relative to the path already set on the config object):
        ``Prefs/DefaultFont``        face name string
        ``Prefs/DefaultFontSize``    integer point size
        ``Prefs/SpellLang``          BCP-47 language tag string (e.g. ``en_US``)
        ``Prefs/AutosaveInterval``   integer minutes (0 = off)

    Accessibility notes:
    - Every control has a preceding label or ``SetName()``.
    - ``wx.Notebook`` tabs announce their names; the active tab page is
      exposed to UIA/MSAA so screen readers can navigate controls within it.
    - Full keyboard navigation: Tab moves between controls; Enter activates OK.
    """

    _KEY_FONT      = "Prefs/DefaultFont"
    _KEY_FONT_SIZE = "Prefs/DefaultFontSize"
    _KEY_SPELL     = "Prefs/SpellLang"
    _KEY_AUTOSAVE  = "Prefs/AutosaveInterval"

    _BASE_URL = (
        "https://raw.githubusercontent.com/LibreOffice/dictionaries/master/"
    )
    # Maps language tag -> path prefix under _BASE_URL (without .aff / .dic).
    _TESSDATA_URL = (
        "https://github.com/tesseract-ocr/tessdata/raw/main/{lang}.traineddata"
    )

    _DICT_PATHS: dict[str, str] = {
        "af_ZA": "af_ZA/af_ZA", "bg_BG": "bg_BG/bg_BG",
        "ca":    "ca/ca",        "cs_CZ": "cs_CZ/cs_CZ",
        "da_DK": "da_DK/da_DK", "de_AT": "de/de_AT",
        "de_CH": "de/de_CH",    "de_DE": "de/de_DE",
        "el_GR": "el_GR/el_GR", "en_AU": "en/en_AU",
        "en_CA": "en/en_CA",    "en_GB": "en/en_GB",
        "en_US": "en/en_US",    "en_ZA": "en/en_ZA",
        "es_ES": "es/es_ES",    "es_MX": "es/es_MX",
        "et_EE": "et_EE/et_EE", "fi_FI": "fi_FI/fi_FI",
        "fr_FR": "fr_FR/fr_FR", "he_IL": "he_IL/he_IL",
        "hr_HR": "hr_HR/hr_HR", "hu_HU": "hu_HU/hu_HU",
        "it_IT": "it_IT/it_IT", "lt_LT": "lt_LT/lt_LT",
        "nb_NO": "nb_NO/nb_NO", "nl_NL": "nl_NL/nl_NL",
        "pl_PL": "pl_PL/pl_PL", "pt_BR": "pt_BR/pt_BR",
        "pt_PT": "pt_PT/pt_PT", "ro_RO": "ro_RO/ro_RO",
        "ru_RU": "ru_RU/ru_RU", "sk_SK": "sk_SK/sk_SK",
        "sl_SI": "sl_SI/sl_SI", "sv_SE": "sv_SE/sv_SE",
        "tr_TR": "tr_TR/tr_TR", "uk_UA": "uk_UA/uk_UA",
    }

    def __init__(self, parent: wx.Window, db=None) -> None:
        super().__init__(
            parent,
            title="Preferences",
            style=wx.DEFAULT_DIALOG_STYLE | wx.RESIZE_BORDER,
        )
        # Accept either a DBManager or (legacy) wx.Config instance.
        if db is None:
            from arcscan.db import get_db
            self._db = get_db()
        elif hasattr(db, "get_setting"):
            self._db = db
        else:
            # Legacy wx.Config path — wrap minimally.
            from arcscan.db import get_db
            self._db = get_db()
        self._init_controls()
        self._layout()
        self.Fit()
        self.SetMinSize(self.GetSize())
        self.CenterOnParent()
        wx.CallAfter(self._notebook.SetFocus)

    # ------------------------------------------------------------------
    # Construction
    # ------------------------------------------------------------------

    def _init_controls(self) -> None:
        self._notebook = wx.Notebook(self)

        # -- General page ------------------------------------------
        self._page_general = wx.Panel(self._notebook)

        face = self._db.get_setting("prefs.default_font", "Times New Roman")
        size = self._db.get_setting_int("prefs.default_font_size", 12)
        init_font = wx.Font(
            size, wx.FONTFAMILY_DEFAULT, wx.FONTSTYLE_NORMAL,
            wx.FONTWEIGHT_NORMAL, False, face,
        )
        self._lbl_font = wx.StaticText(self._page_general,
                                       label="Default &font:")
        self._fp_font  = wx.FontPickerCtrl(
            self._page_general,
            font=init_font if init_font.IsOk() else wx.NullFont,
        )
        self._fp_font.SetName("Default Font")

        self._lbl_save = wx.StaticText(
            self._page_general,
            label="&Autosave interval (minutes, 0 = off):",
        )
        self._sp_save  = wx.SpinCtrl(
            self._page_general,
            min=0, max=60,
            initial=self._db.get_setting_int("prefs.autosave_interval", 0),
        )
        self._sp_save.SetName("Autosave Interval")

        # -- Spelling page -----------------------------------------
        self._page_spell = wx.Panel(self._notebook)

        self._lbl_lang = wx.StaticText(self._page_spell,
                                        label="&Spell check language:")
        lang_choices = self._get_lang_choices()
        current_lang = self._db.get_setting("prefs.spell_lang", "en_US")
        self._cb_lang = wx.ComboBox(
            self._page_spell,
            value=current_lang,
            choices=lang_choices,
            style=wx.CB_DROPDOWN,
        )
        self._cb_lang.SetName("Spell Check Language")
        self._cb_lang.Bind(wx.EVT_COMBOBOX, self._on_lang_changed)
        self._cb_lang.Bind(wx.EVT_TEXT,     self._on_lang_changed)

        self._btn_download = wx.Button(
            self._page_spell, label="&Download Dictionary",
        )
        self._btn_download.SetName("Download Dictionary")
        self._btn_download.Bind(wx.EVT_BUTTON, self._on_download_dict)
        self._update_download_btn()

        # -- OCR page ------------------------------------------------
        self._page_ocr = wx.Panel(self._notebook)

        self._lbl_ocr_installed = wx.StaticText(
            self._page_ocr, label="Installed &Tesseract language packs:")
        self._lc_ocr_langs = wx.ListCtrl(
            self._page_ocr,
            style=wx.LC_REPORT | wx.LC_SINGLE_SEL | wx.BORDER_SUNKEN,
        )
        self._lc_ocr_langs.SetName("Installed Tesseract Language Packs")
        self._lc_ocr_langs.AppendColumn("Language code", width=200)

        self._btn_ocr_download = wx.Button(self._page_ocr, label="&Download pack…")
        self._btn_ocr_download.SetName("Download OCR Language Pack")
        self._btn_ocr_download.Bind(wx.EVT_BUTTON, self._on_ocr_download)

        self._btn_ocr_remove = wx.Button(self._page_ocr, label="&Remove selected")
        self._btn_ocr_remove.SetName("Remove OCR Language Pack")
        self._btn_ocr_remove.Bind(wx.EVT_BUTTON, self._on_ocr_remove)

        self._btn_ocr_refresh = wx.Button(self._page_ocr, label="Re&fresh list")
        self._btn_ocr_refresh.SetName("Refresh OCR Language List")
        self._btn_ocr_refresh.Bind(wx.EVT_BUTTON, lambda _: self._refresh_ocr_langs())

        self._lbl_ocr_engine = wx.StaticText(
            self._page_ocr, label="Default OCR &engine:")
        _engines = ["Tesseract", "PaddleOCR"]
        cur_engine = self._db.get_setting("prefs.ocr_engine", "tesseract")
        self._rb_ocr_engine: list[wx.RadioButton] = []
        for i, eng in enumerate(_engines):
            rb = wx.RadioButton(
                self._page_ocr, label=eng,
                style=wx.RB_GROUP if i == 0 else 0,
            )
            rb.SetName(f"OCR Engine {eng}")
            rb.SetValue(cur_engine.lower().startswith(eng[:4].lower()))
            self._rb_ocr_engine.append(rb)

        self._lbl_ocr_lang = wx.StaticText(
            self._page_ocr, label="Default OCR &language code:")
        self._tc_ocr_lang = wx.TextCtrl(
            self._page_ocr,
            value=self._db.get_setting("prefs.ocr_lang", "eng"),
        )
        self._tc_ocr_lang.SetName("Default OCR Language Code")

        self._refresh_ocr_langs()

        self._notebook.AddPage(self._page_general, "&General")
        self._notebook.AddPage(self._page_spell,   "&Spelling")
        self._notebook.AddPage(self._page_ocr,     "&OCR")

    @classmethod
    def _get_lang_choices(cls) -> list[str]:
        """Return all downloadable language tags plus any extras already installed.

        Always uses ``_DICT_PATHS`` as the base so every downloadable language
        appears in the list regardless of whether it is currently installed.
        Any additional languages reported by ``enchant.list_languages()`` that
        are not already in the list are appended so nothing installed is hidden.
        """
        tags: set[str] = set(cls._DICT_PATHS.keys())
        try:
            import enchant  # type: ignore[import]
            tags.update(enchant.list_languages())
        except Exception:
            pass
        return sorted(tags)

    # ------------------------------------------------------------------
    # Download helpers
    # ------------------------------------------------------------------

    @staticmethod
    def _is_lang_installed(lang: str) -> bool:
        """Return True if pyenchant can provide a dictionary for *lang*."""
        try:
            import enchant  # type: ignore[import]
            return enchant.dict_exists(lang)
        except Exception:
            return False

    @staticmethod
    def _get_dict_install_dir() -> str | None:
        """Return the Hunspell directory to install dictionaries into, or None.

        Locates the directory by finding where pyenchant already stores its
        bundled ``.dic`` files (e.g. ``<enchant_package>/data/.../hunspell/``).
        This is more reliable than ``enchant.utils.get_default_base_dirs()``,
        which is not present on all pyenchant versions.
        """
        try:
            import enchant  # type: ignore[import]
            enchant_dir = os.path.dirname(enchant.__file__)
            # Walk the enchant package tree; return the first directory that
            # contains a .dic file — that is where new ones should go.
            for root, _dirs, files in os.walk(enchant_dir):
                if any(f.endswith(".dic") for f in files):
                    return root
            # No .dic files found yet (empty install?). Look for any existing
            # 'hunspell' sub-directory and return it (creating if necessary).
            for root, _dirs, _files in os.walk(enchant_dir):
                if os.path.basename(root).lower() in ("hunspell", "myspell"):
                    return root
        except Exception:
            pass
        return None

    def _update_download_btn(self) -> None:
        """Enable Download only when the selected language is not yet installed."""
        lang = self._cb_lang.GetValue().strip()
        if not lang:
            self._btn_download.Disable()
            return
        try:
            import enchant  # type: ignore[import]  # noqa: F401
        except ImportError:
            self._btn_download.Disable()
            self._btn_download.SetToolTip(
                "pyenchant is not installed; dictionary download is unavailable."
            )
            return
        if self._is_lang_installed(lang):
            self._btn_download.Disable()
            self._btn_download.SetToolTip(f"'{lang}' is already installed.")
        else:
            self._btn_download.Enable()
            self._btn_download.SetToolTip(
                f"Download the Hunspell dictionary files for '{lang}'."
            )

    def _on_lang_changed(self, event: wx.CommandEvent) -> None:
        self._update_download_btn()
        event.Skip()

    def _on_download_dict(self, event: wx.CommandEvent) -> None:
        """Download .aff and .dic files for the selected language."""
        lang = self._cb_lang.GetValue().strip()
        if not lang:
            return

        install_dir = self._get_dict_install_dir()
        if install_dir is None:
            wx.MessageBox(
                "Cannot determine the dictionary install directory.\n"
                "Ensure pyenchant is installed and try again.",
                "Download Failed", wx.OK | wx.ICON_ERROR, self,
            )
            return

        path_prefix = self._DICT_PATHS.get(lang)
        if path_prefix is None:
            # Fallback pattern: <two-letter-prefix>/<lang>
            path_prefix = f"{lang.split('_')[0]}/{lang}"

        aff_url  = f"{self._BASE_URL}{path_prefix}.aff"
        dic_url  = f"{self._BASE_URL}{path_prefix}.dic"
        aff_dest = os.path.join(install_dir, f"{lang}.aff")
        dic_dest = os.path.join(install_dir, f"{lang}.dic")

        self._btn_download.Disable()
        pdlg = wx.ProgressDialog(
            "Downloading Dictionary",
            f"Downloading {lang}.aff \u2026",
            maximum=2,
            parent=self,
            style=wx.PD_APP_MODAL | wx.PD_AUTO_HIDE | wx.PD_SMOOTH,
        )

        def _worker() -> None:
            try:
                urllib.request.urlretrieve(aff_url, aff_dest)
                wx.CallAfter(pdlg.Update, 1, f"Downloading {lang}.dic \u2026")
                urllib.request.urlretrieve(dic_url, dic_dest)
                wx.CallAfter(pdlg.Update, 2)
                wx.CallAfter(self._on_download_success, lang, pdlg)
            except Exception as exc:  # noqa: BLE001
                wx.CallAfter(
                    self._on_download_failed, lang, pdlg,
                    aff_dest, dic_dest, str(exc),
                )

        threading.Thread(target=_worker, daemon=True).start()

    def _on_download_success(self, lang: str, pdlg: wx.ProgressDialog) -> None:
        pdlg.Destroy()
        self._update_download_btn()
        wx.MessageBox(
            f"Dictionary '{lang}' installed successfully.",
            "Download Complete", wx.OK | wx.ICON_INFORMATION, self,
        )

    def _on_download_failed(
        self,
        lang: str,
        pdlg: wx.ProgressDialog,
        aff_dest: str,
        dic_dest: str,
        error: str,
    ) -> None:
        pdlg.Destroy()
        for path in (aff_dest, dic_dest):
            try:
                if os.path.exists(path):
                    os.remove(path)
            except OSError:
                pass
        self._update_download_btn()
        wx.MessageBox(
            f"Failed to download dictionary '{lang}':\n\n{error}\n\n"
            "Please check your internet connection and try again.",
            "Download Failed", wx.OK | wx.ICON_ERROR, self,
        )

    def _layout(self) -> None:
        # General page
        gen = wx.FlexGridSizer(rows=2, cols=2, vgap=8, hgap=8)
        gen.AddGrowableCol(1, 1)
        gen.Add(self._lbl_font, 0, wx.ALIGN_CENTER_VERTICAL)
        gen.Add(self._fp_font,  1, wx.EXPAND)
        gen.Add(self._lbl_save, 0, wx.ALIGN_CENTER_VERTICAL)
        gen.Add(self._sp_save,  1, wx.EXPAND)
        gen_outer = wx.BoxSizer(wx.VERTICAL)
        gen_outer.Add(gen, 0, wx.EXPAND | wx.ALL, 12)
        self._page_general.SetSizer(gen_outer)

        # Spelling page
        lang_row = wx.BoxSizer(wx.HORIZONTAL)
        lang_row.Add(self._lbl_lang, 0, wx.ALIGN_CENTER_VERTICAL | wx.RIGHT, 8)
        lang_row.Add(self._cb_lang, 1, wx.EXPAND)

        btn_row = wx.BoxSizer(wx.HORIZONTAL)
        btn_row.AddStretchSpacer()
        btn_row.Add(self._btn_download, 0)

        spl_outer = wx.BoxSizer(wx.VERTICAL)
        spl_outer.Add(lang_row, 0, wx.EXPAND | wx.ALL, 12)
        spl_outer.Add(btn_row, 0, wx.EXPAND | wx.LEFT | wx.RIGHT | wx.BOTTOM, 12)
        self._page_spell.SetSizer(spl_outer)

        # OCR page
        ocr_btns = wx.BoxSizer(wx.HORIZONTAL)
        ocr_btns.Add(self._btn_ocr_download, 0, wx.RIGHT, 6)
        ocr_btns.Add(self._btn_ocr_remove,   0, wx.RIGHT, 6)
        ocr_btns.Add(self._btn_ocr_refresh,  0)

        eng_sizer = wx.BoxSizer(wx.HORIZONTAL)
        eng_sizer.Add(self._lbl_ocr_engine, 0, wx.ALIGN_CENTER_VERTICAL | wx.RIGHT, 8)
        for rb in self._rb_ocr_engine:
            eng_sizer.Add(rb, 0, wx.ALIGN_CENTER_VERTICAL | wx.RIGHT, 8)

        lang_row2 = wx.BoxSizer(wx.HORIZONTAL)
        lang_row2.Add(self._lbl_ocr_lang, 0, wx.ALIGN_CENTER_VERTICAL | wx.RIGHT, 8)
        lang_row2.Add(self._tc_ocr_lang, 1, wx.EXPAND)

        ocr_outer = wx.BoxSizer(wx.VERTICAL)
        ocr_outer.Add(self._lbl_ocr_installed, 0, wx.LEFT | wx.TOP | wx.RIGHT, 12)
        ocr_outer.Add(self._lc_ocr_langs, 1, wx.EXPAND | wx.ALL, 8)
        ocr_outer.Add(ocr_btns,   0, wx.LEFT | wx.RIGHT | wx.BOTTOM, 12)
        ocr_outer.Add(eng_sizer,  0, wx.LEFT | wx.RIGHT | wx.BOTTOM, 12)
        ocr_outer.Add(lang_row2,  0, wx.EXPAND | wx.LEFT | wx.RIGHT | wx.BOTTOM, 12)
        self._page_ocr.SetSizer(ocr_outer)

        outer = wx.BoxSizer(wx.VERTICAL)
        outer.Add(self._notebook, 1, wx.EXPAND | wx.ALL, 8)
        outer.Add(self.CreateButtonSizer(wx.OK | wx.CANCEL),
                  0, wx.EXPAND | wx.ALL, 8)
        self.SetSizer(outer)
        outer.SetMinSize(wx.Size(460, 380))

    # ------------------------------------------------------------------
    # OCR tab helpers
    # ------------------------------------------------------------------

    def _refresh_ocr_langs(self) -> None:
        """Populate the OCR language list from installed Tesseract packs."""
        self._lc_ocr_langs.DeleteAllItems()
        try:
            from arcscan.ocr_utils import list_tesseract_langs
            for lang in list_tesseract_langs():
                self._lc_ocr_langs.Append([lang])
        except Exception:
            pass

    @staticmethod
    def _get_tessdata_dir() -> str | None:
        """Return the tessdata directory for the bundled or system Tesseract."""
        try:
            from arcscan.ocr_utils import TESSERACT_BUNDLED
            if TESSERACT_BUNDLED.exists():
                tessdata = TESSERACT_BUNDLED.parent / "tessdata"
                if tessdata.is_dir():
                    return str(tessdata)
        except Exception:
            pass
        td = os.environ.get("TESSDATA_PREFIX")
        if td and os.path.isdir(td):
            return td
        try:
            import shutil
            tess = shutil.which("tesseract")
            if tess:
                tessdata = os.path.join(os.path.dirname(tess), "tessdata")
                if os.path.isdir(tessdata):
                    return tessdata
        except Exception:
            pass
        return None

    def _on_ocr_download(self, _event) -> None:
        dlg = wx.TextEntryDialog(
            self,
            "Enter Tesseract language code to download\n(e.g. eng, fra, deu, afr):",
            "Download OCR Language Pack",
        )
        if dlg.ShowModal() != wx.ID_OK:
            dlg.Destroy()
            return
        lang = dlg.GetValue().strip().lower()
        dlg.Destroy()
        if not lang:
            return
        tessdata_dir = self._get_tessdata_dir()
        if tessdata_dir is None:
            wx.MessageBox(
                "Cannot find the Tesseract tessdata directory.\n"
                "Ensure Tesseract is installed and try again.",
                "Download Failed", wx.OK | wx.ICON_ERROR, self,
            )
            return
        dest = os.path.join(tessdata_dir, f"{lang}.traineddata")
        url  = self._TESSDATA_URL.format(lang=lang)
        self._btn_ocr_download.Disable()
        pdlg = wx.ProgressDialog(
            "Downloading OCR Language Pack",
            f"Downloading {lang}.traineddata …",
            maximum=1, parent=self,
            style=wx.PD_APP_MODAL | wx.PD_AUTO_HIDE | wx.PD_SMOOTH,
        )

        def _worker() -> None:
            try:
                urllib.request.urlretrieve(url, dest)
                wx.CallAfter(pdlg.Update, 1)
                wx.CallAfter(self._on_ocr_dl_success, lang, pdlg)
            except Exception as exc:
                wx.CallAfter(self._on_ocr_dl_failed, lang, pdlg, dest, str(exc))

        threading.Thread(target=_worker, daemon=True).start()

    def _on_ocr_dl_success(self, lang: str, pdlg: wx.ProgressDialog) -> None:
        pdlg.Destroy()
        self._refresh_ocr_langs()
        self._btn_ocr_download.Enable()
        wx.MessageBox(
            f"Language pack '{lang}' installed successfully.",
            "Download Complete", wx.OK | wx.ICON_INFORMATION, self,
        )

    def _on_ocr_dl_failed(
        self, lang: str, pdlg: wx.ProgressDialog, dest: str, error: str,
    ) -> None:
        pdlg.Destroy()
        try:
            if os.path.exists(dest):
                os.remove(dest)
        except OSError:
            pass
        self._btn_ocr_download.Enable()
        wx.MessageBox(
            f"Failed to download language pack '{lang}':\n\n{error}\n\n"
            "Check the language code and your internet connection.",
            "Download Failed", wx.OK | wx.ICON_ERROR, self,
        )

    def _on_ocr_remove(self, _event) -> None:
        idx = self._lc_ocr_langs.GetFirstSelected()
        if idx < 0:
            return
        lang = self._lc_ocr_langs.GetItemText(idx, 0)
        tessdata_dir = self._get_tessdata_dir()
        if tessdata_dir is None:
            return
        dest = os.path.join(tessdata_dir, f"{lang}.traineddata")
        if not os.path.exists(dest):
            self._refresh_ocr_langs()
            return
        if wx.MessageBox(
            f"Remove the '{lang}' language pack?\n\nThis cannot be undone.",
            "Remove Language Pack",
            wx.YES_NO | wx.ICON_WARNING, self,
        ) != wx.YES:
            return
        try:
            os.remove(dest)
        except OSError as exc:
            wx.MessageBox(str(exc), "Remove Failed", wx.OK | wx.ICON_ERROR, self)
        self._refresh_ocr_langs()

    # ------------------------------------------------------------------
    # Public API
    # ------------------------------------------------------------------

    def select_tab(self, name: str) -> None:
        """Switch the notebook to the tab whose label matches *name* (case-insensitive)."""
        name_lo = name.lower()
        for i in range(self._notebook.GetPageCount()):
            label = self._notebook.GetPageText(i).lstrip("&").lower()
            if label == name_lo:
                self._notebook.SetSelection(i)
                return

    def save_prefs(self) -> None:
        """Write preference values to the SQLite database."""
        font = self._fp_font.GetSelectedFont()
        if font.IsOk():
            self._db.set_setting("prefs.default_font",      font.GetFaceName())
            self._db.set_setting("prefs.default_font_size", font.GetPointSize())
        self._db.set_setting("prefs.autosave_interval", self._sp_save.GetValue())
        self._db.set_setting("prefs.spell_lang",        self._cb_lang.GetValue().strip())
        for rb, eng in zip(self._rb_ocr_engine, ["tesseract", "paddleocr"]):
            if rb.GetValue():
                self._db.set_setting("prefs.ocr_engine", eng)
                break
        self._db.set_setting("prefs.ocr_lang", self._tc_ocr_lang.GetValue().strip())


# ---------------------------------------------------------------------------
# KeyboardManagerDialog  (Phase KB)
# ---------------------------------------------------------------------------

class KeyboardManagerDialog(wx.Dialog):
    """Dialog for viewing and customising keyboard bindings.

    Layout:
        Left: wx.TreeCtrl — features grouped by category
        Right: current binding label + key-capture field + conflict warning
        Bottom: Profile controls + OK/Cancel

    The dialog is non-destructive: changes are written to SQLite only on
    Save / OK so the user can Cancel without side effects.
    """

    def __init__(self, parent: wx.Window, km) -> None:
        super().__init__(
            parent,
            title="Keyboard Manager",
            style=wx.DEFAULT_DIALOG_STYLE | wx.RESIZE_BORDER,
        )
        from arcscan.keyboard_manager import FEATURE_CATEGORIES, FEATURE_LABELS, FEATURE_REGISTRY
        self._km = km
        self._FEATURE_CATEGORIES = FEATURE_CATEGORIES
        self._FEATURE_LABELS = FEATURE_LABELS
        self._FEATURE_REGISTRY = FEATURE_REGISTRY
        self._db = km._db
        self._selected_feature: str | None = None
        self._pending_chord: str = ""
        self._capturing: bool = False

        self._init_controls()
        self._layout()
        self._populate_tree()
        self._populate_profile_list()
        self.Fit()
        self.SetMinSize(wx.Size(640, 480))
        self.CenterOnParent()

    # ------------------------------------------------------------------
    # Construction
    # ------------------------------------------------------------------

    def _init_controls(self) -> None:
        # Profile row
        self._lbl_profile = wx.StaticText(self, label="&Profile:")
        profiles = self._db.get_keyboard_profiles()
        active   = self._db.get_active_keyboard_profile()
        choices  = [p["name"] for p in profiles]
        active_name = active["name"] if active else ""
        self._cb_profile = wx.ComboBox(
            self, choices=choices, value=active_name,
            style=wx.CB_READONLY,
        )
        self._cb_profile.SetName("Profile")
        self._cb_profile.Bind(wx.EVT_COMBOBOX, self._on_profile_changed)

        self._btn_new_profile    = wx.Button(self, label="&New Profile")
        self._btn_delete_profile = wx.Button(self, label="&Delete Profile")
        self._btn_new_profile.Bind(wx.EVT_BUTTON,    self._on_new_profile)
        self._btn_delete_profile.Bind(wx.EVT_BUTTON, self._on_delete_profile)

        # Feature tree
        self._tree = wx.TreeCtrl(
            self,
            style=wx.TR_DEFAULT_STYLE | wx.TR_HIDE_ROOT | wx.TR_SINGLE,
        )
        self._tree.SetName("Features")
        self._tree.Bind(wx.EVT_TREE_SEL_CHANGED, self._on_tree_sel)

        # Right panel: current binding + capture
        self._lbl_feature_name = wx.StaticText(self, label="(no feature selected)")
        self._lbl_current      = wx.StaticText(self, label="Current binding:")
        self._txt_current      = wx.TextCtrl(
            self, style=wx.TE_READONLY,
        )
        self._txt_current.SetName("Current Binding")

        self._lbl_new          = wx.StaticText(self, label="New binding (press a key):")
        self._txt_capture      = wx.TextCtrl(
            self, style=wx.TE_READONLY,
        )
        self._txt_capture.SetName("Press Key to Capture")
        self._txt_capture.Bind(wx.EVT_KEY_DOWN, self._on_capture_key)
        self._txt_capture.Bind(wx.EVT_SET_FOCUS, lambda e: self._set_capturing(True))
        self._txt_capture.Bind(wx.EVT_KILL_FOCUS, lambda e: self._set_capturing(False))

        self._lbl_conflict = wx.StaticText(self, label="")
        self._lbl_conflict.SetForegroundColour(wx.Colour(180, 0, 0))

        self._btn_save     = wx.Button(self, label="&Save Binding")
        self._btn_reset    = wx.Button(self, label="&Reset to Default")
        self._btn_clear    = wx.Button(self, label="&Clear Binding")
        self._btn_save.Bind(wx.EVT_BUTTON,  self._on_save_binding)
        self._btn_reset.Bind(wx.EVT_BUTTON, self._on_reset_binding)
        self._btn_clear.Bind(wx.EVT_BUTTON, self._on_clear_binding)
        self._btn_save.Disable()
        self._btn_reset.Disable()
        self._btn_clear.Disable()

    def _layout(self) -> None:
        from arcscan.keyboard_manager import FEATURE_CATEGORIES, FEATURE_LABELS
        # Profile row
        prof_row = wx.BoxSizer(wx.HORIZONTAL)
        prof_row.Add(self._lbl_profile, 0, wx.ALIGN_CENTER_VERTICAL | wx.RIGHT, 6)
        prof_row.Add(self._cb_profile,  1, wx.EXPAND | wx.RIGHT, 6)
        prof_row.Add(self._btn_new_profile,    0, wx.RIGHT, 4)
        prof_row.Add(self._btn_delete_profile, 0)

        # Right panel
        right = wx.BoxSizer(wx.VERTICAL)
        right.Add(self._lbl_feature_name, 0, wx.BOTTOM, 8)
        right.Add(self._lbl_current,      0, wx.BOTTOM, 2)
        right.Add(self._txt_current,      0, wx.EXPAND | wx.BOTTOM, 8)
        right.Add(self._lbl_new,          0, wx.BOTTOM, 2)
        right.Add(self._txt_capture,      0, wx.EXPAND | wx.BOTTOM, 4)
        right.Add(self._lbl_conflict,     0, wx.BOTTOM, 8)
        btn_row = wx.BoxSizer(wx.HORIZONTAL)
        btn_row.Add(self._btn_save,  0, wx.RIGHT, 4)
        btn_row.Add(self._btn_reset, 0, wx.RIGHT, 4)
        btn_row.Add(self._btn_clear, 0)
        right.Add(btn_row, 0)

        # Main splitter area
        content = wx.BoxSizer(wx.HORIZONTAL)
        content.Add(self._tree, 1, wx.EXPAND | wx.RIGHT, 8)
        content.Add(right,      1, wx.EXPAND)

        # Outer
        outer = wx.BoxSizer(wx.VERTICAL)
        outer.Add(prof_row, 0, wx.EXPAND | wx.ALL, 8)
        outer.Add(wx.StaticLine(self), 0, wx.EXPAND | wx.LEFT | wx.RIGHT, 8)
        outer.Add(content,  1, wx.EXPAND | wx.ALL, 8)
        outer.Add(wx.StaticLine(self), 0, wx.EXPAND | wx.LEFT | wx.RIGHT, 8)
        outer.Add(self.CreateButtonSizer(wx.OK | wx.CANCEL), 0, wx.EXPAND | wx.ALL, 8)
        self.SetSizer(outer)

    def _populate_tree(self) -> None:
        from arcscan.keyboard_manager import FEATURE_CATEGORIES, FEATURE_LABELS, FEATURE_REGISTRY
        self._tree.DeleteAllItems()
        root = self._tree.AddRoot("Features")
        self._tree_items: dict[str, wx.TreeItemId] = {}

        cat_items: dict[str, wx.TreeItemId] = {}
        for feature in FEATURE_REGISTRY:
            cat = feature.split(".")[0]
            if cat not in cat_items:
                label = FEATURE_CATEGORIES.get(cat, cat.title())
                cat_items[cat] = self._tree.AppendItem(root, label)
            label = FEATURE_LABELS.get(feature, feature)
            item = self._tree.AppendItem(cat_items[cat], label)
            self._tree.SetItemData(item, feature)
            self._tree_items[feature] = item

        # Expand all categories.
        for item in cat_items.values():
            self._tree.Expand(item)

    def _populate_profile_list(self) -> None:
        profiles = self._db.get_keyboard_profiles()
        active   = self._db.get_active_keyboard_profile()
        choices  = [p["name"] for p in profiles]
        self._cb_profile.Set(choices)
        if active:
            self._cb_profile.SetValue(active["name"])

    def _get_active_profile_id(self) -> int | None:
        name = self._cb_profile.GetValue()
        for p in self._db.get_keyboard_profiles():
            if p["name"] == name:
                return p["id"]
        return None

    # ------------------------------------------------------------------
    # Events
    # ------------------------------------------------------------------

    def _set_capturing(self, capturing: bool) -> None:
        self._capturing = capturing
        if capturing:
            self._txt_capture.SetValue("Press a key combination...")
        elif not self._pending_chord:
            self._txt_capture.SetValue("")

    def _on_capture_key(self, event: wx.KeyEvent) -> None:
        from arcscan.keyboard_manager import KeyboardManager
        key = event.GetKeyCode()
        # Ignore pure modifier presses.
        if key in (wx.WXK_CONTROL, wx.WXK_SHIFT, wx.WXK_ALT,
                   wx.WXK_WINDOWS_LEFT, wx.WXK_WINDOWS_RIGHT):
            event.Skip()
            return
        chord = KeyboardManager.chord_from_event(event)
        self._pending_chord = chord
        self._txt_capture.SetValue(chord)
        self._update_conflict()
        if self._selected_feature:
            self._btn_save.Enable()

    def _on_tree_sel(self, event: wx.TreeEvent) -> None:
        item = event.GetItem()
        feature = self._tree.GetItemData(item)
        if not isinstance(feature, str):
            self._selected_feature = None
            self._lbl_feature_name.SetLabel("(no feature selected)")
            self._txt_current.SetValue("")
            self._txt_capture.SetValue("")
            self._lbl_conflict.SetLabel("")
            self._btn_save.Disable()
            self._btn_reset.Disable()
            self._btn_clear.Disable()
            return
        self._selected_feature = feature
        from arcscan.keyboard_manager import FEATURE_LABELS
        self._lbl_feature_name.SetLabel(FEATURE_LABELS.get(feature, feature))
        profile_id = self._get_active_profile_id()
        chord = self._km.get_chord_for(feature, profile_id)
        self._txt_current.SetValue(chord)
        self._txt_capture.SetValue("")
        self._pending_chord = ""
        self._lbl_conflict.SetLabel("")
        self._btn_save.Disable()
        self._btn_reset.Enable()
        self._btn_clear.Enable(bool(chord))

    def _update_conflict(self) -> None:
        if not self._pending_chord or not self._selected_feature:
            self._lbl_conflict.SetLabel("")
            return
        profile_id = self._get_active_profile_id()
        if profile_id is None:
            return
        conflict = self._km.chord_conflicts_with(
            self._pending_chord, self._selected_feature, profile_id
        )
        if conflict:
            from arcscan.keyboard_manager import FEATURE_LABELS
            conflict_name = FEATURE_LABELS.get(conflict, conflict)
            self._lbl_conflict.SetLabel(
                f'Conflict: already used by “{conflict_name}”'
            )
        else:
            self._lbl_conflict.SetLabel("")

    def _on_save_binding(self, _event: wx.Event) -> None:
        if not self._selected_feature or not self._pending_chord:
            return
        profile_id = self._get_active_profile_id()
        if profile_id is None:
            return
        self._km.set_chord(self._selected_feature, self._pending_chord, profile_id)
        self._txt_current.SetValue(self._pending_chord)
        self._pending_chord = ""
        self._txt_capture.SetValue("")
        self._lbl_conflict.SetLabel("")
        self._btn_save.Disable()

    def _on_reset_binding(self, _event: wx.Event) -> None:
        if not self._selected_feature:
            return
        profile_id = self._get_active_profile_id()
        if profile_id is None:
            return
        self._km.reset_chord(self._selected_feature, profile_id)
        from arcscan.keyboard_manager import FEATURE_REGISTRY
        default = FEATURE_REGISTRY.get(self._selected_feature, "")
        self._txt_current.SetValue(default)
        self._txt_capture.SetValue("")
        self._pending_chord = ""
        self._lbl_conflict.SetLabel("")
        self._btn_save.Disable()

    def _on_clear_binding(self, _event: wx.Event) -> None:
        if not self._selected_feature:
            return
        profile_id = self._get_active_profile_id()
        if profile_id is None:
            return
        self._km.set_chord(self._selected_feature, "", profile_id)
        self._txt_current.SetValue("")
        self._btn_clear.Disable()

    def _on_profile_changed(self, _event: wx.CommandEvent) -> None:
        profile_id = self._get_active_profile_id()
        if profile_id is not None:
            self._db.set_active_keyboard_profile(profile_id)
            self._km.reload()
        # Refresh displayed binding for selected feature.
        if self._selected_feature:
            chord = self._km.get_chord_for(self._selected_feature, profile_id)
            self._txt_current.SetValue(chord)

    def _on_new_profile(self, _event: wx.Event) -> None:
        name = wx.GetTextFromUser(
            "Enter a name for the new keyboard profile:",
            "New Profile", "", self,
        ).strip()
        if not name:
            return
        # Copy bindings from current profile.
        src_id = self._get_active_profile_id()
        new_id = self._db.create_keyboard_profile(name)
        if src_id is not None:
            self._db.copy_bindings(src_id, new_id)
        self._populate_profile_list()
        self._cb_profile.SetValue(name)
        self._db.set_active_keyboard_profile(new_id)
        self._km.reload()

    def _on_delete_profile(self, _event: wx.Event) -> None:
        name = self._cb_profile.GetValue()
        if name == "Default":
            wx.MessageBox("The Default profile cannot be deleted.",
                          "Delete Profile", wx.OK | wx.ICON_INFORMATION, self)
            return
        profile_id = self._get_active_profile_id()
        if profile_id is None:
            return
        if wx.MessageBox(
            f'Delete profile "{name}"? This cannot be undone.',
            "Delete Profile", wx.YES_NO | wx.ICON_QUESTION, self,
        ) != wx.YES:
            return
        self._db.delete_keyboard_profile(profile_id)
        # Activate Default
        for p in self._db.get_keyboard_profiles():
            if p["name"] == "Default":
                self._db.set_active_keyboard_profile(p["id"])
                break
        self._populate_profile_list()
        self._km.reload()


# ---------------------------------------------------------------------------
# HeaderFooterDialog  (Phase FMT)
# ---------------------------------------------------------------------------

class HeaderFooterDialog(wx.Dialog):
    """Dialog for editing the document header and footer text.

    The header appears at the top of each printed page; the footer at the
    bottom.  Both are stored as plain text on ``ArcScanDocument`` and are
    written into the exported RTF ``\\header`` and ``\\footer`` groups on save.

    Accessibility notes:
    - Both text areas have preceding labels and descriptive ``SetName()`` values.
    - Tab order: Header → Footer → OK → Cancel.
    """

    def __init__(
        self,
        parent: wx.Window,
        header_text: str = "",
        footer_text: str = "",
    ) -> None:
        super().__init__(
            parent,
            title="Header and Footer",
            style=wx.DEFAULT_DIALOG_STYLE | wx.RESIZE_BORDER,
        )
        self._init_controls(header_text, footer_text)
        self._layout()
        self.Fit()
        self.SetMinSize(wx.Size(440, 260))
        self.CenterOnParent()
        wx.CallAfter(self._txt_header.SetFocus)

    def _init_controls(self, header: str, footer: str) -> None:
        self._lbl_header = wx.StaticText(self, label="&Header (appears at top of each page):")
        self._txt_header = wx.TextCtrl(
            self, value=header, style=wx.TE_MULTILINE, size=(-1, 60)
        )
        self._txt_header.SetName("Header Text")

        self._lbl_footer = wx.StaticText(self, label="&Footer (appears at bottom of each page):")
        self._txt_footer = wx.TextCtrl(
            self, value=footer, style=wx.TE_MULTILINE, size=(-1, 60)
        )
        self._txt_footer.SetName("Footer Text")

    def _layout(self) -> None:
        outer = wx.BoxSizer(wx.VERTICAL)
        outer.Add(self._lbl_header, 0, wx.EXPAND | wx.ALL, 8)
        outer.Add(self._txt_header, 0, wx.EXPAND | wx.LEFT | wx.RIGHT | wx.BOTTOM, 8)
        outer.Add(self._lbl_footer, 0, wx.EXPAND | wx.LEFT | wx.RIGHT, 8)
        outer.Add(self._txt_footer, 0, wx.EXPAND | wx.LEFT | wx.RIGHT | wx.BOTTOM, 8)
        outer.Add(self.CreateButtonSizer(wx.OK | wx.CANCEL), 0, wx.EXPAND | wx.ALL, 8)
        self.SetSizer(outer)

    def get_header_text(self) -> str:
        return self._txt_header.GetValue()

    def get_footer_text(self) -> str:
        return self._txt_footer.GetValue()


# ---------------------------------------------------------------------------
# BulletsNumberingDialog  (Phase FMT)
# ---------------------------------------------------------------------------

class BulletsNumberingDialog(wx.Dialog):
    """Dialog for choosing a bullet or numbered-list style.

    Presents five options via radio buttons:
      - None (remove list formatting)
      - Bullets  (•)
      - Numbered (1, 2, 3 …)
      - Lower-case letters (a, b, c …)
      - Upper-case letters (A, B, C …)

    Returns a ``PFN_*`` constant (0 = remove) via :meth:`get_style`.

    Accessibility notes:
    - Radio buttons use ``wx.RB_GROUP`` so the group is announced as a set.
    - The first radio button receives focus on open.
    """

    _STYLES = [
        ("&None (remove list formatting)", 0),
        ("&Bullets  (•)",                  1),   # PFN_BULLET
        ("&Numbered  (1, 2, 3 …)",         2),   # PFN_ARABIC
        ("&Lower-case letters  (a, b, c …)", 3), # PFN_LCLETTER
        ("&Upper-case letters  (A, B, C …)", 4), # PFN_UCLETTER
    ]

    def __init__(self, parent: wx.Window, current_style: int = 0) -> None:
        super().__init__(
            parent,
            title="Bullets and Numbering",
            style=wx.DEFAULT_DIALOG_STYLE,
        )
        self._init_controls(current_style)
        self._layout()
        self.Fit()
        self.SetMinSize(self.GetSize())
        self.CenterOnParent()
        wx.CallAfter(self._radios[0].SetFocus)

    def _init_controls(self, current_style: int) -> None:
        self._radios: list[wx.RadioButton] = []
        for i, (label, style_val) in enumerate(self._STYLES):
            rb_style = wx.RB_GROUP if i == 0 else 0
            rb = wx.RadioButton(self, label=label, style=rb_style)
            if style_val == current_style:
                rb.SetValue(True)
            self._radios.append(rb)
        if not any(rb.GetValue() for rb in self._radios):
            self._radios[0].SetValue(True)

    def _layout(self) -> None:
        outer = wx.BoxSizer(wx.VERTICAL)
        for rb in self._radios:
            outer.Add(rb, 0, wx.EXPAND | wx.LEFT | wx.RIGHT | wx.TOP, 8)
        outer.AddSpacer(4)
        outer.Add(self.CreateButtonSizer(wx.OK | wx.CANCEL), 0, wx.EXPAND | wx.ALL, 8)
        self.SetSizer(outer)

    def get_style(self) -> int:
        """Return the selected PFN_* constant (0 = remove list formatting)."""
        for rb, (_, style_val) in zip(self._radios, self._STYLES):
            if rb.GetValue():
                return style_val
        return 0


# ---------------------------------------------------------------------------
# SpeechSettingsDialog  (Phase SPEECH)
# ---------------------------------------------------------------------------

class SpeechSettingsDialog(wx.Dialog):
    """Dialog for configuring Windows SAPI speech output.

    Layout:
    - wx.Notebook with two tabs:
      1. "Voice" — wx.TreeCtrl (SAPI5 → language → voice) on the left;
         rate slider, volume slider, and a Test button on the right.
      2. "Pronunciation" — scoped word→phoneme table with Add/Edit/Delete.
    - Bottom: profile name + Save Profile, profile choice, OK/Cancel.

    On OK the selected voice, rate, and volume are applied to the engine.

    Accessibility notes:
    - Every slider has a preceding label and SetName().
    - TreeCtrl uses TR_HIDE_ROOT so the "Features" root is not announced.
    - Voice items are named as "<name> (<language>)" for clear screen reader
      announcement when navigating the tree.
    - Sliders are followed by a static value label that updates live.
    """

    def __init__(self, parent: wx.Window, engine, db=None) -> None:
        super().__init__(
            parent,
            title="Speech Settings",
            style=wx.DEFAULT_DIALOG_STYLE | wx.RESIZE_BORDER,
        )
        self._engine        = engine
        self._db            = db
        self._selected_idx  = engine.get_current_voice_index()
        self._voices        = engine.enumerate_voices()

        self._init_controls()
        self._layout()
        self._populate_tree()
        self._load_profiles()
        self.Fit()
        self.SetMinSize(wx.Size(660, 480))
        self.CenterOnParent()

    # ------------------------------------------------------------------
    # Construction
    # ------------------------------------------------------------------

    def _init_controls(self) -> None:
        self._notebook = wx.Notebook(self)

        # ---- Voice tab -----------------------------------------------
        self._voice_page = wx.Panel(self._notebook)

        self._tree = wx.TreeCtrl(
            self._voice_page,
            style=wx.TR_DEFAULT_STYLE | wx.TR_HIDE_ROOT | wx.TR_SINGLE,
        )
        self._tree.SetName("Voice Selection")
        self._tree.Bind(wx.EVT_TREE_SEL_CHANGED, self._on_voice_selected)

        self._lbl_selected = wx.StaticText(
            self._voice_page, label="No voice selected",
            style=wx.ST_NO_AUTORESIZE,
        )
        font = self._lbl_selected.GetFont()
        font.SetWeight(wx.FONTWEIGHT_BOLD)
        self._lbl_selected.SetFont(font)

        self._lbl_rate   = wx.StaticText(self._voice_page, label="&Rate:")
        self._sl_rate    = wx.Slider(
            self._voice_page, minValue=-10, maxValue=10,
            value=self._engine.get_rate(),
            style=wx.SL_HORIZONTAL | wx.SL_AUTOTICKS,
        )
        self._sl_rate.SetName("Speech Rate")
        self._sl_rate.Bind(wx.EVT_SLIDER, self._on_rate_changed)
        self._lbl_rate_val = wx.StaticText(
            self._voice_page,
            label=str(self._engine.get_rate()),
            style=wx.ST_NO_AUTORESIZE,
        )
        self._lbl_rate_val.SetMinSize(wx.Size(30, -1))

        self._lbl_vol  = wx.StaticText(self._voice_page, label="&Volume:")
        self._sl_vol   = wx.Slider(
            self._voice_page, minValue=0, maxValue=100,
            value=self._engine.get_volume(),
            style=wx.SL_HORIZONTAL | wx.SL_AUTOTICKS,
        )
        self._sl_vol.SetName("Volume")
        self._sl_vol.Bind(wx.EVT_SLIDER, self._on_vol_changed)
        self._lbl_vol_val = wx.StaticText(
            self._voice_page,
            label=str(self._engine.get_volume()),
            style=wx.ST_NO_AUTORESIZE,
        )
        self._lbl_vol_val.SetMinSize(wx.Size(30, -1))

        self._btn_test = wx.Button(self._voice_page, label="&Test Voice")
        self._btn_test.Bind(wx.EVT_BUTTON, self._on_test)

        # ---- Pronunciation tab ----------------------------------------
        self._pron_page = wx.Panel(self._notebook)

        self._lbl_scope = wx.StaticText(self._pron_page, label="&Scope:")
        self._cb_scope  = wx.Choice(
            self._pron_page,
            choices=["global", "engine:SAPI5", "language:en-US", "language:en-GB",
                     "language:af-ZA", "language:fr-FR", "language:de-DE"],
        )
        self._cb_scope.SetName("Pronunciation Scope")
        self._cb_scope.SetSelection(0)
        self._cb_scope.Bind(wx.EVT_CHOICE, self._on_scope_changed)

        self._lst_pron = wx.ListCtrl(
            self._pron_page,
            style=wx.LC_REPORT | wx.LC_SINGLE_SEL | wx.BORDER_SIMPLE,
        )
        self._lst_pron.SetName("Pronunciation Entries")
        self._lst_pron.InsertColumn(0, "Word",    width=160)
        self._lst_pron.InsertColumn(1, "Phoneme", width=280)
        self._lst_pron.Bind(wx.EVT_LIST_ITEM_SELECTED, self._on_pron_selected)

        self._btn_pron_add    = wx.Button(self._pron_page, label="&Add")
        self._btn_pron_edit   = wx.Button(self._pron_page, label="&Edit")
        self._btn_pron_delete = wx.Button(self._pron_page, label="&Delete")
        self._btn_pron_add.Bind(wx.EVT_BUTTON,    self._on_pron_add)
        self._btn_pron_edit.Bind(wx.EVT_BUTTON,   self._on_pron_edit)
        self._btn_pron_delete.Bind(wx.EVT_BUTTON, self._on_pron_delete)
        self._btn_pron_edit.Disable()
        self._btn_pron_delete.Disable()

        self._notebook.AddPage(self._voice_page, "&Voice")
        self._notebook.AddPage(self._pron_page,  "&Pronunciation")

        # ---- Profile row (below notebook) ----------------------------
        self._lbl_profile  = wx.StaticText(self, label="&Profile:")
        self._cb_profile   = wx.Choice(self, choices=[])
        self._cb_profile.SetName("Speech Profile")
        self._cb_profile.Bind(wx.EVT_CHOICE, self._on_profile_load)

        self._txt_prof_name = wx.TextCtrl(self, value="Default")
        self._txt_prof_name.SetName("Profile Name")
        self._btn_save_prof = wx.Button(self, label="&Save Profile")
        self._btn_save_prof.Bind(wx.EVT_BUTTON, self._on_save_profile)
        self._btn_del_prof  = wx.Button(self, label="&Delete Profile")
        self._btn_del_prof.Bind(wx.EVT_BUTTON,  self._on_delete_profile)

    def _layout(self) -> None:
        # Voice page
        right = wx.BoxSizer(wx.VERTICAL)
        right.Add(self._lbl_selected, 0, wx.EXPAND | wx.BOTTOM, 12)

        rate_row = wx.BoxSizer(wx.HORIZONTAL)
        rate_row.Add(self._lbl_rate, 0, wx.ALIGN_CENTER_VERTICAL | wx.RIGHT, 6)
        rate_row.Add(self._sl_rate,  1, wx.EXPAND)
        rate_row.Add(self._lbl_rate_val, 0, wx.ALIGN_CENTER_VERTICAL | wx.LEFT, 6)
        right.Add(rate_row, 0, wx.EXPAND | wx.BOTTOM, 8)

        vol_row = wx.BoxSizer(wx.HORIZONTAL)
        vol_row.Add(self._lbl_vol,   0, wx.ALIGN_CENTER_VERTICAL | wx.RIGHT, 6)
        vol_row.Add(self._sl_vol,    1, wx.EXPAND)
        vol_row.Add(self._lbl_vol_val, 0, wx.ALIGN_CENTER_VERTICAL | wx.LEFT, 6)
        right.Add(vol_row, 0, wx.EXPAND | wx.BOTTOM, 12)
        right.Add(self._btn_test, 0)

        voice_sizer = wx.BoxSizer(wx.HORIZONTAL)
        voice_sizer.Add(self._tree, 1, wx.EXPAND | wx.ALL, 8)
        voice_sizer.Add(right,      1, wx.EXPAND | wx.ALL, 8)
        self._voice_page.SetSizer(voice_sizer)

        # Pronunciation page
        scope_row = wx.BoxSizer(wx.HORIZONTAL)
        scope_row.Add(self._lbl_scope, 0, wx.ALIGN_CENTER_VERTICAL | wx.RIGHT, 6)
        scope_row.Add(self._cb_scope,  1, wx.EXPAND)

        pron_btn_col = wx.BoxSizer(wx.VERTICAL)
        pron_btn_col.Add(self._btn_pron_add,    0, wx.EXPAND | wx.BOTTOM, 4)
        pron_btn_col.Add(self._btn_pron_edit,   0, wx.EXPAND | wx.BOTTOM, 4)
        pron_btn_col.Add(self._btn_pron_delete, 0, wx.EXPAND)

        pron_main = wx.BoxSizer(wx.HORIZONTAL)
        pron_main.Add(self._lst_pron, 1, wx.EXPAND | wx.RIGHT, 6)
        pron_main.Add(pron_btn_col,   0, wx.ALIGN_TOP)

        pron_sizer = wx.BoxSizer(wx.VERTICAL)
        pron_sizer.Add(scope_row, 0, wx.EXPAND | wx.ALL, 8)
        pron_sizer.Add(pron_main, 1, wx.EXPAND | wx.LEFT | wx.RIGHT | wx.BOTTOM, 8)
        self._pron_page.SetSizer(pron_sizer)

        # Profile row
        prof_row = wx.BoxSizer(wx.HORIZONTAL)
        prof_row.Add(self._lbl_profile,   0, wx.ALIGN_CENTER_VERTICAL | wx.RIGHT, 6)
        prof_row.Add(self._cb_profile,    1, wx.EXPAND | wx.RIGHT, 8)
        prof_row.Add(self._txt_prof_name, 1, wx.EXPAND | wx.RIGHT, 4)
        prof_row.Add(self._btn_save_prof, 0, wx.RIGHT, 4)
        prof_row.Add(self._btn_del_prof,  0)

        # Outer
        outer = wx.BoxSizer(wx.VERTICAL)
        outer.Add(self._notebook, 1, wx.EXPAND | wx.ALL, 8)
        outer.Add(wx.StaticLine(self), 0, wx.EXPAND | wx.LEFT | wx.RIGHT, 8)
        outer.Add(prof_row, 0, wx.EXPAND | wx.ALL, 8)
        outer.Add(wx.StaticLine(self), 0, wx.EXPAND | wx.LEFT | wx.RIGHT, 8)
        outer.Add(self.CreateButtonSizer(wx.OK | wx.CANCEL), 0, wx.EXPAND | wx.ALL, 8)
        self.SetSizer(outer)

    # ------------------------------------------------------------------
    # Voice tab events
    # ------------------------------------------------------------------

    def _on_voice_selected(self, event: wx.TreeEvent) -> None:
        item = event.GetItem()
        voice_id = self._tree.GetItemData(item)
        if isinstance(voice_id, int):
            self._selected_idx = voice_id
            name = self._tree.GetItemText(item)
            self._lbl_selected.SetLabel(name)
        event.Skip()

    def _on_rate_changed(self, _event: wx.CommandEvent) -> None:
        val = self._sl_rate.GetValue()
        self._lbl_rate_val.SetLabel(str(val))

    def _on_vol_changed(self, _event: wx.CommandEvent) -> None:
        val = self._sl_vol.GetValue()
        self._lbl_vol_val.SetLabel(str(val))

    def _on_test(self, _event: wx.CommandEvent) -> None:
        if not self._engine.is_available():
            wx.MessageBox(
                "SAPI is not available on this system.\n"
                "Ensure Microsoft Speech API 5 is installed.",
                "Speech Settings", wx.OK | wx.ICON_WARNING, self,
            )
            return
        if self._selected_idx >= 0:
            self._engine.set_voice_by_index(self._selected_idx)
        self._engine.set_rate(self._sl_rate.GetValue())
        self._engine.set_volume(self._sl_vol.GetValue())
        self._engine.speak("Testing speech output. Hello from ArcScan.")

    # ------------------------------------------------------------------
    # Pronunciation tab events
    # ------------------------------------------------------------------

    def _refresh_pron_list(self) -> None:
        self._lst_pron.DeleteAllItems()
        if self._db is None:
            return
        scope = self._cb_scope.GetString(self._cb_scope.GetSelection())
        try:
            entries = self._db.get_pronunciation_entries(scope)
        except Exception:
            return
        for e in entries:
            idx = self._lst_pron.InsertItem(self._lst_pron.GetItemCount(), e["word"])
            self._lst_pron.SetItem(idx, 1, e["phoneme"])
            self._lst_pron.SetItemData(idx, e["id"])
        self._btn_pron_edit.Disable()
        self._btn_pron_delete.Disable()

    def _on_scope_changed(self, _event: wx.CommandEvent) -> None:
        self._refresh_pron_list()

    def _on_pron_selected(self, _event: wx.ListEvent) -> None:
        self._btn_pron_edit.Enable()
        self._btn_pron_delete.Enable()

    def _on_pron_add(self, _event: wx.CommandEvent) -> None:
        if self._db is None:
            return
        scope = self._cb_scope.GetString(self._cb_scope.GetSelection())
        word = wx.GetTextFromUser("Word:", "Add Pronunciation", "", self).strip()
        if not word:
            return
        phoneme = wx.GetTextFromUser(
            f"IPA phoneme for \"{word}\":", "Add Pronunciation", "", self
        ).strip()
        if not phoneme:
            return
        try:
            self._db.upsert_pronunciation(scope, word, phoneme)
        except Exception as exc:
            wx.MessageBox(str(exc), "Add Pronunciation", wx.OK | wx.ICON_ERROR, self)
        self._refresh_pron_list()

    def _on_pron_edit(self, _event: wx.CommandEvent) -> None:
        if self._db is None:
            return
        idx = self._lst_pron.GetFirstSelected()
        if idx < 0:
            return
        scope   = self._cb_scope.GetString(self._cb_scope.GetSelection())
        word    = self._lst_pron.GetItemText(idx, 0)
        phoneme = self._lst_pron.GetItemText(idx, 1)
        new_phoneme = wx.GetTextFromUser(
            f"IPA phoneme for \"{word}\":", "Edit Pronunciation", phoneme, self
        ).strip()
        if new_phoneme and new_phoneme != phoneme:
            try:
                self._db.upsert_pronunciation(scope, word, new_phoneme)
            except Exception as exc:
                wx.MessageBox(str(exc), "Edit Pronunciation",
                              wx.OK | wx.ICON_ERROR, self)
            self._refresh_pron_list()

    def _on_pron_delete(self, _event: wx.CommandEvent) -> None:
        if self._db is None:
            return
        idx = self._lst_pron.GetFirstSelected()
        if idx < 0:
            return
        entry_id = self._lst_pron.GetItemData(idx)
        word     = self._lst_pron.GetItemText(idx, 0)
        if wx.MessageBox(
            f'Delete pronunciation for "{word}"?',
            "Delete Pronunciation", wx.YES_NO | wx.ICON_QUESTION, self,
        ) == wx.YES:
            try:
                self._db.delete_pronunciation(entry_id)
            except Exception:
                pass
            self._refresh_pron_list()

    # ------------------------------------------------------------------
    # Profile management
    # ------------------------------------------------------------------

    def _load_profiles(self) -> None:
        if self._db is None:
            return
        try:
            profiles = self._db.get_speech_profiles()
            names    = [p["name"] for p in profiles]
            self._cb_profile.Set(names)
            active = self._db.get_active_speech_profile()
            if active:
                self._cb_profile.SetStringSelection(active["name"])
                self._txt_prof_name.SetValue(active["name"])
        except Exception:
            pass

    def _on_profile_load(self, _event: wx.CommandEvent) -> None:
        if self._db is None:
            return
        name = self._cb_profile.GetStringSelection()
        if not name:
            return
        try:
            for p in self._db.get_speech_profiles():
                if p["name"] == name:
                    self._sl_rate.SetValue(p.get("rate", 0))
                    self._lbl_rate_val.SetLabel(str(p.get("rate", 0)))
                    self._sl_vol.SetValue(p.get("volume", 100))
                    self._lbl_vol_val.SetLabel(str(p.get("volume", 100)))
                    self._txt_prof_name.SetValue(name)
                    voice_name = p.get("voice_id", "")
                    if voice_name:
                        for v in self._voices:
                            if v["name"] == voice_name:
                                self._selected_idx = v["id"]
                                if v["id"] in self._tree_item_map:
                                    self._tree.SelectItem(
                                        self._tree_item_map[v["id"]]
                                    )
                                break
                    break
        except Exception:
            pass

    def _on_save_profile(self, _event: wx.CommandEvent) -> None:
        if self._db is None:
            return
        name = self._txt_prof_name.GetValue().strip()
        if not name:
            wx.MessageBox("Enter a profile name.", "Save Profile",
                          wx.OK | wx.ICON_WARNING, self)
            return
        voice_name = ""
        if 0 <= self._selected_idx < len(self._voices):
            voice_name = self._voices[self._selected_idx]["name"]
        profile = {
            "name":    name,
            "rate":    self._sl_rate.GetValue(),
            "volume":  self._sl_vol.GetValue(),
            "voice_id": voice_name,
            "is_active": 1,
        }
        try:
            self._db.upsert_speech_profile(profile)
            self._load_profiles()
            self._cb_profile.SetStringSelection(name)
        except Exception as exc:
            wx.MessageBox(str(exc), "Save Profile", wx.OK | wx.ICON_ERROR, self)

    def _on_delete_profile(self, _event: wx.CommandEvent) -> None:
        if self._db is None:
            return
        name = self._cb_profile.GetStringSelection()
        if not name:
            return
        if name == "Default":
            wx.MessageBox("The Default profile cannot be deleted.", "Delete Profile",
                          wx.OK | wx.ICON_INFORMATION, self)
            return
        if wx.MessageBox(
            f'Delete profile "{name}"?',
            "Delete Profile", wx.YES_NO | wx.ICON_QUESTION, self,
        ) != wx.YES:
            return
        try:
            for p in self._db.get_speech_profiles():
                if p["name"] == name:
                    self._db.delete_speech_profile(p["id"])
                    break
            self._load_profiles()
        except Exception as exc:
            wx.MessageBox(str(exc), "Delete Profile", wx.OK | wx.ICON_ERROR, self)

    # ------------------------------------------------------------------
    # Public result accessor
    # ------------------------------------------------------------------

    def apply_to_engine(self) -> None:
        """Apply the dialog's voice/rate/volume settings to the engine."""
        if self._selected_idx >= 0:
            self._engine.set_voice_by_index(self._selected_idx)
        self._engine.set_rate(self._sl_rate.GetValue())
        self._engine.set_volume(self._sl_vol.GetValue())

    # ------------------------------------------------------------------
    # Tree population
    # ------------------------------------------------------------------

    def _populate_tree(self) -> None:
        self._tree.DeleteAllItems()
        root = self._tree.AddRoot("Speech")
        self._tree_item_map: dict[int, wx.TreeItemId] = {}

        by_lang: dict[str, list[dict]] = {}
        for v in self._voices:
            by_lang.setdefault(v["language_bcp47"], []).append(v)

        engine_item = self._tree.AppendItem(root, "SAPI5")

        for lang_bcp47 in sorted(by_lang.keys()):
            lang_item = self._tree.AppendItem(engine_item, _bcp47_display(lang_bcp47))
            for voice in by_lang[lang_bcp47]:
                voice_item = self._tree.AppendItem(lang_item, voice["name"])
                self._tree.SetItemData(voice_item, voice["id"])
                self._tree_item_map[voice["id"]] = voice_item
                if voice["id"] == self._selected_idx:
                    self._tree.SelectItem(voice_item)
                    self._lbl_selected.SetLabel(voice["name"])
            self._tree.Expand(lang_item)
        self._tree.Expand(engine_item)

        if not self._voices:
            self._tree.AppendItem(engine_item, "(no voices installed)")

        self._refresh_pron_list()


# ---------------------------------------------------------------------------
# ScanDialog  (Phase OCR / SCAN-2 — threaded, timed, background-capable)
# ---------------------------------------------------------------------------

class ScanDialog(wx.Dialog):
    """Dialog for acquiring pages from a WIA scanner.

    Operation types
    ---------------
    Scan Only
        Acquire image(s) only — no OCR.
    Scan and Recognize
        Acquire image(s) then run OCR.
    Recognize Only
        No WIA acquisition.  Caller should open OcrRunnerDialog instead.

    Scan modes
    ----------
    Single Page, Multi-Page (ADF), Manual Multi-Page, Timed (countdown).

    All WIA and OCR operations run on daemon threads to keep the UI responsive.
    The dialog may be used modally (ShowModal) or non-modally (Show) when
    *result_callback* is supplied and ``wants_background()`` returns True.
    """

    _OP_TYPES    = ["Scan Only", "Scan and Recognize", "Recognize Only"]
    _SCAN_MODES  = ["Single Page", "Multi-Page (ADF)", "Manual Multi-Page",
                    "Timed (countdown)"]
    _DPI_CHOICES = ["75", "150", "300", "600"]
    _COLOR_MODES = ["Color", "Grayscale", "Black & White"]
    _INSERT_POS  = ["After current page", "Before current page",
                    "At beginning", "At end"]
    _OCR_ENGINES = ["Tesseract", "PaddleOCR", "Windows OCR"]
    _OUT_MODES   = ["Image only", "Image + Text", "Text only"]
    _DEST_CHOICES = ["Current document", "New document"]
    _OCR_LANGS   = [
        ("eng", "English"), ("afr", "Afrikaans"), ("fra", "French"),
        ("deu", "German"),  ("spa", "Spanish"),   ("ita", "Italian"),
        ("por", "Portuguese"), ("nld", "Dutch"),  ("rus", "Russian"),
        ("chi_sim", "Chinese (Simplified)"), ("jpn", "Japanese"),
        ("ara", "Arabic"),
    ]

    def __init__(
        self,
        parent: wx.Window,
        db=None,
        result_callback=None,
        document=None,
        current_page_idx: int = 0,
    ) -> None:
        super().__init__(
            parent,
            title="Scan Document",
            style=wx.DEFAULT_DIALOG_STYLE | wx.RESIZE_BORDER,
        )
        self._db               = db
        self._result_callback  = result_callback
        self._document         = document
        self._current_page_idx = current_page_idx
        self._pages: list[dict] = []
        self._devices: list[dict] = []
        self._scanning         = False
        self._alive            = True
        self._cancel_event     = threading.Event()
        self._countdown_remaining = 0
        self._countdown_timer  = wx.Timer(self)

        try:
            from arcscan.ocr_utils import list_tesseract_langs
            installed = list_tesseract_langs()
            self._ocr_lang_codes = installed if installed else [c for c, _ in self._OCR_LANGS]
        except Exception:
            self._ocr_lang_codes = [c for c, _ in self._OCR_LANGS]

        self._init_controls()
        self._layout()
        self._on_op_type_changed()
        self.Bind(wx.EVT_TIMER, self._on_countdown_tick, self._countdown_timer)
        self.Bind(wx.EVT_CLOSE, self._on_close)
        self._refresh_devices()

        self.Fit()
        self.SetMinSize(wx.Size(600, 540))
        self.CenterOnParent()

    # ------------------------------------------------------------------
    # Construction
    # ------------------------------------------------------------------

    def _init_controls(self) -> None:
        self._lbl_op = wx.StaticText(self, label="&Operation:")
        self._rb_op: list[wx.RadioButton] = []
        for i, op in enumerate(self._OP_TYPES):
            rb = wx.RadioButton(self, label=op,
                                style=wx.RB_GROUP if i == 0 else 0)
            rb.Bind(wx.EVT_RADIOBUTTON, self._on_op_type_changed)
            self._rb_op.append(rb)
        self._rb_op[1].SetValue(True)

        self._lbl_dev = wx.StaticText(self, label="&Scanner:")
        self._cb_dev  = wx.Choice(self, choices=["Searching…"])
        self._cb_dev.SetName("Scanner")
        self._btn_refresh = wx.Button(self, label="&Refresh")
        self._btn_refresh.Bind(wx.EVT_BUTTON, lambda _: self._refresh_devices())
        self._btn_test = wx.Button(self, label="&Test Connection")
        self._btn_test.SetName("Test Connection")
        self._btn_test.SetToolTip(
            "Attempt to connect to the selected scanner and report whether it is reachable."
        )
        self._btn_test.Bind(wx.EVT_BUTTON, self._on_test_connection)

        self._lbl_dpi = wx.StaticText(self, label="&Resolution (DPI):")
        self._rb_dpi: list[wx.RadioButton] = []
        for i, dpi in enumerate(self._DPI_CHOICES):
            rb = wx.RadioButton(self, label=dpi,
                                style=wx.RB_GROUP if i == 0 else 0)
            if dpi == "300":
                rb.SetValue(True)
            self._rb_dpi.append(rb)

        self._lbl_color = wx.StaticText(self, label="&Colour mode:")
        self._rb_color: list[wx.RadioButton] = []
        for i, mode in enumerate(self._COLOR_MODES):
            rb = wx.RadioButton(self, label=mode,
                                style=wx.RB_GROUP if i == 0 else 0)
            if mode == "Grayscale":
                rb.SetValue(True)
            self._rb_color.append(rb)

        self._lbl_mode = wx.StaticText(self, label="&Scan mode:")
        self._rb_mode: list[wx.RadioButton] = []
        for i, mode in enumerate(self._SCAN_MODES):
            rb = wx.RadioButton(self, label=mode,
                                style=wx.RB_GROUP if i == 0 else 0)
            if mode == "Single Page":
                rb.SetValue(True)
            rb.Bind(wx.EVT_RADIOBUTTON, self._on_mode_changed)
            self._rb_mode.append(rb)

        self._lbl_countdown = wx.StaticText(self, label="&Countdown (seconds):")
        self._sp_countdown  = wx.SpinCtrl(self, min=1, max=120, initial=10)
        self._sp_countdown.SetName("Countdown Seconds")

        self._lbl_insert = wx.StaticText(self, label="&Insert pages:")
        self._rb_insert: list[wx.RadioButton] = []
        for i, pos in enumerate(self._INSERT_POS):
            rb = wx.RadioButton(self, label=pos,
                                style=wx.RB_GROUP if i == 0 else 0)
            self._rb_insert.append(rb)
        self._rb_insert[0].SetValue(True)

        self._lbl_ocr_eng = wx.StaticText(self, label="OCR &engine:")
        self._rb_ocr: list[wx.RadioButton] = []
        for i, eng in enumerate(self._OCR_ENGINES):
            rb = wx.RadioButton(self, label=eng,
                                style=wx.RB_GROUP if i == 0 else 0)
            self._rb_ocr.append(rb)
        self._rb_ocr[0].SetValue(True)

        self._lbl_ocr_lang = wx.StaticText(self, label="OCR &language:")
        self._cb_ocr_lang  = wx.Choice(self, choices=self._ocr_lang_codes)
        self._cb_ocr_lang.SetName("OCR Language")
        try:
            self._cb_ocr_lang.SetSelection(self._ocr_lang_codes.index("eng"))
        except ValueError:
            if self._ocr_lang_codes:
                self._cb_ocr_lang.SetSelection(0)

        self._lbl_dest = wx.StaticText(self, label="&Destination:")
        self._rb_dest: list[wx.RadioButton] = []
        for i, dest in enumerate(self._DEST_CHOICES):
            rb = wx.RadioButton(self, label=dest,
                                style=wx.RB_GROUP if i == 0 else 0)
            self._rb_dest.append(rb)
        self._rb_dest[0].SetValue(True)

        self._chk_background = wx.CheckBox(self, label="Scan in &background (non-blocking)")
        self._chk_background.SetName("Background Scan")

        self._lbl_status = wx.StaticText(
            self, label="Configure settings and click Scan.",
            style=wx.ST_NO_AUTORESIZE,
        )
        self._lbl_status.SetName("Scan Status")
        self._gauge = wx.Gauge(self, range=100, style=wx.GA_HORIZONTAL | wx.GA_SMOOTH)
        self._gauge.Hide()

        self._btn_scan      = wx.Button(self, label="&Scan")
        self._btn_scan_next = wx.Button(self, label="Scan &Next Page")
        self._btn_done      = wx.Button(self, wx.ID_OK, label="&Done")
        # Plain ID (not wx.ID_CANCEL) so wxWidgets does NOT auto-dismiss the
        # modal dialog before our handler can inspect scanning state.
        self._btn_cancel    = wx.Button(self, label="&Cancel")
        self._btn_cancel.SetName("Cancel")
        self._btn_scan.Bind(wx.EVT_BUTTON, self._on_scan)
        self._btn_scan_next.Bind(wx.EVT_BUTTON, self._on_scan_next)
        self._btn_done.Bind(wx.EVT_BUTTON, lambda _: self._finish())
        self._btn_cancel.Bind(wx.EVT_BUTTON, self._on_cancel_btn)
        self._btn_scan_next.Hide()
        self._btn_done.Hide()

    def _layout(self) -> None:
        def _radio_row(radios):
            row = wx.BoxSizer(wx.HORIZONTAL)
            for rb in radios:
                row.Add(rb, 0, wx.RIGHT, 8)
            return row

        grid = wx.FlexGridSizer(rows=0, cols=2, vgap=8, hgap=8)
        grid.AddGrowableCol(1, 1)

        def _add(lbl, ctrl):
            grid.Add(lbl, 0, wx.ALIGN_CENTER_VERTICAL)
            if isinstance(ctrl, wx.Window):
                grid.Add(ctrl, 1, wx.EXPAND)
            else:
                grid.Add(ctrl, 1, wx.EXPAND)

        dev_row = wx.BoxSizer(wx.HORIZONTAL)
        dev_row.Add(self._cb_dev, 1, wx.EXPAND | wx.RIGHT, 4)
        dev_row.Add(self._btn_refresh,  0, wx.RIGHT, 4)
        dev_row.Add(self._btn_test,     0)

        _add(self._lbl_op,        _radio_row(self._rb_op))
        _add(self._lbl_dev,       dev_row)
        _add(self._lbl_dpi,       _radio_row(self._rb_dpi))
        _add(self._lbl_color,     _radio_row(self._rb_color))
        _add(self._lbl_mode,      _radio_row(self._rb_mode))
        _add(self._lbl_countdown, self._sp_countdown)
        _add(self._lbl_insert,    _radio_row(self._rb_insert))
        _add(self._lbl_ocr_eng,   _radio_row(self._rb_ocr))
        _add(self._lbl_ocr_lang,  self._cb_ocr_lang)
        _add(self._lbl_dest,      _radio_row(self._rb_dest))

        btn_row = wx.BoxSizer(wx.HORIZONTAL)
        btn_row.Add(self._btn_scan,      0, wx.RIGHT, 4)
        btn_row.Add(self._btn_scan_next, 0, wx.RIGHT, 4)
        btn_row.Add(self._btn_done,      0, wx.RIGHT, 4)
        btn_row.Add(self._btn_cancel,    0)

        outer = wx.BoxSizer(wx.VERTICAL)
        outer.Add(grid,                0, wx.EXPAND | wx.ALL, 10)
        outer.Add(wx.StaticLine(self), 0, wx.EXPAND | wx.LEFT | wx.RIGHT, 10)
        outer.Add(self._chk_background, 0, wx.LEFT | wx.RIGHT | wx.TOP, 10)
        outer.Add(self._lbl_status,    0, wx.EXPAND | wx.ALL, 10)
        outer.Add(self._gauge,         0, wx.EXPAND | wx.LEFT | wx.RIGHT | wx.BOTTOM, 10)
        outer.Add(btn_row,             0, wx.ALIGN_RIGHT | wx.ALL, 10)
        self.SetSizer(outer)

    # ------------------------------------------------------------------
    # Control state helpers
    # ------------------------------------------------------------------

    def _on_op_type_changed(self, _event=None) -> None:
        op = self._get_op_type()
        is_scan = op in ("Scan Only", "Scan and Recognize")
        is_ocr  = op == "Scan and Recognize"
        for ctrl in (
            self._lbl_dev, self._cb_dev, self._btn_refresh,
            self._lbl_dpi, *self._rb_dpi,
            self._lbl_color, *self._rb_color,
            self._lbl_mode, *self._rb_mode,
            self._lbl_insert, *self._rb_insert,
        ):
            ctrl.Show(is_scan)
        for ctrl in (self._lbl_ocr_eng, *self._rb_ocr,
                     self._lbl_ocr_lang, self._cb_ocr_lang):
            ctrl.Show(is_ocr)
        self._btn_scan.SetLabel("&Recognize…" if op == "Recognize Only" else "&Scan")
        self._update_countdown_visibility()
        self.Layout()

    def _on_mode_changed(self, _event=None) -> None:
        self._update_countdown_visibility()

    def _update_countdown_visibility(self) -> None:
        is_scan  = self._get_op_type() in ("Scan Only", "Scan and Recognize")
        is_timed = self._get_scan_mode() == "Timed (countdown)"
        show = is_scan and is_timed
        self._lbl_countdown.Show(show)
        self._sp_countdown.Show(show)
        self.Layout()

    # ------------------------------------------------------------------
    # Device discovery (background thread)
    # ------------------------------------------------------------------

    def _refresh_devices(self) -> None:
        self._btn_refresh.Disable()
        self._set_status("Searching for scanners…")
        threading.Thread(target=self._refresh_worker, daemon=True).start()

    def _refresh_worker(self) -> None:
        from arcscan.scan_utils import list_wia_devices
        try:
            devices = list_wia_devices()
        except Exception:
            devices = []
        wx.CallAfter(self._on_devices_found, devices)

    def _on_devices_found(self, devices: list) -> None:
        if not self._alive:
            return
        self._devices = devices
        self._cb_dev.Clear()
        if devices:
            for d in devices:
                self._cb_dev.Append(d["name"])
            self._cb_dev.SetSelection(0)
            self._set_status("Ready. Configure settings and click Scan.")
        else:
            self._cb_dev.Append("(no WIA scanners found)")
            self._cb_dev.SetSelection(0)
            self._set_status("No WIA scanners found. Connect a scanner and click Refresh.")
        self._btn_refresh.Enable()

    # ------------------------------------------------------------------
    # Value accessors
    # ------------------------------------------------------------------

    def _get_op_type(self) -> str:
        for rb, op in zip(self._rb_op, self._OP_TYPES):
            if rb.GetValue():
                return op
        return "Scan and Recognize"

    def _get_scan_mode(self) -> str:
        for rb, mode in zip(self._rb_mode, self._SCAN_MODES):
            if rb.GetValue():
                return mode
        return "Single Page"

    def _get_dpi(self) -> int:
        for rb, dpi_str in zip(self._rb_dpi, self._DPI_CHOICES):
            if rb.GetValue():
                return int(dpi_str)
        return 300

    def _get_color_mode(self) -> str:
        for rb, mode in zip(self._rb_color, self._COLOR_MODES):
            if rb.GetValue():
                return mode.lower()
        return "grayscale"

    def _get_ocr_lang(self) -> str:
        idx = self._cb_ocr_lang.GetSelection()
        if 0 <= idx < len(self._ocr_lang_codes):
            return self._ocr_lang_codes[idx]
        return "eng"

    def _get_ocr_engine(self) -> str:
        for rb, eng in zip(self._rb_ocr, self._OCR_ENGINES):
            if rb.GetValue():
                key = eng.lower().replace(" ", "")
                return "windows" if key == "windowsocr" else key
        return "tesseract"

    def _get_selected_device_id(self) -> str | None:
        idx = self._cb_dev.GetSelection()
        if idx < 0 or idx >= len(self._devices):
            return None
        return self._devices[idx]["id"]

    def _set_status(self, msg: str) -> None:
        if self._alive:
            self._lbl_status.SetLabel(msg)

    def _set_scanning_ui(self, active: bool) -> None:
        self._scanning = active
        self._btn_scan.Enable(not active)
        self._btn_scan_next.Enable(not active)
        self._btn_test.Enable(not active)
        self._gauge.Show(active)
        if active:
            self._gauge.Pulse()
            self._btn_cancel.SetLabel("&Cancel Scan")
            self._btn_cancel.Enable(True)   # Always keep Cancel reachable
        else:
            self._gauge.Hide()
            self._btn_cancel.SetLabel("&Cancel")
            self._btn_cancel.Enable(True)
        self.Layout()

    # ------------------------------------------------------------------
    # Threaded scanning — single page
    # ------------------------------------------------------------------

    def _do_scan_threaded(self) -> None:
        self._cancel_event.clear()
        self._set_scanning_ui(True)
        op = self._get_op_type()
        threading.Thread(
            target=self._scan_worker,
            args=(
                self._get_selected_device_id(),
                self._get_dpi(),
                self._get_color_mode(),
                self._get_ocr_engine() if op == "Scan and Recognize" else "",
                self._get_ocr_lang(),
            ),
            daemon=True,
        ).start()

    def _scan_worker(self, device_id, dpi, color_mode, ocr_engine, ocr_lang) -> None:
        from arcscan.scan_utils import scan_page_wia
        wx.CallAfter(self._set_status, "Connecting to scanner…")
        try:
            img, err_msg = scan_page_wia(device_id, dpi, color_mode)
        except Exception as exc:
            wx.CallAfter(self._on_scan_failed, f"Scanner error: {exc}")
            return
        if self._cancel_event.is_set():
            wx.CallAfter(self._on_scan_failed, "Scan cancelled.")
            return
        if img is None:
            wx.CallAfter(
                self._on_scan_failed,
                err_msg or "Could not acquire image — verify the scanner is online and not in use.",
            )
            return
        wx.CallAfter(self._set_status, "Scanning…")
        text = ""
        if ocr_engine:
            try:
                from arcscan.ocr_utils import ocr_image
                text = ocr_image(img, ocr_engine, ocr_lang)
            except Exception:
                text = ""
        wx.CallAfter(self._on_scan_done, {"image": img, "text": text})

    def _on_scan_done(self, page_dict: dict) -> None:
        if not self._alive:
            return
        self._set_scanning_ui(False)
        scan_mode = self._get_scan_mode()

        if scan_mode == "Single Page":
            self._pages = [page_dict]
            self._set_status("Scan complete.")
            if self._chk_background.IsChecked() and self._result_callback:
                self._deliver_background()
            else:
                self.EndModal(wx.ID_OK)

        elif scan_mode == "Multi-Page (ADF)":
            self._pages.append(page_dict)
            self._set_status(f"{len(self._pages)} page(s) scanned.")

        elif scan_mode == "Manual Multi-Page":
            self._pages.append(page_dict)
            count = len(self._pages)
            self._set_status(f"{count} page(s). Scan another or click Done.")
            self._btn_scan.Disable()
            self._btn_scan_next.Show()
            self._btn_done.Show()
            self.Layout()
            self._btn_scan_next.SetFocus()

        elif scan_mode == "Timed (countdown)":
            self._pages.append(page_dict)
            count = len(self._pages)
            self._set_status(f"{count} page(s). Starting countdown for next page…")
            self._btn_done.Show()
            self.Layout()
            self._start_countdown()

    def _on_scan_failed(self, msg: str) -> None:
        if not self._alive:
            return
        self._set_scanning_ui(False)      # restores Cancel label + enables it
        self._countdown_timer.Stop()
        self._set_status(msg)
        # If we were in a cancelled state, offer to close with any pages already
        # collected rather than just sitting with an error message.
        if self._cancel_event.is_set() and self._pages:
            self._btn_done.Show()
            self.Layout()

    # ------------------------------------------------------------------
    # ADF multi-page (batch)
    # ------------------------------------------------------------------

    def _do_adf_scan_threaded(self) -> None:
        self._cancel_event.clear()
        self._set_scanning_ui(True)
        self._set_status("Scanning all ADF pages… please wait.")
        threading.Thread(
            target=self._adf_worker,
            args=(
                self._get_selected_device_id(),
                self._get_dpi(),
                self._get_color_mode(),
                self._get_ocr_engine() if self._get_op_type() == "Scan and Recognize" else "",
                self._get_ocr_lang(),
            ),
            daemon=True,
        ).start()

    def _adf_worker(self, device_id, dpi, color_mode, ocr_engine, ocr_lang) -> None:
        from arcscan.scan_utils import scan_pages_adf_wia
        try:
            imgs = scan_pages_adf_wia(device_id, dpi, color_mode)
        except Exception as exc:
            wx.CallAfter(self._on_scan_failed, f"ADF error: {exc}")
            return
        if self._cancel_event.is_set():
            wx.CallAfter(self._on_scan_failed, "ADF scan cancelled.")
            return
        if not imgs:
            wx.CallAfter(self._on_scan_failed,
                         "No pages scanned from ADF feeder.")
            return
        pages: list[dict] = []
        for i, img in enumerate(imgs):
            if self._cancel_event.is_set():
                break
            wx.CallAfter(self._set_status,
                         f"Processing page {i + 1}/{len(imgs)}…")
            text = ""
            if ocr_engine:
                try:
                    from arcscan.ocr_utils import ocr_image
                    text = ocr_image(img, ocr_engine, ocr_lang)
                except Exception:
                    text = ""
            pages.append({"image": img, "text": text})
        wx.CallAfter(self._on_adf_all_done, pages)

    def _on_adf_all_done(self, pages: list) -> None:
        if not self._alive:
            return
        self._set_scanning_ui(False)
        if not pages:
            self._set_status("ADF scan produced no pages.")
            return
        self._pages = pages
        self._set_status(f"Scanned {len(pages)} page(s). Click Done to insert.")
        self._btn_scan.Disable()
        self._btn_done.Show()
        self._btn_scan_next.Hide()
        self.Layout()
        self._btn_done.SetFocus()

    # ------------------------------------------------------------------
    # Countdown (Timed mode)
    # ------------------------------------------------------------------

    def _start_countdown(self) -> None:
        self._countdown_remaining = self._sp_countdown.GetValue()
        self._set_status(
            f"Scanning in {self._countdown_remaining}s… press Cancel to abort."
        )
        self._countdown_timer.Start(1000)

    def _on_countdown_tick(self, _event: wx.TimerEvent) -> None:
        self._countdown_remaining -= 1
        if self._countdown_remaining <= 0:
            self._countdown_timer.Stop()
            self._do_scan_threaded()
        else:
            self._set_status(
                f"Scanning in {self._countdown_remaining}s… press Cancel to abort."
            )

    # ------------------------------------------------------------------
    # Button handlers
    # ------------------------------------------------------------------

    def _on_scan(self, _event: wx.CommandEvent) -> None:
        op = self._get_op_type()
        if op == "Recognize Only":
            self.EndModal(wx.ID_CANCEL)
            return
        device_id = self._get_selected_device_id()
        if device_id is None:
            wx.MessageBox("No scanner selected.", "Scan",
                          wx.OK | wx.ICON_WARNING, self)
            return
        scan_mode = self._get_scan_mode()
        if scan_mode == "Multi-Page (ADF)":
            self._do_adf_scan_threaded()
        elif scan_mode == "Timed (countdown)":
            self._pages = []
            self._btn_done.Show()
            self.Layout()
            self._start_countdown()
        else:
            self._do_scan_threaded()

    def _on_scan_next(self, _event: wx.CommandEvent) -> None:
        if self._get_scan_mode() == "Timed (countdown)":
            self._start_countdown()
        else:
            self._do_scan_threaded()

    def _on_cancel_btn(self, _event: wx.CommandEvent) -> None:
        if self._scanning:
            # Signal the worker thread.  WIA blocking calls can take several
            # seconds to time out on a network scanner; keep the dialog open
            # and tell the user to wait.  The worker checks _cancel_event
            # after each WIA call and will call _on_scan_failed when done.
            self._cancel_event.set()
            self._countdown_timer.Stop()
            self._btn_cancel.SetLabel("(cancelling…)")
            self._btn_cancel.Disable()
            self._set_status(
                "Cancellation requested — waiting for scanner to respond…"
            )
        elif self._countdown_timer.IsRunning():
            self._countdown_timer.Stop()
            self._set_status("Countdown cancelled. Click Scan to start.")
        else:
            if self._pages:
                self._finish()
            else:
                # No scanning in progress — close normally.
                if self.IsModal():
                    self.EndModal(wx.ID_CANCEL)
                else:
                    self.Close()

    # ------------------------------------------------------------------
    # Test connection
    # ------------------------------------------------------------------

    def _on_test_connection(self, _event: wx.CommandEvent) -> None:
        device_id = self._get_selected_device_id()
        if device_id is None:
            wx.MessageBox("No scanner selected.", "Test Connection",
                          wx.OK | wx.ICON_WARNING, self)
            return
        self._btn_test.Disable()
        self._btn_refresh.Disable()
        self._set_status("Testing connection to scanner…")
        threading.Thread(
            target=self._test_connection_worker,
            args=(device_id,),
            daemon=True,
        ).start()

    def _test_connection_worker(self, device_id: str) -> None:
        from arcscan.scan_utils import test_wia_connection
        ok, msg = test_wia_connection(device_id)   # uses _TEST_TIMEOUT (20 s)
        wx.CallAfter(self._on_test_connection_done, ok, msg)

    def _on_test_connection_done(self, ok: bool, msg: str) -> None:
        if not self._alive:
            return
        self._btn_test.Enable()
        self._btn_refresh.Enable()
        icon = wx.ICON_INFORMATION if ok else wx.ICON_WARNING
        self._set_status(msg)
        wx.MessageBox(msg, "Test Connection", wx.OK | icon, self)

    def _deliver_background(self) -> None:
        if self._result_callback:
            try:
                self._result_callback(self._pages, self.new_document_requested())
            except Exception:
                pass
        self.Close()

    def _finish(self) -> None:
        self._countdown_timer.Stop()
        if self.IsModal():
            self.EndModal(wx.ID_OK)
        else:
            self._deliver_background()

    def _on_close(self, event: wx.CloseEvent) -> None:
        self._alive = False
        self._cancel_event.set()
        self._countdown_timer.Stop()
        event.Skip()

    # ------------------------------------------------------------------
    # Public API
    # ------------------------------------------------------------------

    def get_pages(self) -> list[dict]:
        """Return list of ``{"image": PIL.Image|None, "text": str}`` dicts."""
        return list(self._pages)

    def new_document_requested(self) -> bool:
        """True if the user selected 'New document' as destination."""
        return self._rb_dest[1].GetValue() if len(self._rb_dest) > 1 else False

    def get_insert_position(self) -> str:
        """Return the selected insertion position string."""
        for rb, pos in zip(self._rb_insert, self._INSERT_POS):
            if rb.GetValue():
                return pos
        return "After current page"

    def wants_background(self) -> bool:
        """True when the user checked 'Scan in background'."""
        return self._chk_background.IsChecked()


# ---------------------------------------------------------------------------
# CameraDialog  (Phase OCR)
# ---------------------------------------------------------------------------

class CameraDialog(wx.Dialog):
    """Dialog for capturing a page from a camera.

    Shows a live preview from the selected camera (requires opencv-python).
    The user clicks Capture, optionally adjusts OCR settings, then OK.

    Result
    ------
    After ``ShowModal()`` returns ``wx.ID_OK``, call :meth:`get_page` to
    obtain a ``{"image": PIL.Image | None, "text": str}`` dict.

    Accessibility notes
    -------------------
    - The preview panel has ``SetName("Camera Preview")`` and an accessible
      fallback label when the camera is unavailable.
    - Controls have labels and SetName() values for screen reader support.
    """

    _OCR_LANGS = ScanDialog._OCR_LANGS
    _OCR_ENGINES = ScanDialog._OCR_ENGINES
    _OUT_MODES   = ScanDialog._OUT_MODES

    def __init__(self, parent: wx.Window, db=None) -> None:
        super().__init__(
            parent,
            title="Capture from Camera",
            style=wx.DEFAULT_DIALOG_STYLE | wx.RESIZE_BORDER,
        )
        self._db      = db
        self._cap     = None    # cv2.VideoCapture
        self._timer   = None    # wx.Timer for live preview
        self._pil_img = None    # most recent captured PIL image
        self._page: dict | None = None

        self._init_controls()
        self._layout()
        self._refresh_cameras()
        self.Fit()
        self.SetMinSize(wx.Size(580, 520))
        self.CenterOnParent()
        wx.CallAfter(self._start_preview)

    # ------------------------------------------------------------------

    def _init_controls(self) -> None:
        # Camera selector
        self._lbl_cam  = wx.StaticText(self, label="&Camera:")
        self._cb_cam   = wx.Choice(self, choices=["(detecting cameras…)"])
        self._cb_cam.SetName("Camera")
        self._cb_cam.Bind(wx.EVT_CHOICE, self._on_camera_changed)

        # Live preview
        self._preview = wx.StaticBitmap(self, size=wx.Size(480, 320))
        self._preview.SetName("Camera Preview")
        self._preview.SetBackgroundColour(wx.BLACK)
        self._lbl_preview_err = wx.StaticText(
            self, label="",
            style=wx.ST_NO_AUTORESIZE | wx.ALIGN_CENTRE_HORIZONTAL,
        )

        # OCR settings
        self._lbl_ocr_lang = wx.StaticText(self, label="OCR &language:")
        lang_labels = [f"{lbl} ({code})" for code, lbl in self._OCR_LANGS]
        self._cb_ocr_lang  = wx.Choice(self, choices=lang_labels)
        self._cb_ocr_lang.SetName("OCR Language")
        self._cb_ocr_lang.SetSelection(0)

        self._lbl_ocr_eng = wx.StaticText(self, label="OCR &engine:")
        self._rb_ocr: list[wx.RadioButton] = []
        for i, eng in enumerate(self._OCR_ENGINES):
            rb = wx.RadioButton(self, label=eng,
                                style=wx.RB_GROUP if i == 0 else 0)
            self._rb_ocr.append(rb)
        self._rb_ocr[0].SetValue(True)

        self._lbl_out = wx.StaticText(self, label="&Output:")
        self._rb_out: list[wx.RadioButton] = []
        for i, mode in enumerate(self._OUT_MODES):
            rb = wx.RadioButton(self, label=mode,
                                style=wx.RB_GROUP if i == 0 else 0)
            self._rb_out.append(rb)
        self._rb_out[0].SetValue(True)

        # Buttons
        self._btn_capture = wx.Button(self, label="&Capture")
        self._btn_capture.Bind(wx.EVT_BUTTON, self._on_capture)

        self._lbl_status = wx.StaticText(self, label="", style=wx.ST_NO_AUTORESIZE)
        self._lbl_status.SetName("Capture Status")

        self.Bind(wx.EVT_CLOSE, self._on_close_dialog)

    def _layout(self) -> None:
        def _radio_row(radios):
            row = wx.BoxSizer(wx.HORIZONTAL)
            for rb in radios:
                row.Add(rb, 0, wx.RIGHT, 8)
            return row

        cam_row = wx.BoxSizer(wx.HORIZONTAL)
        cam_row.Add(self._lbl_cam, 0, wx.ALIGN_CENTER_VERTICAL | wx.RIGHT, 6)
        cam_row.Add(self._cb_cam, 1, wx.EXPAND)

        settings_grid = wx.FlexGridSizer(rows=0, cols=2, vgap=6, hgap=8)
        settings_grid.AddGrowableCol(1, 1)
        settings_grid.Add(self._lbl_ocr_lang, 0, wx.ALIGN_CENTER_VERTICAL)
        settings_grid.Add(self._cb_ocr_lang, 1, wx.EXPAND)
        settings_grid.Add(self._lbl_ocr_eng, 0, wx.ALIGN_CENTER_VERTICAL)
        settings_grid.Add(_radio_row(self._rb_ocr), 1, wx.EXPAND)
        settings_grid.Add(self._lbl_out, 0, wx.ALIGN_CENTER_VERTICAL)
        settings_grid.Add(_radio_row(self._rb_out), 1, wx.EXPAND)

        outer = wx.BoxSizer(wx.VERTICAL)
        outer.Add(cam_row,               0, wx.EXPAND | wx.ALL, 8)
        outer.Add(self._preview,         0, wx.EXPAND | wx.LEFT | wx.RIGHT | wx.BOTTOM, 8)
        outer.Add(self._lbl_preview_err, 0, wx.EXPAND | wx.LEFT | wx.RIGHT, 8)
        outer.Add(wx.StaticLine(self),   0, wx.EXPAND | wx.ALL, 4)
        outer.Add(settings_grid,         0, wx.EXPAND | wx.ALL, 8)
        outer.Add(self._lbl_status,      0, wx.EXPAND | wx.LEFT | wx.RIGHT, 8)
        outer.Add(self._btn_capture,     0, wx.ALIGN_RIGHT | wx.ALL, 8)
        outer.Add(self.CreateButtonSizer(wx.OK | wx.CANCEL), 0, wx.EXPAND | wx.ALL, 8)
        self.SetSizer(outer)

    # ------------------------------------------------------------------

    def _refresh_cameras(self) -> None:
        from arcscan.scan_utils import list_cameras
        self._camera_indices = list_cameras()
        self._cb_cam.Clear()
        if self._camera_indices:
            for idx in self._camera_indices:
                self._cb_cam.Append(f"Camera {idx}")
            self._cb_cam.SetSelection(0)
        else:
            self._cb_cam.Append("(no cameras found)")
            self._cb_cam.SetSelection(0)
            self._lbl_preview_err.SetLabel(
                "No camera detected. Install opencv-python and connect a camera."
            )

    def _start_preview(self) -> None:
        if not self._camera_indices:
            return
        self._stop_preview()
        idx = self._camera_indices[self._cb_cam.GetSelection()]
        from arcscan.scan_utils import open_camera_capture
        self._cap = open_camera_capture(idx)
        if self._cap is None:
            self._lbl_preview_err.SetLabel(f"Cannot open camera {idx}.")
            return
        self._lbl_preview_err.SetLabel("")
        self._timer = wx.Timer(self)
        self.Bind(wx.EVT_TIMER, self._on_timer)
        self._timer.Start(100)   # ~10 fps

    def _stop_preview(self) -> None:
        if self._timer is not None:
            self._timer.Stop()
            self._timer = None
        if self._cap is not None:
            try:
                self._cap.release()
            except Exception:
                pass
            self._cap = None

    def _on_timer(self, _event: wx.TimerEvent) -> None:
        if self._cap is None:
            return
        from arcscan.scan_utils import read_camera_frame_as_bitmap
        bmp, pil = read_camera_frame_as_bitmap(self._cap)
        if bmp is not None:
            # Scale to preview size while preserving aspect ratio
            pw, ph = self._preview.GetSize()
            iw, ih = bmp.GetSize()
            if iw > 0 and ih > 0:
                scale = min(pw / iw, ph / ih)
                nw = int(iw * scale)
                nh = int(ih * scale)
                img = bmp.ConvertToImage().Scale(nw, nh, wx.IMAGE_QUALITY_NORMAL)
                self._preview.SetBitmap(wx.Bitmap(img))

    def _on_camera_changed(self, _event: wx.CommandEvent) -> None:
        self._stop_preview()
        wx.CallAfter(self._start_preview)

    def _on_capture(self, _event: wx.CommandEvent) -> None:
        if self._cap is None:
            wx.MessageBox("No camera is open.", "Capture",
                          wx.OK | wx.ICON_WARNING, self)
            return
        from arcscan.scan_utils import read_camera_frame_as_bitmap
        _bmp, pil = read_camera_frame_as_bitmap(self._cap)
        if pil is None:
            wx.MessageBox("Capture failed. Try again.",
                          "Capture Error", wx.OK | wx.ICON_ERROR, self)
            return
        self._pil_img = pil
        out_mode = "Image + Text"
        for rb, mode in zip(self._rb_out, self._OUT_MODES):
            if rb.GetValue():
                out_mode = mode
                break

        text = ""
        if out_mode in ("Image + Text", "Text only"):
            self._lbl_status.SetLabel("Running OCR… please wait.")
            self.Update()
            try:
                from arcscan.ocr_utils import ocr_image
                ocr_eng = next(
                    (e.lower() for rb, e in zip(self._rb_ocr, self._OCR_ENGINES)
                     if rb.GetValue()), "tesseract"
                )
                lang_idx = self._cb_ocr_lang.GetSelection()
                lang = self._OCR_LANGS[lang_idx][0] if 0 <= lang_idx < len(self._OCR_LANGS) else "eng"
                text = ocr_image(pil, ocr_eng, lang)
            except Exception:
                text = ""
            self._lbl_status.SetLabel("OCR complete.")

        image = pil if out_mode != "Text only" else None
        self._page = {"image": image, "text": text}
        self._lbl_status.SetLabel("Captured. Click OK to insert, or capture again.")
        self.FindWindowById(wx.ID_OK).Enable()

    def _on_close_dialog(self, event: wx.CloseEvent) -> None:
        self._stop_preview()
        event.Skip()

    # ------------------------------------------------------------------

    def get_page(self) -> dict | None:
        """Return ``{"image": PIL.Image|None, "text": str}`` or ``None``."""
        return self._page


# ---------------------------------------------------------------------------
# AutocorrectDialog  (Phase TOOLS)
# ---------------------------------------------------------------------------

class AutocorrectDialog(wx.Dialog):
    """CRUD dialog for the autocorrect rules stored in SQLite.

    Shows all rules (enabled and disabled) in a list; the user can Add,
    Edit, Delete, and toggle Enabled state.  Changes are persisted on OK.
    """

    def __init__(self, parent, db) -> None:
        super().__init__(
            parent, title="Autocorrect",
            style=wx.DEFAULT_DIALOG_STYLE | wx.RESIZE_BORDER,
        )
        self._db = db
        self._rules: list[dict] = []
        self._init_controls()
        self._layout()
        self._refresh_list()
        self.SetSize(550, 420)
        self.CentreOnParent()

    # ------------------------------------------------------------------
    # UI construction
    # ------------------------------------------------------------------

    def _init_controls(self) -> None:
        self._list = wx.ListCtrl(
            self, style=wx.LC_REPORT | wx.LC_SINGLE_SEL | wx.BORDER_SUNKEN
        )
        self._list.InsertColumn(0, "Trigger",     width=140)
        self._list.InsertColumn(1, "Replacement", width=220)
        self._list.InsertColumn(2, "Enabled",     width=70)

        self._btn_add    = wx.Button(self, label="&Add…")
        self._btn_edit   = wx.Button(self, label="&Edit…")
        self._btn_delete = wx.Button(self, label="&Delete")
        self._btn_toggle = wx.Button(self, label="&Enable / Disable")

        self._btn_edit.Disable()
        self._btn_delete.Disable()
        self._btn_toggle.Disable()

        self._btn_ok     = wx.Button(self, wx.ID_OK,     label="OK")
        self._btn_cancel = wx.Button(self, wx.ID_CANCEL, label="Cancel")
        self._btn_ok.SetDefault()

        self._list.Bind(wx.EVT_LIST_ITEM_SELECTED,   self._on_sel)
        self._list.Bind(wx.EVT_LIST_ITEM_DESELECTED, self._on_desel)
        self._list.Bind(wx.EVT_LIST_ITEM_ACTIVATED,  self._on_edit)
        self._btn_add.Bind(wx.EVT_BUTTON,    self._on_add)
        self._btn_edit.Bind(wx.EVT_BUTTON,   self._on_edit)
        self._btn_delete.Bind(wx.EVT_BUTTON, self._on_delete)
        self._btn_toggle.Bind(wx.EVT_BUTTON, self._on_toggle)
        self._btn_ok.Bind(wx.EVT_BUTTON,     self._on_ok)

    def _layout(self) -> None:
        btn_row = wx.BoxSizer(wx.HORIZONTAL)
        for b in (self._btn_add, self._btn_edit,
                  self._btn_delete, self._btn_toggle):
            btn_row.Add(b, 0, wx.RIGHT, 4)

        ok_row = wx.StdDialogButtonSizer()
        ok_row.AddButton(self._btn_ok)
        ok_row.AddButton(self._btn_cancel)
        ok_row.Realize()

        sizer = wx.BoxSizer(wx.VERTICAL)
        sizer.Add(self._list, 1, wx.EXPAND | wx.ALL, 8)
        sizer.Add(btn_row,    0, wx.LEFT | wx.BOTTOM, 8)
        sizer.Add(wx.StaticLine(self), 0, wx.EXPAND | wx.HORIZONTAL)
        sizer.Add(ok_row, 0, wx.EXPAND | wx.ALL, 8)
        self.SetSizer(sizer)

    # ------------------------------------------------------------------
    # List management
    # ------------------------------------------------------------------

    def _refresh_list(self) -> None:
        self._list.DeleteAllItems()
        try:
            self._rules = self._db.get_all_autocorrect_rules()
        except Exception:
            self._rules = []
        for rule in self._rules:
            idx = self._list.InsertItem(self._list.GetItemCount(),
                                        rule.get("trigger_text", ""))
            self._list.SetItem(idx, 1, rule.get("replacement", ""))
            self._list.SetItem(idx, 2, "Yes" if rule.get("enabled") else "No")

    def _selected_rule(self) -> dict | None:
        idx = self._list.GetFirstSelected()
        if idx == wx.NOT_FOUND or idx >= len(self._rules):
            return None
        return self._rules[idx]

    # ------------------------------------------------------------------
    # Event handlers
    # ------------------------------------------------------------------

    def _on_sel(self, _event) -> None:
        self._btn_edit.Enable()
        self._btn_delete.Enable()
        self._btn_toggle.Enable()

    def _on_desel(self, _event) -> None:
        self._btn_edit.Disable()
        self._btn_delete.Disable()
        self._btn_toggle.Disable()

    def _on_add(self, _event) -> None:
        dlg = _RuleEditDialog(self, trigger="", replacement="")
        if dlg.ShowModal() == wx.ID_OK:
            trigger, replacement = dlg.get_values()
            if trigger:
                try:
                    self._db.upsert_autocorrect(trigger, replacement)
                except Exception:
                    pass
                self._refresh_list()
        dlg.Destroy()

    def _on_edit(self, _event) -> None:
        rule = self._selected_rule()
        if rule is None:
            return
        dlg = _RuleEditDialog(
            self,
            trigger=rule.get("trigger_text", ""),
            replacement=rule.get("replacement", ""),
        )
        if dlg.ShowModal() == wx.ID_OK:
            trigger, replacement = dlg.get_values()
            if trigger:
                try:
                    self._db.upsert_autocorrect(
                        trigger, replacement, rule_id=rule.get("id")
                    )
                except Exception:
                    self._db.upsert_autocorrect(trigger, replacement)
                self._refresh_list()
        dlg.Destroy()

    def _on_delete(self, _event) -> None:
        rule = self._selected_rule()
        if rule is None:
            return
        if wx.MessageBox(
            f'Delete rule "{rule.get("trigger_text", "")}"?',
            "Delete Rule", wx.YES_NO | wx.ICON_QUESTION, self,
        ) == wx.YES:
            try:
                self._db.delete_autocorrect(rule["id"])
            except Exception:
                pass
            self._refresh_list()

    def _on_toggle(self, _event) -> None:
        rule = self._selected_rule()
        if rule is None:
            return
        try:
            self._db.set_autocorrect_enabled(rule["id"],
                                              not bool(rule.get("enabled")))
        except Exception:
            pass
        self._refresh_list()

    def _on_ok(self, _event) -> None:
        self.EndModal(wx.ID_OK)


class _RuleEditDialog(wx.Dialog):
    """Simple two-field dialog for entering a trigger and replacement."""

    def __init__(self, parent, trigger: str, replacement: str) -> None:
        super().__init__(parent, title="Autocorrect Rule",
                         style=wx.DEFAULT_DIALOG_STYLE)
        self._txt_trigger     = wx.TextCtrl(self, value=trigger)
        self._txt_replacement = wx.TextCtrl(self, value=replacement)

        grid = wx.FlexGridSizer(2, 2, 6, 8)
        grid.AddGrowableCol(1, 1)
        grid.Add(wx.StaticText(self, label="Trigger:"),     0, wx.ALIGN_CENTER_VERTICAL)
        grid.Add(self._txt_trigger,     1, wx.EXPAND)
        grid.Add(wx.StaticText(self, label="Replacement:"), 0, wx.ALIGN_CENTER_VERTICAL)
        grid.Add(self._txt_replacement, 1, wx.EXPAND)

        btns = wx.StdDialogButtonSizer()
        ok  = wx.Button(self, wx.ID_OK,     "OK")
        can = wx.Button(self, wx.ID_CANCEL, "Cancel")
        ok.SetDefault()
        btns.AddButton(ok)
        btns.AddButton(can)
        btns.Realize()

        sizer = wx.BoxSizer(wx.VERTICAL)
        sizer.Add(grid, 0, wx.EXPAND | wx.ALL, 12)
        sizer.Add(wx.StaticLine(self), 0, wx.EXPAND)
        sizer.Add(btns, 0, wx.EXPAND | wx.ALL, 8)
        self.SetSizer(sizer)
        self.Fit()
        self.CentreOnParent()

    def get_values(self) -> tuple[str, str]:
        return self._txt_trigger.GetValue().strip(), self._txt_replacement.GetValue()


# ---------------------------------------------------------------------------
# DictionaryLookupDialog  (Phase TOOLS)
# ---------------------------------------------------------------------------

class DictionaryLookupDialog(wx.Dialog):
    """Look up a word in WordNet (offline, via nltk) or an online source.

    Displays definitions in an HtmlWindow.  Pre-populate *word* with the
    currently selected text.
    """

    def __init__(self, parent, word: str = "") -> None:
        super().__init__(
            parent, title="Dictionary Lookup",
            style=wx.DEFAULT_DIALOG_STYLE | wx.RESIZE_BORDER,
        )
        self._word_ctrl  = wx.TextCtrl(self, value=word)
        self._html       = wx.html.HtmlWindow(self)
        self._btn_lookup = wx.Button(self, label="&Look Up")
        self._btn_close  = wx.Button(self, wx.ID_CLOSE, label="&Close")
        self._btn_close.SetDefault()

        self._btn_lookup.Bind(wx.EVT_BUTTON, self._on_lookup)
        self._btn_close.Bind(wx.EVT_BUTTON,  lambda e: self.EndModal(wx.ID_CLOSE))
        self._word_ctrl.Bind(wx.EVT_TEXT_ENTER, self._on_lookup)

        row = wx.BoxSizer(wx.HORIZONTAL)
        row.Add(wx.StaticText(self, label="Word:"), 0, wx.ALIGN_CENTER_VERTICAL | wx.RIGHT, 6)
        row.Add(self._word_ctrl, 1, wx.EXPAND | wx.RIGHT, 6)
        row.Add(self._btn_lookup, 0)

        btn_row = wx.BoxSizer(wx.HORIZONTAL)
        btn_row.AddStretchSpacer()
        btn_row.Add(self._btn_close)

        sizer = wx.BoxSizer(wx.VERTICAL)
        sizer.Add(row,        0, wx.EXPAND | wx.ALL, 8)
        sizer.Add(self._html, 1, wx.EXPAND | wx.LEFT | wx.RIGHT, 8)
        sizer.Add(btn_row,    0, wx.EXPAND | wx.ALL, 8)
        self.SetSizer(sizer)
        self.SetSize(520, 480)
        self.CentreOnParent()

        if word:
            self._do_lookup(word)

    def _on_lookup(self, _event) -> None:
        self._do_lookup(self._word_ctrl.GetValue().strip())

    def _do_lookup(self, word: str) -> None:
        if not word:
            return
        html = self._wordnet_html(word)
        if not html:
            html = self._no_results_html(word)
        self._html.SetPage(html)

    def _wordnet_html(self, word: str) -> str:
        """Return HTML definitions from WordNet via nltk, or empty string."""
        try:
            from nltk.corpus import wordnet as wn  # type: ignore[import]
            synsets = wn.synsets(word)
        except Exception:
            return ""
        if not synsets:
            return ""
        parts = [f"<h2>{word}</h2>"]
        for syn in synsets:
            pos = {"n": "noun", "v": "verb", "a": "adjective",
                   "r": "adverb", "s": "adjective satellite"}.get(syn.pos(), syn.pos())
            parts.append(f"<p><b><i>{pos}</i></b> — {syn.definition()}</p>")
            examples = syn.examples()
            if examples:
                parts.append("<ul>" + "".join(f"<li><i>{ex}</i></li>" for ex in examples) + "</ul>")
        return "".join(parts)

    def _no_results_html(self, word: str) -> str:
        return (
            f"<p>No offline definitions found for <b>{word}</b>.</p>"
            "<p>Install <code>nltk</code> and download the WordNet corpus:<br>"
            "<code>pip install nltk</code><br>"
            "<code>python -c \"import nltk; nltk.download('wordnet')\"</code></p>"
        )


# ---------------------------------------------------------------------------
# GrammarResultsDialog  (Phase TOOLS)
# ---------------------------------------------------------------------------

class GrammarResultsDialog(wx.Dialog):
    """Display grammar checking results from LanguageTool."""

    def __init__(self, parent, matches: list[dict]) -> None:
        super().__init__(
            parent, title="Grammar Check Results",
            style=wx.DEFAULT_DIALOG_STYLE | wx.RESIZE_BORDER,
        )
        self._matches = matches

        lbl = wx.StaticText(
            self,
            label=f"Found {len(matches)} issue(s):" if matches else "No issues found."
        )
        self._list = wx.ListCtrl(
            self, style=wx.LC_REPORT | wx.BORDER_SUNKEN
        )
        self._list.InsertColumn(0, "Issue",       width=260)
        self._list.InsertColumn(1, "Suggestion",  width=160)
        self._list.InsertColumn(2, "Context",     width=180)

        for m in matches:
            message     = m.get("message",    "")
            replacements = m.get("replacements", [])
            suggestion  = ", ".join(
                r.get("value", "") if isinstance(r, dict) else str(r)
                for r in replacements[:3]
            )
            context     = m.get("context", {}).get("text", "")
            idx = self._list.InsertItem(self._list.GetItemCount(), message)
            self._list.SetItem(idx, 1, suggestion)
            self._list.SetItem(idx, 2, context)

        btn_close = wx.Button(self, wx.ID_CLOSE, "&Close")
        btn_close.SetDefault()
        btn_close.Bind(wx.EVT_BUTTON, lambda e: self.EndModal(wx.ID_CLOSE))

        btn_row = wx.BoxSizer(wx.HORIZONTAL)
        btn_row.AddStretchSpacer()
        btn_row.Add(btn_close)

        sizer = wx.BoxSizer(wx.VERTICAL)
        sizer.Add(lbl,        0, wx.ALL, 8)
        sizer.Add(self._list, 1, wx.EXPAND | wx.LEFT | wx.RIGHT, 8)
        sizer.Add(btn_row,    0, wx.EXPAND | wx.ALL, 8)
        self.SetSizer(sizer)
        self.SetSize(640, 400)
        self.CentreOnParent()


# ---------------------------------------------------------------------------
# AIAssistantDialog  (Phase TOOLS)
# ---------------------------------------------------------------------------

class AIAssistantDialog(wx.Dialog):
    """AI writing assistant supporting Claude (Anthropic) and OpenAI.

    API keys are read from the SQLite ``settings`` table
    (``ai.anthropic_key`` / ``ai.openai_key``).  The dialog exposes:
    - Free-form prompt field
    - Quick-action buttons: Rephrase, Explain, Summarise, Grammar
    - Model selector
    - Response area
    """

    _PROVIDERS = ["Claude (Anthropic)", "OpenAI (ChatGPT)"]

    def __init__(self, parent, db, initial_text: str = "") -> None:
        super().__init__(
            parent, title="AI Assistant",
            style=wx.DEFAULT_DIALOG_STYLE | wx.RESIZE_BORDER,
        )
        self._db           = db
        self._initial_text = initial_text

        # Controls
        self._cmb_provider = wx.Choice(self, choices=self._PROVIDERS)
        self._cmb_provider.SetSelection(0)

        self._txt_prompt = wx.TextCtrl(
            self, style=wx.TE_MULTILINE | wx.TE_PROCESS_ENTER,
            size=(-1, 80)
        )
        self._txt_response = wx.TextCtrl(
            self, style=wx.TE_MULTILINE | wx.TE_READONLY,
            size=(-1, 160)
        )

        self._btn_ask       = wx.Button(self, label="&Ask AI")
        self._btn_rephrase  = wx.Button(self, label="&Rephrase")
        self._btn_explain   = wx.Button(self, label="E&xplain")
        self._btn_summarise = wx.Button(self, label="&Summarise")
        self._btn_close     = wx.Button(self, wx.ID_CLOSE, label="&Close")
        self._btn_insert    = wx.Button(self, label="&Insert Response")

        self._btn_ask.SetDefault()
        self._btn_insert.Disable()

        # Event bindings
        self._btn_ask.Bind(wx.EVT_BUTTON,       self._on_ask)
        self._btn_rephrase.Bind(wx.EVT_BUTTON,  lambda e: self._on_quick("Rephrase the following text:\n\n"))
        self._btn_explain.Bind(wx.EVT_BUTTON,   lambda e: self._on_quick("Explain the following text in simple terms:\n\n"))
        self._btn_summarise.Bind(wx.EVT_BUTTON, lambda e: self._on_quick("Summarise the following text concisely:\n\n"))
        self._btn_close.Bind(wx.EVT_BUTTON,     lambda e: self.EndModal(wx.ID_CLOSE))
        self._btn_insert.Bind(wx.EVT_BUTTON,    self._on_insert)

        if initial_text:
            self._txt_prompt.SetValue(initial_text)

        self._layout()
        self.SetSize(560, 520)
        self.CentreOnParent()

    # ------------------------------------------------------------------

    def _layout(self) -> None:
        import wx.html  # noqa: F401 — ensure wx.html available

        prov_row = wx.BoxSizer(wx.HORIZONTAL)
        prov_row.Add(wx.StaticText(self, label="Provider:"), 0,
                     wx.ALIGN_CENTER_VERTICAL | wx.RIGHT, 6)
        prov_row.Add(self._cmb_provider, 1)

        quick_row = wx.BoxSizer(wx.HORIZONTAL)
        for b in (self._btn_rephrase, self._btn_explain, self._btn_summarise):
            quick_row.Add(b, 0, wx.RIGHT, 4)

        act_row = wx.BoxSizer(wx.HORIZONTAL)
        act_row.Add(self._btn_ask)
        act_row.AddStretchSpacer()
        act_row.Add(self._btn_insert, 0, wx.RIGHT, 4)
        act_row.Add(self._btn_close)

        sizer = wx.BoxSizer(wx.VERTICAL)
        sizer.Add(prov_row,   0, wx.EXPAND | wx.ALL, 8)
        sizer.Add(wx.StaticText(self, label="Prompt:"), 0, wx.LEFT, 8)
        sizer.Add(self._txt_prompt,   0, wx.EXPAND | wx.ALL, 8)
        sizer.Add(quick_row,  0, wx.LEFT | wx.BOTTOM, 8)
        sizer.Add(wx.StaticText(self, label="Response:"), 0, wx.LEFT, 8)
        sizer.Add(self._txt_response, 1, wx.EXPAND | wx.ALL, 8)
        sizer.Add(wx.StaticLine(self), 0, wx.EXPAND)
        sizer.Add(act_row,    0, wx.EXPAND | wx.ALL, 8)
        self.SetSizer(sizer)

    # ------------------------------------------------------------------

    def _on_quick(self, prefix: str) -> None:
        text = self._initial_text or self._txt_prompt.GetValue()
        self._txt_prompt.SetValue(prefix + text)
        self._on_ask(None)

    def _on_ask(self, _event) -> None:
        prompt   = self._txt_prompt.GetValue().strip()
        provider = self._cmb_provider.GetString(self._cmb_provider.GetSelection())
        if not prompt:
            wx.MessageBox("Enter a prompt first.", "AI Assistant",
                          wx.OK | wx.ICON_INFORMATION, self)
            return
        self._txt_response.SetValue("Thinking…")
        self.Update()
        response = self._call_ai(provider, prompt)
        self._txt_response.SetValue(response)
        self._btn_insert.Enable(bool(response and response != "Thinking…"))

    def _call_ai(self, provider: str, prompt: str) -> str:
        if "Anthropic" in provider or "Claude" in provider:
            return self._call_anthropic(prompt)
        if "OpenAI" in provider:
            return self._call_openai(prompt)
        return "No AI provider selected."

    def _call_anthropic(self, prompt: str) -> str:
        api_key = self._db.get_setting("ai.anthropic_key") if self._db else None
        if not api_key:
            return (
                "Anthropic API key not configured.\n\n"
                "Set it in Preferences › AI › Anthropic API key."
            )
        try:
            import anthropic  # type: ignore[import]
            client = anthropic.Anthropic(api_key=api_key)
            msg = client.messages.create(
                model="claude-haiku-4-5-20251001",
                max_tokens=1024,
                messages=[{"role": "user", "content": prompt}],
            )
            return msg.content[0].text if msg.content else ""
        except ImportError:
            return "Install the anthropic package:  pip install anthropic"
        except Exception as exc:
            return f"Error: {exc}"

    def _call_openai(self, prompt: str) -> str:
        api_key = self._db.get_setting("ai.openai_key") if self._db else None
        if not api_key:
            return (
                "OpenAI API key not configured.\n\n"
                "Set it in Preferences › AI › OpenAI API key."
            )
        try:
            from openai import OpenAI  # type: ignore[import]
            client = OpenAI(api_key=api_key)
            resp = client.chat.completions.create(
                model="gpt-4o-mini",
                messages=[{"role": "user", "content": prompt}],
                max_tokens=1024,
            )
            return resp.choices[0].message.content or ""
        except ImportError:
            return "Install the openai package:  pip install openai"
        except Exception as exc:
            return f"Error: {exc}"

    def _on_insert(self, _event) -> None:
        self._response_to_insert = self._txt_response.GetValue()
        self.EndModal(wx.ID_OK)

    def get_response(self) -> str:
        return getattr(self, "_response_to_insert", "")


def _bcp47_display(tag: str) -> str:
    """Return a human-readable language name for a BCP47 tag."""
    _DISPLAY: dict[str, str] = {
        "af-ZA": "Afrikaans",               "ar-SA": "Arabic",
        "bg-BG": "Bulgarian",               "cs-CZ": "Czech",
        "da-DK": "Danish",                  "de-AT": "German (Austria)",
        "de-CH": "German (Switzerland)",    "de-DE": "German (Germany)",
        "el-GR": "Greek",                   "en-AU": "English (Australia)",
        "en-CA": "English (Canada)",        "en-GB": "English (United Kingdom)",
        "en-NZ": "English (New Zealand)",   "en-US": "English (United States)",
        "en-ZA": "English (South Africa)",  "es-ES": "Spanish (Spain)",
        "es-MX": "Spanish (Mexico)",        "fi-FI": "Finnish",
        "fr-BE": "French (Belgium)",        "fr-CA": "French (Canada)",
        "fr-FR": "French (France)",         "he-IL": "Hebrew",
        "hu-HU": "Hungarian",               "is-IS": "Icelandic",
        "it-IT": "Italian",                 "ja-JP": "Japanese",
        "ko-KR": "Korean",                  "nb-NO": "Norwegian Bokmål",
        "nl-BE": "Dutch (Belgium)",         "nl-NL": "Dutch (Netherlands)",
        "pl-PL": "Polish",                  "pt-BR": "Portuguese (Brazil)",
        "pt-PT": "Portuguese (Portugal)",   "ro-RO": "Romanian",
        "ru-RU": "Russian",                 "sk-SK": "Slovak",
        "sl-SI": "Slovenian",               "sv-SE": "Swedish",
        "th-TH": "Thai",                    "tr-TR": "Turkish",
        "uk-UA": "Ukrainian",               "zh-CN": "Chinese (Simplified)",
        "zh-HK": "Chinese (Hong Kong)",     "zh-TW": "Chinese (Traditional)",
    }
    return _DISPLAY.get(tag, tag)


# ---------------------------------------------------------------------------
# PdfImportDialog  (Phase SCAN-2)
# ---------------------------------------------------------------------------

class PdfImportDialog(wx.Dialog):
    """Shown before importing a PDF file.

    Displays the total page count and how many have extractable text, then
    lets the user choose the import method, OCR language, and render DPI.

    After ``ShowModal()`` returns ``wx.ID_OK`` use:
        - :meth:`get_method`   → ``"auto"`` | ``"text"`` | ``"tesseract"`` | ``"paddle"``
        - :meth:`get_ocr_lang` → Tesseract language code (e.g. ``"eng"``)
        - :meth:`get_dpi`      → render DPI (75 | 150 | 300)
    """

    _METHODS = ["Automatic", "Text extraction", "Tesseract OCR", "PaddleOCR"]

    def __init__(
        self,
        parent: wx.Window,
        page_count: int,
        text_page_count: int,
    ) -> None:
        super().__init__(
            parent,
            title="Import PDF",
            style=wx.DEFAULT_DIALOG_STYLE,
        )
        self._page_count      = page_count
        self._text_page_count = text_page_count
        self._init_controls()
        self._layout()
        self.Fit()
        self.SetMinSize(wx.Size(420, -1))
        self.CenterOnParent()

    def _init_controls(self) -> None:
        img_count = self._page_count - self._text_page_count
        self._lbl_info = wx.StaticText(
            self,
            label=(
                f"Found {self._page_count} page(s);  "
                f"{self._text_page_count} have extractable text,  "
                f"{img_count} are image-based."
            ),
        )
        self._lbl_info.Wrap(380)

        self._rb_method: list[wx.RadioButton] = []
        for i, m in enumerate(self._METHODS):
            rb = wx.RadioButton(
                self, label=m,
                style=wx.RB_GROUP if i == 0 else 0,
            )
            rb.SetName(f"Import Method {m}")
            self._rb_method.append(rb)
            rb.Bind(wx.EVT_RADIOBUTTON, self._on_method_changed)

        # Sensible default
        if self._text_page_count == self._page_count:
            self._rb_method[1].SetValue(True)   # Text extraction
        elif self._text_page_count == 0:
            self._rb_method[2].SetValue(True)   # Tesseract OCR
        else:
            self._rb_method[0].SetValue(True)   # Automatic

        # OCR language
        self._lbl_lang = wx.StaticText(self, label="OCR &language:")
        try:
            from arcscan.ocr_utils import list_tesseract_langs
            langs = list_tesseract_langs()
        except Exception:
            langs = ["eng"]
        self._cb_lang = wx.Choice(self, choices=langs)
        self._cb_lang.SetName("OCR Language")
        self._cb_lang.SetSelection(0)

        # Render DPI
        self._lbl_dpi = wx.StaticText(self, label="Render &DPI:")
        self._ch_dpi  = wx.Choice(self, choices=["75", "150", "300"])
        self._ch_dpi.SetName("Render DPI")
        self._ch_dpi.SetSelection(1)  # 150 DPI default (balanced speed vs quality)

        # Destination
        self._lbl_dest = wx.StaticText(self, label="&Place pages in:")
        self._rb_dest: list[wx.RadioButton] = []
        for i, label in enumerate(["New document", "Current document (append)"]):
            rb = wx.RadioButton(self, label=label,
                                style=wx.RB_GROUP if i == 0 else 0)
            rb.SetName(f"Destination {label}")
            self._rb_dest.append(rb)
        self._rb_dest[0].SetValue(True)

        self._on_method_changed(None)

    def _on_method_changed(self, _event) -> None:
        m = self._get_selected_method()
        ocr_enabled = m != "Text extraction"
        self._cb_lang.Enable(ocr_enabled)
        self._ch_dpi.Enable(True)

    def _get_selected_method(self) -> str:
        for rb, m in zip(self._rb_method, self._METHODS):
            if rb.GetValue():
                return m
        return self._METHODS[0]

    def _layout(self) -> None:
        sizer = wx.BoxSizer(wx.VERTICAL)
        sizer.Add(self._lbl_info, 0, wx.ALL, 12)
        sizer.Add(wx.StaticLine(self), 0, wx.EXPAND | wx.LEFT | wx.RIGHT, 12)

        method_box = wx.StaticBoxSizer(
            wx.StaticBox(self, label="Import method"), wx.VERTICAL)
        for rb in self._rb_method:
            method_box.Add(rb, 0, wx.LEFT | wx.TOP, 6)
        method_box.AddSpacer(4)
        sizer.Add(method_box, 0, wx.EXPAND | wx.ALL, 12)

        grid = wx.FlexGridSizer(rows=2, cols=2, vgap=8, hgap=8)
        grid.AddGrowableCol(1, 1)
        grid.Add(self._lbl_lang, 0, wx.ALIGN_CENTER_VERTICAL)
        grid.Add(self._cb_lang,  0, wx.EXPAND)
        grid.Add(self._lbl_dpi,  0, wx.ALIGN_CENTER_VERTICAL)
        grid.Add(self._ch_dpi,   0)
        sizer.Add(grid, 0, wx.EXPAND | wx.LEFT | wx.RIGHT | wx.BOTTOM, 12)

        dest_box = wx.StaticBoxSizer(
            wx.StaticBox(self, label="Destination"), wx.VERTICAL)
        for rb in self._rb_dest:
            dest_box.Add(rb, 0, wx.LEFT | wx.TOP, 6)
        dest_box.AddSpacer(4)
        sizer.Add(dest_box, 0, wx.EXPAND | wx.LEFT | wx.RIGHT | wx.BOTTOM, 12)

        sizer.Add(self.CreateButtonSizer(wx.OK | wx.CANCEL),
                  0, wx.EXPAND | wx.ALL, 8)
        self.SetSizer(sizer)

    # ------------------------------------------------------------------
    # Public accessors
    # ------------------------------------------------------------------

    def get_method(self) -> str:
        """Return ``"auto"`` | ``"text"`` | ``"tesseract"`` | ``"paddle"``."""
        _MAP = {
            "Automatic":      "auto",
            "Text extraction": "text",
            "Tesseract OCR":  "tesseract",
            "PaddleOCR":      "paddle",
        }
        return _MAP.get(self._get_selected_method(), "auto")

    def get_ocr_lang(self) -> str:
        """Return the selected Tesseract language code."""
        sel = self._cb_lang.GetSelection()
        return self._cb_lang.GetString(sel) if sel >= 0 else "eng"

    def get_dpi(self) -> int:
        """Return the selected render DPI (75, 150, or 300)."""
        sel = self._ch_dpi.GetSelection()
        return [75, 150, 300][sel] if 0 <= sel <= 2 else 150

    def get_destination(self) -> str:
        """Return ``"new"`` or ``"append"`` (append to current document)."""
        return "append" if self._rb_dest[1].GetValue() else "new"


# ---------------------------------------------------------------------------
# PageSelectionPanel — reusable page-range selector
# ---------------------------------------------------------------------------

class PageSelectionPanel(wx.Panel):
    """Reusable panel for selecting a set of document pages.

    Modes
    -----
    - ``"Current page"``     — only the currently displayed page.
    - ``"Previous page"``    — the page before the current one.
    - ``"Next page"``        — the page after the current one.
    - ``"Page range"``       — an inclusive range specified by two SpinCtrls.
    - ``"All pages"``        — every page in the document.
    - ``"Marked selection"`` — from the page marker to the current page
                               (or vice versa — whichever range is larger).

    Parameters
    ----------
    parent:
        Parent widget.
    document:
        The :class:`~arcscan.document.ArcScanDocument` to derive page count from.
    current_idx:
        Zero-based index of the currently displayed page.
    marker:
        Optional ``(page_index, char_position)`` tuple set by the user via
        "Pages > Set Page Marker".  When ``None``, the "Marked selection" radio
        is disabled.
    """

    _MODES = [
        "Current page",
        "Previous page",
        "Next page",
        "Page range",
        "All pages",
        "Marked selection",
    ]

    def __init__(
        self,
        parent: wx.Window,
        document,
        current_idx: int = 0,
        marker: tuple | None = None,
    ) -> None:
        super().__init__(parent)
        self._document    = document
        self._current_idx = current_idx
        self._marker      = marker
        self._init_controls()
        self._layout()
        self._refresh()

    # ------------------------------------------------------------------

    def _init_controls(self) -> None:
        total = len(self._document.pages) if self._document else 1

        self._rb: list[wx.RadioButton] = []
        for i, m in enumerate(self._MODES):
            rb = wx.RadioButton(
                self, label=m,
                style=wx.RB_GROUP if i == 0 else 0,
            )
            rb.SetName(m)
            rb.Bind(wx.EVT_RADIOBUTTON, self._on_mode_changed)
            self._rb.append(rb)

        # Page range sub-controls
        self._lbl_from = wx.StaticText(self, label="&From page:")
        self._sp_from  = wx.SpinCtrl(self, min=1, max=max(total, 1), initial=1)
        self._sp_from.SetName("From Page")
        self._lbl_to   = wx.StaticText(self, label="&To page:")
        self._sp_to    = wx.SpinCtrl(self, min=1, max=max(total, 1),
                                     initial=max(total, 1))
        self._sp_to.SetName("To Page")

        # Guard: ensure From <= To
        self._sp_from.Bind(wx.EVT_SPINCTRL, self._on_from_changed)
        self._sp_to.Bind(wx.EVT_SPINCTRL,   self._on_to_changed)

        # Marker info label
        self._lbl_marker = wx.StaticText(self, label="")
        self._lbl_marker.SetName("Marker Info")

    def _layout(self) -> None:
        outer = wx.BoxSizer(wx.VERTICAL)
        for rb in self._rb:
            outer.Add(rb, 0, wx.LEFT | wx.BOTTOM, 4)

        # Page range row (indented)
        range_row = wx.BoxSizer(wx.HORIZONTAL)
        range_row.Add(self._lbl_from, 0, wx.ALIGN_CENTER_VERTICAL | wx.RIGHT, 4)
        range_row.Add(self._sp_from,  0, wx.RIGHT, 12)
        range_row.Add(self._lbl_to,   0, wx.ALIGN_CENTER_VERTICAL | wx.RIGHT, 4)
        range_row.Add(self._sp_to,    0)
        outer.Add(range_row, 0, wx.LEFT, 20)

        # Marker info row (indented)
        outer.Add(self._lbl_marker, 0, wx.LEFT | wx.TOP, 4)
        outer.AddSpacer(4)

        self.SetSizer(outer)

    def _refresh(self) -> None:
        """Show/hide sub-controls based on current radio selection and marker."""
        mode = self._current_mode()
        is_range  = (mode == "Page range")
        is_marker = (mode == "Marked selection")

        self._lbl_from.Show(is_range)
        self._sp_from.Show(is_range)
        self._lbl_to.Show(is_range)
        self._sp_to.Show(is_range)
        self._lbl_marker.Show(is_marker)

        # Update marker label
        if self._marker is not None:
            page_num = self._marker[0] + 1
            self._lbl_marker.SetLabel(f"Marker: Page {page_num}")
        else:
            self._lbl_marker.SetLabel("No marker set — use Pages > Set Page Marker")

        # Disable "Marked selection" when no marker is set
        rb_marker = self._rb[self._MODES.index("Marked selection")]
        rb_marker.Enable(self._marker is not None)
        if not rb_marker.IsEnabled() and is_marker:
            self._rb[0].SetValue(True)   # fall back to "Current page"

        if self.GetSizer():
            self.GetSizer().Layout()
        parent = self.GetParent()
        if parent:
            parent.Layout()

    # ------------------------------------------------------------------

    def _current_mode(self) -> str:
        for rb in self._rb:
            if rb.GetValue():
                return rb.GetLabel()
        return self._MODES[0]

    def _on_mode_changed(self, _event=None) -> None:
        self._refresh()

    def _on_from_changed(self, _event=None) -> None:
        """Ensure To >= From after From changes."""
        if self._sp_to.GetValue() < self._sp_from.GetValue():
            self._sp_to.SetValue(self._sp_from.GetValue())

    def _on_to_changed(self, _event=None) -> None:
        """Ensure From <= To after To changes."""
        if self._sp_from.GetValue() > self._sp_to.GetValue():
            self._sp_from.SetValue(self._sp_to.GetValue())

    # ------------------------------------------------------------------
    # Public API
    # ------------------------------------------------------------------

    def get_target_pages(self) -> list[int]:
        """Return a sorted list of 0-based page indices for the selected mode."""
        if not self._document:
            return []
        n   = len(self._document.pages)
        idx = self._current_idx
        mode = self._current_mode()

        if mode == "Current page":
            return [idx] if 0 <= idx < n else []

        if mode == "Previous page":
            return [idx - 1] if idx > 0 else []

        if mode == "Next page":
            return [idx + 1] if idx + 1 < n else []

        if mode == "Page range":
            lo = max(0, self._sp_from.GetValue() - 1)   # 0-based
            hi = min(n, self._sp_to.GetValue())          # exclusive upper bound
            return list(range(lo, hi))

        if mode == "All pages":
            return list(range(n))

        if mode == "Marked selection" and self._marker is not None:
            marker_page = self._marker[0]
            lo = min(marker_page, idx)
            hi = max(marker_page, idx) + 1
            return list(range(max(0, lo), min(n, hi)))

        return []

    def update_document(
        self,
        document,
        current_idx: int,
        marker: tuple | None = None,
    ) -> None:
        """Refresh after page count, cursor position, or marker changes."""
        self._document    = document
        self._current_idx = current_idx
        self._marker      = marker
        total = len(document.pages) if document else 1
        for sp in (self._sp_from, self._sp_to):
            sp.SetRange(1, max(total, 1))
        self._sp_to.SetValue(max(total, 1))
        self._refresh()


# ---------------------------------------------------------------------------
# OcrRunnerDialog  (Phase SCAN-2)
# ---------------------------------------------------------------------------

class OcrRunnerDialog(wx.Dialog):
    """Non-modal dialog for running OCR on existing image pages.

    Lets the user choose which pages to process, apply image-processing
    corrections, select the OCR engine and language, and monitor progress
    via a gauge.  All OCR work runs in a daemon thread.

    Parameters
    ----------
    parent:
        Parent window.
    document:
        The ``ArcScanDocument`` to operate on.
    current_idx:
        Zero-based index of the currently displayed page.
    on_complete:
        Optional callable invoked on the UI thread when all pages finish.
    """

    _ENGINES   = ["Tesseract", "PaddleOCR", "Windows OCR"]
    _OUT_MODES = ["Replace existing text", "Append to existing text"]

    def __init__(
        self,
        parent: wx.Window,
        document,
        current_idx: int = 0,
        on_complete=None,
        page_marker: tuple | None = None,
    ) -> None:
        super().__init__(
            parent,
            title="Recognize Pages",
            style=wx.DEFAULT_DIALOG_STYLE | wx.RESIZE_BORDER,
        )
        self._document     = document
        self._current_idx  = current_idx
        self._on_complete  = on_complete
        self._page_marker  = page_marker
        self._cancel_event = threading.Event()
        self._alive        = True

        self._init_controls()
        self._layout()
        self.Fit()
        self.SetMinSize(wx.Size(520, -1))
        self.CenterOnParent()
        self.Bind(wx.EVT_CLOSE, self._on_close)

    # ------------------------------------------------------------------

    def _init_controls(self) -> None:
        # Page selection — delegated to PageSelectionPanel
        self._sel_panel = PageSelectionPanel(
            self, self._document, self._current_idx, marker=self._page_marker,
        )

        # Image processing checkboxes
        _proc_opts = [
            ("&Deskew (straighten text)",   "deskew"),
            ("&Auto-rotate",                "auto_rotate"),
            ("De&speckle (reduce noise)",   "despeckle"),
            ("Remove &watermarks",          "remove_watermark"),
            ("Enhance &contrast",           "enhance_contrast"),
        ]
        self._chk_proc: dict[str, wx.CheckBox] = {}
        for label, key in _proc_opts:
            chk = wx.CheckBox(self, label=label)
            chk.SetName(label.replace("&", ""))
            self._chk_proc[key] = chk

        self._lbl_rotation = wx.StaticText(self, label="&Rotation:")
        self._ch_rotation  = wx.Choice(
            self, choices=["None", "90° CW", "180°", "90° CCW"])
        self._ch_rotation.SetName("Rotation")
        self._ch_rotation.SetSelection(0)

        # Engine
        self._rb_engine: list[wx.RadioButton] = []
        for i, eng in enumerate(self._ENGINES):
            rb = wx.RadioButton(
                self, label=eng,
                style=wx.RB_GROUP if i == 0 else 0,
            )
            rb.SetName(f"Engine {eng}")
            self._rb_engine.append(rb)

        # Language
        try:
            from arcscan.ocr_utils import list_tesseract_langs
            langs = list_tesseract_langs()
        except Exception:
            langs = ["eng"]
        self._lbl_lang = wx.StaticText(self, label="&Language:")
        self._cb_lang  = wx.Choice(self, choices=langs)
        self._cb_lang.SetName("OCR Language")
        self._cb_lang.SetSelection(0)

        # Output mode
        self._rb_out: list[wx.RadioButton] = []
        for i, m in enumerate(self._OUT_MODES):
            rb = wx.RadioButton(
                self, label=m,
                style=wx.RB_GROUP if i == 0 else 0,
            )
            rb.SetName(f"Output {m}")
            self._rb_out.append(rb)

        # Progress
        self._gauge      = wx.Gauge(self, range=100)
        self._gauge.SetName("Recognition Progress")
        self._lbl_status = wx.StaticText(self, label="Ready.")

        # Buttons — use plain IDs so wx.Dialog doesn't auto-dismiss on Cancel
        self._btn_run    = wx.Button(self, label="&Recognize")
        self._btn_cancel = wx.Button(self, label="&Cancel")
        self._btn_run.Bind(wx.EVT_BUTTON,    self._on_run)
        self._btn_cancel.Bind(wx.EVT_BUTTON, self._on_cancel_btn)

        # Wire engine radio to language list refresh
        for rb in self._rb_engine:
            rb.Bind(wx.EVT_RADIOBUTTON, self._on_engine_changed)

    def _get_page_indices(self) -> list[int]:
        return self._sel_panel.get_target_pages()

    def _on_engine_changed(self, _event=None) -> None:
        """Refresh language list when engine selection changes."""
        engine = self._get_engine()
        if engine == "windows":
            try:
                from arcscan.ocr_utils import list_windows_ocr_langs
                langs = list_windows_ocr_langs() or ["en-US"]
            except Exception:
                langs = ["en-US"]
        else:
            try:
                from arcscan.ocr_utils import list_tesseract_langs
                langs = list_tesseract_langs()
            except Exception:
                langs = ["eng"]
        self._cb_lang.Set(langs)
        if langs:
            self._cb_lang.SetSelection(0)

    def _layout(self) -> None:
        # Page selection (via PageSelectionPanel)
        page_box = wx.StaticBoxSizer(
            wx.StaticBox(self, label="Pages to recognize"), wx.VERTICAL)
        page_box.Add(self._sel_panel, 0, wx.EXPAND | wx.ALL, 4)

        # Image processing
        proc_box = wx.StaticBoxSizer(
            wx.StaticBox(self, label="Image processing"), wx.VERTICAL)
        for chk in self._chk_proc.values():
            proc_box.Add(chk, 0, wx.LEFT | wx.TOP, 4)
        rot_row = wx.BoxSizer(wx.HORIZONTAL)
        rot_row.Add(self._lbl_rotation, 0, wx.ALIGN_CENTER_VERTICAL | wx.RIGHT, 8)
        rot_row.Add(self._ch_rotation,  0)
        proc_box.Add(rot_row, 0, wx.LEFT | wx.TOP | wx.BOTTOM, 6)

        # Engine row
        eng_row = wx.BoxSizer(wx.HORIZONTAL)
        for rb in self._rb_engine:
            eng_row.Add(rb, 0, wx.ALIGN_CENTER_VERTICAL | wx.RIGHT, 10)

        # Language row
        lang_row = wx.BoxSizer(wx.HORIZONTAL)
        lang_row.Add(self._lbl_lang, 0, wx.ALIGN_CENTER_VERTICAL | wx.RIGHT, 8)
        lang_row.Add(self._cb_lang,  1, wx.EXPAND)

        # Output mode row
        out_row = wx.BoxSizer(wx.HORIZONTAL)
        for rb in self._rb_out:
            out_row.Add(rb, 0, wx.ALIGN_CENTER_VERTICAL | wx.RIGHT, 10)

        # Progress
        prog_box = wx.BoxSizer(wx.VERTICAL)
        prog_box.Add(self._gauge,      0, wx.EXPAND)
        prog_box.Add(self._lbl_status, 0, wx.TOP, 4)

        # Button row
        btn_row = wx.BoxSizer(wx.HORIZONTAL)
        btn_row.AddStretchSpacer()
        btn_row.Add(self._btn_run,    0, wx.RIGHT, 8)
        btn_row.Add(self._btn_cancel, 0)

        outer = wx.BoxSizer(wx.VERTICAL)
        outer.Add(page_box,  0, wx.EXPAND | wx.ALL, 8)
        outer.Add(proc_box,  0, wx.EXPAND | wx.LEFT | wx.RIGHT | wx.BOTTOM, 8)
        outer.Add(eng_row,   0, wx.LEFT | wx.RIGHT | wx.BOTTOM, 12)
        outer.Add(lang_row,  0, wx.EXPAND | wx.LEFT | wx.RIGHT | wx.BOTTOM, 12)
        outer.Add(out_row,   0, wx.LEFT | wx.RIGHT | wx.BOTTOM, 12)
        outer.Add(prog_box,  0, wx.EXPAND | wx.LEFT | wx.RIGHT | wx.BOTTOM, 12)
        outer.Add(wx.StaticLine(self), 0, wx.EXPAND | wx.LEFT | wx.RIGHT, 8)
        outer.Add(btn_row,   0, wx.EXPAND | wx.ALL, 8)
        self.SetSizer(outer)

    # ------------------------------------------------------------------

    def _get_engine(self) -> str:
        """Return the normalised engine identifier string."""
        for rb, eng in zip(self._rb_engine, self._ENGINES):
            if rb.GetValue():
                key = eng.lower().replace(" ", "")
                # "windowsocr" → "windows" (matches ocr_image() dispatcher)
                return "windows" if key == "windowsocr" else key
        return "tesseract"

    def _on_run(self, _event) -> None:
        if not self._document:
            return
        indices = self._get_page_indices()
        if not indices:
            wx.MessageBox("No pages match the selection.", "No Pages",
                          wx.OK | wx.ICON_INFORMATION, self)
            return

        engine  = self._get_engine()
        lang_sel = self._cb_lang.GetSelection()
        lang     = self._cb_lang.GetString(lang_sel) if lang_sel >= 0 else "eng"
        replace  = self._rb_out[0].GetValue()

        rot_map  = {0: 0, 1: 90, 2: 180, 3: 270}
        options  = {
            "deskew":           self._chk_proc["deskew"].IsChecked(),
            "auto_rotate":      self._chk_proc["auto_rotate"].IsChecked(),
            "despeckle":        self._chk_proc["despeckle"].IsChecked(),
            "remove_watermark": self._chk_proc["remove_watermark"].IsChecked(),
            "enhance_contrast": self._chk_proc["enhance_contrast"].IsChecked(),
            "rotation":         rot_map.get(self._ch_rotation.GetSelection(), 0),
        }

        self._btn_run.Disable()
        self._cancel_event.clear()
        self._gauge.SetRange(len(indices))
        self._gauge.SetValue(0)
        self._lbl_status.SetLabel("Starting recognition…")

        threading.Thread(
            target=self._worker,
            args=(indices, engine, lang, options, replace),
            daemon=True,
        ).start()

    def _worker(
        self,
        indices: list[int],
        engine: str,
        lang: str,
        options: dict,
        replace: bool,
    ) -> None:
        from arcscan.ocr_utils import preprocess_for_ocr, ocr_image

        total = len(indices)
        for step, idx in enumerate(indices):
            if self._cancel_event.is_set():
                wx.CallAfter(self._on_done, True)
                return
            page  = self._document.pages[idx]
            image = page.image
            if image is None:
                wx.CallAfter(self._on_page_done, step, total, idx, None, replace)
                continue
            try:
                image = preprocess_for_ocr(image, options)
                text  = ocr_image(image, engine=engine, lang=lang)
            except Exception:
                text = ""
            wx.CallAfter(self._on_page_done, step, total, idx, text, replace)

        # Check cancel once more in case it was set while the last page was running
        if self._cancel_event.is_set():
            wx.CallAfter(self._on_done, True)
        else:
            wx.CallAfter(self._on_done, False)

    def _on_page_done(
        self,
        step: int,
        total: int,
        idx: int,
        text: str | None,
        replace: bool,
    ) -> None:
        if not self._alive:
            return
        self._gauge.SetValue(step + 1)
        # Don't overwrite "Cancelling…" — let the user know their request was heard
        if not self._cancel_event.is_set():
            self._lbl_status.SetLabel(f"Processed page {step + 1} of {total}…")
        if text is not None:
            page = self._document.pages[idx]
            if replace:
                page.rtf_content = text
            else:
                page.rtf_content = (page.rtf_content or "") + "\n" + text
            page.is_dirty = True

    def _on_done(self, cancelled: bool) -> None:
        if not self._alive:
            return
        self._btn_run.Enable()
        if cancelled:
            self._lbl_status.SetLabel("Recognition cancelled.")
        else:
            self._lbl_status.SetLabel("Recognition complete.")
            if self._on_complete:
                try:
                    self._on_complete()
                except Exception:
                    pass

    def _on_cancel_btn(self, _event) -> None:
        if self._btn_run.IsEnabled():
            self._alive = False
            self.Close()
        else:
            self._cancel_event.set()
            self._lbl_status.SetLabel("Cancelling…")

    def _on_close(self, event: wx.CloseEvent) -> None:
        self._cancel_event.set()
        self._alive = False
        event.Skip()
