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
"""

import argparse
import shutil
from pathlib import Path


TARGET_RELATIVE = "src/plugins/platforms/windows/uiautomation/qwindowsuiatextrangeprovider.cpp"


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
        "            // ScanMaster patch: caret on an empty paragraph\n"
        "            // (or past end of document) is a blank line -\n"
        "            // don't let the backward-walk merge it into the\n"
        "            // previous non-empty line. Return an empty range\n"
        "            // at the caret so NVDA announces \"blank\".\n"
        "            if (unit == TextUnit_Line) {\n"
        "                const int cur = qBound(0, m_startOffset, len);\n"
        "                const bool atEnd = cur >= len;\n"
        "                const bool onSep = !atEnd && text[cur] == QChar(u'\\n');\n"
        "                // Blank only when the caret sits at the START of a\n"
        "                // paragraph (doc start or right after a separator).\n"
        "                // Caret at END of a non-empty last line (typing at\n"
        "                // the end of the document) is NOT blank.\n"
        "                const bool startsPara = cur == 0 || text[cur - 1] == QChar(u'\\n');\n"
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

    target.write_text(text, encoding="utf-8")

    header_dest = target.parent / "scanmaster_formatting_p.h"
    shutil.copyfile(
        Path(__file__).with_name("scanmaster_formatting_p.h"), header_dest)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=Path,
                        help="root of a patched Qt 6.11.2 source tree "
                             "(BookMaster's patch already applied)")
    patch(parser.parse_args().source)
