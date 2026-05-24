"""Scan Master scanner and camera acquisition utilities.

Scanner:  Windows Image Acquisition (WIA) via win32com.client.
Camera:   OpenCV (cv2) VideoCapture.

Both modules are optional dependencies; every public function returns a safe
fallback (empty list / None) when the required library is unavailable.

COM threading note
------------------
WIA COM objects are Single-Threaded Apartment (STA) objects.  Every function
that touches the WIA COM API creates a *single* worker thread, calls
``pythoncom.CoInitialize()`` on that thread, performs all WIA operations, and
then calls ``pythoncom.CoUninitialize()`` before the thread exits.  No WIA
COM object is ever passed across thread boundaries.  The calling thread (which
may itself be a background worker) simply blocks via ``t.join(timeout)`` and
receives a plain Python result (PIL Image, bool, str) — never a COM object.

Usage::

    from scan_master.scan_utils import list_wia_devices, scan_page_wia

    devices = list_wia_devices()
    if devices:
        img = scan_page_wia(devices[0]["id"], dpi=300, color_mode="grayscale")
"""

from __future__ import annotations

import os
import tempfile
import threading


# WIA IPA_FORMAT GUIDs
_FMT_PNG  = "{B96B3CAF-0728-11D3-9D7B-0000F81EF32E}"
_FMT_JPEG = "{B96B3CAB-0728-11D3-9D7B-0000F81EF32E}"
_FMT_BMP  = "{B96B3CAE-0728-11D3-9D7B-0000F81EF32E}"

# WIA property IDs (WIA_IPS_* and WIA_IPA_*)
_PROP_XRES     = 6147   # WIA_IPS_XRES
_PROP_YRES     = 6148   # WIA_IPS_YRES
_PROP_DATATYPE = 4103   # WIA_IPA_DATATYPE  (0=BW, 1=gray, 2=color)

# Transfer formats tried in order; network MFPs may reject PNG but accept BMP
_TRANSFER_FORMATS = [
    (_FMT_PNG,  ".png"),
    (_FMT_BMP,  ".bmp"),
    (_FMT_JPEG, ".jpg"),
]

# Timeouts for scan / test operations (seconds)
_SCAN_TIMEOUT = 60.0
_TEST_TIMEOUT = 30.0   # increased from 20 s — network MFPs can be slow to wake

# ---------------------------------------------------------------------------
# WIA error code → friendly message mapping
# ---------------------------------------------------------------------------

_WIA_HRESULT_MSGS = {
    0x80210001: "General scanner error — power it off and on, then retry.",
    0x80210003: "Paper jam detected — clear the jam and retry.",
    0x80210005: "Device reports offline — check power and network connection, then retry.",
    0x80210006: "Scanner is busy — another application may be using it.",
    0x80210009: "Scanner cover is open — close it and retry.",
    0x8021000C: "Scanner is warming up — wait a moment and retry.",
}


def _wia_friendly_error(exc) -> str:
    """Extract a WIA HRESULT from a COM exception and return a friendly message.

    COM exceptions store the HRESULT as a signed 32-bit integer in ``exc.args[0]``.
    Converting to unsigned 32-bit gives the standard WIA error code.
    """
    try:
        hresult = exc.args[0] & 0xFFFFFFFF   # signed → unsigned
        if hresult in _WIA_HRESULT_MSGS:
            return _WIA_HRESULT_MSGS[hresult]
        desc = exc.args[1] if len(exc.args) > 1 else str(exc)
        return f"WIA error 0x{hresult:08X}: {desc}"
    except Exception:
        return str(exc)


# ---------------------------------------------------------------------------
# COM helpers  (used only inside WIA worker threads)
# ---------------------------------------------------------------------------

def _co_init() -> None:
    """CoInitialize the calling thread for STA COM, silently ignoring errors."""
    try:
        import pythoncom  # type: ignore[import]
        pythoncom.CoInitialize()
    except Exception:
        pass


def _co_uninit() -> None:
    """CoUninitialize the calling thread, silently ignoring errors."""
    try:
        import pythoncom  # type: ignore[import]
        pythoncom.CoUninitialize()
    except Exception:
        pass


def _set_prop(item, prop_id: int, value) -> None:
    try:
        item.Properties(prop_id).Value = value
    except Exception:
        pass


