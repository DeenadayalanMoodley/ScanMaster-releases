"""ArcScan document model.

An :class:`ArcScanDocument` is a sequence of :class:`DocumentPage` objects.
Each page holds an optional scanned/imported image (:class:`PIL.Image.Image`
or ``None``) plus the editable RTF content string for its text region.

The native on-disk format is ``.axf`` — a ZIP archive containing::

    metadata.xml          document metadata (title, author, page count, …)
    pages/1.rtf           RTF content for page 1
    pages/2.rtf           RTF content for page 2
    …
    images/1.png          scanned image for page 1 (absent if no image)
    images/2.png
    …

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


# Minimal blank RTF document header (valid for RICHEDIT50W LoadFile / EM_STREAMIN).
BLANK_RTF = r"{\rtf1\ansi\deff0{\fonttbl{\f0 Times New Roman;}}{\colortbl ;}\pard\plain }"


@dataclass
class DocumentPage:
    """A single page within an :class:`ArcScanDocument`.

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
    """

    page_number: int
    image: "PILImage | None" = None
    rtf_content: str = BLANK_RTF
    ocr_language: str = "eng"
    is_dirty: bool = False


class ArcScanDocument:
    """A multi-page document composed of :class:`DocumentPage` objects.

    Manages the page list, tracks the current page index, and handles
    serialisation to / deserialisation from the ``.axf`` ZIP format.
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
    # Serialisation — AXF format (ZIP)
    # ------------------------------------------------------------------

    def save_to_axf(self, path: str) -> bool:
        """Save to an ``.axf`` ZIP archive.  Returns ``True`` on success."""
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

    def load_from_axf(self, path: str) -> bool:
        """Load from an ``.axf`` ZIP archive.  Returns ``True`` on success."""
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
    def from_rtf_file(cls, path: str) -> "ArcScanDocument | None":
        """Create a document from a single RTF file (one page)."""
        try:
            content = Path(path).read_text(encoding="utf-8", errors="replace")
            doc = cls(title=Path(path).stem)
            doc.pages = []
            doc.add_page(rtf=content)
            doc.path = None  # Not an AXF file; must be saved as AXF.
            return doc
        except Exception:
            return None

    @classmethod
    def from_txt_file(cls, path: str) -> "ArcScanDocument | None":
        """Create a document from a plain-text file (one page, plain text)."""
        try:
            text = Path(path).read_text(encoding="utf-8", errors="replace")
            # Wrap in minimal RTF.
            safe = text.replace("\\", "\\\\").replace("{", "\\{").replace("}", "\\}")
            safe = safe.replace("\n", "\\par\n")
            rtf = (
                r"{\rtf1\ansi\deff0"
                r"{\fonttbl{\f0\froman\fcharset0 Times New Roman;}}"
                r"\pard\plain\f0\fs24 " + safe + "}"
            )
            doc = cls(title=Path(path).stem)
            doc.pages = []
            doc.add_page(rtf=rtf)
            return doc
        except Exception:
            return None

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
            f"  <arcscan_version>2.0</arcscan_version>\n"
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
    # Simple heuristic: find \\pard or \\plain and return from there to the
    # closing brace (minus one level).
    for marker in (r"\pard", r"\plain", r"\par "):
        idx = rtf.find(marker)
        if idx != -1:
            body = rtf[idx:]
            # Remove trailing closing braces that belong to the outer wrapper.
            body = body.rstrip()
            if body.endswith("}"):
                body = body[:-1]
            return body
    # Fallback: return as-is.
    return rtf
