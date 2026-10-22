"""Python port of the Rust `scanmaster-core::builtin_styles` module
(itself a port of `ScanMaster.Core/Dom/BuiltinStyles.cs`)."""

from __future__ import annotations

from typing import Dict, Optional

from .dom import Style

# Half-points: 24pt = 480, 18pt = 360, 14pt = 280, 13pt = 260, 12pt = 240,
# 10pt = 200 - matching the Rust/C# helper's own comment.


def _paragraph_style(
    name: str,
    based_on: Optional[str],
    bold: Optional[bool],
    italic: Optional[bool],
    face: str,
    size_hp: int,
    space_before: int,
    space_after: int,
    alignment: Optional[str],
    style_type: str,
) -> Style:
    return Style(
        name=name,
        based_on=based_on,
        style_type=style_type,
        bold=bold,
        italic=italic,
        font_face=face,
        font_size=size_hp,
        space_before=space_before,
        space_after=space_after,
        alignment=alignment,
    )


def _character_style(
    name: str,
    bold: Optional[bool],
    italic: Optional[bool],
    underline: Optional[bool],
    face: Optional[str],
    colour: Optional[str],
) -> Style:
    return Style(
        name=name,
        based_on=None,
        style_type="character",
        bold=bold,
        italic=italic,
        underline=underline,
        font_face=face,
        colour=colour,
    )


def all_styles() -> list[Style]:
    """All built-in styles, in the same order as the Rust/C# `All` array."""
    return [
        _paragraph_style("Normal", None, False, False, "Times New Roman", 240, 0, 0, None, "paragraph"),
        # Headings are linked styles in Word (paragraph-or-character).
        _paragraph_style("Heading 1", "Normal", True, False, "Arial", 480, 240, 120, None, "linked"),
        _paragraph_style("Heading 2", "Normal", True, False, "Arial", 360, 200, 100, None, "linked"),
        _paragraph_style("Heading 3", "Normal", True, True, "Arial", 280, 160, 80, None, "linked"),
        _paragraph_style("Heading 4", "Normal", True, False, "Arial", 260, 0, 0, None, "linked"),
        _paragraph_style("Heading 5", "Normal", True, True, "Arial", 240, 0, 0, None, "linked"),
        _paragraph_style("Heading 6", "Normal", False, True, "Arial", 240, 0, 0, None, "linked"),
        _paragraph_style("Quote", "Normal", False, True, "Times New Roman", 240, 0, 0, None, "paragraph"),
        _paragraph_style("Code", "Normal", False, False, "Courier New", 200, 0, 0, None, "paragraph"),
        _paragraph_style("Header", "Normal", False, False, "Times New Roman", 240, 0, 0, "right", "paragraph"),
        _paragraph_style("Footer", "Normal", False, False, "Times New Roman", 240, 0, 0, "center", "paragraph"),
        _paragraph_style("Caption", "Normal", False, True, "Times New Roman", 200, 0, 0, None, "paragraph"),
        # Built-in character styles.
        _character_style("Emphasis", None, True, None, None, None),
        _character_style("Strong", True, None, None, None, None),
        _character_style("Code Char", None, False, None, "Courier New", None),
    ]


def create_default() -> Dict[str, Style]:
    """Mirrors the Rust/C# `CreateDefault()`. Note: exact-keyed by each
    style's own name (already consistently-cased in `all_styles()` above)
    - see `Document.style()` for case-insensitive lookup."""
    return {s.name: s for s in all_styles()}
