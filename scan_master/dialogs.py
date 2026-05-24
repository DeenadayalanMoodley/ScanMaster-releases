"""Scan Master custom dialogs.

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

from scan_master.styles import StyleRegistry, BUILTIN_NAMES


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
    """Dialog for managing named Scan Master styles.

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

    Multi-lingual support:
    When *document* is supplied and has a DOM attached, the dialog walks the
    DOM runs on the current page and checks each run's words against the
    Hunspell dictionary for that run's effective language (``run.lang or
    page.lang or doc.dom.lang or "en_US"``).  This lets French text in an
    English document be checked against the French dictionary automatically.

    Accessibility notes:
    - Every control has a preceding label or ``SetName()``.
    - The misspelled word is reflected in the main editor selection so screen
      readers can read the word in its surrounding context by navigating the
      editor (the dialog is modal but the editor is still readable via AT).
    - Suggestions list is announced as a list; arrow keys work on it.
    - Tab order: Misspelled Word → Context → Suggestions → Change-to →
      Ignore → Ignore All → Add → Change → Change All → Close.
    """

    def __init__(
        self,
        parent: wx.Window,
        editor: wx.TextCtrl,
        document=None,       # optional ScanMasterDocument for multi-lingual checking
    ) -> None:
        super().__init__(parent, title="Spell Check",
                         style=wx.DEFAULT_DIALOG_STYLE | wx.RESIZE_BORDER)
        self._editor    = editor
        self._document  = document   # may be None (falls back to single-dict mode)
        self._ignore_all: set[str] = set()
        self._dict      = None       # primary / current dictionary
        self._dict_cache: dict[str, object] = {}  # BCP47 → enchant.Dict cache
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
        """Try to create an enchant.Dict for the document's primary language.

        Returns True on success.  On failure, shows a user-visible message and
        returns False.
        """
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

        # Determine the primary language from the document (if supplied).
        # BCP47 lang tags (e.g. "en-US") are converted to Hunspell locale codes
        # ("en_US") for enchant lookup.
        primary_candidates: list[str] = []
        if self._document is not None:
            doc = self._document
            doc_lang = ""
            if doc.dom is not None:
                doc_lang = getattr(doc.dom, "lang", "") or ""
            if not doc_lang:
                doc_lang = getattr(doc, "lang", "") or ""
            if doc_lang:
                # BCP47 "en-US" → "en_US"; also try just the base "en"
                hunspell = doc_lang.replace("-", "_")
                base     = hunspell.split("_")[0]
                primary_candidates = [hunspell, base]

        # Append generic English fallbacks so we always have *something*.
        for fb in ("en_US", "en_GB", "en"):
            if fb not in primary_candidates:
                primary_candidates.append(fb)

        for lang in primary_candidates:
            try:
                d = enchant.Dict(lang)
                self._dict = d
                self._dict_cache[lang] = d
                return True
            except (enchant.errors.DictNotFoundError, Exception):
                continue

        # Absolute last resort: ask enchant for the system default.
        try:
            self._dict = enchant.Dict()
            return True
        except Exception:
            pass

        wx.MessageBox(
            "No spelling dictionary is available.\n"
            "Install an Aspell or Hunspell dictionary for your language\n"
            "(e.g.  aspell-en  on Windows, or aspell-<lang> on Linux).",
            "Spell Check",
            wx.OK | wx.ICON_WARNING,
            self,
        )
        return False

    def _get_dict_for_lang(self, lang_bcp47: str):
        """Return (and cache) an enchant.Dict for *lang_bcp47*.

        Converts BCP47 ("fr-FR") to Hunspell ("fr_FR") form.  Falls back to
        the base language ("fr"), then to the primary ``self._dict`` if no
        matching dictionary is installed.
        """
        if not lang_bcp47:
            return self._dict
        hunspell = lang_bcp47.replace("-", "_")
        if hunspell in self._dict_cache:
            return self._dict_cache[hunspell]
        try:
            import enchant  # type: ignore[import]
            for code in (hunspell, hunspell.split("_")[0]):
                try:
                    d = enchant.Dict(code)
                    self._dict_cache[hunspell] = d
                    return d
                except Exception:
                    continue
        except Exception:
            pass
        # Fall back to primary dict (silently — user may not have that lang pack)
        self._dict_cache[hunspell] = self._dict
        return self._dict

    def _find_errors(self) -> None:
        """Scan the document and rebuild ``self._errors``.

        When a document with a DOM is available, errors are detected per-run so
        each run's words are checked against the appropriate language dictionary.
        Without a DOM, falls back to scanning the plain editor text with the
        primary dictionary.
        """
        import re
        self._errors  = []
        self._err_idx = 0

        if self._document is not None and getattr(self._document, "dom", None) is not None:
            self._find_errors_from_dom()
        else:
            self._find_errors_from_text()

    def _find_errors_from_text(self) -> None:
        """Fallback: scan the editor's plain text with the primary dictionary."""
        import re
        text = self._editor.GetValue()
        for m in re.finditer(r"[A-Za-z']+", text):
            word = m.group().strip("'")
            if (
                word
                and len(word) > 1
                and word not in self._ignore_all
                and self._dict is not None
                and not self._dict.check(word)
            ):
                self._errors.append((word, m.start(), m.end()))

    def _find_errors_from_dom(self) -> None:
        """Walk DOM runs on the current page and check each run's words using
        the per-run effective language dictionary.

        Character offsets are accumulated against the plain text that
        ``self._editor.GetValue()`` returns, so error positions are compatible
        with the existing Change/Ignore machinery.
        """
        import re
        doc      = self._document
        dom      = doc.dom
        page_idx = getattr(doc, "current_page_index", 0)

        if page_idx >= len(dom.pages):
            self._find_errors_from_text()
            return

        dom_page  = dom.pages[page_idx]
        page_lang = getattr(dom_page, "lang", "") or getattr(dom, "lang", "") or ""

        # Build a plain-text representation of the page from DOM runs so we
        # can map run-level character positions to editor positions.
        # We accumulate text and a parallel list of (text_start, lang) ranges.
        lang_ranges: list[tuple[int, int, str]] = []   # (start, end, lang)
        buf = []
        pos = 0

        for block in getattr(dom_page, "blocks", []):
            block_lang = getattr(block, "lang", "") or page_lang
            for run in getattr(block, "runs", []):
                run_text = getattr(run, "text", "")
                if not run_text:
                    continue
                run_lang = getattr(run, "lang", "") or block_lang
                start = pos
                end   = pos + len(run_text)
                lang_ranges.append((start, end, run_lang))
                buf.append(run_text)
                pos = end
            # Paragraph break between blocks
            buf.append("\n")
            pos += 1

        dom_text = "".join(buf)

        # Compare with the actual editor text to decide whether DOM positions
        # are usable.  If they diverge significantly, fall back.
        editor_text = self._editor.GetValue()
        # Strip RTF noise from editor value if needed (editor plain text may
        # differ from DOM plain text by whitespace/formatting).  Use a simple
        # length heuristic.
        if abs(len(dom_text) - len(editor_text)) > max(50, len(dom_text) * 0.20):
            # DOM and editor text are too different; fall back to simple scan.
            self._find_errors_from_text()
            return

        # Walk words in dom_text and check each against the appropriate dict.
        for m in re.finditer(r"[A-Za-z']+", dom_text):
            word  = m.group().strip("'")
            start = m.start()
            end   = m.end()
            if not word or len(word) <= 1 or word in self._ignore_all:
                continue
            # Determine which language applies at this position
            word_lang = page_lang
            for r_start, r_end, r_lang in lang_ranges:
                if r_start <= start < r_end:
                    word_lang = r_lang
                    break

            d = self._get_dict_for_lang(word_lang)
            if d is None or d.check(word):
                continue
            self._errors.append((word, start, end))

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
    """Application preferences — wx.Listbook with 11 category tabs on the left.

    Tabs: General | Appearance | Languages | Spelling | Grammar | OCR |
          Speech | Keyboard | Autocorrect | AI | Advanced

    All settings are persisted in SQLite via DBManager.

    Accessibility notes:
    - wx.Listbook (LB_LEFT) exposes each entry in the left-hand list as a
      listbox item announced by screen readers; the active panel is described
      by its contained controls.
    - Every control has a preceding label or SetName().
    - Full keyboard navigation: Tab within a panel, arrow keys in the list.
    """

    _BASE_URL = "https://raw.githubusercontent.com/LibreOffice/dictionaries/master/"
    _TESSDATA_URL = "https://github.com/tesseract-ocr/tessdata/raw/main/{lang}.traineddata"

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
        if db is None:
            from scan_master.db import get_db
            self._db = get_db()
        elif hasattr(db, "get_setting"):
            self._db = db
        else:
            from scan_master.db import get_db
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
        self._notebook = wx.Listbook(self, style=wx.LB_LEFT)

        self._build_general_page()
        self._build_appearance_page()
        self._build_languages_page()
        self._build_spelling_page()
        self._build_grammar_page()
        self._build_ocr_page()
        self._build_speech_page()
        self._build_keyboard_page()
        self._build_autocorrect_page()
        self._build_ai_page()
        self._build_advanced_page()

        self._notebook.AddPage(self._page_general,     "General")
        self._notebook.AddPage(self._page_appearance,  "Appearance")
        self._notebook.AddPage(self._page_languages,   "Languages")
        self._notebook.AddPage(self._page_spell,       "Spelling")
        self._notebook.AddPage(self._page_grammar,     "Grammar")
        self._notebook.AddPage(self._page_ocr,         "OCR")
        self._notebook.AddPage(self._page_speech,      "Speech")
        self._notebook.AddPage(self._page_keyboard,    "Keyboard")
        self._notebook.AddPage(self._page_autocorrect, "Autocorrect")
        self._notebook.AddPage(self._page_ai,          "AI")
        self._notebook.AddPage(self._page_advanced,    "Advanced")

    # ------------------------------------------------------------------
    # Page builders
    # ------------------------------------------------------------------

    def _build_general_page(self) -> None:
        p = wx.Panel(self._notebook)
        self._page_general = p

        face = self._db.get_setting("prefs.default_font", "Times New Roman")
        size = self._db.get_setting_int("prefs.default_font_size", 12)
        init_font = wx.Font(
            size, wx.FONTFAMILY_DEFAULT, wx.FONTSTYLE_NORMAL,
            wx.FONTWEIGHT_NORMAL, False, face,
        )
        self._lbl_font = wx.StaticText(p, label="Default &font:")
        self._fp_font  = wx.FontPickerCtrl(
            p, font=init_font if init_font.IsOk() else wx.NullFont,
        )
        self._fp_font.SetName("Default Font")

        self._lbl_save = wx.StaticText(
            p, label="&Autosave interval (minutes, 0 = off):",
        )
        self._sp_save = wx.SpinCtrl(
            p, min=0, max=60,
            initial=self._db.get_setting_int("prefs.autosave_interval", 0),
        )
        self._sp_save.SetName("Autosave Interval")

        self._lbl_zoom = wx.StaticText(p, label="Default &zoom (%):")
        self._sp_zoom = wx.SpinCtrl(
            p, min=50, max=500,
            initial=self._db.get_setting_int("prefs.default_zoom", 100),
        )
        self._sp_zoom.SetName("Default Zoom")

        self._lbl_doc_lang = wx.StaticText(p, label="Default document &language:")
        self._cb_doc_lang = wx.ComboBox(
            p,
            value=self._db.get_setting("prefs.default_doc_lang", "en-US"),
            choices=self._get_bcp47_choices(),
            style=wx.CB_DROPDOWN,
        )
        self._cb_doc_lang.SetName("Default Document Language")

        g = wx.FlexGridSizer(rows=4, cols=2, vgap=8, hgap=8)
        g.AddGrowableCol(1, 1)
        g.Add(self._lbl_font,     0, wx.ALIGN_CENTER_VERTICAL)
        g.Add(self._fp_font,      1, wx.EXPAND)
        g.Add(self._lbl_save,     0, wx.ALIGN_CENTER_VERTICAL)
        g.Add(self._sp_save,      0)
        g.Add(self._lbl_zoom,     0, wx.ALIGN_CENTER_VERTICAL)
        g.Add(self._sp_zoom,      0)
        g.Add(self._lbl_doc_lang, 0, wx.ALIGN_CENTER_VERTICAL)
        g.Add(self._cb_doc_lang,  1, wx.EXPAND)
        outer = wx.BoxSizer(wx.VERTICAL)
        outer.Add(g, 0, wx.EXPAND | wx.ALL, 12)
        p.SetSizer(outer)

    def _build_appearance_page(self) -> None:
        p = wx.Panel(self._notebook)
        self._page_appearance = p

        self._lbl_theme = wx.StaticText(p, label="&Theme:")
        themes = ["Light", "Dark", "System"]
        cur_theme = self._db.get_setting("prefs.theme", "System")
        self._rb_theme: list[wx.RadioButton] = []
        for i, t in enumerate(themes):
            rb = wx.RadioButton(p, label=t, style=wx.RB_GROUP if i == 0 else 0)
            rb.SetName(f"Theme {t}")
            rb.SetValue(cur_theme == t)
            self._rb_theme.append(rb)

        self._lbl_toolbar_style = wx.StaticText(p, label="T&oolbar style:")
        tb_styles = ["Icons only", "Text only", "Icons and text"]
        cur_tb = self._db.get_setting("prefs.toolbar_style", "Icons only")
        self._rb_toolbar: list[wx.RadioButton] = []
        for i, s in enumerate(tb_styles):
            rb = wx.RadioButton(p, label=s, style=wx.RB_GROUP if i == 0 else 0)
            rb.SetName(f"Toolbar {s}")
            rb.SetValue(cur_tb == s)
            self._rb_toolbar.append(rb)

        self._chk_statusbar = wx.CheckBox(p, label="Show &status bar")
        self._chk_statusbar.SetName("Show Status Bar")
        self._chk_statusbar.SetValue(
            self._db.get_setting("prefs.show_statusbar", "1") == "1"
        )

        self._chk_sidebar = wx.CheckBox(p, label="Show &page sidebar")
        self._chk_sidebar.SetName("Show Page Sidebar")
        self._chk_sidebar.SetValue(
            self._db.get_setting("prefs.show_sidebar", "1") == "1"
        )

        theme_row = wx.BoxSizer(wx.HORIZONTAL)
        theme_row.Add(self._lbl_theme, 0, wx.ALIGN_CENTER_VERTICAL | wx.RIGHT, 8)
        for rb in self._rb_theme:
            theme_row.Add(rb, 0, wx.ALIGN_CENTER_VERTICAL | wx.RIGHT, 8)

        tb_row = wx.BoxSizer(wx.HORIZONTAL)
        tb_row.Add(self._lbl_toolbar_style, 0, wx.ALIGN_CENTER_VERTICAL | wx.RIGHT, 8)
        for rb in self._rb_toolbar:
            tb_row.Add(rb, 0, wx.ALIGN_CENTER_VERTICAL | wx.RIGHT, 8)

        outer = wx.BoxSizer(wx.VERTICAL)
        outer.Add(theme_row,           0, wx.EXPAND | wx.LEFT | wx.TOP | wx.RIGHT, 12)
        outer.Add(tb_row,              0, wx.EXPAND | wx.LEFT | wx.TOP | wx.RIGHT, 12)
        outer.Add(self._chk_statusbar, 0, wx.LEFT | wx.TOP, 12)
        outer.Add(self._chk_sidebar,   0, wx.LEFT | wx.TOP, 12)
        p.SetSizer(outer)

    def _build_languages_page(self) -> None:
        p = wx.Panel(self._notebook)
        self._page_languages = p

        self._lbl_langs_installed = wx.StaticText(
            p, label="&Installed languages (BCP-47 tag, display name):"
        )
        self._lc_languages = wx.ListCtrl(
            p, style=wx.LC_REPORT | wx.LC_SINGLE_SEL | wx.BORDER_SUNKEN,
        )
        self._lc_languages.SetName("Installed Languages")
        self._lc_languages.AppendColumn("Tag",          width=100)
        self._lc_languages.AppendColumn("Display name", width=200)
        self._lc_languages.AppendColumn("Installed",    width=80)
        self._refresh_languages_list()

        self._btn_lang_add = wx.Button(p, label="&Add language…")
        self._btn_lang_add.SetName("Add Language")
        self._btn_lang_add.Bind(wx.EVT_BUTTON, self._on_lang_add)

        self._btn_lang_remove = wx.Button(p, label="&Remove selected")
        self._btn_lang_remove.SetName("Remove Language")
        self._btn_lang_remove.Bind(wx.EVT_BUTTON, self._on_lang_remove)

        btn_row = wx.BoxSizer(wx.HORIZONTAL)
        btn_row.Add(self._btn_lang_add,    0, wx.RIGHT, 6)
        btn_row.Add(self._btn_lang_remove, 0)

        outer = wx.BoxSizer(wx.VERTICAL)
        outer.Add(self._lbl_langs_installed, 0, wx.LEFT | wx.TOP | wx.RIGHT, 12)
        outer.Add(self._lc_languages,        1, wx.EXPAND | wx.ALL, 8)
        outer.Add(btn_row,                   0, wx.LEFT | wx.RIGHT | wx.BOTTOM, 12)
        p.SetSizer(outer)

    def _build_spelling_page(self) -> None:
        p = wx.Panel(self._notebook)
        self._page_spell = p

        self._lbl_lang = wx.StaticText(p, label="&Spell check language:")
        lang_choices = self._get_lang_choices()
        current_lang = self._db.get_setting("prefs.spell_lang", "en_US")
        self._cb_lang = wx.ComboBox(
            p, value=current_lang, choices=lang_choices, style=wx.CB_DROPDOWN,
        )
        self._cb_lang.SetName("Spell Check Language")
        self._cb_lang.Bind(wx.EVT_COMBOBOX, self._on_lang_changed)
        self._cb_lang.Bind(wx.EVT_TEXT,     self._on_lang_changed)

        self._btn_download = wx.Button(p, label="&Download Dictionary")
        self._btn_download.SetName("Download Dictionary")
        self._btn_download.Bind(wx.EVT_BUTTON, self._on_download_dict)
        self._update_download_btn()

        self._chk_spell_asyoutype = wx.CheckBox(p, label="Check spelling &as you type")
        self._chk_spell_asyoutype.SetName("Spell As You Type")
        self._chk_spell_asyoutype.SetValue(
            self._db.get_setting("prefs.spell_as_you_type", "1") == "1"
        )

        lang_row = wx.BoxSizer(wx.HORIZONTAL)
        lang_row.Add(self._lbl_lang, 0, wx.ALIGN_CENTER_VERTICAL | wx.RIGHT, 8)
        lang_row.Add(self._cb_lang,  1, wx.EXPAND)

        btn_row = wx.BoxSizer(wx.HORIZONTAL)
        btn_row.AddStretchSpacer()
        btn_row.Add(self._btn_download, 0)

        outer = wx.BoxSizer(wx.VERTICAL)
        outer.Add(lang_row,                  0, wx.EXPAND | wx.ALL, 12)
        outer.Add(btn_row,                   0, wx.EXPAND | wx.LEFT | wx.RIGHT | wx.BOTTOM, 12)
        outer.Add(self._chk_spell_asyoutype, 0, wx.LEFT | wx.BOTTOM, 12)
        p.SetSizer(outer)

    def _build_grammar_page(self) -> None:
        p = wx.Panel(self._notebook)
        self._page_grammar = p

        self._chk_grammar = wx.CheckBox(p, label="&Enable grammar checking")
        self._chk_grammar.SetName("Enable Grammar Checking")
        self._chk_grammar.SetValue(
            self._db.get_setting("prefs.grammar_enabled", "0") == "1"
        )

        self._lbl_lt_host = wx.StaticText(p, label="LanguageTool server &host:")
        self._tc_lt_host = wx.TextCtrl(
            p, value=self._db.get_setting("prefs.lt_host", "localhost"),
        )
        self._tc_lt_host.SetName("LanguageTool Host")

        self._lbl_lt_port = wx.StaticText(p, label="LanguageTool server &port:")
        self._sp_lt_port = wx.SpinCtrl(
            p, min=1, max=65535,
            initial=self._db.get_setting_int("prefs.lt_port", 8081),
        )
        self._sp_lt_port.SetName("LanguageTool Port")

        note = wx.StaticText(
            p,
            label="Grammar checking requires LanguageTool (Java) running as a\n"
                  "local HTTP server. See languagetool.org for setup instructions.",
        )
        note.SetForegroundColour(wx.SystemSettings.GetColour(wx.SYS_COLOUR_GRAYTEXT))

        g = wx.FlexGridSizer(rows=2, cols=2, vgap=8, hgap=8)
        g.AddGrowableCol(1, 1)
        g.Add(self._lbl_lt_host, 0, wx.ALIGN_CENTER_VERTICAL)
        g.Add(self._tc_lt_host,  1, wx.EXPAND)
        g.Add(self._lbl_lt_port, 0, wx.ALIGN_CENTER_VERTICAL)
        g.Add(self._sp_lt_port,  0)

        outer = wx.BoxSizer(wx.VERTICAL)
        outer.Add(self._chk_grammar, 0, wx.LEFT | wx.TOP | wx.RIGHT, 12)
        outer.Add(g,    0, wx.EXPAND | wx.ALL, 12)
        outer.Add(note, 0, wx.LEFT | wx.RIGHT | wx.BOTTOM, 12)
        p.SetSizer(outer)

    def _build_ocr_page(self) -> None:
        p = wx.Panel(self._notebook)
        self._page_ocr = p

        self._lbl_ocr_installed = wx.StaticText(
            p, label="Installed &Tesseract language packs:"
        )
        self._lc_ocr_langs = wx.ListCtrl(
            p, style=wx.LC_REPORT | wx.LC_SINGLE_SEL | wx.BORDER_SUNKEN,
        )
        self._lc_ocr_langs.SetName("Installed Tesseract Language Packs")
        self._lc_ocr_langs.AppendColumn("Language code", width=200)

        self._btn_ocr_download = wx.Button(p, label="&Download pack…")
        self._btn_ocr_download.SetName("Download OCR Language Pack")
        self._btn_ocr_download.Bind(wx.EVT_BUTTON, self._on_ocr_download)

        self._btn_ocr_remove = wx.Button(p, label="&Remove selected")
        self._btn_ocr_remove.SetName("Remove OCR Language Pack")
        self._btn_ocr_remove.Bind(wx.EVT_BUTTON, self._on_ocr_remove)

        self._btn_ocr_refresh = wx.Button(p, label="Re&fresh list")
        self._btn_ocr_refresh.SetName("Refresh OCR Language List")
        self._btn_ocr_refresh.Bind(wx.EVT_BUTTON, lambda _: self._refresh_ocr_langs())

        self._lbl_ocr_engine = wx.StaticText(p, label="Default OCR &engine:")
        _engines = ["Tesseract", "PaddleOCR"]
        cur_engine = self._db.get_setting("prefs.ocr_engine", "tesseract")
        self._rb_ocr_engine: list[wx.RadioButton] = []
        for i, eng in enumerate(_engines):
            rb = wx.RadioButton(
                p, label=eng, style=wx.RB_GROUP if i == 0 else 0,
            )
            rb.SetName(f"OCR Engine {eng}")
            rb.SetValue(cur_engine.lower().startswith(eng[:4].lower()))
            self._rb_ocr_engine.append(rb)

        self._lbl_ocr_lang = wx.StaticText(p, label="Default OCR &language code:")
        self._tc_ocr_lang = wx.TextCtrl(
            p, value=self._db.get_setting("prefs.ocr_lang", "eng"),
        )
        self._tc_ocr_lang.SetName("Default OCR Language Code")

        self._refresh_ocr_langs()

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
        lang_row2.Add(self._tc_ocr_lang,  1, wx.EXPAND)

        outer = wx.BoxSizer(wx.VERTICAL)
        outer.Add(self._lbl_ocr_installed, 0, wx.LEFT | wx.TOP | wx.RIGHT, 12)
        outer.Add(self._lc_ocr_langs,      1, wx.EXPAND | wx.ALL, 8)
        outer.Add(ocr_btns,                0, wx.LEFT | wx.RIGHT | wx.BOTTOM, 12)
        outer.Add(eng_sizer,               0, wx.LEFT | wx.RIGHT | wx.BOTTOM, 12)
        outer.Add(lang_row2,               0, wx.EXPAND | wx.LEFT | wx.RIGHT | wx.BOTTOM, 12)
        p.SetSizer(outer)

    def _build_speech_page(self) -> None:
        p = wx.Panel(self._notebook)
        self._page_speech = p

        self._lbl_speech_engine = wx.StaticText(p, label="Default speech &engine:")
        sp_engines = ["SAPI5", "WinRT (OneCore)"]
        cur_sp = self._db.get_setting("prefs.speech_engine", "SAPI5")
        self._rb_speech_engine: list[wx.RadioButton] = []
        for i, e in enumerate(sp_engines):
            rb = wx.RadioButton(p, label=e, style=wx.RB_GROUP if i == 0 else 0)
            rb.SetName(f"Speech Engine {e}")
            rb.SetValue(cur_sp == e)
            self._rb_speech_engine.append(rb)

        self._chk_read_on_move = wx.CheckBox(p, label="Read word at cursor on cursor &move")
        self._chk_read_on_move.SetName("Read On Cursor Move")
        self._chk_read_on_move.SetValue(
            self._db.get_setting("prefs.speech_read_on_move", "0") == "1"
        )

        self._lbl_pause_sent = wx.StaticText(p, label="Pause after &sentence (ms):")
        self._sp_pause_sent = wx.SpinCtrl(
            p, min=0, max=5000,
            initial=self._db.get_setting_int("prefs.speech_pause_sentence", 300),
        )
        self._sp_pause_sent.SetName("Pause After Sentence")

        self._lbl_pause_para = wx.StaticText(p, label="Pause after &paragraph (ms):")
        self._sp_pause_para = wx.SpinCtrl(
            p, min=0, max=10000,
            initial=self._db.get_setting_int("prefs.speech_pause_paragraph", 600),
        )
        self._sp_pause_para.SetName("Pause After Paragraph")

        self._btn_speech_settings = wx.Button(p, label="Open &Speech Settings…")
        self._btn_speech_settings.SetName("Open Speech Settings")
        self._btn_speech_settings.Bind(wx.EVT_BUTTON, self._on_open_speech_settings)

        eng_row = wx.BoxSizer(wx.HORIZONTAL)
        eng_row.Add(self._lbl_speech_engine, 0, wx.ALIGN_CENTER_VERTICAL | wx.RIGHT, 8)
        for rb in self._rb_speech_engine:
            eng_row.Add(rb, 0, wx.ALIGN_CENTER_VERTICAL | wx.RIGHT, 8)

        g = wx.FlexGridSizer(rows=2, cols=2, vgap=8, hgap=8)
        g.Add(self._lbl_pause_sent, 0, wx.ALIGN_CENTER_VERTICAL)
        g.Add(self._sp_pause_sent,  0)
        g.Add(self._lbl_pause_para, 0, wx.ALIGN_CENTER_VERTICAL)
        g.Add(self._sp_pause_para,  0)

        outer = wx.BoxSizer(wx.VERTICAL)
        outer.Add(eng_row,                    0, wx.EXPAND | wx.LEFT | wx.TOP | wx.RIGHT, 12)
        outer.Add(self._chk_read_on_move,     0, wx.LEFT | wx.TOP, 12)
        outer.Add(g,                          0, wx.EXPAND | wx.ALL, 12)
        outer.Add(self._btn_speech_settings,  0, wx.LEFT | wx.RIGHT | wx.BOTTOM, 12)
        p.SetSizer(outer)

    def _build_keyboard_page(self) -> None:
        p = wx.Panel(self._notebook)
        self._page_keyboard = p

        self._lbl_kb_profile = wx.StaticText(p, label="Active keyboard &profile:")
        profiles = self._db.get_keyboard_profiles()
        active   = self._db.get_active_keyboard_profile()
        choices  = [pr["name"] for pr in profiles] if profiles else ["Default"]
        cur_name = active["name"] if active else (choices[0] if choices else "Default")
        self._cb_kb_profile = wx.ComboBox(
            p, value=cur_name, choices=choices, style=wx.CB_READONLY,
        )
        self._cb_kb_profile.SetName("Active Keyboard Profile")
        self._cb_kb_profile.Bind(wx.EVT_COMBOBOX, self._on_kb_profile_changed)

        self._btn_kb_manager = wx.Button(p, label="Open &Keyboard Manager…")
        self._btn_kb_manager.SetName("Open Keyboard Manager")
        self._btn_kb_manager.Bind(wx.EVT_BUTTON, self._on_open_keyboard_manager)

        note = wx.StaticText(
            p,
            label="Use the Keyboard Manager to view and reassign key bindings,\n"
                  "create profiles, and resolve conflicts.",
        )

        profile_row = wx.BoxSizer(wx.HORIZONTAL)
        profile_row.Add(self._lbl_kb_profile, 0, wx.ALIGN_CENTER_VERTICAL | wx.RIGHT, 8)
        profile_row.Add(self._cb_kb_profile,  1, wx.EXPAND)

        outer = wx.BoxSizer(wx.VERTICAL)
        outer.Add(profile_row,          0, wx.EXPAND | wx.ALL, 12)
        outer.Add(self._btn_kb_manager, 0, wx.LEFT | wx.RIGHT | wx.BOTTOM, 12)
        outer.Add(note,                 0, wx.LEFT | wx.RIGHT | wx.BOTTOM, 12)
        p.SetSizer(outer)

    def _build_autocorrect_page(self) -> None:
        p = wx.Panel(self._notebook)
        self._page_autocorrect = p

        self._chk_autocorrect = wx.CheckBox(p, label="&Enable autocorrect")
        self._chk_autocorrect.SetName("Enable Autocorrect")
        self._chk_autocorrect.SetValue(
            self._db.get_setting("prefs.autocorrect_enabled", "1") == "1"
        )

        self._chk_autocorrect_space = wx.CheckBox(
            p, label="Correct on &Space (apply rule when Space is pressed)"
        )
        self._chk_autocorrect_space.SetName("Autocorrect On Space")
        self._chk_autocorrect_space.SetValue(
            self._db.get_setting("prefs.autocorrect_on_space", "1") == "1"
        )

        self._chk_autocorrect_caps = wx.CheckBox(
            p, label="Correct &first letter to upper case after sentence end"
        )
        self._chk_autocorrect_caps.SetName("Autocorrect Sentence Case")
        self._chk_autocorrect_caps.SetValue(
            self._db.get_setting("prefs.autocorrect_sentence_case", "0") == "1"
        )

        self._btn_autocorrect_rules = wx.Button(p, label="Manage &Rules…")
        self._btn_autocorrect_rules.SetName("Manage Autocorrect Rules")
        self._btn_autocorrect_rules.Bind(wx.EVT_BUTTON, self._on_open_autocorrect)

        outer = wx.BoxSizer(wx.VERTICAL)
        outer.Add(self._chk_autocorrect,       0, wx.LEFT | wx.TOP | wx.RIGHT, 12)
        outer.Add(self._chk_autocorrect_space, 0, wx.LEFT | wx.TOP, 12)
        outer.Add(self._chk_autocorrect_caps,  0, wx.LEFT | wx.TOP, 12)
        outer.Add(self._btn_autocorrect_rules, 0, wx.ALL, 12)
        p.SetSizer(outer)

    def _build_ai_page(self) -> None:
        p = wx.Panel(self._notebook)
        self._page_ai = p

        self._chk_ai_enabled = wx.CheckBox(p, label="Enable AI &assistant")
        self._chk_ai_enabled.SetName("Enable AI Assistant")
        self._chk_ai_enabled.SetValue(
            self._db.get_setting("prefs.ai_enabled", "0") == "1"
        )

        self._lbl_ai_provider = wx.StaticText(p, label="AI &provider:")
        providers = ["Anthropic (Claude)", "OpenAI (GPT)", "Ollama (local)"]
        cur_prov = self._db.get_setting("prefs.ai_provider", "Anthropic (Claude)")
        self._cb_ai_provider = wx.ComboBox(
            p, value=cur_prov, choices=providers, style=wx.CB_READONLY,
        )
        self._cb_ai_provider.SetName("AI Provider")

        self._lbl_ai_key = wx.StaticText(p, label="API &key:")
        self._tc_ai_key = wx.TextCtrl(
            p,
            value=self._db.get_setting("prefs.ai_api_key", ""),
            style=wx.TE_PASSWORD,
        )
        self._tc_ai_key.SetName("AI API Key")

        self._lbl_ai_model = wx.StaticText(p, label="&Model name:")
        self._tc_ai_model = wx.TextCtrl(
            p, value=self._db.get_setting("prefs.ai_model", ""),
        )
        self._tc_ai_model.SetName("AI Model Name")

        self._lbl_ai_host = wx.StaticText(p, label="Ollama &host URL:")
        self._tc_ai_host = wx.TextCtrl(
            p, value=self._db.get_setting("prefs.ai_ollama_host", "http://localhost:11434"),
        )
        self._tc_ai_host.SetName("Ollama Host URL")

        g = wx.FlexGridSizer(rows=4, cols=2, vgap=8, hgap=8)
        g.AddGrowableCol(1, 1)
        g.Add(self._lbl_ai_provider, 0, wx.ALIGN_CENTER_VERTICAL)
        g.Add(self._cb_ai_provider,  1, wx.EXPAND)
        g.Add(self._lbl_ai_key,      0, wx.ALIGN_CENTER_VERTICAL)
        g.Add(self._tc_ai_key,       1, wx.EXPAND)
        g.Add(self._lbl_ai_model,    0, wx.ALIGN_CENTER_VERTICAL)
        g.Add(self._tc_ai_model,     1, wx.EXPAND)
        g.Add(self._lbl_ai_host,     0, wx.ALIGN_CENTER_VERTICAL)
        g.Add(self._tc_ai_host,      1, wx.EXPAND)

        outer = wx.BoxSizer(wx.VERTICAL)
        outer.Add(self._chk_ai_enabled, 0, wx.LEFT | wx.TOP | wx.RIGHT, 12)
        outer.Add(g, 0, wx.EXPAND | wx.ALL, 12)
        p.SetSizer(outer)

    def _build_advanced_page(self) -> None:
        p = wx.Panel(self._notebook)
        self._page_advanced = p

        self._lbl_recent = wx.StaticText(p, label="Max &recent files:")
        self._sp_recent = wx.SpinCtrl(
            p, min=1, max=50,
            initial=self._db.get_setting_int("prefs.max_recent_files", 10),
        )
        self._sp_recent.SetName("Max Recent Files")

        self._chk_backup = wx.CheckBox(p, label="Create &backup copy on save (.bak)")
        self._chk_backup.SetName("Backup On Save")
        self._chk_backup.SetValue(
            self._db.get_setting("prefs.backup_on_save", "0") == "1"
        )

        self._chk_confirm_overwrite = wx.CheckBox(
            p, label="&Confirm before overwriting an existing file"
        )
        self._chk_confirm_overwrite.SetName("Confirm Overwrite")
        self._chk_confirm_overwrite.SetValue(
            self._db.get_setting("prefs.confirm_overwrite", "1") == "1"
        )

        self._chk_debug_log = wx.CheckBox(p, label="Enable &debug logging to scan_master.log")
        self._chk_debug_log.SetName("Debug Logging")
        self._chk_debug_log.SetValue(
            self._db.get_setting("prefs.debug_logging", "0") == "1"
        )

        g = wx.FlexGridSizer(rows=1, cols=2, vgap=8, hgap=8)
        g.Add(self._lbl_recent, 0, wx.ALIGN_CENTER_VERTICAL)
        g.Add(self._sp_recent,  0)

        outer = wx.BoxSizer(wx.VERTICAL)
        outer.Add(g,                          0, wx.EXPAND | wx.ALL, 12)
        outer.Add(self._chk_backup,           0, wx.LEFT | wx.BOTTOM, 12)
        outer.Add(self._chk_confirm_overwrite,0, wx.LEFT | wx.BOTTOM, 12)
        outer.Add(self._chk_debug_log,        0, wx.LEFT | wx.BOTTOM, 12)
        p.SetSizer(outer)

    # ------------------------------------------------------------------
    # Language helpers (General page)
    # ------------------------------------------------------------------

    def _get_bcp47_choices(self) -> list[str]:
        """Return BCP-47 tags from the languages table plus a sensible default."""
        try:
            rows = self._db._execute("SELECT bcp47_tag FROM languages ORDER BY bcp47_tag").fetchall()
            tags = [r[0] for r in rows]
            return tags if tags else ["en-US"]
        except Exception:
            return ["en-US"]

    # ------------------------------------------------------------------
    # Languages page helpers
    # ------------------------------------------------------------------

    def _refresh_languages_list(self) -> None:
        self._lc_languages.DeleteAllItems()
        try:
            rows = self._db._execute(
                "SELECT bcp47_tag, display_name, is_installed FROM languages ORDER BY bcp47_tag"
            ).fetchall()
            for r in rows:
                idx = self._lc_languages.Append([r[0], r[1], "Yes" if r[2] else "No"])
                _ = idx
        except Exception:
            pass

    def _on_lang_add(self, _event) -> None:
        dlg = wx.TextEntryDialog(
            self,
            "Enter a BCP-47 language tag and display name separated by a comma\n"
            "(e.g. \"ja-JP, Japanese\"):",
            "Add Language",
        )
        if dlg.ShowModal() != wx.ID_OK:
            dlg.Destroy()
            return
        text = dlg.GetValue().strip()
        dlg.Destroy()
        if not text:
            return
        parts = [p.strip() for p in text.split(",", 1)]
        tag  = parts[0]
        name = parts[1] if len(parts) > 1 else tag
        try:
            self._db._execute(
                "INSERT OR IGNORE INTO languages (bcp47_tag, display_name) VALUES (?, ?)",
                (tag, name),
            )
        except Exception as exc:
            wx.MessageBox(str(exc), "Add Failed", wx.OK | wx.ICON_ERROR, self)
        self._refresh_languages_list()

    def _on_lang_remove(self, _event) -> None:
        idx = self._lc_languages.GetFirstSelected()
        if idx < 0:
            return
        tag = self._lc_languages.GetItemText(idx, 0)
        if wx.MessageBox(
            f"Remove language '{tag}' from the list?\n\n"
            "This does not uninstall Hunspell dictionaries or Tesseract packs.",
            "Remove Language",
            wx.YES_NO | wx.ICON_WARNING, self,
        ) != wx.YES:
            return
        try:
            self._db._execute("DELETE FROM languages WHERE bcp47_tag=?", (tag,))
        except Exception as exc:
            wx.MessageBox(str(exc), "Remove Failed", wx.OK | wx.ICON_ERROR, self)
        self._refresh_languages_list()

    # ------------------------------------------------------------------
    # Spelling page helpers (download / lang changed)
    # ------------------------------------------------------------------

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
        outer = wx.BoxSizer(wx.VERTICAL)
        outer.Add(self._notebook, 1, wx.EXPAND | wx.ALL, 8)
        outer.Add(self.CreateButtonSizer(wx.OK | wx.CANCEL), 0, wx.EXPAND | wx.ALL, 8)
        self.SetSizer(outer)
        outer.SetMinSize(wx.Size(720, 520))

    # ------------------------------------------------------------------
    # Event handlers — new pages
    # ------------------------------------------------------------------

    def _on_open_speech_settings(self, _event) -> None:
        from scan_master.dialogs import SpeechSettingsDialog
        try:
            from scan_master.speech_engine import SAPIEngine
            engine = SAPIEngine(self._db)
        except Exception:
            engine = None
        dlg = SpeechSettingsDialog(self, engine, self._db)
        dlg.ShowModal()
        dlg.Destroy()

    def _on_kb_profile_changed(self, event: wx.CommandEvent) -> None:
        name = self._cb_kb_profile.GetValue()
        try:
            profiles = self._db.get_keyboard_profiles()
            for p in profiles:
                if p["name"] == name:
                    self._db.set_active_keyboard_profile(p["id"])
                    break
        except Exception:
            pass
        event.Skip()

    def _on_open_keyboard_manager(self, _event) -> None:
        try:
            from scan_master.keyboard_manager import KeyboardManager
            from scan_master.dialogs import KeyboardManagerDialog
            km = KeyboardManager(self._db)
            dlg = KeyboardManagerDialog(self, km)
            dlg.ShowModal()
            dlg.Destroy()
            profiles = self._db.get_keyboard_profiles()
            choices  = [p["name"] for p in profiles] if profiles else ["Default"]
            active   = self._db.get_active_keyboard_profile()
            cur_name = active["name"] if active else (choices[0] if choices else "Default")
            self._cb_kb_profile.Set(choices)
            self._cb_kb_profile.SetValue(cur_name)
        except Exception:
            pass

    def _on_open_autocorrect(self, _event) -> None:
        from scan_master.dialogs import AutocorrectDialog
        dlg = AutocorrectDialog(self, self._db)
        dlg.ShowModal()
        dlg.Destroy()

    # ------------------------------------------------------------------
    # OCR tab helpers
    # ------------------------------------------------------------------

    def _refresh_ocr_langs(self) -> None:
        """Populate the OCR language list from installed Tesseract packs."""
        self._lc_ocr_langs.DeleteAllItems()
        try:
            from scan_master.ocr_utils import list_tesseract_langs
            for lang in list_tesseract_langs():
                self._lc_ocr_langs.Append([lang])
        except Exception:
            pass

    @staticmethod
    def _get_tessdata_dir() -> str | None:
        """Return the tessdata directory for the bundled or system Tesseract."""
        try:
            from scan_master.ocr_utils import TESSERACT_BUNDLED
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
        """Write all preference values to the SQLite database."""
        # -- General --
        font = self._fp_font.GetSelectedFont()
        if font.IsOk():
            self._db.set_setting("prefs.default_font",      font.GetFaceName())
            self._db.set_setting("prefs.default_font_size", font.GetPointSize())
        self._db.set_setting("prefs.autosave_interval", self._sp_save.GetValue())
        self._db.set_setting("prefs.default_zoom",      self._sp_zoom.GetValue())
        self._db.set_setting("prefs.default_doc_lang",  self._cb_doc_lang.GetValue().strip())

        # -- Appearance --
        for rb in self._rb_theme:
            if rb.GetValue():
                self._db.set_setting("prefs.theme", rb.GetLabel())
                break
        for rb in self._rb_toolbar:
            if rb.GetValue():
                self._db.set_setting("prefs.toolbar_style", rb.GetLabel())
                break
        self._db.set_setting("prefs.show_statusbar", "1" if self._chk_statusbar.GetValue() else "0")
        self._db.set_setting("prefs.show_sidebar",   "1" if self._chk_sidebar.GetValue()   else "0")

        # -- Spelling --
        self._db.set_setting("prefs.spell_lang",         self._cb_lang.GetValue().strip())
        self._db.set_setting("prefs.spell_as_you_type",  "1" if self._chk_spell_asyoutype.GetValue() else "0")

        # -- Grammar --
        self._db.set_setting("prefs.grammar_enabled", "1" if self._chk_grammar.GetValue() else "0")
        self._db.set_setting("prefs.lt_host",         self._tc_lt_host.GetValue().strip())
        self._db.set_setting("prefs.lt_port",         self._sp_lt_port.GetValue())

        # -- OCR --
        for rb, eng in zip(self._rb_ocr_engine, ["tesseract", "paddleocr"]):
            if rb.GetValue():
                self._db.set_setting("prefs.ocr_engine", eng)
                break
        self._db.set_setting("prefs.ocr_lang", self._tc_ocr_lang.GetValue().strip())

        # -- Speech --
        for rb in self._rb_speech_engine:
            if rb.GetValue():
                self._db.set_setting("prefs.speech_engine", rb.GetLabel())
                break
        self._db.set_setting("prefs.speech_read_on_move",    "1" if self._chk_read_on_move.GetValue() else "0")
        self._db.set_setting("prefs.speech_pause_sentence",  self._sp_pause_sent.GetValue())
        self._db.set_setting("prefs.speech_pause_paragraph", self._sp_pause_para.GetValue())

        # -- Autocorrect --
        self._db.set_setting("prefs.autocorrect_enabled",       "1" if self._chk_autocorrect.GetValue()       else "0")
        self._db.set_setting("prefs.autocorrect_on_space",      "1" if self._chk_autocorrect_space.GetValue() else "0")
        self._db.set_setting("prefs.autocorrect_sentence_case", "1" if self._chk_autocorrect_caps.GetValue()  else "0")

        # -- AI --
        self._db.set_setting("prefs.ai_enabled",      "1" if self._chk_ai_enabled.GetValue() else "0")
        self._db.set_setting("prefs.ai_provider",     self._cb_ai_provider.GetValue())
        self._db.set_setting("prefs.ai_api_key",      self._tc_ai_key.GetValue())
        self._db.set_setting("prefs.ai_model",        self._tc_ai_model.GetValue().strip())
        self._db.set_setting("prefs.ai_ollama_host",  self._tc_ai_host.GetValue().strip())

        # -- Advanced --
        self._db.set_setting("prefs.max_recent_files",  self._sp_recent.GetValue())
        self._db.set_setting("prefs.backup_on_save",    "1" if self._chk_backup.GetValue()             else "0")
        self._db.set_setting("prefs.confirm_overwrite", "1" if self._chk_confirm_overwrite.GetValue()  else "0")
        self._db.set_setting("prefs.debug_logging",     "1" if self._chk_debug_log.GetValue()          else "0")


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
        from scan_master.keyboard_manager import FEATURE_CATEGORIES, FEATURE_LABELS, FEATURE_REGISTRY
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
        from scan_master.keyboard_manager import FEATURE_CATEGORIES, FEATURE_LABELS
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
        from scan_master.keyboard_manager import FEATURE_CATEGORIES, FEATURE_LABELS, FEATURE_REGISTRY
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
        from scan_master.keyboard_manager import KeyboardManager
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
        from scan_master.keyboard_manager import FEATURE_LABELS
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
            from scan_master.keyboard_manager import FEATURE_LABELS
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
        from scan_master.keyboard_manager import FEATURE_REGISTRY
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
    bottom.  Both are stored as plain text on ``ScanMasterDocument`` and are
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

    # Document element names available for per-element speech styling.
    _ELEMENT_NAMES = [
        "Normal", "Heading 1", "Heading 2", "Heading 3",
        "Heading 4", "Heading 5", "Heading 6",
        "Quote", "Code", "Header", "Footer", "Caption",
    ]

    def __init__(self, parent: wx.Window, engine, db=None) -> None:
        super().__init__(
            parent,
            title="Speech Settings",
            style=wx.DEFAULT_DIALOG_STYLE | wx.RESIZE_BORDER,
        )
        self._engine             = engine
        self._db                 = db
        self._selected_idx       = engine.get_current_voice_index()
        self._voices             = engine.enumerate_voices()
        self._current_profile_id: int | None = None  # active DB profile row id

        # Gather WinRT (OneCore) voices — empty list if winrt not installed
        self._winrt_voices: list = []
        try:
            from scan_master.speech_engine import WindowsTTSEngine
            winrt_eng = WindowsTTSEngine()
            if winrt_eng.initialize():
                self._winrt_voices = winrt_eng.list_voices()
        except Exception:
            pass

        self._init_controls()
        self._layout()
        self._populate_tree()
        self._load_profiles()
        self.Fit()
        self.SetMinSize(wx.Size(660, 520))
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

        # ---- Document Elements tab -----------------------------------
        self._elem_page = wx.Panel(self._notebook)

        self._lbl_elem_pick = wx.StaticText(self._elem_page, label="&Element:")
        self._cb_elem       = wx.Choice(self._elem_page, choices=self._ELEMENT_NAMES)
        self._cb_elem.SetName("Document Element")
        self._cb_elem.SetSelection(0)
        self._cb_elem.Bind(wx.EVT_CHOICE, self._on_elem_pick_changed)

        self._lbl_elem_voice = wx.StaticText(self._elem_page, label="&Voice:")
        voice_names = ["(use profile default)"] + [v["name"] for v in self._voices]
        self._cb_elem_voice  = wx.Choice(self._elem_page, choices=voice_names)
        self._cb_elem_voice.SetName("Element Voice")
        self._cb_elem_voice.SetSelection(0)

        self._lbl_elem_rate    = wx.StaticText(self._elem_page, label="&Rate:")
        self._sl_elem_rate     = wx.Slider(
            self._elem_page, minValue=-10, maxValue=10, value=0,
            style=wx.SL_HORIZONTAL | wx.SL_AUTOTICKS,
        )
        self._sl_elem_rate.SetName("Element Rate")
        self._sl_elem_rate.Bind(wx.EVT_SLIDER, self._on_elem_rate_changed)
        self._lbl_elem_rate_val = wx.StaticText(self._elem_page, label="0",
                                                style=wx.ST_NO_AUTORESIZE)
        self._lbl_elem_rate_val.SetMinSize(wx.Size(30, -1))

        self._lbl_elem_vol    = wx.StaticText(self._elem_page, label="V&olume:")
        self._sl_elem_vol     = wx.Slider(
            self._elem_page, minValue=0, maxValue=100, value=100,
            style=wx.SL_HORIZONTAL | wx.SL_AUTOTICKS,
        )
        self._sl_elem_vol.SetName("Element Volume")
        self._sl_elem_vol.Bind(wx.EVT_SLIDER, self._on_elem_vol_changed)
        self._lbl_elem_vol_val = wx.StaticText(self._elem_page, label="100",
                                               style=wx.ST_NO_AUTORESIZE)
        self._lbl_elem_vol_val.SetMinSize(wx.Size(30, -1))

        self._lbl_elem_pitch    = wx.StaticText(self._elem_page, label="&Pitch (st):")
        self._sl_elem_pitch     = wx.Slider(
            self._elem_page, minValue=-10, maxValue=10, value=0,
            style=wx.SL_HORIZONTAL | wx.SL_AUTOTICKS,
        )
        self._sl_elem_pitch.SetName("Element Pitch")
        self._sl_elem_pitch.Bind(wx.EVT_SLIDER, self._on_elem_pitch_changed)
        self._lbl_elem_pitch_val = wx.StaticText(self._elem_page, label="0",
                                                 style=wx.ST_NO_AUTORESIZE)
        self._lbl_elem_pitch_val.SetMinSize(wx.Size(30, -1))

        self._btn_elem_save    = wx.Button(self._elem_page, label="&Save Element Style")
        self._btn_elem_reset   = wx.Button(self._elem_page, label="&Reset to Profile Default")
        self._btn_elem_delete  = wx.Button(self._elem_page, label="&Delete Style")
        self._btn_elem_save.Bind(wx.EVT_BUTTON,   self._on_elem_save)
        self._btn_elem_reset.Bind(wx.EVT_BUTTON,  self._on_elem_reset)
        self._btn_elem_delete.Bind(wx.EVT_BUTTON, self._on_elem_delete)

        self._lst_elem = wx.ListCtrl(
            self._elem_page,
            style=wx.LC_REPORT | wx.LC_SINGLE_SEL | wx.BORDER_SIMPLE,
        )
        self._lst_elem.SetName("Configured Element Styles")
        self._lst_elem.InsertColumn(0, "Element", width=130)
        self._lst_elem.InsertColumn(1, "Voice",   width=200)
        self._lst_elem.InsertColumn(2, "Rate",    width=55)
        self._lst_elem.InsertColumn(3, "Volume",  width=60)
        self._lst_elem.InsertColumn(4, "Pitch",   width=55)
        self._lst_elem.Bind(wx.EVT_LIST_ITEM_SELECTED, self._on_elem_list_selected)

        self._notebook.AddPage(self._elem_page, "Document &Elements")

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

        # Document Elements page
        elem_grid = wx.FlexGridSizer(rows=0, cols=2, vgap=6, hgap=8)
        elem_grid.AddGrowableCol(1)

        elem_grid.Add(self._lbl_elem_pick, 0, wx.ALIGN_CENTER_VERTICAL)
        elem_grid.Add(self._cb_elem,       1, wx.EXPAND)

        elem_grid.Add(self._lbl_elem_voice, 0, wx.ALIGN_CENTER_VERTICAL)
        elem_grid.Add(self._cb_elem_voice,  1, wx.EXPAND)

        def _make_slider_row(sl, val_lbl):
            row = wx.BoxSizer(wx.HORIZONTAL)
            row.Add(sl,      1, wx.EXPAND)
            row.Add(val_lbl, 0, wx.ALIGN_CENTER_VERTICAL | wx.LEFT, 6)
            return row

        elem_grid.Add(self._lbl_elem_rate, 0, wx.ALIGN_CENTER_VERTICAL)
        elem_grid.Add(_make_slider_row(self._sl_elem_rate,
                                       self._lbl_elem_rate_val), 1, wx.EXPAND)

        elem_grid.Add(self._lbl_elem_vol, 0, wx.ALIGN_CENTER_VERTICAL)
        elem_grid.Add(_make_slider_row(self._sl_elem_vol,
                                       self._lbl_elem_vol_val), 1, wx.EXPAND)

        elem_grid.Add(self._lbl_elem_pitch, 0, wx.ALIGN_CENTER_VERTICAL)
        elem_grid.Add(_make_slider_row(self._sl_elem_pitch,
                                       self._lbl_elem_pitch_val), 1, wx.EXPAND)

        elem_btn_row = wx.BoxSizer(wx.HORIZONTAL)
        elem_btn_row.Add(self._btn_elem_save,   0, wx.RIGHT, 6)
        elem_btn_row.Add(self._btn_elem_reset,  0, wx.RIGHT, 6)
        elem_btn_row.Add(self._btn_elem_delete, 0)

        elem_sizer = wx.BoxSizer(wx.VERTICAL)
        elem_sizer.Add(elem_grid,     0, wx.EXPAND | wx.ALL, 8)
        elem_sizer.Add(elem_btn_row,  0, wx.LEFT | wx.RIGHT | wx.BOTTOM, 8)
        elem_sizer.Add(wx.StaticLine(self._elem_page), 0,
                       wx.EXPAND | wx.LEFT | wx.RIGHT, 8)
        elem_sizer.Add(
            wx.StaticText(self._elem_page, label="Configured elements:"),
            0, wx.LEFT | wx.TOP, 8,
        )
        elem_sizer.Add(self._lst_elem, 1,
                       wx.EXPAND | wx.LEFT | wx.RIGHT | wx.BOTTOM, 8)
        self._elem_page.SetSizer(elem_sizer)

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
        self._engine.speak("Testing speech output. Hello from Scan Master.")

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
    # Document Elements tab events
    # ------------------------------------------------------------------

    def _refresh_elem_list(self) -> None:
        """Reload the configured-elements ListCtrl from the database."""
        self._lst_elem.DeleteAllItems()
        if self._db is None or self._current_profile_id is None:
            return
        try:
            styles = self._db.get_element_speech_styles(self._current_profile_id)
        except Exception:
            return
        for s in styles:
            voice_disp = s.get("voice_id") or "(profile default)"
            row = self._lst_elem.InsertItem(
                self._lst_elem.GetItemCount(), s["element"]
            )
            self._lst_elem.SetItem(row, 1, voice_disp)
            self._lst_elem.SetItem(row, 2, f"{s['rate']:+d}")
            self._lst_elem.SetItem(row, 3, str(s["volume"]))
            self._lst_elem.SetItem(row, 4, f"{s['pitch']:+d}")
            self._lst_elem.SetItemData(row, s["id"])

    def _load_elem_controls_for_element(self, element: str) -> None:
        """Populate Element tab controls from DB (or defaults) for *element*."""
        if self._db is None or self._current_profile_id is None:
            return
        try:
            style = self._db.get_element_speech_style(
                self._current_profile_id, element
            )
        except Exception:
            style = None

        if style:
            # Voice choice: find by name in the list
            voice_names = ["(use profile default)"] + [v["name"] for v in self._voices]
            try:
                vi = voice_names.index(style.get("voice_id", ""))
            except ValueError:
                vi = 0
            self._cb_elem_voice.SetSelection(vi)
            self._sl_elem_rate.SetValue(style.get("rate", 0))
            self._lbl_elem_rate_val.SetLabel(f"{style.get('rate', 0):+d}")
            self._sl_elem_vol.SetValue(style.get("volume", 100))
            self._lbl_elem_vol_val.SetLabel(str(style.get("volume", 100)))
            self._sl_elem_pitch.SetValue(style.get("pitch", 0))
            self._lbl_elem_pitch_val.SetLabel(f"{style.get('pitch', 0):+d}")
        else:
            self._cb_elem_voice.SetSelection(0)
            self._sl_elem_rate.SetValue(0)
            self._lbl_elem_rate_val.SetLabel("0")
            self._sl_elem_vol.SetValue(100)
            self._lbl_elem_vol_val.SetLabel("100")
            self._sl_elem_pitch.SetValue(0)
            self._lbl_elem_pitch_val.SetLabel("0")

    def _on_elem_pick_changed(self, _event: wx.CommandEvent) -> None:
        element = self._cb_elem.GetStringSelection()
        if element:
            self._load_elem_controls_for_element(element)

    def _on_elem_rate_changed(self, _event: wx.CommandEvent) -> None:
        self._lbl_elem_rate_val.SetLabel(f"{self._sl_elem_rate.GetValue():+d}")

    def _on_elem_vol_changed(self, _event: wx.CommandEvent) -> None:
        self._lbl_elem_vol_val.SetLabel(str(self._sl_elem_vol.GetValue()))

    def _on_elem_pitch_changed(self, _event: wx.CommandEvent) -> None:
        self._lbl_elem_pitch_val.SetLabel(f"{self._sl_elem_pitch.GetValue():+d}")

    def _on_elem_list_selected(self, event: wx.ListEvent) -> None:
        """When the user clicks a row in the configured-elements list, load it
        into the editing controls above."""
        element = self._lst_elem.GetItemText(event.GetIndex(), 0)
        idx = self._cb_elem.FindString(element)
        if idx != wx.NOT_FOUND:
            self._cb_elem.SetSelection(idx)
        self._load_elem_controls_for_element(element)

    def _on_elem_save(self, _event: wx.CommandEvent) -> None:
        if self._db is None:
            wx.MessageBox("Save a speech profile first.", "Save Element Style",
                          wx.OK | wx.ICON_INFORMATION, self)
            return
        if self._current_profile_id is None:
            # Auto-save current profile settings first
            self._on_save_profile(None)
            if self._current_profile_id is None:
                return
        element = self._cb_elem.GetStringSelection()
        if not element:
            return
        # Voice: index 0 = "(use profile default)" → empty string
        vi = self._cb_elem_voice.GetSelection()
        voice_id = (
            "" if vi <= 0 or vi >= self._cb_elem_voice.GetCount()
            else self._cb_elem_voice.GetString(vi)
        )
        rate   = self._sl_elem_rate.GetValue()
        volume = self._sl_elem_vol.GetValue()
        pitch  = self._sl_elem_pitch.GetValue()
        try:
            self._db.upsert_element_speech_style(
                self._current_profile_id, element, voice_id, rate, volume, pitch
            )
        except Exception as exc:
            wx.MessageBox(str(exc), "Save Element Style",
                          wx.OK | wx.ICON_ERROR, self)
            return
        self._refresh_elem_list()

    def _on_elem_reset(self, _event: wx.CommandEvent) -> None:
        """Reset controls to profile defaults (no DB write)."""
        self._cb_elem_voice.SetSelection(0)
        self._sl_elem_rate.SetValue(0)
        self._lbl_elem_rate_val.SetLabel("0")
        self._sl_elem_vol.SetValue(100)
        self._lbl_elem_vol_val.SetLabel("100")
        self._sl_elem_pitch.SetValue(0)
        self._lbl_elem_pitch_val.SetLabel("0")

    def _on_elem_delete(self, _event: wx.CommandEvent) -> None:
        if self._db is None or self._current_profile_id is None:
            return
        element = self._cb_elem.GetStringSelection()
        if not element:
            return
        if wx.MessageBox(
            f'Delete element style for "{element}"?',
            "Delete Element Style", wx.YES_NO | wx.ICON_QUESTION, self,
        ) != wx.YES:
            return
        try:
            self._db.delete_element_speech_style_for_element(
                self._current_profile_id, element
            )
        except Exception as exc:
            wx.MessageBox(str(exc), "Delete Element Style",
                          wx.OK | wx.ICON_ERROR, self)
            return
        self._on_elem_reset(None)
        self._refresh_elem_list()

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
                self._current_profile_id = active.get("id")
                self._refresh_elem_list()
                # Load element controls for the currently-selected element
                element = self._cb_elem.GetStringSelection()
                if element:
                    self._load_elem_controls_for_element(element)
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
                    # Track profile ID for element styles
                    self._current_profile_id = p.get("id")
                    self._refresh_elem_list()
                    element = self._cb_elem.GetStringSelection()
                    if element:
                        self._load_elem_controls_for_element(element)
                    break
        except Exception:
            pass

    def _on_save_profile(self, _event) -> None:
        if self._db is None:
            return
        name = self._txt_prof_name.GetValue().strip()
        if not name:
            if _event is not None:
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
            # Retrieve the ID of the upserted profile
            for p in self._db.get_speech_profiles():
                if p["name"] == name:
                    self._current_profile_id = p.get("id")
                    break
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
        self._tree_item_map: dict = {}   # voice_id → TreeItemId (str keys for names)

        # ---- SAPI5 branch -----------------------------------------------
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
            self._tree.AppendItem(engine_item, "(no SAPI5 voices installed)")

        # ---- Windows TTS (WinRT / OneCore) branch -----------------------
        if self._winrt_voices:
            winrt_item = self._tree.AppendItem(root, "Windows TTS (OneCore)")

            # Group by language
            winrt_by_lang: dict[str, list] = {}
            for vi in self._winrt_voices:
                winrt_by_lang.setdefault(vi.lang, []).append(vi)

            for lang_bcp47 in sorted(winrt_by_lang.keys()):
                lang_item = self._tree.AppendItem(
                    winrt_item, _bcp47_display(lang_bcp47)
                )
                for vi in winrt_by_lang[lang_bcp47]:
                    label = vi.name
                    if vi.is_neural:
                        label += " ★"   # star indicates neural/online voice
                    voice_item = self._tree.AppendItem(lang_item, label)
                    # Store voice name as item data (string key in tree_item_map)
                    self._tree.SetItemData(voice_item, vi.name)
                    self._tree_item_map[vi.name] = voice_item
                self._tree.Expand(lang_item)
            self._tree.Expand(winrt_item)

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
            from scan_master.ocr_utils import list_tesseract_langs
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
        from scan_master.scan_utils import list_wia_devices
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
        from scan_master.scan_utils import scan_page_wia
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
                from scan_master.ocr_utils import ocr_image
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
        from scan_master.scan_utils import scan_pages_adf_wia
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
                    from scan_master.ocr_utils import ocr_image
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
        from scan_master.scan_utils import test_wia_connection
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
        from scan_master.scan_utils import list_cameras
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
        from scan_master.scan_utils import open_camera_capture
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
        from scan_master.scan_utils import read_camera_frame_as_bitmap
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
        from scan_master.scan_utils import read_camera_frame_as_bitmap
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
                from scan_master.ocr_utils import ocr_image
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
            from scan_master.ocr_utils import list_tesseract_langs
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
# PageRangeDialog — minimal From / To dialog used by Edit > Selection > Page Range
# ---------------------------------------------------------------------------

