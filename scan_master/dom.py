"""Scan Master Document Object Model (DOM).

Every logical element of an Scan Master document is represented as a Python
dataclass.  The hierarchy is::

    Document
        metadata (title, author, lang, …)
        page_layout: PageLayout          (document-level default)
        styles: dict[str, Style]
        pages: list[Page]
            Page
                layout: PageLayout | None   (page-level override)
                header: list[Block]
                footer: list[Block]
                blocks: list[Block]
                    Block (paragraph / heading / list / code / table / …)
                        runs: list[Run]
                            Run (inline text with formatting + SSML)

XML namespace: https://scanmaster.app/ns/doc/2
SSML namespace: http://www.w3.org/2001/10/synthesis

The :func:`document_to_string` / :func:`document_from_string` pair
round-trips cleanly so that save → reload produces identical DOMs.

RTF bridge
----------
:func:`page_from_rtf` converts a legacy RTF string into a ``Page`` node
(best-effort; unrecognised control words become plain text).
:func:`page_to_rtf` serialises a ``Page`` back to RTF for RICHEDIT50W.
"""

from __future__ import annotations

import re
import xml.etree.ElementTree as ET
from dataclasses import dataclass, field
from datetime import datetime, timezone
from typing import Any

# ---------------------------------------------------------------------------
# XML namespaces
# ---------------------------------------------------------------------------

NS      = "https://scanmaster.app/ns/doc/2"
SSML_NS = "http://www.w3.org/2001/10/synthesis"
_NS_PREFIX = "doc"

# Register namespace prefixes so ET serialises them cleanly.
ET.register_namespace("",    NS)
ET.register_namespace("ssml", SSML_NS)

_NS = f"{{{NS}}}"          # shorthand for building qualified tag names


# ---------------------------------------------------------------------------
# Dataclasses
# ---------------------------------------------------------------------------

@dataclass
class Run:
    """Inline text run with optional character formatting and SSML annotation."""
    text: str = ""
    bold: bool = False
    italic: bool = False
    underline: bool = False
    strikethrough: bool = False
    superscript: bool = False
    subscript: bool = False
    font_face: str = ""         # empty = inherit from block/style
    font_size: int = 0          # 0 = inherit
    colour: str = ""            # "#RRGGBB" or empty
    highlight: str = ""         # "#RRGGBB" or empty
    lang: str = ""              # BCP47 override, empty = inherit
    direction: str = "auto"     # "ltr" | "rtl" | "auto"
    # SSML annotation
    ssml_tag: str = ""          # "prosody" | "voice" | "emphasis" | "break" | "phoneme" | "mark" | "lang" | "say-as"
    ssml_attrs: dict[str, str] = field(default_factory=dict)


@dataclass
class Block:
    """Paragraph-level block (paragraph, heading, list item, table, …)."""
    style: str = "Normal"           # name from Document.styles
    alignment: str = "left"         # "left" | "center" | "right" | "justify"
    indent_left: int = 0            # twips
    indent_right: int = 0
    indent_first: int = 0
    space_before: int = 0
    space_after: int = 0
    line_spacing: int = 0           # 0 = auto
    lang: str = ""                  # BCP47 override, empty = inherit
    direction: str = "auto"         # "ltr" | "rtl" | "auto"
    block_type: str = "paragraph"   # "paragraph" | "heading" | "list" | "code" | "quote" | "image" | "table" | "break"
    level: int = 0                  # heading level 1–6, list nesting level 1–9
    image_path: str = ""            # relative path in ZIP (for block_type="image")
    image_alt: str = ""
    image_width: int = 0            # display width in twips (0 = natural size)
    image_height: int = 0
    table_rows: list[list[list["Block"]]] = field(default_factory=list)  # [row][col][blocks]
    break_type: str = ""            # "page" | "section" | "column" (for block_type="break")
    runs: list[Run] = field(default_factory=list)


@dataclass
class PageLayout:
    """Page geometry for printing and PDF export."""
    paper_size: str = "A4"              # "A4" | "Letter" | "Legal" | "Custom"
    width_mm: float = 210.0
    height_mm: float = 297.0
    margin_top_mm: float = 25.4
    margin_bottom_mm: float = 25.4
    margin_left_mm: float = 25.4
    margin_right_mm: float = 25.4
    orientation: str = "portrait"       # "portrait" | "landscape"
    columns: int = 1
    column_gap_mm: float = 12.7
    header_distance_mm: float = 12.7
    footer_distance_mm: float = 12.7
    gutter_mm: float = 0.0
    mirror_margins: bool = False


@dataclass
class Page:
    """One logical page in the document."""
    number: int = 1                     # displayed/printed page number
    number_format: str = "arabic"       # "arabic" | "roman_lower" | "roman_upper" | "alpha_lower" | "alpha_upper"
    number_start: int | None = None     # None = continue from previous page
    lang: str = ""                      # BCP47 override, empty = inherit document lang
    direction: str = "auto"             # "ltr" | "rtl" | "auto"
    layout: PageLayout | None = None    # None = inherit Document.page_layout
    image_path: str = ""                # scanned image (relative to images/ in ZIP)
    header: list[Block] = field(default_factory=list)
    footer: list[Block] = field(default_factory=list)
    blocks: list[Block] = field(default_factory=list)


@dataclass
class Style:
    """Named paragraph/character style."""
    name: str = "Normal"
    based_on: str = ""
    font_face: str = "Times New Roman"
    font_size: int = 12
    bold: bool = False
    italic: bool = False
    underline: bool = False
    alignment: str = "left"
    space_before: int = 0
    space_after: int = 0
    line_spacing: int = 0
    colour: str = ""
    highlight: str = ""
    is_builtin: bool = False


