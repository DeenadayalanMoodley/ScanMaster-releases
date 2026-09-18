// Copyright (C) 2026 ScanMaster contributors
// SPDX-License-Identifier: LGPL-3.0-only
//
// Additive to BookMaster's `bookmaster_formatting_p.h`. Exposes:
//   * UIA_StyleNameAttributeId (40033) - the paragraph's named
//     style (e.g. "Heading 1", "Body Text"), computed from the
//     underlying QTextBlockFormat's headingLevel() and object
//     name property.
//
// Included by the patched qwindowsuiatextrangeprovider.cpp inside
// QT_BEGIN_NAMESPACE, after bookmaster_formatting_p.h.

#include <QAccessibleInterface>
#include <QFile>
#include <QObject>
#include <QTextBlock>
#include <QTextBlockFormat>
#include <QTextCursor>
#include <QTextDocument>
#include <QTextEdit>
#include <QTextStream>
#include <cstdlib>

namespace ScanMasterUia {

constexpr TEXTATTRIBUTEID UIA_StyleNameAttributeId_ = 40033;

// One-shot diagnostic: dumps Qt's IA2 attribute string plus any
// style/heading info we extract for offset 0 the first time our
// range provider is queried. Consumed by developer inspection at
// %TEMP%/smqh_qt_attrs.log; harmless in production.
inline void diagAttributesOnce(QAccessibleInterface *accessible)
{
    static bool logged = false;
    if (logged || !accessible) return;
    logged = true;
    QAccessibleTextInterface *text = accessible->textInterface();
    if (!text) return;
    const int len = text->characterCount();
    int s = 0, e = 0;
    const QString a0 = text->attributes(0, &s, &e);
    QString path = QString::fromWCharArray(_wgetenv(L"TEMP"));
    if (path.isEmpty()) path = QStringLiteral("C:/Windows/Temp");
    path += QStringLiteral("/smqh_qt_attrs.log");
    QFile f(path);
    if (f.open(QIODevice::Append | QIODevice::Text)) {
        QTextStream(&f) << "[qt_attrs] len=" << len << " a0=" << a0 << "\n";
    }
}

// Read the paragraph style name for `offset` from the underlying
// QTextDocument, if the accessible's object is a QTextEdit. Returns:
//   * "Heading N" (N in 1..6) when the block's headingLevel() is set
//   * The block's objectName() when non-empty
//   * The value of a "style-name" user property on the block if set
//   * An empty QString otherwise
inline QString styleNameFromDocument(QAccessibleInterface *accessible,
                                     int offset,
                                     int *runStart, int *runEnd)
{
    if (runStart) *runStart = 0;
    if (runEnd)   *runEnd   = 0;
    if (!accessible) return QString();
    QObject *obj = accessible->object();
    QTextEdit *edit = qobject_cast<QTextEdit *>(obj);
    if (!edit) return QString();
    QTextDocument *doc = edit->document();
    if (!doc) return QString();
    QTextCursor cursor(doc);
    cursor.setPosition(qMax(0, offset));
    QTextBlock block = cursor.block();
    if (!block.isValid()) return QString();
    if (runStart) *runStart = block.position();
    if (runEnd)   *runEnd   = block.position() + block.length();

    const QTextBlockFormat bf = block.blockFormat();
    const int level = bf.headingLevel();
    if (level >= 1 && level <= 6) {
        return QStringLiteral("Heading %1").arg(level);
    }
    // Check block-level properties for a stored style name.
    // ScanMaster's own document model will populate these when it
    // maps its Style/HeadingLevel domain model onto QTextBlockFormat.
    const QVariant styled = bf.property(QTextFormat::UserProperty);
    if (styled.isValid() && !styled.toString().isEmpty())
        return styled.toString();
    return QString();
}

// Attribute value across a range: report the style name if every
// block in [start, end) agrees, else the mixed-value sentinel. If
// neither the range nor any block has a style, report UIA's
// not-supported sentinel so NVDA moves on quietly.
inline HRESULT rangeAttribute(QAccessibleInterface *accessible, int start, int end,
                              TEXTATTRIBUTEID id, VARIANT *result)
{
    diagAttributesOnce(accessible);
    if (id != UIA_StyleNameAttributeId_) return E_NOTIMPL;
    if (!accessible || !result)          return E_INVALIDARG;

    QAccessibleTextInterface *text = accessible->textInterface();
    if (!text) return E_NOTIMPL;

    const int length = text->characterCount();
    start = qBound(0, start, length);
    end   = qBound(start, end, length);

    int runStart = 0, runEnd = 0;
    const QString first = styleNameFromDocument(accessible, start, &runStart, &runEnd);
    for (int offset = qMax(runEnd, start + 1); offset < end;) {
        int nextStart = 0, nextEnd = 0;
        const QString here = styleNameFromDocument(accessible, offset, &nextStart, &nextEnd);
        if (here != first) {
            IUnknown *u = nullptr;
            const HRESULT hr = UiaGetReservedMixedAttributeValue(&u);
            if (SUCCEEDED(hr)) { result->vt = VT_UNKNOWN; result->punkVal = u; }
            return hr;
        }
        if (nextEnd <= offset) break;
        offset = nextEnd;
    }

    if (first.isEmpty()) {
        IUnknown *u = nullptr;
        const HRESULT hr = UiaGetReservedNotSupportedValue(&u);
        if (SUCCEEDED(hr)) { result->vt = VT_UNKNOWN; result->punkVal = u; }
        return hr;
    }

    result->vt = VT_BSTR;
    result->bstrVal = SysAllocString(reinterpret_cast<const OLECHAR *>(first.utf16()));
    return result->bstrVal ? S_OK : E_OUTOFMEMORY;
}

} // namespace ScanMasterUia
