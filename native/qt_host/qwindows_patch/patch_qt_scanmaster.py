"""Apply ScanMaster's additive UIA patch on top of BookMaster's patch.

Preconditions: the caller has already run BookMaster's `patch_qt.py`
against the same source tree (that patch installs the
`bookmaster_formatting_p.h` header we complement). Running this
script twice, or against an unpatched tree, is refused.

The additions:

1. Copy `scanmaster_formatting_p.h` next to BookMaster's header.
2. Insert `#include "scanmaster_formatting_p.h"` immediately after
   BookMaster's include.
3. Route `UIA_StyleNameAttributeId` (40033) - and heading level
   surfaced via `styleName=Heading N` - through
   `ScanMasterUia::rangeAttribute` before falling back to
   BookMaster's, so a Qt paragraph with a document-defined style
   name or heading level becomes queryable.
4. Normalise line endings in GetText from LF to CRLF. Qt's built-in
   text interface converts U+2029 paragraph separators to \\n before
   handing text to UIA - NVDA's edit-control mode expects Windows
   CRLF conventions and re-reads the same line on arrow-key when it
   sees bare \\n. Doing the substitution inside GetText is the only
   place it reaches NVDA reliably (character injection at the
   document level is normalised back to \\n by Qt during storage,
   verified live).
5. In GetText, replace each image's U+FFFC placeholder with "graphic,
   <alt text>" (or "graphic"), so NVDA announces images instead of
   reading the placeholder character as "question mark".
6. Tables as a real grid (scanmaster_table_p.h): GetEnclosingElement
   returns the table cell (role Cell, in a role Table accessible) a
   range lies in, so NVDA reports row, column, table size and column
   headers; RangeFromChild maps a cell back to its text (NVDA's table
   navigation); Qt's cell/frame markers (U+FDD0/U+FDD1) read as line
   breaks, and the caret on one is a blank line.
7. The editor is a top-level widget (hosted in the frame with SetParent),
   which Qt reports as a UIA *window*. Narrator and JAWS go by control
   type, so an editable text accessible is reported as an *edit*
   (`patch_main_provider`). A QObject property `smqhWindowControl` set
   to true on the widget brings the old behaviour back.
8. The Paragraph text unit had no separator in Qt, so a paragraph was the
   whole document (`patch_paragraph_unit`); Narrator asks for it.
"""

import argparse
import shutil
from pathlib import Path


TARGET_RELATIVE = "src/plugins/platforms/windows/uiautomation/qwindowsuiatextrangeprovider.cpp"
TEXT_PROVIDER_RELATIVE = "src/plugins/platforms/windows/uiautomation/qwindowsuiatextprovider.cpp"
MAIN_PROVIDER_RELATIVE = "src/plugins/platforms/windows/uiautomation/qwindowsuiamainprovider.cpp"


SMQH_LINE_HELPER = r'''
// ScanMaster patch (smqhLineUnits): the bounds of the visual (wrapped) line at
// `pos`, the same lines ExpandToEnclosingUnit gives; a blank line is one
// separator long so that stepping can pass it.
static void smqhLineBounds(QAccessibleTextInterface *ti, const QString &text, int pos, int *s, int *e)
{
    const int len = text.size();
    pos = qBound(0, pos, len);
    auto isSep = [](QChar ch) { return ch == QChar(u'\n') || ch.unicode() == 0xFDD0 || ch.unicode() == 0xFDD1; };
    if (pos < len && isSep(text[pos]) && (pos == 0 || isSep(text[pos - 1]))) {
        *s = pos;
        *e = pos + 1;
        return;
    }
    int ls = -1, le = -1;
    ti->textAtOffset(qBound(0, pos, len - 1), QAccessible::LineBoundary, &ls, &le);
    if (ls >= 0 && le > ls && le <= len) {
        if (le < len && text[le - 1] != QChar(u'\n') && text[le] == QChar(u'\n'))
            ++le;
        *s = ls;
        *e = le;
        return;
    }
    int s0 = pos < len ? pos : len - 1;
    while (s0 > 0 && !isSep(text[s0 - 1]))
        --s0;
    int e0 = pos;
    while (e0 < len && !isSep(text[e0]))
        ++e0;
    if (e0 < len)
        ++e0;
    *s = s0;
    *e = qMax(e0, s0 + 1);
}

'''

