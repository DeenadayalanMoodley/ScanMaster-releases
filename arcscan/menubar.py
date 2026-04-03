"""ArcScan menu bar — all 7 menus fully populated.

All standard actions use wx.ID_* where wx provides them so that the platform
can map the correct accessible role/name automatically.  Custom IDs are
imported from arcscan.ids.

Mnemonics (&) are set on every item; keyboard accelerators are set on
frequently used actions.  This ensures the application is fully operable
without a pointing device.
"""

import wx

from arcscan import ids as ID


def build_menubar(frame: wx.Frame, file_history: wx.FileHistory) -> wx.MenuBar:
    """Construct and return a fully populated wx.MenuBar.

    Args:
        frame:        The parent MainFrame.  Menu event handlers are bound
                      to the frame so that each handler has full access to
                      the application state.
        file_history: A wx.FileHistory instance already attached to a
                      wx.Config.  Its submenu is inserted into File > Recent.
    """
    mb = wx.MenuBar()

    mb.Append(_build_file_menu(frame, file_history), "&File")
    mb.Append(_build_edit_menu(frame),   "&Edit")
    mb.Append(_build_view_menu(frame),   "&View")
    mb.Append(_build_insert_menu(frame), "&Insert")
    mb.Append(_build_format_menu(frame), "F&ormat")
    mb.Append(_build_tools_menu(frame),  "&Tools")
    mb.Append(_build_help_menu(frame),   "&Help")

    return mb


# ---------------------------------------------------------------------------
# Private builders — one per top-level menu
# ---------------------------------------------------------------------------

def _build_file_menu(frame: wx.Frame, file_history: wx.FileHistory) -> wx.Menu:
    m = wx.Menu()

    m.Append(wx.ID_NEW,  "&New\tCtrl+N",        "Create a new document")
    m.Append(wx.ID_OPEN, "&Open...\tCtrl+O",    "Open an existing document")
    m.AppendSeparator()
    m.Append(wx.ID_SAVE,    "&Save\tCtrl+S",            "Save the current document")
    m.Append(wx.ID_SAVEAS,  "Save &As...\tCtrl+Shift+S","Save the document with a new name")
    m.AppendSeparator()

    # Recent Files sub-menu built from wx.FileHistory
    recent_menu = wx.Menu()
    file_history.UseMenu(recent_menu)
    file_history.AddFilesToMenu(recent_menu)
    m.AppendSubMenu(recent_menu, "&Recent Files", "Recently opened documents")
    m.AppendSeparator()

    m.Append(ID.ID_FILE_PAGE_SETUP,    "Page Set&up...",          "Configure page margins and size")
    m.Append(ID.ID_FILE_PRINT_PREVIEW, "Print Pre&view",          "Preview the document before printing")
    m.Append(wx.ID_PRINT,              "&Print...\tCtrl+P",       "Print the current document")
    m.AppendSeparator()
    m.Append(wx.ID_EXIT, "E&xit\tAlt+F4", "Exit ArcScan")

    # Bind events
    frame.Bind(wx.EVT_MENU, frame.on_file_new,          id=wx.ID_NEW)
    frame.Bind(wx.EVT_MENU, frame.on_file_open,         id=wx.ID_OPEN)
    frame.Bind(wx.EVT_MENU, frame.on_file_save,         id=wx.ID_SAVE)
    frame.Bind(wx.EVT_MENU, frame.on_file_save_as,      id=wx.ID_SAVEAS)
    frame.Bind(wx.EVT_MENU, frame.on_file_page_setup,   id=ID.ID_FILE_PAGE_SETUP)
    frame.Bind(wx.EVT_MENU, frame.on_file_print_preview,id=ID.ID_FILE_PRINT_PREVIEW)
    frame.Bind(wx.EVT_MENU, frame.on_file_print,        id=wx.ID_PRINT)
    frame.Bind(wx.EVT_MENU, frame.on_file_exit,         id=wx.ID_EXIT)
    frame.Bind(wx.EVT_MENU_RANGE, frame.on_file_history,
               id=wx.ID_FILE1, id2=wx.ID_FILE9)

    return m


