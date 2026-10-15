// ScanMaster: an optional trace of what screen readers ask the editor.
//
// Nothing is written unless the environment variable SCANMASTER_UIA_LOG names a file; then every
// UI Automation text call (selection, caret and document ranges; expand, move, compare, get text)
// and every accessibility event the editor raises is appended to it, one line each:
//   <ms> t<thread> <call> <arguments> [before..] -> [after..] text="..."
// It exists to find out what a screen reader (JAWS, Narrator, NVDA) actually calls.
#pragma once

#include <QtCore/QByteArray>
#include <QtCore/QString>
#include <cstdio>
#include <windows.h>

namespace ScanMasterUiaLog {

inline FILE *file()
{
    static FILE *f = [] {
        const QByteArray path = qgetenv("SCANMASTER_UIA_LOG");
        return path.isEmpty() ? nullptr : fopen(path.constData(), "ab");
    }();
    return f;
}

inline QString visible(QString s)
{
    s.replace(QChar(u'\r'), QStringLiteral("\\r"));
    s.replace(QChar(u'\n'), QStringLiteral("\\n"));
    s.replace(QChar(u'\t'), QStringLiteral("\\t"));
    s.replace(QChar(0x2029), QStringLiteral("\\P"));
    if (s.size() > 160)
        s = s.left(160) + QStringLiteral("...");
    return s;
}

inline void line(const QString &text)
{
    FILE *f = file();
    if (!f)
        return;
    fprintf(f, "%llu t%lu %s\n", static_cast<unsigned long long>(GetTickCount64()), static_cast<unsigned long>(GetCurrentThreadId()),
            text.toUtf8().constData());
    fflush(f);
}

// Logs a call when it returns, with the range's offsets before and after, the number moved (Move),
// and the text handed back (GetText).
class Scope
{
public:
    Scope(const char *name, const QString &args, const int *start = nullptr, const int *end = nullptr,
          BSTR *text = nullptr, const int *moved = nullptr)
        : m_name(name), m_args(args), m_start(start), m_end(end), m_text(text), m_moved(moved)
    {
        if (m_start && m_end) {
            m_s0 = *m_start;
            m_e0 = *m_end;
        }
    }
    ~Scope()
    {
        if (!file())
            return;
        QString out = QString::fromLatin1(m_name) + QLatin1Char(' ') + m_args;
        if (m_start && m_end)
            out += QStringLiteral(" [%1,%2)->[%3,%4)").arg(m_s0).arg(m_e0).arg(*m_start).arg(*m_end);
        if (m_moved)
            out += QStringLiteral(" moved=%1").arg(*m_moved);
        if (m_text)
            out += QStringLiteral(" text=\"%1\"").arg(*m_text ? visible(QString::fromWCharArray(*m_text, static_cast<int>(SysStringLen(*m_text)))) : QString());
        line(out);
    }

private:
    const char *m_name;
    QString m_args;
    const int *m_start;
    const int *m_end;
    BSTR *m_text;
    const int *m_moved;
    int m_s0 = 0;
    int m_e0 = 0;
};

} // namespace ScanMasterUiaLog
