"""Scan Master unified document exporter.

All document-format export logic is routed through :func:`export_document`.

Supported target formats
------------------------

=========  ================================================================
Extension  Backend
=========  ================================================================
``.smdx``  Native Scan Master XML (ZIP container)
``.smf``   Legacy Scan Master (ZIP with RTF pages)
``.epub``  EPUB 3 — native exporter (no external tool required)
``.docx``  OOXML Word — faithful layout via ``python-docx``
``.odt``   OpenDocument Text — via Pandoc
``.html``  HTML5 — single-file, one ``<section>`` per page
``.rtf``   Rich Text Format — pages joined by ``\\page`` breaks
``.txt``   Plain text — RTF stripped, pages joined with form feeds
``.md``    Markdown — via Pandoc (RTF → Pandoc)
``.pdf``   PDF — via Pandoc or ReportLab
=========  ================================================================

Usage::

    from scan_master.exporter import export_document

    export_document(doc, "output.epub")
    export_document(doc, "report.docx")
    export_document(doc, "article.html")
"""

from __future__ import annotations

import html
import io
import os
import re
import uuid
import zipfile
from datetime import datetime, timezone
from pathlib import Path
from typing import Optional

from scan_master.document import ScanMasterDocument
from scan_master.document_view import _rtf_to_plain


# ---------------------------------------------------------------------------
# Public entry point
# ---------------------------------------------------------------------------

def export_document(
    doc: ScanMasterDocument,
    path: str,
    fmt: Optional[str] = None,
    options: Optional[dict] = None,
) -> None:
    """Export *doc* to *path* in the specified format.

    Parameters
    ----------
    doc:
        Source document to export.
    path:
        Output file path.  The extension determines the format unless *fmt*
        is supplied explicitly.
    fmt:
        Override format string (e.g. ``".epub"``).  If ``None``, derived from
        *path*'s extension.
    options:
        Format-specific hints.  Common keys:

        * ``"template"`` — template name for HTML export (default: ``"default"``)
        * ``"single_page"`` — write all pages to a single page in DOCX (bool)

    Raises
    ------
    :class:`ValueError`
        If the format is not supported.
    """
    opts = options or {}
    ext  = fmt or Path(path).suffix.lower()

    if ext == ".smdx":
        doc.save_to_smdx(path)
    elif ext == ".smf":
        doc.save_to_smf(path)
    elif ext == ".epub":
        _export_epub(doc, path)
    elif ext == ".docx":
        _export_docx(doc, path, opts)
    elif ext in (".odt",):
        _export_odt(doc, path, opts)
    elif ext in (".html", ".htm"):
        _export_html(doc, path, opts)
    elif ext == ".rtf":
        _export_rtf(doc, path)
    elif ext == ".txt":
        _export_txt(doc, path)
    elif ext == ".md":
        _export_via_pandoc(doc, path, "markdown")
    elif ext == ".pdf":
        _export_pdf(doc, path, opts)
    else:
        raise ValueError(f"Unsupported export format: '{ext}'")


# ---------------------------------------------------------------------------
# HTML5 exporter (single-file)
# ---------------------------------------------------------------------------

