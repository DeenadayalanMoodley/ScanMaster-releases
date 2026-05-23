"""Centralised wx ID constants for ArcScan.

Standard wx.ID_* values are used wherever wx provides them.
Custom IDs are allocated here with wx.NewIdRef() so that every
module imports from a single source of truth.
"""

import wx

# ---------------------------------------------------------------------------
# View menu — toolbar toggles
# ---------------------------------------------------------------------------
ID_VIEW_TOOLBAR_STANDARD   = wx.NewIdRef()
ID_VIEW_TOOLBAR_FORMATTING = wx.NewIdRef()
ID_VIEW_STATUSBAR          = wx.NewIdRef()

# ---------------------------------------------------------------------------
# View menu — view modes
# ---------------------------------------------------------------------------
ID_VIEW_DRAFT   = wx.NewIdRef()
ID_VIEW_PRINT   = wx.NewIdRef()
ID_VIEW_WEB     = wx.NewIdRef()
ID_VIEW_OUTLINE = wx.NewIdRef()

# ---------------------------------------------------------------------------
# View menu — zoom
# ---------------------------------------------------------------------------
ID_ZOOM_IN    = wx.NewIdRef()
ID_ZOOM_OUT   = wx.NewIdRef()
ID_ZOOM_RESET = wx.NewIdRef()

# ---------------------------------------------------------------------------
# File menu — items not covered by wx.ID_*
# ---------------------------------------------------------------------------
ID_FILE_PAGE_SETUP    = wx.NewIdRef()
ID_FILE_PRINT_PREVIEW = wx.NewIdRef()

# ---------------------------------------------------------------------------
# Edit menu
# ---------------------------------------------------------------------------
ID_EDIT_PASTE_SPECIAL = wx.NewIdRef()
ID_EDIT_FIND_REPLACE  = wx.NewIdRef()

# ---------------------------------------------------------------------------
# Insert menu
# ---------------------------------------------------------------------------
ID_INSERT_TABLE     = wx.NewIdRef()
ID_INSERT_TAB_STOP  = wx.NewIdRef()
ID_INSERT_PARA      = wx.NewIdRef()
ID_INSERT_PAGE_BREAK = wx.NewIdRef()
ID_INSERT_IMAGE     = wx.NewIdRef()
ID_INSERT_SYMBOL    = wx.NewIdRef()
ID_INSERT_HYPERLINK = wx.NewIdRef()
ID_INSERT_FOOTNOTE  = wx.NewIdRef()
ID_INSERT_ENDNOTE   = wx.NewIdRef()
ID_INSERT_DATETIME  = wx.NewIdRef()

# ---------------------------------------------------------------------------
# Format menu
# ---------------------------------------------------------------------------
# Bold/Italic/Underline intentionally use custom IDs rather than wx.ID_BOLD
# etc.  wx.ID_BOLD/ITALIC/UNDERLINE are wxWidgets stock IDs: when they appear
# in a menu command and the TextCtrl (RICHEDIT50W) has focus, wx routes the
# WM_COMMAND to the TextCtrl first, which intercepts and consumes them before
# our frame handler is ever reached.  Custom IDs bypass that routing entirely.
ID_FORMAT_BOLD          = wx.NewIdRef()
ID_FORMAT_ITALIC        = wx.NewIdRef()
ID_FORMAT_UNDERLINE     = wx.NewIdRef()
ID_FORMAT_STRIKETHROUGH     = wx.NewIdRef()
ID_FORMAT_SUPERSCRIPT       = wx.NewIdRef()
ID_FORMAT_SUBSCRIPT         = wx.NewIdRef()
ID_FORMAT_COLOUR            = wx.NewIdRef()
ID_FORMAT_HIGHLIGHT         = wx.NewIdRef()
ID_FORMAT_FONT              = wx.NewIdRef()
ID_FORMAT_PARAGRAPH         = wx.NewIdRef()
ID_FORMAT_BULLETS_NUMBERING = wx.NewIdRef()
ID_FORMAT_BORDERS_SHADING   = wx.NewIdRef()
ID_FORMAT_STYLES            = wx.NewIdRef()

# ---------------------------------------------------------------------------
# Insert menu — header / footer
# ---------------------------------------------------------------------------
ID_INSERT_HEADER_FOOTER = wx.NewIdRef()

# ---------------------------------------------------------------------------
# Tools menu
# ---------------------------------------------------------------------------
ID_TOOLS_SPELL_CHECK      = wx.NewIdRef()
ID_TOOLS_GRAMMAR_CHECK    = wx.NewIdRef()
ID_TOOLS_DICT_LOOKUP      = wx.NewIdRef()
ID_TOOLS_WORD_COUNT       = wx.NewIdRef()
ID_TOOLS_AUTOCORRECT      = wx.NewIdRef()
ID_TOOLS_KEYBOARD_MANAGER = wx.NewIdRef()
ID_TOOLS_AI_ASSISTANT     = wx.NewIdRef()
ID_TOOLS_PREFERENCES      = wx.NewIdRef()

