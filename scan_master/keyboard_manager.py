"""Scan Master keyboard manager.

Every user-facing feature in Scan Master is registered in :data:`FEATURE_REGISTRY`
with a dot-notation name (e.g. ``"format.bold"``) and a default key chord
(e.g. ``"Ctrl+B"``).

The :class:`KeyboardManager` loads the active keyboard profile from SQLite,
builds a dispatch table mapping chords → handler callables, and provides
:meth:`dispatch` for use in an ``EVT_CHAR_HOOK`` handler on the main frame.

Keyboard profiles are stored in the ``keyboard_profiles`` and
``keyboard_bindings`` SQLite tables (see :mod:`scan_master.db`).

Key chord format
----------------
Chords are stored as human-readable strings built from modifier names plus a
key name, all separated by ``+``:

    "Ctrl+B"          → Ctrl held, key B
    "Ctrl+Shift+S"    → Ctrl + Shift + S
    "F5"              → function key 5 (no modifiers)
    "Ctrl+Alt+K"      → Ctrl + Alt + K
    "Escape"          → Escape key
    "Shift+F6"        → Shift + F6
    "Ctrl+Shift+Tab"  → Ctrl + Shift + Tab

Modifier tokens recognised (case-insensitive): Ctrl, Shift, Alt.
Key tokens: single letter (A-Z), digit (0-9), F1-F12, named keys below.

Named key tokens
----------------
    Tab, Return, Enter, Escape, Esc, Space, Delete, Del, Insert, Ins,
    Home, End, PageUp, PgUp, PageDown, PgDn, Up, Down, Left, Right,
    BackSpace, NumPad0-NumPad9, Num+, Num-, Num*, Num/.
"""

from __future__ import annotations

import wx
from typing import Callable


# ---------------------------------------------------------------------------
# Key name → wx key code mapping
# ---------------------------------------------------------------------------

_KEY_NAME_MAP: dict[str, int] = {
    "tab":       wx.WXK_TAB,
    "return":    wx.WXK_RETURN,
    "enter":     wx.WXK_RETURN,
    "escape":    wx.WXK_ESCAPE,
    "esc":       wx.WXK_ESCAPE,
    "space":     wx.WXK_SPACE,
    "delete":    wx.WXK_DELETE,
    "del":       wx.WXK_DELETE,
    "insert":    wx.WXK_INSERT,
    "ins":       wx.WXK_INSERT,
    "home":      wx.WXK_HOME,
    "end":       wx.WXK_END,
    "pageup":    wx.WXK_PAGEUP,
    "pgup":      wx.WXK_PAGEUP,
    "pagedown":  wx.WXK_PAGEDOWN,
    "pgdn":      wx.WXK_PAGEDOWN,
    "up":        wx.WXK_UP,
    "down":      wx.WXK_DOWN,
    "left":      wx.WXK_LEFT,
    "right":     wx.WXK_RIGHT,
    "backspace": wx.WXK_BACK,
    "f1":  wx.WXK_F1,  "f2":  wx.WXK_F2,  "f3":  wx.WXK_F3,
    "f4":  wx.WXK_F4,  "f5":  wx.WXK_F5,  "f6":  wx.WXK_F6,
    "f7":  wx.WXK_F7,  "f8":  wx.WXK_F8,  "f9":  wx.WXK_F9,
    "f10": wx.WXK_F10, "f11": wx.WXK_F11, "f12": wx.WXK_F12,
    "numpad0": wx.WXK_NUMPAD0, "numpad1": wx.WXK_NUMPAD1,
    "numpad2": wx.WXK_NUMPAD2, "numpad3": wx.WXK_NUMPAD3,
    "numpad4": wx.WXK_NUMPAD4, "numpad5": wx.WXK_NUMPAD5,
    "numpad6": wx.WXK_NUMPAD6, "numpad7": wx.WXK_NUMPAD7,
    "numpad8": wx.WXK_NUMPAD8, "numpad9": wx.WXK_NUMPAD9,
    "num+":    wx.WXK_NUMPAD_ADD,
    "num-":    wx.WXK_NUMPAD_SUBTRACT,
    "num*":    wx.WXK_NUMPAD_MULTIPLY,
    "num/":    wx.WXK_NUMPAD_DIVIDE,
    "+":       ord("+"),
    "-":       ord("-"),
    "=":       ord("="),
    ",":       ord(","),
    ".":       ord("."),
    "/":       ord("/"),
    "[":       ord("["),
    "]":       ord("]"),
    ";":       ord(";"),
    "'":       ord("'"),
}


