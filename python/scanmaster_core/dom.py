"""ScanMaster document object model - Python port of the Rust
`scanmaster-core::dom` module (itself a port of `ScanMaster.Core/Dom/
DomModel.cs`).

Mirrors the same hierarchy field-for-field: `Document > Page > Block >
Run`, with the same camelCase-on-disk JSON convention (see `serde.py`)
so this reads/writes the same shape real users' existing .smdx files
already contain - not just "some JSON shape or other".

Deliberately NOT ported 1:1 in two places, both flagged rather than
silently different (matching the Rust port's own documented choices):
  - `Document.styles`: case-insensitive style-name lookup is a helper
    (`Document.style()`), not baked into the dict itself.
  - `Document.image_data`: raw image bytes referenced by `Block.image_path`,
    excluded from JSON (de)serialization - the eventual `smdx` module
    reads/writes it directly against the .smdx ZIP's `images/` entries.
"""

from __future__ import annotations

import unicodedata
from dataclasses import dataclass, field
from enum import Enum
from typing import Dict, List, Optional


# ---------------------------------------------------------------------------
# XML namespaces used by the .smdx format and SSML annotations.
# ---------------------------------------------------------------------------

class Ns:
    DOC = "https://scanmaster.app/ns/doc/2"
    SSML = "http://www.w3.org/2001/10/synthesis"


def strip_control_chars(text: str) -> str:
    """Real, shared defensive fix (ported from the Rust/C# history): raw
    ASCII/C1 control characters from third-party parser output can crash
    a native rich-text control - not necessarily on insert, but on
    whatever operation later forces it to lay out that line. `\\t` is
    kept (a real, safe character); everything else Unicode considers a
    control character is dropped.
    """
    return "".join(c for c in text if c == "\t" or unicodedata.category(c) != "Cc")


# ---------------------------------------------------------------------------
# Run - inline text span with character formatting + optional SSML annotation
# ---------------------------------------------------------------------------

@dataclass
class Run:
    text: str = ""

    # Name of an applied character/linked style (see Document.styles).
    # Direct character formatting below overrides the style's properties.
    char_style: Optional[str] = None

    # Character formatting.
    bold: bool = False
    italic: bool = False
    underline: bool = False
    strikethrough: bool = False
    superscript: bool = False
    subscript: bool = False
    font_face: Optional[str] = None
    font_size: Optional[int] = None  # half-points
    colour: Optional[str] = None  # "#RRGGBB"
    highlight: Optional[str] = None  # "#RRGGBB"

    # Footnote/endnote reference - when set, this run is the in-text marker
    # (rendered superscript) pointing at the Note with this id in
    # Document.notes. The run's text is the visible marker (e.g. "1").
    note_ref: Optional[str] = None

    # Locale / bidi.
    lang: Optional[str] = None  # BCP-47
    direction: Optional[str] = None  # "ltr" | "rtl" | "auto"

    # SAPI 5 / SSML annotation - applied during speech synthesis only,
    # invisible in the editor.
    ssml_tag: Optional[str] = None
    ssml_attrs: Optional[Dict[str, str]] = None


# ---------------------------------------------------------------------------
# BlockType
# ---------------------------------------------------------------------------

class BlockType(str, Enum):
    PARAGRAPH = "paragraph"
    HEADING = "heading"
    LIST = "list"
    CODE = "code"
    QUOTE = "quote"
    IMAGE = "image"
    TABLE = "table"
    BREAK = "break"


# ---------------------------------------------------------------------------
# Block - paragraph-level element
# ---------------------------------------------------------------------------

@dataclass
class Block:
    block_kind: BlockType = BlockType.PARAGRAPH
    style: str = "Normal"
    level: int = 1  # heading 1-6; list nesting 1-9
    alignment: str = "left"  # "left" | "center" | "right" | "justify"

    # Indentation / spacing, twips.
    indent_left: int = 0
    indent_right: int = 0
    indent_first: int = 0
    space_before: int = 0
    space_after: int = 0
    line_spacing: int = 0  # 0 = auto

    # List metadata.
    is_ordered: bool = False
    list_style: str = "bullet"  # bullet|arabic|lcletter|ucletter|lcroman|ucroman
    list_start: int = 1

    # Locale / bidi.
    lang: Optional[str] = None
    direction: Optional[str] = None

    # Image fields (block_kind == IMAGE).
    image_path: Optional[str] = None
    image_alt: Optional[str] = None
    image_width: Optional[int] = None
    image_height: Optional[int] = None

    # Table: rows[row][col] = list of blocks (nested content).
    table_rows: Optional[List[List[List["Block"]]]] = None

    break_type: str = "page"  # "page" | "section" | "column" (block_kind == BREAK)

    runs: List[Run] = field(default_factory=list)


# ---------------------------------------------------------------------------
# Note - a footnote or endnote
# ---------------------------------------------------------------------------

@dataclass
class Note:
    id: str = ""
    kind: str = "footnote"  # "footnote" | "endnote"
    runs: List[Run] = field(default_factory=list)

    @property
    def text(self) -> str:
        """Concatenated plain text of the note's runs."""
        return "".join(r.text for r in self.runs)


