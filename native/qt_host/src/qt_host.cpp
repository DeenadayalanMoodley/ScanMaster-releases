#include "qt_host.h"

#include <QAbstractNativeEventFilter>
#include <QApplication>
#include <QBrush>
#include <QColor>
#include <QKeyEvent>
#include <QPalette>
#include <QCoreApplication>
#include <QJsonDocument>
#include <QJsonObject>
#include <QSaveFile>
#include <QString>
#include <QStringList>
#include <QTextBlock>
#include <QTextBlockFormat>
#include <QTextCharFormat>
#include <QTextCursor>
#include <QTextDocument>
#include <QTextDocumentFragment>
#include <QBuffer>
#include <QAbstractTextDocumentLayout>
#include <QPainter>
#include <QPaintEvent>
#include <QRegularExpression>
#include <tuple>
#include <QByteArray>
#include <QImage>
#include <QImageReader>
#include <QTextImageFormat>
#include <QTextFrame>
#include <QTextList>
#include <QTextTable>
#include <QAccessible>
#include <QHash>
#include <QCollator>
#include <QClipboard>
#include <QGuiApplication>
#include <algorithm>
#include <vector>
#include <QTextListFormat>
#include <QUrl>
#include <QVariant>
#include <QVector>
#include <QWidget>
#include <QWindow>

#include <cstring>
#include <cmath>
#include <mutex>
#include <functional>

#ifdef _WIN32
#  include <windows.h>
#  include <commctrl.h>  // SetWindowSubclass
#  include <oleacc.h>     // CreateStdAccessibleProxyW, LresultFromObject
#endif

namespace {

#ifdef _WIN32
// Subclass proc for the Qt widget's outer HWND. Answers WM_GETDLGCODE
// with all the DLGC_WANT_* flags set so the host's message loop's
// `IsDialogMessageW` treats the widget as opaque and stops eating
// arrow keys / Tab / Enter as dialog-navigation triggers. This
// matches what RichEdit's own wndproc does natively - without it a
// Qt tab looks focus-less: arrows move to the next control instead
// of the caret, Enter never inserts a newline, etc.
LRESULT CALLBACK qtChildDlgCodeSubclassProc(
    HWND h, UINT msg, WPARAM w, LPARAM l, UINT_PTR subclass_id, DWORD_PTR /*ref*/)
{
    if (msg == WM_GETDLGCODE) {
        return DLGC_WANTALLKEYS | DLGC_WANTARROWS | DLGC_WANTCHARS | DLGC_WANTTAB;
    }
    if (msg == WM_NCDESTROY) {
        RemoveWindowSubclass(h, qtChildDlgCodeSubclassProc, subclass_id);
    }
    return DefSubclassProc(h, msg, w, l);
}

constexpr UINT_PTR SMQH_DLG_SUBCLASS_ID = 0x736D71685544;  // "smqhUD"
#endif

std::once_flag g_qapp_flag;
QApplication* g_qapp = nullptr;
int g_qapp_argc = 0;
char* g_qapp_argv_storage[1] = { const_cast<char*>("scanmaster") };

// Every SmqhEditor that has installed a UIA filter registers itself
// here so the single QAbstractNativeEventFilter can route
// WM_GETOBJECT to the right callback based on the target HWND.
QVector<SmqhEditor*>& uiaEditors()
{
    static QVector<SmqhEditor*> vec;
    return vec;
}

// Every editor, so MSAA questions about its window can be answered whether or
// not the host installed a UIA callback.
QVector<SmqhEditor*>& allEditors()
{
    static QVector<SmqhEditor*> vec;
    return vec;
}

#ifdef _WIN32
// What the window answers MSAA (IAccessible) clients with. Qt 6 only speaks
// UI Automation, so an MSAA client (JAWS looks at the MSAA role first) was
// told the window is a plain window and went no further. JAWS' own rules
// ("UIA Edits": a window that supports UI Automation and has the MSAA role
// Text) then read it through UI Automation, as Narrator does. Windows' own
// proxy for the "Edit" class gives the Text role, the right state and the
// focus; the text itself is read through UI Automation.
bool answerMsaaClient(HWND hwnd, WPARAM wParam, qintptr* result)
{
    if (qEnvironmentVariableIsSet("SCANMASTER_MSAA_OFF")) return false;
    IAccessible* acc = nullptr;
    const HRESULT hr = CreateStdAccessibleProxyW(hwnd, L"Edit", OBJID_CLIENT, IID_IAccessible, reinterpret_cast<void**>(&acc));
    if (FAILED(hr) || !acc) return false;
    const LRESULT lr = LresultFromObject(IID_IAccessible, wParam, acc);
    acc->Release();
    if (static_cast<LONG>(lr) < 0) return false;
    if (result) *result = static_cast<qintptr>(lr);
    return true;
}
#endif

class SmqhUiaEventFilter : public QAbstractNativeEventFilter {
public:
    bool nativeEventFilter(const QByteArray& eventType, void* message,
                           qintptr* result) override
    {
#ifdef _WIN32
        if (eventType != "windows_generic_MSG" && eventType != "windows_dispatcher_MSG") {
            return false;
        }
        MSG* msg = static_cast<MSG*>(message);
        if (!msg || msg->message != WM_GETOBJECT) return false;

        // MSAA: the editor's own window answers as a text box.
        if (static_cast<LONG>(msg->lParam) == static_cast<LONG>(OBJID_CLIENT)) {
            for (SmqhEditor* ed : allEditors()) {
                if (ed && ed->isEditorWindow(msg->hwnd)) {
                    if (answerMsaaClient(msg->hwnd, msg->wParam, result)) return true;
                    break;
                }
            }
        }

        // Log every WM_GETOBJECT so we can see whether NVDA even
        // queries the widget and what OBJID it asks for.
        char buf[160];
        _snprintf_s(buf, sizeof(buf), _TRUNCATE,
            "[smqh_uia] WM_GETOBJECT hwnd=0x%p objid=%lld wparam=0x%llX\n",
            (void*)msg->hwnd,
            static_cast<long long>(static_cast<intptr_t>(msg->lParam)),
            static_cast<unsigned long long>(static_cast<uintptr_t>(msg->wParam)));
        OutputDebugStringA(buf);
        fputs(buf, stderr);
        fflush(stderr);

        for (SmqhEditor* ed : uiaEditors()) {
            if (!ed || !ed->uiaCallback()) continue;
            bool owns = ed->ownsHwnd(msg->hwnd);
            _snprintf_s(buf, sizeof(buf), _TRUNCATE,
                "[smqh_uia]   editor=%p owns=%d\n", (void*)ed, owns ? 1 : 0);
            fputs(buf, stderr); fflush(stderr);
            if (!owns) continue;
            intptr_t lres = 0;
            int consumed = ed->uiaCallback()(
                reinterpret_cast<void*>(msg->hwnd),
                static_cast<uintptr_t>(msg->wParam),
                static_cast<intptr_t>(msg->lParam),
                &lres,
                ed->uiaCallbackUser());
            _snprintf_s(buf, sizeof(buf), _TRUNCATE,
                "[smqh_uia]   cb consumed=%d lres=%lld\n",
                consumed, static_cast<long long>(lres));
            fputs(buf, stderr); fflush(stderr);
            if (consumed) {
                if (result) *result = static_cast<qintptr>(lres);
                return true;
            }
        }
#else
        (void)eventType; (void)message; (void)result;
#endif
        return false;
    }
};

SmqhUiaEventFilter* g_uia_filter = nullptr;

void ensureUiaFilterInstalled()
{
    if (!g_uia_filter) {
        g_uia_filter = new SmqhUiaEventFilter();
        if (auto* app = QCoreApplication::instance()) {
            app->installNativeEventFilter(g_uia_filter);
        }
    }
}

void ensureQApplication()
{
    std::call_once(g_qapp_flag, []() {
        if (!QCoreApplication::instance()) {
            // A running QApplication is required before any QWidget.
            // We intentionally do not call ->exec(); host pumps events
            // via smqh_pump_events().
            g_qapp_argc = 1;
            g_qapp = new QApplication(g_qapp_argc, g_qapp_argv_storage);
        }
    });
}

} // namespace

namespace {
// The editor's widget, which also draws typeset equations over their readable text once pictures are given.
class EquationEdit : public QTextEdit {
public:
    std::function<void(QPainter&)> afterPaint;
    std::function<bool()> active;   // false (and so nothing extra at all is done) until an equation picture is given
protected:
    void paintEvent(QPaintEvent* e) override
    {
        QTextEdit::paintEvent(e);
        if (!afterPaint || !active || !active()) return;
        QPainter p(viewport());
        p.setClipRect(e->rect());
        afterPaint(p);
    }
};
} // namespace

SmqhEditor::SmqhEditor(void* parentHwnd, int x, int y, int w, int h)
{
    ensureQApplication();

    auto* equationEdit = new EquationEdit();
    equationEdit->afterPaint = [this](QPainter& p) { paintEquations(p); };
    equationEdit->active = [this]() { return !m_equationPictures.isEmpty(); };
    m_edit = equationEdit;
    allEditors().append(this);
    ensureUiaFilterInstalled();
    // Screen readers (Narrator, JAWS) say this name with the control type;
    // it used to be the window title.
    m_edit->setAccessibleName(QStringLiteral("Document"));
    // SCANMASTER_UIA_WINDOW=1 gives back the old answer for UI Automation (a
    // window, not an edit), for comparing screen readers.
    if (qEnvironmentVariableIsSet("SCANMASTER_UIA_WINDOW"))
        m_edit->setProperty("smqhWindowControl", true);
    m_edit->setAcceptRichText(true);
    m_edit->setReadOnly(false);

    // Force Qt to realise the widget's native HWND so we can reparent
    // it. We use WS_CHILD-style SetParent (rather than
    // QWindow::setParent(foreign)) because the foreign-parent path in
    // Qt 6.11 makes the widget non-interactive when the host window is
    // not itself a QWindow. SetParent + WS_CHILD keeps Qt's wndproc
    // owning the child, which is what routes keyboard input.
    //
    // Tell Qt the window is frameless FIRST so its own margin
    // bookkeeping matches what we're about to do with SetWindowLong.
    // Without this Qt keeps a stale frame margin from the pre-reparent
    // toplevel calculation and shifts every setGeometry() by ~8x51px,
    // producing the "Unable to set geometry ... margins: 8, 31, 8, 8"
    // warning and a misplaced widget.
    m_edit->setWindowFlags(m_edit->windowFlags() | Qt::FramelessWindowHint);
    m_edit->winId();
    m_qwindow = m_edit->windowHandle();
    if (m_qwindow && parentHwnd) {
#ifdef _WIN32
        HWND child = reinterpret_cast<HWND>(m_qwindow->winId());
        HWND parent = reinterpret_cast<HWND>(parentHwnd);
        LONG_PTR style = GetWindowLongPtrW(child, GWL_STYLE);
        style &= ~(WS_POPUP | WS_OVERLAPPED | WS_CAPTION | WS_THICKFRAME
                   | WS_MINIMIZEBOX | WS_MAXIMIZEBOX | WS_SYSMENU);
        style |= WS_CHILD | WS_VISIBLE | WS_CLIPSIBLINGS;
        SetWindowLongPtrW(child, GWL_STYLE, style);
        SetWindowLongPtrW(child, GWL_EXSTYLE,
            GetWindowLongPtrW(child, GWL_EXSTYLE) & ~(WS_EX_APPWINDOW | WS_EX_TOOLWINDOW));
        SetParent(child, parent);
        // An MSAA client reads a window's text as its value; the title Qt gave
        // it ("ScanMaster") is not the document's text.
        SetWindowTextW(child, L"");
        SetWindowPos(child, nullptr, x, y, w, h,
                     SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED);
        // Tell IsDialogMessageW to leave our widget alone - see the
        // qtChildDlgCodeSubclassProc comment above.
        SetWindowSubclass(child, qtChildDlgCodeSubclassProc,
                          SMQH_DLG_SUBCLASS_ID, 0);
#endif
    }
    m_edit->show();
    m_edit->setFocus(Qt::OtherFocusReason);

    // Install ourselves as a key-event filter so we can inject \r
    // before Qt inserts its paragraph break on Enter (see eventFilter
    // for the NVDA rationale).
    m_edit->installEventFilter(this);

    QObject::connect(m_edit.data(), &QTextEdit::textChanged,
                     this, &SmqhEditor::onTextChanged);
    QObject::connect(m_edit.data(), &QTextEdit::selectionChanged,
                     this, &SmqhEditor::onSelectionChanged);
    // With typeset equations the NVDA add-on is told about moves through an equation.
    QObject::connect(m_edit.data(), &QTextEdit::cursorPositionChanged, this, [this]() { onEquationCursor(); });
    // Text typed next to (or inside) an equation is not part of it: Qt would
    // give it the equation's format, MathML and all. Only the format for
    // typing is changed (with a selection it would change the selection).
    QObject::connect(m_edit.data(), &QTextEdit::currentCharFormatChanged,
                     this, [this](const QTextCharFormat& f) {
        // (Nor of a comment: typing after commented words doesn't join them.)
        const int mathProperty = QTextFormat::UserProperty + 3; // kMathProperty
        const int commentProperty = QTextFormat::UserProperty + 4; // kCommentProperty
        const int bookmarkProperty = QTextFormat::UserProperty + 5; // kBookmarkProperty
        if (!m_edit || m_edit->textCursor().hasSelection()) return;
        const int noteProperty = QTextFormat::UserProperty + 7; // kNoteProperty
        if (!f.hasProperty(mathProperty) && !f.hasProperty(commentProperty) && !f.hasProperty(bookmarkProperty) && !f.hasProperty(noteProperty)) return;
        QTextCharFormat typing = f;
        typing.clearProperty(mathProperty);
        typing.clearProperty(commentProperty);
        typing.clearProperty(bookmarkProperty);
        if (typing.hasProperty(noteProperty)) {
            typing.clearProperty(noteProperty);
            typing.setVerticalAlignment(QTextCharFormat::AlignNormal);
        }
        m_edit->setCurrentCharFormat(typing);
    });

    // ScanMaster's own context menu (Describe Image and so on) instead of
    // Qt's: the host is told and shows a native menu.
    m_edit->setContextMenuPolicy(Qt::CustomContextMenu);
    QObject::connect(m_edit.data(), &QWidget::customContextMenuRequested,
                     this, &SmqhEditor::onContextMenuRequested);
}

void SmqhEditor::onContextMenuRequested(const QPoint& viewportPos)
{
    if (!m_edit) return;
    // A keyboard request (Applications key, Shift+F10) comes at the caret;
    // a right-click elsewhere first moves the caret there, as in Word, so
    // the menu acts on what was clicked (unless it was inside a selection).
    const QRect caret = m_edit->cursorRect().adjusted(-4, -4, 4, 4);
    if (!caret.contains(viewportPos)) {
        const QTextCursor current = m_edit->textCursor();
        const int clicked = m_edit->cursorForPosition(viewportPos).position();
        const bool inSelection = current.hasSelection()
            && clicked >= current.selectionStart() && clicked <= current.selectionEnd();
        if (!inSelection) {
            // An image is drawn to the right of its position: a click on its
            // right half lands after it, so step back onto the image.
            // (Checked on the character itself: at a paragraph start Qt's
            // charFormat() reports the character AFTER the cursor.) The
            // caret after an image sits at the image's right edge, so a
            // click left of it was on the image.
            QTextCursor c = m_edit->cursorForPosition(viewportPos);
            const int p = c.position();
            if (p > 0 && m_edit->document()->characterAt(p - 1) == QChar(QChar::ObjectReplacementCharacter)) {
                QTextCursor before(m_edit->document());
                before.setPosition(p - 1);
                before.setPosition(p, QTextCursor::KeepAnchor);
                if (before.charFormat().isImageFormat()
                    && viewportPos.x() <= m_edit->cursorRect(c).left()) {
                    c.setPosition(p - 1);
                }
            }
            m_edit->setTextCursor(c);
        }
    }
    const QPoint local = caret.contains(viewportPos) ? m_edit->cursorRect().bottomLeft() : viewportPos;
    const QPoint global = m_edit->viewport()->mapToGlobal(local);
    const qreal dpr = m_edit->devicePixelRatioF();
    m_contextMenuPoint = QPoint(int(global.x() * dpr), int(global.y() * dpr));
    emitEvent(SMQH_EVT_CONTEXT_MENU);
}

SmqhEditor::~SmqhEditor()
{
    uiaEditors().removeAll(this);
    allEditors().removeAll(this);
    loadHtmlCancel();
    if (m_edit) {
        m_edit->deleteLater();
    }
}

void SmqhEditor::installUiaFilter(smqh_wm_getobject_cb_t cb, void* user_data)
{
    m_uia_cb = cb;
    m_uia_cb_user = user_data;
    if (cb) {
        ensureUiaFilterInstalled();
        if (!uiaEditors().contains(this)) {
            uiaEditors().append(this);
        }
    } else {
        uiaEditors().removeAll(this);
    }
}

bool SmqhEditor::isEditorWindow(void* hwnd) const
{
#ifdef _WIN32
    return hwnd && m_qwindow && reinterpret_cast<HWND>(m_qwindow->winId()) == reinterpret_cast<HWND>(hwnd);
#else
    (void)hwnd;
    return false;
#endif
}

bool SmqhEditor::ownsHwnd(void* hwnd) const
{
#ifdef _WIN32
    if (!hwnd || !m_qwindow) return false;
    HWND target = reinterpret_cast<HWND>(hwnd);
    HWND ours = reinterpret_cast<HWND>(m_qwindow->winId());
    if (target == ours) return true;
    // WM_GETOBJECT may arrive on a child HWND (Qt's viewport) - walk
    // up the parent chain and match against our widget's HWND.
    HWND cur = target;
    for (int i = 0; i < 8 && cur; ++i) {
        HWND parent = GetAncestor(cur, GA_PARENT);
        if (parent == ours) return true;
        if (!parent || parent == cur) break;
        cur = parent;
    }
    return false;
#else
    (void)hwnd;
    return false;
#endif
}

void* SmqhEditor::hwnd() const
{
    if (!m_qwindow) return nullptr;
    return reinterpret_cast<void*>(m_qwindow->winId());
}

void SmqhEditor::setPlainText(const wchar_t* text)
{
    if (!m_edit) return;
    // Normalise incoming line endings so a caller that just fed us
    // back our own getPlainText result (CRLF) round-trips cleanly.
    // Without this, Qt would turn each \r AND each \n into its own
    // paragraph break - doubling paragraph count on every round
    // trip. Order matters: \r\n first, THEN lone \r, THEN lone \n.
    QString s = QString::fromWCharArray(text ? text : L"");
    s.replace(QStringLiteral("\r\n"), QStringLiteral("\n"));
    s.replace(QChar('\r'), QChar('\n'));
    m_edit->setPlainText(s);
}

// ---- named paragraph styles on load ----
// Qt's HTML reader drops attributes it doesn't know, so the host marks each
// styled block with Qt's own `-qt-user-state:N` and puts the style names in a
// `<!--smqh-styles:Name|Name-->` comment at the start of the (first) chunk,
// percent-escaped. These turn N back into the block's UserProperty style name
// (what paragraph_style_ranges / setParagraphStyleName use), on the detached
// document, so no accessibility events fire.
// Gives an inserted image both a width and a height, from the book's own
// size where it has one and from the image header (read without decoding)
// otherwise. With both set Qt lays the image out without decoding it; with
// either missing it decoded every image on the UI thread during the layout
// after a book opened - slices of up to 0.7 s that kept a screen reader
// waiting for seconds.
static void setImageSize(QTextImageFormat& fmt, QIODevice* data, int width, int height)
{
    QSize natural;
    if (width <= 0 || height <= 0) {
        data->seek(0);
        QImageReader reader(data);
        natural = reader.size();
    }
    if (natural.isValid() && natural.width() > 0 && natural.height() > 0) {
        if (width > 0 && height <= 0)
            height = qMax(1, qRound(qreal(width) * natural.height() / natural.width()));
        else if (height > 0 && width <= 0)
            width = qMax(1, qRound(qreal(height) * natural.width() / natural.height()));
        else if (width <= 0 && height <= 0) {
            width = natural.width();
            height = natural.height();
        }
    }
    if (width > 0)  fmt.setWidth(width);
    if (height > 0) fmt.setHeight(height);
}

namespace {

QStringList readStyleTable(const QString& html)
{
    const QString prefix = QStringLiteral("<!--smqh-styles:");
    const int at = html.indexOf(prefix);
    if (at < 0 || at > 256) return {};
    const int start = at + prefix.size();
    const int end = html.indexOf(QStringLiteral("-->"), start);
    if (end < 0) return {};
    QStringList names;
    for (const QString& part : html.mid(start, end - start).split(QLatin1Char('|')))
        names << QUrl::fromPercentEncoding(part.toUtf8());
    return names;
}

// Block property holding a paragraph's language tag (e.g. "fr-FR");
// QTextFormat::UserProperty holds the named style.
constexpr int kLanguageProperty = QTextFormat::UserProperty + 1;
// A table's title, description and "first column is a header", on its format.
constexpr int kTableTitleProperty = QTextFormat::UserProperty + 10;
constexpr int kTableDescriptionProperty = QTextFormat::UserProperty + 11;
constexpr int kTableFirstColumnProperty = QTextFormat::UserProperty + 12;

// Character property holding a character (inline) style's name - text
// spoken by one speaker in a dialogue, for example ("Speaker 2").
constexpr int kCharStyleProperty = QTextFormat::UserProperty + 2;

// Character property holding an equation's MathML; the text it is on is the
// equation's readable one-line form.
constexpr int kMathProperty = QTextFormat::UserProperty + 3;

// Character property holding the id of the comment on the text (Review >
// Insert Comment): the comment stays on its words as the text is edited.
constexpr int kCommentProperty = QTextFormat::UserProperty + 4;
// Character property holding the name of the bookmark on the character
// (Insert > Bookmark), so the bookmark moves with the text.
constexpr int kBookmarkProperty = QTextFormat::UserProperty + 5;
// Character property holding a hyperlink's address (Insert > Hyperlink).
constexpr int kLinkProperty = QTextFormat::UserProperty + 6;
// Character property holding the id of the footnote or endnote the marker refers to.
constexpr int kNoteProperty = QTextFormat::UserProperty + 7;

// The document's own formatting, which is what a save writes: kept apart from
// how the editor happens to draw the text (heading sizes, link blue, a View >
// accessibility template), so a view never becomes part of the file.
constexpr int kRunFontProperty = QTextFormat::UserProperty + 20;      // family name
constexpr int kRunSizeProperty = QTextFormat::UserProperty + 21;      // points; 0 none
constexpr int kRunColourProperty = QTextFormat::UserProperty + 22;    // 0xRRGGBB; -1 none
constexpr int kRunHighlightProperty = QTextFormat::UserProperty + 23; // 0xRRGGBB; -1 none
constexpr int kIndentLeftProperty = QTextFormat::UserProperty + 24;   // twips, as are the next four
constexpr int kIndentRightProperty = QTextFormat::UserProperty + 25;
constexpr int kIndentFirstProperty = QTextFormat::UserProperty + 26;
constexpr int kSpaceBeforeProperty = QTextFormat::UserProperty + 27;
constexpr int kSpaceAfterProperty = QTextFormat::UserProperty + 28;
constexpr int kLineSpacingProperty = QTextFormat::UserProperty + 29;  // 240ths of a line

int rgbValue(const QColor& c)
{
    return (c.red() << 16) | (c.green() << 8) | c.blue();
}

// Records the formatting text in [from, to) was given (by a loaded file or a
// paste) as the document's own.
void captureRunFormats(QTextDocument* doc, int from, int to)
{
    struct Piece { int start; int end; QTextCharFormat add; };
    QVector<Piece> pieces;
    for (QTextBlock b = doc->findBlock(from); b.isValid() && b.position() < to; b = b.next()) {
        for (auto it = b.begin(); !it.atEnd(); ++it) {
            const QTextFragment f = it.fragment();
            if (!f.isValid()) continue;
            const int fs = qMax(f.position(), from), fe = qMin(f.position() + f.length(), to);
            if (fe <= fs) continue;
            const QTextCharFormat cf = f.charFormat();
            if (cf.isImageFormat()) continue;
            QTextCharFormat add;
            const QStringList families = cf.fontFamilies().toStringList();
            if (!families.isEmpty() && cf.property(kRunFontProperty).toString() != families.first())
                add.setProperty(kRunFontProperty, families.first());
            if (cf.hasProperty(QTextFormat::FontPointSize) && cf.fontPointSize() > 0
                && cf.property(kRunSizeProperty).toDouble() != cf.fontPointSize())
                add.setProperty(kRunSizeProperty, cf.fontPointSize());
            if (cf.hasProperty(QTextFormat::ForegroundBrush) && cf.foreground().style() == Qt::SolidPattern)
                add.setProperty(kRunColourProperty, rgbValue(cf.foreground().color()));
            if (cf.hasProperty(QTextFormat::BackgroundBrush) && cf.background().style() == Qt::SolidPattern
                && cf.background().color().alpha() > 0)
                add.setProperty(kRunHighlightProperty, rgbValue(cf.background().color()));
            if (add.propertyCount() > 0) pieces.push_back({ fs, fe, add });
        }
    }
    for (const Piece& p : pieces) {
        QTextCursor c(doc);
        c.setPosition(p.start);
        c.setPosition(p.end, QTextCursor::KeepAnchor);
        c.mergeCharFormat(p.add);
    }
}

// "left,right,first,before,after,line" from the load table, as paragraph
// formatting that is drawn and remembered.
void applyBlockLayout(QTextBlockFormat& bf, const QString& spec)
{
    const QStringList v = spec.split(QLatin1Char(','));
    if (v.size() < 6) return;
    const int left = v[0].toInt(), right = v[1].toInt(), first = v[2].toInt();
    const int before = v[3].toInt(), after = v[4].toInt(), line = v[5].toInt();
    if (left) { bf.setProperty(kIndentLeftProperty, left); bf.setLeftMargin(left / 15.0); }
    if (right) { bf.setProperty(kIndentRightProperty, right); bf.setRightMargin(right / 15.0); }
    if (first) { bf.setProperty(kIndentFirstProperty, first); bf.setTextIndent(first / 15.0); }
    if (before) { bf.setProperty(kSpaceBeforeProperty, before); bf.setTopMargin(before / 15.0); }
    if (after) { bf.setProperty(kSpaceAfterProperty, after); bf.setBottomMargin(after / 15.0); }
    if (line > 0) {
        bf.setProperty(kLineSpacingProperty, line);
        bf.setLineHeight(line * 100.0 / 240.0, QTextBlockFormat::ProportionalHeight);
    }
}

// How a hyperlink is drawn: blue and underlined.
void styleAsLink(QTextCharFormat& f, bool on)
{
    if (on) {
        f.setForeground(QColor(0x05, 0x63, 0xC1));
        f.setFontUnderline(true);
    } else {
        f.clearProperty(QTextFormat::ForegroundBrush);
        f.setFontUnderline(false);
    }
}

// The host marks text in a character style as <a name="smqhcs:LEN:NAME">,
// and an equation as <a name="smqhmath:LEN:MATHML"> (LEN its length in
// UTF-16 units, the rest percent-encoded): Qt's HTML reader keeps anchor
// names, unlike other attributes - but on the anchor's first character only,
// so the length says how far it goes (only the first character of a style
// used to keep it when a document was opened). Turns them into the
// character-style and equation properties.
void applyCharStyleAnchors(QTextDocument* doc)
{
    static const QString prefix = QStringLiteral("smqhcs:");
    static const QString mathPrefix = QStringLiteral("smqhmath:");
    static const QString commentPrefix = QStringLiteral("smqhcmt:");
    static const QString bookmarkPrefix = QStringLiteral("smqhbm:");
    static const QString linkPrefix = QStringLiteral("smqhlnk:");
    static const QString notePrefix = QStringLiteral("smqhnote:");
    // First, before anything below draws looks of its own over the text.
    captureRunFormats(doc, 0, doc->characterCount());
    struct Span { int start; int end; QString name; QString math; QTextCharFormat first; int firstLen; QString comment; QString bookmark; QString link; QString note; };
    QVector<Span> spans;
    // "LEN:VALUE" -> VALUE, setting `end` from LEN when there is one.
    auto value = [](const QString& rest, int start, int& end) {
        const int colon = rest.indexOf(QLatin1Char(':'));
        bool ok = false;
        const int len = colon > 0 ? rest.left(colon).toInt(&ok) : 0;
        if (!ok) return QUrl::fromPercentEncoding(rest.toUtf8());
        if (len > 0) end = qMax(end, start + len);
        return QUrl::fromPercentEncoding(rest.mid(colon + 1).toUtf8());
    };
    for (QTextBlock b = doc->begin(); b.isValid(); b = b.next()) {
        for (auto it = b.begin(); !it.atEnd(); ++it) {
            const QTextFragment f = it.fragment();
            if (!f.isValid()) continue;
            const QTextCharFormat cf = f.charFormat();
            if (!cf.isAnchor()) continue;
            Span sp{ f.position(), f.position() + f.length(), QString(), QString(), cf, f.length(), QString(), QString(), QString(), QString() };
            for (const QString& n : cf.anchorNames()) {
                if (n.startsWith(prefix))
                    sp.name = value(n.mid(prefix.size()), sp.start, sp.end);
                else if (n.startsWith(mathPrefix))
                    sp.math = value(n.mid(mathPrefix.size()), sp.start, sp.end);
                else if (n.startsWith(commentPrefix))
                    sp.comment = value(n.mid(commentPrefix.size()), sp.start, sp.end);
                else if (n.startsWith(bookmarkPrefix))
                    sp.bookmark = value(n.mid(bookmarkPrefix.size()), sp.start, sp.end);
                else if (n.startsWith(linkPrefix))
                    sp.link = value(n.mid(linkPrefix.size()), sp.start, sp.end);
                else if (n.startsWith(notePrefix))
                    sp.note = value(n.mid(notePrefix.size()), sp.start, sp.end);
            }
            if (!sp.name.isEmpty() || !sp.math.isEmpty() || !sp.comment.isEmpty() || !sp.bookmark.isEmpty() || !sp.link.isEmpty() || !sp.note.isEmpty()) spans.push_back(sp);
        }
    }
    for (const Span& sp : spans) {
        // The anchor itself is taken off its first character (cleared, not
        // just switched off: a leftover empty property kept that character
        // a fragment of its own, and the equation was saved in two pieces).
        QTextCursor c(doc);
        c.setPosition(sp.start);
        c.setPosition(sp.start + sp.firstLen, QTextCursor::KeepAnchor);
        QTextCharFormat first = sp.first;
        first.clearProperty(QTextFormat::IsAnchor);
        first.clearProperty(QTextFormat::AnchorName);
        first.clearProperty(QTextFormat::AnchorHref);
        c.setCharFormat(first);
        c.setPosition(sp.start);
        c.setPosition(sp.end, QTextCursor::KeepAnchor);
        QTextCharFormat f;
        if (!sp.name.isEmpty()) f.setProperty(kCharStyleProperty, sp.name);
        if (!sp.math.isEmpty()) f.setProperty(kMathProperty, sp.math);
        if (!sp.comment.isEmpty()) f.setProperty(kCommentProperty, sp.comment);
        if (!sp.bookmark.isEmpty()) f.setProperty(kBookmarkProperty, sp.bookmark);
        if (!sp.note.isEmpty()) f.setProperty(kNoteProperty, sp.note);
        if (!sp.link.isEmpty()) {
            f.setProperty(kLinkProperty, sp.link);
            styleAsLink(f, true);
        }
        c.mergeCharFormat(f);
    }
}

// Each table entry is "style" or "style<U+001F>language" (either part may be
// empty); the host builds it in `build_html_chunks`.
// `<!--smqh-tables:T|D|F,T|D|F-->`: the title, description and first-column
// flag of the chunk's top-level tables, in order (percent-escaped fields).
void applyTableInfo(QTextDocument* doc, const QString& html)
{
    const QString prefix = QStringLiteral("<!--smqh-tables:");
    const int at = html.indexOf(prefix);
    if (at < 0) return;
    const int start = at + prefix.size();
    const int end = html.indexOf(QStringLiteral("-->"), start);
    if (end < 0) return;
    const QStringList entries = html.mid(start, end - start).split(QLatin1Char(','));
    int next = 0;
    for (QTextFrame* child : doc->rootFrame()->childFrames()) {
        auto* table = qobject_cast<QTextTable*>(child);
        if (!table) continue;
        if (next >= entries.size()) break;
        const QStringList f = entries[next++].split(QLatin1Char('|'));
        QTextTableFormat format = table->format();
        if (f.size() > 0 && !f[0].isEmpty()) format.setProperty(kTableTitleProperty, QUrl::fromPercentEncoding(f[0].toUtf8()));
        if (f.size() > 1 && !f[1].isEmpty()) format.setProperty(kTableDescriptionProperty, QUrl::fromPercentEncoding(f[1].toUtf8()));
        if (f.size() > 2 && f[2] == QLatin1String("1")) format.setProperty(kTableFirstColumnProperty, true);
        // Column widths (twips, `;`-separated, 0 for as the contents need), alignment and borders.
        if (f.size() > 3 && !f[3].isEmpty()) {
            QList<QTextLength> widths;
            for (const QString& w : f[3].split(QLatin1Char(';'))) {
                const int twips = w.toInt();
                widths.append(twips > 0 ? QTextLength(QTextLength::FixedLength, twips / 15.0) : QTextLength());
            }
            if (widths.size() == table->columns()) format.setColumnWidthConstraints(widths);
        }
        if (f.size() > 4 && f[4] == QLatin1String("1")) format.setAlignment(Qt::AlignHCenter);
        else if (f.size() > 4 && f[4] == QLatin1String("2")) format.setAlignment(Qt::AlignRight);
        if (f.size() > 5 && f[5] == QLatin1String("1")) format.setBorder(0);
        table->setFormat(format);
    }
}

void applyStyleTable(QTextDocument* doc, const QStringList& names)
{
    if (names.isEmpty()) return;
    for (QTextBlock b = doc->begin(); b.isValid(); b = b.next()) {
        const int k = b.userState();
        if (k < 0) continue;
        b.setUserState(-1);
        if (k >= names.size()) continue;
        const QString style = names[k].section(QChar(0x1F), 0, 0);
        const QString lang = names[k].section(QChar(0x1F), 1, 1);
        const QString layout = names[k].section(QChar(0x1F), 2, 2);
        QTextBlockFormat bf = b.blockFormat();
        applyBlockLayout(bf, layout);
        if (!style.isEmpty()) bf.setProperty(QTextFormat::UserProperty, style);
        if (!lang.isEmpty()) bf.setProperty(kLanguageProperty, lang);
        QTextCursor(b).setBlockFormat(bf);
    }
}

} // namespace

