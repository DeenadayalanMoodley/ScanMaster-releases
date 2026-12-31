#ifndef SMQH_QT_HOST_INTERNAL_H
#define SMQH_QT_HOST_INTERNAL_H

#include "scanmaster_qt_host.h"

#include <atomic>
#include <memory>
#include <thread>
#include <vector>

#include <QByteArray>
#include <QFont>
#include <QObject>
#include <QString>
#include <QTextDocument>
#include <QTextOption>
#include <QPoint>
#include <QPointer>
#include <QTextEdit>
#include <QPainterPath>
#include <QHash>
#include <QWindow>

struct SmqhTableClip;

class SmqhEditor : public QObject {
    Q_OBJECT
public:
    SmqhEditor(void* parentHwnd, int x, int y, int w, int h);
    ~SmqhEditor() override;

    // QObject event filter override - intercepts key events on the
    // QTextEdit so we can plant literal \r / \f control characters
    // in the document at paragraph and page-break boundaries (see
    // eventFilter impl for the NVDA rationale).
    bool eventFilter(QObject* obj, QEvent* ev) override;

    void* hwnd() const;
    void setPlainText(const wchar_t* text);
    void insertHtml(const wchar_t* html);
    void loadHtmlDocument(const wchar_t* html, const smqh_image_t* images, int image_count);
    int getPlainText(wchar_t* buffer, int capacity) const;
    // Whole document as simple structural HTML for Save (see the .cpp).
    int getStructuredHtml(wchar_t* buffer, int capacity) const;
    // Screen-reader announcement (UIA notification via Qt's announcement event).
    void announce(const wchar_t* text, bool assertive);
    // Lists, tables and images: (start position, kind, group) triples.
    int getElements(int* starts, int* kinds, int* groups, int capacity) const;
    // Spelling marks: red wavy underlines as extra selections (not part of the document).
    void setMarks(const int* starts, const int* ends, int count);
    // Reading highlights: background colours (0xRRGGBB) over ranges, drawn under the spelling marks.
    void setHighlights(const int* starts, const int* ends, const int* colors, int count);
    // Language tag (e.g. "fr-FR") of the paragraphs the selection touches; empty clears it.
    void setBlockLanguage(const wchar_t* tag);
    // 1 right-to-left, 0 left-to-right, for the paragraphs the selection touches.
    void setBlockDirection(int rtl);

    // Background document load: a worker thread builds a detached QTextDocument
    // (chunk by chunk, reporting percent); the UI thread swaps it in on finish.
    bool loadHtmlBegin(const wchar_t* const* chunks, int chunk_count,
                       const smqh_image_t* images, int image_count);
    int  loadHtmlPoll(int* percent) const;   // 0 none, 1 running, 2 done, 3 failed/cancelled
    bool loadHtmlFinish();
    void loadHtmlCancel();

    void getSelection(int* start, int* end) const;
    void setSelection(int start, int end);
    int documentLength() const;
    int getTextRange(int start, int end, wchar_t* buffer, int capacity) const;
    void insertAtCaret(const wchar_t* text);
    void insertHtmlAfterBlock(const wchar_t* html);
    void insertHtmlDocumentAtCaret(const wchar_t* html, const smqh_image_t* images, int image_count);
    void replaceRange(int start, int end, const wchar_t* text);

    void setBold(bool on);
    void setItalic(bool on);
    void setUnderline(bool on);
    void setSuperscript(bool on);
    void setSubscript(bool on);
    void setStrikethrough(bool on);
    void setFontFamily(const wchar_t* family);
    void setFontSize(double points);
    int  getFontFamily(wchar_t* buffer, int capacity) const;
    double getFontSize() const;
    void setAlignment(const wchar_t* alignment);
    int  getAlignment(wchar_t* buffer, int capacity) const;
    void setForegroundColor(int rgb);
    void setHighlightColor(int rgb_or_minus_one);
    int  getForegroundColor() const;
    int  getHighlightColor() const;
    void setHeadingLevel(int level);
    void focus();
    bool isDirty() const;
    void markDirty();
    void markClean();
    void setWholeDocumentFontAndColor(const wchar_t* family, double points, int fore_rgb);
    void setZoomPercent(int percent);
    void setBackgroundColor(int rgb_or_minus_one);
    int  insertImageAtCaret(const uint8_t* bytes, int byte_count,
                            const wchar_t* alt_text_utf16,
                            int width, int height);
    // Read the image fragment at `position`. Two-pass: pass null
    // buffers to size, pass allocated buffers to fill. Returns 1 if
    // an image was found (and out params are populated), 0 if not.
    // out_bytes_needed / out_alt_wchars_needed are always written.
    int  getImageAt(int position,
                    uint8_t* out_bytes, int bytes_capacity,
                    int* out_bytes_needed,
                    wchar_t* out_alt_utf16, int alt_capacity,
                    int* out_alt_wchars_needed) const;
    // Set alt text on the image fragment at `position`. Returns 1
    // if an image was found and updated, 0 otherwise.
    int  setImageAltTextAt(int position, const wchar_t* alt_utf16);

