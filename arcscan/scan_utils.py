"""ArcScan scanner and camera acquisition utilities.

Scanner:  Windows Image Acquisition (WIA) via win32com.client.
Camera:   OpenCV (cv2) VideoCapture.

Both modules are optional dependencies; every public function returns a safe
fallback (empty list / None) when the required library is unavailable.

Usage::

    from arcscan.scan_utils import list_wia_devices, scan_page_wia

    devices = list_wia_devices()
    if devices:
        img = scan_page_wia(devices[0]["id"], dpi=300, color_mode="grayscale")
"""

from __future__ import annotations

import os
import tempfile


# WIA IPA_FORMAT GUIDs
_FMT_PNG  = "{B96B3CAF-0728-11D3-9D7B-0000F81EF32E}"
_FMT_JPEG = "{B96B3CAB-0728-11D3-9D7B-0000F81EF32E}"
_FMT_BMP  = "{B96B3CAE-0728-11D3-9D7B-0000F81EF32E}"

# WIA property IDs (WIA_IPS_* and WIA_IPA_*)
_PROP_XRES     = 6147   # WIA_IPS_XRES
_PROP_YRES     = 6148   # WIA_IPS_YRES
_PROP_DATATYPE = 4103   # WIA_IPA_DATATYPE  (0=BW, 1=gray, 2=color)


# ---------------------------------------------------------------------------
# WIA Scanner
# ---------------------------------------------------------------------------

def list_wia_devices() -> list[dict]:
    """Return a list of available WIA scanning devices.

    Uses the WIA 1.0 (``WIA.DeviceManager``) COM server, which is reliably
    present on all supported Windows versions and correctly enumerates both
    local and network-connected MFPs.

    Each entry is ``{"id": str, "name": str}``.
    Returns an empty list when WIA or pywin32 is unavailable.
    """
    try:
        import win32com.client
    except ImportError:
        return []

    devices: list[dict] = []
    try:
        dm = win32com.client.Dispatch("WIA.DeviceManager")
        for i in range(dm.DeviceInfos.Count):
            try:
                info = dm.DeviceInfos.Item(i + 1)
                dev_id = info.DeviceID
                try:
                    name = info.Properties("Name").Value
                except Exception:
                    name = f"Device {i + 1}"
                devices.append({"id": dev_id, "name": name})
            except Exception:
                continue
    except Exception:
        pass

    return devices


def _set_prop(item, prop_id: int, value) -> None:
    try:
        item.Properties(prop_id).Value = value
    except Exception:
        pass


def _wia_transfer_to_pil(item, dpi: int, color_mode: str):
    """Set scanner properties, transfer one page, return a PIL Image or None.

    Tries PNG first, then BMP, then JPEG — some network MFPs reject PNG but
    accept BMP, and some older devices only support JPEG.
    """
    try:
        from PIL import Image
    except ImportError:
        return None

    _set_prop(item, _PROP_XRES, dpi)
    _set_prop(item, _PROP_YRES, dpi)
    color_map = {"color": 2, "grayscale": 1, "bw": 0, "black and white": 0}
    _set_prop(item, _PROP_DATATYPE, color_map.get(color_mode.lower(), 1))

    # Try formats in order of preference; network MFPs may reject PNG
    _TRANSFER_FORMATS = [
        (_FMT_PNG,  ".png"),
        (_FMT_BMP,  ".bmp"),
        (_FMT_JPEG, ".jpg"),
    ]

    for fmt_guid, suffix in _TRANSFER_FORMATS:
        tmp_path = None
        try:
            wia_img = item.Transfer(fmt_guid)
            with tempfile.NamedTemporaryFile(suffix=suffix, delete=False) as tmp:
                tmp_path = tmp.name
            wia_img.SaveFile(tmp_path)
            img = Image.open(tmp_path)
            img.load()
            return img
        except Exception:
            pass
        finally:
            if tmp_path:
                try:
                    os.unlink(tmp_path)
                except OSError:
                    pass

    return None


def _connect_device(device_id: str, timeout: float = 30.0):
    """Return a connected WIA Device object, or None.

    The connection attempt runs on a background thread capped at *timeout*
    seconds so the calling thread (which may be a daemon worker) is never
    blocked indefinitely by an unresponsive network scanner.

    Tries WIA 1.0 first; if that does not connect within the timeout the same
    DeviceID is tried via WIA 2.0, which some network MFPs require.
    """
    import threading

    result: list = [None]

    def _do_connect() -> None:
        try:
            import win32com.client
            # Try WIA 1.0 first (most reliable for enumeration); then WIA 2.0
            # as fallback for network MFPs that need the newer COM server.
            for prog_id in ("WIA.DeviceManager", "WIA.DeviceManager2"):
                try:
                    dm = win32com.client.Dispatch(prog_id)
                    for i in range(dm.DeviceInfos.Count):
                        try:
                            info = dm.DeviceInfos.Item(i + 1)
                            if info.DeviceID == device_id:
                                result[0] = info.Connect()
                                return
                        except Exception:
                            continue
                except Exception:
                    continue
        except Exception:
            pass

    t = threading.Thread(target=_do_connect, daemon=True)
    t.start()
    t.join(timeout)
    return result[0]