void SmqhEditor::loadHtmlDocument(const wchar_t* html, const smqh_image_t* images, int image_count)
{
    if (!m_edit) return;
    // Build in a detached document: nothing is attached to it, so Qt raises no
    // accessibility events while it is populated.
    QTextDocument* old = m_edit->document();
    auto* doc = new QTextDocument();
    if (old) {
        doc->setDefaultFont(old->defaultFont());
        doc->setDocumentMargin(old->documentMargin());
        doc->setDefaultTextOption(old->defaultTextOption());
    }
    doc->setUndoRedoEnabled(false);
    {
        const QString source = QString::fromWCharArray(html ? html : L"");
        doc->setHtml(source);
        applyStyleTable(doc, readStyleTable(source));
        applyTableInfo(doc, source);
        applyCharStyleAnchors(doc);
    }

    if (images && image_count > 0) {
        static int s_next_load_id = 1;
        const QString marker(QChar(0xFFFC));
        QTextCursor found = doc->find(marker, 0);
        int idx = 0;
        while (!found.isNull() && idx < image_count) {
            const smqh_image_t& im = images[idx++];
            // Do NOT decode here: decoding every image on the UI thread froze the
            // app for many seconds on a large book. A header-only check confirms the
            // bytes are an image; Qt decodes the stored bytes lazily when the image
            // is first laid out.
            QByteArray blob;
            bool ok = false;
            if (im.bytes && im.byte_count > 0) {
                blob = QByteArray(reinterpret_cast<const char*>(im.bytes), im.byte_count);
                QBuffer probe(&blob);
                probe.open(QIODevice::ReadOnly);
                QImageReader reader(&probe);
                ok = reader.canRead();
            }
            if (!ok) {
                found.removeSelectedText();          // drop the placeholder
            } else {
                const QUrl url(QStringLiteral("smqh://image/L%1").arg(s_next_load_id++));
                doc->addResource(QTextDocument::ImageResource, url, QVariant::fromValue(blob));
                QTextImageFormat fmt;
                fmt.setName(url.toString());
                QBuffer sized(&blob);
                sized.open(QIODevice::ReadOnly);
                setImageSize(fmt, &sized, im.width, im.height);
                if (im.alt_utf16) {
                    const QString alt = QString::fromWCharArray(im.alt_utf16);
                    if (!alt.isEmpty()) fmt.setProperty(QTextFormat::ImageAltText, alt);
                }
                found.insertImage(fmt);              // replaces the selected placeholder
            }
            found = doc->find(marker, found.position());
        }
    }

    doc->setUndoRedoEnabled(true);
    doc->setParent(m_edit);        // the editor owns it; setDocument deletes the old child document
    m_edit->setDocument(doc);
}

// ---- background load ------------------------------------------------------

void SmqhEditor::loadJoin()
{
    if (m_loader.joinable()) m_loader.join();
}

bool SmqhEditor::loadHtmlBegin(const wchar_t* const* chunks, int chunk_count,
                               const smqh_image_t* images, int image_count)
{
    if (!m_edit || !chunks || chunk_count <= 0) return false;
    if (m_loadState.load() == 1) return false;       // already running
    loadJoin();
    delete m_loadedDoc;                              // a finished-but-unclaimed result
    m_loadedDoc = nullptr;

    m_loadChunks.clear();
    m_loadChunks.reserve(chunk_count);
    for (int i = 0; i < chunk_count; ++i)
        m_loadChunks.push_back(QString::fromWCharArray(chunks[i] ? chunks[i] : L""));

    m_loadImages.clear();
    for (int i = 0; images && i < image_count; ++i) {
        PendingImage li;
        if (images[i].bytes && images[i].byte_count > 0)
            li.blob = QByteArray(reinterpret_cast<const char*>(images[i].bytes), images[i].byte_count);
        if (images[i].alt_utf16) li.alt = QString::fromWCharArray(images[i].alt_utf16);
        li.width = images[i].width;
        li.height = images[i].height;
        m_loadImages.push_back(std::move(li));
    }

    if (QTextDocument* old = m_edit->document()) {
        m_loadFont = old->defaultFont();
        m_loadMargin = old->documentMargin();
        m_loadOption = old->defaultTextOption();
    }
    m_loadCancel = false;
    m_loadPercent = 0;
    m_loadState = 1;
    m_loader = std::thread([this] { loadWorker(); });
    return true;
}

void SmqhEditor::loadWorker()
{
    // Runs on a worker thread; touches only the detached document and the copies
    // made in loadHtmlBegin. Nothing here is attached to the live editor.
    auto* doc = new QTextDocument();
    doc->setDefaultFont(m_loadFont);
    doc->setDocumentMargin(m_loadMargin);
    doc->setDefaultTextOption(m_loadOption);
    doc->setUndoRedoEnabled(false);

    const int steps = int(m_loadChunks.size()) + (m_loadImages.empty() ? 0 : 1);
    const QStringList styleNames = m_loadChunks.empty() ? QStringList() : readStyleTable(m_loadChunks[0]);
    for (size_t i = 0; i < m_loadChunks.size(); ++i) {
        if (m_loadCancel) { delete doc; m_loadState = 3; return; }
        if (i == 0) {
            doc->setHtml(m_loadChunks[i]);
            applyStyleTable(doc, styleNames);
            applyTableInfo(doc, m_loadChunks[i]);
            applyCharStyleAnchors(doc);
        } else {
            QTextCursor cur(doc);
            cur.movePosition(QTextCursor::End);
            cur.insertBlock(QTextBlockFormat(), QTextCharFormat());
            // The first block of an inserted fragment merges into the block under
            // the cursor and loses its own block format (a heading becomes a plain
            // paragraph). So lead with a sacrificial paragraph that absorbs that
            // loss, then remove it.
            const int ePos = cur.position();
            QString c = m_loadChunks[i];
            const QString open = QStringLiteral("<html><body style=\"white-space: pre-wrap\">");
            if (c.startsWith(open)) c.insert(open.size(), QStringLiteral("<p>x</p>"));
            // Parsed into its own document first so the style names can be
            // applied as block properties, which (unlike user states) are
            // carried over by insertFragment.
            QTextDocument part;
            part.setHtml(c);
            applyStyleTable(&part, styleNames);
            applyTableInfo(&part, c);
            applyCharStyleAnchors(&part);
            cur.insertFragment(QTextDocumentFragment(&part));
            if (ePos >= 1 && doc->characterAt(ePos) == QLatin1Char('x')) {
                QTextCursor d(doc);
                d.setPosition(ePos - 1);
                d.setPosition(ePos + 1, QTextCursor::KeepAnchor);   // the separator before it, and the 'x'
                d.removeSelectedText();
            }
        }
        m_loadChunks[i].clear();
        m_loadPercent = int((i + 1) * 100 / steps);
    }

    if (!m_loadImages.empty()) {
        static std::atomic<int> s_next_load_id{1};
        const QString marker(QChar(0xFFFC));
        QTextCursor found = doc->find(marker, 0);
        size_t idx = 0;
        while (!found.isNull() && idx < m_loadImages.size()) {
            if (m_loadCancel) { delete doc; m_loadState = 3; return; }
            PendingImage& im = m_loadImages[idx++];
            bool ok = false;
            if (!im.blob.isEmpty()) {
                QBuffer probe(&im.blob);
                probe.open(QIODevice::ReadOnly);
                QImageReader reader(&probe);
                ok = reader.canRead();     // header only; Qt decodes lazily at layout
            }
            if (!ok) {
                found.removeSelectedText();
            } else {
                const QUrl url(QStringLiteral("smqh://image/L%1").arg(s_next_load_id++));
                doc->addResource(QTextDocument::ImageResource, url, QVariant::fromValue(im.blob));
                QTextImageFormat fmt;
                fmt.setName(url.toString());
                QBuffer sized(&im.blob);
                sized.open(QIODevice::ReadOnly);
                setImageSize(fmt, &sized, im.width, im.height);
                if (!im.alt.isEmpty()) fmt.setProperty(QTextFormat::ImageAltText, im.alt);
                found.insertImage(fmt);
            }
            im.blob.clear();
            found = doc->find(marker, found.position());
        }
    }

    doc->moveToThread(QCoreApplication::instance()->thread());
    m_loadedDoc = doc;
    m_loadPercent = 100;
    m_loadState = 2;
}

int SmqhEditor::loadHtmlPoll(int* percent) const
{
    if (percent) *percent = m_loadPercent.load();
    return m_loadState.load();
}

bool SmqhEditor::loadHtmlFinish()
{
    loadJoin();
    if (m_loadState.load() != 2 || !m_loadedDoc || !m_edit) {
        m_loadState = 0;
        return false;
    }
    QTextDocument* doc = m_loadedDoc;
    m_loadedDoc = nullptr;
    m_loadState = 0;
    doc->setUndoRedoEnabled(true);
    doc->setParent(m_edit);
    m_edit->setDocument(doc);
    return true;
}

void SmqhEditor::loadHtmlCancel()
{
    m_loadCancel = true;
    loadJoin();
    delete m_loadedDoc;
    m_loadedDoc = nullptr;
    m_loadState = 0;
}

void SmqhEditor::insertHtml(const wchar_t* html)
{
    if (!m_edit) return;
    m_edit->setHtml(QString::fromWCharArray(html ? html : L""));
}

void SmqhEditor::getSelection(int* start, int* end) const
{
    if (start) *start = 0;
    if (end)   *end   = 0;
    if (!m_edit) return;
    QTextCursor c = m_edit->textCursor();
    if (start) *start = c.selectionStart();
    if (end)   *end   = c.selectionEnd();
}

void SmqhEditor::setSelection(int start, int end)
{
    if (!m_edit) return;
    QTextCursor c = m_edit->textCursor();
    const int len = m_edit->document() ? m_edit->document()->characterCount() : 0;
    start = qBound(0, start, qMax(0, len - 1));
    end   = qBound(start, end, qMax(0, len - 1));
    c.setPosition(start);
    c.setPosition(end, QTextCursor::KeepAnchor);
    m_edit->setTextCursor(c);
}

int SmqhEditor::documentLength() const
{
    if (!m_edit || !m_edit->document()) return 0;
    // characterCount() reports "text length + 1" for the trailing
    // paragraph separator; expose the pure character count so
    // callers get a number consistent with plain_text().length().
    return qMax(0, m_edit->document()->characterCount() - 1);
}

int SmqhEditor::getTextRange(int start, int end, wchar_t* buffer, int capacity) const
{
    if (!m_edit || !m_edit->document()) return 0;
    const int len = documentLength();
    start = qBound(0, start, len);
    end   = qBound(start, end, len);
    QString normalised;
    if (end - start > 4096) {
        // Big reads walk the blocks directly. A cursor's setPosition computes an
        // x coordinate, which forces the whole document up to that point to be
        // laid out - several seconds of frozen UI on a huge book.
        QTextDocument* doc = m_edit->document();
        for (QTextBlock b = doc->findBlock(start); b.isValid() && b.position() < end; b = b.next()) {
            const QString t = b.text();
            const int bpos = b.position();
            const int from = qMax(start - bpos, 0);
            const int to = qMin(end - bpos, int(t.size()));
            if (to > from) normalised += t.mid(from, to - from);
            if (bpos + t.size() < end) normalised += QChar(0x2029);   // block separator
        }
    } else {
        QTextCursor c(m_edit->document());
        c.setPosition(start);
        c.setPosition(end, QTextCursor::KeepAnchor);
        normalised = c.selectedText();
    }
    // Strip any literal \r our Enter interceptor injected (see the
    // eventFilter comment), then convert U+2029 (Qt's internal
    // paragraph separator) to CRLF. Order matters - if we didn't
    // strip first, the interceptor's \r would combine with our
    // added \r\n and produce \r\r\n.
    normalised.replace(QChar('\r'), QString());
    normalised.replace(QChar(0x2029), QStringLiteral("\r\n"));
    const int needed = normalised.size();
    if (!buffer || capacity <= 0) return needed;
    const int to_copy = (needed < capacity - 1) ? needed : capacity - 1;
    normalised.toWCharArray(buffer);
    buffer[to_copy] = L'\0';
    return to_copy;
}

// Normalise line endings on incoming text: \r\n / \r -> \n so Qt
// treats each break as ONE paragraph rather than two (see the
// matching setPlainText comment for the round-trip reasoning).
static QString normaliseIncoming(const wchar_t* text)
{
    QString s = QString::fromWCharArray(text ? text : L"");
    s.replace(QStringLiteral("\r\n"), QStringLiteral("\n"));
    s.replace(QChar('\r'), QChar('\n'));
    return s;
}

void SmqhEditor::insertAtCaret(const wchar_t* text)
{
    if (!m_edit) return;
    QTextCursor c = m_edit->textCursor();
    c.insertText(normaliseIncoming(text));
    m_edit->setTextCursor(c);
}

// Inserts formatted HTML (headings, lists, tables...) as new paragraphs after
// the paragraph holding the cursor - used for an image's long description.
// Parsed into its own document first (as the chunked loader does) so headings
// keep their heading format, with a sacrificial first paragraph that absorbs
// the format loss of the block the fragment merges into. The cursor ends after
// the inserted text. One undo step.
void SmqhEditor::insertHtmlAfterBlock(const wchar_t* html)
{
    if (!m_edit) return;
    QString source = QString::fromWCharArray(html ? html : L"");
    QTextDocument part;
    part.setHtml(QStringLiteral("<p>x</p>") + source);
    QTextCursor c = m_edit->textCursor();
    c.beginEditBlock();
    c.movePosition(QTextCursor::EndOfBlock);
    c.insertBlock(QTextBlockFormat(), QTextCharFormat());
    const int ePos = c.position();
    c.insertFragment(QTextDocumentFragment(&part));
    QTextDocument* doc = m_edit->document();
    if (doc->characterAt(ePos) == QLatin1Char('x')) {
        QTextCursor d(doc);
        d.setPosition(ePos);
        d.setPosition(ePos + 2 <= doc->characterCount() ? ePos + 2 : ePos + 1, QTextCursor::KeepAnchor); // the 'x' and its paragraph break
        d.removeSelectedText();
    }
    c.endEditBlock();
    m_edit->setTextCursor(c);
}

void SmqhEditor::insertHtmlDocumentAtCaret(const wchar_t* html, const smqh_image_t* images, int image_count)
{
    if (!m_edit) return;
    QTextDocument* doc = m_edit->document();
    // Build the inserted document apart, as loadHtmlDocument does: its HTML
    // (headings, lists, tables, styles, languages) with the images put in for
    // the placeholder characters. A sacrificial "x" paragraph first keeps the
    // first real paragraph's format when the fragment is inserted (Qt merges
    // a fragment's first block into the block it's inserted at).
    QString source = QString::fromWCharArray(html ? html : L"");
    const int body = source.indexOf(QStringLiteral("<body"), 0, Qt::CaseInsensitive);
    const int bodyEnd = body >= 0 ? source.indexOf(QLatin1Char('>'), body) : -1;
    if (bodyEnd >= 0) source.insert(bodyEnd + 1, QStringLiteral("<p>x</p>"));
    else source.prepend(QStringLiteral("<p>x</p>"));
    QTextDocument part;
    part.setDefaultFont(doc->defaultFont());
    part.setHtml(source);
    // A piece starting with a table (Insert > Table): the sacrificial
    // paragraph's break can't go, or the table's first cell goes with it.
    bool startsWithTable = false;
    {
        const QTextBlock second = part.begin().next();
        startsWithTable = second.isValid() && QTextCursor(second).currentTable() != nullptr;
    }
    applyStyleTable(&part, readStyleTable(source));
    applyTableInfo(&part, source);
    applyCharStyleAnchors(&part);
    if (images && image_count > 0) {
        static int s_next_insert_id = 1;
        const QString marker(QChar(0xFFFC));
        QTextCursor found = part.find(marker, 0);
        int idx = 0;
        while (!found.isNull() && idx < image_count) {
            const smqh_image_t& im = images[idx++];
            QByteArray blob;
            bool ok = false;
            if (im.bytes && im.byte_count > 0) {
                blob = QByteArray(reinterpret_cast<const char*>(im.bytes), im.byte_count);
                QBuffer probe(&blob);
                probe.open(QIODevice::ReadOnly);
                ok = QImageReader(&probe).canRead();
            }
            if (!ok) {
                found.removeSelectedText();
            } else {
                // The resource goes into the editor's document: the fragment
                // only carries the image's name.
                const QUrl url(QStringLiteral("smqh://image/I%1").arg(s_next_insert_id++));
                doc->addResource(QTextDocument::ImageResource, url, QVariant::fromValue(blob));
                part.addResource(QTextDocument::ImageResource, url, QVariant::fromValue(blob));
                QTextImageFormat fmt;
                fmt.setName(url.toString());
                QBuffer sized(&blob);
                sized.open(QIODevice::ReadOnly);
                setImageSize(fmt, &sized, im.width, im.height);
                if (im.alt_utf16) {
                    const QString alt = QString::fromWCharArray(im.alt_utf16);
                    if (!alt.isEmpty()) fmt.setProperty(QTextFormat::ImageAltText, alt);
                }
                found.insertImage(fmt);
            }
            found = part.find(marker, found.position());
        }
    }

    QTextCursor c = m_edit->textCursor();
    c.beginEditBlock();
    if (c.hasSelection()) c.removeSelectedText();
    // The file goes in as its own paragraphs at the caret: a paragraph the
    // caret is in the middle of is split around it; in an empty paragraph it
    // takes that paragraph's place.
    if (c.block().length() > 1) {
        if (!c.atBlockStart()) c.insertBlock();      // split; caret at the tail's start
        c.insertBlock();                             // an empty paragraph before the tail
        c.movePosition(QTextCursor::PreviousBlock);
    }
    const int ePos = c.position();
    c.insertFragment(QTextDocumentFragment(&part));
    const int endPos = c.position();
    int removed = 0;
    if (doc->characterAt(ePos) == QLatin1Char('x')) {
        QTextCursor d(doc);
        d.setPosition(ePos);
        // the 'x' and its paragraph break (only the 'x' before a table)
        d.setPosition(!startsWithTable && ePos + 2 <= doc->characterCount() ? ePos + 2 : ePos + 1, QTextCursor::KeepAnchor);
        removed = d.selectionEnd() - d.selectionStart();
        d.removeSelectedText();
    }
    c.endEditBlock();
    // The caret ends after the inserted text.
    c.setPosition(qBound(0, endPos - removed, doc->characterCount() - 1));
    m_edit->setTextCursor(c);
}

void SmqhEditor::replaceRange(int start, int end, const wchar_t* text)
{
    if (!m_edit) return;
    QTextCursor c = m_edit->textCursor();
    const int len = documentLength();
    start = qBound(0, start, len);
    end   = qBound(start, end, len);
    c.setPosition(start);
    c.setPosition(end, QTextCursor::KeepAnchor);
    c.insertText(normaliseIncoming(text));
    m_edit->setTextCursor(c);
}

void SmqhEditor::setBold(bool on)
{
    if (!m_edit) return;
    QTextCharFormat fmt;
    fmt.setFontWeight(on ? QFont::Bold : QFont::Normal);
    m_edit->mergeCurrentCharFormat(fmt);
}

void SmqhEditor::setItalic(bool on)
{
    if (!m_edit) return;
    QTextCharFormat fmt;
    fmt.setFontItalic(on);
    m_edit->mergeCurrentCharFormat(fmt);
}

void SmqhEditor::setUnderline(bool on)
{
    if (!m_edit) return;
    QTextCharFormat fmt;
    fmt.setFontUnderline(on);
    m_edit->mergeCurrentCharFormat(fmt);
}

void SmqhEditor::setFontFamily(const wchar_t* family)
{
    if (!m_edit) return;
    QTextCharFormat fmt;
    fmt.setFontFamilies(QStringList()
        << QString::fromWCharArray(family ? family : L""));
    fmt.setProperty(kRunFontProperty, QString::fromWCharArray(family ? family : L""));
    m_edit->mergeCurrentCharFormat(fmt);
}

void SmqhEditor::setFontSize(double points)
{
    if (!m_edit || points <= 0.0) return;
    QTextCharFormat fmt;
    fmt.setFontPointSize(points);
    fmt.setProperty(kRunSizeProperty, points);
    m_edit->mergeCurrentCharFormat(fmt);
}

