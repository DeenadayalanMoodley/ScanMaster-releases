"""ArcScan menu bar — File, Edit, View, Insert, Format, Pages, Speech, Scan, Tools, Help.

All standard actions use wx.ID_* where wx provides them so that the platform
maps the correct accessible role/name automatically.  Custom IDs are imported
from arcscan.ids.

Mnemonics (&) are set on every item; keyboard accelerators are set on
frequently used actions.  This ensures the application is fully operable
without a pointing device.
"""

import wx

from arcscan import ids as ID


def build_menubar(frame: wx.Frame, file_history: wx.FileHistory) -> wx.MenuBar:
    """Construct and return a fully populated wx.MenuBar."""
    mb = wx.MenuBar()

    mb.Append(_build_file_menu(frame, file_history), "&File")
    mb.Append(_build_edit_menu(frame),   "&Edit")
    mb.Append(_build_view_menu(frame),   "&View")
    mb.Append(_build_insert_menu(frame), "&Insert")
    mb.Append(_build_format_menu(frame), "F&ormat")
    mb.Append(_build_pages_menu(frame),  "&Pages")
    mb.Append(_build_speech_menu(frame), "S&peech")
    mb.Append(_build_scan_menu(frame),   "Sc&an")
    mb.Append(_build_tools_menu(frame),  "&Tools")
    mb.Append(_build_help_menu(frame),   "&Help")

    return mb


# ---------------------------------------------------------------------------
# Private builders
# ---------------------------------------------------------------------------

def _build_file_menu(frame: wx.Frame, file_history: wx.FileHistory) -> wx.Menu:
    m = wx.Menu()

    m.Append(wx.ID_NEW,  "&New\tCtrl+N",        "Create a new document in a new tab")
    m.Append(wx.ID_OPEN, "&Open...\tCtrl+O",    "Open an existing document")
    m.Append(ID.ID_FILE_CLOSE_TAB,
                         "&Close Tab\tCtrl+W",   "Close the current document tab")
    m.AppendSeparator()
    m.Append(wx.ID_SAVE,    "&Save\tCtrl+S",             "Save the current document")
    m.Append(wx.ID_SAVEAS,  "Save &As...\tCtrl+Shift+S", "Save with a new name or format")
    m.AppendSeparator()

    recent_menu = wx.Menu()
    file_history.UseMenu(recent_menu)
    file_history.AddFilesToMenu(recent_menu)
    m.AppendSubMenu(recent_menu, "&Recent Files", "Recently opened documents")
    m.AppendSeparator()

    m.Append(ID.ID_FILE_PAGE_SETUP,    "Page Set&up...",          "Configure page margins and size")
    m.Append(ID.ID_FILE_PRINT_PREVIEW, "Print Pre&view",          "Preview before printing")
    m.Append(wx.ID_PRINT,              "&Print...\tCtrl+P",       "Print the current document")
    m.AppendSeparator()
    m.Append(wx.ID_EXIT, "E&xit\tAlt+F4", "Exit ArcScan")

    frame.Bind(wx.EVT_MENU, frame.on_file_new,           id=wx.ID_NEW)
    frame.Bind(wx.EVT_MENU, frame.on_file_open,          id=wx.ID_OPEN)
    frame.Bind(wx.EVT_MENU, frame.on_file_close_tab,     id=ID.ID_FILE_CLOSE_TAB)
    frame.Bind(wx.EVT_MENU, frame.on_file_save,          id=wx.ID_SAVE)
    frame.Bind(wx.EVT_MENU, frame.on_file_save_as,       id=wx.ID_SAVEAS)
    frame.Bind(wx.EVT_MENU, frame.on_file_page_setup,    id=ID.ID_FILE_PAGE_SETUP)
    frame.Bind(wx.EVT_MENU, frame.on_file_print_preview, id=ID.ID_FILE_PRINT_PREVIEW)
    frame.Bind(wx.EVT_MENU, frame.on_file_print,         id=wx.ID_PRINT)
    frame.Bind(wx.EVT_MENU, frame.on_file_exit,          id=wx.ID_EXIT)
    frame.Bind(wx.EVT_MENU_RANGE, frame.on_file_history,
               id=wx.ID_FILE1, id2=wx.ID_FILE9)

    return m


