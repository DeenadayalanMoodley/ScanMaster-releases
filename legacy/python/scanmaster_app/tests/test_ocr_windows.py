import pymupdf
import pytest

from scanmaster_app import ocr_windows

pytestmark = pytest.mark.skipif(not ocr_windows.is_available(), reason="Windows OCR language pack not available on this machine")


def _render_text_to_png(text: str) -> bytes:
    """Builds a real PNG image containing rendered text, via PyMuPDF - a
    real, non-synthetic OCR input, matching ocr_tesseract's own test
    pattern."""
    doc = pymupdf.open()
    page = doc.new_page(width=600, height=200)
    page.insert_text((20, 100), text, fontsize=24)
    pix = page.get_pixmap(dpi=200)
    png_bytes = pix.tobytes("png")
    doc.close()
    return png_bytes


def test_is_available_reports_a_real_installed_language_pack():
    assert ocr_windows.is_available("en")


def test_recognize_reads_real_text_from_a_real_rendered_image():
    png = _render_text_to_png("Hello ScanMaster")
    result = ocr_windows.recognize(png, "en")
    assert "Hello" in result.text
    assert "ScanMaster" in result.text
    assert len(result.words) >= 2
    for word in result.words:
        assert word.confidence == 1.0  # WinRT's OcrWord has no real confidence value at all
        assert word.bounds[2] > 0 and word.bounds[3] > 0  # real, non-zero width/height


def test_recognize_returns_empty_result_for_a_blank_image():
    doc = pymupdf.open()
    page = doc.new_page(width=200, height=100)
    png = page.get_pixmap(dpi=150).tobytes("png")
    doc.close()

    result = ocr_windows.recognize(png, "en")
    assert result.text == ""
    assert result.words == []


def test_recognize_raises_a_clear_error_for_data_that_is_not_a_real_image():
    with pytest.raises(RuntimeError, match="Windows OCR failed"):
        ocr_windows.recognize(b"not a real image at all", "en")


def test_recognize_falls_back_to_user_profile_languages_for_an_unknown_language():
    """Real, live-confirmed behavior matching the C#/Rust originals
    exactly (both chain `?? OcrEngine.TryCreateFromUserProfileLanguages()`
    / `.or_else(...)`): an unrecognized language string does NOT raise -
    it falls back to whatever OCR language pack the user actually has
    installed."""
    result = ocr_windows.recognize(_render_text_to_png("Hello ScanMaster"), "xx-not-a-real-language")
    assert "Hello" in result.text
