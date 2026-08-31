"""Read-Aloud / Read-All: ScanMaster's own reading experience, driving
Writer's cursor via the bridge while speaking through a TTS engine (SAPI5
for now - the neural engines plug in later using the same `speak`
protocol). Real design from the plan for this branch: UNO has no
push-based "cursor moved" event, so ScanMaster stays in the driver's
seat - it already needs to control playback pacing, so this is the
natural fit, not a workaround.
"""

from __future__ import annotations

from typing import Callable, NamedTuple, Optional, Protocol

from scanmaster_app.lo_bridge import LibreOfficeBridge
from scanmaster_app.speech_chunking import ChunkGranularity, split_into_chunks


class Speaker(Protocol):
    """The minimal interface `read_all`/`read_from_cursor` need from a TTS
    engine - `Sapi5Voice` already satisfies this; the neural engines
    (Kokoro/Piper/Supertonic, ported later) will too."""

    def speak_blocking(self, text: str) -> None: ...


class StyleOverride(NamedTuple):
    """A per-paragraph-style voice/rate override - real port of
    `StyledTextBlock`'s own `VoiceOverride`/`SapiRate` fields (the only
    two fields `MainWindow.xaml.cs`'s own `BuildStyledBlocksNative`
    actually reads from an `ElementSpeechStyle` when building a block -
    `Pitch` is tracked in the C# original's own DB schema and dialog but
    never included in a `StyledTextBlock` either, confirmed by reading
    that method directly - globally inert there too, not narrowed here.
    `Pan`/effects overrides are also real in the C# original but need
    the device-redirected audio pipeline (`sapi5_output.py`) Read All
    doesn't use yet - same already-established, flagged scope boundary
    as the plain Output Device/Pan settings, not a new one for this
    slice.

    `None` on either field means "use the paragraph's own default
    voice/rate", matching `BuildStyledBlocksNative`'s own real sentinel
    behavior exactly (`elemStyle.Rate != 0 ? elemStyle.Rate : null` -
    0 means "no override", not "set the rate to 0")."""

    voice_id: Optional[str]
    rate: Optional[int]


