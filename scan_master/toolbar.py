"""Scan Master toolbars — Standard and Formatting.

Accessibility notes:
- Every tool has SetToolShortHelp (tooltip / AT short description) and
  SetToolLongHelp (status bar hint / AT long description).
- Toggle buttons use wx.ITEM_CHECK so checked state is exposed via
  MSAA/UIA automatically.
- wx.ComboBox controls added with AddControl() carry their own accessible
  name set via SetName().
"""

import wx

from scan_master import ids as ID

# Font sizes offered in the formatting toolbar size combobox.
FONT_SIZES = [
    "8", "9", "10", "11", "12", "14", "16", "18",
    "20", "22", "24", "26", "28", "32", "36", "40",
    "48", "56", "64", "72",
]

HEADING_CHOICES = [
    "Normal",
    "Heading 1",
    "Heading 2",
    "Heading 3",
    "Heading 4",
    "Heading 5",
    "Heading 6",
]

STYLE_CHOICES = [
    "Normal",
    "Heading 1",
    "Heading 2",
    "Heading 3",
    "Heading 4",
    "Heading 5",
    "Heading 6",
    "Quote",
    "Code",
    "Caption",
]


def build_standard_toolbar(parent: wx.Window, frame: wx.Frame) -> wx.ToolBar:
    """Create and return the Standard toolbar.

    Args:
        parent: The window that owns this toolbar (panel or frame).
        frame:  The MainFrame — used for event binding only.

    Tools: New, Open, Save | Cut, Copy, Paste | Select All | Undo, Redo
    """
    tb = wx.ToolBar(parent, style=wx.TB_HORIZONTAL | wx.NO_BORDER | wx.TB_FLAT)
    tb.SetToolBitmapSize(wx.Size(24, 24))

    _add_tool(tb, wx.ID_NEW,       "New",        "New document",
              "Create a new empty document (Ctrl+N)",
              wx.ArtProvider.GetBitmap(wx.ART_NEW, wx.ART_TOOLBAR, (24, 24)))
    _add_tool(tb, wx.ID_OPEN,      "Open",       "Open document",
              "Open an existing document (Ctrl+O)",
              wx.ArtProvider.GetBitmap(wx.ART_FILE_OPEN, wx.ART_TOOLBAR, (24, 24)))
    _add_tool(tb, wx.ID_SAVE,      "Save",       "Save document",
              "Save the current document (Ctrl+S)",
              wx.ArtProvider.GetBitmap(wx.ART_FILE_SAVE, wx.ART_TOOLBAR, (24, 24)))
    tb.AddSeparator()

    _add_tool(tb, wx.ID_CUT,       "Cut",        "Cut",
              "Cut the selection to the clipboard (Ctrl+X)",
              wx.ArtProvider.GetBitmap(wx.ART_CUT, wx.ART_TOOLBAR, (24, 24)))
    _add_tool(tb, wx.ID_COPY,      "Copy",       "Copy",
              "Copy the selection to the clipboard (Ctrl+C)",
              wx.ArtProvider.GetBitmap(wx.ART_COPY, wx.ART_TOOLBAR, (24, 24)))
    _add_tool(tb, wx.ID_PASTE,     "Paste",      "Paste",
              "Paste from the clipboard (Ctrl+V)",
              wx.ArtProvider.GetBitmap(wx.ART_PASTE, wx.ART_TOOLBAR, (24, 24)))
    tb.AddSeparator()

    _add_tool(tb, wx.ID_SELECTALL, "Select All", "Select all",
              "Select all text in the document (Ctrl+A)",
              wx.ArtProvider.GetBitmap(wx.ART_PLUS, wx.ART_TOOLBAR, (24, 24)))
    tb.AddSeparator()

    _add_tool(tb, wx.ID_UNDO,      "Undo",       "Undo",
              "Undo the last action (Ctrl+Z)",
              wx.ArtProvider.GetBitmap(wx.ART_UNDO, wx.ART_TOOLBAR, (24, 24)))
    _add_tool(tb, wx.ID_REDO,      "Redo",       "Redo",
              "Redo the previously undone action (Ctrl+Y)",
              wx.ArtProvider.GetBitmap(wx.ART_REDO, wx.ART_TOOLBAR, (24, 24)))

    tb.Realize()

    # Bind toolbar button events to the same frame handlers used by the menus.
    frame.Bind(wx.EVT_TOOL, frame.on_file_new,      id=wx.ID_NEW)
    frame.Bind(wx.EVT_TOOL, frame.on_file_open,     id=wx.ID_OPEN)
    frame.Bind(wx.EVT_TOOL, frame.on_file_save,     id=wx.ID_SAVE)
    frame.Bind(wx.EVT_TOOL, frame.on_edit_cut,      id=wx.ID_CUT)
    frame.Bind(wx.EVT_TOOL, frame.on_edit_copy,     id=wx.ID_COPY)
    frame.Bind(wx.EVT_TOOL, frame.on_edit_paste,    id=wx.ID_PASTE)
    frame.Bind(wx.EVT_TOOL, frame.on_edit_select_all, id=wx.ID_SELECTALL)
    frame.Bind(wx.EVT_TOOL, frame.on_edit_undo,     id=wx.ID_UNDO)
    frame.Bind(wx.EVT_TOOL, frame.on_edit_redo,     id=wx.ID_REDO)

    return tb