@dataclass
class Document:
    """Root DOM node for an Scan Master document."""
    title: str = ""
    author: str = ""
    subject: str = ""
    keywords: str = ""
    description: str = ""
    lang: str = "en-US"
    direction: str = "ltr"              # document-level default BiDi direction
    template: str = "default"
    page_layout: PageLayout = field(default_factory=PageLayout)
    styles: dict[str, Style] = field(default_factory=dict)
    pages: list[Page] = field(default_factory=list)
    created_at: str = ""
    modified_at: str = ""
    # Optional image data cache (populated by importers); keyed by the same
    # value as Block.image_path so that page_to_rtf() can embed images.
    image_data: dict[str, bytes] = field(default_factory=dict)

    def __post_init__(self) -> None:
        # Ensure built-in styles are always present.
        _ensure_builtin_styles(self.styles)
        # Timestamps
        now = datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")
        if not self.created_at:
            self.created_at = now
        if not self.modified_at:
            self.modified_at = now


# ---------------------------------------------------------------------------
# Built-in styles
# ---------------------------------------------------------------------------

_BUILTIN_STYLES: list[Style] = [
    Style("Normal",    font_face="Times New Roman", font_size=12, is_builtin=True),
    Style("Heading 1", based_on="Normal", font_face="Arial", font_size=24, bold=True,
          space_before=240, space_after=120, is_builtin=True),
    Style("Heading 2", based_on="Normal", font_face="Arial", font_size=18, bold=True,
          space_before=200, space_after=100, is_builtin=True),
    Style("Heading 3", based_on="Normal", font_face="Arial", font_size=14, bold=True, italic=True,
          space_before=160, space_after=80, is_builtin=True),
    Style("Heading 4", based_on="Normal", font_face="Arial", font_size=13, bold=True,
          is_builtin=True),
    Style("Heading 5", based_on="Normal", font_face="Arial", font_size=12, bold=True, italic=True,
          is_builtin=True),
    Style("Heading 6", based_on="Normal", font_face="Arial", font_size=12, italic=True,
          is_builtin=True),
    Style("Quote",     based_on="Normal", font_face="Times New Roman", font_size=12, italic=True,
          is_builtin=True),
    Style("Code",      based_on="Normal", font_face="Courier New", font_size=10,
          is_builtin=True),
    Style("Header",    based_on="Normal", font_face="Times New Roman", font_size=12,
          alignment="right", is_builtin=True),
    Style("Footer",    based_on="Normal", font_face="Times New Roman", font_size=12,
          alignment="center", is_builtin=True),
    Style("Caption",   based_on="Normal", font_face="Arial", font_size=10, italic=True,
          is_builtin=True),
]


def _ensure_builtin_styles(styles: dict[str, Style]) -> None:
    """Add any missing built-in styles to *styles* (without overwriting user edits)."""
    for s in _BUILTIN_STYLES:
        if s.name not in styles:
            styles[s.name] = s


# ---------------------------------------------------------------------------
# XML helpers
# ---------------------------------------------------------------------------

def _tag(name: str) -> str:
    """Return a Clark-notation qualified tag name in the doc namespace."""
    return f"{_NS}{name}"


def _bool_attr(elem: ET.Element, attr: str, default: bool = False) -> bool:
    return elem.get(attr, "true" if default else "false").lower() == "true"


def _int_attr(elem: ET.Element, attr: str, default: int = 0) -> int:
    try:
        return int(elem.get(attr, str(default)))
    except (ValueError, TypeError):
        return default


def _float_attr(elem: ET.Element, attr: str, default: float = 0.0) -> float:
    try:
        return float(elem.get(attr, str(default)))
    except (ValueError, TypeError):
        return default


def _set_bool(elem: ET.Element, attr: str, value: bool) -> None:
    if value:
        elem.set(attr, "true")


def _indent(elem: ET.Element, level: int = 0) -> None:
    """Add pretty-print indentation to an Element tree in-place."""
    pad = "\n" + "  " * level
    if len(elem):
        if not elem.text or not elem.text.strip():
            elem.text = pad + "  "
        if not elem.tail or not elem.tail.strip():
            elem.tail = pad
        for child in elem:
            _indent(child, level + 1)
        # Fix last child tail
        if not child.tail or not child.tail.strip():
            child.tail = pad
    else:
        if level and (not elem.tail or not elem.tail.strip()):
            elem.tail = pad


# ---------------------------------------------------------------------------
# Serialisation: Document → XML Element
# ---------------------------------------------------------------------------

def document_to_xml(doc: Document) -> ET.Element:
    """Serialise a :class:`Document` to an :class:`xml.etree.ElementTree.Element`."""
    root = ET.Element(_tag("doc"))
    root.set("version", "2.0")
    root.set("xml:lang", doc.lang)
    if doc.direction and doc.direction != "ltr":
        root.set("dir", doc.direction)
    if doc.template:
        root.set("template", doc.template)

    # --- <meta> ---
    meta = ET.SubElement(root, _tag("meta"))
    for key in ("title", "author", "subject", "keywords", "description"):
        val = getattr(doc, key)
        if val:
            ET.SubElement(meta, _tag(key)).text = val
    ET.SubElement(meta, _tag("created")).text  = doc.created_at
    ET.SubElement(meta, _tag("modified")).text = doc.modified_at

    # --- <page-layout> ---
    root.append(_pagelayout_to_xml(doc.page_layout))

    # --- <styles> ---
    styles_el = ET.SubElement(root, _tag("styles"))
    for style in doc.styles.values():
        styles_el.append(_style_to_xml(style))

    # --- <body> ---
    body = ET.SubElement(root, _tag("body"))
    for page in doc.pages:
        body.append(_page_to_xml(page))

    return root


