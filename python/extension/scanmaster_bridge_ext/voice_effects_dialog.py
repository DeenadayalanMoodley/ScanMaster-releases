# Voice Effects dialog - real port of SpeechSettingsDialog.xaml's 8
# checkbox+preset-combo rows (Reverb/Echo/Compression/Chorus/Distortion/
# Flanger/Gargle/Equalizer), used from BOTH the C# original's own Voice
# tab (a speech profile's default effects) AND its Document Elements tab
# (a per-paragraph-style effects override) - the exact same row set,
# just wired to a different EffectSelection in each case
# (GetEffectRow/GetElemEffectRow in the C# original are themselves just
# two parallel accessors over an identical control layout). This port
# keeps that as ONE reusable dialog/controller instead of two near-
# identical copies, parametrized by a title + initial EffectSelection +
# save callback, since classic UNO dialogs have no shared "user control"
# composition mechanism to factor the 8-row layout into once and reuse
# twice any other way.
#
# Real, honest scope boundary, flagged not hidden: this port's TTS
# pipeline only applies the resolved effects during Speech Settings' own
# Test Voice button (sapi5_output.speak_to_device, matching the already-
# established Output Device/Pan precedent exactly) - Read All/Read from
# Cursor do not use the redirected effects/device pipeline yet, so a
# per-element-style effects selection saved here is genuinely persisted
# and CRUD-correct but not yet audible during real reading. Reconciling
# continuous playback with the redirected pipeline is separate, already-
# flagged deferred work, not new to this slice.

import unohelper
from com.sun.star.awt import XActionListener

from scanmaster_app.voice_effects import ALL_EFFECT_TYPES, EffectSelection, EffectSlot


class _ActionListener(unohelper.Base, XActionListener):
    def __init__(self, callback):
        self._callback = callback

    def actionPerformed(self, event):  # noqa: N802
        self._callback()

    def disposing(self, event):  # noqa: N802
        pass


def _open_prefs_db():
    from scanmaster_app.app_paths import AppPaths
    from scanmaster_app.preferences_db import PreferencesDb

    return PreferencesDb.open(AppPaths.resolve().preferences_db_path())


_NO_PRESET = "(none)"


class VoiceEffectsController:
    def __init__(self, context, title, initial_selection, on_save):
        self.context = context
        self.title = title
        self.initial_selection = initial_selection or EffectSelection.none()
        self.on_save = on_save
        self.dialog = None

    def _c(self, name):
        return self.dialog.getControl(name)

    def show(self):
        dialog_provider = self.context.ServiceManager.createInstanceWithContext(
            "com.sun.star.awt.DialogProvider2", self.context
        )
        self.dialog = dialog_provider.createDialog(
            "vnd.sun.star.extension://org.scanmaster.bridge/dialogs/VoiceEffects.xdl"
        )
        self.dialog.setTitle(self.title)
        self._wire_events()
        self._on_loaded()
        self.dialog.execute()
        self.dialog.dispose()

    def _wire_events(self):
        self._c("SaveBtn").addActionListener(_ActionListener(self._on_save_click))
        self._c("CancelBtn").addActionListener(_ActionListener(self._on_cancel_click))

    def _on_loaded(self):
        db = _open_prefs_db()
        try:
            for i, effect_type in enumerate(ALL_EFFECT_TYPES):
                presets = db.get_effect_presets(effect_type.value)
                combo = self._c(f"Effect{i}Combo")
                combo.getModel().StringItemList = (_NO_PRESET,) + tuple(p.name for p in presets)

                slot = self.initial_selection.get(effect_type)
                self._c(f"Effect{i}Check").getModel().State = 1 if slot.enabled else 0
                preset_pos = 0
                if slot.preset_name:
                    names = [p.name for p in presets]
                    if slot.preset_name in names:
                        preset_pos = names.index(slot.preset_name) + 1
                combo.selectItemPos(preset_pos, True)
        finally:
            db.close()

    def _on_save_click(self):
        selection = EffectSelection.none()
        for i, effect_type in enumerate(ALL_EFFECT_TYPES):
            enabled = self._c(f"Effect{i}Check").getModel().State == 1
            combo = self._c(f"Effect{i}Combo")
            pos = combo.getSelectedItemPos()
            preset_name = None if pos <= 0 else combo.getModel().StringItemList[pos]
            selection = selection.with_slot(effect_type, EffectSlot(enabled=enabled, preset_name=preset_name))
        self.on_save(selection)
        self.dialog.endExecute()

    def _on_cancel_click(self):
        self.dialog.endExecute()


def show_voice_effects_dialog(context, title, initial_selection, on_save):
    VoiceEffectsController(context, title, initial_selection, on_save).show()
