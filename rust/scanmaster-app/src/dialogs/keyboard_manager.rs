//! Keyboard Manager dialog (Tier 3 item 27 of
//! `docs/plan-v2.22-phase1-dialogs.md`).
//!
//! Mirrors `legacy/ScanMaster.App/Dialogs/KeyboardManagerDialog.xaml.cs` —
//! a TreeView of features grouped by category, a profile combo,
//! current binding display, Add/Reset/Clear buttons. Uses
//! `preferences_db::PreferencesDb` for keyboard profile CRUD.
//!
//! `FEATURE_REGISTRY` is a direct port of C#'s `Input/FeatureRegistry.cs`
//! (name, default chord, description, category) — needed so Reset can
//! restore a real default instead of just blanking the binding, and so
//! the tree can show `"Description  (Chord)"` the way the C# tree does.
//!
//! Known, deliberate scope gap vs. C#: bindings are fully editable and
//! persisted per-profile here (Add/Reset/Clear/New Profile/Delete Profile
//! all real, all backed by `preferences_db`), but nothing in
//! `scanmaster-app` yet *consults* these bindings when routing keystrokes —
//! the live `TranslateAcceleratorW`/`HACCEL` table built once in `main.rs`
//! is unaffected by anything saved here, unlike C#'s `Input/KeyboardManager`
//! which is the actual `PreviewKeyDown` dispatcher. Wiring a saved binding
//! to actually fire its feature (which likely means moving off the static
//! HACCEL table entirely, onto a real WM_KEYDOWN dispatch layer) is real,
//! separate, larger follow-up work — flagged in things-to-do.md, not
//! attempted here, so this dialog isn't silently promising more than it
//! does today.

use std::cell::RefCell;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{COLOR_BTNFACE, GetSysColorBrush};
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, IsDialogMessageW, MSG, RegisterClassW, ShowWindow,
    CW_USEDEFAULT, IDC_ARROW, LoadCursorW, SW_SHOW, WINDOW_STYLE, WNDCLASSW, WM_CLOSE,
    WM_COMMAND, WM_KEYDOWN, WM_NOTIFY, WS_CAPTION, WS_EX_CONTROLPARENT, WS_EX_DLGMODALFRAME,
    WS_POPUPWINDOW, WS_SYSMENU,
};

use super::framework;

pub(crate) const WINDOW_CLASS_NAME: &str = "ScanMasterKeyboardManagerDialogClass";
pub(crate) const WINDOW_TITLE: &str = "Keyboard Manager";

pub(crate) const KM_ID_PROFILE_COMBO: i32 = 5701;
pub(crate) const KM_ID_FEATURE_TREE: i32 = 5702;
pub(crate) const KM_ID_FEATURE_LABEL: i32 = 5703;
pub(crate) const KM_ID_BINDING_BOX: i32 = 5704;
pub(crate) const KM_ID_ADD_BTN: i32 = 5705;
pub(crate) const KM_ID_RESET_BTN: i32 = 5706;
pub(crate) const KM_ID_CLEAR_BTN: i32 = 5707;
pub(crate) const KM_ID_NEW_PROFILE_BTN: i32 = 5708;
pub(crate) const KM_ID_DELETE_PROFILE_BTN: i32 = 5709;
pub(crate) const KM_ID_CONFLICT_LABEL: i32 = 5710;
pub(crate) const KM_ID_CLOSE_BTN: i32 = 2;

