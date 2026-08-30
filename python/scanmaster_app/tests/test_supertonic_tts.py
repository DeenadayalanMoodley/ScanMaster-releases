from pathlib import Path

import pytest

_MODEL_DIR = Path(r"D:\Projects\ScanMaster\dist\ScanMaster\app\speech\supertonic")

pytestmark = pytest.mark.skipif(
    not (_MODEL_DIR / "onnx" / "tts.json").is_file(),
    reason="no local Supertonic model assets available in this checkout (dist/ScanMaster/app/speech/supertonic)",
)


def test_speak_blocking_runs_real_inference_and_playback_without_raising():
    from scanmaster_app.supertonic_tts import SupertonicVoice

    voice = SupertonicVoice(_MODEL_DIR)
    # Real ONNX inference, fully offline via a local model_dir (no
    # HuggingFace Hub access needed - blocked on this project's own
    # network anyway), + real sounddevice playback.
    voice.speak_blocking("Testing.")
