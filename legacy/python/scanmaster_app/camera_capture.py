"""Camera capture - Python port of `CameraCaptureDialog.xaml.cs`/
`camera_capture.rs` via bundled PowerShell WinRT interop scripts
(`camera_enum.ps1`/`camera_photo.ps1`).

**Same real, live-discovered constraint as `ocr_windows.py`**: the
obvious approach - the `winsdk` PyPI package - has no wheel for
LibreOffice's own bundled Python (3.13.15), and building from source
fails in this environment. PowerShell's own WinRT interop is the real,
working fallback, confirmed live to work only under classic
`powershell.exe`, not `pwsh` - see `ocr_windows.py`'s own doc comment
for the full explanation, which applies identically here.

**Real, deliberate scope cut carried forward from `camera_capture.rs`,
flagged not hidden**: the C# original runs a continuous ~5fps preview
loop into a WPF `Image` control while a camera is selected, before the
user presses Capture. This port (matching the Rust port's own already-
documented reasoning) captures a single still photo directly on demand
instead - a live low-frame-rate visual preview has no non-visual
equivalent for this screen-reader-first app, so building a real preview
renderer just for sighted-user convenience isn't worth the extra native
rendering code. The real, functionally load-bearing part - enumerate
real cameras, capture a real photo, hand back real JPEG bytes to insert
into the document - is not cut.
"""

from __future__ import annotations

import json
import os
import subprocess
import tempfile
from dataclasses import dataclass
from pathlib import Path
from typing import List

# Real, live-discovered constraint behind the short script names: `unopkg
# add` copies each bundled file to a deeply-nested extraction path
# (`.../uno_packages/cache/uno_packages/<random>.tmp_/scanmaster_bridge.oxt/...`)
# and fails with a confusing UNO IO error ("file opening... NOT_EXISTING")
# once the combined path crosses Windows' ~260-char MAX_PATH - confirmed
# live by isolating filename length as the actual variable (a byte-
# identical file under a shorter name installed fine; the original,
# longer names didn't). Keeping every newly-bundled filename short
# leaves real headroom against install locations this project doesn't
# control.
_ENUMERATE_SCRIPT = Path(__file__).parent / "camera_enum.ps1"
_CAPTURE_SCRIPT = Path(__file__).parent / "camera_photo.ps1"


@dataclass
class CameraDevice:
    id: str
    name: str


def enumerate_cameras() -> List[CameraDevice]:
    result = subprocess.run(
        [
            "powershell.exe", "-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass",
            "-File", str(_ENUMERATE_SCRIPT),
        ],
        capture_output=True,
        text=True,
        timeout=20,
    )
    if result.returncode != 0:
        raise RuntimeError(f"Camera enumeration failed: {result.stderr.strip() or 'unknown error'}")

    payload = json.loads(result.stdout)
    return [CameraDevice(id=d["id"], name=d["name"]) for d in payload]


def capture_photo(device_id: str) -> bytes:
    """Captures a single still photo (JPEG) from the given camera. Raises
    `RuntimeError` on any camera init/capture failure - matches
    `camera_capture.rs`'s own error-reporting shape."""
    fd, temp_path = tempfile.mkstemp(suffix=".jpg")
    os.close(fd)
    os.remove(temp_path)  # the script writes a fresh file; avoid stale leftovers
    try:
        result = subprocess.run(
            [
                "powershell.exe", "-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass",
                "-File", str(_CAPTURE_SCRIPT), "-DeviceId", device_id, "-OutPath", temp_path,
            ],
            capture_output=True,
            text=True,
            timeout=30,
        )
        if result.returncode != 0:
            raise RuntimeError(f"Camera capture failed: {result.stderr.strip() or 'unknown error'}")
        if not os.path.isfile(temp_path):
            raise RuntimeError("Camera capture produced no output file")
        with open(temp_path, "rb") as f:
            data = f.read()
        if not data:
            raise RuntimeError("Camera capture produced 0 bytes")
        return data
    finally:
        if os.path.exists(temp_path):
            os.remove(temp_path)
