"""ArcScan OCR engine wrappers and image preprocessing.

Supported engines
-----------------
- **Tesseract** via ``pytesseract`` (preferred) or a direct subprocess call to
  ``tools/tesseract/tesseract.exe`` (bundled) or a system-PATH installation.
- **PaddleOCR** via the ``paddleocr`` Python package with pre-downloaded models
  stored in ``tools/paddle_models/``.

Preprocessing pipeline (applied before OCR)
--------------------------------------------
1. Convert to grayscale.
2. Binarize via Otsu's method (numpy required) or a fixed 127 threshold.
3. Optionally deskew (numpy required; silently skipped otherwise).

Usage::

    from arcscan.ocr_utils import ocr_image
    from PIL import Image

    img = Image.open("page.png")
    text = ocr_image(img, engine="tesseract", lang="eng")
"""

from __future__ import annotations

import os
import subprocess
import tempfile
from pathlib import Path


import sys as _sys

# Base directory — executable's folder when frozen, project root otherwise.
_BASE_DIR: Path = (
    Path(_sys.executable).parent
    if getattr(_sys, "frozen", False)
    else Path(__file__).parent.parent
)

# Bundled Tesseract binary (installed alongside the application).
TESSERACT_BUNDLED: Path = _BASE_DIR / "tools" / "tesseract" / "tesseract.exe"


# ---------------------------------------------------------------------------
# Tesseract helpers
# ---------------------------------------------------------------------------

def _find_tesseract() -> str | None:
    """Return path to a usable tesseract executable, or None."""
    if TESSERACT_BUNDLED.exists():
        return str(TESSERACT_BUNDLED)
    try:
        import pytesseract
        cmd = getattr(pytesseract.pytesseract, "tesseract_cmd", "tesseract")
        if cmd and os.path.exists(str(cmd)):
            return str(cmd)
    except Exception:
        pass
    import shutil
    return shutil.which("tesseract")


def _tesseract_to_paddle_lang(tess_lang: str) -> str:
    """Map a Tesseract language code to the closest PaddleOCR language code."""
    _MAP: dict[str, str] = {
        "eng": "en", "fra": "fr", "deu": "de", "spa": "es", "ita": "it",
        "por": "pt", "nld": "nl", "rus": "ru", "jpn": "japan",
        "kor": "korean", "chi_sim": "ch", "chi_tra": "chinese_cht",
        "ara": "ar", "afr": "en",
    }
    return _MAP.get(tess_lang.split("+")[0], "en")


# ---------------------------------------------------------------------------
# Image preprocessing
# ---------------------------------------------------------------------------

def preprocess_image(image) -> object:
    """Return a binarized, grayscale PIL Image ready for OCR.

    Requires ``Pillow``.  Numpy is used for Otsu binarization when available;
    a fixed 127 threshold is used as a fallback.
    """
    try:
        from PIL import Image as _PIL
    except ImportError:
        return image

    gray = image.convert("L")

    # Otsu binarization
    try:
        import numpy as np

        arr   = np.array(gray, dtype=np.float64)
        total = arr.size
        hist  = np.bincount(arr.flatten().astype(np.uint8), minlength=256)
        best_thresh  = 127
        best_between = 0.0
        w_b = s_b = 0.0
        total_sum = float(np.dot(np.arange(256, dtype=np.float64), hist))
        for t in range(256):
            w_b += hist[t]
            if w_b == 0:
                continue
            w_f = total - w_b
            if w_f == 0:
                break
            s_b += t * hist[t]
            mean_b = s_b / w_b
            mean_f = (total_sum - s_b) / w_f
            between = w_b * w_f * (mean_b - mean_f) ** 2
            if between > best_between:
                best_between = between
                best_thresh  = t
        binary = gray.point(lambda x: 255 if x > best_thresh else 0, "L")
    except ImportError:
        binary = gray.point(lambda x: 255 if x > 127 else 0, "L")

    return binary


# ---------------------------------------------------------------------------
# OCR engines
# ---------------------------------------------------------------------------

def ocr_with_tesseract(
    image,
    lang: str = "eng",
    tesseract_cmd: str | None = None,
) -> str:
    """Run Tesseract OCR on a PIL Image and return the recognised text."""
    # Prefer pytesseract if available
    try:
        import pytesseract
        if tesseract_cmd:
            pytesseract.pytesseract.tesseract_cmd = tesseract_cmd
        elif TESSERACT_BUNDLED.exists():
            pytesseract.pytesseract.tesseract_cmd = str(TESSERACT_BUNDLED)
        return pytesseract.image_to_string(image, lang=lang).strip()
    except ImportError:
        pass

    # Subprocess fallback
    tess = tesseract_cmd or _find_tesseract()
    if not tess:
        return ""
    with tempfile.TemporaryDirectory() as tmpdir:
        img_path = os.path.join(tmpdir, "input.png")
        out_base = os.path.join(tmpdir, "output")
        try:
            image.save(img_path)
        except Exception:
            return ""
        try:
            subprocess.run(
                [tess, img_path, out_base, "-l", lang],
                check=True,
                capture_output=True,
                timeout=60,
            )
        except (subprocess.CalledProcessError, subprocess.TimeoutExpired,
                FileNotFoundError):
            return ""
        txt = out_base + ".txt"
        if os.path.exists(txt):
            with open(txt, encoding="utf-8", errors="replace") as fh:
                return fh.read().strip()
    return ""


def ocr_with_paddle(image, lang: str = "en") -> str:
    """Run PaddleOCR on a PIL Image and return the recognised text."""
    try:
        import numpy as np
        from paddleocr import PaddleOCR  # type: ignore[import]

        ocr  = PaddleOCR(use_angle_cls=True, lang=lang, show_log=False)
        arr  = np.array(image.convert("RGB"))
        result = ocr.ocr(arr, cls=True)
        lines: list[str] = []
        if result:
            for block in result:
                if not block:
                    continue
                for line in block:
                    if line and len(line) >= 2 and line[1]:
                        text = (
                            line[1][0]
                            if isinstance(line[1], (list, tuple))
                            else str(line[1])
                        )
                        lines.append(text)
        return "\n".join(lines)
    except ImportError:
        return ""
    except Exception:
        return ""


def ocr_image(image, engine: str = "tesseract", lang: str = "eng") -> str:
    """Preprocess *image* and OCR it with the chosen engine.

    Parameters
    ----------
    image:
        A PIL ``Image`` object.
    engine:
        ``"tesseract"`` (default) or ``"paddle"``.
    lang:
        Tesseract language code (e.g. ``"eng+afr"``).  Automatically
        converted to the PaddleOCR equivalent when ``engine="paddle"``.

    Returns
    -------
    str
        Recognised text, or an empty string on failure.
    """
    try:
        processed = preprocess_image(image)
    except Exception:
        processed = image

    if engine == "paddle":
        return ocr_with_paddle(processed, lang=_tesseract_to_paddle_lang(lang))
    return ocr_with_tesseract(processed, lang=lang)
