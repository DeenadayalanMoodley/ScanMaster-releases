// Gate B/D shared source document: fed identically into both Lexical's and
// ProseMirror's HTML importers, so both editors start from exactly the same
// content and the comparison in Gate A/D is apples-to-apples.
//
// Deliberately includes the EXACT 900x2400 portrait image (see
// tall-image.js -- the same PNG used in scratch_regression's RichEdit
// image-size regression guard, D:\Projects\ScanMaster\scratch_regression\
// img_tall.png) that started this entire investigation: v2.21.3's UIA fix
// was correct, but the caret could never reach an image embedded taller
// than the viewport, so NVDA never announced it. Gate B is not satisfied
// by "the editor loads a picture" -- it requires confirming a screen-reader
// user can actually navigate onto and past this specific shape of image.
import { TALL_IMAGE_DATA_URI } from "../assets/tall-image.js";

export const TEST_DOCUMENT_HTML = `
<h1>WebView2 Editor Spike Test Document</h1>
<p>SENTINEL_START This paragraph precedes everything else in the document.</p>
<h2>Heading level 2</h2>
<p>A normal paragraph with <strong>bold</strong> and <em>italic</em> text, to check basic character formatting round-trips.</p>
<blockquote><p>A blockquote paragraph &mdash; this is the shape ScanMaster's "Quote" named style would map onto.</p></blockquote>
<h2>Lists</h2>
<ul>
  <li>First bullet item</li>
  <li>Second bullet item</li>
</ul>
<ol>
  <li>First numbered item</li>
  <li>Second numbered item</li>
</ol>
<h2>Table</h2>
<table>
  <tbody>
    <tr><td>Row 1, Cell A</td><td>Row 1, Cell B</td></tr>
    <tr><td>Row 2, Cell A</td><td>Row 2, Cell B</td></tr>
  </tbody>
</table>
<h2>Image navigation (the v2.21.3&ndash;2.21.5 regression case)</h2>
<p>BEFORE_IMAGE Text immediately before the portrait image below.</p>
<p><img src="${TALL_IMAGE_DATA_URI}" alt="Portrait test image, 900 by 2400 pixels" /></p>
<p>AFTER_IMAGE Text immediately after the image &mdash; reachable only if the caret can actually move past it.</p>
<h2>End of document</h2>
<p>SENTINEL_END This is the last paragraph.</p>
`.trim();
