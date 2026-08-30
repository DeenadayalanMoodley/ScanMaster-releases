from pathlib import Path

import pytest

_MODEL_PATH = Path(r"D:\Projects\ScanMaster\rust\scratch_regression\piper\en_US-lessac-high.onnx")

pytestmark = pytest.mark.skipif(
    not _MODEL_PATH.is_file(),
    reason="no local Piper voice model available in this checkout (rust/scratch_regression/piper)",
)


def test_speak_blocking_runs_real_inference_and_playback_without_raising():
    from scanmaster_app.piper_tts import PiperVoiceEngine

    voice = PiperVoiceEngine(_MODEL_PATH)
    # Real ONNX inference (with Piper's own bundled espeak-ng-data
    # phonemization) + real sounddevice playback - must complete without
    # raising. Audible confirmation is a separate, manual live-
    # verification step, not something a unit test can assert on.
    voice.speak_blocking("Testing.")
