"""ArcScan unified document importer.

All document-format import logic is routed through :func:`import_file`.  Each
backend parses its native format into an :class:`~arcscan.document.ArcScanDocument`
with a populated :attr:`~arcscan.document.ArcScanDocument.dom` and a matching
list of :class:`~arcscan.document.DocumentPage` objects.

Supported extensions
--------------------

=============  ================================================================
Extension      Backend
=============  ================================================================
``.asdx``      Native ArcScan XML (ZIP container)
``.axf``       Legacy ArcScan (ZIP with ``pages/*.rtf`` + ``metadata.xml``)
``.epub``      EPUB 2 / 3 (OPF spine → XHTML pages → DOM)
``.docx``      OOXML Word — faithful layout via ``python-docx``
``.doc``       Legacy Word — converted via Pandoc or LibreOffice
``.odt``       OpenDocument Text — via Pandoc
``.html``      HTML5 — custom parser → DOM
``.rtf``       Rich Text Format — via RICHEDIT50W RTF bridge in :mod:`arcscan.dom`
``.txt``       Plain text — one page per N lines (configurable)
``.md``        Markdown — Pandoc → HTML → DOM; fallback pure-Python
``.chm``       Compiled HTML Help — ``hh.exe /decompile`` → HTML → DOM
``.pdf``       PDF — text extraction or OCR (delegates to existing PDF path)
``.zip``       Generic ZIP — inspect contents, import best-matching format
=============  ================================================================

Usage::

    from arcscan.importer import import_file

    doc = import_file("my_book.epub", progress_callback=lambda n, t: ...)
    doc = import_file("report.docx")
    doc = import_file("scanned.pdf", options={"method": "tesseract", "dpi": 300})
"""

from __future__ import annotations

import html
import io
import os
import re
import tempfile
import zipfile
from pathlib import Path
from typing import Callable, Optional
from xml.etree import ElementTree as ET

from arcscan.document import ArcScanDocument, DocumentPage, BLANK_RTF

# Optional heavy imports are done lazily inside each backend function.


# ---------------------------------------------------------------------------
# Public entry point
# ---------------------------------------------------------------------------

def import_file(
    path: str,
    options: Optional[dict] = None,
    progress_callback: Optional[Callable[[int, int], None]] = None,
) -> ArcScanDocument:
    """Detect the format of *path* and import it into an :class:`ArcScanDocument`.

    Parameters
    ----------
    path:
        Path to the file to import.
    options:
        Format-specific hints.  Common keys:

        * ``"ocr_engine"`` — ``"tesseract"`` | ``"paddle"`` | ``"windows"``
        * ``"ocr_lang"`` — BCP47 / Tesseract language code
        * ``"method"`` — ``"text"`` | ``"ocr"`` | ``"auto"`` (PDF)
        * ``"dpi"`` — render DPI (PDF)
        * ``"lines_per_page"`` — lines per page for plain-text import (default 50)
    progress_callback:
        Called as ``progress_callback(current_page, total_pages)`` during
        multi-page imports.

    Returns
    -------
    :class:`~arcscan.document.ArcScanDocument`
        Populated document ready for display.

    Raises
    ------
    :class:`ValueError`
        If the file format is not recognised or cannot be imported.
    """
    opts = options or {}
    p    = Path(path)
    ext  = p.suffix.lower()

    if ext == ".asdx":
        return _import_asdx(path)
    if ext == ".axf":
        return _import_axf(path)
    if ext == ".epub":
        return _import_epub(path, progress_callback)
    if ext in (".docx",):
        return _import_docx(path, progress_callback)
    if ext in (".doc",):
        return _import_doc_via_pandoc(path)
    if ext in (".odt",):
        return _import_via_pandoc(path)
    if ext in (".html", ".htm"):
        return _import_html(path)
    if ext == ".rtf":
        return _import_rtf(path)
    if ext == ".txt":
        return _import_txt(path, lines_per_page=int(opts.get("lines_per_page", 50)))
    if ext == ".md":
        return _import_markdown(path)
    if ext == ".chm":
        return _import_chm(path, progress_callback)
    if ext == ".pdf":
        return _import_pdf(path, opts, progress_callback)
    if ext == ".zip":
        return _import_zip(path, opts, progress_callback)

    raise ValueError(f"Unsupported file format: '{ext}' ({path!r})")


