from pathlib import Path

import pytest

from scanmaster_app.document_open import FileFormat, file_format_for, open_document


def test_file_format_for_matches_the_rust_csharp_extension_mapping():
    assert file_format_for(Path("book.txt")) == FileFormat.PLAIN_TEXT
    assert file_format_for(Path("book.rtf")) == FileFormat.RTF
    assert file_format_for(Path("book.html")) == FileFormat.HTML
    assert file_format_for(Path("book.htm")) == FileFormat.HTML
    assert file_format_for(Path("book.md")) == FileFormat.MARKDOWN
    assert file_format_for(Path("book.markdown")) == FileFormat.MARKDOWN
    assert file_format_for(Path("book.docx")) == FileFormat.DOCX
    assert file_format_for(Path("book.epub")) == FileFormat.EPUB
    assert file_format_for(Path("book.chm")) == FileFormat.CHM
    assert file_format_for(Path("book.odt")) == FileFormat.ODT
    assert file_format_for(Path("book.doc")) == FileFormat.DOC
    assert file_format_for(Path("book.pdf")) == FileFormat.PDF
    assert file_format_for(Path("book.zip")) == FileFormat.ZIP
    assert file_format_for(Path("book.smdx")) == FileFormat.SMDX
    assert file_format_for(Path("book")) == FileFormat.SMDX


def test_file_format_for_is_case_insensitive():
    assert file_format_for(Path("BOOK.TXT")) == FileFormat.PLAIN_TEXT
    assert file_format_for(Path("Book.Docx")) == FileFormat.DOCX


class _FakeBridge:
    def __init__(self):
        self.opened = []

    def open_file(self, path):
        self.opened.append(path)


@pytest.mark.parametrize(
    "filename",
    ["book.txt", "book.rtf", "book.html", "book.htm", "book.docx", "book.odt", "book.doc"],
)
def test_open_document_routes_writer_native_formats_straight_to_the_bridge(filename):
    bridge = _FakeBridge()
    path = Path(filename)
    open_document(bridge, path)
    assert bridge.opened == [path]


@pytest.mark.parametrize(
    "filename,expected_message_fragment",
    [
        ("book.pdf", "Phase 4"),
        ("book.epub", "Phase 6"),
        ("book.chm", "Phase 6"),
        ("book.md", "Markdown"),
        ("book.smdx", "smdx"),
        ("book.zip", "zip"),
    ],
)
def test_open_document_raises_not_implemented_for_formats_scanmaster_still_owns(filename, expected_message_fragment):
    bridge = _FakeBridge()
    with pytest.raises(NotImplementedError, match=expected_message_fragment):
        open_document(bridge, Path(filename))
    assert bridge.opened == [], "must not fall through to bridge.open_file for unimplemented formats"
