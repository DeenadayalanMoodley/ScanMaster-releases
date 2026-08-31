# Speech Settings dialog - growing incrementally toward the full C#
# SpeechSettingsDialog.xaml/.xaml.cs experience. Currently covers: named
# speech profiles, voice selection, default Rate/Volume, chunk
# granularity, output device selection, pan, and a Test Voice button.
#
# Real profile architecture, direct port of PreferencesDb.cs's own
# SpeechProfile table/CRUD (preferences_db.py's SpeechProfile/
# get_speech_profiles/get_active_speech_profile/upsert_speech_profile/
# delete_speech_profile) plus SpeechSettingsDialog.xaml.cs's own real UX:
# profiles are the source of truth once any exist, but every save also
# mirrors the active profile's fields into the SAME flat prefs.* keys
# this dialog already used before profiles existed (prefs.speech_rate/
# prefs.speech_volume/prefs.speech_voice_id/prefs.speech_output_device/
# prefs.speech_pan) - exactly matching SyncLegacyPrefsToActiveProfile's
# own real purpose in the C# original ("older code paths that still
# read them stay aligned with the profile table"). This means
# scanmaster_bridge.py's Read All/Read from Cursor worker needs NO
# changes at all to become profile-aware - it already reads the
# mirrored flat keys. A fresh install with zero saved profiles falls
# back to whatever flat prefs.* already held (unchanged behavior from
# before this slice) - matches the C# original's own real behavior:
# no profile is auto-seeded, LoadProfiles() just finds nothing to apply.
# chunk granularity is deliberately NOT part of a profile - reading
# PreferencesDb.cs's own SpeechProfile record confirms it has no
# granularity field at all in the C# original either, it's a single
# flat setting outside the profile system.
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


