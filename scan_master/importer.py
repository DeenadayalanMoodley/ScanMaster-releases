"""Scan Master unified document importer.

All document-format import logic is routed through :func:`import_file`.  Each
backend parses its native format into an :class:`~scan_master.document.ScanMasterDocument`
with a populated :attr:`~scan_master.document.ScanMasterDocument.dom` and a matching
list of :class:`~scan_master.document.DocumentPage` objects.

Supported extensions
--------------------

=============  ================================================================
Extension      Backend
=============  ================================================================
``.smdx``      Native Scan Master XML (ZIP container)
``.smf``       Legacy Scan Master (ZIP with ``pages/*.rtf`` + ``metadata.xml``)
``.epub``      EPUB 2 / 3 (OPF spine → XHTML pages → DOM)
``.docx``      OOXML Word — faithful layout via ``python-docx``
``.doc``       Legacy Word — converted via Pandoc or LibreOffice
``.odt``       OpenDocument Text — via Pandoc
``.html``      HTML5 — custom parser → DOM
``.rtf``       Rich Text Format — via RICHEDIT50W RTF bridge in :mod:`scan_master.dom`
``.txt``       Plain text — one page per N lines (configurable)
``.md``        Markdown — Pandoc → HTML → DOM; fallback pure-Python
``.chm``       Compiled HTML Help — ``hh.exe /decompile`` → HTML → DOM
``.pdf``       PDF — text extraction or OCR (delegates to existing PDF path)
``.zip``       Generic ZIP — inspect contents, import best-matching format
=============  ================================================================

Usage::

    from scan_master.importer import import_file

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

from scan_master.document import ScanMasterDocument, DocumentPage, BLANK_RTF

# Optional heavy imports are done lazily inside each backend function.


# ---------------------------------------------------------------------------
# Public entry point
# ---------------------------------------------------------------------------

def import_file(
    path: str,
    options: Optional[dict] = None,
    progress_callback: Optional[Callable[[int, int], None]] = None,
) -> ScanMasterDocument:
    """Detect the format of *path* and import it into an :class:`ScanMasterDocument`.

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
    :class:`~scan_master.document.ScanMasterDocument`
        Populated document ready for display.

    Raises
    ------
    :class:`ValueError`
        If the file format is not recognised or cannot be imported.
    """
    opts = options or {}
    p    = Path(path)
    ext  = p.suffix.lower()

    if ext == ".smdx":
        return _import_smdx(path)
    if ext == ".smf":
        return _import_smf(path)
    if ext == ".epub":
        return _import_epub(path, progress_callback)
    if ext in (".docx",):
        return _import_docx(path, progress_callback)
    if ext in (".doc",):
        return _import_doc_via_pandoc(path)
    if ext in (".odt",):
        return _import_odt(path, progress_callback)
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
# Native Scan Master formats
# ---------------------------------------------------------------------------

def _import_smdx(path: str) -> ScanMasterDocument:
    doc = ScanMasterDocument()
    doc.load_from_smdx(path)
    doc.path = path
    return doc


def _import_smf(path: str) -> ScanMasterDocument:
    doc = ScanMasterDocument()
    doc.load_from_smf(path)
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
) -> ScanMasterDocument:
    """Import an EPUB 2 or 3 file into an :class:`ScanMasterDocument`."""
    doc = ScanMasterDocument()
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


def _blocks_to_rtf(blocks: list[dict], doc: ScanMasterDocument) -> str:
    """Convert a list of block dicts (from EPUB/HTML/DOCX parse) to RTF.

    Each block may contain either:
    * ``"text"`` — a plain string (EPUB/HTML/Markdown path)
    * ``"runs"`` — a list of run dicts with per-run formatting (DOCX native path)

    Run dict keys: ``text``, ``bold``, ``italic``, ``underline``, ``strike``,
    ``font_size`` (float pt or None), ``colour`` (6-char hex or None).
    """
    rtf_parts: list[str] = [
        r"{\rtf1\ansi\deff0{\fonttbl"
        r"{\f0\froman\fcharset0 Times New Roman;}"
        r"{\f1\fswiss\fcharset0 Arial;}"
        r"{\f2\fmodern\fcharset0 Courier New;}}"
        r"{\colortbl ;}"        # colour table placeholder — entries added below
    ]

    # Collect unique colours referenced by runs so we can build the colortbl
    colour_map: dict[str, int] = {}   # hex-rgb → 1-based index

    def _colour_index(hex_rgb: Optional[str]) -> int:
        """Return 1-based colour table index, inserting if new."""
        if not hex_rgb or len(hex_rgb) != 6:
            return 0
        if hex_rgb not in colour_map:
            colour_map[hex_rgb] = len(colour_map) + 1
        return colour_map[hex_rgb]

    def _run_to_rtf(run: dict, base_font: str = r"\f0\fs24") -> str:
        """Render a single run dict to an RTF inline fragment."""
        text = _rtf_escape(run.get("text", ""))
        if not text:
            return ""
        tags: list[str] = []
        closes: list[str] = []
        if run.get("bold"):
            tags.append(r"\b"); closes.append(r"\b0")
        if run.get("italic"):
            tags.append(r"\i"); closes.append(r"\i0")
        if run.get("underline"):
            tags.append(r"\ul"); closes.append(r"\ulnone")
        if run.get("strike"):
            tags.append(r"\strike"); closes.append(r"\strike0")
        fs_pt = run.get("font_size")
        font_ctrl = base_font
        if fs_pt:
            half_pts = max(8, min(int(fs_pt * 2), 288))
            # Replace the \fsNN part of base_font with the run's size
            font_ctrl = re.sub(r"\\fs\d+", rf"\\fs{half_pts}", base_font)
        clr = run.get("colour")
        if clr:
            ci = _colour_index(clr)
            if ci:
                tags.append(rf"\cf{ci}")
                closes.append(r"\cf0")
        inner = " ".join(tags) + (" " if tags else "") + text + "".join(closes)
        return "{" + font_ctrl + " " + inner + "}"

    # --- First pass: collect blocks, build per-block RTF fragments ---
    block_rtf_parts: list[str] = []

    for block in blocks:
        btype = block.get("type", "paragraph")
        level = block.get("level", 0)
        runs  = block.get("runs")  # present for DOCX native import

        if btype == "heading":
            font_sizes = {1: 48, 2: 40, 3: 32, 4: 28, 5: 24, 6: 20}
            fs = font_sizes.get(level, 24)
            base = rf"\f1\fs{fs}"
            if runs:
                inner = "".join(_run_to_rtf(r, base) for r in runs)
                block_rtf_parts.append(
                    "{" + base + r"\b " + inner + r"\b0\par}"
                )
            else:
                text = _rtf_escape(block.get("text", ""))
                block_rtf_parts.append(
                    "{" + base + rf"\b {text}\b0\par}}"
                )
        elif btype == "code":
            base = r"\f2\fs20"
            if runs:
                inner = "".join(_run_to_rtf(r, base) for r in runs)
                block_rtf_parts.append("{" + base + " " + inner + r"\par}")
            else:
                text = _rtf_escape(block.get("text", ""))
                block_rtf_parts.append("{" + base + f" {text}" + r"\par}")
        elif btype == "quote":
            base = r"\f0\fs24\li360"
            if runs:
                inner = "".join(_run_to_rtf(r, r"\f0\fs24") for r in runs)
                block_rtf_parts.append(
                    "{" + base + r"\i " + inner + r"\i0\par}"
                )
            else:
                text = _rtf_escape(block.get("text", ""))
                block_rtf_parts.append(
                    "{" + base + rf"\i {text}\i0\par}}"
                )
        else:
            base = r"\f0\fs24"
            if runs:
                inner = "".join(_run_to_rtf(r, base) for r in runs)
                if inner:
                    block_rtf_parts.append("{" + base + " " + inner + r"\par}")
                else:
                    block_rtf_parts.append(r"\par")
            else:
                text = _rtf_escape(block.get("text", ""))
                if text:
                    block_rtf_parts.append("{" + base + f" {text}" + r"\par}")
                else:
                    block_rtf_parts.append(r"\par")

    # --- Build colour table now that all colours are known ---
    if colour_map:
        sorted_colours = sorted(colour_map.items(), key=lambda x: x[1])
        colortbl = r"{\colortbl ;"
        for hex_rgb, _ in sorted_colours:
            r_val = int(hex_rgb[0:2], 16)
            g_val = int(hex_rgb[2:4], 16)
            b_val = int(hex_rgb[4:6], 16)
            colortbl += rf"\red{r_val}\green{g_val}\blue{b_val};"
        colortbl += "}"
        # Replace the placeholder colortbl in rtf_parts[0]
        rtf_parts[0] = rtf_parts[0].replace(r"{\colortbl ;}", colortbl)
    else:
        # No colours used — remove placeholder
        rtf_parts[0] = rtf_parts[0].replace(r"{\colortbl ;}", "")

    rtf_parts.extend(block_rtf_parts)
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
) -> ScanMasterDocument:
    """Import a ``.docx`` file using ``python-docx`` for faithful layout."""
    try:
        return _import_docx_native(path, progress_callback)
    except ImportError:
        # python-docx not installed — fall back to Pandoc
        return _import_via_pandoc(path)


def _import_docx_native(
    path: str,
    progress_callback: Optional[Callable[[int, int], None]] = None,
) -> ScanMasterDocument:
    """``python-docx`` based DOCX importer with per-run inline formatting."""
    import docx  # type: ignore[import]

    doc      = ScanMasterDocument()
    doc.pages.clear()   # ScanMasterDocument.__init__ creates one blank page — remove it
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

    def _para_has_page_break(para) -> bool:
        """Return True if this paragraph contains or triggers a page break."""
        try:
            para_xml = para._p.xml if hasattr(para._p, "xml") else ""
        except Exception:
            para_xml = ""
        if "<w:pageBreak/>" in para_xml or 'w:type="page"' in para_xml:
            return True
        for run in para.runs:
            try:
                run_xml = run._r.xml if hasattr(run._r, "xml") else ""
            except Exception:
                run_xml = ""
            if "w:lastRenderedPageBreak" in run_xml or "w:pageBreakBefore" in run_xml:
                return True
        return False

    def _classify_style(style_name: str) -> tuple[str, int]:
        """Return (block_type, level) for a paragraph style name."""
        sn = style_name or ""
        for lvl in range(1, 7):
            if f"Heading {lvl}" in sn:
                return "heading", lvl
        if "Quote" in sn or "Block Text" in sn:
            return "quote", 0
        if "Code" in sn or "Verbatim" in sn or "Preformatted" in sn:
            return "code", 0
        return "paragraph", 0

    def _build_runs(para) -> list[dict]:
        """Extract per-run inline formatting from a python-docx paragraph."""
        runs_out: list[dict] = []
        for run in para.runs:
            text = run.text
            if not text:
                continue
            # Font size in half-points (python-docx gives Pt objects or None)
            font_size_pt: Optional[float] = None
            try:
                if run.font.size is not None:
                    font_size_pt = run.font.size.pt  # type: ignore[attr-defined]
            except Exception:
                pass
            # Colour as hex string or None
            colour: Optional[str] = None
            try:
                rgb = run.font.color.rgb  # type: ignore[attr-defined]
                if rgb:
                    colour = str(rgb)     # e.g. "FF0000"
            except Exception:
                pass
            runs_out.append({
                "text":      text,
                "bold":      bool(run.bold),
                "italic":    bool(run.italic),
                "underline": bool(run.underline),
                "strike":    bool(run.font.strike) if run.font else False,
                "font_size": font_size_pt,
                "colour":    colour,
            })
        return runs_out

    total_paras = len(wdoc.paragraphs)
    for idx, para in enumerate(wdoc.paragraphs):
        if progress_callback and idx % 20 == 0:
            progress_callback(idx, total_paras)

        # Detect explicit page break before processing content
        if _para_has_page_break(para):
            _flush_page()
            # A page-break-only paragraph has no text — skip content
            if not para.text.strip():
                continue

        text = para.text  # unsimplified; allow runs to carry real content
        style_name = para.style.name if para.style else "Normal"
        btype, level = _classify_style(style_name)

        # Build per-run list for inline formatting
        runs = _build_runs(para)
        # Fallback: if no runs produced (e.g. paragraph has only fields) use plain text
        if not runs and text.strip():
            runs = [{"text": text, "bold": False, "italic": False,
                     "underline": False, "strike": False,
                     "font_size": None, "colour": None}]

        if runs:
            current_blocks.append({
                "type":  btype,
                "level": level,
                "runs":  runs,
                "text":  text,  # kept for compatibility with _blocks_to_rtf fallback
            })

    _flush_page()   # flush the final page

    if not doc.pages:
        doc.add_page(text="(Empty document)")
    return doc


# ---------------------------------------------------------------------------
# ODT importer (odfpy, with Pandoc fallback)
# ---------------------------------------------------------------------------

def _import_odt(
    path: str,
    progress_callback: Optional[Callable[[int, int], None]] = None,
) -> ScanMasterDocument:
    """Import an ``.odt`` file using ``odfpy``; falls back to Pandoc if absent."""
    try:
        return _import_odt_native(path, progress_callback)
    except ImportError:
        return _import_via_pandoc(path)


def _import_odt_native(
    path: str,
    progress_callback: Optional[Callable[[int, int], None]] = None,
) -> ScanMasterDocument:
    """``odfpy`` based ODT importer."""
    from odf.opendocument import load as _odf_load  # type: ignore[import]
    from odf.text import H, P  # type: ignore[import]
    import odf.teletype as _teletype  # type: ignore[import]

    odf_doc = _odf_load(path)
    doc      = ScanMasterDocument()
    doc.pages.clear()   # remove auto-created blank page
    doc.path = path

    # Title from document metadata
    try:
        meta = odf_doc.meta
        if meta:
            from odf.meta import InitialCreator, Title  # type: ignore[import]
            for node in meta.childNodes:
                tag = getattr(node, "qname", ("", ""))[1]
                if tag == "title":
                    doc.title = _teletype.extractText(node).strip() or Path(path).stem
                    break
    except Exception:
        pass
    if not doc.title:
        doc.title = Path(path).stem

    body_nodes = list(odf_doc.text.childNodes)
    total      = len(body_nodes)
    blocks: list[dict] = []

    for i, elem in enumerate(body_nodes):
        if progress_callback and i % 30 == 0:
            progress_callback(i + 1, total)

        tag = getattr(elem, "qname", ("", ""))[1]
        text = _teletype.extractText(elem).strip()

        if tag == "h":
            try:
                level = int(elem.getAttribute("text:outline-level") or 1)
            except Exception:
                level = 1
            level = max(1, min(level, 6))
            if text:
                blocks.append({"type": "heading", "level": level, "text": text})
        elif tag == "p":
            style_name = elem.getAttribute("text:style-name") or ""
            if "Code" in style_name or "Preformatted" in style_name:
                btype = "code"
            elif "Quotations" in style_name or "Quotation" in style_name:
                btype = "quote"
            else:
                btype = "paragraph"
            if text:
                blocks.append({"type": btype, "text": text})
            else:
                blocks.append({"type": "paragraph", "text": ""})
        # page breaks: ODF uses text:soft-page-break or fo:break-before/after
        # For simplicity, collect all content into one page (split at heading 1 boundary)
        # if a very large document needs multi-page split, add that logic here.

    if not blocks:
        blocks = [{"type": "paragraph", "text": "(Empty document)"}]

    page = DocumentPage(page_number=1)
    page.rtf_content = _blocks_to_rtf(blocks, doc)
    page.is_dirty    = False
    doc.pages.append(page)
    return doc


# ---------------------------------------------------------------------------
# Pandoc-based importers
# ---------------------------------------------------------------------------

def _import_via_pandoc(path: str) -> ScanMasterDocument:
    """Convert *path* to RTF via Pandoc, then split at \\page breaks."""
    try:
        import pypandoc  # type: ignore[import]
        rtf = pypandoc.convert_file(path, "rtf")
    except Exception as exc:
        raise ValueError(f"Pandoc import failed for {path!r}: {exc}") from exc

    return _split_rtf_into_pages(rtf, path)


def _import_doc_via_pandoc(path: str) -> ScanMasterDocument:
    """Import a legacy ``.doc`` file via Pandoc (requires LibreOffice or Pandoc ≥ 2.x)."""
    return _import_via_pandoc(path)


def _split_rtf_into_pages(rtf: str, path: str) -> ScanMasterDocument:
    """Split an RTF document at ``\\page`` breaks into multiple pages."""
    doc       = ScanMasterDocument()
    doc.pages.clear()   # remove auto-created blank page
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

def _import_html(path: str) -> ScanMasterDocument:
    """Import an HTML file into a single-page document."""
    doc       = ScanMasterDocument()
    doc.pages.clear()   # remove auto-created blank page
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

def _import_rtf(path: str) -> ScanMasterDocument:
    """Import an RTF file, splitting at ``\\page`` breaks."""
    with open(path, "r", encoding="latin-1", errors="replace") as fh:
        rtf = fh.read()
    doc = _split_rtf_into_pages(rtf, path)
    doc.title = Path(path).stem
    return doc


# ---------------------------------------------------------------------------
# Plain text importer
# ---------------------------------------------------------------------------

def _import_txt(path: str, lines_per_page: int = 50) -> ScanMasterDocument:
    """Import a plain-text file, splitting every *lines_per_page* lines."""
    doc       = ScanMasterDocument()
    doc.pages.clear()   # remove auto-created blank page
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

def _import_markdown(path: str) -> ScanMasterDocument:
    """Import a Markdown file, converting to HTML via Pandoc or pure-Python."""
    # Try Pandoc first (best quality)
    try:
        import pypandoc  # type: ignore[import]
        html_text = pypandoc.convert_file(path, "html")
        doc       = ScanMasterDocument()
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

    doc       = ScanMasterDocument()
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
) -> ScanMasterDocument:
    """Import a CHM file by decompiling with ``hh.exe`` then importing HTML."""
    tmp = tempfile.mkdtemp(prefix="scan_master_chm_")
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

        doc       = ScanMasterDocument()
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
) -> ScanMasterDocument:
    """Import a PDF via the existing :meth:`~scan_master.document.ScanMasterDocument.from_pdf_with_options`."""
    method     = opts.get("method", "auto")
    ocr_engine = opts.get("ocr_engine", "tesseract")
    ocr_lang   = opts.get("ocr_lang", "eng")
    doc = ScanMasterDocument.from_pdf_with_options(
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
) -> ScanMasterDocument:
    """Import a generic ZIP archive by detecting its contents.

    Priority order:
    1. ``.smdx`` or ``.smf`` inside the ZIP → import as native Scan Master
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
) -> ScanMasterDocument:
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
) -> ScanMasterDocument:
    """Import each document file in a ZIP as a separate page."""
    doc       = ScanMasterDocument()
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
