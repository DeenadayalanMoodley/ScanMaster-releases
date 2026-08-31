"""Windows OCR engine - Python port of `WindowsOcrEngine.cs`/`ocr_windows.rs`,
via a small bundled PowerShell script (`ocr_windows.ps1`) that drives the
real `Windows.Media.Ocr` WinRT API directly.

**Real, live-discovered constraint that shaped this design**: the
obvious Python approach - the `winsdk` PyPI package (a real WinRT
projection, the same idea as `windows-rs` for Rust) - works correctly
and was verified end-to-end against this project's own dev venv
(Python 3.12: real language-support check, real image decode, real
recognized text and word bounding boxes). But LibreOffice's own bundled
Python (3.13.15, where this module actually needs to run - see the
branch's own architecture decision to install ScanMaster's dependencies
into LibreOffice's Python rather than run a separate process) has no
`winsdk` wheel published for it at all (`winsdk`'s last release,
1.0.0b10, only ships cp38-cp312 wheels), and building it from source
failed in this environment (a permission error during pip's build-
isolation step, even with a real Visual Studio Build Tools toolchain
present and activated).

The real, working fallback: PowerShell's own long-documented WinRT
interop (`Add-Type -AssemblyName System.Runtime.WindowsRuntime` +
`[TypeName, Assembly, ContentType = WindowsRuntime]` type loading, plus
a reflection-based `Await` helper for WinRT's `IAsyncOperation`, since
PowerShell has no native async/await) - confirmed live to work only
under classic Windows PowerShell (`powershell.exe`), NOT PowerShell 7
(`pwsh`), which no longer supports this type-loading syntax. This
mirrors `scan_escl.py`'s own real precedent of shelling out to
`powershell.exe` for something Python alone can't reach directly (there,
arbitrary PnP device properties; here, a WinRT API with no usable Python
binding for this specific interpreter). A real, useful side effect: this
makes this module immune to whatever Python version a future LibreOffice
bundles - it never depends on a WinRT wheel matching the embedded
interpreter's exact ABI at all.

Deliberate simplification vs. the C#/Rust originals, flagged not
hidden: `WindowsOcrEngine.Available`/`ocr_windows::is_available` both
hardcode checking `"en"` specifically regardless of the caller's actual
requested language - preserved as-is here since it's the real existing
behavior, not a new decision. WinRT's `OcrWord` has no confidence
property at all (confirmed by both other ports already), so every word
here reports `confidence = 1.0` too - a real limitation of the engine
itself, not lost in translation.
"""

from __future__ import annotations

import json
import os
import subprocess
from pathlib import Path
from typing import Optional

from scanmaster_core.ocr import OcrResult, OcrWord

_SCRIPT_PATH = Path(__file__).parent / "ocr_windows.ps1"


def is_available(language: str = "en") -> bool:
    """Mirrors `WindowsOcrEngine.Available` - see this module's own doc
    comment for why the check is hardcoded to `"en"` regardless of
    `language`, matching the real existing C#/Rust behavior."""
    try:
        result = subprocess.run(
            [
                "powershell.exe", "-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command",
                "Add-Type -AssemblyName System.Runtime.WindowsRuntime; "
                "$null = [Windows.Media.Ocr.OcrEngine, Windows.Media.Ocr, ContentType = WindowsRuntime]; "
                "$null = [Windows.Globalization.Language, Windows.Globalization, ContentType = WindowsRuntime]; "
                "$lang = New-Object Windows.Globalization.Language 'en'; "
                "[Windows.Media.Ocr.OcrEngine]::IsLanguageSupported($lang)",
            ],
            capture_output=True,
            text=True,
            timeout=15,
        )
        return result.stdout.strip().lower() == "true"
    except (subprocess.SubprocessError, OSError):
        return False


def recognize(image_bytes: bytes, language: str = "en", home: Optional[object] = None) -> OcrResult:
    """Runs the real Windows OCR engine against `image_bytes`. `home` is
    accepted but unused (Windows OCR has no bundled binary to locate) -
    matches `ocr_tesseract.recognize`'s call shape so callers (the Scan
    dialog's OCR dispatch) can treat every engine uniformly."""
    import tempfile

    fd, temp_path = tempfile.mkstemp(suffix=".png")
    os.close(fd)
    try:
        with open(temp_path, "wb") as f:
            f.write(image_bytes)

        result = subprocess.run(
            [
                "powershell.exe", "-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass",
                "-File", str(_SCRIPT_PATH), "-ImagePath", temp_path, "-Language", language,
            ],
            capture_output=True,
            text=True,
            timeout=60,
        )
    finally:
        os.remove(temp_path)

    if result.returncode != 0:
        stderr = result.stderr.strip()
        if "No OCR language pack available" in stderr:
            raise RuntimeError("No OCR language pack available.")
        raise RuntimeError(f"Windows OCR failed: {stderr or 'unknown error (exit code ' + str(result.returncode) + ')'}")

    payload = json.loads(result.stdout)
    words = [
        OcrWord(text=w["text"], bounds=(w["x"], w["y"], w["width"], w["height"]), confidence=1.0)
        for w in payload.get("words", [])
    ]
    return OcrResult(text=payload.get("text", ""), words=words)
