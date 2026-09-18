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
