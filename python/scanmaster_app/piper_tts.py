"""Piper neural TTS engine - Python port of the Rust version's Piper
wiring (`piper.rs`, which spoke to `libpiper.dll`/`espeak-ng.dll`
directly).

**Real simplification, confirmed live**: the real, actively-maintained
`piper-tts` PyPI package (imported as `piper`) bundles its OWN
`espeak-ng-data` phoneme data directory and does its own phonemization
internally - no separate `espeak-ng.dll` to locate/bundle at all, unlike
the Rust version's dependency on a prebuilt espeak-ng MSI specifically
because `libpiper.dll` needed a build toolchain that wasn't available.
None of that applies here.

Concatenates every yielded `AudioChunk`'s float32 samples into one
buffer before playback (Piper's real API is chunk-streaming, but
`Speaker.speak_blocking`'s contract just needs one blocking call per
utterance, matching Kokoro's own wrapper)."""

from __future__ import annotations

import numpy as np
import sounddevice as sd
from piper import PiperVoice


class PiperVoiceEngine:
    def __init__(self, model_path, config_path=None):
        self._voice = PiperVoice.load(model_path, config_path=config_path)

    def speak_blocking(self, text: str) -> None:
        chunks = list(self._voice.synthesize(text))
        if not chunks:
            return
        sample_rate = chunks[0].sample_rate
        samples = np.concatenate([c.audio_float_array for c in chunks])
        sd.play(samples, sample_rate)
        sd.wait()

    def stop(self) -> None:
        sd.stop()
