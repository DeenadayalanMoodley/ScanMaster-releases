# Typeset equations and the NVDA add-on (trial, 2026-12-31)

Not released. Branch `equation-trial` (a separate worktree, `D:\Projects\ScanMaster-eqtrial`), so the 2.93.0 release tree is untouched.
Everything is off unless `equation-trial.marker` is in the program's data folder (or `SCANMASTER_EQUATION_TRIAL=1`).

## What it does
- **Drawing.** `rust/scanmaster-app/src/equation_trial.rs` turns each equation's MathML into an SVG with `math_svg` (Cambria Math outlines) and
  gives it to the shim (`smqh_editor_set_equation_picture`). The shim (`native/qt_host/src/qt_host.cpp`, class `EquationEdit`) draws it over the
  equation's readable text after the normal paint: it covers the text's rectangle with the base colour (or the selection colour) and fills the glyph
  path. Equations wrapped over two lines keep their readable text. Nothing in the text, the formats, the saving or the UI Automation text changes,
  so the qwindows patch and NVDA's text reading are as before.
- **Caret.** Once a picture exists, a `cursorPositionChanged` handler moves a caret that lands inside an equation to its start or end (the
  direction of travel; the nearer end for a mouse click). Before any picture it returns at once.
- **Wire.** When the equation under the caret (just before its first character) or the whole selected equation changes, the app writes
  `nvda-equation.json` (`{"seq","pid","mathml"}`) in its data folder, atomically. Nothing is written when there is no equation involved.
- **NVDA add-on.** `nvda-addon/scanmaster-equations` (appModule `scanmaster`): after a caret or focus event it waits 120 ms, reads the file (only
  the one of its own process), and speaks the equation with `mathPres.speechProvider` (MathCAT) or says "Out of equation". NVDA+Alt+M calls
  `mathPres.interactWithMathMl`, which is what NVDA's own command calls for Word. In the trial the app's own equation announcement is off.

## Facts checked in NVDA's source (master, 2026-12-31)
Maths comes from `mathPres`: Word's through the UIA property `Word.MathML` read only by `NVDAObjects/UIA/wordDocument.py`; `script_interactWithMath`
needs a review position with MathML or a navigator object with role MATH. There is no way to hand NVDA a MathML from a plain edit's text, hence the add-on.
NVDA 2025.x and later ship MathCAT; older versions have it as an add-on that registers with the same `mathPres` providers.

## Verified
`scripts/equation-trial-e2e.ps1` (posted messages to a scratch copy; picture of the editor saved): the four sample equations are drawn typeset, the caret
stops at each equation's start, the wire file names the equation and empties after it, the saved HTML still has all four, and a copy without the marker
writes no file. The add-on's logic was run with stubbed NVDA modules. Nothing was heard through a screen reader.

## Not verified
Real NVDA behaviour (speech, interrupting the character NVDA reads when it lands on the equation, NVDA+Alt+M, braille), Shift+selection painting,
high-contrast/dark colours, very long documents (every caret move scans the equation ranges), that the qwindows/NVDA-verified editing is unchanged.