SMQH_LINE_MOVE = r'''    if (unit == TextUnit_Line) {
        // ScanMaster patch (smqhLineUnits): move by visual lines, as
        // ExpandToEnclosingUnit counts them, not by whole paragraphs. A wrapped
        // line leaves out the space it wrapped at, so the next line starts a
        // little after this one ends.
        const QString smqhText = textInterface->text(0, len);
        int &position = endpoint == TextPatternRangeEndpoint_Start ? m_startOffset : m_endOffset;
        int p = qBound(0, position, len);
        int moved = 0;
        int ls = 0, le = 0;
        auto nextStart = [&](int s, int e) {
            for (int q = e; q < len; ++q) {
                int a = 0, b = 0;
                smqhLineBounds(textInterface, smqhText, q, &a, &b);
                if (a > s)
                    return a;
            }
            return len;
        };
        while (moved < qAbs(count)) {
            if (count > 0) {
                smqhLineBounds(textInterface, smqhText, p, &ls, &le);
                if (endpoint == TextPatternRangeEndpoint_Start) {
                    const int next = nextStart(ls, le);
                    if (next >= len)
                        break;
                    p = next;
                } else if (p < le) {
                    p = le;
                } else {
                    const int next = nextStart(ls, le);
                    if (next >= len)
                        break;
                    smqhLineBounds(textInterface, smqhText, next, &ls, &le);
                    p = le;
                }
            } else {
                if (p <= 0)
                    break;
                smqhLineBounds(textInterface, smqhText, endpoint == TextPatternRangeEndpoint_Start ? p : p - 1, &ls, &le);
                if (endpoint == TextPatternRangeEndpoint_Start) {
                    if (ls < p) {
                        p = ls;
                    } else {
                        smqhLineBounds(textInterface, smqhText, p - 1, &ls, &le);
                        p = ls;
                    }
                } else {
                    if (ls <= 0) {
                        p = 0;
                    } else {
                        smqhLineBounds(textInterface, smqhText, ls - 1, &ls, &le);
                        p = le;
                    }
                }
            }
            ++moved;
        }
        if (count < 0)
            moved = -moved;
        position = p;
        if (endpoint == TextPatternRangeEndpoint_Start) {
            if (m_endOffset < m_startOffset)
                m_endOffset = m_startOffset;
        } else if (m_startOffset > m_endOffset) {
            m_startOffset = m_endOffset;
        }
        *pRetVal = moved;
        return S_OK;
    }

'''


def patch_line_units(source: Path) -> None:
    """Move text ranges by visual lines (stock Qt: by paragraphs), matching
    ExpandToEnclosingUnit, so a screen reader that steps through lines sees a
    wrapped paragraph as the several lines it is."""
    path = source / "src/plugins/platforms/windows/uiautomation/qwindowsuiatextrangeprovider.cpp"
    text = path.read_text(encoding="utf-8")
    if "smqhLineBounds" in text:
        return
    anchor_fn = "// Moves an endpoint an specific number of units.\n"
    anchor_move = ("    if (unit == TextUnit_Character) {\n"
                   "        if (endpoint == TextPatternRangeEndpoint_Start) {\n"
                   "            int boundedValue")
    for anchor in (anchor_fn, anchor_move):
        if text.count(anchor) != 1:
            raise RuntimeError(f"Source mismatch: expected exactly one occurrence of {anchor[:90]!r}")
    text = text.replace(anchor_fn, SMQH_LINE_HELPER + anchor_fn, 1)
    text = text.replace(anchor_move, SMQH_LINE_MOVE + anchor_move, 1)
    path.write_text(text, encoding="utf-8")


SMQH_SCROLL = r'''    // ScanMaster patch (smqhScroll): Qt's scrollToSubstring moves the caret to
    // the range. Scrolling a range into view must not: Narrator scrolls the
    // range it holds into view as you type, which threw the caret back to
    // where that range was.
    if (QTextEdit *smqhEdit = qobject_cast<QTextEdit *>(accessible->object())) {
        QTextCursor smqhCursor(smqhEdit->document());
        smqhCursor.setPosition(qBound(0, m_startOffset, qMax(0, smqhEdit->document()->characterCount() - 1)));
        const QRect smqhRect = smqhEdit->cursorRect(smqhCursor);
        const int smqhHeight = smqhEdit->viewport()->height();
        if (smqhRect.top() < 0 || smqhRect.bottom() > smqhHeight) {
            QScrollBar *smqhBar = smqhEdit->verticalScrollBar();
            smqhBar->setValue(smqhBar->value() + smqhRect.top() - (alignToTop ? 0 : smqhHeight - smqhRect.height()));
        }
        return S_OK;
    }
'''


SMQH_RECENT_EDIT_HELPER = r'''
// ScanMaster patch (smqhRecentEdit): true while the text was changed a moment
// ago. Narrator selects (a collapsed range at the start of the document or the
// line) right after each typed letter, which put the caret there and the rest
// of the line in front of the first letter; a select that close to typing is
// not the user's.
static QElapsedTimer s_smqhEditClock;
static bool s_smqhEdited = false;
static QPointer<QTextDocument> s_smqhDocument;

static bool smqhRecentlyEdited(QAccessibleInterface *accessible)
{
    QTextEdit *edit = qobject_cast<QTextEdit *>(accessible->object());
    if (!edit)
        return false;
    QTextDocument *doc = edit->document();
    if (s_smqhDocument != doc) {
        s_smqhDocument = doc;
        QObject::connect(doc, &QTextDocument::contentsChanged, doc, [] {
            s_smqhEditClock.restart();
            s_smqhEdited = true;
        });
    }
    return s_smqhEdited && s_smqhEditClock.elapsed() < 700;
}

'''


