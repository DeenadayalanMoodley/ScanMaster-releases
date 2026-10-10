# ScanMaster patched qwindows.dll

Purpose: a ScanMaster-owned build of Qt 6.11.2's Windows platform
plugin, patched to expose two accessibility attributes that stock
Qt (and BookMaster's own patch) do not: **heading level** and
**named paragraph style**. This is ScanMaster's differentiator over
BookMaster — a screen-reader user should hear "heading 2" and
"Title style" when NVDA's formatting query lands on those runs.

The patch is a superset of BookMaster's:

1. Start with a fresh Qt 6.11.2 source tree (same archive
   BookMaster pins).
2. Apply BookMaster's `patch_qt.py` — adds font/weight/color/
   underline/strikethrough/alignment/super-sub attributes,
   `TextUnit_Format` movement, and `FindAttribute` semantics.
3. Apply ScanMaster's additional patch (`patch_qt_scanmaster.py`)
   — adds `UIA_StyleNameAttributeId` (40033) and heading-level
   handling per paragraph, and tables as a real grid
   (`scanmaster_table_p.h`: table/cell accessibles, a range's
   enclosing cell from `GetEnclosingElement`, `RangeFromChild` for
   cells, cell/frame markers read as line breaks).

Build inputs (Qt source archive, SDK, Vulkan headers) are shared
with BookMaster's cache under `d:/projects/bookmaster/build/`, so
we don't re-download hundreds of MB.

## Layout

- `patch_qt_scanmaster.py` — additive patch on top of BookMaster's
- `scanmaster_formatting_p.h` — heading/style helpers, complements
  BookMaster's `formatting_p.h`
- `CMakeLists.txt` — builds the modified qwindows.dll
- `build.ps1` — orchestrator: prepare a fresh source tree, apply
  BookMaster's patch, apply ours, then build

## Outputs

`bin/platforms/qwindows.dll` — the ScanMaster-patched plugin. The
shim's `deploy_qt_runtime.ps1` (via a `-PatchedQwindows` argument)
overlays this over the stock plugin windeployqt places.

## Version compatibility

Qt 6.11.2 exact. The BookMaster patch's version guard also fires
here; substituting a different Qt version is refused.
