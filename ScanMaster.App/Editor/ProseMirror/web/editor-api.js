// Phase 14 of the WebView2/ProseMirror editor migration (plan "cozy-sniffing-zephyr.md").
// Production JS editor-API module, the browser-side half of ScanMasterProseMirrorEditor.cs's
// C#<->JS bridge. Exposes window.editorApi.* functions covering the ~55 ScanMasterRichEditBox
// members MainWindow.xaml.cs actually calls (Gate E's real inventory, re-verified against
// current MainWindow.xaml.cs source, not assumed from the old estimate).
//
// Schema node/mark names match ScanMaster.Core/Interop/ProseMirrorDocMapper.cs exactly
// (Phase 13) so JSON produced by the C# mapper loads here unchanged, and doc.toJSON() here
// loads back into the mapper unchanged. header/body/footer landmark roles match Phase 12.3's
// chosen Design B; table_cell/named_style/ssml/note_ref match Phase 12.1's verified schema.
//
// All state here is headless-first: `state` (an EditorState) is the source of truth,
// `view` is an optional live EditorView mounted for real display/NVDA once a host element
// exists. Every mutating function goes through applyTr(), which uses
// EditorState.applyTransaction() (not state.apply()) so plugin appendTransaction hooks -
// e.g. the autocorrect plugin below - run the same way whether or not a view is mounted,
// matching how the throwaway Phase 14 harness exercises this module with no DOM host.
//
// Known scale caveat, not yet addressed (Phase 17's concern): flatten()/fullPlainText()
// walk the whole document on every offset<->position call. Fine for the harness and typical
// documents; would need caching before being re-measured at the 150,000-block scale Phase 11
// already validated for raw load/HTML round-trip.

import { Schema, Node } from "./vendor/prosemirror/prosemirror-model.mjs";
import { EditorState, TextSelection, Plugin } from "./vendor/prosemirror/prosemirror-state.mjs";
import { EditorView } from "./vendor/prosemirror/prosemirror-view.mjs";
import { history, undo, redo } from "./vendor/prosemirror/prosemirror-history.mjs";
import { keymap } from "./vendor/prosemirror/prosemirror-keymap.mjs";
import { baseKeymap, toggleMark } from "./vendor/prosemirror/prosemirror-commands.mjs";

// ---------------------------------------------------------------------------
// Schema (production - mirrors ProseMirrorDocMapper.cs's node/mark catalog)
// ---------------------------------------------------------------------------

const commonAttrs = {
  style: { default: "Normal" },
  alignment: { default: "left" },
  indentLeft: { default: 0 },
  indentRight: { default: 0 },
  indentFirst: { default: 0 },
  spaceBefore: { default: 0 },
  spaceAfter: { default: 0 },
  lineSpacing: { default: 0 },
  lang: { default: null },
  dir: { default: null },
};

