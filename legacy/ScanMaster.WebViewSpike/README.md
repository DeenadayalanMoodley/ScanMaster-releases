# Phase 11 Step 2 spike — WebView2 editor library feasibility (Lexical vs ProseMirror)

Throwaway research project. Not part of `ScanMaster.sln`, not referenced by any
shipping project. Exists only to answer Gates A-E from the plan
(`cozy-sniffing-zephyr.md`, Phase 11) before deciding whether a
WebView2-hosted editor is worth pursuing to replace the native RichEdit
editor. Step 1 (the WebView2 help viewer, shipped in v2.21.6) already
confirmed the single highest-risk unknown — that NVDA can read WebView2
content hosted in WPF at all — with real NVDA testing. This spike goes one
level deeper: given that WebView2+WPF+NVDA works, which editor library
(Lexical or ProseMirror), and is a browser-hosted *editable* surface actually
viable for ScanMaster's real scale and the exact bug that started this whole
investigation (an image embedded taller than the viewport breaking caret
navigation, v2.21.3–2.21.5)?

Both libraries are vendored locally as plain ES module files under `web/vendor/`
(downloaded from jsdelivr's npm CDN, pinned versions — see each folder for the
exact package/version list) rather than fetched live, so the spike runs fully
offline via `CoreWebView2.SetVirtualHostNameToFolderMapping` — the same
approach a real ScanMaster integration would use (no CDN dependency, no local
dev server).

## How to run

```
dotnet build ScanMaster.WebViewSpike\ScanMaster.WebViewSpike.csproj
dotnet run --project ScanMaster.WebViewSpike
```

The window opens with Lexical loaded by default. Use the radio buttons to
switch to ProseMirror (each maintains its own independent editor instance/state
in `lexical-test.html` / `prosemirror-test.html`). Both start from the exact
same seed document (`web/shared/test-document.js`) parsed through each
library's own HTML importer, so Gate D fidelity comparisons are apples-to-apples.

The seed document deliberately includes the **exact 900×2400 portrait PNG**
used in `scratch_regression`'s RichEdit image-size regression guard (the same
`img_tall.png`) — this is the precise shape that broke arrow-key caret
navigation in the native editor (v2.21.3 had correct UIA data but the caret
could never reach the image; fixed properly in v2.21.5). Gate B is not
satisfied by "an image loads" — it requires confirming the caret can actually
land on and move past this specific image.

## Results

| Gate | What it checks | Result |
|---|---|---|
| A | Choose Lexical vs ProseMirror | **ProseMirror recommended** — see below |
| B | Editing accessibility with real NVDA (headings, quote, lists, table, **portrait image caret navigation**) | **NOT YET VERIFIED — needs the user's real NVDA test** |
| C | Performance at 150,000-block scale vs RichEdit's ~2.7s baseline | **Both pass**; ProseMirror measurably faster — see numbers below |
| D | Dom↔HTML round-trip fidelity | **ProseMirror's output is meaningfully cleaner** — see comparison below |
| E | Integration cost estimate (analysis only) | Written estimate below; no production code touched |

### Gate A — library comparison (raw UIA-tree inspection + hands-on assembly)

Both libraries produce a fully correct accessibility tree via WebView2/Chromium
(verified via read-only UIA queries: real `Document`/`Group`/`List`/
`ListItem`/`Table`/`DataItem`/`Image` nodes, correct `HeadingLevel` property
on every heading). Structurally, at the raw UIA level, they're a tie. The
real differences that emerged building the spike:

- **Image support.** ProseMirror's `prosemirror-schema-basic` ships a built-in
  `image` node for free (inline-level, not block). Lexical core has **no**
  official image node at all — the Playground's example is React-specific and
  not published as an installable package — so `lexical-test.html` implements
  a from-scratch `ImageNode` (block-level, modeled on Lexical's own
  `HorizontalRuleNode` pattern: a "void `ElementNode`" with no text children).
  This is real work a production Lexical integration would need to do itself;
  it isn't a spike shortcut, but it is a real cost difference.
