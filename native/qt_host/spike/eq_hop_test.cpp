// Caret movement over typeset equations (the trial): every way of moving must pass over an equation and carry on,
// never stop inside its readable text and never go round in circles. Drives the real shim with real key events
// (modifiers included). Run from a folder holding the staged runtime (the trial's app folder).
#include "scanmaster_qt_host.h"
#include <QApplication>
#include <QKeyEvent>
#include <QTextBlock>
#include <QTextCursor>
#include <QTextEdit>
#include <cstdio>`n#include <cstring>
#include <string>
#include <vector>

static smqh_editor_t* g_ed = nullptr;
static QTextEdit* g_edit = nullptr;
static int g_failed = 0;

static void check(const char* name, bool ok, const std::string& detail = std::string())
{
    std::printf("[%s] %s %s\n", ok ? "ok" : "FAIL", name, detail.c_str());
    if (!ok) ++g_failed;
}

static void press(int key, Qt::KeyboardModifiers m = Qt::NoModifier)
{
    QKeyEvent down(QEvent::KeyPress, key, m);
    QApplication::sendEvent(g_edit, &down);
    QKeyEvent up(QEvent::KeyRelease, key, m);
    QApplication::sendEvent(g_edit, &up);
    QApplication::processEvents();
}

static int pos() { return g_edit->textCursor().position(); }
static int anchor() { return g_edit->textCursor().anchor(); }

static std::vector<std::pair<int, int>> ranges()
{
    wchar_t buf[4096];
    int n = smqh_editor_get_math_ranges(g_ed, buf, 4096);
    std::vector<std::pair<int, int>> out;
    if (n <= 0) return out;
    std::wstring s(buf, n);
    size_t i = 0;
    while (i < s.size()) {
        size_t tab = s.find(L'\t', i), nl = s.find(L'\n', i);
        if (tab == std::wstring::npos || nl == std::wstring::npos) break;
        out.push_back({std::stoi(s.substr(i, tab - i)), std::stoi(s.substr(tab + 1, nl - tab - 1))});
        i = nl + 1;
    }
    return out;
}

static bool inside(int p)
{
    for (auto& r : ranges()) if (p > r.first && p < r.second) return true;
    return false;
}

static const char* kSvg = "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"10pt\" height=\"10pt\" viewBox=\"0 0 10 10\"><g fill=\"#000\"><rect x=\"0\" y=\"0\" width=\"5\" height=\"5\"/></g></svg>";

static void math(const std::wstring& ml, const std::wstring& text)
{
    smqh_editor_insert_math(g_ed, ml.c_str(), text.c_str());
}
static void text(const QString& t) { g_edit->textCursor().insertText(t); }
static void block() { g_edit->textCursor().insertBlock(); }

static void fresh(bool pictures)
{
    g_edit->clear();
    g_edit->moveCursor(QTextCursor::Start);
}
static void pictures()
{
    smqh_editor_set_equation_picture(g_ed, L"<math>A</math>", std::wstring(kSvg, kSvg + strlen(kSvg)).c_str());
    smqh_editor_set_equation_picture(g_ed, L"<math>B</math>", std::wstring(kSvg, kSvg + strlen(kSvg)).c_str());
}
static void toStart() { g_edit->moveCursor(QTextCursor::Start); press(Qt::Key_Home, Qt::ControlModifier); }
static void toEnd() { press(Qt::Key_End, Qt::ControlModifier); }

// Presses `key` up to `limit` times; true when the caret reached `goal` (-1: stopped moving at the document end/start),
// never stopped inside an equation, and every press went somewhere new (or was already at the goal).
static bool travel(const char* name, int key, Qt::KeyboardModifiers m, int goal, int limit = 80, bool selecting = false)
{
    int prev = pos();
    std::string trail = std::to_string(prev);
    for (int i = 0; i < limit; ++i) {
        press(key, m);
        int p = pos();
        trail += "," + std::to_string(p);
        if (inside(p)) { check(name, false, "stopped inside an equation: " + trail); return false; }
        if (selecting && inside(anchor())) { check(name, false, "anchor inside: " + trail); return false; }
        if (p == goal) { check(name, true); return true; }
        if (p == prev) { check(name, goal == -1, "stuck at " + trail); return goal == -1; }
        prev = p;
    }
    check(name, false, "never arrived (going round?): " + trail);
    return false;
}

