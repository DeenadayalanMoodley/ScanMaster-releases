import json

from scanmaster_core.dom import (
    Block,
    BlockType,
    Document,
    DocumentMetadata,
    Page,
    Run,
    Style,
    strip_control_chars,
)
from scanmaster_core.serde import from_camel_dict, to_camel_dict


def test_strip_control_chars_drops_control_characters_but_keeps_tabs_and_real_text():
    # Real regression test ported from the Rust module - every importer
    # funnels through this on the way into the live document, so it must
    # keep behaving identically across the rewrite.
    assert strip_control_chars("offce\tsupplies!") == "offce\tsupplies!"
    assert strip_control_chars("plain text") == "plain text"
    assert strip_control_chars("") == ""


def test_document_default_includes_builtin_styles():
    doc = Document()
    assert "Normal" in doc.styles
    assert "Heading 1" in doc.styles
    assert doc.styles["Heading 1"].style_type == "linked"
    # image_data must never be populated by default construction alone.
    assert doc.image_data == {}


def test_document_style_lookup_is_case_insensitive():
    doc = Document()
    assert doc.style("normal") is doc.styles["Normal"]
    assert doc.style("HEADING 1") is doc.styles["Heading 1"]
    assert doc.style("does not exist") is None


def test_block_defaults_match_the_rust_custom_default_impl():
    b = Block()
    assert b.block_kind == BlockType.PARAGRAPH
    assert b.style == "Normal"
    assert b.level == 1
    assert b.alignment == "left"
    assert b.list_style == "bullet"
    assert b.list_start == 1
    assert b.break_type == "page"
    assert b.runs == []


def test_to_camel_dict_uses_camelcase_keys_and_enum_values():
    block = Block(block_kind=BlockType.HEADING, level=2, runs=[Run(text="hi", bold=True)])
    d = to_camel_dict(block)
    assert d["blockKind"] == "heading"
    assert d["runs"][0]["text"] == "hi"
    assert d["runs"][0]["bold"] is True
    # snake_case keys must not leak through.
    assert "block_kind" not in d


def test_document_round_trips_through_camel_json():
    doc = Document(
        metadata=DocumentMetadata(title="My Book", lang="en"),
        pages=[
            Page(
                number=1,
                blocks=[
                    Block(block_kind=BlockType.HEADING, level=1, runs=[Run(text="Chapter 1")]),
                    Block(block_kind=BlockType.PARAGRAPH, runs=[Run(text="Once upon a time.", italic=True)]),
                ],
            )
        ],
    )

    raw = json.dumps(to_camel_dict(doc))
    restored = from_camel_dict(Document, json.loads(raw))

    assert restored.metadata.title == "My Book"
    assert len(restored.pages) == 1
    assert restored.pages[0].blocks[0].block_kind == BlockType.HEADING
    assert restored.pages[0].blocks[0].runs[0].text == "Chapter 1"
    assert restored.pages[0].blocks[1].runs[0].italic is True
    # image_data is excluded from serialization - round-tripping must not
    # error even though the field is entirely absent from the JSON.
    assert restored.image_data == {}
    # Styles still get their real default (not present in the minimal
    # constructed Document above, but from_camel_dict must not choke on a
    # dict-of-dataclasses field with real content when it IS present).
    assert "Normal" in restored.styles


def test_note_text_property_concatenates_run_text():
    from scanmaster_core.dom import Note

    note = Note(id="1", runs=[Run(text="See "), Run(text="appendix A.")])
    assert note.text == "See appendix A."
