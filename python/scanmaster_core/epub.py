"""EPUB import - Python port of the import half of `EpubImporter.cs`/
`epub.rs`. Export is not ported yet (out of scope for this slice - Save-
As-EPUB is a separate feature from opening a book, and this branch's own
phased-porting discipline scopes one real capability at a time).

**Real simplification confirmed by this port**: `epub.rs` needed a
hand-rolled generic XML tree (`xmltree.rs`, 139 lines) specifically
because Rust has no XML parser in std. Python's stdlib
`xml.etree.ElementTree` is a real, complete XML parser - no equivalent
hand-rolled tree needed here at all.

Hand-parses `META-INF/container.xml` and the OPF package document to
resolve the manifest and spine (both well-formed XML, unlike the spine
items themselves), then delegates each spine item's actual XHTML content
to `html_import.import_html` - mirroring `EpubImporter.cs`'s own
strategy of reusing its HTML importer per spine item.

Deliberate, flagged simplifications vs. the original `VersOne.Epub`-based
C# importer, carried forward unchanged from the Rust port's own already-
accepted scope (see `epub.rs`'s own top-level doc comment for the full
rationale): `spine/itemref[@linear="no"]` is not filtered out of the
reading order; XHTML spine content is decoded as UTF-8 with errors
replaced rather than honoring a per-file encoding declaration; nav.xhtml/
NCX TOC parsing has no HTML-tolerant fallback - a parse failure there
just yields an empty TOC (falls back to heading-scan navigation), not a
partial parse.
"""

from __future__ import annotations

import posixpath
import zipfile
from dataclasses import dataclass
from typing import Dict, List, Optional, Tuple
from xml.etree import ElementTree as ET

from scanmaster_core.dom import Block, BlockType, Document, DocumentMetadata, Page, TocEntry
from scanmaster_core.html_import import import_html

MAX_BLOCKS_PER_PAGE = 200

_OPF_NS = "{http://www.idpf.org/2007/opf}"
_DC_NS = "{http://purl.org/dc/elements/1.1/}"
_CONTAINER_NS = "{urn:oasis:names:tc:opendocument:xmlns:container}"
_XHTML_NS = "{http://www.w3.org/1999/xhtml}"
_NCX_NS = "{http://www.daisy.org/z3986/2005/ncx/}"


class EpubError(Exception):
    pass


@dataclass
class _ManifestItem:
    href: str
    media_type: str
    properties: str


def _strip_ns(tag: str) -> str:
    return tag.rsplit("}", 1)[-1]


def _find_local(el: ET.Element, name: str) -> Optional[ET.Element]:
    """Finds the first direct child matching `name`, ignoring namespace -
    OPF/container/nav/NCX each use their own namespace, and this reader
    intentionally doesn't need to distinguish them at this level."""
    for child in el:
        if _strip_ns(child.tag) == name:
            return child
    return None


def _find_all_local(el: ET.Element, name: str) -> List[ET.Element]:
    return [c for c in el if _strip_ns(c.tag) == name]


def _iter_descendants_local(el: ET.Element, name: str):
    for child in el.iter():
        if _strip_ns(child.tag) == name:
            yield child


def _text_of(el: Optional[ET.Element]) -> str:
    if el is None:
        return ""
    return "".join(el.itertext())


def _dir_of(path: str) -> str:
    idx = path.rfind("/")
    return path[:idx] if idx >= 0 else ""


def _basename(path: str) -> str:
    return path.rsplit("/", 1)[-1]


def _resolve_relative(base_dir: str, href: str) -> str:
    """Resolves an OPF-manifest-relative href (which may itself contain
    `../`) against the OPF's own directory into a zip-entry-lookup-ready
    path."""
    joined = posixpath.normpath(posixpath.join(base_dir, href)) if base_dir else posixpath.normpath(href)
    return joined.replace("\\", "/").lstrip("/")


def _norm_key(s: str) -> str:
    return _basename(s).lower() if s else ""


def _read_zip_entry(zf: zipfile.ZipFile, name: str) -> Optional[bytes]:
    try:
        return zf.read(name)
    except KeyError:
        return None