# ---------------------------------------------------------------------------
# Native ArcScan formats
# ---------------------------------------------------------------------------

def _import_asdx(path: str) -> ArcScanDocument:
    doc = ArcScanDocument()
    doc.load_from_asdx(path)
    doc.path = path
    return doc


def _import_axf(path: str) -> ArcScanDocument:
    doc = ArcScanDocument()
    doc.load_from_axf(path)
    doc.path = path
    return doc


# ---------------------------------------------------------------------------
# EPUB 2/3 importer
# ---------------------------------------------------------------------------

_OPF_NS  = "http://www.idpf.org/2007/opf"
_EPUB_NS = "http://www.idpf.org/2007/ops"
_DC_NS   = "http://purl.org/dc/elements/1.1/"
_XHTML_NS = "http://www.w3.org/1999/xhtml"
_XML_NS   = "http://www.w3.org/XML/1998/namespace"


def _import_epub(
    path: str,
    progress_callback: Optional[Callable[[int, int], None]] = None,
) -> ArcScanDocument:
    """Import an EPUB 2 or 3 file into an :class:`ArcScanDocument`."""
    doc = ArcScanDocument()
    doc.path = path

    with zipfile.ZipFile(path, "r") as zf:
        # 1. Find the OPF file via META-INF/container.xml
        container_xml = zf.read("META-INF/container.xml").decode("utf-8", errors="replace")
        container_root = ET.fromstring(container_xml)
        opf_path = _find_opf_path(container_root)
        if not opf_path:
            raise ValueError("EPUB container.xml does not reference an OPF file.")

        opf_base  = str(Path(opf_path).parent)
        opf_xml   = zf.read(opf_path).decode("utf-8", errors="replace")
        opf_root  = ET.fromstring(opf_xml)

        # 2. Extract metadata
        doc.title  = _opf_meta(opf_root, "title")
        doc.author = _opf_meta(opf_root, "creator")

        # 3. Build manifest (id → href + media-type)
        manifest: dict[str, str] = {}
        for item in opf_root.findall(f".//{{{_OPF_NS}}}item"):
            item_id = item.get("id", "")
            href    = item.get("href", "")
            if item_id and href:
                manifest[item_id] = href

        # 4. Read spine → ordered list of content document hrefs
        spine = opf_root.find(f"{{{_OPF_NS}}}spine")
        idref_list: list[str] = []
        if spine is not None:
            for itemref in spine.findall(f"{{{_OPF_NS}}}itemref"):
                idref = itemref.get("idref", "")
                if idref and idref in manifest:
                    idref_list.append(manifest[idref])

        if not idref_list:
            raise ValueError("EPUB spine is empty — no readable content found.")

        total = len(idref_list)
        for idx, href in enumerate(idref_list):
            if progress_callback:
                progress_callback(idx + 1, total)
            # Resolve href relative to OPF base directory
            full_href = _resolve_epub_path(opf_base, href)
            try:
                xhtml_bytes = zf.read(full_href)
            except KeyError:
                # Try alternate paths (URL-encoded, case differences)
                xhtml_bytes = _try_read_epub_entry(zf, full_href)
                if xhtml_bytes is None:
                    continue

            xhtml_text = xhtml_bytes.decode("utf-8", errors="replace")
            page_blocks = _parse_xhtml_to_blocks(xhtml_text)

            # Extract images referenced in this XHTML
            images = _extract_epub_images(zf, opf_base, xhtml_text)

            # Build page
            page = DocumentPage(page_number=idx + 1)
            page.rtf_content = _blocks_to_rtf(page_blocks, doc)
            page.image       = images.get("__cover__")   # first image as page image
            page.is_dirty    = False
            doc.pages.append(page)

    if not doc.pages:
        doc.add_page(text="(Empty EPUB document)")
    return doc


