from scanmaster_core.dom import BlockType
from scanmaster_core.html_import import import_html


def test_headings_and_paragraphs_import_in_order():
    html = "<html><head><title>My Doc</title></head><body>" \
           "<h1>Chapter One</h1><p>First paragraph.</p><h2>Section</h2><p>Second paragraph.</p>" \
           "</body></html>"
    doc = import_html(html, "fallback")
    assert doc.metadata.title == "My Doc"
    blocks = doc.pages[0].blocks
    assert [b.block_kind for b in blocks] == [
        BlockType.HEADING, BlockType.PARAGRAPH, BlockType.HEADING, BlockType.PARAGRAPH,
    ]
    assert blocks[0].level == 1
    assert blocks[0].runs[0].text == "Chapter One"
    assert blocks[2].level == 2


def test_falls_back_to_the_supplied_title_when_no_title_tag_present():
    doc = import_html("<p>No title here.</p>", "fallback title")
    assert doc.metadata.title == "fallback title"


def test_inline_formatting_preserved_as_separate_runs():
    html = "<p>Plain, <em>italic</em>, and <strong>bold</strong>.</p>"
    doc = import_html(html, "fallback")
    runs = doc.pages[0].blocks[0].runs
    texts = [(r.text, r.bold, r.italic) for r in runs]
    assert ("Plain, ", False, False) in texts
    assert ("italic", False, True) in texts
    assert ("bold", True, False) in texts


def test_nested_formatting_combines_flags():
    doc = import_html("<p><strong><em>both</em></strong></p>", "fallback")
    run = doc.pages[0].blocks[0].runs[0]
    assert run.text == "both"
    assert run.bold and run.italic


def test_image_inside_paragraph_becomes_its_own_block_before_the_text():
    html = '<p><img src="pic.png" alt="A picture"/>Caption text.</p>'
    doc = import_html(html, "fallback")
    blocks = doc.pages[0].blocks
    assert blocks[0].block_kind == BlockType.IMAGE
    assert blocks[0].image_path == "pic.png"
    assert blocks[0].image_alt == "A picture"
    assert blocks[1].block_kind == BlockType.PARAGRAPH
    assert blocks[1].runs[0].text == "Caption text."


def test_blockquote_and_pre_code_map_to_quote_and_code_blocks():
    html = "<blockquote>A quote.</blockquote><pre>some_code()</pre>"
    doc = import_html(html, "fallback")
    blocks = doc.pages[0].blocks
    assert blocks[0].block_kind == BlockType.QUOTE
    assert blocks[0].runs[0].text == "A quote."
    assert blocks[1].block_kind == BlockType.CODE
    assert blocks[1].runs[0].text == "some_code()"


def test_ordered_and_unordered_lists_produce_one_block_per_item():
    html = "<ul><li>First</li><li>Second</li></ul><ol><li>Alpha</li></ol>"
    doc = import_html(html, "fallback")
    blocks = doc.pages[0].blocks
    assert len(blocks) == 3
    assert blocks[0].block_kind == BlockType.LIST and not blocks[0].is_ordered
    assert blocks[0].runs[0].text == "First"
    assert blocks[1].runs[0].text == "Second"
    assert blocks[2].is_ordered
    assert blocks[2].runs[0].text == "Alpha"


def test_script_style_and_nav_content_is_skipped_entirely():
    html = "<script>alert('x');</script><style>p{color:red}</style><nav>Site nav</nav><p>Real content.</p>"
    doc = import_html(html, "fallback")
    blocks = doc.pages[0].blocks
    assert len(blocks) == 1
    assert blocks[0].runs[0].text == "Real content."


def test_unknown_tags_are_recursed_into_not_dropped():
    html = "<article><section><p>Buried content.</p></section></article>"
    doc = import_html(html, "fallback")
    blocks = doc.pages[0].blocks
    assert len(blocks) == 1
    assert blocks[0].runs[0].text == "Buried content."


def test_malformed_html_with_unclosed_tags_does_not_raise_and_recovers_content():
    # A real, deliberately malformed fragment - Python's HTMLParser must
    # tolerate this without a separate regex-fallback path (unlike the
    # Rust version, which needs one because its strict XML parser fails
    # outright on exactly this kind of input).
    html = "<p>First paragraph<p>Second paragraph<br>still second<p>Third"
    doc = import_html(html, "fallback")
    blocks = doc.pages[0].blocks
    assert len(blocks) == 3
    assert blocks[0].runs[0].text == "First paragraph"
    assert "Second paragraph" in blocks[1].runs[0].text
    assert blocks[2].runs[0].text == "Third"


def test_html_entities_decode_correctly():
    doc = import_html("<p>Caf&eacute; &amp; Bar &#x00E9;</p>", "fallback")
    text = doc.pages[0].blocks[0].runs[0].text
    assert text == "Café & Bar é"