def _build_edit_menu(frame: wx.Frame) -> wx.Menu:
    m = wx.Menu()

    m.Append(wx.ID_UNDO,      "&Undo\tCtrl+Z",              "Undo the last action")
    m.Append(wx.ID_REDO,      "&Redo\tCtrl+Y",              "Redo the previously undone action")
    m.AppendSeparator()
    m.Append(wx.ID_CUT,       "Cu&t\tCtrl+X",               "Cut the selection to clipboard")
    m.Append(wx.ID_COPY,      "&Copy\tCtrl+C",              "Copy the selection to clipboard")
    m.Append(wx.ID_PASTE,     "&Paste\tCtrl+V",             "Paste from clipboard")
    m.Append(ID.ID_EDIT_PASTE_SPECIAL,
                              "Paste S&pecial...\tCtrl+Shift+V",
                              "Paste with formatting options")
    m.AppendSeparator()
    m.Append(wx.ID_SELECTALL, "Select &All\tCtrl+A",        "Select the entire document")
    m.AppendSeparator()
    m.Append(wx.ID_FIND,      "&Find...\tCtrl+F",           "Find text in the document")
    m.Append(ID.ID_EDIT_FIND_REPLACE,
                              "Find && &Replace...\tCtrl+H",
                              "Find and replace text")

    frame.Bind(wx.EVT_MENU, frame.on_edit_undo,         id=wx.ID_UNDO)
    frame.Bind(wx.EVT_MENU, frame.on_edit_redo,         id=wx.ID_REDO)
    frame.Bind(wx.EVT_MENU, frame.on_edit_cut,          id=wx.ID_CUT)
    frame.Bind(wx.EVT_MENU, frame.on_edit_copy,         id=wx.ID_COPY)
    frame.Bind(wx.EVT_MENU, frame.on_edit_paste,        id=wx.ID_PASTE)
    frame.Bind(wx.EVT_MENU, frame.on_edit_paste_special,id=ID.ID_EDIT_PASTE_SPECIAL)
    frame.Bind(wx.EVT_MENU, frame.on_edit_select_all,   id=wx.ID_SELECTALL)
    frame.Bind(wx.EVT_MENU, frame.on_edit_find,         id=wx.ID_FIND)
    frame.Bind(wx.EVT_MENU, frame.on_edit_find_replace, id=ID.ID_EDIT_FIND_REPLACE)

    return m


def _build_view_menu(frame: wx.Frame) -> wx.Menu:
    m = wx.Menu()

    # Toolbars sub-menu
    tb_menu = wx.Menu()
    tb_menu.AppendCheckItem(ID.ID_VIEW_TOOLBAR_STANDARD,   "&Standard Toolbar",
                            "Show or hide the Standard toolbar")
    tb_menu.AppendCheckItem(ID.ID_VIEW_TOOLBAR_FORMATTING, "&Formatting Toolbar",
                            "Show or hide the Formatting toolbar")
    m.AppendSubMenu(tb_menu, "&Toolbars", "Show or hide toolbars")

    m.AppendCheckItem(ID.ID_VIEW_STATUSBAR, "Status &Bar",
                      "Show or hide the status bar")
    m.AppendSeparator()

    m.AppendRadioItem(ID.ID_VIEW_DRAFT,   "&Draft View",   "Switch to Draft view")
    m.AppendRadioItem(ID.ID_VIEW_PRINT,   "&Print View",   "Switch to Print view")
    m.AppendRadioItem(ID.ID_VIEW_WEB,     "&Web View",     "Switch to Web view")
    m.AppendRadioItem(ID.ID_VIEW_OUTLINE, "&Outline View", "Switch to Outline view")
    m.AppendSeparator()

    m.Append(ID.ID_ZOOM_IN,    "Zoom &In\tCtrl++",    "Increase zoom level")
    m.Append(ID.ID_ZOOM_OUT,   "Zoom &Out\tCtrl+-",   "Decrease zoom level")
    m.Append(ID.ID_ZOOM_RESET, "&Reset Zoom\tCtrl+0", "Reset zoom to 100%")

    frame.Bind(wx.EVT_MENU, frame.on_view_toolbar_standard,
               id=ID.ID_VIEW_TOOLBAR_STANDARD)
    frame.Bind(wx.EVT_MENU, frame.on_view_toolbar_formatting,
               id=ID.ID_VIEW_TOOLBAR_FORMATTING)
    frame.Bind(wx.EVT_MENU, frame.on_view_statusbar,
               id=ID.ID_VIEW_STATUSBAR)
    frame.Bind(wx.EVT_MENU, frame.on_view_mode,  id=ID.ID_VIEW_DRAFT)
    frame.Bind(wx.EVT_MENU, frame.on_view_mode,  id=ID.ID_VIEW_PRINT)
    frame.Bind(wx.EVT_MENU, frame.on_view_mode,  id=ID.ID_VIEW_WEB)
    frame.Bind(wx.EVT_MENU, frame.on_view_mode,  id=ID.ID_VIEW_OUTLINE)
    frame.Bind(wx.EVT_MENU, frame.on_zoom_in,    id=ID.ID_ZOOM_IN)
    frame.Bind(wx.EVT_MENU, frame.on_zoom_out,   id=ID.ID_ZOOM_OUT)
    frame.Bind(wx.EVT_MENU, frame.on_zoom_reset, id=ID.ID_ZOOM_RESET)

    return m