def _chord_key(chord: str) -> tuple[bool, bool, bool, int] | None:
    """Parse a chord string into (ctrl, shift, alt, keycode).

    Returns ``None`` if the chord cannot be parsed.
    """
    parts = [p.strip() for p in chord.split("+") if p.strip()]
    ctrl = shift = alt = False
    key_parts = []
    for p in parts:
        lo = p.lower()
        if lo == "ctrl":
            ctrl = True
        elif lo == "shift":
            shift = True
        elif lo == "alt":
            alt = True
        else:
            key_parts.append(p)
    if not key_parts:
        return None
    key_str = "+".join(key_parts)
    lo_key = key_str.lower()
    if lo_key in _KEY_NAME_MAP:
        code = _KEY_NAME_MAP[lo_key]
    elif len(key_str) == 1:
        code = ord(key_str.upper())
    else:
        return None
    return (ctrl, shift, alt, code)


def _event_key(event: wx.KeyEvent) -> tuple[bool, bool, bool, int]:
    return (
        event.ControlDown(),
        event.ShiftDown(),
        event.AltDown(),
        event.GetKeyCode(),
    )


# ---------------------------------------------------------------------------
# Feature registry — default bindings
# ---------------------------------------------------------------------------

# Each entry: feature_name → default_chord.
# Handlers are wired in by KeyboardManager.wire(frame) after construction.
FEATURE_REGISTRY: dict[str, str] = {
    # File
    "file.new":           "Ctrl+N",
    "file.open":          "Ctrl+O",
    "file.save":          "Ctrl+S",
    "file.save_as":       "Ctrl+Shift+S",
    "file.close_tab":     "Ctrl+W",
    "file.print":         "Ctrl+P",
    "file.page_setup":    "",
    "file.print_preview": "",
    "file.exit":          "",     # Alt+F4 handled separately (system shortcut)
    # Edit
    "edit.undo":          "Ctrl+Z",
    "edit.redo":          "Ctrl+Y",
    "edit.cut":           "Ctrl+X",
    "edit.copy":          "Ctrl+C",
    "edit.paste":         "Ctrl+V",
    "edit.select_all":    "Ctrl+A",
    "edit.find":          "Ctrl+F",
    "edit.find_replace":  "Ctrl+H",
    "edit.go_to_page":    "Ctrl+G",
    # Edit > Selection — page-scope modes
    "edit.select_current_page": "",
    "edit.select_prev_page":    "",
    "edit.select_next_page":    "",
    "edit.select_page_range":   "",
    "edit.select_all_pages":    "",
    "edit.select_marked":       "",
    # View
    "view.zoom_in":          "Ctrl+=",
    "view.zoom_out":         "Ctrl+-",
    "view.zoom_reset":       "Ctrl+0",
    "view.continuous":       "Ctrl+Alt+V",
    # Insert
    "insert.table":     "Ctrl+T",
    "insert.hyperlink": "Ctrl+K",
    "insert.image":     "Ctrl+Shift+I",
    "insert.symbol":    "Ctrl+Shift+Y",
    "insert.footnote":  "Ctrl+Alt+F",
    "insert.endnote":   "Ctrl+Alt+E",
    "insert.datetime":  "",
    "insert.tab_stop":  "",
    "insert.para":      "",
    "insert.page":      "Ctrl+Shift+PgDn",
    # Format
    "format.bold":          "Ctrl+B",
    "format.italic":        "Ctrl+I",
    "format.underline":     "Ctrl+U",
    "format.strikethrough": "Ctrl+Shift+K",
    "format.font":          "Ctrl+D",
    "format.paragraph":     "Ctrl+Shift+P",
    "format.align_left":    "Ctrl+L",
    "format.align_center":  "Ctrl+E",
    "format.align_right":   "Ctrl+R",
    "format.justify":       "Ctrl+J",
    "format.bullets":       "Ctrl+Shift+L",
    "format.styles":        "",
    # Pages
    "pages.next":       "Ctrl+PgDn",
    "pages.previous":   "Ctrl+PgUp",
    "pages.first":      "",
    "pages.last":       "",
    "pages.goto":       "Ctrl+G",
    "pages.insert_after":  "Ctrl+Shift+PgDn",
    "pages.insert_before": "",
    "pages.delete":     "",
    "pages.move_up":    "Ctrl+Shift+Up",
    "pages.move_down":  "Ctrl+Shift+Down",
    "pages.reorder":    "",
    "pages.set_marker": "Ctrl+M",
    # Speech
    "speech.read_all":     "Ctrl+F5",
    "speech.read_cursor":  "F5",
    "speech.stop":         "Escape",
    "speech.pause":        "Ctrl+Space",
    "speech.read_char":    "",
    "speech.read_word":    "",
    "speech.read_line":    "",
    "speech.read_sentence":"",
    "speech.read_paragraph":"",
    "speech.read_page":    "",
    "speech.settings":     "Ctrl+Shift+Alt+S",
    # Speech — bidirectional navigation
    "speech.prev_word":      "",
    "speech.next_word":      "",
    "speech.prev_line":      "",
    "speech.next_line":      "",
    "speech.prev_sentence":  "",
    "speech.next_sentence":  "",
    "speech.prev_paragraph": "",
    "speech.next_paragraph": "",
    # Speech — Rate submenu
    "speech.rate_increase":  "Ctrl+]",
    "speech.rate_decrease":  "Ctrl+[",
    "speech.rate_reset":     "",
    "speech.rate_set":       "",
    # Speech — Volume submenu
    "speech.vol_increase":   "Ctrl+Shift+]",
    "speech.vol_decrease":   "Ctrl+Shift+[",
    "speech.vol_reset":      "",
    "speech.vol_set":        "",
    # Speech — Pitch submenu
    "speech.pitch_increase": "Ctrl+Alt+]",
    "speech.pitch_decrease": "Ctrl+Alt+[",
    "speech.pitch_reset":    "",
    "speech.pitch_set":      "",
    # Tools
    "tools.spell_check":      "F7",
    "tools.grammar_check":    "",
    "tools.word_count":       "Ctrl+Shift+W",
    "tools.dict_lookup":      "Ctrl+Shift+D",
    "tools.autocorrect":      "Ctrl+Alt+A",
    "tools.keyboard_manager": "Ctrl+Alt+K",
    "tools.preferences":      "Ctrl+,",
    # Scan
    "scan.document": "Ctrl+Shift+Q",
    "scan.camera":   "Ctrl+Shift+C",
    # Navigation (panel cycling — handled specially in MainFrame)
    "nav.next_panel": "F6",
    "nav.prev_panel": "Shift+F6",
    # Documents (tab switching)
    "doc.next_tab": "Ctrl+Tab",
    "doc.prev_tab": "Ctrl+Shift+Tab",
    # Help
    "help.manual":       "F1",
    "help.about":        "",
    "help.keystrokes":   "",
    # Edit — Paste Plain / Paste Special / Go to Line
    "edit.paste_plain":        "",
    "edit.paste_special":      "",
    "edit.go_to_line":         "Ctrl+Shift+G",
    # Insert — Bookmarks
    "bookmark.insert":         "",
    "bookmark.next":           "Ctrl+F2",
    "bookmark.prev":           "Shift+F2",
    "bookmark.goto":           "",
    "bookmark.list":           "",
    "bookmark.delete":         "",
    # Insert — Notes
    "note.insert":             "",
    "note.next":               "",
    "note.prev":               "",
    "note.goto":               "",
    "note.list":               "",
    "note.modify":             "",
    "note.delete":             "",
    # Format — Change Case
    "format.case_upper":       "",
    "format.case_lower":       "",
    "format.case_title":       "",
    "format.case_sentence":    "",
    "format.case_toggle":      "Shift+F3",
    # Format — Tabs / Language
    "format.tabs":             "",
    "format.language":         "",
    # Insert — Section / Column Break, Equation, Object
    "insert.section_break":    "",
    "insert.column_break":     "",
    "insert.equation":         "Alt+Shift+E",
    "insert.object":           "",
    # Insert — Date/Time (already had a binding slot)
    "insert.datetime":         "Alt+Shift+D",
    # Tools — Sort, Clip List
    "tools.sort":              "",
    "tools.clips_manage":      "",
    "tools.clips_quick_insert":"Ctrl+Shift+Insert",
    # Review — Comments
    "review.comment_insert":   "Ctrl+Alt+M",
    "review.comment_next":     "",
    "review.comment_prev":     "",
    "review.comment_list":     "",
    "review.comment_delete":   "",
    # Insert — SSML / Speech Tags
    "insert.ssml_prosody":     "",
    "insert.ssml_voice":       "",
    "insert.ssml_emphasis":    "",
    "insert.ssml_break":       "",
    "insert.ssml_phoneme":     "",
    "insert.ssml_mark":        "",
    "insert.ssml_lang":        "",
    "insert.ssml_say_as":      "",
    # View — Document Templates
    "view.template_default":      "",
    "view.template_screenreader": "",
    "view.template_lowvision":    "",
    "view.template_dyslexia":     "",
    "view.template_highcontrast": "",
    "view.template_manage":       "",
}

