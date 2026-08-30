from pathlib import Path

import pymupdf
import pytest

from scanmaster_app import ocr_tesseract

# Real bundled tesseract from a prior Rust/C# build in this repo - the
# same binary those versions already ship. Skips (not fails) if this
# particular checkout doesn't have a dist/ build yet, rather than forcing
# every contributor to have one just to run the test suite.
_REPO_ROOT = Path(__file__).resolve().parents[3]
_HOME = _REPO_ROOT / "dist" / "ScanMaster-rust"

pytestmark = pytest.mark.skipif(
    not (_HOME / "tools" / "tesseract" / "tesseract.exe").is_file(),
    reason="no bundled dist/ScanMaster-rust/tools/tesseract build available in this checkout",
)


def _render_text_to_png(text: str) -> bytes:
    """Builds a real PNG image containing rendered text, via PyMuPDF - a
    real, non-synthetic OCR input, without adding a new dependency
    (Pillow) just for test image generation."""
    doc = pymupdf.open()
    page = doc.new_page(width=600, height=200)
    page.insert_text((20, 100), text, fontsize=24)
    pix = page.get_pixmap(dpi=200)
    png_bytes = pix.tobytes("png")
    doc.close()
    return png_bytes


def test_is_available_finds_the_real_bundled_binary():
    assert ocr_tesseract.is_available(_HOME)


def test_recognize_reads_real_text_from_a_real_rendered_image():
    png = _render_text_to_png("Hello ScanMaster")
    result = ocr_tesseract.recognize(png, "en", _HOME)
    assert "Hello" in result.text
    assert "ScanMaster" in result.text
    assert len(result.words) >= 2
    for word in result.words:
        assert 0.0 <= word.confidence <= 1.0


def test_recognize_raises_a_clear_error_when_tesseract_is_not_found(tmp_path):
    with pytest.raises(RuntimeError, match="not installed or bundled"):
        ocr_tesseract.recognize(b"not a real image", "en", tmp_path)


@pytest.mark.parametrize(
    "bcp47,expected",
    [
        ("en", "eng"), ("en-US", "eng"), ("EN-GB", "eng"),
        ("fr", "fra"), ("de", "deu"), ("zh-TW", "chi_tra"), ("zh", "chi_sim"),
        ("xx-yy", "eng"),  # unknown -> fallback to English, matching the Rust/C# original
    ],
)
def test_map_language_matches_the_rust_csharp_bcp47_table(bcp47, expected):
    assert ocr_tesseract._map_language(bcp47) == expected
