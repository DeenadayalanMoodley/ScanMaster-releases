# Format round-trip matrix, 2026-12 (version 2.71.0)

Every cell is a real test: `rust/scanmaster-core/tests/format_roundtrip_matrix.rs` builds a small
document that uses the feature, writes it in the format, reads it back, and compares what the
feature says before and after. The test fails when a cell is not what `EXPECT_LOST` in that file
says, so a loss cannot creep in unnoticed and a fix has to be recorded. The list tests are in
`format_roundtrip_lists.rs` (bullets, numbered, nested, start numbers, mixed, in tables), and the
Word XML is inspected there (numbering.xml, `w:numPr`).

## Matrix (core: what the file formats hold)

| feature | smdx | docx | html | epub | markdown |
|---|---|---|---|---|---|
| headings 1-6 | kept | kept | kept | kept | kept |
| bullets, numbered (start, nesting, mixed) | kept | kept | kept | kept | kept (letters and Roman become numbers) |
| bold italic underline strike | kept | kept | kept | kept | kept |
| superscript subscript | kept | kept | kept | kept | kept |
| font, size, colour, highlight | kept | kept | kept | kept | kept |
| links, bookmarks | kept | kept | kept | kept | kept |
| block quote, code block, inline monospace | kept | kept | kept | kept | kept |
| table with header row | kept | kept | kept | kept | kept |
| image with alt text | kept | kept | kept | kept | alt text and place kept; the picture itself is not inside the .md file |
| footnotes and endnotes | kept | kept | kept | kept | kept |
| page breaks | kept | kept | kept | kept | kept |
| headers and footers | kept | kept | **lost** | **lost** | **lost** |
| named paragraph style, character style | kept | kept | kept | kept | kept |
| alignment, indentation, line and paragraph spacing | kept | kept | kept | kept | kept |
| language marks | kept | kept | kept | kept | kept |
| comments | kept | kept | kept | kept | **lost** |
| equations | kept | kept | kept | kept | kept |
| title and author | kept | kept | kept | kept | kept |

Plain text (.txt) holds text only, with list markers and page breaks (form feed). RTF is written
with lists, tables, formatting and headers; it is opened through the Windows rich-edit control, which
returns plain text (see "Not done").

## Inherent losses (the format has no place for it)

- **Markdown**: no headers/footers, comments, picture bytes, fonts, colours, spacing, lettered or
  Roman lists. Fonts, sizes, colours, highlight, indent and spacing are written as inline HTML where
  Markdown allows it, and read back.
- **HTML and EPUB**: no page headers or footers (they belong to printed pages).
- **Plain text**: everything except the words, list markers and page breaks.

## Fixed in 2.71.0

- **Word (.docx)**: fonts, sizes, colours and highlight; block quote and code block styles; line
  spacing; pictures embedded (with alt text) instead of a text stand-in; footnotes and endnotes
  read back; headers and footers (default, first page, even pages) with page size and margins;
  character and paragraph style names ("Speaker 1") instead of ids; run properties in schema order.
- **HTML and EPUB**: fonts, colours, highlight, language, indentation, spacing, alignment, page
  breaks, footnotes, title and author kept.
- **Markdown**: front matter (title, author), page breaks, footnotes, images, inline formatting.
- **Plain text**: page breaks as form feeds; list markers.
- **Qt editor**: nested lists.

## Not done (known gaps, next releases)

- **The editor does not carry fonts, sizes, colours, highlight, indentation or spacing.** A document
  opened and saved from the editor loses those, whatever the file format can hold. Core formats
  keep them when written from a document that has them (imports, conversions, scripted use).
- **RTF is opened as plain text.** A real RTF reader is the next piece.
- Tagged PDF, DAISY and ODT were not audited in this round.
- Markdown task-list boxes open as plain bullets.
- Not verified with a screen reader or in Microsoft Word: the Word files were checked by their XML
  and by reading them back with our own reader.