/// (feature name, default chord, description, category) — direct port of
/// C#'s `Input/FeatureRegistry.cs` `FeatureRegistry.All`.
pub(crate) const FEATURE_REGISTRY: &[(&str, &str, &str, &str)] = &[
    // File
    ("file.new", "Ctrl+N", "New document", "File"),
    ("file.open", "Ctrl+O", "Open document", "File"),
    ("file.save", "Ctrl+S", "Save", "File"),
    ("file.save_as", "F12", "Save As", "File"),
    ("file.export_pdf", "", "Export as PDF", "File"),
    ("file.close_tab", "Ctrl+W", "Close tab", "File"),
    ("file.reopen_encoding", "", "Reopen with encoding", "File"),
    ("file.print", "Ctrl+P", "Print", "File"),
    ("file.print_preview", "", "Print preview", "File"),
    ("file.page_setup", "", "Page setup", "File"),
    ("file.library_browse", "", "Browse and search online libraries", "File"),
    ("file.library_open_folder", "", "Open library folder", "File"),
    ("file.library_choose_folder", "", "Choose library folder", "File"),
    ("file.exit", "Alt+F4", "Exit", "File"),
    // Edit
    ("edit.undo", "Ctrl+Z", "Undo", "Edit"),
    ("edit.redo", "Ctrl+Y", "Redo", "Edit"),
    ("edit.read_only", "", "Read only (turn on or off)", "Edit"),
    ("edit.cut", "Ctrl+X", "Cut", "Edit"),
    ("edit.copy", "Ctrl+C", "Copy", "Edit"),
    ("edit.paste", "Ctrl+V", "Paste", "Edit"),
    ("edit.paste_plain", "Ctrl+Shift+V", "Paste plain text", "Edit"),
    ("edit.select_all", "Ctrl+A", "Select All", "Edit"),
    // Unbound by default: Del, Backspace, Ctrl+Del and Ctrl+Backspace are
    // the editor's own keys and always work; a shortcut set here is extra.
    ("format.char_speaker1", "Ctrl+Alt+Shift+D1", "Character style Speaker 1", "Format"),
    ("format.char_speaker2", "Ctrl+Alt+Shift+D2", "Character style Speaker 2", "Format"),
    ("format.char_speaker3", "Ctrl+Alt+Shift+D3", "Character style Speaker 3", "Format"),
    ("format.char_speaker4", "Ctrl+Alt+Shift+D4", "Character style Speaker 4", "Format"),
    ("format.char_styles", "", "Other character styles", "Format"),
    ("format.char_remove", "Ctrl+Alt+Shift+D0", "Remove character style", "Format"),
    ("format.char_select", "", "Select the character style stretch", "Format"),
    ("format.char_image_description", "Ctrl+Alt+Shift+D5", "Character style Image Description", "Format"),
    ("edit.delete", "", "Delete (the selection or the next character)", "Edit"),
    ("edit.delete_prev_char", "", "Delete previous character", "Edit"),
    ("edit.delete_word", "", "Delete word", "Edit"),
    ("edit.delete_prev_word", "", "Delete previous word", "Edit"),
    ("edit.find", "Ctrl+F", "Find", "Edit"),
    ("edit.replace", "Ctrl+H", "Replace", "Edit"),
    ("edit.find_next", "Ctrl+Alt+F", "Find next", "Edit"),
    ("edit.find_previous", "Ctrl+Alt+Shift+F", "Find previous", "Edit"),
    ("edit.goto_page", "Ctrl+G", "Go to page", "Edit"),
    ("tools.word_count", "", "Word count", "Tools"),
    // View
    ("view.zoom_in", "Ctrl+Add", "Zoom in", "View"),
    ("view.zoom_out", "Ctrl+OemMinus", "Zoom out", "View"),
    ("view.zoom_reset", "Ctrl+D0", "Reset zoom", "View"),
    ("view.next_document", "Ctrl+Tab", "Next document tab", "View"),
    ("view.prev_document", "Ctrl+Shift+Tab", "Previous document tab", "View"),
    ("view.next_pane", "F6", "Next panel", "View"),
    ("view.prev_pane", "Shift+F6", "Previous panel", "View"),
    ("view.styles_pane", "Ctrl+Alt+Shift+S", "Toggle Styles pane", "View"),
    ("view.read_status_bar", "", "Read status bar", "View"),
    // Insert
    ("insert.page_break", "Ctrl+Return", "Insert page break", "Insert"),
    ("insert.file", "", "Insert file", "Insert"),
    ("insert.image", "", "Insert image", "Insert"),
    ("insert.table", "", "Insert table", "Insert"),
    ("insert.table_rows_above", "", "Insert table rows above", "Insert"),
    ("insert.table_rows_below", "", "Insert table rows below", "Insert"),
    ("insert.table_columns_left", "", "Insert table columns to the left", "Insert"),
    ("insert.table_columns_right", "", "Insert table columns to the right", "Insert"),
    ("insert.table_cells_right", "", "Insert table cell, shift cells right", "Insert"),
    ("insert.table_cells_down", "", "Insert table cell, shift cells down", "Insert"),
    // Table
    ("table.select_cell", "", "Select table cell", "Table"),
    ("table.select_row", "", "Select table row", "Table"),
    ("table.select_column", "", "Select table column", "Table"),
    ("table.select_table", "", "Select table", "Table"),
    ("table.delete_cells_left", "", "Delete table cell, shift cells left", "Table"),
    ("table.delete_cells_up", "", "Delete table cell, shift cells up", "Table"),
    ("table.delete_rows", "", "Delete table rows", "Table"),
    ("table.delete_columns", "", "Delete table columns", "Table"),
    ("table.delete_table", "", "Delete table", "Table"),
    ("table.merge_cells", "", "Merge table cells", "Table"),
    ("table.split_cells", "", "Split table cell", "Table"),
    ("table.align_top_left", "", "Align table cell top left", "Table"),
    ("table.align_top_center", "", "Align table cell top center", "Table"),
    ("table.align_top_right", "", "Align table cell top right", "Table"),
    ("table.align_middle_left", "", "Align table cell middle left", "Table"),
    ("table.align_middle_center", "", "Align table cell middle center", "Table"),
    ("table.align_middle_right", "", "Align table cell middle right", "Table"),
    ("table.align_bottom_left", "", "Align table cell bottom left", "Table"),
    ("table.align_bottom_center", "", "Align table cell bottom center", "Table"),
    ("table.align_bottom_right", "", "Align table cell bottom right", "Table"),
    ("table.header_row", "", "Table header row on or off", "Table"),
    ("table.sort", "", "Sort table", "Table"),
    ("table.move_row_up", "Ctrl+Alt+Shift+Up", "Move table row up", "Table"),
    ("table.move_row_down", "Ctrl+Alt+Shift+Down", "Move table row down", "Table"),
    ("table.sum_above", "", "Sum of the cells above in a table", "Table"),
    ("table.sum_left", "", "Sum of the cells to the left in a table", "Table"),
    ("table.to_text", "", "Convert table to text", "Table"),
    ("table.from_text", "", "Convert text to table", "Table"),
    ("table.paste_rows_above", "", "Paste copied table rows above the current row", "Table"),
    ("table.paste_rows_below", "", "Paste copied table rows below the current row", "Table"),
    ("table.paste_columns_left", "", "Paste copied table columns left of the current column", "Table"),
    ("table.paste_columns_right", "", "Paste copied table columns right of the current column", "Table"),
    ("table.paste_cells", "", "Paste copied table cells over the cells from the cursor", "Table"),
    ("table.cut_rows", "", "Cut table rows", "Table"),
    ("table.cut_columns", "", "Cut table columns", "Table"),
    ("table.where_am_i", "Ctrl+Alt+Shift+T", "Read position in table: row, column, headers, merge", "Table"),
    ("table.first_column_header", "", "First column is a header on or off", "Table"),
    ("table.properties", "", "Table properties: title, description, header rows, first column", "Table"),
    ("table.go_to_cell", "Ctrl+Alt+Shift+G", "Go to a table cell by row and column", "Table"),
    ("table.first_cell_in_row", "Alt+Home", "Go to the first cell in the table row", "Table"),
    ("table.last_cell_in_row", "Alt+End", "Go to the last cell in the table row", "Table"),
    ("table.first_cell_in_column", "Alt+Shift+PageUp", "Go to the first cell in the table column", "Table"),
    ("table.last_cell_in_column", "Alt+Shift+PageDown", "Go to the last cell in the table column", "Table"),
    ("table.read_row", "Ctrl+Alt+Shift+R", "Read the table row", "Table"),
    ("table.read_column", "Ctrl+Alt+Shift+C", "Read the table column", "Table"),
    ("table.split_table", "Ctrl+Shift+Return", "Split table at the cursor row", "Table"),
    ("table.average_above", "", "Average of the cells above in a table", "Table"),
    ("table.average_left", "", "Average of the cells to the left in a table", "Table"),
    ("table.count_above", "", "Count of the numbers above in a table", "Table"),
    ("table.count_left", "", "Count of the numbers to the left in a table", "Table"),
    ("table.minimum_above", "", "Minimum of the cells above in a table", "Table"),
    ("table.minimum_left", "", "Minimum of the cells to the left in a table", "Table"),
    ("table.maximum_above", "", "Maximum of the cells above in a table", "Table"),
    ("table.maximum_left", "", "Maximum of the cells to the left in a table", "Table"),
    ("table.fill_down", "", "Fill table cells down", "Table"),
    ("table.fill_right", "", "Fill table cells right", "Table"),
    ("table.column_width", "", "Set the table column width", "Table"),
    ("table.distribute_columns", "", "Distribute the table columns evenly", "Table"),
    ("table.autofit", "", "AutoFit the table to its contents", "Table"),
    ("table.alignment", "", "Align the table left, center or right", "Table"),
    ("table.borders", "", "Table borders on or off", "Table"),
    ("table.shading", "", "Shade the selected table cells", "Table"),

    ("insert.datetime", "Alt+Shift+D", "Insert date/time", "Insert"),
    ("insert.bookmark", "", "Insert bookmark", "Insert"),
    ("insert.next_bookmark", "", "Next bookmark", "Insert"),
    ("insert.prev_bookmark", "", "Previous bookmark", "Insert"),
    // Format
    ("format.bold", "Ctrl+B", "Bold", "Format"),
    ("format.italic", "Ctrl+I", "Italic", "Format"),
    ("format.underline", "Ctrl+U", "Underline", "Format"),
    ("format.strikethrough", "Ctrl+Shift+K", "Strikethrough", "Format"),
    ("format.superscript", "Ctrl+Shift+OemPlus", "Superscript", "Format"),
    ("format.subscript", "Ctrl+OemPlus", "Subscript", "Format"),
    ("format.heading1", "Ctrl+Alt+D1", "Heading 1", "Format"),
    ("format.heading2", "Ctrl+Alt+D2", "Heading 2", "Format"),
    ("format.heading3", "Ctrl+Alt+D3", "Heading 3", "Format"),
    ("format.heading4", "Ctrl+Alt+D4", "Heading 4", "Format"),
    ("format.heading5", "Ctrl+Alt+D5", "Heading 5", "Format"),
    ("format.heading6", "Ctrl+Alt+D6", "Heading 6", "Format"),
    ("format.normal", "Ctrl+Alt+D0", "Normal paragraph", "Format"),
    ("format.font", "", "Font dialog", "Format"),
    ("format.paragraph", "", "Paragraph dialog", "Format"),
    ("format.styles", "", "Styles dialog", "Format"),
    ("format.apply_style", "Ctrl+Shift+S", "Apply style (focus box)", "Format"),
    ("format.bullets", "", "Bullets/numbering", "Format"),
    // Pages
    ("pages.first", "Alt+PageUp", "First page", "Pages"),
    ("pages.prev", "Ctrl+PageUp", "Previous page", "Pages"),
    ("pages.next", "Ctrl+PageDown", "Next page", "Pages"),
    ("pages.last", "Alt+PageDown", "Last page", "Pages"),
    ("pages.insert_after", "", "Insert page after", "Pages"),
    ("pages.insert_before", "", "Insert page before", "Pages"),
    ("pages.delete", "", "Delete page", "Pages"),
    ("pages.move_up", "", "Move page up", "Pages"),
    ("pages.move_down", "", "Move page down", "Pages"),
    // Speech
    ("speech.read_all", "Ctrl+F2", "Read all (play/pause)", "Speech"),
    ("speech.read_selection", "F2", "Read from cursor (play/pause)", "Speech"),
    ("speech.stop", "F4", "Stop speech", "Speech"),
    ("speech.read_char", "", "Read character", "Speech"),
    ("speech.read_word", "Ctrl+F6", "Read word", "Speech"),
    ("speech.read_line", "Ctrl+F7", "Read line", "Speech"),
    ("speech.read_sentence", "", "Read sentence", "Speech"),
    ("speech.read_paragraph", "", "Read paragraph", "Speech"),
    ("speech.read_page", "", "Read page", "Speech"),
    ("speech.prev_word", "Ctrl+Alt+Left", "Previous word", "Speech"),
    ("speech.next_word", "Ctrl+Alt+Right", "Next word", "Speech"),
    ("speech.prev_line", "Alt+Up", "Previous line", "Speech"),
    ("speech.next_line", "Alt+Down", "Next line", "Speech"),
    ("speech.prev_sentence", "Alt+Shift+Left", "Previous sentence", "Speech"),
    ("speech.next_sentence", "Alt+Shift+Right", "Next sentence", "Speech"),
    ("speech.prev_paragraph", "Alt+Shift+Up", "Previous paragraph", "Speech"),
    ("speech.next_paragraph", "Alt+Shift+Down", "Next paragraph", "Speech"),
    ("speech.rate_up", "Ctrl+OemCloseBrackets", "Increase rate", "Speech"),
    ("speech.rate_down", "Ctrl+OemOpenBrackets", "Decrease rate", "Speech"),
    ("speech.rate_reset", "", "Reset rate", "Speech"),
    ("speech.volume_up", "Ctrl+Shift+OemCloseBrackets", "Increase volume", "Speech"),
    ("speech.volume_down", "Ctrl+Shift+OemOpenBrackets", "Decrease volume", "Speech"),
    ("speech.volume_reset", "", "Reset volume", "Speech"),
    ("speech.settings", "", "Speech settings", "Speech"),
    // Scan
    ("scan.scan", "Ctrl+Shift+Q", "Scan document", "Scan"),
    ("scan.camera", "Ctrl+Shift+C", "Camera capture", "Scan"),
    ("scan.ocr_page", "Ctrl+Shift+O", "OCR current page", "Scan"),
    ("scan.ocr_all", "", "OCR all pages", "Scan"),
    ("scan.compare_ocr", "", "Compare OCR results", "Scan"),
    ("scan.batch_report", "", "Batch report", "Scan"),
    ("scan.global_scan", "", "Scan from any program (global key)", "Scan"),
    ("scan.photo_folder", "", "Watch photo folder", "Scan"),
    ("scan.page_information", "Alt+Return", "Page information (barcodes and QR codes)", "Scan"),
    // Tools
    ("tools.spell_check", "F7", "Spell check", "Tools"),
    ("tools.grammar", "", "Grammar check", "Tools"),
    ("tools.dictionary", "Ctrl+Shift+D", "Dictionary lookup", "Tools"),
    ("tools.thesaurus", "", "Thesaurus", "Tools"),
    ("format.describe_image", "", "Describe image with AI", "Format"),
    ("format.describe_all_images", "", "Describe all images with AI", "Format"),
    ("format.picture_properties", "", "Picture properties", "Format"),
    ("tools.autocorrect", "", "Autocorrect settings", "Tools"),
    ("tools.autocorrect_add", "Ctrl+Space", "Add autocorrect entry for word at caret", "Tools"),
    ("tools.keyboard_manager", "Ctrl+Alt+K", "Keyboard manager", "Tools"),
    ("tools.scanner_diagnostics", "", "Scanner Diagnostics", "Tools"),
    ("tools.preferences", "", "Preferences", "Tools"),
    ("tools.sort_lines", "", "Sort lines", "Tools"),
    ("tools.detect_speakers", "", "Detect speakers with AI", "Tools"),
    ("tools.speaker_voices", "", "Speaker voice report", "Tools"),
    ("tools.check_ai_description", "", "Check AI description", "Tools"),
    // Review
    ("review.comment_insert", "Ctrl+Alt+M", "Insert comment", "Review"),
    ("review.comment_next", "", "Next comment", "Review"),
    ("review.comment_prev", "", "Previous comment", "Review"),
    ("review.comment_list", "", "Comment list", "Review"),
    // Help
    ("help.manual", "F1", "Help manual", "Help"),
    ("help.keyboard", "", "Keyboard shortcuts", "Help"),
    ("help.release_notes", "", "Release notes", "Help"),
    ("help.nvda_addon", "", "Install the NVDA add-on for equations", "Help"),
    ("help.check_for_updates", "", "Check for updates", "Help"),
    ("help.about", "", "About", "Help"),
    // Additional menu items (no default chord; assignable in Keyboard Manager)
    ("view.toolbar.standard", "", "Toggle Standard toolbar", "View"),
    ("view.toolbar.formatting", "", "Toggle Formatting toolbar", "View"),
    ("view.status_bar", "", "Toggle Status bar", "View"),
    ("view.sidebar", "", "Toggle Page sidebar", "View"),
    ("view.continuous", "", "Toggle Continuous view", "View"),
    ("view.text_only", "", "Text-only view", "View"),
    ("view.image_only", "", "Image-only view", "View"),
    ("view.both", "", "Text and image view", "View"),
    ("view.two_pages", "", "Two pages side by side", "View"),
    ("view.picture_fit_page", "", "Page picture: fit the page", "View"),
    ("view.picture_fit_width", "", "Page picture: fit the width", "View"),
    ("view.picture_zoom_in", "", "Page picture: zoom in", "View"),
    ("view.picture_zoom_out", "", "Page picture: zoom out", "View"),
    ("view.navigation", "", "Toggle Navigation panel", "View"),
    ("view.template.default", "", "Default template", "View"),
    ("view.template.low_vision", "", "Low Vision template", "View"),
    ("view.template.dyslexia", "", "Dyslexia template", "View"),
    ("view.template.high_contrast", "", "High Contrast template", "View"),
    ("view.template.screen_reader", "", "Screen Reader template", "View"),
    ("edit.paste_special", "", "Paste special", "Edit"),
    ("edit.goto_line", "", "Go to line", "Edit"),
    ("edit.select_current_page", "", "Select current page", "Edit"),
    ("edit.select_prev_page", "", "Select previous page", "Edit"),
    ("edit.select_next_page", "", "Select next page", "Edit"),
    ("edit.select_page_range", "", "Select page range", "Edit"),
    ("edit.select_all_pages", "", "Select all pages", "Edit"),
    ("edit.select_marked", "", "Select marked", "Edit"),
    ("insert.hyperlink", "Ctrl+K", "Insert hyperlink", "Insert"),
    ("insert.symbol", "", "Insert symbol", "Insert"),
    ("insert.equation", "Alt+OemPlus", "Insert or edit equation", "Insert"),
    ("insert.explore_equation", "Alt+Shift+OemPlus", "Explore equation", "Insert"),
    ("insert.view_equation_web", "Alt+Shift+V", "View equation as web content", "Insert"),
    ("insert.object", "", "Insert object", "Insert"),
    ("insert.footnote", "", "Insert footnote", "Insert"),
    ("insert.endnote", "", "Insert endnote", "Insert"),
    ("insert.header_footer", "", "Header and footer", "Insert"),
    ("insert.toc", "", "Table of contents", "Insert"),
    ("insert.manage_bookmarks", "", "Manage bookmarks", "Insert"),
    ("insert.hyperlinks_list", "Ctrl+Shift+F7", "Hyperlinks list", "Insert"),
    ("format.text_color", "", "Text colour", "Format"),
    ("format.highlight", "", "Highlight", "Format"),
    ("format.borders", "", "Borders and shading", "Format"),
    ("format.tabs", "", "Tabs", "Format"),
    ("format.language", "", "Language", "Format"),
    ("format.detect_languages", "", "Detect languages with AI", "Format"),
    ("format.case.upper", "", "UPPERCASE", "Format"),
    ("format.case.lower", "", "lowercase", "Format"),
    ("format.case.title", "", "Title Case", "Format"),
    ("format.case.sentence", "", "Sentence case", "Format"),
    ("format.case.toggle", "Shift+F3", "Toggle case", "Format"),
    ("pages.set_marker", "Ctrl+M", "Set page marker", "Pages"),
    ("pages.copy", "", "Copy page", "Pages"),
    ("pages.reorder", "", "Reorder pages", "Pages"),
    ("speech.prev_char", "Alt+Left", "Previous character", "Speech"),
    ("speech.next_char", "Alt+Right", "Next character", "Speech"),
    ("speech.pitch_up", "Ctrl+Alt+OemCloseBrackets", "Increase pitch", "Speech"),
    ("speech.pitch_down", "Ctrl+Alt+OemOpenBrackets", "Decrease pitch", "Speech"),
    ("speech.pitch_reset", "", "Reset pitch", "Speech"),
    ("speech.save_as_audio", "", "Save book as audio", "Speech"),
    ("speech.batch_audio", "", "Batch convert audio", "Speech"),
    ("scan.scan_only", "", "Scan only", "Scan"),
    ("scan.scan_and_recognize", "", "Scan and recognize", "Scan"),
    ("scan.recognize", "", "Recognize pages", "Scan"),
    ("scan.before", "", "Scan before page", "Scan"),
    ("scan.after", "", "Scan after page", "Scan"),
    ("scan.at_begin", "", "Scan at beginning", "Scan"),
    ("scan.at_end", "", "Scan at end", "Scan"),
    ("scan.ocr_languages", "", "Manage OCR languages", "Scan"),
    ("tools.clips_insert", "", "Insert clip", "Tools"),
    ("tools.clips_manage", "", "Manage clips", "Tools"),
    ("tools.ai_assistant", "", "AI Assistant", "Tools"),
    ("tools.plugin_manager", "", "Plugin Manager", "Tools"),
    ("tools.import_sound_pack", "", "Import sound pack", "Tools"),
    ("file.batch_document_convert", "", "Batch document convert", "File"),
    ("file.split_and_convert", "", "Split and convert", "File"),
    ("file.upload_to_ai", "", "Upload to AI", "File"),
    ("file.properties", "", "Document properties", "File"),
    ("file.nimas_details", "", "NIMAS book details", "File"),
    ("help.quick_start", "", "Quick start guide", "Help"),
    ("help.report_bug", "", "Report a bug or suggest a feature", "Help"),
    ("speech.next_page", "", "Read next page (speech)", "Speech"),
    ("speech.prev_page", "", "Read previous page (speech)", "Speech"),
    ("navigate.heading_1_next", "Alt+D1", "Next heading 1", "Pages"),
    ("navigate.heading_2_next", "Alt+D2", "Next heading 2", "Pages"),
    ("navigate.heading_3_next", "Alt+D3", "Next heading 3", "Pages"),
    ("navigate.heading_4_next", "Alt+D4", "Next heading 4", "Pages"),
    ("navigate.heading_5_next", "Alt+D5", "Next heading 5", "Pages"),
    ("navigate.heading_6_next", "Alt+D6", "Next heading 6", "Pages"),
    ("navigate.heading_1_prev", "Alt+Shift+D1", "Previous heading 1", "Pages"),
    ("navigate.heading_2_prev", "Alt+Shift+D2", "Previous heading 2", "Pages"),
    ("navigate.heading_3_prev", "Alt+Shift+D3", "Previous heading 3", "Pages"),
    ("navigate.heading_4_prev", "Alt+Shift+D4", "Previous heading 4", "Pages"),
    ("navigate.heading_5_prev", "Alt+Shift+D5", "Previous heading 5", "Pages"),
    ("navigate.heading_6_prev", "Alt+Shift+D6", "Previous heading 6", "Pages"),
    ("navigate.toggle_browse_mode", "Ctrl+Shift+OemTilde", "Toggle browse mode", "View"),
    ("review.heading_lint", "", "Check heading structure", "Review"),
    ("review.accessibility_check", "Ctrl+Shift+F8", "Check accessibility", "Review"),
    ("speech.rate_set", "", "Set absolute rate", "Speech"),
    ("speech.volume_set", "", "Set absolute volume", "Speech"),
    ("speech.pitch_set", "", "Set absolute pitch", "Speech"),
    ("speech.next_voice", "Ctrl+F9", "Next voice", "Speech"),
    ("speech.prev_voice", "Ctrl+Shift+F9", "Previous voice", "Speech"),
    ("speech.sapi_voice", "", "SAPI tag: voice", "Speech"),
    ("speech.sapi_rate", "", "SAPI tag: rate", "Speech"),
    ("speech.sapi_volume", "", "SAPI tag: volume", "Speech"),
    ("speech.sapi_pitch", "", "SAPI tag: pitch", "Speech"),
    ("speech.sapi_silence", "", "SAPI tag: silence", "Speech"),
    ("speech.sapi_emphasis", "", "SAPI tag: emphasis", "Speech"),
    ("speech.sapi_spell", "", "SAPI tag: spell out", "Speech"),
    ("speech.sapi_rate_abs", "", "SAPI tag: rate (absolute)", "Speech"),
    ("speech.sapi_pitch_abs", "", "SAPI tag: pitch (absolute)", "Speech"),
    ("speech.sapi_volume_rel", "", "SAPI tag: volume (relative)", "Speech"),
    ("speech.find_next_quoted", "Alt+Q", "Find next quoted text (SAPI tags)", "Speech"),
    ("speech.find_prev_quoted", "Alt+Shift+Q", "Find previous quoted text (SAPI tags)", "Speech"),
];

