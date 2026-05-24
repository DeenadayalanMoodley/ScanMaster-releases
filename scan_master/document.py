"""Scan Master document model.

An :class:`ScanMasterDocument` is a sequence of :class:`DocumentPage` objects.
Each page holds an optional scanned/imported image (:class:`PIL.Image.Image`
or ``None``) plus the editable RTF content string for its text region.

Two on-disk formats are supported:

``.smf`` (legacy) — a ZIP archive containing::

    metadata.xml          document metadata (title, author, page count, …)
    pages/1.rtf           RTF content for page 1
    pages/2.rtf           RTF content for page 2
    …
    images/1.png          scanned image for page 1 (absent if no image)
    images/2.png
    …

``.smdx`` (native XML, default for Save As) — a ZIP archive containing::

    [Content_Types].xml   MIME type declarations
    _rels/.rels           package-level relationships
    document.xml          full DOM — metadata, styles, page layout, all content
    document.xml.rels     relationships to images and templates
    images/page_001.png   scanned page images
    images/page_002.png
    …
    templates/            XSLT accessibility stylesheets

RTF and plain-text files can also be imported; each paragraph section
becomes a separate :class:`DocumentPage`.
"""

from __future__ import annotations

import io
import os
import zipfile
from dataclasses import dataclass, field
from datetime import datetime, timezone
from pathlib import Path
from typing import TYPE_CHECKING

if TYPE_CHECKING:
    from PIL.Image import Image as PILImage
    import scan_master.dom as dom_module


# Minimal blank RTF document header (valid for RICHEDIT50W LoadFile / EM_STREAMIN).
BLANK_RTF = r"{\rtf1\ansi\deff0{\fonttbl{\f0 Times New Roman;}}{\colortbl ;}\pard\plain }"


@dataclass
class DocumentPage:
    """A single page within an :class:`ScanMasterDocument`.

    Attributes
    ----------
    page_number : int
        1-based display page number.
    image : PIL.Image or None
        Scanned or imported image, or ``None`` for text-only pages.
    rtf_content : str
        RTF string for the editable text region.  Defaults to a minimal
        valid RTF document so RICHEDIT50W can load it without error.
    ocr_language : str
        Tesseract language code string (e.g. ``"eng"`` or ``"eng+afr"``).
    is_dirty : bool
        ``True`` if the page has unsaved changes.
    layout_blocks : dict
        Structured layout detection results from the last OCR or PDF import.
        Shape: ``{"mediabox": (w, h), "text_blocks": [...], "image_blocks": [...], "drawings": [...]}``.
        Not persisted to SMF (derived on import/OCR).
    """

    page_number: int
    image: "PILImage | None" = None
    rtf_content: str = BLANK_RTF
    ocr_language: str = "eng"
    is_dirty: bool = False
    layout_blocks: dict = field(default_factory=dict)