def _pagelayout_to_xml(pl: PageLayout, tag: str = "page-layout") -> ET.Element:
    el = ET.Element(_tag(tag))
    el.set("paper-size",   pl.paper_size)
    el.set("width-mm",     str(pl.width_mm))
    el.set("height-mm",    str(pl.height_mm))
    el.set("margin-top",   str(pl.margin_top_mm))
    el.set("margin-bottom",str(pl.margin_bottom_mm))
    el.set("margin-left",  str(pl.margin_left_mm))
    el.set("margin-right", str(pl.margin_right_mm))
    el.set("orientation",  pl.orientation)
    if pl.columns != 1:
        el.set("columns",       str(pl.columns))
        el.set("column-gap-mm", str(pl.column_gap_mm))
    el.set("header-distance", str(pl.header_distance_mm))
    el.set("footer-distance", str(pl.footer_distance_mm))
    if pl.gutter_mm:
        el.set("gutter-mm", str(pl.gutter_mm))
    if pl.mirror_margins:
        el.set("mirror-margins", "true")
    return el


def _style_to_xml(s: Style) -> ET.Element:
    el = ET.Element(_tag("style"))
    el.set("name", s.name)
    if s.based_on:     el.set("based-on", s.based_on)
    if s.font_face:    el.set("font-face", s.font_face)
    if s.font_size:    el.set("font-size", str(s.font_size))
    if s.bold:         el.set("bold",      "true")
    if s.italic:       el.set("italic",    "true")
    if s.underline:    el.set("underline", "true")
    if s.alignment != "left": el.set("alignment", s.alignment)
    if s.space_before: el.set("space-before", str(s.space_before))
    if s.space_after:  el.set("space-after",  str(s.space_after))
    if s.line_spacing: el.set("line-spacing",  str(s.line_spacing))
    if s.colour:       el.set("colour",    s.colour)
    if s.highlight:    el.set("highlight", s.highlight)
    if s.is_builtin:   el.set("builtin",   "true")
    return el


def _page_to_xml(page: Page) -> ET.Element:
    el = ET.Element(_tag("page"))
    el.set("number", str(page.number))
    if page.number_format != "arabic":
        el.set("number-format", page.number_format)
    if page.number_start is not None:
        el.set("number-start", str(page.number_start))
    if page.lang:
        el.set("xml:lang", page.lang)
    if page.direction and page.direction != "auto":
        el.set("dir", page.direction)
    if page.image_path:
        el.set("image", page.image_path)
    if page.layout is not None:
        el.append(_pagelayout_to_xml(page.layout, "layout"))
    if page.header:
        hdr = ET.SubElement(el, _tag("header"))
        for b in page.header:
            hdr.append(_block_to_xml(b))
    if page.footer:
        ftr = ET.SubElement(el, _tag("footer"))
        for b in page.footer:
            ftr.append(_block_to_xml(b))
    for b in page.blocks:
        el.append(_block_to_xml(b))
    return el


def _block_to_xml(b: Block) -> ET.Element:
    el = ET.Element(_tag("block"))
    if b.style != "Normal":    el.set("style",      b.style)
    if b.block_type != "paragraph": el.set("type", b.block_type)
    if b.level:                el.set("level",      str(b.level))
    if b.alignment != "left":  el.set("alignment",  b.alignment)
    if b.indent_left:          el.set("indent-left",  str(b.indent_left))
    if b.indent_right:         el.set("indent-right", str(b.indent_right))
    if b.indent_first:         el.set("indent-first", str(b.indent_first))
    if b.space_before:         el.set("space-before", str(b.space_before))
    if b.space_after:          el.set("space-after",  str(b.space_after))
    if b.line_spacing:         el.set("line-spacing",  str(b.line_spacing))
    if b.lang:                 el.set("xml:lang", b.lang)
    if b.direction and b.direction != "auto": el.set("dir", b.direction)
    if b.image_path:
        el.set("image", b.image_path)
        if b.image_alt:    el.set("alt",    b.image_alt)
        if b.image_width:  el.set("width",  str(b.image_width))
        if b.image_height: el.set("height", str(b.image_height))
    if b.break_type:
        el.set("break", b.break_type)
    # Table
    if b.block_type == "table" and b.table_rows:
        tbl = ET.SubElement(el, _tag("table"))
        for row in b.table_rows:
            tr = ET.SubElement(tbl, _tag("tr"))
            for cell_blocks in row:
                td = ET.SubElement(tr, _tag("td"))
                for cb in cell_blocks:
                    td.append(_block_to_xml(cb))
    # Runs
    for r in b.runs:
        el.append(_run_to_xml(r))
    return el


def _run_to_xml(r: Run) -> ET.Element:
    el = ET.Element(_tag("run"))
    if r.bold:          el.set("bold",      "true")
    if r.italic:        el.set("italic",    "true")
    if r.underline:     el.set("underline", "true")
    if r.strikethrough: el.set("strikethrough", "true")
    if r.superscript:   el.set("superscript",   "true")
    if r.subscript:     el.set("subscript",     "true")
    if r.font_face:     el.set("font-face",     r.font_face)
    if r.font_size:     el.set("font-size",     str(r.font_size))
    if r.colour:        el.set("colour",        r.colour)
    if r.highlight:     el.set("highlight",     r.highlight)
    if r.lang:          el.set("xml:lang",      r.lang)
    if r.direction and r.direction != "auto":
        el.set("dir", r.direction)
    if r.ssml_tag:
        el.set("ssml-tag", r.ssml_tag)
        for k, v in r.ssml_attrs.items():
            el.set(f"ssml-{k}", v)
    el.text = r.text
    return el


# ---------------------------------------------------------------------------
# Serialisation: XML Element → Document
# ---------------------------------------------------------------------------