export const schema = new Schema({
  nodes: {
    doc: { content: "page+" },
    page: {
      content: "header body footer",
      attrs: {
        number: { default: 1 }, numberFormat: { default: "arabic" }, numberStart: { default: null },
        layout: { default: null }, imagePath: { default: null }, imageAlt: { default: null },
        lang: { default: null }, dir: { default: null },
      },
      toDOM: (n) => ["section", { class: "sm-page", "data-page-number": n.attrs.number }, 0],
      parseDOM: [{ tag: "section.sm-page" }],
    },
    header: {
      content: "block*",
      toDOM: () => ["header", { role: "banner", "aria-label": "Page header" }, 0],
      parseDOM: [{ tag: "header" }],
    },
    body: {
      content: "block*",
      toDOM: () => ["div", { role: "main", "aria-label": "Page body" }, 0],
      parseDOM: [{ tag: "div.body-region" }],
    },
    footer: {
      content: "block*",
      toDOM: () => ["footer", { role: "contentinfo", "aria-label": "Page footer" }, 0],
      parseDOM: [{ tag: "footer" }],
    },
    paragraph: {
      group: "block", content: "inline*", attrs: commonAttrs,
      toDOM: () => ["p", 0], parseDOM: [{ tag: "p" }],
    },
    heading: {
      group: "block", content: "inline*", attrs: { ...commonAttrs, level: { default: 1 } },
      toDOM: (n) => [`h${n.attrs.level}`, 0],
      parseDOM: [1, 2, 3, 4, 5, 6].map((l) => ({ tag: `h${l}`, attrs: { level: l } })),
    },
    // Phase 16 fix: list_item is NOT in group "block" -- it may only appear
    // inside a bullet_list/ordered_list wrapper (below), never directly in
    // body/header/footer. The original version had list_item itself in
    // group "block" with no wrapper, rendering as bare <li> elements with
    // no surrounding <ul>/<ol> -- structurally correct HTML per element,
    // but Chromium/NVDA never exposed a List landmark or computed
    // ordered-vs-unordered/position-in-set info, since that requires a
    // real list container ancestor. Caught by a UIA structural check before
    // NVDA testing even started (0 List elements found despite 4 correct
    // ListItem elements) -- fixed here, not deferred, per the plan's rule
    // against carrying forward a caught gap unresolved.
    list_item: {
      content: "inline*",
      attrs: { ...commonAttrs, level: { default: 1 }, ordered: { default: false }, listStyle: { default: "bullet" }, listStart: { default: 1 } },
      toDOM: () => ["li", 0], parseDOM: [{ tag: "li" }],
    },
    bullet_list: {
      group: "block", content: "list_item+",
      toDOM: () => ["ul", 0], parseDOM: [{ tag: "ul" }],
    },
    ordered_list: {
      group: "block", content: "list_item+",
      attrs: { start: { default: 1 } },
      toDOM: (n) => ["ol", { start: n.attrs.start !== 1 ? n.attrs.start : null }, 0],
      parseDOM: [{ tag: "ol", getAttrs: (dom) => ({ start: dom.hasAttribute("start") ? +dom.getAttribute("start") : 1 }) }],
    },
    code_block: {
      group: "block", content: "inline*", attrs: commonAttrs, code: true,
      toDOM: () => ["pre", ["code", 0]], parseDOM: [{ tag: "pre" }],
    },
    blockquote: {
      group: "block", content: "inline*", attrs: commonAttrs,
      toDOM: () => ["blockquote", 0], parseDOM: [{ tag: "blockquote" }],
    },
    image: {
      group: "block",
      attrs: { ...commonAttrs, path: { default: null }, alt: { default: "" }, width: { default: null }, height: { default: null } },
      toDOM: (n) => ["img", { src: n.attrs.path, alt: n.attrs.alt }],
      parseDOM: [{ tag: "img", getAttrs: (dom) => ({ path: dom.getAttribute("src"), alt: dom.getAttribute("alt") || "" }) }],
    },
    table: {
      group: "block", content: "table_row+", attrs: commonAttrs,
      toDOM: () => ["table", ["tbody", 0]], parseDOM: [{ tag: "table" }],
    },
    table_row: { content: "table_cell+", toDOM: () => ["tr", 0], parseDOM: [{ tag: "tr" }] },
    table_cell: { content: "block+", isolating: true, toDOM: () => ["td", 0], parseDOM: [{ tag: "td" }] },
    page_break: {
      group: "block", attrs: { ...commonAttrs, breakType: { default: "page" } },
      toDOM: () => ["hr", { class: "page-break" }], parseDOM: [{ tag: "hr.page-break" }],
    },
    text: { group: "inline" },
  },
  marks: {
    bold: { toDOM: () => ["strong", 0], parseDOM: [{ tag: "strong" }, { tag: "b" }] },
    italic: { toDOM: () => ["em", 0], parseDOM: [{ tag: "em" }, { tag: "i" }] },
    underline: { toDOM: () => ["u", 0], parseDOM: [{ tag: "u" }] },
    strike: { toDOM: () => ["s", 0], parseDOM: [{ tag: "s" }] },
    superscript: { toDOM: () => ["sup", 0], parseDOM: [{ tag: "sup" }] },
    subscript: { toDOM: () => ["sub", 0], parseDOM: [{ tag: "sub" }] },
    font: {
      attrs: { face: { default: null }, size: { default: null } },
      toDOM: (m) => ["span", { style: `font-family:${m.attrs.face || ""};font-size:${m.attrs.size || ""}pt` }, 0],
    },
    color: { attrs: { value: { default: null } }, toDOM: (m) => ["span", { style: `color:${m.attrs.value}` }, 0] },
    highlight: { attrs: { value: { default: null } }, toDOM: (m) => ["span", { style: `background-color:${m.attrs.value}` }, 0] },
    named_style: {
      attrs: { name: {} },
      toDOM: (m) => ["span", { "data-style-name": m.attrs.name }, 0],
      parseDOM: [{ tag: "span[data-style-name]", getAttrs: (dom) => ({ name: dom.getAttribute("data-style-name") }) }],
    },
    // Phase 12.4 (real NVDA test) found role="doc-noteref" on the in-text
    // marker DOES get announced usefully; a bare data-* span (the original
    // Phase 13/14 version of this mark) does not. Applying that fix here.
    //
    // NOT fully closed: 12.4's winning design was the COMBINATION of
    // doc-noteref (marker) + aria-details (marker -> destination) +
    // doc-footnote (destination). aria-details needs a real in-document
    // element id to point at, but Document.Notes is stored as document-level
    // side-data (see ProseMirrorDocMapper.NotesToJson), not as inline nodes
    // in this schema -- there is currently no rendered footnote-body element
    // anywhere in the ProseMirror doc for aria-details/doc-footnote to
    // target. Whether footnote bodies should become real inline/end-of-doc
    // nodes (enabling the full combo) or stay as side-data with footnotes
    // shown in a separate WPF-side panel (a different, still-open
    // accessibility design of its own) is a real decision for Phase 16/18,
    // not resolved by this change -- flagging rather than silently leaving
    // it as "done."
    note_ref: {
      attrs: { noteId: {} },
      toDOM: (m) => ["span", { "data-note-ref": m.attrs.noteId, role: "doc-noteref" }, 0],
      parseDOM: [{ tag: "span[data-note-ref]", getAttrs: (dom) => ({ noteId: dom.getAttribute("data-note-ref") }) }],
    },
    locale: { attrs: { lang: { default: null }, dir: { default: null } }, toDOM: (m) => ["span", { lang: m.attrs.lang, dir: m.attrs.dir }, 0] },
    ssml: {
      attrs: { tag: {}, attrsJson: { default: "{}" } },
      toDOM: (m) => ["span", { "data-ssml-tag": m.attrs.tag, "data-ssml-attrs": m.attrs.attrsJson }, 0],
      parseDOM: [{ tag: "span[data-ssml-tag]", getAttrs: (dom) => ({ tag: dom.getAttribute("data-ssml-tag"), attrsJson: dom.getAttribute("data-ssml-attrs") || "{}" }) }],
    },
  },
});

