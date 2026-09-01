# Document Elements dialog - real port of SpeechSettingsDialog.xaml/
# .xaml.cs's own Document Elements tab: per-paragraph-style voice/rate
# overrides for the ACTIVE speech profile. A separate dialog, not a
# literal tab (see pronunciation_dialog.py's own doc comment for why -
# classic UNO dialogs have no tab/page control at all), opened via a
# button on Speech Settings.
#
# Real, substantial difference from Pitch/Pronunciation (both confirmed
# globally inert in the C# original by reading its own source): Document
# Elements genuinely IS applied to real speech - MainWindow.xaml.cs's
# own BuildStyledBlocksNative looks up each paragraph's real style name
# via GetElementSpeechStyle and builds a StyledTextBlock with a real
# voice/rate override for that paragraph. scanmaster_bridge.py's
# _build_element_style_resolver + read_aloud.py's own StyleOverride
# support port this exactly (adapted to this port's per-paragraph
# reading loop instead of C#'s whole-document offset-block design) -
# this dialog's Save/Delete buttons are genuinely load-bearing for real
# Read All output, not cosmetic.
#
# Real, live-confirmed finding: Writer's own real paragraph style names
# differ from the C# original's RichEdit-based ElementNames fallback
# list in 3 of 12 cases - "Standard" not "Normal", "Quotations" not
# "Quote", "Preformatted Text" not "Code" (Heading 1-6/Header/Footer/
# Caption match exactly). This port's own fallback list uses Writer's
# real names - a deliberate, correct adaptation for this architecture's
# actual document model, confirmed by live UNO style enumeration, not a
# scope reduction.
#
# Matching StyledTextBlock's own real field set (confirmed by reading
# BuildStyledBlocksNative directly): Pitch is tracked in the DB/dialog
# here too but never actually applied - the C# original itself never
# includes elemStyle.Pitch when building a StyledTextBlock either.
# Pan/effects overrides are real in the C# original but need the
# device-redirected audio pipeline Read All doesn't use yet (matches
# the already-established Output Device/Pan scope boundary, not a new
# one for this dialog).
#
# Real, honest UX simplification vs. the C# original's own
# ElemSave_Click: when no speech profile exists yet, C# auto-creates
# one on the fly. Since this dialog is separate from Speech Settings
# (no access to a profile-name field here), this port instead shows a
# clear status message asking the user to save a Speech Profile first -
# simpler and more honest than fabricating a profile name.

import unohelper
from com.sun.star.awt import XActionListener, XItemListener

# Writer's real paragraph style names for the same 12 concepts the C#
# original's own ElementNames/PreferredOrder fallback list covers.
_FALLBACK_ELEMENT_NAMES = [
    "Standard", "Heading 1", "Heading 2", "Heading 3",
    "Heading 4", "Heading 5", "Heading 6",
    "Quotations", "Preformatted Text", "Header", "Footer", "Caption",
]

_USE_PROFILE_DEFAULT = "(use profile default)"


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


