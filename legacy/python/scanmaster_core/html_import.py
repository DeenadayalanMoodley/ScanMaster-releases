"""HTML import - Python port of `HtmlImporter.cs`/`html.rs`'s import half
(export is not ported here - Writer already handles plain `.html` files
natively per this branch's format-support boundary decision; this module
exists only because EPUB spine content is itself XHTML that has to be
turned into ScanMaster's own Block/Run model before it can be handed to
Writer via `load_document`).

Recognizes the same fixed, deliberately lossy set of tags as the
Rust/C# originals: headings, paragraphs, images, blockquote, pre/code,
lists, figcaption - anything else is either skipped or recursed into.

**Real simplification confirmed by this port**: `html.rs` needed a
hand-rolled ordered-content tree PLUS a separate regex-based fallback
parser for real-world malformed HTML (unclosed `<br>`/`<img>`, stray
entities) because `quick_xml`'s strict XML parser fails outright on
anything not well-formed. Python's stdlib `html.parser.HTMLParser` is
inherently tolerant - it never raises on malformed markup, it just does
its best - so this port needs only ONE tree builder, no regex fallback
at all.
"""

from __future__ import annotations

from dataclasses import dataclass, field
from html.parser import HTMLParser
from typing import Dict, List, Optional, Union

from scanmaster_core.dom import Block, BlockType, Document, DocumentMetadata, Page, Run

_VOID_TAGS = {
    "br", "img", "hr", "meta", "link", "input", "area", "base",
    "col", "embed", "source", "track", "wbr",
}

_SKIP_TAGS = {"head", "title", "meta", "link", "style", "script", "noscript", "nav"}

# Real, live-discovered gap: unlike a browser (or the Rust version's
# regex-based fallback, built specifically for "very common real-world
# HTML: unclosed <br>/<img>"), `HTMLParser` implements no HTML5 tree-
# construction algorithm at all - a bare `<p>` never implicitly closes a
# previous open `<p>`, so back-to-back unclosed paragraphs (extremely
# common in real-world/legacy HTML) would otherwise nest instead of
# forming siblings. Handles the two cases that matter in practice
# without implementing the full HTML5 "implied end tag" ruleset.
_AUTO_CLOSE = {
    "p": {"p"},
    "li": {"li"},
}


@dataclass
class TextNode:
    text: str


@dataclass
class ElementNode:
    name: str
    attrs: Dict[str, str] = field(default_factory=dict)
    children: List[Union["TextNode", "ElementNode"]] = field(default_factory=list)


class _TreeBuilder(HTMLParser):
    """Builds an ordered-content tree (text/element interleaving
    preserved, matching `html.rs`'s own `HtmlNode` - merging all direct
    text into one field, like `xmltree.rs`'s `XmlNode` does, would
    scramble mixed content like `<p>a <b>b</b> c</p>`).

    `convert_charrefs=True` (the default) makes `HTMLParser` decode
    entities/character references into plain text before `handle_data`
    ever sees them - real simplification over the Rust version's
    separate `Event::GeneralRef`/named-entity-table handling."""

    def __init__(self):
        super().__init__(convert_charrefs=True)
        self.root = ElementNode(name="html")
        self._stack: List[ElementNode] = [self.root]

    def handle_starttag(self, tag, attrs):
        tag = tag.lower()
        auto_close = _AUTO_CLOSE.get(tag)
        if auto_close and len(self._stack) > 1 and self._stack[-1].name in auto_close:
            self._stack.pop()
        node = ElementNode(name=tag, attrs=dict(attrs))
        self._stack[-1].children.append(node)
        if tag not in _VOID_TAGS:
            self._stack.append(node)

    def handle_startendtag(self, tag, attrs):
        self._stack[-1].children.append(ElementNode(name=tag.lower(), attrs=dict(attrs)))

    def handle_endtag(self, tag):
        tag = tag.lower()
        # Real-world HTML routinely has mismatched/stray close tags (a
        # `<p>` never closed before the next one starts, an extra
        # `</div>`) - HTMLParser doesn't reject these, so this must not
        # either. Pop back to the nearest matching open element if one
        # exists on the stack; otherwise ignore the stray tag. Never pop
        # the synthetic root.
        for i in range(len(self._stack) - 1, 0, -1):
            if self._stack[i].name == tag:
                del self._stack[i:]
                return

    def handle_data(self, data):
        if not data:
            return
        children = self._stack[-1].children
        if children and isinstance(children[-1], TextNode):
            children[-1].text += data
        else:
            children.append(TextNode(text=data))


