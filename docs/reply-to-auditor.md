Hello Robert,

Thank you for the audit of 2.30.0. Here is what we found and fixed.

Fixed (releases 2.31.2 to 2.31.5):
- The crash on "Text extraction only" (and on Auto for an all-text PDF) was real, in pdf_import.rs, present since 2.22.0. Fixed in 2.31.2. A fault during import now shows a message instead of closing the program.
- Your Ceed1.pdf has a damaged hidden text layer (noise on all four pages). It was counted as real text. Pages like that are now treated as scanned, so the dialog defaults to OCR for them.
- Imports now join wrapped lines, make headings from short capital-letter lines, and make real tables from rows of figures. On your Tesseract output this gives 9 headings and 4 tables instead of 364 plain paragraphs.
- The dialog now says what each method keeps, including which engines handle equations.

Points we could not confirm:
- The report says figures were dropped; Ceed1.pdf has no embedded images.
- The 0 headings / 0 tables / 0 equations figures are from the Tesseract path, because text extraction crashed.
- "&Import exposes ControlType Pane": the dialog uses standard Windows push buttons, so we could not reproduce this. If you have the UI Automation dump, please send it.
- Docling (Plugin Manager) already keeps headings and tables and is used by Auto when installed. Please include it in the next run.

Missing from the package, though listed and checksummed: test_v230_pdf_conversion.ps1, create_sample_doc.ps1, typing_equations.txt. Could you send them?

Please re-run on the latest release (2.31.5).