class PageRangeDialog(wx.Dialog):
    """Minimal dialog for specifying a contiguous page range (From / To)."""

    def __init__(self, parent: wx.Window, page_count: int,
                 current_page: int = 1) -> None:
        super().__init__(parent, title="Select Page Range",
                         style=wx.DEFAULT_DIALOG_STYLE)
        self._page_count = page_count

        sizer = wx.BoxSizer(wx.VERTICAL)
        grid  = wx.FlexGridSizer(rows=2, cols=2, vgap=6, hgap=8)

        grid.Add(wx.StaticText(self, label="From page:"),
                 flag=wx.ALIGN_CENTER_VERTICAL)
        self._sp_from = wx.SpinCtrl(self, min=1, max=page_count,
                                    initial=current_page)
        self._sp_from.SetName("From page")
        grid.Add(self._sp_from)

        grid.Add(wx.StaticText(self, label="To page:"),
                 flag=wx.ALIGN_CENTER_VERTICAL)
        self._sp_to = wx.SpinCtrl(self, min=1, max=page_count,
                                  initial=page_count)
        self._sp_to.SetName("To page")
        grid.Add(self._sp_to)

        sizer.Add(grid, flag=wx.ALL, border=12)
        sizer.Add(self.CreateButtonSizer(wx.OK | wx.CANCEL),
                  flag=wx.ALL | wx.EXPAND, border=8)
        self.SetSizerAndFit(sizer)
        self.Centre()

        self._sp_from.Bind(wx.EVT_SPINCTRL, self._clamp)
        self._sp_to.Bind(wx.EVT_SPINCTRL,   self._clamp)
        self._sp_from.Bind(wx.EVT_TEXT,      self._clamp)
        self._sp_to.Bind(wx.EVT_TEXT,        self._clamp)

    # ------------------------------------------------------------------

    def _clamp(self, _event=None) -> None:
        """Ensure From ≤ To whenever either spinner changes."""
        lo = self._sp_from.GetValue()
        hi = self._sp_to.GetValue()
        if lo > hi:
            # Raise To to match From (From takes priority)
            self._sp_to.SetValue(lo)

    def get_range(self) -> tuple[int, int]:
        """Return ``(from_0based, to_0based_inclusive)``."""
        return self._sp_from.GetValue() - 1, self._sp_to.GetValue() - 1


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
        The :class:`~scan_master.document.ScanMasterDocument` to derive page count from.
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
        The ``ScanMasterDocument`` to operate on.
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
            from scan_master.ocr_utils import list_tesseract_langs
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
                from scan_master.ocr_utils import list_windows_ocr_langs
                langs = list_windows_ocr_langs() or ["en-US"]
            except Exception:
                langs = ["en-US"]
        else:
            try:
                from scan_master.ocr_utils import list_tesseract_langs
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
        from scan_master.ocr_utils import preprocess_for_ocr, ocr_image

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


