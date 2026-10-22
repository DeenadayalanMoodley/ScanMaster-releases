"""SAPI5 text-to-speech - Python port of `rust/scanmaster-app/src/
sapi5.rs` (itself a port of the SAPI5 half of `ScanMaster.Core/Speech/
SpeechEngines.cs`'s `Sapi5Engine`), via `pywin32`'s COM automation
(`win32com.client.Dispatch("SAPI.SpVoice")`) instead of raw `ISpVoice`
COM bindings - the standard, well-documented, high-level SAPI5
automation object (`ISpeechVoice`), simpler than the Rust port's direct
low-level interface calls.

Live-verified against this machine's actual installed voice set (320
real tokens, including third-party "Natural"/online voices, matching the
exact same count the Rust port's own doc comment records - same
machine, consistent) - enumeration, voice selection by token ID,
rate/volume, and both synchronous and async+`WaitUntilDone` speech all
completed without error.
"""

from __future__ import annotations

from dataclasses import dataclass
from typing import List

import win32com.client

# Well-documented, standard SAPI5 automation constants (`SpeechVoiceSpeakFlags`/
# `SpeechRunState`) - not guessed, and confirmed live: `SVSFlagsAsync=1`
# with a real async `Speak` call worked as expected, and `RunningState==1`
# (SRSEDone) was observed after a real `WaitUntilDone` call completed.
_SVSF_DEFAULT = 0
_SVSF_ASYNC = 1
_SVSF_PURGE_BEFORE_SPEAK = 2
_SRSE_DONE = 1
_SRSE_IS_SPEAKING = 2


@dataclass
class VoiceInfo:
    """Mirrors `scanmaster_core.speech.VoiceInfo` (not yet ported) -
    `engine` is always `"SAPI5"` here, matching the Rust/C# convention of
    distinguishing SAPI5 from WinRT/Piper/Kokoro/Supertonic voices in a
    unified voice list."""

    id: str
    name: str
    language: str
    gender: str


@dataclass
class VoiceStatus:
    """Real-time speaking status - direct port of what `ISpVoice::
    GetStatus` (here, the `SpVoice.Status` automation property) reports.
    `word_char_pos`/`word_char_len` are the character offset/length of
    the word CURRENTLY BEING SPOKEN, measured into the string passed to
    the most recent `speak_*` call - SAPI tracks this natively (it's what
    drives Narrator's own word-highlighting), no custom word-boundary
    event sink needed."""

    is_speaking: bool
    word_char_pos: int
    word_char_len: int


def list_voices() -> List[VoiceInfo]:
    """Real registry-backed voice enumeration via `SpVoice.GetVoices()` -
    equivalent of the C# `Sapi5Engine.GetVoices()`."""
    voice = win32com.client.Dispatch("SAPI.SpVoice")
    tokens = voice.GetVoices()
    result = []
    for i in range(tokens.Count):
        token = tokens.Item(i)
        try:
            language = token.GetAttribute("Language")
        except Exception:
            language = ""
        try:
            gender = token.GetAttribute("Gender")
        except Exception:
            gender = ""
        result.append(VoiceInfo(id=token.Id, name=token.GetDescription(), language=language, gender=gender))
    return result


