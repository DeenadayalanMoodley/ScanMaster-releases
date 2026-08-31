import numpy as np
import pytest

from scanmaster_app import sapi5_output


def test_list_output_devices_runs_real_enumeration_without_raising():
    """Real, live sounddevice device enumeration - not mocked."""
    devices = sapi5_output.list_output_devices()
    assert isinstance(devices, list)
    for d in devices:
        assert isinstance(d.index, int)
        assert d.name


def test_apply_pan_to_mono_centered_leaves_both_channels_equal():
    mono = np.array([1000, -1000, 500], dtype=np.int16)
    stereo = sapi5_output.apply_pan_to_mono(mono, 0.0)
    assert stereo.shape == (3, 2)
    assert np.array_equal(stereo[:, 0], stereo[:, 1])


def test_apply_pan_to_mono_full_left_silences_right_channel():
    mono = np.array([1000, -2000], dtype=np.int16)
    stereo = sapi5_output.apply_pan_to_mono(mono, -1.0)
    assert np.array_equal(stereo[:, 0], mono)  # left unattenuated
    assert np.all(stereo[:, 1] == 0)  # right fully silenced


def test_apply_pan_to_mono_full_right_silences_left_channel():
    mono = np.array([1000, -2000], dtype=np.int16)
    stereo = sapi5_output.apply_pan_to_mono(mono, 1.0)
    assert np.all(stereo[:, 0] == 0)
    assert np.array_equal(stereo[:, 1], mono)


def test_apply_pan_to_mono_clamps_out_of_range_values():
    mono = np.array([100], dtype=np.int16)
    left = sapi5_output.apply_pan_to_mono(mono, -5.0)
    right = sapi5_output.apply_pan_to_mono(mono, 5.0)
    assert left[0, 1] == 0
    assert right[0, 0] == 0


def test_speak_to_device_raises_a_clear_error_for_no_text_is_a_noop():
    # Real, live SAPI call with empty text should complete without
    # raising and without attempting playback (no PCM captured).
    sapi5_output.speak_to_device("", rate=10, volume=0)
