"""PageSidebar — scrollable page list with a navigation slider.

Shows page numbers for the current document.  Clicking a page number
navigates the attached :class:`~scan_master.document_view.DocumentView`
to that page.  The slider allows quick jumping through long documents
and moves the editor insertion point to the start of the selected page.
"""

from __future__ import annotations

import wx

from scan_master.document import ScanMasterDocument


class PageSidebar(wx.Panel):
    """Left-side panel with a page list (wx.ListBox) and a navigation slider.

    Accessibility notes:
    - The ListBox has a descriptive name and is navigable by arrows.
    - The Slider is labelled so screen readers announce its purpose.
    - Selection changes are announced via UIA Selection pattern.
    """

    def __init__(self, parent: wx.Window) -> None:
        super().__init__(parent, size=wx.Size(140, -1),
                         style=wx.BORDER_NONE)
        self._doc_view = None   # DocumentView — set by set_document_view()
        self._updating = False  # re-entrant guard

        self._build_ui()

    # ------------------------------------------------------------------
    # UI construction
    # ------------------------------------------------------------------

    def _build_ui(self) -> None:
        sizer = wx.BoxSizer(wx.VERTICAL)

        lbl = wx.StaticText(self, label="Pages")
        lbl.SetFont(lbl.GetFont().Bold())
        sizer.Add(lbl, 0, wx.EXPAND | wx.ALL, 4)

        self._list = wx.ListBox(self, style=wx.LB_SINGLE | wx.LB_NEEDED_SB)
        self._list.SetName("Page List")
        self._list.Bind(wx.EVT_LISTBOX, self._on_page_selected)
        self._list.Bind(wx.EVT_CHAR_HOOK, self._on_char_hook)
        sizer.Add(self._list, 1, wx.EXPAND | wx.LEFT | wx.RIGHT | wx.BOTTOM, 4)

        self._slider = wx.Slider(
            self,
            minValue=0, maxValue=1,   # 0-based page index; updated by refresh()
            style=wx.SL_VERTICAL | wx.SL_INVERSE | wx.SL_AUTOTICKS,
        )
        self._slider.SetName("Page Navigation Slider")
        self._slider.Bind(wx.EVT_SLIDER, self._on_slider)
        self._slider.Bind(wx.EVT_CHAR_HOOK, self._on_char_hook)
        sizer.Add(self._slider, 0, wx.EXPAND | wx.ALL, 4)

        self.SetSizer(sizer)

    # ------------------------------------------------------------------
    # Public API
    # ------------------------------------------------------------------

    def set_document_view(self, doc_view) -> None:
        """Attach to a DocumentView.  Call :meth:`refresh` afterwards."""
        self._doc_view = doc_view

    def refresh(self, document: ScanMasterDocument) -> None:
        """Rebuild the page list and slider from *document*."""
        if self._updating:
            return
        self._updating = True
        try:
            n       = document.page_count
            current = document.current_page_index

            self._list.Clear()
            for i in range(n):
                self._list.Append(f"Page {i + 1}")

            self._slider.SetMin(0)
            self._slider.SetMax(max(1, n - 1))  # 0-based; always > 0
            self._slider.SetValue(current)

            if 0 <= current < n:
                self._list.SetSelection(current)
        finally:
            self._updating = False

    def set_current_page(self, index: int) -> None:
        """Update the highlight to *index* without triggering navigation."""
        if self._updating:
            return
        self._updating = True
        try:
            if 0 <= index < self._list.GetCount():
                self._list.SetSelection(index)
            self._slider.SetValue(index)
        finally:
            self._updating = False

    # ------------------------------------------------------------------
    # Event handlers
    # ------------------------------------------------------------------

    def _on_page_selected(self, _event: wx.CommandEvent) -> None:
        if self._updating or self._doc_view is None:
            return
        idx = self._list.GetSelection()
        if idx == wx.NOT_FOUND:
            return
        self._doc_view.go_to_page(idx)
        self._slider.SetValue(idx)
        self._doc_view.get_editor().SetFocus()

    def _on_slider(self, _event: wx.CommandEvent) -> None:
        if self._updating or self._doc_view is None:
            return
        idx = self._slider.GetValue()
        doc = self._doc_view.get_document()
        if not (0 <= idx < doc.page_count):
            return
        self._doc_view.go_to_page(idx)
        self._list.SetSelection(idx)
        editor = self._doc_view.get_editor()
        editor.SetInsertionPoint(0)
        editor.SetFocus()

    def _on_char_hook(self, event: wx.KeyEvent) -> None:
        """Intercept Tab / Shift+Tab to cycle focus within the sidebar.

        Without this handler, wxPython's default Tab traversal would move
        focus outside the sidebar to the next panel in the Z-order (the editor).
        Tab cycles: Page List → Navigation Slider → Page List.
        Shift+Tab reverses the cycle.
        """
        key = event.GetKeyCode()
        if key != wx.WXK_TAB:
            event.Skip()
            return

        focused = wx.Window.FindFocus()
        controls = [self._list, self._slider]

        if event.ShiftDown():
            # Shift+Tab — move backward
            if focused == self._list:
                self._slider.SetFocus()
            else:
                self._list.SetFocus()
        else:
            # Tab — move forward
            if focused == self._slider:
                self._list.SetFocus()
            else:
                self._slider.SetFocus()
        # Do NOT call event.Skip() — prevents focus escaping the sidebar