class ScanMasterDocument:
    """A multi-page document composed of :class:`DocumentPage` objects.

    Manages the page list, tracks the current page index, and handles
    serialisation to / deserialisation from the ``.smf`` ZIP format.
    """

    def __init__(self, title: str = "Untitled") -> None:
        self.path: str | None = None
        self.title: str = title
        self.pages: list[DocumentPage] = []
        self.current_page_index: int = 0
        self.header_text: str = ""
        self.footer_text: str = ""
        self._created = datetime.now(timezone.utc).isoformat()
        self._modified = self._created
        # DOM for the new XML format (None until first save/load of .smdx)
        self.dom: "dom_module.Document | None" = None

        # Start with one blank page.
        self.add_page()

    # ------------------------------------------------------------------
    # Page management
    # ------------------------------------------------------------------

    def add_page(
        self,
        image: "PILImage | None" = None,
        rtf: str = BLANK_RTF,
        ocr_language: str = "eng",
    ) -> DocumentPage:
        """Append a new page and return it."""
        page = DocumentPage(
            page_number=len(self.pages) + 1,
            image=image,
            rtf_content=rtf,
            ocr_language=ocr_language,
        )
        self.pages.append(page)
        self._renumber()
        return page

    def insert_page(
        self,
        index: int,
        image: "PILImage | None" = None,
        rtf: str = BLANK_RTF,
        ocr_language: str = "eng",
    ) -> DocumentPage:
        """Insert a new page at *index* (0-based) and return it."""
        index = max(0, min(index, len(self.pages)))
        page = DocumentPage(
            page_number=index + 1,
            image=image,
            rtf_content=rtf,
            ocr_language=ocr_language,
        )
        self.pages.insert(index, page)
        self._renumber()
        return page

    def delete_page(self, index: int) -> None:
        """Delete the page at *index*.  At least one page is always kept."""
        if len(self.pages) <= 1:
            # Reset the single page to blank instead of deleting it.
            self.pages[0].image = None
            self.pages[0].rtf_content = BLANK_RTF
            self.pages[0].is_dirty = True
            return
        index = max(0, min(index, len(self.pages) - 1))
        del self.pages[index]
        self._renumber()
        if self.current_page_index >= len(self.pages):
            self.current_page_index = len(self.pages) - 1

    def move_page(self, from_idx: int, to_idx: int) -> None:
        """Move the page at *from_idx* to *to_idx*."""
        n = len(self.pages)
        if from_idx == to_idx or not (0 <= from_idx < n) or not (0 <= to_idx < n):
            return
        page = self.pages.pop(from_idx)
        self.pages.insert(to_idx, page)
        self._renumber()
        # Keep current_page_index pointing at the same page.
        if self.current_page_index == from_idx:
            self.current_page_index = to_idx
        elif from_idx < self.current_page_index <= to_idx:
            self.current_page_index -= 1
        elif to_idx <= self.current_page_index < from_idx:
            self.current_page_index += 1

    def copy_page(self, index: int) -> DocumentPage:
        """Insert a copy of page *index* immediately after it and return it."""
        src = self.pages[index]
        img_copy = None
        if src.image is not None:
            try:
                img_copy = src.image.copy()
            except Exception:
                img_copy = None
        new_page = DocumentPage(
            page_number=index + 2,
            image=img_copy,
            rtf_content=src.rtf_content,
            ocr_language=src.ocr_language,
            is_dirty=True,
        )
        self.pages.insert(index + 1, new_page)
        self._renumber()
        return new_page

    def _renumber(self) -> None:
        for i, page in enumerate(self.pages):
            page.page_number = i + 1

    # ------------------------------------------------------------------
    # Properties
    # ------------------------------------------------------------------

    @property
    def current_page(self) -> DocumentPage | None:
        if not self.pages:
            return None
        return self.pages[self.current_page_index]

    @property
    def page_count(self) -> int:
        return len(self.pages)

    def is_dirty(self) -> bool:
        return any(p.is_dirty for p in self.pages)

    # ------------------------------------------------------------------
    # Serialisation — SMF format (ZIP)
    # ------------------------------------------------------------------

    def save_to_smf(self, path: str) -> bool:
        """Save to an ``.smf`` ZIP archive.  Returns ``True`` on success."""
        self._modified = datetime.now(timezone.utc).isoformat()
        try:
            with zipfile.ZipFile(path, "w", compression=zipfile.ZIP_DEFLATED) as zf:
                # Metadata
                zf.writestr("metadata.xml", self._build_metadata_xml())
                # Pages
                for page in self.pages:
                    n = page.page_number
                    zf.writestr(f"pages/{n}.rtf", page.rtf_content.encode("utf-8", errors="replace"))
                    if page.image is not None:
                        buf = io.BytesIO()
                        page.image.save(buf, format="PNG")
                        zf.writestr(f"images/{n}.png", buf.getvalue())
            self.path = path
            self.title = Path(path).stem
            for page in self.pages:
                page.is_dirty = False
            return True
        except Exception:
            return False

    def load_from_smf(self, path: str) -> bool:
        """Load from an ``.smf`` ZIP archive.  Returns ``True`` on success."""
        try:
            with zipfile.ZipFile(path, "r") as zf:
                names = set(zf.namelist())

                # Collect page RTF files.
                page_rtf: dict[int, str] = {}
                page_img: dict[int, "PILImage"] = {}

                for name in names:
                    if name.startswith("pages/") and name.endswith(".rtf"):
                        n = int(Path(name).stem)
                        page_rtf[n] = zf.read(name).decode("utf-8", errors="replace")
                    elif name.startswith("images/") and name.endswith(".png"):
                        n = int(Path(name).stem)
                        try:
                            from PIL import Image
                            page_img[n] = Image.open(io.BytesIO(zf.read(name)))
                        except Exception:
                            pass

                if not page_rtf:
                    return False

                self.pages = []
                for n in sorted(page_rtf.keys()):
                    self.pages.append(DocumentPage(
                        page_number=n,
                        image=page_img.get(n),
                        rtf_content=page_rtf[n],
                    ))

            self.path = path
            self.title = Path(path).stem
            self.current_page_index = 0
            return True
        except Exception:
            return False

    # ------------------------------------------------------------------
    # Serialisation — SMDX format (ZIP + XML DOM)
    # ------------------------------------------------------------------

    def save_to_smdx(self, path: str) -> bool:
        """Save the document to an ``.smdx`` ZIP archive.

        The archive contains:
        - ``[Content_Types].xml``
        - ``_rels/.rels``
        - ``document.xml``  (full DOM)
        - ``document.xml.rels``
        - ``images/page_NNN.png``  (one per page with an image)
        - ``templates/*.xsl``  (bundled accessibility stylesheets)

        Returns ``True`` on success.
        """
        import scan_master.dom as dom_module

        self._modified = datetime.now(timezone.utc).isoformat()

        try:
            # Build DOM from current RTF pages if we don't have one yet.
            dom = self._build_or_update_dom(dom_module)

            with zipfile.ZipFile(path, "w", compression=zipfile.ZIP_DEFLATED) as zf:
                # [Content_Types].xml
                zf.writestr("[Content_Types].xml", _SMDX_CONTENT_TYPES)
                # _rels/.rels
                zf.writestr("_rels/.rels", _SMDX_RELS)
                # document.xml.rels
                zf.writestr("document.xml.rels", self._build_smdx_doc_rels(dom))
                # Images
                for i, page in enumerate(self.pages):
                    if page.image is not None:
                        img_name = f"images/page_{i+1:03d}.png"
                        buf = io.BytesIO()
                        page.image.save(buf, format="PNG")
                        zf.writestr(img_name, buf.getvalue())
                        # Update image_path in DOM page
                        if i < len(dom.pages):
                            dom.pages[i].image_path = img_name
                # Templates (bundle built-in XSLT stylesheets)
                _bundle_templates(zf)
                # document.xml — write last so image paths are already updated
                xml_str = dom_module.document_to_string(dom)
                zf.writestr("document.xml", xml_str.encode("utf-8"))

            self.path = path
            self.title = Path(path).stem
            self.dom = dom
            for page in self.pages:
                page.is_dirty = False
            return True
        except Exception:
            return False

    def load_from_smdx(self, path: str) -> bool:
        """Load a document from an ``.smdx`` ZIP archive.

        Populates ``self.pages`` from the DOM; also builds backward-compatible
        ``rtf_content`` for each page via :func:`dom.page_to_rtf` so that
        the RICHEDIT50W editor can display the content immediately.

        Returns ``True`` on success.
        """
        import scan_master.dom as dom_module

        try:
            with zipfile.ZipFile(path, "r") as zf:
                names = set(zf.namelist())

                # Parse document.xml
                if "document.xml" not in names:
                    return False
                xml_bytes = zf.read("document.xml")
                dom = dom_module.document_from_string(xml_bytes.decode("utf-8", errors="replace"))

                # Build DocumentPage list from DOM pages
                self.pages = []
                for i, dom_page in enumerate(dom.pages):
                    # Generate backward-compatible RTF
                    try:
                        rtf = dom_module.page_to_rtf(dom_page, dom.styles)
                    except Exception:
                        rtf = BLANK_RTF

                    # Load image from ZIP if referenced
                    img = None
                    img_path = dom_page.image_path
                    if img_path and img_path in names:
                        try:
                            from PIL import Image
                            img = Image.open(io.BytesIO(zf.read(img_path)))
                        except Exception:
                            img = None

                    doc_page = DocumentPage(
                        page_number=dom_page.number,
                        image=img,
                        rtf_content=rtf,
                        is_dirty=False,
                    )
                    self.pages.append(doc_page)

            if not self.pages:
                return False

            self.path = path
            self.title = Path(path).stem
            self.current_page_index = 0
            self.dom = dom
            return True
        except Exception:
            return False

    def _build_or_update_dom(self, dom_module) -> "dom_module.Document":
        """Build or refresh the DOM from the current RTF pages.

        If ``self.dom`` already exists (from a previous load/save), updates
        it in-place for any dirty pages.  Otherwise builds a fresh DOM.
        """
        if self.dom is None:
            # Build fresh DOM
            doc = dom_module.Document(
                title=self.title,
                created_at=self._created,
                modified_at=self._modified,
            )
            for i, page in enumerate(self.pages):
                dom_page = dom_module.page_from_rtf(page.rtf_content, page_number=i + 1)
                doc.pages.append(dom_page)
            self.dom = doc

        # Update metadata timestamps
        self.dom.title = self.title
        self.dom.modified_at = self._modified

        # Refresh dirty pages
        for i, page in enumerate(self.pages):
            if page.is_dirty and i < len(self.dom.pages):
                try:
                    self.dom.pages[i] = dom_module.page_from_rtf(
                        page.rtf_content, page_number=page.page_number
                    )
                except Exception:
                    pass

        # Ensure DOM page list length matches document page list
        while len(self.dom.pages) < len(self.pages):
            idx = len(self.dom.pages)
            try:
                self.dom.pages.append(
                    dom_module.page_from_rtf(
                        self.pages[idx].rtf_content,
                        page_number=self.pages[idx].page_number,
                    )
                )
            except Exception:
                self.dom.pages.append(dom_module.Page(number=idx + 1))

        # Trim excess DOM pages
        del self.dom.pages[len(self.pages):]

        return self.dom

    def _build_smdx_doc_rels(self, dom) -> str:
        """Build ``document.xml.rels`` with image relationships."""
        lines = ['<?xml version="1.0" encoding="UTF-8"?>',
                 '<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">']
        for i, page in enumerate(dom.pages):
            if page.image_path:
                lines.append(
                    f'  <Relationship Id="rId{i+1}" '
                    f'Type="http://scanmaster.app/ns/relationships/image" '
                    f'Target="{page.image_path}"/>'
                )
        lines.append('</Relationships>')
        return "\n".join(lines)

    def export_rtf(self, path: str) -> bool:
        """Concatenate all pages with ``\\page`` RTF markers and save as RTF."""
        try:
            parts = []
            for i, page in enumerate(self.pages):
                rtf = page.rtf_content.strip()
                if i > 0:
                    # Strip the RTF header from subsequent pages and prepend \\page.
                    body = _strip_rtf_header(rtf)
                    parts.append("\\page\n" + body)
                else:
                    parts.append(rtf)
            combined = "\n".join(parts)
            Path(path).write_text(combined, encoding="utf-8", errors="replace")
            return True
        except Exception:
            return False

    # ------------------------------------------------------------------
    # Import helpers
    # ------------------------------------------------------------------

    @classmethod
    def from_rtf_file(cls, path: str) -> "ScanMasterDocument | None":
        """Create a document from a single RTF file (one page)."""
        try:
            content = Path(path).read_text(encoding="utf-8", errors="replace")
            doc = cls(title=Path(path).stem)
            doc.pages = []
            doc.add_page(rtf=content)
            doc.path = None  # Not an SMF file; must be saved as SMF.
            return doc
        except Exception:
            return None

    @classmethod
    def from_txt_file(cls, path: str) -> "ScanMasterDocument | None":
        """Create a document from a plain-text file (one page, plain text)."""
        try:
            text = Path(path).read_text(encoding="utf-8", errors="replace")
            doc = cls(title=Path(path).stem)
            doc.pages = []
            doc.add_page(rtf=_plain_text_to_rtf(text))
            return doc
        except Exception:
            return None

    @classmethod
    def from_pandoc(cls, path: str) -> "ScanMasterDocument | None":
        """Import a file via pypandoc (DOCX, ODT, HTML, …) and split into pages.

        Each ``\\page`` marker in the converted RTF becomes a separate
        :class:`DocumentPage`.  Returns ``None`` if pypandoc or Pandoc is not
        available, or if conversion fails.
        """
        try:
            import pypandoc  # type: ignore[import]
            pandoc_bin = _find_pandoc()
            if pandoc_bin:
                pypandoc.ensure_pandoc_installed = lambda *a, **kw: None
                os.environ.setdefault("PYPANDOC_PANDOC", pandoc_bin)
            rtf = pypandoc.convert_file(path, "rtf")
        except Exception:
            return None
        pages_rtf = _split_rtf_at_page_breaks(rtf)
        if not pages_rtf:
            return None
        doc = cls(title=Path(path).stem)
        doc.pages = []
        for page_rtf in pages_rtf:
            doc.add_page(rtf=page_rtf)
        return doc

    @staticmethod
    def pdf_check_text(path: str) -> tuple[int, int]:
        """Return ``(total_pages, pages_with_text)`` for a PDF.

        A page is counted as having extractable text when it has ≥ 50
        characters after stripping whitespace.  Returns ``(0, 0)`` if
        PyMuPDF is unavailable or the file cannot be opened.
        """
        try:
            import fitz  # type: ignore[import]
            doc = fitz.open(path)
            total = len(doc)
            with_text = sum(
                1 for p in doc if len(p.get_text("text").strip()) >= 50
            )
            doc.close()
            return total, with_text
        except Exception:
            return 0, 0

    @classmethod
    def from_pdf_with_options(
        cls,
        path: str,
        method: str = "auto",
        ocr_engine: str = "tesseract",
        ocr_lang: str = "eng",
        dpi: int = 150,
        progress_callback=None,
    ) -> "ScanMasterDocument | None":
        """Import a PDF with user-specified text-extraction method.

        Parameters
        ----------
        method:
            ``"auto"`` — text extraction when available, else OCR.
            ``"text"`` — always use PyMuPDF text extraction.
            ``"tesseract"`` — always OCR with Tesseract.
            ``"paddle"`` — always OCR with PaddleOCR.
        ocr_engine:
            Fallback engine for ``"auto"`` mode (``"tesseract"`` or ``"paddle"``).
        ocr_lang:
            Tesseract language code (e.g. ``"eng"``).
        dpi:
            Render resolution for page images (75 / 150 / 300).
        progress_callback:
            Optional ``callable(current_page: int, total: int)`` called for
            each page processed.  Runs on the caller's thread.
        """
        try:
            import fitz  # type: ignore[import]
        except ImportError:
            return None
        try:
            doc_pdf = fitz.open(path)
        except Exception:
            return None

        from scan_master.ocr_utils import ocr_image, detect_pdf_page_elements

        scale = dpi / 72.0
        doc = cls(title=Path(path).stem)
        doc.pages = []
        total = len(doc_pdf)

        for page_num, pdf_page in enumerate(doc_pdf):
            if progress_callback is not None:
                try:
                    progress_callback(page_num + 1, total)
                except Exception:
                    pass

            # Render page to a PIL image (always attempt, even if OCR/text fails)
            img = None
            try:
                mat = fitz.Matrix(scale, scale)
                pix = pdf_page.get_pixmap(matrix=mat)
                try:
                    from PIL import Image
                    img = Image.frombytes("RGB", [pix.width, pix.height], pix.samples)
                except Exception:
                    img = None
            except Exception:
                img = None

            # Extract or recognise text (errors here must NOT discard the image)
            text = ""
            try:
                elements      = detect_pdf_page_elements(pdf_page)
                extracted_text = pdf_page.get_text("text")
                page_has_text  = len(extracted_text.strip()) >= 50

                if method == "text":
                    text = extracted_text
                elif method == "tesseract":
                    text = ocr_image(img, "tesseract", ocr_lang) if img else extracted_text
                elif method == "paddle":
                    text = ocr_image(img, "paddle", ocr_lang) if img else extracted_text
                else:  # "auto"
                    if page_has_text:
                        text = extracted_text
                    else:
                        text = ocr_image(img, ocr_engine, ocr_lang) if img else ""
            except Exception:
                elements = {}   # layout info optional — safe to skip on error

            # Always add the page; the rendered image is preserved even if text failed
            page = doc.add_page(image=img, rtf=_plain_text_to_rtf(text))
            page.layout_blocks = elements

        doc_pdf.close()
        return doc

    @classmethod
    def from_pdf_pymupdf(cls, path: str) -> "ScanMasterDocument | None":
        """Import a PDF via PyMuPDF using text extraction (fast path).

        Each PDF page becomes one :class:`DocumentPage`.  Delegates to
        :meth:`from_pdf_with_options` with ``method="text"``.
        Returns ``None`` if PyMuPDF is unavailable.
        """
        return cls.from_pdf_with_options(path, method="text")

    def export_via_pandoc(self, path: str, to_format: str) -> bool:
        """Export all pages to *path* via pypandoc.

        *to_format* is a Pandoc output format name: ``"docx"``, ``"odt"``,
        ``"html"``, ``"pdf"``, etc.  Returns ``True`` on success.
        """
        try:
            import pypandoc  # type: ignore[import]
            pandoc_bin = _find_pandoc()
            if pandoc_bin:
                os.environ.setdefault("PYPANDOC_PANDOC", pandoc_bin)
            combined = self._build_combined_rtf()
            pypandoc.convert_text(
                combined,
                to_format,
                format="rtf",
                outputfile=path,
                extra_args=["--wrap=none"],
            )
            return True
        except Exception:
            return False

    def _build_combined_rtf(self) -> str:
        """Concatenate all pages with ``\\page`` markers into one RTF string."""
        parts = []
        for i, page in enumerate(self.pages):
            rtf = page.rtf_content.strip()
            if i > 0:
                parts.append("\\page\n" + _strip_rtf_header(rtf))
            else:
                parts.append(rtf)
        return "\n".join(parts)

    # ------------------------------------------------------------------
    # Metadata
    # ------------------------------------------------------------------

    def _build_metadata_xml(self) -> str:
        title    = _xml_escape(self.title)
        created  = _xml_escape(self._created)
        modified = _xml_escape(self._modified)
        count    = len(self.pages)
        header   = _xml_escape(self.header_text)
        footer   = _xml_escape(self.footer_text)
        return (
            '<?xml version="1.0" encoding="UTF-8"?>\n'
            "<metadata>\n"
            f"  <title>{title}</title>\n"
            f"  <created>{created}</created>\n"
            f"  <modified>{modified}</modified>\n"
            f"  <page_count>{count}</page_count>\n"
            f"  <header>{header}</header>\n"
            f"  <footer>{footer}</footer>\n"
            f"  <scanmaster_version>2.0</scanmaster_version>\n"
            "</metadata>\n"
        )