def document_from_xml(root: ET.Element) -> Document:
    """Deserialise a DOM :class:`Document` from an :class:`ET.Element`."""
    doc = Document.__new__(Document)
    doc.lang      = root.get("xml:lang", "en-US")
    doc.direction = root.get("dir", "ltr")
    doc.template  = root.get("template", "default")

    # meta
    doc.title = doc.author = doc.subject = doc.keywords = doc.description = ""
    doc.created_at = doc.modified_at = ""
    meta = root.find(_tag("meta"))
    if meta is not None:
        for key in ("title", "author", "subject", "keywords", "description"):
            el = meta.find(_tag(key))
            setattr(doc, key, el.text or "" if el is not None else "")
        for ts_key in ("created", "modified"):
            el = meta.find(_tag(ts_key))
            attr = ts_key + "_at"
            setattr(doc, attr, el.text or "" if el is not None else "")

    # page-layout
    pl_el = root.find(_tag("page-layout"))
    doc.page_layout = _pagelayout_from_xml(pl_el) if pl_el is not None else PageLayout()

    # styles
    doc.styles = {}
    _ensure_builtin_styles(doc.styles)
    styles_el = root.find(_tag("styles"))
    if styles_el is not None:
        for s_el in styles_el.findall(_tag("style")):
            s = _style_from_xml(s_el)
            doc.styles[s.name] = s

    # pages
    doc.pages = []
    body = root.find(_tag("body"))
    if body is not None:
        for pg_el in body.findall(_tag("page")):
            doc.pages.append(_page_from_xml_el(pg_el))

    return doc


def _pagelayout_from_xml(el: ET.Element) -> PageLayout:
    return PageLayout(
        paper_size          = el.get("paper-size", "A4"),
        width_mm            = _float_attr(el, "width-mm",      210.0),
        height_mm           = _float_attr(el, "height-mm",     297.0),
        margin_top_mm       = _float_attr(el, "margin-top",    25.4),
        margin_bottom_mm    = _float_attr(el, "margin-bottom", 25.4),
        margin_left_mm      = _float_attr(el, "margin-left",   25.4),
        margin_right_mm     = _float_attr(el, "margin-right",  25.4),
        orientation         = el.get("orientation", "portrait"),
        columns             = _int_attr(el, "columns", 1),
        column_gap_mm       = _float_attr(el, "column-gap-mm", 12.7),
        header_distance_mm  = _float_attr(el, "header-distance", 12.7),
        footer_distance_mm  = _float_attr(el, "footer-distance", 12.7),
        gutter_mm           = _float_attr(el, "gutter-mm", 0.0),
        mirror_margins      = _bool_attr(el, "mirror-margins", False),
    )


def _style_from_xml(el: ET.Element) -> Style:
    return Style(
        name        = el.get("name", "Normal"),
        based_on    = el.get("based-on", ""),
        font_face   = el.get("font-face", "Times New Roman"),
        font_size   = _int_attr(el, "font-size", 12),
        bold        = _bool_attr(el, "bold"),
        italic      = _bool_attr(el, "italic"),
        underline   = _bool_attr(el, "underline"),
        alignment   = el.get("alignment", "left"),
        space_before= _int_attr(el, "space-before"),
        space_after = _int_attr(el, "space-after"),
        line_spacing= _int_attr(el, "line-spacing"),
        colour      = el.get("colour", ""),
        highlight   = el.get("highlight", ""),
        is_builtin  = _bool_attr(el, "builtin"),
    )


def _page_from_xml_el(el: ET.Element) -> Page:
    page = Page(
        number        = _int_attr(el, "number", 1),
        number_format = el.get("number-format", "arabic"),
        number_start  = int(el.get("number-start")) if el.get("number-start") else None,
        lang          = el.get("xml:lang", ""),
        direction     = el.get("dir", "auto"),
        image_path    = el.get("image", ""),
    )
    layout_el = el.find(_tag("layout"))
    page.layout = _pagelayout_from_xml(layout_el) if layout_el is not None else None

    hdr_el = el.find(_tag("header"))
    if hdr_el is not None:
        page.header = [_block_from_xml(b) for b in hdr_el.findall(_tag("block"))]
    ftr_el = el.find(_tag("footer"))
    if ftr_el is not None:
        page.footer = [_block_from_xml(b) for b in ftr_el.findall(_tag("block"))]

    page.blocks = [_block_from_xml(b) for b in el.findall(_tag("block"))]
    return page


def _block_from_xml(el: ET.Element) -> Block:
    b = Block(
        style       = el.get("style", "Normal"),
        block_type  = el.get("type", "paragraph"),
        level       = _int_attr(el, "level"),
        alignment   = el.get("alignment", "left"),
        indent_left = _int_attr(el, "indent-left"),
        indent_right= _int_attr(el, "indent-right"),
        indent_first= _int_attr(el, "indent-first"),
        space_before= _int_attr(el, "space-before"),
        space_after = _int_attr(el, "space-after"),
        line_spacing= _int_attr(el, "line-spacing"),
        lang        = el.get("xml:lang", ""),
        direction   = el.get("dir", "auto"),
        image_path  = el.get("image", ""),
        image_alt   = el.get("alt", ""),
        image_width = _int_attr(el, "width"),
        image_height= _int_attr(el, "height"),
        break_type  = el.get("break", ""),
    )
    # Table
    tbl_el = el.find(_tag("table"))
    if tbl_el is not None:
        for tr_el in tbl_el.findall(_tag("tr")):
            row = []
            for td_el in tr_el.findall(_tag("td")):
                cell_blocks = [_block_from_xml(cb) for cb in td_el.findall(_tag("block"))]
                row.append(cell_blocks)
            b.table_rows.append(row)
    # Runs
    b.runs = [_run_from_xml(r) for r in el.findall(_tag("run"))]
    return b


