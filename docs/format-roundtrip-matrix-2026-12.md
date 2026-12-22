# Format round-trip matrix, 2026-12 (version VERSION)

Every cell is a real test: `rust/scanmaster-core/tests/format_roundtrip_matrix.rs` builds a small
document that uses the feature, writes it in the format, reads it back, and compares what the
feature says before and after. The test fails when a cell is not what `EXPECT_LOST` in that file
says, so a loss cannot creep in unnoticed and a fix has to be recorded. The list tests are in
`format_roundtrip_lists.rs` (bullets, numbered, nested, start numbers, mixed, in tables), and the
Word XML is inspected there (numbering.xml, `w:numPr`).

## Matrix (core: what the file formats hold)

| feature | smdx | docx | html | epub | markdown | rtf | odt | daisy3 | daisy202 |
|---|---|---|---|---|---|---|---|---|---|
| headings 1-6 | kept | kept | kept | kept | kept | kept | kept | kept | kept |
| bold italic underline strike | kept | kept | kept | kept | kept | kept | kept | kept | kept |
| superscript subscript | kept | kept | kept | kept | kept | kept | kept | kept | kept |
| font, size, colour, highlight | kept | kept | kept | kept | kept | kept | kept | kept | kept |
| links | kept | kept | kept | kept | kept | kept | kept | kept | kept |
| bookmarks | kept | kept | kept | kept | kept | kept | kept | kept | kept |
| block quote | kept | kept | kept | kept | kept | kept | kept | kept | kept |
| code block | kept | kept | kept | kept | kept | kept | kept | kept | kept |
| inline monospace | kept | kept | kept | kept | kept | kept | kept | kept | kept |
| table with header row | kept | kept | kept | kept | kept | kept | kept | kept | kept |
| image with alt text | kept | kept | kept | kept | kept | kept | kept | kept | kept |
| footnotes | kept | kept | kept | kept | kept | kept | kept | kept | kept |
| page breaks | kept | kept | kept | kept | kept | kept | kept | kept | kept |
| headers and footers | kept | kept | kept | kept | kept | kept | kept | kept | kept |
| named paragraph style | kept | kept | kept | kept | kept | kept | kept | kept | kept |
| character style | kept | kept | kept | kept | kept | kept | kept | kept | kept |
| alignment | kept | kept | kept | kept | kept | kept | kept | kept | kept |
| indentation | kept | kept | kept | kept | kept | kept | kept | kept | kept |
| line and paragraph spacing | kept | kept | kept | kept | kept | kept | kept | kept | kept |
| language marks | kept | kept | kept | kept | kept | kept | kept | kept | kept |
| comments | kept | kept | kept | kept | kept | kept | kept | kept | kept |
| equations | kept | kept | kept | kept | kept | kept | kept | kept | kept |
| title and author | kept | kept | kept | kept | kept | kept | kept | kept | kept |

Lists (bullets, numbered, lettered, Roman, start numbers, nesting, mixed) are kept in every format
above (Markdown writes lettered and Roman lists as HTML lists). Harder cases (page breaks inside lists
and before headings, empty pages, printed page numbers, header pictures, comments in tables, the
Markdown pictures folder) are in `format_roundtrip_books.rs`.

## How the formats without an element for something keep it

All of it is where other programs neither show nor speak it.

- **HTML, EPUB, DAISY 2.02**: headers and footers (with their pictures) in a `<meta>` of the page.
- **DAISY 3**: looks and style names as `class` values on DTBook elements (`span` for text), with a
  style sheet that shows them; comments, style definitions, headers and footers in `<meta>` elements
  of the head.
- **NIMAS** (2.76.0): the same `class` values; its `<head>` is empty and it has no style sheet, so
  comments, style definitions, headers and footers are not kept (keep an .smdx copy).
- **Markdown**: comments, headers and footers in HTML comments; pictures in `<name>_images` beside
  the file.
- **DAISY page breaks** are `pagenum` (3) and `page-normal` (2.02) with a page list for the player,
  which does announce them. A document with printed page numbers of its own gets silent breaks.

Tagged PDF is an output only. It carries headings, lists, tables, pictures with alt text, links
(clickable, tagged as links), footnotes, equations with their spoken text, colours and highlight.

Plain text (.txt) holds the words, list markers, page breaks (form feed) and link addresses in
angle brackets after the linked words.

## The editor (open, then save)

`scripts/editor-roundtrip-test.ps1` loads a document into the real Qt editor and reads back what a
save would write. Fonts, sizes, colours, highlight, links, footnote markers, indents, spacing,
alignment, block quotes, code blocks, lists, tables and task boxes survive, as does formatting
applied in the editor and copied and pasted text.

## Style sheets

Classes say what they do (`align-center`, `size-12pt`, `style-Caption`, `char-Speaker_20_1`); ScanMaster
reads them back without the sheet, and still reads the earlier `sm-` classes. No rule is `!important`.

| Format | Style sheet | Rule followed |
|---|---|---|
| DAISY 3 | `name.css`, `<?xml-stylesheet ... media="all"?>`, in the package manifest as `text/css` | Z39.86-2005 section 12.2 (XML-Style instruction with `media`; users must be able to override) and 3.3 (manifest lists style sheets) |
| NIMAS | none | a NIMAS file set is the content, the package, the title page PDF and the pictures |
| DAISY 2.02 | `daisy-book.css`, `<link>` in `ncc.html` and `content.html`, counted in `ncc:files` | DAISY 2.02 section 2.1.13.2 |
| EPUB | `style.css` in the manifest, no `direction` or `unicode-bidi` | EPUB 3.3 sections 5.6.1 and 6.3.1.2 |
| HTML | embedded `<style>`, so the file stays self-contained | |
| Word, ODT, RTF | their own named paragraph and character styles | |