def _find_opf_path(container_root: ET.Element) -> Optional[str]:
    for rootfile in container_root.iter():
        if rootfile.tag.endswith("rootfile"):
            return rootfile.get("full-path")
    return None


def _opf_meta(opf_root: ET.Element, tag: str) -> str:
    el = opf_root.find(f".//{{{_DC_NS}}}{tag}")
    if el is not None and el.text:
        return el.text.strip()
    return ""


def _resolve_epub_path(base: str, href: str) -> str:
    """Resolve an EPUB href relative to *base* (the OPF parent directory)."""
    if base and base != ".":
        return f"{base}/{href}" if not href.startswith(base) else href
    return href


def _try_read_epub_entry(zf: zipfile.ZipFile, path: str) -> Optional[bytes]:
    """Attempt to read a ZIP entry with URL-decoding and case-insensitive matching."""
    import urllib.parse
    decoded = urllib.parse.unquote(path)
    names   = zf.namelist()
    for name in names:
        if name == decoded or name.lower() == decoded.lower():
            try:
                return zf.read(name)
            except Exception:
                return None
    return None


def _parse_xhtml_to_blocks(xhtml_text: str) -> list[dict]:
    """Parse an XHTML document into a list of block dicts.

    Each block: ``{type, level, text, runs}`` where *type* is one of
    ``"paragraph"``, ``"heading"``, ``"code"``, ``"quote"``.
    """
    blocks: list[dict] = []
    # Strip DOCTYPE, XML declarations
    cleaned = re.sub(r'<\?xml[^>]*\?>', '', xhtml_text)
    cleaned = re.sub(r'<!DOCTYPE[^>]*>', '', cleaned)
    try:
        root = ET.fromstring(cleaned)
    except ET.ParseError:
        # Fallback: extract text with regex
        text = re.sub(r'<[^>]+>', ' ', xhtml_text)
        text = html.unescape(text)
        for line in text.splitlines():
            s = line.strip()
            if s:
                blocks.append({"type": "paragraph", "level": 0, "text": s})
        return blocks

    _walk_xhtml_el(root, blocks, heading_level=0)
    return blocks


def _walk_xhtml_el(el: ET.Element, blocks: list[dict], heading_level: int) -> None:
    """Recursively walk an XHTML element tree and emit block dicts."""
    tag = el.tag.lower() if isinstance(el.tag, str) else ""
    # Strip namespace
    if "}" in tag:
        tag = tag.split("}", 1)[1]

    text_content = _collect_text(el).strip()

    if tag in ("h1", "h2", "h3", "h4", "h5", "h6"):
        level = int(tag[1])
        if text_content:
            blocks.append({"type": "heading", "level": level, "text": text_content})
        return

    if tag == "p":
        if text_content:
            blocks.append({"type": "paragraph", "level": 0, "text": text_content})
        return

    if tag in ("pre", "code"):
        if text_content:
            blocks.append({"type": "code", "level": 0, "text": text_content})
        return

    if tag == "blockquote":
        if text_content:
            blocks.append({"type": "quote", "level": 0, "text": text_content})
        return

    if tag in ("br",):
        blocks.append({"type": "paragraph", "level": 0, "text": ""})
        return

    if tag in ("head", "style", "script", "meta", "link"):
        return

    # Recurse into children for structural tags
    for child in el:
        _walk_xhtml_el(child, blocks, heading_level)