// LCID <-> BCP-47 map for the small set of locales ScanMaster ships proofing/speech
// support for today. SetSelectionLanguage/GetSelectionLanguage fall back to storing the
// raw LCID string if it isn't in this table -- documented gap, extend as needed (Phase 15).
const LCID_TO_BCP47 = {
  1033: "en-US", 2057: "en-GB", 3081: "en-AU", 4105: "en-CA",
  1036: "fr-FR", 1031: "de-DE", 3082: "es-ES", 1040: "it-IT", 1046: "pt-BR", 1043: "nl-NL",
};
const BCP47_TO_LCID = Object.fromEntries(Object.entries(LCID_TO_BCP47).map(([k, v]) => [v, Number(k)]));

// ---------------------------------------------------------------------------
// Headless state
// ---------------------------------------------------------------------------

let autocorrectRules = {};
let dirty = false;
let liveSpellCheck = true;
let clipboardText = "";
let zoomFactor = 1;
let backgroundColor = null;
let view = null;

const autocorrectPlugin = new Plugin({
  // Replace-AFTER: the typed boundary character (space/punctuation/newline) lands first,
  // then this appendTransaction looks at the word immediately before it and swaps it if it
  // matches a rule. Deliberate behavioral change from the native editor's replace-before-
  // forward autocorrect (see Phase 14 plan section) -- simpler to implement correctly against
  // ProseMirror's transaction model, and functionally equivalent for the user.
  appendTransaction(transactions, oldState, newState) {
    if (!transactions.some((tr) => tr.docChanged)) return null;
    if (Object.keys(autocorrectRules).length === 0) return null;

    const sel = newState.selection;
    if (!sel.empty) return null;
    const $pos = sel.$from;
    const textBefore = $pos.parent.textBetween(Math.max(0, $pos.parentOffset - 64), $pos.parentOffset, undefined, "￼");
    const m = /(\S+)(\s)$/.exec(textBefore);
    if (!m) return null;
    const [full, word, boundary] = m;
    const replacement = autocorrectRules[word];
    if (replacement === undefined || replacement === word) return null;

    const wordStart = sel.from - boundary.length - word.length;
    const wordEnd = sel.from - boundary.length;
    return newState.tr.insertText(replacement, wordStart, wordEnd);
  },
});