def _build_insert_menu(frame: wx.Frame) -> wx.Menu:
    m = wx.Menu()

    m.Append(ID.ID_INSERT_TABLE,      "&Table...",               "Insert a table")
    m.AppendSeparator()
    m.Append(ID.ID_INSERT_TAB_STOP,   "Ta&b Stop",               "Insert a tab stop")
    m.Append(ID.ID_INSERT_PARA,       "&Paragraph Break",        "Insert a paragraph break")
    m.Append(ID.ID_INSERT_PAGE_BREAK, "Page &Break",             "Insert a page break")
    m.AppendSeparator()
    m.Append(ID.ID_INSERT_IMAGE,      "&Image...",               "Insert an image")
    m.Append(ID.ID_INSERT_SYMBOL,     "&Symbol...",              "Insert a special symbol")
    m.Append(ID.ID_INSERT_HYPERLINK,  "&Hyperlink...\tCtrl+K",   "Insert or edit a hyperlink")
    m.AppendSeparator()
    m.Append(ID.ID_INSERT_FOOTNOTE,   "&Footnote",               "Insert a footnote")
    m.Append(ID.ID_INSERT_ENDNOTE,    "&Endnote",                "Insert an endnote")
    m.AppendSeparator()
    m.Append(ID.ID_INSERT_DATETIME,   "&Date/Time...",           "Insert the current date and/or time")

    frame.Bind(wx.EVT_MENU, frame.on_insert_table,      id=ID.ID_INSERT_TABLE)
    frame.Bind(wx.EVT_MENU, frame.on_insert_tab_stop,   id=ID.ID_INSERT_TAB_STOP)
    frame.Bind(wx.EVT_MENU, frame.on_insert_para,       id=ID.ID_INSERT_PARA)
    frame.Bind(wx.EVT_MENU, frame.on_insert_page_break, id=ID.ID_INSERT_PAGE_BREAK)
    frame.Bind(wx.EVT_MENU, frame.on_insert_image,      id=ID.ID_INSERT_IMAGE)
    frame.Bind(wx.EVT_MENU, frame.on_insert_symbol,     id=ID.ID_INSERT_SYMBOL)
    frame.Bind(wx.EVT_MENU, frame.on_insert_hyperlink,  id=ID.ID_INSERT_HYPERLINK)
    frame.Bind(wx.EVT_MENU, frame.on_insert_footnote,   id=ID.ID_INSERT_FOOTNOTE)
    frame.Bind(wx.EVT_MENU, frame.on_insert_endnote,    id=ID.ID_INSERT_ENDNOTE)
    frame.Bind(wx.EVT_MENU, frame.on_insert_datetime,   id=ID.ID_INSERT_DATETIME)

    return m