/// Category display order, matching the real menu bar left-to-right —
/// direct port of C#'s `MenuCategoryOrder`. Any category not listed here
/// falls to the end, alphabetically among themselves.
const CATEGORY_ORDER: &[&str] = &[
    "File", "Edit", "View", "Insert", "Table", "Format", "Pages",
    "Scan", "Speech", "Tools", "Review", "Help",
];

fn find_feature(name: &str) -> Option<&'static (&'static str, &'static str, &'static str, &'static str)> {
    FEATURE_REGISTRY.iter().find(|(n, ..)| n.eq_ignore_ascii_case(name))
}

/// Effective chord for `feature` under `profile_id`: a DB override if one
/// exists, else the registry default. Mirrors C#'s `KeyboardManager.GetChord`
/// (which pre-seeds defaults then layers DB overrides on top, but the net
/// effect queried per-feature is identical).
pub(crate) fn effective_chord(profile_id: i64, feature: &str) -> String {
    if let Some(db) = crate::preferences_db_for_dialogs() {
        if let Ok(bindings) = db.get_keyboard_bindings(profile_id) {
            if let Some((_, chord)) = bindings.iter().find(|(f, _)| f.eq_ignore_ascii_case(feature)) {
                return chord.clone();
            }
        }
    }
    find_feature(feature).map(|(_, default, ..)| default.to_string()).unwrap_or_default()
}

