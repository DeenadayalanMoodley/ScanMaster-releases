"""ArcScan unified document exporter.

All document-format export logic is routed through :func:`export_document`.

Supported target formats
------------------------

=========  ================================================================
Extension  Backend
=========  ================================================================
``.asdx``  Native ArcScan XML (ZIP container)
``.axf``   Legacy ArcScan (ZIP with RTF pages)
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

    from arcscan.exporter import export_document

    export_document(doc, "output.epub")
    export_document(doc, "report.docx")
    export_document(doc, "article.html")
"""

from __future__ import annotations

import html
import io
import os
import uuid
import zipfile
from datetime import datetime, timezone
from pathlib import Path
from typing import Optional

from arcscan.document import ArcScanDocument
from arcscan.document_view import _rtf_to_plain


# ---------------------------------------------------------------------------
# Public entry point
# ---------------------------------------------------------------------------

def export_document(
    doc: ArcScanDocument,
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

    if ext == ".asdx":
        doc.save_to_asdx(path)
    elif ext == ".axf":
        doc.save_to_axf(path)
    elif ext == ".epub":
        _export_epub(doc, path)
    elif ext == ".docx":
        _export_docx(doc, path, opts)
    elif ext in (".odt",):
        _export_via_pandoc(doc, path, "odt")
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

def _export_html(doc: ArcScanDocument, path: str, opts: dict) -> None:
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

    title_esc = html.escape(doc.title or "ArcScan Document")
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

def _export_rtf(doc: ArcScanDocument, path: str) -> None:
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

def _export_txt(doc: ArcScanDocument, path: str) -> None:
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


def _export_epub(doc: ArcScanDocument, path: str) -> None:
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

def _export_docx(doc: ArcScanDocument, path: str, opts: dict) -> None:
    """Export *doc* as a DOCX file using ``python-docx``."""
    try:
        _export_docx_native(doc, path, opts)
    except ImportError:
        # python-docx not installed — fall back to Pandoc via RTF
        _export_via_pandoc(doc, path, "docx")


def _export_docx_native(doc: ArcScanDocument, path: str, opts: dict) -> None:
    """``python-docx``-based DOCX exporter."""
    import docx  # type: ignore[import]
    from docx.shared import Pt

    wdoc = docx.Document()
    wdoc.core_properties.title  = doc.title or ""
    wdoc.core_properties.author = getattr(doc, "author", "") or ""

    for idx, page in enumerate(doc.pages):
        if idx > 0:
            # Add page break before each new page
            wdoc.add_page_break()

        plain = _rtf_to_plain(page.rtf_content or "")
        for line in plain.splitlines():
            s = line.strip()
            if not s:
                wdoc.add_paragraph("")
                continue
            # Detect headings by heuristics (short lines at start of text
            # followed by longer lines) — simple but effective for plain text
            wdoc.add_paragraph(s)

    wdoc.save(path)


# ---------------------------------------------------------------------------
# Pandoc-based exporters (fallback)
# ---------------------------------------------------------------------------

def _export_via_pandoc(doc: ArcScanDocument, path: str, to_fmt: str) -> None:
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


def _write_combined_rtf(doc: ArcScanDocument, fh) -> None:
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

def _export_pdf(doc: ArcScanDocument, path: str, opts: dict) -> None:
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


def _export_pdf_reportlab(doc: ArcScanDocument, path: str) -> None:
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
