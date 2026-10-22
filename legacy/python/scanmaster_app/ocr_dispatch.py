"""Shared OCR-engine dispatch - used by both the Scan dialog and the
Camera Capture dialog, which both offer the same engine/language choice
over a captured image. Factored out here once a second real call site
(Camera Capture) needed the exact same dispatch logic as
`scan_dialog.py`'s own `_maybe_ocr`.
"""

from __future__ import annotations

from pathlib import Path
from typing import Optional

OCR_ENGINE_TAGS = ["windows", "tesseract", "paddle", "mistral-ocr", "mathpix"]

# Maps common BCP-47 codes (what the OCR Language field otherwise
# expects, for Windows OCR/Tesseract) to PaddleOCR's own real language
# keys (see ocr_paddle.KNOWN_LANGUAGES) - a real, if partial,
# convenience: typing PaddleOCR's own key directly (e.g. "arabic")
# still works too, since anything not in this map is passed through
# unchanged.
BCP47_TO_PADDLE_LANGUAGE = {
    "ar": "arabic",
    "ru": "eslav",
    "uk": "eslav",
    "be": "eslav",
    "el": "greek",
    "ko": "korean",
    "hi": "devanagari",
    "mr": "devanagari",
    "ne": "devanagari",
    "ta": "tamil",
    "te": "telugu",
    "th": "thai",
    "fr": "latin",
    "de": "latin",
    "es": "latin",
    "it": "latin",
    "pt": "latin",
}


class OcrEngineUnavailableError(Exception):
    pass


def recognize(engine: str, image_bytes: bytes, language: str, home: Optional[Path] = None) -> str:
    """Dispatches to the real backend for `engine` (one of
    `OCR_ENGINE_TAGS`). Raises `OcrEngineUnavailableError` for an engine
    with no real backend in this port yet (cloud engines - present in
    the UI for feature-set fidelity, not silently pretending to work);
    raises whatever the backend itself raises on a real failure, so
    callers can decide how to report it (e.g. losing the OCR step but
    keeping the scanned/captured page)."""
    if engine == "windows":
        from scanmaster_app import ocr_windows

        return ocr_windows.recognize(image_bytes, language).text
    if engine == "tesseract":
        from scanmaster_app import ocr_tesseract

        return ocr_tesseract.recognize(image_bytes, language, home).text
    if engine == "paddle":
        from scanmaster_app import ocr_paddle

        paddle_language = BCP47_TO_PADDLE_LANGUAGE.get(language.lower(), language)
        return ocr_paddle.recognize(image_bytes, paddle_language).text

    raise OcrEngineUnavailableError(f"OCR engine '{engine}' is not yet available in this build.")
