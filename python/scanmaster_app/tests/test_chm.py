from pathlib import Path

from scanmaster_app.chm import (
    HH_EXE_PATH,
    _build_toc_hierarchy,
    _extract_attr,
    _fallback_html_list,
    _parse_hhc,
    _resolve_html_path,
    _TocPageEntry,
    import_chm,
)


def test_extract_attr_reads_quoted_value_case_insensitively():
    tag = '<param name="Local" value="chapter1.htm#s1">'
    assert _extract_attr(tag, "name") == "Local"
    assert _extract_attr(tag, "VALUE") == "chapter1.htm#s1"
    assert _extract_attr(tag, "missing") is None


def test_parse_hhc_builds_flat_entries_with_levels_and_anchors(tmp_path):
    (tmp_path / "chapter1.htm").write_text("<html><body><h1>One</h1></body></html>")
    (tmp_path / "chapter2.htm").write_text("<html><body><h1>Two</h1></body></html>")

    hhc = """<UL>
    <LI> <OBJECT type="text/sitemap">
        <param name="Name" value="Chapter 1">
        <param name="Local" value="chapter1.htm">
        </OBJECT>
    <UL>
        <LI> <OBJECT type="text/sitemap">
            <param name="Name" value="Section 1.1">
            <param name="Local" value="chapter1.htm#s1">
            </OBJECT>
    </UL>
    <LI> <OBJECT type="text/sitemap">
        <param name="Name" value="Chapter 2">
        <param name="Local" value="chapter2.htm">
        </OBJECT>
</UL>"""
    hhc_path = tmp_path / "toc.hhc"
    hhc_path.write_text(hhc)

    entries = _parse_hhc(hhc_path, tmp_path)
    assert len(entries) == 3

    assert entries[0].title == "Chapter 1"
    assert entries[0].level == 1
    assert entries[0].file_path.endswith("chapter1.htm")
    assert entries[0].anchor is None

    assert entries[1].title == "Section 1.1"
    assert entries[1].level == 2
    assert entries[1].file_path.endswith("chapter1.htm")
    assert entries[1].anchor == "s1"

    assert entries[2].title == "Chapter 2"
    assert entries[2].level == 1
    assert entries[2].file_path.endswith("chapter2.htm")


def test_build_toc_hierarchy_nests_by_level():
    entries = [
        _TocPageEntry(title="Chapter 1", file_path="a.htm", anchor=None, level=1),
        _TocPageEntry(title="Section 1.1", file_path="a.htm", anchor="s1", level=2),
        _TocPageEntry(title="Chapter 2", file_path="b.htm", anchor=None, level=1),
    ]
    file_to_page_index = {"a.htm": 0, "b.htm": 1}

    toc = _build_toc_hierarchy(entries, file_to_page_index)
    assert len(toc) == 2
    assert toc[0].title == "Chapter 1"
    assert toc[0].page_index == 0
    assert toc[0].children is not None and len(toc[0].children) == 1
    assert toc[0].children[0].title == "Section 1.1"
    assert toc[0].children[0].heading_text == "s1"
    assert toc[0].children[0].children is None

    assert toc[1].title == "Chapter 2"
    assert toc[1].page_index == 1
    assert toc[1].children is None


def test_resolve_html_path_finds_direct_relative_and_by_filename_fallback(tmp_path):
    (tmp_path / "sub").mkdir()
    (tmp_path / "sub" / "page.htm").write_text("content")

    direct = _resolve_html_path("sub/page.htm", tmp_path)
    assert direct is not None and direct.endswith("page.htm")

    by_name = _resolve_html_path("/some/other/page.htm", tmp_path)
    assert by_name is not None and by_name.endswith("page.htm")

    assert _resolve_html_path("", tmp_path) is None
    assert _resolve_html_path("nonexistent.htm", tmp_path) is None


def test_fallback_html_list_collects_and_sorts_all_html_files(tmp_path):
    (tmp_path / "z.htm").write_text("z")
    (tmp_path / "a.html").write_text("a")
    (tmp_path / "notes.txt").write_text("not html")

    entries = _fallback_html_list(tmp_path)
    assert len(entries) == 2
    assert entries[0].file_path.endswith("a.html")
    assert entries[1].file_path.endswith("z.htm")
    assert entries[0].level == 1


def test_import_chm_reports_a_clear_error_if_hh_exe_is_missing(tmp_path, monkeypatch):
    import scanmaster_app.chm as chm_module

    monkeypatch.setattr(chm_module, "HH_EXE_PATH", tmp_path / "does_not_exist_hh.exe")
    fake_chm = tmp_path / "book.chm"
    fake_chm.write_bytes(b"not a real chm")

    import pytest

    with pytest.raises(chm_module.ChmImportError, match="hh.exe"):
        import_chm(fake_chm, "Test Book")
