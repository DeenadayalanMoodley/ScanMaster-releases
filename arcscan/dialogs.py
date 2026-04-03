"""ArcScan custom dialogs.

ParagraphDialog   -- paragraph alignment, indent, and spacing settings.
StylesDialog      -- manage named styles (list all, create, edit, delete).
StyleEditDialog   -- sub-dialog for creating or editing a single style.
"""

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
