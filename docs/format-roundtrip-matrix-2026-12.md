# Format round-trip matrix, 2026-12 (version 2.73.0)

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
| bold italic underline strike | kept | kept | kept | kept | kept | kept | kept | **lost** | kept |
| superscript subscript | kept | kept | kept | kept | kept | kept | kept | kept | kept |
| font, size, colour, highlight | kept | kept | kept | kept | kept | kept | kept | **lost** | kept |
| links | kept | kept | kept | kept | kept | kept | kept | kept | kept |
| bookmarks | kept | kept | kept | kept | kept | kept | kept | **lost** | kept |
| block quote | kept | kept | kept | kept | kept | kept | kept | kept | kept |
| code block | kept | kept | kept | kept | kept | kept | kept | kept | kept |
| inline monospace | kept | kept | kept | kept | kept | kept | kept | **lost** | kept |
| table with header row | kept | kept | kept | kept | kept | kept | kept | kept | kept |
| image with alt text | kept | kept | kept | kept | **lost** | kept | kept | kept | kept |
| footnotes | kept | kept | kept | kept | kept | kept | kept | kept | **lost** |
| page breaks | kept | kept | kept | kept | kept | kept | kept | **lost** | **lost** |
| headers and footers | kept | kept | **lost** | **lost** | **lost** | kept | kept | **lost** | **lost** |
| named paragraph style | kept | kept | kept | kept | kept | kept | kept | **lost** | kept |
| character style | kept | kept | kept | kept | kept | kept | kept | **lost** | kept |
| alignment | kept | kept | kept | kept | kept | kept | kept | **lost** | kept |
| indentation | kept | kept | kept | kept | kept | kept | kept | **lost** | kept |
| line and paragraph spacing | kept | kept | kept | kept | kept | kept | kept | **lost** | kept |
| language marks | kept | kept | kept | kept | kept | kept | kept | kept | kept |
| comments | kept | kept | kept | kept | **lost** | kept | kept | **lost** | **lost** |
| equations | kept | kept | kept | kept | kept | kept | kept | kept | kept |
| title and author | kept | kept | kept | kept | kept | kept | kept | kept | kept |

Lists (bullets, numbered, start numbers, nesting, mixed) are kept in every format above; Markdown
writes lettered and Roman lists as numbers. Markdown's "image lost" cell is the picture's bytes: its
alt text and place are kept.

Tagged PDF is an output only. It carries headings, lists, tables, pictures with alt text, links
(clickable, tagged as links), footnotes, equations with their spoken text, colours and highlight.

Plain text (.txt) holds the words, list markers, page breaks (form feed) and link addresses in
angle brackets after the linked words.

## The editor (open, then save)

`scripts/editor-roundtrip-test.ps1` loads a document into the real Qt editor and reads back what a
save would write. Fonts, sizes, colours, highlight, links, footnote markers, indents, spacing,
alignment, block quotes, code blocks, lists, tables and task boxes survive, as does formatting
applied in the editor and copied and pasted text.

## Inherent losses (the format has no place for it)

- **Markdown**: no headers/footers, comments, picture bytes, lettered or Roman lists.
- **HTML and EPUB**: no page headers or footers (they belong to printed pages).
- **DAISY**: structure, not looks. DTBook (DAISY 3) has no underline, strike-through, fonts, colours,
  alignment or spacing; DAISY 2.02 reads notes back as ordinary text.
- **Plain text**: everything except what is listed above.

## History

- 2.71.0: Word, HTML, EPUB, Markdown and plain text losses fixed; nested lists in the editor.
- 2.73.0: the editor keeps character and paragraph formatting; RTF is read and written by a real
  reader and writer; ODT is read and written by ScanMaster itself (Pandoc lost most of it); links
  and colours in tagged PDF; block quotes and code blocks in DAISY; Markdown task boxes.

## Not checked

- Not heard with a screen reader. RTF and ODT were checked by opening them in Microsoft Word and by
  reading Word's own re-saved copies; LibreOffice was not available.
- Pasting from another program into the editor keeps the formatting Qt takes from the clipboard;
  this was tested only with text copied inside the editor.
