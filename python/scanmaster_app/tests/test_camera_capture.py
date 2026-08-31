import pytest

from scanmaster_app import camera_capture


def test_enumerate_cameras_runs_real_winrt_enumeration_without_raising():
    """Real, live WinRT enumeration via the bundled PowerShell script -
    not mocked. Must succeed (return a list, possibly empty) regardless
    of whether this machine actually has a camera attached."""
    devices = camera_capture.enumerate_cameras()
    assert isinstance(devices, list)
    for d in devices:
        assert d.id
        assert d.name


def test_capture_photo_raises_a_clear_error_for_a_bogus_device_id():
    with pytest.raises(RuntimeError, match="Camera capture failed"):
        camera_capture.capture_photo("not-a-real-device-id")
