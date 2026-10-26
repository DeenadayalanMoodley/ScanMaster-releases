# Audit of ScanMaster 2.30.0 (Robert Danaraj): findings and fix plan

Source: `G:\ScanMaster_v2.30.0_Audit_Package`. Findings were checked against the current code (2.31.1).

## Confirmed issues

### 1. Text-only PDF import crashes the app (critical, real)
- `pdf_import.rs` `do_import` calls `cloud_document_mode(&to_engine_choice(effective_method))` before the text-only branch.
- For `Method::Text`, `to_engine_choice` hits `unreachable!` (`pdf_import.rs:840`).
- That call is inside an `extern "system"` window procedure, so the panic cannot unwind and the process aborts, which matches `panic.log`.
- It hits "Text extraction only" and "Auto" on an all-text PDF. The dialog picks "Text extraction only" by default for such a PDF, so the default path crashes.
- Introduced by commit 2656c7a (whole PDF to cloud OCR, Sept 2026, shipped from v2.22.0). It has been broken since then.
- Untested: no test covers Text through `do_import`.

### 2. Text import (and OCR) produce a flat document (real, design gap)
- `pdf::page_text_to_blocks` and `text_to_blocks` make one paragraph per line. This gives 364 paragraphs for 4 pages, with hard-wrapped lines never rejoined.
- No headings are detected. `promote_visual_headings` is only used for DOCX results from cloud services.
- No tables are detected; they are flattened into text.
- No equations are detected.
- Docling (the add-on) already keeps headings and tables. The audit did not use it, so its recommendation #3 is partly already done.
- Equations are still not turned into MathML by any path except Mathpix and Docling output. This is worth checking.

### 3. Panics anywhere in a window procedure kill the app (robustness, real)
- Every dialog procedure is `extern "system"`. Any panic aborts with "panic in a function that cannot unwind".
- Import work should be isolated so one bug cannot lose the user's open documents.

## Report claims that are wrong or not verified

- The report says OCR "drops figures". `Ceed1.pdf` has 0 embedded images (PyMuPDF), so nothing was dropped. A vector drawing would need a render-to-image step.
- The 0 headings, 0 tables, 0 math numbers are from the Tesseract path. They are not from text extraction, which crashed. The report's table mixes the two paths.
- Tesseract on a scanned journal page gives noise ("apphed", "ts" for "is"). This is OCR accuracy on poor input; the PDF's own text layer is the same noise.
- Claim: `&Import` exposes UIA ControlType Pane instead of Button. The dialog uses real `BUTTON` class controls, so this is probably a test-script artifact. Not reproduced; needs a UIA dump to confirm.
- Package defects: `test_v230_pdf_conversion.ps1`, `create_sample_doc.ps1` and `typing_equations.txt` are listed and checksummed but are not in the folder. The paths in the report are `C:\salo\...`. `panic.log` is stamped 08:06 but the app log says 15:51. These do not affect the code.
- It audited 2.30.0. The Explore Equation points are out of date after 2.31.x.
- The "Text.txt" capture runs paragraphs together because UIA text had no line breaks. It is likely a capture artifact, not an import defect.

## Plan

1. **Fix the crash (do first, ship as 2.31.2).**
   - In `do_import`, compute the engine only for methods that use one: skip `cloud_document_mode(...)` when `effective_method` is `Text`.
   - Make `to_engine_choice` return `Option` instead of `unreachable!`, and remove the other `unreachable!`.
   - Add a test that drives the pre-OCR decision logic for Text, Auto all-text, Auto all-scanned and Auto mixed with no panic. Move that logic into a plain function so it is testable.
   - Verify live: import `Ceed1.pdf` with Text and with Auto.
2. **Guard against panics in dialog procedures.** Wrap the `do_import` call and the dialog message handlers in `catch_unwind`, log the panic and show a message box.
3. **Structure for text and OCR imports.**
   - Rejoin hard-wrapped lines into paragraphs (a line ending without sentence punctuation, followed by a lowercase start, or by hyphenation).
   - Detect headings from font size and weight for text-layer PDFs (via lopdf or pdfium-style extraction) and from all-caps short lines for OCR.
   - Detect tables from aligned columns and numeric rows; start with text-layer PDFs.
   - Use Docling automatically when installed (already so for Auto) and show a clear note on the dialog suggesting Docling when a PDF has tables or equations.
4. **Equations.** Offer the Mathpix route and the Docling formula output for STEM PDFs, and make clear in the dialog which engines keep equations. Longer term: a local formula-to-LaTeX step.
5. **UIA check on the Import button.** Dump the control tree for the dialog; fix only if a real mismatch exists.
6. **Reply to the auditor.** Ask for the missing scripts, ask them to re-run on 2.31.x including Docling, and note the corrected figures.