def patch_recent_edit(source: Path) -> None:
    """Ignore a UIA Select() that comes right after the text changed."""
    path = source / "src/plugins/platforms/windows/uiautomation/qwindowsuiatextrangeprovider.cpp"
    text = path.read_text(encoding="utf-8")
    if "smqhRecentlyEdited" in text:
        return
    anchor_inc = "#include <QtWidgets/QScrollBar>\n"
    anchor_sel = "    // ScanMaster patch: a range made before the text changed is stale; selecting\n"
    for anchor in (anchor_inc, anchor_sel):
        if text.count(anchor) != 1:
            raise RuntimeError(f"Source mismatch: expected exactly one occurrence of {anchor[:90]!r}")
    text = text.replace(anchor_inc, anchor_inc + "#include <QtCore/QElapsedTimer>\n#include <QtCore/QPointer>\n#include <QtGui/QTextDocument>\n"
                        + SMQH_RECENT_EDIT_HELPER, 1)
    text = text.replace(anchor_sel, "    if (smqhRecentlyEdited(accessible))\n        return S_OK;\n" + anchor_sel, 1)
    path.write_text(text, encoding="utf-8")


def patch_scroll_into_view(source: Path) -> None:
    """ScrollIntoView must scroll, not move the caret."""
    path = source / "src/plugins/platforms/windows/uiautomation/qwindowsuiatextrangeprovider.cpp"
    text = path.read_text(encoding="utf-8")
    if "smqhScroll" in text:
        return
    old = "    textInterface->scrollToSubstring(m_startOffset, m_endOffset);\n    return S_OK;\n"
    if text.count(old) != 1:
        raise RuntimeError(f"Source mismatch: expected exactly one occurrence of {old[:90]!r}")
    text = text.replace(old, SMQH_SCROLL + old, 1)
    if "#include <QtWidgets/QScrollBar>" not in text:
        text = text.replace('#include "scanmaster_table_p.h"\n', '#include "scanmaster_table_p.h"\n#include <QtWidgets/QScrollBar>\n', 1)
    path.write_text(text, encoding="utf-8")


def patch_paragraph_unit(source: Path) -> None:
    """Make TextUnit_Paragraph end at a line break (stock Qt: the whole text)."""
    path = source / "src/plugins/platforms/windows/uiautomation/qwindowsuiautils.cpp"
    text = path.read_text(encoding="utf-8")
    if "smqhParagraph" in text:
        return
    nl = "\\n"  # the two characters backslash-n, as written in the C++ source
    old = "            || ((unit == TextUnit_Line) && (ch.toLatin1() == '" + nl + "'));\n"
    if text.count(old) != 1:
        raise RuntimeError(f"Source mismatch: expected exactly one occurrence of {old[:90]!r}")
    new = ("            || ((unit == TextUnit_Line) && (ch.toLatin1() == '" + nl + "'))\n"
           "            // ScanMaster patch (smqhParagraph): a paragraph ends at a line break\n"
           "            // or a table cell/frame marker, not at the end of the document.\n"
           "            || ((unit == TextUnit_Paragraph) && (ch == QChar(u'" + nl + "') || ch.unicode() == 0xFDD0 || ch.unicode() == 0xFDD1));\n")
    path.write_text(text.replace(old, new, 1), encoding="utf-8")


def patch_stale_select(source: Path) -> None:
    """Ignore Select() on a range made before the text last changed.

    Narrator keeps the range it made for an empty document and selects it
    after the first typed letter, throwing the caret back to the start, so
    the rest of the line is typed before that letter."""
    base = source / "src/plugins/platforms/windows/uiautomation"
    header = base / "qwindowsuiatextrangeprovider.h"
    cpp = base / "qwindowsuiatextrangeprovider.cpp"
    h = header.read_text(encoding="utf-8")
    c = cpp.read_text(encoding="utf-8")
    if "m_smqhLength" in h:
        return
    old_h = "    int m_endOffset;\n"
    old_ctor = "    m_endOffset(endOffset)\n{\n"
    old_sel = "    // unselects all and adds a new selection\n    unselect();\n"
    for text, old in ((h, old_h), (c, old_ctor), (c, old_sel)):
        if text.count(old) != 1:
            raise RuntimeError(f"Source mismatch: expected exactly one occurrence of {old[:90]!r}")
    h = h.replace(old_h, old_h + "    int m_smqhLength = -1; // text length when this range was made\n", 1)
    c = c.replace(old_ctor, old_ctor +
        "    if (QAccessibleInterface *smqhAccessible = accessibleInterface()) {\n"
        "        if (QAccessibleTextInterface *smqhText = smqhAccessible->textInterface())\n"
        "            m_smqhLength = smqhText->characterCount();\n"
        "    }\n", 1)
    c = c.replace(old_sel,
        "    // ScanMaster patch: a range made before the text changed is stale; selecting\n"
        "    // it would move the caret back to where the text used to end.\n"
        "    if (m_smqhLength >= 0 && textInterface->characterCount() != m_smqhLength)\n"
        "        return S_OK;\n" + old_sel, 1)
    nl = "\n"
    old_clone = ("    *pRetVal = makeComObject<QWindowsUiaTextRangeProvider>(id(), m_startOffset, m_endOffset).Detach();" + nl
                 + "    return S_OK;" + nl + "}" + nl + nl + "// Two ranges")
    if c.count(old_clone) != 1:
        raise RuntimeError("Source mismatch: Clone")
    c = c.replace(old_clone,
        "    auto smqhClone = makeComObject<QWindowsUiaTextRangeProvider>(id(), m_startOffset, m_endOffset);" + nl
        + "    smqhClone->m_smqhLength = m_smqhLength; // a copy of a stale range is stale" + nl
        + "    *pRetVal = smqhClone.Detach();" + nl
        + "    return S_OK;" + nl + "}" + nl + nl + "// Two ranges", 1)
    header.write_text(h, encoding="utf-8")
    cpp.write_text(c, encoding="utf-8")