int SmqhEditor::getFontFamily(wchar_t* buffer, int capacity) const
{
    if (!m_edit) return 0;
    QTextCharFormat f = m_edit->currentCharFormat();
    const QStringList fams = f.fontFamilies().toStringList();
    QString name = fams.isEmpty() ? f.font().family() : fams.first();
    const int needed = name.size();
    if (!buffer || capacity <= 0) return needed;
    const int to_copy = (needed < capacity - 1) ? needed : capacity - 1;
    name.toWCharArray(buffer);
    buffer[to_copy] = L'\0';
    return to_copy;
}

double SmqhEditor::getFontSize() const
{
    if (!m_edit) return 0.0;
    const QTextCharFormat f = m_edit->currentCharFormat();
    const double p = f.fontPointSize();
    return p > 0.0 ? p : f.font().pointSizeF();
}

static inline int rgbToInt(const QColor& c) {
    return ((c.red() & 0xFF) << 16) | ((c.green() & 0xFF) << 8) | (c.blue() & 0xFF);
}
static inline QColor intToRgb(int v) {
    return QColor((v >> 16) & 0xFF, (v >> 8) & 0xFF, v & 0xFF);
}

void SmqhEditor::setForegroundColor(int rgb)
{
    if (!m_edit) return;
    QTextCharFormat fmt;
    fmt.setForeground(QBrush(intToRgb(rgb)));
    fmt.setProperty(kRunColourProperty, rgb & 0xFFFFFF);
    m_edit->mergeCurrentCharFormat(fmt);
}

void SmqhEditor::setHighlightColor(int rgb_or_minus_one)
{
    if (!m_edit) return;
    QTextCharFormat fmt;
    if (rgb_or_minus_one < 0) {
        fmt.setBackground(QBrush(Qt::transparent));
    } else {
        fmt.setBackground(QBrush(intToRgb(rgb_or_minus_one)));
    }
    fmt.setProperty(kRunHighlightProperty, rgb_or_minus_one < 0 ? -1 : (rgb_or_minus_one & 0xFFFFFF));
    m_edit->mergeCurrentCharFormat(fmt);
}

int SmqhEditor::getForegroundColor() const
{
    if (!m_edit) return 0;
    return rgbToInt(m_edit->currentCharFormat().foreground().color());
}

int SmqhEditor::getHighlightColor() const
{
    if (!m_edit) return -1;
    const QBrush bg = m_edit->currentCharFormat().background();
    if (bg.style() == Qt::NoBrush || bg.color().alpha() == 0) return -1;
    return rgbToInt(bg.color());
}

void SmqhEditor::setAlignment(const wchar_t* alignment)
{
    if (!m_edit) return;
    const QString a = QString::fromWCharArray(alignment ? alignment : L"left").toLower();
    Qt::Alignment al = Qt::AlignLeft;
    if      (a == QStringLiteral("right"))    al = Qt::AlignRight;
    else if (a == QStringLiteral("center"))   al = Qt::AlignHCenter;
    else if (a == QStringLiteral("justify"))  al = Qt::AlignJustify;
    m_edit->setAlignment(al);
}

int SmqhEditor::getAlignment(wchar_t* buffer, int capacity) const
{
    QString key = QStringLiteral("left");
    if (m_edit) {
        const Qt::Alignment a = m_edit->alignment();
        if (a & Qt::AlignRight)   key = QStringLiteral("right");
        else if (a & Qt::AlignHCenter) key = QStringLiteral("center");
        else if (a & Qt::AlignJustify) key = QStringLiteral("justify");
    }
    const int needed = key.size();
    if (!buffer || capacity <= 0) return needed;
    const int to_copy = (needed < capacity - 1) ? needed : capacity - 1;
    key.toWCharArray(buffer);
    buffer[to_copy] = L'\0';
    return to_copy;
}

void SmqhEditor::setSuperscript(bool on)
{
    if (!m_edit) return;
    QTextCharFormat fmt;
    fmt.setVerticalAlignment(on ? QTextCharFormat::AlignSuperScript
                                : QTextCharFormat::AlignNormal);
    m_edit->mergeCurrentCharFormat(fmt);
}

void SmqhEditor::setSubscript(bool on)
{
    if (!m_edit) return;
    QTextCharFormat fmt;
    fmt.setVerticalAlignment(on ? QTextCharFormat::AlignSubScript
                                : QTextCharFormat::AlignNormal);
    m_edit->mergeCurrentCharFormat(fmt);
}

void SmqhEditor::setStrikethrough(bool on)
{
    if (!m_edit) return;
    QTextCharFormat fmt;
    fmt.setFontStrikeOut(on);
    m_edit->mergeCurrentCharFormat(fmt);
}

void SmqhEditor::getSuperSubStrike(int* sup, int* sub, int* strike) const
{
    if (sup)    *sup    = -1;
    if (sub)    *sub    = -1;
    if (strike) *strike = -1;
    if (!m_edit) return;
    QTextCursor c = m_edit->textCursor();
    auto sampleAt = [](const QTextCharFormat& f) {
        return std::make_tuple(
            f.verticalAlignment() == QTextCharFormat::AlignSuperScript ? 1 : 0,
            f.verticalAlignment() == QTextCharFormat::AlignSubScript ? 1 : 0,
            f.fontStrikeOut() ? 1 : 0);
    };
    if (!c.hasSelection()) {
        const auto [su, sb, st] = sampleAt(m_edit->currentCharFormat());
        if (sup)    *sup    = su;
        if (sub)    *sub    = sb;
        if (strike) *strike = st;
        return;
    }
    const int start = c.selectionStart();
    const int end   = c.selectionEnd();
    QTextCursor probe(m_edit->document());
    int su = -1, sb = -1, st = -1;
    bool first = true;
    for (int pos = start; pos < end; ++pos) {
        probe.setPosition(pos + 1);
        const auto [nsu, nsb, nst] = sampleAt(probe.charFormat());
        if (first) { su = nsu; sb = nsb; st = nst; first = false; continue; }
        if (su != nsu) su = -1;
        if (sb != nsb) sb = -1;
        if (st != nst) st = -1;
        if (su == -1 && sb == -1 && st == -1) break;
    }
    if (sup)    *sup    = su;
    if (sub)    *sub    = sb;
    if (strike) *strike = st;
}

// Sample bold/italic/underline across the selection. Returns -1 for
// any attribute whose value changes across the range (Qt has no
// "tri-state" primitive; we walk char-by-char). A collapsed caret
// reports the currentCharFormat directly.
void SmqhEditor::getBiluFormatting(int* bold, int* italic, int* underline) const
{
    if (bold)      *bold      = -1;
    if (italic)    *italic    = -1;
    if (underline) *underline = -1;
    if (!m_edit) return;
    QTextCursor c = m_edit->textCursor();
    if (!c.hasSelection()) {
        const QTextCharFormat f = m_edit->currentCharFormat();
        if (bold)      *bold      = (f.fontWeight() >= QFont::Bold) ? 1 : 0;
        if (italic)    *italic    = f.fontItalic() ? 1 : 0;
        if (underline) *underline = f.fontUnderline() ? 1 : 0;
        return;
    }
    const int start = c.selectionStart();
    const int end   = c.selectionEnd();
    QTextCursor probe(m_edit->document());
    probe.setPosition(start + 1);
    int b = -1, i = -1, u = -1;
    bool first = true;
    for (int pos = start; pos < end; ++pos) {
        probe.setPosition(pos + 1);
        const QTextCharFormat f = probe.charFormat();
        const int bb = (f.fontWeight() >= QFont::Bold) ? 1 : 0;
        const int ii = f.fontItalic() ? 1 : 0;
        const int uu = f.fontUnderline() ? 1 : 0;
        if (first) { b = bb; i = ii; u = uu; first = false; continue; }
        if (b != bb) b = -1;
        if (i != ii) i = -1;
        if (u != uu) u = -1;
        if (b == -1 && i == -1 && u == -1) break;
    }
    if (bold)      *bold      = b;
    if (italic)    *italic    = i;
    if (underline) *underline = u;
}

void SmqhEditor::focus()
{
    if (!m_edit) return;
#ifdef _WIN32
    if (m_qwindow) {
        HWND h = reinterpret_cast<HWND>(m_qwindow->winId());
        if (h) SetFocus(h);
    }
#endif
    m_edit->setFocus(Qt::OtherFocusReason);
}

void SmqhEditor::setWholeDocumentFontAndColor(const wchar_t* family, double points, int fore_rgb)
{
    if (!m_edit || !m_edit->document()) return;
    QTextCursor c(m_edit->document());
    c.select(QTextCursor::Document);
    QTextCharFormat fmt;
    if (family && family[0] != L'\0') {
        fmt.setFontFamilies(QStringList() << QString::fromWCharArray(family));
    }
    if (points > 0.0) {
        fmt.setFontPointSize(points);
    }
    if (fore_rgb >= 0) {
        fmt.setForeground(QBrush(intToRgb(fore_rgb)));
    }
    c.mergeCharFormat(fmt);
}

void SmqhEditor::setZoomPercent(int percent)
{
    if (!m_edit) return;
    // Qt's zoomIn/zoomOut work in font-point-size deltas relative to
    // the current zoom. To set an absolute percentage, we reset to
    // an initial baseline (100%) tracked here and apply the delta.
    static int s_current_percent = 100;
    const int target = qBound(25, percent > 0 ? percent : 100, 400);
    const int delta_pt = target - s_current_percent;
    if (delta_pt != 0) {
        if (delta_pt > 0)      m_edit->zoomIn(delta_pt);
        else                   m_edit->zoomOut(-delta_pt);
        s_current_percent = target;
    }
}

void SmqhEditor::setBackgroundColor(int rgb_or_minus_one)
{
    if (!m_edit) return;
    QPalette pal = m_edit->viewport()->palette();
    if (rgb_or_minus_one < 0) {
        pal.setColor(QPalette::Base, QApplication::palette().color(QPalette::Base));
    } else {
        pal.setColor(QPalette::Base, intToRgb(rgb_or_minus_one));
    }
    m_edit->viewport()->setPalette(pal);
}

int SmqhEditor::insertImageAtCaret(const uint8_t* bytes, int byte_count,
                                   const wchar_t* alt_text_utf16,
                                   int width, int height)
{
    if (!m_edit || !bytes || byte_count <= 0) return 0;
    // Register the bytes as a document resource so QTextDocument's
    // layout can rasterise the image. Use a monotonic counter as
    // the resource name; hand the URL to QTextImageFormat.
    static int s_next_id = 1;
    const int id = s_next_id++;
    QDataStream::ByteOrder previous = QDataStream::LittleEndian; (void)previous;
    QByteArray blob(reinterpret_cast<const char*>(bytes), byte_count);
    QImage img;
    if (!img.loadFromData(blob)) {
        // Unrecognised format - insertion would show nothing; bail.
        return 0;
    }
    const QUrl url(QStringLiteral("smqh://image/%1").arg(id));
    m_edit->document()->addResource(QTextDocument::ImageResource, url,
                                    QVariant::fromValue(img));

    QTextImageFormat fmt;
    fmt.setName(url.toString());
    if (width > 0)  fmt.setWidth(width);
    if (height > 0) fmt.setHeight(height);
    if (alt_text_utf16) {
        const QString alt = QString::fromWCharArray(alt_text_utf16);
        if (!alt.isEmpty()) {
            fmt.setProperty(QTextFormat::ImageAltText, alt);
        }
    }
    QTextCursor c = m_edit->textCursor();
    c.insertImage(fmt);
    m_edit->setTextCursor(c);
    return id;
}

// Find the image fragment at `position`, if any. Returns the
// fragment's QTextImageFormat via *out_fmt on hit and true; false
// otherwise. Also fills *out_bytes with the resource blob at that
// image's URL. This is the shared body behind both getImageAt and
// setImageAltTextAt so they walk the tree exactly the same way.
static bool findImageFragmentAt(QTextDocument* doc, int position,
                                QTextImageFormat* out_fmt,
                                QByteArray* out_bytes,
                                QTextCursor* out_cursor)
{
    if (!doc) return false;
    QTextBlock block = doc->findBlock(position);
    if (!block.isValid()) return false;
    for (auto it = block.begin(); !it.atEnd(); ++it) {
        const QTextFragment frag = it.fragment();
        if (!frag.isValid()) continue;
        const int start = frag.position();
        const int end = start + frag.length();
        if (position < start || position >= end) continue;
        const QTextCharFormat cf = frag.charFormat();
        if (!cf.isImageFormat()) continue;
        const QTextImageFormat imf = cf.toImageFormat();
        if (out_fmt) *out_fmt = imf;
        if (out_bytes) {
            const QUrl url(imf.name());
            QVariant v = doc->resource(QTextDocument::ImageResource, url);
            if (v.canConvert<QImage>()) {
                // Re-serialise the image to PNG - Qt keeps the
                // resource as a decoded QImage, and callers of
                // getImageAt/OCR/AI need the original bytes back.
                // PNG is lossless so no fidelity is lost.
                QImage img = v.value<QImage>();
                QBuffer buf(out_bytes);
                buf.open(QIODevice::WriteOnly);
                img.save(&buf, "PNG");
            } else if (v.canConvert<QByteArray>()) {
                *out_bytes = v.toByteArray();
            }
        }
        if (out_cursor) {
            QTextCursor c(doc);
            c.setPosition(start);
            c.setPosition(end, QTextCursor::KeepAnchor);
            *out_cursor = c;
        }
        return true;
    }
    return false;
}

int SmqhEditor::getImageAt(int position,
                           uint8_t* out_bytes, int bytes_capacity,
                           int* out_bytes_needed,
                           wchar_t* out_alt_utf16, int alt_capacity,
                           int* out_alt_wchars_needed) const
{
    if (out_bytes_needed) *out_bytes_needed = 0;
    if (out_alt_wchars_needed) *out_alt_wchars_needed = 0;
    if (!m_edit || !m_edit->document()) return 0;
    QTextImageFormat fmt;
    QByteArray bytes;
    if (!findImageFragmentAt(m_edit->document(), position, &fmt, &bytes, nullptr)) {
        return 0;
    }
    if (out_bytes_needed) *out_bytes_needed = bytes.size();
    if (out_bytes && bytes_capacity > 0) {
        const int to_copy = qMin(bytes_capacity, bytes.size());
        memcpy(out_bytes, bytes.constData(), to_copy);
    }
    const QString alt = fmt.property(QTextFormat::ImageAltText).toString();
    if (out_alt_wchars_needed) *out_alt_wchars_needed = alt.size();
    if (out_alt_utf16 && alt_capacity > 0) {
        const int to_copy = qMin(alt_capacity - 1, alt.size());
        alt.toWCharArray(out_alt_utf16);
        out_alt_utf16[to_copy] = L'\0';
    }
    return 1;
}

int SmqhEditor::setImageAltTextAt(int position, const wchar_t* alt_utf16)
{
    if (!m_edit || !m_edit->document()) return 0;
    QTextImageFormat fmt;
    QTextCursor cursor;
    if (!findImageFragmentAt(m_edit->document(), position, &fmt, nullptr, &cursor)) {
        return 0;
    }
    if (alt_utf16) {
        fmt.setProperty(QTextFormat::ImageAltText,
                        QString::fromWCharArray(alt_utf16));
    } else {
        fmt.clearProperty(QTextFormat::ImageAltText);
    }
    // mergeCharFormat is a no-op on image fragments (Qt keeps them
    // opaque); setCharFormat with the merged format works.
    QTextCharFormat cf = fmt;
    cursor.setCharFormat(cf);
    return 1;
}

int SmqhEditor::getParagraphStyleRanges(int* out_starts, int* out_ends, int capacity,
                                        wchar_t* out_names_utf16, int names_capacity,
                                        int* out_names_bytes_needed) const
{
    if (!m_edit || !m_edit->document()) {
        if (out_names_bytes_needed) *out_names_bytes_needed = 0;
        return 0;
    }
    QTextDocument* doc = m_edit->document();

    // First pass: compute count + required names buffer size.
    int range_count = 0;
    int names_wchars_needed = 0;
    for (QTextBlock b = doc->begin(); b != doc->end(); b = b.next()) {
        QString style = QStringLiteral("Normal");
        const QTextBlockFormat bf = b.blockFormat();
        const int level = bf.headingLevel();
        if (level >= 1 && level <= 9) {
            style = QStringLiteral("Heading %1").arg(level);
        } else {
            const QVariant sn = bf.property(QTextFormat::UserProperty);
            if (sn.isValid() && !sn.toString().isEmpty()) style = sn.toString();
        }
        range_count++;
        names_wchars_needed += style.size() + 1; // + NUL
    }
    names_wchars_needed += 1; // final trailing NUL
    if (out_names_bytes_needed) *out_names_bytes_needed = names_wchars_needed;

    if (capacity < range_count || names_capacity < names_wchars_needed
        || !out_starts || !out_ends || !out_names_utf16) {
        return range_count; // sizing query; caller checks capacity
    }

    // Second pass: fill.
    int i = 0;
    int name_offset = 0;
    for (QTextBlock b = doc->begin(); b != doc->end(); b = b.next()) {
        QString style = QStringLiteral("Normal");
        const QTextBlockFormat bf = b.blockFormat();
        const int level = bf.headingLevel();
        if (level >= 1 && level <= 9) {
            style = QStringLiteral("Heading %1").arg(level);
        } else {
            const QVariant sn = bf.property(QTextFormat::UserProperty);
            if (sn.isValid() && !sn.toString().isEmpty()) style = sn.toString();
        }
        const int start = b.position();
        const int end   = start + b.length() - 1; // b.length() includes trailing PS
        out_starts[i] = start;
        out_ends[i]   = end;
        // Copy style name + NUL into the concatenated buffer.
        const int name_len = style.size();
        style.toWCharArray(out_names_utf16 + name_offset);
        out_names_utf16[name_offset + name_len] = L'\0';
        name_offset += name_len + 1;
        ++i;
    }
    // Final trailing NUL to terminate the concatenated list.
    out_names_utf16[name_offset] = L'\0';
    return range_count;
}

int SmqhEditor::getParagraphLanguages(int* out_starts, int* out_ends, int capacity,
                                      wchar_t* out_tags_utf16, int tags_capacity,
                                      int* out_tags_wchars_needed) const
{
    if (!m_edit || !m_edit->document()) {
        if (out_tags_wchars_needed) *out_tags_wchars_needed = 0;
        return 0;
    }
    QTextDocument* doc = m_edit->document();
    int range_count = 0;
    int wchars_needed = 0;
    for (QTextBlock b = doc->begin(); b != doc->end(); b = b.next()) {
        const QString lang = b.blockFormat().property(kLanguageProperty).toString();
        if (lang.isEmpty()) continue;
        range_count++;
        wchars_needed += lang.size() + 1;
    }
    wchars_needed += 1; // final trailing NUL
    if (out_tags_wchars_needed) *out_tags_wchars_needed = wchars_needed;
    if (capacity < range_count || tags_capacity < wchars_needed
        || !out_starts || !out_ends || !out_tags_utf16) {
        return range_count; // sizing query
    }
    int i = 0;
    int offset = 0;
    for (QTextBlock b = doc->begin(); b != doc->end(); b = b.next()) {
        const QString lang = b.blockFormat().property(kLanguageProperty).toString();
        if (lang.isEmpty()) continue;
        out_starts[i] = b.position();
        out_ends[i] = b.position() + b.length() - 1;
        lang.toWCharArray(out_tags_utf16 + offset);
        out_tags_utf16[offset + lang.size()] = L'\0';
        offset += lang.size() + 1;
        ++i;
    }
    out_tags_utf16[offset] = L'\0';
    return range_count;
}

void SmqhEditor::setParagraphStyleName(const wchar_t* name)
{
    if (!m_edit) return;
    const QString n = QString::fromWCharArray(name ? name : L"");
    QTextCursor c = m_edit->textCursor();
    QTextBlockFormat bf = c.blockFormat();
    if (n.isEmpty()) {
        bf.clearProperty(QTextFormat::UserProperty);
    } else {
        bf.setProperty(QTextFormat::UserProperty, n);
    }
    c.setBlockFormat(bf);
}

void SmqhEditor::setBlockLanguage(const wchar_t* tag)
{
    if (!m_edit) return;
    const QString t = QString::fromWCharArray(tag ? tag : L"");
    QTextCursor c = m_edit->textCursor();
    QTextBlockFormat bf;
    if (t.isEmpty()) {
        // mergeBlockFormat can't clear a property; walk the selected blocks.
        QTextBlock b = m_edit->document()->findBlock(c.selectionStart());
        const QTextBlock last = m_edit->document()->findBlock(c.selectionEnd());
        for (; b.isValid(); b = b.next()) {
            QTextBlockFormat f = b.blockFormat();
            // Only paragraphs that have a language change (clearing a whole
            // book used to touch every paragraph).
            if (f.hasProperty(QTextFormat::UserProperty + 1)) {
                f.clearProperty(QTextFormat::UserProperty + 1);
                QTextCursor(b).setBlockFormat(f);
            }
            if (b == last) break;
        }
        return;
    }
    bf.setProperty(QTextFormat::UserProperty + 1, t);
    c.mergeBlockFormat(bf); // every paragraph the selection touches
}

void SmqhEditor::setBlockDirection(int rtl)
{
    if (!m_edit) return;
    QTextBlockFormat bf;
    bf.setLayoutDirection(rtl ? Qt::RightToLeft : Qt::LeftToRight);
    m_edit->textCursor().mergeBlockFormat(bf); // every paragraph the selection touches
}

void SmqhEditor::setListType(int list_type)
{
    if (!m_edit) return;
    QTextCursor c = m_edit->textCursor();
    // 0 = detach from any current list. Qt has no direct "remove
    // from list" API on QTextList; do it via a fresh block format.
    if (list_type <= 0) {
        QTextBlockFormat bf = c.blockFormat();
        bf.setObjectIndex(-1);
        c.setBlockFormat(bf);
        return;
    }
    QTextListFormat lf;
    switch (list_type) {
    case 1: lf.setStyle(QTextListFormat::ListDisc);       break;
    case 2: lf.setStyle(QTextListFormat::ListDecimal);    break;
    case 3: lf.setStyle(QTextListFormat::ListLowerAlpha); break;
    case 4: lf.setStyle(QTextListFormat::ListUpperAlpha); break;
    default:
        QTextBlockFormat bf = c.blockFormat();
        bf.setObjectIndex(-1);
        c.setBlockFormat(bf);
        return;
    }
    c.createList(lf);
}

// 96 DPI: 1 twip == 1/1440 inch, 1 pixel == 1/96 inch, so
// pixels = twips * 96 / 1440 = twips / 15.
static inline qreal twipsToPixels(int twips) { return qreal(twips) / qreal(15); }

void SmqhEditor::setLeftIndentTwips(int twips)
{
    if (!m_edit) return;
    QTextCursor c = m_edit->textCursor();
    QTextBlockFormat bf = c.blockFormat();
    bf.setLeftMargin(twipsToPixels(twips));
    bf.setProperty(kIndentLeftProperty, twips);
    c.setBlockFormat(bf);
}
void SmqhEditor::setSpaceBeforeTwips(int twips)
{
    if (!m_edit) return;
    QTextCursor c = m_edit->textCursor();
    QTextBlockFormat bf = c.blockFormat();
    bf.setTopMargin(twipsToPixels(twips));
    bf.setProperty(kSpaceBeforeProperty, twips);
    c.setBlockFormat(bf);
}
void SmqhEditor::setSpaceAfterTwips(int twips)
{
    if (!m_edit) return;
    QTextCursor c = m_edit->textCursor();
    QTextBlockFormat bf = c.blockFormat();
    bf.setBottomMargin(twipsToPixels(twips));
    bf.setProperty(kSpaceAfterProperty, twips);
    c.setBlockFormat(bf);
}

void SmqhEditor::setReadOnly(bool on)
{
    if (m_edit) m_edit->setReadOnly(on);
}
bool SmqhEditor::isReadOnly() const
{
    return m_edit ? m_edit->isReadOnly() : false;
}
int SmqhEditor::getSelectedText(wchar_t* buffer, int capacity) const
{
    if (!m_edit) return 0;
    QString s = m_edit->textCursor().selectedText();
    // See getTextRange for the strip-then-convert reasoning.
    s.replace(QChar('\r'), QString());
    s.replace(QChar(0x2029), QStringLiteral("\r\n"));
    const int needed = s.size();
    if (!buffer || capacity <= 0) return needed;
    const int to_copy = (needed < capacity - 1) ? needed : capacity - 1;
    s.toWCharArray(buffer);
    buffer[to_copy] = L'\0';
    return to_copy;
}

bool SmqhEditor::isDirty() const
{
    if (!m_edit || !m_edit->document()) return false;
    return m_edit->document()->isModified();
}
void SmqhEditor::markDirty()
{
    if (m_edit && m_edit->document()) m_edit->document()->setModified(true);
}
void SmqhEditor::markClean()
{
    if (m_edit && m_edit->document()) m_edit->document()->setModified(false);
}

// Qt leaves the cursor at the top of the document when it undoes or redoes a
// change to a table's shape, so those steps put it back themselves.
void SmqhEditor::undo()       { stepHistory(false); }
void SmqhEditor::redo()       { stepHistory(true); }

void SmqhEditor::stepHistory(bool redo)
{
    if (!m_edit) return;
    QTextDocument* doc = m_edit->document();
    int found = -1;
    for (int i = m_tableSteps.size() - 1; i >= 0 && found < 0; --i) {
        const TableStep& step = m_tableSteps.at(i);
        if (m_watchedDocument == doc && step.undone == redo && step.steps == doc->availableUndoSteps())
            found = i;
    }
    if (redo) m_edit->redo();
    else m_edit->undo();
    if (found < 0) return;
    TableStep& step = m_tableSteps[found];
    QTextCursor c(doc);
    c.setPosition(qBound(0, redo ? step.after : step.before, doc->characterCount() - 1));
    m_edit->setTextCursor(c);
    m_edit->ensureCursorVisible();
    // Where the history stands now, so that the way back is recognised too.
    step.undone = !redo;
    step.steps = doc->availableUndoSteps();
}

// Edit > Delete and its relatives (menus, context menu, Keyboard Manager):
// the editor is handed the very key press the keyboard would give it, so
// the edit, its undo step and what a screen reader hears are exactly the
// key's own.
void SmqhEditor::deleteAction(int action)
{
    if (!m_edit || m_edit->isReadOnly()) return;
    static const struct { int key; Qt::KeyboardModifiers mods; } keys[] = {
        { Qt::Key_Delete, Qt::NoModifier },
        { Qt::Key_Backspace, Qt::NoModifier },
        { Qt::Key_Delete, Qt::ControlModifier },
        { Qt::Key_Backspace, Qt::ControlModifier },
    };
    if (action < 0 || action > 3) return;
    QKeyEvent press(QEvent::KeyPress, keys[action].key, keys[action].mods);
    QCoreApplication::sendEvent(m_edit, &press);
    QKeyEvent release(QEvent::KeyRelease, keys[action].key, keys[action].mods);
    QCoreApplication::sendEvent(m_edit, &release);
}