int main(int argc, char** argv)
{
    (void)argc; (void)argv;
    g_ed = smqh_editor_create(nullptr, -3000, 100, 300, 220);
    for (QWidget* w : QApplication::topLevelWidgets()) if (auto* e = qobject_cast<QTextEdit*>(w)) g_edit = e;
    if (!g_ed || !g_edit) { std::printf("[FAIL] no editor\n"); return 2; }
    g_edit->resize(300, 220);
    g_edit->show();

    const std::wstring A = L"<math>A</math>", B = L"<math>B</math>";
    // --- one paragraph with an equation in the middle -------------------------------------------------------------
    auto middle = [&]() {
        fresh(true);
        text("Alpha beta "); math(A, L"x = y + z"); text(" gamma delta");
    };
    for (int withPictures = 0; withPictures <= 1; ++withPictures) {
        const char* tag = withPictures ? "with pictures" : "without pictures";
        std::string t = tag;
        middle(); if (withPictures) pictures();
        int s = 11, e = 20;
        toStart();
        if (withPictures) {
            travel((t + ": Ctrl+Right to the end").c_str(), Qt::Key_Right, Qt::ControlModifier, g_edit->document()->characterCount() - 1);
            toEnd();
            travel((t + ": Ctrl+Left to the start").c_str(), Qt::Key_Left, Qt::ControlModifier, 0);
            toStart();
            travel((t + ": Ctrl+Shift+Right to the end").c_str(), Qt::Key_Right, Qt::ControlModifier | Qt::ShiftModifier, g_edit->document()->characterCount() - 1, 80, true);
            toEnd();
            travel((t + ": Ctrl+Shift+Left to the start").c_str(), Qt::Key_Left, Qt::ControlModifier | Qt::ShiftModifier, 0, 80, true);
            toStart();
            travel((t + ": Right to the end").c_str(), Qt::Key_Right, Qt::NoModifier, g_edit->document()->characterCount() - 1, 80);
            toEnd();
            travel((t + ": Left to the start").c_str(), Qt::Key_Left, Qt::NoModifier, 0, 80);
            // One Right from just before the equation passes over it whole.
            g_edit->moveCursor(QTextCursor::Start);
            { QTextCursor c = g_edit->textCursor(); c.setPosition(s); g_edit->setTextCursor(c); }
            press(Qt::Key_Right);
            check("one Right from the start of the equation goes to its end", pos() == e, std::to_string(pos()));
            press(Qt::Key_Left);
            check("one Left from its end goes to its start", pos() == s, std::to_string(pos()));
        } else {
            // Without pictures nothing is changed: the caret walks through the readable text one character at a time.
            { QTextCursor c = g_edit->textCursor(); c.setPosition(s); g_edit->setTextCursor(c); }
            press(Qt::Key_Right);
            check("without pictures Right goes one character", pos() == s + 1, std::to_string(pos()));
        }
    }
    // --- equation at the start and at the end of a paragraph / the document ----------------------------------------
    fresh(true); math(A, L"a + b"); text(" after"); block(); text("before "); math(B, L"c + d"); pictures();
    toStart();
    travel("equation at document start: Ctrl+Right to the end", Qt::Key_Right, Qt::ControlModifier, g_edit->document()->characterCount() - 1);
    toEnd();
    travel("equation at document end: Ctrl+Left to the start", Qt::Key_Left, Qt::ControlModifier, 0);
    toStart();
    travel("equation at document start/end: Right to the end", Qt::Key_Right, Qt::NoModifier, g_edit->document()->characterCount() - 1);
    toEnd();
    travel("equation at document start/end: Left to the start", Qt::Key_Left, Qt::NoModifier, 0);
    toStart(); press(Qt::Key_End);
    check("End on a line that starts with an equation goes to the line end", !inside(pos()) && pos() == 11, std::to_string(pos()));
    press(Qt::Key_Home);
    check("Home on that line goes to its start", pos() == 0, std::to_string(pos()));
    toEnd(); press(Qt::Key_Home);
    check("Home on a line that ends with an equation goes to its start", pos() == 12, std::to_string(pos()));
    press(Qt::Key_End);
    check("End on it goes to the document end", pos() == g_edit->document()->characterCount() - 1 && !inside(pos()), std::to_string(pos()));
    // --- two equations side by side ---------------------------------------------------------------------------------
    fresh(true); text("go "); math(A, L"p + q"); math(B, L"r + s"); text(" end"); pictures();
    toStart();
    travel("two adjacent equations: Ctrl+Right to the end", Qt::Key_Right, Qt::ControlModifier, g_edit->document()->characterCount() - 1);
    toEnd();
    travel("two adjacent equations: Ctrl+Left to the start", Qt::Key_Left, Qt::ControlModifier, 0);
    toStart();
    travel("two adjacent equations: Right to the end", Qt::Key_Right, Qt::NoModifier, g_edit->document()->characterCount() - 1);
    { QTextCursor c = g_edit->textCursor(); c.setPosition(3); g_edit->setTextCursor(c); }
    press(Qt::Key_Right); int first = pos();
    press(Qt::Key_Right); int second = pos();
    check("two adjacent equations: one Right each", first == 8 && second == 13, std::to_string(first) + "," + std::to_string(second));
    // --- many wrapped paragraphs: Up/Down, Page keys ----------------------------------------------------------------
    fresh(true);
    for (int i = 0; i < 30; ++i) {
        text("Line number words and more words before "); math(i % 2 ? A : B, L"x = y + z = w + v"); text(" and a tail of text after it that wraps");
        if (i < 29) block();
    }
    pictures();
    toStart();
    travel("Down to the end", Qt::Key_Down, Qt::NoModifier, -1, 400);
    check("Down ended at the document end", pos() >= g_edit->document()->characterCount() - 60, std::to_string(pos()));
    travel("Up to the start", Qt::Key_Up, Qt::NoModifier, -1, 400);
    check("Up ended near the document start", pos() < 60, std::to_string(pos()));
    toStart();
    travel("PageDown to the end", Qt::Key_PageDown, Qt::NoModifier, -1, 200);
    check("PageDown ended near the document end", pos() >= g_edit->document()->characterCount() - 120, std::to_string(pos()));
    travel("PageUp to the start", Qt::Key_PageUp, Qt::NoModifier, -1, 200);
    check("PageUp ended near the document start", pos() < 120, std::to_string(pos()));
    toStart();
    travel("Ctrl+Right through many paragraphs", Qt::Key_Right, Qt::ControlModifier, g_edit->document()->characterCount() - 1, 800);
    toEnd();
    travel("Ctrl+Left through many paragraphs", Qt::Key_Left, Qt::ControlModifier, 0, 800);
    toStart();
    travel("Ctrl+Shift+Down", Qt::Key_Down, Qt::ControlModifier | Qt::ShiftModifier, -1, 200, true);
    std::printf("%d failed\n", g_failed);
    return g_failed ? 1 : 0;
}