/// Which other feature (if any) already owns `chord` under `profile_id`,
/// excluding `exclude_feature` itself. Mirrors C#'s `ConflictsWith`.
/// (Keys are compared, not spellings; a feature whose binding was cleared
/// doesn't hold its default key any more.)
fn conflicts_with(profile_id: i64, chord: &str, exclude_feature: &str) -> Option<String> {
    let wanted = crate::keybindings::parse_chord(chord)?;
    let overrides = crate::preferences_db_for_dialogs().and_then(|db| db.get_keyboard_bindings(profile_id).ok()).unwrap_or_default();
    for (name, default, ..) in FEATURE_REGISTRY {
        if name.eq_ignore_ascii_case(exclude_feature) { continue; }
        let effective = overrides.iter().find(|(f, _)| f.eq_ignore_ascii_case(name)).map_or(*default, |(_, c)| c.as_str());
        if crate::keybindings::parse_chord(effective) == Some(wanted) {
            return Some((*name).to_string());
        }
    }
    None
}

/// How a chord is shown: readable key names, or "none".
fn shown(chord: &str) -> String {
    if chord.is_empty() { "none".to_string() } else { crate::keybindings::display_chord(chord) }
}

thread_local! {
    static DIALOG: RefCell<Option<HWND>> = const { RefCell::new(None) };
    static OWNER_HWND: RefCell<Option<HWND>> = const { RefCell::new(None) };
    static SELECTED_FEATURE: RefCell<Option<String>> = const { RefCell::new(None) };
}