// Character (inline) styles: a name on the selected text, kept as a
// character property. No selection: text typed next takes it.
void SmqhEditor::setCharStyle(const QString& name)
{
    if (!m_edit || m_edit->isReadOnly()) return;
    QTextCursor c = m_edit->textCursor();
    if (!c.hasSelection()) {
        QTextCharFormat f = m_edit->currentCharFormat();
        if (name.isEmpty()) f.clearProperty(kCharStyleProperty);
        else f.setProperty(kCharStyleProperty, name);
        m_edit->setCurrentCharFormat(f);
        return;
    }
    QTextDocument* doc = m_edit->document();
    const int s = c.selectionStart(), e = c.selectionEnd();
    c.beginEditBlock();
    if (!name.isEmpty()) {
        QTextCharFormat f;
        f.setProperty(kCharStyleProperty, name);
        c.mergeCharFormat(f);
    } else {
        // A property can't be cleared by merging: rewrite each piece's format.
        struct Piece { int start; int end; QTextCharFormat fmt; };
        QVector<Piece> pieces;
        for (QTextBlock b = doc->findBlock(s); b.isValid() && b.position() < e; b = b.next()) {
            for (auto it = b.begin(); !it.atEnd(); ++it) {
                const QTextFragment f = it.fragment();
                if (!f.isValid()) continue;
                const int fs = qMax(f.position(), s), fe = qMin(f.position() + f.length(), e);
                if (fe <= fs || !f.charFormat().hasProperty(kCharStyleProperty)) continue;
                QTextCharFormat cf = f.charFormat();
                cf.clearProperty(kCharStyleProperty);
                pieces.push_back({ fs, fe, cf });
            }
        }
        for (const Piece& p : pieces) {
            QTextCursor pc(doc);
            pc.joinPreviousEditBlock();
            pc.setPosition(p.start);
            pc.setPosition(p.end, QTextCursor::KeepAnchor);
            pc.setCharFormat(p.fmt);
            pc.endEditBlock();
        }
    }
    c.endEditBlock();
}

// Puts character styles on many stretches in one edit block, so one Undo takes them all off,
// using its own cursors so the user's caret and selection stay where they are.
int SmqhEditor::applyCharStyles(const QString& spec)
{
    if (!m_edit || m_edit->isReadOnly()) return 0;
    QTextDocument* doc = m_edit->document();
    const int length = qMax(0, doc->characterCount() - 1);
    int applied = 0;
    QTextCursor block(doc);
    block.beginEditBlock();
    const QStringList lines = spec.split(QLatin1Char('\n'), Qt::SkipEmptyParts);
    for (const QString& line : lines) {
        const QStringList parts = line.split(QLatin1Char('\t'));
        if (parts.size() < 3) continue;
        bool okStart = false, okEnd = false;
        const int s = qBound(0, parts[0].toInt(&okStart), length);
        const int e = qBound(0, parts[1].toInt(&okEnd), length);
        if (!okStart || !okEnd || e <= s) continue;
        const QString name = parts[2].trimmed();
        QTextCursor pc(doc);
        pc.setPosition(s);
        pc.setPosition(e, QTextCursor::KeepAnchor);
        if (!name.isEmpty()) {
            QTextCharFormat f;
            f.setProperty(kCharStyleProperty, name);
            pc.mergeCharFormat(f);
        } else {
            // A property can't be cleared by merging: rewrite each piece's format.
            struct Piece { int start; int end; QTextCharFormat fmt; };
            QVector<Piece> pieces;
            for (QTextBlock b = doc->findBlock(s); b.isValid() && b.position() < e; b = b.next()) {
                for (auto it = b.begin(); !it.atEnd(); ++it) {
                    const QTextFragment fr = it.fragment();
                    if (!fr.isValid()) continue;
                    const int fs = qMax(fr.position(), s), fe = qMin(fr.position() + fr.length(), e);
                    if (fe <= fs || !fr.charFormat().hasProperty(kCharStyleProperty)) continue;
                    QTextCharFormat cf = fr.charFormat();
                    cf.clearProperty(kCharStyleProperty);
                    pieces.push_back({ fs, fe, cf });
                }
            }
            for (const Piece& p : pieces) {
                QTextCursor rc(doc);
                rc.setPosition(p.start);
                rc.setPosition(p.end, QTextCursor::KeepAnchor);
                rc.setCharFormat(p.fmt);
            }
        }
        ++applied;
    }
    block.endEditBlock();
    return applied;
}

// Puts mark `id` (a comment's id or a bookmark's name: the property
// UserProperty + `offset`) on the selection; an empty id takes it off.
void SmqhEditor::setMark(int offset, const QString& id)
{
    const int property = QTextFormat::UserProperty + offset;
    if (!m_edit || m_edit->isReadOnly()) return;
    QTextCursor c = m_edit->textCursor();
    if (!c.hasSelection()) return;
    QTextDocument* doc = m_edit->document();
    const int s = c.selectionStart(), e = c.selectionEnd();
    c.beginEditBlock();
    if (!id.isEmpty()) {
        QTextCharFormat f;
        f.setProperty(property, id);
        c.mergeCharFormat(f);
    } else {
        struct Piece { int start; int end; QTextCharFormat fmt; };
        QVector<Piece> pieces;
        for (QTextBlock b = doc->findBlock(s); b.isValid() && b.position() < e; b = b.next()) {
            for (auto it = b.begin(); !it.atEnd(); ++it) {
                const QTextFragment f = it.fragment();
                if (!f.isValid()) continue;
                const int fs = qMax(f.position(), s), fe = qMin(f.position() + f.length(), e);
                if (fe <= fs || !f.charFormat().hasProperty(property)) continue;
                QTextCharFormat cf = f.charFormat();
                cf.clearProperty(property);
                pieces.push_back({ fs, fe, cf });
            }
        }
        for (const Piece& p : pieces) {
            QTextCursor pc(doc);
            pc.joinPreviousEditBlock();
            pc.setPosition(p.start);
            pc.setPosition(p.end, QTextCursor::KeepAnchor);
            pc.setCharFormat(p.fmt);
            pc.endEditBlock();
        }
    }
    c.endEditBlock();
}


// ---- printing ----
namespace {
constexpr int kPrintDomProperty = QTextFormat::UserProperty + 9;
}

int SmqhEditor::printBegin(int dpiX, int dpiY, int wpx, int hpx)
{
    printEnd();
    if (!m_edit || wpx < 16 || hpx < 16) return 0;
    m_printDoc.reset(m_edit->document()->clone());
    QTextDocument* doc = m_printDoc.get();
    // The editor's own margin is the editor's; the page margins are the
    // printer's. Page breaks (a paragraph that is only form feeds) become
    // real breaks before the next paragraph.
    doc->setDocumentMargin(0);
    {
        // Grey smoothing, not coloured (ClearType) fringes: the drawing is scaled for
        // the preview and the printer's own pixels are not an LCD's.
        QFont f = doc->defaultFont();
        f.setStyleStrategy(QFont::StyleStrategy(f.styleStrategy() | QFont::NoSubpixelAntialias));
        doc->setDefaultFont(f);
    }
    QVector<QTextBlock> breaks;
    for (QTextBlock b = doc->begin(); b.isValid(); b = b.next()) {
        const QString t = b.text();
        bool onlyFeeds = !t.isEmpty();
        for (const QChar c : t) if (c != QChar(0x0C)) { onlyFeeds = false; break; }
        if (onlyFeeds) breaks.push_back(b);
    }
    // Mark the paragraph after each break with its document page, then drop the
    // form-feed paragraphs (the last first, so earlier ones stay valid).
    QVector<int> afterPositions;
    for (const QTextBlock& b : breaks) afterPositions.push_back(b.position());
    for (int i = breaks.size() - 1; i >= 0; --i) {
        QTextCursor c(doc);
        c.setPosition(afterPositions[i]);
        QTextBlock b = c.block();
        QTextCursor d(b);
        const bool last = !b.next().isValid();
        if (last) {
            d.movePosition(QTextCursor::EndOfBlock, QTextCursor::KeepAnchor);
            d.removeSelectedText();
            continue;
        }
        d.setPosition(b.next().position(), QTextCursor::KeepAnchor);
        d.removeSelectedText();
        QTextBlock after = doc->findBlock(afterPositions[i]);
        if (after.isValid()) {
            QTextCursor e(after);
            QTextBlockFormat bf = e.blockFormat();
            bf.setPageBreakPolicy(QTextFormat::PageBreak_AlwaysBefore);
            bf.setProperty(kPrintDomProperty, qMax(i + 1, bf.property(kPrintDomProperty).toInt()));
            e.setBlockFormat(bf);
        }
    }
    // Which document page each paragraph is on.
    m_printBlockDom.clear();
    int dom = 0;
    for (QTextBlock b = doc->begin(); b.isValid(); b = b.next()) {
        const QVariant v = b.blockFormat().property(kPrintDomProperty);
        if (v.isValid()) dom = v.toInt();
        m_printBlockDom.push_back(dom);
    }
    // A picture wider or taller than the printed area is scaled down to fit it
    // (a scanned page, say), keeping its proportions - on screen it would be
    // cropped. Sizes are in 96 dpi units; the layout scales them with the device.
    {
        const double maxW = wpx * 96.0 / qMax(1, dpiX);
        const double maxH = hpx * 96.0 / qMax(1, dpiY);
        struct Fit { int pos; int len; QTextImageFormat fmt; };
        QVector<Fit> fits;
        for (QTextBlock b = doc->begin(); b.isValid(); b = b.next()) {
            for (auto it = b.begin(); !it.atEnd(); ++it) {
                const QTextFragment f = it.fragment();
                if (!f.isValid() || !f.charFormat().isImageFormat()) continue;
                QTextImageFormat fmt = f.charFormat().toImageFormat();
                double w = fmt.width(), h = fmt.height();
                if (w <= 0 || h <= 0) {
                    const QVariant res = doc->resource(QTextDocument::ImageResource, QUrl(fmt.name()));
                    QSize size;
                    if (res.metaType().id() == QMetaType::QByteArray) {
                        QBuffer buf; buf.setData(res.toByteArray()); buf.open(QIODevice::ReadOnly);
                        size = QImageReader(&buf).size();
                    } else if (res.metaType().id() == QMetaType::QImage) {
                        size = res.value<QImage>().size();
                    }
                    if (!size.isValid()) continue;
                    w = size.width(); h = size.height();
                }
                const double k = qMin(1.0, qMin(maxW / w, maxH / h));
                if (k >= 1.0) { if (fmt.width() <= 0) continue; else continue; }
                fmt.setWidth(w * k);
                fmt.setHeight(h * k);
                fits.push_back({ f.position(), f.length(), fmt });
            }
        }
        for (const Fit& fit : fits) {
            QTextCursor c(doc);
            c.setPosition(fit.pos);
            c.setPosition(fit.pos + fit.len, QTextCursor::KeepAnchor);
            c.setCharFormat(fit.fmt);
        }
    }
    // The device the document is laid out for: fonts and images scale with its resolution.
    m_printDevice.reset(new QImage(1, 1, QImage::Format_RGB32));
    m_printDevice->setDotsPerMeterX(int(dpiX / 0.0254));
    m_printDevice->setDotsPerMeterY(int(dpiY / 0.0254));
    doc->documentLayout()->setPaintDevice(m_printDevice.get());
    doc->setPageSize(QSizeF(wpx, hpx));
    m_printPageW = wpx;
    m_printPageH = hpx;
    return qMax(1, doc->pageCount());
}

int SmqhEditor::printPageDomIndex(int page) const
{
    if (!m_printDoc || m_printPageH <= 0) return 0;
    const QPointF top(0, double(page) * m_printPageH + 1);
    const int pos = m_printDoc->documentLayout()->hitTest(top, Qt::FuzzyHit);
    const int n = m_printDoc->findBlock(qMax(0, pos)).blockNumber();
    if (n < 0 || n >= int(m_printBlockDom.size())) return 0;
    return m_printBlockDom[size_t(n)];
}

bool SmqhEditor::printRender(int page, int srcY, int srcH, int outW, int outH, unsigned char* bgra)
{
    if (!m_printDoc || !bgra || outW <= 0 || outH <= 0 || srcH <= 0) return false;
    QImage out(bgra, outW, outH, outW * 4, QImage::Format_ARGB32_Premultiplied);
    out.fill(Qt::white);
    const bool oneToOne = (outW == m_printPageW && outH == srcH);
    // Text is always drawn at full size, never through a scaling painter, which
    // smooths it with coloured (ClearType) fringes; a smaller output (the
    // preview's) is that drawing shrunk, a band at a time.
    const int band = 256;
    const double ky = double(outH) / srcH;
    for (int y = 0; y < srcH; y += band) {
        const int h = qMin(band, srcH - y);
        QImage tile(m_printPageW, h, QImage::Format_ARGB32_Premultiplied);
        tile.fill(Qt::white);
        {
            QPainter p(&tile);
            p.setRenderHint(QPainter::TextAntialiasing, true);
            p.setRenderHint(QPainter::SmoothPixmapTransform, true);
            const double top = double(page) * m_printPageH + srcY + y;
            p.translate(0, -top);
            QAbstractTextDocumentLayout::PaintContext ctx;
            ctx.clip = QRectF(0, top, m_printPageW, h);
            // Paper is white and ink is black, whatever colour scheme the editor is in.
            ctx.palette.setColor(QPalette::Text, Qt::black);
            ctx.palette.setColor(QPalette::Base, Qt::white);
            m_printDoc->documentLayout()->draw(&p, ctx);
        }
        if (oneToOne) {
            memcpy(bgra + size_t(y) * outW * 4, tile.constBits(), size_t(h) * outW * 4);
            continue;
        }
        const int destTop = int(std::lround(y * ky));
        const int destBottom = int(std::lround((y + h) * ky));
        const int destH = qMax(1, qMin(outH, destBottom) - destTop);
        if (destTop >= outH) break;
        const QImage shrunk = tile.scaled(outW, destH, Qt::IgnoreAspectRatio, Qt::SmoothTransformation);
        memcpy(bgra + size_t(destTop) * outW * 4, shrunk.constBits(), size_t(destH) * outW * 4);
    }
    return true;
}

void SmqhEditor::printEnd()
{
    m_printDoc.reset();
    m_printDevice.reset();
    m_printBlockDom.clear();
    m_printPageH = m_printPageW = 0;
}

// Puts a hyperlink to `url` on the selection (drawn blue and underlined); an
// empty `url` takes it off.
void SmqhEditor::setLink(const QString& url)
{
    if (!m_edit || m_edit->isReadOnly()) return;
    QTextCursor c = m_edit->textCursor();
    if (!c.hasSelection()) return;
    QTextDocument* doc = m_edit->document();
    const int s = c.selectionStart(), e = c.selectionEnd();
    struct Piece { int start; int end; QTextCharFormat fmt; };
    QVector<Piece> pieces;
    for (QTextBlock b = doc->findBlock(s); b.isValid() && b.position() < e; b = b.next()) {
        for (auto it = b.begin(); !it.atEnd(); ++it) {
            const QTextFragment f = it.fragment();
            if (!f.isValid()) continue;
            const int fs = qMax(f.position(), s), fe = qMin(f.position() + f.length(), e);
            if (fe <= fs) continue;
            QTextCharFormat cf = f.charFormat();
            if (url.isEmpty()) {
                if (!cf.hasProperty(kLinkProperty)) continue;
                cf.clearProperty(kLinkProperty);
                styleAsLink(cf, false);
            } else {
                cf.setProperty(kLinkProperty, url);
                styleAsLink(cf, true);
            }
            pieces.push_back({ fs, fe, cf });
        }
    }
    c.beginEditBlock();
    for (const Piece& p : pieces) {
        QTextCursor pc(doc);
        pc.joinPreviousEditBlock();
        pc.setPosition(p.start);
        pc.setPosition(p.end, QTextCursor::KeepAnchor);
        pc.setCharFormat(p.fmt);
        pc.endEditBlock();
    }
    c.endEditBlock();
}

// Replaces the selection with `text` as a hyperlink to `url`. Text typed
// straight after it is not part of the link.
void SmqhEditor::insertLink(const QString& url, const QString& text)
{
    if (!m_edit || m_edit->isReadOnly() || text.isEmpty()) return;
    QTextCursor c = m_edit->textCursor();
    c.beginEditBlock();
    QTextCharFormat base = c.charFormat();
    base.clearProperty(kLinkProperty);
    styleAsLink(base, false);
    QTextCharFormat f = base;
    f.setProperty(kLinkProperty, url);
    styleAsLink(f, true);
    c.insertText(text, f);
    c.endEditBlock();
    c.setCharFormat(base);
    m_edit->setTextCursor(c);
    m_edit->setCurrentCharFormat(base);
}

// "start\tend\tid\n" for every stretch of text with mark `offset`.
QString SmqhEditor::markRanges(int offset) const
{
    const int property = QTextFormat::UserProperty + offset;
    QString out;
    if (!m_edit) return out;
    int runStart = -1, runEnd = -1;
    QString runId;
    auto flush = [&]() {
        if (!runId.isEmpty() && runEnd > runStart)
            out += QStringLiteral("%1\t%2\t%3\n").arg(runStart).arg(runEnd).arg(runId);
        runId.clear();
    };
    for (QTextBlock b = m_edit->document()->begin(); b.isValid(); b = b.next()) {
        for (auto it = b.begin(); !it.atEnd(); ++it) {
            const QTextFragment f = it.fragment();
            if (!f.isValid()) continue;
            const QString id = f.charFormat().property(property).toString();
            const int fs = f.position(), fe = f.position() + f.length();
            if (!id.isEmpty() && id == runId && fs <= runEnd + 1) {
                runEnd = fe;
            } else {
                flush();
                if (!id.isEmpty()) { runId = id; runStart = fs; runEnd = fe; }
            }
        }
    }
    flush();
    return out;
}

// Mark `offset` on the character at `position` (empty if none).
QString SmqhEditor::markAt(int offset, int position) const
{
    if (!m_edit) return QString();
    QTextDocument* doc = m_edit->document();
    if (position < 0 || position >= doc->characterCount() - 1) return QString();
    QTextCursor c(doc);
    c.setPosition(position + 1);
    return c.charFormat().property(QTextFormat::UserProperty + offset).toString();
}

// The table cell at `position`: "row\tcolumn\trows\tcolumns\theaderRows\t
// header text\tcell text" (row and column from 0; the header text is the
// column's header cell's, empty in a header row), or empty outside tables.
QString SmqhEditor::tableCellInfo(int position) const
{
    if (!m_edit) return QString();
    QTextDocument* doc = m_edit->document();
    QTextCursor c(doc);
    c.setPosition(qBound(0, position, doc->characterCount() - 1));
    QTextTable* table = c.currentTable();
    if (!table) return QString();
    const QTextTableCell cell = table->cellAt(c);
    if (!cell.isValid()) return QString();
    auto cellText = [&](const QTextTableCell& tc) {
        QTextCursor sel = tc.firstCursorPosition();
        sel.setPosition(tc.lastCursorPosition().position(), QTextCursor::KeepAnchor);
        return sel.selectedText().replace(QChar::ParagraphSeparator, QLatin1Char(' ')).simplified();
    };
    const int headers = qBound(0, table->format().headerRowCount(), table->rows());
    QString header;
    if (cell.row() >= headers && headers > 0) header = cellText(table->cellAt(headers - 1, cell.column()));
    // Then: columns and rows the cell covers, its horizontal alignment (0 left,
    // 1 centre, 2 right, 3 justified), its vertical one (0 top, 1 middle,
    // 2 bottom) and the text of the first cell of its row (the row's header).
    const Qt::Alignment al = cell.firstCursorPosition().blockFormat().alignment() & Qt::AlignHorizontal_Mask;
    const int horizontal = (al & Qt::AlignHCenter) ? 1 : (al & Qt::AlignRight) ? 2 : (al & Qt::AlignJustify) ? 3 : 0;
    const auto va = cell.format().verticalAlignment();
    const int vertical = va == QTextCharFormat::AlignMiddle ? 1 : va == QTextCharFormat::AlignBottom ? 2 : 0;
    const QString rowHeader = cell.column() > 0 ? cellText(table->cellAt(cell.row(), 0)) : QString();
    auto oneLine = [](QString s) { return s.replace(QLatin1Char('\t'), QLatin1Char(' ')).replace(QLatin1Char('\n'), QLatin1Char(' ')).replace(QLatin1Char('\r'), QLatin1Char(' ')); };
    const QTextTableFormat tf = table->format();
    // Then: the width of the cell's column in twips (0 when the contents decide),
    // the table's alignment (0 left, 1 centre, 2 right), 1 when it has borders,
    // and the cell's background colour as RRGGBB (empty for none).
    const QList<QTextLength> widthList = tf.columnWidthConstraints();
    const QTextLength columnWidth = cell.column() < widthList.size() ? widthList[cell.column()] : QTextLength();
    const int widthTwips = columnWidth.type() == QTextLength::FixedLength ? qRound(columnWidth.rawValue() * 15) : 0;
    const int tableAlign = (tf.alignment() & Qt::AlignHCenter) ? 1 : (tf.alignment() & Qt::AlignRight) ? 2 : 0;
    const QBrush shadeBrush = cell.format().background();
    const QString shade = shadeBrush.style() == Qt::NoBrush ? QString() : shadeBrush.color().name().mid(1).toUpper();
    return QStringLiteral("%1\t%2\t%3\t%4\t%5\t%6\t%7\t%8\t%9\t%10\t%11\t%12\t%13\t%14\t%15\t%16\t%17\t%18\t%19")
        .arg(cell.row()).arg(cell.column()).arg(table->rows()).arg(table->columns()).arg(headers)
        .arg(header, cellText(cell))
        .arg(cell.columnSpan()).arg(cell.rowSpan()).arg(horizontal).arg(vertical).arg(rowHeader)
        .arg(oneLine(tf.property(kTableTitleProperty).toString()), oneLine(tf.property(kTableDescriptionProperty).toString()))
        .arg(tf.property(kTableFirstColumnProperty).toBool() ? 1 : 0)
        .arg(widthTwips).arg(tableAlign).arg(tf.border() > 0 ? 1 : 0).arg(shade);
}

// Table Properties: the title, description and first-column flag of the
// table the cursor is in, and (when `headerRows` is not negative) how many of
// its first rows are header rows. 1 done, 0 not in a table, -1 read only,
// -3 more header rows than the table has.
int SmqhEditor::setTableProperties(const QString& title, const QString& description, bool firstColumn, int headerRows, int alignment, int borders)
{
    if (!m_edit) return 0;
    const QTextCursor c = m_edit->textCursor();
    QTextTable* table = c.currentTable();
    if (!table) return 0;
    if (m_edit->isReadOnly()) return -1;
    if (headerRows > table->rows()) return -3;
    QTextTableFormat format = table->format();
    if (title.isEmpty()) format.clearProperty(kTableTitleProperty); else format.setProperty(kTableTitleProperty, title);
    if (description.isEmpty()) format.clearProperty(kTableDescriptionProperty); else format.setProperty(kTableDescriptionProperty, description);
    if (firstColumn) format.setProperty(kTableFirstColumnProperty, true); else format.clearProperty(kTableFirstColumnProperty);
    if (headerRows >= 0) format.setHeaderRowCount(headerRows);
    if (alignment >= 0) format.setAlignment(alignment == 1 ? Qt::AlignHCenter : alignment == 2 ? Qt::AlignRight : Qt::AlignLeft);
    if (borders >= 0) format.setBorder(borders ? 1 : 0);
    const int before = c.position();
    table->setFormat(format);
    recordTableStep(before, before);
    return 1;
}

// Tab / Shift+Tab in a table: the cursor to the start of the next (or
// previous) cell; Tab in the last cell adds a row first, as Word does.
// False when the cursor isn't in a table (or is in its first cell, going
// back).
bool SmqhEditor::moveToCell(bool forward)
{
    if (!m_edit) return false;
    QTextCursor c = m_edit->textCursor();
    QTextTable* table = c.currentTable();
    if (!table) return false;
    const QTextTableCell cell = table->cellAt(c);
    if (!cell.isValid()) return false;
    int row = cell.row(), column = cell.column();
    if (forward) {
        column += cell.columnSpan();
        if (column >= table->columns()) { column = 0; row += cell.rowSpan(); }
        if (row >= table->rows()) {
            if (m_edit->isReadOnly()) return false;
            table->appendRows(1);
            row = table->rows() - 1;
            column = 0;
        }
    } else {
        if (column > 0) {
            --column;
        } else if (row > 0) {
            --row;
            column = table->columns() - 1;
        } else {
            return false;
        }
    }
    const QTextTableCell target = table->cellAt(row, column);
    if (!target.isValid()) return false;
    m_edit->setTextCursor(target.firstCursorPosition());
    return true;
}

// Ctrl+Alt+arrow in a table: the cursor to the start of the cell to the
// left (1), right (2), above (3) or below (4). False at the table's edge (or
// outside a table).
bool SmqhEditor::moveCellDirection(int direction)
{
    if (!m_edit) return false;
    QTextCursor c = m_edit->textCursor();
    QTextTable* table = c.currentTable();
    if (!table) return false;
    const QTextTableCell cell = table->cellAt(c);
    if (!cell.isValid()) return false;
    int row = cell.row(), column = cell.column();
    switch (direction) {
    case 1: column -= 1; break;
    case 2: column += cell.columnSpan(); break;
    case 3: row -= 1; break;
    case 4: row += cell.rowSpan(); break;
    default: return false;
    }
    if (row < 0 || column < 0 || row >= table->rows() || column >= table->columns()) return false;
    const QTextTableCell target = table->cellAt(row, column);
    if (!target.isValid()) return false;
    m_edit->setTextCursor(target.firstCursorPosition());
    return true;
}

namespace {

// Gives a new table cell the look of its neighbour `from`: the cell's shading
// and padding, its alignment and direction, and the font typing in it will
// use. Links, comments, equations and other marks are not carried over.
void copyCellLook(const QTextTableCell& from, QTextTableCell to)
{
    QTextCharFormat cellFormat = from.format();
    cellFormat.clearProperty(QTextFormat::TableCellRowSpan);
    cellFormat.clearProperty(QTextFormat::TableCellColumnSpan);
    to.setFormat(cellFormat);

    const QTextBlock source = from.firstCursorPosition().block();
    QTextCursor target = to.firstCursorPosition();
    const QTextBlockFormat sourceBlock = source.blockFormat();
    QTextBlockFormat block = target.blockFormat();
    if (sourceBlock.hasProperty(QTextFormat::BlockAlignment)) block.setAlignment(sourceBlock.alignment());
    if (sourceBlock.hasProperty(QTextFormat::LayoutDirection)) block.setLayoutDirection(sourceBlock.layoutDirection());
    target.setBlockFormat(block);

    const auto first = source.begin();
    const QTextCharFormat text = !first.atEnd() && first.fragment().isValid() ? first.fragment().charFormat()
                                                                             : source.charFormat();
    if (text.isAnchor() || text.isImageFormat()) return;
    bool marked = false;
    const auto properties = text.properties();
    for (auto it = properties.constBegin(); it != properties.constEnd(); ++it)
        if (it.key() >= QTextFormat::UserProperty) marked = true;
    QTextCharFormat look;
    for (const int property : { int(QTextFormat::FontFamilies), int(QTextFormat::FontPointSize),
                                int(QTextFormat::FontPixelSize), int(QTextFormat::FontSizeAdjustment),
                                int(QTextFormat::FontWeight), int(QTextFormat::FontItalic),
                                int(QTextFormat::ForegroundBrush) }) {
        // A character style (a mark) brings its own colour and slant.
        if (marked && (property == QTextFormat::ForegroundBrush || property == QTextFormat::FontItalic)) continue;
        if (text.hasProperty(property)) look.setProperty(property, text.property(property));
    }
    if (!look.isEmpty()) target.mergeBlockCharFormat(look);
}

bool cellIsEmpty(const QTextTableCell& cell)
{
    return cell.firstPosition() == cell.lastPosition();
}

void emptyCell(const QTextTableCell& cell)
{
    if (cellIsEmpty(cell)) return;
    QTextCursor c = cell.firstCursorPosition();
    c.setPosition(cell.lastPosition(), QTextCursor::KeepAnchor);
    c.removeSelectedText();
}

// What is in `from` - text with its formatting and marks, pictures, shading -
// put into `to` in place of what was there. `from` keeps its copy.
void copyCellContents(const QTextTableCell& from, QTextTableCell to)
{
    emptyCell(to);
    QTextCharFormat cellFormat = from.format();
    cellFormat.clearProperty(QTextFormat::TableCellRowSpan);
    cellFormat.clearProperty(QTextFormat::TableCellColumnSpan);
    to.setFormat(cellFormat);

    QTextCursor source = from.firstCursorPosition();
    const QTextBlockFormat block = source.blockFormat();
    const QTextCharFormat typing = source.blockCharFormat();
    source.setPosition(from.lastPosition(), QTextCursor::KeepAnchor);
    QTextCursor target = to.firstCursorPosition();
    if (source.hasSelection()) target.insertFragment(source.selection());
    // The first paragraph's own format doesn't come with a fragment.
    QTextCursor first = to.firstCursorPosition();
    first.setBlockFormat(block);
    QTextCharFormat look = typing;
    look.clearProperty(QTextFormat::ObjectType);
    look.clearProperty(QTextFormat::ObjectIndex);
    look.clearProperty(QTextFormat::TableCellRowSpan);
    look.clearProperty(QTextFormat::TableCellColumnSpan);
    if (cellIsEmpty(to) && !look.isEmpty()) first.mergeBlockCharFormat(look);
}

} // namespace

