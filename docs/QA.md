# Scan Master QA — Verification Checklist and Screen Reader Test Matrix

## How to Use This Document

Work through each checklist item in order.  Mark each item **PASS**, **FAIL**, or
**SKIP** (with reason).  File a GitHub issue for every FAIL before shipping.

---

## 1. Installation and Startup

| # | Test | Expected | Status |
|---|------|----------|--------|
| 1.1 | `pip install -r requirements.txt` completes without errors | No pip errors | |
| 1.2 | `python main.py` launches | Window opens; one blank tab | |
| 1.3 | PyInstaller build: `pyinstaller scan_master.spec` | `dist/ScanMaster/ScanMaster.exe` produced | |
| 1.4 | Run `dist/ScanMaster/ScanMaster.exe` from a USB drive | Opens without installing Python | |
| 1.5 | Tesseract in `tools/tesseract/` provides OCR without system install | OCR works from bundled binary | |

---

## 2. Document and Tab Management

| # | Test | Expected | Status |
|---|------|----------|--------|
| 2.1 | `Ctrl+N` | New tab titled "Untitled N" | |
| 2.2 | `Ctrl+W` on a dirty tab | Prompt to save; Cancel keeps tab open | |
| 2.3 | `Ctrl+Tab` / `Ctrl+Shift+Tab` | Cycles through tabs forward / backward | |
| 2.4 | Open `.smf` file | All pages load with image and text | |
| 2.5 | Open `.docx` via Pandoc | Text flows into one or more pages | |
| 2.6 | Open `.pdf` via PyMuPDF | Each PDF page becomes a DocumentPage with image + text | |
| 2.7 | Save As `.docx` | File opens correctly in Microsoft Word | |
| 2.8 | Save As `.pdf` via Pandoc | PDF renders correctly | |
| 2.9 | `Ctrl+S` on an `.smf` document | Saves silently; dirty indicator clears | |

---

## 3. Keyboard Manager

| # | Test | Expected | Status |
|---|------|----------|--------|
| 3.1 | Every feature in `FEATURE_REGISTRY` reachable by default chord | Feature fires | |
| 3.2 | `Ctrl+Alt+K` opens Keyboard Manager | Feature tree shows all categories | |
| 3.3 | Reassign `format.bold` to `Ctrl+Shift+B`; restart | New chord still works | |
| 3.4 | Create new profile; activate it | Bindings from new profile apply | |
| 3.5 | Conflict detected when two features share a chord | Conflict shown inline without saving | |

---

## 4. Panel Navigation (F6)

| # | Test | Expected | Status |
|---|------|----------|--------|
| 4.1 | `F6` from editor | Focus moves to status bar | |
| 4.2 | `F6` again | Focus moves to standard toolbar | |
| 4.3 | `F6` again | Focus moves to formatting toolbar | |
| 4.4 | `F6` again | Focus returns to editor | |
| 4.5 | `Shift+F6` reverses cycle | Correct reverse order | |
| 4.6 | Arrow keys navigate toolbar buttons | Focus moves button by button | |
| 4.7 | `Escape` from toolbar | Focus returns to editor | |
| 4.8 | Narrator announces each panel on focus change | Audible announcement | |

---

## 5. Speech (SAPI)

| # | Test | Expected | Status |
|---|------|----------|--------|
| 5.1 | `Ctrl+F5` reads entire document | All text spoken | |
| 5.2 | `F5` reads from cursor to end | Only text from cursor onward | |
| 5.3 | `Escape` stops speech immediately | Speech halts within 200 ms | |
| 5.4 | `Ctrl+Space` pauses; again resumes | Correct toggle | |
| 5.5 | Speech Settings tree shows Engine → Language → Voice | All installed voices listed | |
| 5.6 | Change voice; click Test | New voice speaks sample text | |
| 5.7 | Save and reload a speech profile | Profile restored on next launch | |
| 5.8 | Pronunciation: add "Scan Master" → "Ark Skan" (global) | All voices say "Ark Skan" | |
| 5.9 | Read Character / Word / Line / Sentence / Paragraph | Correct text unit spoken | |

---

## 6. Find and Replace

| # | Test | Expected | Status |
|---|------|----------|--------|
| 6.1 | `Ctrl+F` finds exact text | Match highlighted | |
| 6.2 | Regex mode: `\b(\w+)\s+\1\b` finds duplicate words | Duplicates found | |
| 6.3 | Replace with capture group `\1` | Correct substitution | |
| 6.4 | Whole word / match case toggles work | Correct filtering | |