def _find_scanner_item(device):
    """Return the first accessible scan item from a connected WIA device, or None."""
    try:
        count = device.Items.Count
    except Exception:
        return None
    for i in range(1, count + 1):
        try:
            return device.Items.Item(i)
        except Exception:
            continue
    return None


def _transfer_to_pil(item, dpi: int, color_mode: str):
    """Set scan properties, transfer one page, return PIL Image or None.

    Tries PNG → BMP → JPEG; network MFPs often reject PNG.
    All operations must be called from the same COM-initialized thread.
    """
    try:
        from PIL import Image
    except ImportError:
        return None

    _set_prop(item, _PROP_XRES, dpi)
    _set_prop(item, _PROP_YRES, dpi)
    color_map = {"color": 2, "grayscale": 1, "bw": 0, "black and white": 0}
    _set_prop(item, _PROP_DATATYPE, color_map.get(color_mode.lower(), 1))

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


def _dispatch_dm(prog_id: str):
    """Dispatch a WIA DeviceManager COM object — must be called on a CoInit thread."""
    import win32com.client  # type: ignore[import]
    return win32com.client.Dispatch(prog_id)


# ---------------------------------------------------------------------------
# Public API — WIA Scanner
# ---------------------------------------------------------------------------

def list_wia_devices() -> list[dict]:
    """Return a list of available WIA scanning devices.

    Uses the WIA 1.0 (``WIA.DeviceManager``) COM server, which is reliably
    present on all supported Windows versions and correctly enumerates both
    local and network-connected MFPs.

    Each entry is ``{"id": str, "name": str}``.
    Returns an empty list when WIA or pywin32 is unavailable.
    """
    result: list = [[]]   # [list_of_devices]

    def _worker() -> None:
        _co_init()
        try:
            import win32com.client  # type: ignore[import]
            devices: list[dict] = []
            for prog_id in ("WIA.DeviceManager", "WIA.DeviceManager2"):
                try:
                    dm = win32com.client.Dispatch(prog_id)
                    seen: set[str] = {d["id"] for d in devices}
                    for i in range(dm.DeviceInfos.Count):
                        try:
                            info = dm.DeviceInfos.Item(i + 1)
                            dev_id = info.DeviceID
                            if dev_id in seen:
                                continue
                            try:
                                name = info.Properties("Name").Value
                            except Exception:
                                name = f"Device {len(devices) + 1}"
                            devices.append({"id": dev_id, "name": name})
                            seen.add(dev_id)
                        except Exception:
                            continue
                    # WIA 1.0 is usually enough; stop unless it returned nothing
                    if devices:
                        break
                except Exception:
                    continue
            result[0] = devices
        except Exception:
            pass
        finally:
            _co_uninit()

    t = threading.Thread(target=_worker, daemon=True)
    t.start()
    t.join(10.0)
    return result[0]


def scan_page_wia(
    device_id: str,
    dpi: int = 300,
    color_mode: str = "grayscale",
) -> tuple:
    """Acquire one page from a WIA scanner.

    All COM operations run in a single STA-initialized worker thread.
    Returns ``(PIL.Image, "")`` on success or ``(None, error_message)`` on
    failure.  The ``error_message`` is a human-readable string (never a raw
    COM exception repr).
    """
    result: list = [None]
    err:    list = [""]

    def _worker() -> None:
        _co_init()
        try:
            import win32com.client  # type: ignore[import]
            for prog_id in ("WIA.DeviceManager", "WIA.DeviceManager2"):
                try:
                    dm = win32com.client.Dispatch(prog_id)
                    for i in range(dm.DeviceInfos.Count):
                        try:
                            info = dm.DeviceInfos.Item(i + 1)
                            if info.DeviceID != device_id:
                                continue
                            device = info.Connect()
                            item   = _find_scanner_item(device)
                            if item is not None:
                                result[0] = _transfer_to_pil(item, dpi, color_mode)
                                if result[0] is None:
                                    err[0] = "Image transfer failed — the scanner did not return an image."
                            else:
                                err[0] = "No scan item found on device."
                            return
                        except Exception as exc:
                            err[0] = _wia_friendly_error(exc)
                            continue
                except Exception:
                    continue
            if result[0] is None and not err[0]:
                err[0] = "Device not found or could not be connected."
        except Exception as exc:
            err[0] = _wia_friendly_error(exc)
        finally:
            _co_uninit()

    t = threading.Thread(target=_worker, daemon=True)
    t.start()
    t.join(_SCAN_TIMEOUT)
    if result[0] is None and not err[0]:
        err[0] = (
            f"Scan timed out after {int(_SCAN_TIMEOUT)}s. "
            "The scanner may be busy or unreachable."
        )
    return result[0], err[0]


