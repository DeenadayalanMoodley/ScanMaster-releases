from scanmaster_app.effect_presets import resolve
from scanmaster_app.preferences_db import PreferencesDb
from scanmaster_app.voice_effects import EffectSelection, EffectSlot, EffectType, ReverbParams, VoiceEffectSettings


def test_resolve_none_selection_is_a_no_op():
    db = PreferencesDb.open_in_memory()
    assert resolve(db, None) == VoiceEffectSettings.none()


def test_resolve_no_op_selection_is_a_no_op():
    db = PreferencesDb.open_in_memory()
    assert resolve(db, EffectSelection.none()) == VoiceEffectSettings.none()


def test_resolve_looks_up_the_real_preset_by_name():
    db = PreferencesDb.open_in_memory()
    sel = EffectSelection.none().with_slot(EffectType.REVERB, EffectSlot(enabled=True, preset_name="Hall"))
    settings = resolve(db, sel)
    assert settings.reverb_enabled is True
    assert settings.reverb == ReverbParams(Mix=0.42, RoomSize=0.72)  # the real seeded "Hall" preset
    assert settings.echo_enabled is False
    assert settings.echo is None


def test_resolve_reflects_the_current_preset_definition_not_a_frozen_snapshot():
    """Editing a preset should change the sound of every profile/style
    that references it by name - the whole reason presets are resolved
    fresh at apply time instead of frozen into the profile/style JSON."""
    db = PreferencesDb.open_in_memory()
    sel = EffectSelection.none().with_slot(EffectType.ECHO, EffectSlot(enabled=True, preset_name="Slapback"))
    before = resolve(db, sel)
    assert before.echo.DelayMs == 90

    db.upsert_effect_preset("Echo", "Slapback", '{"DelayMs":42,"Feedback":0.15,"Mix":0.30}')
    after = resolve(db, sel)
    assert after.echo.DelayMs == 42


def test_resolve_missing_preset_name_disables_that_effect_gracefully():
    db = PreferencesDb.open_in_memory()
    sel = EffectSelection.none().with_slot(EffectType.REVERB, EffectSlot(enabled=True, preset_name="Does Not Exist"))
    settings = resolve(db, sel)
    assert settings.reverb_enabled is True
    assert settings.reverb is None  # a stale/deleted preset name must never crash resolution


def test_resolve_multiple_effects_at_once():
    db = PreferencesDb.open_in_memory()
    sel = EffectSelection.none()
    sel = sel.with_slot(EffectType.REVERB, EffectSlot(enabled=True, preset_name="Church"))
    sel = sel.with_slot(EffectType.EQUALIZER, EffectSlot(enabled=True, preset_name="Bass Boost"))
    settings = resolve(db, sel)
    assert settings.reverb_enabled and settings.reverb.RoomSize == 0.85
    assert settings.equalizer_enabled and settings.equalizer.BassDb == 8
    assert settings.chorus_enabled is False
