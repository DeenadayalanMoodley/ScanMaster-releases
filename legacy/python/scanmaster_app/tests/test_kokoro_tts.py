from pathlib import Path

import pytest

_MODEL_DIR = Path(r"D:\Projects\ScanMaster\rust\scratch_regression\kokoro")
_MODEL_PATH = _MODEL_DIR / "kokoro-v1.0.onnx"
_VOICES_PATH = _MODEL_DIR / "voices-v1.0.bin"

pytestmark = pytest.mark.skipif(
    not (_MODEL_PATH.is_file() and _VOICES_PATH.is_file()),
    reason="no local Kokoro model assets available in this checkout (rust/scratch_regression/kokoro)",
)


def test_list_voices_returns_real_voice_names():
    from scanmaster_app.kokoro_tts import KokoroVoice

    voice = KokoroVoice(_MODEL_PATH, _VOICES_PATH)
    names = voice.list_voices()
    assert len(names) > 0
    assert "af_heart" in names


def test_speak_blocking_runs_real_inference_and_playback_without_raising():
    from scanmaster_app.kokoro_tts import KokoroVoice

    voice = KokoroVoice(_MODEL_PATH, _VOICES_PATH)
    # Real ONNX inference + real sounddevice playback - must complete
    # without raising. Audible confirmation is a separate, manual
    # live-verification step, not something a unit test can assert on.
    voice.speak_blocking("Testing.")
