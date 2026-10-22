"""Tesseract OCR engine - Python port of `rust/scanmaster-app/src/
ocr_tesseract.rs` (itself a port of `ScanMaster.Core/Ocr/
TesseractOcrEngine.cs`).

Same architecture choice as the Rust port: shells out to the bundled
`tools/tesseract/tesseract.exe` CLI binary (real, working, already
bundled for the C#/Rust versions) rather than binding libtesseract
natively - the same "delegate to an already-correct external tool"
pattern this project already uses for pandoc/CHM's `hh.exe`. Word-level
bounding boxes + confidence come from Tesseract's own `tsv` output
format (`tesseract <in> <out> tsv`).

Real, deliberate scope-narrowing versus the Rust port: `resolve_lang`
below skips the "is this already an installed .traineddata stem"
override (that needs `language_packs.py`, not yet ported) and always
goes through the fixed BCP-47 mapping table - a real, honest
simplification for this phase, not a silent gap, extended once
`language_packs.py` exists.
"""

from __future__ import annotations

import csv
import io
import secrets
import subprocess
import tempfile
from pathlib import Path
from typing import Optional

from scanmaster_core.ocr import OcrResult, OcrWord

TESSERACT_TIMEOUT_SECONDS = 60

_LANG_MAP = {
    "en": "eng", "en-us": "eng", "en-gb": "eng",
    "af": "afr", "sq": "sqi", "ar": "ara",
    "zh": "chi_sim", "zh-cn": "chi_sim", "zh-tw": "chi_tra",
    "hr": "hrv", "cs": "ces", "da": "dan", "nl": "nld", "fi": "fin",
    "fr": "fra", "de": "deu", "el": "ell", "he": "heb", "hu": "hun",
    "id": "ind", "it": "ita", "ja": "jpn", "ko": "kor", "ms": "msa",
    "nb": "nor", "pl": "pol", "pt": "por", "ro": "ron", "ru": "rus",
    "sk": "slk", "sl": "slv", "es": "spa", "sv": "swe", "tl": "tgl",
    "th": "tha", "tr": "tur", "uk": "ukr", "vi": "vie",
}


def is_available(home: Path) -> bool:
    return _find_tesseract(home) is not None


def recognize(image_bytes: bytes, language: str, home: Path) -> OcrResult:
    exe = _find_tesseract(home)
    if exe is None:
        raise RuntimeError(
            "Tesseract is not installed or bundled. Expected tools/tesseract/tesseract.exe "
            "next to the application, or 'tesseract' on PATH."
        )

    tessdata_dir = exe.parent / "tessdata"
    lang = _resolve_lang(language)

    with tempfile.TemporaryDirectory(prefix="sm_tess_") as tmp:
        tmp_dir = Path(tmp)
        stem = secrets.token_hex(8)
        input_path = tmp_dir / f"{stem}.png"
        output_base = tmp_dir / stem
        output_tsv = tmp_dir / f"{stem}.tsv"

        input_path.write_bytes(image_bytes)

        args = [str(exe), str(input_path), str(output_base), "-l", lang]
        if tessdata_dir.is_dir():
            args += ["--tessdata-dir", str(tessdata_dir)]
        args.append("tsv")

        try:
            proc = subprocess.run(
                args, capture_output=True, timeout=TESSERACT_TIMEOUT_SECONDS
            )
        except subprocess.TimeoutExpired as e:
            raise RuntimeError(f"Tesseract did not complete within {TESSERACT_TIMEOUT_SECONDS} seconds.") from e

        if proc.returncode != 0:
            raise RuntimeError(f"Tesseract exited with code {proc.returncode}: {proc.stderr.decode('utf-8', 'replace')}")

        tsv_text = output_tsv.read_text(encoding="utf-8")
        return _parse_tsv(tsv_text)


def _parse_tsv(tsv_text: str) -> OcrResult:
    words = []
    text_parts = []
    last_line_key: Optional[tuple] = None

    reader = csv.reader(io.StringIO(tsv_text), delimiter="\t")
    next(reader, None)  # header row
    for cols in reader:
        if len(cols) < 12:
            continue
        if cols[0] != "5":  # level 5 rows are individual words
            continue
        try:
            block, par, line = int(cols[2]), int(cols[3]), int(cols[4])
            left, top, width, height, conf = (float(cols[6]), float(cols[7]), float(cols[8]), float(cols[9]), float(cols[10]))
        except ValueError:
            continue
        word_text = cols[11]
        if conf < 0:
            continue

        line_key = (block, par, line, 0)
        if last_line_key is not None and last_line_key != line_key:
            text_parts.append("\n")
        elif text_parts and last_line_key == line_key:
            text_parts.append(" ")
        last_line_key = line_key

        text_parts.append(word_text)
        words.append(OcrWord(text=word_text, bounds=(left, top, width, height), confidence=conf / 100.0))

    return OcrResult(text="".join(text_parts), words=words)


def _resolve_lang(language: str) -> str:
    return _map_language(language)


def _map_language(bcp47: str) -> str:
    lower = bcp47.lower()
    if lower in _LANG_MAP:
        return _LANG_MAP[lower]
    prefix = lower.split("-")[0]
    return _LANG_MAP.get(prefix, "eng")


def _find_tesseract(home: Path) -> Optional[Path]:
    from scanmaster_core.app_paths import find_tool

    bundled = find_tool(home, "tesseract")
    if bundled is not None:
        return bundled
    import shutil

    on_path = shutil.which("tesseract")
    return Path(on_path) if on_path else None