def patch_main_provider(source: Path) -> None:
    """Report an editable-text top-level widget as an edit, not a window."""
    path = source / MAIN_PROVIDER_RELATIVE
    text = path.read_text(encoding="utf-8")
    old = "    bool topLevelWindow = accessible->parent() && (accessible->parent()->role() == QAccessible::Application);\n"
    marker = "smqhWindowControl"
    if marker in text:
        return
    if text.count(old) != 1:
        raise RuntimeError(f"Source mismatch: expected exactly one occurrence of {old[:90]!r}")
    new = old + (
        "    // ScanMaster patch: the editor is a top-level widget hosted in the\n"
        "    // frame; it is an edit, not a window (Narrator and JAWS go by the\n"
        "    // control type). The property smqhWindowControl restores the old answer.\n"
        "    if (topLevelWindow && accessible->role() == QAccessible::EditableText) {\n"
        "        const QObject *smqhObject = accessible->object();\n"
        "        if (!smqhObject || !smqhObject->property(\"smqhWindowControl\").toBool())\n"
        "            topLevelWindow = false;\n"
        "    }\n"
    )
    text = text.replace(old, new, 1)
    path.write_text(text, encoding="utf-8")


def patch_uia_trace(source: Path) -> None:
    """Optional trace of every UI Automation text call and accessibility event (scanmaster_uialog_p.h).

    Silent unless SCANMASTER_UIA_LOG names a file. Used to find out what a screen reader asks."""
    import re
    base = source / "src/plugins/platforms/windows/uiautomation"
    shutil.copyfile(Path(__file__).with_name("scanmaster_uialog_p.h"), base / "scanmaster_uialog_p.h")

    def edit(name: str, fn) -> None:
        path = base / name
        text = path.read_text(encoding="utf-8")
        if "scanmaster_uialog_p.h" in text:
            return
        path.write_text(fn(text), encoding="utf-8")

    def once(text: str, old: str, new: str) -> str:
        if text.count(old) != 1:
            raise RuntimeError(f"Source mismatch: expected exactly one occurrence of {old[:90]!r}")
        return text.replace(old, new, 1)

    # --- the text range provider
    traces = {
        "ExpandToEnclosingUnit": r'''ScanMasterUiaLog::Scope smqhTrace("ExpandToEnclosingUnit", QStringLiteral("unit=%1").arg(int(unit)), &m_startOffset, &m_endOffset);''',
        "GetText": r'''ScanMasterUiaLog::Scope smqhTrace("GetText", QStringLiteral("max=%1").arg(maxLength), &m_startOffset, &m_endOffset, pRetVal);''',
        "Move": r'''ScanMasterUiaLog::Scope smqhTrace("Move", QStringLiteral("unit=%1 count=%2").arg(int(unit)).arg(count), &m_startOffset, &m_endOffset, nullptr, pRetVal);''',
        "MoveEndpointByUnit": r'''ScanMasterUiaLog::Scope smqhTrace("MoveEndpointByUnit", QStringLiteral("endpoint=%1 unit=%2 count=%3").arg(int(endpoint)).arg(int(unit)).arg(count), &m_startOffset, &m_endOffset, nullptr, pRetVal);''',
        "MoveEndpointByRange": r'''ScanMasterUiaLog::Scope smqhTrace("MoveEndpointByRange", QStringLiteral("endpoint=%1 targetEndpoint=%2").arg(int(endpoint)).arg(int(targetEndpoint)), &m_startOffset, &m_endOffset);''',
        "CompareEndpoints": r'''ScanMasterUiaLog::Scope smqhTrace("CompareEndpoints", QStringLiteral("endpoint=%1 targetEndpoint=%2").arg(int(endpoint)).arg(int(targetEndpoint)), &m_startOffset, &m_endOffset, nullptr, pRetVal);''',
        "Select": r'''ScanMasterUiaLog::Scope smqhTrace("Select", QString(), &m_startOffset, &m_endOffset);''',
        "ScrollIntoView": r'''ScanMasterUiaLog::Scope smqhTrace("ScrollIntoView", QStringLiteral("alignToTop=%1").arg(int(alignToTop)), &m_startOffset, &m_endOffset);''',
    }

    def range_provider(text: str) -> str:
        text = once(text, '#include "scanmaster_formatting_p.h"\n',
                    '#include "scanmaster_formatting_p.h"\n#include "scanmaster_uialog_p.h"\n')
        for name, trace in traces.items():
            pattern = re.compile(r"(HRESULT (?:STDMETHODCALLTYPE )?QWindowsUiaTextRangeProvider::" + name +
                                 r"\([^)]*\)\s*\{\n)")
            matches = pattern.findall(text)
            if len(matches) != 1:
                raise RuntimeError(f"Source mismatch: {name} found {len(matches)} times")
            text = pattern.sub(lambda m: m.group(1) + "    " + trace + "\n", text, count=1)
        return text

    edit("qwindowsuiatextrangeprovider.cpp", range_provider)

    # --- the text provider: selection, caret and document ranges
    def text_provider(text: str) -> str:
        text = once(text, '#include "scanmaster_table_p.h"\n', '#include "scanmaster_table_p.h"\n#include "scanmaster_uialog_p.h"\n')
        text = once(text, "                textInterface->selection((int)i, &startOffset, &endOffset);\n",
                    "                textInterface->selection((int)i, &startOffset, &endOffset);\n"
                    "                ScanMasterUiaLog::line(QStringLiteral(\"GetSelection selection %1: [%2,%3)\").arg(i).arg(startOffset).arg(endOffset));\n")
        marker = "            int cursorPosition = textInterface->cursorPosition();\n"
        first = text.index(marker)
        text = (text[:first] + marker +
                "            ScanMasterUiaLog::line(QStringLiteral(\"GetSelection no selection, caret at %1 of %2\").arg(cursorPosition).arg(textInterface->characterCount()));\n" +
                text[first + len(marker):])
        marker2 = "    *isActive = accessible->state().focused;\n\n    int cursorPosition = textInterface->cursorPosition();\n"
        text = once(text, marker2, marker2 +
                    "    ScanMasterUiaLog::line(QStringLiteral(\"GetCaretRange caret at %1 of %2 active=%3\").arg(cursorPosition).arg(textInterface->characterCount()).arg(int(*isActive)));\n")
        for name in ("get_DocumentRange", "GetVisibleRanges"):
            pattern = re.compile(r"(HRESULT STDMETHODCALLTYPE QWindowsUiaTextProvider::" + name + r"\([^)]*\)\s*\{\n)")
            if len(pattern.findall(text)) != 1:
                raise RuntimeError(f"Source mismatch: {name}")
            text = pattern.sub(lambda m: m.group(1) + "    ScanMasterUiaLog::line(QStringLiteral(\"" + name + "\"));\n", text, count=1)
        return text

    edit("qwindowsuiatextprovider.cpp", text_provider)

    # --- every accessibility event the editor raises
    def accessibility(text: str) -> str:
        text = once(text, '#include "qwindowsuiaaccessibility.h"\n', '#include "qwindowsuiaaccessibility.h"\n#include "scanmaster_uialog_p.h"\n')
        return once(text, "    if (!event)\n        return;\n\n    // Always handle system sound events\n",
                    "    if (!event)\n        return;\n\n"
                    "    ScanMasterUiaLog::line(QStringLiteral(\"event type=0x%1 uiaActive=%2\").arg(int(event->type()), 0, 16).arg(int(m_accessibleActive)));\n\n"
                    "    // Always handle system sound events\n")

    edit("qwindowsuiaaccessibility.cpp", accessibility)