def _build_edit_menu(frame: wx.Frame) -> wx.Menu:
    m = wx.Menu()

    m.Append(wx.ID_UNDO,      "&Undo\tCtrl+Z",              "Undo the last action")
    m.Append(wx.ID_REDO,      "&Redo\tCtrl+Y",              "Redo the last undone action")
    m.AppendSeparator()
    m.Append(wx.ID_CUT,       "Cu&t\tCtrl+X",               "Cut to clipboard")
    m.Append(wx.ID_COPY,      "&Copy\tCtrl+C",              "Copy to clipboard")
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
    m.Append(ID.ID_EDIT_GO_TO_PAGE,
                              "&Go to Page...\tCtrl+G",     "Jump to a specific page number")

    frame.Bind(wx.EVT_MENU, frame.on_edit_undo,           id=wx.ID_UNDO)
    frame.Bind(wx.EVT_MENU, frame.on_edit_redo,           id=wx.ID_REDO)
    frame.Bind(wx.EVT_MENU, frame.on_edit_cut,            id=wx.ID_CUT)
    frame.Bind(wx.EVT_MENU, frame.on_edit_copy,           id=wx.ID_COPY)
    frame.Bind(wx.EVT_MENU, frame.on_edit_paste,          id=wx.ID_PASTE)
    frame.Bind(wx.EVT_MENU, frame.on_edit_paste_special,  id=ID.ID_EDIT_PASTE_SPECIAL)
    frame.Bind(wx.EVT_MENU, frame.on_edit_select_all,     id=wx.ID_SELECTALL)
    frame.Bind(wx.EVT_MENU, frame.on_edit_find,           id=wx.ID_FIND)
    frame.Bind(wx.EVT_MENU, frame.on_edit_find_replace,   id=ID.ID_EDIT_FIND_REPLACE)
    frame.Bind(wx.EVT_MENU, frame.on_pages_goto,          id=ID.ID_EDIT_GO_TO_PAGE)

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
    m.AppendCheckItem(ID.ID_VIEW_SIDEBAR, "&Page Sidebar",
                      "Show or hide the page navigation sidebar")
    m.AppendSeparator()

    # Continuous document view toggle
    m.AppendCheckItem(ID.ID_VIEW_CONTINUOUS, "C&ontinuous Document\tCtrl+Alt+V",
                      "Display all pages in one scrollable view")
    m.AppendSeparator()

    # Document view modes (image, text, both)
    m.AppendRadioItem(ID.ID_VIEW_MODE_TEXT,  "&Text View",         "Show text editor only")
    m.AppendRadioItem(ID.ID_VIEW_MODE_IMAGE, "&Image View",        "Show scanned image only")
    m.AppendRadioItem(ID.ID_VIEW_MODE_BOTH,  "Image && &Text View","Show image and text side by side")
    m.AppendSeparator()

    m.Append(ID.ID_ZOOM_IN,    "Zoom &In\tCtrl++",    "Increase zoom level")
    m.Append(ID.ID_ZOOM_OUT,   "Zoom &Out\tCtrl+-",   "Decrease zoom level")
    m.Append(ID.ID_ZOOM_RESET, "&Reset Zoom\tCtrl+0", "Reset zoom to 100%")

    frame.Bind(wx.EVT_MENU, frame.on_view_toolbar_standard,
               id=ID.ID_VIEW_TOOLBAR_STANDARD)
    frame.Bind(wx.EVT_MENU, frame.on_view_toolbar_formatting,
               id=ID.ID_VIEW_TOOLBAR_FORMATTING)
    frame.Bind(wx.EVT_MENU, frame.on_view_statusbar,    id=ID.ID_VIEW_STATUSBAR)
    frame.Bind(wx.EVT_MENU, frame.on_view_sidebar,      id=ID.ID_VIEW_SIDEBAR)
    frame.Bind(wx.EVT_MENU, frame.on_view_continuous,   id=ID.ID_VIEW_CONTINUOUS)
    frame.Bind(wx.EVT_MENU, frame.on_view_mode_text,    id=ID.ID_VIEW_MODE_TEXT)
    frame.Bind(wx.EVT_MENU, frame.on_view_mode_image,   id=ID.ID_VIEW_MODE_IMAGE)
    frame.Bind(wx.EVT_MENU, frame.on_view_mode_both,    id=ID.ID_VIEW_MODE_BOTH)
    frame.Bind(wx.EVT_MENU, frame.on_zoom_in,           id=ID.ID_ZOOM_IN)
    frame.Bind(wx.EVT_MENU, frame.on_zoom_out,          id=ID.ID_ZOOM_OUT)
    frame.Bind(wx.EVT_MENU, frame.on_zoom_reset,        id=ID.ID_ZOOM_RESET)

    return m