def test_wia_connection(device_id: str, timeout: float = 20.0) -> tuple[bool, str]:
    """Attempt to connect to a WIA device within *timeout* seconds.

    Returns ``(True, "Connected — scanner is ready.")`` on success or
    ``(False, "<reason>")`` on failure.
    """
    import threading

    result: list = [None]   # None = timed-out, True/False = outcome
    msg:    list = [""]

    def _probe() -> None:
        try:
            import win32com.client
            # Try WIA 1.0 first, then WIA 2.0 — same fallback logic as _connect_device
            for prog_id in ("WIA.DeviceManager", "WIA.DeviceManager2"):
                try:
                    dm = win32com.client.Dispatch(prog_id)
                    found = False
                    for i in range(dm.DeviceInfos.Count):
                        try:
                            info = dm.DeviceInfos.Item(i + 1)
                            if info.DeviceID != device_id:
                                continue
                            found = True
                            dev = info.Connect()
                            _ = dev.Items.Count   # sanity check
                            result[0] = True
                            msg[0] = "Connected — scanner is ready."
                            return
                        except Exception as exc:
                            if found:
                                # Found the device but couldn't connect — try next manager
                                msg[0] = f"Found but could not connect: {exc}"
                                break
                            continue
                    if result[0] is True:
                        return
                except Exception:
                    continue
            if result[0] is None:
                result[0] = False
                msg[0] = msg[0] or "Device ID not found in WIA device list."
        except Exception as exc:
            result[0] = False
            msg[0] = str(exc)

    t = threading.Thread(target=_probe, daemon=True)
    t.start()
    t.join(timeout)

    if result[0] is None:
        return False, (
            f"Connection timed out after {int(timeout)}s. "
            "The scanner may be waking from sleep — try again in a moment, "
            "or check that the device is powered on and connected to the network."
        )
    return bool(result[0]), msg[0]


def _find_scanner_item(device):
    """Return the best scan item from a connected WIA device, or None.

    Network MFPs may expose multiple items (flatbed, ADF, etc.).  We try
    each item in order and return the first one that can be used for transfer.
    Falls back gracefully if Items is inaccessible.
    """
    try:
        count = device.Items.Count
    except Exception:
        return None

    for i in range(1, count + 1):
        try:
            item = device.Items.Item(i)
            # A scanner item typically exposes resolution properties.
            # Just return the first accessible item — transfer will validate it.
            return item
        except Exception:
            continue
    return None


def scan_page_wia(
    device_id: str,
    dpi: int = 300,
    color_mode: str = "grayscale",
):
    """Acquire one page from a WIA scanner.

    Returns a PIL ``Image`` on success, ``None`` on failure.
    """
    device = _connect_device(device_id)
    if device is None:
        return None
    try:
        item = _find_scanner_item(device)
        if item is None:
            return None
        return _wia_transfer_to_pil(item, dpi, color_mode)
    except Exception:
        return None


def scan_pages_adf_wia(
    device_id: str,
    dpi: int = 300,
    color_mode: str = "grayscale",
    max_pages: int = 50,
) -> list:
    """Scan all pages from an ADF-equipped WIA device.

    Returns a list of PIL ``Image`` objects (may be empty on error).
    """
    device = _connect_device(device_id)
    if device is None:
        return []
    images: list = []
    while len(images) < max_pages:
        try:
            item = _find_scanner_item(device)
            if item is None:
                break
            img = _wia_transfer_to_pil(item, dpi, color_mode)
            if img is None:
                break
            images.append(img)
        except Exception:
            break   # ADF feeder empty or scan error
    return images


# ---------------------------------------------------------------------------
# OpenCV Camera
# ---------------------------------------------------------------------------

def list_cameras(max_index: int = 8) -> list[int]:
    """Return a list of available camera device indices (requires opencv-python).

    Returns an empty list when cv2 is unavailable.
    """
    try:
        import cv2  # type: ignore[import]
    except ImportError:
        return []
    found: list[int] = []
    for idx in range(max_index):
        cap = cv2.VideoCapture(idx, cv2.CAP_DSHOW)
        if cap.isOpened():
            found.append(idx)
            cap.release()
    return found


def capture_camera_frame(device_index: int = 0):
    """Capture a single frame from an OpenCV camera.

    Returns a PIL ``Image`` on success, ``None`` on failure.
    """
    try:
        from PIL import Image
        import cv2  # type: ignore[import]
        import numpy as np  # noqa: F401 — transitively needed by cv2 → PIL

        cap = cv2.VideoCapture(device_index, cv2.CAP_DSHOW)
        if not cap.isOpened():
            return None
        ret, frame = cap.read()
        cap.release()
        if not ret or frame is None:
            return None
        rgb = cv2.cvtColor(frame, cv2.COLOR_BGR2RGB)
        return Image.fromarray(rgb)
    except Exception:
        return None


def open_camera_capture(device_index: int):
    """Open a cv2.VideoCapture for live preview.

    Returns the capture object, or None if cv2 is unavailable or the device
    cannot be opened.  Caller is responsible for calling ``cap.release()``.
    """
    try:
        import cv2  # type: ignore[import]
        cap = cv2.VideoCapture(device_index, cv2.CAP_DSHOW)
        if cap.isOpened():
            return cap
    except Exception:
        pass
    return None


def read_camera_frame_as_bitmap(cap) -> tuple:
    """Read one frame from an open cv2 capture and convert to wx.Bitmap.

    Returns ``(wx.Bitmap, PIL.Image)`` or ``(None, None)`` on failure.
    """
    try:
        import cv2  # type: ignore[import]
        import wx
        from PIL import Image

        ret, frame = cap.read()
        if not ret or frame is None:
            return None, None
        rgb = cv2.cvtColor(frame, cv2.COLOR_BGR2RGB)
        h, w = rgb.shape[:2]
        bmp = wx.Bitmap.FromBuffer(w, h, rgb.tobytes())
        pil = Image.fromarray(rgb)
        return bmp, pil
    except Exception:
        return None, None
