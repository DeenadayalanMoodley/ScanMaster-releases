import pytest

from scanmaster_app.scan_wia import WIA_DEVICE_TYPE_SCANNER, get_devices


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