# ---------------------------------------------------------------------------
# PageLayout
# ---------------------------------------------------------------------------

@dataclass
class PageLayout:
    paper_size: str = "A4"  # "A4" | "Letter" | "Legal" | "Custom"
    width: int = 11906  # twips
    height: int = 16838
    margin_top: int = 1440
    margin_bottom: int = 1440
    margin_left: int = 1800
    margin_right: int = 1800
    landscape: bool = False
    columns: int = 1
    column_gap: int = 720
    gutter: int = 0  # extra inside-margin space for the binding edge, twips
    facing_pages: bool = False  # mirror margins for alternating pages


# ---------------------------------------------------------------------------
# Page
# ---------------------------------------------------------------------------

@dataclass
class Page:
    number: int = 1
    number_format: str = "arabic"  # "arabic" | "roman" | ...
    number_start: Optional[int] = None
    layout: Optional[PageLayout] = None
    image_path: Optional[str] = None
    image_alt: Optional[str] = None  # page-level alt-text (AI-generated)
    lang: Optional[str] = None
    direction: Optional[str] = None

    header: List[Block] = field(default_factory=list)
    footer: List[Block] = field(default_factory=list)
    blocks: List[Block] = field(default_factory=list)


# ---------------------------------------------------------------------------
# Style - named paragraph / character style
# ---------------------------------------------------------------------------

@dataclass
class Style:
    name: str = "Normal"
    based_on: Optional[str] = None

    # Style classification (Word parity):
    #   "paragraph" - applies to whole paragraphs (Block.style)
    #   "character" - applies to a run/selection (Run.char_style)
    #   "linked"    - behaves as paragraph when whole paragraph selected,
    #                 else character
    style_type: str = "paragraph"
    linked_style: Optional[str] = None  # for linked styles: paired style name
    hidden: bool = False  # hidden styles are excluded from pickers
    quick_style: bool = True  # show in gallery/recommended

    bold: Optional[bool] = None
    italic: Optional[bool] = None
    underline: Optional[bool] = None
    font_face: Optional[str] = None
    font_size: Optional[int] = None  # half-points
    colour: Optional[str] = None
    alignment: Optional[str] = None
    space_before: Optional[int] = None
    space_after: Optional[int] = None
    line_spacing: Optional[int] = None
    indent_left: Optional[int] = None
    indent_right: Optional[int] = None
    indent_first: Optional[int] = None


# ---------------------------------------------------------------------------
# DocumentMetadata
# ---------------------------------------------------------------------------

@dataclass
class DocumentMetadata:
    title: str = ""
    author: str = ""
    subject: str = ""
    keywords: str = ""
    description: str = ""
    lang: str = "en"
    # RFC 3339 strings, not a dedicated date/time type - matches the Rust
    # port's own deliberate choice to avoid a date/time dependency here.
    created_at: str = ""
    modified_at: str = ""


# ---------------------------------------------------------------------------
# TocEntry - one node in an explicit table of contents
# ---------------------------------------------------------------------------

@dataclass
class TocEntry:
    """Populated by importers that have native TOC data (EPUB nav, CHM
    .hhc). Documents without an explicit TOC leave
    `Document.table_of_contents` `None`; the Navigation UI falls back to
    scanning heading blocks instead.
    """

    title: str = ""
    level: int = 0
    page_index: int = 0
    # Anchor text / heading text used for intra-page scroll after page
    # navigation. For EPUB this is the #fragment from the nav href; for
    # CHM the .hhc anchor.
    heading_text: Optional[str] = None
    children: Optional[List["TocEntry"]] = None


# ---------------------------------------------------------------------------
# Document - root of the in-memory model
# ---------------------------------------------------------------------------

def _default_styles() -> Dict[str, Style]:
    # Lazy import to avoid a circular import at module load time:
    # builtin_styles.py imports Style from this module.
    from . import builtin_styles

    return builtin_styles.create_default()


@dataclass
class Document:
    metadata: DocumentMetadata = field(default_factory=DocumentMetadata)
    page_layout: PageLayout = field(default_factory=PageLayout)
    styles: Dict[str, Style] = field(default_factory=_default_styles)
    pages: List[Page] = field(default_factory=list)

    # Raw image bytes referenced by Block.image_path. Deliberately excluded
    # from JSON (de)serialization - see this module's top-level doc
    # comment. The `smdx` module is expected to populate/consume this
    # directly against the ZIP's images/ entries.
    image_data: Dict[str, bytes] = field(default_factory=dict, metadata={"skip": True})

    # Footnotes and endnotes, referenced from runs via Run.note_ref.
    notes: List[Note] = field(default_factory=list)

    # Explicit table of contents supplied by the importer (EPUB, CHM).
    # None for formats that don't have a native TOC.
    table_of_contents: Optional[List[TocEntry]] = None

    def style(self, name: str) -> Optional[Style]:
        """Case-insensitive style lookup, matching the Rust/C# behavior -
        see this module's top-level doc comment for why the underlying
        dict itself stays exact-keyed."""
        lname = name.lower()
        for k, v in self.styles.items():
            if k.lower() == lname:
                return v
        return None