// Real bug found via real usage, not caught by the Phase 14/15 harness
// (which drives every operation directly through window.editorApi.*, never
// through actual browser keystrokes): NO keymap plugin existed at all, so
// Ctrl+Z/Y (undo/redo), Ctrl+B/I/U (bold/italic/underline), and ProseMirror's
// own baseKeymap (Enter/Backspace/Delete block-boundary behavior, Mod-a
// select-all, etc.) never reached ProseMirror's transaction pipeline via the
// keyboard -- basic character insertion still worked (EditorView's own
// input handling doesn't need a keymap), which is why "typing works fine"
// masked this gap. Reported by the user as "undo and bold does not work"
// after Phase 18 Tier 1 wired real keyboard interaction into the app for
// the first time; the throwaway harness's window.editorApi.undo()/
// setSelectionBold() calls (which DID work, and still pass 44/44) bypass
// the keymap entirely, so this was invisible to every automated check.
const editorKeymap = keymap({
  "Mod-z": undo,
  "Mod-y": redo,
  "Mod-Shift-z": redo,
  "Mod-b": toggleMark(schema.marks.bold),
  "Mod-i": toggleMark(schema.marks.italic),
  "Mod-u": toggleMark(schema.marks.underline),
});

// Real bug, root cause identified (not just worked around blind): Ctrl+B/I/U
// are BROWSER-NATIVE contenteditable formatting shortcuts in Chromium (unlike
// Ctrl+Z/Y, which are not similarly hard-wired at the browser level) -- the
// browser fires its own native "formatBold"/"formatItalic"/"formatUnderline"
// beforeinput command BEFORE our keymap plugin's handleKeyDown gets a
// meaningful chance to preventDefault it, mutating the DOM directly (e.g.
// inserting a raw <b> or inline style) outside ProseMirror's own transaction
// system. ProseMirror's view then reconciles the DOM back to match its own
// (unchanged) document model on the next render, silently discarding the
// browser's native edit -- explaining exactly what was observed: menu-driven
// Bold works (goes straight through toggleMark), keyboard Ctrl+Z/Y work
// (not natively intercepted), but keyboard Ctrl+B/I/U appear to do nothing.
// The standard, documented ProseMirror-community fix is to intercept the
// "beforeinput" DOM event for these specific formatting input types and
// call preventDefault(), so the browser never applies its own native
// formatting and our own keymap-bound toggleMark is what actually runs.
const nativeFormatShortcutGuard = new Plugin({
  props: {
    handleDOMEvents: {
      beforeinput(_view, event) {
        if (event.inputType === "formatBold" || event.inputType === "formatItalic" || event.inputType === "formatUnderline") {
          event.preventDefault();
          return true;
        }
        return false;
      },
    },
  },
});

function emptyDoc() {
  const region = (type) => schema.nodes[type].create(null, schema.nodes.paragraph.create(null, null));
  const page = schema.nodes.page.create(null, [region("header"), region("body"), region("footer")]);
  return schema.nodes.doc.create(null, [page]);
}

let state = EditorState.create({ schema, doc: emptyDoc(), plugins: [nativeFormatShortcutGuard, history(), editorKeymap, keymap(baseKeymap), autocorrectPlugin] });

function applyTr(tr) {
  const result = state.applyTransaction(tr);
  state = result.state;
  if (view) view.updateState(state);
  if (tr.docChanged) dirty = true;
  postMessage("selectionChanged", {});
  if (tr.docChanged) postMessage("changed", {});
}

