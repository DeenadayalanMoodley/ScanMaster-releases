// ScanMaster Qt6 editor host - stable C ABI.
// Callable from Rust (windows-rs FFI) and C# (P/Invoke).
#ifndef SCANMASTER_QT_HOST_H
#define SCANMASTER_QT_HOST_H

#include <stdint.h>

#ifdef _WIN32
#  ifdef SCANMASTER_QT_HOST_BUILDING_DLL
#    define SMQH_API __declspec(dllexport)
#  else
#    define SMQH_API __declspec(dllimport)
#  endif
#  define SMQH_CALL __stdcall
#else
#  define SMQH_API
#  define SMQH_CALL
#endif

#ifdef __cplusplus
extern "C" {
#endif

typedef struct smqh_editor_ smqh_editor_t;

typedef enum {
    SMQH_OK = 0,
    SMQH_ERR_INVALID_ARG = 1,
    SMQH_ERR_NO_QAPP = 2,
    SMQH_ERR_ALLOC = 3,
    SMQH_ERR_INTERNAL = 4,
} smqh_status_t;

typedef enum {
    SMQH_EVT_TEXT_CHANGED = 1,
    SMQH_EVT_SELECTION_CHANGED = 2,
    SMQH_EVT_FOCUS_IN = 3,
    SMQH_EVT_FOCUS_OUT = 4,
    // The user asked for the context menu (right-click, the Applications
    // key or Shift+F10). Qt's own menu is not shown; the host shows its
    // menu at smqh_editor_get_context_menu_point.
    SMQH_EVT_CONTEXT_MENU = 5,
} smqh_event_kind_t;

// One-time bootstrap. Idempotent. Creates the QApplication on first
// call using the current thread; subsequent calls no-op.
SMQH_API smqh_status_t SMQH_CALL smqh_init(void);

// Pump pending Qt events. Call from the host's WM_TIMER or idle hook,
// or from a message-loop filter. Non-blocking.
SMQH_API void          SMQH_CALL smqh_pump_events(void);

// Call once, after every editor has been destroyed and before the process
// exits. Stops accessibility notifications and runs Qt's pending deferred
// deletes while the platform plugin is still alive; otherwise they run during
// process teardown and crash inside Qt's accessibility cache when a screen
// reader is attached.
SMQH_API void          SMQH_CALL smqh_shutdown(void);

// Lines the mouse wheel scrolls per notch, for every editor (Preferences >
// General > Lines per scroll). <= 0 keeps the Windows setting.
SMQH_API void          SMQH_CALL smqh_set_wheel_scroll_lines(int32_t lines);

// Colour scheme for every editor: 0 follow Windows, 1 light, 2 dark.
SMQH_API void          SMQH_CALL smqh_set_color_scheme(int32_t scheme);

// Create a QTextEdit as a child window of `parent_hwnd`.
// Returns a handle; caller retains ownership until smqh_editor_destroy.
SMQH_API smqh_editor_t* SMQH_CALL smqh_editor_create(
    void* parent_hwnd, int32_t x, int32_t y, int32_t width, int32_t height);

// Native HWND of the QTextEdit widget (for HwndHost / UIA subclassing).
SMQH_API void* SMQH_CALL smqh_editor_hwnd(smqh_editor_t* editor);

// Set / get plain text (spike-level; JSON DOM comes later).
SMQH_API smqh_status_t SMQH_CALL smqh_editor_set_plain_text(
    smqh_editor_t* editor, const wchar_t* utf16_text);

// Returns UTF-16 length written (excluding NUL). Pass NULL buffer to
// query required size. `capacity` is buffer size in wchar_t.
SMQH_API int32_t SMQH_CALL smqh_editor_get_plain_text(
    smqh_editor_t* editor, wchar_t* buffer, int32_t capacity);

// The whole document as simple structural HTML (headings, named styles,
// alignment, lists, tables, inline formatting; images as
// <img src="smqh-pos:N">, page breaks as <!--smqh-page-->), for saving.
// Same size-query pattern as smqh_editor_get_plain_text.
SMQH_API int32_t SMQH_CALL smqh_editor_get_structured_html(
    smqh_editor_t* editor, wchar_t* buffer, int32_t capacity);

// Screen-reader announcement (a UIA notification). assertive != 0
// interrupts current speech.
// Spelling marks: red wavy underlines over [starts[i], ends[i]) (drawn only;
// the document is not changed). count 0 clears them.
SMQH_API void SMQH_CALL smqh_editor_set_marks(
    smqh_editor_t* editor, const int32_t* starts, const int32_t* ends, int32_t count);

// Sets the language tag (e.g. "fr-FR") of the paragraphs the selection
// touches; saved as lang="..." by the structured export. Empty clears it.
SMQH_API void SMQH_CALL smqh_editor_set_block_language(smqh_editor_t* editor, const wchar_t* tag);

// Text direction of the paragraphs the selection touches: rtl != 0 for
// right-to-left. Saved as dir="rtl" by the structured export.
SMQH_API void SMQH_CALL smqh_editor_set_block_direction(smqh_editor_t* editor, int32_t rtl);

// Reading highlights: background colours (0xRRGGBB) over [starts[i], ends[i])
// (drawn only, below the spelling marks). count 0 clears them.
SMQH_API void SMQH_CALL smqh_editor_set_highlights(
    smqh_editor_t* editor, const int32_t* starts, const int32_t* ends, const int32_t* colors, int32_t count);

SMQH_API void SMQH_CALL smqh_editor_announce(
    smqh_editor_t* editor, const wchar_t* text, int32_t assertive);

// Lists, tables and images as (start, kind, group) triples: kind 1 list
// item, 2 table cell, 3 image; group = which list/table. Returns the
// count; call with capacity 0 to size the arrays.
SMQH_API int32_t SMQH_CALL smqh_editor_get_elements(
    smqh_editor_t* editor, int32_t* starts, int32_t* kinds, int32_t* groups, int32_t capacity);

// Move/resize the editor within its parent.
SMQH_API smqh_status_t SMQH_CALL smqh_editor_set_geometry(
    smqh_editor_t* editor, int32_t x, int32_t y, int32_t width, int32_t height);

// Where the last context menu was asked for, in physical screen pixels:
// the mouse position for a right-click, the caret for the keyboard.
SMQH_API void SMQH_CALL smqh_editor_get_context_menu_point(
    smqh_editor_t* editor, int32_t* out_x, int32_t* out_y);

// Register a callback for text/selection/focus changes. Callback runs
// on the QApplication thread; marshal to your UI thread as needed.
typedef void (SMQH_CALL *smqh_event_cb_t)(
    smqh_editor_t* editor, smqh_event_kind_t kind, void* user_data);

SMQH_API smqh_status_t SMQH_CALL smqh_editor_set_event_callback(
    smqh_editor_t* editor, smqh_event_cb_t cb, void* user_data);

// Key filter: called for every key press in the editor before Qt handles
// it, whichever message loop delivered the key. `vk` is the Windows virtual
// key; `modifiers` bits: 1 Shift, 2 Ctrl, 4 Alt, 8 Win. Return non-zero to
// swallow the key. Runs inside Qt's event handling: decide quickly and defer
// any real work.
typedef int32_t (SMQH_CALL *smqh_key_cb_t)(
    smqh_editor_t* editor, int32_t vk, int32_t modifiers, void* user_data);

SMQH_API void SMQH_CALL smqh_editor_set_key_filter(
    smqh_editor_t* editor, smqh_key_cb_t cb, void* user_data);

// Install a Qt-native-event filter that intercepts WM_GETOBJECT on
// the editor's HWND (and every child Qt creates under it) and calls
// back to the caller-provided function so it can supply an LRESULT.
//
// The callback runs on the Qt UI thread inside its event dispatcher,
// which is the correct place to return a UIA provider without
// fighting Qt for the wndproc. Passing NULL clears the filter.
//
// Callback contract:
//   * `hwnd` is the window the WM_GETOBJECT was sent to (typically
//     the QTextEdit HWND or its viewport child).
//   * Return non-zero LRESULT to consume the message (Qt will not
//     process it further) and put that value in *out_lresult.
//   * Return zero to let Qt handle the message as usual.
typedef int32_t (SMQH_CALL *smqh_wm_getobject_cb_t)(
    void* hwnd, uintptr_t wparam, intptr_t lparam,
    intptr_t* out_lresult, void* user_data);

SMQH_API smqh_status_t SMQH_CALL smqh_editor_install_uia_filter(
    smqh_editor_t* editor, smqh_wm_getobject_cb_t cb, void* user_data);

// Insert an HTML fragment (as UTF-16) at the current cursor. Used
// by the spike to seed heading/style content the range provider
// can then answer NVDA queries against.
SMQH_API smqh_status_t SMQH_CALL smqh_editor_insert_html(
    smqh_editor_t* editor, const wchar_t* html);

// One image to place into a document loaded with
// smqh_editor_load_html_document. Images replace U+FFFC placeholder characters
// in the HTML, in document order.
typedef struct {
    const uint8_t* bytes;
    int32_t byte_count;
    const wchar_t* alt_utf16;   // may be NULL
    int32_t width;              // display pixels, 0 = natural size
    int32_t height;
} smqh_image_t;

// Replace the whole document with `html`, building it OFFLINE in a detached
// QTextDocument and swapping it in with a single call. Editing the live document
// step by step makes Qt raise hundreds of accessibility events, which a screen
// reader has to chew through one at a time. Also gives the new document a clean
// undo history. Returns SMQH_OK on success.
SMQH_API smqh_status_t SMQH_CALL smqh_editor_load_html_document(
    smqh_editor_t* editor, const wchar_t* html,
    const smqh_image_t* images, int32_t image_count);

// Inserts a whole document at the caret (Insert > File): `html` and
// `images` as for smqh_editor_load_html_document. The caret's paragraph is
// split around it; one undo step; the caret ends after the inserted text.
SMQH_API void SMQH_CALL smqh_editor_insert_html_document_at_caret(
    smqh_editor_t* editor, const wchar_t* html, const smqh_image_t* images, int32_t image_count);

// Background variant of the above: a worker thread builds the document from
// `chunks` (each a complete HTML document; appended in order) while the UI thread
// stays free. Poll with load_html_poll (0 none, 1 running, 2 done, 3 failed or
// cancelled; *out_percent is 0..100), then call load_html_finish on the UI thread
// to swap the finished document in. load_html_cancel aborts and discards.
SMQH_API smqh_status_t SMQH_CALL smqh_editor_load_html_begin(
    smqh_editor_t* editor, const wchar_t* const* chunks, int32_t chunk_count,
    const smqh_image_t* images, int32_t image_count);
SMQH_API int32_t SMQH_CALL smqh_editor_load_html_poll(smqh_editor_t* editor, int32_t* out_percent);
SMQH_API smqh_status_t SMQH_CALL smqh_editor_load_html_finish(smqh_editor_t* editor);
SMQH_API void SMQH_CALL smqh_editor_load_html_cancel(smqh_editor_t* editor);

// Read a plain-text range [start, end). Same size-query pattern as
// smqh_editor_get_plain_text: pass NULL buffer to get required
// UTF-16 length (excluding NUL).
SMQH_API int32_t SMQH_CALL smqh_editor_get_text_range(
    smqh_editor_t* editor, int32_t start, int32_t end,
    wchar_t* buffer, int32_t capacity);

// Selection - character offsets into the document's plain-text view.
SMQH_API smqh_status_t SMQH_CALL smqh_editor_get_selection(
    smqh_editor_t* editor, int32_t* out_start, int32_t* out_end);
SMQH_API smqh_status_t SMQH_CALL smqh_editor_set_selection(
    smqh_editor_t* editor, int32_t start, int32_t end);
SMQH_API int32_t       SMQH_CALL smqh_editor_document_length(smqh_editor_t* editor);

// Editing - inserts at the current cursor, replaces the given range,
// deletes the selection. Text is UTF-16.
SMQH_API smqh_status_t SMQH_CALL smqh_editor_insert_at_caret(
    smqh_editor_t* editor, const wchar_t* text);
SMQH_API smqh_status_t SMQH_CALL smqh_editor_replace_range(
    smqh_editor_t* editor, int32_t start, int32_t end, const wchar_t* text);
// Inserts HTML as new paragraphs after the paragraph holding the cursor.
SMQH_API smqh_status_t SMQH_CALL smqh_editor_insert_html_after_block(
    smqh_editor_t* editor, const wchar_t* html);

// Per-selection character formatting.
SMQH_API smqh_status_t SMQH_CALL smqh_editor_set_bold(smqh_editor_t* editor, int32_t on);
SMQH_API smqh_status_t SMQH_CALL smqh_editor_set_italic(smqh_editor_t* editor, int32_t on);
SMQH_API smqh_status_t SMQH_CALL smqh_editor_set_underline(smqh_editor_t* editor, int32_t on);

// Set the current block's heading level. `level` is 1-6, or 0 to
// clear (regular paragraph).
SMQH_API smqh_status_t SMQH_CALL smqh_editor_set_heading_level(
    smqh_editor_t* editor, int32_t level);

// Move focus into the widget (Windows-level SetFocus onto its HWND).
SMQH_API void SMQH_CALL smqh_editor_focus(smqh_editor_t* editor);

// Apply a font family/size/color to the entire document. Any of the
// pointers/values may be null / 0 / -1 respectively to leave that
// facet unchanged. `points` <= 0 means "keep current size";
// `fore_rgb` < 0 means "keep current color". Used by accessibility
// themes to enforce a body-text look on the whole document.
SMQH_API smqh_status_t SMQH_CALL smqh_editor_set_whole_document_font_and_color(
    smqh_editor_t* editor,
    const wchar_t* font_family_utf16_or_null,
    double points,
    int32_t fore_rgb_or_minus_one);

// Set the widget's zoom level as a percentage (100 == natural).
SMQH_API smqh_status_t SMQH_CALL smqh_editor_set_zoom_percent(smqh_editor_t* editor, int32_t percent);

// Set the widget's background color (0x00RRGGBB, or -1 to clear
// back to the system default).
SMQH_API smqh_status_t SMQH_CALL smqh_editor_set_background_color(smqh_editor_t* editor, int32_t rgb_or_minus_one);

// Insert an image at the caret. `bytes` is the raw image file
// content (PNG/JPEG/etc.). `alt_text_utf16` may be NULL. `width`
// and `height` are display sizes in pixels; pass 0 for either to
// let Qt use the image's natural dimension. Returns 0 on success,
// SMQH_ERR_INVALID_ARG on bad args.
SMQH_API smqh_status_t SMQH_CALL smqh_editor_insert_image_at_caret(
    smqh_editor_t* editor,
    const uint8_t* bytes, int32_t byte_count,
    const wchar_t* alt_text_utf16,
    int32_t width, int32_t height);

// Look up the image at a character position. Two-pass: pass NULL for
// `out_bytes`/`out_alt_utf16` to size (out_*_needed populated), then
// call again with allocated buffers to fill. Returns 1 if an image
// was found at `position` and 0 otherwise; on 0 both size out-params
// are set to 0.
SMQH_API int32_t SMQH_CALL smqh_editor_get_image_at(
    smqh_editor_t* editor, int32_t position,
    uint8_t* out_bytes, int32_t bytes_capacity, int32_t* out_bytes_needed,
    wchar_t* out_alt_utf16, int32_t alt_capacity, int32_t* out_alt_wchars_needed);

// Set (or clear, if `alt_utf16` is NULL) the alt text on the image
// fragment at `position`. Returns 1 on hit, 0 if no image is there.
SMQH_API int32_t SMQH_CALL smqh_editor_set_image_alt_text_at(
    smqh_editor_t* editor, int32_t position, const wchar_t* alt_utf16);

// Enumerate every paragraph's style. Fills `out_starts`/`out_ends`
// with character offsets, and `out_names_utf16` with concatenated
// null-terminated UTF-16 style names (one per range). Returns the
// number of ranges written, or the required count if `capacity`
// is too small (arrays untouched in that case).
//
// The `names_utf16_capacity` is the max wchar_t count including
// terminators; the concatenated names use one NUL per name and one
// trailing extra NUL. Pass capacity=0 to query required sizes:
//   out_starts / out_ends must be `range_count` big;
//   out_names_utf16 must hold `sum(name_len + 1) + 1` wchars.
SMQH_API int32_t SMQH_CALL smqh_editor_get_paragraph_style_ranges(
    smqh_editor_t* editor,
    int32_t* out_starts, int32_t* out_ends, int32_t capacity,
    wchar_t* out_names_utf16, int32_t names_utf16_capacity,
    int32_t* out_names_bytes_needed);

// Read-only. The paragraphs that carry a language tag (Format > Language, e.g. "fr-FR"), same two-pass
// convention as smqh_editor_get_paragraph_style_ranges: `out_tags_utf16` holds the concatenated
// null-terminated tags (one per range) and one extra trailing NUL. Paragraphs without a tag are not listed.
// Returns the range count (or the required count when the buffers are too small).
SMQH_API int32_t SMQH_CALL smqh_editor_get_paragraph_languages(
    smqh_editor_t* editor,
    int32_t* out_starts, int32_t* out_ends, int32_t capacity,
    wchar_t* out_tags_utf16, int32_t tags_capacity,
    int32_t* out_tags_wchars_needed);

// Set the current block's named-style property. The Qt shim stores
// this as a QTextFormat::UserProperty on the QTextBlockFormat, and
// our patched qwindows.dll reads it back through
// UIA_StyleNameAttributeId so NVDA+F announces the name. Pass an
// empty string to clear the style.
SMQH_API smqh_status_t SMQH_CALL smqh_editor_set_paragraph_style_name(
    smqh_editor_t* editor, const wchar_t* name);

// List type for the current paragraph.
// 0=none, 1=bullet, 2=numbered (decimal), 3=lowercase-letter,
// 4=uppercase-letter. Any other value is treated as 0.
SMQH_API smqh_status_t SMQH_CALL smqh_editor_set_list_type(smqh_editor_t* editor, int32_t list_type);

// Paragraph indent / spacing. Values are in twips (1/1440 inch),
// matching the units the RichEdit dialog collects from the user.
// The shim converts to Qt's pixel-based QTextBlockFormat margins
// internally at 96 DPI (twips / 15 == pixels).
SMQH_API smqh_status_t SMQH_CALL smqh_editor_set_left_indent_twips(smqh_editor_t* editor, int32_t twips);
SMQH_API smqh_status_t SMQH_CALL smqh_editor_set_space_before_twips(smqh_editor_t* editor, int32_t twips);
SMQH_API smqh_status_t SMQH_CALL smqh_editor_set_space_after_twips(smqh_editor_t* editor, int32_t twips);

// Read-only mode.
SMQH_API smqh_status_t SMQH_CALL smqh_editor_set_read_only(smqh_editor_t* editor, int32_t on);
SMQH_API int32_t SMQH_CALL smqh_editor_is_read_only(smqh_editor_t* editor);

// Selected text as UTF-16. Same size-query pattern as get_plain_text.
SMQH_API int32_t SMQH_CALL smqh_editor_get_selected_text(
    smqh_editor_t* editor, wchar_t* buffer, int32_t capacity);

// Document-modified flag (Qt's QTextDocument::isModified/setModified).
SMQH_API int32_t SMQH_CALL smqh_editor_is_dirty(smqh_editor_t* editor);
SMQH_API void SMQH_CALL smqh_editor_mark_dirty(smqh_editor_t* editor);
SMQH_API void SMQH_CALL smqh_editor_mark_clean(smqh_editor_t* editor);

// Clipboard + undo/redo. Each is a no-op when the editor cannot
// perform it (e.g. undo on an empty history).
SMQH_API void SMQH_CALL smqh_editor_undo(smqh_editor_t* editor);
SMQH_API void SMQH_CALL smqh_editor_redo(smqh_editor_t* editor);
SMQH_API void SMQH_CALL smqh_editor_cut(smqh_editor_t* editor);
SMQH_API void SMQH_CALL smqh_editor_copy(smqh_editor_t* editor);
SMQH_API void SMQH_CALL smqh_editor_paste(smqh_editor_t* editor);
SMQH_API void SMQH_CALL smqh_editor_select_all(smqh_editor_t* editor);
// Deletes the way the editing key does (the selection, if any, otherwise):
// 0 Delete - the character after the caret; 1 Backspace - the character
// before it; 2 Ctrl+Delete - to the end of the word; 3 Ctrl+Backspace - to
// the start of the word. Does nothing in a read-only editor.
SMQH_API smqh_status_t SMQH_CALL smqh_editor_delete_action(smqh_editor_t* editor, int32_t action);
// Character (inline) styles. Puts the named style on the selection (null or
// empty removes it); with no selection, text typed next takes it.
SMQH_API smqh_status_t SMQH_CALL smqh_editor_set_char_style(smqh_editor_t* editor, const wchar_t* name_utf16_or_null);
// Every stretch in a character style, as "start\tend\tname\n" lines;
// returns the length needed (call with capacity 0 to ask).
SMQH_API int32_t SMQH_CALL smqh_editor_get_char_style_ranges(smqh_editor_t* editor, wchar_t* buffer, int32_t capacity);
// Puts character styles on many stretches at once, as ONE undo step and without moving the
// caret or selection. `spec` is "start\tend\tname\n" lines in UTF-16 positions; an empty name
// takes the style off that stretch. Returns how many stretches were changed.
SMQH_API int32_t SMQH_CALL smqh_editor_apply_char_styles(smqh_editor_t* editor, const wchar_t* spec_utf16);
// The character style at `position`; returns the length needed.
SMQH_API int32_t SMQH_CALL smqh_editor_get_char_style_at(smqh_editor_t* editor, int32_t position, wchar_t* buffer, int32_t capacity);
// Equations: text carrying MathML (loaded from <a name="smqhmath:MATHML">,
// saved as <span data-math="MATHML">). Every equation as "start\tend\n"
// lines; the MathML of the equation at `position`; and replacing the
// selection with an equation (its readable text carrying the MathML). The
// getters return the length needed.
SMQH_API int32_t SMQH_CALL smqh_editor_get_math_ranges(smqh_editor_t* editor, wchar_t* buffer, int32_t capacity);
// Comments (Review > Insert Comment): the comment's id as a property of the
// commented text (loaded from <a name="smqhcmt:LEN:ID">, saved as
// <span data-comment="ID">), so it moves with the text. Set puts comment
// `id` on the selection (null or empty takes comments off it); ranges are
// "start\tend\tid\n" lines; at gives the id at `position`.
SMQH_API smqh_status_t SMQH_CALL smqh_editor_set_comment(smqh_editor_t* editor, const wchar_t* id_utf16_or_null);
SMQH_API int32_t SMQH_CALL smqh_editor_get_comment_ranges(smqh_editor_t* editor, wchar_t* buffer, int32_t capacity);
SMQH_API int32_t SMQH_CALL smqh_editor_print_begin(smqh_editor_t* editor, int32_t dpi_x, int32_t dpi_y, int32_t width_px, int32_t height_px);
SMQH_API int32_t SMQH_CALL smqh_editor_print_page_dom(smqh_editor_t* editor, int32_t page);
SMQH_API int32_t SMQH_CALL smqh_editor_print_render(smqh_editor_t* editor, int32_t page, int32_t src_y, int32_t src_h, int32_t out_w, int32_t out_h, uint8_t* bgra);
SMQH_API void SMQH_CALL smqh_editor_print_end(smqh_editor_t* editor);
SMQH_API smqh_status_t SMQH_CALL smqh_editor_set_link(smqh_editor_t* editor, const wchar_t* url_utf16_or_null);
SMQH_API smqh_status_t SMQH_CALL smqh_editor_insert_link(smqh_editor_t* editor, const wchar_t* url_utf16, const wchar_t* text_utf16);
SMQH_API int32_t SMQH_CALL smqh_editor_get_link_ranges(smqh_editor_t* editor, wchar_t* buffer, int32_t capacity);
SMQH_API int32_t SMQH_CALL smqh_editor_get_link_at(smqh_editor_t* editor, int32_t position, wchar_t* buffer, int32_t capacity);
SMQH_API int32_t SMQH_CALL smqh_editor_get_comment_at(smqh_editor_t* editor, int32_t position, wchar_t* buffer, int32_t capacity);

// Bookmarks: the bookmark's name as a property of its character (loaded
// from <a name="smqhbm:LEN:NAME">, saved as <span data-bookmark="NAME">).
// Set puts it on the selection (null or empty takes bookmarks off it);
// ranges are "start\tend\tname\n" lines.
SMQH_API smqh_status_t SMQH_CALL smqh_editor_set_bookmark(smqh_editor_t* editor, const wchar_t* name_utf16_or_null);
SMQH_API int32_t SMQH_CALL smqh_editor_get_bookmark_ranges(smqh_editor_t* editor, wchar_t* buffer, int32_t capacity);

// The formatting at `position` (the character after it, or before it at the
// end of a paragraph) and of its paragraph, as "key=value\n" lines: style,
// heading, list (bullet/numbered), table, align, bold, italic, underline,
// strike, superscript, subscript, link (href), highlight and colour
// (#rrggbb), font, size, image, charstyle, math. Absent keys are off.
SMQH_API int32_t SMQH_CALL smqh_editor_get_format_at(smqh_editor_t* editor, int32_t position, wchar_t* buffer, int32_t capacity);

// The table cell at `position`: "row\tcolumn\trows\tcolumns\theaderRows\t
// headerText\tcellText" (row/column from 0), empty outside a table.
SMQH_API int32_t SMQH_CALL smqh_editor_get_table_cell_at(smqh_editor_t* editor, int32_t position, wchar_t* buffer, int32_t capacity);
// Tab/Shift+Tab in a table: cursor to the next (forward != 0) or previous
// cell's start, adding a row after the last cell. 1 if it moved.
SMQH_API int32_t SMQH_CALL smqh_editor_move_to_cell(smqh_editor_t* editor, int32_t forward);
// Ctrl+Alt+arrow in a table: to the cell left (1), right (2), above (3) or
// below (4). 1 if it moved, 0 at the table's edge.
SMQH_API int32_t SMQH_CALL smqh_editor_move_cell(smqh_editor_t* editor, int32_t direction);
// Inserts into the table at the cursor, as one undo step: rows above (1) or
// below (2), columns to the left (3) or right (4) - as many as the rows or
// columns selected, else one - or empty cells where the selected cells (or the
// cursor's) are, moving what was there right (5) or down (6), with a column or
// row added at the end when the last cells aren't empty. The cursor ends in
// the first new cell. Returns the number inserted, 0 outside a table, -1 if
// the editor is read-only, -2 if merged cells are in the way, -3 for shifting
// a header row's cells down.
//
// Selecting: the cursor's cell (7), row (8), column (9) or table (10) - or all
// the rows or columns the selection covers. Returns the number of cells
// selected; -4 for a lone blank cell, which holds nothing to select.
//
// Deleting, also one undo step: the selected (or cursor's) cells, moving what
// follows left (11) or up (12) and leaving blank cells at the end; rows (13);
// columns (14); the table (15). Returns the number of cells, rows or columns
// removed, or -5 when the whole table went.
SMQH_API int32_t SMQH_CALL smqh_editor_table_command(smqh_editor_t* editor, int32_t where);
// The same with two numbers, for the commands that take them: merge cells
// (16), split a cell into `a` columns and `b` rows (17), align cells (18-26),
// header row on/off (27), convert the table to text (28; `a` is the separator:
// 0 tabs, 1 paragraphs, 2 commas, 3 semicolons), convert the selected text to a
// table (29; `a` the separator, `b` the columns when it is paragraphs), sort
// (30; `a` the column or -1, `b` 1 descending + 2 numbers), move the rows up
// (31) or down (32), sum the cells above (33) or to the left (34). Negative
// results are refusals the app words (see TableCommand in editor_backend.rs).
SMQH_API int32_t SMQH_CALL smqh_editor_table_action(smqh_editor_t* editor, int32_t where, int32_t a, int32_t b);

// Table Properties for the table the cursor is in: its title and description
// (alternative text), whether its first column holds the rows' headers, and
// (unless negative) how many of its first rows are header rows. 1 done, 0 not
// in a table, -1 read only, -3 more header rows than rows.
SMQH_API int32_t SMQH_CALL smqh_editor_set_table_properties(smqh_editor_t* editor, const wchar_t* title, const wchar_t* description, int32_t first_column, int32_t header_rows, int32_t alignment, int32_t borders);
// `alignment` 0 left, 1 centre, 2 right and `borders` 1 or 0 (negative leaves
// them). Table commands 61-66 of smqh_editor_table_action: column width in
// twips (a; 0 as the contents need), distribute the columns evenly, autofit to
// the contents, table alignment (a), borders (a 1 or 0), cell shading (a is
// 0xRRGGBB or -1 for none).
SMQH_API int32_t SMQH_CALL smqh_editor_get_math_at(smqh_editor_t* editor, int32_t position, wchar_t* buffer, int32_t capacity);
// Typeset equations (trial): the SVG picture (from math_svg.rs) of an equation's MathML. Once one is given, equations
// are drawn typeset over their readable text and the caret goes over them as one thing.
SMQH_API smqh_status_t SMQH_CALL smqh_editor_set_equation_picture(smqh_editor_t* editor, const wchar_t* mathml_utf16, const wchar_t* svg_utf16);
// The file the editor writes (atomically) when the caret is in, or has just left, an equation, for a screen reader add-on.
SMQH_API smqh_status_t SMQH_CALL smqh_editor_set_equation_wire(smqh_editor_t* editor, const wchar_t* path_utf16);
SMQH_API smqh_status_t SMQH_CALL smqh_editor_insert_math(smqh_editor_t* editor, const wchar_t* mathml_utf16, const wchar_t* text_utf16);
SMQH_API int32_t SMQH_CALL smqh_editor_can_undo(smqh_editor_t* editor);
SMQH_API int32_t SMQH_CALL smqh_editor_can_redo(smqh_editor_t* editor);

// Query the selection's current bold/italic/underline formatting.
// Each out-param becomes: 1 = on, 0 = off, -1 = mixed / undefined.
// A collapsed caret reports the char format at the cursor.
SMQH_API smqh_status_t SMQH_CALL smqh_editor_get_bilu_formatting(
    smqh_editor_t* editor,
    int32_t* out_bold, int32_t* out_italic, int32_t* out_underline);

// Per-selection font family (utf-16) and point size.
SMQH_API smqh_status_t SMQH_CALL smqh_editor_set_font_family(
    smqh_editor_t* editor, const wchar_t* family);
SMQH_API smqh_status_t SMQH_CALL smqh_editor_set_font_size(
    smqh_editor_t* editor, double points);
// Query font family + size at the caret / start of selection.
// `buffer`/`capacity` follow the plain_text pattern for the family.
SMQH_API int32_t SMQH_CALL smqh_editor_get_font_family(
    smqh_editor_t* editor, wchar_t* buffer, int32_t capacity);
SMQH_API double  SMQH_CALL smqh_editor_get_font_size(smqh_editor_t* editor);

// Per-selection colors. `argb` is 0x00RRGGBB (alpha ignored) for
// set. Passing -1 to set_highlight_color clears the highlight.
SMQH_API smqh_status_t SMQH_CALL smqh_editor_set_foreground_color(
    smqh_editor_t* editor, int32_t argb);
SMQH_API smqh_status_t SMQH_CALL smqh_editor_set_highlight_color(
    smqh_editor_t* editor, int32_t argb_or_minus_one);
// Returns 0x00RRGGBB. If highlight is transparent, returns -1.
SMQH_API int32_t SMQH_CALL smqh_editor_get_foreground_color(smqh_editor_t* editor);
SMQH_API int32_t SMQH_CALL smqh_editor_get_highlight_color(smqh_editor_t* editor);

// Paragraph alignment. `alignment` is one of "left", "right",
// "center", "justify". Anything else is treated as "left".
SMQH_API smqh_status_t SMQH_CALL smqh_editor_set_alignment(
    smqh_editor_t* editor, const wchar_t* alignment);
// Returns the alignment key of the current block; buffer/capacity
// follow the plain_text pattern.
SMQH_API int32_t SMQH_CALL smqh_editor_get_alignment(
    smqh_editor_t* editor, wchar_t* buffer, int32_t capacity);

// Per-selection vertical alignment - super/sub script + strikethrough.
SMQH_API smqh_status_t SMQH_CALL smqh_editor_set_superscript(smqh_editor_t* editor, int32_t on);
SMQH_API smqh_status_t SMQH_CALL smqh_editor_set_subscript(smqh_editor_t* editor, int32_t on);
SMQH_API smqh_status_t SMQH_CALL smqh_editor_set_strikethrough(smqh_editor_t* editor, int32_t on);
// Each out-param: 1 on, 0 off, -1 mixed. Collapsed caret reports current char format.
SMQH_API smqh_status_t SMQH_CALL smqh_editor_get_super_sub_strike(
    smqh_editor_t* editor,
    int32_t* out_super, int32_t* out_sub, int32_t* out_strike);

// Destroy the editor and release its HWND.
SMQH_API void SMQH_CALL smqh_editor_destroy(smqh_editor_t* editor);

#ifdef __cplusplus
} // extern "C"
#endif

#endif // SCANMASTER_QT_HOST_H
