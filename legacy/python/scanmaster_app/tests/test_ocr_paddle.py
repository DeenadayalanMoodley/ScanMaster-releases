import pymupdf
import pytest

from scanmaster_app import ocr_paddle

pytestmark = pytest.mark.skipif(
    not ocr_paddle.is_installed("en"),
    reason="no locally cached PP-OCRv5 English models in this checkout's %LOCALAPPDATA%\\ScanMaster\\models\\paddle",
)


def _render_text_to_png(text: str, fontfile=None) -> bytes:
    doc = pymupdf.open()
    page = doc.new_page(width=600, height=200)
    if fontfile:
        page.insert_text((20, 100), text, fontsize=24, fontfile=fontfile, fontname="F0")
    else:
        page.insert_text((20, 100), text, fontsize=24)
    pix = page.get_pixmap(dpi=200)
    png_bytes = pix.tobytes("png")
    doc.close()
    return png_bytes


def test_is_available_is_always_true():
    assert ocr_paddle.is_available() is True


def test_is_installed_reports_the_real_cached_models():
    assert ocr_paddle.is_installed("en")


def test_is_installed_is_false_for_an_unsupported_language():
    assert not ocr_paddle.is_installed("chinese")


def test_recognize_reads_real_text_from_a_real_rendered_image():
    png = _render_text_to_png("Hello ScanMaster")
    result = ocr_paddle.recognize(png, "en")
    assert "Hello" in result.text
    assert "ScanMaster" in result.text
    assert len(result.words) >= 1
    for word in result.words:
        assert 0.0 <= word.confidence <= 1.0
        assert isinstance(word.bounds[0], float)


def test_recognize_raises_a_clear_error_for_an_unsupported_language():
    png = _render_text_to_png("test")
    with pytest.raises(ocr_paddle.UnsupportedLanguageError, match="not wired up yet"):
        ocr_paddle.recognize(png, "chinese")


@pytest.mark.skipif(
    not ocr_paddle.is_installed("arabic"),
    reason="no locally cached PP-OCRv5 Arabic models in this checkout",
)
def test_recognize_reverses_rtl_text_to_logical_reading_order(monkeypatch):
    """Real, live-confirmed finding matching ocr_paddle.rs's own
    documented one exactly: PP-OCR's recognition model reads a cropped
    line's pixels strictly left to right, with no notion of script
    direction, so raw Arabic output comes back character-reversed
    relative to logical reading order. Tested deterministically against
    the real reversal logic (via a fake RapidOCR engine returning a
    known raw string) rather than against real OCR accuracy on a
    synthetically-rendered, unshaped Arabic test image, which the
    earlier live spike for this port found to be too unreliable a
    signal on its own (font shaping, not the reversal logic, was the
    variable there)."""
    import rapidocr

    class _FakeResult:
        txts = ("XYZ",)
        scores = (0.99,)
        boxes = [[(0.0, 0.0), (10.0, 0.0), (10.0, 5.0), (0.0, 5.0)]]

    class _FakeEngine:
        def __init__(self, params=None):
            pass

        def __call__(self, image_bytes):
            return _FakeResult()

    monkeypatch.setattr(rapidocr, "RapidOCR", _FakeEngine)

    result = ocr_paddle.recognize(b"fake-image-bytes", "arabic")
    assert result.words[0].text == "ZYX"  # reversed
    assert result.text == "ZYX"


def test_recognize_does_not_reverse_non_rtl_languages(monkeypatch):
    import rapidocr

    class _FakeResult:
        txts = ("Hello",)
        scores = (0.99,)
        boxes = [[(0.0, 0.0), (10.0, 0.0), (10.0, 5.0), (0.0, 5.0)]]

    class _FakeEngine:
        def __init__(self, params=None):
            pass

        def __call__(self, image_bytes):
            return _FakeResult()

    monkeypatch.setattr(rapidocr, "RapidOCR", _FakeEngine)

    result = ocr_paddle.recognize(b"fake-image-bytes", "en")
    assert result.words[0].text == "Hello"  # not reversed