function postMessage(kind, payload) {
  try {
    if (window.chrome && window.chrome.webview) {
      window.chrome.webview.postMessage({ kind, payload });
    }
  } catch { /* no host attached (harness running without WebView2) -- fine */ }
}

// ---------------------------------------------------------------------------
// Offset <-> ProseMirror-position mapping
// Offsets are plain character positions over the WHOLE document in doc order
// (header, then body, then footer, per page, across all pages) -- matches the
// native editor's TOM-derived contract of one flat character stream. Embedded
// leaf objects (images, page breaks) occupy exactly one character position,
// matching TOM's own one-object convention.
// ---------------------------------------------------------------------------

function flatten() {
  const segs = [];
  state.doc.descendants((node, pos) => {
    if (node.isText) segs.push({ pmFrom: pos, len: node.text.length });
    else if (node.type.name === "image" || node.type.name === "page_break") segs.push({ pmFrom: pos, len: 1 });
  });
  return segs;
}

function textLength() {
  return flatten().reduce((a, s) => a + s.len, 0);
}

function offsetToPos(offset) {
  let remaining = Math.max(0, offset);
  for (const seg of flatten()) {
    if (remaining <= seg.len) return seg.pmFrom + remaining;
    remaining -= seg.len;
  }
  return state.doc.content.size;
}

function posToOffset(pos) {
  let total = 0;
  for (const seg of flatten()) {
    if (pos <= seg.pmFrom) return total;
    if (pos < seg.pmFrom + seg.len) return total + (pos - seg.pmFrom);
    total += seg.len;
  }
  return total;
}

function fullPlainText() {
  let out = "";
  state.doc.descendants((node) => {
    if (node.isText) out += node.text;
    else if (node.type.name === "image" || node.type.name === "page_break") out += "￼";
  });
  return out;
}

function forEachBlockInRange(fromOffset, toOffset, fn) {
  const from = offsetToPos(fromOffset);
  const to = offsetToPos(Math.max(toOffset, fromOffset + 1));
  let tr = state.tr;
  state.doc.nodesBetween(from, to, (node, pos) => {
    if (node.isTextblock || node.type.name === "image" || node.type.name === "page_break") {
      fn(tr, node, pos);
    }
  });
  return tr;
}

// ---------------------------------------------------------------------------
// Marks
// ---------------------------------------------------------------------------

function setBoolMark(markName, value) {
  const type = schema.marks[markName];
  const { from, to, empty } = state.selection;
  let tr = state.tr;
  if (empty) {
    tr = value ? tr.addStoredMark(type.create()) : tr.removeStoredMark(type);
  } else {
    tr = value ? tr.addMark(from, to, type.create()) : tr.removeMark(from, to, type);
  }
  applyTr(tr);
}

function boolMarkActive(markName) {
  const type = schema.marks[markName];
  const { from, to, empty, $from } = state.selection;
  if (empty) return !!type.isInSet(state.storedMarks || $from.marks());
  return state.doc.rangeHasMark(from, to, type);
}

function setAttrMark(markName, attrs) {
  const type = schema.marks[markName];
  const { from, to } = state.selection;
  let tr = state.tr.removeMark(from, to, type);
  tr = tr.addMark(from, to, type.create(attrs));
  applyTr(tr);
}

function activeMarkAttrs(markName) {
  const { $from } = state.selection;
  const marks = state.selection.empty ? (state.storedMarks || $from.marks()) : $from.marks();
  const m = marks.find((mk) => mk.type.name === markName);
  return m ? m.attrs : null;
}

// ---------------------------------------------------------------------------
// window.editorApi -- the public bridge surface
// ---------------------------------------------------------------------------

