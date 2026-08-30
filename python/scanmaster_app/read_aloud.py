"""Read-Aloud / Read-All: ScanMaster's own reading experience, driving
Writer's cursor via the bridge while speaking through a TTS engine (SAPI5
for now - the neural engines plug in later using the same `speak`
protocol). Real design from the plan for this branch: UNO has no
push-based "cursor moved" event, so ScanMaster stays in the driver's
seat - it already needs to control playback pacing, so this is the
natural fit, not a workaround.
"""

from __future__ import annotations

from typing import Callable, Optional, Protocol

from scanmaster_app.lo_bridge import LibreOfficeBridge


class Speaker(Protocol):
    """The minimal interface `read_all`/`read_from_cursor` need from a TTS
    engine - `Sapi5Voice` already satisfies this; the neural engines
    (Kokoro/Piper/Supertonic, ported later) will too."""

    def speak_blocking(self, text: str) -> None: ...


def read_all(bridge: LibreOfficeBridge, speaker: Speaker, should_stop: Optional[Callable[[], bool]] = None) -> int:
    """Reads from the current cursor position to the end of the document,
    advancing one paragraph at a time. Returns the number of paragraphs
    actually spoken (empty paragraphs are skipped, matching how a real
    reading experience should behave - no dead air for blank lines).

    Real interruption detection (see the plan's own design): since
    ScanMaster's own loop is the only thing that should be moving the
    cursor during playback, a paragraph's text changing out from under it
    while `speak_blocking` was busy (real wall-clock time, during which
    the user could click or arrow-key elsewhere in Writer) means the user
    interrupted - stop rather than blindly advancing from a now-stale
    position. Deliberately a text comparison, not an expensive per-
    paragraph position computation (walking the whole paragraph
    enumeration to get a comparable index would be its own real O(n) cost
    per paragraph, unverified and not worth guessing about) - a false
    positive here (two adjacent identical-text paragraphs) just stops
    Read-All slightly early, a safe failure mode, not a dangerous one.
    """
    should_stop = should_stop or (lambda: False)
    spoken = 0
    while True:
        if should_stop():
            # Checked BETWEEN paragraphs only, never mid-utterance: the
            # speaker's underlying engine (e.g. a SAPI5 COM object) is
            # typically created on this same worker thread and isn't
            # safe to reach into from another thread to interrupt a
            # blocking speak_blocking call already in progress - letting
            # the current paragraph finish, then stopping, avoids that
            # entirely rather than risking a cross-thread COM call.
            break

        cursor = bridge.get_cursor()
        expected_text = cursor["paragraph_text"]

        if expected_text.strip():
            speaker.speak_blocking(expected_text)
            spoken += 1

            after = bridge.get_cursor()
            if after["paragraph_text"] != expected_text:
                # The user moved the cursor themselves while this
                # paragraph was being spoken - stop, don't advance from a
                # position that's no longer where they are.
                break

        if not bridge.move_paragraph(1):
            break  # reached the end of the document

    return spoken


def read_from_cursor(bridge: LibreOfficeBridge, speaker: Speaker, should_stop: Optional[Callable[[], bool]] = None) -> int:
    """Same as `read_all` - reading always starts from wherever the
    cursor currently is, so this is the same operation under a name that
    matches the user-facing "Read from here" feature. Kept as a separate,
    named entry point rather than just documenting `read_all` twice,
    since a future phase may give them genuinely different behavior
    (e.g. `read_all` rewinding to the document start first)."""
    return read_all(bridge, speaker, should_stop)