def _collect_text(el: ET.Element) -> str:
    """Collect all text content from *el* and its descendants."""
    parts = []
    if el.text:
        parts.append(el.text)
    for child in el:
        tag = child.tag.lower() if isinstance(child.tag, str) else ""
        if "}" in tag:
            tag = tag.split("}", 1)[1]
        if tag not in ("head", "style", "script"):
            parts.append(_collect_text(child))
        if child.tail:
            parts.append(child.tail)
    return html.unescape(" ".join(p for p in parts if p).strip())


def _extract_epub_images(
    zf: zipfile.ZipFile, opf_base: str, xhtml_text: str
) -> dict[str, object]:
    """Extract the first image found in the XHTML and return it as a PIL Image."""
    images: dict[str, object] = {}
    for m in re.finditer(r'<img[^>]+src=["\']([^"\']+)["\']', xhtml_text, re.I):
        src = m.group(1)
        if src.startswith("data:"):
            continue
        full = _resolve_epub_path(opf_base, src)
        data = _try_read_epub_entry(zf, full)
        if data:
            try:
                from PIL import Image
                img = Image.open(io.BytesIO(data))
                images["__cover__"] = img
                break   # only first image used as page thumbnail
            except Exception:
                pass
    return images


def _blocks_to_rtf(blocks: list[dict], doc: ArcScanDocument) -> str:
    """Convert a list of block dicts (from EPUB/HTML parse) to RTF."""
    rtf_parts: list[str] = [
        r"{\rtf1\ansi\deff0{\fonttbl"
        r"{\f0\froman\fcharset0 Times New Roman;}"
        r"{\f1\fswiss\fcharset0 Arial;}"
        r"{\f2\fmodern\fcharset0 Courier New;}}"
    ]
    for block in blocks:
        btype = block.get("type", "paragraph")
        level = block.get("level", 0)
        text  = _rtf_escape(block.get("text", ""))

        if btype == "heading":
            font_sizes = {1: 48, 2: 40, 3: 32, 4: 28, 5: 24, 6: 20}
            fs = font_sizes.get(level, 24)
            rtf_parts.append(
                rf"{{\f1\fs{fs}\b {text}\b0\par}}"
            )
        elif btype == "code":
            rtf_parts.append(rf"{{\f2\fs20 {text}\par}}")
        elif btype == "quote":
            rtf_parts.append(rf"{{\f0\fs24\i {text}\i0\par}}")
        else:
            if text:
                rtf_parts.append(rf"{{\f0\fs24 {text}\par}}")
            else:
                rtf_parts.append(r"\par")

    rtf_parts.append("}")
    return "".join(rtf_parts)


def _rtf_escape(text: str) -> str:
    """Escape a plain-text string for inclusion in an RTF document."""
    out = []
    for ch in text:
        if ch == "\\":
            out.append("\\\\")
        elif ch == "{":
            out.append("\\{")
        elif ch == "}":
            out.append("\\}")
        elif ord(ch) > 127:
            # Encode non-ASCII as RTF Unicode escape
            code = ord(ch)
            out.append(f"\\u{code}?")
        elif ch == "\n":
            out.append("\\par ")
        else:
            out.append(ch)
    return "".join(out)


# ---------------------------------------------------------------------------
# DOCX faithful layout importer (python-docx)
# ---------------------------------------------------------------------------

def _import_docx(
    path: str,
    progress_callback: Optional[Callable[[int, int], None]] = None,
) -> ArcScanDocument:
    """Import a ``.docx`` file using ``python-docx`` for faithful layout."""
    try:
        return _import_docx_native(path, progress_callback)
    except ImportError:
        # python-docx not installed — fall back to Pandoc
        return _import_via_pandoc(path)


