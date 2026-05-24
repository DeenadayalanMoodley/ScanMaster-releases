"""Scan Master named styles registry — backed by SQLite via :mod:`scan_master.db`.

Built-in styles: Normal, Heading 1-6, Quote, Code, Header, Footer.
User styles can be added, edited, and deleted.  All styles are stored in
the ``styles`` table of ``preferences.db``.

Backward-compat note: the old ``wx.Config``-based constructor is kept via
an optional ``config`` parameter that is silently ignored when a
:class:`scan_master.db.DBManager` is available.  Callers should switch to
``StyleRegistry()`` with no arguments.
"""

from __future__ import annotations

import wx


# Immutable set of built-in style names.
BUILTIN_NAMES: frozenset[str] = frozenset({
    "Normal", "Heading 1", "Heading 2", "Heading 3", "Heading 4",
    "Heading 5", "Heading 6", "Quote", "Code", "Header", "Footer",
})


class StyleRegistry:
    """Registry of named paragraph/character styles for Scan Master.

    Reads and writes styles through :func:`scan_master.db.get_db`.  Styles
    are cached in memory after the first load; call :meth:`reload` to
    re-read from the database if another component has made changes.
    """

    def __init__(self, config: "wx.Config | None" = None) -> None:
        # config parameter kept for call-site compatibility; not used.
        self._styles: dict[str, dict] = {}
        self._load()

    # ------------------------------------------------------------------
    # Private helpers
    # ------------------------------------------------------------------

    def _db(self):
        from scan_master.db import get_db
        return get_db()

    def _load(self) -> None:
        self._styles = {}
        for row in self._db().get_all_styles():
            self._styles[row["name"]] = dict(row)

    # ------------------------------------------------------------------
    # Read access
    # ------------------------------------------------------------------

    def reload(self) -> None:
        """Re-read all styles from the database."""
        self._load()

    def get_style(self, name: str) -> dict | None:
        """Return a copy of the style dict, or ``None`` if not found."""
        entry = self._styles.get(name)
        return dict(entry) if entry else None

    def get_names(self) -> list[str]:
        """Return all style names: built-ins first (fixed order), then user
        styles sorted alphabetically."""
        builtin_order = [
            "Normal", "Heading 1", "Heading 2", "Heading 3", "Heading 4",
            "Heading 5", "Heading 6", "Quote", "Code", "Header", "Footer",
        ]
        builtin = [n for n in builtin_order if n in self._styles]
        user = sorted(n for n in self._styles if n not in BUILTIN_NAMES)
        return builtin + user

    def is_builtin(self, name: str) -> bool:
        return name in BUILTIN_NAMES

    # ------------------------------------------------------------------
    # Write access
    # ------------------------------------------------------------------

    def add_style(self, style_dict: dict) -> None:
        """Add a new user style.  Raises ``ValueError`` if name exists."""
        name = style_dict.get("name", "").strip()
        if not name:
            raise ValueError("Style name cannot be empty.")
        if name in self._styles:
            raise ValueError(f'A style named "{name}" already exists.')
        style_dict = dict(style_dict)
        style_dict["is_builtin"] = False
        self._db().upsert_style(style_dict)
        self._styles[name] = style_dict

    def update_style(self, style_dict: dict) -> None:
        """Update an existing user style.  Built-in styles are not modified."""
        name = style_dict.get("name", "")
        if name in BUILTIN_NAMES or name not in self._styles:
            return
        style_dict = dict(style_dict)
        style_dict["is_builtin"] = False
        self._db().upsert_style(style_dict)
        self._styles[name] = style_dict

    def delete_style(self, name: str) -> None:
        """Delete a user style.  Built-in styles cannot be deleted."""
        if name in BUILTIN_NAMES:
            return
        self._db().delete_style(name)
        self._styles.pop(name, None)

    # ------------------------------------------------------------------
    # Apply
    # ------------------------------------------------------------------

    def apply_style(self, editor, name: str) -> None:
        """Apply the named style to the current selection or paragraph."""
        style = self._styles.get(name)
        if style is None:
            return
        weight = wx.FONTWEIGHT_BOLD if style.get("bold") else wx.FONTWEIGHT_NORMAL
        fstyle = wx.FONTSTYLE_ITALIC if style.get("italic") else wx.FONTSTYLE_NORMAL
        font = wx.Font(
            style.get("font_size", 12),
            wx.FONTFAMILY_DEFAULT,
            fstyle,
            weight,
        )
        face = style.get("font_face", "")
        if face:
            font.SetFaceName(face)
        font.SetUnderlined(bool(style.get("underline", False)))
        attr = wx.TextAttr()
        attr.SetFont(font)
        attr.SetAlignment(style.get("alignment", wx.TEXT_ALIGNMENT_LEFT))
        start, end = editor.GetSelection()
        if start == end:
            start, end = editor.get_paragraph_range()
        if start == end:
            editor.SetDefaultStyle(attr)
        else:
            editor.SetStyle(start, end, attr)
