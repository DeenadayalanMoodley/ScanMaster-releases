// Mirrors _BUILTIN_STYLES in dom.py.

using System.Collections.Generic;

namespace ScanMaster.Core.Dom;

public static class BuiltinStyles
{
    // Half-points: 24pt = 480, 18pt = 360, 14pt = 280, 13pt = 260, 12pt = 240, 10pt = 200
    private static Style S(string name, string? basedOn, bool? bold, bool? italic,
        string face, int sizeHp, int spaceBefore = 0, int spaceAfter = 0,
        string? alignment = null) => new()
    {
        Name        = name,
        BasedOn     = basedOn,
        Bold        = bold,
        Italic      = italic,
        FontFace    = face,
        FontSize    = sizeHp,
        SpaceBefore = spaceBefore,
        SpaceAfter  = spaceAfter,
        Alignment   = alignment,
    };

    public static readonly IReadOnlyList<Style> All = new[]
    {
        S("Normal",    null,     false, false, "Times New Roman", 240),
        S("Heading 1", "Normal", true,  false, "Arial",           480, 240, 120),
        S("Heading 2", "Normal", true,  false, "Arial",           360, 200, 100),
        S("Heading 3", "Normal", true,  true,  "Arial",           280, 160,  80),
        S("Heading 4", "Normal", true,  false, "Arial",           260),
        S("Heading 5", "Normal", true,  true,  "Arial",           240),
        S("Heading 6", "Normal", false, true,  "Arial",           240),
        S("Quote",     "Normal", false, true,  "Times New Roman", 240, 0, 0),
        S("Code",      "Normal", false, false, "Courier New",     200),
        S("Header",    "Normal", false, false, "Times New Roman", 240, 0, 0, "right"),
        S("Footer",    "Normal", false, false, "Times New Roman", 240, 0, 0, "center"),
        S("Caption",   "Normal", false, true,  "Times New Roman", 200),
    };

    public static Dictionary<string, Style> CreateDefault()
    {
        var d = new Dictionary<string, Style>(StringComparer.OrdinalIgnoreCase);
        foreach (var s in All)
            d[s.Name] = s;
        return d;
    }
}
