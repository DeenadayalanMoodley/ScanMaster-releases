"""Resolves an `EffectSelection` (per-effect enabled flag + preset name,
what a speech profile/element style actually stores) into a fully
parameterized `VoiceEffectSettings` (what `effects_chain.py`'s DSP chain
actually needs), by looking up each enabled effect's named preset in
`PreferencesDb`. Direct port of `EffectPresetResolver.cs`.

Resolving fresh at apply time (rather than freezing parameters into the
profile/style at save time) is deliberate: editing a preset in the
Voice Effects dialog should immediately change the sound of every
profile/style that references it by name, not just new ones.
"""

from __future__ import annotations

from typing import Optional

from scanmaster_app.preferences_db import PreferencesDb
from scanmaster_app.voice_effects import (
    ALL_EFFECT_TYPES,
    EffectSelection,
    VoiceEffectSettings,
    params_class_for,
    params_from_json,
)


def resolve(db: PreferencesDb, selection: Optional[EffectSelection]) -> VoiceEffectSettings:
    if selection is None or selection.is_no_op:
        return VoiceEffectSettings.none()

    kwargs = {}
    for effect_type in ALL_EFFECT_TYPES:
        slot = selection.get(effect_type)
        field = effect_type.value.lower()
        kwargs[f"{field}_enabled"] = slot.enabled
        kwargs[field] = _load(db, effect_type, slot.preset_name) if slot.enabled else None
    return VoiceEffectSettings(**kwargs)


def _load(db: PreferencesDb, effect_type, preset_name: Optional[str]):
    if not preset_name:
        return None
    preset = db.get_effect_preset(effect_type.value, preset_name)
    if preset is None:
        return None
    try:
        return params_from_json(effect_type, preset.params_json)
    except (ValueError, TypeError, KeyError):
        return None
