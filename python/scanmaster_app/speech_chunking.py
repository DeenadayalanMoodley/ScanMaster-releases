"""Speech chunk-granularity splitting - Python port of
`SpeechEngines.cs`'s private `SplitIntoChunks` (shared by every C#
speech engine via its own `ChunkGranularity` property). Controls how
finely Read All/Read from Cursor breaks text into individual
`speak_blocking` calls - Character/Word for near-instant per-unit
feedback, up through Page/Section for long, low-overhead chunks.

Word-bookmark offset tracking (`globalOffset`, used by the C# original
to resolve word-highlight positions during playback) is not ported -
this Python port's own word-highlighting equivalent (if ever built)
would need its own design anyway, not a direct reuse of SAPI bookmark
offsets; plain chunk TEXT is all `read_aloud.py` needs.
"""

from __future__ import annotations

import re
from enum import IntEnum
from typing import List, Optional

# Real port of ISpeechEngine.cs's own enum values - kept numerically
# identical in case anything ever needs the raw persisted int to match
# the C# original's prefs.speech_chunk_granularity encoding.


class ChunkGranularity(IntEnum):
    CHARACTER = 1
    WORD = 2
    LINE = 3
    SENTENCE = 4  # default
    PARAGRAPH = 5
    PAGE = 6
    SECTION = 7


_WORD_RE = re.compile(r"\b\w[\w'’]*\b")
_SENTENCE_END_RE = re.compile(r"(?<=[.!?])\s+|(?<=[.!?])$")
_PARA_RE = re.compile(r"\r?\n[ \t]*\r?\n")

_MAX_LEN_BY_GRANULARITY = {
    ChunkGranularity.LINE: 300,
    ChunkGranularity.SENTENCE: 400,
    ChunkGranularity.PARAGRAPH: 1500,
    ChunkGranularity.PAGE: 8000,
    ChunkGranularity.SECTION: 8000,
}
_DEFAULT_MAX_LEN = 400


def split_into_chunks(text: str, granularity: ChunkGranularity = ChunkGranularity.SENTENCE) -> List[str]:
    """Splits `text` into chunks at the natural break points for
    `granularity`, direct port of `SpeechEngines.cs`'s own algorithm -
    same regexes, same break-point union rules, same oversized-segment
    fallback (split at the last comma/semicolon/space before the cap,
    matching real natural pause points instead of cutting mid-word)."""
    if not text:
        return []

    if granularity == ChunkGranularity.CHARACTER:
        return [ch for ch in text if not ch.isspace()]

    if granularity == ChunkGranularity.WORD:
        return [m.group(0) for m in _WORD_RE.finditer(text)]

    breaks = {0}

    if granularity == ChunkGranularity.LINE:
        for i, ch in enumerate(text):
            if ch == "\n":
                breaks.add(i + 1)
    elif granularity <= ChunkGranularity.SENTENCE:
        for m in _SENTENCE_END_RE.finditer(text):
            breaks.add(m.end())

    if granularity >= ChunkGranularity.SENTENCE:
        for m in _PARA_RE.finditer(text):
            breaks.add(m.end())

    if granularity >= ChunkGranularity.PAGE:
        for i, ch in enumerate(text):
            if ch == "\f":
                breaks.add(i + 1)

    breaks.add(len(text))
    points = sorted(breaks)

    max_len = _MAX_LEN_BY_GRANULARITY.get(granularity, _DEFAULT_MAX_LEN)

    result: List[str] = []
    for start, end in zip(points, points[1:]):
        raw = text[start:end].rstrip()
        if not raw.strip():
            continue

        if len(raw) <= max_len:
            result.append(raw)
            continue

        # Oversized segment: split at the last comma/semicolon/space before the cap.
        sub = 0
        while sub < len(raw):
            take = min(max_len, len(raw) - sub)
            if sub + take < len(raw):
                window = raw[sub : sub + take]
                split = max(window.rfind(","), window.rfind(";"), window.rfind(" "))
                if split > 0:
                    take = split + 1
            piece = raw[sub : sub + take].strip()
            if piece:
                result.append(piece)
            sub += take

    return result


def granularity_from_int(value: Optional[int]) -> ChunkGranularity:
    try:
        return ChunkGranularity(value)
    except (ValueError, TypeError):
        return ChunkGranularity.SENTENCE