def _build_format_menu(frame: wx.Frame) -> wx.Menu:
    m = wx.Menu()

    # Store references so EVT_MENU_OPEN can directly set the check state.
    # EVT_UPDATE_UI alone is not reliable for these IDs on Windows because
    # RICHEDIT50W intercepts the standard wx stock-ID update events.
    frame._mi_bold      = m.AppendCheckItem(ID.ID_FORMAT_BOLD,      "&Bold\tCtrl+B",      "Apply bold formatting")
    frame._mi_italic    = m.AppendCheckItem(ID.ID_FORMAT_ITALIC,    "&Italic\tCtrl+I",    "Apply italic formatting")
    frame._mi_underline = m.AppendCheckItem(ID.ID_FORMAT_UNDERLINE, "&Underline\tCtrl+U", "Apply underline formatting")
    m.Append(ID.ID_FORMAT_STRIKETHROUGH,
                           "Strike&through\tCtrl+Shift+K","Apply strikethrough formatting")
    m.AppendSeparator()
    m.Append(ID.ID_FORMAT_FONT, "&Font...",               "Open the Font dialog")
    m.Append(ID.ID_FORMAT_PARAGRAPH,
                           "&Paragraph...",               "Open the Paragraph dialog")
    m.Append(ID.ID_FORMAT_BULLETS_NUMBERING,
                           "&Bullets and Numbering...",   "Open the Bullets and Numbering dialog")
    m.Append(ID.ID_FORMAT_BORDERS_SHADING,
                           "B&orders and Shading...",     "Open the Borders and Shading dialog")
    m.AppendSeparator()
    m.Append(ID.ID_FORMAT_STYLES, "&Styles...",           "Manage paragraph and character styles")

    frame.Bind(wx.EVT_MENU, frame.on_format_bold,            id=ID.ID_FORMAT_BOLD)
    frame.Bind(wx.EVT_MENU, frame.on_format_italic,          id=ID.ID_FORMAT_ITALIC)
    frame.Bind(wx.EVT_MENU, frame.on_format_underline,       id=ID.ID_FORMAT_UNDERLINE)
    frame.Bind(wx.EVT_MENU, frame.on_format_strikethrough,   id=ID.ID_FORMAT_STRIKETHROUGH)
    frame.Bind(wx.EVT_MENU, frame.on_format_font,            id=ID.ID_FORMAT_FONT)
    frame.Bind(wx.EVT_MENU, frame.on_format_paragraph,       id=ID.ID_FORMAT_PARAGRAPH)
    frame.Bind(wx.EVT_MENU, frame.on_format_bullets,         id=ID.ID_FORMAT_BULLETS_NUMBERING)
    frame.Bind(wx.EVT_MENU, frame.on_format_borders,         id=ID.ID_FORMAT_BORDERS_SHADING)
    frame.Bind(wx.EVT_MENU, frame.on_format_styles,          id=ID.ID_FORMAT_STYLES)

    return m


def _build_tools_menu(frame: wx.Frame) -> wx.Menu:
    m = wx.Menu()

    m.Append(ID.ID_TOOLS_SPELL_CHECK,
                              "&Spell Check\tF7",              "Check spelling in the document")
    m.Append(ID.ID_TOOLS_DICT_LOOKUP,
                              "&Dictionary Lookup\tCtrl+Shift+D",
                              "Look up the selected word in the dictionary")
    m.AppendSeparator()
    m.Append(ID.ID_TOOLS_WORD_COUNT,
                              "&Word Count...\tCtrl+Shift+W",  "Show word and character counts")
    m.AppendSeparator()
    m.Append(ID.ID_TOOLS_PREFERENCES,
                              "&Preferences...\tCtrl+,",       "Open the Preferences dialog")

    frame.Bind(wx.EVT_MENU, frame.on_tools_spell_check,   id=ID.ID_TOOLS_SPELL_CHECK)
    frame.Bind(wx.EVT_MENU, frame.on_tools_dict_lookup,   id=ID.ID_TOOLS_DICT_LOOKUP)
    frame.Bind(wx.EVT_MENU, frame.on_tools_word_count,    id=ID.ID_TOOLS_WORD_COUNT)
    frame.Bind(wx.EVT_MENU, frame.on_tools_preferences,   id=ID.ID_TOOLS_PREFERENCES)

    return m


def _build_help_menu(frame: wx.Frame) -> wx.Menu:
    m = wx.Menu()

    m.Append(ID.ID_HELP_MANUAL,      "&User Manual\tF1",       "Open the ArcScan user manual")
    m.Append(ID.ID_HELP_QUICK_START, "&Quick Start Guide",     "Open the Quick Start Guide")
    m.Append(ID.ID_HELP_KEYSTROKES,  "&Keystroke Reference",   "View all keyboard shortcuts")
    m.AppendSeparator()
    m.Append(wx.ID_ABOUT,            "&About ArcScan",         "About this application")

    frame.Bind(wx.EVT_MENU, frame.on_help_manual,      id=ID.ID_HELP_MANUAL)
    frame.Bind(wx.EVT_MENU, frame.on_help_quick_start, id=ID.ID_HELP_QUICK_START)
    frame.Bind(wx.EVT_MENU, frame.on_help_keystrokes,  id=ID.ID_HELP_KEYSTROKES)
    frame.Bind(wx.EVT_MENU, frame.on_help_about,       id=wx.ID_ABOUT)

    return m
