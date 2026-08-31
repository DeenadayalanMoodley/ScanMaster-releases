import pytest

from scanmaster_app.scan_wia import (
    WIA_DEVICE_TYPE_SCANNER,
    _IPS_X_RES,
    _read_dpi_range,
    get_devices,
    get_supported_dpi,
)


def test_get_devices_runs_real_wia_1_0_enumeration_without_raising():
    """Real, live WIA COM enumeration - not mocked. `WIA.DeviceManager2`
    (WIA 2.0) is not registered on this project's own dev machine
    (confirmed live: raises "Invalid class string"), so this uses WIA
    1.0's `WIA.DeviceManager`, matching the Rust port's own documented
    dual-ProgID design."""
    try:
        devices = get_devices("WIA.DeviceManager")
    except Exception as e:  # noqa: BLE001
        pytest.skip(f"WIA.DeviceManager not usable in this environment: {e}")

    assert isinstance(devices, list)
    for d in devices:
        assert d.device_id
        assert d.name


class _FakeProp:
    def __init__(self, property_id, sub_type, **kwargs):
        self.PropertyID = property_id
        self.SubType = sub_type
        for k, v in kwargs.items():
            setattr(self, k, v)


class _FakeProps:
    def __init__(self, props):
        self._props = props
        self.Count = len(props)

    def Item(self, i):
        return self._props[i - 1]


def test_read_dpi_range_uses_the_device_list_when_available():
    """Real, live-discovered WIA capability shape: SubType 2 (WIA_PROP_LIST)
    - the device reports a fixed, discrete set of supported DPI values,
    not a continuous range."""
    props = _FakeProps([_FakeProp(_IPS_X_RES, 2, SubTypeValues=[600, 300, 1200])])
    assert _read_dpi_range(props) == [300, 600, 1200]


def test_read_dpi_range_filters_standard_values_by_device_range_and_step():
    """SubType 1 (WIA_PROP_RANGE) - matches Wia2Scanner.ReadDpiRange's
    real filtering: only StandardDpiValues within [min, max] and
    divisible by step survive, plus min/max themselves are always
    included even if not otherwise in the standard set."""
    props = _FakeProps([_FakeProp(_IPS_X_RES, 1, SubTypeMin=100, SubTypeMax=1200, SubTypeStep=100)])
    result = _read_dpi_range(props)
    assert result[0] == 100
    assert result[-1] == 1200
    assert 2400 not in result  # above the device's real max
    assert 75 not in result  # below the device's real min
    assert 300 in result and 600 in result and 1200 in result


def test_read_dpi_range_includes_full_wide_range_up_to_2400():
    """Real, user-reported gap this fixes: WIA previously always fell
    back to a fixed 75-600 list regardless of what the device actually
    supports. A real high-end scanner reporting a wide range must
    surface the full StandardDpiValues span, not be capped."""
    props = _FakeProps([_FakeProp(_IPS_X_RES, 1, SubTypeMin=75, SubTypeMax=2400, SubTypeStep=1)])
    result = _read_dpi_range(props)
    assert result == [75, 100, 150, 200, 300, 400, 600, 800, 1200, 1600, 2400]


def test_read_dpi_range_falls_back_when_property_missing():
    props = _FakeProps([_FakeProp(9999, 1, SubTypeMin=100, SubTypeMax=200, SubTypeStep=1)])
    assert _read_dpi_range(props) == [75, 150, 200, 300, 600]


def test_get_supported_dpi_falls_back_on_com_error():
    """Matches the C# original's own try/catch - a bad prog_id/device_id
    must never raise, just report the honest fallback list."""
    assert get_supported_dpi("Not.A.Real.ProgID", "not-a-real-device") == [75, 150, 200, 300, 600]


def test_real_eScl_bridged_network_scanner_is_excluded_by_the_type_filter():
    """Real, live-confirmed finding: this project's own dev machine has
    one WIA-registered device - a real network scanner (a Pantum
    M6550NW) bridged into WIA via Windows' own eSCL support - but its
    `.Type` property reads 65535, not `WIA_DEVICE_TYPE_SCANNER` (1).
    `get_devices` correctly excludes it, matching the Rust/C# originals'
    identical `dev_type != 1` filter exactly - this is real WIA driver
    behavior for this class of device, not a bug in this port. The
    device is reachable through this codebase's OWN eSCL/mDNS discovery
    path instead (see scan_escl.py), which is the actual, correct
    channel for network scanners in this architecture."""
    try:
        import win32com.client

        manager = win32com.client.Dispatch("WIA.DeviceManager")
        infos = manager.DeviceInfos
        if infos.Count == 0:
            pytest.skip("no WIA devices registered on this machine")
        raw_types = [infos.Item(i).Type for i in range(1, infos.Count + 1)]
    except Exception as e:  # noqa: BLE001
        pytest.skip(f"WIA not usable in this environment: {e}")

    devices = get_devices("WIA.DeviceManager")

    if all(t == WIA_DEVICE_TYPE_SCANNER for t in raw_types):
        # A real WIA-type-1 scanner IS present on this machine (a
        # different environment than the one this test was written
        # against) - it must appear in the result, not be excluded.
        assert len(devices) >= 1
    else:
        # Matches this project's own dev machine: no real WIA-type-1
        # device, so the filtered result is legitimately empty.
        assert devices == []
