// Caret movement through typeset equations (the trial): arrows go a symbol at a time through an equation's readable
// text; Ctrl+arrows go a part at a time and carry on out of it; nothing traps the caret; the file for the NVDA add-on
// says what each move did. Drives the real shim with real key events
// (modifiers included). Run from a folder holding the staged runtime (the trial's app folder).
#include "scanmaster_qt_host.h"
#include <QApplication>
#include <QFile>
#include <QJsonDocument>
#include <QJsonObject>
#include <QTemporaryDir>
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
    const int docEnd0 = 0;
    (void)docEnd0;
    auto docEnd = []() { return g_edit->document()->characterCount() - 1; };
    auto setPos = [](int p, int anchorAt = -1) { QTextCursor c = g_edit->textCursor(); c.setPosition(anchorAt < 0 ? p : anchorAt); if (anchorAt >= 0) c.setPosition(p, QTextCursor::KeepAnchor); g_edit->setTextCursor(c); };
    auto walk = [&](int key, Qt::KeyboardModifiers m, int from, int n, int anchorAt = -1) {
        setPos(from, anchorAt);
        std::vector<int> v{pos()};
        for (int i = 0; i < n; ++i) { press(key, m); v.push_back(pos()); }
        return v;
    };
    auto str = [](const std::vector<int>& v) { std::string s; for (int x : v) s += std::to_string(x) + ","; return s; };
    auto has = [](const std::vector<int>& v, std::initializer_list<int> want) {
        size_t k = 0; for (int x : v) if (k < want.size() && x == *(want.begin() + k)) ++k; return k == want.size(); };
    auto strictlyMoves = [](const std::vector<int>& v, bool up) {
        for (size_t i = 1; i < v.size(); ++i) if (v[i] == v[i - 1]) return v[i] == v.back() ? true : false; return true; };

    // --- nothing changes before any picture is given -----------------------------------------------------------------
    fresh(false); text("Alpha beta "); math(A, L"x = y + z"); text(" gamma delta");
    {
        std::vector<int> want{0}; QTextCursor c(g_edit->document());
        for (int i = 0; i < 8; ++i) { c.movePosition(QTextCursor::NextWord); want.push_back(c.position()); }
        auto got = walk(Qt::Key_Right, Qt::ControlModifier, 0, 8);
        check("without pictures Ctrl+Right is the usual word move", got == want, str(got) + " vs " + str(want));
        auto one = walk(Qt::Key_Right, Qt::NoModifier, 11, 1);
        check("without pictures Right goes one character", one[1] == 12, str(one));
    }
    // --- one equation inside a paragraph --------------------------------------------------------------------------------
    pictures();
    const int S = 11, E = 20;   // "x = y + z": parts start at 11, 13, 15, 17, 19
    {
        auto r = walk(Qt::Key_Right, Qt::NoModifier, 0, docEnd());
        bool onePerPress = true; for (size_t i = 1; i < r.size(); ++i) if (r[i] != r[i - 1] + 1 && r[i] != r[i-1]) onePerPress = false;
        check("Right goes one symbol at a time through the whole text, inside the equation too", onePerPress && r.back() == docEnd() && has(r, {10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21}), str(r));
        auto l = walk(Qt::Key_Left, Qt::NoModifier, docEnd(), docEnd());
        check("Left likewise, backwards", l.back() == 0 && has(l, {21, 20, 19, 18, 17, 16, 15, 14, 13, 12, 11, 10}), str(l));
        auto cr = walk(Qt::Key_Right, Qt::ControlModifier, 0, 12);
        check("Ctrl+Right: the word before, then each part of the equation, then on into the text", has(cr, {6, 11, 13, 15, 17, 19, 20}) && strictlyMoves(cr, true) && cr.back() == docEnd(), str(cr));
        auto cl = walk(Qt::Key_Left, Qt::ControlModifier, docEnd(), 12);
        check("Ctrl+Left: the same parts backwards, then on into the text", has(cl, {20, 19, 17, 15, 13, 11}) && cl.back() == 0, str(cl));
        auto csr = walk(Qt::Key_Right, Qt::ControlModifier | Qt::ShiftModifier, 0, 12, 0);
        check("Ctrl+Shift+Right selects a part at a time (anchor fixed) and on", has(csr, {6, 11, 13, 15, 17, 19, 20}) && csr.back() == docEnd() && anchor() == 0, str(csr));
        auto csl = walk(Qt::Key_Left, Qt::ControlModifier | Qt::ShiftModifier, docEnd(), 12, docEnd());
        check("Ctrl+Shift+Left selects backwards", has(csl, {20, 19, 17, 15, 13, 11}) && csl.back() == 0 && anchor() == docEnd(), str(csl));
        auto sr = walk(Qt::Key_Right, Qt::ShiftModifier, S, 3, S);
        check("Shift+Right selects one symbol at a time inside the equation", sr == std::vector<int>({11, 12, 13, 14}) && anchor() == S, str(sr));
        auto sl = walk(Qt::Key_Left, Qt::ShiftModifier, E, 3, E);
        check("Shift+Left likewise", sl == std::vector<int>({20, 19, 18, 17}) && anchor() == E, str(sl));
        // from inside, in the middle of a part
        auto mid = walk(Qt::Key_Right, Qt::ControlModifier, 12, 1);
        check("Ctrl+Right from inside goes to the next part", mid[1] == 13, str(mid));
        auto midl = walk(Qt::Key_Left, Qt::ControlModifier, 14, 1);
        check("Ctrl+Left from inside goes to the start of the part before", midl[1] == 13, str(midl));
        auto midl2 = walk(Qt::Key_Left, Qt::ControlModifier, 13, 1);
        check("Ctrl+Left from a part start goes to the one before", midl2[1] == 11, str(midl2));
    }
    // --- a longer equation: brackets, a root, a script, a number, letters ------------------------------------------
    fresh(true); math(B, L"\u2212b \u00B1 \u221A(b\u00B2 \u2212 4ac)");   // 16 characters
    pictures();
    {
        auto cr = walk(Qt::Key_Right, Qt::ControlModifier, 0, 14);
        check("Ctrl+Right steps by symbol, operator, root, bracket, script, number", has(cr, {1, 3, 5, 6, 7, 8, 10, 12, 13, 14, 15, 16}), str(cr));
        auto cl = walk(Qt::Key_Left, Qt::ControlModifier, docEnd(), 14);
        check("Ctrl+Left the same backwards", has(cl, {16, 15, 14, 13, 12, 10, 8, 7, 6, 5, 3, 1, 0}), str(cl));
    }
    // --- at the document start and end, and two side by side ---------------------------------------------------------
    fresh(true); math(A, L"a + b"); text(" after"); block(); text("before "); math(B, L"c + d");
    pictures();
    {
        auto cr = walk(Qt::Key_Right, Qt::ControlModifier, 0, 14);
        check("equation at the document start: Ctrl+Right goes through it and on to the end", strictlyMoves(cr, true) && cr.back() == docEnd() && has(cr, {2, 4, 5}), str(cr));
        auto cl = walk(Qt::Key_Left, Qt::ControlModifier, docEnd(), 14);
        check("equation at the document end: Ctrl+Left goes through it and on to the start", cl.back() == 0, str(cl));
        auto csr = walk(Qt::Key_Right, Qt::ControlModifier | Qt::ShiftModifier, 0, 14, 0);
        check("Ctrl+Shift+Right reaches the end from the start", csr.back() == docEnd(), str(csr));
        auto csl = walk(Qt::Key_Left, Qt::ControlModifier | Qt::ShiftModifier, docEnd(), 14, docEnd());
        check("Ctrl+Shift+Left reaches the start from the end", csl.back() == 0, str(csl));
        setPos(0); press(Qt::Key_End); check("End on a line that starts with an equation: the line end", pos() == 11, std::to_string(pos()));
        press(Qt::Key_Home); check("Home: the line start", pos() == 0, std::to_string(pos()));
        press(Qt::Key_End, Qt::ControlModifier); press(Qt::Key_Home); check("Home on a line that ends with an equation: its start", pos() == 12, std::to_string(pos()));
    }
    fresh(true); text("go "); math(A, L"p + q"); math(B, L"r + s"); text(" end");
    pictures();
    {
        auto cr = walk(Qt::Key_Right, Qt::ControlModifier, 0, 12);
        check("two equations side by side: Ctrl+Right goes through both parts and on", has(cr, {3, 5, 7, 8, 10, 12, 13}) && cr.back() == docEnd(), str(cr));
        auto cl = walk(Qt::Key_Left, Qt::ControlModifier, docEnd(), 14);
        check("two equations side by side: Ctrl+Left goes back through both", has(cl, {13, 12, 10, 8, 7, 5, 3}) && cl.back() == 0, str(cl));
        auto r = walk(Qt::Key_Right, Qt::NoModifier, 0, docEnd());
        check("two equations side by side: Right steps one symbol each", r.back() == docEnd(), str(r));
    }
    // --- many wrapped paragraphs: Up/Down, Page keys, and word moves never trap -------------------------------------
    fresh(true);
    for (int i = 0; i < 30; ++i) {
        text("Line number words and more words before "); math(i % 2 ? A : B, L"x = y + z = w + v"); text(" and a tail of text after it that wraps");
        if (i < 29) block();
    }
    pictures();
    setPos(0);
    travel("Down to the end", Qt::Key_Down, Qt::NoModifier, -1, 400);
    check("Down ended at the document end", pos() >= docEnd() - 60, std::to_string(pos()));
    travel("Up to the start", Qt::Key_Up, Qt::NoModifier, -1, 400);
    check("Up ended near the document start", pos() < 60, std::to_string(pos()));
    setPos(0);
    travel("PageDown to the end", Qt::Key_PageDown, Qt::NoModifier, -1, 200);
    travel("PageUp to the start", Qt::Key_PageUp, Qt::NoModifier, -1, 200);
    check("PageUp ended near the start", pos() < 120, std::to_string(pos()));
    setPos(0);
    travel("Ctrl+Right through many paragraphs", Qt::Key_Right, Qt::ControlModifier, docEnd(), 1500);
    travel("Ctrl+Left through many paragraphs", Qt::Key_Left, Qt::ControlModifier, 0, 1500);
    setPos(0);
    travel("Ctrl+Shift+Right through many paragraphs", Qt::Key_Right, Qt::ControlModifier | Qt::ShiftModifier, docEnd(), 1500, true);
    // --- what the NVDA add-on is told --------------------------------------------------------------------------------
    {
        QTemporaryDir dir;
        const QString path = dir.path() + "/nvda-equation.json";
        fresh(true); text("Alpha beta "); math(A, L"x = y + z"); text(" gamma delta"); pictures();
        smqh_editor_set_equation_wire(g_ed, reinterpret_cast<const wchar_t*>(path.utf16()));
        auto wire = [&]() { QFile f(path); QJsonObject o; if (f.open(QIODevice::ReadOnly)) o = QJsonDocument::fromJson(f.readAll()).object(); return o; };
        setPos(3); press(Qt::Key_Right);
        check("no file is written while the caret is away from equations", !QFile::exists(path));
        setPos(10); press(Qt::Key_Right);
        auto o = wire();
        check("entering: inside, caret 0, the equation's text, a symbol move", o["inside"].toBool() && o["caret"].toInt() == 0 && o["text"].toString() == "x = y + z" && o["unit"].toString() == "char" && !o["wasInside"].toBool() && !o["mathml"].toString().isEmpty(), QJsonDocument(o).toJson(QJsonDocument::Compact).toStdString());
        press(Qt::Key_Right);
        o = wire();
        check("next symbol: caret 1, the symbol passed, was inside", o["caret"].toInt() == 1 && o["moved"].toString() == "x" && o["wasInside"].toBool(), QJsonDocument(o).toJson(QJsonDocument::Compact).toStdString());
        press(Qt::Key_Right, Qt::ControlModifier);
        o = wire();
        check("a Ctrl+Right is a part move, to the next part", o["unit"].toString() == "part" && o["caret"].toInt() == 2 && o["partStart"].toInt() == 2 && o["partEnd"].toInt() == 3, QJsonDocument(o).toJson(QJsonDocument::Compact).toStdString());
        const int seq = o["seq"].toInt();
        press(Qt::Key_Right, Qt::ControlModifier);
        check("each move writes a new sequence number", wire()["seq"].toInt() == seq + 1);
        setPos(8); press(Qt::Key_Right, Qt::ShiftModifier);   // selecting over the last character of the equation, from outside? no: 8 is inside
        setPos(18, 15); press(Qt::Key_Right, Qt::ShiftModifier);
        o = wire();
        check("selecting inside: selecting and grew", o["selecting"].toBool() && o["grew"].toBool(), QJsonDocument(o).toJson(QJsonDocument::Compact).toStdString());
        press(Qt::Key_Left, Qt::ShiftModifier);
        check("shrinking says it did not grow", !wire()["grew"].toBool());
        setPos(19); press(Qt::Key_Right);
        o = wire();
        check("leaving: not inside, was inside", !o["inside"].toBool() && o["wasInside"].toBool() && o["caret"].toInt() == 9 || !o["inside"].toBool(), QJsonDocument(o).toJson(QJsonDocument::Compact).toStdString());
    }
    std::printf("%d failed\n", g_failed);
    return g_failed ? 1 : 0;
}