def read_all(
    bridge: LibreOfficeBridge,
    speaker: Speaker,
    should_stop: Optional[Callable[[], bool]] = None,
    granularity: ChunkGranularity = ChunkGranularity.SENTENCE,
    style_resolver: Optional[Callable[[str], Optional[StyleOverride]]] = None,
    default_voice_id: Optional[str] = None,
    default_rate: Optional[int] = None,
) -> int:
    """Reads from the current cursor position to the end of the document,
    advancing one paragraph at a time. Returns the number of paragraphs
    actually spoken (empty paragraphs are skipped, matching how a real
    reading experience should behave - no dead air for blank lines).

    Each paragraph's text is itself split into chunks per `granularity`
    (`speech_chunking.split_into_chunks` - a direct port of the C#
    original's own `SpeechEngines.SplitIntoChunks`) and spoken chunk by
    chunk, matching the C# original's own real per-chunk pacing instead
    of always speaking one whole paragraph per `speak_blocking` call -
    real for Character/Word (near-instant per-unit feedback) and Line
    (mid-paragraph line breaks), a no-op for Sentence/Paragraph/Page/
    Section granularities finer or equal to "the paragraph as a whole"
    relative to this loop's own per-paragraph advancement (those already
    only ever produce one chunk per paragraph in practice, since a
    paragraph's own text rarely spans a page/section break).

    Real interruption detection (see the plan's own design): since
    ScanMaster's own loop is the only thing that should be moving the
    cursor during playback, a paragraph's text changing out from under it
    while speaking was busy (real wall-clock time, during which the user
    could click or arrow-key elsewhere in Writer) means the user
    interrupted - stop rather than blindly advancing from a now-stale
    position. Deliberately a text comparison, not an expensive per-
    paragraph position computation (walking the whole paragraph
    enumeration to get a comparable index would be its own real O(n) cost
    per paragraph, unverified and not worth guessing about) - a false
    positive here (two adjacent identical-text paragraphs) just stops
    Read-All slightly early, a safe failure mode, not a dangerous one.
    should_stop is also checked BETWEEN chunks within one paragraph, not
    just between paragraphs, for real, more responsive stopping at finer
    granularities - but never mid-utterance (the speaker's underlying
    engine, e.g. a SAPI5 COM object, is typically created on this same
    worker thread and isn't safe to reach into from another thread to
    interrupt a blocking speak_blocking call already in progress).

    `style_resolver`, if given, is called with each paragraph's real
    style name (`cursor["para_style_name"]`) and may return a
    `StyleOverride` to speak that paragraph with a different voice/rate
    - real port of `BuildStyledBlocksNative`'s own per-paragraph-style
    lookup (`PreferencesDb.GetElementSpeechStyle`), adapted to this
    port's own per-paragraph reading loop rather than C#'s whole-
    document offset-block design. The override is only re-applied to
    `speaker` (via `set_voice_by_id`/`set_rate`, guarded by `hasattr`
    since not every engine supports them - matches this port's own
    established SAPI5-only scope for Rate/Volume/Pause/Resume) when it
    actually CHANGES between consecutive paragraphs, not on every
    paragraph, to avoid redundant COM calls. `default_voice_id`/
    `default_rate` are what a paragraph with no override (or no
    `style_resolver` at all) should use - the caller's own already-known
    defaults, not something this function tries to read back from
    `speaker` itself (no such getter exists on the `Speaker` protocol).
    """
    should_stop = should_stop or (lambda: False)
    spoken = 0
    applied_override: Optional[StyleOverride] = None
    while True:
        if should_stop():
            break

        cursor = bridge.get_cursor()
        expected_text = cursor["paragraph_text"]

        if expected_text.strip():
            override = style_resolver(cursor.get("para_style_name", "")) if style_resolver else None
            if override != applied_override:
                _apply_style_override(speaker, override, default_voice_id, default_rate)
                applied_override = override

            interrupted = False
            for chunk in split_into_chunks(expected_text, granularity):
                if should_stop():
                    interrupted = True
                    break
                speaker.speak_blocking(chunk)
            spoken += 1

            if interrupted:
                break

            after = bridge.get_cursor()
            if after["paragraph_text"] != expected_text:
                # The user moved the cursor themselves while this
                # paragraph was being spoken - stop, don't advance from a
                # position that's no longer where they are.
                break

        if not bridge.move_paragraph(1):
            break  # reached the end of the document

    return spoken


def _apply_style_override(
    speaker: Speaker,
    override: Optional[StyleOverride],
    default_voice_id: Optional[str],
    default_rate: Optional[int],
) -> None:
    voice_id = (override.voice_id if override else None) or default_voice_id
    rate = (override.rate if override and override.rate is not None else None)
    if rate is None:
        rate = default_rate

    if voice_id and hasattr(speaker, "set_voice_by_id"):
        try:
            speaker.set_voice_by_id(voice_id)
        except ValueError:
            pass  # a stale/uninstalled voice must never break Read All
    if rate is not None and hasattr(speaker, "set_rate"):
        speaker.set_rate(rate)


def read_from_cursor(
    bridge: LibreOfficeBridge,
    speaker: Speaker,
    should_stop: Optional[Callable[[], bool]] = None,
    granularity: ChunkGranularity = ChunkGranularity.SENTENCE,
    style_resolver: Optional[Callable[[str], Optional[StyleOverride]]] = None,
    default_voice_id: Optional[str] = None,
    default_rate: Optional[int] = None,
) -> int:
    """Same as `read_all` - reading always starts from wherever the
    cursor currently is, so this is the same operation under a name that
    matches the user-facing "Read from here" feature. Kept as a separate,
    named entry point rather than just documenting `read_all` twice,
    since a future phase may give them genuinely different behavior
    (e.g. `read_all` rewinding to the document start first)."""
    return read_all(bridge, speaker, should_stop, granularity, style_resolver, default_voice_id, default_rate)
