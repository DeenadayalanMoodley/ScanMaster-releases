"""PDF import - Python port of the text-extraction half of
`rust/scanmaster-core/src/pdf.rs` (itself a port of
`ScanMaster.Core/Import/PdfImporter.cs`).

Real, deliberate architecture change from the Rust port: uses PyMuPDF
(`pymupdf`, the MuPDF C library's Python binding) instead of the Rust
version's split between `pdf-extract` (text) and `lopdf` (metadata) -
PyMuPDF handles both through one mature, actively-maintained library,
and (a later phase) can also do page-to-image rendering for OCR through
the SAME library, unlike the Rust version's separate WinRT rendering
path. This is a genuine simplification, not just a like-for-like port.

Scope note: this module currently covers TEXT extraction only (born-
digital PDFs) - OCR for scanned/image-only pages, the "Auto" mixed-mode
page classification wiring, and AI proofreading are separate, later
slices of Phase 4, not yet ported. `page_has_text`/`check_text_pages`
below (needed by the eventual Auto-mode dispatch) ARE already ported,
since they're pure classification logic with no OCR dependency.
"""

from __future__ import annotations

from typing import List, Tuple

import pymupdf

from scanmaster_core.dom import Block, BlockType, Document, DocumentMetadata, Page, Run
from scanmaster_core.dom import strip_control_chars


def extract_pages_text(data: bytes) -> List[str]:
    """Real extraction entry point exposed for callers that need each
    page's raw text individually rather than a fully-built `Document` -
    specifically the eventual PDF Import "Auto" mode, which needs to know
    PER PAGE whether it has a real text layer so only genuinely scanned
    pages go through OCR (see `page_has_text`).

    Real bug guarded against here (ported finding, live-reproduced in the
    Rust version with a real 2013-era converted ebook PDF): third-party
    PDF parsers have a real, documented history of raising on unusual
    xref tables/corrupt object streams that a hand-picked test PDF would
    never hit - caught here and turned into a clear `ValueError` rather
    than letting a raw parser exception (or, in principle, a native-level
    crash inside the C library) propagate uncaught.
    """
    try:
        with pymupdf.open(stream=data, filetype="pdf") as doc:
            return [page.get_text() for page in doc]
    except Exception as e:  # noqa: BLE001 - third-party parser, any failure shape possible
        raise ValueError(
            "PDF text extraction failed (the PDF's internal structure could not be parsed safely) "
            "- try a different import method, such as OCR."
        ) from e


def page_has_text(text: str) -> bool:
    """Real, shared "does this page have a genuine text layer" threshold:
    >=20 non-whitespace characters, matching the Rust/C# original's own
    threshold exactly."""
    return sum(1 for c in text if not c.isspace()) >= 20


def page_text_to_blocks(text: str) -> List[Block]:
    """Real, shared "one Block per non-blank line" conversion - matches
    the Rust/C# original: coarser than true paragraph-gap detection (each
    line becomes its own paragraph), a real, deliberate simplification
    documented in the Rust port, not a hidden gap."""
    blocks = [_make_paragraph(line.strip()) for line in text.splitlines() if line.strip()]
    if not blocks:
        blocks = [_make_paragraph("")]
    return blocks


def _make_paragraph(text: str) -> Block:
    return Block(
        block_kind=BlockType.PARAGRAPH,
        style="Normal",
        runs=[Run(text=strip_control_chars(text))],
    )


def check_text_pages(data: bytes) -> Tuple[int, int]:
    """Counts total pages vs. pages with a real text layer - for the
    eventual PDF Import dialog's "Found N page(s): X with extractable
    text, Y image-only (scanned)" info line and for auto-detecting
    whether OCR is needed."""
    try:
        pages_text = extract_pages_text(data)
    except ValueError:
        return (0, 0)
    total = len(pages_text)
    text_pages = sum(1 for t in pages_text if page_has_text(t))
    return (total, text_pages)


def _read_metadata(data: bytes, fallback_title: str) -> Tuple[str, str]:
    try:
        with pymupdf.open(stream=data, filetype="pdf") as doc:
            meta = doc.metadata or {}
    except Exception:  # noqa: BLE001 - metadata is best-effort, never fatal
        return (fallback_title, "")

    title = (meta.get("title") or "").strip() or fallback_title
    author = (meta.get("author") or "").strip()
    return (title, author)


def import_pdf(data: bytes, fallback_title: str) -> Document:
    pages_text = extract_pages_text(data)
    title, author = _read_metadata(data, fallback_title)

    total = len(pages_text)
    pages: List[Page] = []
    for i, text in enumerate(pages_text):
        blocks = page_text_to_blocks(text)
        if i + 1 < total:
            blocks.append(Block(block_kind=BlockType.BREAK, break_type="page"))
        pages.append(Page(number=i + 1, blocks=blocks))

    if not pages:
        pages.append(Page(number=1, blocks=[_make_paragraph("")]))

    return Document(metadata=DocumentMetadata(title=title, author=author), pages=pages)
