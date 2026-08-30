import io
import zipfile

from scanmaster_core.dom import BlockType
from scanmaster_core.epub import read_epub

_CONTAINER_XML = """<?xml version="1.0" encoding="UTF-8"?>
<container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container">
  <rootfiles>
    <rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/>
  </rootfiles>
</container>
"""

_OPF = """<?xml version="1.0" encoding="UTF-8"?>
<package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="uid">
<metadata xmlns:dc="http://purl.org/dc/elements/1.1/">
  <dc:title>My Real Book</dc:title>
  <dc:creator>A Real Author</dc:creator>
  <dc:language>en</dc:language>
</metadata>
<manifest>
  <item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/>
  <item id="c1" href="chapter1.xhtml" media-type="application/xhtml+xml"/>
  <item id="c2" href="chapter2.xhtml" media-type="application/xhtml+xml"/>
  <item id="img1" href="images/pic.png" media-type="image/png"/>
</manifest>
<spine>
  <itemref idref="c1"/>
  <itemref idref="c2"/>
</spine>
</package>
"""

_NAV_XHTML = """<?xml version="1.0" encoding="UTF-8"?>
<html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops">
<head><title>Navigation</title></head>
<body>
<nav epub:type="toc" id="toc"><h1>Table of Contents</h1><ol>
  <li><a href="chapter1.xhtml">Chapter One</a></li>
  <li><a href="chapter2.xhtml">Chapter Two</a></li>
</ol></nav>
</body></html>
"""

_CHAPTER1_XHTML = """<?xml version="1.0" encoding="UTF-8"?>
<html xmlns="http://www.w3.org/1999/xhtml">
<head><title>Chapter One</title></head>
<body>
<h1>Chapter One</h1>
<p>Plain, <em>italic</em> text.</p>
<p><img src="images/pic.png" alt="A picture"/>Caption.</p>
</body></html>
"""

_CHAPTER2_XHTML = """<?xml version="1.0" encoding="UTF-8"?>
<html xmlns="http://www.w3.org/1999/xhtml">
<head><title>Chapter Two</title></head>
<body>
<h1>Chapter Two</h1>
<p>Second chapter content.</p>
</body></html>
"""

_FAKE_PNG = b"\x89PNG\r\n\x1a\nfake-image-bytes-for-testing"


def _build_real_epub() -> bytes:
    """Builds a genuinely real EPUB zip archive by hand (no exporter has
    been ported yet - import-only for this slice), matching real OCF
    structure: mimetype first and stored uncompressed, container.xml,
    an OPF package document, a real EPUB3 nav.xhtml TOC, two XHTML
    chapters, and a real embedded image - so read_epub is verified
    against genuine EPUB bytes, not a mocked/simplified stand-in."""
    buf = io.BytesIO()
    with zipfile.ZipFile(buf, "w") as zf:
        zf.writestr(zipfile.ZipInfo("mimetype"), "application/epub+zip", zipfile.ZIP_STORED)
        zf.writestr("META-INF/container.xml", _CONTAINER_XML)
        zf.writestr("OEBPS/content.opf", _OPF)
        zf.writestr("OEBPS/nav.xhtml", _NAV_XHTML)
        zf.writestr("OEBPS/chapter1.xhtml", _CHAPTER1_XHTML)
        zf.writestr("OEBPS/chapter2.xhtml", _CHAPTER2_XHTML)
        zf.writestr("OEBPS/images/pic.png", _FAKE_PNG)
    return buf.getvalue()


def test_reads_metadata_from_a_real_epub():
    doc = read_epub(_build_real_epub(), "fallback")
    assert doc.metadata.title == "My Real Book"
    assert doc.metadata.author == "A Real Author"


def test_reads_both_chapters_as_separate_pages_with_a_break_between():
    doc = read_epub(_build_real_epub(), "fallback")
    assert len(doc.pages) == 2

    page1 = doc.pages[0].blocks
    assert page1[0].block_kind == BlockType.HEADING
    assert page1[0].runs[0].text == "Chapter One"
    assert page1[-1].block_kind == BlockType.BREAK

    page2 = doc.pages[1].blocks
    assert page2[0].runs[0].text == "Chapter Two"
    assert page2[-1].block_kind != BlockType.BREAK


def test_inline_formatting_survives_from_real_xhtml():
    doc = read_epub(_build_real_epub(), "fallback")
    page1 = doc.pages[0].blocks
    paragraph = page1[1]
    assert paragraph.runs[0].text == "Plain, "
    assert paragraph.runs[1].text == "italic"
    assert paragraph.runs[1].italic


def test_image_path_resolved_and_real_bytes_available_in_image_data():
    doc = read_epub(_build_real_epub(), "fallback")
    page1 = doc.pages[0].blocks
    image_block = next(b for b in page1 if b.block_kind == BlockType.IMAGE)
    assert image_block.image_path is not None
    assert image_block.image_path in doc.image_data
    assert doc.image_data[image_block.image_path] == _FAKE_PNG


def test_nav_xhtml_excluded_from_reading_order():
    doc = read_epub(_build_real_epub(), "fallback")
    all_text = " ".join(r.text for page in doc.pages for b in page.blocks for r in b.runs)
    assert "Table of Contents" not in all_text


def test_toc_extracted_from_real_nav_xhtml_with_correct_page_indices():
    doc = read_epub(_build_real_epub(), "fallback")
    toc = doc.table_of_contents
    assert toc is not None
    assert len(toc) == 2
    assert toc[0].title == "Chapter One"
    assert toc[0].page_index == 0
    assert toc[1].title == "Chapter Two"
    assert toc[1].page_index == 1