// Insert rows above (1) / below (2) or columns left (3) / right (4) of the
// cursor's cell, or of the selected cells and as many as they cover, in one
// undo step. Rows put above or between header rows are header rows too, so
// the column headers stay what they were. The cursor ends in the first new
// cell, in the column (or row) it was in. Returns how many were inserted, 0
// outside a table, -1 if read-only.
int SmqhEditor::tableCommand(int where, int a, int b)
{
    if (!m_edit || where < 1 || where > 66) return 0;
    if (where >= 50) return tableAction(where, a, b);
    if (where == 48) return splitTableAtRow();
    if (where >= 43) return tableGo(where, a, b);
    if (where >= 35) return where <= 39 || where == 42 ? pasteTableParts(where) : cutTableLines(where);
    if (where >= 16) return tableAction(where, a, b);
    if (where >= 11) return deleteInTable(where);
    if (where >= 7) return selectInTable(where);
    if (where > 4) return insertTableCells(where == 6);
    const QTextCursor c = m_edit->textCursor();
    QTextTable* table = c.currentTable();
    if (!table) return 0;
    const QTextTableCell cell = table->cellAt(c);
    if (!cell.isValid()) return 0;
    if (m_edit->isReadOnly()) return -1;
    const int before = c.position(); // c itself moves with the insert

    const bool rows = where <= 2;
    const bool after = where == 2 || where == 4;
    const int row = cell.row(), column = cell.column();
    int start = rows ? row : column;
    int span = rows ? cell.rowSpan() : cell.columnSpan();
    int count = 1;
    int selRow = -1, selRows = 0, selColumn = -1, selColumns = 0;
    c.selectedTableCells(&selRow, &selRows, &selColumn, &selColumns);
    if (selRow >= 0 && selColumn >= 0 && selRows > 0 && selColumns > 0) {
        start = rows ? selRow : selColumn;
        span = count = rows ? selRows : selColumns;
    }
    const int at = after ? start + span : start;
    const int headers = qBound(0, table->format().headerRowCount(), table->rows());
    const bool newHeader = rows && headers > 0 && at < headers;

    QTextCursor edit(m_edit->document());
    edit.beginEditBlock();
    if (rows) {
        if (at >= table->rows()) table->appendRows(count);
        else table->insertRows(at, count);
    } else {
        if (at >= table->columns()) table->appendColumns(count);
        else table->insertColumns(at, count);
    }

    QTextTableFormat format = table->format();
    bool formatChanged = false;
    if (rows) {
        const int wanted = newHeader ? headers + count : headers;
        if (format.headerRowCount() != wanted) {
            format.setHeaderRowCount(wanted);
            formatChanged = true;
        }
    } else {
        auto widths = format.columnWidthConstraints();
        if (!widths.isEmpty() && widths.size() < table->columns()) {
            for (int i = 0; i < count; ++i) widths.insert(qMin<qsizetype>(at, widths.size()), QTextLength());
            format.setColumnWidthConstraints(widths);
            formatChanged = true;
        }
    }
    if (formatChanged) table->setFormat(format);

    // The line the new ones take their look from: the one they were put next
    // to - but a body row below the header takes the first body row's (or
    // nothing, when there is none).
    int reference = after ? at - 1 : at + count;
    if (rows && !newHeader && reference < headers) reference = at + count;
    const int lines = rows ? table->columns() : table->rows();
    if (reference >= 0 && reference < (rows ? table->rows() : table->columns())) {
        for (int line = at; line < at + count; ++line) {
            for (int i = 0; i < lines; ++i) {
                const int r = rows ? line : i, col = rows ? i : line;
                const QTextTableCell target = table->cellAt(r, col);
                if (!target.isValid() || target.row() != r || target.column() != col) continue; // merged
                const QTextTableCell source = rows ? table->cellAt(reference, i) : table->cellAt(i, reference);
                if (source.isValid()) copyCellLook(source, target);
            }
        }
    }
    const QTextTableCell target = rows ? table->cellAt(at, column) : table->cellAt(row, at);
    edit.endEditBlock();

    if (target.isValid()) {
        m_edit->setTextCursor(target.firstCursorPosition());
        m_edit->ensureCursorVisible();
        recordTableStep(before, target.firstPosition());
    }
    return count;
}

// Remembers the cursor on either side of the table change just made, for Undo
// and Redo (see stepHistory).
void SmqhEditor::recordTableStep(int before, int after)
{
    QTextDocument* doc = m_edit->document();
    if (m_watchedDocument != doc) {
        m_watchedDocument = doc;
        m_tableSteps.clear();
        // A new change throws away what could have been redone.
        connect(doc, &QTextDocument::undoCommandAdded, this, [this]() {
            m_tableSteps.removeIf([](const TableStep& step) { return step.undone; });
        });
    }
    if (m_tableSteps.size() >= 100) m_tableSteps.removeFirst();
    m_tableSteps.append({ doc->availableUndoSteps(), before, after });
}

// Empty cells where the selected cells (else the cursor's) are, as Word's
// Insert Cells: what was there and after it moves right in its row, or down in
// its column. A Qt table stays rectangular, so empty cells at the end are used
// up, and columns (or rows) are added when those aren't enough.
int SmqhEditor::insertTableCells(bool down)
{
    if (!m_edit) return 0;
    const QTextCursor c = m_edit->textCursor();
    QTextTable* table = c.currentTable();
    if (!table) return 0;
    const QTextTableCell cell = table->cellAt(c);
    if (!cell.isValid()) return 0;
    if (m_edit->isReadOnly()) return -1;
    const int before = c.position();

    int row = cell.row(), column = cell.column(), rows = 1, columns = 1;
    int selRow = -1, selRows = 0, selColumn = -1, selColumns = 0;
    c.selectedTableCells(&selRow, &selRows, &selColumn, &selColumns);
    if (selRow >= 0 && selColumn >= 0 && selRows > 0 && selColumns > 0) {
        row = selRow;
        rows = selRows;
        column = selColumn;
        columns = selColumns;
    }
    if (down && row < qBound(0, table->format().headerRowCount(), table->rows())) return -3;

    // A "line" is a column when shifting down and a row when shifting right;
    // `along` counts the cells within it.
    const int firstLine = down ? column : row;
    const int lines = down ? columns : rows;
    const int start = down ? row : column;
    const int count = down ? rows : columns;
    int length = down ? table->rows() : table->columns();
    auto cellOf = [&](int line, int along) {
        return down ? table->cellAt(along, line) : table->cellAt(line, along);
    };
    for (int line = firstLine; line < firstLine + lines; ++line) {
        for (int along = start; along < length; ++along) {
            const QTextTableCell one = cellOf(line, along);
            if (!one.isValid() || one.rowSpan() > 1 || one.columnSpan() > 1) return -2;
        }
    }
    // How many columns (rows) must be added: enough that the last `count`
    // cells of every line affected are empty.
    int grow = 0;
    for (int line = firstLine; line < firstLine + lines; ++line) {
        int spare = 0;
        while (spare < count && length - 1 - spare >= start && cellIsEmpty(cellOf(line, length - 1 - spare)))
            ++spare;
        grow = qMax(grow, count - spare);
    }

    QTextCursor edit(m_edit->document());
    edit.beginEditBlock();
    if (grow > 0) {
        if (down) table->appendRows(grow);
        else table->appendColumns(grow);
        const int others = down ? table->columns() : table->rows();
        for (int line = 0; line < others; ++line) {
            for (int along = length; along < length + grow; ++along) {
                const QTextTableCell target = cellOf(line, along);
                const QTextTableCell source = cellOf(line, length - 1);
                // A header cell's bold is not for the body rows added below it.
                if (target.isValid() && source.isValid()
                    && !(down && length <= table->format().headerRowCount()))
                    copyCellLook(source, target);
            }
        }
        length += grow;
    }
    for (int line = firstLine; line < firstLine + lines; ++line) {
        for (int along = length - 1; along >= start + count; --along)
            copyCellContents(cellOf(line, along - count), cellOf(line, along));
        for (int along = start; along < start + count && along < length; ++along)
            emptyCell(cellOf(line, along));
    }
    edit.endEditBlock();

    const QTextTableCell target = table->cellAt(row, column);
    if (target.isValid()) {
        m_edit->setTextCursor(target.firstCursorPosition());
        m_edit->ensureCursorVisible();
        recordTableStep(before, target.firstPosition());
    }
    return rows * columns;
}

namespace {

// The rows and columns the selected cells cover, else those of the cell at
// `c` (more than one of each only for a merged cell).
struct CellBlock {
    int row, rows, column, columns;
};

CellBlock cellBlock(const QTextCursor& c, const QTextTableCell& cell)
{
    CellBlock block { cell.row(), cell.rowSpan(), cell.column(), cell.columnSpan() };
    int row = -1, rows = 0, column = -1, columns = 0;
    c.selectedTableCells(&row, &rows, &column, &columns);
    if (row >= 0 && column >= 0 && rows > 0 && columns > 0) block = { row, rows, column, columns };
    return block;
}

} // namespace

// Selects the cursor's cell (7), row (8), column (9) or table (10), or every
// row or column the selected cells cover. Returns how many cells that is; -4
// for one blank cell, which has nothing to select.
int SmqhEditor::selectInTable(int what)
{
    const QTextCursor c = m_edit->textCursor();
    QTextTable* table = c.currentTable();
    if (!table) return 0;
    const QTextTableCell cell = table->cellAt(c);
    if (!cell.isValid()) return 0;
    CellBlock b = cellBlock(c, cell);
    if (what == 7) b = { cell.row(), 1, cell.column(), 1 };
    if (what == 9 || what == 10) { b.row = 0; b.rows = table->rows(); }
    if (what == 8 || what == 10) { b.column = 0; b.columns = table->columns(); }
    const QTextTableCell from = table->cellAt(b.row, b.column);
    const QTextTableCell to = table->cellAt(b.row + b.rows - 1, b.column + b.columns - 1);
    if (!from.isValid() || !to.isValid()) return 0;
    const bool one = from.firstPosition() == to.firstPosition();
    if (one && from.firstPosition() == from.lastPosition()) return -4;
    QTextCursor selection(m_edit->document());
    selection.setPosition(from.firstPosition());
    // Across cells Qt selects the whole rectangle; within one, its text.
    selection.setPosition(one ? from.lastPosition() : to.firstPosition(), QTextCursor::KeepAnchor);
    m_edit->setTextCursor(selection);
    m_edit->ensureCursorVisible();
    return one ? 1 : b.rows * b.columns;
}

// Deletes cells shifting left (11) or up (12), rows (13), columns (14) or the
// table (15), in one undo step. Header rows deleted are no longer counted.
int SmqhEditor::deleteInTable(int what)
{
    const QTextCursor c = m_edit->textCursor();
    QTextTable* table = c.currentTable();
    if (!table) return 0;
    const QTextTableCell cell = table->cellAt(c);
    if (!cell.isValid()) return 0;
    if (m_edit->isReadOnly()) return -1;
    const int before = c.position();
    const CellBlock b = cellBlock(c, cell);
    const int cursorRow = cell.row(), cursorColumn = cell.column();
    const int headers = qBound(0, table->format().headerRowCount(), table->rows());
    const int tableStart = table->firstPosition() - 1;

    if ((what == 13 && b.rows >= table->rows()) || (what == 14 && b.columns >= table->columns())) what = 15;

    // Cells move within their line: a row going left, a column going up.
    const bool up = what == 12;
    const int firstLine = up ? b.column : b.row;
    const int lines = up ? b.columns : b.rows;
    const int start = up ? b.row : b.column;
    const int length = up ? table->rows() : table->columns();
    const int count = qMin(up ? b.rows : b.columns, length - start);
    auto cellOf = [&](int line, int along) {
        return up ? table->cellAt(along, line) : table->cellAt(line, along);
    };
    if (what <= 12) {
        if (up && b.row < headers) return -3;
        for (int line = firstLine; line < firstLine + lines; ++line) {
            for (int along = start; along < length; ++along) {
                const QTextTableCell one = cellOf(line, along);
                if (!one.isValid() || one.rowSpan() > 1 || one.columnSpan() > 1) return -2;
            }
        }
    }

    QTextCursor edit(m_edit->document());
    edit.beginEditBlock();
    int result = 0;
    if (what <= 12) {
        for (int line = firstLine; line < firstLine + lines; ++line) {
            for (int along = start; along + count < length; ++along)
                copyCellContents(cellOf(line, along + count), cellOf(line, along));
            for (int along = length - count; along < length; ++along)
                emptyCell(cellOf(line, along));
        }
        result = b.rows * b.columns;
    } else if (what == 13) {
        table->removeRows(b.row, b.rows);
        const int headersGone = qMax(0, qMin(headers, b.row + b.rows) - b.row);
        if (headersGone > 0) {
            QTextTableFormat format = table->format();
            format.setHeaderRowCount(headers - headersGone);
            table->setFormat(format);
        }
        result = b.rows;
    } else if (what == 14) {
        table->removeColumns(b.column, b.columns);
        QTextTableFormat format = table->format();
        auto widths = format.columnWidthConstraints();
        if (widths.size() > table->columns()) {
            for (int i = 0; i < b.columns && b.column < widths.size(); ++i) widths.removeAt(b.column);
            format.setColumnWidthConstraints(widths);
            table->setFormat(format);
        }
        result = b.columns;
    } else {
        table->removeRows(0, table->rows()); // all rows: the table goes
        table = nullptr;
        result = -5;
    }
    edit.endEditBlock();

    int after = tableStart;
    if (table) {
        const QTextTableCell target = table->cellAt(qMin(cursorRow, table->rows() - 1),
                                                    qMin(cursorColumn, table->columns() - 1));
        if (target.isValid()) after = target.firstPosition();
    }
    QTextCursor cursor(m_edit->document());
    cursor.setPosition(qBound(0, after, m_edit->document()->characterCount() - 1));
    m_edit->setTextCursor(cursor);
    m_edit->ensureCursorVisible();
    recordTableStep(before, cursor.position());
    return result;
}

namespace {

QString plainCellText(const QTextTableCell& tc)
{
    QTextCursor sel = tc.firstCursorPosition();
    sel.setPosition(tc.lastCursorPosition().position(), QTextCursor::KeepAnchor);
    return sel.selectedText().replace(QChar::ParagraphSeparator, QLatin1Char(' ')).simplified();
}

// A number as people write one in a table: "1,250.50", "$3", "(4)", "12%".
bool parseTableNumber(QString text, double* value, int* decimals)
{
    text = text.trimmed();
    if (text.isEmpty()) return false;
    bool negative = text.startsWith(QLatin1Char('(')) && text.endsWith(QLatin1Char(')'));
    for (const QChar ch : { QChar('('), QChar(')'), QChar('$'), QChar(0x20AC), QChar(0x00A3), QChar(0x00A5),
                            QChar('%'), QChar(','), QChar(' '), QChar(0x00A0) })
        text.remove(ch);
    bool ok = false;
    double number = text.toDouble(&ok);
    if (!ok) return false;
    *value = negative ? -number : number;
    const int dot = text.indexOf(QLatin1Char('.'));
    *decimals = dot < 0 ? 0 : text.size() - dot - 1;
    return true;
}

// A cell's content with its look, to put back in another cell (sorting and
// moving rows).
struct CellSnap {
    QTextDocumentFragment fragment;
    QTextBlockFormat block;
    QTextCharFormat typing;
    QTextCharFormat cell;
};

CellSnap snapCell(const QTextTableCell& cell)
{
    CellSnap s;
    QTextCursor source = cell.firstCursorPosition();
    s.block = source.blockFormat();
    s.typing = source.blockCharFormat();
    source.setPosition(cell.lastPosition(), QTextCursor::KeepAnchor);
    if (source.hasSelection()) s.fragment = source.selection();
    s.cell = cell.format();
    s.cell.clearProperty(QTextFormat::TableCellRowSpan);
    s.cell.clearProperty(QTextFormat::TableCellColumnSpan);
    return s;
}

void putCell(const CellSnap& s, QTextTableCell to)
{
    emptyCell(to);
    to.setFormat(s.cell);
    QTextCursor target = to.firstCursorPosition();
    if (!s.fragment.isEmpty()) target.insertFragment(s.fragment);
    QTextCursor first = to.firstCursorPosition();
    first.setBlockFormat(s.block);
    QTextCharFormat look = s.typing;
    look.clearProperty(QTextFormat::ObjectType);
    look.clearProperty(QTextFormat::ObjectIndex);
    look.clearProperty(QTextFormat::TableCellRowSpan);
    look.clearProperty(QTextFormat::TableCellColumnSpan);
    if (cellIsEmpty(to) && !look.isEmpty()) first.mergeBlockCharFormat(look);
}

bool anyMerged(QTextTable* table, int firstRow, int lastRow)
{
    for (int r = firstRow; r <= lastRow; ++r)
        for (int c = 0; c < table->columns(); ++c) {
            const QTextTableCell one = table->cellAt(r, c);
            if (!one.isValid() || one.rowSpan() > 1 || one.columnSpan() > 1) return true;
        }
    return false;
}

bool anyMergedIn(QTextTable* table, int firstRow, int rows, int firstColumn, int columns)
{
    for (int r = firstRow; r < firstRow + rows; ++r)
        for (int c = firstColumn; c < firstColumn + columns; ++c) {
            const QTextTableCell one = table->cellAt(r, c);
            if (!one.isValid() || one.rowSpan() > 1 || one.columnSpan() > 1) return true;
        }
    return false;
}

} // namespace

// Go to a cell (43: row a, column b, counted from 0), the first or last cell
// of the cursor's row (44, 45) or column (46, 47). Moves the cursor only.
// Returns 1 when it moved or is already there, 0 outside a table, -17 when
// the cell asked for isn't in the table.
int SmqhEditor::tableGo(int what, int a, int b)
{
    const QTextCursor c = m_edit->textCursor();
    QTextTable* table = c.currentTable();
    if (!table) return 0;
    const QTextTableCell cell = table->cellAt(c);
    if (!cell.isValid()) return 0;
    int row = cell.row(), column = cell.column();
    switch (what) {
    case 43: row = a; column = b; break;
    case 44: column = 0; break;
    case 45: column = table->columns() - 1; break;
    case 46: row = 0; break;
    default: row = table->rows() - 1; break;
    }
    if (row < 0 || column < 0 || row >= table->rows() || column >= table->columns()) return -17;
    const QTextTableCell target = table->cellAt(row, column);
    if (!target.isValid()) return -17;
    m_edit->setTextCursor(target.firstCursorPosition());
    m_edit->ensureCursorVisible();
    return 1;
}