def _import_docx_native(
    path: str,
    progress_callback: Optional[Callable[[int, int], None]] = None,
) -> ArcScanDocument:
    """``python-docx`` based DOCX importer."""
    import docx  # type: ignore[import]

    doc      = ArcScanDocument()
    doc.path = path
    wdoc     = docx.Document(path)

    # Extract title from core properties
    try:
        doc.title  = wdoc.core_properties.title or Path(path).stem
        doc.author = wdoc.core_properties.author or ""
    except Exception:
        doc.title = Path(path).stem

    # Collect all paragraphs and split at explicit page breaks
    current_blocks: list[dict] = []

    def _flush_page() -> None:
        if current_blocks:
            page = DocumentPage(page_number=len(doc.pages) + 1)
            page.rtf_content = _blocks_to_rtf(current_blocks, doc)
            page.is_dirty    = False
            doc.pages.append(page)
        current_blocks.clear()

    total_paras = len(wdoc.paragraphs)
    for idx, para in enumerate(wdoc.paragraphs):
        if progress_callback and idx % 20 == 0:
            progress_callback(idx, total_paras)

        # Detect explicit page break
        for run in para.runs:
            xml = run._r.xml if hasattr(run._r, "xml") else ""
            if "w:lastRenderedPageBreak" in xml or "w:pageBreakBefore" in xml:
                _flush_page()
                break
        # Also check paragraph XML for page break
        try:
            para_xml = para._p.xml if hasattr(para._p, "xml") else ""
        except Exception:
            para_xml = ""
        if "<w:pageBreak/>" in para_xml or 'w:type="page"' in para_xml:
            _flush_page()
            continue

        text = para.text.strip()
        if not text:
            continue

        style_name = para.style.name if para.style else "Normal"
        btype   = "paragraph"
        level   = 0

        if "Heading 1" in style_name:
            btype, level = "heading", 1
        elif "Heading 2" in style_name:
            btype, level = "heading", 2
        elif "Heading 3" in style_name:
            btype, level = "heading", 3
        elif "Heading 4" in style_name:
            btype, level = "heading", 4
        elif "Heading 5" in style_name:
            btype, level = "heading", 5
        elif "Heading 6" in style_name:
            btype, level = "heading", 6
        elif "Quote" in style_name:
            btype = "quote"
        elif "Code" in style_name or "Verbatim" in style_name:
            btype = "code"

        current_blocks.append({"type": btype, "level": level, "text": text})

    _flush_page()   # flush the final page

    if not doc.pages:
        doc.add_page(text="(Empty document)")
    return doc


# ---------------------------------------------------------------------------
# Pandoc-based importers
# ---------------------------------------------------------------------------

def _import_via_pandoc(path: str) -> ArcScanDocument:
    """Convert *path* to RTF via Pandoc, then split at \\page breaks."""
    try:
        import pypandoc  # type: ignore[import]
        rtf = pypandoc.convert_file(path, "rtf")
    except Exception as exc:
        raise ValueError(f"Pandoc import failed for {path!r}: {exc}") from exc

    return _split_rtf_into_pages(rtf, path)


def _import_doc_via_pandoc(path: str) -> ArcScanDocument:
    """Import a legacy ``.doc`` file via Pandoc (requires LibreOffice or Pandoc ≥ 2.x)."""
    return _import_via_pandoc(path)


def _split_rtf_into_pages(rtf: str, path: str) -> ArcScanDocument:
    """Split an RTF document at ``\\page`` breaks into multiple pages."""
    doc       = ArcScanDocument()
    doc.path  = path
    doc.title = Path(path).stem

    # Split on \page control word
    page_chunks = re.split(r"\\page\b", rtf)
    prefix = r"{\rtf1\ansi\deff0{\fonttbl{\f0\froman\fcharset0 Times New Roman;}}"

    for idx, chunk in enumerate(page_chunks):
        text = chunk.strip()
        if not text.startswith("{"):
            rtf_chunk = prefix + text + "}"
        else:
            rtf_chunk = text

        page = DocumentPage(page_number=idx + 1)
        page.rtf_content = rtf_chunk
        page.is_dirty    = False
        doc.pages.append(page)

    if not doc.pages:
        doc.add_page(text="(Empty document)")
    return doc


