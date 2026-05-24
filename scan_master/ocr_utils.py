"""Scan Master OCR engine wrappers and image preprocessing.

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

    from scan_master.ocr_utils import ocr_image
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


def list_tesseract_langs() -> list[str]:
    """Return sorted list of installed Tesseract language codes.

    Runs ``tesseract --list-langs`` and parses the output.
    Falls back to ``["eng"]`` if Tesseract is unavailable.
    """
    tess = _find_tesseract()
    if not tess:
        return ["eng"]
    try:
        result = subprocess.run(
            [tess, "--list-langs"],
            capture_output=True, text=True, timeout=10,
        )
        langs: list[str] = []
        for line in (result.stderr + result.stdout).splitlines():
            line = line.strip()
            if not line:
                continue
            lo = line.lower()
            if lo.startswith("list") or lo.startswith("tess") or lo.startswith("error"):
                continue
            langs.append(line)
        return sorted(set(langs)) if langs else ["eng"]
    except Exception:
        return ["eng"]


def detect_pdf_page_elements(pdf_page) -> dict:
    """Return structured layout info for a PyMuPDF page.

    Returns a dict with keys ``mediabox``, ``text_blocks``,
    ``image_blocks``, and ``drawings``.
    """
    result: dict = {
        "mediabox":    (0, 0),
        "text_blocks": [],
        "image_blocks": [],
        "drawings":    [],
    }
    try:
        rect = pdf_page.rect
        result["mediabox"] = (rect.width, rect.height)
        for b in pdf_page.get_text("blocks"):
            if len(b) < 7:
                continue
            bbox = (b[0], b[1], b[2], b[3])
            if b[6] == 0:   # text block
                result["text_blocks"].append({"bbox": bbox, "text": b[4]})
            elif b[6] == 1:  # image block
                result["image_blocks"].append({"bbox": bbox})
        for path in pdf_page.get_drawings()[:20]:
            r = path.get("rect")
            if r is not None:
                result["drawings"].append({"rect": (r.x0, r.y0, r.x1, r.y1)})
    except Exception:
        pass
    return result


def detect_image_page_elements(image, lang: str = "eng") -> dict:
    """Detect text blocks in a PIL image via Tesseract hOCR data.

    Returns the same shape as :func:`detect_pdf_page_elements`.
    """
    result: dict = {
        "mediabox":    (0, 0),
        "text_blocks": [],
        "image_blocks": [],
        "drawings":    [],
    }
    try:
        w, h = image.size
        result["mediabox"] = (w, h)
    except Exception:
        pass
    try:
        import pytesseract
        if TESSERACT_BUNDLED.exists():
            pytesseract.pytesseract.tesseract_cmd = str(TESSERACT_BUNDLED)
        data = pytesseract.image_to_data(
            image, lang=lang, output_type=pytesseract.Output.DICT,
        )
        n = len(data["text"])
        for i in range(n):
            txt = str(data["text"][i]).strip()
            try:
                conf = int(data["conf"][i])
            except (ValueError, TypeError):
                conf = -1
            if not txt or conf < 30:
                continue
            x, y, bw, bh = (
                data["left"][i], data["top"][i],
                data["width"][i], data["height"][i],
            )
            result["text_blocks"].append({
                "bbox": (x, y, x + bw, y + bh),
                "text": txt,
                "conf": conf,
                "level": data["level"][i],
            })
    except Exception:
        pass
    return result


def preprocess_for_ocr(image, options: dict) -> object:
    """Apply image-processing corrections to *image* before OCR.

    *options* keys (all optional, default False/None):

    ``deskew``
        Detect and correct skew angle using Tesseract OSD.
    ``auto_rotate``
        Correct 90/180/270° rotation using Tesseract OSD.
    ``rotation``
        Explicit rotation in degrees (0, 90, 180, 270).
    ``despeckle``
        Apply a 3×3 median filter to reduce noise.
    ``remove_watermark``
        Lighten near-white pixels (removes faint watermarks).
    ``enhance_contrast``
        Apply ×2 contrast enhancement.
    """
    try:
        from PIL import Image as _PIL, ImageFilter, ImageEnhance
    except ImportError:
        return image

    img = image.copy()

    # 1. Auto-rotate / deskew via Tesseract OSD
    if options.get("auto_rotate") or options.get("deskew"):
        try:
            import pytesseract
            if TESSERACT_BUNDLED.exists():
                pytesseract.pytesseract.tesseract_cmd = str(TESSERACT_BUNDLED)
            osd = pytesseract.image_to_osd(img, output_type=pytesseract.Output.DICT)
            if options.get("auto_rotate"):
                angle = int(osd.get("rotate", 0))
                if angle:
                    img = img.rotate(-angle, expand=True)
            if options.get("deskew"):
                skew = float(osd.get("orientation_conf", 0))
                script_deg = float(osd.get("script", 0)) if isinstance(osd.get("script"), (int, float)) else 0
                # Use deskew angle if confidence is reasonable
                if abs(skew) < 15 and abs(skew) > 0.1:
                    img = img.rotate(skew, expand=True, fillcolor=255)
        except Exception:
            pass

    # 2. Explicit rotation
    rot = options.get("rotation", 0)
    if rot and rot != 0:
        try:
            img = img.rotate(-int(rot), expand=True)
        except Exception:
            pass

    # 3. Remove watermark — lighten near-white content
    if options.get("remove_watermark"):
        try:
            import numpy as np
            arr = np.array(img.convert("RGB"), dtype=np.float32)
            # Pixels that are light grey (watermark) → push toward white
            mask = (arr.mean(axis=2) > 180)
            arr[mask] = np.minimum(arr[mask] * 1.4, 255)
            img = _PIL.fromarray(arr.astype(np.uint8), "RGB")
        except Exception:
            pass

    # 4. Despeckle
    if options.get("despeckle"):
        try:
            img = img.filter(ImageFilter.MedianFilter(3))
        except Exception:
            pass

    # 5. Enhance contrast
    if options.get("enhance_contrast"):
        try:
            img = ImageEnhance.Contrast(img).enhance(2.0)
        except Exception:
            pass

    return img


# ---------------------------------------------------------------------------
# Windows.Media.Ocr  (WinRT — Windows 10+ built-in, no Tesseract needed)
# ---------------------------------------------------------------------------

def list_windows_ocr_langs() -> list[str]:
    """Return BCP47 tags for languages available via Windows.Media.Ocr.

    Returns an empty list when the ``winrt`` package is not installed or when
    running on a non-Windows platform.
    """
    try:
        from winrt.windows.media.ocr import OcrEngine  # type: ignore[import]
        return sorted(str(l.language_tag)
                      for l in OcrEngine.available_recognizer_languages)
    except Exception:
        return []


import asyncio as _asyncio


async def _windows_ocr_async(image, lang: str) -> str:
    """Async helper — run Windows.Media.Ocr on a PIL image."""
    from winrt.windows.media.ocr import OcrEngine          # type: ignore[import]
    from winrt.windows.globalization import Language        # type: ignore[import]
    from winrt.windows.graphics.imaging import (           # type: ignore[import]
        SoftwareBitmap, BitmapPixelFormat, BitmapAlphaMode,
    )
    from winrt.windows.storage.streams import (            # type: ignore[import]
        InMemoryRandomAccessStream, DataWriter,
    )

    # Build OcrEngine for the requested language (or user-profile default).
    engine = (
        OcrEngine.try_create_from_language(Language(lang))
        if lang
        else OcrEngine.try_create_from_user_profile_languages()
    )
    if engine is None:
        return ""

    # Convert PIL RGBA to BGRA byte buffer (WinRT SoftwareBitmap uses BGRA8).
    img_rgba = image.convert("RGBA")
    w, h = img_rgba.size
    px = img_rgba.tobytes()
    bgra = bytearray(len(px))
    for i in range(0, len(px), 4):
        bgra[i], bgra[i + 1], bgra[i + 2], bgra[i + 3] = px[i + 2], px[i + 1], px[i], px[i + 3]

    # Write raw bytes into an IBuffer via InMemoryRandomAccessStream.
    stream = InMemoryRandomAccessStream()
    writer = DataWriter(stream.get_output_stream_at(0))
    writer.write_bytes(bytes(bgra))
    await writer.store_async()
    buf = await stream.read_async(stream.size)

    bmp = SoftwareBitmap.create_copy_from_buffer(
        buf, BitmapPixelFormat.BGRA8, w, h, BitmapAlphaMode.PREMULTIPLIED,
    )

    ocr_result = await engine.recognize_async(bmp)
    return "\n".join(line.text for line in ocr_result.lines)


def ocr_with_windows(image, lang: str = "") -> str:
    """Recognise text in *image* using the Windows.Media.Ocr WinRT engine.

    *lang* is a BCP47 tag such as ``"en-US"`` or ``"af-ZA"``.  Pass an
    empty string to use the first language from the user's profile.

    Returns the recognised text, or an empty string on any failure (including
    ``winrt`` not being installed or no matching language being available).
    """
    try:
        return _asyncio.run(_windows_ocr_async(image, lang))
    except Exception:
        return ""


def ocr_image(image, engine: str = "tesseract", lang: str = "eng") -> str:
    """Preprocess *image* and OCR it with the chosen engine.

    Parameters
    ----------
    image:
        A PIL ``Image`` object.
    engine:
        ``"tesseract"`` (default), ``"paddle"``, or ``"windows"``.
    lang:
        For Tesseract: language code (e.g. ``"eng+afr"``).
        For Windows OCR: BCP47 tag (e.g. ``"en-US"``).
        For PaddleOCR: automatically converted from Tesseract code.

    Returns
    -------
    str
        Recognised text, or an empty string on failure.
    """
    try:
        processed = preprocess_image(image)
    except Exception:
        processed = image

    engine_lower = engine.lower()
    if engine_lower in ("windows", "windowsocr"):
        return ocr_with_windows(processed, lang=lang)
    if engine_lower == "paddle":
        return ocr_with_paddle(processed, lang=_tesseract_to_paddle_lang(lang))
    return ocr_with_tesseract(processed, lang=lang)