// The commands that take the cells' look or contents further than adding or
// removing them (see tableCommand's numbers).
int SmqhEditor::tableAction(int what, int a, int b)
{
    if (m_edit->isReadOnly()) return -1;
    QTextDocument* doc = m_edit->document();
    QTextCursor c = m_edit->textCursor();

    // Text to a table starts outside one.
    if (what == 29) {
        if (!c.hasSelection()) return -9;
        QTextCursor probe(doc);
        probe.setPosition(c.selectionStart());
        QTextCursor probeEnd(doc);
        probeEnd.setPosition(c.selectionEnd());
        if (probe.currentTable() || probeEnd.currentTable()) return -10;
        const int before = c.position();
        QTextBlock first = doc->findBlock(c.selectionStart());
        QTextBlock last = doc->findBlock(c.selectionEnd());
        if (last != first && c.selectionEnd() == last.position()) last = last.previous();
        QList<QStringList> lines;
        for (QTextBlock block = first; block.isValid() && block.position() <= last.position(); block = block.next())
            lines.append(QStringList(block.text()));
        QList<QStringList> rows;
        if (a == 1) {
            const int columns = qMax(1, b);
            for (int i = 0; i < lines.size(); i += columns) {
                QStringList row;
                for (int j = 0; j < columns; ++j) row.append(i + j < lines.size() ? lines[i + j].first() : QString());
                rows.append(row);
            }
        } else {
            const QChar separator = a == 2 ? QChar(',') : a == 3 ? QChar(';') : QChar('\t');
            for (const QStringList& line : lines) rows.append(line.first().split(separator));
        }
        int columns = 1;
        for (const QStringList& row : rows) columns = qMax(columns, int(row.size()));
        if (rows.isEmpty()) return -9;

        QTextCursor edit(doc);
        edit.beginEditBlock();
        QTextCursor at(doc);
        at.setPosition(first.position());
        const bool followed = last.next().isValid();
        at.setPosition(last.position() + last.length() - (followed ? 0 : 1), QTextCursor::KeepAnchor);
        at.removeSelectedText();
        if (!followed) {
            if (QTextList* list = at.currentList()) list->remove(at.block());
            at.setBlockFormat(QTextBlockFormat());
            at.setBlockCharFormat(QTextCharFormat());
        }
        QTextTableFormat format;
        format.setBorder(1);
        format.setCellSpacing(0);
        format.setCellPadding(4);
        format.setBorderStyle(QTextFrameFormat::BorderStyle_Solid);
        QTextTable* table = at.insertTable(rows.size(), columns, format);
        for (int r = 0; r < rows.size(); ++r)
            for (int col = 0; col < rows[r].size(); ++col)
                if (!rows[r][col].isEmpty()) table->cellAt(r, col).firstCursorPosition().insertText(rows[r][col]);
        // Qt leaves an empty paragraph on either side of the new table.
        {
            const QTextBlock after = doc->findBlock(table->lastPosition() + 1);
            if (after.isValid() && after.length() <= 1 && after.next().isValid()) {
                QTextCursor drop(doc);
                drop.setPosition(after.position());
                drop.movePosition(QTextCursor::NextBlock, QTextCursor::KeepAnchor);
                drop.removeSelectedText();
            }
            const QTextBlock beforeBlock = doc->findBlock(table->firstPosition() - 1);
            if (beforeBlock.isValid() && beforeBlock.length() <= 1 && beforeBlock.position() > 0) {
                QTextCursor drop(doc);
                drop.setPosition(beforeBlock.position() - 1);
                drop.deleteChar();
            }
        }
        edit.endEditBlock();
        const QTextTableCell start = table->cellAt(0, 0);
        m_edit->setTextCursor(start.firstCursorPosition());
        m_edit->ensureCursorVisible();
        recordTableStep(before, start.firstPosition());
        return rows.size() * columns;
    }

    QTextTable* table = c.currentTable();
    if (!table) return 0;
    const QTextTableCell cell = table->cellAt(c);
    if (!cell.isValid()) return 0;
    const int before = c.position();
    const CellBlock block = cellBlock(c, cell);
    const int headers = qBound(0, table->format().headerRowCount(), table->rows());
    auto land = [&](int row, int column) {
        const QTextTableCell target = table->cellAt(qBound(0, row, table->rows() - 1), qBound(0, column, table->columns() - 1));
        if (!target.isValid()) return;
        m_edit->setTextCursor(target.firstCursorPosition());
        m_edit->ensureCursorVisible();
        recordTableStep(before, target.firstPosition());
    };

    if (what == 16) { // merge
        if (block.rows * block.columns < 2) return -8;
        if (block.row < headers && block.row + block.rows > headers) return -3;
        QTextCursor edit(doc);
        edit.beginEditBlock();
        // What the cells hold goes into the merged cell, a paragraph each, as
        // Word does (Qt would run the cells of a row together).
        QList<CellSnap> held;
        for (int r = block.row; r < block.row + block.rows; ++r)
            for (int col = block.column; col < block.column + block.columns; ++col) {
                const QTextTableCell one = table->cellAt(r, col);
                if (!one.isValid() || one.row() != r || one.column() != col || cellIsEmpty(one)) continue;
                held.append(snapCell(one));
            }
        if (!held.isEmpty()) {
            for (int r = block.row; r < block.row + block.rows; ++r)
                for (int col = block.column; col < block.column + block.columns; ++col) {
                    const QTextTableCell one = table->cellAt(r, col);
                    if (one.isValid() && one.row() == r && one.column() == col) emptyCell(one);
                }
            QTextCursor end = table->cellAt(block.row, block.column).firstCursorPosition();
            for (int i = 0; i < held.size(); ++i) {
                if (i > 0) end.insertBlock(held[i].block);
                else end.setBlockFormat(held[i].block);
                end.insertFragment(held[i].fragment);
            }
        }
        table->mergeCells(block.row, block.column, block.rows, block.columns);
        edit.endEditBlock();
        land(block.row, block.column);
        return block.rows * block.columns;
    }

    if (what == 17) { // split
        const int rs = cell.rowSpan(), cs = cell.columnSpan();
        int columns = a > 0 ? a : cs, rows = b > 0 ? b : rs;
        if (cs == 1 && rs == 1 && columns == 1 && rows == 1) return -11;
        const int row = cell.row(), column = cell.column();
        QTextCursor edit(doc);
        edit.beginEditBlock();
        const QTextTableCell original = table->cellAt(row, column);
        const bool merged = rs > 1 || cs > 1;
        if (merged) {
            // Qt's numbers are the span the cell keeps. Its content goes aside
            // first: Qt shares a merged cell's paragraphs out among the new ones.
            const CellSnap held = snapCell(original);
            emptyCell(original);
            table->splitCell(row, column, 1, 1);
            QTextCursor back = table->cellAt(row, column).firstCursorPosition();
            if (!held.fragment.isEmpty()) back.insertFragment(held.fragment);
            QTextCursor first = table->cellAt(row, column).firstCursorPosition();
            first.setBlockFormat(held.block);
        }
        int result = merged ? rs * cs : columns * rows;
        if (merged && columns == cs && rows == rs) {
            columns = rows = 1;
        } else if (merged) {
            result = columns * rows;
        }
        if (columns > 1) {
            table->insertColumns(column + 1, columns - 1);
            QTextTableFormat format = table->format();
            auto widths = format.columnWidthConstraints();
            if (!widths.isEmpty() && widths.size() < table->columns()) {
                for (int i = 0; i < columns - 1; ++i) widths.insert(qMin<qsizetype>(column + 1, widths.size()), QTextLength());
                format.setColumnWidthConstraints(widths);
                table->setFormat(format);
            }
            for (int r = 0; r < table->rows(); ++r) {
                const QTextTableCell other = table->cellAt(r, column);
                if (!other.isValid() || other.row() != r || r == row) continue;
                if (other.column() + other.columnSpan() - 1 == column)
                    table->mergeCells(r, other.column(), other.rowSpan(), other.columnSpan() + columns - 1);
            }
            for (int i = 1; i < columns; ++i) copyCellLook(table->cellAt(row, column), table->cellAt(row, column + i));
        }
        if (rows > 1) {
            table->insertRows(row + 1, rows - 1);
            if (row < headers) {
                QTextTableFormat format = table->format();
                format.setHeaderRowCount(headers + rows - 1);
                table->setFormat(format);
            }
            for (int col = 0; col < table->columns(); ++col) {
                const QTextTableCell other = table->cellAt(row, col);
                if (!other.isValid() || other.column() != col) continue;
                if (col >= column && col < column + columns) continue;
                if (other.row() + other.rowSpan() - 1 == row)
                    table->mergeCells(other.row(), col, other.rowSpan() + rows - 1, other.columnSpan());
            }
            for (int col = column; col < column + columns; ++col)
                for (int i = 1; i < rows; ++i) copyCellLook(table->cellAt(row, column), table->cellAt(row + i, col));
        }
        edit.endEditBlock();
        land(row, column);
        return result;
    }

    if (what >= 18 && what <= 26) { // align
        const int index = what - 18;
        const int vertical = index / 3, horizontal = index % 3;
        const Qt::Alignment al = horizontal == 0 ? Qt::AlignLeft : horizontal == 1 ? Qt::AlignHCenter : Qt::AlignRight;
        QTextCursor edit(doc);
        edit.beginEditBlock();
        int count = 0;
        for (int r = block.row; r < block.row + block.rows; ++r)
            for (int col = block.column; col < block.column + block.columns; ++col) {
                QTextTableCell one = table->cellAt(r, col);
                if (!one.isValid() || one.row() != r || one.column() != col) continue;
                QTextCharFormat format = one.format();
                format.setVerticalAlignment(vertical == 0 ? QTextCharFormat::AlignNormal
                                            : vertical == 1 ? QTextCharFormat::AlignMiddle
                                                            : QTextCharFormat::AlignBottom);
                one.setFormat(format);
                QTextCursor text = one.firstCursorPosition();
                text.setPosition(one.lastPosition(), QTextCursor::KeepAnchor);
                QTextBlockFormat blockFormat;
                blockFormat.setAlignment(al);
                text.mergeBlockFormat(blockFormat);
                ++count;
            }
        edit.endEditBlock();
        return count;
    }

    if (what >= 61 && what <= 66) { // look: widths, alignment, borders, shading
        QTextTableFormat format = table->format();
        int result = 0;
        if (what == 61 || what == 62) {
            QList<QTextLength> widths = format.columnWidthConstraints();
            while (widths.size() < table->columns()) widths.append(QTextLength());
            if (what == 61) { // the width in twips of the selected columns (0: as the contents need)
                for (int col = block.column; col < block.column + block.columns && col < widths.size(); ++col)
                    widths[col] = a > 0 ? QTextLength(QTextLength::FixedLength, a / 15.0) : QTextLength();
                result = block.columns;
            } else { // the selected columns (all of them when one is selected) the same width
                int first = block.column, count = block.columns;
                if (count < 2) { first = 0; count = table->columns(); }
                qreal total = 0;
                bool allFixed = true;
                for (int col = first; col < first + count; ++col) {
                    if (widths[col].type() == QTextLength::FixedLength) total += widths[col].rawValue(); else allFixed = false;
                }
                if (!allFixed) total = 6.0 * 96; // six inches of the page
                for (int col = first; col < first + count; ++col) widths[col] = QTextLength(QTextLength::FixedLength, qRound(total / count));
                result = count;
            }
            format.setColumnWidthConstraints(widths);
        } else if (what == 63) { // autofit to the contents
            format.setColumnWidthConstraints(QList<QTextLength>());
            result = table->columns();
        } else if (what == 64) {
            format.setAlignment(a == 1 ? Qt::AlignHCenter : a == 2 ? Qt::AlignRight : Qt::AlignLeft);
            result = 1;
        } else if (what == 65) {
            format.setBorder(a ? 1 : 0);
            result = 1;
        }
        QTextCursor edit(doc);
        edit.beginEditBlock();
        if (what == 66) { // a background colour (0xRRGGBB, or -1 for none) on the selected cells
            for (int r = block.row; r < block.row + block.rows; ++r)
                for (int col = block.column; col < block.column + block.columns; ++col) {
                    QTextTableCell one = table->cellAt(r, col);
                    if (!one.isValid() || one.row() != r || one.column() != col) continue;
                    QTextCharFormat cf = one.format();
                    if (a < 0) cf.setBackground(QBrush());
                    else cf.setBackground(QBrush(QColor((a >> 16) & 0xFF, (a >> 8) & 0xFF, a & 0xFF)));
                    one.setFormat(cf);
                    ++result;
                }
        } else {
            table->setFormat(format);
        }
        edit.endEditBlock();
        recordTableStep(before, before);
        return result;
    }

    if (what == 27) { // header row on/off
        int wanted = 0;
        if (headers == 0) wanted = block.row == 0 && block.rows > 1 ? block.rows : 1;
        wanted = qMin(wanted, table->rows());
        QTextTableFormat format = table->format();
        format.setHeaderRowCount(wanted);
        table->setFormat(format);
        return wanted > 0 ? wanted : -6;
    }

    if (what == 28) { // table to text
        const int tableStart = table->firstPosition() - 1;
        const int rows = table->rows(), columns = table->columns();
        QList<QList<QTextDocumentFragment>> frags;
        int cells = 0;
        for (int r = 0; r < rows; ++r) {
            QList<QTextDocumentFragment> row;
            for (int col = 0; col < columns; ++col) {
                const QTextTableCell one = table->cellAt(r, col);
                if (!one.isValid() || one.row() != r || one.column() != col) continue;
                QTextCursor source = one.firstCursorPosition();
                source.setPosition(one.lastPosition(), QTextCursor::KeepAnchor);
                row.append(source.selection());
                ++cells;
            }
            frags.append(row);
        }
        QTextCursor edit(doc);
        edit.beginEditBlock();
        table->removeRows(0, rows);
        // Where the table was: the start of the paragraph that followed it (the
        // table's own first position is the end of the one before).
        const QTextBlock held = doc->findBlock(tableStart);
        const int textStart = held.position() == tableStart ? tableStart : held.next().position();
        QTextCursor ins(doc);
        ins.setPosition(textStart);
        ins.insertBlock(QTextBlockFormat(), QTextCharFormat());
        ins.setPosition(textStart); // the new empty paragraph, before the one that followed
        const QString separator = a == 2 ? QStringLiteral(",") : a == 3 ? QStringLiteral(";") : QStringLiteral("\t");
        for (int r = 0; r < frags.size(); ++r) {
            for (int i = 0; i < frags[r].size(); ++i) {
                if (!frags[r][i].isEmpty()) ins.insertFragment(frags[r][i]);
                const bool lastInRow = i == frags[r].size() - 1;
                if (a == 1) {
                    if (!(lastInRow && r == frags.size() - 1)) ins.insertBlock(QTextBlockFormat(), QTextCharFormat());
                } else if (!lastInRow) {
                    ins.insertText(separator);
                }
            }
            if (a != 1 && r != frags.size() - 1) ins.insertBlock(QTextBlockFormat(), QTextCharFormat());
        }
        edit.endEditBlock();
        QTextCursor cursor(doc);
        cursor.setPosition(textStart);
        m_edit->setTextCursor(cursor);
        m_edit->ensureCursorVisible();
        recordTableStep(before, textStart);
        return cells;
    }

    if (what == 30 || what == 31 || what == 32) { // sort, move rows
        const int rows = table->rows(), columns = table->columns();
        QList<int> order; // order[i] = the row whose content goes to row `lo + i`
        int lo = 0, hi = 0, landRow = cell.row();
        if (what == 30) {
            // Up to three keys: a holds their columns (the first alone, or
            // the first | (second + 1) << 8 | (third + 1) << 16); b holds each
            // key's descending and number bits (bits 0-1, 2-3, 4-5) and, as bit
            // 6, "only the selected rows".
            struct Key { int column; bool descending, numbers; };
            QList<Key> keys;
            const int first = a < 0 ? cell.column() : (a & 0xFF);
            keys.append({ qBound(0, first, columns - 1), bool(b & 1), bool(b & 2) });
            for (int k = 1; k < 3 && a > 0; ++k) {
                const int stored = (a >> (8 * k)) & 0xFF;
                if (stored > 0) keys.append({ qBound(0, stored - 1, columns - 1), bool(b & (1 << (2 * k))), bool(b & (2 << (2 * k))) });
            }
            lo = headers;
            hi = rows - 1;
            if ((b & 64) && block.rows >= 2) {
                lo = qMax(headers, block.row);
                hi = block.row + block.rows - 1;
            }
            if (hi - lo < 1) return -12;
            if (anyMerged(table, lo, hi)) return -2;
            QList<int> ids;
            QList<QList<QString>> texts;
            QList<QList<double>> values;
            QList<QList<bool>> numeric;
            for (int r = lo; r <= hi; ++r) {
                ids.append(r);
                QList<QString> t;
                QList<double> v;
                QList<bool> n;
                for (const Key& key : keys) {
                    const QString text = plainCellText(table->cellAt(r, key.column));
                    double value = 0;
                    int decimals = 0;
                    t.append(text);
                    n.append(parseTableNumber(text, &value, &decimals));
                    v.append(value);
                }
                texts.append(t);
                values.append(v);
                numeric.append(n);
            }
            QCollator collator;
            collator.setCaseSensitivity(Qt::CaseInsensitive);
            std::vector<int> index(ids.size());
            for (int i = 0; i < ids.size(); ++i) index[i] = i;
            std::stable_sort(index.begin(), index.end(), [&](int x, int y) {
                for (int k = 0; k < keys.size(); ++k) {
                    int cmp;
                    if (keys[k].numbers) {
                        // Cells that aren't numbers go last whichever way.
                        if (numeric[x][k] != numeric[y][k]) return numeric[x][k];
                        cmp = values[x][k] < values[y][k] ? -1 : values[x][k] > values[y][k] ? 1 : 0;
                    } else {
                        cmp = collator.compare(texts[x][k], texts[y][k]);
                    }
                    if (cmp != 0) return keys[k].descending ? cmp > 0 : cmp < 0;
                }
                return false;
            });
            for (int i : index) order.append(ids[i]);
            landRow = cell.row();
        } else {
            const bool up = what == 31;
            if (up ? block.row == 0 : block.row + block.rows >= rows) return -14;
            if (up && block.row == headers && headers > 0) return -3;
            if (!up && block.row < headers && block.row + block.rows + 1 > headers) return -3;
            lo = up ? block.row - 1 : block.row;
            hi = up ? block.row + block.rows - 1 : block.row + block.rows;
            if (anyMerged(table, lo, hi)) return -2;
            if (up) {
                for (int r = block.row; r < block.row + block.rows; ++r) order.append(r);
                order.append(block.row - 1);
                landRow = cell.row() - 1;
            } else {
                order.append(block.row + block.rows);
                for (int r = block.row; r < block.row + block.rows; ++r) order.append(r);
                landRow = cell.row() + 1;
            }
        }
        QList<QList<CellSnap>> snaps;
        for (int r = lo; r <= hi; ++r) {
            QList<CellSnap> row;
            for (int col = 0; col < columns; ++col) row.append(snapCell(table->cellAt(r, col)));
            snaps.append(row);
        }
        QTextCursor edit(doc);
        edit.beginEditBlock();
        for (int i = 0; i < order.size(); ++i) {
            if (order[i] == lo + i) continue;
            for (int col = 0; col < columns; ++col) putCell(snaps[order[i] - lo][col], table->cellAt(lo + i, col));
        }
        edit.endEditBlock();
        land(landRow, cell.column());
        return what == 30 ? hi - lo + 1 : block.rows;
    }

    if (what == 33 || what == 34 || (what >= 50 && what <= 57)) { // sum, average, count, minimum, maximum
        // 33/34 add the numbers above / to the left; 50.. are average, count,
        // minimum and maximum, each above then left.
        const bool above = what <= 34 ? what == 33 : (what - 50) % 2 == 0;
        const int op = what <= 34 ? 0 : (what - 50) / 2 + 1; // 0 sum, 1 average, 2 count, 3 minimum, 4 maximum
        QList<double> numbers;
        int decimals = 0;
        for (int i = (above ? cell.row() : cell.column()) - 1; i >= 0; --i) {
            const QTextTableCell one = above ? table->cellAt(i, cell.column()) : table->cellAt(cell.row(), i);
            const QString text = plainCellText(one);
            if (text.isEmpty()) break;
            double v = 0;
            int d = 0;
            if (!parseTableNumber(text, &v, &d)) continue;
            numbers.append(v);
            decimals = qMax(decimals, d);
        }
        if (numbers.isEmpty()) return -7;
        double result = 0;
        QString shown;
        switch (op) {
        case 0: for (double v : numbers) result += v; break;
        case 1: for (double v : numbers) result += v; result /= numbers.size(); break;
        case 2: result = numbers.size(); break;
        case 3: result = *std::min_element(numbers.begin(), numbers.end()); break;
        default: result = *std::max_element(numbers.begin(), numbers.end()); break;
        }
        if (op == 2) {
            shown = QString::number(numbers.size());
        } else if (op == 1) {
            shown = QString::number(result, 'f', 6);
            while (shown.contains(QLatin1Char('.')) && (shown.endsWith(QLatin1Char('0')) || shown.endsWith(QLatin1Char('.')))) {
                const bool dot = shown.endsWith(QLatin1Char('.'));
                shown.chop(1);
                if (dot) break;
            }
        } else {
            shown = QString::number(result, 'f', qMin(decimals, 8));
        }
        QTextCursor edit(doc);
        edit.beginEditBlock();
        emptyCell(cell);
        cell.firstCursorPosition().insertText(shown);
        edit.endEditBlock();
        land(cell.row(), cell.column());
        return numbers.size();
    }

    if (what == 58 || what == 59) { // fill down / fill right
        const bool down = what == 58;
        int fromRow = block.row, fromColumn = block.column, rows = block.rows, columns = block.columns;
        const bool single = rows * columns == 1;
        if (single) {
            // One cell: the cell above (or to the left) is copied into it.
            if (down ? fromRow == 0 : fromColumn == 0) return -16;
            if (down) --fromRow; else --fromColumn;
            if (down) rows = 2; else columns = 2;
        }
        if (anyMergedIn(table, fromRow, rows, fromColumn, columns)) return -2;
        QTextCursor edit(doc);
        edit.beginEditBlock();
        int filled = 0;
        if (down) {
            for (int col = fromColumn; col < fromColumn + columns; ++col) {
                const CellSnap source = snapCell(table->cellAt(fromRow, col));
                for (int r = fromRow + 1; r < fromRow + rows; ++r) { putCell(source, table->cellAt(r, col)); ++filled; }
            }
        } else {
            for (int r = fromRow; r < fromRow + rows; ++r) {
                const CellSnap source = snapCell(table->cellAt(r, fromColumn));
                for (int col = fromColumn + 1; col < fromColumn + columns; ++col) { putCell(source, table->cellAt(r, col)); ++filled; }
            }
        }
        edit.endEditBlock();
        if (filled == 0) return -16;
        land(cell.row(), cell.column());
        return filled;
    }
    return 0;
}

// What was last copied or cut from table cells, kept as cells: Paste Rows,
// Columns and Cells use it while the clipboard still holds the same text.
struct SmqhTableClip {
    QList<QList<CellSnap>> snaps;
    QList<QList<QPoint>> spans; // (columns, rows) the cell covers; (0, 0) when another cell covers it
    int rows = 0, columns = 0;
    int sourceColumns = 0;      // the width of the table it came from
    int headerRows = 0;         // how many of its rows were header rows
    QString text;               // what the clipboard held then
};

namespace {

QString clipText(QTextTable* table, int row, int rows, int column, int columns)
{
    QStringList lines;
    for (int r = row; r < row + rows; ++r) {
        QStringList cells;
        for (int col = column; col < column + columns; ++col) {
            const QTextTableCell one = table->cellAt(r, col);
            cells.append(one.isValid() && one.row() == r && one.column() == col ? plainCellText(one) : QString());
        }
        lines.append(cells.join(QLatin1Char('\t')));
    }
    return lines.join(QLatin1Char('\n'));
}

} // namespace

// Takes the cells of a table selection (or the cursor's row or column
// block) into m_tableClip. Called before Copy and Cut.
static std::shared_ptr<SmqhTableClip> makeClip(QTextTable* table, int row, int rows, int column, int columns)
{
    auto clip = std::make_shared<SmqhTableClip>();
    clip->rows = rows;
    clip->columns = columns;
    clip->sourceColumns = table->columns();
    const int headers = qBound(0, table->format().headerRowCount(), table->rows());
    clip->headerRows = qBound(0, headers - row, rows);
    for (int r = row; r < row + rows; ++r) {
        QList<CellSnap> snapRow;
        QList<QPoint> spanRow;
        for (int col = column; col < column + columns; ++col) {
            const QTextTableCell one = table->cellAt(r, col);
            if (one.isValid() && one.row() == r && one.column() == col) {
                snapRow.append(snapCell(one));
                spanRow.append(QPoint(qMin(one.columnSpan(), column + columns - col), qMin(one.rowSpan(), row + rows - r)));
            } else {
                snapRow.append(CellSnap());
                spanRow.append(QPoint(0, 0));
            }
        }
        clip->snaps.append(snapRow);
        clip->spans.append(spanRow);
    }
    clip->text = clipText(table, row, rows, column, columns);
    return clip;
}

void SmqhEditor::captureTableClip()
{
    m_tableClip.reset();
    if (!m_edit) return;
    const QTextCursor c = m_edit->textCursor();
    QTextTable* table = c.currentTable();
    if (!table) return;
    int row = -1, rows = 0, column = -1, columns = 0;
    c.selectedTableCells(&row, &rows, &column, &columns);
    if (row < 0 || column < 0 || rows <= 0 || columns <= 0) {
        // Select Cell, and a merged cell selected as the row or column it is:
        // Qt sees that as text inside one cell. When it is all of the cell's
        // text, it is the cell that was copied.
        if (!c.hasSelection()) return;
        const QTextTableCell cell = table->cellAt(c.selectionStart());
        if (!cell.isValid() || table->cellAt(c.selectionEnd()) != cell) return;
        if (c.selectionStart() > cell.firstPosition() || c.selectionEnd() < cell.lastPosition()) return;
        row = cell.row();
        rows = cell.rowSpan();
        column = cell.column();
        columns = cell.columnSpan();
    }
    m_tableClip = makeClip(table, row, rows, column, columns);
}

// Puts the clip's cells into `table` from (row, column): their content, look
// and merges. Cells past the table's edge are left out.
static void fillFromClip(QTextTable* table, const SmqhTableClip& clip, int row, int column)
{
    for (int i = 0; i < clip.rows && row + i < table->rows(); ++i)
        for (int j = 0; j < clip.columns && column + j < table->columns(); ++j) {
            const QTextTableCell target = table->cellAt(row + i, column + j);
            if (!target.isValid()) continue;
            if (clip.spans[i][j].x() == 0) emptyCell(target);
            else putCell(clip.snaps[i][j], target);
        }
    for (int i = 0; i < clip.rows; ++i)
        for (int j = 0; j < clip.columns; ++j) {
            const QPoint span = clip.spans[i][j];
            if (span.x() * span.y() < 2) continue;
            if (row + i + span.y() > table->rows() || column + j + span.x() > table->columns()) continue;
            table->mergeCells(row + i, column + j, span.y(), span.x());
        }
}

// Edit > Cut of a row or column (40, 41): takes it, whole, to the clipboard
// and removes it from the table, in one undo step.
int SmqhEditor::cutTableLines(int what)
{
    const QTextCursor c = m_edit->textCursor();
    QTextTable* table = c.currentTable();
    if (!table) return 0;
    const QTextTableCell cell = table->cellAt(c);
    if (!cell.isValid()) return 0;
    if (m_edit->isReadOnly()) return -1;
    const CellBlock b = cellBlock(c, cell);
    const bool rows = what == 40;
    auto clip = rows ? makeClip(table, b.row, b.rows, 0, table->columns())
                     : makeClip(table, 0, table->rows(), b.column, b.columns);
    const int result = deleteInTable(rows ? 13 : 14);
    if (result > 0 || result == -5) {
        QGuiApplication::clipboard()->setText(clip->text);
        clip->text = QGuiApplication::clipboard()->text();
        m_tableClip = clip;
    }
    return result;
}

// Paste Rows Above / Below (35, 36), Columns Left / Right (37, 38), Cells (39):
// the copied cells as cells, in one undo step. 42 only asks: 0 when the
// clipboard doesn't hold cells copied from a table, 1 when it holds whole
// rows (what Ctrl+V pastes as rows), 2 otherwise (Ctrl+V pastes them as cells).
// Negative: -15 nothing copied, -2 merged cells in the way, -3 the header rows.
int SmqhEditor::pasteTableParts(int what)
{
    const bool held = m_tableClip && QGuiApplication::clipboard()->text() == m_tableClip->text;
    if (what == 42) {
        if (!held) return 0;
        return m_tableClip->columns == m_tableClip->sourceColumns ? 1 : 2;
    }
    QTextCursor c = m_edit->textCursor();
    QTextTable* table = c.currentTable();
    if (!table) return 0;
    const QTextTableCell cell = table->cellAt(c);
    if (!cell.isValid()) return 0;
    if (m_edit->isReadOnly()) return -1;
    if (!held) return -15;
    const SmqhTableClip& clip = *m_tableClip;
    const int before = c.position();
    const int headers = qBound(0, table->format().headerRowCount(), table->rows());
    const CellBlock b = cellBlock(c, cell);
    QTextDocument* doc = m_edit->document();
    QTextCursor edit(doc);
    int landRow = b.row, landColumn = b.column, result = 0;

    if (what <= 36) { // rows
        const int at = what == 35 ? b.row : b.row + b.rows;
        if (at < headers) return -3;
        if (at < table->rows())
            for (int col = 0; col < table->columns(); ++col) {
                const QTextTableCell one = table->cellAt(at, col);
                if (one.isValid() && one.row() < at) return -2;
            }
        edit.beginEditBlock();
        if (at >= table->rows()) table->appendRows(clip.rows);
        else table->insertRows(at, clip.rows);
        fillFromClip(table, clip, at, 0);
        edit.endEditBlock();
        landRow = at;
        landColumn = 0;
        result = clip.rows;
    } else if (what <= 38) { // columns
        const int at = what == 37 ? b.column : b.column + b.columns;
        if (at < table->columns())
            for (int r = 0; r < table->rows(); ++r) {
                const QTextTableCell one = table->cellAt(r, at);
                if (one.isValid() && one.column() < at) return -2;
            }
        edit.beginEditBlock();
        if (at >= table->columns()) table->appendColumns(clip.columns);
        else table->insertColumns(at, clip.columns);
        QTextTableFormat format = table->format();
        auto widths = format.columnWidthConstraints();
        if (!widths.isEmpty() && widths.size() < table->columns()) {
            for (int i = 0; i < clip.columns; ++i) widths.insert(qMin<qsizetype>(at, widths.size()), QTextLength());
            format.setColumnWidthConstraints(widths);
            table->setFormat(format);
        }
        fillFromClip(table, clip, 0, at);
        edit.endEditBlock();
        landRow = 0;
        landColumn = at;
        result = clip.columns;
    } else { // cells, over the ones from the cursor's on
        const int rowsNeeded = b.row + clip.rows - table->rows();
        const int shownRows = qMin(clip.rows, table->rows() - b.row);
        const int shownColumns = qMin(clip.columns, table->columns() - b.column);
        for (int r = b.row; r < b.row + shownRows; ++r)
            for (int col = b.column; col < b.column + shownColumns; ++col) {
                const QTextTableCell one = table->cellAt(r, col);
                if (!one.isValid() || one.rowSpan() > 1 || one.columnSpan() > 1) return -2;
            }
        edit.beginEditBlock();
        if (rowsNeeded > 0) table->appendRows(rowsNeeded);
        fillFromClip(table, clip, b.row, b.column);
        edit.endEditBlock();
        result = clip.rows * qMin(clip.columns, table->columns() - b.column);
    }
    const QTextTableCell target = table->cellAt(qBound(0, landRow, table->rows() - 1), qBound(0, landColumn, table->columns() - 1));
    if (target.isValid()) {
        m_edit->setTextCursor(target.firstCursorPosition());
        m_edit->ensureCursorVisible();
        recordTableStep(before, target.firstPosition());
    }
    return result;
}

// Split Table (48): the rows from the cursor's row down become a new table
// below, with an empty paragraph between, as Word's Ctrl+Shift+Enter. The
// cursor ends in that paragraph. -3 when the cursor is in the first row, or
// among the header rows, -2 when a merged cell reaches over the split.
int SmqhEditor::splitTableAtRow()
{
    QTextCursor c = m_edit->textCursor();
    QTextTable* table = c.currentTable();
    if (!table) return 0;
    const QTextTableCell cell = table->cellAt(c);
    if (!cell.isValid()) return 0;
    if (m_edit->isReadOnly()) return -1;
    const int at = cell.row();
    const int headers = qBound(0, table->format().headerRowCount(), table->rows());
    if (at == 0 || at < headers) return -3;
    for (int col = 0; col < table->columns(); ++col) {
        const QTextTableCell one = table->cellAt(at, col);
        if (one.isValid() && one.row() < at) return -2;
    }
    const int before = c.position();
    QTextDocument* doc = m_edit->document();
    const int columns = table->columns(), moved = table->rows() - at;
    auto clip = makeClip(table, at, moved, 0, columns);
    QTextTableFormat format = table->format();
    format.setHeaderRowCount(0);

    QTextCursor edit(doc);
    edit.beginEditBlock();
    table->removeRows(at, moved);
    QTextCursor insertAt(doc);
    insertAt.setPosition(table->lastPosition() + 1);
    insertAt.insertBlock();
    insertAt.insertBlock();
    const int gapStart = table->lastPosition() + 1;
    QTextCursor second(doc);
    second.setPosition(gapStart + 1);
    QTextTable* made = second.insertTable(moved, columns, format);
    fillFromClip(made, *clip, 0, 0);
    // Qt leaves an empty paragraph after the new table; the one before it is
    // the gap between the two.
    const QTextBlock after = doc->findBlock(made->lastPosition() + 1);
    if (after.isValid() && after.length() <= 1 && after.next().isValid()) {
        QTextCursor drop(doc);
        drop.setPosition(after.position());
        drop.movePosition(QTextCursor::NextBlock, QTextCursor::KeepAnchor);
        drop.removeSelectedText();
    }
    edit.endEditBlock();

    QTextCursor land(doc);
    land.setPosition(gapStart);
    m_edit->setTextCursor(land);
    m_edit->ensureCursorVisible();
    recordTableStep(before, land.position());
    return moved;
}