# ---------------------------------------------------------------------------
# HTML importer
# ---------------------------------------------------------------------------

def _import_html(path: str) -> ArcScanDocument:
    """Import an HTML file into a single-page document."""
    doc       = ArcScanDocument()
    doc.path  = path
    doc.title = Path(path).stem

    with open(path, "r", encoding="utf-8", errors="replace") as fh:
        html_text = fh.read()

    # Extract title tag
    m = re.search(r"<title[^>]*>(.*?)</title>", html_text, re.I | re.S)
    if m:
        doc.title = html.unescape(m.group(1).strip())

    blocks = _parse_xhtml_to_blocks(html_text)
    page   = DocumentPage(page_number=1)
    page.rtf_content = _blocks_to_rtf(blocks, doc)
    page.is_dirty    = False
    doc.pages.append(page)
    return doc


# ---------------------------------------------------------------------------
# RTF importer
# ---------------------------------------------------------------------------

def _import_rtf(path: str) -> ArcScanDocument:
    """Import an RTF file, splitting at ``\\page`` breaks."""
    with open(path, "r", encoding="latin-1", errors="replace") as fh:
        rtf = fh.read()
    doc = _split_rtf_into_pages(rtf, path)
    doc.title = Path(path).stem
    return doc


# ---------------------------------------------------------------------------
# Plain text importer
# ---------------------------------------------------------------------------

def _import_txt(path: str, lines_per_page: int = 50) -> ArcScanDocument:
    """Import a plain-text file, splitting every *lines_per_page* lines."""
    doc       = ArcScanDocument()
    doc.path  = path
    doc.title = Path(path).stem

    with open(path, "r", encoding="utf-8", errors="replace") as fh:
        all_lines = fh.readlines()

    if not all_lines:
        doc.add_page(text="(Empty file)")
        return doc

    chunks = [
        all_lines[i:i + lines_per_page]
        for i in range(0, len(all_lines), lines_per_page)
    ]
    for idx, chunk in enumerate(chunks):
        text  = "".join(chunk)
        esc   = _rtf_escape(text)
        rtf   = (
            r"{\rtf1\ansi\deff0{\fonttbl{\f0\froman\fcharset0 Times New Roman;}}"
            r"{\f0\fs24 " + esc + r"}}"
        )
        page  = DocumentPage(page_number=idx + 1)
        page.rtf_content = rtf
        page.is_dirty    = False
        doc.pages.append(page)

    return doc


# ---------------------------------------------------------------------------
# Markdown importer
# ---------------------------------------------------------------------------

def _import_markdown(path: str) -> ArcScanDocument:
    """Import a Markdown file, converting to HTML via Pandoc or pure-Python."""
    # Try Pandoc first (best quality)
    try:
        import pypandoc  # type: ignore[import]
        html_text = pypandoc.convert_file(path, "html")
        doc       = ArcScanDocument()
        doc.path  = path
        doc.title = Path(path).stem
        blocks    = _parse_xhtml_to_blocks(html_text)
        page      = DocumentPage(page_number=1)
        page.rtf_content = _blocks_to_rtf(blocks, doc)
        page.is_dirty    = False
        doc.pages.append(page)
        return doc
    except Exception:
        pass

    # Pure-Python fallback: simple Markdown-to-block conversion
    with open(path, "r", encoding="utf-8", errors="replace") as fh:
        lines = fh.readlines()

    doc       = ArcScanDocument()
    doc.path  = path
    doc.title = Path(path).stem
    blocks: list[dict] = []
    in_code_fence = False

    for line in lines:
        stripped = line.rstrip("\n")
        if stripped.startswith("```") or stripped.startswith("~~~"):
            in_code_fence = not in_code_fence
            continue
        if in_code_fence:
            blocks.append({"type": "code", "level": 0, "text": stripped})
            continue
        m_heading = re.match(r"^(#{1,6})\s+(.*)", stripped)
        if m_heading:
            level = len(m_heading.group(1))
            blocks.append({"type": "heading", "level": level,
                           "text": m_heading.group(2).strip()})
            continue
        if stripped.startswith("> "):
            blocks.append({"type": "quote", "level": 0, "text": stripped[2:]})
            continue
        # Strip inline Markdown (bold/italic/code)
        text = re.sub(r"\*\*(.+?)\*\*", r"\1", stripped)
        text = re.sub(r"\*(.+?)\*",     r"\1", text)
        text = re.sub(r"`(.+?)`",       r"\1", text)
        text = re.sub(r"\[([^\]]+)\]\([^\)]+\)", r"\1", text)   # links
        text = text.strip()
        if text:
            blocks.append({"type": "paragraph", "level": 0, "text": text})

    page = DocumentPage(page_number=1)
    page.rtf_content = _blocks_to_rtf(blocks, doc)
    page.is_dirty    = False
    doc.pages.append(page)
    return doc


