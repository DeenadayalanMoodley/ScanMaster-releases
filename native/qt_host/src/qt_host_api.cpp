// Thin C ABI layer. Casts C handles to C++ SmqhEditor*, forwards calls.
#include "qt_host.h"

#include <QAccessible>
#include <QApplication>
#include <QGuiApplication>
#include <QStyleHints>
#include <QCoreApplication>
#include <QEvent>

extern "C" {

// Provided by qt_host.cpp.
void smqh_internal_ensure_qapp();
void smqh_internal_pump();

SMQH_API smqh_status_t SMQH_CALL smqh_init(void)
{
    smqh_internal_ensure_qapp();
    return SMQH_OK;
}

SMQH_API void SMQH_CALL smqh_pump_events(void)
{
    smqh_internal_pump();
}

SMQH_API void SMQH_CALL smqh_set_wheel_scroll_lines(int32_t lines)
{
    smqh_internal_ensure_qapp();
    if (lines > 0) QApplication::setWheelScrollLines(lines);
}

SMQH_API void SMQH_CALL smqh_set_color_scheme(int32_t scheme)
{
    smqh_internal_ensure_qapp();
    QGuiApplication::styleHints()->setColorScheme(
        scheme == 2 ? Qt::ColorScheme::Dark : scheme == 1 ? Qt::ColorScheme::Light : Qt::ColorScheme::Unknown);
}

SMQH_API void SMQH_CALL smqh_shutdown(void)
{
    if (!QCoreApplication::instance()) return;
    QAccessible::setActive(false);
    QCoreApplication::sendPostedEvents(nullptr, QEvent::DeferredDelete);
    QCoreApplication::processEvents();
    QCoreApplication::sendPostedEvents(nullptr, QEvent::DeferredDelete);
}

SMQH_API smqh_editor_t* SMQH_CALL smqh_editor_create(
    void* parent_hwnd, int32_t x, int32_t y, int32_t width, int32_t height)
{
    if (width <= 0 || height <= 0) return nullptr;
    auto* editor = new SmqhEditor(parent_hwnd, x, y, width, height);
    return reinterpret_cast<smqh_editor_t*>(editor);
}

SMQH_API void* SMQH_CALL smqh_editor_hwnd(smqh_editor_t* editor)
{
    if (!editor) return nullptr;
    return reinterpret_cast<SmqhEditor*>(editor)->hwnd();
}

SMQH_API smqh_status_t SMQH_CALL smqh_editor_set_plain_text(
    smqh_editor_t* editor, const wchar_t* utf16_text)
{
    if (!editor) return SMQH_ERR_INVALID_ARG;
    reinterpret_cast<SmqhEditor*>(editor)->setPlainText(utf16_text);
    return SMQH_OK;
}

SMQH_API int32_t SMQH_CALL smqh_editor_get_plain_text(
    smqh_editor_t* editor, wchar_t* buffer, int32_t capacity)
{
    if (!editor) return 0;
    return reinterpret_cast<SmqhEditor*>(editor)->getPlainText(buffer, capacity);
}

SMQH_API int32_t SMQH_CALL smqh_editor_get_structured_html(
    smqh_editor_t* editor, wchar_t* buffer, int32_t capacity)
{
    if (!editor) return 0;
    return reinterpret_cast<SmqhEditor*>(editor)->getStructuredHtml(buffer, capacity);
}

SMQH_API void SMQH_CALL smqh_editor_set_key_filter(
    smqh_editor_t* editor, smqh_key_cb_t cb, void* user_data)
{
    if (editor) reinterpret_cast<SmqhEditor*>(editor)->setKeyFilter(cb, user_data);
}

SMQH_API void SMQH_CALL smqh_editor_set_marks(
    smqh_editor_t* editor, const int32_t* starts, const int32_t* ends, int32_t count)
{
    if (editor) reinterpret_cast<SmqhEditor*>(editor)->setMarks(starts, ends, count);
}

SMQH_API void SMQH_CALL smqh_editor_set_block_direction(smqh_editor_t* editor, int32_t rtl)
{
    if (editor) reinterpret_cast<SmqhEditor*>(editor)->setBlockDirection(rtl);
}

SMQH_API void SMQH_CALL smqh_editor_set_block_language(smqh_editor_t* editor, const wchar_t* tag)
{
    if (editor) reinterpret_cast<SmqhEditor*>(editor)->setBlockLanguage(tag);
}

SMQH_API void SMQH_CALL smqh_editor_set_highlights(
    smqh_editor_t* editor, const int32_t* starts, const int32_t* ends, const int32_t* colors, int32_t count)
{
    if (editor) reinterpret_cast<SmqhEditor*>(editor)->setHighlights(starts, ends, colors, count);
}

SMQH_API void SMQH_CALL smqh_editor_announce(
    smqh_editor_t* editor, const wchar_t* text, int32_t assertive)
{
    if (editor) reinterpret_cast<SmqhEditor*>(editor)->announce(text, assertive != 0);
}

SMQH_API int32_t SMQH_CALL smqh_editor_get_elements(
    smqh_editor_t* editor, int32_t* starts, int32_t* kinds, int32_t* groups, int32_t capacity)
{
    if (!editor) return 0;
    return reinterpret_cast<SmqhEditor*>(editor)->getElements(starts, kinds, groups, capacity);
}

SMQH_API smqh_status_t SMQH_CALL smqh_editor_set_geometry(
    smqh_editor_t* editor, int32_t x, int32_t y, int32_t width, int32_t height)
{
    if (!editor) return SMQH_ERR_INVALID_ARG;
    reinterpret_cast<SmqhEditor*>(editor)->setGeometry(x, y, width, height);
    return SMQH_OK;
}

SMQH_API smqh_status_t SMQH_CALL smqh_editor_set_event_callback(
    smqh_editor_t* editor, smqh_event_cb_t cb, void* user_data)
{
    if (!editor) return SMQH_ERR_INVALID_ARG;
    reinterpret_cast<SmqhEditor*>(editor)->setEventCallback(cb, user_data);
    return SMQH_OK;
}

SMQH_API smqh_status_t SMQH_CALL smqh_editor_insert_html(
    smqh_editor_t* editor, const wchar_t* html)
{
    if (!editor) return SMQH_ERR_INVALID_ARG;
    reinterpret_cast<SmqhEditor*>(editor)->insertHtml(html);
    return SMQH_OK;
}

SMQH_API smqh_status_t SMQH_CALL smqh_editor_load_html_document(
    smqh_editor_t* editor, const wchar_t* html,
    const smqh_image_t* images, int32_t image_count)
{
    if (!editor) return SMQH_ERR_INVALID_ARG;
    reinterpret_cast<SmqhEditor*>(editor)->loadHtmlDocument(html, images, image_count);
    return SMQH_OK;
}

SMQH_API smqh_status_t SMQH_CALL smqh_editor_load_html_begin(
    smqh_editor_t* editor, const wchar_t* const* chunks, int32_t chunk_count,
    const smqh_image_t* images, int32_t image_count)
{
    if (!editor) return SMQH_ERR_INVALID_ARG;
    return reinterpret_cast<SmqhEditor*>(editor)->loadHtmlBegin(chunks, chunk_count, images, image_count)
        ? SMQH_OK : SMQH_ERR_INVALID_ARG;
}

SMQH_API int32_t SMQH_CALL smqh_editor_load_html_poll(smqh_editor_t* editor, int32_t* out_percent)
{
    if (!editor) return 0;
    int p = 0;
    int s = reinterpret_cast<SmqhEditor*>(editor)->loadHtmlPoll(&p);
    if (out_percent) *out_percent = p;
    return s;
}

SMQH_API smqh_status_t SMQH_CALL smqh_editor_load_html_finish(smqh_editor_t* editor)
{
    if (!editor) return SMQH_ERR_INVALID_ARG;
    return reinterpret_cast<SmqhEditor*>(editor)->loadHtmlFinish() ? SMQH_OK : SMQH_ERR_INVALID_ARG;
}

SMQH_API void SMQH_CALL smqh_editor_load_html_cancel(smqh_editor_t* editor)
{
    if (editor) reinterpret_cast<SmqhEditor*>(editor)->loadHtmlCancel();
}

SMQH_API int32_t SMQH_CALL smqh_editor_get_text_range(
    smqh_editor_t* editor, int32_t start, int32_t end,
    wchar_t* buffer, int32_t capacity)
{
    if (!editor) return 0;
    return reinterpret_cast<SmqhEditor*>(editor)->getTextRange(start, end, buffer, capacity);
}

SMQH_API smqh_status_t SMQH_CALL smqh_editor_get_selection(
    smqh_editor_t* editor, int32_t* out_start, int32_t* out_end)
{
    if (!editor) return SMQH_ERR_INVALID_ARG;
    int s = 0, e = 0;
    reinterpret_cast<SmqhEditor*>(editor)->getSelection(&s, &e);
    if (out_start) *out_start = s;
    if (out_end)   *out_end   = e;
    return SMQH_OK;
}

SMQH_API smqh_status_t SMQH_CALL smqh_editor_set_selection(
    smqh_editor_t* editor, int32_t start, int32_t end)
{
    if (!editor) return SMQH_ERR_INVALID_ARG;
    reinterpret_cast<SmqhEditor*>(editor)->setSelection(start, end);
    return SMQH_OK;
}

SMQH_API int32_t SMQH_CALL smqh_editor_document_length(smqh_editor_t* editor)
{
    if (!editor) return 0;
    return reinterpret_cast<SmqhEditor*>(editor)->documentLength();
}

SMQH_API smqh_status_t SMQH_CALL smqh_editor_insert_at_caret(
    smqh_editor_t* editor, const wchar_t* text)
{
    if (!editor) return SMQH_ERR_INVALID_ARG;
    reinterpret_cast<SmqhEditor*>(editor)->insertAtCaret(text);
    return SMQH_OK;
}

SMQH_API smqh_status_t SMQH_CALL smqh_editor_insert_html_after_block(
    smqh_editor_t* editor, const wchar_t* html)
{
    if (!editor) return SMQH_ERR_INVALID_ARG;
    reinterpret_cast<SmqhEditor*>(editor)->insertHtmlAfterBlock(html);
    return SMQH_OK;
}

SMQH_API smqh_status_t SMQH_CALL smqh_editor_replace_range(
    smqh_editor_t* editor, int32_t start, int32_t end, const wchar_t* text)
{
    if (!editor) return SMQH_ERR_INVALID_ARG;
    reinterpret_cast<SmqhEditor*>(editor)->replaceRange(start, end, text);
    return SMQH_OK;
}

SMQH_API smqh_status_t SMQH_CALL smqh_editor_set_bold(smqh_editor_t* editor, int32_t on)
{
    if (!editor) return SMQH_ERR_INVALID_ARG;
    reinterpret_cast<SmqhEditor*>(editor)->setBold(on != 0);
    return SMQH_OK;
}

SMQH_API smqh_status_t SMQH_CALL smqh_editor_set_italic(smqh_editor_t* editor, int32_t on)
{
    if (!editor) return SMQH_ERR_INVALID_ARG;
    reinterpret_cast<SmqhEditor*>(editor)->setItalic(on != 0);
    return SMQH_OK;
}

SMQH_API smqh_status_t SMQH_CALL smqh_editor_set_underline(smqh_editor_t* editor, int32_t on)
{
    if (!editor) return SMQH_ERR_INVALID_ARG;
    reinterpret_cast<SmqhEditor*>(editor)->setUnderline(on != 0);
    return SMQH_OK;
}

#define SMQH_VOID_FORWARD(name, method)                                                    \
    SMQH_API void SMQH_CALL name(smqh_editor_t* editor) {                                  \
        if (editor) reinterpret_cast<SmqhEditor*>(editor)->method();                       \
    }
SMQH_VOID_FORWARD(smqh_editor_focus, focus)
SMQH_VOID_FORWARD(smqh_editor_mark_dirty, markDirty)
SMQH_VOID_FORWARD(smqh_editor_mark_clean, markClean)
SMQH_VOID_FORWARD(smqh_editor_undo, undo)
SMQH_VOID_FORWARD(smqh_editor_redo, redo)
SMQH_VOID_FORWARD(smqh_editor_cut, cut)
SMQH_VOID_FORWARD(smqh_editor_copy, copy)
SMQH_VOID_FORWARD(smqh_editor_paste, paste)
SMQH_VOID_FORWARD(smqh_editor_select_all, selectAll)
#undef SMQH_VOID_FORWARD

SMQH_API smqh_status_t SMQH_CALL smqh_editor_set_whole_document_font_and_color(
    smqh_editor_t* editor,
    const wchar_t* font_family_utf16_or_null,
    double points,
    int32_t fore_rgb_or_minus_one)
{
    if (!editor) return SMQH_ERR_INVALID_ARG;
    reinterpret_cast<SmqhEditor*>(editor)->setWholeDocumentFontAndColor(
        font_family_utf16_or_null, points, fore_rgb_or_minus_one);
    return SMQH_OK;
}

SMQH_API smqh_status_t SMQH_CALL smqh_editor_set_zoom_percent(smqh_editor_t* editor, int32_t percent)
{
    if (!editor) return SMQH_ERR_INVALID_ARG;
    reinterpret_cast<SmqhEditor*>(editor)->setZoomPercent(percent);
    return SMQH_OK;
}
SMQH_API smqh_status_t SMQH_CALL smqh_editor_set_background_color(smqh_editor_t* editor, int32_t rgb_or_minus_one)
{
    if (!editor) return SMQH_ERR_INVALID_ARG;
    reinterpret_cast<SmqhEditor*>(editor)->setBackgroundColor(rgb_or_minus_one);
    return SMQH_OK;
}

SMQH_API int32_t SMQH_CALL smqh_editor_get_paragraph_style_ranges(
    smqh_editor_t* editor,
    int32_t* out_starts, int32_t* out_ends, int32_t capacity,
    wchar_t* out_names_utf16, int32_t names_utf16_capacity,
    int32_t* out_names_bytes_needed)
{
    if (!editor) {
        if (out_names_bytes_needed) *out_names_bytes_needed = 0;
        return 0;
    }
    int names_needed = 0;
    const int rc = reinterpret_cast<SmqhEditor*>(editor)->getParagraphStyleRanges(
        out_starts, out_ends, capacity,
        out_names_utf16, names_utf16_capacity, &names_needed);
    if (out_names_bytes_needed) *out_names_bytes_needed = names_needed;
    return rc;
}

SMQH_API int32_t SMQH_CALL smqh_editor_get_paragraph_languages(
    smqh_editor_t* editor,
    int32_t* out_starts, int32_t* out_ends, int32_t capacity,
    wchar_t* out_tags_utf16, int32_t tags_capacity,
    int32_t* out_tags_wchars_needed)
{
    if (!editor) {
        if (out_tags_wchars_needed) *out_tags_wchars_needed = 0;
        return 0;
    }
    int needed = 0;
    const int rc = reinterpret_cast<SmqhEditor*>(editor)->getParagraphLanguages(
        out_starts, out_ends, capacity, out_tags_utf16, tags_capacity, &needed);
    if (out_tags_wchars_needed) *out_tags_wchars_needed = needed;
    return rc;
}

SMQH_API smqh_status_t SMQH_CALL smqh_editor_insert_image_at_caret(
    smqh_editor_t* editor,
    const uint8_t* bytes, int32_t byte_count,
    const wchar_t* alt_text_utf16,
    int32_t width, int32_t height)
{
    if (!editor) return SMQH_ERR_INVALID_ARG;
    reinterpret_cast<SmqhEditor*>(editor)->insertImageAtCaret(
        bytes, byte_count, alt_text_utf16, width, height);
    return SMQH_OK;
}

SMQH_API int32_t SMQH_CALL smqh_editor_get_image_at(
    smqh_editor_t* editor, int32_t position,
    uint8_t* out_bytes, int32_t bytes_capacity, int32_t* out_bytes_needed,
    wchar_t* out_alt_utf16, int32_t alt_capacity, int32_t* out_alt_wchars_needed)
{
    if (!editor) {
        if (out_bytes_needed) *out_bytes_needed = 0;
        if (out_alt_wchars_needed) *out_alt_wchars_needed = 0;
        return 0;
    }
    int bytes_needed = 0, alt_needed = 0;
    const int rc = reinterpret_cast<SmqhEditor*>(editor)->getImageAt(
        position,
        out_bytes, bytes_capacity, &bytes_needed,
        out_alt_utf16, alt_capacity, &alt_needed);
    if (out_bytes_needed) *out_bytes_needed = bytes_needed;
    if (out_alt_wchars_needed) *out_alt_wchars_needed = alt_needed;
    return rc;
}

SMQH_API int32_t SMQH_CALL smqh_editor_set_image_alt_text_at(
    smqh_editor_t* editor, int32_t position, const wchar_t* alt_utf16)
{
    if (!editor) return 0;
    return reinterpret_cast<SmqhEditor*>(editor)->setImageAltTextAt(position, alt_utf16);
}

SMQH_API smqh_status_t SMQH_CALL smqh_editor_set_paragraph_style_name(
    smqh_editor_t* editor, const wchar_t* name)
{
    if (!editor) return SMQH_ERR_INVALID_ARG;
    reinterpret_cast<SmqhEditor*>(editor)->setParagraphStyleName(name);
    return SMQH_OK;
}

static int32_t copyOut(const QString& s, wchar_t* buffer, int32_t capacity)
{
    const int needed = s.size();
    if (!buffer || capacity <= 0) return needed;
    const int to_copy = (needed < capacity - 1) ? needed : capacity - 1;
    memcpy(buffer, s.utf16(), size_t(to_copy) * sizeof(wchar_t));
    buffer[to_copy] = L'\0';
    return needed;
}

SMQH_API smqh_status_t SMQH_CALL smqh_editor_set_char_style(smqh_editor_t* editor, const wchar_t* name_utf16_or_null)
{
    if (!editor) return SMQH_ERR_INVALID_ARG;
    reinterpret_cast<SmqhEditor*>(editor)->setCharStyle(name_utf16_or_null ? QString::fromWCharArray(name_utf16_or_null) : QString());
    return SMQH_OK;
}

SMQH_API int32_t SMQH_CALL smqh_editor_apply_char_styles(smqh_editor_t* editor, const wchar_t* spec_utf16)
{
    if (!editor || !spec_utf16) return 0;
    return reinterpret_cast<SmqhEditor*>(editor)->applyCharStyles(QString::fromWCharArray(spec_utf16));
}

SMQH_API int32_t SMQH_CALL smqh_editor_get_char_style_ranges(smqh_editor_t* editor, wchar_t* buffer, int32_t capacity)
{
    if (!editor) return 0;
    return copyOut(reinterpret_cast<SmqhEditor*>(editor)->charStyleRanges(), buffer, capacity);
}

SMQH_API smqh_status_t SMQH_CALL smqh_editor_set_comment(smqh_editor_t* editor, const wchar_t* id_utf16_or_null)
{
    if (!editor) return SMQH_ERR_INVALID_ARG;
    reinterpret_cast<SmqhEditor*>(editor)->setMark(SmqhEditor::kCommentMark, id_utf16_or_null ? QString::fromWCharArray(id_utf16_or_null) : QString());
    return SMQH_OK;
}

SMQH_API int32_t SMQH_CALL smqh_editor_get_comment_ranges(smqh_editor_t* editor, wchar_t* buffer, int32_t capacity)
{
    if (!editor) return 0;
    return copyOut(reinterpret_cast<SmqhEditor*>(editor)->markRanges(SmqhEditor::kCommentMark), buffer, capacity);
}

SMQH_API int32_t SMQH_CALL smqh_editor_get_comment_at(smqh_editor_t* editor, int32_t position, wchar_t* buffer, int32_t capacity)
{
    if (!editor) return 0;
    return copyOut(reinterpret_cast<SmqhEditor*>(editor)->markAt(SmqhEditor::kCommentMark, position), buffer, capacity);
}

SMQH_API int32_t SMQH_CALL smqh_editor_print_begin(smqh_editor_t* editor, int32_t dpi_x, int32_t dpi_y, int32_t width_px, int32_t height_px)
{
    if (!editor) return 0;
    return reinterpret_cast<SmqhEditor*>(editor)->printBegin(dpi_x, dpi_y, width_px, height_px);
}

SMQH_API int32_t SMQH_CALL smqh_editor_print_page_dom(smqh_editor_t* editor, int32_t page)
{
    if (!editor) return 0;
    return reinterpret_cast<SmqhEditor*>(editor)->printPageDomIndex(page);
}

SMQH_API int32_t SMQH_CALL smqh_editor_print_render(smqh_editor_t* editor, int32_t page, int32_t src_y, int32_t src_h, int32_t out_w, int32_t out_h, uint8_t* bgra)
{
    if (!editor) return 0;
    return reinterpret_cast<SmqhEditor*>(editor)->printRender(page, src_y, src_h, out_w, out_h, bgra) ? 1 : 0;
}

SMQH_API void SMQH_CALL smqh_editor_print_end(smqh_editor_t* editor)
{
    if (editor) reinterpret_cast<SmqhEditor*>(editor)->printEnd();
}

SMQH_API smqh_status_t SMQH_CALL smqh_editor_set_link(smqh_editor_t* editor, const wchar_t* url_utf16_or_null)
{
    if (!editor) return SMQH_ERR_INVALID_ARG;
    reinterpret_cast<SmqhEditor*>(editor)->setLink(url_utf16_or_null ? QString::fromWCharArray(url_utf16_or_null) : QString());
    return SMQH_OK;
}

SMQH_API smqh_status_t SMQH_CALL smqh_editor_insert_link(smqh_editor_t* editor, const wchar_t* url_utf16, const wchar_t* text_utf16)
{
    if (!editor || !url_utf16 || !text_utf16) return SMQH_ERR_INVALID_ARG;
    reinterpret_cast<SmqhEditor*>(editor)->insertLink(QString::fromWCharArray(url_utf16), QString::fromWCharArray(text_utf16));
    return SMQH_OK;
}

SMQH_API int32_t SMQH_CALL smqh_editor_get_link_ranges(smqh_editor_t* editor, wchar_t* buffer, int32_t capacity)
{
    if (!editor) return 0;
    return copyOut(reinterpret_cast<SmqhEditor*>(editor)->markRanges(SmqhEditor::kLinkMark), buffer, capacity);
}

SMQH_API int32_t SMQH_CALL smqh_editor_get_link_at(smqh_editor_t* editor, int32_t position, wchar_t* buffer, int32_t capacity)
{
    if (!editor) return 0;
    return copyOut(reinterpret_cast<SmqhEditor*>(editor)->markAt(SmqhEditor::kLinkMark, position), buffer, capacity);
}

SMQH_API smqh_status_t SMQH_CALL smqh_editor_set_bookmark(smqh_editor_t* editor, const wchar_t* name_utf16_or_null)
{
    if (!editor) return SMQH_ERR_INVALID_ARG;
    reinterpret_cast<SmqhEditor*>(editor)->setMark(SmqhEditor::kBookmarkMark, name_utf16_or_null ? QString::fromWCharArray(name_utf16_or_null) : QString());
    return SMQH_OK;
}

SMQH_API int32_t SMQH_CALL smqh_editor_get_bookmark_ranges(smqh_editor_t* editor, wchar_t* buffer, int32_t capacity)
{
    if (!editor) return 0;
    return copyOut(reinterpret_cast<SmqhEditor*>(editor)->markRanges(SmqhEditor::kBookmarkMark), buffer, capacity);
}

SMQH_API int32_t SMQH_CALL smqh_editor_get_table_cell_at(smqh_editor_t* editor, int32_t position, wchar_t* buffer, int32_t capacity)
{
    if (!editor) return 0;
    return copyOut(reinterpret_cast<SmqhEditor*>(editor)->tableCellInfo(position), buffer, capacity);
}

SMQH_API int32_t SMQH_CALL smqh_editor_set_table_properties(smqh_editor_t* editor, const wchar_t* title, const wchar_t* description, int32_t first_column, int32_t header_rows, int32_t alignment, int32_t borders)
{
    if (!editor) return 0;
    return reinterpret_cast<SmqhEditor*>(editor)->setTableProperties(
        QString::fromWCharArray(title ? title : L""), QString::fromWCharArray(description ? description : L""),
        first_column != 0, header_rows, alignment, borders);
}

SMQH_API int32_t SMQH_CALL smqh_editor_move_to_cell(smqh_editor_t* editor, int32_t forward)
{
    if (!editor) return 0;
    return reinterpret_cast<SmqhEditor*>(editor)->moveToCell(forward != 0) ? 1 : 0;
}

SMQH_API int32_t SMQH_CALL smqh_editor_move_cell(smqh_editor_t* editor, int32_t direction)
{
    if (!editor) return 0;
    return reinterpret_cast<SmqhEditor*>(editor)->moveCellDirection(direction) ? 1 : 0;
}

SMQH_API int32_t SMQH_CALL smqh_editor_table_command(smqh_editor_t* editor, int32_t where)
{
    if (!editor) return 0;
    return reinterpret_cast<SmqhEditor*>(editor)->tableCommand(where);
}

SMQH_API int32_t SMQH_CALL smqh_editor_table_action(smqh_editor_t* editor, int32_t where, int32_t a, int32_t b)
{
    if (!editor) return 0;
    return reinterpret_cast<SmqhEditor*>(editor)->tableCommand(where, a, b);
}

SMQH_API int32_t SMQH_CALL smqh_editor_get_format_at(smqh_editor_t* editor, int32_t position, wchar_t* buffer, int32_t capacity)
{
    if (!editor) return 0;
    return copyOut(reinterpret_cast<SmqhEditor*>(editor)->formatAt(position), buffer, capacity);
}

SMQH_API int32_t SMQH_CALL smqh_editor_get_math_ranges(smqh_editor_t* editor, wchar_t* buffer, int32_t capacity)
{
    if (!editor) return 0;
    return copyOut(reinterpret_cast<SmqhEditor*>(editor)->mathRanges(), buffer, capacity);
}

SMQH_API int32_t SMQH_CALL smqh_editor_get_math_at(smqh_editor_t* editor, int32_t position, wchar_t* buffer, int32_t capacity)
{
    if (!editor) return 0;
    return copyOut(reinterpret_cast<SmqhEditor*>(editor)->mathAt(position), buffer, capacity);
}

SMQH_API smqh_status_t SMQH_CALL smqh_editor_set_equation_wire(smqh_editor_t* editor, const wchar_t* path_utf16)
{
    if (!editor || !path_utf16) return SMQH_ERR_INVALID_ARG;
    reinterpret_cast<SmqhEditor*>(editor)->setEquationWirePath(QString::fromWCharArray(path_utf16));
    return SMQH_OK;
}

SMQH_API smqh_status_t SMQH_CALL smqh_editor_set_equation_picture(smqh_editor_t* editor, const wchar_t* mathml_utf16, const wchar_t* svg_utf16)
{
    if (!editor || !mathml_utf16 || !svg_utf16) return SMQH_ERR_INVALID_ARG;
    reinterpret_cast<SmqhEditor*>(editor)->setEquationPicture(QString::fromWCharArray(mathml_utf16), QString::fromWCharArray(svg_utf16));
    return SMQH_OK;
}

SMQH_API smqh_status_t SMQH_CALL smqh_editor_insert_math(smqh_editor_t* editor, const wchar_t* mathml_utf16, const wchar_t* text_utf16)
{
    if (!editor || !mathml_utf16 || !text_utf16) return SMQH_ERR_INVALID_ARG;
    reinterpret_cast<SmqhEditor*>(editor)->insertMath(QString::fromWCharArray(mathml_utf16), QString::fromWCharArray(text_utf16));
    return SMQH_OK;
}

SMQH_API int32_t SMQH_CALL smqh_editor_get_char_style_at(smqh_editor_t* editor, int32_t position, wchar_t* buffer, int32_t capacity)
{
    if (!editor) return 0;
    return copyOut(reinterpret_cast<SmqhEditor*>(editor)->charStyleAt(position), buffer, capacity);
}

SMQH_API smqh_status_t SMQH_CALL smqh_editor_delete_action(smqh_editor_t* editor, int32_t action)
{
    if (!editor) return SMQH_ERR_INVALID_ARG;
    reinterpret_cast<SmqhEditor*>(editor)->deleteAction(action);
    return SMQH_OK;
}

SMQH_API smqh_status_t SMQH_CALL smqh_editor_set_list_type(smqh_editor_t* editor, int32_t list_type)
{
    if (!editor) return SMQH_ERR_INVALID_ARG;
    reinterpret_cast<SmqhEditor*>(editor)->setListType(list_type);
    return SMQH_OK;
}

SMQH_API smqh_status_t SMQH_CALL smqh_editor_set_left_indent_twips(smqh_editor_t* editor, int32_t twips)
{
    if (!editor) return SMQH_ERR_INVALID_ARG;
    reinterpret_cast<SmqhEditor*>(editor)->setLeftIndentTwips(twips);
    return SMQH_OK;
}
SMQH_API smqh_status_t SMQH_CALL smqh_editor_set_space_before_twips(smqh_editor_t* editor, int32_t twips)
{
    if (!editor) return SMQH_ERR_INVALID_ARG;
    reinterpret_cast<SmqhEditor*>(editor)->setSpaceBeforeTwips(twips);
    return SMQH_OK;
}
SMQH_API smqh_status_t SMQH_CALL smqh_editor_set_space_after_twips(smqh_editor_t* editor, int32_t twips)
{
    if (!editor) return SMQH_ERR_INVALID_ARG;
    reinterpret_cast<SmqhEditor*>(editor)->setSpaceAfterTwips(twips);
    return SMQH_OK;
}

SMQH_API smqh_status_t SMQH_CALL smqh_editor_set_read_only(smqh_editor_t* editor, int32_t on)
{
    if (!editor) return SMQH_ERR_INVALID_ARG;
    reinterpret_cast<SmqhEditor*>(editor)->setReadOnly(on != 0);
    return SMQH_OK;
}
SMQH_API int32_t SMQH_CALL smqh_editor_is_read_only(smqh_editor_t* editor)
{
    if (!editor) return 0;
    return reinterpret_cast<SmqhEditor*>(editor)->isReadOnly() ? 1 : 0;
}
SMQH_API int32_t SMQH_CALL smqh_editor_get_selected_text(
    smqh_editor_t* editor, wchar_t* buffer, int32_t capacity)
{
    if (!editor) return 0;
    return reinterpret_cast<SmqhEditor*>(editor)->getSelectedText(buffer, capacity);
}

SMQH_API int32_t SMQH_CALL smqh_editor_is_dirty(smqh_editor_t* editor)
{
    if (!editor) return 0;
    return reinterpret_cast<SmqhEditor*>(editor)->isDirty() ? 1 : 0;
}

SMQH_API int32_t SMQH_CALL smqh_editor_can_undo(smqh_editor_t* editor)
{
    if (!editor) return 0;
    return reinterpret_cast<SmqhEditor*>(editor)->canUndo() ? 1 : 0;
}
SMQH_API int32_t SMQH_CALL smqh_editor_can_redo(smqh_editor_t* editor)
{
    if (!editor) return 0;
    return reinterpret_cast<SmqhEditor*>(editor)->canRedo() ? 1 : 0;
}

SMQH_API smqh_status_t SMQH_CALL smqh_editor_set_heading_level(
    smqh_editor_t* editor, int32_t level)
{
    if (!editor) return SMQH_ERR_INVALID_ARG;
    reinterpret_cast<SmqhEditor*>(editor)->setHeadingLevel(level);
    return SMQH_OK;
}

SMQH_API smqh_status_t SMQH_CALL smqh_editor_set_font_family(
    smqh_editor_t* editor, const wchar_t* family)
{
    if (!editor) return SMQH_ERR_INVALID_ARG;
    reinterpret_cast<SmqhEditor*>(editor)->setFontFamily(family);
    return SMQH_OK;
}
SMQH_API smqh_status_t SMQH_CALL smqh_editor_set_font_size(smqh_editor_t* editor, double points)
{
    if (!editor) return SMQH_ERR_INVALID_ARG;
    reinterpret_cast<SmqhEditor*>(editor)->setFontSize(points);
    return SMQH_OK;
}
SMQH_API int32_t SMQH_CALL smqh_editor_get_font_family(
    smqh_editor_t* editor, wchar_t* buffer, int32_t capacity)
{
    if (!editor) return 0;
    return reinterpret_cast<SmqhEditor*>(editor)->getFontFamily(buffer, capacity);
}
SMQH_API double SMQH_CALL smqh_editor_get_font_size(smqh_editor_t* editor)
{
    if (!editor) return 0.0;
    return reinterpret_cast<SmqhEditor*>(editor)->getFontSize();
}

SMQH_API smqh_status_t SMQH_CALL smqh_editor_set_foreground_color(smqh_editor_t* editor, int32_t argb)
{
    if (!editor) return SMQH_ERR_INVALID_ARG;
    reinterpret_cast<SmqhEditor*>(editor)->setForegroundColor(argb);
    return SMQH_OK;
}
SMQH_API smqh_status_t SMQH_CALL smqh_editor_set_highlight_color(smqh_editor_t* editor, int32_t argb_or_minus_one)
{
    if (!editor) return SMQH_ERR_INVALID_ARG;
    reinterpret_cast<SmqhEditor*>(editor)->setHighlightColor(argb_or_minus_one);
    return SMQH_OK;
}
SMQH_API int32_t SMQH_CALL smqh_editor_get_foreground_color(smqh_editor_t* editor)
{
    if (!editor) return 0;
    return reinterpret_cast<SmqhEditor*>(editor)->getForegroundColor();
}
SMQH_API int32_t SMQH_CALL smqh_editor_get_highlight_color(smqh_editor_t* editor)
{
    if (!editor) return -1;
    return reinterpret_cast<SmqhEditor*>(editor)->getHighlightColor();
}

SMQH_API smqh_status_t SMQH_CALL smqh_editor_set_alignment(
    smqh_editor_t* editor, const wchar_t* alignment)
{
    if (!editor) return SMQH_ERR_INVALID_ARG;
    reinterpret_cast<SmqhEditor*>(editor)->setAlignment(alignment);
    return SMQH_OK;
}
SMQH_API int32_t SMQH_CALL smqh_editor_get_alignment(
    smqh_editor_t* editor, wchar_t* buffer, int32_t capacity)
{
    if (!editor) return 0;
    return reinterpret_cast<SmqhEditor*>(editor)->getAlignment(buffer, capacity);
}

SMQH_API smqh_status_t SMQH_CALL smqh_editor_set_superscript(smqh_editor_t* editor, int32_t on)
{
    if (!editor) return SMQH_ERR_INVALID_ARG;
    reinterpret_cast<SmqhEditor*>(editor)->setSuperscript(on != 0);
    return SMQH_OK;
}

SMQH_API smqh_status_t SMQH_CALL smqh_editor_set_subscript(smqh_editor_t* editor, int32_t on)
{
    if (!editor) return SMQH_ERR_INVALID_ARG;
    reinterpret_cast<SmqhEditor*>(editor)->setSubscript(on != 0);
    return SMQH_OK;
}

SMQH_API smqh_status_t SMQH_CALL smqh_editor_set_strikethrough(smqh_editor_t* editor, int32_t on)
{
    if (!editor) return SMQH_ERR_INVALID_ARG;
    reinterpret_cast<SmqhEditor*>(editor)->setStrikethrough(on != 0);
    return SMQH_OK;
}

SMQH_API smqh_status_t SMQH_CALL smqh_editor_get_super_sub_strike(
    smqh_editor_t* editor,
    int32_t* out_super, int32_t* out_sub, int32_t* out_strike)
{
    if (!editor) return SMQH_ERR_INVALID_ARG;
    int su = -1, sb = -1, st = -1;
    reinterpret_cast<SmqhEditor*>(editor)->getSuperSubStrike(&su, &sb, &st);
    if (out_super)  *out_super  = su;
    if (out_sub)    *out_sub    = sb;
    if (out_strike) *out_strike = st;
    return SMQH_OK;
}

SMQH_API smqh_status_t SMQH_CALL smqh_editor_get_bilu_formatting(
    smqh_editor_t* editor,
    int32_t* out_bold, int32_t* out_italic, int32_t* out_underline)
{
    if (!editor) return SMQH_ERR_INVALID_ARG;
    int b = -1, i = -1, u = -1;
    reinterpret_cast<SmqhEditor*>(editor)->getBiluFormatting(&b, &i, &u);
    if (out_bold)      *out_bold      = b;
    if (out_italic)    *out_italic    = i;
    if (out_underline) *out_underline = u;
    return SMQH_OK;
}

SMQH_API smqh_status_t SMQH_CALL smqh_editor_install_uia_filter(
    smqh_editor_t* editor, smqh_wm_getobject_cb_t cb, void* user_data)
{
    if (!editor) return SMQH_ERR_INVALID_ARG;
    reinterpret_cast<SmqhEditor*>(editor)->installUiaFilter(cb, user_data);
    return SMQH_OK;
}

SMQH_API void SMQH_CALL smqh_editor_insert_html_document_at_caret(
    smqh_editor_t* editor, const wchar_t* html, const smqh_image_t* images, int32_t image_count)
{
    if (editor) reinterpret_cast<SmqhEditor*>(editor)->insertHtmlDocumentAtCaret(html, images, image_count);
}

SMQH_API void SMQH_CALL smqh_editor_get_context_menu_point(
    smqh_editor_t* editor, int32_t* out_x, int32_t* out_y)
{
    QPoint p;
    if (editor) p = reinterpret_cast<SmqhEditor*>(editor)->contextMenuPoint();
    if (out_x) *out_x = p.x();
    if (out_y) *out_y = p.y();
}

SMQH_API void SMQH_CALL smqh_editor_destroy(smqh_editor_t* editor)
{
    if (!editor) return;
    delete reinterpret_cast<SmqhEditor*>(editor);
}

} // extern "C"