def _export_html(doc: ScanMasterDocument, path: str, opts: dict) -> None:
    """Export *doc* as a single self-contained HTML5 file."""
    template_name = opts.get("template", "default")
    pages_html: list[str] = []

    for idx, page in enumerate(doc.pages):
        plain = _rtf_to_plain(page.rtf_content or "")
        esc   = html.escape(plain)
        pg_html = (
            f'<section class="page" aria-label="Page {page.page_number}">\n'
            f"<pre class=\"page-content\">{esc}</pre>\n"
            f"</section>"
        )
        pages_html.append(pg_html)

    title_esc = html.escape(doc.title or "Scan Master Document")
    body      = "\n<hr/>\n".join(pages_html)

    full_html = f"""<!DOCTYPE html>
<html lang="{html.escape(getattr(doc, 'lang', 'en') or 'en')}">
<head>
  <meta charset="UTF-8"/>
  <meta name="viewport" content="width=device-width, initial-scale=1"/>
  <title>{title_esc}</title>
  <style>
    body {{ font-family: 'Times New Roman', serif; font-size: 13pt;
            line-height: 1.5; max-width: 900px; margin: 1em auto; padding: 0 1em; }}
    .page {{ margin-bottom: 2em; }}
    .page-content {{ white-space: pre-wrap; font-family: inherit; font-size: inherit; }}
    hr {{ border: 1px solid #ccc; margin: 2em 0; }}
  </style>
</head>
<body>
<h1>{title_esc}</h1>
{body}
</body>
</html>"""

    with open(path, "w", encoding="utf-8") as fh:
        fh.write(full_html)


# ---------------------------------------------------------------------------
# RTF exporter
# ---------------------------------------------------------------------------

def _export_rtf(doc: ScanMasterDocument, path: str) -> None:
    """Concatenate all pages' RTF content with ``\\page`` breaks."""
    header = (
        r"{\rtf1\ansi\deff0{\fonttbl"
        r"{\f0\froman\fcharset0 Times New Roman;}"
        r"{\f1\fswiss\fcharset0 Arial;}"
        r"{\f2\fmodern\fcharset0 Courier New;}}}"
    )
    parts: list[str] = []
    for idx, page in enumerate(doc.pages):
        rtf = page.rtf_content or r"{\rtf1\ansi }"
        # Strip outer RTF envelope; keep body content
        body = _strip_rtf_envelope(rtf)
        if idx > 0:
            parts.append(r"\page ")
        parts.append(body)

    combined = header[:-1] + "".join(parts) + "}"
    with open(path, "w", encoding="latin-1", errors="replace") as fh:
        fh.write(combined)


def _strip_rtf_envelope(rtf: str) -> str:
    """Remove the outer ``{\\rtf1 ... }`` wrapper, returning the body content."""
    rtf = rtf.strip()
    if rtf.startswith("{") and rtf.endswith("}"):
        inner = rtf[1:-1].strip()
        # Skip past header control words up to the first paragraph content
        # (crude but effective for joining pages)
        skip = 0
        while skip < len(inner) and inner[skip] in ("{", "\\"):
            # Skip a control word or group
            if inner[skip] == "{":
                depth = 1
                skip += 1
                while skip < len(inner) and depth > 0:
                    if inner[skip] == "{":
                        depth += 1
                    elif inner[skip] == "}":
                        depth -= 1
                    skip += 1
            elif inner[skip] == "\\":
                skip += 1
                while skip < len(inner) and (inner[skip].isalpha() or
                                              inner[skip].isdigit() or
                                              inner[skip] in "-"):
                    skip += 1
                if skip < len(inner) and inner[skip] == " ":
                    skip += 1
        return inner[skip:]
    return rtf


# ---------------------------------------------------------------------------
# Plain-text exporter
# ---------------------------------------------------------------------------

def _export_txt(doc: ScanMasterDocument, path: str) -> None:
    """Export all pages as plain text joined with form-feed characters."""
    parts: list[str] = []
    for page in doc.pages:
        parts.append(_rtf_to_plain(page.rtf_content or ""))

    with open(path, "w", encoding="utf-8") as fh:
        fh.write("\f".join(parts))


# ---------------------------------------------------------------------------
# EPUB 3 native exporter
# ---------------------------------------------------------------------------

_EPUB_MIME   = "application/epub+zip"
_OPF_NS      = "http://www.idpf.org/2007/opf"
_CONTAINER_XML = """\
<?xml version="1.0" encoding="UTF-8"?>
<container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container">
  <rootfiles>
    <rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/>
  </rootfiles>
</container>"""


