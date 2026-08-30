import pymupdf

from scanmaster_core.pdf import (
    check_text_pages,
    import_pdf,
    page_has_text,
    page_text_to_blocks,
)
from scanmaster_core.dom import BlockType


def _make_test_pdf(pages_text, title="Test Doc", author="Tester"):
    """Builds a REAL, valid PDF (via PyMuPDF's own document-creation API)
    with one page per string in `pages_text` - used as real import-test
    input, since this module has no export counterpart to round-trip
    against yet (PDF export is a later, separate slice of Phase 4)."""
    doc = pymupdf.open()
    for text in pages_text:
        page = doc.new_page()
        page.insert_text((72, 72), text, fontsize=12)
    doc.set_metadata({"title": title, "author": author})
    data = doc.tobytes()
    doc.close()
    return data


def test_page_has_text_uses_the_20_non_whitespace_character_threshold():
    assert not page_has_text("")
    assert not page_has_text("   \t\n  ")
    assert not page_has_text("short")  # 5 chars, under threshold
    assert page_has_text("x" * 20)
    assert not page_has_text("x" * 19)


def test_page_text_to_blocks_makes_one_paragraph_per_non_blank_line():
    blocks = page_text_to_blocks("Chapter One\n\n  Some body text.  \n\nSecond line.")
    texts = [b.runs[0].text for b in blocks]
    assert texts == ["Chapter One", "Some body text.", "Second line."]
    assert all(b.block_kind == BlockType.PARAGRAPH for b in blocks)


def test_page_text_to_blocks_emits_one_empty_paragraph_for_blank_input():
    blocks = page_text_to_blocks("   \n\n  ")
    assert len(blocks) == 1
    assert blocks[0].runs[0].text == ""


def test_page_text_to_blocks_strips_control_characters():
    blocks = page_text_to_blocks("offce\tsupplies!")
    assert blocks[0].runs[0].text == "offce\tsupplies!"


def test_import_pdf_reads_real_text_across_pages():
    data = _make_test_pdf(["Chapter One\nSome body text.", "Second page text."])
    doc = import_pdf(data, "fallback")

    all_text = " ".join(r.text for p in doc.pages for b in p.blocks for r in b.runs)
    assert "Chapter One" in all_text
    assert "Some body text" in all_text
    assert "Second page text" in all_text


def test_import_pdf_reads_title_and_author_from_metadata():
    data = _make_test_pdf(["hello"], title="My Real Title", author="A. Writer")
    doc = import_pdf(data, "fallback")
    assert doc.metadata.title == "My Real Title"
    assert doc.metadata.author == "A. Writer"


def test_import_pdf_falls_back_to_supplied_title_when_pdf_has_none():
    data = _make_test_pdf(["hello"], title="", author="")
    doc = import_pdf(data, "My Fallback Title")
    assert doc.metadata.title == "My Fallback Title"


def test_import_pdf_inserts_a_page_break_between_pages_but_not_after_the_last():
    data = _make_test_pdf(["first page", "second page"])
    doc = import_pdf(data, "fallback")
    assert len(doc.pages) == 2
    assert doc.pages[0].blocks[-1].block_kind == BlockType.BREAK
    assert doc.pages[1].blocks[-1].block_kind != BlockType.BREAK


def test_check_text_pages_counts_real_text_pages():
    data = _make_test_pdf(["this page has real text content on it, plenty"])
    total, text_pages = check_text_pages(data)
    assert total > 0
    assert text_pages > 0
    assert text_pages <= total


def test_check_text_pages_on_garbage_bytes_is_zero_not_an_exception():
    assert check_text_pages(b"not a pdf") == (0, 0)
