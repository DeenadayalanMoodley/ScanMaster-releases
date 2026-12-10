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
- **DAISY 3 / NIMAS**: looks and style names as `class` values on DTBook elements (`span` for text);
  comments, style definitions, headers and footers in `<meta>` elements of the head.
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

## Losses

- **Plain text** has no place for anything but the words and what is listed above: the only
  inherent loss.
- Not in the matrix and not kept yet (these could be added the same ways): table title, description,
  column widths, borders, shading and merged cells in Markdown; table widths, borders and shading,
  and the formatting of separate paragraphs inside one cell, in DAISY 3; table title and
  description in RTF.

## History

- 2.71.0: Word, HTML, EPUB, Markdown and plain text losses fixed; nested lists in the editor.
- 2.73.0: the editor keeps character and paragraph formatting; RTF is read and written by a real
  reader and writer; ODT is read and written by ScanMaster itself (Pandoc lost most of it); links
  and colours in tagged PDF; block quotes and code blocks in DAISY; Markdown task boxes.
- VERSION: no matrix cell is lost (DAISY looks, pages, comments, headers; HTML and EPUB headers;
  Markdown comments, headers and pictures).

## Not checked

- Not heard with a screen reader or a DAISY player.
- The DAISY 3 and 2.02 output was checked to be well-formed and to use elements and attributes the
  DTBook and XHTML rules allow, but not validated against the DTDs or with DAISY Pipeline or the
  DAISY 2.02 validator (not installed here). A sample EPUB using headers, comments and styles passed
  EPUBCheck with no errors or warnings.
- RTF and ODT were checked in Microsoft Word, not LibreOffice (2.73.0).
- Pasting from another program into the editor keeps the formatting Qt takes from the clipboard;
  this was tested only with text copied inside the editor.