# ---------------------------------------------------------------------------
# CHM (Compiled HTML Help) importer
# ---------------------------------------------------------------------------

def _import_chm(
    path: str,
    progress_callback: Optional[Callable[[int, int], None]] = None,
) -> ArcScanDocument:
    """Import a CHM file by decompiling with ``hh.exe`` then importing HTML."""
    tmp = tempfile.mkdtemp(prefix="arcscan_chm_")
    try:
        # Windows built-in CHM decompiler: hh.exe /decompile <dir> <file>
        import subprocess
        result = subprocess.run(
            ["hh.exe", "/decompile", tmp, path],
            capture_output=True, timeout=30,
        )
        # hh.exe returns 0 on success, but sometimes exits with 1 even when OK
        html_files = sorted(
            p for p in Path(tmp).rglob("*.htm*")
            if p.suffix.lower() in (".html", ".htm")
        )
        if not html_files:
            raise ValueError("CHM decompile produced no HTML files.")

        doc       = ArcScanDocument()
        doc.path  = path
        doc.title = Path(path).stem
        total     = len(html_files)

        for idx, html_file in enumerate(html_files):
            if progress_callback:
                progress_callback(idx + 1, total)
            with open(html_file, "r", encoding="utf-8", errors="replace") as fh:
                html_text = fh.read()
            blocks = _parse_xhtml_to_blocks(html_text)
            if not blocks:
                continue
            page = DocumentPage(page_number=idx + 1)
            page.rtf_content = _blocks_to_rtf(blocks, doc)
            page.is_dirty    = False
            doc.pages.append(page)

        if not doc.pages:
            doc.add_page(text="(Empty CHM document)")
        return doc
    except Exception as exc:
        raise ValueError(f"CHM import failed: {exc}") from exc
    finally:
        import shutil
        shutil.rmtree(tmp, ignore_errors=True)


# ---------------------------------------------------------------------------
# PDF importer (delegates to existing document.py logic)
# ---------------------------------------------------------------------------

def _import_pdf(
    path: str,
    opts: dict,
    progress_callback: Optional[Callable[[int, int], None]] = None,
) -> ArcScanDocument:
    """Import a PDF via the existing :meth:`~arcscan.document.ArcScanDocument.from_pdf_with_options`."""
    method     = opts.get("method", "auto")
    ocr_engine = opts.get("ocr_engine", "tesseract")
    ocr_lang   = opts.get("ocr_lang", "eng")
    doc = ArcScanDocument.from_pdf_with_options(
        path,
        method=method,
        ocr_engine=ocr_engine,
        ocr_lang=ocr_lang,
        progress_callback=progress_callback,
    )
    doc.path = path
    return doc


# ---------------------------------------------------------------------------
# Generic ZIP importer
# ---------------------------------------------------------------------------

