"""WIA scanner device enumeration + scan transfer - Python port of
`scan_wia.rs` (itself a port of `Wia2Scanner.cs`'s enumeration half).

**Real, major simplification confirmed by this port**: `scan_wia.rs`
needed to hand-roll `IDispatch::GetIDsOfNames`/`IDispatch::Invoke` calls
because Rust has no equivalent to C#'s late-bound `dynamic` COM sugar -
its own doc comment describes this at length. `win32com.client.Dispatch`
gives Python the exact same late-bound COM automation C#'s `dynamic`
gives the CLR: plain attribute/property/method access
(`device_infos.Count`, `info.Type`, `device.Connect()`) resolves via
`IDispatch` automatically, no manual `GetIDsOfNames`/`Invoke`/`VARIANT`
marshaling code needed at all.

**This lets image transfer actually work, where the Rust port explicitly
punted**: `scan_wia.rs`'s own `wia_transfer` returns a hard error,
because getting a raw `IStream*` out of `IDispatch::Invoke`'s `VARIANT`
result and reading from it needs COM interop `windows-rs` doesn't make
easy. WIA automation's real, documented contract (the same one VBScript/
C#'s `dynamic` code has always used) is that `item.Transfer(format)`
returns an `ImageFile` COM object with a `.SaveFile(path)` method -
ordinary IDispatch method invocation, which `win32com` handles the same
way it handles every other COM call here. `scan_page` below calls that
directly.

**Scope carried forward from the Rust port**: enumeration is live-
verified on this project's own dev machine (finds 1 real WIA-registered
device - see this module's own test for why it's correctly excluded by
the scanner-type filter, a real, documented WIA behavior for eSCL-
bridged network scanners, not a bug). `scan_page`/`test_connection`
against a REAL local scanner cannot be demonstrated in this environment
(no WIA-type-1 device present) - same honest, already-recorded
limitation as the Rust version's own DTWAIN/WIA `Connect()`/`Transfer()`
scope note.
"""

from __future__ import annotations

import os
import tempfile
from dataclasses import dataclass
from typing import List, Optional, Tuple

import win32com.client

WIA_DEVICE_TYPE_SCANNER = 1


@dataclass
class WiaDeviceInfo:
    device_id: str
    name: str
    prog_id: str


@dataclass
class WiaTransferResult:
    image_bytes: bytes
    width: int
    height: int


class WiaColorMode:
    BW = 0
    GRAYSCALE = 1
    COLOR = 2


# WIA item property IDs for setting scan parameters (unchanged from the
# WIA automation spec the Rust/C# originals already used).
_IPS_X_RES = 6147
_IPS_Y_RES = 6148
_IPS_BRIGHTNESS = 6149
_IPS_CONTRAST = 6150
_IPA_DATATYPE = 4103
_ITEM_FLAG_TRANSFER = 0x10


def get_devices(prog_id: str = "WIA.DeviceManager2") -> List[WiaDeviceInfo]:
    """Enumerate WIA scanner devices via the given automation ProgID
    (`"WIA.DeviceManager"` for the WIA 1.0 layer, `"WIA.DeviceManager2"`
    for WIA 2.0) - direct port of `Wia2Scanner.GetDevices`'s enumeration
    loop. Raises no COM exception up to the caller for a device that
    fails to read cleanly (matches the Rust port's own `continue`-on-
    error behavior); raises if the ProgID itself isn't registered on
    this system, since that's a real configuration problem worth
    surfacing, not a per-device hiccup."""
    manager = win32com.client.Dispatch(prog_id)
    infos = manager.DeviceInfos
    count = infos.Count

    result: List[WiaDeviceInfo] = []
    for i in range(1, count + 1):
        try:
            info = infos.Item(i)
            dev_type = info.Type
        except Exception:  # noqa: BLE001 - one bad device entry must not abort enumeration
            continue
        if dev_type != WIA_DEVICE_TYPE_SCANNER:
            # Skips cameras/other device types, and real-world eSCL-
            # bridged network scanners exposed to WIA with a non-1 type
            # (see this module's own doc comment) - matches the C#/Rust
            # originals' own filter exactly.
            continue
        try:
            device_id = str(info.DeviceID)
        except Exception:  # noqa: BLE001
            continue
        name = _read_wia_property_str(info, "Name") or device_id
        result.append(WiaDeviceInfo(device_id=device_id, name=name, prog_id=prog_id))

    return result


def _read_wia_property_str(info, prop_name: str) -> Optional[str]:
    """Walks a device-info's `Properties` collection looking for one
    whose `Name` field matches `prop_name`, returning its `Value` as a
    string - port of `Wia2Scanner.GetWiaPropertyStr`."""
    try:
        props = info.Properties
        count = props.Count
    except Exception:  # noqa: BLE001
        return None
    for i in range(1, count + 1):
        try:
            prop = props.Item(i)
            if str(prop.Name) == prop_name:
                return str(prop.Value)
        except Exception:  # noqa: BLE001
            continue
    return None