def _export_epub(doc: ScanMasterDocument, path: str) -> None:
    """Export *doc* as a valid EPUB 3 archive."""
    now    = datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")
    uid    = str(uuid.uuid4())
    title  = html.escape(doc.title or "Untitled")
    author = html.escape(getattr(doc, "author", "") or "")
    lang   = getattr(doc, "lang", "en") or "en"
    pages  = doc.pages

    # Build XHTML content for each page
    xhtml_items: list[tuple[str, str]] = []   # (filename, xhtml_content)
    for idx, page in enumerate(pages):
        fname   = f"page_{idx + 1:04d}.xhtml"
        plain   = _rtf_to_plain(page.rtf_content or "")
        content = html.escape(plain)
        xhtml   = f"""\
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE html>
<html xmlns="http://www.w3.org/1999/xhtml" xml:lang="{lang}">
<head>
  <meta charset="UTF-8"/>
  <title>{title} — Page {page.page_number}</title>
  <link rel="stylesheet" type="text/css" href="../styles.css"/>
</head>
<body epub:type="bodymatter" xmlns:epub="http://www.idpf.org/2007/ops">
<article epub:type="chapter" aria-label="Page {page.page_number}">
<span epub:type="pagebreak" id="page-{page.page_number}"
      aria-label="Page {page.page_number}"/>
<pre class="page-content">{content}</pre>
</article>
</body>
</html>"""
        xhtml_items.append((fname, xhtml))

    # Build manifest items
    manifest_items = []
    for fname, _ in xhtml_items:
        item_id = Path(fname).stem
        manifest_items.append(
            f'    <item id="{item_id}" href="{fname}" media-type="application/xhtml+xml"/>'
        )
    manifest_items.append(
        '    <item id="ncx" href="toc.ncx" media-type="application/x-dtbncx+xml"/>'
    )
    manifest_items.append(
        '    <item id="css" href="../styles.css" media-type="text/css"/>'
    )

    # Build spine items
    spine_items = [
        f'    <itemref idref="{Path(fname).stem}"/>'
        for fname, _ in xhtml_items
    ]

    # OPF package document
    opf = f"""\
<?xml version="1.0" encoding="UTF-8"?>
<package xmlns="http://www.idpf.org/2007/opf" version="3.0"
         unique-identifier="uid" xml:lang="{lang}">
  <metadata xmlns:dc="http://purl.org/dc/elements/1.1/"
            xmlns:opf="http://www.idpf.org/2007/opf">
    <dc:identifier id="uid">{uid}</dc:identifier>
    <dc:title>{title}</dc:title>
    <dc:creator>{author}</dc:creator>
    <dc:language>{lang}</dc:language>
    <meta property="dcterms:modified">{now}</meta>
  </metadata>
  <manifest>
{chr(10).join(manifest_items)}
  </manifest>
  <spine toc="ncx">
{chr(10).join(spine_items)}
  </spine>
</package>"""

    # NCX navigation (EPUB 2 compat)
    nav_points = []
    for idx, page in enumerate(pages):
        fname  = f"page_{idx + 1:04d}.xhtml"
        nav_points.append(
            f'  <navPoint id="page{page.page_number}" playOrder="{idx + 1}">\n'
            f'    <navLabel><text>Page {page.page_number}</text></navLabel>\n'
            f'    <content src="{fname}"/>\n'
            f'  </navPoint>'
        )

    ncx = f"""\
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE ncx PUBLIC "-//NISO//DTD ncx 2005-1//EN"
  "http://www.daisy.org/z3986/2005/ncx-2005-1.dtd">
<ncx xmlns="http://www.daisy.org/z3986/2005/ncx/" version="2005-1" xml:lang="{lang}">
  <head>
    <meta name="dtb:uid" content="{uid}"/>
    <meta name="dtb:depth" content="1"/>
    <meta name="dtb:totalPageCount" content="{len(pages)}"/>
    <meta name="dtb:maxPageNumber" content="{len(pages)}"/>
  </head>
  <docTitle><text>{title}</text></docTitle>
  <navMap>
{chr(10).join(nav_points)}
  </navMap>
</ncx>"""

    # CSS stylesheet
    css = """\
body { font-family: 'Times New Roman', serif; font-size: 13pt; line-height: 1.5; }
.page-content { white-space: pre-wrap; }
"""

    # Write EPUB ZIP
    with zipfile.ZipFile(path, "w", compression=zipfile.ZIP_DEFLATED) as zf:
        # mimetype must be first and uncompressed
        zf.writestr(
            zipfile.ZipInfo("mimetype"),
            _EPUB_MIME,
            compress_type=zipfile.ZIP_STORED,
        )
        zf.writestr("META-INF/container.xml", _CONTAINER_XML)
        zf.writestr("OEBPS/content.opf",      opf)
        zf.writestr("OEBPS/toc.ncx",          ncx)
        zf.writestr("styles.css",             css)
        for fname, xhtml in xhtml_items:
            zf.writestr(f"OEBPS/{fname}", xhtml)