class SpeechSettingsController:
    def __init__(self, context):
        self.context = context
        self.dialog = None
        self._voices = []  # List[sapi5.VoiceInfo] - matches VoiceList row order
        self._devices = []  # List[sapi5_output.AudioDeviceInfo] - matches OutputDeviceCombo rows 1+
        self._profiles = []  # List[SpeechProfile] - matches ProfileCombo row order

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
        self._c("ProfileCombo").addItemListener(_ItemListener(self._on_profile_selection_changed))
        self._c("SaveProfileBtn").addActionListener(_ActionListener(self._on_save_profile_click))
        self._c("DeleteProfileBtn").addActionListener(_ActionListener(self._on_delete_profile_click))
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

        self._refresh_profile_combo()
        active_profile = self._selected_profile()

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
        # row index 0 == value 1, so subtract 1. Not part of the profile
        # system (see this module's own doc comment) - always flat prefs.
        self._c("ChunkGranularityCombo").selectItemPos(max(0, min(6, saved_granularity - 1)), True)

        device_pos = 0
        if saved_device_name:
            for i, d in enumerate(self._devices):
                if d.name == saved_device_name:
                    device_pos = i + 1  # +1 for the "System Default" row
                    break
        self._c("OutputDeviceCombo").selectItemPos(device_pos, True)

        # An active profile (if any exists) is the real source of truth
        # for Voice/Rate/Volume/OutputDevice/Pan - overrides whatever the
        # flat prefs.* loading above just set, matching LoadProfiles'
        # own real "ApplyProfile(active)" call in the C# original.
        if active_profile is not None:
            self._apply_profile(active_profile)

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

    # ── Profile management ───────────────────────────────────────────
    # Direct port of SpeechSettingsDialog.xaml.cs's own LoadProfiles/
    # ApplyProfile/SaveCurrentProfile/DeleteProfile_Click.

    def _refresh_profile_combo(self, select_id=None):
        db = _open_prefs_db()
        try:
            self._profiles = db.get_speech_profiles()
            active = db.get_active_speech_profile()
        finally:
            db.close()

        self._c("ProfileCombo").getModel().StringItemList = tuple(p.name for p in self._profiles)

        target_id = select_id if select_id is not None else (active.id if active is not None else None)
        if target_id is not None:
            for i, p in enumerate(self._profiles):
                if p.id == target_id:
                    self._c("ProfileCombo").selectItemPos(i, True)
                    return
        if self._profiles:
            self._c("ProfileCombo").selectItemPos(0, True)

    def _selected_profile(self):
        pos = self._c("ProfileCombo").getSelectedItemPos()
        if 0 <= pos < len(self._profiles):
            return self._profiles[pos]
        return None

    def _apply_profile(self, p):
        self._c("ProfileNameField").setText(p.name)
        self._c("RateField").setValue(max(-10, min(10, p.rate)))
        self._c("VolumeField").setValue(max(0, min(100, p.volume)))
        if p.voice:
            for i, v in enumerate(self._voices):
                if v.id == p.voice:
                    self._c("VoiceList").selectItemPos(i, True)
                    break
        device_pos = 0
        if p.output_device_id:
            for i, d in enumerate(self._devices):
                if d.name == p.output_device_id:
                    device_pos = i + 1
                    break
        self._c("OutputDeviceCombo").selectItemPos(device_pos, True)
        # Inverse of PanPercentToInternal: percent = pan*50 + 50.
        self._c("PanField").setValue(max(0, min(100, round(p.pan * 50 + 50))))

    def _on_profile_selection_changed(self):
        p = self._selected_profile()
        if p is not None:
            self._apply_profile(p)

    def _on_save_profile_click(self):
        from scanmaster_app.preferences_db import SpeechProfile

        name = self._c("ProfileNameField").getText().strip()
        if not name:
            self._set_status("Enter a profile name.")
            return

        voice = self._selected_voice()
        device = self._selected_device()
        pan_percent = int(self._c("PanField").getValue())
        profile = SpeechProfile(
            id=0,
            name=name,
            engine="sapi5",
            voice=voice.id if voice is not None else "",
            rate=int(self._c("RateField").getValue()),
            volume=int(self._c("VolumeField").getValue()),
            is_active=True,
            output_device_id=device.name if device is not None else None,
            pan=(pan_percent - 50) / 50.0,
        )

        db = _open_prefs_db()
        try:
            db.upsert_speech_profile(profile)
            saved = next((p for p in db.get_speech_profiles() if p.name == name), None)
        finally:
            db.close()

        self._sync_flat_prefs_from_profile(profile)
        self._refresh_profile_combo(select_id=saved.id if saved is not None else None)
        self._set_status(f"Saved profile '{name}'.")

    def _on_delete_profile_click(self):
        p = self._selected_profile()
        if p is None:
            return
        if p.name == "Default":
            # Matches DeleteProfile_Click's own real protection exactly.
            self._set_status("The Default profile cannot be deleted.")
            return
        if not self._confirm(f"Delete profile \"{p.name}\"?", "Delete Profile"):
            return
        db = _open_prefs_db()
        try:
            db.delete_speech_profile(p.id)
        finally:
            db.close()
        self._refresh_profile_combo()
        self._set_status(f"Deleted profile '{p.name}'.")

    def _confirm(self, message, title):
        """Real native Yes/No confirmation, direct equivalent of
        DeleteProfile_Click's own `MessageBox.Show(..., YesNo, Question)`
        - live-verified via `com.sun.star.awt.Toolkit.createMessageBox`
        against this dialog's own peer (confirmed real: a genuine native
        message box is created and disposed cleanly). Previously skipped
        as a flagged simplification since this codebase hadn't used
        UNO's message-box API before; now proven, so real confirmation
        replaces the earlier "delete immediately" behavior."""
        from com.sun.star.awt.MessageBoxButtons import BUTTONS_YES_NO
        from com.sun.star.awt.MessageBoxResults import YES
        from com.sun.star.awt.MessageBoxType import QUERYBOX

        toolkit = self.context.ServiceManager.createInstanceWithContext("com.sun.star.awt.Toolkit", self.context)
        box = toolkit.createMessageBox(self.dialog.getPeer(), QUERYBOX, BUTTONS_YES_NO, title, message)
        try:
            return box.execute() == YES
        finally:
            box.dispose()

    def _sync_flat_prefs_from_profile(self, p):
        """Direct port of SyncLegacyPrefsToActiveProfile - mirrors a
        saved profile's fields into the same flat prefs.* keys the
        Speech menu's Rate/Volume/Voice commands already read, so they
        stay aligned with the profile table without needing their own
        profile-awareness."""
        import scanmaster_bridge

        db = _open_prefs_db()
        try:
            if p.voice:
                db.set_setting("prefs.speech_voice_id", p.voice)
            db.set_setting_int("prefs.speech_rate", p.rate)
            db.set_setting_int("prefs.speech_volume", p.volume)
            db.set_setting("prefs.speech_output_device", p.output_device_id or "")
            db.set_setting_int("prefs.speech_pan", round(p.pan * 50 + 50))
        finally:
            db.close()
        scanmaster_bridge._speech_prefs_loaded = False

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

        # Direct port of PersistActiveProfileFromUi: if a profile is
        # currently selected (not just flat prefs), OK/Save also updates
        # THAT profile's stored row with whatever the dialog's controls
        # currently hold - matches Ok_Click's own real behavior exactly.
        selected_profile = self._selected_profile()
        if selected_profile is not None:
            from scanmaster_app.preferences_db import SpeechProfile

            pan_percent = int(self._c("PanField").getValue())
            updated = SpeechProfile(
                id=selected_profile.id,
                name=selected_profile.name,
                engine="sapi5",
                voice=voice.id if voice is not None else "",
                rate=int(self._c("RateField").getValue()),
                volume=int(self._c("VolumeField").getValue()),
                is_active=True,
                output_device_id=device.name if device is not None else None,
                pan=(pan_percent - 50) / 50.0,
            )
            db = _open_prefs_db()
            try:
                db.upsert_speech_profile(updated)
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