- **Schema/node assembly.** ProseMirror needs three separate node-spec
  sources (`prosemirror-schema-basic` + `prosemirror-schema-list`'s
  `addListNodes` + `prosemirror-tables`'s `tableNodes`) manually merged into
  one `Schema` object before an `EditorState` can even exist. Lexical's
  equivalent is a flat `nodes: [...]` array passed to `createEditor` plus
  three independent `registerX(editor)` calls (`registerRichText`,
  `registerList`, `registerTablePlugin`) — less assembly, more implicit
  behavior. Both are genuinely workable; ProseMirror is more manual, matching
  what the original plan (based on documentation alone, before hands-on
  testing) predicted.
- **Total dependency graph fetched**: Lexical needed 11 separate `.mjs`
  files (core + rich-text + list + table + utils + selection + html +
  history + clipboard + extension + dragon — several of these, like
  `@lexical/extension` and `@lexical/dragon`, are internal dependencies of
  `@lexical/rich-text` that had to be resolved by trial and error, not
  documented up front). ProseMirror needed 16 files but every one was a
  direct, explicit `import` — no hidden transitive packages to discover.

**Recommendation: ProseMirror.** Gates C and D below are the deciding factors
— it measurably outperforms Lexical at ScanMaster's real document scale, and
its HTML output is dramatically closer to clean semantic markup, which
directly reduces the size and risk of Gate D's Dom↔HTML mapping layer (the
actual, ongoing integration cost — not a one-time setup cost like schema
assembly).

### Gate B — accessibility with real NVDA (portrait image caret navigation)

**Not yet run.** This needs the user, per this project's established rule
(raw UIA/API correctness has already been wrong twice — Phase 8a heading
levels, the v2.21.3 image announcement fix — while real NVDA behavior was
broken for an independent reason each time).

**How to test:**
1. Run the spike (see above). Lexical loads by default.
2. With NVDA running, read through the document (arrow-key navigation and/or
   Say-All). Confirm: heading levels announce correctly (`H` quick-nav should
   land on all 6 headings — the title, and "Heading level 2"/"Lists"/
   "Table"/"Image navigation..."/"End of document"), the blockquote and list
   items read sensibly, the table is navigable.