#[cfg(test)]
mod registry_tests {
    use super::*;

    #[test]
    fn every_feature_name_is_unique() {
        let mut names: Vec<&str> = FEATURE_REGISTRY.iter().map(|(n, ..)| *n).collect();
        let before = names.len();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), before, "duplicate feature name in FEATURE_REGISTRY");
    }

    #[test]
    fn every_feature_has_a_non_empty_description_and_category() {
        for (name, _, desc, cat) in FEATURE_REGISTRY {
            assert!(!desc.is_empty(), "{name} has an empty description");
            assert!(!cat.is_empty(), "{name} has an empty category");
        }
    }

    #[test]
    fn every_non_empty_default_chord_is_dispatchable() {
        // Real end-to-end check for the live-dispatch wiring in main.rs:
        // every non-empty default chord in the registry must actually
        // parse via keybindings::parse_chord, or that feature's default
        // shortcut would silently never become a real accelerator (exactly
        // the class of bug this whole feature closes - a chord that
        // displays and saves fine but can never fire).
        for (name, default, ..) in FEATURE_REGISTRY {
            if default.is_empty() { continue; }
            assert!(
                crate::keybindings::parse_chord(default).is_some(),
                "default chord {default:?} for {name} does not parse - it can never become a live shortcut"
            );
        }
    }

    #[test]
    fn no_two_features_share_a_default_key() {
        let mut seen: Vec<((bool, bool, bool, u16), &str)> = Vec::new();
        for (name, default, ..) in FEATURE_REGISTRY {
            let Some(key) = crate::keybindings::parse_chord(default) else { continue };
            if let Some((_, other)) = seen.iter().find(|(k, _)| *k == key) {
                panic!("{name} and {other} both default to {default}");
            }
            seen.push((key, name));
        }
    }

    #[test]
    fn find_feature_is_case_insensitive() {
        assert_eq!(find_feature("FILE.SAVE").map(|(n, ..)| *n), Some("file.save"));
        assert_eq!(find_feature("file.save").map(|(_, d, ..)| *d), Some("Ctrl+S"));
        assert!(find_feature("not.a.real.feature").is_none());
    }

    #[test]
    fn category_order_covers_the_most_common_categories() {
        // Not every category in the registry needs to be in the explicit
        // order (leftovers sort alphabetically at the end), but every
        // category that IS in CATEGORY_ORDER should actually appear in the
        // registry - otherwise it's dead configuration copied from C#.
        for cat in CATEGORY_ORDER {
            assert!(
                FEATURE_REGISTRY.iter().any(|(_, _, _, c)| c == cat),
                "CATEGORY_ORDER lists '{cat}' but no feature uses it"
            );
        }
    }
}

pub(crate) fn show_keyboard_manager_dialog(hwnd_owner: HWND) {
    OWNER_HWND.with(|cell| *cell.borrow_mut() = Some(hwnd_owner));
    let hwnd = ensure_dialog();
    populate_profiles(hwnd);
    populate_features(hwnd);
    clear_details(hwnd);
    framework::place_dialog(hwnd);
    unsafe { let _ = ShowWindow(hwnd, SW_SHOW); }
    framework::focus_first_control(hwnd);
}

pub(crate) fn route_keyboard_manager_is_dialog_message(msg: &MSG) -> bool {
    DIALOG.with(|cell| {
        cell.borrow().map(|hwnd| unsafe { IsDialogMessageW(hwnd, msg).as_bool() }).unwrap_or(false)
    })
}

fn ensure_dialog() -> HWND {
    DIALOG.with(|cell| {
        if let Some(hwnd) = *cell.borrow() { return hwnd; }
        let instance = framework::module_handle();
        register_km_class(instance);
        let class_w = framework::to_wide(WINDOW_CLASS_NAME);
        let title_w = framework::to_wide(WINDOW_TITLE);
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_DLGMODALFRAME | WS_EX_CONTROLPARENT,
                PCWSTR(class_w.as_ptr()), PCWSTR(title_w.as_ptr()),
                WS_CAPTION | WS_SYSMENU | WS_POPUPWINDOW | WINDOW_STYLE(0),
                CW_USEDEFAULT, CW_USEDEFAULT, 600, 520,
                OWNER_HWND.with(|c| c.borrow().clone()),
                None, Some(instance), None,
            ).expect("CreateWindowExW(keyboard manager) failed")
        };
        create_km_controls(hwnd, instance);
        *cell.borrow_mut() = Some(hwnd);
        hwnd
    })
}

fn register_km_class(instance: windows::Win32::Foundation::HINSTANCE) {
    let class_w = framework::to_wide(WINDOW_CLASS_NAME);
    unsafe {
        let wc = WNDCLASSW {
            style: windows::Win32::UI::WindowsAndMessaging::WNDCLASS_STYLES(0),
            lpfnWndProc: Some(km_wndproc),
            cbClsExtra: 0, cbWndExtra: 0, hInstance: instance.into(),
            hIcon: windows::Win32::UI::WindowsAndMessaging::HICON(std::ptr::null_mut()),
            hCursor: LoadCursorW(None, IDC_ARROW).expect("LoadCursorW"),
            hbrBackground: windows::Win32::Graphics::Gdi::HBRUSH(GetSysColorBrush(COLOR_BTNFACE).0),
            lpszMenuName: PCWSTR::null(), lpszClassName: PCWSTR(class_w.as_ptr()),
        };
        let _ = RegisterClassW(&wc);
    }
}