# =============================================================================
# GoToLineDialog
# =============================================================================

class GoToLineDialog(wx.Dialog):
    """Enter a line number to jump to in the editor."""

    def __init__(self, parent: wx.Window,
                 current_line: int, total_lines: int) -> None:
        super().__init__(parent, title="Go to Line",
                         style=wx.DEFAULT_DIALOG_STYLE)
        sizer = wx.BoxSizer(wx.VERTICAL)

        lbl = wx.StaticText(
            self,
            label=f"Line number (1–{total_lines}):",
        )
        sizer.Add(lbl, 0, wx.ALL, 8)

        self._spin = wx.SpinCtrl(
            self, min=1, max=max(1, total_lines),
            initial=max(1, min(current_line, total_lines)),
        )
        sizer.Add(self._spin, 0, wx.EXPAND | wx.LEFT | wx.RIGHT | wx.BOTTOM, 8)

        info = wx.StaticText(
            self,
            label=f"Current line: {current_line} of {total_lines}",
        )
        info.SetForegroundColour(wx.SystemSettings.GetColour(wx.SYS_COLOUR_GRAYTEXT))
        sizer.Add(info, 0, wx.LEFT | wx.RIGHT | wx.BOTTOM, 8)

        sizer.Add(self.CreateButtonSizer(wx.OK | wx.CANCEL),
                  0, wx.ALL, 8)
        self.SetSizerAndFit(sizer)
        self._spin.SetFocus()
        self._spin.SetSelection(-1, -1)

    def get_line(self) -> int:
        return self._spin.GetValue()


