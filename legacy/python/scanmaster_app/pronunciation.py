"""Real text substitution for the Pronunciation Dictionary - genuinely
new functionality, not a port: the C# original's own pronunciation
entries are CRUD-only, never applied to real speech anywhere (confirmed
by reading SpeechEngines.cs/ISpeechEngine.cs/every concrete engine
directly - see preferences_db.py's own doc comment). Built per explicit
user request: "the replacement is what gets sent to the speech
synthesizer."

Each `PronunciationEntry` describes how to find `word` in text and what
to substitute in its place (`replacement`) before that text is spoken -
see `build_pattern`'s own doc comment for the exact match-position
semantics of `whole_word`/`is_regex`/`match_begin`/`match_middle`/
`match_end`.
"""

from __future__ import annotations

import re
from typing import Iterable, List

from scanmaster_app.preferences_db import PronunciationEntry


def build_pattern(entry: PronunciationEntry) -> "re.Pattern[str]":
    """Compiles `entry.word` into a real regex per its match flags.

    `is_regex`: `word` is used directly as the pattern, ignoring every
    other flag - the user's own regex already controls anchoring.

    Otherwise `word` is escaped (a literal match) and optionally
    anchored at each side independently:
      - `whole_word` or `match_begin` -> `\\b` on the LEFT (the match
        must start a word)
      - `whole_word` or `match_end`   -> `\\b` on the RIGHT (the match
        must end a word)
      - `match_middle` alone on either side -> `\\B` there instead (the
        match must NOT sit at a word boundary - strictly interior)
      - none of the above on a side -> no constraint there (matches
        anywhere, including mid-word) - the permissive legacy default
        when no checkbox is set.

    `whole_word` combined with `match_begin`/`match_end`/`match_middle`
    is redundant-but-harmless (whole_word already implies `\\b` on both
    sides); checking contradictory boxes together (e.g. `match_begin`
    and `match_middle` on the same side) can produce a pattern that
    never matches - an honest emergent consequence of the flags chosen,
    not a special case worth suppressing.
    """
    if entry.is_regex:
        return re.compile(entry.word)

    left = r"\b" if (entry.whole_word or entry.match_begin) else (r"\B" if entry.match_middle else "")
    right = r"\b" if (entry.whole_word or entry.match_end) else (r"\B" if entry.match_middle else "")
    return re.compile(left + re.escape(entry.word) + right)


def apply_pronunciation(text: str, entries: Iterable[PronunciationEntry]) -> str:
    """Applies every entry's substitution to `text` in order, each
    entry's `replacement` used literally (never treated as a regex
    backreference template, even when `is_regex` is set - only `word`
    is a pattern, `replacement` is always the literal text sent to the
    synthesizer). A single malformed regex from one entry is skipped
    rather than raising - a bad Pronunciation Dictionary entry must
    never break Read All for the rest of the document."""
    result = text
    for entry in entries:
        try:
            pattern = build_pattern(entry)
        except re.error:
            continue
        result = pattern.sub(lambda _m, r=entry.replacement: r, result)
    return result


def collect_applicable_entries(get_entries_for_scope, engine: str, language: str) -> List[PronunciationEntry]:
    """Real scope resolution: "global" entries always apply, plus
    "engine:<engine>" and "language:<language>" entries matching the
    voice actually in use - no equivalent exists in the C# original
    (never applies entries at all), so this is a reasonable, explicit
    design for this port: broadest (global) first, then progressively
    more specific, matching the natural reading order of the ScopeCombo
    itself. `get_entries_for_scope` is a `scope -> List[PronunciationEntry]`
    callable (typically `PreferencesDb.get_pronunciation_entries`),
    injected so this stays testable without a real database."""
    entries: List[PronunciationEntry] = []
    entries.extend(get_entries_for_scope("global"))
    if engine:
        entries.extend(get_entries_for_scope(f"engine:{engine}"))
    if language:
        entries.extend(get_entries_for_scope(f"language:{language}"))
    return entries