def read_epub(data: bytes, fallback_title: str) -> Document:
    import io

    with zipfile.ZipFile(io.BytesIO(data)) as zf:
        container_bytes = _read_zip_entry(zf, "META-INF/container.xml")
        if container_bytes is None:
            raise EpubError("META-INF/container.xml not found")
        container_root = ET.fromstring(container_bytes)
        rootfiles = _find_local(container_root, "rootfiles")
        rootfile = _find_local(rootfiles, "rootfile") if rootfiles is not None else None
        rootfile_path = rootfile.get("full-path") if rootfile is not None else None
        if not rootfile_path:
            raise EpubError("container.xml has no rootfile")

        opf_bytes = _read_zip_entry(zf, rootfile_path)
        if opf_bytes is None:
            raise EpubError("OPF rootfile not found in archive")
        opf_root = ET.fromstring(opf_bytes)
        opf_dir = _dir_of(rootfile_path)

        metadata_el = _find_local(opf_root, "metadata")
        title = fallback_title
        author = ""
        if metadata_el is not None:
            title_el = _find_local(metadata_el, "title")
            if title_el is not None and _text_of(title_el).strip():
                title = _text_of(title_el).strip()
            creators = [_text_of(c) for c in _find_all_local(metadata_el, "creator")]
            author = ", ".join(c for c in creators if c)

        manifest_el = _find_local(opf_root, "manifest")
        id_to_item: Dict[str, _ManifestItem] = {}
        if manifest_el is not None:
            for item in _find_all_local(manifest_el, "item"):
                item_id = item.get("id")
                href = item.get("href")
                if item_id and href:
                    id_to_item[item_id] = _ManifestItem(
                        href=href,
                        media_type=item.get("media-type", ""),
                        properties=item.get("properties", ""),
                    )

        nav_hrefs = {
            _norm_key(item.href)
            for item in id_to_item.values()
            if "nav" in item.properties.split()
        }

        image_data: Dict[str, bytes] = {}
        by_basename: Dict[str, str] = {}
        for item in id_to_item.values():
            if not item.media_type.startswith("image/"):
                continue
            resolved = _resolve_relative(opf_dir, item.href)
            img_bytes = _read_zip_entry(zf, resolved)
            if img_bytes is not None:
                by_basename[_basename(resolved).lower()] = resolved
                image_data[resolved] = img_bytes

        spine_el = _find_local(opf_root, "spine")
        spine_itemrefs = (
            [ref.get("idref") for ref in _find_all_local(spine_el, "itemref") if ref.get("idref")]
            if spine_el is not None
            else []
        )

        pages: List[Page] = []
        spine_page_map: Dict[str, int] = {}

        for idref in spine_itemrefs:
            item = id_to_item.get(idref)
            if item is None:
                continue
            key = _norm_key(item.href)
            if key in nav_hrefs:
                continue

            resolved = _resolve_relative(opf_dir, item.href)
            xhtml_bytes = _read_zip_entry(zf, resolved)
            if xhtml_bytes is None:
                continue
            xhtml = xhtml_bytes.decode("utf-8", errors="replace")

            page_doc = import_html(xhtml, title)
            page_blocks = page_doc.pages[0].blocks if page_doc.pages else []
            if not page_blocks:
                continue

            for block in page_blocks:
                if block.block_kind != BlockType.IMAGE:
                    continue
                resolved_img = _resolve_image_key(block.image_path, by_basename)
                if resolved_img is not None:
                    block.image_path = resolved_img

            if pages:
                pages[-1].blocks.append(Block(block_kind=BlockType.BREAK))

            page_index = len(pages)
            spine_page_map[key] = page_index

            if len(page_blocks) <= MAX_BLOCKS_PER_PAGE:
                pages.append(Page(number=len(pages) + 1, blocks=page_blocks))
            else:
                for start in range(0, len(page_blocks), MAX_BLOCKS_PER_PAGE):
                    pages.append(Page(number=len(pages) + 1, blocks=page_blocks[start:start + MAX_BLOCKS_PER_PAGE]))

        if not pages:
            pages.append(Page(number=1))

        toc = _extract_toc(zf, id_to_item, opf_dir, spine_page_map)

        return Document(
            metadata=DocumentMetadata(title=title, author=author),
            pages=pages,
            image_data=image_data,
            table_of_contents=toc if toc else None,
        )