3. **The critical check**: arrow down to "BEFORE_IMAGE Text immediately
   before the portrait image below." and continue arrowing down. Confirm NVDA
   announces the image (with its alt text, "Portrait test image, 900 by 2400
   pixels") and that you can continue arrowing to "AFTER_IMAGE Text
   immediately after the image...". If the caret gets stuck or skips the
   image, that's the exact v2.21.3–2.21.5 RichEdit bug reproducing itself in
   a browser-hosted editor — a real, important negative result, not a
   spike-tooling problem.
4. Switch to ProseMirror via the radio button and repeat steps 2-3.
5. Try actually typing in each editor (a sentence, Enter for a new paragraph,
   Ctrl+B for bold) to confirm basic editing itself works with NVDA active.

### Gate C — performance at 150,000-block scale

Measured via the "Run Gate C perf test" button (calls each page's
`window.runLoadTiming(150000)`, timed with `performance.now()` around the
full HTML-parse-and-load operation — the same operation a real "open this
150,000-block document" action would perform). RichEdit's own documented
baseline for the identical shape (700-page/~150,000-block dictionary EPUB) is
**~2.7s** (`ScanMaster.RichEditSpike`'s `RunHugeDocPerformanceCheck`).

| | Cold load, 150,000 blocks | Cold load, 200 blocks (realistic single page) | 200 blocks reloaded immediately after a 150,000-block load |
|---|---|---|---|
| **ProseMirror** | **2,606 ms** | 7.1 ms | 194.5 ms |
| **Lexical** | 6,204 ms | 20.7 ms | 1,069.8 ms |
| RichEdit (native, for scale) | ~2,700 ms | — | — |

Both comfortably avoid CKEditor's documented failure mode (slowdowns from
~150 paragraphs, `setData` taking 25-30s on large content) — neither
approaches minutes-scale, and ProseMirror's cold 150k-block load is
genuinely comparable to RichEdit's own baseline, not just "not catastrophic."

**A real, non-obvious finding**: reloading a *small* document immediately
after a huge one is dramatically slower than a cold load of the same small
document — 194ms vs 7ms for ProseMirror (27×), 1,070ms vs 21ms for Lexical
(52×). This points to reconciliation/diffing cost scaling with the
**previous** document's size, not just the new content's size — relevant to
ScanMaster's real usage pattern of switching between open tabs or navigating
between pages of a huge document. ProseMirror handles this substantially
better in both relative and absolute terms.

### Gate D — Dom↔HTML round-trip fidelity

Compared via the "Dump HTML" button (`window.getHtmlOutput()`, written to
`%TEMP%\scanmaster-webview-spike-html-dump.html`), same seed document, same
browser session. ProseMirror's output:

```html
<h1>WebView2 Editor Spike Test Document</h1>
<p>SENTINEL_START ...</p>
<h2>Heading level 2</h2>
<p>A normal paragraph with <strong>bold</strong> and <em>italic</em> text...</p>
<blockquote><p>A blockquote paragraph...</p></blockquote>
...
<img src="data:image/png;base64,..." alt="Portrait test image, 900 by 2400 pixels">
```

— near-identical to the hand-authored input (the only structural difference
noticed: list items wrap their text in `<p>`, a `schema-list` convention).

Lexical's output for the same content:

```html
<h1><span style="white-space: pre-wrap;">WebView2 Editor Spike Test Document</span></h1>
<p><span style="white-space: pre-wrap;">SENTINEL_START ...</span></p>
...
<p><span style="white-space: pre-wrap;">A normal paragraph with </span><b><strong style="white-space: pre-wrap;">bold</strong></b>...</p>
...
<td style="border: 1px solid black; width: 75px; vertical-align: top; text-align: start;"><p>...</p></td>
```

Every text run is wrapped in `<span style="white-space: pre-wrap;">`, bold is
double-wrapped (`<b>` *and* `<strong>`), and table cells get inline
presentational styles injected directly into the markup. None of this is
wrong, but a lossless Dom↔HTML mapping layer built on top of it (see
`ScanMaster.Core/Export/HtmlExporter.cs`'s and `HtmlImporter.cs`'s existing,
already-lossy gaps, documented in the plan's Gate D writeup) would need to
actively strip/normalize this noise on every export and tolerate it on every
import. ProseMirror's output needs essentially none of that.

### Gate E — integration cost estimate (analysis only, no production code touched)

From the codebase inventory done before this spike (see the plan file):
`ScanMasterRichEditBox` is 3,548 lines exposing 81 public members;
`MainWindow.xaml.cs` uses ~55 of them across ~200 call sites. Every one of
those call sites would need to become **async** (WebView2's C#↔JS bridge —
`ExecuteScriptAsync` — is inherently async; today's TOM calls are all
synchronous), which is a pervasive signature change through `MainWindow.xaml.cs`,
not a mechanical swap. Concretely, a production integration would need:

- A JS-side "editor API" module (analogous to this spike's `window.runLoadTiming`/
  `window.getHtmlOutput`, but covering all ~55 used members: selection/formatting
  getters and setters, find/replace, image/table insertion, undo/redo, etc.)
  exposed as awaitable functions, called from C# via `ExecuteScriptAsync`
  with JSON-serialized arguments/results.
- A real, lossless Dom↔HTML(↔ProseMirror-JSON) mapping — Gate D showed the
  existing `HtmlExporter`/`HtmlImporter` cannot be reused as-is (they already
  drop `BlockType.Image` entirely and can't re-read their own `<table>`
  output); this is new code regardless of which editor library is chosen.
- Every one of the ~55 `MainWindow.xaml.cs` call sites individually converted
  to `await` the new async API — not a batch/mechanical change, since each
  call site's surrounding method needs to become `async` too (and some are
  already deep in synchronous UI event-handler chains).
- The entire `ScanMaster.App/Editor/RichEdit/Uia/` provider stack (630 lines)
  and the disabled NVDA appModule become unnecessary and can be deleted — but
  as noted in the plan, this is not the real prize; not having to hand-derive
  screen-reader semantics at all is.

This is a genuine multi-week rewrite, comparable in scope to the original
native-RichEdit migration — not something to start without Gate B's real NVDA
result in hand first.

## Vendored library versions

- **Lexical**: 0.48.0 (`web/vendor/lexical/`)
- **ProseMirror**: `prosemirror-model` 1.25.11, `prosemirror-state` 1.4.4,
  `prosemirror-view` 1.42.2, `prosemirror-transform` 1.12.0,
  `prosemirror-schema-basic` 1.2.4, `prosemirror-schema-list` 1.5.1,
  `prosemirror-tables` 1.8.5, `prosemirror-commands` 1.7.1,
  `prosemirror-keymap` 1.2.3, `prosemirror-history` 1.5.0,
  `prosemirror-inputrules` 1.5.1, `prosemirror-gapcursor` 1.4.1,
  `prosemirror-dropcursor` 1.8.3, `w3c-keyname` 2.2.8, `orderedmap` 2.1.1,
  `rope-sequence` 1.3.4 (`web/vendor/prosemirror/`)

Both fetched from `cdn.jsdelivr.net`'s npm mirror (2026-07-27) and saved as
plain files — no `node`/`npm` toolchain was available or needed.

## Phase 12 — design-risk spike (four unprototyped mechanisms)

Four new pages, added under the "Phase 12 spikes" radio row in the spike
window, prototype the specific design risks the plan (`cozy-sniffing-zephyr.md`,
Phase 12) flagged as unproven by Phase 11's generic `schema-basic`/HTML spike.

### 12.1 — Custom schema feasibility (`phase12-schema-test.html`) — AUTOMATED, DONE

Builds a minimal schema covering only the hardest shapes from
`ScanMaster.Core.Dom.DomModel.cs`: a `table_cell` node with `block+` content
(proving a cell can hold a LIST of blocks, matching `Block.TableRows`'
actual `List<List<List<Block>>>` shape — NOT one paragraph per cell, which
is what `prosemirror-tables`' stock schema in the Phase 11 spike does), a
`named_style` mark, an `ssml` mark (tag + JSON-stringified attrs dict), and
a `note_ref` mark. Round-tripped via `doc.toJSON()` → `Node.fromJSON()`,
verified by deep JSON-string-equality against the original (not just "it
didn't throw").

**Result: 8/8 checks pass.** All four shapes round-trip losslessly. Click
"Run round-trip check" to re-run; results print to the on-page log and
`console`.

One real bug found and fixed during verification, not shipped: the initial
version called `text.create(...)` to build text nodes, but ProseMirror's
`NodeType.create` deliberately refuses to construct text nodes directly
(throws `"NodeType.create can't construct text nodes"`) — text nodes must
go through `schema.text(content, marks)` instead. This silently aborted the
whole module script (caught via direct `ExecuteScriptAsync`-style
invocation in a browser tab pointed at the same served files, not via the
WPF app's UI, which has no way to surface a thrown-and-uncaught module
error). The identical mistake was independently made and fixed in 12.3's
`buildRegionDoc` — worth flagging as an easy trap for any future
hand-built-`Node` test code in this schema-first approach.

### 12.2 — Say-All highlighting mechanism (`phase12-sayall-test.html`) — DONE, real NVDA tested

Prototypes both candidate approaches side by side, using the real Web
Speech API (`SpeechSynthesisUtterance`) so timing/interruption behavior is
genuine, not simulated:

- **Approach A**: moves the real ProseMirror/DOM selection to the spoken
  paragraph on every chunk — the direct analogue of
  `ScanMasterRichEditBox.Select(start, end)` during native Say-All.
- **Approach B**: a ProseMirror `Decoration` (CSS-class overlay) highlights
  the spoken paragraph while leaving the real caret/selection untouched.

**Result, tested with real NVDA (2026-07-27):**

- **Approach A**: NVDA follows the moving selection and reads each
  paragraph in order as it's spoken — no extra/duplicate announcements, no
  double-announce over the Web Speech API voice. Manually arrowing during
  playback is overridden: the cursor snaps back to the Say-All-driven
  position on the next chunk, since the automation keeps re-asserting the
  real selection. This matches native RichEdit Say-All behavior (manual
  navigation during playback doesn't stick).
- **Approach B**: NVDA says nothing as playback proceeds — only the Web
  Speech API voice is audible, since the real DOM selection/caret is never
  touched, so NVDA has nothing new to track. Manually arrowing during
  playback works normally and the cursor stays exactly where moved to (not
  overridden) — expected, since the decoration overlay is purely visual and
  doesn't compete with real navigation.

**Verdict: Approach A is the only viable design for production Say-All.**
Approach B is silent to a screen-reader user during playback, which is a
non-starter for an accessibility-first feature — a sighted user would see
the highlight moving but an NVDA user would get zero indication anything is
happening. Approach A's one real cost (manual arrow-during-playback gets
overridden) is an accepted, expected tradeoff matching existing native
Say-All behavior, not a defect. **Gate closed: use Approach A.**

### 12.3 — Header/footer region design (`phase12-headerfooter-test.html`) — DONE, real NVDA tested

Two designs toggle via buttons, both seeded with the same content:

- **Design A**: three independent `EditorView` instances (header/body/footer),
  each its own small document.
- **Design B**: one schema/`EditorView` where `header`/`body`/`footer` are
  sibling top-level node types (rendered as `<header role="banner">`,
  `<div role="main">`, `<footer role="contentinfo">`) inside one `doc`.

**Result, tested with real NVDA (2026-07-27):** both designs announce
region boundaries in some form as you move between them — Design A speaks
the document title, body, and page (three separate `EditorView`/document
contexts, each carrying its own framing); Design B speaks the region names
directly (`banner`/`main`/`contentinfo` landmark roles from the sibling
node types rendered in one document). **User preference: Design B** —
landmark-role announcements read more directly as "you're now in the
header/footer" than Design A's separate-document framing.

**Verdict: Design B (single schema, header/body/footer as sibling
top-level node types with ARIA landmark roles) is the chosen design.**
Besides testing better, it also avoids Design A's implementation cost of
juggling three independent `EditorView`/document-state instances kept in
sync for page navigation and Say-All. **Gate closed: use Design B.**

### 12.4 — Named-style / footnote UIA mapping probe (`phase12-uia-probe.html`) — DONE, real NVDA tested

Six candidate markup approaches, seeded side by side (no ProseMirror
involved — plain `contenteditable`, since only the markup/ARIA shape is
being probed): a bare `data-style-name` attribute, `role="note"` +
`aria-label`, a native `<blockquote>` control baseline, DPUB-ARIA
`doc-noteref`/`doc-footnote` roles, a plain `<sup title="...">`, and
`aria-details` linking a marker to a footnote paragraph.

Structural dump done (via "Dump raw UIA properties" button — confirms all
six candidates' DOM/ARIA attributes are authored as intended).

**Result, tested with real NVDA (2026-07-27, corrected 2026-07-27 — see
correction note below):**

| Candidate | Markup | NVDA announcement |
|---|---|---|
| A | bare `data-style-name="Quote"` | Plain paragraph text, nothing extra |
| B | `role="note"` + `aria-label` carrying style name | Plain paragraph text, nothing extra |
| C | native `<blockquote>` (baseline) | **"block quote"** announced before its text |
| D | DPUB-ARIA `doc-noteref` marker → `doc-footnote` destination | Marker: plain "link, 1", no special role. Destination paragraph: **"footnote"** announced before its text |
| E | plain `<sup title="...">` | Marker character read as plain text ("2"), no superscript role, `title` never spoken |
| F | `aria-details` linking marker to footnote paragraph | **"has details"** announced before the marker ("3"), then reads through into the linked footnote text |

**Correction (2026-07-27):** the original NVDA pass recorded here had
Candidate C (native `<blockquote>`) as a "no," matching A/B. A follow-up
NVDA re-test found this was wrong — NVDA actually announces "block quote"
correctly, straight from the real NVDA speech log: `block quote    This is
a real, semantic blockquote...`. This was caught specifically because the
retest was cross-checked against the actual speech log text rather than a
remembered pass/fail, per this project's standing rule to verify one layer
deeper before trusting a screen-reader claim. The table and verdict below
are corrected accordingly; A and B remain "no" (unchanged, re-confirmed).

**Verdict, two independent findings:**

- **Generic markup for named-style exposure (A/B) is a "no"; native
  semantic elements (C) are a "yes."** Neither a bare `data-*` attribute
  nor `role="note"`+`aria-label` produce any NVDA announcement beyond
  plain paragraph text — that finding stands. But native `<blockquote>`
  DOES get announced ("block quote"), which is actually good news for
  Phase 13: it confirms the general strategy of **mapping known named
  styles onto real native HTML elements where one exists** (Quote →
  `<blockquote>`) works with zero custom code. The real, narrower gap is
  **arbitrary/custom style names that have no native HTML element to map
  onto** — those still need a fallback design (a visually-hidden text
  label prefix actually inserted into the DOM, or accepting this as a
  known gap matching native RichEdit's own hard-won, still-incomplete
  named-style story, see [[v2-15-45-style-announcement-regression]] /
  [[v2-15-47-style-notification-comboEnter-wordcount]]) — carry that
  narrower, corrected framing into Phase 13, not "named styles don't work
  at all."
- **Footnote exposure (D/F) is a "yes," and the two candidates are
  complementary, not competing.** `role="doc-footnote"` on the destination
  paragraph is the only tested markup that gets its own spoken role
  ("footnote"). `aria-details` on the marker is the only tested markup
  that gets the *reference* itself flagged ("has details") rather than
  reading as an undifferentiated link. **Recommended production design:
  combine them** — a footnote marker carries both `aria-details` (pointing
  at the footnote paragraph's id) and `doc-noteref` role, and the footnote
  paragraph itself carries `role="doc-footnote"`. Not tested as a single
  merged candidate in this probe; worth a quick confirmation pass in
  Phase 13 before locking it in, since it's a synthesis of two
  independently-verified pieces rather than one directly-tested candidate.

**Gate closed:** footnotes have a clear, NVDA-verified path. Named styles
have a clear path for the subset that map onto native HTML elements;
arbitrary custom style names remain an open gap — carry that specific,
narrower framing into Phase 13, per the plan's rule against letting an
unresolved "no" here get silently carried forward or overstated.

### Go/no-go status — ALL FOUR CLOSED (2026-07-27)

Per the plan: each of the four could independently resolve to "works" or
"needs a fallback design." All four are now closed with real-NVDA results:

- **12.1 (schema feasibility): works.** 8/8 automated round-trip checks pass.
- **12.2 (Say-All highlighting): works, with a chosen design.** Approach A
  (real Selection driven per chunk) — use this; Approach B (Decoration
  overlay) is silent to NVDA, rejected.
- **12.3 (header/footer regions): works, with a chosen design.** Design B
  (one schema, sibling `header`/`main`/`footer` landmark-role node types) —
  use this; Design A (three independent EditorViews) tested worse and costs
  more to implement.
- **12.4 (named-style/footnote UIA mapping): split result.** Footnotes:
  works — combine `doc-noteref`+`aria-details` on the marker with
  `role="doc-footnote"` on the destination. Named styles: **needs a
  fallback design**, carried into Phase 13 as an open decision (see above).

**Phase 13 can now start.** Its production schema and mapper should build
in Approach A (Say-All), Design B (header/footer), and the combined
footnote markup directly; named-style exposure needs its fallback design
decided as part of that phase, not deferred further.