// What the text at `position` looks like, as "key=value" lines: the
// character after the cursor (before it, at the end of a paragraph) and its
// paragraph. For the earcons, which compare it as the cursor moves.
QString SmqhEditor::formatAt(int position) const
{
    QString out;
    if (!m_edit) return out;
    QTextDocument* doc = m_edit->document();
    const int count = doc->characterCount() - 1;
    if (position < 0 || position > count) return out;
    const QTextBlock block = doc->findBlock(position);
    if (!block.isValid()) return out;
    const bool emptyBlock = block.length() <= 1;
    int at = position;
    if (!emptyBlock && at >= block.position() + block.length() - 1) at = position - 1;
    QTextCursor c(doc);
    c.setPosition(qBound(0, at + 1, count));
    const QTextCharFormat cf = emptyBlock ? block.charFormat() : c.charFormat();
    auto line = [&](const char* key, const QString& value) {
        out += QLatin1String(key);
        out += QLatin1Char('=');
        out += value;
        out += QLatin1Char('\n');
    };
    const QTextBlockFormat bf = block.blockFormat();
    const QString style = bf.property(QTextFormat::UserProperty).toString();
    int heading = bf.headingLevel();
    if (heading <= 0 && style.startsWith(QStringLiteral("Heading "))) heading = style.mid(8).toInt();
    if (!style.isEmpty()) line("style", style);
    if (heading > 0) line("heading", QString::number(heading));
    if (QTextList* l = block.textList()) {
        // ListDisc, ListCircle and ListSquare are -1 to -3; the numbered styles follow ListDecimal (-4).
        const bool numbered = l->format().style() <= QTextListFormat::ListDecimal;
        line("list", numbered ? QStringLiteral("numbered") : QStringLiteral("bullet"));
        // For saying the item as the cursor arrives: its paragraph, its depth and its number.
        line("item", QString::number(block.blockNumber()));
        line("level", QString::number(l->format().indent()));
        if (numbered) line("marker", l->itemText(block));
    }
    if (c.currentTable()) line("table", QStringLiteral("1"));
    const Qt::Alignment al = bf.alignment() & Qt::AlignHorizontal_Mask;
    if (al & Qt::AlignHCenter) line("align", QStringLiteral("center"));
    else if (al & Qt::AlignRight) line("align", QStringLiteral("right"));
    else if (al & Qt::AlignJustify) line("align", QStringLiteral("justify"));
    // Bold is a heading's look, not formatting of its own.
    if (heading <= 0 && cf.fontWeight() >= QFont::DemiBold) line("bold", QStringLiteral("1"));
    if (cf.fontItalic()) line("italic", QStringLiteral("1"));
    if (cf.fontUnderline()) line("underline", QStringLiteral("1"));
    if (cf.fontStrikeOut()) line("strike", QStringLiteral("1"));
    const auto va = cf.verticalAlignment();
    if (va == QTextCharFormat::AlignSuperScript) line("superscript", QStringLiteral("1"));
    if (va == QTextCharFormat::AlignSubScript) line("subscript", QStringLiteral("1"));
    if (cf.isAnchor() && !cf.anchorHref().isEmpty()) line("link", cf.anchorHref());
    else if (cf.hasProperty(kLinkProperty)) line("link", cf.property(kLinkProperty).toString());
    if (cf.background().style() != Qt::NoBrush) line("highlight", cf.background().color().name());
    if (cf.foreground().style() != Qt::NoBrush) line("colour", cf.foreground().color().name());
    const QStringList families = cf.fontFamilies().toStringList();
    if (!families.isEmpty()) line("font", families.first());
    if (cf.fontPointSize() > 0) line("size", QString::number(cf.fontPointSize()));
    if (cf.isImageFormat()) line("image", QStringLiteral("1"));
    const QString charStyle = cf.property(kCharStyleProperty).toString();
    if (!charStyle.isEmpty()) line("charstyle", charStyle);
    if (cf.hasProperty(kMathProperty)) line("math", QStringLiteral("1"));
    return out;
}

// "start\tend\tname\n" for every stretch of text in a character style.
QString SmqhEditor::charStyleRanges() const
{
    QString out;
    if (!m_edit) return out;
    int runStart = -1, runEnd = -1;
    QString runName;
    auto flush = [&]() {
        if (!runName.isEmpty() && runEnd > runStart)
            out += QStringLiteral("%1\t%2\t%3\n").arg(runStart).arg(runEnd).arg(runName);
        runName.clear();
    };
    for (QTextBlock b = m_edit->document()->begin(); b.isValid(); b = b.next()) {
        for (auto it = b.begin(); !it.atEnd(); ++it) {
            const QTextFragment f = it.fragment();
            if (!f.isValid()) continue;
            const QString name = f.charFormat().property(kCharStyleProperty).toString();
            const int fs = f.position(), fe = f.position() + f.length();
            if (!name.isEmpty() && name == runName && fs <= runEnd + 1) {
                runEnd = fe;
            } else {
                flush();
                if (!name.isEmpty()) { runName = name; runStart = fs; runEnd = fe; }
            }
        }
    }
    flush();
    return out;
}

// "start\tend\n" for every equation (stretch of text carrying MathML).
QString SmqhEditor::mathRanges() const
{
    QString out;
    if (!m_edit) return out;
    int runStart = -1, runEnd = -1;
    QString runMath;
    auto flush = [&]() {
        if (!runMath.isEmpty() && runEnd > runStart)
            out += QStringLiteral("%1\t%2\n").arg(runStart).arg(runEnd);
        runMath.clear();
    };
    for (QTextBlock b = m_edit->document()->begin(); b.isValid(); b = b.next()) {
        for (auto it = b.begin(); !it.atEnd(); ++it) {
            const QTextFragment f = it.fragment();
            if (!f.isValid()) continue;
            const QString math = f.charFormat().property(kMathProperty).toString();
            const int fs = f.position(), fe = f.position() + f.length();
            if (!math.isEmpty() && math == runMath && fs == runEnd) {
                runEnd = fe;
            } else {
                flush();
                if (!math.isEmpty()) { runMath = math; runStart = fs; runEnd = fe; }
            }
        }
    }
    flush();
    return out;
}

// The MathML of the equation the character at `position` is in (empty if none).
QString SmqhEditor::mathAt(int position) const
{
    if (!m_edit) return QString();
    QTextDocument* doc = m_edit->document();
    if (position < 0 || position >= doc->characterCount() - 1) return QString();
    QTextCursor c(doc);
    c.setPosition(position + 1);
    return c.charFormat().property(kMathProperty).toString();
}

// ---- typeset equations (trial) -------------------------------------------------------------------

// The picture's SVG (the small subset math_svg.rs writes: nested <g transform="translate">, <path d> with an
// optional translate/scale, and <rect>) as one filled path.
void SmqhEditor::setEquationPicture(const QString& mathml, const QString& svg)
{
    EquationPicture pic;
    pic.path.setFillRule(Qt::WindingFill);
    static const QRegularExpression tagRe(QStringLiteral("<(/?)(\\w+)([^>]*?)(/?)>"));
    static const QRegularExpression numRe(QStringLiteral("-?[0-9]*\\.?[0-9]+(?:[eE][-+]?[0-9]+)?"));
    auto attr = [](const QString& s, const QString& name) {
        const QRegularExpression re(QStringLiteral("\\b%1=\"([^\"]*)\"").arg(name));
        const auto m = re.match(s);
        return m.hasMatch() ? m.captured(1) : QString();
    };
    auto numbers = [&](const QString& s) { QList<double> v; auto it = numRe.globalMatch(s); while (it.hasNext()) v << it.next().captured(0).toDouble(); return v; };
    auto transformOf = [&](const QString& s) {
        QTransform t;
        const QRegularExpression re(QStringLiteral("(translate|scale)\\(([^)]*)\\)"));
        auto it = re.globalMatch(s);
        while (it.hasNext()) {
            const auto m = it.next();
            const QList<double> v = numbers(m.captured(2));
            if (v.size() < 2) continue;
            t = (m.captured(1) == QLatin1String("translate") ? QTransform::fromTranslate(v[0], v[1]) : QTransform::fromScale(v[0], v[1])) * t;
        }
        return t;
    };
    QList<QTransform> stack;
    stack << QTransform();
    auto it = tagRe.globalMatch(svg);
    while (it.hasNext()) {
        const auto m = it.next();
        const bool closing = !m.captured(1).isEmpty(), selfClosing = !m.captured(4).isEmpty();
        const QString name = m.captured(2), attrs = m.captured(3);
        if (name == QLatin1String("svg") && !closing) {
            pic.widthPt = attr(attrs, QStringLiteral("width")).remove(QStringLiteral("pt")).toDouble();
            pic.heightPt = attr(attrs, QStringLiteral("height")).remove(QStringLiteral("pt")).toDouble();
        } else if (name == QLatin1String("g")) {
            if (closing) { if (stack.size() > 1) stack.removeLast(); }
            else if (!selfClosing) stack << (transformOf(attr(attrs, QStringLiteral("transform"))) * stack.last());
        } else if (name == QLatin1String("rect") && !closing) {
            const QRectF r(attr(attrs, QStringLiteral("x")).toDouble(), attr(attrs, QStringLiteral("y")).toDouble(),
                           attr(attrs, QStringLiteral("width")).toDouble(), attr(attrs, QStringLiteral("height")).toDouble());
            QPainterPath rp; rp.addRect(r);
            pic.path.addPath(stack.last().map(rp));
        } else if (name == QLatin1String("path") && !closing) {
            const QList<double> none;
            const QString d = attr(attrs, QStringLiteral("d"));
            QPainterPath pp;
            static const QRegularExpression cmdRe(QStringLiteral("([MLQCZ])([^MLQCZ]*)"));
            auto cm = cmdRe.globalMatch(d);
            while (cm.hasNext()) {
                const auto c = cm.next();
                const QList<double> v = numbers(c.captured(2));
                const QChar k = c.captured(1)[0];
                if (k == QLatin1Char('M') && v.size() >= 2) pp.moveTo(v[0], v[1]);
                else if (k == QLatin1Char('L') && v.size() >= 2) pp.lineTo(v[0], v[1]);
                else if (k == QLatin1Char('Q') && v.size() >= 4) pp.quadTo(v[0], v[1], v[2], v[3]);
                else if (k == QLatin1Char('C') && v.size() >= 6) pp.cubicTo(v[0], v[1], v[2], v[3], v[4], v[5]);
                else if (k == QLatin1Char('Z')) pp.closeSubpath();
            }
            pic.path.addPath((transformOf(attr(attrs, QStringLiteral("transform"))) * stack.last()).map(pp));
        }
    }
    if (pic.widthPt <= 0 || pic.heightPt <= 0 || pic.path.isEmpty()) return;
    // The SVG's own units: its viewBox width is in font units, the width attribute in points.
    const QString vb = attr(svg.left(400), QStringLiteral("viewBox"));
    const QList<double> v = numbers(vb);
    if (v.size() == 4 && v[2] > 0) { const double scale = pic.widthPt / v[2]; pic.path = QTransform::fromScale(scale, scale).map(pic.path); }
    m_equationPictures.insert(mathml, pic);
    if (m_edit) m_edit->viewport()->update();
}

QString SmqhEditor::mathCharAt(int index) const
{
    if (!m_edit || index < 0) return QString();
    QTextDocument* doc = m_edit->document();
    if (index >= doc->characterCount() - 1) return QString();
    QTextCursor c(doc);
    c.setPosition(index + 1);
    return c.charFormat().property(kMathProperty).toString();
}

QString SmqhEditor::textBetween(int a, int b) const
{
    if (!m_edit || b <= a) return QString();
    QTextCursor c(m_edit->document());
    c.setPosition(a);
    c.setPosition(b, QTextCursor::KeepAnchor);
    return c.selectedText();
}

// The equation the caret is in or at the edge of, in the direction of a move: s <= pos < e going forward,
// s < pos <= e going back.
bool SmqhEditor::equationAround(int pos, bool forward, int& s, int& e) const
{
    const QString here = forward ? mathCharAt(pos) : mathCharAt(pos - 1);
    if (here.isEmpty()) return false;
    s = forward ? pos : pos - 1;
    while (s > 0 && mathCharAt(s - 1) == here) --s;
    e = s;
    while (!mathCharAt(e).isEmpty() && mathCharAt(e) == here) ++e;
    return true;
}

// The parts of an equation's readable text, which Ctrl+arrows step by: a number, a letter (or a function name), a
// run of raised or lowered characters, a bracket, or any other symbol. (Read from the text, not from the MathML.)
QList<QPair<int, int>> SmqhEditor::equationParts(int s, int e) const
{
    const QString t = textBetween(s, e);
    static const QStringList functions = {QStringLiteral("sin"), QStringLiteral("cos"), QStringLiteral("tan"), QStringLiteral("cot"),
        QStringLiteral("sec"), QStringLiteral("csc"), QStringLiteral("sinh"), QStringLiteral("cosh"), QStringLiteral("tanh"),
        QStringLiteral("arcsin"), QStringLiteral("arccos"), QStringLiteral("arctan"), QStringLiteral("log"), QStringLiteral("ln"),
        QStringLiteral("lim"), QStringLiteral("exp"), QStringLiteral("max"), QStringLiteral("min"), QStringLiteral("det"), QStringLiteral("gcd")};
    auto isSuper = [](QChar c) { const ushort u = c.unicode(); return u == 0xB2 || u == 0xB3 || u == 0xB9 || (u >= 0x2070 && u <= 0x207F); };
    auto isSub = [](QChar c) { const ushort u = c.unicode(); return u >= 0x2080 && u <= 0x209F; };
    QList<QPair<int, int>> out;
    int i = 0;
    const int n = t.size();
    while (i < n) {
        const QChar c = t[i];
        if (c.isSpace()) { ++i; continue; }
        int len = 1;
        if (c.isDigit() || (c == QLatin1Char('.') && i + 1 < n && t[i + 1].isDigit())) {
            while (i + len < n && (t[i + len].isDigit() || t[i + len] == QLatin1Char('.'))) ++len;
        } else if (isSuper(c)) {
            while (i + len < n && isSuper(t[i + len])) ++len;
        } else if (isSub(c)) {
            while (i + len < n && isSub(t[i + len])) ++len;
        } else if (c.isLetter() && !c.isHighSurrogate()) {
            int run = 1;
            while (i + run < n && t[i + run].isLetter() && !isSuper(t[i + run])) ++run;
            if (run >= 2 && functions.contains(t.mid(i, run).toLower())) len = run;
        } else if (c.isHighSurrogate() && i + 1 < n) {
            len = 2;
        }
        out.append({i, len});
        i += len;
    }
    return out;
}

// Ctrl+Left/Right through an equation, a part at a time, and out of it into the text (never stuck: every move
// goes somewhere new). Outside an equation the word move is the usual one, but stops at the edge of an
// equation it would pass.
bool SmqhEditor::equationKey(QKeyEvent* ke)
{
    if (!m_edit || m_equationPictures.isEmpty()) return false;
    const int key = ke->key();
    const Qt::KeyboardModifiers m = ke->modifiers();
    if ((key != Qt::Key_Left && key != Qt::Key_Right) || !(m & Qt::ControlModifier) || (m & (Qt::AltModifier | Qt::MetaModifier))) return false;
    const bool forward = key == Qt::Key_Right, shift = m & Qt::ShiftModifier;
    QTextCursor c = m_edit->textCursor();
    const int pos = c.position();
    int s = 0, e = 0, target = -1;
    if (equationAround(pos, forward, s, e)) {
        const auto parts = equationParts(s, e);
        if (forward) {
            target = e;
            for (const auto& p : parts) if (s + p.first > pos) { target = s + p.first; break; }
        } else {
            target = s;
            for (int k = parts.size() - 1; k >= 0; --k) if (s + parts[k].first < pos) { target = s + parts[k].first; break; }
        }
    } else {
        const int t = wordTarget(pos, forward);
        if (forward) {
            for (int i = pos; i < t; ++i) if (!mathCharAt(i).isEmpty()) { target = i; break; }
        } else {
            for (int i = pos - 1; i >= t; --i) if (!mathCharAt(i).isEmpty()) { target = i + 1; break; }
        }
        if (target < 0) return false;   // no equation on the way: the usual word move
    }
    c.setPosition(target, shift ? QTextCursor::KeepAnchor : QTextCursor::MoveAnchor);
    m_moveUnit = 1;
    m_edit->setTextCursor(c);
    m_moveUnit = 0;
    return true;
}

// Where Ctrl+Right/Left go: word to word. Qt also stops at the end of every line and on every blank line (one press
// each); a line ending belongs to the word before it, so those stops are passed over.
int SmqhEditor::wordTarget(int pos, bool forward) const
{
    QTextDocument* doc = m_edit->document();
    const int last = doc->characterCount() - 1;
    QTextCursor c(doc);
    c.setPosition(pos);
    for (int guard = 0; guard < 64; ++guard) {
        const int before = c.position();
        c.movePosition(forward ? QTextCursor::NextWord : QTextCursor::PreviousWord);
        const int p = c.position();
        if (p == before || p <= 0 || p >= last) return p;
        const QTextBlock b = doc->findBlock(p);
        const bool atLineEnd = b.length() > 1 && p == b.position() + b.length() - 1;
        const bool blankLine = b.length() == 1;
        if (!atLineEnd && !blankLine) return p;
    }
    return c.position();
}

// Ctrl+Left/Right anywhere: the word move without the stops at line endings.
bool SmqhEditor::wordKey(QKeyEvent* ke)
{
    if (!m_edit) return false;
    const int key = ke->key();
    const Qt::KeyboardModifiers m = ke->modifiers();
    if ((key != Qt::Key_Left && key != Qt::Key_Right) || !(m & Qt::ControlModifier) || (m & (Qt::AltModifier | Qt::MetaModifier))) return false;
    QTextCursor c = m_edit->textCursor();
    const int target = wordTarget(c.position(), key == Qt::Key_Right);
    c.setPosition(target, (m & Qt::ShiftModifier) ? QTextCursor::KeepAnchor : QTextCursor::MoveAnchor);
    m_edit->setTextCursor(c);
    return true;
}

void SmqhEditor::setEquationWire(const QString& path)
{
    m_equationWirePath = path;
}

// Tells the NVDA add-on where the caret is in an equation and what the last move passed over (a file written before
// the screen reader's own event arrives). Nothing is written unless an equation is, or was just, under the caret.
void SmqhEditor::onEquationCursor()
{
    if (!m_edit || m_equationPictures.isEmpty() || m_equationWirePath.isEmpty()) return;
    const QTextCursor c = m_edit->textCursor();
    const int pos = c.position(), prev = m_prevCaret;
    m_prevCaret = pos;
    int s = 0, e = 0;
    const bool involved = equationAround(pos, true, s, e) || equationAround(pos, false, s, e);
    const bool was = m_prevInvolved;
    m_prevInvolved = involved;
    if (!involved && !was) return;
    QJsonObject o;
    o[QStringLiteral("seq")] = ++m_wireSeq;
    o[QStringLiteral("pid")] = double(QCoreApplication::applicationPid());
    o[QStringLiteral("unit")] = m_moveUnit ? QStringLiteral("part") : QStringLiteral("char");
    o[QStringLiteral("selecting")] = c.hasSelection();
    if (involved) {
        const QString text = textBetween(s, e);
        const int caret = pos - s;
        o[QStringLiteral("mathml")] = mathCharAt(pos < e ? pos : pos - 1);
        o[QStringLiteral("text")] = text;
        o[QStringLiteral("caret")] = caret;
        o[QStringLiteral("inside")] = pos < e;
        const int a = qMax(qMin(prev, pos), s), b = qMin(qMax(prev, pos), e);
        o[QStringLiteral("movedFrom")] = a - s;
        o[QStringLiteral("moved")] = b > a ? textBetween(a, b) : QString();
        o[QStringLiteral("wasInside")] = prev >= s && prev < e;
        o[QStringLiteral("grew")] = c.hasSelection() && qAbs(pos - c.anchor()) > qAbs(prev - c.anchor());
        int ps = caret, pe = caret;
        const auto parts = equationParts(s, e);
        for (const auto& p : parts) if (p.first <= caret && caret < p.first + p.second + (p.first + p.second == caret ? 0 : 0)) { ps = p.first; pe = p.first + p.second; }
        if (ps == caret && pe == caret) for (const auto& p : parts) if (p.first >= caret) { ps = p.first; pe = p.first + p.second; break; }
        o[QStringLiteral("partStart")] = ps;
        o[QStringLiteral("partEnd")] = pe;
    } else {
        o[QStringLiteral("inside")] = false;
        o[QStringLiteral("caret")] = -1;
        o[QStringLiteral("wasInside")] = true;
    }
    QSaveFile f(m_equationWirePath);
    if (f.open(QIODevice::WriteOnly)) {
        f.write(QJsonDocument(o).toJson(QJsonDocument::Compact));
        f.commit();
    }
}

void SmqhEditor::paintEquations(QPainter& painter)
{
    if (!m_edit || m_equationPictures.isEmpty()) return;
    QTextDocument* doc = m_edit->document();
    QWidget* vp = m_edit->viewport();
    const QTextCursor top = m_edit->cursorForPosition(QPoint(0, 0));
    const QTextCursor bottom = m_edit->cursorForPosition(QPoint(vp->width() - 1, vp->height() - 1));
    const QTextCursor sel = m_edit->textCursor();
    const int selStart = sel.hasSelection() ? sel.selectionStart() : -1, selEnd = sel.hasSelection() ? sel.selectionEnd() : -1;
    painter.setRenderHint(QPainter::Antialiasing, true);
    const double dpi = vp->logicalDpiY();
    for (QTextBlock b = top.block(); b.isValid() && b.blockNumber() <= bottom.block().blockNumber(); b = b.next()) {
        QString runMath; int runStart = -1, runEnd = -1;
        QList<std::tuple<int, int, QString>> runs;
        for (auto it = b.begin(); !it.atEnd(); ++it) {
            const QTextFragment f = it.fragment();
            if (!f.isValid()) continue;
            const QString math = f.charFormat().property(kMathProperty).toString();
            const int fs = f.position(), fe = f.position() + f.length();
            if (!math.isEmpty() && math == runMath && fs == runEnd) { runEnd = fe; continue; }
            if (!runMath.isEmpty()) runs << std::make_tuple(runStart, runEnd, runMath);
            runMath = math; runStart = fs; runEnd = fe;
        }
        if (!runMath.isEmpty()) runs << std::make_tuple(runStart, runEnd, runMath);
        for (const auto& run : runs) {
            const int s = std::get<0>(run), e = std::get<1>(run);
            const auto found = m_equationPictures.constFind(std::get<2>(run));
            if (found == m_equationPictures.constEnd()) continue;
            QTextCursor cs(doc), ce(doc);
            cs.setPosition(s); ce.setPosition(e);
            const QRect a = m_edit->cursorRect(cs), z = m_edit->cursorRect(ce);
            if (qAbs(a.top() - z.top()) > 2 || z.left() - a.left() < 6) continue;   // wrapped over lines: the text stays
            const QRect box(a.left() + 2, a.top(), z.left() - a.left() - 3, a.height());
            painter.fillRect(box, vp->palette().base());
            // Natural size at the text's own size (the picture is drawn for 12 points).
            const double pointSize = cs.charFormat().font().pointSizeF() > 0 ? cs.charFormat().font().pointSizeF() : m_edit->font().pointSizeF();
            double k = (pointSize > 0 ? pointSize : 12.0) / 12.0 * dpi / 72.0;
            const EquationPicture& pic = found.value();
            const double w = pic.widthPt * k, h = pic.heightPt * k;
            k *= qMin(1.0, qMin((box.width() - 2) / w, 1.6 * box.height() / h));
            const double drawnW = pic.widthPt * k, drawnH = pic.heightPt * k;
            const double x0 = box.left() + 1, y0 = box.center().y() - drawnH / 2.0;
            // A position in the readable text is shown at the same fraction of the picture's width (an estimate:
            // the picture's parts are not the text's characters).
            auto xAt = [&](int p) { return x0 + drawnW * double(p - s) / double(e - s); };
            auto draw = [&](const QBrush& brush) {
                painter.save();
                painter.translate(x0, y0);
                painter.scale(k, k);
                painter.fillPath(pic.path, brush);
                painter.restore();
            };
            draw(vp->palette().text());
            const int sa = selStart >= 0 ? qMax(selStart, s) : -1, bEnd = selStart >= 0 ? qMin(selEnd, e) : -1;
            if (sa >= 0 && sa < bEnd) {
                const QRectF part(xAt(sa), box.top(), xAt(bEnd) - xAt(sa), box.height());
                painter.save();
                painter.setClipRect(part, Qt::IntersectClip);
                painter.fillRect(part, vp->palette().highlight());
                draw(vp->palette().highlightedText());
                painter.restore();
            }
            const int cp = sel.position();
            if (!sel.hasSelection() && cp > s && cp < e && m_edit->hasFocus())
                painter.fillRect(QRectF(xAt(cp) - 0.5, box.top() + 1, 1.5, box.height() - 2), vp->palette().text());
        }
    }
}

// Replaces the selection with an equation: `text` (its readable form)
// carrying `mathml`. Text typed straight after it is not part of it.
void SmqhEditor::insertMath(const QString& mathml, const QString& text)
{
    if (!m_edit || text.isEmpty()) return;
    QTextCursor c = m_edit->textCursor();
    c.beginEditBlock();
    QTextCharFormat base = c.charFormat();
    base.clearProperty(kMathProperty);
    QTextCharFormat f = base;
    f.setProperty(kMathProperty, mathml);
    c.insertText(text, f);
    c.endEditBlock();
    c.setCharFormat(base);
    m_edit->setTextCursor(c);
    m_edit->setCurrentCharFormat(base);
}

// The character style of the character at `position` (empty if none).
QString SmqhEditor::charStyleAt(int position) const
{
    if (!m_edit) return QString();
    QTextDocument* doc = m_edit->document();
    if (position < 0 || position >= doc->characterCount() - 1) return QString();
    QTextCursor c(doc);
    c.setPosition(position + 1);
    return c.charFormat().property(kCharStyleProperty).toString();
}
void SmqhEditor::cut()
{
    if (!m_edit) return;
    captureTableClip();
    m_edit->cut();
    if (m_tableClip) m_tableClip->text = QGuiApplication::clipboard()->text();
}
void SmqhEditor::copy()
{
    if (!m_edit) return;
    captureTableClip();
    m_edit->copy();
    if (m_tableClip) m_tableClip->text = QGuiApplication::clipboard()->text();
}
// Cells copied from a table and pasted outside one come in as the cells they
// were: a table whose rows are not header rows unless the copy had them.
void SmqhEditor::paste()
{
    if (!m_edit) return;
    const bool cells = m_tableClip && !m_edit->textCursor().currentTable()
                       && QGuiApplication::clipboard()->text() == m_tableClip->text;
    if (!cells) {
        QTextDocument* doc = m_edit->document();
        const int start = m_edit->textCursor().selectionStart();
        const int before = doc->characterCount() - (m_edit->textCursor().selectionEnd() - start);
        m_edit->paste();
        const int end = start + (doc->characterCount() - before);
        if (end > start) {
            QTextCursor edit(doc);
            edit.joinPreviousEditBlock();
            captureRunFormats(doc, start, end);
            edit.endEditBlock();
        }
        return;
    }
    QTextDocument* doc = m_edit->document();
    const int start = m_edit->textCursor().selectionStart();
    const int sizeBefore = doc->characterCount();
    m_edit->paste();
    const int end = start + (doc->characterCount() - sizeBefore) + 1;
    // The tables the paste made (the ones inside what it added), which only
    // exist for the lookup once the paste has finished; their header rows
    // change within the paste's own undo step.
    QList<QTextTable*> made;
    for (QTextBlock block = doc->findBlock(start); block.isValid() && block.position() <= end; block = block.next()) {
        QTextCursor in(block);
        QTextTable* t = in.currentTable();
        if (t && !made.contains(t) && t->firstPosition() >= start) made.append(t);
    }
    QTextCursor edit(doc);
    edit.joinPreviousEditBlock();
    for (QTextTable* t : made) {
        QTextTableFormat format = t->format();
        if (format.headerRowCount() != m_tableClip->headerRows) {
            format.setHeaderRowCount(qMin(m_tableClip->headerRows, t->rows()));
            t->setFormat(format);
        }
    }
    edit.endEditBlock();
}
void SmqhEditor::selectAll()  { if (m_edit) m_edit->selectAll(); }
bool SmqhEditor::canUndo() const
{
    if (!m_edit || !m_edit->document()) return false;
    return m_edit->document()->isUndoAvailable();
}
bool SmqhEditor::canRedo() const
{
    if (!m_edit || !m_edit->document()) return false;
    return m_edit->document()->isRedoAvailable();
}