def _resolve_image_key(src: Optional[str], by_basename: Dict[str, str]) -> Optional[str]:
    if not src:
        return None
    clean = src.split("#", 1)[0].split("?", 1)[0]
    return by_basename.get(_basename(clean).lower())


def _extract_toc(
    zf: zipfile.ZipFile,
    id_to_item: Dict[str, _ManifestItem],
    opf_dir: str,
    spine_page_map: Dict[str, int],
) -> List[TocEntry]:
    nav_item = next((item for item in id_to_item.values() if "nav" in item.properties.split()), None)
    if nav_item is not None:
        resolved = _resolve_relative(opf_dir, nav_item.href)
        nav_bytes = _read_zip_entry(zf, resolved)
        if nav_bytes is not None:
            try:
                root = ET.fromstring(nav_bytes)
            except ET.ParseError:
                root = None
            if root is not None:
                toc = _find_nav_toc(root, spine_page_map)
                if toc:
                    return toc

    ncx_item = next((item for item in id_to_item.values() if item.media_type == "application/x-dtbncx+xml"), None)
    if ncx_item is not None:
        resolved = _resolve_relative(opf_dir, ncx_item.href)
        ncx_bytes = _read_zip_entry(zf, resolved)
        if ncx_bytes is not None:
            try:
                root = ET.fromstring(ncx_bytes)
            except ET.ParseError:
                root = None
            if root is not None:
                nav_map = _find_local(root, "navMap")
                if nav_map is not None:
                    entries = _build_toc_from_ncx(_find_all_local(nav_map, "navPoint"), spine_page_map, 1)
                    if entries:
                        return entries

    return []


def _find_nav_toc(root: ET.Element, spine_page_map: Dict[str, int]) -> Optional[List[TocEntry]]:
    nav = None
    for el in root.iter():
        if _strip_ns(el.tag) == "nav":
            epub_type = el.get("{http://www.idpf.org/2007/ops}type") or el.get("epub:type")
            if epub_type == "toc":
                nav = el
                break
    if nav is None:
        return None
    ol = _find_local(nav, "ol")
    if ol is None:
        return None
    entries = _build_toc_from_nav_ol(ol, spine_page_map, 1)
    return entries or None


def _split_href(href: str) -> Tuple[str, Optional[str]]:
    if "#" in href:
        file_part, anchor = href.split("#", 1)
        return file_part, anchor
    return href, None


def _build_toc_from_nav_ol(ol: ET.Element, spine_page_map: Dict[str, int], level: int) -> List[TocEntry]:
    result: List[TocEntry] = []
    for li in _find_all_local(ol, "li"):
        a = _find_local(li, "a")
        if a is None:
            continue
        title = _text_of(a)
        if not title.strip():
            continue
        href = a.get("href", "")
        file_part, anchor = _split_href(href)
        page_index = spine_page_map.get(_norm_key(file_part), 0)
        heading_text = anchor if anchor else title

        nested_ol = _find_local(li, "ol")
        children = _build_toc_from_nav_ol(nested_ol, spine_page_map, level + 1) if nested_ol is not None else None
        children = children or None

        result.append(TocEntry(title=title, level=level, page_index=page_index, heading_text=heading_text, children=children))
    return result


def _build_toc_from_ncx(points: List[ET.Element], spine_page_map: Dict[str, int], level: int) -> List[TocEntry]:
    result: List[TocEntry] = []
    for pt in points:
        nav_label = _find_local(pt, "navLabel")
        title = _text_of(_find_local(nav_label, "text")) if nav_label is not None else ""
        if not title.strip():
            continue
        content = _find_local(pt, "content")
        src = content.get("src", "") if content is not None else ""
        file_part, anchor = _split_href(src)
        page_index = spine_page_map.get(_norm_key(file_part), 0)
        heading_text = anchor if anchor else title

        nested = _find_all_local(pt, "navPoint")
        children = _build_toc_from_ncx(nested, spine_page_map, level + 1) if nested else None

        result.append(TocEntry(title=title, level=level, page_index=page_index, heading_text=heading_text, children=children))
    return result