# Human-readable category labels (for the Keyboard Manager dialog tree).
FEATURE_CATEGORIES: dict[str, str] = {
    "file":     "File",
    "edit":     "Edit",
    "view":     "View",
    "insert":   "Insert",
    "format":   "Format",
    "pages":    "Pages",
    "speech":   "Speech",
    "tools":    "Tools",
    "scan":     "Scan",
    "nav":      "Navigation",
    "doc":      "Documents",
    "help":     "Help",
    "bookmark": "Bookmarks",
    "note":     "Notes",
    "review":   "Review",
    "ssml":     "Speech Tags (SSML)",
}

# Human-readable display names for features (for the dialog list).
FEATURE_LABELS: dict[str, str] = {
    "file.new": "New Document",
    "file.open": "Open Document",
    "file.save": "Save",
    "file.save_as": "Save As",
    "file.close_tab": "Close Tab",
    "file.print": "Print",
    "file.page_setup": "Page Setup",
    "file.print_preview": "Print Preview",
    "file.exit": "Exit",
    "edit.undo": "Undo",
    "edit.redo": "Redo",
    "edit.cut": "Cut",
    "edit.copy": "Copy",
    "edit.paste": "Paste",
    "edit.select_all": "Select All",
    "edit.find": "Find",
    "edit.find_replace": "Find & Replace",
    "edit.go_to_page": "Go to Page",
    "edit.select_current_page": "Select Current Page",
    "edit.select_prev_page":    "Select Previous Page",
    "edit.select_next_page":    "Select Next Page",
    "edit.select_page_range":   "Select Page Range...",
    "edit.select_all_pages":    "Select All Pages",
    "edit.select_marked":       "Select Marked Pages",
    "view.zoom_in": "Zoom In",
    "view.zoom_out": "Zoom Out",
    "view.zoom_reset": "Reset Zoom",
    "view.continuous": "Toggle Continuous Document View",
    "insert.table": "Insert Table",
    "insert.hyperlink": "Insert Hyperlink",
    "insert.image": "Insert Image",
    "insert.symbol": "Insert Symbol",
    "insert.footnote": "Insert Footnote",
    "insert.endnote": "Insert Endnote",
    "insert.datetime": "Insert Date/Time",
    "insert.tab_stop": "Insert Tab Stop",
    "insert.para": "Insert Paragraph Break",
    "insert.page": "Insert Page After",
    "format.bold": "Bold",
    "format.italic": "Italic",
    "format.underline": "Underline",
    "format.strikethrough": "Strikethrough",
    "format.font": "Font...",
    "format.paragraph": "Paragraph...",
    "format.align_left": "Align Left",
    "format.align_center": "Align Centre",
    "format.align_right": "Align Right",
    "format.justify": "Justify",
    "format.bullets": "Toggle Bullets",
    "format.styles": "Styles...",
    "pages.next": "Next Page",
    "pages.previous": "Previous Page",
    "pages.first": "First Page",
    "pages.last": "Last Page",
    "pages.goto": "Go to Page",
    "pages.insert_after": "Insert Page After",
    "pages.insert_before": "Insert Page Before",
    "pages.delete": "Delete Page",
    "pages.move_up": "Move Page Up",
    "pages.move_down": "Move Page Down",
    "pages.reorder": "Reorder Pages...",
    "pages.set_marker": "Set Page Marker",
    "speech.read_all": "Read All",
    "speech.read_cursor": "Read from Cursor",
    "speech.stop": "Stop Reading",
    "speech.pause": "Pause / Resume",
    "speech.read_char": "Read Current Character",
    "speech.read_word": "Read Current Word",
    "speech.read_line": "Read Current Line",
    "speech.read_sentence": "Read Current Sentence",
    "speech.read_paragraph": "Read Current Paragraph",
    "speech.read_page": "Read Current Page",
    "speech.settings": "Speech Settings...",
    # Speech — bidirectional navigation
    "speech.prev_word":      "Read Previous Word",
    "speech.next_word":      "Read Next Word",
    "speech.prev_line":      "Read Previous Line",
    "speech.next_line":      "Read Next Line",
    "speech.prev_sentence":  "Read Previous Sentence",
    "speech.next_sentence":  "Read Next Sentence",
    "speech.prev_paragraph": "Read Previous Paragraph",
    "speech.next_paragraph": "Read Next Paragraph",
    # Speech — Rate
    "speech.rate_increase":  "Increase Speech Rate",
    "speech.rate_decrease":  "Decrease Speech Rate",
    "speech.rate_reset":     "Reset Speech Rate",
    "speech.rate_set":       "Set Absolute Speech Rate...",
    # Speech — Volume
    "speech.vol_increase":   "Increase Volume",
    "speech.vol_decrease":   "Decrease Volume",
    "speech.vol_reset":      "Reset Volume",
    "speech.vol_set":        "Set Absolute Volume...",
    # Speech — Pitch
    "speech.pitch_increase": "Increase Pitch",
    "speech.pitch_decrease": "Decrease Pitch",
    "speech.pitch_reset":    "Reset Pitch",
    "speech.pitch_set":      "Set Absolute Pitch...",
    "tools.spell_check": "Spell Check",
    "tools.grammar_check": "Grammar Check",
    "tools.word_count": "Word Count",
    "tools.dict_lookup": "Dictionary Lookup",
    "tools.autocorrect": "Autocorrect...",
    "tools.keyboard_manager": "Keyboard Manager...",
    "tools.preferences": "Preferences...",
    "scan.document": "Scan Document",
    "scan.camera": "Capture from Camera",
    "nav.next_panel": "Move to Next Panel",
    "nav.prev_panel": "Move to Previous Panel",
    "doc.next_tab": "Switch to Next Document",
    "doc.prev_tab": "Switch to Previous Document",
    "help.manual": "User Manual",
    "help.about": "About Scan Master",
    "help.keystrokes": "Keystroke Reference",
    # Edit — Paste Plain / Paste Special / Go to Line
    "edit.paste_plain":        "Paste Plain Text",
    "edit.paste_special":      "Paste Special...",
    "edit.go_to_line":         "Go to Line...",
    # Bookmarks
    "bookmark.insert":         "Insert Bookmark",
    "bookmark.next":           "Next Bookmark",
    "bookmark.prev":           "Previous Bookmark",
    "bookmark.goto":           "Go to Bookmark",
    "bookmark.list":           "Manage Bookmarks...",
    "bookmark.delete":         "Delete Bookmark",
    # Notes
    "note.insert":             "Insert Note",
    "note.next":               "Next Note",
    "note.prev":               "Previous Note",
    "note.goto":               "Go to Note",
    "note.list":               "Manage Notes...",
    "note.modify":             "Modify Note",
    "note.delete":             "Delete Note",
    # Format — Change Case
    "format.case_upper":       "Change Case: UPPERCASE",
    "format.case_lower":       "Change Case: lowercase",
    "format.case_title":       "Change Case: Title Case",
    "format.case_sentence":    "Change Case: Sentence case",
    "format.case_toggle":      "Change Case: Toggle Case",
    # Format — Tabs / Language
    "format.tabs":             "Tabs...",
    "format.language":         "Language...",
    # Insert — extras
    "insert.section_break":    "Insert Section Break",
    "insert.column_break":     "Insert Column Break",
    "insert.equation":         "Insert Equation...",
    "insert.object":           "Insert Object...",
    # Tools — Sort, Clip List
    "tools.sort":              "Sort Lines...",
    "tools.clips_manage":      "Clip List...",
    "tools.clips_quick_insert":"Insert Clip...",
    # Review — Comments
    "review.comment_insert":   "Insert Comment",
    "review.comment_next":     "Next Comment",
    "review.comment_prev":     "Previous Comment",
    "review.comment_list":     "Manage Comments...",
    "review.comment_delete":   "Delete Comment",
    # Insert — SSML / Speech Tags
    "insert.ssml_prosody":     "Insert Prosody Tag...",
    "insert.ssml_voice":       "Insert Voice Tag...",
    "insert.ssml_emphasis":    "Insert Emphasis Tag...",
    "insert.ssml_break":       "Insert Break/Pause Tag...",
    "insert.ssml_phoneme":     "Insert Phoneme Tag...",
    "insert.ssml_mark":        "Insert SSML Mark...",
    "insert.ssml_lang":        "Insert Language Tag...",
    "insert.ssml_say_as":      "Insert Say-As Tag...",
    # View — Document Templates
    "view.template_default":      "Apply Default Template",
    "view.template_screenreader": "Apply Screen Reader Template",
    "view.template_lowvision":    "Apply Low Vision Template",
    "view.template_dyslexia":     "Apply Dyslexia-Friendly Template",
    "view.template_highcontrast": "Apply High Contrast Template",
    "view.template_manage":       "Manage Templates...",
}