---

## 7. Autocorrect

| # | Test | Expected | Status |
|---|------|----------|--------|
| 7.1 | Add rule "teh" → "the"; type "teh " | Replaced automatically | |
| 7.2 | Disable the rule; type "teh " | No replacement | |
| 7.3 | Delete the rule; restart | Rule is gone | |
| 7.4 | Rules persist across restart | Saved in database | |

---

## 8. Scanning and Camera

| # | Test | Expected | Status |
|---|------|----------|--------|
| 8.1 | WIA device listed in Scan dialog | Device name appears | |
| 8.2 | Single page scan → current document | New page with image and OCR text | |
| 8.3 | Manual multi-page: scan 3 pages; Done | 3 DocumentPages inserted | |
| 8.4 | ADF multi-page scan | All feeder pages become DocumentPages | |
| 8.5 | Camera live preview runs | Video frames update at ~10 fps | |
| 8.6 | Camera Capture button | Single frame captured; OCR applied | |

---

## 9. Page Management

| # | Test | Expected | Status |
|---|------|----------|--------|
| 9.1 | Insert Page After / Before | New blank page at correct position | |
| 9.2 | `Ctrl+Shift+Up` / `Ctrl+Shift+Down` | Page moves; sidebar updates | |
| 9.3 | Copy Page | Duplicate inserted after original | |
| 9.4 | Delete Page (document with 1 page) | Page blanked, not removed | |
| 9.5 | Page Reorder dialog | Drag reorder; sidebar reflects change | |
| 9.6 | Status bar shows "Page N of M" | Correct after every navigation | |

---

## 10. Rich Text Formatting

| # | Test | Expected | Status |
|---|------|----------|--------|
| 10.1 | Bold / Italic / Underline / Strikethrough | Formatting applied; toolbar reflects state | |
| 10.2 | Bullets and Numbered Lists | Correct RTF list formatting | |
| 10.3 | Superscript / Subscript | Correct position | |
| 10.4 | Table insert 3×3; Tab navigation | Cells navigable; text editable | |
| 10.5 | Header / Footer dialog | Text stored in document model | |
| 10.6 | Footnote / Endnote | RTF contains `\footnote` / `\xe` | |
| 10.7 | Zoom 75% → 250% | Readable at all levels | |
| 10.8 | Named style apply + persist after save/reload | Style survives round-trip | |

---

## 11. Preferences

| # | Test | Expected | Status |
|---|------|----------|--------|
| 11.1 | `Ctrl+,` opens Preferences as Listbook | Left icon list; right panel | |
| 11.2 | Each tab shows the correct settings panel | All 10+ tabs navigable | |
| 11.3 | Settings persist across restart | Read from `preferences.db` | |
| 11.4 | Zoom default saved in Preferences | Applied to new documents | |

---

## 12. Help System

| # | Test | Expected | Status |
|---|------|----------|--------|
| 12.1 | `F1` opens help window | `HtmlHelpController` displays contents | |
| 12.2 | All 9 help pages load without broken links | No 404s within the help viewer | |
| 12.3 | Help › Quick Start opens getting_started.html directly | Correct section shown | |

---

## Screen Reader Test Matrix

Test with each screen reader in turn.  Use the default Scan Master keyboard profile.

### Narrator (Windows built-in)

| Feature | Test | Pass? |
|---------|------|-------|
| Editor | Type text; Narrator announces each character | |
| Editor | Arrow through text; Narrator reads word/line | |
| F6 cycle | Each panel announced on focus | |
| Toolbar | Arrow through buttons; button names announced | |
| Dialogs | All labels and controls announced | |
| Speech SAPI | Narrator and SAPI coexist without clipping | |

### NVDA

| Feature | Test | Pass? |
|---------|------|-------|
| Editor | Insert+Down reads current line | |
| Editor | Insert+F7 opens Elements List | |
| F6 cycle | Regions announced | |
| SAPI speech | NVDA speech and SAPI coexist (use different output device or mute one) | |

### JAWS

| Feature | Test | Pass? |
|---------|------|-------|
| Editor | JAWS cursor follows caret | |
| Toolbars | F6 moves to toolbar; JAWS announces buttons | |
| Find dialog | All fields labelled | |

---

## WCAG 2.1 AA Checklist (Application)

