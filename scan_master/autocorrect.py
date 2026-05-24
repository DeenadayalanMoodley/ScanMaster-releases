"""Scan Master autocorrect engine.

:class:`AutocorrectManager` loads trigger→replacement rules from the SQLite
``autocorrect`` table and applies them at word-boundary keystrokes (Space,
Enter, Tab).

Usage::

    from scan_master.autocorrect import AutocorrectManager

    mgr = AutocorrectManager(db)
    # In an editor key-up handler:
    if mgr.check_and_apply(editor, event.GetKeyCode()):
        event.Skip()  # replacement already written
"""

from __future__ import annotations

import wx


# Trigger on these word-boundary key codes.
_WORD_BOUNDARY_KEYS = {
    wx.WXK_SPACE,
    wx.WXK_RETURN,
    wx.WXK_NUMPAD_ENTER,
    wx.WXK_TAB,
}


class AutocorrectManager:
    """Applies autocorrect rules on word-boundary keystrokes.

    Loads rules from the SQLite ``autocorrect`` table via *db*.  Call
    :meth:`reload_rules` after modifying the database.
    """

    def __init__(self, db=None) -> None:
        self._db    = db
        self._rules: dict[str, str] = {}   # trigger.lower() → replacement
        if db is not None:
            self.reload_rules()

    # ------------------------------------------------------------------
    # Rule management
    # ------------------------------------------------------------------

    def reload_rules(self) -> None:
        """Re-read all enabled rules from the database."""
        self._rules = {}
        if self._db is None:
            return
        try:
            for rule in self._db.get_autocorrect_rules():
                trigger     = rule.get("trigger_text", "")
                replacement = rule.get("replacement", "")
                if trigger:
                    self._rules[trigger.lower()] = replacement
        except Exception:
            pass

    def set_rules(self, rules: dict[str, str]) -> None:
        """Override the rule map directly (mainly for testing)."""
        self._rules = {k.lower(): v for k, v in rules.items()}

    # ------------------------------------------------------------------
    # Core logic
    # ------------------------------------------------------------------

    def check_and_apply(self, editor, key_code: int) -> bool:
        """Apply an autocorrect rule if the last typed word matches a trigger.

        Call this *after* the keystroke has been processed by the editor so
        the trigger character is already in the text.

        Returns ``True`` if a replacement was made.
        """
        if not self._rules or key_code not in _WORD_BOUNDARY_KEYS:
            return False

        text = editor.GetValue()
        pos  = editor.GetInsertionPoint()

        # pos is after the trigger char; the trigger char is at pos-1.
        if pos < 2:
            return False

        trigger_char_pos = pos - 1  # index of the Space / Enter / Tab
        # Walk backwards to find the start of the preceding word.
        j = trigger_char_pos - 1
        while j >= 0 and not text[j].isspace():
            j -= 1
        word_start = j + 1
        word       = text[word_start:trigger_char_pos]

        if not word:
            return False

        replacement = self._rules.get(word.lower())
        if replacement is None:
            return False

        # Undo the trigger character, replace the word, then re-insert it.
        trigger_char = text[trigger_char_pos]
        editor.SetSelection(word_start, pos)
        editor.WriteText(replacement + trigger_char)
        return True