def _build_insert_menu(frame: wx.Frame) -> wx.Menu:
    m = wx.Menu()

    m.Append(ID.ID_INSERT_TABLE,      "&Table...",               "Insert a table")
    m.AppendSeparator()
    m.Append(ID.ID_INSERT_TAB_STOP,   "Ta&b Stop",               "Insert a tab stop")
    m.Append(ID.ID_INSERT_PARA,       "&Paragraph Break",        "Insert a paragraph break")
    m.Append(ID.ID_INSERT_PAGE_BREAK, "Page &Break",             "Insert a page break marker")
    m.AppendSeparator()
    m.Append(ID.ID_INSERT_IMAGE,      "&Image...",               "Insert an inline image")
    m.Append(ID.ID_INSERT_SYMBOL,     "&Symbol...",              "Insert a special character")
    m.Append(ID.ID_INSERT_HYPERLINK,  "&Hyperlink...\tCtrl+K",   "Insert or edit a hyperlink")
    m.AppendSeparator()
    m.Append(ID.ID_INSERT_FOOTNOTE,   "&Footnote",               "Insert a footnote")
    m.Append(ID.ID_INSERT_ENDNOTE,    "&Endnote",                "Insert an endnote")
    m.AppendSeparator()
    m.Append(ID.ID_INSERT_HEADER_FOOTER,
                              "H&eader and Footer...",           "Edit the document header and footer")
    m.Append(ID.ID_INSERT_DATETIME,   "&Date/Time...",           "Insert the current date and time")

    frame.Bind(wx.EVT_MENU, frame.on_insert_table,         id=ID.ID_INSERT_TABLE)
    frame.Bind(wx.EVT_MENU, frame.on_insert_tab_stop,      id=ID.ID_INSERT_TAB_STOP)
    frame.Bind(wx.EVT_MENU, frame.on_insert_para,          id=ID.ID_INSERT_PARA)
    frame.Bind(wx.EVT_MENU, frame.on_insert_page_break,    id=ID.ID_INSERT_PAGE_BREAK)
    frame.Bind(wx.EVT_MENU, frame.on_insert_image,         id=ID.ID_INSERT_IMAGE)
    frame.Bind(wx.EVT_MENU, frame.on_insert_symbol,        id=ID.ID_INSERT_SYMBOL)
    frame.Bind(wx.EVT_MENU, frame.on_insert_hyperlink,     id=ID.ID_INSERT_HYPERLINK)
    frame.Bind(wx.EVT_MENU, frame.on_insert_footnote,      id=ID.ID_INSERT_FOOTNOTE)
    frame.Bind(wx.EVT_MENU, frame.on_insert_endnote,       id=ID.ID_INSERT_ENDNOTE)
    frame.Bind(wx.EVT_MENU, frame.on_insert_header_footer, id=ID.ID_INSERT_HEADER_FOOTER)
    frame.Bind(wx.EVT_MENU, frame.on_insert_datetime,      id=ID.ID_INSERT_DATETIME)

    return m