# ---------------------------------------------------------------------------
# DOCX faithful layout exporter (python-docx)
# ---------------------------------------------------------------------------

def _export_docx(doc: ScanMasterDocument, path: str, opts: dict) -> None:
    """Export *doc* as a DOCX file using ``python-docx``."""
    try:
        _export_docx_native(doc, path, opts)
    except ImportError:
        # python-docx not installed — fall back to Pandoc via RTF
        _export_via_pandoc(doc, path, "docx")


def _export_docx_native(doc: ScanMasterDocument, path: str, opts: dict) -> None:
    """``python-docx``-based DOCX exporter.

    Reads each page's ``rtf_content`` and reconstructs paragraph structure.
    Heading levels are detected from the RTF font-size markers emitted by
    :func:`scan_master.importer._blocks_to_rtf` (``\\fs48`` = Heading 1, etc.)
    so that a DOCX→Scan Master→DOCX round-trip preserves heading styles.
    """
    import docx  # type: ignore[import]
    from docx.shared import Pt, RGBColor

    # RTF font-size → heading level mapping (matches _blocks_to_rtf)
    _FS_TO_LEVEL = {48: 1, 40: 2, 32: 3, 28: 4, 24: 5, 20: 6}

    def _parse_rtf_blocks(rtf: str) -> list[dict]:
        r"""Extract paragraph records from RTF produced by _blocks_to_rtf.

        Each record is: ``{"style": str, "level": int, "text": str,
        "bold": bool, "italic": bool, "underline": bool}``.
        """
        records: list[dict] = []
        # Split at \par boundaries (each block ends with \par})
        para_re = re.compile(
            r"\{"
            r"(?P<ctrl>(?:\\[a-zA-Z]+[-\d]*\s*)+)"   # control words
            r"(?P<content>.*?)"                         # text content
            r"\\par\}",
            re.S,
        )
        for m in para_re.finditer(rtf):
            ctrl    = m.group("ctrl")
            content = m.group("content")

            # Determine heading level from \fsNN
            fs_m = re.search(r"\\fs(\d+)", ctrl)
            fs   = int(fs_m.group(1)) if fs_m else 24
            level = _FS_TO_LEVEL.get(fs, 0)

            # Detect paragraph type
            if r"\f1" in ctrl and level:        # Arial + big font → heading
                style = f"Heading {level}"
            elif r"\f2" in ctrl:                # Courier → code
                style = "No Spacing"            # closest built-in monospace style
            elif r"\li" in ctrl:                # indent → quote
                style = "Quote"
            else:
                style = "Normal"

            bold      = r"\b" in ctrl and r"\b0" not in ctrl
            italic    = r"\i" in ctrl and r"\i0" not in ctrl
            underline = r"\ul" in ctrl and r"\ulnone" not in ctrl

            # Strip residual RTF control sequences from content
            text = re.sub(r"\{[^{}]*\}", "", content)   # nested groups
            text = re.sub(r"\\u(\d+)\?", lambda x: chr(int(x.group(1))), text)
            text = re.sub(r"\\['`][0-9a-fA-F]{2}", "", text)
            text = re.sub(r"\\[a-zA-Z]+[-\d]*\s?", "", text)
            text = re.sub(r"[{}\\]", "", text).strip()

            if text or style != "Normal":
                records.append({
                    "style": style, "level": level,
                    "text": text,
                    "bold": bold, "italic": italic, "underline": underline,
                })
        return records

    wdoc = docx.Document()
    wdoc.core_properties.title  = doc.title or ""
    wdoc.core_properties.author = getattr(doc, "author", "") or ""

    for idx, page in enumerate(doc.pages):
        if idx > 0:
            wdoc.add_page_break()

        rtf = page.rtf_content or ""
        if not rtf.strip().startswith("{"):
            # Not RTF — add as plain text
            for line in rtf.splitlines():
                s = line.strip()
                wdoc.add_paragraph(s) if s else wdoc.add_paragraph("")
            continue

        records = _parse_rtf_blocks(rtf)
        if not records:
            # Fallback: strip RTF and dump as plain paragraphs
            plain = _rtf_to_plain(rtf)
            for line in plain.splitlines():
                s = line.strip()
                wdoc.add_paragraph(s) if s else wdoc.add_paragraph("")
            continue

        for rec in records:
            style   = rec["style"]
            text    = rec["text"]
            bold    = rec["bold"]
            italic  = rec["italic"]
            ul      = rec["underline"]

            try:
                para = wdoc.add_paragraph(style=style)
            except KeyError:
                para = wdoc.add_paragraph()

            if not text:
                continue

            run = para.add_run(text)
            # Only apply explicit formatting for Normal paragraphs;
            # heading styles already embed bold/size via the style definition.
            if style == "Normal":
                if bold:
                    run.bold = True
                if italic:
                    run.italic = True
                if ul:
                    run.underline = True

    wdoc.save(path)


