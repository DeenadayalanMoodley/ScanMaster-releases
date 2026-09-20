#ifndef SMQH_QT_HOST_INTERNAL_H
#define SMQH_QT_HOST_INTERNAL_H

#include "scanmaster_qt_host.h"

#include <QObject>
#include <QPointer>
#include <QTextEdit>
#include <QWindow>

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
    int getPlainText(wchar_t* buffer, int capacity) const;

    void getSelection(int* start, int* end) const;
    void setSelection(int start, int end);
    int documentLength() const;
    int getTextRange(int start, int end, wchar_t* buffer, int capacity) const;
    void insertAtCaret(const wchar_t* text);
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
    bool canUndo() const;
    bool canRedo() const;
    // Fills each out-param with 1 (on), 0 (off), or -1 (mixed).
    void getBiluFormatting(int* bold, int* italic, int* underline) const;
    void getSuperSubStrike(int* sup, int* sub, int* strike) const;
    void setGeometry(int x, int y, int w, int h);
    void setEventCallback(smqh_event_cb_t cb, void* user_data);
    void installUiaFilter(smqh_wm_getobject_cb_t cb, void* user_data);

    // Match `hwnd` against the editor's outer HWND or any HWND owned
    // by the widget/viewport - used by the native event filter to
    // scope its WM_GETOBJECT intercept to just our widget's windows.
    bool ownsHwnd(void* hwnd) const;

    smqh_wm_getobject_cb_t uiaCallback() const { return m_uia_cb; }
    void* uiaCallbackUser() const { return m_uia_cb_user; }

    // Opaque handle passed back to the host through the C ABI.
    smqh_editor_t* handle();

private slots:
    void onSelectionChanged();
    void onContentsChange(int position, int charsRemoved, int charsAdded);

private:
    void emitEvent(smqh_event_kind_t kind);

    QPointer<QTextEdit> m_edit;
    QWindow* m_qwindow = nullptr;
    smqh_event_cb_t m_cb = nullptr;
    void* m_cb_user = nullptr;
    smqh_wm_getobject_cb_t m_uia_cb = nullptr;
    void* m_uia_cb_user = nullptr;
    // Snapshot of the plain-text document as of the last contentsChange
    // dispatch. Kept so QAccessibleTextRemoveEvent can carry the string
    // that was actually removed (contentsChange fires post-change, so
    // the removed slice is no longer in the document itself).
    QString m_lastText;
};

// Bridge between the opaque C handle and the C++ object.
struct smqh_editor_ {
    SmqhEditor* self;
};

#endif // SMQH_QT_HOST_INTERNAL_H