# =============================================================================
# SortDialog
# =============================================================================

class SortDialog(wx.Dialog):
    """Configure sort direction and type for the selected lines."""

    def __init__(self, parent: wx.Window) -> None:
        super().__init__(parent, title="Sort Lines",
                         style=wx.DEFAULT_DIALOG_STYLE)
        sizer = wx.BoxSizer(wx.VERTICAL)

        dir_box = wx.StaticBox(self, label="Direction")
        dir_sizer = wx.StaticBoxSizer(dir_box, wx.VERTICAL)
        self._rb_asc  = wx.RadioButton(self, label="&Ascending",  style=wx.RB_GROUP)
        self._rb_desc = wx.RadioButton(self, label="&Descending")
        self._rb_asc.SetValue(True)
        dir_sizer.Add(self._rb_asc,  0, wx.ALL, 4)
        dir_sizer.Add(self._rb_desc, 0, wx.ALL, 4)
        sizer.Add(dir_sizer, 0, wx.EXPAND | wx.ALL, 8)

        type_box = wx.StaticBox(self, label="Sort type")
        type_sizer = wx.StaticBoxSizer(type_box, wx.VERTICAL)
        self._rb_alpha = wx.RadioButton(self, label="A&lphabetical", style=wx.RB_GROUP)
        self._rb_num   = wx.RadioButton(self, label="&Numeric")
        self._rb_alpha.SetValue(True)
        type_sizer.Add(self._rb_alpha, 0, wx.ALL, 4)
        type_sizer.Add(self._rb_num,   0, wx.ALL, 4)
        sizer.Add(type_sizer, 0, wx.EXPAND | wx.LEFT | wx.RIGHT | wx.BOTTOM, 8)

        sizer.Add(self.CreateButtonSizer(wx.OK | wx.CANCEL),
                  0, wx.ALL, 8)
        self.SetSizerAndFit(sizer)

    def get_direction(self) -> str:
        return "asc" if self._rb_asc.GetValue() else "desc"

    def get_type(self) -> str:
        return "alpha" if self._rb_alpha.GetValue() else "numeric"


# =============================================================================
# PasteSpecialDialog
# =============================================================================

class PasteSpecialDialog(wx.Dialog):
    """Choose which clipboard format to paste."""

    _FORMATS = [
        ("Plain Text",          "text"),
        ("Rich Text (RTF)",     "rtf"),
        ("Bitmap / Image",      "bitmap"),
    ]

    def __init__(self, parent: wx.Window) -> None:
        super().__init__(parent, title="Paste Special",
                         style=wx.DEFAULT_DIALOG_STYLE)
        sizer = wx.BoxSizer(wx.VERTICAL)

        lbl = wx.StaticText(self, label="Select the format to paste:")
        sizer.Add(lbl, 0, wx.ALL, 8)

        self._list = wx.ListBox(
            self,
            choices=[f[0] for f in self._FORMATS],
            style=wx.LB_SINGLE,
        )
        # Filter to formats currently available on the clipboard
        if wx.TheClipboard.Open():
            available = []
            for name, key in self._FORMATS:
                if key == "text" and wx.TheClipboard.IsSupported(
                        wx.DataFormat(wx.DF_UNICODETEXT)):
                    available.append(name)
                elif key == "rtf" and wx.TheClipboard.IsSupported(
                        wx.DataFormat("Rich Text Format")):
                    available.append(name)
                elif key == "bitmap" and wx.TheClipboard.IsSupported(
                        wx.DataFormat(wx.DF_BITMAP)):
                    available.append(name)
            wx.TheClipboard.Close()
            if available:
                self._list.Set(available)
                self._list.SetSelection(0)
        else:
            self._list.SetSelection(0)

        sizer.Add(self._list, 1, wx.EXPAND | wx.LEFT | wx.RIGHT, 8)
        sizer.Add(self.CreateButtonSizer(wx.OK | wx.CANCEL),
                  0, wx.ALL, 8)
        self.SetSizer(sizer)
        self.SetSize(320, 240)
        self.Layout()

    def get_selected_format(self) -> str | None:
        """Return the format key: ``"text"``, ``"rtf"``, or ``"bitmap"``."""
        idx = self._list.GetSelection()
        if idx == wx.NOT_FOUND:
            return None
        label = self._list.GetString(idx)
        for name, key in self._FORMATS:
            if name == label:
                return key
        return None


# =============================================================================
# BookmarkListDialog
# =============================================================================

