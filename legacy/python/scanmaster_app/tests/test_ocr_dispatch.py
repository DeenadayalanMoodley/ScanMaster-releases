import pytest

from scanmaster_app import ocr_dispatch


def test_recognize_raises_a_clear_error_for_an_unavailable_engine():
    with pytest.raises(ocr_dispatch.OcrEngineUnavailableError, match="not yet available"):
        ocr_dispatch.recognize("mistral-ocr", b"fake-image-bytes", "en")


def test_bcp47_to_paddle_language_map_has_no_paddle_own_keys_as_values_missing():
    # Sanity check on the map's own shape - every mapped value must be a
    # real PaddleOCR language key, not a typo that would silently 404.
    from scanmaster_app.ocr_paddle import KNOWN_LANGUAGES

    known = {code for code, _ in KNOWN_LANGUAGES}
    for bcp47, paddle_key in ocr_dispatch.BCP47_TO_PADDLE_LANGUAGE.items():
        assert paddle_key in known, f"{bcp47!r} maps to unknown PaddleOCR language {paddle_key!r}"