Talking books (DAISY and EPUB with audio) carry the text, headings and audio timing, not text
formatting.

## NIMAS 1.1 (2.76.0)

Followed: the AEM Center's annotated NIMAS 1.1 Technical Specification
(https://aem.cast.org/nimas-nimac/nimas-technical-specification) and "Creating NIMAS Files" (2021),
NIMAC's Metadata Guidelines (May 2024; web page July 2025, https://nimac.us/nimac-metadata-guidelines/)
and "MathML: Preparing NIMAS File Sets" (https://www.nimac.us/wp-content/uploads/2019/04/MathML.pdf).

- File set: DTBook 2005-3, OEBPS 1.2 package listing every other file, PDF of the chosen title and
  copyright pages, `images/` (PNG, JPEG or SVG, named `p004-001`), zipped as `<ISBN13>NIMAS.zip`.
- Package: only the NIMAC's metadata; the required rights statement word for word; identifier
  `<ISBN13>NIMAS`. Details come from File > NIMAS Book Details; nothing is invented.
- Content: empty `<head>`; front matter, body and back matter by page; a `pagenum` for every page
  (roman in the front matter); MathML 3.0 declaration, `altimg` (SVG) and `alttext` on every equation.
- Not done: pictures below 300 dpi are reported, not remade; the NIMAC Validation Wizard (given only
  to NIMAC users) was not run.

## Losses

- **Plain text** has no place for anything but the words and what is listed above: the only
  inherent loss.
- **Markdown**: two paragraphs in one table cell become one (a Markdown table cell is one line).
  Nothing else of a table is lost (see Table details).
- Everything else about tables is kept in every format that holds tables at all.

## Table details (2.88.0)

`rust/scanmaster-core/tests/format_roundtrip_tables.rs` checks each detail of one table that uses them
all (title, description, header rows, first column as headers, column widths, alignment, no borders, merged
cells, vertical alignment, shading, two paragraphs in a cell) through smdx, docx, html, epub, markdown,
rtf, odt, DAISY 3 and DAISY 2.02; its `LOST` list is the one place a loss is recorded (only the Markdown
cell above). How the formats that have no element for a detail keep it:

- **RTF**: the title and description in `{\*\smtabletitle}` and `{\*\smtabledesc}` groups and the first column
  in `{\*\smtablefirstcol}` (other programs skip groups that start with `\*`); borders are written on every
  cell (`\clbrdr...\brdrs`) unless the table has none, and a table with no border words is read as having
  none. Cell shading was never written (a `#` was missing in the colour table) and is now.
  Unset column widths are written as 1800 twips and read back as unset.
- **EPUB**: a table with no borders has `class="no-borders"` and the book's style sheet removes the cell
  borders (`border="0"` is not valid in EPUB 3 XHTML). The class is read back as no borders (also in HTML).
- **Markdown**: an HTML comment `<!-- scanmaster:table {...} -->` just before a table that needs one (not
  shown when the Markdown is displayed): title, description, header rows, first column, widths, alignment, no
  borders and the cells' merges, vertical alignment and shading. A merged cell is also written flat in the
  visible table (text where the merge starts, empty cells where it covers) so other programs line up. The
  k-th comment-marked table is the k-th table of the file; a table with no comment keeps what Markdown
  says (one header row).
- **DAISY 3** (and NIMAS): DTBook's own `border="0"`, `<colgroup><col width="..."/>`, `valign` on cells, a
  `table-center` or `table-right` class on the table and a `highlight-RRGGBB` class on a shaded cell (the
  classes the style sheet and a player pass over, as for text); a cell with several paragraphs is written as
  `<p>` elements so each keeps its own look. A sample was validated against dtbook-2005-3.dtd (0 problems).
  A column width is in points (`144pt`); DTBook says pixels or percentages for `col width`, but its DTD
  allows any text there; a player may ignore the unit.

## History

- 2.71.0: Word, HTML, EPUB, Markdown and plain text losses fixed; nested lists in the editor.
- 2.73.0: the editor keeps character and paragraph formatting; RTF is read and written by a real
  reader and writer; ODT is read and written by ScanMaster itself (Pandoc lost most of it); links
  and colours in tagged PDF; block quotes and code blocks in DAISY; Markdown task boxes.
- 2.88.0: table title, description, borders, widths, merges, shading and cell paragraphs kept in RTF, EPUB,
  Markdown and DAISY 3; RTF cell shading fixed.
- VERSION: no matrix cell is lost (DAISY looks, pages, comments, headers; HTML and EPUB headers;
  Markdown comments, headers and pictures).

## Not checked

- Not heard with a screen reader or a DAISY player.
- A sample DAISY 3 DTBook and a sample NIMAS DTBook with an equation validate against
  dtbook-2005-3.dtd; the MathML elements were declared by a stand-in, not by the MathML 3.0 DTD. The
  NIMAS package was not validated against oebpkg12.dtd.
  Package files, NCX, SMIL and DAISY 2.02 files were checked to be well-formed only (no DAISY Pipeline
  or 2.02 validator here). A sample EPUB passed EPUBCheck with no errors or warnings.
- The style sheets were not looked at in a DAISY player or a browser.
- RTF and ODT were checked in Microsoft Word, not LibreOffice (2.73.0).
- Pasting from another program into the editor keeps the formatting Qt takes from the clipboard;
  this was tested only with text copied inside the editor.