window.editorApi = {
  // -- mounting (production display; optional for the headless harness) --
  mount(hostElement) {
    view = new EditorView(hostElement, {
      state,
      dispatchTransaction(tr) { applyTr(tr); },
    });
  },

  // -- document load/extract (Phase 13 mapper JSON in, mapper JSON out) --
  loadDocument(docJson) {
    state = EditorState.create({ schema, doc: Node.fromJSON(schema, docJson), plugins: [nativeFormatShortcutGuard, history(), editorKeymap, keymap(baseKeymap), autocorrectPlugin] });
    if (view) view.updateState(state);
    dirty = false;
  },
  extractDocument() {
    return state.doc.toJSON();
  },

  // -- selection / focus --
  focusNative() { if (view) view.focus(); },
  hasNativeFocus() { return !!(view && view.hasFocus()); },
  getSelection() { return { start: posToOffset(state.selection.from), end: posToOffset(state.selection.to) }; },
  select(start, end) {
    applyTr(state.tr.setSelection(TextSelection.create(state.doc, offsetToPos(start), offsetToPos(end))));
  },
  selectAll() { this.select(0, textLength()); },
  getSelectedText() { return state.doc.textBetween(state.selection.from, state.selection.to, "\n", "￼"); },
  getWordAt(position) {
    const text = fullPlainText();
    if (position < 0 || position > text.length) return null;
    let start = position, end = position;
    const isWord = (c) => /\w/.test(c);
    while (start > 0 && isWord(text[start - 1])) start--;
    while (end < text.length && isWord(text[end])) end++;
    if (start === end) return null;
    return { start, end, text: text.slice(start, end) };
  },

  // -- text ops --
  getTextRange(start, end) { return fullPlainText().slice(start, end); },
  getDocumentLength() { return textLength(); },
  insertTextAtCaret(text) { applyTr(state.tr.insertText(text)); },
  replaceRange(start, end, text) {
    applyTr(state.tr.insertText(text, offsetToPos(start), offsetToPos(end)));
  },

  // -- character formatting --
  setSelectionBold(v) { setBoolMark("bold", v); },
  setSelectionItalic(v) { setBoolMark("italic", v); },
  setSelectionUnderline(v) { setBoolMark("underline", v); },
  setSelectionStrikethrough(v) { setBoolMark("strike", v); },
  getSelectionStrikethrough() { return boolMarkActive("strike"); },
  setSelectionSuperscript(v) { setBoolMark("superscript", v); },
  setSelectionSubscript(v) { setBoolMark("subscript", v); },
  setSelectionForegroundColor(rgbInt) { setAttrMark("color", { value: rgbToHex(rgbInt) }); },
  setSelectionHighlightColor(rgbIntOrNull) {
    if (rgbIntOrNull === null) {
      const { from, to } = state.selection;
      applyTr(state.tr.removeMark(from, to, schema.marks.highlight));
    } else {
      setAttrMark("highlight", { value: rgbToHex(rgbIntOrNull) });
    }
  },
  setSelectionFontFamily(fontName) {
    const cur = activeMarkAttrs("font") || {};
    setAttrMark("font", { face: fontName, size: cur.size ?? null });
  },
  setSelectionFontSize(points) {
    const cur = activeMarkAttrs("font") || {};
    setAttrMark("font", { face: cur.face ?? null, size: points });
  },
  setSelectionLanguage(lcid) {
    const cur = activeMarkAttrs("locale") || {};
    setAttrMark("locale", { lang: LCID_TO_BCP47[lcid] ?? String(lcid), dir: cur.dir ?? null });
  },
  getSelectionLanguage() {
    const attrs = activeMarkAttrs("locale");
    if (!attrs || !attrs.lang) return 0;
    return BCP47_TO_LCID[attrs.lang] ?? 0;
  },
  getSelectionFormatting() {
    return {
      bold: boolMarkActive("bold"),
      italic: boolMarkActive("italic"),
      underline: boolMarkActive("underline"),
      strikethrough: boolMarkActive("strike"),
      superscript: boolMarkActive("superscript"),
      subscript: boolMarkActive("subscript"),
      fontFace: (activeMarkAttrs("font") || {}).face ?? null,
      fontSize: (activeMarkAttrs("font") || {}).size ?? null,
      colour: (activeMarkAttrs("color") || {}).value ?? null,
      highlight: (activeMarkAttrs("highlight") || {}).value ?? null,
      alignment: state.selection.$from.parent.attrs.alignment ?? "left",
      styleName: state.selection.$from.parent.attrs.style ?? "Normal",
    };
  },

  // -- paragraph formatting --
  setSelectionAlignment(alignment) {
    const { from, to } = state.selection;
    let tr = state.tr;
    state.doc.nodesBetween(from, to, (node, pos) => {
      if (node.isTextblock) tr = tr.setNodeMarkup(pos, undefined, { ...node.attrs, alignment });
    });
    applyTr(tr);
  },
  setSelectionLeftIndent(twips) { setBlockAttrOverSelection("indentLeft", twips); },
  setSelectionSpaceBefore(twips) { setBlockAttrOverSelection("spaceBefore", twips); },
  setSelectionSpaceAfter(twips) { setBlockAttrOverSelection("spaceAfter", twips); },
  setSelectionHeadingLevel(level) {
    const { from, to } = state.selection;
    let tr = state.tr;
    const targetType = level > 0 ? schema.nodes.heading : schema.nodes.paragraph;
    const attrs = level > 0 ? { level } : {};
    state.doc.nodesBetween(from, to, (node, pos) => {
      if (node.isTextblock) tr = tr.setNodeMarkup(pos, targetType, { ...node.attrs, ...attrs });
    });
    applyTr(tr);
  },
  setSelectionParagraphStyleName(name) {
    const { from, to } = state.selection;
    let tr = state.tr;
    state.doc.nodesBetween(from, to, (node, pos) => {
      if (node.isTextblock) tr = tr.setNodeMarkup(pos, undefined, { ...node.attrs, style: name });
    });
    applyTr(tr);
  },
  getStyleNameAtCaret() { return state.selection.$from.parent.attrs.style ?? "Normal"; },
  getParagraphStyleRanges() {
    const ranges = [];
    state.doc.descendants((node, pos) => {
      if (node.isTextblock) {
        const start = posToOffset(pos);
        const end = posToOffset(pos + node.nodeSize);
        ranges.push([start, end, node.attrs.style ?? "Normal"]);
      }
    });
    return ranges;
  },

  // -- document-level formatting / view --
  setWholeDocumentFontAndColor(fontFace, points, foreRgb) {
    let tr = state.tr;
    if (fontFace !== null || points !== null) tr = tr.addMark(0, state.doc.content.size, schema.marks.font.create({ face: fontFace, size: points }));
    if (foreRgb !== null) tr = tr.addMark(0, state.doc.content.size, schema.marks.color.create({ value: rgbToHex(foreRgb) }));
    applyTr(tr);
  },
  setZoom(numerator, denominator) {
    zoomFactor = numerator / denominator;
    if (view) view.dom.style.zoom = String(zoomFactor);
  },
  setBackgroundColor(rgbOrNull) {
    backgroundColor = rgbOrNull === null ? null : rgbToHex(rgbOrNull);
    if (view) view.dom.style.backgroundColor = backgroundColor ?? "";
  },

  // -- edit commands --
  undo() { undo(state, (tr) => applyTr(tr)); },
  redo() { redo(state, (tr) => applyTr(tr)); },
  cut() { clipboardText = this.getSelectedText(); applyTr(state.tr.deleteSelection()); },
  copy() { clipboardText = this.getSelectedText(); },
  paste() { this.insertTextAtCaret(clipboardText); },

  // -- images --
  insertImageAtCaret(base64Bytes, mimeType, altText, width, height) {
    const path = `data:${mimeType || "image/png"};base64,${base64Bytes}`;
    const node = schema.nodes.image.create({ path, alt: altText ?? "", width: width ?? null, height: height ?? null });
    applyTr(state.tr.replaceSelectionWith(node, false));
  },
  getImageAtCaret() { return this.getImageAt(posToOffset(state.selection.from)); },
  getImageAt(position) {
    const pos = offsetToPos(position);
    let found = null, index = -1, counter = -1;
    state.doc.descendants((node) => {
      if (node.type.name === "image") counter++;
    });
    state.doc.nodesBetween(0, state.doc.content.size, (node, p) => {
      if (node.type.name === "image") {
        index++;
        if (found === null && p >= pos - 1) { found = node; }
      }
    });
    if (!found) return null;
    return { index, altText: found.attrs.alt, dataUri: found.attrs.path };
  },
  setImageAltTextAt(index, altText) {
    let counter = -1, targetPos = -1, targetNode = null;
    state.doc.descendants((node, pos) => {
      if (node.type.name === "image") {
        counter++;
        if (counter === index) { targetPos = pos; targetNode = node; }
      }
    });
    if (targetPos < 0) return;
    applyTr(state.tr.setNodeMarkup(targetPos, undefined, { ...targetNode.attrs, alt: altText }));
  },

  // -- notes / tables / breaks --
  insertNoteRefAtCaret(noteId, displayNumber) {
    const mark = [schema.marks.note_ref.create({ noteId }), schema.marks.superscript.create()];
    applyTr(state.tr.replaceSelectionWith(schema.text(displayNumber, mark), false));
  },
  insertTableAtCaret(rows, cols, cellText) {
    const mkCell = (text) => schema.nodes.table_cell.create(null, schema.nodes.paragraph.create(null, text ? schema.text(text) : null));
    const rowNodes = [];
    for (let r = 0; r < rows; r++) {
      const cells = [];
      for (let c = 0; c < cols; c++) cells.push(mkCell(cellText && cellText[r] ? cellText[r][c] : null));
      rowNodes.push(schema.nodes.table_row.create(null, cells));
    }
    const table = schema.nodes.table.create(null, rowNodes);
    applyTr(state.tr.replaceSelectionWith(table, false));
  },
  insertPageBreakAtCaret() {
    applyTr(state.tr.replaceSelectionWith(schema.nodes.page_break.create(), false));
  },

  // -- spell check --
  setLiveSpellCheck(enabled) { liveSpellCheck = enabled; if (view) view.dom.spellcheck = enabled; },
  isLiveSpellCheckEnabled() { return liveSpellCheck; },

  // -- find / replace (over the flat plain-text stream) --
  findNext(pattern, matchCase, wholeWord, useRegex, fromPosition, forward) {
    const text = fullPlainText();
    const re = buildSearchRegex(pattern, matchCase, wholeWord, useRegex);
    if (forward) {
      re.lastIndex = fromPosition;
      const m = re.exec(text);
      return m ? { start: m.index, end: m.index + m[0].length } : null;
    }
    let last = null, m;
    re.lastIndex = 0;
    while ((m = re.exec(text)) && m.index < fromPosition) {
      last = { start: m.index, end: m.index + m[0].length };
      if (m[0].length === 0) re.lastIndex++;
    }
    return last;
  },
  replaceAll(pattern, replacement, matchCase, wholeWord, useRegex) {
    const text = fullPlainText();
    const re = buildSearchRegex(pattern, matchCase, wholeWord, useRegex);
    const matches = [];
    let m;
    while ((m = re.exec(text))) {
      matches.push({ start: m.index, end: m.index + m[0].length });
      if (m[0].length === 0) re.lastIndex++;
    }
    let tr = state.tr;
    for (let i = matches.length - 1; i >= 0; i--) {
      tr = tr.insertText(replacement, offsetToPos(matches[i].start), offsetToPos(matches[i].end));
    }
    if (matches.length > 0) applyTr(tr);
    return matches.length;
  },
  replaceSelectionIfMatches(pattern, replacement, matchCase, wholeWord, useRegex) {
    const re = buildSearchRegex(pattern, matchCase, wholeWord, useRegex);
    const selText = this.getSelectedText();
    re.lastIndex = 0;
    const m = re.exec(selText);
    if (!m || m[0] !== selText) return false;
    applyTr(state.tr.insertText(replacement, state.selection.from, state.selection.to));
    return true;
  },

  // -- autocorrect / dirty tracking --
  setAutocorrectRules(rules) { autocorrectRules = rules || {}; },
  isDirty() { return dirty; },
  clearDirty() { dirty = false; },
};

function setBlockAttrOverSelection(attrName, value) {
  const { from, to } = state.selection;
  let tr = state.tr;
  state.doc.nodesBetween(from, to, (node, pos) => {
    if (node.isTextblock) tr = tr.setNodeMarkup(pos, undefined, { ...node.attrs, [attrName]: value });
  });
  applyTr(tr);
}

function rgbToHex(rgbInt) {
  return "#" + (rgbInt >>> 0).toString(16).padStart(6, "0").slice(-6);
}

function buildSearchRegex(pattern, matchCase, wholeWord, useRegex) {
  let src = useRegex ? pattern : pattern.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  if (wholeWord) src = `\\b${src}\\b`;
  return new RegExp(src, "g" + (matchCase ? "" : "i"));
}