# ---------------------------------------------------------------------------
# KeyboardManager
# ---------------------------------------------------------------------------

class KeyboardManager:
    """Manages customisable keyboard bindings for all Scan Master features.

    Usage::

        km = KeyboardManager()
        km.wire(frame)           # registers handler callables from frame
        km.dispatch(event)       # call from EVT_CHAR_HOOK; returns True if consumed
    """

    def __init__(self) -> None:
        from scan_master.db import get_db
        self._db = get_db()

        # chord_tuple → feature_name (active dispatch table)
        self._dispatch_table: dict[tuple, str] = {}
        # feature_name → callable handler
        self._handlers: dict[str, Callable] = {}

        self._load_profile()

    # ------------------------------------------------------------------
    # Profile management
    # ------------------------------------------------------------------

    def _load_profile(self) -> None:
        """Build dispatch table from the active keyboard profile in SQLite."""
        self._dispatch_table = {}

        profile = self._db.get_active_keyboard_profile()
        if profile is None:
            # Fall back to defaults
            self._build_default_dispatch()
            return

        bindings = self._db.get_bindings(profile["id"])

        # Start from defaults; overlay with profile overrides.
        effective: dict[str, str] = dict(FEATURE_REGISTRY)
        effective.update(bindings)

        for feature, chord in effective.items():
            if not chord:
                continue
            key = _chord_key(chord)
            if key is not None:
                self._dispatch_table[key] = feature

    def _build_default_dispatch(self) -> None:
        for feature, chord in FEATURE_REGISTRY.items():
            if not chord:
                continue
            key = _chord_key(chord)
            if key is not None:
                self._dispatch_table[key] = feature

    def reload(self) -> None:
        """Re-read bindings from SQLite (call after profile changes)."""
        self._load_profile()

    # ------------------------------------------------------------------
    # Handler wiring
    # ------------------------------------------------------------------

    def wire(self, frame) -> None:
        """Register handler callables from *frame* (a MainFrame instance).

        Wires every feature_name to the matching ``on_<underscore_name>``
        method on *frame*, falling back to a no-op for unimplemented ones.
        """
        def _make_noop(name):
            def noop(_event=None):
                pass
            return noop

        for feature in FEATURE_REGISTRY:
            method_name = "on_" + feature.replace(".", "_")
            handler = getattr(frame, method_name, None)
            if handler is not None:
                self._handlers[feature] = handler
            else:
                self._handlers[feature] = _make_noop(feature)

    def register(self, feature_name: str, handler: Callable) -> None:
        """Register an ad-hoc handler for a feature."""
        self._handlers[feature_name] = handler

    # ------------------------------------------------------------------
    # Dispatch
    # ------------------------------------------------------------------

    def dispatch(self, event: wx.KeyEvent) -> bool:
        """Try to dispatch *event* to a registered handler.

        Returns ``True`` if a handler was found and called (caller should
        NOT call ``event.Skip()``).  Returns ``False`` if no binding matched
        (caller should call ``event.Skip()``).

        Some features (nav.next_panel, nav.prev_panel, doc.next_tab,
        doc.prev_tab) need special handling by the frame and are therefore
        returned as ``True`` without calling the handler — the frame's own
        EVT_CHAR_HOOK checks :meth:`feature_for_event` directly for these.
        """
        key = _event_key(event)
        feature = self._dispatch_table.get(key)
        if feature is None:
            return False
        handler = self._handlers.get(feature)
        if handler is not None:
            handler()
            return True
        return False

    def feature_for_event(self, event: wx.KeyEvent) -> str | None:
        """Return the feature name bound to this event, or ``None``."""
        return self._dispatch_table.get(_event_key(event))

    # ------------------------------------------------------------------
    # CRUD helpers used by KeyboardManagerDialog
    # ------------------------------------------------------------------

    def get_chord_for(self, feature_name: str, profile_id: int | None = None) -> str:
        """Return the current chord for a feature (from active profile or default)."""
        if profile_id is not None:
            bindings = self._db.get_bindings(profile_id)
            if feature_name in bindings:
                return bindings[feature_name]
        return FEATURE_REGISTRY.get(feature_name, "")

    def set_chord(self, feature_name: str, chord: str, profile_id: int) -> None:
        """Save a new key binding; reload dispatch table."""
        self._db.set_binding(profile_id, feature_name, chord)
        self.reload()

    def reset_chord(self, feature_name: str, profile_id: int) -> None:
        """Restore the default chord for a feature."""
        default = FEATURE_REGISTRY.get(feature_name, "")
        self._db.set_binding(profile_id, feature_name, default)
        self.reload()

    def chord_conflicts_with(self, chord: str, exclude_feature: str,
                             profile_id: int) -> str | None:
        """Return the feature that already uses *chord*, or ``None``."""
        key = _chord_key(chord)
        if key is None:
            return None
        # Check effective bindings for the profile.
        bindings = self._db.get_bindings(profile_id)
        effective = dict(FEATURE_REGISTRY)
        effective.update(bindings)
        for feature, c in effective.items():
            if feature == exclude_feature:
                continue
            if c and _chord_key(c) == key:
                return feature
        return None

    # ------------------------------------------------------------------
    # Utility
    # ------------------------------------------------------------------

    @staticmethod
    def chord_from_event(event: wx.KeyEvent) -> str:
        """Build a human-readable chord string from a key event."""
        parts = []
        if event.ControlDown():
            parts.append("Ctrl")
        if event.AltDown():
            parts.append("Alt")
        if event.ShiftDown():
            parts.append("Shift")

        code = event.GetKeyCode()
        # Reverse-look up in the name map
        rev = {v: k for k, v in _KEY_NAME_MAP.items()}
        name = rev.get(code)
        if name:
            # Title-case the key name for display
            name = name.title().replace("Numpad", "Numpad")
        elif wx.WXK_F1 <= code <= wx.WXK_F12:
            name = f"F{code - wx.WXK_F1 + 1}"
        elif 32 <= code < 128:
            name = chr(code).upper()
        else:
            name = f"Key{code}"
        parts.append(name)
        return "+".join(parts)