class BookmarkListDialog(wx.Dialog):
    """List, navigate to, and delete bookmarks for the current document."""

    def __init__(self, parent: wx.Window,
                 bookmarks: list[dict]) -> None:
        super().__init__(parent, title="Bookmarks",
                         style=wx.DEFAULT_DIALOG_STYLE | wx.RESIZE_BORDER)
        self._bookmarks = bookmarks
        self._selected_id: int | None = None
        self._navigate_to: tuple[int, int] | None = None  # (page_idx, char_pos)

        sizer = wx.BoxSizer(wx.VERTICAL)

        self._list = wx.ListCtrl(
            self,
            style=wx.LC_REPORT | wx.LC_SINGLE_SEL | wx.LC_HRULES,
        )
        self._list.InsertColumn(0, "Name",  width=200)
        self._list.InsertColumn(1, "Page",  width=60)
        for bm in bookmarks:
            idx = self._list.InsertItem(self._list.GetItemCount(), bm["name"])
            self._list.SetItem(idx, 1, str(bm["page_idx"] + 1))
            self._list.SetItemData(idx, bm["id"])
        sizer.Add(self._list, 1, wx.EXPAND | wx.ALL, 8)

        btn_sizer = wx.BoxSizer(wx.HORIZONTAL)
        self._btn_goto   = wx.Button(self, label="&Go To")
        self._btn_delete = wx.Button(self, label="&Delete")
        btn_close        = wx.Button(self, wx.ID_CLOSE, label="&Close")
        btn_sizer.Add(self._btn_goto,   0, wx.RIGHT, 4)
        btn_sizer.Add(self._btn_delete, 0, wx.RIGHT, 4)
        btn_sizer.AddStretchSpacer()
        btn_sizer.Add(btn_close, 0)
        sizer.Add(btn_sizer, 0, wx.EXPAND | wx.LEFT | wx.RIGHT | wx.BOTTOM, 8)

        self.SetSizer(sizer)
        self.SetSize(360, 300)
        self.Layout()

        self._btn_goto.Bind(wx.EVT_BUTTON, self._on_goto)
        self._btn_delete.Bind(wx.EVT_BUTTON, self._on_delete)
        btn_close.Bind(wx.EVT_BUTTON, lambda _e: self.Close())
        self._list.Bind(wx.EVT_LIST_ITEM_ACTIVATED, self._on_goto)

        self._update_buttons()

    def _update_buttons(self) -> None:
        has = self._list.GetSelectedItemCount() > 0
        self._btn_goto.Enable(has)
        self._btn_delete.Enable(has)

    def _on_goto(self, _event) -> None:
        idx = self._list.GetFirstSelected()
        if idx == wx.NOT_FOUND:
            return
        bm_id = self._list.GetItemData(idx)
        for bm in self._bookmarks:
            if bm["id"] == bm_id:
                self._navigate_to = (bm["page_idx"], bm["char_pos"])
                self._selected_id = bm_id
                break
        self.EndModal(wx.ID_OK)

    def _on_delete(self, _event) -> None:
        idx = self._list.GetFirstSelected()
        if idx == wx.NOT_FOUND:
            return
        bm_id = self._list.GetItemData(idx)
        self._selected_id = bm_id
        self.EndModal(wx.ID_DELETE)

    def get_navigate_to(self) -> tuple[int, int] | None:
        """Return (page_idx, char_pos) of the bookmark to go to, or None."""
        return self._navigate_to

    def get_delete_id(self) -> int | None:
        """Return the ID of the bookmark to delete, or None."""
        return self._selected_id if self.GetReturnCode() == wx.ID_DELETE else None


# =============================================================================
# AnnotationDialog  (insert / edit a document note / annotation)
# =============================================================================

class AnnotationDialog(wx.Dialog):
    """Enter or edit a document annotation (title + content)."""

    def __init__(self, parent: wx.Window,
                 title: str = "", content: str = "",
                 dialog_title: str = "Insert Note") -> None:
        super().__init__(parent, title=dialog_title,
                         style=wx.DEFAULT_DIALOG_STYLE | wx.RESIZE_BORDER)
        sizer = wx.BoxSizer(wx.VERTICAL)

        sizer.Add(wx.StaticText(self, label="&Title:"), 0, wx.ALL, 8)
        self._title_ctrl = wx.TextCtrl(self, value=title)
        sizer.Add(self._title_ctrl, 0, wx.EXPAND | wx.LEFT | wx.RIGHT, 8)

        sizer.Add(wx.StaticText(self, label="&Content:"), 0,
                  wx.LEFT | wx.TOP, 8)
        self._content_ctrl = wx.TextCtrl(
            self, value=content,
            style=wx.TE_MULTILINE | wx.TE_RICH2,
        )
        sizer.Add(self._content_ctrl, 1, wx.EXPAND | wx.ALL, 8)

        sizer.Add(self.CreateButtonSizer(wx.OK | wx.CANCEL),
                  0, wx.ALL, 8)
        self.SetSizer(sizer)
        self.SetSize(400, 280)
        self.Layout()
        self._title_ctrl.SetFocus()

    def get_title(self) -> str:
        return self._title_ctrl.GetValue().strip()

    def get_content(self) -> str:
        return self._content_ctrl.GetValue().strip()


# =============================================================================
# AnnotationsListDialog  (manage document notes)
# =============================================================================

class AnnotationsListDialog(wx.Dialog):
    """View, navigate, modify, and delete document annotations (notes)."""

    def __init__(self, parent: wx.Window, notes: list[dict]) -> None:
        super().__init__(parent, title="Document Notes",
                         style=wx.DEFAULT_DIALOG_STYLE | wx.RESIZE_BORDER)
        self._notes = notes
        self._navigate_to: tuple[int, int] | None = None
        self._delete_id: int | None = None
        self._modify_note: dict | None = None

        sizer = wx.BoxSizer(wx.VERTICAL)

        self._list = wx.ListCtrl(
            self,
            style=wx.LC_REPORT | wx.LC_SINGLE_SEL | wx.LC_HRULES,
        )
        self._list.InsertColumn(0, "Title",   width=180)
        self._list.InsertColumn(1, "Page",    width=55)
        self._list.InsertColumn(2, "Preview", width=200)
        for note in notes:
            preview = note["content"][:60].replace("\n", " ")
            i = self._list.InsertItem(
                self._list.GetItemCount(), note["title"] or "(untitled)")
            self._list.SetItem(i, 1, str(note["page_idx"] + 1))
            self._list.SetItem(i, 2, preview)
            self._list.SetItemData(i, note["id"])
        sizer.Add(self._list, 1, wx.EXPAND | wx.ALL, 8)

        btn_sizer = wx.BoxSizer(wx.HORIZONTAL)
        self._btn_goto   = wx.Button(self, label="&Go To")
        self._btn_modify = wx.Button(self, label="&Modify")
        self._btn_delete = wx.Button(self, label="&Delete")
        btn_close        = wx.Button(self, wx.ID_CLOSE, label="&Close")
        for b in (self._btn_goto, self._btn_modify, self._btn_delete):
            btn_sizer.Add(b, 0, wx.RIGHT, 4)
        btn_sizer.AddStretchSpacer()
        btn_sizer.Add(btn_close, 0)
        sizer.Add(btn_sizer, 0, wx.EXPAND | wx.LEFT | wx.RIGHT | wx.BOTTOM, 8)

        self.SetSizer(sizer)
        self.SetSize(480, 340)
        self.Layout()

        self._btn_goto.Bind(wx.EVT_BUTTON, self._on_goto)
        self._btn_modify.Bind(wx.EVT_BUTTON, self._on_modify)
        self._btn_delete.Bind(wx.EVT_BUTTON, self._on_delete)
        btn_close.Bind(wx.EVT_BUTTON, lambda _e: self.Close())
        self._list.Bind(wx.EVT_LIST_ITEM_ACTIVATED, self._on_goto)
        self._list.Bind(wx.EVT_LIST_ITEM_SELECTED,
                        lambda _e: self._update_buttons())

        self._update_buttons()

    def _update_buttons(self) -> None:
        has = self._list.GetSelectedItemCount() > 0
        for b in (self._btn_goto, self._btn_modify, self._btn_delete):
            b.Enable(has)

    def _get_selected_note(self) -> dict | None:
        idx = self._list.GetFirstSelected()
        if idx == wx.NOT_FOUND:
            return None
        note_id = self._list.GetItemData(idx)
        for n in self._notes:
            if n["id"] == note_id:
                return n
        return None

    def _on_goto(self, _event) -> None:
        note = self._get_selected_note()
        if note:
            self._navigate_to = (note["page_idx"], note["char_pos"])
            self.EndModal(wx.ID_OK)

    def _on_modify(self, _event) -> None:
        note = self._get_selected_note()
        if not note:
            return
        self._modify_note = note
        self.EndModal(wx.ID_EDIT)

    def _on_delete(self, _event) -> None:
        note = self._get_selected_note()
        if not note:
            return
        self._delete_id = note["id"]
        self.EndModal(wx.ID_DELETE)

    def get_navigate_to(self) -> tuple[int, int] | None:
        return self._navigate_to

    def get_modify_note(self) -> dict | None:
        return self._modify_note if self.GetReturnCode() == wx.ID_EDIT else None

    def get_delete_id(self) -> int | None:
        return self._delete_id if self.GetReturnCode() == wx.ID_DELETE else None


# =============================================================================
# DateTimeDialog
# =============================================================================

class DateTimeDialog(wx.Dialog):
    """Insert a formatted date, time, or date+time string."""

    _FORMATS = [
        # Date only
        ("Short date (2026-05-23)",              "%Y-%m-%d"),
        ("Day / month / year (23/05/2026)",      "%d/%m/%Y"),
        ("US date (05/23/2026)",                 "%m/%d/%Y"),
        ("Long date (23 May 2026)",              "%d %B %Y"),
        ("Full date (Saturday, 23 May 2026)",    "%A, %d %B %Y"),
        # Time only
        ("12-hour time (08:30 PM)",              "%I:%M %p"),
        ("24-hour time (20:30)",                 "%H:%M"),
        ("Time with seconds (20:30:45)",         "%H:%M:%S"),
        # Date + Time
        ("ISO 8601 (2026-05-23T20:30:45)",       "%Y-%m-%dT%H:%M:%S"),
        ("Full date and time",                   "%A, %d %B %Y %H:%M"),
        ("RFC 2822",                             "%a, %d %b %Y %H:%M:%S %z"),
    ]

    def __init__(self, parent: wx.Window) -> None:
        super().__init__(parent, title="Insert Date and Time",
                         style=wx.DEFAULT_DIALOG_STYLE | wx.RESIZE_BORDER)
        sizer = wx.BoxSizer(wx.VERTICAL)

        # Format list
        sizer.Add(wx.StaticText(self, label="Date / time &format:"),
                  0, wx.ALL, 8)
        self._list = wx.ListBox(
            self,
            choices=[f[0] for f in self._FORMATS],
            style=wx.LB_SINGLE,
        )
        self._list.SetSelection(0)
        sizer.Add(self._list, 1, wx.EXPAND | wx.LEFT | wx.RIGHT, 8)

        # Preview
        sizer.Add(wx.StaticText(self, label="&Preview:"), 0,
                  wx.LEFT | wx.TOP, 8)
        self._preview = wx.StaticText(self, label="")
        self._preview.SetFont(
            self._preview.GetFont().MakeBold()
        )
        sizer.Add(self._preview, 0, wx.EXPAND | wx.LEFT | wx.RIGHT, 8)

        # Timezone
        tz_sizer = wx.BoxSizer(wx.HORIZONTAL)
        tz_sizer.Add(wx.StaticText(self, label="&Time zone:"),
                     0, wx.ALIGN_CENTER_VERTICAL | wx.RIGHT, 4)
        from zoneinfo import available_timezones
        zones = sorted(available_timezones())
        self._tz_choice = wx.Choice(self, choices=zones)
        # Pre-select local time zone
        try:
            import tzlocal
            local_tz = str(tzlocal.get_localzone())
        except Exception:
            local_tz = "UTC"
        idx = self._tz_choice.FindString(local_tz)
        self._tz_choice.SetSelection(idx if idx != wx.NOT_FOUND else
                                     self._tz_choice.FindString("UTC"))
        tz_sizer.Add(self._tz_choice, 1)
        sizer.Add(tz_sizer, 0, wx.EXPAND | wx.ALL, 8)

        sizer.Add(self.CreateButtonSizer(wx.OK | wx.CANCEL),
                  0, wx.ALL, 8)
        self.SetSizer(sizer)
        self.SetSize(480, 380)
        self.Layout()

        self._list.Bind(wx.EVT_LISTBOX, lambda _e: self._update_preview())
        self._tz_choice.Bind(wx.EVT_CHOICE, lambda _e: self._update_preview())
        self._update_preview()

    def _get_tz(self):
        from zoneinfo import ZoneInfo
        name = self._tz_choice.GetStringSelection()
        try:
            return ZoneInfo(name)
        except Exception:
            return ZoneInfo("UTC")

    def _update_preview(self) -> None:
        from datetime import datetime
        idx = self._list.GetSelection()
        if idx == wx.NOT_FOUND:
            self._preview.SetLabel("")
            return
        fmt = self._FORMATS[idx][1]
        try:
            now = datetime.now(self._get_tz())
            self._preview.SetLabel(now.strftime(fmt))
        except Exception as exc:
            self._preview.SetLabel(f"(error: {exc})")

    def get_formatted_string(self) -> str:
        """Return the formatted date/time string ready for insertion."""
        from datetime import datetime
        idx = self._list.GetSelection()
        if idx == wx.NOT_FOUND:
            return ""
        fmt = self._FORMATS[idx][1]
        try:
            return datetime.now(self._get_tz()).strftime(fmt)
        except Exception:
            from datetime import datetime as dt
            return dt.now().strftime(fmt)


# =============================================================================
# EquationDialog  (lightweight Unicode math / equation picker)
# =============================================================================

class EquationDialog(wx.Dialog):
    """Insert mathematical symbols or a LaTeX-style equation as text."""

    _SYMBOL_GROUPS: dict[str, list[str]] = {
        "Operators":    ["±", "×", "÷", "∓", "≠", "≤", "≥", "≈", "∝",
                         "∞", "√", "∛", "∑", "∏", "∫", "∮", "∂", "∇"],
        "Greek":        ["α", "β", "γ", "δ", "ε", "ζ", "η", "θ", "ι",
                         "κ", "λ", "μ", "ν", "ξ", "π", "ρ", "σ", "τ",
                         "υ", "φ", "χ", "ψ", "ω",
                         "Δ", "Γ", "Λ", "Σ", "Π", "Ω", "Φ", "Ψ"],
        "Arrows":       ["→", "←", "↑", "↓", "↔", "↕", "⇒", "⇐", "⇔",
                         "⇑", "⇓", "↗", "↘", "↙", "↖"],
        "Fractions":    ["½", "⅓", "¼", "¾", "⅔", "⅛", "⅜", "⅝", "⅞"],
        "Superscripts": ["⁰", "¹", "²", "³", "⁴", "⁵", "⁶", "⁷", "⁸",
                         "⁹", "ⁿ", "ⁱ"],
        "Subscripts":   ["₀", "₁", "₂", "₃", "₄", "₅", "₆", "₇", "₈",
                         "₉", "₊", "₋", "₌"],
        "Logic":        ["∀", "∃", "∄", "∈", "∉", "⊂", "⊃", "⊆", "⊇",
                         "∪", "∩", "∅", "¬", "∧", "∨", "⊕", "⊻"],
    }

    def __init__(self, parent: wx.Window) -> None:
        super().__init__(parent, title="Insert Equation",
                         style=wx.DEFAULT_DIALOG_STYLE | wx.RESIZE_BORDER)
        self._chars_to_insert: list[str] = []

        nb = wx.Notebook(self)

        # --- Symbol picker tab ---
        sym_panel = wx.Panel(nb)
        sym_sizer = wx.BoxSizer(wx.VERTICAL)

        sym_sizer.Add(wx.StaticText(sym_panel, label="&Category:"),
                      0, wx.ALL, 6)
        self._cat_choice = wx.Choice(
            sym_panel,
            choices=list(self._SYMBOL_GROUPS.keys()),
        )
        self._cat_choice.SetSelection(0)
        sym_sizer.Add(self._cat_choice, 0, wx.EXPAND | wx.LEFT | wx.RIGHT, 6)

        self._sym_grid = wx.GridSizer(cols=9, hgap=2, vgap=2)
        self._sym_scroll = wx.ScrolledWindow(sym_panel)
        self._sym_scroll.SetScrollRate(0, 12)
        self._sym_scroll.SetSizer(self._sym_grid)
        sym_sizer.Add(self._sym_scroll, 1, wx.EXPAND | wx.ALL, 6)

        sym_panel.SetSizer(sym_sizer)
        nb.AddPage(sym_panel, "Symbols")

        self._cat_choice.Bind(wx.EVT_CHOICE, lambda _e: self._rebuild_grid())
        self._rebuild_grid()

        # --- LaTeX text tab ---
        latex_panel = wx.Panel(nb)
        latex_sizer = wx.BoxSizer(wx.VERTICAL)
        latex_sizer.Add(
            wx.StaticText(latex_panel,
                          label="Enter a LaTeX-style expression to insert as text:"),
            0, wx.ALL, 6,
        )
        self._latex_ctrl = wx.TextCtrl(latex_panel, value="")
        latex_sizer.Add(self._latex_ctrl, 0, wx.EXPAND | wx.LEFT | wx.RIGHT, 6)
        latex_sizer.Add(
            wx.StaticText(
                latex_panel,
                label="The expression will be inserted verbatim at the cursor.",
            ),
            0, wx.ALL, 6,
        )
        latex_panel.SetSizer(latex_sizer)
        nb.AddPage(latex_panel, "LaTeX text")

        main_sizer = wx.BoxSizer(wx.VERTICAL)
        main_sizer.Add(nb, 1, wx.EXPAND | wx.ALL, 4)
        main_sizer.Add(self.CreateButtonSizer(wx.OK | wx.CANCEL),
                       0, wx.ALL, 8)
        self.SetSizer(main_sizer)
        self.SetSize(500, 380)
        self.Layout()
        self._nb = nb

    def _rebuild_grid(self) -> None:
        self._sym_grid.Clear(delete_windows=True)
        cat = self._cat_choice.GetStringSelection()
        symbols = self._SYMBOL_GROUPS.get(cat, [])
        font = wx.Font(14, wx.FONTFAMILY_DEFAULT,
                       wx.FONTSTYLE_NORMAL, wx.FONTWEIGHT_NORMAL)
        for sym in symbols:
            btn = wx.Button(self._sym_scroll, label=sym, size=(36, 36))
            btn.SetFont(font)
            btn.Bind(wx.EVT_BUTTON, self._on_sym_click)
            self._sym_grid.Add(btn, 0, wx.EXPAND)
        self._sym_scroll.FitInside()
        self._sym_scroll.Layout()

    def _on_sym_click(self, event: wx.CommandEvent) -> None:
        btn = event.GetEventObject()
        self._chars_to_insert.append(btn.GetLabel())
        self.EndModal(wx.ID_OK)

    def get_text_to_insert(self) -> str:
        """Return the text to insert (symbol chars or LaTeX text)."""
        page = self._nb.GetSelection()
        if page == 0:
            return "".join(self._chars_to_insert)
        else:
            return self._latex_ctrl.GetValue()