def _run_from_xml(el: ET.Element) -> Run:
    ssml_tag = el.get("ssml-tag", "")
    ssml_attrs: dict[str, str] = {}
    if ssml_tag:
        for k, v in el.attrib.items():
            if k.startswith("ssml-") and k != "ssml-tag":
                ssml_attrs[k[5:]] = v
    return Run(
        text         = el.text or "",
        bold         = _bool_attr(el, "bold"),
        italic       = _bool_attr(el, "italic"),
        underline    = _bool_attr(el, "underline"),
        strikethrough= _bool_attr(el, "strikethrough"),
        superscript  = _bool_attr(el, "superscript"),
        subscript    = _bool_attr(el, "subscript"),
        font_face    = el.get("font-face", ""),
        font_size    = _int_attr(el, "font-size"),
        colour       = el.get("colour", ""),
        highlight    = el.get("highlight", ""),
        lang         = el.get("xml:lang", ""),
        direction    = el.get("dir", "auto"),
        ssml_tag     = ssml_tag,
        ssml_attrs   = ssml_attrs,
    )


# ---------------------------------------------------------------------------
# String I/O
# ---------------------------------------------------------------------------

def document_to_string(doc: Document) -> str:
    """Return a pretty-printed XML string for *doc*."""
    root = document_to_xml(doc)
    _indent(root)
    tree = ET.ElementTree(root)
    ET.indent(tree, space="  ")
    import io
    buf = io.BytesIO()
    tree.write(buf, encoding="utf-8", xml_declaration=True)
    return buf.getvalue().decode("utf-8")


def document_from_string(xml_str: str) -> Document:
    """Parse an XML string produced by :func:`document_to_string` and return a :class:`Document`."""
    root = ET.fromstring(xml_str)
    return document_from_xml(root)


# ---------------------------------------------------------------------------
# RTF Bridge
# ---------------------------------------------------------------------------

# Twips per point (1 pt = 20 twips in RTF)
_TWIPS_PER_PT = 20

# RTF alignment codes → DOM alignment names
_RTF_ALIGN = {
    "ql": "left",
    "qr": "right",
    "qc": "center",
    "qj": "justify",
}

# DOM alignment → RTF control word
_ALIGN_RTF = {v: k for k, v in _RTF_ALIGN.items()}
_ALIGN_RTF["left"] = "ql"   # ensure "left" maps to ql explicitly

# ---------------------------------------------------------------------------
# RTF stylesheet support — maps DOM style names to RTF \s indices.
#
# RICHEDIT50W populates UIA_StyleIdAttributeId and UIA_StyleNameAttributeId
# for each text range only when the loaded RTF contains a \stylesheet section
# AND each paragraph carries a \sN index control word.  NVDA reads those UIA
# attributes to:
#   • Announce "heading level N" when reading or moving to a heading
#   • Expose H-key navigation (jump to next/previous heading)
#   • Allow the speech engine to query the current paragraph style
#
# Heading style names in the RTF stylesheet MUST be lowercase "heading N"
# (matching the format Word generates) so RICHEDIT maps them to the UIA
# StyleId_HeadingN constants (70001–70006).
# ---------------------------------------------------------------------------

# DOM style name → RTF \s index
_STYLE_RTF_INDEX: dict[str, int] = {
    "Normal":    0,
    "Heading 1": 1,
    "Heading 2": 2,
    "Heading 3": 3,
    "Heading 4": 4,
    "Heading 5": 5,
    "Heading 6": 6,
    "Quote":     7,
    "Code":      8,
    "Header":    9,
    "Footer":   10,
    "Caption":  11,
}

# DOM style name → RTF stylesheet entry name.
# The "heading N" form (all lowercase) is required for RICHEDIT50W to
# populate UIA StyleId_HeadingN so NVDA announces heading levels.
_STYLE_RTF_NAMES: dict[str, str] = {
    "Heading 1": "heading 1",
    "Heading 2": "heading 2",
    "Heading 3": "heading 3",
    "Heading 4": "heading 4",
    "Heading 5": "heading 5",
    "Heading 6": "heading 6",
}


def _build_rtf_stylesheet(styles: dict[str, Style]) -> bytes:
    """Return an RTF ``{\\stylesheet …}`` section from the document style table.

    Each entry carries its paragraph and character formatting so that
    RICHEDIT50W can report the correct ``UIA_StyleNameAttributeId`` /
    ``UIA_StyleIdAttributeId`` for every text range.  NVDA and other UIA
    clients read these attributes to identify heading levels, announce style
    changes, and support H-key / heading-landmark navigation.

    The font-table indices (\\f0 = Times New Roman, \\f1 = Arial,
    \\f2 = Courier New) must match those emitted by :func:`page_to_rtf`.
    """
    _FONT_IDX = {"Times New Roman": 0, "Arial": 1, "Courier New": 2}
    parts: list[bytes] = [b"{\\stylesheet"]

    for style_name, idx in _STYLE_RTF_INDEX.items():
        style = styles.get(style_name)
        if style is None:
            continue

        entry = bytearray(b"{\\s" + str(idx).encode())

        # --- Paragraph formatting ---
        align = _ALIGN_RTF.get(style.alignment, "ql")
        if align != "ql":
            entry += f"\\{align}".encode()
        if style.space_before:
            entry += f"\\sb{style.space_before}".encode()
        if style.space_after:
            entry += f"\\sa{style.space_after}".encode()
        if style_name.startswith("Heading "):
            entry += b"\\keepn"   # keep heading with the following paragraph

        # --- Character formatting ---
        fidx = _FONT_IDX.get(style.font_face, 0)
        entry += f"\\f{fidx}".encode()
        if style.font_size:
            entry += f"\\fs{style.font_size * 2}".encode()   # RTF = half-points
        if style.bold:
            entry += b"\\b"
        if style.italic:
            entry += b"\\i"
        if style.underline:
            entry += b"\\ul"

        entry += b"\\lang1033 "

        # Style name — headings must be "heading N" (lowercase) for RICHEDIT
        # to map them to UIA StyleId_Heading1…StyleId_Heading6 (70001–70006).
        rtf_name = _STYLE_RTF_NAMES.get(style_name, style_name)
        entry += rtf_name.encode("ascii", errors="replace")
        entry += b";}"

        parts.append(bytes(entry))

    parts.append(b"}")
    return b"".join(parts)