def scan_pages_adf_wia(
    device_id: str,
    dpi: int = 300,
    color_mode: str = "grayscale",
    max_pages: int = 50,
) -> list:
    """Scan all pages from an ADF-equipped WIA device.

    All COM operations run in a single STA-initialized worker thread.
    Returns a list of PIL ``Image`` objects (may be empty on error).
    """
    result: list = [[]]  # [list_of_images]

    def _worker() -> None:
        _co_init()
        try:
            import win32com.client  # type: ignore[import]
            device = None
            for prog_id in ("WIA.DeviceManager", "WIA.DeviceManager2"):
                try:
                    dm = win32com.client.Dispatch(prog_id)
                    for i in range(dm.DeviceInfos.Count):
                        try:
                            info = dm.DeviceInfos.Item(i + 1)
                            if info.DeviceID == device_id:
                                device = info.Connect()
                                break
                        except Exception:
                            continue
                    if device is not None:
                        break
                except Exception:
                    continue

            if device is None:
                return

            images: list = []
            while len(images) < max_pages:
                try:
                    item = _find_scanner_item(device)
                    if item is None:
                        break
                    img = _transfer_to_pil(item, dpi, color_mode)
                    if img is None:
                        break
                    images.append(img)
                except Exception:
                    break   # ADF feeder empty or scan error
            result[0] = images
        except Exception:
            pass
        finally:
            _co_uninit()

    t = threading.Thread(target=_worker, daemon=True)
    t.start()
    t.join(_SCAN_TIMEOUT * max_pages)
    return result[0]


def test_wia_connection(device_id: str, timeout: float = _TEST_TIMEOUT) -> tuple[bool, str]:
    """Attempt to connect to a WIA device within *timeout* seconds.

    All COM operations run in a single STA-initialized worker thread.
    Returns ``(True, "Connected — scanner is ready.")`` on success or
    ``(False, "<reason>")`` on failure.
    """
    result: list = [None]   # None = timed-out, True/False = outcome
    msg:    list = [""]

    def _worker() -> None:
        _co_init()
        try:
            import win32com.client  # type: ignore[import]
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
                            # Connection succeeded — don't probe Items.Count since
                            # some network MFPs restrict item enumeration until a
                            # scan is actually initiated.
                            result[0] = True
                            msg[0] = "Connected — scanner is ready."
                            return
                        except Exception as exc:
                            if found:
                                # If WIA_ERROR_OFFLINE, give the device one
                                # extra attempt after a short wait — network
                                # MFPs often wake up when first probed.
                                if (exc.args[0] & 0xFFFFFFFF) == 0x80210005:
                                    import time as _time
                                    _time.sleep(3)
                                    try:
                                        dev = info.Connect()
                                        result[0] = True
                                        msg[0] = "Connected — scanner is ready."
                                        return
                                    except Exception as exc2:
                                        exc = exc2
                                msg[0] = f"Could not connect: {_wia_friendly_error(exc)}"
                                break
                            continue
                    if result[0] is True:
                        return
                except Exception:
                    continue
            if result[0] is None:
                result[0] = False
                msg[0] = msg[0] or "Device not found in WIA device list."
        except Exception as exc:
            result[0] = False
            msg[0] = str(exc)
        finally:
            _co_uninit()

    t = threading.Thread(target=_worker, daemon=True)
    t.start()
    t.join(timeout)

    if result[0] is None:
        return False, (
            f"Connection timed out after {int(timeout)}s. "
            "The scanner may be waking from sleep — please try again, "
            "or check the device is powered on and network-accessible."
        )
    return bool(result[0]), msg[0]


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


def capture_camera_frame(device_index: int = 0) -> object:
    """Capture a single frame from an OpenCV camera.

    Returns a PIL ``Image`` on success, ``None`` on failure.
    """
    try:
        from PIL import Image
        import cv2  # type: ignore[import]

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


def open_camera_capture(device_index: int) -> object:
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