# ---------------------------------------------------------------------------
# Pages menu
# ---------------------------------------------------------------------------
ID_PAGES_NEXT          = wx.NewIdRef()
ID_PAGES_PREVIOUS      = wx.NewIdRef()
ID_PAGES_FIRST         = wx.NewIdRef()
ID_PAGES_LAST          = wx.NewIdRef()
ID_PAGES_GOTO          = wx.NewIdRef()
ID_PAGES_INSERT_AFTER  = wx.NewIdRef()
ID_PAGES_INSERT_BEFORE = wx.NewIdRef()
ID_PAGES_DELETE        = wx.NewIdRef()
ID_PAGES_COPY          = wx.NewIdRef()
ID_PAGES_MOVE_UP       = wx.NewIdRef()
ID_PAGES_MOVE_DOWN     = wx.NewIdRef()
ID_PAGES_REORDER       = wx.NewIdRef()

# ---------------------------------------------------------------------------
# Speech menu
# ---------------------------------------------------------------------------
ID_SPEECH_READ_ALL       = wx.NewIdRef()
ID_SPEECH_READ_CURSOR    = wx.NewIdRef()
ID_SPEECH_STOP           = wx.NewIdRef()
ID_SPEECH_PAUSE          = wx.NewIdRef()
ID_SPEECH_READ_CHAR      = wx.NewIdRef()
ID_SPEECH_READ_WORD      = wx.NewIdRef()
ID_SPEECH_READ_LINE      = wx.NewIdRef()
ID_SPEECH_READ_SENTENCE  = wx.NewIdRef()
ID_SPEECH_READ_PARAGRAPH = wx.NewIdRef()
ID_SPEECH_READ_PAGE      = wx.NewIdRef()
ID_SPEECH_SETTINGS       = wx.NewIdRef()

# ---------------------------------------------------------------------------
# Scan menu
# ---------------------------------------------------------------------------
ID_SCAN_DOCUMENT       = wx.NewIdRef()
ID_SCAN_CAMERA         = wx.NewIdRef()
ID_SCAN_ONLY           = wx.NewIdRef()   # Acquire images, no OCR
ID_SCAN_AND_RECOGNIZE  = wx.NewIdRef()   # Acquire images + OCR
ID_RECOGNIZE_ONLY      = wx.NewIdRef()   # OCR existing images (opens OcrRunnerDialog)
ID_SCAN_BEFORE         = wx.NewIdRef()   # Insert scanned page before current
ID_SCAN_AFTER          = wx.NewIdRef()   # Insert scanned page after current
ID_SCAN_AT_BEGIN       = wx.NewIdRef()   # Insert at document beginning
ID_SCAN_AT_END         = wx.NewIdRef()   # Insert at document end
ID_SCAN_OCR_LANG_MGR   = wx.NewIdRef()   # Manage OCR language packs

# ---------------------------------------------------------------------------
# Speech menu — bidirectional navigation
# ---------------------------------------------------------------------------
ID_SPEECH_PREV_WORD      = wx.NewIdRef()
ID_SPEECH_NEXT_WORD      = wx.NewIdRef()
ID_SPEECH_PREV_LINE      = wx.NewIdRef()
ID_SPEECH_NEXT_LINE      = wx.NewIdRef()
ID_SPEECH_PREV_SENTENCE  = wx.NewIdRef()
ID_SPEECH_NEXT_SENTENCE  = wx.NewIdRef()
ID_SPEECH_PREV_PARAGRAPH = wx.NewIdRef()
ID_SPEECH_NEXT_PARAGRAPH = wx.NewIdRef()

# ---------------------------------------------------------------------------
# View menu — page sidebar and document view modes
# ---------------------------------------------------------------------------
ID_VIEW_SIDEBAR      = wx.NewIdRef()
ID_VIEW_MODE_IMAGE   = wx.NewIdRef()
ID_VIEW_MODE_TEXT    = wx.NewIdRef()
ID_VIEW_MODE_BOTH    = wx.NewIdRef()
ID_VIEW_CONTINUOUS   = wx.NewIdRef()   # Continuous (all-pages-in-one) view

# ---------------------------------------------------------------------------
# Pages menu — page marker
# ---------------------------------------------------------------------------
ID_PAGES_SET_MARKER  = wx.NewIdRef()   # Set a position marker for range selection

# ---------------------------------------------------------------------------
# File menu — close tab
# ---------------------------------------------------------------------------
ID_FILE_CLOSE_TAB = wx.NewIdRef()

# ---------------------------------------------------------------------------
# Edit menu — go to page
# ---------------------------------------------------------------------------
ID_EDIT_GO_TO_PAGE = wx.NewIdRef()

# ---------------------------------------------------------------------------
# Help menu
# ---------------------------------------------------------------------------
ID_HELP_MANUAL          = wx.NewIdRef()
ID_HELP_QUICK_START     = wx.NewIdRef()
ID_HELP_KEYSTROKES      = wx.NewIdRef()

# ---------------------------------------------------------------------------
# Formatting toolbar — heading / style dropdowns
# ---------------------------------------------------------------------------
ID_TB_HEADING_CHOICE = wx.NewIdRef()
ID_TB_STYLE_CHOICE   = wx.NewIdRef()
ID_TB_FONT_NAME      = wx.NewIdRef()
ID_TB_FONT_SIZE      = wx.NewIdRef()
