"""Centralised wx ID constants for Scan Master.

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
# View menu — document (tab) navigation
# ---------------------------------------------------------------------------
ID_VIEW_NEXT_DOCUMENT = wx.NewIdRef()   # Switch to next open document tab
ID_VIEW_PREV_DOCUMENT = wx.NewIdRef()   # Switch to previous open document tab

# ---------------------------------------------------------------------------
# Edit menu — Selection submenu
# ---------------------------------------------------------------------------
ID_EDIT_SELECT_CURRENT_PAGE  = wx.NewIdRef()   # Set page selection to current page
ID_EDIT_SELECT_PREV_PAGE     = wx.NewIdRef()   # Set page selection to previous page
ID_EDIT_SELECT_NEXT_PAGE     = wx.NewIdRef()   # Set page selection to next page
ID_EDIT_SELECT_PAGE_RANGE    = wx.NewIdRef()   # Open PageRangeDialog
ID_EDIT_SELECT_ALL_PAGES     = wx.NewIdRef()   # Set page selection to all pages
ID_EDIT_SELECT_MARKED        = wx.NewIdRef()   # Set page selection from marker to current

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

# ---------------------------------------------------------------------------
# Edit menu — Paste Plain / Paste Special + Go to Line
# ---------------------------------------------------------------------------
ID_EDIT_PASTE_PLAIN = wx.NewIdRef()
ID_EDIT_GO_TO_LINE  = wx.NewIdRef()

# ---------------------------------------------------------------------------
# Insert menu — Bookmarks
# ---------------------------------------------------------------------------
ID_BOOKMARK_INSERT = wx.NewIdRef()
ID_BOOKMARK_NEXT   = wx.NewIdRef()
ID_BOOKMARK_PREV   = wx.NewIdRef()
ID_BOOKMARK_GOTO   = wx.NewIdRef()
ID_BOOKMARK_DELETE = wx.NewIdRef()
ID_BOOKMARK_LIST   = wx.NewIdRef()

# ---------------------------------------------------------------------------
# Insert menu — Notes
# ---------------------------------------------------------------------------
ID_NOTE_INSERT = wx.NewIdRef()
ID_NOTE_NEXT   = wx.NewIdRef()
ID_NOTE_PREV   = wx.NewIdRef()
ID_NOTE_GOTO   = wx.NewIdRef()
ID_NOTE_LIST   = wx.NewIdRef()
ID_NOTE_DELETE = wx.NewIdRef()
ID_NOTE_MODIFY = wx.NewIdRef()

# ---------------------------------------------------------------------------
# Format menu — Change Case
# ---------------------------------------------------------------------------
ID_CASE_UPPER    = wx.NewIdRef()
ID_CASE_LOWER    = wx.NewIdRef()
ID_CASE_TITLE    = wx.NewIdRef()
ID_CASE_SENTENCE = wx.NewIdRef()
ID_CASE_TOGGLE   = wx.NewIdRef()

# ---------------------------------------------------------------------------
# Tools menu — Sort
# ---------------------------------------------------------------------------
ID_SORT_DIALOG = wx.NewIdRef()

# ---------------------------------------------------------------------------
# Insert menu — Equation, Object, Section Break, Column Break
# ---------------------------------------------------------------------------
ID_INSERT_EQUATION      = wx.NewIdRef()
ID_INSERT_OBJECT        = wx.NewIdRef()
ID_INSERT_SECTION_BREAK = wx.NewIdRef()
ID_INSERT_COLUMN_BREAK  = wx.NewIdRef()

# ---------------------------------------------------------------------------
# Format menu — Tabs dialog
# ---------------------------------------------------------------------------
ID_FORMAT_TABS = wx.NewIdRef()

# Format menu — Language (sets block language in DOM)
# ---------------------------------------------------------------------------
ID_FORMAT_LANGUAGE = wx.NewIdRef()

# ---------------------------------------------------------------------------
# Review menu — Comments
# ---------------------------------------------------------------------------
ID_COMMENT_INSERT = wx.NewIdRef()
ID_COMMENT_NEXT   = wx.NewIdRef()
ID_COMMENT_PREV   = wx.NewIdRef()
ID_COMMENT_LIST   = wx.NewIdRef()
ID_COMMENT_DELETE = wx.NewIdRef()

# ---------------------------------------------------------------------------
# Tools menu — Clip List
# ---------------------------------------------------------------------------
ID_CLIPS_MANAGE       = wx.NewIdRef()
ID_CLIPS_QUICK_INSERT = wx.NewIdRef()

# ---------------------------------------------------------------------------
# Speech menu — Rate submenu
# ---------------------------------------------------------------------------
ID_SPEECH_RATE_INCREASE = wx.NewIdRef()
ID_SPEECH_RATE_DECREASE = wx.NewIdRef()
ID_SPEECH_RATE_RESET    = wx.NewIdRef()
ID_SPEECH_RATE_SET      = wx.NewIdRef()

# ---------------------------------------------------------------------------
# Speech menu — Volume submenu
# ---------------------------------------------------------------------------
ID_SPEECH_VOL_INCREASE = wx.NewIdRef()
ID_SPEECH_VOL_DECREASE = wx.NewIdRef()
ID_SPEECH_VOL_RESET    = wx.NewIdRef()
ID_SPEECH_VOL_SET      = wx.NewIdRef()

# ---------------------------------------------------------------------------
# Speech menu — Pitch submenu (via SSML prosody)
# ---------------------------------------------------------------------------
ID_SPEECH_PITCH_INCREASE = wx.NewIdRef()
ID_SPEECH_PITCH_DECREASE = wx.NewIdRef()
ID_SPEECH_PITCH_RESET    = wx.NewIdRef()
ID_SPEECH_PITCH_SET      = wx.NewIdRef()

# ---------------------------------------------------------------------------
# Insert menu — SSML / Speech Tags submenu
# ---------------------------------------------------------------------------
ID_SSML_PROSODY  = wx.NewIdRef()
ID_SSML_VOICE    = wx.NewIdRef()
ID_SSML_EMPHASIS = wx.NewIdRef()
ID_SSML_BREAK    = wx.NewIdRef()
ID_SSML_PHONEME  = wx.NewIdRef()
ID_SSML_MARK     = wx.NewIdRef()
ID_SSML_LANG     = wx.NewIdRef()
ID_SSML_SAY_AS   = wx.NewIdRef()

# ---------------------------------------------------------------------------
# View menu — Document Templates
# ---------------------------------------------------------------------------
ID_TEMPLATE_DEFAULT      = wx.NewIdRef()
ID_TEMPLATE_SCREENREADER = wx.NewIdRef()
ID_TEMPLATE_LOWVISION    = wx.NewIdRef()
ID_TEMPLATE_DYSLEXIA     = wx.NewIdRef()
ID_TEMPLATE_HIGHCONTRAST = wx.NewIdRef()
ID_TEMPLATE_MANAGE       = wx.NewIdRef()
