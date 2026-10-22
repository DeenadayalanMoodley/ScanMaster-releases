# Real Add/Edit form for one Pronunciation Dictionary entry - built per
# explicit user request, replacing the previous Add flow (two sequential
# single-field TextInput prompts: word, then a "phoneme" field) with one
# real dialog exposing both the original word/phrase and its real
# replacement text, plus the match-type checkboxes (Whole Word, Regular
# Expression, Beginning/Middle/End of word) that control HOW `word` is
# matched - see `scanmaster_app/pronunciation.py`'s own doc comment for
# the exact regex semantics each flag produces. None of this exists in
# the C# original at all (its own Pronunciation tab has a single
# word/phoneme pair and no match-type options, and never applies entries
# to real speech either) - this is genuinely new functionality, not a
# port.

import unohelper
from com.sun.star.awt import XActionListener


class _ActionListener(unohelper.Base, XActionListener):
    def __init__(self, callback):
        self._callback = callback

    def actionPerformed(self, event):  # noqa: N802
        self._callback()

    def disposing(self, event):  # noqa: N802
        pass


class PronunciationEntryController:
    def __init__(self, context, title, initial=None, lock_word=False):
        """`initial` (a `preferences_db.PronunciationEntry`, or `None`
        for Add) prefills every field. `lock_word` disables the Word
        field for Edit - `upsert_pronunciation`'s own real upsert key is
        `(scope, word)`, so silently changing `word` on Edit would
        orphan the original row under its old word instead of updating
        it; keeping Word fixed during Edit avoids that trap entirely."""
        self.context = context
        self.title = title
        self.initial = initial
        self.lock_word = lock_word
        self.dialog = None
        self.result = None  # (word, replacement, whole_word, is_regex, match_begin, match_middle, match_end) or None

    def _c(self, name):
        return self.dialog.getControl(name)

    def show(self):
        dialog_provider = self.context.ServiceManager.createInstanceWithContext(
            "com.sun.star.awt.DialogProvider2", self.context
        )
        self.dialog = dialog_provider.createDialog(
            "vnd.sun.star.extension://org.scanmaster.bridge/dialogs/PronunciationEntry.xdl"
        )
        self.dialog.setTitle(self.title)
        self._wire_events()
        self._on_loaded()
        self.dialog.execute()
        self.dialog.dispose()
        return self.result

    def _wire_events(self):
        self._c("OKButton").addActionListener(_ActionListener(self._on_ok_click))
        self._c("CancelButton").addActionListener(_ActionListener(self._on_cancel_click))

    def _on_loaded(self):
        entry = self.initial
        self._c("WordField").setText(entry.word if entry else "")
        self._c("WordField").getModel().Enabled = not self.lock_word
        self._c("ReplacementField").setText(entry.replacement if entry else "")
        self._c("WholeWordCheck").getModel().State = 1 if (entry and entry.whole_word) else 0
        self._c("RegexCheck").getModel().State = 1 if (entry and entry.is_regex) else 0
        self._c("BeginCheck").getModel().State = 1 if (entry and entry.match_begin) else 0
        self._c("MiddleCheck").getModel().State = 1 if (entry and entry.match_middle) else 0
        self._c("EndCheck").getModel().State = 1 if (entry and entry.match_end) else 0

    def _on_ok_click(self):
        word = self._c("WordField").getText().strip()
        replacement = self._c("ReplacementField").getText().strip()
        if not word:
            self._set_status("Enter the word or phrase to match.")
            return
        if not replacement:
            self._set_status("Enter the replacement text to send to the synthesizer.")
            return

        is_regex = self._c("RegexCheck").getModel().State == 1
        if is_regex:
            import re

            try:
                re.compile(word)
            except re.error as e:
                self._set_status(f"Invalid regular expression: {e}")
                return

        self.result = (
            word,
            replacement,
            self._c("WholeWordCheck").getModel().State == 1,
            is_regex,
            self._c("BeginCheck").getModel().State == 1,
            self._c("MiddleCheck").getModel().State == 1,
            self._c("EndCheck").getModel().State == 1,
        )
        self.dialog.endExecute()

    def _on_cancel_click(self):
        self.result = None
        self.dialog.endExecute()

    def _set_status(self, text):
        self._c("StatusLabel").getModel().Label = text


def show_pronunciation_entry_dialog(context, title, initial=None, lock_word=False):
    return PronunciationEntryController(context, title, initial, lock_word).show()