# ---------------------------------------------------------------------------
# Helpers
# ---------------------------------------------------------------------------

def _xml_escape(s: str) -> str:
    return (
        s.replace("&", "&amp;")
         .replace("<", "&lt;")
         .replace(">", "&gt;")
         .replace('"', "&quot;")
    )


def _strip_rtf_header(rtf: str) -> str:
    """Remove the ``{\\rtf1...}`` wrapper from an RTF string, leaving the body.

    This is a best-effort extraction: find the last top-level opening brace
    content by skipping known header groups.
    """
    for marker in (r"\pard", r"\plain", r"\par "):
        idx = rtf.find(marker)
        if idx != -1:
            body = rtf[idx:]
            body = body.rstrip()
            if body.endswith("}"):
                body = body[:-1]
            return body
    return rtf


def _plain_text_to_rtf(text: str) -> str:
    """Wrap plain text in a minimal valid RTF envelope."""
    if not text:
        return BLANK_RTF
    escaped = (
        text.replace("\\", "\\\\")
            .replace("{",  "\\{")
            .replace("}",  "\\}")
            .replace("\r\n", "\\par\r\n")
            .replace("\n",   "\\par\r\n")
            .replace("\r",   "\\par\r\n")
    )
    return (
        r"{\rtf1\ansi\deff0"
        r"{\fonttbl{\f0\froman\fcharset0 Times New Roman;}}"
        r"\pard\plain\f0\fs24 " + escaped + "}"
    )