def _rtf_escape(text: str) -> bytes:
    """Encode a Unicode string as RTF-escaped ASCII bytes."""
    out = bytearray()
    for ch in text:
        cp = ord(ch)
        if cp < 128:
            if ch in ("\\", "{", "}"):
                out += b"\\" + ch.encode("ascii")
            elif ch == "\n":
                out += b"\\par\r\n"
            else:
                out += ch.encode("ascii")
        elif cp <= 255:
            out += f"\\'{cp:02x}".encode("ascii")
        else:
            # Unicode escape: \uN? where ? is the closest ASCII substitute
            out += f"\\uc1\\u{cp}?".encode("ascii")
    return bytes(out)


def page_to_rtf(
    page: Page,
    styles: dict[str, Style] | None = None,
    image_data: dict[str, bytes] | None = None,
) -> str:
    """Serialise a :class:`Page` DOM node to an RTF string for RICHEDIT50W.

    Parameters
    ----------
    page:
        The page to serialise.
    styles:
        Optional style table; if provided, named styles are applied to blocks.
    image_data:
        Optional mapping of ``block.image_path`` → raw image bytes.  When
        provided, image blocks are embedded as ``{\\pict…}`` RTF sequences.
    """
    if styles is None:
        styles = {}
        _ensure_builtin_styles(styles)

    parts: list[bytes] = [
        b"{\\rtf1\\ansi\\ansicpg1252\\deff0",
        b"\\deflang1033",
    ]

    # Font table (minimal: Times New Roman at index 0, Arial at 1, Courier at 2)
    parts.append(
        b"{\\fonttbl"
        b"{\\f0\\froman\\fcharset0 Times New Roman;}"
        b"{\\f1\\fswiss\\fcharset0 Arial;}"
        b"{\\f2\\fmodern\\fcharset0 Courier New;}"
        b"}"
    )

    # Colour table (black=1 for default)
    parts.append(b"{\\colortbl ;\\red0\\green0\\blue0;}")

    # Stylesheet — enables RICHEDIT50W to report UIA_StyleIdAttributeId /
    # UIA_StyleNameAttributeId for each text range so that NVDA announces
    # heading levels (e.g. "heading level 1") and exposes H-key navigation.
    parts.append(_build_rtf_stylesheet(styles))

    for i, block in enumerate(page.blocks):
        style = styles.get(block.style, styles.get("Normal", Style()))
        parts.append(_block_to_rtf(block, style, image_data=image_data or {}))
        if i < len(page.blocks) - 1:
            parts.append(b"\\par\r\n")

    parts.append(b"}")
    return b"".join(parts).decode("latin-1", errors="replace")


def _block_to_rtf(
    block: Block,
    style: Style,
    image_data: dict[str, bytes] | None = None,
) -> bytes:
    """Render a single Block to RTF bytes."""

    # --- Image block ---
    if block.block_type == "image":
        raw = (image_data or {}).get(block.image_path, b"")
        if raw:
            try:
                from PIL import Image as _PILImage
                import io as _io
                img = _PILImage.open(_io.BytesIO(raw))
                w_tw = img.width  * 1440 // 96
                h_tw = img.height * 1440 // 96
                ptype = r"\pngblip" if raw[:8] == b'\x89PNG\r\n\x1a\n' else r"\jpegblip"
                hex_data = raw.hex()
                rtf_str = (
                    f"\\pard\\qc{{\\pict{ptype}"
                    f"\\picw{w_tw}\\pich{h_tw}"
                    f"\\picscalex100\\picscaley100 {hex_data}}}"
                )
                return rtf_str.encode("latin-1", errors="replace")
            except Exception:
                pass
        return b"\\pard"   # image unavailable — empty paragraph

    parts: list[bytes] = []

    # Paragraph formatting — \sN references the stylesheet entry so RICHEDIT
    # sets UIA_StyleIdAttributeId for this paragraph.  NVDA reads that attribute
    # to announce heading levels and enable H-key navigation.
    align     = block.alignment if block.alignment != "left" else style.alignment
    rtf_align = _ALIGN_RTF.get(align, "ql")
    style_idx = _STYLE_RTF_INDEX.get(block.style, 0)
    parts.append(f"\\pard\\s{style_idx}\\{rtf_align}".encode())

    if block.indent_left:
        parts.append(f"\\li{block.indent_left}".encode())
    if block.indent_right:
        parts.append(f"\\ri{block.indent_right}".encode())
    if block.indent_first:
        parts.append(f"\\fi{block.indent_first}".encode())
    # Apply space-before/after from the block if set, otherwise fall back to
    # the named style's values (headings define space_before/after in Style).
    sb = block.space_before or style.space_before
    sa = block.space_after  or style.space_after
    if sb:
        parts.append(f"\\sb{sb}".encode())
    if sa:
        parts.append(f"\\sa{sa}".encode())

    # BiDi
    if block.direction == "rtl":
        parts.append(b"\\rtlpar")
    elif block.direction == "ltr":
        parts.append(b"\\ltrpar")

    # \plain resets all character formatting so that a previous block's bold /
    # font-size / italic cannot bleed into this block's default character state.
    parts.append(b"\\plain")

    # Character formatting from style (default for the block)
    parts.append(_char_fmt_rtf(
        bold=style.bold, italic=style.italic, underline=style.underline,
        font_face=style.font_face, font_size=style.font_size, colour=style.colour,
    ))

    parts.append(b" ")

    # Runs
    for run in block.runs:
        if not run.text:
            continue
        # Override character formatting for this run
        parts.append(b"{")
        parts.append(_char_fmt_rtf(
            bold=run.bold or style.bold,
            italic=run.italic or style.italic,
            underline=run.underline or style.underline,
            strikethrough=run.strikethrough,
            superscript=run.superscript,
            subscript=run.subscript,
            font_face=run.font_face or style.font_face,
            font_size=run.font_size or style.font_size,
            colour=run.colour or style.colour,
        ))
        if run.direction == "rtl":
            parts.append(b"\\rtlch")
        elif run.direction == "ltr":
            parts.append(b"\\ltrch")
        parts.append(b" ")
        parts.append(_rtf_escape(run.text))
        parts.append(b"}")

    return b"".join(parts)