def _element_value(node: Union[TextNode, ElementNode]) -> str:
    """`XElement.Value` equivalent: all descendant text, concatenated,
    ignoring element boundaries entirely."""
    out: List[str] = []

    def walk(n):
        if isinstance(n, TextNode):
            out.append(n.text)
        else:
            for c in n.children:
                walk(c)

    walk(node)
    return "".join(out)


def _find_descendants_named(node: ElementNode, name: str, out: List[ElementNode]) -> None:
    if node.name == name:
        out.append(node)
    for c in node.children:
        if isinstance(c, ElementNode):
            _find_descendants_named(c, name, out)


def _find_named_inclusive(node: Union[TextNode, ElementNode], name: str) -> Optional[ElementNode]:
    if isinstance(node, ElementNode):
        if node.name == name:
            return node
        for c in node.children:
            found = _find_named_inclusive(c, name)
            if found is not None:
                return found
    return None


def _direct_children_named(node: ElementNode, name: str) -> List[ElementNode]:
    return [c for c in node.children if isinstance(c, ElementNode) and c.name == name]


def _make_image_block(el: ElementNode) -> Block:
    return Block(block_kind=BlockType.IMAGE, image_path=el.attrs.get("src", ""), image_alt=el.attrs.get("alt", ""))


def _collect_runs(el: ElementNode, runs: List[Run], bold: bool = False, italic: bool = False, underline: bool = False) -> None:
    for node in el.children:
        if isinstance(node, TextNode):
            if node.text:
                runs.append(Run(text=node.text, bold=bold, italic=italic, underline=underline))
        else:
            tag = node.name
            b = bold or tag in ("b", "strong")
            i = italic or tag in ("i", "em")
            u = underline or tag == "u"
            _collect_runs(node, runs, b, i, u)


def _parse_children(parent: ElementNode, blocks: List[Block]) -> None:
    for node in parent.children:
        if isinstance(node, ElementNode):
            _parse_element(node, blocks)


def _parse_element(el: ElementNode, blocks: List[Block]) -> None:
    tag = el.name

    if tag in ("h1", "h2", "h3", "h4", "h5", "h6"):
        level = int(tag[1])
        blocks.append(Block(block_kind=BlockType.HEADING, level=level, style=f"Heading {level}", runs=[Run(text=_element_value(el))]))
    elif tag == "p":
        imgs: List[ElementNode] = []
        _find_descendants_named(el, "img", imgs)
        for img in imgs:
            blocks.append(_make_image_block(img))
        runs: List[Run] = []
        _collect_runs(el, runs)
        if runs:
            blocks.append(Block(block_kind=BlockType.PARAGRAPH, style="Normal", runs=runs))
    elif tag == "img":
        blocks.append(_make_image_block(el))
    elif tag == "figcaption":
        runs = []
        _collect_runs(el, runs)
        if runs:
            blocks.append(Block(block_kind=BlockType.PARAGRAPH, style="Normal", runs=runs))
    elif tag == "blockquote":
        blocks.append(Block(block_kind=BlockType.QUOTE, style="Quote", runs=[Run(text=_element_value(el))]))
    elif tag in ("pre", "code"):
        blocks.append(Block(block_kind=BlockType.CODE, style="Code", runs=[Run(text=_element_value(el))]))
    elif tag in ("ul", "ol"):
        for li in _direct_children_named(el, "li"):
            blocks.append(Block(block_kind=BlockType.LIST, is_ordered=(tag == "ol"), style="Normal", runs=[Run(text=_element_value(li))]))
    elif tag == "br":
        pass
    elif tag in _SKIP_TAGS:
        pass
    else:
        _parse_children(el, blocks)


def import_html(html_text: str, fallback_title: str) -> Document:
    builder = _TreeBuilder()
    builder.feed(html_text)
    builder.close()

    body = _find_named_inclusive(builder.root, "body") or builder.root

    title = fallback_title
    title_node = _find_named_inclusive(builder.root, "title")
    if title_node is not None:
        t = _element_value(title_node).strip()
        if t:
            title = t

    blocks: List[Block] = []
    _parse_children(body, blocks)

    return Document(metadata=DocumentMetadata(title=title), pages=[Page(number=1, blocks=blocks)])
