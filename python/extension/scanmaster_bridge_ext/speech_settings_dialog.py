# Speech Settings dialog - growing incrementally toward the full C#
# SpeechSettingsDialog.xaml/.xaml.cs experience. Currently covers: voice
# selection, default Rate/Volume, chunk granularity, output device
# selection, pan, and a Test Voice button. Backed by PreferencesDb under
# the same prefs.speech_rate/prefs.speech_volume keys the Speech menu's
# own Increase/Decrease/Reset commands already use (scanmaster_bridge.py),
# plus prefs.speech_voice_id, prefs.speech_chunk_granularity,
# prefs.speech_output_device (device NAME, not index - sounddevice
# indices can shift across sessions/hardware changes, matching
# AudioOutputManager's own "unplugged -> fall back to default" real
# behavior when re-resolving by name at use time doesn't find a match),
# and prefs.speech_pan (0..100 UI scale, 50=center, matching the C#
# original's own PanSlider convention exactly - see
# PanPercentToInternal in SpeechSettingsDialog.xaml.cs). scanmaster_bridge.py's
# own Read All/Read from Cursor worker applies the saved voice ID AND
# granularity when starting a new reading session, so this dialog is
# load-bearing, not inert.
#
# Real architecture note on output device/pan: SAPI5's own ISpVoice.Speak
# has no device selection or panning at all (confirmed live and in
# NVDA's own synthDrivers/sapi5.py source) - real support needs
# capturing SAPI's raw PCM output via a custom ISpAudio COM sink
# (ISpVoice::SetOutput) and playing it through this port's own pipeline
# instead (see scanmaster_app/sapi5_output.py's own top-level doc
# comment for the full mechanism and the live proof-of-concept that
# confirmed it works). Test Voice uses this real path so Output
# Device/Pan are genuinely audible in this dialog - Read All/Read from
# Cursor deliberately do NOT use it yet (still the existing, proven
# default-device Sapi5Voice.speak_blocking path), a real, flagged scope
# boundary: reconciling continuous playback with the already-solid
# Pause/Resume/interruption state machine is separate, deferred work.
#
# Honest, deliberate scope cut vs. the C# original, flagged not hidden:
# the real dialog has 3 tabs (Voice/Pronunciation/Document Elements)
# plus named-profile management, and most of what it configures has no
# Python port anywhere in this codebase yet - 8 audio effects with
# presets (VoiceEffects.cs/EffectPresetResolver.cs), a custom
# pronunciation dictionary, and per-paragraph-style voice overrides (the
# Document Elements tab). Being extended incrementally, tab by tab, per
# explicit user direction ("keep adding until we have the entire C#
# experience").
#
# Also scoped to SAPI5 voices only, not the neural engines (Kokoro/
# Piper/Supertonic) - a real, deliberate choice, not an oversight:
# reading kokoro_tts.py/piper_tts.py/supertonic_tts.py directly shows
# none of them expose pause()/resume()/set_rate()/set_volume() at all
# (only speak_blocking()/stop()) - only Sapi5Voice has the full feature
# set this dialog and the Speech menu's Rate/Volume/Pause/Resume
# commands actually need. Selecting a neural engine as the active voice
# is a separate, larger integration (graceful degradation of Pause/
# Resume/Rate/Volume for engines that don't support them) left for a
# follow-up rather than half-wired here.

import threading

import unohelper
from com.sun.star.awt import XActionListener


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


