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
        self.loaded_documents = []

    def open_file(self, path):
        self.opened.append(path)

    def load_document(self, document_dict):
        self.loaded_documents.append(document_dict)


@pytest.mark.parametrize(
    "filename",
    ["book.txt", "book.rtf", "book.html", "book.htm", "book.docx", "book.odt", "book.doc"],
)
def test_open_document_routes_writer_native_formats_straight_to_the_bridge(filename):
    bridge = _FakeBridge()
    path = Path(filename)
    open_document(bridge, path, home=Path("unused"))
    assert bridge.opened == [path]


@pytest.mark.parametrize(
    "filename,expected_message_fragment",
    [
        ("book.md", "Markdown"),
        ("book.smdx", "smdx"),
        ("book.zip", "zip"),
    ],
)
def test_open_document_raises_not_implemented_for_formats_scanmaster_still_owns(filename, expected_message_fragment):
    bridge = _FakeBridge()
    with pytest.raises(NotImplementedError, match=expected_message_fragment):
        open_document(bridge, Path(filename), home=Path("unused"))
    assert bridge.opened == [], "must not fall through to bridge.open_file for unimplemented formats"


def test_open_document_routes_epub_through_import_and_load_document(tmp_path):
    import io
    import zipfile

    buf = io.BytesIO()
    with zipfile.ZipFile(buf, "w") as zf:
        zf.writestr(zipfile.ZipInfo("mimetype"), "application/epub+zip", zipfile.ZIP_STORED)
        zf.writestr(
            "META-INF/container.xml",
            '<?xml version="1.0"?><container version="1.0" '
            'xmlns="urn:oasis:names:tc:opendocument:xmlns:container">'
            '<rootfiles><rootfile full-path="content.opf" '
            'media-type="application/oebps-package+xml"/></rootfiles></container>',
        )
        zf.writestr(
            "content.opf",
            '<?xml version="1.0"?><package xmlns="http://www.idpf.org/2007/opf" version="3.0">'
            '<metadata xmlns:dc="http://purl.org/dc/elements/1.1/">'
            "<dc:title>Routing Test Book</dc:title></metadata>"
            '<manifest><item id="c1" href="c1.xhtml" media-type="application/xhtml+xml"/></manifest>'
            '<spine><itemref idref="c1"/></spine></package>',
        )
        zf.writestr(
            "c1.xhtml",
            "<html><body><p>Real EPUB content for routing test</p></body></html>",
        )
    epub_path = tmp_path / "book.epub"
    epub_path.write_bytes(buf.getvalue())

    bridge = _FakeBridge()
    open_document(bridge, epub_path, home=Path("unused"))

    assert bridge.opened == [], "EPUB must go through load_document, not open_file"
    assert len(bridge.loaded_documents) == 1
    all_text = " ".join(
        r["text"]
        for p in bridge.loaded_documents[0]["pages"]
        for b in p["blocks"]
        for r in b["runs"]
    )
    assert "Real EPUB content for routing test" in all_text


def test_open_document_routes_chm_through_import_and_load_document():
    from scanmaster_app.chm import HH_EXE_PATH

    if not HH_EXE_PATH.is_file():
        pytest.skip("hh.exe not available on this machine")

    real_chm = Path(r"C:\Windows\Help\mui\0409\cliconf.chm")
    if not real_chm.is_file():
        pytest.skip("no real .chm fixture available on this machine")

    bridge = _FakeBridge()
    open_document(bridge, real_chm, home=Path("unused"))

    assert bridge.opened == [], "CHM must go through load_document, not open_file"
    assert len(bridge.loaded_documents) == 1
    assert len(bridge.loaded_documents[0]["pages"]) > 0


def test_open_document_routes_pdf_through_import_and_load_document(tmp_path):
    import pymupdf

    pdf_doc = pymupdf.open()
    # Real text layer, so import_pdf_auto's classification never reaches
    # the OCR branch - home can be a dummy path for this test.
    pdf_doc.new_page().insert_text((72, 72), "Real PDF content for routing test", fontsize=12)
    pdf_path = tmp_path / "book.pdf"
    pdf_doc.save(pdf_path)
    pdf_doc.close()

    bridge = _FakeBridge()
    open_document(bridge, pdf_path, home=Path("unused"))

    assert bridge.opened == [], "PDF must go through load_document, not open_file"
    assert len(bridge.loaded_documents) == 1
    all_text = " ".join(
        r["text"]
        for p in bridge.loaded_documents[0]["pages"]
        for b in p["blocks"]
        for r in b["runs"]
    )
    assert "Real PDF content for routing test" in all_text