void SmqhEditor::setHeadingLevel(int level)
{
    if (!m_edit) return;
    QTextCursor c = m_edit->textCursor();
    QTextBlockFormat bf = c.blockFormat();
    bf.setHeadingLevel(qBound(0, level, 6));
    c.setBlockFormat(bf);
    // Match Word-style visual: bump font size / weight to match the
    // heading. Kept minimal here; ScanMaster's own style engine will
    // own the real look-and-feel.
    QTextCharFormat cf;
    if (level >= 1 && level <= 6) {
        static const int sizes[] = { 24, 18, 14, 12, 10, 9 };
        cf.setFontWeight(QFont::Bold);
        cf.setFontPointSize(sizes[level - 1]);
    } else {
        cf.setFontWeight(QFont::Normal);
        cf.setFontPointSize(9);
    }
    // The size is the level's look now, not one the text was given.
    cf.setProperty(kRunSizeProperty, 0.0);
    // Apply char format to the whole paragraph.
    QTextCursor block = c;
    block.movePosition(QTextCursor::StartOfBlock);
    block.movePosition(QTextCursor::EndOfBlock, QTextCursor::KeepAnchor);
    block.mergeCharFormat(cf);
}

int SmqhEditor::getPlainText(wchar_t* buffer, int capacity) const
{
    if (!m_edit) return 0;
    // Qt's toPlainText() returns paragraphs joined by \n plus any
    // literal \r our Enter interceptor injected. Strip \r first then
    // insert \r\n before each \n so the output is always exactly one
    // \r\n per paragraph break (see getTextRange for the full
    // rationale).
    QString s = m_edit->toPlainText();
    s.replace(QChar('\r'), QString());
    s.replace(QChar('\n'), QStringLiteral("\r\n"));
    const int needed = s.size();
    if (!buffer || capacity <= 0) return needed;
    const int to_copy = (needed < capacity - 1) ? needed : capacity - 1;
    s.toWCharArray(buffer);
    buffer[to_copy] = L'\0';
    return to_copy;
}

// ---- structured HTML export (used by Save) ----
// Qt's own toHtml() is CSS soup keyed to Qt's renderer. Save needs structure
// instead: headings, named styles, alignment, lists, tables, inline
// bold/italic/underline/strike/super/subscript, images and page breaks, as
// plain tags ScanMaster's HTML importer reads back. Images are written as
// <img src="smqh-pos:N"> (N = the image character's document position) so the
// host can fetch their bytes with smqh_editor_get_image_at. A paragraph that is
// only page-break characters (U+000C) becomes <!--smqh-page-->.
namespace {

void appendEscaped(QString& out, const QString& s)
{
    for (const QChar c : s) {
        switch (c.unicode()) {
        case '&': out += QStringLiteral("&amp;"); break;
        case '<': out += QStringLiteral("&lt;"); break;
        case '>': out += QStringLiteral("&gt;"); break;
        case '"': out += QStringLiteral("&quot;"); break;
        case 0x2028: case '\r': case '\n': out += QStringLiteral("<br>"); break;
        default: out += c;
        }
    }
}

// `inHeading`: the editor draws headings bold itself, so bold there is the
// heading's look, not formatting to save (it came back as <b> in every heading).
void appendInline(QString& out, const QTextBlock& block, bool inHeading = false)
{
    for (auto it = block.begin(); !it.atEnd(); ++it) {
        const QTextFragment f = it.fragment();
        if (!f.isValid()) continue;
        const QTextCharFormat cf = f.charFormat();
        const QString text = f.text();
        if (cf.isImageFormat()) {
            const QString alt = cf.property(QTextFormat::ImageAltText).toString();
            for (int k = 0; k < text.size(); ++k) {
                if (text[k] != QChar::ObjectReplacementCharacter) continue;
                out += QStringLiteral("<img src=\"smqh-pos:%1\" alt=\"").arg(f.position() + k);
                appendEscaped(out, alt);
                out += QStringLiteral("\">");
            }
            continue;
        }
        const auto va = cf.verticalAlignment();
        const bool on[] = {
            !inHeading && cf.fontWeight() >= QFont::DemiBold,
            cf.fontItalic(),
            cf.fontUnderline() && !cf.hasProperty(kLinkProperty), // a link's underline is its look
            cf.fontStrikeOut(),
            va == QTextCharFormat::AlignSuperScript,
            va == QTextCharFormat::AlignSubScript,
        };
        static const char* const tags[] = { "b", "i", "u", "s", "sup", "sub" };
        const QString charStyle = cf.property(kCharStyleProperty).toString();
        const QString math = cf.property(kMathProperty).toString();
        const QString comment = cf.property(kCommentProperty).toString();
        const QString bookmark = cf.property(kBookmarkProperty).toString();
        const QString link = cf.property(kLinkProperty).toString();
        const QString note = cf.property(kNoteProperty).toString();
        QString css;
        const QString family = cf.property(kRunFontProperty).toString();
        if (!family.isEmpty() && !family.contains(QLatin1Char('\'')))
            css += QStringLiteral("font-family:'%1';").arg(family);
        const double points = cf.property(kRunSizeProperty).toDouble();
        if (points > 0) css += QStringLiteral("font-size:%1pt;").arg(points);
        auto hex = [](int v) { return QStringLiteral("#%1").arg(v, 6, 16, QLatin1Char('0')).toUpper(); };
        if (link.isEmpty() && cf.hasProperty(kRunColourProperty) && cf.intProperty(kRunColourProperty) >= 0)
            css += QStringLiteral("color:%1;").arg(hex(cf.intProperty(kRunColourProperty)));
        if (cf.hasProperty(kRunHighlightProperty) && cf.intProperty(kRunHighlightProperty) >= 0)
            css += QStringLiteral("background-color:%1;").arg(hex(cf.intProperty(kRunHighlightProperty)));
        if (!note.isEmpty()) {
            out += QStringLiteral("<sup data-noteref=\"");
            appendEscaped(out, note);
            out += QStringLiteral("\">");
            appendEscaped(out, text);
            out += QStringLiteral("</sup>");
            continue;
        }
        if (!link.isEmpty()) {
            out += QStringLiteral("<a href=\"");
            appendEscaped(out, link);
            out += QStringLiteral("\">");
        }
        if (!bookmark.isEmpty()) {
            out += QStringLiteral("<span data-bookmark=\"");
            appendEscaped(out, bookmark);
            out += QStringLiteral("\">");
        }
        if (!comment.isEmpty()) {
            out += QStringLiteral("<span data-comment=\"");
            appendEscaped(out, comment);
            out += QStringLiteral("\">");
        }
        if (!charStyle.isEmpty()) {
            out += QStringLiteral("<span data-char-style=\"");
            appendEscaped(out, charStyle);
            out += QStringLiteral("\">");
        }
        if (!math.isEmpty()) {
            out += QStringLiteral("<span data-math=\"");
            appendEscaped(out, math);
            out += QStringLiteral("\">");
        }
        if (!css.isEmpty()) {
            out += QStringLiteral("<span style=\"");
            appendEscaped(out, css);
            out += QStringLiteral("\">");
        }
        for (int i = 0; i < 6; ++i)
            if (on[i]) out += QStringLiteral("<%1>").arg(QLatin1String(tags[i]));
        appendEscaped(out, text);
        for (int i = 5; i >= 0; --i)
            if (on[i]) out += QStringLiteral("</%1>").arg(QLatin1String(tags[i]));
        if (!css.isEmpty()) out += QStringLiteral("</span>");
        if (!math.isEmpty()) out += QStringLiteral("</span>");
        if (!charStyle.isEmpty()) out += QStringLiteral("</span>");
        if (!comment.isEmpty()) out += QStringLiteral("</span>");
        if (!bookmark.isEmpty()) out += QStringLiteral("</span>");
        if (!link.isEmpty()) out += QStringLiteral("</a>");
    }
}

QString blockAttrs(const QTextBlockFormat& bf)
{
    QString a;
    QString css;
    const Qt::Alignment al = bf.alignment() & Qt::AlignHorizontal_Mask;
    if (al & Qt::AlignHCenter) css += QStringLiteral("text-align:center;");
    else if (al & Qt::AlignRight) css += QStringLiteral("text-align:right;");
    else if (al & Qt::AlignJustify) css += QStringLiteral("text-align:justify;");
    const struct { int property; const char* name; } lengths[] = {
        { kIndentLeftProperty, "margin-left" }, { kIndentRightProperty, "margin-right" },
        { kIndentFirstProperty, "text-indent" }, { kSpaceBeforeProperty, "margin-top" },
        { kSpaceAfterProperty, "margin-bottom" },
    };
    for (const auto& l : lengths) {
        const int twips = bf.intProperty(l.property);
        if (twips != 0) css += QStringLiteral("%1:%2pt;").arg(QLatin1String(l.name)).arg(twips / 20.0);
    }
    if (bf.intProperty(kLineSpacingProperty) > 0)
        css += QStringLiteral("line-height:%1;").arg(bf.intProperty(kLineSpacingProperty) / 240.0);
    css.chop(1); // the last ';'
    if (!css.isEmpty()) a += QStringLiteral(" style=\"%1\"").arg(css);
    const QVariant sn = bf.property(QTextFormat::UserProperty);
    if (bf.headingLevel() == 0 && sn.isValid() && !sn.toString().isEmpty()) {
        a += QStringLiteral(" data-style=\"");
        appendEscaped(a, sn.toString());
        a += QLatin1Char('"');
    }
    const QString lang = bf.property(QTextFormat::UserProperty + 1).toString();
    if (!lang.isEmpty()) {
        a += QStringLiteral(" lang=\"");
        appendEscaped(a, lang);
        a += QLatin1Char('"');
    }
    if (bf.hasProperty(QTextFormat::LayoutDirection) && bf.layoutDirection() == Qt::RightToLeft)
        a += QStringLiteral(" dir=\"rtl\"");
    return a;
}

bool isOrdered(const QTextList* list)
{
    const auto st = list->format().style();
    return st == QTextListFormat::ListDecimal || st == QTextListFormat::ListLowerAlpha
        || st == QTextListFormat::ListUpperAlpha || st == QTextListFormat::ListLowerRoman
        || st == QTextListFormat::ListUpperRoman;
}

void appendParagraph(QString& out, const QTextBlock& block, bool inCell)
{
    const QString text = block.text();
    if (!inCell && !text.isEmpty() && text.count(QChar(0x0C)) == text.size()) {
        out += QStringLiteral("<!--smqh-page-->\n");
        return;
    }
    const QTextBlockFormat bf = block.blockFormat();
    const int level = bf.headingLevel();
    const QString tag = (level >= 1) ? QStringLiteral("h%1").arg(qMin(level, 6)) : QStringLiteral("p");
    out += QLatin1Char('<') + tag + blockAttrs(bf) + QLatin1Char('>');
    appendInline(out, block, level >= 1);
    out += QStringLiteral("</") + tag + QStringLiteral(">\n");
}

void appendFrame(QString& out, QTextFrame* frame, bool inCell);

void appendTable(QString& out, QTextTable* table)
{
    const QString description = table->format().property(kTableDescriptionProperty).toString();
    const QString title = table->format().property(kTableTitleProperty).toString();
    const bool firstColumnHeader = table->format().property(kTableFirstColumnProperty).toBool();
    const QTextTableFormat tableFormat = table->format();
    QString look;
    if (tableFormat.border() <= 0) look += QStringLiteral(" border=\"0\"");
    if (tableFormat.alignment() & Qt::AlignHCenter) look += QStringLiteral(" style=\"margin-left:auto;margin-right:auto\"");
    else if (tableFormat.alignment() & Qt::AlignRight) look += QStringLiteral(" style=\"margin-left:auto\"");
    out += QStringLiteral("<table") + look
        + (description.isEmpty() ? QString() : QStringLiteral(" title=\"%1\"").arg(description.toHtmlEscaped()))
        + QStringLiteral(">\n");
    if (!title.isEmpty()) out += QStringLiteral("<caption>%1</caption>\n").arg(title.toHtmlEscaped());
    {
        const QList<QTextLength> widths = tableFormat.columnWidthConstraints();
        bool any = false;
        for (const QTextLength& w : widths) if (w.type() == QTextLength::FixedLength) any = true;
        if (any && widths.size() == table->columns()) {
            out += QStringLiteral("<colgroup>");
            for (const QTextLength& w : widths) {
                if (w.type() != QTextLength::FixedLength) { out += QStringLiteral("<col/>"); continue; }
                const int twips = qRound(w.rawValue() * 15);
                out += QStringLiteral("<col style=\"width:%1pt\"/>").arg(twips % 20 == 0 ? QString::number(twips / 20) : QString::number(twips / 20.0, 'f', 1));
            }
            out += QStringLiteral("</colgroup>\n");
        }
    }
    // Header rows (screen readers' column headers) in <thead>.
    const int headers = qBound(0, table->format().headerRowCount(), table->rows());
    for (int r = 0; r < table->rows(); ++r) {
        if (r == 0 && headers > 0) out += QStringLiteral("<thead>\n");
        if (r == headers && headers > 0) out += QStringLiteral("</thead>\n<tbody>\n");
        out += QStringLiteral("<tr>");
        for (int c = 0; c < table->columns(); ++c) {
            const QTextTableCell cell = table->cellAt(r, c);
            if (cell.row() != r || cell.column() != c) continue; // covered by a span
            const bool rowHeaderCell = firstColumnHeader && c == 0 && r >= headers;
            out += rowHeaderCell ? QStringLiteral("<th scope=\"row\"") : QStringLiteral("<td");
            if (cell.columnSpan() > 1) out += QStringLiteral(" colspan=\"%1\"").arg(cell.columnSpan());
            if (cell.rowSpan() > 1) out += QStringLiteral(" rowspan=\"%1\"").arg(cell.rowSpan());
            const QBrush shadeBrush = cell.format().background();
            if (shadeBrush.style() != Qt::NoBrush)
                out += QStringLiteral(" style=\"background-color:%1\"").arg(shadeBrush.color().name().toUpper());
            const auto vertical = cell.format().verticalAlignment();
            if (vertical == QTextCharFormat::AlignMiddle) out += QStringLiteral(" valign=\"middle\"");
            else if (vertical == QTextCharFormat::AlignBottom) out += QStringLiteral(" valign=\"bottom\"");
            out += QLatin1Char('>');
            for (auto it = cell.begin(); !it.atEnd(); ++it) {
                if (QTextFrame* child = it.currentFrame()) appendFrame(out, child, true);
                else if (it.currentBlock().isValid()) appendParagraph(out, it.currentBlock(), true);
            }
            out += rowHeaderCell ? QStringLiteral("</th>") : QStringLiteral("</td>");
        }
        out += QStringLiteral("</tr>\n");
    }
    if (headers > 0) out += headers == table->rows() ? QStringLiteral("</thead>\n") : QStringLiteral("</tbody>\n");
    out += QStringLiteral("</table>\n");
}

// The opening tag of a list: its numbering style (type) and start number, when they are not the defaults.
QString listOpenTag(const QTextList* list)
{
    const auto st = list->format().style();
    QString tag = isOrdered(list) ? QStringLiteral("<ol") : QStringLiteral("<ul");
    if (st == QTextListFormat::ListLowerAlpha) tag += QStringLiteral(" type=\"a\"");
    else if (st == QTextListFormat::ListUpperAlpha) tag += QStringLiteral(" type=\"A\"");
    else if (st == QTextListFormat::ListLowerRoman) tag += QStringLiteral(" type=\"i\"");
    else if (st == QTextListFormat::ListUpperRoman) tag += QStringLiteral(" type=\"I\"");
    if (isOrdered(list) && list->format().start() > 1)
        tag += QStringLiteral(" start=\"%1\"").arg(list->format().start());
    return tag + QStringLiteral(">\n");
}

void appendFrame(QString& out, QTextFrame* frame, bool inCell)
{
    // The lists open, outermost first: a list nested in another (its indent is deeper) is
    // written inside the item before it, as HTML does.
    QVector<QTextList*> open;
    auto closeTo = [&](int depth) {
        while (open.size() > depth) {
            QTextList* l = open.takeLast();
            out += isOrdered(l) ? QStringLiteral("</ol>\n") : QStringLiteral("</ul>\n");
            if (!open.isEmpty()) out += QStringLiteral("</li>\n");
        }
    };
    auto closeList = [&]() { closeTo(0); };
    for (auto it = frame->begin(); !it.atEnd(); ++it) {
        if (QTextFrame* child = it.currentFrame()) {
            closeList();
            if (auto* table = qobject_cast<QTextTable*>(child)) appendTable(out, table);
            else appendFrame(out, child, inCell);
            continue;
        }
        const QTextBlock block = it.currentBlock();
        if (!block.isValid()) continue;
        QTextList* list = block.textList();
        if (!list) {
            closeList();
            appendParagraph(out, block, inCell);
            continue;
        }
        if (open.isEmpty() || open.last() != list) {
            const int depth = qMax(1, list->format().indent());
            const int at = open.indexOf(list);
            if (at >= 0) {
                closeTo(at + 1);                       // back in a list still open
            } else {
                // A list one level in goes inside the item before it; anything else is a new list.
                if (depth <= open.size()) closeTo(depth - 1);
                if (!open.isEmpty()) {
                    if (out.endsWith(QStringLiteral("</li>\n"))) out.chop(6);
                    else out += QStringLiteral("<li>");
                    out += QLatin1Char('\n');
                }
                open.append(list);
                out += listOpenTag(list);
            }
        }
        out += QStringLiteral("<li") + blockAttrs(block.blockFormat()) + QLatin1Char('>');
        appendInline(out, block);
        out += QStringLiteral("</li>\n");
    }
    closeList();
}

} // namespace

void SmqhEditor::announce(const wchar_t* text, bool assertive)
{
    if (!m_edit || !text) return;
    // Qt's Windows accessibility bridge turns this into UiaRaiseNotificationEvent,
    // which screen readers speak (the host's browse mode uses it).
    QAccessibleAnnouncementEvent ev(m_edit, QString::fromWCharArray(text));
    ev.setPoliteness(assertive ? QAccessible::AnnouncementPoliteness::Assertive
                               : QAccessible::AnnouncementPoliteness::Polite);
    QAccessible::updateAccessibility(&ev);
}

// Kinds: 1 = list item, 2 = table cell, 3 = image. `group` identifies the list
// or table a block belongs to (each image is its own group), so the host can
// move to the next *list* or *table* rather than the next item or cell.
int SmqhEditor::getElements(int* starts, int* kinds, int* groups, int capacity) const
{
    if (!m_edit || !m_edit->document()) return 0;
    QHash<const void*, int> listIds, tableIds;
    int n = 0;
    auto add = [&](int start, int kind, int group) {
        if (starts && kinds && groups && n < capacity) {
            starts[n] = start;
            kinds[n] = kind;
            groups[n] = group;
        }
        ++n;
    };
    QTextDocument* doc = m_edit->document();
    for (QTextBlock b = doc->begin(); b.isValid(); b = b.next()) {
        if (QTextList* list = b.textList()) {
            auto it = listIds.find(list);
            if (it == listIds.end()) it = listIds.insert(list, listIds.size());
            add(b.position(), 1, it.value());
        }
        if (QTextTable* table = QTextCursor(b).currentTable()) {
            auto it = tableIds.find(table);
            if (it == tableIds.end()) it = tableIds.insert(table, tableIds.size());
            add(b.position(), 2, it.value());
        }
        for (auto f = b.begin(); !f.atEnd(); ++f) {
            if (f.fragment().isValid() && f.fragment().charFormat().isImageFormat()) {
                add(f.fragment().position(), 3, f.fragment().position());
                break;
            }
        }
    }
    return n;
}

void SmqhEditor::applyExtraSelections()
{
    if (!m_edit) return;
    m_edit->setExtraSelections(m_highlightSel + m_spellSel);
}

void SmqhEditor::setHighlights(const int* starts, const int* ends, const int* colors, int count)
{
    if (!m_edit) return;
    m_highlightSel.clear();
    QTextDocument* doc = m_edit->document();
    const int len = doc ? doc->characterCount() : 0;
    for (int i = 0; i < count; ++i) {
        const int a = starts[i], b = ends[i];
        if (a < 0 || b <= a || b > len) continue;
        QTextEdit::ExtraSelection sel;
        sel.cursor = QTextCursor(doc);
        sel.cursor.setPosition(a);
        sel.cursor.setPosition(b, QTextCursor::KeepAnchor);
        sel.format.setBackground(QColor::fromRgb(QRgb(colors[i] & 0xFFFFFF)));
        m_highlightSel.append(sel);
    }
    applyExtraSelections();
}

void SmqhEditor::setMarks(const int* starts, const int* ends, int count)
{
    if (!m_edit) return;
    // Extra selections are drawn over the text without touching the
    // document, its undo stack or its accessibility tree.
    QList<QTextEdit::ExtraSelection> marks;
    QTextDocument* doc = m_edit->document();
    const int len = doc ? doc->characterCount() : 0;
    for (int i = 0; i < count; ++i) {
        const int a = starts[i], b = ends[i];
        if (a < 0 || b <= a || b > len) continue;
        QTextEdit::ExtraSelection sel;
        sel.cursor = QTextCursor(doc);
        sel.cursor.setPosition(a);
        sel.cursor.setPosition(b, QTextCursor::KeepAnchor);
        sel.format.setUnderlineStyle(QTextCharFormat::SpellCheckUnderline);
        sel.format.setUnderlineColor(Qt::red);
        marks.append(sel);
    }
    m_spellSel = marks;
    applyExtraSelections();
}

int SmqhEditor::getStructuredHtml(wchar_t* buffer, int capacity) const
{
    if (!m_edit || !m_edit->document()) return 0;
    // Built on every call (size query, then fill); a save calls it twice,
    // which is cheap next to encoding the file.
    QString s = QStringLiteral("<html><body>\n");
    appendFrame(s, m_edit->document()->rootFrame(), false);
    s += QStringLiteral("</body></html>\n");
    const int needed = s.size();
    if (!buffer || capacity <= 0) return needed;
    const int to_copy = (needed < capacity - 1) ? needed : capacity - 1;
    memcpy(buffer, s.utf16(), size_t(to_copy) * sizeof(wchar_t));
    buffer[to_copy] = L'\0';
    return to_copy;
}

void SmqhEditor::setGeometry(int x, int y, int w, int h)
{
    if (!m_edit) return;
    // Since the QTextEdit's HWND was reparented to a foreign HWND
    // via Win32 SetParent (WS_CHILD), Qt's QWindow-level geometry
    // model still thinks it's a top-level window and any
    // QWidget::setGeometry or m_edit->resize routes through QWindow
    // which applies frame-margin compensation using SCREEN
    // coordinates - fighting the parent-client coordinates we want.
    // MoveWindow on the raw HWND is the only unambiguous path: it
    // uses parent-client coords for WS_CHILD, Qt gets a normal
    // WM_WINDOWPOSCHANGED / WM_SIZE from the OS and updates its
    // viewport accordingly. No follow-up Qt-side call needed.
#ifdef _WIN32
    if (m_qwindow) {
        HWND hwnd = reinterpret_cast<HWND>(m_qwindow->winId());
        MoveWindow(hwnd, x, y, w, h, TRUE);
    }
#endif
}

void SmqhEditor::setEventCallback(smqh_event_cb_t cb, void* user_data)
{
    m_cb = cb;
    m_cb_user = user_data;
}

smqh_editor_t* SmqhEditor::handle()
{
    // We store the handle inline; the host frees it via smqh_editor_destroy.
    // The struct's lifetime is tied to `this`.
    static thread_local smqh_editor_t placeholder{};
    (void)placeholder;
    return reinterpret_cast<smqh_editor_t*>(this);
}

void SmqhEditor::onTextChanged()
{
#ifdef _WIN32
    // Notify AT clients that the widget's text content changed. NVDA
    // subscribes to EVENT_OBJECT_VALUECHANGE on edit-class controls
    // (its standard hook for RichEdit's own EN_CHANGE-equivalent).
    // Without this, NVDA polls the current line and re-reads it
    // every poll because there's no signal that anything moved.
    if (m_qwindow) {
        HWND h = reinterpret_cast<HWND>(m_qwindow->winId());
        if (h) NotifyWinEvent(EVENT_OBJECT_VALUECHANGE, h, OBJID_CLIENT, CHILDID_SELF);
    }
#endif
    emitEvent(SMQH_EVT_TEXT_CHANGED);
}

void SmqhEditor::onSelectionChanged()
{
#ifdef _WIN32
    // Fire the classic MSAA caret-moved event that RichEdit fires on
    // every arrow-key press. NVDA uses this to advance its line
    // tracker; without it NVDA can't tell that Down-arrow actually
    // moved off the current line, so it announces the same line
    // over and over even though the caret in the widget really did
    // move. Complements the value-change signal in onTextChanged.
    if (m_qwindow) {
        HWND h = reinterpret_cast<HWND>(m_qwindow->winId());
        if (h) {
            NotifyWinEvent(EVENT_OBJECT_LOCATIONCHANGE, h, OBJID_CARET, CHILDID_SELF);
            NotifyWinEvent(EVENT_OBJECT_TEXTSELECTIONCHANGED, h, OBJID_CLIENT, CHILDID_SELF);
        }
    }
#endif
    emitEvent(SMQH_EVT_SELECTION_CHANGED);
}

// Retained as a no-op passthrough to keep the QObject::eventFilter
// hook wired for future keyboard-level customisation. Prior versions
// tried injecting a literal \r before Qt's paragraph break to make
// NVDA see CRLF between lines; that produced two linefeeds in NVDA's
// character-navigation output because Qt's UIA text stream
// normalises \r to \n during storage. The real underlying issue is
// caret/text-change UIA event notification, addressed via
// UiaRaiseAutomationEvent in onSelectionChanged / onTextChanged
// below.
bool SmqhEditor::eventFilter(QObject* obj, QEvent* ev)
{
    // Host key filter (browse mode). Checked here rather than in the host's
    // Win32 message loop because Qt's own processEvents also drains that
    // queue, so keys can reach Qt without passing through the host loop.
    if (obj == m_edit && ev->type() == QEvent::KeyPress && (equationKey(static_cast<QKeyEvent*>(ev)) || wordKey(static_cast<QKeyEvent*>(ev)))) return true;
    if (m_keyCb && obj == m_edit && ev->type() == QEvent::KeyPress) {
        auto* ke = static_cast<QKeyEvent*>(ev);
        const Qt::KeyboardModifiers m = ke->modifiers();
        const int mods = ((m & Qt::ShiftModifier) ? 1 : 0) | ((m & Qt::ControlModifier) ? 2 : 0)
                       | ((m & Qt::AltModifier) ? 4 : 0) | ((m & Qt::MetaModifier) ? 8 : 0);
        if (m_keyCb(reinterpret_cast<smqh_editor_t*>(this), int32_t(ke->nativeVirtualKey()), mods, m_keyUser)) {
            return true;
        }
    }
    return QObject::eventFilter(obj, ev);
}

void SmqhEditor::emitEvent(smqh_event_kind_t kind)
{
    if (m_cb) {
        m_cb(reinterpret_cast<smqh_editor_t*>(this), kind, m_cb_user);
    }
}

// ---- QApplication accessor for the C ABI layer ----
extern "C" {

void smqh_internal_ensure_qapp()
{
    ensureQApplication();
}

void smqh_internal_pump()
{
    if (auto* app = QCoreApplication::instance()) {
        app->processEvents(QEventLoop::AllEvents);
    }
}

} // extern "C"