# =============================================================================
# TabsDialog
# =============================================================================

class TabsDialog(wx.Dialog):
    """Manage tab stops for the current paragraph.

    Tab-stop positions are shown in inches.  Internally they are stored
    in twips (1 inch = 1440 twips).
    """

    _ALIGN_LABELS = ["Left", "Center", "Right", "Decimal", "Bar"]
    _INCHES_PER_TWIP = 1.0 / 1440.0

    def __init__(self, parent: wx.Window, editor) -> None:
        super().__init__(parent, title="Tabs",
                         style=wx.DEFAULT_DIALOG_STYLE)
        self._editor = editor
        # Read current stops: list of (twips, align_int)
        self._stops: list[tuple[int, int]] = list(editor.get_tab_stops())

        sizer = wx.BoxSizer(wx.VERTICAL)

        # Current tab stop list
        sizer.Add(wx.StaticText(self, label="&Tab stops (inches):"),
                  0, wx.ALL, 8)
        self._stop_list = wx.ListBox(self, style=wx.LB_SINGLE)
        self._refresh_list()
        sizer.Add(self._stop_list, 1, wx.EXPAND | wx.LEFT | wx.RIGHT, 8)

        # Add-stop controls
        add_box = wx.StaticBox(self, label="Add / modify tab stop")
        add_sizer = wx.StaticBoxSizer(add_box, wx.VERTICAL)

        pos_row = wx.BoxSizer(wx.HORIZONTAL)
        pos_row.Add(
            wx.StaticText(self, label="Position (in):"),
            0, wx.ALIGN_CENTER_VERTICAL | wx.RIGHT, 4,
        )
        self._pos_spin = wx.SpinCtrlDouble(
            self, min=0.01, max=6.0, inc=0.25, initial=1.0,
        )
        self._pos_spin.SetDigits(2)
        pos_row.Add(self._pos_spin, 1)
        add_sizer.Add(pos_row, 0, wx.EXPAND | wx.ALL, 4)

        align_row = wx.BoxSizer(wx.HORIZONTAL)
        align_row.Add(
            wx.StaticText(self, label="Alignment:"),
            0, wx.ALIGN_CENTER_VERTICAL | wx.RIGHT, 4,
        )
        self._align_choice = wx.Choice(self, choices=self._ALIGN_LABELS)
        self._align_choice.SetSelection(0)
        align_row.Add(self._align_choice, 1)
        add_sizer.Add(align_row, 0, wx.EXPAND | wx.ALL, 4)

        set_btn = wx.Button(self, label="&Set")
        add_sizer.Add(set_btn, 0, wx.ALL, 4)
        sizer.Add(add_sizer, 0, wx.EXPAND | wx.ALL, 8)

        # Remove buttons
        clr_row = wx.BoxSizer(wx.HORIZONTAL)
        self._btn_clear_sel = wx.Button(self, label="C&lear Selected")
        btn_clear_all       = wx.Button(self, label="Clear &All")
        clr_row.Add(self._btn_clear_sel, 0, wx.RIGHT, 4)
        clr_row.Add(btn_clear_all)
        sizer.Add(clr_row, 0, wx.LEFT | wx.RIGHT | wx.BOTTOM, 8)

        sizer.Add(self.CreateButtonSizer(wx.OK | wx.CANCEL),
                  0, wx.ALL, 8)
        self.SetSizerAndFit(sizer)
        self.SetMinSize(wx.Size(340, 400))

        set_btn.Bind(wx.EVT_BUTTON, self._on_set)
        self._btn_clear_sel.Bind(wx.EVT_BUTTON, self._on_clear_sel)
        btn_clear_all.Bind(wx.EVT_BUTTON, self._on_clear_all)
        self._stop_list.Bind(wx.EVT_LISTBOX, self._on_list_select)
        self.Bind(wx.EVT_BUTTON, self._on_ok, id=wx.ID_OK)

    def _refresh_list(self) -> None:
        self._stop_list.Clear()
        for twips, align in self._stops:
            inches = twips * self._INCHES_PER_TWIP
            label = self._ALIGN_LABELS[align] if align < len(self._ALIGN_LABELS) else "Left"
            self._stop_list.Append(f'{inches:.2f}" — {label}')

    def _on_list_select(self, _event) -> None:
        idx = self._stop_list.GetSelection()
        if idx != wx.NOT_FOUND and idx < len(self._stops):
            twips, align = self._stops[idx]
            self._pos_spin.SetValue(twips * self._INCHES_PER_TWIP)
            self._align_choice.SetSelection(
                align if align < len(self._ALIGN_LABELS) else 0)
        self._btn_clear_sel.Enable(idx != wx.NOT_FOUND)

    def _on_set(self, _event) -> None:
        inches = self._pos_spin.GetValue()
        twips  = int(round(inches * 1440))
        align  = self._align_choice.GetSelection()
        # Remove existing stop at same position (if any)
        self._stops = [(t, a) for (t, a) in self._stops if t != twips]
        self._stops.append((twips, align))
        self._stops.sort(key=lambda x: x[0])
        self._refresh_list()

    def _on_clear_sel(self, _event) -> None:
        idx = self._stop_list.GetSelection()
        if idx != wx.NOT_FOUND and idx < len(self._stops):
            self._stops.pop(idx)
            self._refresh_list()

    def _on_clear_all(self, _event) -> None:
        self._stops.clear()
        self._refresh_list()

    def _on_ok(self, _event) -> None:
        self._editor.set_tab_stops(self._stops)
        self.EndModal(wx.ID_OK)


# =============================================================================
# CommentDialog  (insert or edit a comment / annotation on selected text)
# =============================================================================

class CommentDialog(wx.Dialog):
    """Enter author and content for a document comment."""

    def __init__(self, parent: wx.Window,
                 author: str = "",
                 content: str = "",
                 dialog_title: str = "Insert Comment") -> None:
        super().__init__(parent, title=dialog_title,
                         style=wx.DEFAULT_DIALOG_STYLE | wx.RESIZE_BORDER)
        sizer = wx.BoxSizer(wx.VERTICAL)

        sizer.Add(wx.StaticText(self, label="&Author:"), 0, wx.ALL, 8)
        self._author_ctrl = wx.TextCtrl(self, value=author)
        sizer.Add(self._author_ctrl, 0, wx.EXPAND | wx.LEFT | wx.RIGHT, 8)

        sizer.Add(wx.StaticText(self, label="&Comment:"),
                  0, wx.LEFT | wx.TOP, 8)
        self._content_ctrl = wx.TextCtrl(
            self, value=content,
            style=wx.TE_MULTILINE | wx.TE_RICH2,
        )
        sizer.Add(self._content_ctrl, 1, wx.EXPAND | wx.ALL, 8)

        sizer.Add(self.CreateButtonSizer(wx.OK | wx.CANCEL),
                  0, wx.ALL, 8)
        self.SetSizer(sizer)
        self.SetSize(400, 260)
        self.Layout()
        self._content_ctrl.SetFocus()

    def get_author(self) -> str:
        return self._author_ctrl.GetValue().strip()

    def get_content(self) -> str:
        return self._content_ctrl.GetValue().strip()


# =============================================================================
# CommentsListDialog  (manage document comments)
# =============================================================================

class CommentsListDialog(wx.Dialog):
    """View, navigate, and delete document comments."""

    def __init__(self, parent: wx.Window, comments: list[dict]) -> None:
        super().__init__(parent, title="Comments",
                         style=wx.DEFAULT_DIALOG_STYLE | wx.RESIZE_BORDER)
        self._comments = comments
        self._navigate_to: tuple[int, int] | None = None
        self._delete_id: int | None = None

        sizer = wx.BoxSizer(wx.VERTICAL)

        self._list = wx.ListCtrl(
            self,
            style=wx.LC_REPORT | wx.LC_SINGLE_SEL | wx.LC_HRULES,
        )
        self._list.InsertColumn(0, "Page",    width=50)
        self._list.InsertColumn(1, "Author",  width=100)
        self._list.InsertColumn(2, "Comment", width=260)
        for c in comments:
            preview = c["content"][:80].replace("\n", " ")
            i = self._list.InsertItem(
                self._list.GetItemCount(), str(c["page_idx"] + 1))
            self._list.SetItem(i, 1, c["author"] or "")
            self._list.SetItem(i, 2, preview)
            self._list.SetItemData(i, c["id"])
        sizer.Add(self._list, 1, wx.EXPAND | wx.ALL, 8)

        btn_sizer = wx.BoxSizer(wx.HORIZONTAL)
        self._btn_goto   = wx.Button(self, label="&Go To")
        self._btn_delete = wx.Button(self, label="&Delete")
        btn_close        = wx.Button(self, wx.ID_CLOSE, label="&Close")
        btn_sizer.Add(self._btn_goto,   0, wx.RIGHT, 4)
        btn_sizer.Add(self._btn_delete, 0, wx.RIGHT, 4)
        btn_sizer.AddStretchSpacer()
        btn_sizer.Add(btn_close, 0)
        sizer.Add(btn_sizer, 0, wx.EXPAND | wx.LEFT | wx.RIGHT | wx.BOTTOM, 8)

        self.SetSizer(sizer)
        self.SetSize(480, 340)
        self.Layout()

        self._btn_goto.Bind(wx.EVT_BUTTON, self._on_goto)
        self._btn_delete.Bind(wx.EVT_BUTTON, self._on_delete)
        btn_close.Bind(wx.EVT_BUTTON, lambda _e: self.Close())
        self._list.Bind(wx.EVT_LIST_ITEM_ACTIVATED, self._on_goto)
        self._list.Bind(wx.EVT_LIST_ITEM_SELECTED,
                        lambda _e: self._update_buttons())

        self._update_buttons()

    def _update_buttons(self) -> None:
        has = self._list.GetSelectedItemCount() > 0
        self._btn_goto.Enable(has)
        self._btn_delete.Enable(has)

    def _get_selected_comment(self) -> dict | None:
        idx = self._list.GetFirstSelected()
        if idx == wx.NOT_FOUND:
            return None
        cid = self._list.GetItemData(idx)
        for c in self._comments:
            if c["id"] == cid:
                return c
        return None

    def _on_goto(self, _event) -> None:
        c = self._get_selected_comment()
        if c:
            self._navigate_to = (c["page_idx"], c["sel_start"])
            self.EndModal(wx.ID_OK)

    def _on_delete(self, _event) -> None:
        c = self._get_selected_comment()
        if c:
            self._delete_id = c["id"]
            self.EndModal(wx.ID_DELETE)

    def get_navigate_to(self) -> tuple[int, int] | None:
        return self._navigate_to

    def get_delete_id(self) -> int | None:
        return self._delete_id if self.GetReturnCode() == wx.ID_DELETE else None


# =============================================================================
# ClipListDialog  (manage stored text clips)
# =============================================================================

class ClipListDialog(wx.Dialog):
    """Manage a library of reusable text clips (snippets).

    Clips are stored in the SQLite ``clips`` table via :class:`~scan_master.db.DBManager`.
    Closing the dialog with OK when a clip is selected inserts its content.
    """

    def __init__(self, parent: wx.Window, db) -> None:
        super().__init__(parent, title="Clip List",
                         style=wx.DEFAULT_DIALOG_STYLE | wx.RESIZE_BORDER)
        self._db = db
        self._clips: list[dict] = db.get_all_clips()
        self._insert_content: str | None = None

        outer = wx.BoxSizer(wx.HORIZONTAL)

        # Left: clip list
        left = wx.BoxSizer(wx.VERTICAL)
        left.Add(wx.StaticText(self, label="&Clips:"), 0, wx.ALL, 4)
        self._list = wx.ListBox(self, style=wx.LB_SINGLE)
        self._list.Set([c["name"] for c in self._clips])
        left.Add(self._list, 1, wx.EXPAND)
        outer.Add(left, 1, wx.EXPAND | wx.ALL, 8)

        # Right: name + content editors + CRUD
        right = wx.BoxSizer(wx.VERTICAL)
        right.Add(wx.StaticText(self, label="&Name:"), 0, wx.BOTTOM, 2)
        self._name_ctrl = wx.TextCtrl(self)
        right.Add(self._name_ctrl, 0, wx.EXPAND | wx.BOTTOM, 4)
        right.Add(wx.StaticText(self, label="Con&tent:"), 0, wx.BOTTOM, 2)
        self._content_ctrl = wx.TextCtrl(
            self, style=wx.TE_MULTILINE | wx.TE_RICH2,
        )
        right.Add(self._content_ctrl, 1, wx.EXPAND | wx.BOTTOM, 6)

        crud_sizer = wx.BoxSizer(wx.HORIZONTAL)
        self._btn_new    = wx.Button(self, label="&New")
        self._btn_save   = wx.Button(self, label="&Save")
        self._btn_delete = wx.Button(self, label="&Delete")
        for b in (self._btn_new, self._btn_save, self._btn_delete):
            crud_sizer.Add(b, 0, wx.RIGHT, 4)
        right.Add(crud_sizer, 0, wx.BOTTOM, 8)

        btn_insert = wx.Button(self, label="&Insert into Document")
        btn_close  = wx.Button(self, wx.ID_CLOSE, label="C&lose")
        act_sizer = wx.BoxSizer(wx.HORIZONTAL)
        act_sizer.Add(btn_insert, 0, wx.RIGHT, 4)
        act_sizer.Add(btn_close, 0)
        right.Add(act_sizer, 0)

        outer.Add(right, 2, wx.EXPAND | wx.TOP | wx.RIGHT | wx.BOTTOM, 8)
        self.SetSizer(outer)
        self.SetSize(600, 360)
        self.Layout()

        self._list.Bind(wx.EVT_LISTBOX, self._on_list_select)
        self._btn_new.Bind(wx.EVT_BUTTON, self._on_new)
        self._btn_save.Bind(wx.EVT_BUTTON, self._on_save)
        self._btn_delete.Bind(wx.EVT_BUTTON, self._on_delete)
        btn_insert.Bind(wx.EVT_BUTTON, self._on_insert)
        btn_close.Bind(wx.EVT_BUTTON, lambda _e: self.Close())

        self._update_buttons()

    # ------------------------------------------------------------------

    def _update_buttons(self) -> None:
        has = self._list.GetSelection() != wx.NOT_FOUND
        self._btn_save.Enable(has)
        self._btn_delete.Enable(has)

    def _on_list_select(self, _event) -> None:
        idx = self._list.GetSelection()
        if idx != wx.NOT_FOUND:
            clip = self._clips[idx]
            self._name_ctrl.SetValue(clip["name"])
            self._content_ctrl.SetValue(clip["content"])
        self._update_buttons()

    def _on_new(self, _event) -> None:
        dlg = wx.TextEntryDialog(
            self, "Enter a name for the new clip:", "New Clip", "")
        if dlg.ShowModal() == wx.ID_OK:
            name = dlg.GetValue().strip()
            if name:
                self._db.add_clip(name, "")
                self._clips = self._db.get_all_clips()
                self._list.Set([c["name"] for c in self._clips])
                # Select the newly created clip
                for i, c in enumerate(self._clips):
                    if c["name"] == name:
                        self._list.SetSelection(i)
                        self._on_list_select(None)
                        break
        dlg.Destroy()

    def _on_save(self, _event) -> None:
        idx = self._list.GetSelection()
        if idx == wx.NOT_FOUND:
            return
        clip = self._clips[idx]
        new_name    = self._name_ctrl.GetValue().strip()
        new_content = self._content_ctrl.GetValue()
        if not new_name:
            wx.MessageBox("Clip name cannot be empty.", "Save Clip",
                          wx.OK | wx.ICON_WARNING, self)
            return
        self._db.update_clip(clip["id"], new_name, new_content)
        self._clips = self._db.get_all_clips()
        self._list.Set([c["name"] for c in self._clips])
        # Re-select by name
        for i, c in enumerate(self._clips):
            if c["name"] == new_name:
                self._list.SetSelection(i)
                break

    def _on_delete(self, _event) -> None:
        idx = self._list.GetSelection()
        if idx == wx.NOT_FOUND:
            return
        clip = self._clips[idx]
        if wx.MessageBox(
            f'Delete clip "{clip["name"]}"?',
            "Delete Clip",
            wx.YES_NO | wx.ICON_WARNING,
            self,
        ) == wx.YES:
            self._db.delete_clip(clip["id"])
            self._clips = self._db.get_all_clips()
            self._list.Set([c["name"] for c in self._clips])
            self._name_ctrl.SetValue("")
            self._content_ctrl.SetValue("")
            self._update_buttons()

    def _on_insert(self, _event) -> None:
        idx = self._list.GetSelection()
        if idx == wx.NOT_FOUND:
            wx.MessageBox("Select a clip first.", "Insert Clip",
                          wx.OK | wx.ICON_INFORMATION, self)
            return
        self._insert_content = self._clips[idx]["content"]
        self.EndModal(wx.ID_OK)

    def get_insert_content(self) -> str | None:
        """Return the content to insert, or None if dialog was cancelled."""
        return self._insert_content


# ---------------------------------------------------------------------------
# SsmlTagDialog — SSML / SAPI tag insertion
# ---------------------------------------------------------------------------

