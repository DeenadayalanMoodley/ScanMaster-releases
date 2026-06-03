---
name: project-overview
description: "ScanMaster is an accessible Windows word processor being rewritten from Python/wxPython to C#/WPF"
metadata: 
  node_type: memory
  type: project
  originSessionId: 0d6a045e-51c0-4a71-bb5d-6d3bfbf0de94
---

ScanMaster is a Windows-only accessible desktop word processor. Original implementation: Python 3 + wxPython (wx.TextCtrl with TE_RICH2 style mapping to native RICHEDIT50W for screen reader support).

**Why:** The Python/RICHEDIT50W pipeline converts the XML DOM → RTF → RICHEDIT50W. RICHEDIT50W has no named-style registry, so styles (Heading 1–6, Quote, Code) never render visually — the WYSIWYG display is broken. Additionally, RTF is a lossy intermediate format.

**Decision:** Full rewrite in C# (.NET 8) + WPF. WPF `FlowDocument` + `RichTextBox` solves both problems:
- FlowDocument IS an XML-serializable DOM — no RTF bridge needed
- WPF `Style` resources render headings/paragraphs visually (true WYSIWYG)
- WPF `RichTextBox` implements `ITextProvider` (UIA Text Pattern 2.0) → NVDA/JAWS character-by-character navigation

**Key files (Python original):**
- `scan_master/dom.py` — XML DOM (Document/Page/Block/Run) + RTF bridge
- `scan_master/editor.py` — RICHEDIT50W wrapper with EM_SETCHARFORMAT/EM_SETPARAFORMAT
- `scan_master/document.py` — document model + .smdx/.smf persistence
- `scan_master/importer.py` / `exporter.py` — unified import/export dispatch

**Native file format:** `.smdx` — ZIP archive containing `document.xml` (namespace: `https://scanmaster.app/ns/doc/2`) + `images/` directory

**How to apply:** When working on ScanMaster, refer to the csharp/ subdirectory for the new implementation. The Python files are the reference for behavior/format but are being superseded.