def _build_format_menu(frame: wx.Frame) -> wx.Menu:
    m = wx.Menu()

    frame._mi_bold        = m.AppendCheckItem(ID.ID_FORMAT_BOLD,        "&Bold\tCtrl+B",           "Toggle bold")
    frame._mi_italic      = m.AppendCheckItem(ID.ID_FORMAT_ITALIC,      "&Italic\tCtrl+I",         "Toggle italic")
    frame._mi_underline   = m.AppendCheckItem(ID.ID_FORMAT_UNDERLINE,   "&Underline\tCtrl+U",      "Toggle underline")
    frame._mi_super       = m.AppendCheckItem(ID.ID_FORMAT_SUPERSCRIPT, "Su&perscript\tCtrl+Shift+=", "Toggle superscript")
    frame._mi_sub         = m.AppendCheckItem(ID.ID_FORMAT_SUBSCRIPT,   "Su&bscript\tCtrl+=",      "Toggle subscript")
    m.Append(ID.ID_FORMAT_STRIKETHROUGH,
                           "Strike&through\tCtrl+Shift+K",              "Toggle strikethrough")
    m.AppendSeparator()
    m.Append(ID.ID_FORMAT_COLOUR,
                           "Text &Colour...",                            "Set text foreground colour")
    m.Append(ID.ID_FORMAT_HIGHLIGHT,
                           "&Highlight Colour...",                       "Set text background highlight colour")
    m.AppendSeparator()
    m.Append(ID.ID_FORMAT_FONT,      "&Font...",              "Open the Font dialog")
    m.Append(ID.ID_FORMAT_PARAGRAPH, "&Paragraph...",         "Open the Paragraph dialog")
    m.Append(ID.ID_FORMAT_BULLETS_NUMBERING,
                           "&Bullets and Numbering...",       "Choose bullet or numbered list style")
    m.Append(ID.ID_FORMAT_BORDERS_SHADING,
                           "B&orders and Shading...",         "Borders and shading")
    m.AppendSeparator()
    m.Append(ID.ID_FORMAT_STYLES,    "&Styles...",            "Manage paragraph and character styles")

    frame.Bind(wx.EVT_MENU, frame.on_format_bold,          id=ID.ID_FORMAT_BOLD)
    frame.Bind(wx.EVT_MENU, frame.on_format_italic,        id=ID.ID_FORMAT_ITALIC)
    frame.Bind(wx.EVT_MENU, frame.on_format_underline,     id=ID.ID_FORMAT_UNDERLINE)
    frame.Bind(wx.EVT_MENU, frame.on_format_superscript,   id=ID.ID_FORMAT_SUPERSCRIPT)
    frame.Bind(wx.EVT_MENU, frame.on_format_subscript,     id=ID.ID_FORMAT_SUBSCRIPT)
    frame.Bind(wx.EVT_MENU, frame.on_format_strikethrough, id=ID.ID_FORMAT_STRIKETHROUGH)
    frame.Bind(wx.EVT_MENU, frame.on_format_colour,        id=ID.ID_FORMAT_COLOUR)
    frame.Bind(wx.EVT_MENU, frame.on_format_highlight,     id=ID.ID_FORMAT_HIGHLIGHT)
    frame.Bind(wx.EVT_MENU, frame.on_format_font,          id=ID.ID_FORMAT_FONT)
    frame.Bind(wx.EVT_MENU, frame.on_format_paragraph,     id=ID.ID_FORMAT_PARAGRAPH)
    frame.Bind(wx.EVT_MENU, frame.on_format_bullets,       id=ID.ID_FORMAT_BULLETS_NUMBERING)
    frame.Bind(wx.EVT_MENU, frame.on_format_borders,       id=ID.ID_FORMAT_BORDERS_SHADING)
    frame.Bind(wx.EVT_MENU, frame.on_format_styles,        id=ID.ID_FORMAT_STYLES)

    frame.Bind(wx.EVT_UPDATE_UI, frame.on_update_ui_superscript, id=ID.ID_FORMAT_SUPERSCRIPT)
    frame.Bind(wx.EVT_UPDATE_UI, frame.on_update_ui_subscript,   id=ID.ID_FORMAT_SUBSCRIPT)

    return m