    // Fills range arrays and a concatenated names buffer; returns
    // range count or negative value if buffer too small (see header).
    int  getParagraphStyleRanges(int* out_starts, int* out_ends, int capacity,
                                 wchar_t* out_names_utf16, int names_capacity,
                                 int* out_names_bytes_needed) const;
    void setParagraphStyleName(const wchar_t* name);
    // Reading-only: the paragraphs that carry a language tag (Format > Language), as ranges
    // with the tag; same buffer convention as getParagraphStyleRanges. Paragraphs with no tag are left out.
    int  getParagraphLanguages(int* out_starts, int* out_ends, int capacity,
                               wchar_t* out_tags_utf16, int tags_capacity,
                               int* out_tags_wchars_needed) const;
    void setListType(int list_type);
    void setLeftIndentTwips(int twips);
    void setSpaceBeforeTwips(int twips);
    void setSpaceAfterTwips(int twips);
    void setReadOnly(bool on);
    bool isReadOnly() const;
    int  getSelectedText(wchar_t* buffer, int capacity) const;
    void undo();
    void redo();
    void cut();
    void copy();
    void paste();
    void selectAll();
    void deleteAction(int action);
    void setCharStyle(const QString& name);
    QString charStyleRanges() const;
    // Many stretches at once ("start\tend\tname\n"), one undo step, caret untouched.
    int applyCharStyles(const QString& spec);
    QString charStyleAt(int position) const;
    QString mathRanges() const;
    // Typeset equations (a trial): the picture of each equation's MathML, drawn over its readable text. Nothing
    // changes until a picture is given.
    void setEquationPicture(const QString& mathml, const QString& svg);
    void setEquationWirePath(const QString& path) { setEquationWire(path); }
    void paintEquations(QPainter& painter);
    // Marks on the text: UserProperty + kCommentMark (a comment's id) or
    // + kBookmarkMark (a bookmark's name).
    static constexpr int kCommentMark = 4;
    static constexpr int kBookmarkMark = 5;
    // A hyperlink: its address is the mark (UserProperty + kLinkMark); the
    // text is also drawn blue and underlined.
    static constexpr int kLinkMark = 6;
    // Printing: the document laid out for a page `wpx` x `hpx` device pixels
    // (at `dpiX` x `dpiY`) and drawn a band at a time, exactly as the editor
    // draws it. Returns the number of pages.
    int printBegin(int dpiX, int dpiY, int wpx, int hpx);
    // The document page (separated by page-break characters) printed page
    // `page` falls in.
    int printPageDomIndex(int page) const;
    // Draws source rows [srcY, srcY + srcH) of printed page `page`, scaled
    // to outW x outH, into `bgra` (outW * outH * 4 bytes, opaque).
    bool printRender(int page, int srcY, int srcH, int outW, int outH, unsigned char* bgra);
    void printEnd();
    void setLink(const QString& url);
    void insertLink(const QString& url, const QString& text);
    void setMark(int offset, const QString& id);
    QString markRanges(int offset) const;
    QString markAt(int offset, int position) const;
    QString formatAt(int position) const;
    QString tableCellInfo(int position) const;
    int setTableProperties(const QString& title, const QString& description, bool firstColumn, int headerRows, int alignment, int borders);
    bool moveToCell(bool forward);
    bool moveCellDirection(int direction);
    // `where`: 1 rows above, 2 rows below, 3 columns left, 4 columns right,
    // 5 cells shifting right, 6 cells shifting down; 7 select the cell, 8 the
    // row, 9 the column, 10 the table; 11 delete cells shifting left, 12 up,
    // 13 rows, 14 columns, 15 the table.
    // 16 merge the selected cells, 17 split the cell into `a` columns and `b`
    // rows, 18-26 align cells (top/middle/bottom x left/centre/right), 27
    // header row on/off, 28 convert the table to text (`a`: 0 tabs, 1
    // paragraphs, 2 commas, 3 semicolons), 29 convert the selected text to a
    // table (`a` as above, `b` columns for paragraphs), 30 sort by column `a`
    // (-1: the cursor's; `b`: 1 descending, 2 numbers), 31/32 move rows
    // up/down, 33/34 sum of the cells above/left.
    int tableCommand(int where, int a = 0, int b = 0);
    QString mathAt(int position) const;
    void insertMath(const QString& mathml, const QString& text);
    bool canUndo() const;
    bool canRedo() const;
    // Fills each out-param with 1 (on), 0 (off), or -1 (mixed).
    void getBiluFormatting(int* bold, int* italic, int* underline) const;
    void getSuperSubStrike(int* sup, int* sub, int* strike) const;
    void setGeometry(int x, int y, int w, int h);
    void setEventCallback(smqh_event_cb_t cb, void* user_data);
    void setKeyFilter(smqh_key_cb_t cb, void* user_data) { m_keyCb = cb; m_keyUser = user_data; }
    void installUiaFilter(smqh_wm_getobject_cb_t cb, void* user_data);