| Criterion | Requirement | Status |
|-----------|-------------|--------|
| 1.3.1 Info and Relationships | All controls have accessible names | |
| 1.4.3 Contrast | Toolbar icons visible at high contrast | |
| 2.1.1 Keyboard | Every feature reachable by keyboard | |
| 2.1.2 No Keyboard Trap | Escape always returns focus to editor | |
| 2.4.3 Focus Order | F6 cycle is logical and predictable | |
| 2.4.7 Focus Visible | Focused control always visually distinct | |
| 4.1.2 Name, Role, Value | All UI controls expose role and state to AT | |

---

---

## 13. Native XML Document Format (.smdx) — Phase DOM

| # | Test | Expected | Status |
|---|------|----------|--------|
| 13.1 | File > Save As `.smdx` | File written; open in ZIP tool shows `document.xml`, `images/`, `templates/` | |
| 13.2 | Reopen saved `.smdx` | All pages, formatting, and images identical to original | |
| 13.3 | Legacy `.smf` opens correctly | All existing `.smf` files load without error | |
| 13.4 | Save As `.smf` (legacy) still works | File opens in prior version | |

---

## 14. Import / Export (Phase DOM)

| # | Test | Expected | Status |
|---|------|----------|--------|
| 14.1 | Open `.epub` | Pages appear in sidebar; headings and images preserved | |
| 14.2 | Open `.md` (Markdown) | Headings mapped to Heading 1–6 styles; body text as Normal | |
| 14.3 | Open `.zip` containing HTML files | Each HTML becomes a page | |
| 14.4 | Open `.docx` (faithful layout) | Page size, margins, headers/footers preserved in DOM | |
| 14.5 | Save As `.epub` | Valid EPUB 3; passes EPUBCheck; TOC populated | |
| 14.6 | Save As `.docx` (faithful layout) | Page size, margins, two-column layout round-trip correctly | |
| 14.7 | Save As `.html` | Valid HTML5; styles applied as CSS | |
| 14.8 | Save As `.rtf` | Opens correctly in WordPad / LibreOffice | |
| 14.9 | Save As `.md` | Headings converted to `#` / `##` etc.; body as paragraphs | |
| 14.10 | Save As `.pdf` | Readable PDF with correct page layout | |

---

## 15. Speech Rate / Volume / Pitch (Phase DOM)

| # | Test | Expected | Status |
|---|------|----------|--------|
| 15.1 | Speech > Rate > Increase Rate (`Ctrl+]`) | Status bar shows new rate; speech faster | |
| 15.2 | Speech > Rate > Decrease Rate (`Ctrl+[`) | Status bar shows new rate; speech slower | |
| 15.3 | Speech > Rate > Reset Rate | Rate returns to 0 | |
| 15.4 | Speech > Rate > Set Absolute Rate… | Dialog accepts −10..+10; applies immediately | |
| 15.5 | Speech > Volume > Increase / Decrease / Reset | Audible volume change; status bar updates | |
| 15.6 | Speech > Pitch > Increase / Decrease / Reset | Pitch change audible with SSML-capable voice | |

---

## 16. Insert > Speech Tags — SSML (Phase DOM)

| # | Test | Expected | Status |
|---|------|----------|--------|
| 16.1 | Select text > Insert > Speech Tags > Prosody… | Dialog shows Rate/Pitch/Volume spinners; tag inserted | |
| 16.2 | Select text > Insert > Speech Tags > Voice… | Voice picker shows installed voices; tag inserted | |
| 16.3 | Insert > Speech Tags > Break / Pause… | Silence break inserted at cursor | |
| 16.4 | Select word > Insert > Speech Tags > Phoneme… | IPA pronunciation accepted; reading uses phoneme | |
| 16.5 | Select text > Insert > Speech Tags > Emphasis… | Level choice (strong/moderate/reduced); tag inserted | |
| 16.6 | SSML-tagged text highlighted in editor | Light-blue background on tagged runs | |
| 16.7 | Read page with SSML tags | Voice/prosody changes audible at tagged runs | |

---

## 17. Element Speech Styles (Phase DOM)

| # | Test | Expected | Status |
|---|------|----------|--------|
| 17.1 | Speech Settings > Document Elements tab | Tab appears; element dropdown lists styles | |
| 17.2 | Set Heading 1 voice to Zira, rate +3 | Navigate to Heading 1 paragraph; Read Paragraph → Zira at rate +3 | |
| 17.3 | Element styles persist across restart | Settings saved in `element_speech_styles` DB table | |
| 17.4 | Delete element style | Reverts to profile defaults | |

