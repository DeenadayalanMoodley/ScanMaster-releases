# Help audit, 2026-12-18

Method: every menu item (parsed from `main.rs`), every default shortcut (`FEATURE_REGISTRY` in
`dialogs/keyboard_manager.rs`), every Preferences page and the changelog from 2.62.0 were compared with the
help pages. `scripts/build-help.py --check` now repeats the first two comparisons on every run (and the Rust
test `help_is_built` runs it), so they cannot drift again.

## Wrong or stale statements found, and fixed

- Speech page said F3 pauses and resumes. F3 is a legacy (C#) key; in this program Ctrl+F2 and F2 are
  Play / Pause toggles. Fixed.
- Preferences page said Ctrl+, opens Preferences. `tools.preferences` has no default key. Fixed.
- Batch Report text said "ScanMaster does not detect barcodes". 2.81.0 added a Barcode column. Fixed.
- Tables chapter said only Read Position has a default shortcut; Go to Cell, first/last cell, Read Row and
  Column, Split Table and Move Row all have defaults. Fixed (new Tables page has a command table).
- Keyboard Manager page listed categories `nav` and `doc` that no longer exist and omitted Table, View, Review,
  Help. Rewritten from the registry.
- Getting Started listed the menus without Table (Alt+B).
- Shortcuts page lacked Alt+Enter (Page Information), the scan-from-any-program key, the picture zoom commands,
  Normal Size.
- Preferences page lacked: Keep recovery copies, Never save a PDF without tags, Look for barcodes and QR codes.
- Scanning page never mentioned the Driver list (WIA, WIA 1, WIA 2, TWAIN, eSCL).
- Index had a "Security notes in this release" section that was two lines from an old beta.
- Menu names that differed from the help: Text Color (help said Colour), Remove Hyperlink (keep the text),
  Cut Hyperlink, Insert Columns to the Right, Delete Cell, Shift Cells Up, Picture: Fit Width / Zoom In / Zoom Out,
  Increase/Decrease/Reset Rate, Volume, Pitch, Current Character, Previous Line, Previous Sentence.
- No page mentioned Pandoc (nothing to remove). Old limits (RTF opens as text, editor loses fonts) were already
  gone from the pages.

## Added

first_steps (scan, OCR, listen, audio, talking book), tables (moved out of Writing and Formatting, with a table of
every command), file_formats (what is kept and lost, with a real table), security_and_privacy (what is sent where),
troubleshooting, whats_new (2.62.0 to 2.81.0, hand-written to match CHANGELOG.md). Phonon is described as a
separately updated add-on.

## Not done / needs a decision

- **No per-dialog F1 help.** F1 always opens the manual; only three menu items open a page (`getting_started`,
  `keyboard_shortcuts`, `index`). There is no table of dialog to page and anchor, so none could be checked. Adding
  one means code (`show_help_topic` calls in each dialog); not done.
- `help/scan_master.hhp` and `scan_master.hhc` (old CHM project) are stale and unused by the build; they could be
  deleted.
- whats_new.html is written by hand; it needs a new section each release.
- The PaddleOCR measurement paragraph in Scanning and OCR is very long to hear; left because that session owns it.
- "Scanner listed twice": the Device list shows `name [protocol]` per driver; whether one scanner really appears
  twice was not reproduced (no scanner here), so Troubleshooting says so.

## Documented but not verified with a screen reader

Barcodes, Page Information and the scan key; the page picture beside the text; Batch Report and Compare OCR
Results; Read Only; NIMAS Book Details; every saved format (no DAISY player or screen reader); the security page's
wording of the confirm messages; Troubleshooting and First steps as a whole (read for sense, not listened to);
JAWS behaviour of the table commands.

## Claims checked against code

Update check only runs from Help > Check for updates (one caller); the Plugin Manager catalog is signature checked
and add-on files are SHA-256 checked; Ask AI About These Results confirms before sending (MB_YESNO, default No);
Read on caret move is off by default; Never save a PDF without tags is off by default.
