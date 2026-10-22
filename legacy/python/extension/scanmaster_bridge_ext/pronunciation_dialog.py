# Pronunciation Dictionary dialog - real port of SpeechSettingsDialog.xaml/
# .xaml.cs's own Pronunciation tab: scope-filtered custom word->phoneme
# entries, with Add/Revise/Delete. Since classic UNO dialogs (the .xdl
# format every dialog in this extension uses) have no real tab/page
# control at all (confirmed by checking dialog.dtd directly - no
# dlg:tabpage or equivalent element exists), this is a separate dialog
# rather than a literal tab inside SpeechSettings.xdl, opened from a
# button there - matching this extension's own established pattern of
# splitting a genuinely distinct functional area into its own dialog
# (Scan Settings/OCR Language Manager/Camera Capture all do the same).
#
# Honest, real finding from reading the C# speech engine pipeline
# directly (SpeechEngines.cs, ISpeechEngine.cs, every concrete engine):
# pronunciation entries were NEVER actually applied anywhere during real
# synthesis in the C# original itself - CRUD-only there. Per explicit
# user request, this port now goes further: Add/Revise open a real
# PronunciationEntry.xdl form (pronunciation_entry_dialog.py) with a
# real Word field AND a real Replacement field (not one shared prompt),
# plus Whole Word/Regular Expression/Begin/Middle/End-of-word match
# options - and the replacement genuinely IS what reaches the
# synthesizer now, via scanmaster_app/pronunciation.py + Read All's own
# text_transform hook (see scanmaster_bridge.py's own
# _build_pronunciation_transform).

import unohelper
from com.sun.star.awt import XActionListener, XItemListener


class _ActionListener(unohelper.Base, XActionListener):
    def __init__(self, callback):
        self._callback = callback

    def actionPerformed(self, event):  # noqa: N802
        self._callback()

    def disposing(self, event):  # noqa: N802
        pass


class _ItemListener(unohelper.Base, XItemListener):
    def __init__(self, callback):
        self._callback = callback

    def itemStateChanged(self, event):  # noqa: N802
        self._callback()

    def disposing(self, event):  # noqa: N802
        pass


def _open_prefs_db():
    from scanmaster_app.app_paths import AppPaths
    from scanmaster_app.preferences_db import PreferencesDb

    return PreferencesDb.open(AppPaths.resolve().preferences_db_path())


def _match_flags_summary(entry):
    """Short bracketed suffix for EntryList rows, e.g. " [whole word]" -
    real, at-a-glance visibility into HOW an entry matches, since the
    list itself has no room for 5 separate columns."""
    flags = []
    if entry.is_regex:
        flags.append("regex")
    if entry.whole_word:
        flags.append("whole word")
    if entry.match_begin:
        flags.append("begin")
    if entry.match_middle:
        flags.append("middle")
    if entry.match_end:
        flags.append("end")
    return f" [{', '.join(flags)}]" if flags else ""


class PronunciationDictController:
    def __init__(self, context):
        self.context = context
        self.dialog = None
        self._entries = []  # List[PronunciationEntry] - matches EntryList row order

    def _c(self, name):
        return self.dialog.getControl(name)

    def show(self):
        dialog_provider = self.context.ServiceManager.createInstanceWithContext(
            "com.sun.star.awt.DialogProvider2", self.context
        )
        self.dialog = dialog_provider.createDialog(
            "vnd.sun.star.extension://org.scanmaster.bridge/dialogs/PronunciationDict.xdl"
        )
        self._wire_events()
        self._on_loaded()
        self.dialog.execute()
        self.dialog.dispose()

    def _wire_events(self):
        self._c("ScopeCombo").addItemListener(_ItemListener(self._refresh_entries))
        self._c("EntryList").addItemListener(_ItemListener(self._on_selection_changed))
        self._c("AddBtn").addActionListener(_ActionListener(self._on_add_click))
        self._c("EditBtn").addActionListener(_ActionListener(self._on_edit_click))
        self._c("DeleteBtn").addActionListener(_ActionListener(self._on_delete_click))
        self._c("CloseBtn").addActionListener(_ActionListener(self._on_close_click))

    def _on_loaded(self):
        self._c("ScopeCombo").selectItemPos(0, True)  # "global"
        self._refresh_entries()

    def _current_scope(self):
        pos = self._c("ScopeCombo").getSelectedItemPos()
        items = self._c("ScopeCombo").getModel().StringItemList
        return items[pos] if 0 <= pos < len(items) else "global"

    def _refresh_entries(self):
        db = _open_prefs_db()
        try:
            self._entries = db.get_pronunciation_entries(self._current_scope())
        finally:
            db.close()
        self._c("EntryList").getModel().StringItemList = tuple(
            f"{e.word} → {e.replacement}{_match_flags_summary(e)}" for e in self._entries
        )
        self._on_selection_changed()

    def _selected_entry(self):
        pos = self._c("EntryList").getSelectedItemPos()
        if 0 <= pos < len(self._entries):
            return self._entries[pos]
        return None

    def _on_selection_changed(self):
        has_selection = self._selected_entry() is not None
        self._c("EditBtn").getModel().Enabled = has_selection
        self._c("DeleteBtn").getModel().Enabled = has_selection

    # ── Add / Edit / Delete ──────────────────────────────────────────

    def _on_add_click(self):
        import pronunciation_entry_dialog

        result = pronunciation_entry_dialog.show_pronunciation_entry_dialog(self.context, "Add Pronunciation")
        if result is None:
            return
        word, replacement, whole_word, is_regex, match_begin, match_middle, match_end = result

        db = _open_prefs_db()
        try:
            db.upsert_pronunciation(
                self._current_scope(), word, replacement, whole_word, is_regex, match_begin, match_middle, match_end
            )
        finally:
            db.close()
        self._refresh_entries()
        self._set_status(f"Added pronunciation for '{word}'.")

    def _on_edit_click(self):
        entry = self._selected_entry()
        if entry is None:
            return
        import pronunciation_entry_dialog

        result = pronunciation_entry_dialog.show_pronunciation_entry_dialog(
            self.context, "Revise Pronunciation", initial=entry, lock_word=True
        )
        if result is None:
            return
        word, replacement, whole_word, is_regex, match_begin, match_middle, match_end = result

        db = _open_prefs_db()
        try:
            db.upsert_pronunciation(
                self._current_scope(), word, replacement, whole_word, is_regex, match_begin, match_middle, match_end
            )
        finally:
            db.close()
        self._refresh_entries()
        self._set_status(f"Updated pronunciation for '{word}'.")

    def _on_delete_click(self):
        entry = self._selected_entry()
        if entry is None:
            return
        from dialog_helpers import confirm

        if not confirm(self.context, self.dialog, f"Delete pronunciation for \"{entry.word}\"?", "Delete Pronunciation"):
            return
        db = _open_prefs_db()
        try:
            db.delete_pronunciation(entry.id)
        finally:
            db.close()
        self._refresh_entries()
        self._set_status(f"Deleted pronunciation for '{entry.word}'.")

    def _on_close_click(self):
        self.dialog.endExecute()

    def _set_status(self, text):
        self._c("StatusLabel").getModel().Label = text


def show_pronunciation_dict_dialog(context):
    PronunciationDictController(context).show()