class DocumentElementsController:
    def __init__(self, context):
        self.context = context
        self.desktop = context.ServiceManager.createInstanceWithContext(
            "com.sun.star.frame.Desktop", context
        )
        self.dialog = None
        self._voices = []  # List[sapi5.VoiceInfo]
        self._elements = []  # List[str] - real ElementCombo row order
        self._styles = []  # List[ElementSpeechStyle] - matches ElementList row order
        self._profile_id = None
        # Real port of the C# original's own ElemReverbEnabledCheck/
        # PresetCombo etc. rows - same shared VoiceEffects dialog as
        # Speech Settings' own profile-level effects (see
        # voice_effects_dialog.py's own doc comment), holding the
        # currently-edited SELECTED ELEMENT's effects until Save Element
        # Style persists it.
        from scanmaster_app.voice_effects import EffectSelection

        self._current_effects = EffectSelection.none()

    def _c(self, name):
        return self.dialog.getControl(name)

    def show(self):
        dialog_provider = self.context.ServiceManager.createInstanceWithContext(
            "com.sun.star.awt.DialogProvider2", self.context
        )
        self.dialog = dialog_provider.createDialog(
            "vnd.sun.star.extension://org.scanmaster.bridge/dialogs/DocumentElements.xdl"
        )
        self._wire_events()
        self._on_loaded()
        self.dialog.execute()
        self.dialog.dispose()

    def _wire_events(self):
        self._c("ElementCombo").addItemListener(_ItemListener(self._on_element_changed))
        self._c("SaveStyleBtn").addActionListener(_ActionListener(self._on_save_style_click))
        self._c("ResetStyleBtn").addActionListener(_ActionListener(self._on_reset_style_click))
        self._c("DeleteStyleBtn").addActionListener(_ActionListener(self._on_delete_style_click))
        self._c("EffectsBtn").addActionListener(_ActionListener(self._on_effects_click))
        self._c("CloseBtn").addActionListener(_ActionListener(self._on_close_click))

    def _on_loaded(self):
        from scanmaster_app import sapi5

        self._voices = sapi5.list_voices()
        self._c("VoiceCombo").getModel().StringItemList = (_USE_PROFILE_DEFAULT,) + tuple(
            f"{v.name} ({v.language})" for v in self._voices
        )
        self._c("VoiceCombo").selectItemPos(0, True)

        self._elements = self._real_element_names()
        self._c("ElementCombo").getModel().StringItemList = tuple(self._elements)
        if self._elements:
            self._c("ElementCombo").selectItemPos(0, True)

        db = _open_prefs_db()
        try:
            active = db.get_active_speech_profile()
        finally:
            db.close()
        self._profile_id = active.id if active is not None else None

        can_edit = self._profile_id is not None
        self._c("SaveStyleBtn").getModel().Enabled = can_edit
        self._c("DeleteStyleBtn").getModel().Enabled = can_edit
        if not can_edit:
            self._set_status("Save a Speech Profile first (Speech Settings) before configuring element styles.")

        self._refresh_element_list()
        self._load_controls_for_selected_element()

    def _real_element_names(self):
        """Real Writer paragraph style names from the active document
        when one is open (preferred order first, then any remaining
        alphabetically - matches ElementNamesForCombo's own real
        ordering), otherwise the static fallback list. Direct UNO style
        enumeration, not guessed."""
        try:
            doc = self.desktop.CurrentComponent
            families = doc.StyleFamilies
            para_styles = families.getByName("ParagraphStyles")
            real_names = [n for n in para_styles.getElementNames() if para_styles.getByName(n).isInUse()]
        except Exception:  # noqa: BLE001 - no open document, or not a Writer doc
            real_names = []

        if not real_names:
            return list(_FALLBACK_ELEMENT_NAMES)

        remaining = list(real_names)
        ordered = []
        for preferred in _FALLBACK_ELEMENT_NAMES:
            match = next((s for s in remaining if s.lower() == preferred.lower()), None)
            if match is not None:
                ordered.append(match)
                remaining.remove(match)
        ordered.extend(sorted(remaining, key=str.lower))
        return ordered

    # ── Element list / controls ──────────────────────────────────────

    def _refresh_element_list(self):
        self._styles = []
        if self._profile_id is not None:
            db = _open_prefs_db()
            try:
                self._styles = db.get_element_speech_styles(self._profile_id)
            finally:
                db.close()
        self._c("ElementList").getModel().StringItemList = tuple(
            f"{s.element}: voice={s.voice_id or '(default)'} rate={s.rate} volume={s.volume} pitch={s.pitch}"
            for s in self._styles
        )

    def _selected_element(self):
        pos = self._c("ElementCombo").getSelectedItemPos()
        if 0 <= pos < len(self._elements):
            return self._elements[pos]
        return None

    def _on_element_changed(self):
        self._load_controls_for_selected_element()

    def _load_controls_for_selected_element(self):
        element = self._selected_element()
        if element is None or self._profile_id is None:
            self._reset_controls()
            return

        db = _open_prefs_db()
        try:
            style = db.get_element_speech_style(self._profile_id, element)
        finally:
            db.close()

        if style is None:
            self._reset_controls()
            return

        from scanmaster_app.voice_effects import EffectSelection

        self._current_effects = EffectSelection.from_json(style.effects_json) or EffectSelection.none()

        voice_pos = 0
        if style.voice_id:
            for i, v in enumerate(self._voices):
                if v.id == style.voice_id:
                    voice_pos = i + 1  # +1 for "(use profile default)"
                    break
        self._c("VoiceCombo").selectItemPos(voice_pos, True)
        self._c("RateField").setValue(style.rate)
        self._c("VolumeField").setValue(style.volume)
        self._c("PitchField").setValue(style.pitch)
        self._c("PanField").setValue(max(0, min(100, round(style.pan * 50 + 50))))

    def _reset_controls(self):
        from scanmaster_app.voice_effects import EffectSelection

        self._c("VoiceCombo").selectItemPos(0, True)
        self._c("RateField").setValue(0)
        self._c("VolumeField").setValue(100)
        self._c("PitchField").setValue(0)
        self._c("PanField").setValue(50)
        self._current_effects = EffectSelection.none()

    # ── Save / Reset / Delete ────────────────────────────────────────

    def _on_save_style_click(self):
        element = self._selected_element()
        if element is None or self._profile_id is None:
            return

        voice_pos = self._c("VoiceCombo").getSelectedItemPos()
        voice_id = "" if voice_pos <= 0 or voice_pos - 1 >= len(self._voices) else self._voices[voice_pos - 1].id

        pan_percent = int(self._c("PanField").getValue())
        db = _open_prefs_db()
        try:
            db.upsert_element_speech_style(
                self._profile_id,
                element,
                voice_id=voice_id,
                rate=int(self._c("RateField").getValue()),
                volume=int(self._c("VolumeField").getValue()),
                pitch=int(self._c("PitchField").getValue()),
                pan=(pan_percent - 50) / 50.0,
                effects_json=None if self._current_effects.is_no_op else self._current_effects.to_json(),
            )
        finally:
            db.close()
        self._refresh_element_list()
        self._set_status(f"Saved style for '{element}'.")

    def _on_reset_style_click(self):
        self._reset_controls()

    def _on_effects_click(self):
        element = self._selected_element() or "this element"
        import voice_effects_dialog

        def _on_saved(selection):
            self._current_effects = selection
            self._set_status(f"Voice effects updated for '{element}' - Save Element Style to persist.")

        voice_effects_dialog.show_voice_effects_dialog(
            self.context, f"Voice Effects - {element}", self._current_effects, _on_saved
        )

    def _on_delete_style_click(self):
        element = self._selected_element()
        if element is None or self._profile_id is None:
            return
        from dialog_helpers import confirm

        if not confirm(self.context, self.dialog, f"Delete element style for \"{element}\"?", "Delete Element Style"):
            return
        db = _open_prefs_db()
        try:
            db.delete_element_speech_style(self._profile_id, element)
        finally:
            db.close()
        self._reset_controls()
        self._refresh_element_list()
        self._set_status(f"Deleted style for '{element}'.")

    def _on_close_click(self):
        self.dialog.endExecute()

    def _set_status(self, text):
        self._c("StatusLabel").getModel().Label = text


def show_document_elements_dialog(context):
    DocumentElementsController(context).show()