class SsmlTagDialog(wx.Dialog):
    """Configure and insert an SSML tag at the cursor or around selected text.

    Parameters
    ----------
    tag_type:
        One of ``"prosody"``, ``"voice"``, ``"emphasis"``, ``"break"``,
        ``"phoneme"``, ``"say-as"``, ``"lang"``, ``"mark"``.
    selected_text:
        The currently-selected editor text (shown for context and used as
        default for phoneme/say-as targets).
    """

    _EMPHASIS_LEVELS = ["strong", "moderate", "reduced", "none"]
    _SAY_AS_TYPES    = [
        "cardinal", "ordinal", "characters", "fraction",
        "unit", "date", "time", "telephone", "currency",
    ]
    _DATE_FORMATS    = ["mdy", "dmy", "ymd", "ym", "my", "md", "dm", "y", "m", "d"]

    def __init__(self, parent: wx.Window, tag_type: str,
                 selected_text: str = "") -> None:
        titles = {
            "prosody":  "Prosody — Rate / Pitch / Volume",
            "voice":    "Change Voice",
            "emphasis": "Emphasis",
            "break":    "Break / Pause",
            "phoneme":  "Phoneme Override",
            "say-as":   "Say As",
            "lang":     "Language",
            "mark":     "Navigation Mark",
        }
        super().__init__(parent,
                         title=titles.get(tag_type, "SSML Tag"),
                         style=wx.DEFAULT_DIALOG_STYLE)
        self._tag_type     = tag_type
        self._selected     = selected_text
        self._open_tag     = ""
        self._close_tag    = ""

        sizer = wx.BoxSizer(wx.VERTICAL)

        if selected_text:
            sizer.Add(
                wx.StaticText(self, label=f'Applying to: "{selected_text[:60]}"'),
                0, wx.ALL, 8,
            )

        inner = self._build_controls(tag_type)
        sizer.Add(inner, 0, wx.EXPAND | wx.ALL, 8)
        sizer.Add(self.CreateButtonSizer(wx.OK | wx.CANCEL), 0,
                  wx.EXPAND | wx.ALL, 8)
        self.SetSizerAndFit(sizer)
        self.Bind(wx.EVT_BUTTON, self._on_ok, id=wx.ID_OK)

    # ------------------------------------------------------------------
    # Control builders per tag type
    # ------------------------------------------------------------------

    def _build_controls(self, tag_type: str) -> wx.Sizer:
        grid = wx.FlexGridSizer(cols=2, vgap=6, hgap=8)
        grid.AddGrowableCol(1)

        if tag_type == "prosody":
            grid.Add(wx.StaticText(self, label="Rate (−10 … +10):"),
                     flag=wx.ALIGN_CENTER_VERTICAL)
            self._sp_rate = wx.SpinCtrl(self, min=-10, max=10, initial=0)
            grid.Add(self._sp_rate, flag=wx.EXPAND)

            grid.Add(wx.StaticText(self, label="Pitch (semitones, −10 … +10):"),
                     flag=wx.ALIGN_CENTER_VERTICAL)
            self._sp_pitch = wx.SpinCtrl(self, min=-10, max=10, initial=0)
            grid.Add(self._sp_pitch, flag=wx.EXPAND)

            grid.Add(wx.StaticText(self, label="Volume (0–100, 0=default):"),
                     flag=wx.ALIGN_CENTER_VERTICAL)
            self._sp_vol = wx.SpinCtrl(self, min=0, max=100, initial=0)
            grid.Add(self._sp_vol, flag=wx.EXPAND)

        elif tag_type == "voice":
            grid.Add(wx.StaticText(self, label="Voice name:"),
                     flag=wx.ALIGN_CENTER_VERTICAL)
            # Populate from SAPI if available
            voice_names = []
            try:
                import win32com.client
                v = win32com.client.Dispatch("SAPI.SpVoice")
                voices = v.GetVoices()
                voice_names = [voices.Item(i).GetDescription()
                               for i in range(voices.Count)]
            except Exception:
                pass
            self._voice_choice = wx.Choice(self, choices=voice_names) if voice_names \
                else wx.TextCtrl(self, value="")
            grid.Add(self._voice_choice, flag=wx.EXPAND)

        elif tag_type == "emphasis":
            grid.Add(wx.StaticText(self, label="Emphasis level:"),
                     flag=wx.ALIGN_CENTER_VERTICAL)
            self._emph_choice = wx.Choice(self, choices=self._EMPHASIS_LEVELS)
            self._emph_choice.SetSelection(0)
            grid.Add(self._emph_choice, flag=wx.EXPAND)

        elif tag_type == "break":
            grid.Add(wx.StaticText(self, label="Duration (ms):"),
                     flag=wx.ALIGN_CENTER_VERTICAL)
            self._sp_break_ms = wx.SpinCtrl(self, min=0, max=60000, initial=500)
            grid.Add(self._sp_break_ms, flag=wx.EXPAND)

            grid.Add(wx.StaticText(self, label="Or strength:"),
                     flag=wx.ALIGN_CENTER_VERTICAL)
            self._break_strength = wx.Choice(
                self, choices=["(use duration)", "none", "x-weak", "weak",
                               "medium", "strong", "x-strong"])
            self._break_strength.SetSelection(0)
            grid.Add(self._break_strength, flag=wx.EXPAND)

        elif tag_type == "phoneme":
            grid.Add(wx.StaticText(self, label="Alphabet:"),
                     flag=wx.ALIGN_CENTER_VERTICAL)
            self._alpha_choice = wx.Choice(self, choices=["ipa", "x-sampa"])
            self._alpha_choice.SetSelection(0)
            grid.Add(self._alpha_choice, flag=wx.EXPAND)

            grid.Add(wx.StaticText(self, label="Phoneme string:"),
                     flag=wx.ALIGN_CENTER_VERTICAL)
            self._ph_ctrl = wx.TextCtrl(self)
            grid.Add(self._ph_ctrl, flag=wx.EXPAND)

        elif tag_type == "say-as":
            grid.Add(wx.StaticText(self, label="Interpret as:"),
                     flag=wx.ALIGN_CENTER_VERTICAL)
            self._say_as_choice = wx.Choice(self, choices=self._SAY_AS_TYPES)
            self._say_as_choice.SetSelection(0)
            grid.Add(self._say_as_choice, flag=wx.EXPAND)

            grid.Add(wx.StaticText(self, label="Format (optional):"),
                     flag=wx.ALIGN_CENTER_VERTICAL)
            self._say_as_fmt = wx.TextCtrl(self)
            grid.Add(self._say_as_fmt, flag=wx.EXPAND)

        elif tag_type == "lang":
            grid.Add(wx.StaticText(self, label="Language (BCP47 tag):"),
                     flag=wx.ALIGN_CENTER_VERTICAL)
            common = ["en-US", "en-GB", "en-ZA", "af-ZA", "fr-FR", "de-DE",
                      "es-ES", "it-IT", "pt-PT", "pt-BR", "nl-NL", "ru-RU",
                      "zh-CN", "ja-JP", "ar-SA", "he-IL"]
            self._lang_combo = wx.ComboBox(self, choices=common,
                                           style=wx.CB_DROPDOWN)
            grid.Add(self._lang_combo, flag=wx.EXPAND)

        elif tag_type == "mark":
            grid.Add(wx.StaticText(self, label="Mark name:"),
                     flag=wx.ALIGN_CENTER_VERTICAL)
            self._mark_ctrl = wx.TextCtrl(self, value="mark1")
            grid.Add(self._mark_ctrl, flag=wx.EXPAND)

        return grid

    # ------------------------------------------------------------------

    def _on_ok(self, event: wx.CommandEvent) -> None:
        tag  = self._tag_type
        attr = ""

        if tag == "prosody":
            rate  = self._sp_rate.GetValue()
            pitch = self._sp_pitch.GetValue()
            vol   = self._sp_vol.GetValue()
            parts = []
            if rate  != 0: parts.append(f'rate="{rate:+d}st"')
            if pitch != 0: parts.append(f'pitch="{pitch:+d}st"')
            if vol   != 0: parts.append(f'volume="{vol}%"')
            attr = " ".join(parts)
            self._open_tag  = f'<prosody {attr}>' if attr else "<prosody>"
            self._close_tag = "</prosody>"

        elif tag == "voice":
            name = (self._voice_choice.GetStringSelection()
                    if isinstance(self._voice_choice, wx.Choice)
                    else self._voice_choice.GetValue())
            self._open_tag  = f'<voice name="{name}">'
            self._close_tag = "</voice>"

        elif tag == "emphasis":
            level = self._EMPHASIS_LEVELS[self._emph_choice.GetSelection()]
            self._open_tag  = f'<emphasis level="{level}">'
            self._close_tag = "</emphasis>"

        elif tag == "break":
            strength_idx = self._break_strength.GetSelection()
            if strength_idx > 0:
                s = self._break_strength.GetString(strength_idx)
                self._open_tag = f'<break strength="{s}"/>'
            else:
                ms = self._sp_break_ms.GetValue()
                self._open_tag = f'<break time="{ms}ms"/>'
            self._close_tag = ""

        elif tag == "phoneme":
            alpha = self._alpha_choice.GetStringSelection()
            ph    = self._ph_ctrl.GetValue().strip()
            self._open_tag  = f'<phoneme alphabet="{alpha}" ph="{ph}">'
            self._close_tag = "</phoneme>"

        elif tag == "say-as":
            interp = self._SAY_AS_TYPES[self._say_as_choice.GetSelection()]
            fmt    = self._say_as_fmt.GetValue().strip()
            attr   = f' format="{fmt}"' if fmt else ""
            self._open_tag  = f'<say-as interpret-as="{interp}"{attr}>'
            self._close_tag = "</say-as>"

        elif tag == "lang":
            lang = self._lang_combo.GetValue().strip()
            self._open_tag  = f'<lang xml:lang="{lang}">'
            self._close_tag = "</lang>"

        elif tag == "mark":
            name = self._mark_ctrl.GetValue().strip()
            self._open_tag  = f'<mark name="{name}"/>'
            self._close_tag = ""

        event.Skip()   # allow dialog to close

    def get_tag_pair(self) -> tuple[str, str]:
        """Return ``(open_tag, close_tag)`` as configured by the user."""
        return self._open_tag, self._close_tag


# ---------------------------------------------------------------------------
# TemplateDialog  (Phase DOM — accessibility templates)
# ---------------------------------------------------------------------------

class TemplateDialog(wx.Dialog):
    """Dialog for viewing, applying, and managing accessibility templates.

    Built-in templates (stored as XSLT stylesheets in ``scan_master/templates/``):
    - Default
    - Screen Reader
    - Low Vision
    - Dyslexia Friendly
    - High Contrast

    The user can also import custom ``.xsl`` files and export the currently
    active template.  Templates are applied immediately when "Apply" is clicked
    and the current template name is stored in the document DOM.
    """

    # Map template slugs → display names and descriptions
    _BUILTIN_TEMPLATES: list[tuple[str, str, str]] = [
        ("default",       "Default",           "Standard display with Times New Roman and normal contrast."),
        ("screen_reader", "Screen Reader",      "Linearised layout optimised for screen readers. Tables are expanded, "
                                                "images get alt-text captions, and decorative elements are hidden."),
        ("low_vision",    "Low Vision",         "Large font (18pt+), high-contrast colours, and 2× line spacing for "
                                                "magnification use."),
        ("dyslexia",      "Dyslexia Friendly",  "OpenDyslexic or Arial font with extra letter spacing and a calming "
                                                "pastel background to reduce reading fatigue."),
        ("high_contrast", "High Contrast",      "Black background with white text. No colour runs. Best with a high-"
                                                "contrast system theme."),
    ]

    def __init__(self, parent: wx.Window, document=None,
                 templates_dir: str = "") -> None:
        super().__init__(
            parent,
            title="Document Templates",
            style=wx.DEFAULT_DIALOG_STYLE | wx.RESIZE_BORDER,
        )
        self._document      = document
        self._selected_slug = ""
        self._custom_templates: list[tuple[str, str, str]] = []   # (slug, name, desc)

        # Resolve templates directory
        import os
        if not templates_dir:
            templates_dir = os.path.join(
                os.path.dirname(os.path.abspath(__file__)), "templates"
            )
        self._templates_dir = templates_dir

        # Detect custom templates (any .xsl files not in the builtins list)
        builtin_slugs = {slug for slug, _, _ in self._BUILTIN_TEMPLATES}
        try:
            for fn in sorted(os.listdir(templates_dir)):
                if fn.endswith(".xsl"):
                    slug = fn[:-4]
                    if slug not in builtin_slugs:
                        self._custom_templates.append(
                            (slug, slug.replace("_", " ").title(),
                             f"Custom template: {fn}")
                        )
        except OSError:
            pass

        self._all_templates = list(self._BUILTIN_TEMPLATES) + self._custom_templates

        # Detect currently active template from document DOM
        active_slug = "default"
        try:
            dom = getattr(document, "dom", None)
            if dom:
                active_slug = dom.template or "default"
        except Exception:
            pass
        self._active_slug = active_slug

        self._build_ui()
        self._populate_list()
        self.Fit()
        self.SetMinSize(wx.Size(580, 440))
        self.CenterOnParent()

    # ------------------------------------------------------------------
    # Construction
    # ------------------------------------------------------------------

    def _build_ui(self) -> None:
        panel = wx.Panel(self)
        main  = wx.BoxSizer(wx.VERTICAL)

        # Top: list + description
        top_sizer = wx.BoxSizer(wx.HORIZONTAL)

        # Template list
        list_box = wx.BoxSizer(wx.VERTICAL)
        list_box.Add(wx.StaticText(panel, label="&Available Templates:"),
                     flag=wx.BOTTOM, border=4)
        self._lst = wx.ListBox(
            panel,
            style=wx.LB_SINGLE | wx.LB_NEEDED_SB,
        )
        self._lst.SetName("Available Templates")
        self._lst.SetMinSize(wx.Size(200, 220))
        self._lst.Bind(wx.EVT_LISTBOX, self._on_list_sel)
        list_box.Add(self._lst, proportion=1, flag=wx.EXPAND)
        top_sizer.Add(list_box, proportion=0, flag=wx.RIGHT | wx.EXPAND, border=12)

        # Right: description + preview
        right = wx.BoxSizer(wx.VERTICAL)
        right.Add(wx.StaticText(panel, label="&Description:"),
                  flag=wx.BOTTOM, border=4)
        self._lbl_desc = wx.TextCtrl(
            panel,
            style=wx.TE_MULTILINE | wx.TE_READONLY | wx.TE_WORDWRAP,
        )
        self._lbl_desc.SetMinSize(wx.Size(320, 100))
        right.Add(self._lbl_desc, proportion=1, flag=wx.EXPAND | wx.BOTTOM, border=8)

        right.Add(wx.StaticText(panel, label="&Preview (stylesheet fragment):"),
                  flag=wx.BOTTOM, border=4)
        self._txt_preview = wx.TextCtrl(
            panel,
            style=wx.TE_MULTILINE | wx.TE_READONLY | wx.HSCROLL,
        )
        self._txt_preview.SetFont(wx.Font(
            9, wx.FONTFAMILY_TELETYPE, wx.FONTSTYLE_NORMAL, wx.FONTWEIGHT_NORMAL
        ))
        self._txt_preview.SetMinSize(wx.Size(320, 120))
        right.Add(self._txt_preview, proportion=2, flag=wx.EXPAND)

        top_sizer.Add(right, proportion=1, flag=wx.EXPAND)
        main.Add(top_sizer, proportion=1, flag=wx.EXPAND | wx.ALL, border=10)

        # Active template indicator
        self._lbl_active = wx.StaticText(
            panel, label=f"Active template: {self._active_slug}"
        )
        font = self._lbl_active.GetFont()
        font.SetWeight(wx.FONTWEIGHT_BOLD)
        self._lbl_active.SetFont(font)
        main.Add(self._lbl_active, flag=wx.LEFT | wx.BOTTOM, border=10)

        # Buttons row
        btn_row = wx.BoxSizer(wx.HORIZONTAL)
        self._btn_apply  = wx.Button(panel, label="&Apply to Document")
        self._btn_import = wx.Button(panel, label="&Import Template…")
        self._btn_export = wx.Button(panel, label="&Export Template…")
        self._btn_close  = wx.Button(panel, wx.ID_CLOSE, label="&Close")

        self._btn_apply.Bind(wx.EVT_BUTTON, self._on_apply)
        self._btn_import.Bind(wx.EVT_BUTTON, self._on_import)
        self._btn_export.Bind(wx.EVT_BUTTON, self._on_export)
        self._btn_close.Bind(wx.EVT_BUTTON, lambda e: self.Close())

        btn_row.Add(self._btn_apply,  flag=wx.RIGHT, border=6)
        btn_row.Add(self._btn_import, flag=wx.RIGHT, border=6)
        btn_row.Add(self._btn_export, flag=wx.RIGHT, border=6)
        btn_row.AddStretchSpacer()
        btn_row.Add(self._btn_close)
        main.Add(btn_row, flag=wx.EXPAND | wx.LEFT | wx.RIGHT | wx.BOTTOM, border=10)

        panel.SetSizer(main)
        outer = wx.BoxSizer()
        outer.Add(panel, proportion=1, flag=wx.EXPAND)
        self.SetSizer(outer)

    # ------------------------------------------------------------------
    # List management
    # ------------------------------------------------------------------

    def _populate_list(self) -> None:
        self._lst.Clear()
        for slug, name, _desc in self._all_templates:
            label = name
            if slug == self._active_slug:
                label += " ✓"
            self._lst.Append(label)

        # Pre-select the active template
        for i, (slug, _, _) in enumerate(self._all_templates):
            if slug == self._active_slug:
                self._lst.SetSelection(i)
                self._update_details(i)
                break

    def _update_details(self, idx: int) -> None:
        if idx < 0 or idx >= len(self._all_templates):
            return
        slug, name, desc = self._all_templates[idx]
        self._selected_slug = slug
        self._lbl_desc.SetValue(desc)
        # Load stylesheet preview (first 40 lines)
        import os
        xsl_path = os.path.join(self._templates_dir, f"{slug}.xsl")
        try:
            with open(xsl_path, encoding="utf-8") as fh:
                lines = fh.readlines()[:40]
            self._txt_preview.SetValue("".join(lines))
        except OSError:
            self._txt_preview.SetValue(f"(stylesheet not found: {slug}.xsl)")

    def _on_list_sel(self, _event) -> None:
        self._update_details(self._lst.GetSelection())

    # ------------------------------------------------------------------
    # Apply / Import / Export
    # ------------------------------------------------------------------

    def _on_apply(self, _event) -> None:
        if not self._selected_slug:
            return
        try:
            dom = getattr(self._document, "dom", None)
            if dom is not None:
                dom.template = self._selected_slug
            self._active_slug = self._selected_slug
            self._lbl_active.SetLabel(
                f"Active template: {self._selected_slug}"
            )
            # Rebuild list labels to update the ✓ marker
            self._populate_list()
            wx.MessageBox(
                f'Template "{self._selected_slug}" applied to the document.\n\n'
                "The new stylesheet will be used when the document is exported "
                "to HTML or viewed in an HTML-based preview.",
                "Template Applied",
                wx.OK | wx.ICON_INFORMATION,
                self,
            )
        except Exception as exc:
            wx.MessageBox(
                f"Could not apply template:\n{exc}",
                "Error", wx.OK | wx.ICON_ERROR, self,
            )

    def _on_import(self, _event) -> None:
        import os, shutil
        dlg = wx.FileDialog(
            self,
            message="Import XSLT Template",
            wildcard="XSLT Stylesheets (*.xsl)|*.xsl|All Files (*.*)|*.*",
            style=wx.FD_OPEN | wx.FD_FILE_MUST_EXIST,
        )
        if dlg.ShowModal() == wx.ID_OK:
            src = dlg.GetPath()
            fname = os.path.basename(src)
            dest  = os.path.join(self._templates_dir, fname)
            try:
                os.makedirs(self._templates_dir, exist_ok=True)
                shutil.copy2(src, dest)
                slug = fname[:-4]
                # Add to custom list if not already present
                existing = {s for s, _, _ in self._all_templates}
                if slug not in existing:
                    self._custom_templates.append(
                        (slug, slug.replace("_", " ").title(),
                         f"Custom template: {fname}")
                    )
                    self._all_templates = (
                        list(self._BUILTIN_TEMPLATES) + self._custom_templates
                    )
                self._populate_list()
                wx.MessageBox(
                    f'Template "{slug}" imported successfully.',
                    "Import Complete", wx.OK | wx.ICON_INFORMATION, self,
                )
            except Exception as exc:
                wx.MessageBox(
                    f"Import failed:\n{exc}",
                    "Error", wx.OK | wx.ICON_ERROR, self,
                )
        dlg.Destroy()

    def _on_export(self, _event) -> None:
        import os, shutil
        if not self._selected_slug:
            return
        src = os.path.join(self._templates_dir, f"{self._selected_slug}.xsl")
        if not os.path.exists(src):
            wx.MessageBox(
                f"Stylesheet file not found:\n{src}",
                "Export Error", wx.OK | wx.ICON_ERROR, self,
            )
            return
        dlg = wx.FileDialog(
            self,
            message="Export Template",
            defaultFile=f"{self._selected_slug}.xsl",
            wildcard="XSLT Stylesheets (*.xsl)|*.xsl|All Files (*.*)|*.*",
            style=wx.FD_SAVE | wx.FD_OVERWRITE_PROMPT,
        )
        if dlg.ShowModal() == wx.ID_OK:
            dest = dlg.GetPath()
            try:
                shutil.copy2(src, dest)
                wx.MessageBox(
                    f'Template exported to:\n{dest}',
                    "Export Complete", wx.OK | wx.ICON_INFORMATION, self,
                )
            except Exception as exc:
                wx.MessageBox(
                    f"Export failed:\n{exc}",
                    "Error", wx.OK | wx.ICON_ERROR, self,
                )
        dlg.Destroy()

    def get_selected_template(self) -> str:
        """Return the slug of the currently selected template."""
        return self._selected_slug