    // Match `hwnd` against the editor's outer HWND or any HWND owned
    // by the widget/viewport - used by the native event filter to
    // scope its WM_GETOBJECT intercept to just our widget's windows.
    bool ownsHwnd(void* hwnd) const;
    // The editor's own native window (not a child of it).
    bool isEditorWindow(void* hwnd) const;

    smqh_wm_getobject_cb_t uiaCallback() const { return m_uia_cb; }
    void* uiaCallbackUser() const { return m_uia_cb_user; }

    // Opaque handle passed back to the host through the C ABI.
    smqh_editor_t* handle();

private slots:
    void onTextChanged();
    void onSelectionChanged();

private:
    void emitEvent(smqh_event_kind_t kind);
public:
    QPoint contextMenuPoint() const { return m_contextMenuPoint; }
private:
    void onContextMenuRequested(const QPoint& viewportPos);
    QPoint m_contextMenuPoint;
    void loadWorker();
    void loadJoin();

    struct PendingImage { QByteArray blob; QString alt; int width = 0; int height = 0; };
    std::thread m_loader;
    std::atomic<int>  m_loadState{0};
    std::atomic<int>  m_loadPercent{0};
    std::atomic<bool> m_loadCancel{false};
    std::vector<QString> m_loadChunks;
    std::vector<PendingImage> m_loadImages;
    QFont m_loadFont;
    qreal m_loadMargin = 4;
    QTextOption m_loadOption;
    QTextDocument* m_loadedDoc = nullptr;

    // A table insert in the undo history: where the history stood after the
    // last time it was done or undone, and the cursor on either side of it.
    struct TableStep {
        int steps;
        int before;
        int after;
        bool undone = false;
    };
    QList<TableStep> m_tableSteps;
    void recordTableStep(int before, int after);
    int insertTableCells(bool down);
    int selectInTable(int what);
    int deleteInTable(int what);
    int tableAction(int what, int a, int b);
    int pasteTableParts(int what);
    int tableGo(int what, int a, int b);
    int splitTableAtRow();
    int cutTableLines(int what);
    void captureTableClip();
    std::shared_ptr<SmqhTableClip> m_tableClip;
    QPointer<QTextDocument> m_watchedDocument;
    void stepHistory(bool redo);
    QPointer<QTextEdit> m_edit;
    struct EquationPicture { QPainterPath path; double widthPt = 0, heightPt = 0; };
    QHash<QString, EquationPicture> m_equationPictures;
    // Moving through an equation: the caret goes through its readable text a symbol at a time; Ctrl+arrows go a part
    // (a symbol, number, operator, bracket or script) at a time and carry on out of it. The NVDA add-on is told
    // each move through a small file (m_equationWirePath).
    QString m_equationWirePath;
    int m_wireSeq = 0;
    int m_prevCaret = 0;
    bool m_prevInvolved = false;
    int m_moveUnit = 0;   // 0 a symbol, 1 a part (set around a Ctrl+arrow move)
    void setEquationWire(const QString& path);
    void onEquationCursor();
    bool equationKey(QKeyEvent* ke);
    bool wordKey(QKeyEvent* ke);
    int wordTarget(int pos, bool forward) const;
    bool equationAround(int pos, bool forward, int& s, int& e) const;
    QList<QPair<int, int>> equationParts(int s, int e) const;   // (start, length) of each part, from s
    QString textBetween(int a, int b) const;
    QString mathCharAt(int index) const;
    std::unique_ptr<QTextDocument> m_printDoc;
    std::unique_ptr<QImage> m_printDevice;
    int m_printPageH = 0;
    int m_printPageW = 0;
    std::vector<int> m_printBlockDom;   // block number -> document page
    QWindow* m_qwindow = nullptr;
    smqh_event_cb_t m_cb = nullptr;
    smqh_key_cb_t m_keyCb = nullptr;
    // Extra-selection layers: reading highlights, then spelling marks.
    QList<QTextEdit::ExtraSelection> m_highlightSel;
    QList<QTextEdit::ExtraSelection> m_spellSel;
    void applyExtraSelections();
    void* m_keyUser = nullptr;
    void* m_cb_user = nullptr;
    smqh_wm_getobject_cb_t m_uia_cb = nullptr;
    void* m_uia_cb_user = nullptr;
};

// Bridge between the opaque C handle and the C++ object.
struct smqh_editor_ {
    SmqhEditor* self;
};

#endif // SMQH_QT_HOST_INTERNAL_H
