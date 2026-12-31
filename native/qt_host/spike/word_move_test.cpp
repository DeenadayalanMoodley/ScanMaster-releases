// Word movement across line endings: Ctrl+Right/Left go from the last word of a line straight to the first word of the
// next one, blank lines included. Uses only the old API, so it also runs against an older shim DLL.
#include "scanmaster_qt_host.h"
#include <QApplication>
#include <QKeyEvent>
#include <QTextCursor>
#include <QTextEdit>
#include <QTextDocument>
#include <cstdio>
#include <string>
#include <vector>

static QTextEdit* g_edit = nullptr;
static int g_failed = 0;
static void check(const char* name, bool ok, const std::string& d = std::string()) { std::printf("[%s] %s %s\n", ok ? "ok" : "FAIL", name, d.c_str()); if (!ok) ++g_failed; }
static void press(int key, Qt::KeyboardModifiers m = Qt::NoModifier, const QString& txt = QString())
{
    QKeyEvent down(QEvent::KeyPress, key, m, txt);
    QApplication::sendEvent(g_edit, &down);
    QKeyEvent up(QEvent::KeyRelease, key, m);
    QApplication::sendEvent(g_edit, &up);
    QApplication::processEvents();
}
static void typeText(const QString& s) { for (QChar c : s) { if (c == '\n') press(Qt::Key_Return, Qt::NoModifier, "\r"); else press(c.toUpper().unicode() < 128 ? int(c.toUpper().unicode()) : 0, Qt::NoModifier, QString(c)); } }
static std::string str(const std::vector<int>& v) { std::string s; for (int x : v) s += std::to_string(x) + ","; return s; }
static std::vector<int> walk(int key, Qt::KeyboardModifiers m, int from, int n, int anchorAt = -1)
{
    QTextCursor c = g_edit->textCursor();
    if (anchorAt >= 0) { c.setPosition(anchorAt); c.setPosition(from, QTextCursor::KeepAnchor); } else c.setPosition(from);
    g_edit->setTextCursor(c);
    std::vector<int> v{g_edit->textCursor().position()};
    for (int i = 0; i < n; ++i) { press(key, m); v.push_back(g_edit->textCursor().position()); }
    return v;
}

int main()
{
    auto* ed = smqh_editor_create(nullptr, -3000, 100, 400, 300);
    for (QWidget* w : QApplication::topLevelWidgets()) if (auto* e = qobject_cast<QTextEdit*>(w)) g_edit = e;
    if (!ed || !g_edit) { std::printf("[FAIL] no editor\n"); return 2; }
    g_edit->show();
    // "one two" / "three" / (blank) / "four five"
    typeText("one two\nthree\n\nfour five");
    QString t = g_edit->toPlainText();
    std::string hex; for (QChar c : t) { char b[8]; std::snprintf(b, sizeof b, "%02x ", c.unicode()); hex += b; }
    std::printf("text: %s\n", hex.c_str());
    const int end = g_edit->document()->characterCount() - 1;
    auto r = walk(Qt::Key_Right, Qt::ControlModifier, 0, 12);
    std::printf("Ctrl+Right: %s\n", str(r).c_str());
    auto l = walk(Qt::Key_Left, Qt::ControlModifier, end, 12);
    std::printf("Ctrl+Left: %s\n", str(l).c_str());
    // Where each word starts in the text
    std::vector<int> starts; for (int i = 0; i < t.size(); ++i) if (t[i].isLetterOrNumber() && (i == 0 || !t[i - 1].isLetterOrNumber())) starts.push_back(i);
    std::printf("word starts in the text: %s\n", str(starts).c_str());
    std::vector<int> want(starts); want.push_back(end);
    auto matches = [&](const std::vector<int>& v, std::vector<int> w) {
        for (size_t i = 0; i < v.size(); ++i) if (v[i] != (i < w.size() ? w[i] : w.back())) return false;
        return true; };
    check("Ctrl+Right goes word to word across line ends (blank line too)", matches(r, want), str(r));
    std::vector<int> back(want.rbegin(), want.rend());
    check("Ctrl+Left goes word to word backwards across line ends", matches(l, back), str(l));
    auto cs = walk(Qt::Key_Right, Qt::ControlModifier | Qt::ShiftModifier, 0, 12, 0);
    check("Ctrl+Shift+Right selects word to word", matches(cs, want), str(cs));
    auto cl = walk(Qt::Key_Left, Qt::ControlModifier | Qt::ShiftModifier, end, 12, end);
    check("Ctrl+Shift+Left selects word to word backwards", matches(cl, back), str(cl));
    // From the middle of a line's last word, and from a blank line.
    auto mid = walk(Qt::Key_Right, Qt::ControlModifier, 5, 1);
    check("Ctrl+Right from inside the last word of a line goes to the next line's first word", mid[1] == 8, str(mid));
    auto blank = walk(Qt::Key_Right, Qt::ControlModifier, 14, 1);
    check("Ctrl+Right from a blank line goes to the next word", blank[1] == 15, str(blank));
    auto blankl = walk(Qt::Key_Left, Qt::ControlModifier, 14, 1);
    check("Ctrl+Left from a blank line goes to the start of the word before", blankl[1] == 8, str(blankl));
    std::printf("%d failed\n", g_failed);
    return g_failed ? 1 : 0;
}