def _split_rtf_at_page_breaks(rtf: str) -> list[str]:
    """Split an RTF string at ``\\page`` markers into per-page RTF strings.

    The RTF header (font/colour tables etc.) from the first chunk is
    prepended to every subsequent chunk so each is a valid standalone RTF.
    """
    import re

    # Isolate the RTF header (everything before the first \pard).
    header_end = rtf.find(r"\pard")
    if header_end == -1:
        # No \pard found; treat entire string as one page.
        return [rtf] if rtf.strip() else []
    header = rtf[:header_end]

    # Split body on \page (possibly followed by \par or whitespace).
    body = rtf[header_end:]
    chunks = re.split(r"\\page\b[\\]?(?:par\b)?", body)

    pages: list[str] = []
    for chunk in chunks:
        chunk = chunk.strip()
        if not chunk:
            continue
        # Ensure each chunk ends with a closing brace matching the header open.
        if not chunk.endswith("}"):
            chunk += "}"
        pages.append(header + chunk)

    return pages if pages else [rtf]


def _find_pandoc() -> str | None:
    """Return the path to the bundled or system pandoc executable, or None."""
    import sys, shutil
    base = (
        Path(sys.executable).parent
        if getattr(sys, "frozen", False)
        else Path(__file__).parent.parent
    )
    bundled = base / "tools" / "pandoc.exe"
    if bundled.exists():
        return str(bundled)
    return shutil.which("pandoc")


# ---------------------------------------------------------------------------
# SMDX format constants
# ---------------------------------------------------------------------------

_SMDX_CONTENT_TYPES = """\
<?xml version="1.0" encoding="UTF-8"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
  <Default Extension="rels"
    ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
  <Default Extension="xml"  ContentType="application/xml"/>
  <Default Extension="png"  ContentType="image/png"/>
  <Default Extension="xsl"  ContentType="application/xslt+xml"/>
  <Override PartName="/document.xml"
    ContentType="application/vnd.scanmaster.document+xml"/>
</Types>
"""

_SMDX_RELS = """\
<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1"
    Type="http://scanmaster.app/ns/relationships/officeDocument"
    Target="document.xml"/>
</Relationships>
"""


def _bundle_templates(zf: zipfile.ZipFile) -> None:
    """Write the built-in XSLT accessibility templates into *zf*."""
    templates_dir = Path(__file__).parent / "templates"
    if not templates_dir.exists():
        return
    for xsl_path in templates_dir.glob("*.xsl"):
        zf.write(xsl_path, f"templates/{xsl_path.name}")