def _build_pages_menu(frame: wx.Frame) -> wx.Menu:
    m = wx.Menu()

    m.Append(ID.ID_PAGES_NEXT,     "&Next Page\tCtrl+PgDn",     "Go to the next page")
    m.Append(ID.ID_PAGES_PREVIOUS, "&Previous Page\tCtrl+PgUp", "Go to the previous page")
    m.Append(ID.ID_PAGES_FIRST,    "&First Page",               "Go to the first page")
    m.Append(ID.ID_PAGES_LAST,     "&Last Page",                "Go to the last page")
    m.Append(ID.ID_PAGES_GOTO,     "&Go to Page...\tCtrl+G",    "Jump to a specific page")
    m.AppendSeparator()
    m.Append(ID.ID_PAGES_SET_MARKER, "Set Page &Marker\tCtrl+M",
             "Mark this page position for use as a selection anchor")
    m.AppendSeparator()
    m.Append(ID.ID_PAGES_INSERT_AFTER,  "Insert Page &After",  "Insert a new page after the current page")
    m.Append(ID.ID_PAGES_INSERT_BEFORE, "Insert Page &Before", "Insert a new page before the current page")
    m.Append(ID.ID_PAGES_COPY,          "&Copy Page",          "Insert a copy of the current page after it")
    m.Append(ID.ID_PAGES_DELETE,        "&Delete Page",        "Delete the current page")
    m.AppendSeparator()
    m.Append(ID.ID_PAGES_MOVE_UP,   "Move Page &Up\tCtrl+Shift+Up",   "Move the current page up")
    m.Append(ID.ID_PAGES_MOVE_DOWN, "Move Page &Down\tCtrl+Shift+Down","Move the current page down")
    m.Append(ID.ID_PAGES_REORDER,   "&Reorder Pages...",               "Drag-and-drop page reordering")

    frame.Bind(wx.EVT_MENU, frame.on_pages_next,          id=ID.ID_PAGES_NEXT)
    frame.Bind(wx.EVT_MENU, frame.on_pages_previous,      id=ID.ID_PAGES_PREVIOUS)
    frame.Bind(wx.EVT_MENU, frame.on_pages_first,         id=ID.ID_PAGES_FIRST)
    frame.Bind(wx.EVT_MENU, frame.on_pages_last,          id=ID.ID_PAGES_LAST)
    frame.Bind(wx.EVT_MENU, frame.on_pages_goto,          id=ID.ID_PAGES_GOTO)
    frame.Bind(wx.EVT_MENU, frame.on_pages_set_marker,    id=ID.ID_PAGES_SET_MARKER)
    frame.Bind(wx.EVT_MENU, frame.on_pages_insert_after,  id=ID.ID_PAGES_INSERT_AFTER)
    frame.Bind(wx.EVT_MENU, frame.on_pages_insert_before, id=ID.ID_PAGES_INSERT_BEFORE)
    frame.Bind(wx.EVT_MENU, frame.on_pages_copy,          id=ID.ID_PAGES_COPY)
    frame.Bind(wx.EVT_MENU, frame.on_pages_delete,        id=ID.ID_PAGES_DELETE)
    frame.Bind(wx.EVT_MENU, frame.on_pages_move_up,       id=ID.ID_PAGES_MOVE_UP)
    frame.Bind(wx.EVT_MENU, frame.on_pages_move_down,     id=ID.ID_PAGES_MOVE_DOWN)
    frame.Bind(wx.EVT_MENU, frame.on_pages_reorder,       id=ID.ID_PAGES_REORDER)

    return m