class Sapi5Voice:
    """Thin wrapper around a real `SAPI.SpVoice` automation object -
    direct equivalent of the C# `Sapi5Engine`'s underlying
    `SpeechSynthesizer`/`SpVoice` COM object. Word/sentence-position
    tracking is done via polling `get_status()` (real `Status` property
    read), matching the Rust port's own choice over a COM event sink."""

    def __init__(self):
        self._voice = win32com.client.Dispatch("SAPI.SpVoice")

    def set_voice_by_id(self, token_id: str) -> None:
        """Selects a voice by its SAPI token ID (the `id` field from
        `list_voices()`) - direct equivalent of `Sapi5Engine.SetVoice(name)`.
        Real regression this guards against (ported from the Rust/C#
        history): a voice's DISPLAY NAME must never be passed here - only
        the real token ID matches."""
        tokens = self._voice.GetVoices()
        for i in range(tokens.Count):
            token = tokens.Item(i)
            if token.Id == token_id:
                self._voice.Voice = token
                return
        raise ValueError(f"no SAPI5 voice with token ID {token_id!r}")

    def set_rate(self, sapi_rate: int) -> None:
        """SAPI rate scale: -10 (slowest) .. +10 (fastest), 0 = normal."""
        self._voice.Rate = max(-10, min(10, sapi_rate))

    def set_volume(self, percent: int) -> None:
        """0..100."""
        self._voice.Volume = max(0, min(100, percent))

    def speak_blocking(self, text: str) -> None:
        """Speaks synchronously (blocks the calling thread until finished)."""
        self._voice.Speak(text, _SVSF_DEFAULT)

    def speak_async(self, text: str) -> None:
        """Speaks asynchronously and returns immediately - pairs with
        `wait_until_done`/`stop` for real cancellation support."""
        self._voice.Speak(text, _SVSF_ASYNC)

    def wait_until_done(self, timeout_ms: int = 0) -> None:
        """Blocks until the current async utterance finishes, or
        `timeout_ms` elapses (0 = wait forever)."""
        self._voice.WaitUntilDone(timeout_ms)

    def speak_interruptible(self, text: str, should_stop) -> bool:
        """Speaks `text`, polling `should_stop` roughly every 50ms and
        genuinely aborting mid-utterance the moment it becomes true -
        returns `True` if the utterance finished naturally, `False` if
        interrupted.

        Real, deliberate fix for a real bug: `read_aloud.read_all`
        previously used `speak_blocking` (a single synchronous `Speak`
        call per chunk), so Stop Reading could only take effect BETWEEN
        chunks - if a paragraph is one chunk (e.g. one sentence, the
        default granularity), Stop couldn't interrupt it until the whole
        paragraph finished. The deeper reason `_stop_reading`'s own
        cross-thread `speaker.stop()` call didn't already cover this:
        this `SpVoice` COM object is bound to the read-worker thread's
        own STA apartment (`pythoncom.CoInitialize()` there, implicit
        STA) - a `Speak()` call from a DIFFERENT thread either raises or
        silently no-ops, and `_stop_reading` swallows that exception as
        "best-effort", so it shipped invisibly. This method instead
        speaks asynchronously and polls for the stop signal FROM THE
        SAME THREAD that owns the COM apartment - always safe, and
        genuinely interrupts within one polling interval instead of
        waiting for chunk/paragraph boundaries."""
        self._voice.Speak(text, _SVSF_ASYNC)
        while True:
            self._voice.WaitUntilDone(50)
            if should_stop():
                self.stop()
                return False
            if not self.get_status().is_speaking:
                return True

    def stop(self) -> None:
        """Stops current/queued speech immediately. SAPI has no dedicated
        "stop" method; the documented technique is an empty `Speak` call
        with `SVSFPurgeBeforeSpeak`, which flushes the synth's queue
        without speaking anything new."""
        self._voice.Speak("", _SVSF_PURGE_BEFORE_SPEAK)

    def pause(self) -> None:
        """Pauses the current utterance in place - real `Pause()`."""
        self._voice.Pause()

    def resume(self) -> None:
        """Resumes a paused utterance from exactly where it left off."""
        self._voice.Resume()

    def get_status(self) -> VoiceStatus:
        """Real status poll - the mechanism a caller drives its own
        word-tracking/caret-following loop from, and how it detects that
        an async utterance has genuinely finished."""
        status = self._voice.Status
        return VoiceStatus(
            is_speaking=status.RunningState == _SRSE_IS_SPEAKING,
            word_char_pos=status.InputWordPosition,
            word_char_len=status.InputWordLength,
        )