---

## 18. WinRT OneCore TTS (Phase DOM)

| # | Test | Expected | Status |
|---|------|----------|--------|
| 18.1 | Speech Settings voice tree | "Windows TTS (OneCore)" branch shows neural voices (★) | |
| 18.2 | Select Aria (OneCore) and click Test | Aria's voice speaks sample text | |
| 18.3 | OneCore voice persists after restart | Profile stores WinRT voice ID | |

---

## 19. Accessibility Templates (Phase DOM)

| # | Test | Expected | Status |
|---|------|----------|--------|
| 19.1 | View > Template > Screen Reader | Document displays without decorative elements; tables linearised | |
| 19.2 | View > Template > Low Vision | Text renders at 18pt+ with high contrast | |
| 19.3 | View > Template > Dyslexia Friendly | Extra letter spacing; pastel background | |
| 19.4 | View > Template > High Contrast | Black background; white text | |
| 19.5 | View > Template > Manage Templates… | TemplateDialog opens; Import .xsl works | |

---

## 20. Phase NEXT — 15 Editor Features

| # | Test | Expected | Status |
|---|------|----------|--------|
| 20.1 | Ctrl+Z unlimited undo | Multiple levels; Edit menu Undo greys when nothing to undo | |
| 20.2 | Edit > Paste Plain Text (`Ctrl+Shift+Alt+V`) | Formatted clipboard pasted as plain text | |
| 20.3 | Edit > Paste Special… | Dialog lists available formats; selecting Plain Text pastes unformatted | |
| 20.4 | Edit > Go to Line… (`Ctrl+Shift+G`) | Dialog shows current/total lines; entering line N moves cursor | |
| 20.5 | Insert > Bookmark > Insert Bookmark… | Bookmark saved; Next/Previous Bookmark (`Ctrl+F2`/`Shift+F2`) navigates | |
| 20.6 | Insert > Note > Insert Note… | Note dialog accepts title + content; marker appears at cursor | |
| 20.7 | Format > Change Case > UPPERCASE | "hello world" → "HELLO WORLD" | |
| 20.8 | Format > Change Case > Title Case | "hello world" → "Hello World" | |
| 20.9 | Format > Change Case > Toggle (`Shift+F3`) | Each character case swapped | |
| 20.10 | Tools > Sort Lines… | Selected lines sorted ascending/descending alphabetically or numerically | |
| 20.11 | Insert > Date and Time… (`Alt+Shift+D`) | Dialog shows 10+ formats with live preview; inserts chosen format | |
| 20.12 | Insert > Equation… (`Alt+Shift+E`) | Symbol grid; clicking π inserts π at cursor | |
| 20.13 | Format > Tabs… | Dialog reads/writes tab stops via PARAFORMAT2 | |
| 20.14 | Insert > Section Break | `\sect` RTF marker inserted | |
| 20.15 | Insert > Column Break | `\column` RTF marker inserted | |
| 20.16 | Review > Insert Comment (`Ctrl+Alt+M`) | Selected text highlighted yellow; comment stored in DB | |
| 20.17 | Tools > Clip List… | Add clip "Signature"; Insert Clip inserts text at cursor | |
| 20.18 | Edit > Selection > Page Range… | From/To spinboxes; From > To auto-raises To | |
| 20.19 | Edit > Selection > Marked Selection | Grayed when no marker; selects correct range when marker set | |
| 20.20 | Format > Borders & Shading… | Border style/width chosen; RTF fragment injected; visible border in editor | |
| 20.21 | Format > Language… | BCP47 language assigned to current block; SSML emits `<lang xml:lang="…">` | |

---

## PyInstaller USB Bundle Verification

```
python build.py
cd dist/Scan Master
Scan Master.exe
```

Verify on a machine **without Python installed**:

- [ ] Application opens; splash screen shows v2.1.0
- [ ] Tesseract OCR works (scan a page or open a PDF)
- [ ] Windows OCR works (scan a page; select Windows OCR engine)
- [ ] Help opens (F1)
- [ ] Speech works (Ctrl+F5); Rate/Volume/Pitch submenus functional
- [ ] Save/load `.smdx` and `.smf` both work
- [ ] No DLL-not-found errors in the splash phase
- [ ] PaddleOCR gracefully reports "not available" rather than crashing