def _build_speech_menu(frame: wx.Frame) -> wx.Menu:
    m = wx.Menu()

    m.Append(ID.ID_SPEECH_READ_ALL,       "Read &All\tCtrl+F5",          "Read the entire document aloud")
    m.Append(ID.ID_SPEECH_READ_CURSOR,    "Read from &Cursor\tF5",       "Read from the cursor to end")
    m.Append(ID.ID_SPEECH_STOP,           "&Stop\tEscape",               "Stop reading")
    m.Append(ID.ID_SPEECH_PAUSE,          "&Pause / Resume\tCtrl+Space", "Pause or resume reading")
    m.AppendSeparator()

    # Forward reading at each granularity
    m.Append(ID.ID_SPEECH_READ_CHAR,      "Read &Character",             "Read the character at the cursor")
    m.Append(ID.ID_SPEECH_READ_WORD,      "Read &Word",                  "Read the word at the cursor")
    m.Append(ID.ID_SPEECH_READ_LINE,      "Read &Line",                  "Read the current line")
    m.Append(ID.ID_SPEECH_READ_SENTENCE,  "Read Se&ntence",              "Read the current sentence")
    m.Append(ID.ID_SPEECH_READ_PARAGRAPH, "Read &Paragraph",             "Read the current paragraph")
    m.Append(ID.ID_SPEECH_READ_PAGE,      "Read Pa&ge",                  "Read the current page")
    m.AppendSeparator()

    # Backward navigation
    m.Append(ID.ID_SPEECH_PREV_WORD,      "Previous &Word\tAlt+Left",    "Move to and read the previous word")
    m.Append(ID.ID_SPEECH_NEXT_WORD,      "Ne&xt Word\tAlt+Right",       "Move to and read the next word")
    m.Append(ID.ID_SPEECH_PREV_LINE,      "Previous L&ine\tAlt+Up",      "Move to and read the previous line")
    m.Append(ID.ID_SPEECH_NEXT_LINE,      "Next Li&ne\tAlt+Down",        "Move to and read the next line")
    m.Append(ID.ID_SPEECH_PREV_SENTENCE,  "Previous Se&ntence\tCtrl+Shift+[",
             "Move to and read the previous sentence")
    m.Append(ID.ID_SPEECH_NEXT_SENTENCE,  "Next Sente&nce\tCtrl+Shift+]",
             "Move to and read the next sentence")
    m.Append(ID.ID_SPEECH_PREV_PARAGRAPH, "Previous Para&graph\tCtrl+Shift+{",
             "Move to and read the previous paragraph")
    m.Append(ID.ID_SPEECH_NEXT_PARAGRAPH, "Next Paragr&aph\tCtrl+Shift+}",
             "Move to and read the next paragraph")
    m.AppendSeparator()

    m.Append(ID.ID_SPEECH_SETTINGS, "Speech &Settings...", "Configure voices, rate, pitch, and more")

    frame.Bind(wx.EVT_MENU, frame.on_speech_read_all,        id=ID.ID_SPEECH_READ_ALL)
    frame.Bind(wx.EVT_MENU, frame.on_speech_read_cursor,     id=ID.ID_SPEECH_READ_CURSOR)
    frame.Bind(wx.EVT_MENU, frame.on_speech_stop,            id=ID.ID_SPEECH_STOP)
    frame.Bind(wx.EVT_MENU, frame.on_speech_pause,           id=ID.ID_SPEECH_PAUSE)
    frame.Bind(wx.EVT_MENU, frame.on_speech_read_char,       id=ID.ID_SPEECH_READ_CHAR)
    frame.Bind(wx.EVT_MENU, frame.on_speech_read_word,       id=ID.ID_SPEECH_READ_WORD)
    frame.Bind(wx.EVT_MENU, frame.on_speech_read_line,       id=ID.ID_SPEECH_READ_LINE)
    frame.Bind(wx.EVT_MENU, frame.on_speech_read_sentence,   id=ID.ID_SPEECH_READ_SENTENCE)
    frame.Bind(wx.EVT_MENU, frame.on_speech_read_paragraph,  id=ID.ID_SPEECH_READ_PARAGRAPH)
    frame.Bind(wx.EVT_MENU, frame.on_speech_read_page,       id=ID.ID_SPEECH_READ_PAGE)
    frame.Bind(wx.EVT_MENU, frame.on_speech_prev_word,       id=ID.ID_SPEECH_PREV_WORD)
    frame.Bind(wx.EVT_MENU, frame.on_speech_next_word,       id=ID.ID_SPEECH_NEXT_WORD)
    frame.Bind(wx.EVT_MENU, frame.on_speech_prev_line,       id=ID.ID_SPEECH_PREV_LINE)
    frame.Bind(wx.EVT_MENU, frame.on_speech_next_line,       id=ID.ID_SPEECH_NEXT_LINE)
    frame.Bind(wx.EVT_MENU, frame.on_speech_prev_sentence,   id=ID.ID_SPEECH_PREV_SENTENCE)
    frame.Bind(wx.EVT_MENU, frame.on_speech_next_sentence,   id=ID.ID_SPEECH_NEXT_SENTENCE)
    frame.Bind(wx.EVT_MENU, frame.on_speech_prev_paragraph,  id=ID.ID_SPEECH_PREV_PARAGRAPH)
    frame.Bind(wx.EVT_MENU, frame.on_speech_next_paragraph,  id=ID.ID_SPEECH_NEXT_PARAGRAPH)
    frame.Bind(wx.EVT_MENU, frame.on_speech_settings,        id=ID.ID_SPEECH_SETTINGS)

    return m