# ---------------------------------------------------------------------------
# ODT exporter (odfpy with Pandoc fallback)
# ---------------------------------------------------------------------------

def _export_odt(doc: ScanMasterDocument, path: str, opts: dict) -> None:
    """Export *doc* as an ODT file using ``odfpy``; falls back to Pandoc."""
    try:
        _export_odt_native(doc, path, opts)
    except ImportError:
        _export_via_pandoc(doc, path, "odt")


def _export_odt_native(doc: ScanMasterDocument, path: str, opts: dict) -> None:
    """``odfpy``-based ODT exporter."""
    from odf.opendocument import OpenDocumentText  # type: ignore[import]
    from odf.style import Style, TextProperties, ParagraphProperties  # type: ignore[import]
    from odf.text import H, P, Span  # type: ignore[import]

    odf_doc = OpenDocumentText()

    # Define built-in styles
    def _make_text_style(name: str, parent: str = "", bold: bool = False,
                         italic: bool = False, size_pt: int = 12) -> Style:
        s = Style(name=name, family="paragraph")
        if parent:
            s.setAttribute("style:parent-style-name", parent)
        tp = TextProperties()
        if bold:
            tp.setAttribute("fo:font-weight", "bold")
        if italic:
            tp.setAttribute("fo:font-style", "italic")
        tp.setAttribute("fo:font-size", f"{size_pt}pt")
        s.addElement(tp)
        return s

    heading_sizes = {1: 24, 2: 20, 3: 16, 4: 14, 5: 13, 6: 12}
    for lvl, sz in heading_sizes.items():
        odf_doc.styles.addElement(
            _make_text_style(f"Heading_20_{lvl}", bold=True, size_pt=sz)
        )
    odf_doc.styles.addElement(_make_text_style("Normal_20_Text", size_pt=12))
    odf_doc.styles.addElement(_make_text_style("Code_20_Text", size_pt=10))
    odf_doc.styles.addElement(
        _make_text_style("Quotations", italic=True, size_pt=12)
    )

    def _add_para(text: str, style_name: str = "Normal_20_Text") -> None:
        p = P(stylename=style_name)
        if text:
            p.addText(text)
        odf_doc.text.addElement(p)

    def _add_heading(text: str, level: int) -> None:
        h = H(outlinelevel=level, stylename=f"Heading_20_{level}")
        h.addText(text)
        odf_doc.text.addElement(h)

    for page_idx, page in enumerate(doc.pages):
        if page_idx > 0:
            # Page break paragraph
            pb_style = Style(name=f"PageBreak{page_idx}", family="paragraph")
            pp = ParagraphProperties()
            pp.setAttribute("fo:break-before", "page")
            pb_style.addElement(pp)
            odf_doc.styles.addElement(pb_style)
            _add_para("", f"PageBreak{page_idx}")

        rtf = page.rtf_content or ""
        plain = _rtf_to_plain(rtf)

        # Parse RTF blocks to detect headings (same approach as _export_docx_native)
        if rtf.strip().startswith("{"):
            heading_re = re.compile(
                r"\{\\f1\\fs(\d+)\\b\s*(.*?)\\b0\\par\}", re.S
            )
            para_re = re.compile(
                r"\{\\f0\\fs24\s+(.*?)\\par\}", re.S
            )
            code_re = re.compile(
                r"\{\\f2\\fs20\s+(.*?)\\par\}", re.S
            )
            used_positions: set[int] = set()
            blocks_ordered: list[tuple[int, str, str, int]] = []  # (pos, type, text, level)

            for m in heading_re.finditer(rtf):
                fs   = int(m.group(1))
                lvl  = {48: 1, 40: 2, 32: 3, 28: 4, 24: 5, 20: 6}.get(fs, 1)
                text = re.sub(r"\\[a-zA-Z]+[-\d]*\s?", "", m.group(2)).strip()
                text = re.sub(r"\{[^{}]*\}", "", text).strip()
                blocks_ordered.append((m.start(), "heading", text, lvl))
                used_positions.add(m.start())
            for m in code_re.finditer(rtf):
                text = re.sub(r"\\[a-zA-Z]+[-\d]*\s?", "", m.group(1)).strip()
                blocks_ordered.append((m.start(), "code", text, 0))
                used_positions.add(m.start())
            for m in para_re.finditer(rtf):
                if m.start() not in used_positions:
                    text = re.sub(r"\\[a-zA-Z]+[-\d]*\s?", "", m.group(1)).strip()
                    text = re.sub(r"\\u(\d+)\?", lambda x: chr(int(x.group(1))), text)
                    blocks_ordered.append((m.start(), "paragraph", text, 0))

            blocks_ordered.sort(key=lambda x: x[0])
            for _, btype, text, level in blocks_ordered:
                if not text:
                    continue
                if btype == "heading":
                    _add_heading(text, max(1, min(level, 6)))
                elif btype == "code":
                    _add_para(text, "Code_20_Text")
                else:
                    _add_para(text)
        else:
            # Not RTF — add each line as a paragraph
            for line in plain.splitlines():
                _add_para(line.strip())

    odf_doc.save(path)


