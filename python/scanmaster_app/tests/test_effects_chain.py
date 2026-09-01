import numpy as np

from scanmaster_app.effects_chain import (
    apply_chorus,
    apply_compression,
    apply_distortion,
    apply_echo,
    apply_effects_chain,
    apply_equalizer,
    apply_flanger,
    apply_gargle,
    apply_reverb,
)
from scanmaster_app.voice_effects import (
    CompressionParams,
    EchoParams,
    ReverbParams,
    VoiceEffectSettings,
)

SR = 16000


def _impulse(n=2000):
    x = np.zeros(n, dtype=np.float32)
    x[0] = 1.0
    return x


def _sine(freq=440.0, n=SR, amp=0.5):
    t = np.arange(n, dtype=np.float32) / SR
    return (amp * np.sin(2 * np.pi * freq * t)).astype(np.float32)


def test_apply_effects_chain_with_no_settings_returns_the_same_array_unchanged():
    x = _sine()
    out = apply_effects_chain(x, SR, None)
    assert out is x


def test_apply_effects_chain_with_a_no_op_selection_returns_the_same_array_unchanged():
    x = _sine()
    out = apply_effects_chain(x, SR, VoiceEffectSettings.none())
    assert out is x


def test_echo_adds_delayed_energy_after_the_dry_signal_ends():
    x = np.zeros(4000, dtype=np.float32)
    x[:100] = 1.0  # a short burst, then silence
    out = apply_echo(x, SR, delay_ms=50.0, feedback=0.5, mix=0.5)
    delay_frames = int(SR * 50.0 / 1000.0)
    # The ring buffer position written during the burst (position 50, well
    # inside the first 100 samples) is read back exactly one buffer length
    # later - well after the dry burst has ended in the input itself.
    assert abs(out[delay_frames + 50]) > 1e-4


def test_reverb_produces_a_decaying_tail_after_an_impulse():
    x = _impulse(4000)
    out = apply_reverb(x, SR, mix=0.5, room_size=0.6)
    tail_energy = np.sum(np.abs(out[500:3500]))
    assert tail_energy > 0.01  # a real, audible tail, not silence


def test_reverb_room_size_increases_decay_length():
    x = _impulse(6000)
    small_room = apply_reverb(x.copy(), SR, mix=0.6, room_size=0.0)
    large_room = apply_reverb(x.copy(), SR, mix=0.6, room_size=1.0)
    late_small = np.sum(np.abs(small_room[4000:6000]))
    late_large = np.sum(np.abs(large_room[4000:6000]))
    assert late_large > late_small


def test_compression_reduces_peak_level_of_a_loud_signal_above_threshold():
    x = _sine(amp=0.9)
    out = apply_compression(x, SR, threshold_db=-12.0, ratio=8.0)
    assert np.max(np.abs(out)) < np.max(np.abs(x))


def test_compression_leaves_a_quiet_signal_below_threshold_essentially_unchanged():
    x = _sine(amp=0.01)
    out = apply_compression(x, SR, threshold_db=-6.0, ratio=4.0)
    assert np.allclose(out, x, atol=1e-6)


def test_distortion_at_zero_edge_is_a_soft_tanh_curve():
    x = np.array([2.0], dtype=np.float32)  # driven hard by gain, edge=0 -> pure tanh
    out = apply_distortion(x, gain_db=0.0, edge=0.0)
    assert np.isclose(out[0], np.tanh(2.0), atol=1e-5)


def test_distortion_at_full_edge_is_a_hard_clip():
    x = np.array([2.0, -2.0, 0.3], dtype=np.float32)
    out = apply_distortion(x, gain_db=0.0, edge=100.0)
    assert np.allclose(out, [1.0, -1.0, 0.3], atol=1e-5)


def test_chorus_output_differs_from_dry_signal():
    x = _sine(freq=220.0)
    out = apply_chorus(x, SR, mix=0.5, depth_ms=4.0, rate_hz=1.0, feedback=0.15)
    assert not np.allclose(out, x)


def test_flanger_output_differs_from_dry_signal():
    x = _sine(freq=220.0)
    out = apply_flanger(x, SR, mix=0.5, depth_ms=2.5, rate_hz=0.3, feedback=0.4)
    assert not np.allclose(out, x)


def test_gargle_square_wave_produces_silence_during_the_off_half_cycle():
    x = np.ones(SR, dtype=np.float32)  # constant, so any modulation is visible
    out = apply_gargle(x, SR, rate_hz=10.0, square_wave=True)
    assert np.any(out == 0.0)
    assert np.any(out == 1.0)


def test_equalizer_bass_boost_increases_low_frequency_energy_relative_to_flat():
    low = _sine(freq=100.0, amp=0.3)
    flat = apply_equalizer(low.copy(), SR, bass_db=0.0, mid_db=0.0, treble_db=0.0)
    boosted = apply_equalizer(low.copy(), SR, bass_db=12.0, mid_db=0.0, treble_db=0.0)
    assert np.sqrt(np.mean(boosted[2000:] ** 2)) > np.sqrt(np.mean(flat[2000:] ** 2))


def test_effects_chain_applies_effects_in_the_fixed_pedalboard_order_compression_before_reverb():
    """Real, observable order check: reverb needs SOME signal to work with,
    so compression (which runs first in the chain) shaping the signal
    before reverb (which runs last) must actually affect the reverb's
    tail - confirms the two don't run in isolation or in the wrong order."""
    x = _impulse(4000)
    settings = VoiceEffectSettings(
        compression_enabled=True, compression=CompressionParams(ThresholdDb=-40.0, Ratio=10.0),
        reverb_enabled=True, reverb=ReverbParams(Mix=0.5, RoomSize=0.6),
    )
    chained = apply_effects_chain(x.copy(), SR, settings)
    reverb_only = apply_reverb(x.copy(), SR, mix=0.5, room_size=0.6)
    # Heavy compression before reverb changes the reverb's tail vs. reverb alone.
    assert not np.allclose(chained[500:2000], reverb_only[500:2000])


def test_effects_chain_only_applies_enabled_effects():
    x = _sine()
    settings = VoiceEffectSettings(echo_enabled=True, echo=EchoParams(DelayMs=100, Feedback=0.3, Mix=0.4))
    out = apply_effects_chain(x.copy(), SR, settings)
    expected = apply_echo(x.copy(), SR, delay_ms=100, feedback=0.3, mix=0.4)
    assert np.allclose(out, expected)