def _build_scan_menu(frame: wx.Frame) -> wx.Menu:
    m = wx.Menu()

    # Primary scan entry-point (opens full ScanDialog)
    m.Append(ID.ID_SCAN_DOCUMENT,
             "Scan &Document...\tCtrl+Shift+Q",
             "Open the scan dialog with all options")
    m.AppendSeparator()

    # Operation types
    m.Append(ID.ID_SCAN_ONLY,
             "Scan &Only...",
             "Acquire page images without running OCR")
    m.Append(ID.ID_SCAN_AND_RECOGNIZE,
             "Scan and &Recognize...",
             "Acquire page images and run OCR")
    m.Append(ID.ID_RECOGNIZE_ONLY,
             "Recognize &Pages...",
             "Run OCR on existing image pages")
    m.AppendSeparator()

    # Insertion positions
    m.Append(ID.ID_SCAN_BEFORE,
             "Scan &Before Current Page",
             "Insert scanned page(s) before the current page")
    m.Append(ID.ID_SCAN_AFTER,
             "Scan &After Current Page",
             "Insert scanned page(s) after the current page")
    m.Append(ID.ID_SCAN_AT_BEGIN,
             "Scan at &Beginning",
             "Insert scanned page(s) at the start of the document")
    m.Append(ID.ID_SCAN_AT_END,
             "Scan at &End",
             "Insert scanned page(s) at the end of the document")
    m.AppendSeparator()

    # Camera and language management
    m.Append(ID.ID_SCAN_CAMERA,
             "Capture from &Camera...\tCtrl+Shift+C",
             "Capture a page image using a webcam")
    m.Append(ID.ID_SCAN_OCR_LANG_MGR,
             "Manage OCR &Languages...",
             "Install or remove Tesseract language packs")

    frame.Bind(wx.EVT_MENU, frame.on_scan_document,       id=ID.ID_SCAN_DOCUMENT)
    frame.Bind(wx.EVT_MENU, frame.on_scan_only,           id=ID.ID_SCAN_ONLY)
    frame.Bind(wx.EVT_MENU, frame.on_scan_and_recognize,  id=ID.ID_SCAN_AND_RECOGNIZE)
    frame.Bind(wx.EVT_MENU, frame.on_recognize_only,      id=ID.ID_RECOGNIZE_ONLY)
    frame.Bind(wx.EVT_MENU, frame.on_scan_before,         id=ID.ID_SCAN_BEFORE)
    frame.Bind(wx.EVT_MENU, frame.on_scan_after,          id=ID.ID_SCAN_AFTER)
    frame.Bind(wx.EVT_MENU, frame.on_scan_at_begin,       id=ID.ID_SCAN_AT_BEGIN)
    frame.Bind(wx.EVT_MENU, frame.on_scan_at_end,         id=ID.ID_SCAN_AT_END)
    frame.Bind(wx.EVT_MENU, frame.on_scan_camera,         id=ID.ID_SCAN_CAMERA)
    frame.Bind(wx.EVT_MENU, frame.on_scan_ocr_lang_mgr,  id=ID.ID_SCAN_OCR_LANG_MGR)

    return m


