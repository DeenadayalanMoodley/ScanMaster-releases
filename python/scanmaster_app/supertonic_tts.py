"""Supertonic neural TTS engine - Python port of the Rust version's
`supertonic.rs`/`supertonic_inference.rs` (a from-scratch ONNX pipeline
built because Supertonic had no Python OR Rust bindings at the time).

**Real simplification, confirmed live**: the real, actively-maintained
`supertonic` PyPI package now wraps the entire pipeline (unicode
processing, duration prediction, vector estimation, vocoding) as one
`TTS` class - no separate native ONNX Runtime DLLs to bundle, unlike the
Rust version's `supertonic/native/onnxruntime*.dll`.

**Fully offline, confirmed live**: `TTS(model_dir=..., auto_download=False)`
loads entirely from local files - the SAME onnx/voice_styles layout the
Rust version already bundles at `dist/ScanMaster/app/speech/supertonic`
(`onnx/*.onnx` + `onnx/tts.json` + `voice_styles/*.json`) - so this
avoids the package's default HuggingFace Hub download entirely, which
matters on this project (huggingface.co is blocked on the user's own
network, per this project's own prior history with Kokoro)."""

from __future__ import annotations

import sounddevice as sd
from supertonic import TTS


class SupertonicVoice:
    def __init__(self, model_dir, voice_style: str = "F1", speed: float = 1.05):
        self._tts = TTS(model_dir=str(model_dir), auto_download=False)
        self._style = self._tts.get_voice_style(voice_style)
        self.speed = speed

    def speak_blocking(self, text: str) -> None:
        wav, _duration = self._tts.synthesize(text, voice_style=self._style, speed=self.speed)
        # wav has shape (1, samples) - sounddevice wants (samples,) or
        # (samples, channels), so drop the leading mono-channel axis.
        sd.play(wav[0], self._tts.sample_rate)
        sd.wait()

    def stop(self) -> None:
        sd.stop()
