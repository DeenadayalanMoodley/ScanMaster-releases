# Tables in ScanMaster: what is still missing (audit of 2026-12-09, after 2.64.0)

## What was checked, and what was not

Checked, by reading the code and by running the editor component directly:
the Table menu against Word's Table Design and Layout commands; how Qt handles
cut, copy and paste of table parts (run, results below); how merged cells and
vertical alignment pass through the document, HTML, Word (.docx) and EPUB
writers (round-trip test); how the RTF, Markdown, DAISY and tagged-PDF writers
treat a row with fewer cells (read, not run); what the document model can store.

Not checked: anything with NVDA or JAWS (reading order of merged cells, what is
said for row and column headers beyond the header row); a merged table opened in
Word itself; RTF, Markdown, DAISY or PDF output of a merged table (code read
only); nested tables made inside a cell (the save code handles them; nobody has
tried inserting one); tables over several printed pages.

Measured on cut, copy and paste (editor component): copying a selected row and
pasting it into a cell puts the row's text into that one cell as extra
paragraphs; it does not insert a row. Cut empties the cells and keeps the rows.
Pasting a copied row outside a table makes a new one-row table, which is treated
as having a header row.

## Worth doing next (no change to the document model)

1. **Paste rows, columns or cells as cells.** Today pasting a copied row into a
   table gives a mess in one cell. Needed: Paste Rows Above, Paste Columns Left,
   Paste Cells (overwrite); Cut Row/Column that removes the row; a pasted row
   outside a table must not become a header. Reason: copying rows is the usual
   way to build a table, and the current result is confusing to hear.
2. **Say where you are, on request.** A command that reads the cell's address,
   its column header and row header, the table size and any merge ("Row 3,
   column 2, Age: 31, merged across 2 columns"). Reason: blind users need this
   more than any visual command; today it is only said when moving.
3. **Row headers.** A "first column is a header" option, used when reading a
   cell and when moving between cells. Needs the saved flag below to survive a
   save, but works for the session without it.
4. **Go to cell, first and last cell, read row, read column.** Reason: faster
   than arrowing through large tables.
5. **Split Table** (Word's Ctrl+Shift+Enter): make two tables at the cursor's
   row. Editor change only. Reason: the only way to put text between two rows.
6. **Table Properties dialog**: one place for header row, row headers, title and
   description, with the table's size read out. Reason: where a blind user
   expects to find them. The title and description need the model change below.
7. **Shortcuts out of the box.** Word's Alt+Shift+Up and Down for moving rows,
   and a few others, assigned by default (today every table command has none).
8. **More formulas** (average, count, minimum, maximum) and "fill down / right".
9. **Sort on several columns** and sort of selected rows only.
10. **Nested tables:** check that Insert Table inside a cell works, saves and
    reads, and say so in the help or stop it.

## Needs a change to the document model (then to every writer)

Each of these must be stored in the document or it is lost on save, which is why
none of them was added in 2.64.0.

1. **Table title and description (alt text).** Word saves them, HTML has a
   caption, screen readers read them. High value for blind users.
2. **Row-header flag** (first column is a header), kept in .docx and HTML.
3. **Column widths, row heights, preferred width, AutoFit, distribute rows and
   columns evenly.** Also needed to keep a Word table's layout.
4. **Borders and shading** of cells and tables, and table styles with banded rows.
5. **Table alignment and indent**; cell margins; text direction in a cell;
   "allow row to break across pages".
6. **Merged cells in the other writers.** Done for the document, Word, HTML and
   EPUB. RTF, Markdown, DAISY and tagged PDF still receive a shorter row and so
   mis-align it: RTF needs merge markers, Markdown has no merged cells (repeat
   the text or flatten), DAISY and PDF need spans in their own writers.
7. **Formula fields that recalculate.** Today a sum is plain text.

## Not worth doing

- **Draw Table and Eraser**: mouse drawing. Insert Table, Split and Merge cover it.
- **Show gridlines / view settings**: visual only; the grid is always exposed to
  screen readers.
- **Quick Tables gallery**, picture or gradient shading, and floating tables
  with text wrapping: visual layout with no reading value.
- **Embedded Excel sheets and "Convert to range"**: a different feature, with a
  large cost for little gain over a table with sums and sorting.
- **Distribute rows and columns evenly on their own**: only meaningful once
  widths are saved (see model changes).