fn create_km_controls(hwnd: HWND, instance: windows::Win32::Foundation::HINSTANCE) {
    let static_class = framework::to_wide("STATIC");
    let edit_class = framework::to_wide("EDIT");
    let button_class = framework::to_wide("BUTTON");
    let treeview_class = framework::to_wide("SysTreeView32");
    let combobox_class = framework::to_wide("COMBOBOX");

    // Profile combo
    framework::control(hwnd, instance, &static_class, "&Profile:", 0, 12, 10, 50, 18, 0);
    framework::control(hwnd, instance, &combobox_class, "",
        windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0 | 0x0003 /* CBS_DROPDOWNLIST */,
        66, 8, 200, 200, KM_ID_PROFILE_COMBO);
    framework::control(hwnd, instance, &button_class, "&New Profile", framework::PUSHBUTTON_STYLE, 280, 8, 100, 22, KM_ID_NEW_PROFILE_BTN);
    framework::control(hwnd, instance, &button_class, "&Delete Profile", framework::PUSHBUTTON_STYLE, 386, 8, 100, 22, KM_ID_DELETE_PROFILE_BTN);

    // Feature tree
    framework::control(hwnd, instance, &static_class, "&Features:", 0, 12, 40, 200, 18, 0);
    framework::control(hwnd, instance, &treeview_class, "",
        windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0
            | windows::Win32::UI::WindowsAndMessaging::WS_BORDER.0
            | 0x200000
            | 0x0001 /* TVS_HASBUTTONS */
            | 0x0002 /* TVS_HASLINES */
            | 0x0004 /* TVS_LINESATROOT */,
        12, 60, 560, 330, KM_ID_FEATURE_TREE);

    // Feature name label
    framework::control(hwnd, instance, &static_class, "(select a feature)", 0, 12, 400, 300, 18, KM_ID_FEATURE_LABEL);

    // Current binding
    framework::control(hwnd, instance, &static_class, "Current &binding:", 0, 320, 400, 80, 18, 0);
    framework::control(hwnd, instance, &edit_class, "", framework::EDIT_STYLE | 0x0800 /* ES_READONLY */, 406, 398, 160, 22, KM_ID_BINDING_BOX);

    // Conflict warning
    framework::control(hwnd, instance, &static_class, "", 0, 12, 425, 554, 18, KM_ID_CONFLICT_LABEL);

    // Buttons
    framework::control(hwnd, instance, &button_class, "&Add Keystroke", framework::PUSHBUTTON_STYLE, 12, 452, 100, 24, KM_ID_ADD_BTN);
    framework::control(hwnd, instance, &button_class, "&Reset", framework::PUSHBUTTON_STYLE, 120, 452, 70, 24, KM_ID_RESET_BTN);
    framework::control(hwnd, instance, &button_class, "&Clear", framework::PUSHBUTTON_STYLE, 198, 452, 70, 24, KM_ID_CLEAR_BTN);
    framework::control(hwnd, instance, &button_class, "Close", framework::PUSHBUTTON_STYLE, 472, 452, 100, 24, KM_ID_CLOSE_BTN);
}

fn populate_profiles(hwnd: HWND) {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, CB_RESETCONTENT, CB_ADDSTRING, CB_SETCURSEL};
        if let Ok(combo) = GetDlgItem(Some(hwnd), KM_ID_PROFILE_COMBO) {
            let _ = SendMessageW(combo, CB_RESETCONTENT, Some(WPARAM(0)), Some(LPARAM(0)));
            if let Some(db) = crate::preferences_db_for_dialogs() {
                if let Ok(profiles) = db.get_keyboard_profiles() {
                    for p in &profiles {
                        let wide = framework::to_wide(&p.name);
                        let _ = SendMessageW(combo, CB_ADDSTRING, Some(WPARAM(0)), Some(LPARAM(wide.as_ptr() as isize)));
                    }
                    let active_id = db.get_active_profile_id().unwrap_or(0);
                    if let Some(idx) = profiles.iter().position(|p| p.id == active_id) {
                        let _ = SendMessageW(combo, CB_SETCURSEL, Some(WPARAM(idx)), Some(LPARAM(0)));
                    } else if !profiles.is_empty() {
                        let _ = SendMessageW(combo, CB_SETCURSEL, Some(WPARAM(0)), Some(LPARAM(0)));
                    }
                }
            }
        }
    }
}

pub(crate) fn active_profile_id() -> i64 {
    crate::preferences_db_for_dialogs().and_then(|db| db.get_active_profile_id().ok()).unwrap_or(1)
}

fn selected_profile(hwnd: HWND) -> Option<crate::preferences_db::KeyboardProfile> {
    let idx = unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, CB_GETCURSEL};
        let combo = GetDlgItem(Some(hwnd), KM_ID_PROFILE_COMBO).ok()?;
        SendMessageW(combo, CB_GETCURSEL, Some(WPARAM(0)), Some(LPARAM(0))).0
    };
    if idx < 0 { return None; }
    let db = crate::preferences_db_for_dialogs()?;
    let profiles = db.get_keyboard_profiles().ok()?;
    profiles.into_iter().nth(idx as usize)
}

/// Build the feature tree grouped by category, in menu-bar order, with each
/// leaf's `lParam` set to its index into `FEATURE_REGISTRY` (used instead of
/// WPF's `TreeViewItem.Tag` to recover the feature name on selection).
fn populate_features(hwnd: HWND) {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW};
        use windows::Win32::UI::Controls::{TVM_DELETEITEM, TVM_INSERTITEMW, TVIF_TEXT, TVIF_PARAM, TVINSERTSTRUCTW, HTREEITEM};

        let Ok(tree) = GetDlgItem(Some(hwnd), KM_ID_FEATURE_TREE) else { return; };
        let _ = SendMessageW(tree, TVM_DELETEITEM, Some(WPARAM(0)), Some(LPARAM(0)));

        let profile_id = active_profile_id();

        // Group indices by category, preserving registry order within each.
        let mut categories: Vec<&str> = Vec::new();
        for (_, _, _, cat) in FEATURE_REGISTRY {
            if !categories.contains(cat) { categories.push(cat); }
        }
        let mut ordered: Vec<&str> = CATEGORY_ORDER.iter().copied().filter(|c| categories.contains(c)).collect();
        let mut leftover: Vec<&str> = categories.iter().copied().filter(|c| !CATEGORY_ORDER.contains(c)).collect();
        leftover.sort_unstable();
        ordered.extend(leftover);

        for cat in ordered {
            let mut cat_name = framework::to_wide(cat);
            let cat_item = TVINSERTSTRUCTW {
                hParent: HTREEITEM(0),
                Anonymous: windows::Win32::UI::Controls::TVINSERTSTRUCTW_0 {
                    item: windows::Win32::UI::Controls::TVITEMW {
                        mask: TVIF_TEXT,
                        pszText: windows::core::PWSTR(cat_name.as_mut_ptr()),
                        ..Default::default()
                    },
                },
                ..Default::default()
            };
            let parent = SendMessageW(tree, TVM_INSERTITEMW, Some(WPARAM(0)), Some(LPARAM(&cat_item as *const _ as isize))).0;

            for (idx, (name, default, desc, fcat)) in FEATURE_REGISTRY.iter().enumerate() {
                if *fcat != cat { continue; }
                let _ = default;
                let chord = effective_chord(profile_id, name);
                let display = if chord.is_empty() { desc.to_string() } else { format!("{desc}  ({})", shown(&chord)) };
                let mut fname = framework::to_wide(&display);
                let fitem = TVINSERTSTRUCTW {
                    hParent: HTREEITEM(parent as isize),
                    Anonymous: windows::Win32::UI::Controls::TVINSERTSTRUCTW_0 {
                        item: windows::Win32::UI::Controls::TVITEMW {
                            mask: TVIF_TEXT | TVIF_PARAM,
                            pszText: windows::core::PWSTR(fname.as_mut_ptr()),
                            lParam: LPARAM(idx as isize),
                            ..Default::default()
                        },
                    },
                    ..Default::default()
                };
                let _ = SendMessageW(tree, TVM_INSERTITEMW, Some(WPARAM(0)), Some(LPARAM(&fitem as *const _ as isize)));
            }

            // Real bug fixed: C#'s tree sets `IsExpanded = true` on every
            // category node (KeyboardManagerDialog.xaml.cs) so all 194
            // features are visible on open. This port left every category
            // collapsed by default, so opening the dialog showed only the
            // ~11 category rows - easy to mistake for "most features are
            // missing" when they were only ever one un-expanded click away.
            use windows::Win32::UI::Controls::{TVM_EXPAND, TVE_EXPAND};
            let _ = SendMessageW(tree, TVM_EXPAND, Some(WPARAM(TVE_EXPAND.0 as usize)), Some(LPARAM(parent)));
        }
    }
}

