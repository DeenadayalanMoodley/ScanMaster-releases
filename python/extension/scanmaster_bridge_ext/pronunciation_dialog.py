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
# pronunciation entries are NEVER actually applied anywhere during real
# synthesis in the C# original itself - this whole feature is CRUD-only
# there, not a Python-side narrowing. Replicated faithfully: entries can
# be added/revised/deleted and persist for real, but do not change how
# text is actually spoken, exactly matching the C# original's own real
# (if incomplete) behavior.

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
            f"{e.word} — {e.phoneme}" for e in self._entries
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
        from dialog_helpers import prompt_text

        word = prompt_text(self.context, "Word:", "Add Pronunciation")
        if not word or not word.strip():
            return
        phoneme = prompt_text(self.context, f"IPA phoneme for \"{word}\":", "Add Pronunciation")
        if not phoneme or not phoneme.strip():
            return

        db = _open_prefs_db()
        try:
            db.upsert_pronunciation(self._current_scope(), word.strip(), phoneme.strip())
        finally:
            db.close()
        self._refresh_entries()
        self._set_status(f"Added pronunciation for '{word.strip()}'.")

    def _on_edit_click(self):
        entry = self._selected_entry()
        if entry is None:
            return
        from dialog_helpers import prompt_text

        new_phoneme = prompt_text(
            self.context, f"IPA phoneme for \"{entry.word}\":", "Edit Pronunciation", entry.phoneme
        )
        if not new_phoneme or not new_phoneme.strip() or new_phoneme == entry.phoneme:
            return

        db = _open_prefs_db()
        try:
            db.upsert_pronunciation(self._current_scope(), entry.word, new_phoneme.strip())
        finally:
            db.close()
        self._refresh_entries()
        self._set_status(f"Updated pronunciation for '{entry.word}'.")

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