def _char_fmt_rtf(
    bold: bool = False, italic: bool = False, underline: bool = False,
    strikethrough: bool = False, superscript: bool = False, subscript: bool = False,
    font_face: str = "", font_size: int = 0, colour: str = "",
) -> bytes:
    """Return RTF character-format control words for the given attributes."""
    _FONT_IDX = {"Times New Roman": 0, "Arial": 1, "Courier New": 2}
    parts: list[bytes] = []
    fidx = _FONT_IDX.get(font_face, 0)
    parts.append(f"\\f{fidx}".encode())
    if font_size:
        parts.append(f"\\fs{font_size * 2}".encode())   # RTF uses half-points
    if bold:        parts.append(b"\\b")
    if italic:      parts.append(b"\\i")
    if underline:   parts.append(b"\\ul")
    if strikethrough: parts.append(b"\\strike")
    if superscript: parts.append(b"\\super")
    if subscript:   parts.append(b"\\sub")
    return b"".join(parts)


# ---------------------------------------------------------------------------
# RTF → DOM (page_from_rtf)
# ---------------------------------------------------------------------------

def page_from_rtf(rtf: str, page_number: int = 1) -> Page:
    """Create a :class:`Page` from an RTF string (best-effort parser).

    Parses bold/italic/underline/strikethrough character formatting and
    paragraph alignment.  Unrecognised control words are silently dropped.
    Text is gathered into :class:`Run` nodes grouped by formatting state.

    Parameters
    ----------
    rtf:
        RTF string (must start with ``{\\rtf1``).
    page_number:
        The logical page number to assign to the returned :class:`Page`.
    """
    page = Page(number=page_number)

    if not rtf or not rtf.strip().startswith("{"):
        # Plain text — wrap in a single paragraph
        page.blocks.append(Block(runs=[Run(text=rtf or "")]))
        return page

    # -----------------------------------------------------------------------
    # State machine: walk the RTF token stream
    # -----------------------------------------------------------------------
    # We use a simple approach:
    #  1. Replace hex escapes \\'XX with their characters
    #  2. Tokenise into control words, control symbols, group marks, and text
    #  3. Push/pop state on '{' / '}'
    #  4. Build Block/Run nodes as formatting changes

    # Step 1: hex decoding
    txt = re.sub(r"\\'([0-9a-fA-F]{2})",
                 lambda m: chr(int(m.group(1), 16)), rtf)

    # Step 2: tokenise
    TOKEN = re.compile(
        r"\{|\}"                              # group delimiters
        r"|\\([a-zA-Z]+)(-?\d+)?\s?"         # control word + optional param
        r"|\\([^a-zA-Z\r\n])"                # control symbol
        r"|([^\\\{\}\r\n]+)"                  # plain text
        r"|[\r\n]+"                           # newlines (skip)
    )

    # Formatting state (stacked on group push)
    @dataclass
    class _State:
        bold: bool = False
        italic: bool = False
        underline: bool = False
        strikethrough: bool = False
        superscript: bool = False
        subscript: bool = False
        alignment: str = "left"
        in_skip: bool = False     # inside a skippable group (fonttbl, colortbl, …)
        font_size: int = 12
        direction: str = "auto"

    def _copy_state(s: _State) -> _State:
        return _State(
            bold=s.bold, italic=s.italic, underline=s.underline,
            strikethrough=s.strikethrough, superscript=s.superscript,
            subscript=s.subscript, alignment=s.alignment, in_skip=s.in_skip,
            font_size=s.font_size, direction=s.direction,
        )

    state_stack: list[_State] = [_State()]
    state = state_stack[-1]

    current_block = Block(alignment=state.alignment)
    current_run_text: list[str] = []

    _SKIP_GROUPS = frozenset({
        "fonttbl", "colortbl", "stylesheet", "info",
        "header", "footer", "headerl", "headerr", "footerl", "footerr",
        "pict", "object", "fldinst", "fldrslt",
        "xe", "tc", "rev", "annotation",
    })

    def _flush_run() -> None:
        """Flush accumulated text into a Run on the current block."""
        text = "".join(current_run_text)
        current_run_text.clear()
        if not text:
            return
        run = Run(
            text=text,
            bold=state.bold, italic=state.italic, underline=state.underline,
            strikethrough=state.strikethrough, superscript=state.superscript,
            subscript=state.subscript, font_size=state.font_size,
            direction=state.direction,
        )
        current_block.runs.append(run)

    def _flush_block() -> None:
        """Flush the current block to the page (only if it has content)."""
        nonlocal current_block
        _flush_run()
        if current_block.runs or current_block.table_rows:
            # Trim trailing whitespace from last run
            if current_block.runs:
                current_block.runs[-1].text = current_block.runs[-1].text.rstrip(" ")
            page.blocks.append(current_block)
        current_block = Block(alignment=state.alignment)

    next_is_skip = False   # \* signals next group is skippable

    for m in TOKEN.finditer(txt):
        # Group map: 0=full, 1=ctrl-word-name, 2=ctrl-word-param, 3=ctrl-sym, 4=plain-text
        ch, cword, cparam, csym, text_part = m.group(0), m.group(1), m.group(2), m.group(3), m.group(4)

        if ch == "{":
            # Push state
            new_state = _copy_state(state)
            if next_is_skip:
                new_state.in_skip = True
                next_is_skip = False
            state_stack.append(new_state)
            state = new_state

        elif ch == "}":
            # Pop state — flush any run accumulated in this group
            _flush_run()
            state_stack.pop()
            state = state_stack[-1] if state_stack else _State()

        elif cword is not None:
            # Control word
            if state.in_skip:
                continue
            # Detect skippable group starters
            if cword.lower() in _SKIP_GROUPS:
                state.in_skip = True
                continue
            param = int(cparam) if cparam is not None else None

            match cword.lower():
                case "b":     state.bold      = param != 0 if param is not None else True
                case "i":     state.italic    = param != 0 if param is not None else True
                case "ul":    state.underline = param != 0 if param is not None else True
                case "ulnone":state.underline = False
                case "strike":state.strikethrough = param != 0 if param is not None else True
                case "super": state.superscript = True; state.subscript = False
                case "sub":   state.subscript   = True; state.superscript = False
                case "nosupersub": state.superscript = state.subscript = False
                case "fs":    state.font_size = (param or 24) // 2
                case "ql":    state.alignment = "left"
                case "qr":    state.alignment = "right"
                case "qc":    state.alignment = "center"
                case "qj":    state.alignment = "justify"
                case "par":
                    _flush_block()
                case "pard":
                    # Reset paragraph formatting
                    _flush_run()
                    state.bold = state.italic = state.underline = state.strikethrough = False
                    state.superscript = state.subscript = False
                    state.alignment = "left"
                    current_block.alignment = "left"
                case "rtlpar":  state.direction = "rtl"; current_block.direction = "rtl"
                case "ltrpar":  state.direction = "ltr"; current_block.direction = "ltr"
                case "rtlch":   state.direction = "rtl"
                case "ltrch":   state.direction = "ltr"
                case "line":    current_run_text.append("\n")
                case "tab":     current_run_text.append("\t")
                case "plain":
                    _flush_run()
                    state.bold = state.italic = state.underline = state.strikethrough = False
                    state.superscript = state.subscript = False
                case _:
                    pass   # ignore unrecognised control words

        elif csym is not None:
            if csym == "*":
                next_is_skip = True
            # Other control symbols: skip

        elif text_part is not None:
            if not state.in_skip:
                current_run_text.append(text_part)

    # Flush any remaining content
    _flush_block()

    return page