# ---------------------------------------------------------------------------
# PageReorderDialog  — drag-reorder pages with Up/Down buttons
# ---------------------------------------------------------------------------

class PageReorderDialog(wx.Dialog):
    """Allow the user to reorder document pages using Up / Down buttons.

    The dialog shows all page thumbnails (as numbered items) in a ListBox.
    The user selects one and uses Move Up / Move Down to reposition it.
    On OK the caller retrieves the new page order via :meth:`get_new_order`.
    """

    def __init__(self, parent: wx.Window, document) -> None:
        super().__init__(
            parent,
            title="Reorder Pages",
            style=wx.DEFAULT_DIALOG_STYLE | wx.RESIZE_BORDER,
        )
        self._document = document
        self._order: list[int] = list(range(len(document.pages)))   # 0-based
        self._build_ui()
        self._refresh_list()
        self.Fit()
        self.SetMinSize(wx.Size(380, 420))
        self.CenterOnParent()

    # ------------------------------------------------------------------
    # Construction
    # ------------------------------------------------------------------

    def _build_ui(self) -> None:
        panel = wx.Panel(self)
        main  = wx.BoxSizer(wx.VERTICAL)

        main.Add(
            wx.StaticText(panel, label="Select a page then use Move Up / Move Down:"),
            flag=wx.ALL, border=8,
        )

        list_sizer = wx.BoxSizer(wx.HORIZONTAL)
        self._lst = wx.ListBox(panel, style=wx.LB_SINGLE | wx.LB_NEEDED_SB)
        self._lst.SetName("Pages")
        self._lst.SetMinSize(wx.Size(260, 300))
        self._lst.Bind(wx.EVT_LISTBOX, self._on_sel)

        btn_sizer = wx.BoxSizer(wx.VERTICAL)
        self._btn_up      = wx.Button(panel, label="Move &Up")
        self._btn_down    = wx.Button(panel, label="Move &Down")
        self._btn_to_top  = wx.Button(panel, label="To &Top")
        self._btn_to_bot  = wx.Button(panel, label="To &Bottom")
        self._btn_up.Bind(wx.EVT_BUTTON,     self._on_move_up)
        self._btn_down.Bind(wx.EVT_BUTTON,   self._on_move_down)
        self._btn_to_top.Bind(wx.EVT_BUTTON, self._on_to_top)
        self._btn_to_bot.Bind(wx.EVT_BUTTON, self._on_to_bottom)
        for btn in (self._btn_up, self._btn_down,
                    self._btn_to_top, self._btn_to_bot):
            btn_sizer.Add(btn, flag=wx.BOTTOM, border=6)

        list_sizer.Add(self._lst,    proportion=1, flag=wx.EXPAND | wx.RIGHT, border=6)
        list_sizer.Add(btn_sizer,    flag=wx.TOP, border=2)
        main.Add(list_sizer, proportion=1, flag=wx.EXPAND | wx.ALL, border=8)

        # Page count info
        n = len(self._document.pages)
        main.Add(
            wx.StaticText(panel, label=f"Total pages: {n}"),
            flag=wx.LEFT | wx.BOTTOM, border=8,
        )

        main.Add(
            self.CreateButtonSizer(wx.OK | wx.CANCEL),
            flag=wx.EXPAND | wx.ALL, border=8,
        )
        panel.SetSizer(main)
        outer = wx.BoxSizer()
        outer.Add(panel, proportion=1, flag=wx.EXPAND)
        self.SetSizer(outer)

    def _refresh_list(self) -> None:
        sel = self._lst.GetSelection()
        self._lst.Clear()
        doc = self._document
        for rank, orig_idx in enumerate(self._order):
            page = doc.pages[orig_idx]
            # Attempt to show a meaningful label (page number from DOM if present)
            label = f"Page {rank + 1}"
            try:
                dom_page = (doc.dom.pages[orig_idx]
                            if doc.dom and orig_idx < len(doc.dom.pages) else None)
                if dom_page and dom_page.blocks:
                    first_text = ""
                    for blk in dom_page.blocks:
                        for run in blk.runs:
                            first_text = run.text[:40].strip()
                            if first_text:
                                break
                        if first_text:
                            break
                    if first_text:
                        label += f"  — {first_text}…"
            except Exception:
                pass
            self._lst.Append(label)

        if sel != wx.NOT_FOUND and sel < self._lst.Count:
            self._lst.SetSelection(sel)
        elif self._lst.Count > 0:
            self._lst.SetSelection(0)
        self._update_buttons()

    def _update_buttons(self) -> None:
        idx = self._lst.GetSelection()
        n   = self._lst.Count
        ok  = idx != wx.NOT_FOUND
        self._btn_up.Enable(ok and idx > 0)
        self._btn_down.Enable(ok and idx < n - 1)
        self._btn_to_top.Enable(ok and idx > 0)
        self._btn_to_bot.Enable(ok and idx < n - 1)

    def _on_sel(self, _event) -> None:
        self._update_buttons()

    def _swap(self, i: int, j: int) -> None:
        self._order[i], self._order[j] = self._order[j], self._order[i]

    def _on_move_up(self, _event=None) -> None:
        idx = self._lst.GetSelection()
        if idx <= 0 or idx == wx.NOT_FOUND:
            return
        self._swap(idx, idx - 1)
        self._lst.SetSelection(idx - 1)
        self._refresh_list()
        self._lst.SetSelection(idx - 1)

    def _on_move_down(self, _event=None) -> None:
        idx = self._lst.GetSelection()
        if idx == wx.NOT_FOUND or idx >= self._lst.Count - 1:
            return
        self._swap(idx, idx + 1)
        self._refresh_list()
        self._lst.SetSelection(idx + 1)

    def _on_to_top(self, _event=None) -> None:
        idx = self._lst.GetSelection()
        if idx <= 0 or idx == wx.NOT_FOUND:
            return
        item = self._order.pop(idx)
        self._order.insert(0, item)
        self._refresh_list()
        self._lst.SetSelection(0)

    def _on_to_bottom(self, _event=None) -> None:
        idx = self._lst.GetSelection()
        n   = len(self._order)
        if idx == wx.NOT_FOUND or idx >= n - 1:
            return
        item = self._order.pop(idx)
        self._order.append(item)
        self._refresh_list()
        self._lst.SetSelection(n - 1)

    def get_new_order(self) -> list[int]:
        """Return the new page order as a list of original 0-based page indices.

        Example: ``[2, 0, 1]`` means "what was page 3 is now page 1",
        "what was page 1 is now page 2", etc.
        """
        return list(self._order)


# ---------------------------------------------------------------------------
# BordersShadingDialog  — paragraph border and background shading
# ---------------------------------------------------------------------------

class BordersShadingDialog(wx.Dialog):
    """Set paragraph borders and background shading for the current selection.

    Applied as RTF ``\\box``, ``\\brdrs``, etc. via
    ``editor._stream_rtf_at_selection()``.

    Tabs:
    - **Borders** — line style, width, colour, and which edges to enable
    - **Shading** — fill colour and pattern intensity
    """

    _BORDER_STYLES = ["None", "Single", "Double", "Dashed", "Dotted",
                      "Thick", "Shadow"]
    _EDGE_LABELS   = ["Top", "Bottom", "Left", "Right", "Box (all sides)"]

    def __init__(self, parent: wx.Window, editor=None) -> None:
        super().__init__(
            parent,
            title="Borders and Shading",
            style=wx.DEFAULT_DIALOG_STYLE | wx.RESIZE_BORDER,
        )
        self._editor = editor
        self._build_ui()
        self.Fit()
        self.SetMinSize(wx.Size(440, 380))
        self.CenterOnParent()

    # ------------------------------------------------------------------

    def _build_ui(self) -> None:
        panel   = wx.Panel(self)
        outer   = wx.BoxSizer(wx.VERTICAL)
        nb      = wx.Notebook(panel)

        # ---- Borders tab ---------------------------------------------
        bp = wx.Panel(nb)
        bs = wx.BoxSizer(wx.VERTICAL)

        style_row = wx.BoxSizer(wx.HORIZONTAL)
        style_row.Add(wx.StaticText(bp, label="Border &Style:"),
                      flag=wx.ALIGN_CENTER_VERTICAL | wx.RIGHT, border=6)
        self._cb_style = wx.Choice(bp, choices=self._BORDER_STYLES)
        self._cb_style.SetSelection(0)
        style_row.Add(self._cb_style)
        bs.Add(style_row, flag=wx.ALL, border=8)

        width_row = wx.BoxSizer(wx.HORIZONTAL)
        width_row.Add(wx.StaticText(bp, label="&Width (pt):"),
                      flag=wx.ALIGN_CENTER_VERTICAL | wx.RIGHT, border=6)
        self._sp_width = wx.SpinCtrl(bp, min=1, max=12, initial=1)
        width_row.Add(self._sp_width)
        bs.Add(width_row, flag=wx.LEFT | wx.RIGHT | wx.BOTTOM, border=8)

        colour_row = wx.BoxSizer(wx.HORIZONTAL)
        colour_row.Add(wx.StaticText(bp, label="Border &Colour:"),
                       flag=wx.ALIGN_CENTER_VERTICAL | wx.RIGHT, border=6)
        self._btn_border_colour = wx.ColourPickerCtrl(bp, colour=wx.BLACK)
        colour_row.Add(self._btn_border_colour)
        bs.Add(colour_row, flag=wx.LEFT | wx.RIGHT | wx.BOTTOM, border=8)

        # Edges checkboxes
        bs.Add(wx.StaticText(bp, label="Apply to:"),
               flag=wx.LEFT | wx.BOTTOM, border=8)
        edge_grid = wx.GridSizer(rows=2, cols=3, hgap=6, vgap=4)
        self._chk_edges: list[wx.CheckBox] = []
        for lbl in self._EDGE_LABELS:
            chk = wx.CheckBox(bp, label=lbl)
            self._chk_edges.append(chk)
            edge_grid.Add(chk)
        bs.Add(edge_grid, flag=wx.LEFT | wx.BOTTOM, border=8)

        bp.SetSizer(bs)
        nb.AddPage(bp, "Borders")

        # ---- Shading tab ---------------------------------------------
        sp = wx.Panel(nb)
        ss = wx.BoxSizer(wx.VERTICAL)

        fill_row = wx.BoxSizer(wx.HORIZONTAL)
        fill_row.Add(wx.StaticText(sp, label="&Fill Colour:"),
                     flag=wx.ALIGN_CENTER_VERTICAL | wx.RIGHT, border=6)
        self._btn_fill = wx.ColourPickerCtrl(sp, colour=wx.WHITE)
        fill_row.Add(self._btn_fill)
        ss.Add(fill_row, flag=wx.ALL, border=8)

        intensity_row = wx.BoxSizer(wx.HORIZONTAL)
        intensity_row.Add(wx.StaticText(sp, label="&Intensity (%):"),
                          flag=wx.ALIGN_CENTER_VERTICAL | wx.RIGHT, border=6)
        self._sl_intensity = wx.Slider(
            sp, value=0, minValue=0, maxValue=100,
            style=wx.SL_HORIZONTAL | wx.SL_LABELS,
        )
        intensity_row.Add(self._sl_intensity, proportion=1)
        ss.Add(intensity_row, flag=wx.EXPAND | wx.LEFT | wx.RIGHT | wx.BOTTOM,
               border=8)
        ss.Add(
            wx.StaticText(sp, label="0% = no fill  ·  100% = solid fill colour"),
            flag=wx.LEFT | wx.BOTTOM, border=8,
        )

        sp.SetSizer(ss)
        nb.AddPage(sp, "Shading")

        outer.Add(nb, proportion=1, flag=wx.EXPAND | wx.ALL, border=8)

        # Preview label
        self._lbl_preview = wx.StaticText(
            panel, label="Preview: select OK to apply to the current paragraph."
        )
        outer.Add(self._lbl_preview, flag=wx.LEFT | wx.BOTTOM, border=8)

        outer.Add(
            self.CreateButtonSizer(wx.OK | wx.CANCEL),
            flag=wx.EXPAND | wx.ALL, border=8,
        )
        self.Bind(wx.EVT_BUTTON, self._on_ok, id=wx.ID_OK)
        panel.SetSizer(outer)
        top = wx.BoxSizer()
        top.Add(panel, proportion=1, flag=wx.EXPAND)
        self.SetSizer(top)

    # ------------------------------------------------------------------

    def _on_ok(self, event: wx.CommandEvent) -> None:
        """Build RTF fragment and apply to editor selection."""
        if self._editor is not None:
            rtf = self._build_rtf()
            if rtf:
                try:
                    self._editor._stream_rtf_at_selection(rtf.encode("latin-1", errors="replace"))
                except Exception:
                    pass
        event.Skip()   # allow dialog to close

    def _build_rtf(self) -> str:
        """Construct an RTF paragraph fragment encoding border and shading."""
        style_idx = self._cb_style.GetSelection()
        parts: list[str] = [r"{\rtf1\ansi\pard"]

        # Borders
        if style_idx > 0:
            _style_map = {
                1: r"\brdrs",    # Single
                2: r"\brdrdb",   # Double
                3: r"\brdrdash", # Dashed
                4: r"\brdrdot",  # Dotted
                5: r"\brdrth",   # Thick
                6: r"\brdrsh",   # Shadow
            }
            rtf_style = _style_map.get(style_idx, r"\brdrs")
            width_twips = self._sp_width.GetValue() * 20   # 1pt = 20 twips
            c = self._btn_border_colour.GetColour()
            colour_rtf = (
                f"\\red{c.Red()}\\green{c.Green()}\\blue{c.Blue()}"
            )
            # colour table
            parts[0] = (
                r"{\rtf1\ansi"
                r"{\colortbl ;"
                + colour_rtf + r";}"
                r"\pard"
            )
            bdr = f"{rtf_style}\\brdrw{width_twips}\\brdrcf1"
            edges_checked = [chk.IsChecked() for chk in self._chk_edges]
            box_all = edges_checked[4] if len(edges_checked) > 4 else False
            if box_all or edges_checked[0]:
                parts.append(f"\\brdrt{bdr}")
            if box_all or edges_checked[1]:
                parts.append(f"\\brdrb{bdr}")
            if box_all or edges_checked[2]:
                parts.append(f"\\brdrl{bdr}")
            if box_all or edges_checked[3]:
                parts.append(f"\\brdrr{bdr}")

        # Shading
        intensity = self._sl_intensity.GetValue()
        if intensity > 0:
            f = self._btn_fill.GetColour()
            # Shade value in tenths of a percent (0–10000)
            shade_val = intensity * 100
            parts.append(f"\\shading{shade_val}")
            # Append fill colour to colour table would require refactoring;
            # use a simple background highlight approximation instead
            parts.append(
                f"\\highlight1"  # colour 1 = border colour (reused as approx)
            )

        parts.append(r" }")
        return "".join(parts)
