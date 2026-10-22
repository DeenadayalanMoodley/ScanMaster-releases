"""OCR result data shapes - Python port of `scanmaster-core::ocr`
(itself a port of `ScanMaster.Core/Ocr/IOcrEngine.cs`'s `OcrResult`/
`OcrWord`).

Only the data shape lives here - actual OCR engines are OS/subprocess-
dependent and live in `scanmaster_app`, matching this project's own
established placement rule (real OS-process dependencies don't belong in
the OS-independent core package)."""

from __future__ import annotations

from dataclasses import dataclass, field
from typing import List, Tuple


@dataclass
class OcrWord:
    text: str
    bounds: Tuple[float, float, float, float]  # (x, y, width, height), image pixel coords
    confidence: float  # 0.0..1.0; 1.0 is the "engine doesn't report this" sentinel


@dataclass
class OcrResult:
    text: str = ""
    words: List[OcrWord] = field(default_factory=list)