# ---------------------------------------------------------------------------
# SSML builder helpers
# ---------------------------------------------------------------------------

def build_ssml_from_page(page: Page, doc_lang: str = "en-US",
                          element_styles: dict[str, dict] | None = None,
                          global_pitch: int = 0) -> str:
    """Generate a complete SSML ``<speak>`` document from a :class:`Page`.

    Parameters
    ----------
    page:
        The page whose blocks should be spoken.
    doc_lang:
        The document-level BCP47 language tag.
    element_styles:
        Optional dict mapping style names to speech override dicts with keys
        ``voice_id``, ``rate``, ``volume``, ``pitch``.
    global_pitch:
        Global pitch offset in semitones (from SAPIEngine._pitch).
    """
    if element_styles is None:
        element_styles = {}

    page_lang = page.lang or doc_lang
    parts: list[str] = [
        f'<speak version="1.0" xmlns="{SSML_NS}" xml:lang="{page_lang}">'
    ]

    for block in page.blocks:
        if block.block_type == "break":
            # Page/section break — just add a pause
            parts.append('<break strength="x-strong"/>')
            continue

        elem_style = element_styles.get(block.style, {})
        block_lang = block.lang or page_lang

        # Open element-level voice wrapper
        if elem_style.get("voice_id"):
            voice_name = _xml_escape(elem_style["voice_id"])
            parts.append(f'<voice name="{voice_name}">')

        # Open element-level prosody wrapper
        rate = elem_style.get("rate", 0)
        vol  = elem_style.get("volume", 100)
        pitch_st = elem_style.get("pitch", 0) + global_pitch
        if rate != 0 or vol != 100 or pitch_st != 0:
            r_str = f' rate="{rate:+d}st"' if rate != 0 else ""
            v_str = f' volume="{vol}%"'     if vol != 100 else ""
            p_str = f' pitch="{pitch_st:+d}st"' if pitch_st != 0 else ""
            parts.append(f"<prosody{r_str}{v_str}{p_str}>")
        elif global_pitch != 0:
            parts.append(f'<prosody pitch="{global_pitch:+d}st">')

        # Runs
        for run in block.runs:
            run_lang = run.lang or block_lang
            need_lang = run_lang and run_lang != page_lang

            if need_lang:
                parts.append(f'<lang xml:lang="{run_lang}">')

            if run.ssml_tag:
                attrs_str = " ".join(f'{k}="{_xml_escape(v)}"' for k, v in run.ssml_attrs.items())
                parts.append(f"<{run.ssml_tag} {attrs_str}>" if attrs_str else f"<{run.ssml_tag}>")

            parts.append(_xml_escape(run.text))

            if run.ssml_tag:
                parts.append(f"</{run.ssml_tag}>")
            if need_lang:
                parts.append("</lang>")

        # Close element-level prosody
        if rate != 0 or vol != 100 or pitch_st != 0:
            parts.append("</prosody>")
        elif global_pitch != 0:
            parts.append("</prosody>")

        # Close element-level voice
        if elem_style.get("voice_id"):
            parts.append("</voice>")

        parts.append('<break strength="medium"/>')

    parts.append("</speak>")
    return "".join(parts)


def _xml_escape(text: str) -> str:
    """Escape text for embedding in XML content."""
    return (text.replace("&", "&amp;")
                .replace("<", "&lt;")
                .replace(">", "&gt;")
                .replace('"', "&quot;"))