class SpeechSettingsController:
    def __init__(self, context):
        self.context = context
        self.dialog = None
        self._voices = []  # List[sapi5.VoiceInfo] - matches VoiceList row order
        self._devices = []  # List[sapi5_output.AudioDeviceInfo] - matches OutputDeviceCombo rows 1+

    def _c(self, name):
        return self.dialog.getControl(name)

    def show(self):
        dialog_provider = self.context.ServiceManager.createInstanceWithContext(
            "com.sun.star.awt.DialogProvider2", self.context
        )
        self.dialog = dialog_provider.createDialog(
            "vnd.sun.star.extension://org.scanmaster.bridge/dialogs/SpeechSettings.xdl"
        )
        self._wire_events()
        self._on_loaded()
        self.dialog.execute()
        self.dialog.dispose()

    def _wire_events(self):
        self._c("TestBtn").addActionListener(_ActionListener(self._on_test_click))
        self._c("SaveBtn").addActionListener(_ActionListener(self._on_save_click))
        self._c("CancelBtn").addActionListener(_ActionListener(self._on_cancel_click))

    def _on_loaded(self):
        from scanmaster_app import sapi5, sapi5_output

        self._voices = sapi5.list_voices()
        self._c("VoiceList").getModel().StringItemList = tuple(f"{v.name} ({v.language})" for v in self._voices)

        # Row 0 is always "System Default" (device=None), matching
        # PopulateOutputDeviceCombo's own real convention exactly.
        self._devices = sapi5_output.list_output_devices()
        self._c("OutputDeviceCombo").getModel().StringItemList = ("System Default",) + tuple(
            d.name for d in self._devices
        )

        db = _open_prefs_db()
        try:
            saved_id = db.get_setting("prefs.speech_voice_id")
            self._c("RateField").setValue(db.get_setting_int("prefs.speech_rate", 0))
            self._c("VolumeField").setValue(db.get_setting_int("prefs.speech_volume", 100))
            saved_granularity = db.get_setting_int("prefs.speech_chunk_granularity", 4)
            saved_device_name = db.get_setting("prefs.speech_output_device")
            self._c("PanField").setValue(db.get_setting_int("prefs.speech_pan", 50))
        finally:
            db.close()

        if saved_id:
            for i, v in enumerate(self._voices):
                if v.id == saved_id:
                    self._c("VoiceList").selectItemPos(i, True)
                    break
        elif self._voices:
            self._c("VoiceList").selectItemPos(0, True)

        # ChunkGranularityCombo rows are in the same order as
        # ChunkGranularity's real int values (1=Character..7=Section) -
        # row index 0 == value 1, so subtract 1.
        self._c("ChunkGranularityCombo").selectItemPos(max(0, min(6, saved_granularity - 1)), True)

        device_pos = 0
        if saved_device_name:
            for i, d in enumerate(self._devices):
                if d.name == saved_device_name:
                    device_pos = i + 1  # +1 for the "System Default" row
                    break
        self._c("OutputDeviceCombo").selectItemPos(device_pos, True)

    def _selected_voice(self):
        pos = self._c("VoiceList").getSelectedItemPos()
        if 0 <= pos < len(self._voices):
            return self._voices[pos]
        return None

    def _selected_device(self):
        """Returns the selected `AudioDeviceInfo`, or `None` for "System
        Default" (row 0)."""
        pos = self._c("OutputDeviceCombo").getSelectedItemPos()
        if pos <= 0 or pos - 1 >= len(self._devices):
            return None
        return self._devices[pos - 1]

    # ── Test Voice ───────────────────────────────────────────────────

    def _on_test_click(self):
        voice = self._selected_voice()
        rate = int(self._c("RateField").getValue())
        volume = int(self._c("VolumeField").getValue())
        device = self._selected_device()
        pan_percent = int(self._c("PanField").getValue())
        self._c("TestBtn").getModel().Enabled = False
        self._set_status("Speaking test phrase...")
        threading.Thread(
            target=self._test_worker,
            args=(voice, rate, volume, device, pan_percent),
            name="scanmaster-speech-test",
            daemon=True,
        ).start()

    def _test_worker(self, voice_info, rate, volume, device_info, pan_percent):
        import scanmaster_bridge

        scanmaster_bridge._ensure_pywin32_importable()
        import pythoncom

        from scanmaster_app import sapi5_output

        pythoncom.CoInitialize()
        try:
            sapi5_output.speak_to_device(
                "This is a test of the selected voice, rate, volume, output device, and pan.",
                voice_id=voice_info.id if voice_info is not None else None,
                rate=rate,
                volume=volume,
                device=device_info.index if device_info is not None else None,
                pan=(pan_percent - 50) / 50.0,  # matches PanPercentToInternal exactly
            )
        except Exception as e:  # noqa: BLE001 - a failed test must never crash the dialog
            self._set_status(f"Test failed: {e}")
            return
        finally:
            pythoncom.CoUninitialize()
        self._set_status("")
        self._c("TestBtn").getModel().Enabled = True

    # ── Save / Cancel ────────────────────────────────────────────────

    def _on_save_click(self):
        voice = self._selected_voice()
        device = self._selected_device()
        db = _open_prefs_db()
        try:
            if voice is not None:
                db.set_setting("prefs.speech_voice_id", voice.id)
            db.set_setting_int("prefs.speech_rate", int(self._c("RateField").getValue()))
            db.set_setting_int("prefs.speech_volume", int(self._c("VolumeField").getValue()))
            granularity_pos = self._c("ChunkGranularityCombo").getSelectedItemPos()
            db.set_setting_int("prefs.speech_chunk_granularity", granularity_pos + 1)
            db.set_setting("prefs.speech_output_device", device.name if device is not None else "")
            db.set_setting_int("prefs.speech_pan", int(self._c("PanField").getValue()))
        finally:
            db.close()

        # Real, load-bearing follow-through: the Speech menu's own
        # Rate/Volume state (scanmaster_bridge.py's module-level
        # _read_rate/_read_volume/_read_voice_id) must reflect what was
        # just saved immediately, not only after this soffice.exe is
        # restarted - force a reload the next time any Speech command
        # reads it.
        import scanmaster_bridge

        scanmaster_bridge._speech_prefs_loaded = False

        self.dialog.endExecute()

    def _on_cancel_click(self):
        self.dialog.endExecute()

    def _set_status(self, text):
        self._c("StatusLabel").getModel().Label = text


def show_speech_settings_dialog(context):
    SpeechSettingsController(context).show()
