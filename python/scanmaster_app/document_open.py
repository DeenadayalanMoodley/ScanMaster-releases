"""File-format detection and open-document routing - Python port of
`file_format_for`/the format-dispatch logic in `rust/scanmaster-app/src/
main.rs`'s `open_document_at_path`.

Real, deliberate change from the Rust/C# original (see the plan's
"Format-support boundary" section): formats LibreOffice Writer already
handles natively and well (DOCX/DOC/RTF/ODT/TXT/HTML) are opened DIRECTLY
in Writer via the bridge's `open_file`, with no ScanMaster-side parsing
at all - ScanMaster only keeps its own import pipeline for formats Writer
can't handle (PDF - no OCR; EPUB - no import at all; CHM - no support in
either direction) or ScanMaster's own native format (.smdx). Those still-
owned formats are wired in as their own phases land (PDF in Phase 4,
EPUB/CHM in Phase 6) - `open_document` raises a clear `NotImplementedError`
for them until then, rather than silently doing nothing.
"""

from __future__ import annotations

from enum import Enum
from pathlib import Path

from scanmaster_app.lo_bridge import LibreOfficeBridge
from scanmaster_core import pdf as pdf_import
from scanmaster_core.serde import to_camel_dict


class FileFormat(Enum):
    SMDX = "smdx"
    PLAIN_TEXT = "plain_text"
    RTF = "rtf"
    HTML = "html"
    MARKDOWN = "markdown"
    DOCX = "docx"
    EPUB = "epub"
    CHM = "chm"
    ODT = "odt"
    DOC = "doc"  # import-only, matching the Rust/C# originals
    PDF = "pdf"
    ZIP = "zip"  # self-describing container - needs its own picker logic


# Formats LibreOffice Writer opens natively - routed straight to
# `bridge.open_file`, no ScanMaster-side import code needed at all.
_WRITER_NATIVE_FORMATS = frozenset(
    {
        FileFormat.PLAIN_TEXT,
        FileFormat.RTF,
        FileFormat.HTML,
        FileFormat.DOCX,
        FileFormat.ODT,
        FileFormat.DOC,
    }
)


def file_format_for(path: Path) -> FileFormat:
    ext = path.suffix.lower().lstrip(".")
    return {
        "txt": FileFormat.PLAIN_TEXT,
        "rtf": FileFormat.RTF,
        "html": FileFormat.HTML,
        "htm": FileFormat.HTML,
        "md": FileFormat.MARKDOWN,
        "markdown": FileFormat.MARKDOWN,
        "docx": FileFormat.DOCX,
        "epub": FileFormat.EPUB,
        "chm": FileFormat.CHM,
        "odt": FileFormat.ODT,
        "doc": FileFormat.DOC,
        "pdf": FileFormat.PDF,
        "zip": FileFormat.ZIP,
    }.get(ext, FileFormat.SMDX)


def open_document(bridge: LibreOfficeBridge, path: Path) -> None:
    """Opens `path` the right way for its format - directly in Writer for
    formats it already handles natively, or via ScanMaster's own import
    pipeline for the formats it still owns (not all wired in yet - see
    this module's own doc comment)."""
    fmt = file_format_for(path)

    if fmt in _WRITER_NATIVE_FORMATS:
        bridge.open_file(path)
        return

    if fmt == FileFormat.PDF:
        # OCR for scanned/image-only pages is not yet wired in (a
        # separate, later slice of Phase 4) - this path only handles
        # born-digital (real text-layer) PDFs for now. A scanned PDF
        # will come back with page_has_text()==False for every page and
        # produce empty-paragraph pages, not an error - real, honest
        # behavior for the current scope, not silently wrong output.
        data = path.read_bytes()
        document = pdf_import.import_pdf(data, path.stem)
        bridge.load_document(to_camel_dict(document))
        return
    if fmt in (FileFormat.EPUB, FileFormat.CHM):
        raise NotImplementedError(f"{fmt.value} import is Phase 6 - not yet ported")
    if fmt == FileFormat.MARKDOWN:
        raise NotImplementedError("Markdown import is not yet ported")
    if fmt == FileFormat.SMDX:
        raise NotImplementedError("ScanMaster's own .smdx format is not yet ported")
    if fmt == FileFormat.ZIP:
        raise NotImplementedError("Self-describing .zip container handling is not yet ported")

    raise AssertionError(f"unreachable: unhandled format {fmt!r}")  # pragma: no cover
