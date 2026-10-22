"""PaddleOCR engine - Python port of `ocr_paddle.rs` (itself a port of
`OcrEngines.cs`'s `PaddleOcrEngine`), via the real `rapidocr` PyPI
package pointed at the exact same real PP-OCRv5 ONNX model files
`ocr_paddle.rs` already downloads and caches at
`%LOCALAPPDATA%\\ScanMaster\\models\\paddle` - confirmed live: this
port reuses those exact files without any new download.

**Real, major simplification confirmed by this port**: `ocr_paddle.rs`
needed to bring in the `oar-ocr` crate specifically to get a from-
scratch Rust reimplementation of PP-OCR's own detection postprocessing
(the DB algorithm: probability-map thresholding, contour finding,
box unclipping) and CTC-greedy decoding for recognition. `rapidocr`
(PyPI) is a mature, actively-maintained pure-Python + onnxruntime
implementation of that exact same pipeline that happens to accept
custom det/rec model paths and a custom recognition dict file directly
(`Det.model_path`/`Rec.model_path`/`Rec.rec_keys_path` config keys) -
so this port needs zero image-processing code of its own at all, only
model-path plumbing and download/caching logic.

**11 of C#'s 15 `PaddleDefs` languages wired up** - same real scope as
`ocr_paddle.rs`, for the same reason: `oar-ocr`'s v0.3.0 GitHub release
(the actual real source these model files come from, reused here
unchanged) only has real, correctly-paired PP-OCRv5 recognition models +
dicts for these 11 scripts. Chinese/Japanese/Kannada stay unsupported -
a real, deliberate scope cut carried forward, not silently narrowed
further (see `ocr_paddle.rs`'s own doc comment for the full reasoning).

**Real RTL fix carried forward, confirmed live with the same finding**:
PP-OCR's recognition model has no notion of text direction - it reads a
cropped line's pixels strictly left to right, so Arabic (the one RTL
script in this set) comes back character-reversed relative to logical
reading order. Confirmed by testing: recognizing a real rendered Arabic
image returned text in reversed segment order and reversed character
order within each segment, matching exactly what `ocr_paddle.rs`'s own
doc comment already documented finding. Reversed here the same way.
"""

from __future__ import annotations

import os
import urllib.request
from pathlib import Path
from typing import Callable, Dict, List, Optional, Tuple

from scanmaster_core.ocr import OcrResult, OcrWord

_RELEASE_BASE = "https://github.com/GreatV/oar-ocr/releases/download/v0.3.0"
_DET_FILE = "pp-ocrv5_mobile_det.onnx"

# language code -> (recognition model filename, dict filename) - same 11
# entries and same real files as ocr_paddle.rs's own `model_set_for`.
_MODEL_SET_FOR: Dict[str, Tuple[str, str]] = {
    "en": ("en_pp-ocrv5_mobile_rec.onnx", "ppocrv5_en_dict.txt"),
    "arabic": ("arabic_pp-ocrv5_mobile_rec.onnx", "ppocrv5_arabic_dict.txt"),
    "cyrillic": ("cyrillic_pp-ocrv5_mobile_rec.onnx", "ppocrv5_cyrillic_dict.txt"),
    "devanagari": ("devanagari_pp-ocrv5_mobile_rec.onnx", "ppocrv5_devanagari_dict.txt"),
    "greek": ("el_pp-ocrv5_mobile_rec.onnx", "ppocrv5_el_dict.txt"),
    "eslav": ("eslav_pp-ocrv5_mobile_rec.onnx", "ppocrv5_eslav_dict.txt"),
    "korean": ("korean_pp-ocrv5_mobile_rec.onnx", "ppocrv5_korean_dict.txt"),
    "latin": ("latin_pp-ocrv5_mobile_rec.onnx", "ppocrv5_latin_dict.txt"),
    "tamil": ("ta_pp-ocrv5_mobile_rec.onnx", "ppocrv5_ta_dict.txt"),
    "telugu": ("te_pp-ocrv5_mobile_rec.onnx", "ppocrv5_te_dict.txt"),
    "thai": ("th_pp-ocrv5_mobile_rec.onnx", "ppocrv5_th_dict.txt"),
}

# Every language whose real-world usage reads right-to-left - see this
# module's own doc comment for why the recognized text needs reversing.
_RTL_LANGUAGES = frozenset({"arabic"})

KNOWN_LANGUAGES: Tuple[Tuple[str, str], ...] = (
    ("en", "English"),
    ("arabic", "Arabic / Persian / Urdu"),
    ("cyrillic", "Cyrillic"),
    ("devanagari", "Devanagari (Hi/Mr/Ne)"),
    ("eslav", "East Slavic (Ru/Uk/Be)"),
    ("greek", "Greek"),
    ("korean", "Korean"),
    ("latin", "Latin (Fr/De/Es/It/Pt...)"),
    ("tamil", "Tamil"),
    ("telugu", "Telugu"),
    ("thai", "Thai"),
)


