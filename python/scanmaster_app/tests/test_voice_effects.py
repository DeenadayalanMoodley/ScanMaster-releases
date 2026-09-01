from scanmaster_app.voice_effects import (
    ALL_EFFECT_TYPES,
    EffectSelection,
    EffectSlot,
    EffectType,
    EqualizerParams,
    ReverbParams,
    VoiceEffectSettings,
    params_class_for,
    params_from_json,
    params_to_json,
)


def test_effect_selection_none_has_all_8_effect_types_disabled():
    sel = EffectSelection.none()
    assert sel.is_no_op
    for t in ALL_EFFECT_TYPES:
        assert sel.get(t) == EffectSlot(enabled=False, preset_name=None)


def test_effect_selection_with_slot_enables_one_effect_without_touching_others():
    sel = EffectSelection.none().with_slot(EffectType.REVERB, EffectSlot(enabled=True, preset_name="Hall"))
    assert sel.is_no_op is False
    assert sel.get(EffectType.REVERB) == EffectSlot(enabled=True, preset_name="Hall")
    assert sel.get(EffectType.ECHO) == EffectSlot(enabled=False, preset_name=None)


def test_effect_selection_json_round_trip():
    sel = EffectSelection.none()
    sel = sel.with_slot(EffectType.REVERB, EffectSlot(enabled=True, preset_name="Hall"))
    sel = sel.with_slot(EffectType.EQUALIZER, EffectSlot(enabled=True, preset_name="Warm"))
    restored = EffectSelection.from_json(sel.to_json())
    assert restored.get(EffectType.REVERB) == EffectSlot(enabled=True, preset_name="Hall")
    assert restored.get(EffectType.EQUALIZER) == EffectSlot(enabled=True, preset_name="Warm")
    assert restored.get(EffectType.ECHO) == EffectSlot(enabled=False, preset_name=None)


def test_effect_selection_from_json_handles_none_empty_and_garbage():
    assert EffectSelection.from_json(None) is None
    assert EffectSelection.from_json("") is None
    assert EffectSelection.from_json("not json") is None


def test_voice_effect_settings_none_is_a_no_op():
    assert VoiceEffectSettings.none().is_no_op is True


def test_voice_effect_settings_is_no_op_false_when_any_effect_enabled():
    settings = VoiceEffectSettings(chorus_enabled=True)
    assert settings.is_no_op is False


def test_params_round_trip_json_for_every_effect_type():
    for effect_type in ALL_EFFECT_TYPES:
        cls = params_class_for(effect_type)
        default_instance = cls()
        raw = params_to_json(default_instance)
        restored = params_from_json(effect_type, raw)
        assert restored == default_instance


def test_params_from_json_ignores_unknown_keys():
    raw = '{"Mix":0.9,"RoomSize":0.9,"SomeFutureField":123}'
    parsed = params_from_json(EffectType.REVERB, raw)
    assert parsed == ReverbParams(Mix=0.9, RoomSize=0.9)


def test_equalizer_params_default_is_flat():
    assert EqualizerParams() == EqualizerParams(BassDb=0.0, MidDb=0.0, TrebleDb=0.0)