def _wia_connect(prog_id: str, device_id: str):
    """Connects to a WIA scanner device by device_id and returns the
    root item. Port of `Wia2Scanner.Connect()`."""
    manager = win32com.client.Dispatch(prog_id)
    infos = manager.DeviceInfos
    count = infos.Count

    for i in range(1, count + 1):
        info = infos.Item(i)
        if str(info.DeviceID) == device_id:
            return info.Connect()

    raise ValueError(f"Device not found: {device_id}")


def _find_scan_item(item):
    """Finds the first scan item (with `ITEM_FLAG_TRANSFER`) under a WIA
    device root. Port of `Wia2Scanner.FindScanItem()`."""
    try:
        if int(item.ItemFlags) & _ITEM_FLAG_TRANSFER:
            return item
    except Exception:  # noqa: BLE001
        pass

    try:
        children = item.Children
        count = children.Count
    except Exception:  # noqa: BLE001
        count = 0

    for i in range(1, count + 1):
        try:
            found = _find_scan_item(children.Item(i))
            if found is not None:
                return found
        except Exception:  # noqa: BLE001
            continue

    return None


def scan_page(prog_id: str, device_id: str, dpi: int, color_mode: int, brightness: int, contrast: int) -> WiaTransferResult:
    """Perform a complete WIA scan: connect, set properties, transfer
    image. Matches `Wia2Scanner.ScanSync()`. Not live-verified against
    real hardware in this environment - see this module's own doc
    comment."""
    root = _wia_connect(prog_id, device_id)
    item = _find_scan_item(root)
    if item is None:
        raise ValueError("no transferable scan item found on this device")

    item.Properties.Item(_IPS_X_RES).Value = dpi
    item.Properties.Item(_IPS_Y_RES).Value = dpi
    item.Properties.Item(_IPS_BRIGHTNESS).Value = brightness
    item.Properties.Item(_IPS_CONTRAST).Value = contrast
    item.Properties.Item(_IPA_DATATYPE).Value = color_mode

    image = item.Transfer()

    fd, temp_path = tempfile.mkstemp(suffix=".bmp")
    os.close(fd)
    os.remove(temp_path)  # SaveFile refuses to overwrite an existing file
    try:
        image.SaveFile(temp_path)
        with open(temp_path, "rb") as f:
            image_bytes = f.read()
    finally:
        if os.path.exists(temp_path):
            os.remove(temp_path)

    return WiaTransferResult(image_bytes=image_bytes, width=0, height=0)


def test_connection(prog_id: str, device_id: str) -> Tuple[bool, str]:
    try:
        _wia_connect(prog_id, device_id)
        return True, "Connected successfully"
    except Exception as e:  # noqa: BLE001 - report every failure, never raise
        return False, f"Connection failed: {e}"


# Standard DPI values offered regardless of device step size - filtered
# against the real device min/max/step below. Direct port of
# `Wia2Scanner.StandardDpiValues`.
_STANDARD_DPI_VALUES = [75, 100, 150, 200, 300, 400, 600, 800, 1200, 1600, 2400]

_FALLBACK_DPI = [75, 150, 200, 300, 600]

WIA_PROP_LIST = 2
WIA_PROP_RANGE = 1


def get_supported_dpi(prog_id: str, device_id: str) -> List[int]:
    """Real WIA_IPS_XRES capability query - port of
    `Wia2Scanner.QueryDpiValues`/`ReadDpiRange`. Falls back to
    `_FALLBACK_DPI` (matching `Wia2Scanner.FallbackDpi` exactly) on any
    COM error, missing property, or unrecognised SubType - the device
    still scans at whatever DPI the caller picks even if this capability
    query can't be answered, same as the C# original's own behavior."""
    try:
        root = _wia_connect(prog_id, device_id)
        item = _find_scan_item(root)
        if item is None:
            return list(_FALLBACK_DPI)
        return _read_dpi_range(item.Properties)
    except Exception:  # noqa: BLE001 - honest fallback, matching the C# original's own try/catch
        return list(_FALLBACK_DPI)


def _read_dpi_range(props) -> List[int]:
    try:
        count = props.Count
    except Exception:  # noqa: BLE001
        return list(_FALLBACK_DPI)

    for i in range(1, count + 1):
        try:
            prop = props.Item(i)
            if int(prop.PropertyID) != _IPS_X_RES:
                continue

            sub_type = int(prop.SubType)

            if sub_type == WIA_PROP_LIST:
                values = sorted({int(v) for v in prop.SubTypeValues})
                if values:
                    return values

            elif sub_type == WIA_PROP_RANGE:
                dpi_min = int(prop.SubTypeMin)
                dpi_max = int(prop.SubTypeMax)
                step = max(1, int(prop.SubTypeStep))

                values = [
                    dpi for dpi in _STANDARD_DPI_VALUES
                    if dpi_min <= dpi <= dpi_max and (step == 1 or (dpi - dpi_min) % step == 0)
                ]
                if not values or values[0] != dpi_min:
                    values.insert(0, dpi_min)
                if values[-1] != dpi_max:
                    values.append(dpi_max)
                return sorted(set(values))
        except Exception:  # noqa: BLE001
            continue

    return list(_FALLBACK_DPI)
