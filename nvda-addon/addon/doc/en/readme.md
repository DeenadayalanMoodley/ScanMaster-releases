# ScanMaster Accessibility

Makes NVDA use ScanMaster's own UIA text provider (heading level, named
paragraph style, language) in its document editor, instead of NVDA's
built-in handling for the RICHEDIT50W control class, which has no concept
of either and causes duplicate speech when reading.

## What this add-on does

NVDA hardcodes the RICHEDIT50W window class into a list of window classes
it never treats as UIA-capable, and instead uses its own built-in,
TOM-based RichEdit reader for them. ScanMaster ships a real, custom
server-side UIA provider for its editor that NVDA would otherwise never
consult. This add-on overrides that one window class, for ScanMaster only,
via the `isGoodUIAWindow` mechanism NVDA documents for exactly this
purpose, so NVDA uses ScanMaster's own provider - the same one JAWS and
Windows Narrator already read through.

## NVDA+F7: list of hyperlinks

ScanMaster's editor is not a browse-mode document, so NVDA's own Elements
List cannot show its links. With this add-on, NVDA+F7 in ScanMaster opens
ScanMaster's Hyperlinks List (Insert > Hyperlinks List, Ctrl+Shift+F7)
instead. The list shows every link with its address; Enter goes to it, and
there are buttons to open, edit or remove it.

## Requirements

NVDA 2023.1 or later. No configuration needed - it activates automatically
whenever ScanMaster's editor has focus, and does nothing in any other
application.

Source of truth: this file is converted to `readme.html` (the file NVDA
actually opens via `docFileName` in `manifest.ini`) - edit this one and
regenerate, don't edit the HTML directly.
