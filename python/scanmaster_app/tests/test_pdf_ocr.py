from pathlib import Path

import pymupdf
import pytest

from scanmaster_app.pdf_ocr import import_pdf_auto
from scanmaster_core.dom import BlockType

_REPO_ROOT = Path(__file__).resolve().parents[3]
_HOME = _REPO_ROOT / "dist" / "ScanMaster-rust"

pytestmark = pytest.mark.skipif(
    not (_HOME / "tools" / "tesseract" / "tesseract.exe").is_file(),
    reason="no bundled dist/ScanMaster-rust/tools/tesseract build available in this checkout",
)


def _make_mixed_pdf() -> bytes:
    """A real 2-page PDF: page 1 has a genuine text layer (born-digital),
    page 2 has ONLY a rendered image of text (no text layer at all) -
    simulates a real mixed scanned/text document."""
    doc = pymupdf.open()

    text_page = doc.new_page(width=600, height=200)
    text_page.insert_text((20, 100), "This is real extractable text content, not an image.", fontsize=14)

    # Build the "scanned" page's image content in a SEPARATE, throwaway
    # document (so it has no text layer at all), then embed that render
    # as a pure image on the real page - genuinely no extractable text.
    render_doc = pymupdf.open()
    render_page = render_doc.new_page(width=600, height=200)
    render_page.insert_text((20, 100), "Scanned page content via OCR only", fontsize=14)
    pix = render_page.get_pixmap(dpi=150)
    img_bytes = pix.tobytes("png")
    render_doc.close()

    scanned_page = doc.new_page(width=600, height=200)
    scanned_page.insert_image(scanned_page.rect, stream=img_bytes)

    data = doc.tobytes()
    doc.close()
    return data


def test_import_pdf_auto_extracts_text_page_directly_and_ocrs_scanned_page():
    data = _make_mixed_pdf()
    document = import_pdf_auto(data, "fallback", _HOME, lang="en")

    assert len(document.pages) == 2

    page1_text = " ".join(r.text for b in document.pages[0].blocks for r in b.runs)
    assert "real extractable text content" in page1_text

    page2_text = " ".join(r.text for b in document.pages[1].blocks for r in b.runs)
    assert "Scanned" in page2_text or "scanned" in page2_text.lower()
    assert "OCR" in page2_text or "ocr" in page2_text.lower()

    # Page break inserted between pages, not after the last one.
    assert document.pages[0].blocks[-1].block_kind == BlockType.BREAK
    assert document.pages[1].blocks[-1].block_kind != BlockType.BREAK