def _import_zip(
    path: str,
    opts: dict,
    progress_callback: Optional[Callable[[int, int], None]] = None,
) -> ArcScanDocument:
    """Import a generic ZIP archive by detecting its contents.

    Priority order:
    1. ``.asdx`` or ``.axf`` inside the ZIP → import as native ArcScan
    2. ``mimetype == "application/epub+zip"`` → import as EPUB
    3. ``[Content_Types].xml`` present → try as OOXML (DOCX)
    4. Multiple HTML files → each becomes one page
    5. Single HTML / RTF / TXT file → import normally
    """
    with zipfile.ZipFile(path, "r") as zf:
        names = zf.namelist()

        # Check for EPUB
        if "mimetype" in names:
            mime = zf.read("mimetype").decode("ascii", errors="ignore").strip()
            if mime == "application/epub+zip":
                return _import_epub(path, progress_callback)

        # Check for OOXML (DOCX)
        if "[Content_Types].xml" in names and "word/document.xml" in names:
            return _import_docx(path, progress_callback)

        # Collect document files by type priority
        priority = {".html": 4, ".htm": 4, ".xhtml": 4,
                    ".rtf": 3, ".txt": 2, ".xml": 1}
        doc_files = sorted(
            (n for n in names if Path(n).suffix.lower() in priority),
            key=lambda n: (-priority.get(Path(n).suffix.lower(), 0), n),
        )

        if not doc_files:
            raise ValueError(f"No importable content found in ZIP: {path!r}")

        if len(doc_files) == 1:
            # Single file: extract and import
            return _import_single_zip_entry(zf, doc_files[0], path, opts)

        # Multiple files: each → one page
        return _import_multiple_zip_entries(zf, doc_files, path, progress_callback)


def _import_single_zip_entry(
    zf: zipfile.ZipFile, entry: str, zip_path: str, opts: dict
) -> ArcScanDocument:
    """Extract a single file from a ZIP and import it."""
    with tempfile.NamedTemporaryFile(
        suffix=Path(entry).suffix, delete=False
    ) as tmp:
        tmp.write(zf.read(entry))
        tmp_path = tmp.name
    try:
        doc = import_file(tmp_path, options=opts)
        doc.path  = zip_path
        doc.title = Path(entry).stem
        return doc
    finally:
        try:
            os.unlink(tmp_path)
        except OSError:
            pass


def _import_multiple_zip_entries(
    zf: zipfile.ZipFile,
    entries: list[str],
    zip_path: str,
    progress_callback: Optional[Callable[[int, int], None]] = None,
) -> ArcScanDocument:
    """Import each document file in a ZIP as a separate page."""
    doc       = ArcScanDocument()
    doc.path  = zip_path
    doc.title = Path(zip_path).stem
    total     = len(entries)

    for idx, entry in enumerate(entries):
        if progress_callback:
            progress_callback(idx + 1, total)
        ext = Path(entry).suffix.lower()
        try:
            raw = zf.read(entry)
            if ext in (".html", ".htm", ".xhtml"):
                text = raw.decode("utf-8", errors="replace")
                blocks = _parse_xhtml_to_blocks(text)
                rtf    = _blocks_to_rtf(blocks, doc)
            elif ext == ".rtf":
                rtf = raw.decode("latin-1", errors="replace")
            elif ext == ".txt":
                text = raw.decode("utf-8", errors="replace")
                rtf  = (
                    r"{\rtf1\ansi\deff0{\fonttbl{\f0\froman\fcharset0 Times New Roman;}}"
                    r"{\f0\fs24 " + _rtf_escape(text) + r"}}"
                )
            else:
                continue
            page = DocumentPage(page_number=idx + 1)
            page.rtf_content = rtf
            page.is_dirty    = False
            doc.pages.append(page)
        except Exception:
            continue   # skip unreadable entries

    if not doc.pages:
        doc.add_page(text="(Empty ZIP archive)")
    return doc
