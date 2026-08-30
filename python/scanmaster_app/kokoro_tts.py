"""Kokoro neural TTS engine - Python port of `kokoro_inference.rs`
(itself the Rust rewrite's own from-scratch phonemizer + ONNX wiring,
built because no mature Rust Kokoro bindings existed).

**Real, major simplification enabled by this port's language**: Kokoro
is originally a Python project - the real, actively-maintained
`kokoro-onnx` PyPI package already bundles ONNX inference AND the
text-to-phoneme pipeline (via `misaki`) as one working unit. No custom
phonemizer port needed here at all, unlike the Rust version's own
"from-scratch C# port of misaki's English phonemizer" (per this
project's own history) - a genuine example of a rewrite in a different
language being a real simplification, not just a like-for-like port.

Audio playback uses `sounddevice` (PortAudio bindings) rather than a
hand-rolled WASAPI wrapper (`wasapi_output.rs` in the Rust version) -
`sounddevice.play`/`.wait()` gives the same blocking-playback contract
`speak_blocking` needs with far less code.
"""

from __future__ import annotations

from pathlib import Path
from typing import List

import sounddevice as sd
from kokoro_onnx import Kokoro


class KokoroVoice:
    def __init__(self, model_path: Path, voices_path: Path, voice: str = "af_heart", speed: float = 1.0, lang: str = "en-us"):
        self._kokoro = Kokoro(str(model_path), str(voices_path))
        self.voice = voice
        self.speed = speed
        self.lang = lang

    def list_voices(self) -> List[str]:
        """Real voice names from the loaded voices file - e.g. `af_heart`
        (American Female), `bm_george` (British Male) - Kokoro's own
        naming convention, not a BCP-47/gender-attribute pair like SAPI5's
        `VoiceInfo`."""
        return list(self._kokoro.get_voices())

    def speak_blocking(self, text: str) -> None:
        """Synthesizes `text` and plays it, blocking until playback
        finishes - the same contract `Sapi5Voice.speak_blocking` has, so
        `read_aloud.read_all` can use either engine interchangeably."""
        samples, sample_rate = self._kokoro.create(text, voice=self.voice, speed=self.speed, lang=self.lang)
        sd.play(samples, sample_rate)
        sd.wait()

    def stop(self) -> None:
        sd.stop()