/// Update a single leaf item's display text after its binding changes,
/// without rebuilding the whole tree (mirrors C#'s `RefreshTreeItem`).
fn refresh_selected_tree_item(hwnd: HWND, feature: &str) {
    let Some((_, _, desc, _)) = find_feature(feature) else { return };
    let profile_id = active_profile_id();
    let chord = effective_chord(profile_id, feature);
    let display = if chord.is_empty() { desc.to_string() } else { format!("{desc}  ({})", shown(&chord)) };
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW};
        use windows::Win32::UI::Controls::{TVM_GETNEXTITEM, TVGN_CARET, TVITEMW, TVIF_TEXT};
        let Ok(tree) = GetDlgItem(Some(hwnd), KM_ID_FEATURE_TREE) else { return };
        let hitem = SendMessageW(tree, TVM_GETNEXTITEM, Some(WPARAM(TVGN_CARET as usize)), Some(LPARAM(0))).0;
        if hitem == 0 { return; }
        let mut wide = framework::to_wide(&display);
        let item = TVITEMW {
            mask: TVIF_TEXT,
            hItem: windows::Win32::UI::Controls::HTREEITEM(hitem as isize),
            pszText: windows::core::PWSTR(wide.as_mut_ptr()),
            ..Default::default()
        };
        let _ = SendMessageW(tree, windows::Win32::UI::Controls::TVM_SETITEMW, Some(WPARAM(0)), Some(LPARAM(&item as *const _ as isize)));
    }
}

fn clear_details(hwnd: HWND) {
    SELECTED_FEATURE.with(|c| *c.borrow_mut() = None);
    set_text(hwnd, KM_ID_FEATURE_LABEL, "(select a feature)");
    set_text(hwnd, KM_ID_BINDING_BOX, "");
    set_text(hwnd, KM_ID_CONFLICT_LABEL, "");
    set_enabled(hwnd, KM_ID_ADD_BTN, false);
    set_enabled(hwnd, KM_ID_RESET_BTN, false);
    set_enabled(hwnd, KM_ID_CLEAR_BTN, false);
}

fn on_feature_selected(hwnd: HWND, feature_idx: usize) {
    let Some((name, _, desc, _)) = FEATURE_REGISTRY.get(feature_idx) else { return };
    SELECTED_FEATURE.with(|c| *c.borrow_mut() = Some((*name).to_string()));
    set_text(hwnd, KM_ID_FEATURE_LABEL, desc);
    let profile_id = active_profile_id();
    let chord = effective_chord(profile_id, name);
    set_text(hwnd, KM_ID_BINDING_BOX, &shown(&chord));
    set_text(hwnd, KM_ID_CONFLICT_LABEL, "");
    set_enabled(hwnd, KM_ID_ADD_BTN, true);
    set_enabled(hwnd, KM_ID_RESET_BTN, true);
    set_enabled(hwnd, KM_ID_CLEAR_BTN, !chord.is_empty());
}

unsafe extern "system" fn km_wndproc(
    hwnd: HWND, msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_CLOSE => { framework::hide_dialog(hwnd); LRESULT(0) }
        WM_KEYDOWN if wparam.0 as u16 == VK_ESCAPE.0 as u16 => { framework::hide_dialog(hwnd); LRESULT(0) }
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as i32;
            let code = ((wparam.0 >> 16) & 0xFFFF) as u16;
            match id {
                KM_ID_CLOSE_BTN => framework::hide_dialog(hwnd),
                KM_ID_PROFILE_COMBO if code == 1 /* CBN_SELCHANGE */ => {
                    if let Some(p) = selected_profile(hwnd) {
                        if let Some(db) = crate::preferences_db_for_dialogs() {
                            let _ = db.set_active_profile_id(p.id);
                        }
                    }
                    populate_features(hwnd);
                    clear_details(hwnd);
                    crate::rebuild_live_accelerators();
                }
                KM_ID_NEW_PROFILE_BTN => do_new_profile(hwnd),
                KM_ID_DELETE_PROFILE_BTN => do_delete_profile(hwnd),
                KM_ID_ADD_BTN => do_add_keystroke(hwnd),
                KM_ID_RESET_BTN => do_reset(hwnd),
                KM_ID_CLEAR_BTN => do_clear(hwnd),
                _ => {}
            }
            LRESULT(0)
        }
        WM_NOTIFY => {
            // Real bug fixed here (same wrong constant found and fixed in
            // `dialogs::speech_settings`/`dialogs::help` - see either doc
            // comment for the full story): `0xFFFFFE02u32` is not the real
            // `TVN_SELCHANGEDW` value (`0xFFFFFE3Du32`, confirmed against
            // the `windows` crate's own generated constant), so selecting
            // a feature in this tree never actually loaded its bindings
            // into the list below - this whole handler was dead.
            let nmhdr = lparam.0 as *const windows::Win32::UI::Controls::NMHDR;
            if !nmhdr.is_null() {
                let hdr = &*nmhdr;
                if hdr.code == windows::Win32::UI::Controls::TVN_SELCHANGEDW && hdr.idFrom == KM_ID_FEATURE_TREE as usize {
                    let nmtv = lparam.0 as *const windows::Win32::UI::Controls::NMTREEVIEWW;
                    if !nmtv.is_null() {
                        let tv = &*nmtv;
                        let item = &tv.itemNew;
                        if item.mask.0 & 0x0004 /* TVIF_PARAM */ != 0 && item.lParam.0 >= 0 {
                            on_feature_selected(hwnd, item.lParam.0 as usize);
                        } else {
                            clear_details(hwnd);
                        }
                    }
                }
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn do_new_profile(hwnd: HWND) {
    let owner = hwnd; // owned by Keyboard Manager, so focus comes back here
    let Some(name) = crate::show_input_dialog(owner, "Profile name:", "New Profile", "") else { return; };
    let name = name.trim().to_string();
    if name.is_empty() { return; }
    let Some(db) = crate::preferences_db_for_dialogs() else { return; };
    let active_id = db.get_active_profile_id().unwrap_or(0);
    let Ok(new_id) = db.create_keyboard_profile(&name) else { return; };
    if active_id > 0 {
        let _ = db.copy_keyboard_bindings(active_id, new_id);
    }
    let _ = db.set_active_profile_id(new_id);
    populate_profiles(hwnd);
    populate_features(hwnd);
    clear_details(hwnd);
    crate::rebuild_live_accelerators();
}

fn do_delete_profile(hwnd: HWND) {
    let Some(p) = selected_profile(hwnd) else { return; };
    if p.name.eq_ignore_ascii_case("Default") {
        unsafe {
            use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_OK, MB_ICONINFORMATION};
            let text = framework::to_wide("The Default profile cannot be deleted.");
            let title = framework::to_wide("Delete Profile");
            let _ = MessageBoxW(Some(hwnd), PCWSTR(text.as_ptr()), PCWSTR(title.as_ptr()), MB_OK | MB_ICONINFORMATION);
        }
        return;
    }
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_YESNO, MB_ICONQUESTION, IDYES};
        let text = framework::to_wide(&format!("Delete profile \"{}\"?", p.name));
        let title = framework::to_wide("Delete Profile");
        let result = MessageBoxW(Some(hwnd), PCWSTR(text.as_ptr()), PCWSTR(title.as_ptr()), MB_YESNO | MB_ICONQUESTION);
        if result != IDYES { return; }
    }
    let Some(db) = crate::preferences_db_for_dialogs() else { return; };
    let _ = db.delete_keyboard_profile(p.id);
    if let Ok(profiles) = db.get_keyboard_profiles() {
        if let Some(default) = profiles.iter().find(|x| x.name == "Default") {
            let _ = db.set_active_profile_id(default.id);
        }
    }
    populate_profiles(hwnd);
    populate_features(hwnd);
    clear_details(hwnd);
    crate::rebuild_live_accelerators();
}

