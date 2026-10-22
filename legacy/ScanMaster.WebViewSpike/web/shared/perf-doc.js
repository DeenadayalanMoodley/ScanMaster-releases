// Gate C: reproduces the documented worst case from this project's own
// history (CHANGELOG.md v2.13.1: a 700-page/~150,000-block dictionary EPUB
// that froze the old WPF FlowDocument editor for tens of seconds, and which
// the current native RichEdit editor's LoadPages now handles in ~2.7s --
// see ScanMaster.RichEditSpike's RunHugeDocPerformanceCheck). Short,
// uniform paragraphs are the representative shape (a dictionary entry per
// block), not prose -- matching what actually broke the old editor.
export function buildHugeDocHtml(blockCount) {
  const parts = [];
  for (let i = 0; i < blockCount; i++) {
    parts.push(`<p>Entry ${i + 1}. A short dictionary-style definition paragraph, representative of the documented 700-page/150,000-block repro case.</p>`);
  }
  return parts.join("\n");
}