# ---------------------------------------------------------------------------
# Pandoc-based exporters (fallback)
# ---------------------------------------------------------------------------

def _export_via_pandoc(doc: ScanMasterDocument, path: str, to_fmt: str) -> None:
    """Export *doc* to *path* via Pandoc.  Joins pages as RTF then converts."""
    import tempfile
    try:
        import pypandoc  # type: ignore[import]
    except ImportError as exc:
        raise ValueError(
            f"Pandoc export requires 'pypandoc'. Install it with: pip install pypandoc"
        ) from exc

    # Write combined RTF to a temp file
    with tempfile.NamedTemporaryFile(suffix=".rtf", delete=False, mode="w",
                                     encoding="latin-1", errors="replace") as tmp:
        _write_combined_rtf(doc, tmp)
        tmp_path = tmp.name

    try:
        pypandoc.convert_file(tmp_path, to_fmt, outputfile=path)
    finally:
        try:
            os.unlink(tmp_path)
        except OSError:
            pass


def _write_combined_rtf(doc: ScanMasterDocument, fh) -> None:
    """Write all pages as a single RTF document to *fh*."""
    header = (
        r"{\rtf1\ansi\deff0{\fonttbl"
        r"{\f0\froman\fcharset0 Times New Roman;}"
        r"{\f1\fswiss\fcharset0 Arial;}"
        r"{\f2\fmodern\fcharset0 Courier New;}}"
    )
    fh.write(header)
    for idx, page in enumerate(doc.pages):
        if idx > 0:
            fh.write(r"\page ")
        rtf  = page.rtf_content or r"{\rtf1\ansi }"
        body = _strip_rtf_envelope(rtf)
        fh.write(body)
    fh.write("}")