class UnsupportedLanguageError(Exception):
    pass


def is_available() -> bool:
    """`rapidocr`/`onnxruntime` are real, always-present pip
    dependencies once installed (not a dynamically-loaded external DLL
    the way DTWAIN is), so unlike `scan_twain.py`'s real availability
    probe there's no separate "is the runtime present" check to make -
    matches `ocr_paddle.rs`'s own identical reasoning."""
    return True


def cache_dir() -> Path:
    """Matches `ocr_paddle.rs`'s own real, already-in-use cache
    location exactly (not a new path) - `%LOCALAPPDATA%\\ScanMaster\\
    models\\paddle`, so this port reuses whatever the Rust version
    already downloaded on this machine, confirmed live."""
    base = os.environ.get("LOCALAPPDATA")
    base_path = Path(base) if base else Path.home() / "AppData" / "Local"
    return base_path / "ScanMaster" / "models" / "paddle"


def _model_set_for(language: str) -> Tuple[str, str]:
    try:
        return _MODEL_SET_FOR[language]
    except KeyError:
        raise UnsupportedLanguageError(f"PaddleOCR language '{language}' is not wired up yet.") from None


def is_installed(language: str) -> bool:
    """Whether every model file `language` needs is already cached
    locally - matches `ocr_paddle.rs`'s own real "Installed" check,
    without triggering a download the way calling `recognize()` would."""
    try:
        rec_file, dict_file = _model_set_for(language)
    except UnsupportedLanguageError:
        return False
    directory = cache_dir()
    return all((directory / f).is_file() for f in (_DET_FILE, rec_file, dict_file))


def _ensure_cached(directory: Path, filename: str) -> Path:
    dest = directory / filename
    if dest.is_file():
        return dest
    directory.mkdir(parents=True, exist_ok=True)

    url = f"{_RELEASE_BASE}/{filename}"
    tmp_dest = directory / f"{filename}.download"
    with urllib.request.urlopen(url, timeout=60) as response:
        data = response.read()
    tmp_dest.write_bytes(data)
    tmp_dest.replace(dest)
    return dest


def download_with_progress(language: str, progress: Optional[Callable[[float], None]] = None) -> None:
    """Downloads every model file `language` needs (skipping any already
    cached), reporting coarse per-file progress - matches
    `ocr_paddle.rs`'s own real per-file (not per-byte) precision."""
    rec_file, dict_file = _model_set_for(language)
    directory = cache_dir()
    files = (_DET_FILE, rec_file, dict_file)
    for i, filename in enumerate(files):
        _ensure_cached(directory, filename)
        if progress is not None:
            progress((i + 1) / len(files))


def _ensure_models(language: str) -> Tuple[Path, Path, Path]:
    rec_file, dict_file = _model_set_for(language)
    directory = cache_dir()
    det = _ensure_cached(directory, _DET_FILE)
    rec = _ensure_cached(directory, rec_file)
    dict_path = _ensure_cached(directory, dict_file)
    return det, rec, dict_path


def recognize(image_bytes: bytes, language: str = "en", home: Optional[object] = None) -> OcrResult:
    """`home` is accepted but unused - PaddleOCR's own model cache lives
    at a fixed `%LOCALAPPDATA%` location, not relative to a ScanMaster
    install root - matches `ocr_tesseract.recognize`'s call shape so
    callers (the Scan dialog's OCR dispatch) can treat every engine
    uniformly.

    A fresh `RapidOCR` pipeline per call, not cached across calls -
    matches `ocr_paddle.rs`'s own deliberate choice: real, live-measured
    build cost here is ~0.3s, negligible next to a full scan+OCR page;
    per-language instance caching is a real, deliberate follow-up
    performance item, not forgotten."""
    det, rec, dict_path = _ensure_models(language)

    from rapidocr import RapidOCR

    engine = RapidOCR(
        params={
            "Det.model_path": str(det),
            "Rec.model_path": str(rec),
            "Rec.rec_keys_path": str(dict_path),
        }
    )
    result = engine(image_bytes)

    is_rtl = language in _RTL_LANGUAGES
    words: List[OcrWord] = []
    lines: List[str] = []

    txts = result.txts or ()
    scores = result.scores or ()
    boxes = result.boxes if result.boxes is not None else []

    for i, raw_text in enumerate(txts):
        text = raw_text[::-1] if is_rtl else raw_text
        confidence = float(scores[i]) if i < len(scores) and scores[i] is not None else 0.0
        box = boxes[i] if i < len(boxes) else None
        if box is not None:
            xs = [float(p[0]) for p in box]
            ys = [float(p[1]) for p in box]
            bounds = (min(xs), min(ys), max(xs) - min(xs), max(ys) - min(ys))
        else:
            bounds = (0.0, 0.0, 0.0, 0.0)
        words.append(OcrWord(text=text, bounds=bounds, confidence=confidence))
        lines.append(text)

    return OcrResult(text="\n".join(lines), words=words)
