"""ArcScan named styles registry.

Built-in styles: Normal, Heading 1-6, Quote, Code.
User styles can be added, edited, and deleted.  All user styles are
persisted under the ``Styles/UserStyles`` key in ``wx.Config`` as a
JSON string.
"""

import json
import wx

# wx.Config key (relative to the active config path set by the app).
_CONFIG_STYLES_KEY = "Styles/UserStyles"

# -----------------------------------------------------------------------
# Built-in style definitions.
# Alignment values correspond to wx.TEXT_ALIGNMENT_* constants:
#   1 = LEFT, 2 = CENTRE, 3 = RIGHT, 4 = JUSTIFIED
# -----------------------------------------------------------------------
_BUILTIN_STYLES: list[dict] = [
    {
        "name":       "Normal",
        "font_face":  "Times New Roman",
        "font_size":  12,
        "bold":       False,
        "italic":     False,
        "underline":  False,
        "alignment":  1,
    },
    {
        "name":       "Heading 1",
        "font_face":  "Arial",
        "font_size":  24,
        "bold":       True,
        "italic":     False,
        "underline":  False,
        "alignment":  1,
    },
    {
        "name":       "Heading 2",
        "font_face":  "Arial",
        "font_size":  20,
        "bold":       True,
        "italic":     False,
        "underline":  False,
        "alignment":  1,
    },
    {
        "name":       "Heading 3",
        "font_face":  "Arial",
        "font_size":  16,
        "bold":       True,
        "italic":     False,
        "underline":  False,
        "alignment":  1,
    },
    {
        "name":       "Heading 4",
        "font_face":  "Arial",
        "font_size":  14,
        "bold":       True,
        "italic":     True,
        "underline":  False,
        "alignment":  1,
    },
    {
        "name":       "Heading 5",
        "font_face":  "Arial",
        "font_size":  12,
        "bold":       True,
        "italic":     False,
        "underline":  False,
        "alignment":  1,
    },
    {
        "name":       "Heading 6",
        "font_face":  "Arial",
        "font_size":  10,
        "bold":       True,
        "italic":     False,
        "underline":  False,
        "alignment":  1,
    },
    {
        "name":       "Quote",
        "font_face":  "Times New Roman",
        "font_size":  12,
        "bold":       False,
        "italic":     True,
        "underline":  False,
        "alignment":  1,
    },
    {
        "name":       "Code",
        "font_face":  "Courier New",
        "font_size":  10,
        "bold":       False,
        "italic":     False,
        "underline":  False,
        "alignment":  1,
    },
]

# Immutable set of built-in names — used to prevent deletion/rename.
BUILTIN_NAMES: frozenset[str] = frozenset(s["name"] for s in _BUILTIN_STYLES)


class StyleRegistry:
    """Registry of named paragraph/character styles for ArcScan.

    Holds the nine built-in styles plus any user-created custom styles.
    User styles are persisted to ``wx.Config`` as a JSON string.
    """

    def __init__(self, config: wx.Config) -> None:
        self._config = config
        # Start with built-ins (deep-copied so mutations never affect defaults).
        self._styles: dict[str, dict] = {
            s["name"]: dict(s) for s in _BUILTIN_STYLES
        }
        self._load_user_styles()

    # ------------------------------------------------------------------
    # Read access
    # ------------------------------------------------------------------

    def get_style(self, name: str) -> dict | None:
        """Return a copy of the style dict, or ``None`` if not found."""
        entry = self._styles.get(name)
        return dict(entry) if entry else None

    def get_names(self) -> list[str]:
        """Return all style names: built-ins first (fixed order), then user
        styles sorted alphabetically."""
        builtin = [s["name"] for s in _BUILTIN_STYLES if s["name"] in self._styles]
        user    = sorted(n for n in self._styles if n not in BUILTIN_NAMES)
        return builtin + user

    def is_builtin(self, name: str) -> bool:
        """Return ``True`` if *name* refers to a built-in style."""
        return name in BUILTIN_NAMES

    # ------------------------------------------------------------------
    # Write access (user styles only)
    # ------------------------------------------------------------------

    def add_style(self, style_dict: dict) -> None:
        """Add a new user style.

        Raises ``ValueError`` if the name already exists.
        """
        name = style_dict.get("name", "").strip()
        if not name:
            raise ValueError("Style name cannot be empty.")
        if name in self._styles:
            raise ValueError(f"A style named \"{name}\" already exists.")
        self._styles[name] = dict(style_dict)
        self._save_user_styles()

    def update_style(self, style_dict: dict) -> None:
        """Update an existing user style.  Built-in styles are ignored silently."""
        name = style_dict.get("name", "")
        if name in BUILTIN_NAMES:
            return
        if name in self._styles:
            self._styles[name] = dict(style_dict)
            self._save_user_styles()

    def delete_style(self, name: str) -> None:
        """Delete a user style.  Built-in styles cannot be deleted."""
        if name in BUILTIN_NAMES:
            return
        self._styles.pop(name, None)
        self._save_user_styles()

    # ------------------------------------------------------------------
    # Apply
    # ------------------------------------------------------------------

    def apply_style(self, editor, name: str) -> None:
        """Apply the named style to the current selection or current paragraph.

        Falls back to the current paragraph when nothing is selected, and to
        SetDefaultStyle when the document is empty.
        """
        style = self._styles.get(name)
        if style is None:
            return
        weight = wx.FONTWEIGHT_BOLD   if style.get("bold",    False) else wx.FONTWEIGHT_NORMAL
        fstyle = wx.FONTSTYLE_ITALIC  if style.get("italic",  False) else wx.FONTSTYLE_NORMAL
        font = wx.Font(
            style.get("font_size", 12),
            wx.FONTFAMILY_DEFAULT,
            fstyle,
            weight,
        )
        face = style.get("font_face", "")
        if face:
            font.SetFaceName(face)
        font.SetUnderlined(style.get("underline", False))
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

    # ------------------------------------------------------------------
    # Persistence
    # ------------------------------------------------------------------

    def _save_user_styles(self) -> None:
        user_styles = [
            s for name, s in self._styles.items()
            if name not in BUILTIN_NAMES
        ]
        self._config.Write(_CONFIG_STYLES_KEY, json.dumps(user_styles, ensure_ascii=False))
        self._config.Flush()

    def _load_user_styles(self) -> None:
        json_str = self._config.Read(_CONFIG_STYLES_KEY, "")
        if not json_str:
            return
        try:
            for entry in json.loads(json_str):
                name = entry.get("name", "").strip()
                if name and name not in BUILTIN_NAMES:
                    self._styles[name] = dict(entry)
        except (json.JSONDecodeError, TypeError, AttributeError):
            pass