def _strip_rtf_envelope(rtf: str) -> str:
    """Remove the outer ``{\\rtf1 … }`` wrapper, returning the body."""
    rtf = rtf.strip()
    if not (rtf.startswith("{") and rtf.endswith("}")):
        return rtf
    inner = rtf[1:-1].strip()
    # Skip header groups ({\\fonttbl …}, {\\colortbl …}) and leading control words
    skip = 0
    while skip < len(inner):
        ch = inner[skip]
        if ch == "{":
            depth = 1; skip += 1
            while skip < len(inner) and depth > 0:
                if inner[skip] == "{":
                    depth += 1
                elif inner[skip] == "}":
                    depth -= 1
                skip += 1
        elif ch == "\\":
            skip += 1
            while skip < len(inner) and (inner[skip].isalpha() or inner[skip] in "-0123456789"):
                skip += 1
            if skip < len(inner) and inner[skip] == " ":
                skip += 1
        else:
            break
    return inner[skip:]


# ---------------------------------------------------------------------------
# PDF exporter
# ---------------------------------------------------------------------------

def _export_pdf(doc: ScanMasterDocument, path: str, opts: dict) -> None:
    """Export *doc* to PDF via Pandoc (recommended) or ReportLab (fallback)."""
    try:
        _export_via_pandoc(doc, path, "pdf")
        return
    except Exception:
        pass

    # ReportLab fallback
    try:
        _export_pdf_reportlab(doc, path)
    except ImportError as exc:
        raise ValueError(
            "PDF export requires Pandoc (pypandoc) or ReportLab. "
            "Install: pip install pypandoc  OR  pip install reportlab"
        ) from exc


def _export_pdf_reportlab(doc: ScanMasterDocument, path: str) -> None:
    """Export *doc* to PDF using ReportLab."""
    from reportlab.lib.pagesizes import A4          # type: ignore[import]
    from reportlab.lib.styles    import getSampleStyleSheet  # type: ignore[import]
    from reportlab.platypus      import (           # type: ignore[import]
        SimpleDocTemplate, Paragraph, PageBreak, Spacer,
    )
    from reportlab.lib.units import cm              # type: ignore[import]

    pdf_doc = SimpleDocTemplate(path, pagesize=A4)
    styles  = getSampleStyleSheet()
    story   = []

    for idx, page in enumerate(doc.pages):
        if idx > 0:
            story.append(PageBreak())
        plain = _rtf_to_plain(page.rtf_content or "")
        for line in plain.splitlines():
            s = line.strip()
            if s:
                story.append(Paragraph(s, styles["Normal"]))
            else:
                story.append(Spacer(1, 0.2 * cm))

    pdf_doc.build(story)