def patch(source: Path) -> None:
    target = source / TARGET_RELATIVE
    text = target.read_text(encoding="utf-8")

    if '#include "scanmaster_formatting_p.h"' in text:
        raise RuntimeError("Already patched with ScanMaster's additions")
    if '#include "bookmaster_formatting_p.h"' not in text:
        raise RuntimeError(
            "BookMaster's patch must be applied first (run patch_qt.py from "
            "d:/projects/bookmaster/native/qt_uia/)."
        )

    def replace_once(old: str, new: str) -> None:
        nonlocal text
        if text.count(old) != 1:
            raise RuntimeError(
                f"Source mismatch: expected exactly one occurrence of {old[:90]!r}")
        text = text.replace(old, new, 1)

    # Include our helper header right after BookMaster's.
    replace_once(
        '#include "bookmaster_formatting_p.h"',
        '#include "bookmaster_formatting_p.h"\n'
        '#include "scanmaster_formatting_p.h"',
    )

    # In the GetAttributeValue default branch, delegate to ScanMaster's
    # rangeAttribute FIRST (so heading/style overrides win); it falls
    # back to BookMaster's implementation for attributes it doesn't
    # know about, which in turn falls back to Qt's builtins.
    replace_once(
        "    default:\n"
        "        return BookMasterUia::rangeAttribute(textInterface, m_startOffset, m_endOffset,\n"
        "                                            attributeId, pRetVal);\n"
        "    }\n",
        "    default: {\n"
        "        HRESULT hr = ScanMasterUia::rangeAttribute(\n"
        "            accessible, m_startOffset, m_endOffset, attributeId, pRetVal);\n"
        "        if (hr != E_NOTIMPL) return hr;\n"
        "        return BookMasterUia::rangeAttribute(textInterface,\n"
        "            m_startOffset, m_endOffset, attributeId, pRetVal);\n"
        "    }\n"
        "    }\n",
    )

    # In GetText, convert bare \n to \r (carriage return) before
    # returning the BSTR to UIA. NVDA reads via UIA's TextPattern and
    # expects the RichEdit convention (single \r as paragraph
    # separator); \n alone made NVDA repeat the current line, \r\n
    # made NVDA announce "blank" between paragraphs and repeat the
    # line you left on Enter. \r matches what a RichEdit control
    # returns and is what NVDA's edit-mode navigation follows.
    replace_once(
        "    if ((maxLength > -1) && (rangeText.size() > maxLength))\n"
        "        rangeText.truncate(maxLength);\n"
        "    *pRetVal = QBStr(rangeText).release();\n",
        "    if ((maxLength > -1) && (rangeText.size() > maxLength))\n"
        "        rangeText.truncate(maxLength);\n"
        "    // ScanMaster patch: normalise LF to CR for NVDA.\n"
        "    rangeText.replace(QChar(u'\\n'), QChar(u'\\r'));\n"
        "    // ScanMaster patch: a table's cell and frame markers read as line breaks.\n"
        "    rangeText.replace(QChar(0xFDD0), QChar(u'\\r'));\n"
        "    rangeText.replace(QChar(0xFDD1), QChar(u'\\r'));\n"
        "    // ScanMaster patch: say \"graphic\" (and the alt text) for each\n"
        "    // image instead of its U+FFFC placeholder.\n"
        "    rangeText = ScanMasterUia::labelEmbeddedObjects(accessible, m_startOffset, rangeText);\n"
        "    *pRetVal = QBStr(rangeText).release();\n",
    )

    # In ExpandToEnclosingUnit for TextUnit_Line, fix the blank-line
    # case. Qt's original backward-walk looks for a non-separator
    # character before recording m_startOffset. When the caret is on
    # an empty paragraph (text[m_startOffset]=='\n') or past the
    # last character (m_startOffset==len), that walk always lands
    # inside the PREVIOUS non-empty line - so NVDA's "expand to
    # current line, read text" query returns the previous line's
    # content, which is exactly the "repeats the line you just left"
    # behaviour the user reported.
    #
    # Fix: BEFORE the loop, detect an empty-line caret and set an
    # empty range at that position, then return. NVDA gets an empty
    # BSTR and announces the blank line correctly.
    replace_once(
        "    if (len < 1) {\n"
        "        m_startOffset = 0;\n"
        "        m_endOffset = 0;\n"
        "    } else {\n"
        "        if (unit == TextUnit_Character) {\n"
        "            m_startOffset = qBound(0, m_startOffset, len - 1);\n"
        "            m_endOffset = m_startOffset + 1;\n"
        "        } else {\n"
        "            QString text = textInterface->text(0, len);\n",
        "    if (len < 1) {\n"
        "        m_startOffset = 0;\n"
        "        m_endOffset = 0;\n"
        "    } else {\n"
        "        if (unit == TextUnit_Character) {\n"
        "            m_startOffset = qBound(0, m_startOffset, len - 1);\n"
        "            m_endOffset = m_startOffset + 1;\n"
        "        } else {\n"
        "            QString text = textInterface->text(0, len);\n"
        "            // ScanMaster patch (smqhBlankUnits): on an empty paragraph the\n"
        "            // word and paragraph units are that empty paragraph too (just its\n"
        "            // line break, or nothing at the end of the document). Stock Qt walks\n"
        "            // back into the PREVIOUS paragraph, so a reader asking for the\n"
        "            // paragraph or word at the caret (JAWS does, after Enter) was given\n"
        "            // the line it had just typed instead of \"blank\".\n"
        "            // SCANMASTER_OLD_BLANK_UNITS restores the stock answer.\n"
        "            if ((unit == TextUnit_Paragraph || unit == TextUnit_Word)\n"
        "                && !qEnvironmentVariableIsSet(\"SCANMASTER_OLD_BLANK_UNITS\")) {\n"
        "                const int cur = qBound(0, m_startOffset, len);\n"
        "                const bool atEnd = cur >= len;\n"
        "                auto isSep = [](QChar ch) { return ch == QChar(u'\\n') || ch.unicode() == 0xFDD0 || ch.unicode() == 0xFDD1; };\n"
        "                const bool onSep = !atEnd && isSep(text[cur]);\n"
        "                const bool startsPara = cur == 0 || isSep(text[cur - 1]);\n"
        "                if ((atEnd || onSep) && startsPara) {\n"
        "                    m_startOffset = cur;\n"
        "                    m_endOffset = onSep ? cur + 1 : cur;\n"
        "                    return S_OK;\n"
        "                }\n"
        "            }\n"
        "            // ScanMaster patch: caret on an empty paragraph\n"
        "            // (or past end of document) is a blank line -\n"
        "            // don't let the backward-walk merge it into the\n"
        "            // previous non-empty line. Return an empty range\n"
        "            // at the caret so NVDA announces \"blank\".\n"
        "            if (unit == TextUnit_Line) {\n"
        "                const int cur = qBound(0, m_startOffset, len);\n"
        "                const bool atEnd = cur >= len;\n"
        "                // A table's cell and frame markers (U+FDD0, U+FDD1) separate\n"
        "                // lines too: an empty cell, or the stop after a table, is blank.\n"
        "                auto isSep = [](QChar ch) { return ch == QChar(u'\\n') || ch.unicode() == 0xFDD0 || ch.unicode() == 0xFDD1; };\n"
        "                const bool onSep = !atEnd && isSep(text[cur]);\n"
        "                // Blank only when the caret sits at the START of a\n"
        "                // paragraph (doc start or right after a separator).\n"
        "                // Caret at END of a non-empty last line (typing at\n"
        "                // the end of the document) is NOT blank.\n"
        "                const bool startsPara = cur == 0 || isSep(text[cur - 1]);\n"
        "                if ((atEnd || onSep) && startsPara) {\n"
        "                    m_startOffset = cur;\n"
        "                    m_endOffset = cur;\n"
        "                    return S_OK;\n"
        "                }\n"
        "                // ScanMaster patch: a \"line\" is a VISUAL (wrapped) line,\n"
        "                // not a whole paragraph. Stock Qt scans for '\\n', so a\n"
        "                // paragraph that wraps over several screen lines came back\n"
        "                // as one giant line and NVDA re-read the whole paragraph on\n"
        "                // every arrow-down. Ask the text interface for the visual\n"
        "                // line boundaries instead.\n"
        "                {\n"
        "                    int ls = -1, le = -1;\n"
        "                    textInterface->textAtOffset(qBound(0, m_startOffset, len - 1),\n"
        "                                                QAccessible::LineBoundary, &ls, &le);\n"
        "                    if (ls >= 0 && le > ls && le <= len) {\n"
        "                        // Keep the stock convention that a paragraph's last\n"
        "                        // line includes its trailing separator.\n"
        "                        if (le < len && text[le - 1] != QChar(u'\\n') && text[le] == QChar(u'\\n'))\n"
        "                            ++le;\n"
        "                        m_startOffset = ls;\n"
        "                        m_endOffset = le;\n"
        "                        return S_OK;\n"
        "                    }\n"
        "                }\n"
        "            }\n",
    )

    # A paragraph ends at its own line break (stock Qt runs on through every following one, so
    # the paragraph before a blank line came back as "text\r\r"). Only ExpandToEnclosingUnit:
    # MoveEndpointByUnit keeps stepping over runs of breaks.
    replace_once(
        "            for (int t = m_startOffset; t < len; ++t) {\n"
        "                if ((t == len - 1) || (isTextUnitSeparator(unit, text[t]) && ((unit == TextUnit_Word) || !isTextUnitSeparator(unit, text[t + 1])))) {\n",
        "            // ScanMaster patch (smqhBlankUnits): a paragraph ends at its own line\n"
        "            // break; stock Qt ran on through every following one, so the paragraph\n"
        "            // before a blank line came back as \"text\\r\\r\" and a reader said \"blank\"\n"
        "            // along with it. (Move still steps over runs of breaks, as before.)\n"
        "            const bool endsAtFirstBreak = (unit == TextUnit_Word)\n"
        "                || (unit == TextUnit_Paragraph && !qEnvironmentVariableIsSet(\"SCANMASTER_OLD_BLANK_UNITS\"));\n"
        "            for (int t = m_startOffset; t < len; ++t) {\n"
        "                if ((t == len - 1) || (isTextUnitSeparator(unit, text[t]) && (endsAtFirstBreak || !isTextUnitSeparator(unit, text[t + 1])))) {\n",
    )

    # Character unit with the caret at/after end of document: stock Qt
    # clamps onto the last character so NVDA repeats it. Return an empty
    # range (NVDA reports blank / end of document, as RichEdit does).
    replace_once(
        "        if (unit == TextUnit_Character) {\n"
        "            m_startOffset = qBound(0, m_startOffset, len - 1);\n"
        "            m_endOffset = m_startOffset + 1;\n"
        "        } else {\n",
        "        if (unit == TextUnit_Character) {\n"
        "            // ScanMaster patch: caret at/after end of document has no\n"
        "            // character under it. Stock Qt clamps onto the last\n"
        "            // character, so NVDA repeats it; return an empty range so\n"
        "            // NVDA reports blank (end of document) like RichEdit.\n"
        "            if (m_startOffset >= len) {\n"
        "                m_startOffset = len;\n"
        "                m_endOffset = len;\n"
        "            } else {\n"
        "                m_startOffset = qBound(0, m_startOffset, len - 1);\n"
        "                m_endOffset = m_startOffset + 1;\n"
        "            }\n"
        "        } else {\n",
    )

    # Tables as a real grid (scanmaster_table_p.h): a range in a table
    # cell is enclosed by that cell (in its table), not by the edit, so
    # NVDA can say the row and column.
    replace_once(
        '#include "scanmaster_formatting_p.h"',
        '#include "scanmaster_formatting_p.h"\n'
        '#include "scanmaster_table_p.h"',
    )
    replace_once(
        "    QAccessibleInterface *accessible = accessibleInterface();\n"
        "    if (!accessible)\n"
        "        return UIA_E_ELEMENTNOTAVAILABLE;\n"
        "\n"
        "    *pRetVal = QWindowsUiaMainProvider::providerForAccessible(accessible).Detach();\n"
        "    return S_OK;\n",
        "    QAccessibleInterface *accessible = accessibleInterface();\n"
        "    if (!accessible)\n"
        "        return UIA_E_ELEMENTNOTAVAILABLE;\n"
        "\n"
        "    // ScanMaster patch: the table cell (or table) the range is in.\n"
        "    if (QAccessibleInterface *inTable = ScanMasterUia::enclosingTableElement(accessible, m_startOffset, m_endOffset))\n"
        "        accessible = inTable;\n"
        "    *pRetVal = QWindowsUiaMainProvider::providerForAccessible(accessible).Detach();\n"
        "    return S_OK;\n",
    )

    target.write_text(text, encoding="utf-8")

    for header in ("scanmaster_formatting_p.h", "scanmaster_table_p.h"):
        shutil.copyfile(Path(__file__).with_name(header), target.parent / header)

    # The text provider: RangeFromChild for a table cell (or table) gives
    # the range of its text - how NVDA's table commands move the caret.
    provider = source / TEXT_PROVIDER_RELATIVE
    ptext = provider.read_text(encoding="utf-8")
    def replace_provider(old: str, new: str) -> None:
        nonlocal ptext
        if ptext.count(old) != 1:
            raise RuntimeError(f"Source mismatch: expected exactly one occurrence of {old[:90]!r}")
        ptext = ptext.replace(old, new, 1)
    replace_provider(
        "#include <QtCore/private/qcomptr_p.h>\n",
        "#include <QtCore/private/qcomptr_p.h>\n"
        "#include \"qwindowsuiamainprovider.h\"\n"
        "#include \"qwindowsuiatextrangeprovider.h\"\n"
        "#include \"scanmaster_table_p.h\"\n",
    )
    replace_provider(
        "HRESULT STDMETHODCALLTYPE QWindowsUiaTextProvider::RangeFromChild(IRawElementProviderSimple * /*childElement*/,\n"
        "                                                                  ITextRangeProvider **pRetVal)\n"
        "{\n"
        "    qCDebug(lcQpaUiAutomation) << __FUNCTION__ << this;\n"
        "\n"
        "    if (!pRetVal)\n"
        "        return E_INVALIDARG;\n"
        "    *pRetVal = nullptr;\n"
        "    // No children supported.\n"
        "    return S_OK;\n",
        "HRESULT STDMETHODCALLTYPE QWindowsUiaTextProvider::RangeFromChild(IRawElementProviderSimple *childElement,\n"
        "                                                                  ITextRangeProvider **pRetVal)\n"
        "{\n"
        "    qCDebug(lcQpaUiAutomation) << __FUNCTION__ << this;\n"
        "\n"
        "    if (!pRetVal)\n"
        "        return E_INVALIDARG;\n"
        "    *pRetVal = nullptr;\n"
        "    // ScanMaster patch: a table cell's (or table's) text.\n"
        "    int start = 0, end = 0;\n"
        "    if (ScanMasterUia::rangeOfTableElement(accessibleInterface(), childElement, &start, &end))\n"
        "        *pRetVal = makeComObject<QWindowsUiaTextRangeProvider>(id(), start, end).Detach();\n"
        "    return S_OK;\n",
    )
    provider.write_text(ptext, encoding="utf-8")

    patch_main_provider(source)
    patch_paragraph_unit(source)
    patch_stale_select(source)
    patch_line_units(source)
    patch_scroll_into_view(source)
    patch_recent_edit(source)
    patch_uia_trace(source)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=Path,
                        help="root of a patched Qt 6.11.2 source tree "
                             "(BookMaster's patch already applied)")
    parser.add_argument("--main-provider-only", action="store_true",
                        help="apply only step 7 to a tree that already has the other patches")
    args = parser.parse_args()
    if args.main_provider_only:
        patch_main_provider(args.source)
        patch_paragraph_unit(args.source)
        patch_stale_select(args.source)
        patch_line_units(args.source)
        patch_scroll_into_view(args.source)
        patch_recent_edit(args.source)
        patch_uia_trace(args.source)
    else:
        patch(args.source)