def build_formatting_toolbar(parent: wx.Window, frame: wx.Frame) -> wx.ToolBar:
    """Create and return the Formatting toolbar.

    Args:
        parent: The window that owns this toolbar (panel or frame).
        frame:  The MainFrame — used for event binding only.

    Controls: Font name combobox, Font size combobox | Bold, Italic, Underline
              | Heading level choice | Styles choice
    """
    tb = wx.ToolBar(parent, style=wx.TB_HORIZONTAL | wx.NO_BORDER | wx.TB_FLAT)
    tb.SetToolBitmapSize(wx.Size(24, 24))

    # --- Font name combobox -------------------------------------------
    font_names = sorted(wx.FontEnumerator.GetFacenames())
    _preferred = "Arial"
    default_font = _preferred if _preferred in font_names else (font_names[0] if font_names else "")
    font_combo = wx.ComboBox(tb, id=ID.ID_TB_FONT_NAME,
                             value=default_font,
                             choices=font_names,
                             style=wx.CB_DROPDOWN,
                             size=wx.Size(180, -1))
    font_combo.SetName("Font Name")
    tb.AddControl(font_combo, label="Font Name")

    # --- Font size combobox -------------------------------------------
    size_combo = wx.ComboBox(tb, id=ID.ID_TB_FONT_SIZE,
                             value="12",
                             choices=FONT_SIZES,
                             style=wx.CB_DROPDOWN,
                             size=wx.Size(55, -1))
    size_combo.SetName("Font Size")
    tb.AddControl(size_combo, label="Font Size")
    tb.AddSeparator()

    # --- Bold / Italic / Underline toggles ---------------------------
    _add_toggle_tool(tb, wx.ID_BOLD,      "Bold",      "Bold",
                     "Toggle bold formatting (Ctrl+B)",
                     wx.ArtProvider.GetBitmap(wx.ART_PLUS, wx.ART_TOOLBAR, (24, 24)))
    _add_toggle_tool(tb, wx.ID_ITALIC,    "Italic",    "Italic",
                     "Toggle italic formatting (Ctrl+I)",
                     wx.ArtProvider.GetBitmap(wx.ART_PLUS, wx.ART_TOOLBAR, (24, 24)))
    _add_toggle_tool(tb, wx.ID_UNDERLINE, "Underline", "Underline",
                     "Toggle underline formatting (Ctrl+U)",
                     wx.ArtProvider.GetBitmap(wx.ART_PLUS, wx.ART_TOOLBAR, (24, 24)))
    tb.AddSeparator()

    # --- Heading level choice ----------------------------------------
    heading_choice = wx.Choice(tb, id=ID.ID_TB_HEADING_CHOICE,
                               choices=HEADING_CHOICES,
                               size=wx.Size(120, -1))
    heading_choice.SetSelection(0)
    heading_choice.SetName("Heading Level")
    tb.AddControl(heading_choice, label="Heading Level")
    tb.AddSeparator()

    # --- Styles choice -----------------------------------------------
    style_choice = wx.Choice(tb, id=ID.ID_TB_STYLE_CHOICE,
                             choices=STYLE_CHOICES,
                             size=wx.Size(120, -1))
    style_choice.SetSelection(0)
    style_choice.SetName("Paragraph Style")
    tb.AddControl(style_choice, label="Paragraph Style")

    tb.Realize()

    # Bind events
    frame.Bind(wx.EVT_TOOL,        frame.on_format_bold,      id=wx.ID_BOLD)
    frame.Bind(wx.EVT_TOOL,        frame.on_format_italic,    id=wx.ID_ITALIC)
    frame.Bind(wx.EVT_TOOL,        frame.on_format_underline, id=wx.ID_UNDERLINE)
    frame.Bind(wx.EVT_COMBOBOX,    frame.on_tb_font_name,     id=ID.ID_TB_FONT_NAME)
    frame.Bind(wx.EVT_TEXT_ENTER,  frame.on_tb_font_name,     id=ID.ID_TB_FONT_NAME)
    frame.Bind(wx.EVT_COMBOBOX,    frame.on_tb_font_size,     id=ID.ID_TB_FONT_SIZE)
    frame.Bind(wx.EVT_TEXT_ENTER,  frame.on_tb_font_size,     id=ID.ID_TB_FONT_SIZE)
    frame.Bind(wx.EVT_CHOICE,      frame.on_tb_heading,       id=ID.ID_TB_HEADING_CHOICE)
    frame.Bind(wx.EVT_CHOICE,      frame.on_tb_style,         id=ID.ID_TB_STYLE_CHOICE)

    return tb


# ---------------------------------------------------------------------------
# Helpers
# ---------------------------------------------------------------------------

def _add_tool(tb: wx.ToolBar, tool_id: int, short_help: str,
              label: str, long_help: str, bitmap: wx.Bitmap) -> None:
    """Add a normal (non-toggle) tool with full accessible help strings."""
    if not bitmap.IsOk():
        bitmap = wx.ArtProvider.GetBitmap(wx.ART_HELP, wx.ART_TOOLBAR, (24, 24))
    tb.AddTool(tool_id, label, bitmap, wx.NullBitmap,
               wx.ITEM_NORMAL, short_help, long_help)


def _add_toggle_tool(tb: wx.ToolBar, tool_id: int, short_help: str,
                     label: str, long_help: str, bitmap: wx.Bitmap) -> None:
    """Add a toggle (check) tool with full accessible help strings."""
    if not bitmap.IsOk():
        bitmap = wx.ArtProvider.GetBitmap(wx.ART_HELP, wx.ART_TOOLBAR, (24, 24))
    tb.AddTool(tool_id, label, bitmap, wx.NullBitmap,
               wx.ITEM_CHECK, short_help, long_help)
