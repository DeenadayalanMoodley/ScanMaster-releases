"""PDF "Auto" mixed-mode import - classifies each page as real-text or
scanned, extracting text directly for the former and running OCR (via
`ocr_tesseract`) only on the latter. Python port of the mixed-mode
dispatch built in the Rust version (`pdf_render.rs`'s
`render_and_ocr_mixed` + `dialogs/pdf_import.rs`'s `classify_for_auto`),
which itself was a real, user-reported fix: Auto used to collapse a
whole document to either pure-text or full-document OCR the moment even
one page needed OCR, running unnecessary (slow) recognition on every
already-has-text page.

Real, genuine simplification enabled by this port's architecture: PyMuPDF
renders pages to images directly (`page.get_pixmap`), unlike the Rust
version's separate WinRT-based rendering path (`pdf_render.rs`) - one
library handles extraction, classification, AND rendering.
"""

from __future__ import annotations

from pathlib import Path
from typing import List

import pymupdf

from scanmaster_app import ocr_tesseract
from scanmaster_core.dom import Block, BlockType, Document, DocumentMetadata, Page
from scanmaster_core.pdf import make_paragraph, read_metadata, page_has_text, page_text_to_blocks

DEFAULT_OCR_DPI = 300


def import_pdf_auto(data: bytes, fallback_title: str, home: Path, lang: str = "en", dpi: int = DEFAULT_OCR_DPI) -> Document:
    """Real per-page mixed classification: a page with a genuine text
    layer (`page_has_text`) is extracted directly, with no rendering or
    OCR at all - only genuinely scanned/image-only pages get rendered and
    OCR'd. For a real, mostly-text document with a handful of scanned
    pages, this is the difference between seconds and minutes."""
    with pymupdf.open(stream=data, filetype="pdf") as pdf_doc:
        total = pdf_doc.page_count
        pages: List[Page] = []
        for i, page in enumerate(pdf_doc):
            text = page.get_text()
            if page_has_text(text):
                blocks = page_text_to_blocks(text)
            else:
                pix = page.get_pixmap(dpi=dpi)
                png_bytes = pix.tobytes("png")
                ocr_result = ocr_tesseract.recognize(png_bytes, lang, home)
                blocks = page_text_to_blocks(ocr_result.text)

            if i + 1 < total:
                blocks.append(Block(block_kind=BlockType.BREAK, break_type="page"))
            pages.append(Page(number=i + 1, blocks=blocks))

    title, author = read_metadata(data, fallback_title)

    if not pages:
        pages.append(Page(number=1, blocks=[make_paragraph("")]))

    return Document(metadata=DocumentMetadata(title=title, author=author), pages=pages)