def _build_tools_menu(frame: wx.Frame) -> wx.Menu:
    m = wx.Menu()

    m.Append(ID.ID_TOOLS_SPELL_CHECK,
                              "&Spell Check\tF7",               "Check spelling")
    m.Append(ID.ID_TOOLS_GRAMMAR_CHECK,
                              "&Grammar Check",                 "Check grammar using LanguageTool")
    m.Append(ID.ID_TOOLS_DICT_LOOKUP,
                              "&Dictionary Lookup\tCtrl+Shift+D",
                              "Look up the selected word")
    m.AppendSeparator()
    m.Append(ID.ID_TOOLS_WORD_COUNT,
                              "&Word Count...\tCtrl+Shift+W",   "Show word and character counts")
    m.AppendSeparator()
    m.Append(ID.ID_TOOLS_AUTOCORRECT,
                              "&Autocorrect...",                "Manage autocorrect rules")
    m.Append(ID.ID_TOOLS_AI_ASSISTANT,
                              "&AI Assistant...",               "Ask an AI to rephrase, explain, or summarise")
    m.AppendSeparator()
    m.Append(ID.ID_TOOLS_KEYBOARD_MANAGER,
                              "&Keyboard Manager...\tCtrl+Alt+K",
                              "Customise keyboard shortcuts")
    m.Append(ID.ID_TOOLS_PREFERENCES,
                              "&Preferences...\tCtrl+,",        "Open the Preferences dialog")

    frame.Bind(wx.EVT_MENU, frame.on_tools_spell_check,      id=ID.ID_TOOLS_SPELL_CHECK)
    frame.Bind(wx.EVT_MENU, frame.on_tools_grammar_check,    id=ID.ID_TOOLS_GRAMMAR_CHECK)
    frame.Bind(wx.EVT_MENU, frame.on_tools_dict_lookup,      id=ID.ID_TOOLS_DICT_LOOKUP)
    frame.Bind(wx.EVT_MENU, frame.on_tools_word_count,       id=ID.ID_TOOLS_WORD_COUNT)
    frame.Bind(wx.EVT_MENU, frame.on_tools_autocorrect,      id=ID.ID_TOOLS_AUTOCORRECT)
    frame.Bind(wx.EVT_MENU, frame.on_tools_ai_assistant,     id=ID.ID_TOOLS_AI_ASSISTANT)
    frame.Bind(wx.EVT_MENU, frame.on_tools_keyboard_manager, id=ID.ID_TOOLS_KEYBOARD_MANAGER)
    frame.Bind(wx.EVT_MENU, frame.on_tools_preferences,      id=ID.ID_TOOLS_PREFERENCES)

    return m


def _build_help_menu(frame: wx.Frame) -> wx.Menu:
    m = wx.Menu()

    m.Append(ID.ID_HELP_MANUAL,      "&User Manual\tF1",      "Open the ArcScan user manual")
    m.Append(ID.ID_HELP_QUICK_START, "&Quick Start Guide",    "Open the Quick Start Guide")
    m.Append(ID.ID_HELP_KEYSTROKES,  "&Keystroke Reference",  "View all keyboard shortcuts")
    m.AppendSeparator()
    m.Append(wx.ID_ABOUT,            "&About ArcScan",        "About this application")

    frame.Bind(wx.EVT_MENU, frame.on_help_manual,      id=ID.ID_HELP_MANUAL)
    frame.Bind(wx.EVT_MENU, frame.on_help_quick_start, id=ID.ID_HELP_QUICK_START)
    frame.Bind(wx.EVT_MENU, frame.on_help_keystrokes,  id=ID.ID_HELP_KEYSTROKES)
    frame.Bind(wx.EVT_MENU, frame.on_help_about,       id=wx.ID_ABOUT)

    return m