fn ask(hwnd: HWND, text: &str) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_YESNO, MB_ICONQUESTION, IDYES};
    let text = framework::to_wide(text);
    let title = framework::to_wide("Keyboard Manager");
    unsafe { MessageBoxW(Some(hwnd), PCWSTR(text.as_ptr()), PCWSTR(title.as_ptr()), MB_YESNO | MB_ICONQUESTION) == IDYES }
}

/// Sets the captured key for the selected feature. A key can only do one
/// thing: if another feature has it, it moves here (after asking) and the
/// other feature is left without a shortcut. An Alt+letter that opens a
/// menu is also confirmed, since the shortcut would replace that.
fn do_add_keystroke(hwnd: HWND) {
    let Some(feature) = SELECTED_FEATURE.with(|c| c.borrow().clone()) else { return; };
    let Some(chord) = super::key_capture::capture_chord(hwnd) else { return; };
    let profile_id = active_profile_id();
    let this = find_feature(&feature).map_or(feature.clone(), |(_, _, d, _)| d.to_string());
    let key = shown(&chord);
    // The global scan key works in every program, so keys every program needs are refused and a key another
    // program holds is reported here, not found out later.
    if feature == crate::global_scan::FEATURE {
        if let Err(why) = crate::global_scan::check_new_chord(&chord) {
            set_text(hwnd, KM_ID_CONFLICT_LABEL, "Not changed.");
            let _ = crate::show_message_box(hwnd, &why, "Keyboard Manager");
            return;
        }
    }

    let conflict = conflicts_with(profile_id, &chord, &feature);
    if let Some(other) = &conflict {
        let other_desc = find_feature(other).map_or(other.clone(), |(_, _, d, _)| d.to_string());
        if !ask(hwnd, &format!("{key} is already the shortcut for {other_desc}.\n\nUse it for {this} instead? {other_desc} will have no shortcut.")) {
            set_text(hwnd, KM_ID_CONFLICT_LABEL, "Not changed.");
            return;
        }
    }
    if let Some((false, _, true, vk)) = crate::keybindings::parse_chord(&chord) {
        if let Some(menu) = crate::menu_bar_mnemonic(vk) {
            if !ask(hwnd, &format!("{key} opens the {menu} menu. Use it for {this} instead? The {menu} menu can still be reached with Alt or F10.")) {
                set_text(hwnd, KM_ID_CONFLICT_LABEL, "Not changed.");
                return;
            }
        }
    }

    if let Some(db) = crate::preferences_db_for_dialogs() {
        if let Some(other) = &conflict {
            let _ = db.set_keyboard_binding(profile_id, other, "");
        }
        let _ = db.set_keyboard_binding(profile_id, &feature, &chord);
    }
    // Tree first: reselecting an item resets the details below it.
    if conflict.is_some() {
        repopulate_keeping_selection(hwnd, &feature);
    } else {
        refresh_selected_tree_item(hwnd, &feature);
    }
    set_text(hwnd, KM_ID_BINDING_BOX, &key);
    set_text(hwnd, KM_ID_CONFLICT_LABEL, &match &conflict {
        Some(other) => format!("{this} is now {key}; {} has no shortcut.", find_feature(other).map_or(other.clone(), |(_, _, d, _)| d.to_string())),
        None => format!("{this} is now {key}."),
    });
    set_enabled(hwnd, KM_ID_CLEAR_BTN, true);
    crate::rebuild_live_accelerators();
}

/// Rebuilds the tree (several items changed) and reselects `feature`.
fn repopulate_keeping_selection(hwnd: HWND, feature: &str) {
    populate_features(hwnd);
    let Some(index) = FEATURE_REGISTRY.iter().position(|(n, ..)| n.eq_ignore_ascii_case(feature)) else { return };
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW};
        use windows::Win32::UI::Controls::{TVM_GETNEXTITEM, TVM_GETITEMW, TVM_SELECTITEM, TVGN_ROOT, TVGN_CHILD, TVGN_NEXT, TVGN_CARET, TVITEMW, TVIF_PARAM, HTREEITEM};
        let Ok(tree) = GetDlgItem(Some(hwnd), KM_ID_FEATURE_TREE) else { return };
        let next = |item: isize, how: u32| SendMessageW(tree, TVM_GETNEXTITEM, Some(WPARAM(how as usize)), Some(LPARAM(item))).0;
        let mut category = next(0, TVGN_ROOT);
        while category != 0 {
            let mut child = next(category, TVGN_CHILD);
            while child != 0 {
                let mut item = TVITEMW { mask: TVIF_PARAM, hItem: HTREEITEM(child), ..Default::default() };
                let _ = SendMessageW(tree, TVM_GETITEMW, Some(WPARAM(0)), Some(LPARAM(&mut item as *mut _ as isize)));
                if item.lParam.0 as usize == index {
                    let _ = SendMessageW(tree, TVM_SELECTITEM, Some(WPARAM(TVGN_CARET as usize)), Some(LPARAM(child)));
                    return;
                }
                child = next(child, TVGN_NEXT);
            }
            category = next(category, TVGN_NEXT);
        }
    }
}

fn do_reset(hwnd: HWND) {
    let Some(feature) = SELECTED_FEATURE.with(|c| c.borrow().clone()) else { return; };
    let default = find_feature(&feature).map(|(_, d, ..)| d.to_string()).unwrap_or_default();
    let profile_id = active_profile_id();
    if let Some(db) = crate::preferences_db_for_dialogs() {
        let _ = db.set_keyboard_binding(profile_id, &feature, &default);
    }
    set_text(hwnd, KM_ID_BINDING_BOX, &shown(&default));
    set_text(hwnd, KM_ID_CONFLICT_LABEL, &match conflicts_with(profile_id, &default, &feature) {
        Some(other) => format!("Warning: {} also uses {}; change one of them.", find_feature(&other).map_or(other.clone(), |(_, _, d, _)| d.to_string()), shown(&default)),
        None => String::new(),
    });
    set_enabled(hwnd, KM_ID_CLEAR_BTN, !default.is_empty());
    refresh_selected_tree_item(hwnd, &feature);
    crate::rebuild_live_accelerators();
}

fn do_clear(hwnd: HWND) {
    let Some(feature) = SELECTED_FEATURE.with(|c| c.borrow().clone()) else { return; };
    let profile_id = active_profile_id();
    if let Some(db) = crate::preferences_db_for_dialogs() {
        let _ = db.set_keyboard_binding(profile_id, &feature, "");
    }
    set_text(hwnd, KM_ID_BINDING_BOX, &shown(""));
    set_text(hwnd, KM_ID_CONFLICT_LABEL, "");
    set_enabled(hwnd, KM_ID_CLEAR_BTN, false);
    refresh_selected_tree_item(hwnd, &feature);
    crate::rebuild_live_accelerators();
}

fn set_text(hwnd: HWND, id: i32, text: &str) {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SetWindowTextW};
        if let Ok(child) = GetDlgItem(Some(hwnd), id) {
            let wide = framework::to_wide(text);
            let _ = SetWindowTextW(child, PCWSTR(wide.as_ptr()));
        }
    }
}

fn set_enabled(hwnd: HWND, id: i32, enabled: bool) {
    super::framework::set_enabled(hwnd, id, enabled);
}

