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

    Each entry is ``{"id": str, "name": str}``.
    Returns an empty list when WIA or pywin32 is unavailable.
    """
    try:
        import win32com.client
        dm = win32com.client.Dispatch("WIA.DeviceManager")
        result: list[dict] = []
        for i in range(dm.DeviceInfos.Count):
            info = dm.DeviceInfos.Item(i + 1)
            try:
                name = info.Properties("Name").Value
            except Exception:
                name = f"Scanner {i + 1}"
            result.append({"id": info.DeviceID, "name": name})
        return result
    except Exception:
        return []


def _set_prop(item, prop_id: int, value) -> None:
    try:
        item.Properties(prop_id).Value = value
    except Exception:
        pass


def _wia_transfer_to_pil(item, dpi: int, color_mode: str):
    """Set scanner properties, transfer one page, return a PIL Image or None."""
    try:
        from PIL import Image
    except ImportError:
        return None

    _set_prop(item, _PROP_XRES, dpi)
    _set_prop(item, _PROP_YRES, dpi)
    color_map = {"color": 2, "grayscale": 1, "bw": 0, "black and white": 0}
    _set_prop(item, _PROP_DATATYPE, color_map.get(color_mode.lower(), 1))

    tmp_path = None
    try:
        wia_img = item.Transfer(_FMT_PNG)
        with tempfile.NamedTemporaryFile(suffix=".png", delete=False) as tmp:
            tmp_path = tmp.name
        wia_img.SaveFile(tmp_path)
        img = Image.open(tmp_path)
        img.load()
        return img
    except Exception:
        return None
    finally:
        if tmp_path:
            try:
                os.unlink(tmp_path)
            except OSError:
                pass


def _connect_device(device_id: str):
    """Return a connected WIA Device object, or None."""
    try:
        import win32com.client
        dm = win32com.client.Dispatch("WIA.DeviceManager")
        for i in range(dm.DeviceInfos.Count):
            info = dm.DeviceInfos.Item(i + 1)
            if info.DeviceID == device_id:
                return info.Connect()
    except Exception:
        pass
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
        item = device.Items.Item(1)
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
            item = device.Items.Item(1)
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
