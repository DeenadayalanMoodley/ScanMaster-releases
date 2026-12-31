# Typeset equations and the NVDA add-on (2.94.0)

Built as a trial on branch `equation-trial` (builds `dist\ScanMaster-equation-trial*`), released as 2.94.0, on by default.
Set the environment variable `SCANMASTER_TYPESET_EQUATIONS=0` (or the setting `prefs.equation_typeset` to 0) to turn the drawing off.

## What it does
- **Drawing.** `rust/scanmaster-app/src/typeset_equations.rs` turns each equation's MathML into an SVG with `math_svg` (Cambria Math outlines) and
  gives it to the shim (`smqh_editor_set_equation_picture`). The shim (`native/qt_host/src/qt_host.cpp`, class `EquationEdit`) draws it over the
  equation's readable text after the normal paint (covers the text's rectangle with the base colour, fills the glyph path). The caret and selection
  are drawn in the picture at the same fraction of its width as the position in the text (an estimate). Nothing in the text, the formats, saving or
  the UI Automation text changes, so the qwindows patch and NVDA's text reading are as before.
- **Movement.** No hop: Left/Right go a character of the readable text at a time. `SmqhEditor::equationKey` takes Ctrl(+Shift)+Left/Right only
  when a picture exists and an equation is involved: inside an equation to the next/previous *part* (`equationParts`, a tokenizer on the text: digit runs,
  letters or function names, runs of super/subscripts, brackets, other symbols), else to the end/start of the equation, and from outside the usual
  word move that stops at the start/end of an equation it would pass.
- **Line endings.** `SmqhEditor::wordKey` takes Ctrl(+Shift)+Left/Right everywhere: Qt's word move stops at the end of every non-empty line and on every
  blank line; `wordTarget` passes over those stops (a line ending belongs to the word before it). Tests: `spike/word_move_test.cpp`, `spike/eq_nav_test.cpp`.
- **The wire.** On every caret move in or at the edge of an equation (and once when it leaves) the **shim** writes `nvda-equation-<pid>.json` in the
  data folder (QSaveFile), before NVDA's own UIA event: `seq, pid, unit (char|part), selecting, inside, caret, text, mathml, moved, movedFrom,
  wasInside, grew, partStart, partEnd`. The data folder is the one ScanMaster uses (portable: next to `portable.marker`; installed:
  `%LOCALAPPDATA%\ScanMaster`). One file per running program, removed at exit (`typeset_equations::clean_up_at_exit`); files a day old are removed at start.
- **NVDA add-on.** `nvda-addon/scanmaster-equations` (appModule `scanmaster`, version 1.0.0, minimumNVDAVersion 2026.1.0 (first 64-bit-only NVDA, add-on API BACK_COMPAT_TO 2026.1.0, Python 3.13), lastTestedNVDAVersion 2026.3.3 (the user's version; not run by us), Python only, no native code): finds the data folder the same way
  ScanMaster does (`dataFolder`), writes `nvda-addon-<pid>.json` to tell the program it is there (the program then leaves equations to the add-on;
  without it the program announces an equation itself, as in 2.93), reads the program's own file on each caret event, cancels NVDA's raw reading of the move and
  speaks the symbol or part in maths terms, "Equation" on entering, "Out of equation" on leaving, "selected/unselected". NVDA+Alt+M calls
  `mathPres.interactWithMathMl` with the MathML from the file.
- **Shipping.** `build-release-rust.ps1` packs the add-on into `dist\...\addons\ScanMaster-equations.nvda-addon` (installer and portable zip both carry it).
  Help > Install the NVDA Add-on for Equations asks, then opens the file (NVDA offers to install it); never opened otherwise.
- **Old add-on.** "ScanMaster Accessibility" 1.1.0 (`nvda-addon/addon`, `buildVars.py`, `scanMaster-1.1.0.nvda-addon`, for the old RichEdit editor) uses the
  same appModule name and was never shipped by the build scripts; help no longer offers it (it said NVDA+F7 opened the links list). Left in the tree as history.

## Facts checked in NVDA's source (master, 2026-12-31)
Maths comes from `mathPres`: Word's through the UIA property `Word.MathML` read only by `NVDAObjects/UIA/wordDocument.py`; `script_interactWithMath`
needs a review position with MathML or a navigator object with role MATH. There is no way to hand NVDA a MathML from a plain edit's text, hence the add-on.
Add-on API in 2026.3.3: `BACK_COMPAT_TO` 2026.1.0 (2026.1: Python 3.13 and 64-bit); manifest fields as in source/addonHandler; `mathPres.interactWithMathMl(mathMl, sourceObj=None)` unchanged for us.

## Verified
Key-event tests with the real shim (`eq_nav_test`, `word_move_test`), the add-on's logic with stubbed NVDA modules (`nvda-addon/tests`), and
`scripts/equation-trial-e2e.ps1` in a scratch copy (posted messages; a picture of the editor is saved). Nothing was heard through a screen reader.

## Not verified / limits
Real NVDA behaviour (speech timing, whether the default reading of a move is fully replaced, NVDA+Alt+M, braille), JAWS and Narrator (not covered),
parts and symbol names come from the readable text and not the MathML structure, maths braille only while exploring, Shift+selection painting,
high-contrast/dark colours, very long documents (every caret move scans the equation ranges), identical adjacent equations merge, typing inside an
equation edits its text and not the picture.
