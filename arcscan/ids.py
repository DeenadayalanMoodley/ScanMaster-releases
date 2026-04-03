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
ID_FORMAT_FONT              = wx.NewIdRef()
ID_FORMAT_PARAGRAPH         = wx.NewIdRef()
ID_FORMAT_BULLETS_NUMBERING = wx.NewIdRef()
ID_FORMAT_BORDERS_SHADING   = wx.NewIdRef()
ID_FORMAT_STYLES            = wx.NewIdRef()

# ---------------------------------------------------------------------------
# Tools menu
# ---------------------------------------------------------------------------
ID_TOOLS_SPELL_CHECK   = wx.NewIdRef()
ID_TOOLS_DICT_LOOKUP   = wx.NewIdRef()
ID_TOOLS_WORD_COUNT    = wx.NewIdRef()
ID_TOOLS_PREFERENCES   = wx.NewIdRef()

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
