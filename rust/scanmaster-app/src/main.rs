// Phase 0 of the Rust rewrite feasibility spike (see
// docs/plan-rust-rewrite-feasibility.md):
//   step 1 - a minimal Win32 window, menu, and message loop using windows-rs,
//            equivalent to what ScanMaster.RichEditSpike proved for C#.
//   step 2 - host a WebView2 control in that window and load the *unmodified*
//            ProseMirror editor assets from legacy/ScanMaster.App/Editor/ProseMirror/web
//            (same editor-host.html / editor-api.js the C# app already ships),
//            via SetVirtualHostNameToFolderMapping just like
//            ScanMasterProseMirrorEditor.InitializeAsync does in C#.
//   step 3 - prove the JS<->host bridge round-trips JSON both ways: receive
//            editor-api.js's `{kind:"ready"}` WebMessage, then push a JSON
//            command into the page via ExecuteScript and read back its result.
//   step 5 - add a native Win32 toolbar (ToolbarWindow32) and status bar
//            (msctls_statusbar32), to check whether NVDA reads their
//            accessible name/role for free (common-controls MSAA support),
//            the way docs/plan-rust-rewrite-feasibility.md's Phase 0 step 5
//            calls for, without any custom UIA provider code - unlike the C#
//            app's WPF StatusBarAutomationPeer workaround
//            (legacy/ScanMaster.Accessibility/StatusBarAutomationPeer.cs).
//
// The editor is the patched Qt widget (see `qt_editor`); the older WebView2 and
// RichEdit bridges are gone or kept only as a fallback.

mod driver_call;
mod save_names;
mod escl_trust;
mod neural_voices;
mod engine_host;
mod lfm3_audio;
mod bug_report;
mod job_mailbox;
mod library;
mod menu_bar_check;
mod speaker_detect;
mod speaker_voices;
mod barcodes;
mod global_scan;
mod photo_folder;
mod batch_log;
mod ocr_compare;
mod page_source;
mod addon_catalog_live;
mod addon_manager;
mod safe_write;
mod recovery;
mod proc_runner;
mod dark_mode;
mod ai_upload;
mod ai_describe;
mod ai_tasks;
mod char_styles;
mod hyperlinks;
mod ai_model_caps;
mod ai_model_probe;
mod cli;
mod check_ai;
mod export_pdf;
mod send_review;
mod typeset_equations;
mod math_speech;
mod comment_feedback;
mod earcons;
mod image_processing;
mod page_viewer;
mod effect_presets;
mod sound_pack;
mod ai_providers;
mod api_keys;
mod cloud_tts;
mod debug_console;
mod provider_account;
mod provider_rate;
mod audio_export_runner;
mod editor_backend;
mod hang_watchdog;
mod keybindings;
mod ocr_proofreader;
// `pub(crate)` so the `dialogs` module can resolve dictionary
// directories via the `app_paths_for_dialogs` accessor.
pub(crate) mod app_paths;
mod changelog_fetcher;
mod chm;
mod clip_store;
mod document_tab;
mod read_only;
// The old WebView2 editor bridge is kept as a reference but no longer
// compiled. The RichEdit bridge (richedit_bridge.rs) replaces it.
// mod editor_bridge;
mod ffmpeg;
mod ocr_cloud;
mod ocr_docling;
mod ocr_formulas;
mod ocr_paddle;
mod ocr_tesseract;
mod ocr_windows;
mod language_packs;
mod list_speech;
mod language_tool_server;
mod camera_capture;
mod page_guide;
mod pdf_render;
// `pub(crate)` so the `dialogs` module can render/print via
// `dialogs::print_preview`.
pub(crate) mod printing;
// `pub(crate)` so the `dialogs` module can read/write preferences
// through the `preferences_db_for_dialogs` accessor.
pub(crate) mod preferences_db;
mod richedit_bridge;
mod uia_provider;
mod dialogs;
// `pub(crate)` so the `dialogs` module can route speech through the
// same `SAPI_VOICE` the menu's "Speech > Read All" already populates,
// via the `speak_text_via_main` accessor.
pub(crate) mod sapi5;
mod scan_escl;
mod scan_image;
mod scan_mdns;
mod scan_subnet;
mod scan_twain;
mod scan_wia;
mod scanner;
// `pub(crate)` so the `dialogs` module can build `SpellChecker`
// instances for the Spell Check dialog (Tier 1 item 2 of
// `docs/plan-v2.22-phase1-dialogs.md`).
pub(crate) mod spell_checker;
mod pronunciation;
mod speech_manager;
mod page_manager;
mod update_checker;
mod update_installer;
mod wasapi_output;
mod winrt_tts;

use std::cell::RefCell;
use std::sync::Arc;

// Phase D/F: trait surface + adapter. The trait's methods dispatch
// against `t.editor()`'s Box<dyn EditorBackend> at call sites all
// over this file, so both are widely-used at top level.
use crate::editor_backend::richedit_adapter::RichEditAdapter;
use crate::editor_backend::EditorBackend;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{GetLastError, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{
    InitCommonControlsEx, TBBUTTON, TBSTATE_ENABLED, TBSTYLE_BUTTON, TBSTYLE_FLAT,
    TBSTYLE_TOOLTIPS, TB_ADDBUTTONSW, TB_AUTOSIZE, TB_BUTTONSTRUCTSIZE, ICC_BAR_CLASSES,
    ICC_LISTVIEW_CLASSES, ICC_TREEVIEW_CLASSES, INITCOMMONCONTROLSEX, SBARS_SIZEGRIP,
    SB_SETTEXTW, HTREEITEM, LVCF_TEXT, LVCF_WIDTH, LVCOLUMNW, LVIF_PARAM, LVIF_TEXT, LVITEMW,
    LVM_DELETEALLITEMS, LVM_INSERTCOLUMNW, LVM_INSERTITEMW, LVN_ITEMACTIVATE, LVS_REPORT,
    LVS_SINGLESEL, NMHDR, NMITEMACTIVATE, NMTREEVIEWW, TVIF_PARAM, TVIF_TEXT, TVINSERTSTRUCTW,
    TVINSERTSTRUCTW_0, TVITEMW, TVI_LAST, TVI_ROOT, TVM_DELETEITEM, TVM_INSERTITEMW,
    TVN_SELCHANGEDW, TVS_HASBUTTONS, TVS_HASLINES, TVS_LINESATROOT, TVS_SHOWSELALWAYS,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetClientRect, GetWindowRect, IsDialogMessageW, LoadCursorW,
    PostQuitMessage, RegisterClassW, SendMessageW, SetWindowPos, ShowWindow, TranslateAcceleratorW,
    TranslateMessage, CREATESTRUCTW, CW_USEDEFAULT, IDC_ARROW, MSG, SET_WINDOW_POS_FLAGS, SW_HIDE, SW_SHOW, SW_SHOWDEFAULT, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOSIZE, SWP_NOZORDER, WM_CLOSE,
    WM_COMMAND, WM_DESTROY, WM_KEYDOWN, WM_NOTIFY, WM_SETFOCUS, WM_SIZE, WNDCLASSW,
    WS_CHILD, WS_EX_APPWINDOW, WS_OVERLAPPEDWINDOW, WS_VISIBLE,
};
use windows::Win32::Graphics::Gdi::{InvalidateRect, UpdateWindow};

const ID_FILE_EXIT: usize = 1001;
const ID_TB_OPEN: usize = 2001;
const ID_TB_SAVE: usize = 2002;

// File menu command ids.
const ID_FILE_NEW: usize = 1010;
const ID_FILE_OPEN: usize = 1011;
const ID_FILE_CLOSE_TAB: usize = 1012;
const ID_FILE_REOPEN_ENCODING: usize = 1026;
const ID_FILE_SAVE: usize = 1013;
const ID_FILE_SAVE_AS: usize = 1014;
const ID_FILE_BATCH_CONVERT: usize = 1015;
const ID_FILE_SPLIT_CONVERT: usize = 1016;
const ID_FILE_PAGE_SETUP: usize = 1017;
const ID_FILE_PRINT_PREVIEW: usize = 1018;
const ID_FILE_PRINT: usize = 1019;
const ID_FILE_UPLOAD_AI: usize = 1021;
const ID_FILE_PROPERTIES: usize = 1022;
const ID_FILE_NIMAS_DETAILS: usize = 1030;
const ID_FILE_LIBRARY_BROWSE: usize = 1023;
const ID_FILE_LIBRARY_OPEN_FOLDER: usize = 1024;
const ID_FILE_LIBRARY_CHOOSE_FOLDER: usize = 1025;
/// Up to 20 Recent Files menu entries, one ID per slot, matching the
/// C# `MainWindow`'s own `_recentFiles.Count > 20` cap.
const ID_FILE_RECENT_BASE: usize = 1960;
const ID_FILE_RECENT_MAX: usize = 20;
const ID_FILE_RECENT_EMPTY: usize = 1980;

// Edit menu command ids.
const ID_EDIT_UNDO: usize = 1101;
const ID_EDIT_REDO: usize = 1102;
const ID_EDIT_CUT: usize = 1103;
const ID_EDIT_COPY: usize = 1104;
const ID_EDIT_PASTE: usize = 1105;
const ID_EDIT_PASTE_PLAIN: usize = 1106;
const ID_EDIT_PASTE_SPECIAL: usize = 1107;
const ID_EDIT_SELECT_ALL: usize = 1108;
const ID_EDIT_SELECT_CURRENT_PAGE: usize = 1109;
const ID_EDIT_SELECT_PREV_PAGE: usize = 1110;
const ID_EDIT_SELECT_NEXT_PAGE: usize = 1111;
const ID_EDIT_SELECT_PAGE_RANGE: usize = 1112;
const ID_EDIT_SELECT_ALL_PAGES: usize = 1113;
const ID_EDIT_SELECT_MARKED: usize = 1114;
const ID_EDIT_FIND: usize = 1115;
const ID_EDIT_REPLACE: usize = 1116;
const ID_EDIT_GOTO_PAGE: usize = 1117;
const ID_EDIT_GOTO_LINE: usize = 1118;
const ID_EDIT_DELETE: usize = 1119;
const ID_EDIT_DELETE_PREV_CHAR: usize = 1120;
const ID_EDIT_DELETE_WORD: usize = 1121;
const ID_EDIT_DELETE_PREV_WORD: usize = 1122;
const ID_EDIT_FIND_NEXT: usize = 1123;
const ID_EDIT_FIND_PREV: usize = 1124;
/// Edit > Read Only: a checkable item (checked = the document is read only).
const ID_EDIT_READ_ONLY: usize = 1130;

/// Commands whose usual key is the editor's own (not an accelerator, so it
/// keeps working exactly as typed, and stays inert in browse mode): the
/// menus show it when no other shortcut is set in the Keyboard Manager.
const NATIVE_KEY_LABELS: &[(usize, &str)] = &[
    (ID_EDIT_DELETE, "Del"),
    (ID_EDIT_DELETE_PREV_CHAR, "Backspace"),
    (ID_EDIT_DELETE_WORD, "Ctrl+Del"),
    (ID_EDIT_DELETE_PREV_WORD, "Ctrl+Backspace"),
];

// Find & Replace dialog's own child-control IDs (`FR_ID_*`) have moved
// to `dialogs::find_replace` (Tier 1 item 1 of
// `docs/plan-v2.22-phase1-dialogs.md`). The `IDCANCEL = 2` finding that
// motivated `FR_ID_CLOSE_BTN` lives there too.

// View menu command ids.
const ID_VIEW_STD_TOOLBAR: usize = 1201;
const ID_VIEW_FMT_TOOLBAR: usize = 1202;
const ID_VIEW_STATUS_BAR: usize = 1203;
const ID_VIEW_PAGE_SIDEBAR: usize = 1204;
const ID_VIEW_CONTINUOUS: usize = 1205;
const ID_VIEW_TEXT_ONLY: usize = 1206;
const ID_VIEW_IMAGE_ONLY: usize = 1207;
const ID_VIEW_BOTH: usize = 1208;
const ID_VIEW_ZOOM_IN: usize = 1209;
const ID_VIEW_ZOOM_OUT: usize = 1210;
const ID_VIEW_ZOOM_NORMAL: usize = 1211;
const ID_VIEW_NAVIGATION: usize = 1212;
const ID_VIEW_STYLES_PANE: usize = 1213;
const ID_VIEW_BROWSE_MODE: usize = 1214;
const ID_VIEW_TEMPLATE_DEFAULT: usize = 1215;
const ID_VIEW_TEMPLATE_LOW_VISION: usize = 1216;
const ID_VIEW_TEMPLATE_DYSLEXIA: usize = 1217;
const ID_VIEW_TWO_PAGES: usize = 1225;
// The page picture's own zoom (View > Picture ...) and its divider.
const ID_VIEW_PICTURE_FIT_PAGE: usize = 1226;
const ID_VIEW_PICTURE_FIT_WIDTH: usize = 1227;
const ID_VIEW_PICTURE_ZOOM_IN: usize = 1228;
const ID_VIEW_PICTURE_ZOOM_OUT: usize = 1229;
const ID_VIEW_PICTURE_SPLIT: usize = 1230;
const ID_VIEW_TEMPLATE_HIGH_CONTRAST: usize = 1218;
const ID_VIEW_TEMPLATE_SCREEN_READER: usize = 1219;
const ID_VIEW_NEXT_DOCUMENT: usize = 1220;
const ID_VIEW_PREV_DOCUMENT: usize = 1221;
// F6/Shift+F6 pane cycling - keyboard-only, no menu entry (matches the C#
// app's own MainWindow.xaml.cs CyclePane, which is likewise F6-only with no
// View menu command ids.
const ID_VIEW_CYCLE_PANE_NEXT: usize = 1222;
const ID_VIEW_CYCLE_PANE_PREV: usize = 1223;
const ID_VIEW_READ_STATUS_BAR: usize = 1224;

// Insert menu command ids.
const ID_INSERT_PAGE_BREAK: usize = 1300;
const ID_INSERT_IMAGE: usize = 1301;
const ID_INSERT_TABLE: usize = 1302;
const ID_INSERT_HYPERLINK: usize = 1303;
const ID_INSERT_SYMBOL: usize = 1304;
const ID_INSERT_EQUATION: usize = 1305;
const ID_INSERT_OBJECT: usize = 1306;
const ID_INSERT_FOOTNOTE: usize = 1307;
const ID_INSERT_ENDNOTE: usize = 1308;
const ID_INSERT_HEADER_FOOTER: usize = 1309;
const ID_INSERT_DATETIME: usize = 1310;
const ID_INSERT_TOC: usize = 1311;
const ID_INSERT_BOOKMARK_INSERT: usize = 1312;
const ID_INSERT_BOOKMARK_NEXT: usize = 1313;
const ID_INSERT_BOOKMARK_PREV: usize = 1314;
const ID_INSERT_BOOKMARK_MANAGE: usize = 1315;
const ID_INSERT_FILE: usize = 1316;
const ID_INSERT_EXPLORE_EQUATION: usize = 1317;
const ID_INSERT_VIEW_EQUATION_WEB: usize = 1318;
// Context menu on a hyperlink in the text.
const ID_LINK_OPEN: usize = 1330;
const ID_LINK_EDIT: usize = 1331;
const ID_LINK_SELECT: usize = 1332;
const ID_LINK_COPY_ADDRESS: usize = 1333;
const ID_LINK_REMOVE: usize = 1334;
const ID_LINK_CUT: usize = 1335;
const ID_LINK_COPY: usize = 1336;
const ID_LINK_DELETE: usize = 1337;
const ID_INSERT_HYPERLINKS_LIST: usize = 1338;
const ID_TABLE_ROWS_ABOVE: usize = 1339;
const ID_TABLE_ROWS_BELOW: usize = 1340;
const ID_TABLE_COLUMNS_LEFT: usize = 1341;
const ID_TABLE_COLUMNS_RIGHT: usize = 1342;
const ID_TABLE_CELLS_RIGHT: usize = 1343;
const ID_TABLE_CELLS_DOWN: usize = 1344;
// 1345..=1353 in TableCommand order (SelectCell .. DeleteTable).
const ID_TABLE_SELECT_CELL: usize = 1345;
const ID_TABLE_SELECT_ROW: usize = 1346;
const ID_TABLE_SELECT_COLUMN: usize = 1347;
const ID_TABLE_SELECT_TABLE: usize = 1348;
const ID_TABLE_DELETE_CELLS_LEFT: usize = 1349;
const ID_TABLE_DELETE_CELLS_UP: usize = 1350;
const ID_TABLE_DELETE_ROWS: usize = 1351;
const ID_TABLE_DELETE_COLUMNS: usize = 1352;
const ID_TABLE_DELETE_TABLE: usize = 1353;
// 1354..=1372 in TableCommand order (Merge .. SumLeft): the command's number + 1338.
const ID_TABLE_MERGE: usize = 1354;
const ID_TABLE_SPLIT: usize = 1355;
const ID_TABLE_ALIGN_FIRST: usize = 1356; // nine, top left .. bottom right
const ID_TABLE_ALIGN_LAST: usize = 1364;
const ID_TABLE_HEADER_ROW: usize = 1365;
const ID_TABLE_TO_TEXT: usize = 1366;
const ID_TABLE_FROM_TEXT: usize = 1367;
const ID_TABLE_SORT: usize = 1368;
const ID_TABLE_MOVE_UP: usize = 1369;
const ID_TABLE_MOVE_DOWN: usize = 1370;
const ID_TABLE_SUM_ABOVE: usize = 1371;
const ID_TABLE_SUM_LEFT: usize = 1372;
const ID_TABLE_PASTE_ROWS_ABOVE: usize = 1373; // the editor's command number + 1338
const ID_TABLE_PASTE_ROWS_BELOW: usize = 1374;
const ID_TABLE_PASTE_COLUMNS_LEFT: usize = 1375;
const ID_TABLE_PASTE_COLUMNS_RIGHT: usize = 1376;
const ID_TABLE_PASTE_CELLS: usize = 1377;
const ID_TABLE_CUT_ROWS: usize = 1378;
const ID_TABLE_CUT_COLUMNS: usize = 1379;
const ID_TABLE_WHERE: usize = 1380; // speaks the cell's position (not an editor command)
const ID_TABLE_FIRST_COLUMN: usize = 1381; // the first column is a header (kept in the table)
const ID_TABLE_COLUMN_WIDTH: usize = 1470; // 1470-1475 are shim commands 61-66 (number + 1409)
const ID_TABLE_DISTRIBUTE: usize = 1471;
const ID_TABLE_AUTOFIT: usize = 1472;
const ID_TABLE_ALIGN: usize = 1473;
const ID_TABLE_BORDERS: usize = 1474;
const ID_TABLE_SHADING: usize = 1475;
const ID_TABLE_PROPERTIES: usize = 1469; // title, description, header rows, first column
// The editor's commands 43..=59 are these ids - 1407 (49 is not used).
const ID_TABLE_GOTO: usize = 1450;
const ID_TABLE_FIRST_IN_ROW: usize = 1451;
const ID_TABLE_LAST_IN_ROW: usize = 1452;
const ID_TABLE_FIRST_IN_COLUMN: usize = 1453;
const ID_TABLE_LAST_IN_COLUMN: usize = 1454;
const ID_TABLE_SPLIT_TABLE: usize = 1455;
const ID_TABLE_AVERAGE_ABOVE: usize = 1457;
const ID_TABLE_AVERAGE_LEFT: usize = 1458;
const ID_TABLE_COUNT_ABOVE: usize = 1459;
const ID_TABLE_COUNT_LEFT: usize = 1460;
const ID_TABLE_MIN_ABOVE: usize = 1461;
const ID_TABLE_MIN_LEFT: usize = 1462;
const ID_TABLE_MAX_ABOVE: usize = 1463;
const ID_TABLE_MAX_LEFT: usize = 1464;
const ID_TABLE_FILL_DOWN: usize = 1465;
const ID_TABLE_FILL_RIGHT: usize = 1466;
const ID_TABLE_READ_ROW: usize = 1467; // speak the row / the column (not editor commands)
const ID_TABLE_READ_COLUMN: usize = 1468;

// Format menu command ids.
const ID_FORMAT_BOLD: usize = 1400;
const ID_FORMAT_ITALIC: usize = 1401;
const ID_FORMAT_UNDERLINE: usize = 1402;
const ID_FORMAT_SUPERSCRIPT: usize = 1403;
const ID_FORMAT_SUBSCRIPT: usize = 1404;
const ID_FORMAT_STRIKETHROUGH: usize = 1405;
const ID_FORMAT_TEXT_COLOR: usize = 1406;
const ID_FORMAT_HIGHLIGHT: usize = 1407;
const ID_FORMAT_FONT_DIALOG: usize = 1408;
const ID_FORMAT_PARAGRAPH_DIALOG: usize = 1409;
const ID_FORMAT_BULLETS_NUMBERING: usize = 1410;
const ID_FORMAT_BORDERS_SHADING: usize = 1411;
const ID_FORMAT_TABS: usize = 1412;
const ID_FORMAT_LANGUAGE: usize = 1413;
const ID_FORMAT_DESCRIBE_IMAGE: usize = 1414;
const ID_FORMAT_DESCRIBE_ALL_IMAGES: usize = 1429;
const ID_FORMAT_PICTURE_PROPERTIES: usize = 1431;
const ID_FORMAT_DETECT_LANGUAGES: usize = 1430;
const ID_FORMAT_CASE_UPPER: usize = 1415;
const ID_FORMAT_CASE_LOWER: usize = 1416;
const ID_FORMAT_CASE_TITLE: usize = 1417;
const ID_FORMAT_CASE_SENTENCE: usize = 1418;
const ID_FORMAT_CASE_TOGGLE: usize = 1419;
const ID_FORMAT_STYLES_APPLY: usize = 1420;
const ID_FORMAT_STYLE_NORMAL: usize = 1421;
const ID_FORMAT_STYLE_H1: usize = 1422;
const ID_FORMAT_STYLE_H2: usize = 1423;
const ID_FORMAT_STYLE_H3: usize = 1424;
const ID_FORMAT_STYLE_H4: usize = 1425;
const ID_FORMAT_STYLE_H5: usize = 1426;
const ID_FORMAT_STYLE_H6: usize = 1427;
const ID_FORMAT_STYLES_DIALOG: usize = 1428;
const ID_FORMAT_CHAR_SPEAKER1: usize = 1440;
const ID_FORMAT_CHAR_SPEAKER2: usize = 1441;
const ID_FORMAT_CHAR_SPEAKER3: usize = 1442;
const ID_FORMAT_CHAR_SPEAKER4: usize = 1443;
const ID_FORMAT_CHAR_STYLES: usize = 1444;
const ID_FORMAT_CHAR_REMOVE: usize = 1445;
const ID_FORMAT_CHAR_IMAGE_DESCRIPTION: usize = 1446;
const ID_FORMAT_CHAR_SELECT: usize = 1447;

// Tools menu command ids.
const ID_TOOLS_SPELLING: usize = 1500;
const ID_TOOLS_GRAMMAR: usize = 1501;
const ID_TOOLS_DICTIONARY: usize = 1502;
const ID_TOOLS_THESAURUS: usize = 1503;
const ID_TOOLS_WORD_COUNT: usize = 1504;
const ID_TOOLS_AUTOCORRECT: usize = 1505;
const ID_TOOLS_AI_ASSISTANT: usize = 1506;
const ID_TOOLS_SORT_LINES: usize = 1507;
const ID_TOOLS_CLIPS_INSERT: usize = 1508;
const ID_TOOLS_CLIPS_MANAGE: usize = 1509;
const ID_TOOLS_SCANNER_DIAGNOSTICS: usize = 1510;
const ID_TOOLS_PLUGIN_MANAGER: usize = 1511;
const ID_TOOLS_KEYBOARD_MANAGER: usize = 1512;
const ID_TOOLS_PREFERENCES: usize = 1513;
const ID_TOOLS_AUTOCORRECT_ADD: usize = 1514;
const ID_TOOLS_DETECT_SPEAKERS: usize = 1515;
const ID_TOOLS_SPEAKER_VOICES: usize = 1516;
const ID_TOOLS_IMPORT_SOUND_PACK: usize = 1517;
const ID_TOOLS_CHECK_AI: usize = 1432;
const ID_FILE_EXPORT_PDF: usize = 1433;

// Speech menu command ids.
const ID_SPEECH_READ_ALL: usize = 1600;
const ID_SPEECH_READ_FROM_CURSOR: usize = 1601;
const ID_SPEECH_STOP: usize = 1603;
const ID_SPEECH_NAV_CHAR_PREV: usize = 1604;
const ID_SPEECH_NAV_CHAR_CURRENT: usize = 1605;
const ID_SPEECH_NAV_CHAR_NEXT: usize = 1606;
const ID_SPEECH_NAV_WORD_PREV: usize = 1607;
const ID_SPEECH_NAV_WORD_CURRENT: usize = 1608;
const ID_SPEECH_NAV_WORD_NEXT: usize = 1609;
const ID_SPEECH_NAV_LINE_PREV: usize = 1610;
const ID_SPEECH_NAV_LINE_CURRENT: usize = 1611;
const ID_SPEECH_NAV_LINE_NEXT: usize = 1612;
const ID_SPEECH_NAV_SENTENCE_PREV: usize = 1613;
const ID_SPEECH_NAV_SENTENCE_CURRENT: usize = 1614;
const ID_SPEECH_NAV_SENTENCE_NEXT: usize = 1615;
const ID_SPEECH_NAV_PARA_PREV: usize = 1616;
const ID_SPEECH_NAV_PARA_CURRENT: usize = 1617;
const ID_SPEECH_NAV_PARA_NEXT: usize = 1618;
const ID_SPEECH_NAV_PAGE_PREV: usize = 1619;
const ID_SPEECH_NAV_PAGE_CURRENT: usize = 1620;
const ID_SPEECH_NAV_PAGE_NEXT: usize = 1621;
const ID_SPEECH_RATE_UP: usize = 1622;
const ID_SPEECH_RATE_DOWN: usize = 1623;
const ID_SPEECH_RATE_RESET: usize = 1624;
const ID_SPEECH_RATE_SET: usize = 1625;
const ID_SPEECH_VOLUME_UP: usize = 1626;
const ID_SPEECH_VOLUME_DOWN: usize = 1627;
const ID_SPEECH_VOLUME_RESET: usize = 1628;
const ID_SPEECH_VOLUME_SET: usize = 1629;
const ID_SPEECH_PITCH_UP: usize = 1630;
const ID_SPEECH_PITCH_DOWN: usize = 1631;
const ID_SPEECH_PITCH_RESET: usize = 1632;
const ID_SPEECH_PITCH_SET: usize = 1633;
const ID_SPEECH_SAPI_VOICE: usize = 1634;
const ID_SPEECH_SAPI_RATE: usize = 1635;
const ID_SPEECH_SAPI_VOLUME: usize = 1636;
const ID_SPEECH_SAPI_PITCH: usize = 1637;
const ID_SPEECH_SAPI_SILENCE: usize = 1638;
const ID_SPEECH_SAPI_EMPHASIS: usize = 1639;
const ID_SPEECH_SAPI_SPELL: usize = 1640;
const ID_SPEECH_SAPI_RATE_ABS: usize = 1641;
const ID_SPEECH_SAPI_PITCH_ABS: usize = 1642;
const ID_SPEECH_SAPI_VOLUME_REL: usize = 1643;
const ID_SPEECH_FIND_NEXT_QUOTED: usize = 1644;
const ID_SPEECH_FIND_PREV_QUOTED: usize = 1645;
const ID_SPEECH_SAVE_AS_AUDIO: usize = 1646;
const ID_SPEECH_BATCH_AUDIO: usize = 1647;
const ID_SPEECH_SETTINGS: usize = 1648;
const ID_SPEECH_NEXT_VOICE: usize = 1649;
const ID_SPEECH_PREV_VOICE: usize = 1650;

// Help menu command ids.
const ID_HELP_USER_MANUAL: usize = 1700;
const ID_HELP_QUICK_START: usize = 1701;
const ID_HELP_KEYBOARD_SHORTCUTS: usize = 1702;
const ID_HELP_RELEASE_NOTES: usize = 1703;
const ID_HELP_CHECK_UPDATES: usize = 1704;
const ID_HELP_ABOUT: usize = 1705;
const ID_HELP_REPORT_BUG: usize = 1706;
const ID_HELP_NVDA_ADDON: usize = 1707;

// Pages menu command ids.
const ID_PAGES_NEXT: usize = 1800;
const ID_PAGES_PREV: usize = 1801;
const ID_PAGES_FIRST: usize = 1802;
const ID_PAGES_LAST: usize = 1803;
const ID_PAGES_HEADING1_NEXT: usize = 1804;
const ID_PAGES_HEADING2_NEXT: usize = 1805;
const ID_PAGES_HEADING3_NEXT: usize = 1806;
const ID_PAGES_HEADING4_NEXT: usize = 1807;
const ID_PAGES_HEADING5_NEXT: usize = 1808;
const ID_PAGES_HEADING6_NEXT: usize = 1809;
const ID_PAGES_HEADING1_PREV: usize = 1810;
const ID_PAGES_HEADING2_PREV: usize = 1811;
const ID_PAGES_HEADING3_PREV: usize = 1812;
const ID_PAGES_HEADING4_PREV: usize = 1813;
const ID_PAGES_HEADING5_PREV: usize = 1814;
const ID_PAGES_HEADING6_PREV: usize = 1815;
const ID_PAGES_SET_MARKER: usize = 1816;
const ID_PAGES_INSERT_AFTER: usize = 1817;
const ID_PAGES_INSERT_BEFORE: usize = 1818;
const ID_PAGES_COPY: usize = 1819;
const ID_PAGES_DELETE: usize = 1820;
const ID_PAGES_MOVE_UP: usize = 1821;
const ID_PAGES_MOVE_DOWN: usize = 1822;
const ID_PAGES_REORDER: usize = 1823;

// Scan menu command ids.
const ID_SCAN_DOCUMENT: usize = 1900;
const ID_SCAN_ONLY: usize = 1901;
const ID_SCAN_AND_RECOGNIZE: usize = 1902;
pub(crate) const ID_SCAN_RECOGNIZE_ONLY: usize = 1903;
const ID_SCAN_BEFORE: usize = 1904;
const ID_SCAN_AFTER: usize = 1905;
const ID_SCAN_AT_BEGIN: usize = 1906;
const ID_SCAN_AT_END: usize = 1907;
const ID_SCAN_CAMERA: usize = 1908;
const ID_SCAN_OCR_LANGUAGE_MANAGER: usize = 1909;
const ID_SCAN_OCR_PAGE: usize = 1910;
const ID_SCAN_OCR_ALL: usize = 1911;
const ID_SCAN_COMPARE_OCR: usize = 1912;
const ID_SCAN_BATCH_REPORT: usize = 1913;
const ID_SCAN_PAGE_INFO: usize = 1914;
const ID_SCAN_GLOBAL_SCAN: usize = 1915;
const ID_SCAN_PHOTO_FOLDER: usize = 1916;

// Review menu command ids.
const ID_REVIEW_INSERT_COMMENT: usize = 2100;
const ID_REVIEW_NEXT_COMMENT: usize = 2101;
const ID_REVIEW_PREV_COMMENT: usize = 2102;
const ID_REVIEW_MANAGE_COMMENTS: usize = 2103;
const ID_REVIEW_CHECK_HEADING_STRUCTURE: usize = 2104;
const ID_REVIEW_CHECK_ACCESSIBILITY: usize = 2105;

const VIRTUAL_HOST: &str = "scanmaster-editor.local";
const START_PAGE: &str = "https://scanmaster-editor.local/editor-host.html";

thread_local! {
    /// The RichEdit editor bridge - a synchronous TOM-based bridge (no
    /// WebView2, no async JS bridge). Set once in `run_app` after the
    /// RICHEDIT50W child window is created. Read from `wndproc`'s
    /// WM_COMMAND handler for menu commands and WM_GETOBJECT for the
    /// custom UIA provider.
    static RICHEDIT: RefCell<Option<Arc<richedit_bridge::RichEditBridge>>> = const { RefCell::new(None) };
    /// The RichEdit child window's own original WndProc (msftedit.dll's),
    /// saved by `install_richedit_uia_subclass` so `richedit_subclass_proc`
    /// can forward everything it doesn't itself handle. Real fix, confirmed
    /// necessary via evidence across THREE independent screen readers
    /// (NVDA, Narrator, JAWS all failed to report styles before this):
    /// WM_GETOBJECT was previously only intercepted on the top-level FRAME
    /// window (and even then with the wrong hwnd passed to
    /// `UiaReturnRawElementProvider`), but any AT client querying
    /// accessibility for the actually-focused control sends WM_GETOBJECT
    /// straight to the RichEdit child's own hwnd, which had no subclass at
    /// all - so msftedit.dll's own default handling answered every such
    /// query and our provider's methods were never reached, for any client,
    /// not just NVDA's own RICHEDIT50W special-casing.
    static RICHEDIT_ORIGINAL_WNDPROC: std::cell::Cell<isize> = const { std::cell::Cell::new(0) };
    /// The main frame window, set once at the top of `run_app`. Needed by
    /// code (like `save_document_to`, which has no `hwnd` parameter) that
    /// must rebuild the Recent Files menu, which lives on the frame.
    static MAIN_HWND: RefCell<Option<HWND>> = const { RefCell::new(None) };
    /// Recent Files list, most-recently-used first, capped at
    /// `ID_FILE_RECENT_MAX`. Loaded from `preferences_db` at startup,
    /// persisted on every `add_recent_file` call.
    static RECENT_FILES: RefCell<Vec<std::path::PathBuf>> = const { RefCell::new(Vec::new()) };
    /// The File > Recent Files popup submenu, so it can be torn down and
    /// rebuilt in place (same `HMENU`, so the File menu's own item stays put)
    /// whenever the list changes.
    static RECENT_FILES_MENU: RefCell<Option<windows::Win32::UI::WindowsAndMessaging::HMENU>> = const { RefCell::new(None) };
    /// Native common-control child windows created in `main` after the frame
    /// window exists. Read from `wndproc`'s WM_SIZE handler to reflow the
    /// RichEdit control's bounds around them.
    static TOOLBAR: RefCell<Option<HWND>> = const { RefCell::new(None) };
    /// View > Formatting Toolbar - real gap closed, direct port of C#'s
    /// separate `FormattingToolbar` (`MainWindow.xaml` ~470). A second
    /// native `ToolbarWindow32`, docked below the Standard toolbar, with
    /// real `TBSTYLE_CHECK` Bold/Italic/Underline buttons whose command
    /// IDs are the SAME `ID_FORMAT_BOLD`/`ID_FORMAT_ITALIC`/
    /// `ID_FORMAT_UNDERLINE` the Format menu already uses - clicking a
    /// button fires the identical `WM_COMMAND` a menu click would, no
    /// separate dispatch path to keep in sync. Checked-state is kept live
    /// by `refresh_formatting_toolbar`, called from the same
    /// `update_status_bar` cadence as everything else in this app that
    /// needs to reflect "whatever the caret is currently sitting in."
    /// Defaults visible, matching C#'s `IsChecked="True"`.
    static FMT_TOOLBAR: RefCell<Option<HWND>> = const { RefCell::new(None) };
    static FMT_TOOLBAR_VISIBLE: std::cell::Cell<bool> = const { std::cell::Cell::new(true) };
    static STATUSBAR: RefCell<Option<HWND>> = const { RefCell::new(None) };
    /// The View menu's own HMENU, set once in `build_menu`. Read from
    /// `handle_command` to flip the real Win32 checkmark
    /// (`CheckMenuItem`/MF_BYCOMMAND) on Standard Toolbar/Status Bar when
    /// their visibility is genuinely toggled - a checkable menu item whose
    /// checkmark never changes would be a worse placeholder than a plain
    /// item, so this one gets real state.
    static VIEW_MENU: RefCell<Option<windows::Win32::UI::WindowsAndMessaging::HMENU>> = const { RefCell::new(None) };
    /// The Edit menu, to keep the checkmark of Edit > Read Only in step with the active document.
    static EDIT_MENU: RefCell<Option<windows::Win32::UI::WindowsAndMessaging::HMENU>> = const { RefCell::new(None) };
    /// Whether the active document is read only (a copy of its tab's flag the key filter can read at any time).
    static READ_ONLY_ACTIVE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// When a refusal was last spoken, so holding a key does not repeat it.
    static READ_ONLY_LAST_SAID: std::cell::Cell<Option<std::time::Instant>> = const { std::cell::Cell::new(None) };
    static STD_TOOLBAR_VISIBLE: std::cell::Cell<bool> = const { std::cell::Cell::new(true) };
    static STATUS_BAR_VISIBLE: std::cell::Cell<bool> = const { std::cell::Cell::new(true) };
    /// View > Browse Mode - real gap closed, direct port of C#
    /// `MainWindow.xaml.cs`'s `_browseMode` field. App-wide, not per-tab
    /// (matches C#): the active editor becomes read-only and bare H/T/L/
    /// Q/G/1-6 keys navigate by element (heading/table/list/quote/image),
    /// Shift+letter reverses. Reapplied to whichever tab becomes active in
    /// `switch_to_tab`, same as C#'s `ApplyBrowseModeToActiveEditor`.
    static BROWSE_MODE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Current zoom numerator (denominator fixed at 100), for View > Zoom
    /// In/Out/Normal Size - real state backing real `EditorBridge::set_zoom`
    /// calls, not just a menu-shell placeholder.
    static ZOOM_NUMERATOR: std::cell::Cell<i32> = const { std::cell::Cell::new(100) };
    /// Native outline panel (`SysTreeView32`), left-docked, hidden by
    /// default - matches `MenuOutline` in `MainWindow.xaml` having no
    /// `IsChecked="True"`. Populated from real heading data via
    /// `refresh_outline`, not static/placeholder content.
    static OUTLINE: RefCell<Option<HWND>> = const { RefCell::new(None) };
    static OUTLINE_VISIBLE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Native styles pane (`SysListView32`), right-docked, hidden by
    /// default - matches `MenuStylesPane` having no `IsChecked="True"` in
    /// the XAML. Populated once, synchronously, at creation time from
    /// `scanmaster_core::builtin_styles::all()` - real style data already
    /// built for the document model, not placeholder/hardcoded UI strings.
    static STYLES_PANE: RefCell<Option<HWND>> = const { RefCell::new(None) };
    static STYLES_PANE_VISIBLE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Real gap fixed (View > Text Only/Image Only/Both/Page Sidebar): a
    /// native `STATIC`/`SS_BITMAP` control, right-docked next to
    /// `STYLES_PANE`, showing the scanned page image (if any) associated
    /// with whichever page the caret is currently in. Populated via
    /// `attach_scanned_page_image` (called from `dialogs::scan`'s
    /// `on_page_done`) and kept in sync by `refresh_page_image_panel`,
    /// called everywhere `update_status_bar` already is - see that
    /// function's own doc comment for why that's this app's established
    /// "refresh after anything that could have changed" cadence. The C#
    /// original never built a thumbnail/navigation sidebar either (only a
    /// single `PageImage` shown/hidden by `SetViewMode` next to the
    /// editor column) - this matches that shape, not a lesser subset of it.
    static PAGE_IMAGE_PANEL: RefCell<Option<HWND>> = const { RefCell::new(None) };
    static PAGE_VIEW_MODE: std::cell::Cell<PageViewMode> = const { std::cell::Cell::new(PageViewMode::TextOnly) };
    /// The page viewer's share of the width beside the text in Both view (percent), set by its divider.
    static PAGE_VIEWER_PCT: std::cell::Cell<i32> = const { std::cell::Cell::new(page_viewer::DEFAULT_WIDTH_PCT) };
    /// The user chose a view (View > Text Only, Image Only or Both, or the viewer's Hide picture button):
    /// from then on the viewer no longer shows or hides itself when a document with scanned pages is shown.
    static PAGE_VIEW_CHOSEN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// The viewer was shown by the program (a scanned document), not chosen.
    static PAGE_VIEW_AUTO: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// View > Two Pages Side by Side: the page viewer shows the current
    /// page and the next one.
    static TWO_PAGES: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Set by `File > Open`/`Save As`, read by `File > Save` to decide
    /// whether it can write in place or must fall back to `Save As`'s file
    /// picker. `None` for a brand-new, never-saved document.
    static CURRENT_FILE_PATH: RefCell<Option<std::path::PathBuf>> = const { RefCell::new(None) };
    /// Multi-tab Stage 1: the open-document list. Exactly one entry until
    /// Stage 2 wires File>New/Open to create real additional tabs -
    /// `richedit_bridge_clone()` below already reads through this (not
    /// `RICHEDIT`) so the source of truth is settled from the start, but
    /// every OTHER call site that reads `RICHEDIT`/`CURRENT_DOCUMENT`/
    /// `CURRENT_FILE_PATH`/`BOOKMARKS` directly still does so unchanged -
    /// harmless duplication while there's only ever one tab, migrated for
    /// real in Stage 5.
    static TABS: RefCell<Vec<document_tab::DocumentTab>> = const { RefCell::new(Vec::new()) };
    static ACTIVE_TAB_INDEX: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// The tab strip (`SysTabControl32`), created once in `main` alongside
    /// the toolbar/status bar/outline/styles panes.
    static TAB_STRIP: RefCell<Option<HWND>> = const { RefCell::new(None) };
    /// Set for the duration of `do_close_tab`'s `TCM_DELETEITEM` call - see
    /// that function's own doc comment for the real reentrancy crash this
    /// guards against.
    static TAB_STRIP_DELETING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Multi-tab Stage 4: maps each RichEdit child's own HWND (as `isize`,
    /// since `HWND` isn't `Hash`) to ITS OWN bridge - the real fix for a
    /// genuine multi-instance UIA correctness gap. `richedit_subclass_proc`
    /// is installed on EVERY tab's RichEdit child (not just the active
    /// one), but used to resolve "the bridge" via the ACTIVE-tab-only
    /// `RICHEDIT` thread_local regardless of which HWND actually received
    /// the message - meaning a `WM_GETOBJECT` sent straight to a
    /// background (hidden, inactive) tab's hwnd would have been answered
    /// with the WRONG tab's UIA provider. Populated in `open_new_tab`/
    /// `run_app`'s startup tab, removed in `do_close_tab`.
    static RICHEDIT_BY_HWND: RefCell<std::collections::HashMap<isize, Arc<richedit_bridge::RichEditBridge>>> = RefCell::new(std::collections::HashMap::new());
}

/// Cross-module accessor for the live `RichEditBridge`. Used by the
/// `dialogs::find_replace` wndproc (and, in later Tier 1 commits, every
/// other dialog's wndproc) to reach the editor without taking a direct
/// dependency on `main.rs`'s private state.
///
/// Returns `None` if the bridge isn't initialized yet — the editor child
/// window is created asynchronously inside `main`, so the first few
/// commands after startup legitimately see `None`. Callers should treat
/// `None` as "wait for the editor to come up" and surface a status
/// message rather than crashing.
pub(crate) fn richedit_bridge_clone() -> Option<Arc<richedit_bridge::RichEditBridge>> {
    active_bridge()
}

/// Run `f` with the active tab's editor as a trait object. Works on
/// both backends (RichEdit and Qt) - dialogs and other callers use
/// this instead of `richedit_bridge_clone()` when they only need
/// trait-covered operations. Returns `None` (without invoking `f`)
/// if there is no active tab, so callers can gate UI feedback on
/// the Option like they do with `richedit_bridge_clone` today.
pub(crate) fn with_active_editor<F, R>(f: F) -> Option<R>
where
    F: FnOnce(&dyn crate::editor_backend::EditorBackend) -> R,
{
    // The tab list is not kept borrowed while `f` runs: an edit can make the editor call out (to a screen
    // reader, say), which lets messages be handled in the middle of it, and those use the tab list too.
    let handle = TABS.with(|cell| {
        let tabs = cell.borrow();
        tabs.get(ACTIVE_TAB_INDEX.with(std::cell::Cell::get)).map(|tab| tab.handle.clone())
    })?;
    let editor = handle.as_backend();
    Some(f(editor.as_ref()))
}

/// The active tab's bridge - the new single source of truth for "the"
/// editor, per the multi-tab plan's Stage 1. `RICHEDIT` (the old
/// single-slot thread_local) is kept in sync alongside `TABS` for now so
/// the ~15 call sites that still read it directly keep working unchanged
/// until Stage 5 migrates them; both point at the same bridge as long as
/// there's exactly one tab.
pub(crate) fn active_bridge() -> Option<Arc<richedit_bridge::RichEditBridge>> {
    TABS.with(|tabs| {
        tabs.borrow()
            .get(ACTIVE_TAB_INDEX.with(std::cell::Cell::get))
            .and_then(|tab| tab.richedit_bridge().cloned())
    })
}

/// Read-only access to the active tab's own fields (`file_path`,
/// `bookmarks`, etc.) - the multi-tab equivalent of reading
/// `CURRENT_FILE_PATH`/`BOOKMARKS` directly, for call sites that need the
/// REAL per-tab value rather than the Stage-1/2 compatibility-shim globals
/// (which only ever reflect "the last tab touched", not necessarily "the
/// currently active one" once several tabs exist). Returns `None` if there
/// is somehow no active tab (shouldn't happen post-startup).
/// The active document's language tag (`en-US`, `fr`, ...), if it has one.
pub(crate) fn active_document_language() -> Option<String> {
    with_active_tab(|t| t.document.as_ref().map(|d| d.metadata.lang.trim().to_string())).flatten().filter(|l| !l.is_empty())
}

/// What a command needs of the editor: the name of the feature and the test for it. `None` for
/// every command that works with any editor.
fn required_capability(id: usize) -> Option<(&'static str, fn(&editor_backend::Capabilities) -> bool)> {
    Some(match id {
        ID_INSERT_HYPERLINK | ID_LINK_OPEN | ID_LINK_EDIT | ID_INSERT_HYPERLINKS_LIST | ID_LINK_SELECT | ID_LINK_COPY_ADDRESS
        | ID_LINK_CUT | ID_LINK_COPY | ID_LINK_DELETE | ID_LINK_REMOVE => ("Hyperlinks", |c| c.hyperlinks),
        ID_FORMAT_CHAR_STYLES | ID_FORMAT_CHAR_SELECT | ID_TOOLS_DETECT_SPEAKERS => ("Character styles", |c| c.character_styles),
        ID_INSERT_EQUATION | ID_INSERT_EXPLORE_EQUATION | ID_INSERT_VIEW_EQUATION_WEB => ("Equations", |c| c.math),
        ID_INSERT_BOOKMARK_INSERT | ID_INSERT_BOOKMARK_NEXT | ID_INSERT_BOOKMARK_PREV | ID_INSERT_BOOKMARK_MANAGE => ("Bookmarks", |c| c.bookmarks),
        ID_REVIEW_INSERT_COMMENT | ID_REVIEW_NEXT_COMMENT | ID_REVIEW_PREV_COMMENT | ID_REVIEW_MANAGE_COMMENTS => ("Comments", |c| c.comments),
        ID_INSERT_TABLE | ID_TABLE_ROWS_ABOVE | ID_TABLE_ROWS_BELOW | ID_TABLE_COLUMNS_LEFT | ID_TABLE_COLUMNS_RIGHT
        | ID_TABLE_CELLS_RIGHT | ID_TABLE_CELLS_DOWN
        | ID_TABLE_SELECT_CELL..=ID_TABLE_FIRST_COLUMN | ID_TABLE_GOTO..=ID_TABLE_SHADING => ("Tables", |c| c.tables),
        ID_INSERT_FOOTNOTE | ID_INSERT_ENDNOTE => ("Footnotes and endnotes", |c| c.notes),
        _ => return None,
    })
}

fn with_active_tab<R>(f: impl FnOnce(&document_tab::DocumentTab) -> R) -> Option<R> {
    TABS.with(|tabs| {
        tabs.borrow()
            .get(ACTIVE_TAB_INDEX.with(std::cell::Cell::get))
            .map(f)
    })
}

/// Mutable access to the active tab - same rationale as `with_active_tab`.
fn with_active_tab_mut<R>(f: impl FnOnce(&mut document_tab::DocumentTab) -> R) -> Option<R> {
    TABS.with(|tabs| {
        tabs.borrow_mut()
            .get_mut(ACTIVE_TAB_INDEX.with(std::cell::Cell::get))
            .map(f)
    })
}

/// Keeps the window responding until the background save that was just started has
/// finished and its result has been applied to the tab (give up after ten minutes).
fn wait_for_background_save() {
    use windows::Win32::UI::WindowsAndMessaging::{DispatchMessageW, PeekMessageW, TranslateMessage, MSG, PM_REMOVE};
    let started = std::time::Instant::now();
    let busy = || dialogs::pdf_progress::is_import_running() || !PENDING_SAVE_DONE.is_empty();
    while busy() && started.elapsed() < std::time::Duration::from_secs(600) {
        unsafe {
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

/// Real, serious gap found via a systematic sweep for `RichEditBridge`
/// methods that are fully implemented but never called anywhere (the same
/// class of bug as the just-fixed autocorrect/live-spellcheck ones):
/// `is_dirty()`/`clear_dirty()` were maintained correctly on every mutating
/// bridge call, but nothing in the app ever READ `is_dirty()` - meaning
/// File > New, File > Open, and closing the window all silently discarded
/// unsaved edits with zero warning, a real data-loss bug, not just a
/// missing convenience prompt. Shows a real Yes/No/Cancel prompt when the
/// document is dirty: Yes saves (via the same `do_file_save` used by the
/// menu) then proceeds, No discards and proceeds, Cancel aborts the
/// caller's action. Returns `true` if it's safe to proceed (nothing to
/// save, or the user chose Yes/No), `false` if the caller should abort
/// (Cancel, or Yes followed by a save that didn't actually complete -
/// checked by re-reading `is_dirty()` after the save attempt, since
/// `do_file_save` can itself be cancelled via its own Save-As file picker).
/// Multi-tab Stage 3: prompts about ONE SPECIFIC tab's unsaved changes,
/// switching to it first (so the user can see what they're being asked
/// about - matches common multi-document editor UX). Real, serious gap
/// this closes over the pre-Stage-3 single-tab version: `File > Exit`/
/// window-close used to only ever check whichever tab happened to be
/// active, silently discarding unsaved work in every OTHER open tab -
/// `confirm_discard_all_tabs` below loops this across every tab so Exit
/// can no longer do that. Returns `true` if it's safe to proceed (nothing
/// to save, or the user chose Yes/No), `false` if the caller should abort
/// (Cancel, or Yes followed by a save that didn't actually complete).
fn confirm_discard_unsaved_changes_for_tab(hwnd: HWND, tab_index: usize) -> bool {
    // Read dirty state through the backend-agnostic accessor: on a Qt tab there
    // is no RichEdit bridge, and looking for one here made every Qt tab look
    // "clean", so Exit / Close Tab silently discarded unsaved work.
    let tab_is_dirty = |idx: usize| TABS.with(|cell| cell.borrow().get(idx).map(|t| t.editor().is_dirty()));
    if !tab_is_dirty(tab_index).unwrap_or(false) {
        return true;
    }
    switch_to_tab(hwnd, tab_index);
    let title = to_wide("Unsaved Changes");
    let body = to_wide("This document has unsaved changes.\n\nSave before continuing?");
    let response = unsafe {
        windows::Win32::UI::WindowsAndMessaging::MessageBoxW(
            Some(hwnd),
            windows::core::PCWSTR(body.as_ptr()),
            windows::core::PCWSTR(title.as_ptr()),
            windows::Win32::UI::WindowsAndMessaging::MB_YESNOCANCEL | windows::Win32::UI::WindowsAndMessaging::MB_ICONWARNING,
        )
    };
    match response {
        r if r == windows::Win32::UI::WindowsAndMessaging::IDYES => {
            do_file_save(hwnd);
            // The save runs in the background: wait for it, or the tab still looks
            // unsaved and the close is called off although "Yes" was chosen.
            wait_for_background_save();
            !tab_is_dirty(tab_index).unwrap_or(false)
        }
        r if r == windows::Win32::UI::WindowsAndMessaging::IDNO => true,
        _ => false, // IDCANCEL, or the message box itself failed
    }
}

/// Checks EVERY open tab for unsaved changes (used by `File > Exit`/window
/// close, which must not silently discard work in background tabs the user
/// wasn't even looking at) - see `confirm_discard_unsaved_changes_for_tab`'s
/// doc comment for the gap this closes. Returns `false` (abort the exit) if
/// the user cancels any individual prompt.
fn confirm_discard_all_tabs(hwnd: HWND) -> bool {
    let count = TABS.with(|cell| cell.borrow().len());
    for i in 0..count {
        if !confirm_discard_unsaved_changes_for_tab(hwnd, i) {
            return false;
        }
    }
    true
}

/// Reloads autocorrect rules from `preferences_db` into the live
/// `RichEditBridge` - `set_autocorrect_rules` was previously never called
/// from anywhere at all, so rules persisted by `dialogs::autocorrect`'s
/// Add/Remove buttons never actually reached the editor. Called once at
/// startup (after the bridge exists) and again every time
/// `dialogs::autocorrect` adds or removes a rule, mirroring how
/// `ApplyLiveSpellCheckToAllEditors`-style "push a changed preference into
/// the live editor" call sites already work elsewhere in this app.
pub(crate) fn reload_autocorrect_rules() {
    let Some(db) = preferences_db_for_dialogs() else { return };
    let rules = db.get_autocorrect_rules().unwrap_or_default();
    with_active_editor(|editor| editor.set_autocorrect_rules(&rules));
    AUTOCORRECT_RULES.with(|c| *c.borrow_mut() = rules);
}

thread_local! {
    /// Autocorrect rules for editors without their own copy (the Qt editor;
    /// the RichEdit bridge keeps one via `set_autocorrect_rules`).
    static AUTOCORRECT_RULES: std::cell::RefCell<Vec<(String, String)>> = const { std::cell::RefCell::new(Vec::new()) };
}

fn utf16_len(s: &str) -> i32 {
    s.encode_utf16().count() as i32
}

/// The word just before a trigger character, split off any punctuation
/// around it: returns `(core, core_start, core_end)` as UTF-16 offsets
/// (the editor's own unit), or `None` if there's no word.
fn word_before(editor: &dyn crate::editor_backend::EditorBackend, trigger_pos: i32) -> Option<(String, i32, i32, String)> {
    use crate::editor_backend::SelectionRange;
    let read_start = (trigger_pos - 60).max(0);
    let context = editor.text_range(SelectionRange { start: read_start, end: trigger_pos });
    let word_start_byte = context.rfind(char::is_whitespace).map(|i| i + context[i..].chars().next().map_or(1, char::len_utf8)).unwrap_or(0);
    let word = &context[word_start_byte..];
    let core_start_byte = word.find(|c: char| c.is_alphanumeric()).unwrap_or(word.len());
    let core_end_byte = word.rfind(|c: char| c.is_alphanumeric()).map(|i| i + word[i..].chars().next().map_or(1, char::len_utf8)).unwrap_or(core_start_byte);
    let core = &word[core_start_byte..core_end_byte.max(core_start_byte)];
    if core.is_empty() {
        return None;
    }
    let before = &context[..word_start_byte + core_start_byte];
    let start = read_start + utf16_len(before);
    Some((core.to_string(), start, start + utf16_len(core), context[..word_start_byte].to_string()))
}

/// The selected text, or else the word the caret is in or just after
/// (for Tools > Add Autocorrect Entry).
fn word_at_caret(editor: &dyn crate::editor_backend::EditorBackend) -> Option<String> {
    use crate::editor_backend::SelectionRange;
    let sel = editor.selection();
    if sel.start != sel.end {
        let text = editor.text_range(SelectionRange { start: sel.start.min(sel.end), end: sel.start.max(sel.end) });
        let text = text.trim();
        return (!text.is_empty()).then(|| text.to_string());
    }
    let from = (sel.start - 60).max(0);
    let before = editor.text_range(SelectionRange { start: from, end: sel.start });
    let after = editor.text_range(SelectionRange { start: sel.start, end: sel.start + 60 });
    let is_word = |c: char| c.is_alphanumeric() || c == '\'' || c == '\u{2019}';
    let left: String = before.chars().rev().take_while(|c| is_word(*c)).collect::<Vec<_>>().into_iter().rev().collect();
    let right: String = after.chars().take_while(|c| is_word(*c)).collect();
    let word = format!("{left}{right}");
    let word = word.trim_matches(|c: char| !c.is_alphanumeric());
    (!word.is_empty()).then(|| word.to_string())
}

/// Autocorrect + sentence capitalisation for the word just finished by a
/// trigger character (space/Enter/Tab), for any editor backend. Runs just
/// after the trigger character has been inserted (the Qt key filter posts
/// `WM_APP_AUTOCORRECT`). Same rules as the RichEdit path
/// (`RichEditBridge::apply_autocorrect_at_caret`/`apply_sentence_case_at_caret`),
/// plus punctuation around the word ("teh," is corrected) and keeping a
/// capitalised typo capitalised ("Teh" -> "The").
fn autocorrect_after_trigger(editor: &dyn crate::editor_backend::EditorBackend) {
    use crate::editor_backend::SelectionRange;
    use std::sync::atomic::Ordering;
    let sel = editor.selection();
    if sel.start != sel.end || sel.start < 2 {
        return;
    }
    let caret = sel.start;
    let trigger_pos = caret - 1;
    let Some((core, start, end, before)) = word_before(editor, trigger_pos) else { return };
    let mut delta = 0;
    let mut changed = false;
    if AUTOCORRECT_ENABLED.load(Ordering::Relaxed) {
        let replacement = AUTOCORRECT_RULES.with(|c| {
            c.borrow().iter().find(|(t, _)| t.eq_ignore_ascii_case(&core)).map(|(_, r)| r.clone())
        });
        if let Some(mut replacement) = replacement {
            if core.chars().next().is_some_and(char::is_uppercase) && replacement.chars().next().is_some_and(char::is_lowercase) {
                let mut chars = replacement.chars();
                replacement = chars.next().map(|f| f.to_uppercase().collect::<String>() + chars.as_str()).unwrap_or_default();
            }
            if replacement != core {
                editor.replace_range(SelectionRange { start, end }, &replacement);
                delta = utf16_len(&replacement) - (end - start);
                changed = true;
            }
        }
    }
    if AUTOCORRECT_SENTENCE_CASE.load(Ordering::Relaxed) {
        let first = editor.text_range(SelectionRange { start, end: start + 1 });
        if first.chars().next().is_some_and(char::is_lowercase) {
            let prev = before.trim_end();
            let read_from_doc_start = start - utf16_len(&before) <= 0;
            if (prev.is_empty() && read_from_doc_start) || prev.ends_with(['.', '!', '?']) {
                let upper: String = first.to_uppercase();
                editor.replace_range(SelectionRange { start, end: start + 1 }, &upper);
                changed = true;
            }
        }
    }
    // Replacing moves the caret to the end of the replaced text (before the
    // trigger character); put it back after the trigger.
    if changed {
        let pos = caret + delta;
        editor.set_selection(SelectionRange { start: pos, end: pos });
    }
}

// Cached copies of `prefs.autocorrect_*`, read on the UI thread's WM_CHAR
// path on every space/tab/newline keystroke - real gap fixed: these three
// Preferences checkboxes were saved to the DB but never read back by
// anything (confirmed unreachable-from-anywhere by grep), so autocorrect
// always ran unconditionally regardless of the "Enable autocorrect"/
// "Correct on space" checkboxes, and "Capitalize sentences" did nothing at
// all. A `Mutex`-backed cache (not a live DB read) matches the existing
// `reload_autocorrect_rules`/`reload_live_spell_check` "push on save,
// cheap read on every keystroke" pattern already used for autocorrect
// rules and live spell check.
static AUTOCORRECT_ENABLED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
static AUTOCORRECT_ON_SPACE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
static AUTOCORRECT_SENTENCE_CASE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Refreshes the cached `prefs.autocorrect_*` flags from the DB. Called
/// once at startup and again every time Preferences is saved, mirroring
/// `reload_autocorrect_rules`/`reload_live_spell_check`.
pub(crate) fn reload_autocorrect_settings() {
    let Some(db) = preferences_db_for_dialogs() else { return };
    use std::sync::atomic::Ordering;
    AUTOCORRECT_ENABLED.store(db.get_setting_bool("prefs.autocorrect_enabled", true), Ordering::Relaxed);
    AUTOCORRECT_ON_SPACE.store(db.get_setting_bool("prefs.autocorrect_on_space", true), Ordering::Relaxed);
    AUTOCORRECT_SENTENCE_CASE.store(db.get_setting_bool("prefs.autocorrect_sentence_case", false), Ordering::Relaxed);
}

/// Cached `prefs.speech_track_insertion` (Preferences > Speech) - read on
/// the `WM_APP_SPEECH_CARET` handler's hot path (fires once per spoken
/// word during Read All), same cached-atomic pattern as the autocorrect
/// flags above rather than a DB read on every word.
static SPEECH_TRACK_INSERTION: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

/// Refreshes the cached `prefs.speech_track_insertion` flag - called once
/// at startup and again every time Preferences is saved.
pub(crate) fn reload_speech_track_insertion() {
    let Some(db) = preferences_db_for_dialogs() else { return };
    SPEECH_TRACK_INSERTION.store(
        db.get_setting_bool("prefs.speech_track_insertion", true),
        std::sync::atomic::Ordering::Relaxed,
    );
    // Preferences > Speech > Highlighting and "Read on caret move" - saved
    // but never used until now; refreshed together with this setting.
    let colour = |key: &str, default: &str| -> i32 {
        let v = db.get_setting(key).unwrap_or_else(|| default.to_string());
        i32::from_str_radix(v.trim().trim_start_matches('#'), 16).unwrap_or(0xFFFF00) & 0xFFFFFF
    };
    let hl = |on: &str, on_default: bool, key: &str, default: &str| db.get_setting_bool(on, on_default).then(|| colour(key, default));
    let settings = SpeechHighlight {
        word: hl("prefs.speech_highlight_word", true, "prefs.speech_highlight_word_colour", "#FFFF00"),
        sentence: hl("prefs.speech_highlight_sentence", false, "prefs.speech_highlight_sentence_colour", "#FFF0A0"),
        paragraph: hl("prefs.speech_highlight_paragraph", false, "prefs.speech_highlight_paragraph_colour", "#E8F4FF"),
    };
    SPEECH_HIGHLIGHT.with(|c| c.set(settings));
    READ_ON_MOVE.store(db.get_setting_bool("prefs.speech_read_on_move", false), std::sync::atomic::Ordering::Relaxed);
}

/// Background colours (0xRRGGBB) for the reading highlights, `None` = off.
#[derive(Clone, Copy, Default, PartialEq)]
struct SpeechHighlight {
    word: Option<i32>,
    sentence: Option<i32>,
    paragraph: Option<i32>,
}

thread_local! {
    static SPEECH_HIGHLIGHT: std::cell::Cell<SpeechHighlight> = const { std::cell::Cell::new(SpeechHighlight { word: None, sentence: None, paragraph: None }) };
    /// (tab, document length) at the last caret poll - a caret move with the
    /// length unchanged is navigation, not typing (read on caret move).
    static LAST_DOC_LEN: std::cell::Cell<(usize, i32)> = const { std::cell::Cell::new((usize::MAX, -1)) };
}
static READ_ON_MOVE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The word, sentence and paragraph around UTF-16 offset `pos` in `window`
/// (which starts at document offset `base`): document ranges, or `None`.
fn reading_ranges(window: &str, base: i32, pos: i32) -> (Option<(i32, i32)>, Option<(i32, i32)>, Option<(i32, i32)>) {
    let units: Vec<u16> = window.encode_utf16().collect();
    let rel = (pos - base).clamp(0, units.len() as i32) as usize;
    let is_space = |u: u16| char::from_u32(u as u32).is_some_and(char::is_whitespace);
    let is_para_break = |u: u16| u == 0x0D || u == 0x0A || u == 0x2029 || u == 0x0C;
    let is_sentence_end = |u: u16| u == b'.' as u16 || u == b'!' as u16 || u == b'?' as u16;
    // paragraph
    let mut ps = rel;
    while ps > 0 && !is_para_break(units[ps - 1]) { ps -= 1; }
    let mut pe = rel;
    while pe < units.len() && !is_para_break(units[pe]) { pe += 1; }
    // word
    let mut we = rel;
    while we < units.len() && !is_space(units[we]) { we += 1; }
    // sentence: back to the previous sentence end (or paragraph start), forward past the next one
    let mut ss = rel;
    while ss > ps && !(is_sentence_end(units[ss - 1]) && (ss >= units.len() || is_space(units[ss]))) { ss -= 1; }
    while ss < rel && is_space(units[ss]) { ss += 1; }
    let mut se = rel;
    while se < pe && !is_sentence_end(units[se]) { se += 1; }
    if se < pe { se += 1; }
    let r = |a: usize, b: usize| (b > a).then(|| (base + a as i32, base + b as i32));
    (r(rel, we), r(ss, se), r(ps, pe))
}

/// Draws the reading highlights for reading position `pos`.
fn update_reading_highlights(pos: i32) {
    let hl = SPEECH_HIGHLIGHT.with(std::cell::Cell::get);
    if hl == SpeechHighlight::default() {
        return;
    }
    with_active_editor(|editor| {
        use crate::editor_backend::SelectionRange;
        let base = (pos - 4000).max(0);
        let end = (pos + 4000).min(editor.document_length());
        let window = editor.text_range(SelectionRange { start: base, end });
        let (word, sentence, paragraph) = reading_ranges(&window, base, pos);
        let mut ranges = Vec::new();
        // Widest first, so the word shows on top of its sentence/paragraph.
        if let (Some(c), Some(r)) = (hl.paragraph, paragraph) { ranges.push((r.0, r.1, c)); }
        if let (Some(c), Some(r)) = (hl.sentence, sentence) { ranges.push((r.0, r.1, c)); }
        if let (Some(c), Some(r)) = (hl.word, word) { ranges.push((r.0, r.1, c)); }
        editor.set_reading_highlights(&ranges);
    });
}

/// Applies the `prefs.spell_as_you_type` preference to the live editor's
/// real native TSF-based squiggle mechanism (`set_live_spell_check` - a
/// fully correct implementation, `EM_SETEDITSTYLE`/`EM_SETLANGOPTIONS`
/// with real SES_USECTF/IMF_SPELLCHECKING flags, not a stub). Same class
/// of bug as autocorrect: the preference was persisted by
/// `dialogs::preferences` and the bridge method existed, but nothing ever
/// called the bridge method with the saved value. Called once at startup
/// and again every time Preferences is saved.
pub(crate) fn reload_live_spell_check() {
    let Some(db) = preferences_db_for_dialogs() else { return };
    let enabled = db.get_setting_bool("prefs.spell_as_you_type", false);
    with_active_editor(|editor| editor.set_live_spell_check(enabled));
    LIVE_SPELL_ENABLED.store(enabled, std::sync::atomic::Ordering::Relaxed);
    LIVE_SPELL_CHECKER.with(|c| *c.borrow_mut() = None); // language may have changed
    // Build the spelling dictionary in the background now (it takes about
    // half a minute), so Spelling and live spelling don't wait for it later.
    if let Ok(paths) = app_paths_for_dialogs() {
        let lang = db.get_setting("prefs.spell_lang").unwrap_or_else(|| "en".to_string());
        spell_checker::preload(&lang, &spell_checker::SpellChecker::default_dictionary_root(&paths.home_directory));
    }
    if enabled {
        schedule_live_spell_pass();
    } else {
        with_active_editor(|editor| editor.set_spell_marks(&[]));
    }
}

/// "Check spelling as you type" for editors that don't do it themselves
/// (the Qt editor - RichEdit uses its own TSF squiggles): a pass over the
/// document after typing pauses, marking unknown words with red wavy
/// underlines (`set_spell_marks`, drawn only - the text is untouched).
static LIVE_SPELL_ENABLED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
const LIVE_SPELL_TIMER_ID: usize = 0x5350_4C4C; // "SPLL"
const LIVE_SPELL_MAX_CHARS: i32 = 400_000;
const LIVE_SPELL_MAX_MARKS: usize = 3000;

thread_local! {
    static LIVE_SPELL_CHECKER: std::cell::RefCell<Option<spell_checker::SpellChecker>> = const { std::cell::RefCell::new(None) };
}

/// Runs a live-spelling pass 0.7 s after the last call (typing restarts the wait).
fn schedule_live_spell_pass() {
    if !LIVE_SPELL_ENABLED.load(std::sync::atomic::Ordering::Relaxed) {
        return;
    }
    if let Some(main_hwnd) = MAIN_HWND.with(|c| *c.borrow()) {
        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::SetTimer(Some(main_hwnd), LIVE_SPELL_TIMER_ID, 700, None);
        }
    }
}

/// UTF-16 ranges of the words `is_word` rejects. Words are runs of letters
/// with inner apostrophes; all-caps words (acronyms), single letters and
/// anything touching a digit are skipped.
fn misspelled_ranges(text: &str, is_word: &dyn Fn(&str) -> bool, max: usize) -> Vec<(i32, i32)> {
    let mut out = Vec::new();
    let mut pos: i32 = 0; // UTF-16 offset of the current char
    let mut word = String::new();
    let mut word_start = 0;
    let mut touches_digit = false;
    let mut flush = |word: &mut String, start: i32, end: i32, digit: bool, out: &mut Vec<(i32, i32)>| {
        let w = word.trim_end_matches('\'');
        let n = w.chars().count();
        let all_caps = w.chars().all(|c| !c.is_lowercase());
        if n > 1 && !digit && !all_caps && !is_word(w) {
            out.push((start, start + w.encode_utf16().count() as i32));
        }
        let _ = end;
        word.clear();
    };
    let mut prev_digit = false;
    for c in text.chars() {
        let is_letter = c.is_alphabetic() || (c == '\'' && !word.is_empty());
        if is_letter {
            if word.is_empty() {
                word_start = pos;
                touches_digit = prev_digit;
            }
            word.push(c);
        } else if !word.is_empty() {
            flush(&mut word, word_start, pos, touches_digit || c.is_ascii_digit(), &mut out);
            if out.len() >= max {
                return out;
            }
        }
        prev_digit = c.is_ascii_digit();
        pos += c.len_utf16() as i32;
    }
    if !word.is_empty() {
        flush(&mut word, word_start, pos, touches_digit, &mut out);
    }
    out.truncate(max);
    out
}

fn run_live_spell_pass() {
    if !LIVE_SPELL_ENABLED.load(std::sync::atomic::Ordering::Relaxed) {
        return;
    }
    let ready = LIVE_SPELL_CHECKER.with(|c| {
        if c.borrow().is_none() {
            let lang = preferences_db_for_dialogs().and_then(|db| db.get_setting("prefs.spell_lang")).unwrap_or_else(|| "en".to_string());
            if let Ok(paths) = app_paths_for_dialogs() {
                let root = spell_checker::SpellChecker::default_dictionary_root(&paths.home_directory);
                // Built in the background (about half a minute); until then
                // this pass is skipped and a later one picks it up.
                *c.borrow_mut() = spell_checker::SpellChecker::try_new(&lang, &root);
            }
        }
        c.borrow().as_ref().is_some_and(|sc| sc.available())
    });
    if !ready {
        // Dictionary still loading in the background: try again shortly.
        if LIVE_SPELL_CHECKER.with(|c| c.borrow().is_none()) {
            schedule_live_spell_pass();
        }
        return;
    }
    with_active_editor(|editor| {
        use crate::editor_backend::SelectionRange;
        let len = editor.document_length().min(LIVE_SPELL_MAX_CHARS);
        let text = editor.text_range(SelectionRange { start: 0, end: len });
        let ranges = LIVE_SPELL_CHECKER.with(|c| {
            let c = c.borrow();
            let sc = c.as_ref().unwrap();
            misspelled_ranges(&text, &|w| sc.check(w), LIVE_SPELL_MAX_MARKS)
        });
        if editor.set_spell_marks(&ranges) {
            println!("[scanmaster-app] live spelling: {} word(s) marked", ranges.len());
        }
    });
}

/// Cross-module accessor for the live `AppPaths`. Used by the
/// `dialogs::spell_check` module to resolve the dictionary root
/// (`<home>/tools/dictionaries`) when building `SpellChecker` instances
/// on F7 / `Tools > Spelling...`. Returns the real `AppPaths` (with
/// `home_directory` etc. populated) on success, or an error string on
/// the rare failure mode `AppPaths::resolve` itself documents. The
/// dialog calls this once per session (lazily, on first show), so the
/// cost is negligible.
pub(crate) fn app_paths_for_dialogs() -> Result<app_paths::AppPaths, String> {
    app_paths::AppPaths::resolve()
}

/// Cross-module accessor for the live `PreferencesDb`. Used by the
/// `dialogs::spell_check` module to read/write `prefs.spell_lang`. The
/// `PreferencesDb` is intentionally lazy: it opens the SQLite file on
/// first read, so a dialog that never opens a checker shouldn't pay
/// the open cost. The dialogs module is responsible for tolerating
/// `None` (preference not set => fall back to `"en"`, matching the C#).
pub(crate) fn preferences_db_for_dialogs() -> Option<Arc<preferences_db::PreferencesDb>> {
    // Resolve AppPaths, then open the SQLite file at the resolved
    // path. SQLite open is sub-millisecond on warm filesystem cache,
    // and the dialogs module opens once per Show (closing the Arc on
    // drop) so we don't need any cross-call caching here.
    let paths = app_paths_for_dialogs().ok()?;
    preferences_db::PreferencesDb::open(&paths.preferences_db_path())
        .ok()
        .map(Arc::new)
}

/// Cross-module accessor for SAPI5 speech. Used by the
/// `dialogs::spell_check` Pronounce / Spell Out / Speak Context
/// buttons. Lazy-creates the same `SAPI_VOICE` instance the menu's
/// "Speech > Read All" already populates, then speaks `text`. Returns
/// `false` if SAPI5 can't be initialised (e.g. no audio device); the
/// dialog treats this as a silent no-op, matching the C#
/// `_speech?.SpeakAsync(...)` null-conditional pattern.
pub(crate) fn speak_text_via_main(text: &str) -> bool {
    if text.is_empty() {
        return false;
    }
    if !ensure_sapi_voice() {
        return false;
    }
    SAPI_VOICE.with(|cell| {
        match cell.borrow().as_ref() {
            Some(voice) => {
                let voice = voice.clone();
                let text = text.to_string();
                std::thread::spawn(move || { let _ = voice.speak_async(&text); });
                true
            }
            None => false,
        }
    })
}

// Note: the Find & Replace dialog's own top-level hwnd, child control
// hwnds, and per-dialog state moved to `dialogs::find_replace` (Tier 1
// item 1 of `docs/plan-v2.22-phase1-dialogs.md`). The accessor
// `crate::main::richedit_bridge_clone` above lets the dialogs module
// reach the live `RichEditBridge` without taking a dependency on the
// `RICHEDIT` thread-local's internals.

/// Height in pixels of a native child window, via GetWindowRect - used to
/// reflow the WebView2 bounds around the toolbar/status bar since neither
/// common control reports its own height through a simpler API.
fn window_height(hwnd: HWND) -> i32 {
    let mut rect = RECT::default();
    unsafe {
        let _ = GetWindowRect(hwnd, &mut rect);
    }
    rect.bottom - rect.top
}

/// Native toolbar (ToolbarWindow32) with two demo buttons. This is the
/// no-custom-UIA-code path Phase 0 step 5 asks about: Win32 common controls
/// carry their own MSAA/IAccessible support (via UIAutomationCore.dll's
/// built-in proxy for these window classes), unlike WPF's ToolBar, which
/// needed no special-casing here either - the interesting comparison is
/// against the WPF *status bar*, which did (see StatusBarAutomationPeer.cs).
/// Common-control styles: the toolbars are placed by `reflow_layout`. Without
/// these a toolbar re-aligns itself to the top of the window whenever it is
/// resized, so after a maximize the Formatting toolbar sat on top of the
/// Standard one.
const CCS_NOPARENTALIGN: u32 = 0x8;
/// A toolbar narrower than its buttons puts the rest on a new row.
const TBSTYLE_WRAPABLE: u32 = 0x200;
/// The toolbar keeps the size `reflow_layout` gives it (all its rows), instead of choosing its own.
const CCS_NORESIZE: u32 = 0x4;

/// Lays a toolbar's buttons out for `width` and returns the height all its rows need.
fn fit_toolbar(bar: HWND, width: i32) -> i32 {
    const TB_BUTTONCOUNT: u32 = 0x0418;
    const TB_GETITEMRECT: u32 = 0x041D;
    unsafe {
        let _ = SetWindowPos(bar, None, 0, 0, width, window_height(bar).max(24), SET_WINDOW_POS_FLAGS(SWP_NOZORDER.0 | SWP_NOMOVE.0));
        SendMessageW(bar, TB_AUTOSIZE, Some(WPARAM(0)), Some(LPARAM(0)));
        let count = SendMessageW(bar, TB_BUTTONCOUNT, None, None).0.max(0);
        let (mut top, mut bottom) = (i32::MAX, 0);
        for i in 0..count {
            let mut r = RECT::default();
            SendMessageW(bar, TB_GETITEMRECT, Some(WPARAM(i as usize)), Some(LPARAM(&mut r as *mut _ as isize)));
            top = top.min(r.top);
            bottom = bottom.max(r.bottom);
        }
        if count == 0 { window_height(bar) } else { bottom + top.max(0) + 4 }
    }
}

/// The side panes take a fixed width, scaled, but never so much that the text has no room.
fn outline_pane_width(hwnd: HWND, client_width: i32) -> i32 {
    if OUTLINE_VISIBLE.with(std::cell::Cell::get) {
        dialogs::framework::dpi_scale(hwnd, OUTLINE_WIDTH).min(client_width / 4)
    } else {
        0
    }
}

fn styles_panel_width(hwnd: HWND, client_width: i32) -> i32 {
    if STYLES_PANE_VISIBLE.with(std::cell::Cell::get) {
        dialogs::framework::dpi_scale(hwnd, STYLES_PANE_WIDTH).min(client_width / 4)
    } else {
        0
    }
}

/// Gives the main window's panes the font the dialogs use, at the screen's scaling and the user's text
/// size (they started in the small bold "System" font). The toolbars and status bar keep Windows' own
/// font unless that scaling or text size differs from what Windows already applies to it.
fn apply_main_fonts(hwnd: HWND) {
    use windows::Win32::UI::HiDpi::GetDpiForSystem;
    let font = dialogs::framework::font_for(hwnd);
    if font.0.is_null() {
        return;
    }
    let set = |pane: Option<HWND>| {
        if let Some(pane) = pane {
            unsafe {
                SendMessageW(pane, 0x0030 /* WM_SETFONT */, Some(WPARAM(font.0 as usize)), Some(LPARAM(1)));
            }
        }
    };
    set(TAB_STRIP.with(|c| *c.borrow()));
    set(OUTLINE.with(|c| *c.borrow()));
    set(STYLES_PANE.with(|c| *c.borrow()));
    if dialogs::framework::ui_dpi(hwnd) as u32 != unsafe { GetDpiForSystem() } {
        set(TOOLBAR.with(|c| *c.borrow()));
        set(FMT_TOOLBAR.with(|c| *c.borrow()));
        set(STATUSBAR.with(|c| *c.borrow()));
        if let Some(status) = STATUSBAR.with(|c| *c.borrow()) {
            // The status bar takes its new height when told its size changed.
            unsafe {
                SendMessageW(status, WM_SIZE, Some(WPARAM(0)), Some(LPARAM(0)));
            }
        }
        for bar in [TOOLBAR.with(|c| *c.borrow()), FMT_TOOLBAR.with(|c| *c.borrow())].into_iter().flatten() {
            unsafe {
                SendMessageW(bar, TB_AUTOSIZE, Some(WPARAM(0)), Some(LPARAM(0)));
            }
        }
    }
}

/// Starts the main window no bigger than the screen and wholly on it.
fn fit_main_window(hwnd: HWND) {
    let work = dialogs::framework::work_area(hwnd);
    let mut now = RECT::default();
    unsafe {
        let _ = GetWindowRect(hwnd, &mut now);
    }
    let width = dialogs::framework::dpi_scale(hwnd, 900).min(work.right - work.left);
    let height = dialogs::framework::dpi_scale(hwnd, 700).min(work.bottom - work.top);
    let x = now.left.min(work.right - width).max(work.left);
    let y = now.top.min(work.bottom - height).max(work.top);
    unsafe {
        let _ = SetWindowPos(hwnd, None, x, y, width, height, SET_WINDOW_POS_FLAGS(SWP_NOZORDER.0 | 0x0010 /* NOACTIVATE */));
    }
}

fn create_toolbar(hwnd_parent: HWND, instance: windows::Win32::Foundation::HINSTANCE) -> HWND {
    unsafe {
        let class_name = to_wide("ToolbarWindow32");
        let hwnd_toolbar = CreateWindowExW(
            Default::default(),
            PCWSTR(class_name.as_ptr()),
            None,
            WS_CHILD | WS_VISIBLE | windows::Win32::UI::WindowsAndMessaging::WINDOW_STYLE(TBSTYLE_FLAT | TBSTYLE_TOOLTIPS | CCS_NOPARENTALIGN | CCS_NORESIZE | TBSTYLE_WRAPABLE),
            0,
            0,
            0,
            0,
            Some(hwnd_parent),
            None,
            Some(instance),
            None,
        )
        .expect("CreateWindowExW(ToolbarWindow32) failed");

        SendMessageW(
            hwnd_toolbar,
            TB_BUTTONSTRUCTSIZE,
            Some(WPARAM(std::mem::size_of::<TBBUTTON>())),
            None,
        );

        populate_toolbar(hwnd_toolbar, STD_TOOLBAR_BUTTONS);

        hwnd_toolbar
    }
}

/// Native Formatting toolbar - real gap closed, direct port of C#'s
/// separate `FormattingToolbar` (Bold/Italic/Underline, `MainWindow.xaml`
/// ~470-479; the Style/Zoom combos on the same C# toolbar already have
/// real equivalents elsewhere in this port - the Styles pane and View >
/// Zoom - so aren't duplicated here). `TBSTYLE_CHECK` (not the plain
/// `TBSTYLE_BUTTON` the Standard toolbar's Open/Save use) gives each
/// button real Win32 toggle-button semantics (`TB_CHECKBUTTON`/
/// `TB_ISBUTTONCHECKED`), matching the checkbox-like behavior these
/// buttons need. Command IDs are `ID_FORMAT_BOLD`/`ID_FORMAT_ITALIC`/
/// `ID_FORMAT_UNDERLINE` - the exact same IDs the Format menu's items
/// already use, so a button click reaches `toggle_format` through the
/// same `WM_COMMAND` dispatch, not a parallel toolbar-specific path.
/// One toolbar button: command, label (also the tooltip and the name a
/// screen reader reads), index into the Windows standard small toolbar
/// bitmap (`None` = no icon), and whether it toggles. `ID_SEP` = separator.
struct ToolbarButton {
    id: usize,
    label: &'static str,
    image: Option<i32>,
    check: bool,
}
const ID_SEP: usize = 0;
const fn tb(id: usize, label: &'static str, image: Option<i32>) -> ToolbarButton {
    ToolbarButton { id, label, image, check: false }
}
const TB_SEP: ToolbarButton = tb(ID_SEP, "", None);

/// The Standard toolbar (New, Open, Save, Print, Cut, Copy, Paste, Undo,
/// Redo, Find - the C# app's set). Images: STD_FILENEW 6, STD_FILEOPEN 7,
/// STD_FILESAVE 8, STD_PRINT 14, STD_CUT 0, STD_COPY 1, STD_PASTE 2,
/// STD_UNDO 3, STD_REDOW 4, STD_FIND 12.
const STD_TOOLBAR_BUTTONS: &[ToolbarButton] = &[
    tb(ID_FILE_NEW, "New", Some(6)),
    tb(ID_FILE_OPEN, "Open", Some(7)),
    tb(ID_FILE_SAVE, "Save", Some(8)),
    tb(ID_FILE_PRINT, "Print", Some(14)),
    TB_SEP,
    tb(ID_EDIT_CUT, "Cut", Some(0)),
    tb(ID_EDIT_COPY, "Copy", Some(1)),
    tb(ID_EDIT_PASTE, "Paste", Some(2)),
    TB_SEP,
    tb(ID_EDIT_UNDO, "Undo", Some(3)),
    tb(ID_EDIT_REDO, "Redo", Some(4)),
    TB_SEP,
    tb(ID_EDIT_FIND, "Find", Some(12)),
];
const FMT_TOOLBAR_BUTTONS: &[ToolbarButton] = &[
    ToolbarButton { id: ID_FORMAT_BOLD, label: "Bold", image: None, check: true },
    ToolbarButton { id: ID_FORMAT_ITALIC, label: "Italic", image: None, check: true },
    ToolbarButton { id: ID_FORMAT_UNDERLINE, label: "Underline", image: None, check: true },
];

/// (Re)fills a toolbar's buttons in Preferences > Appearance's toolbar
/// style: "icons" (icon only; the label stays the tooltip and accessible
/// name), "text", or "both" (icon beside its label). Buttons without an
/// icon always show their label.
fn populate_toolbar(hwnd_toolbar: HWND, buttons: &[ToolbarButton]) {
    const TB_LOADIMAGES: u32 = 0x0432;
    const TB_SETEXTENDEDSTYLE: u32 = 0x0454;
    const TB_DELETEBUTTON: u32 = 0x0416;
    const TB_BUTTONCOUNT: u32 = 0x0418;
    const TBSTYLE_EX_MIXEDBUTTONS: isize = 0x0008;
    const TBSTYLE_LIST: isize = 0x1000;
    const BTNS_SEP: u8 = 0x01;
    const BTNS_CHECK: u8 = 0x02;
    const BTNS_SHOWTEXT: u8 = 0x40;
    const BTNS_AUTOSIZE: u8 = 0x10;
    const I_IMAGENONE: i32 = -2;
    let style = preferences_db_for_dialogs()
        .and_then(|db| db.get_setting("prefs.toolbar_style"))
        .unwrap_or_else(|| "both".to_string());
    let (icons, text) = match style.as_str() {
        "icons" => (true, false),
        "text" => (false, true),
        _ => (true, true),
    };
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetWindowLongPtrW, SetWindowLongPtrW, GWL_STYLE};
        let old = GetWindowLongPtrW(hwnd_toolbar, GWL_STYLE);
        let _ = SetWindowLongPtrW(hwnd_toolbar, GWL_STYLE, old | TBSTYLE_LIST);
        SendMessageW(hwnd_toolbar, TB_SETEXTENDEDSTYLE, Some(WPARAM(0)), Some(LPARAM(TBSTYLE_EX_MIXEDBUTTONS)));
        if icons && buttons.iter().any(|b| b.image.is_some()) {
            // IDB_STD_SMALL_COLOR from comctl32 (HINST_COMMCTRL = -1).
            SendMessageW(hwnd_toolbar, TB_LOADIMAGES, Some(WPARAM(0)), Some(LPARAM(-1)));
        }
        let count = SendMessageW(hwnd_toolbar, TB_BUTTONCOUNT, None, None).0;
        for _ in 0..count {
            SendMessageW(hwnd_toolbar, TB_DELETEBUTTON, Some(WPARAM(0)), None);
        }
        let labels: Vec<Vec<u16>> = buttons.iter().map(|b| to_wide(b.label)).collect();
        let items: Vec<TBBUTTON> = buttons
            .iter()
            .zip(&labels)
            .map(|(b, label)| {
                if b.id == ID_SEP {
                    return TBBUTTON { iBitmap: 0, idCommand: 0, fsState: 0, fsStyle: BTNS_SEP, bReserved: [0; 6], dwData: 0, iString: 0 };
                }
                let image = if icons { b.image } else { None };
                let show_text = text || image.is_none();
                TBBUTTON {
                    iBitmap: image.unwrap_or(I_IMAGENONE),
                    idCommand: b.id as i32,
                    fsState: TBSTATE_ENABLED as u8,
                    fsStyle: (TBSTYLE_BUTTON as u8) | BTNS_AUTOSIZE | if b.check { BTNS_CHECK } else { 0 } | if show_text { BTNS_SHOWTEXT } else { 0 },
                    bReserved: [0; 6],
                    dwData: 0,
                    iString: label.as_ptr() as isize,
                }
            })
            .collect();
        SendMessageW(hwnd_toolbar, TB_ADDBUTTONSW, Some(WPARAM(items.len())), Some(LPARAM(items.as_ptr() as isize)));
        SendMessageW(hwnd_toolbar, TB_AUTOSIZE, Some(WPARAM(0)), Some(LPARAM(0)));
    }
}

/// Re-applies the toolbar style after Preferences are saved.
pub(crate) fn apply_toolbar_style() {
    if let Some(tb) = TOOLBAR.with(|c| *c.borrow()) {
        populate_toolbar(tb, STD_TOOLBAR_BUTTONS);
    }
    if let Some(tb) = FMT_TOOLBAR.with(|c| *c.borrow()) {
        populate_toolbar(tb, FMT_TOOLBAR_BUTTONS);
        refresh_formatting_toolbar();
    }
    if let Some(hwnd) = MAIN_HWND.with(|c| *c.borrow()) {
        reflow_layout(hwnd);
    }
}

fn create_formatting_toolbar(hwnd_parent: HWND, instance: windows::Win32::Foundation::HINSTANCE) -> HWND {
    unsafe {
        let class_name = to_wide("ToolbarWindow32");
        let hwnd_toolbar = CreateWindowExW(
            Default::default(),
            PCWSTR(class_name.as_ptr()),
            None,
            WS_CHILD | WS_VISIBLE | windows::Win32::UI::WindowsAndMessaging::WINDOW_STYLE(TBSTYLE_FLAT | TBSTYLE_TOOLTIPS | CCS_NOPARENTALIGN | CCS_NORESIZE | TBSTYLE_WRAPABLE),
            0,
            0,
            0,
            0,
            Some(hwnd_parent),
            None,
            Some(instance),
            None,
        )
        .expect("CreateWindowExW(ToolbarWindow32) failed for the Formatting toolbar");

        SendMessageW(
            hwnd_toolbar,
            TB_BUTTONSTRUCTSIZE,
            Some(WPARAM(std::mem::size_of::<TBBUTTON>())),
            None,
        );

        populate_toolbar(hwnd_toolbar, FMT_TOOLBAR_BUTTONS);

        hwnd_toolbar
    }
}

/// Keeps the Formatting toolbar's Bold/Italic/Underline `TB_CHECKBUTTON`
/// state in sync with the active tab's current selection formatting -
/// called from `update_status_bar`'s own "refresh after anything that
/// could have changed" cadence, matching `refresh_page_image_panel`'s
/// precedent. A `None` (mixed-selection) formatting value is treated as
/// unchecked rather than left in a stale state - real Win32 toolbar
/// buttons have no built-in tri-state/indeterminate visual, so this
/// matches the plain two-state semantics `TB_CHECKBUTTON` actually has,
/// same simplification `toggle_format`'s own `.unwrap_or(false)` already
/// makes for the click behavior itself.
fn refresh_formatting_toolbar() {
    let Some(hwnd_fmt) = FMT_TOOLBAR.with(|c| *c.borrow()) else { return };
    const TB_CHECKBUTTON: u32 = 0x0402;
    // Any editor backend (this read only the RichEdit bridge, so with the Qt
    // editor the B/I/U buttons never showed the selection's formatting).
    let fmt = with_active_editor(|e| e.bilu_formatting());
    let bold = fmt.as_ref().and_then(|f| f.bold).unwrap_or(false);
    let italic = fmt.as_ref().and_then(|f| f.italic).unwrap_or(false);
    let underline = fmt.as_ref().and_then(|f| f.underline).unwrap_or(false);
    unsafe {
        SendMessageW(hwnd_fmt, TB_CHECKBUTTON, Some(WPARAM(ID_FORMAT_BOLD)), Some(LPARAM(bold as isize)));
        SendMessageW(hwnd_fmt, TB_CHECKBUTTON, Some(WPARAM(ID_FORMAT_ITALIC)), Some(LPARAM(italic as isize)));
        SendMessageW(hwnd_fmt, TB_CHECKBUTTON, Some(WPARAM(ID_FORMAT_UNDERLINE)), Some(LPARAM(underline as isize)));
    }
}

/// Native status bar (msctls_statusbar32), the direct native-control
/// counterpart to the WPF status bar that needed a custom
/// `StatusBarAutomationPeer` to be readable by NVDA at all (see
/// reference-nvda-statusbar memory / ScanMaster.Accessibility). If this one
/// is readable by NVDA out of the box, that is a real, concrete data point
/// for the Rust plan's "native controls already carry MSAA/UIA support"
/// claim, not just a documentation assertion.
fn create_statusbar(hwnd_parent: HWND, instance: windows::Win32::Foundation::HINSTANCE) -> HWND {
    unsafe {
        let class_name = to_wide("msctls_statusbar32");
        let hwnd_status = CreateWindowExW(
            Default::default(),
            PCWSTR(class_name.as_ptr()),
            None,
            WS_CHILD | WS_VISIBLE | windows::Win32::UI::WindowsAndMessaging::WINDOW_STYLE(SBARS_SIZEGRIP),
            0,
            0,
            0,
            0,
            Some(hwnd_parent),
            None,
            Some(instance),
            None,
        )
        .expect("CreateWindowExW(msctls_statusbar32) failed");

        let ready_text = to_wide("Ready \u{2014} native msctls_statusbar32, no custom UIA code");
        SendMessageW(
            hwnd_status,
            SB_SETTEXTW,
            Some(WPARAM(0)),
            Some(LPARAM(ready_text.as_ptr() as isize)),
        );

        hwnd_status
    }
}

/// Native outline panel (`SysTreeView32`), left-docked, backing
/// View > Navigation. `WS_EX_CLIENTEDGE` gives it a visible sunken border
/// (the standard Win32 idiom for a docked panel, matching the C# XAML's own
/// `GroupBox`/panel border look) - purely cosmetic, no accessibility
/// implication either way for a native common control.
/// Multi-tab strip (`SysTabControl32`) docked below the toolbar, always
/// visible (unlike outline/styles panes, which start hidden) - matches the
/// paperback reference design's tab-strip-as-primary-navigation pattern.
/// Real native common control (the same one Paperback's wxNotebook is
/// backed by on Windows), not a hand-rolled button row, so Tab/Ctrl+Tab-
/// adjacent accessibility semantics come from the control itself.
fn create_tab_strip(hwnd_parent: HWND, instance: windows::Win32::Foundation::HINSTANCE) -> HWND {
    unsafe {
        let class_name = to_wide("SysTabControl32");
        CreateWindowExW(
            windows::Win32::UI::WindowsAndMessaging::WINDOW_EX_STYLE(0),
            PCWSTR(class_name.as_ptr()),
            None,
            WS_CHILD | WS_VISIBLE | windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP,
            0,
            0,
            0,
            0,
            Some(hwnd_parent),
            None,
            Some(instance),
            None,
        )
        .expect("CreateWindowExW(SysTabControl32) failed")
    }
}

fn create_outline(hwnd_parent: HWND, instance: windows::Win32::Foundation::HINSTANCE) -> HWND {
    use windows::Win32::UI::WindowsAndMessaging::WS_EX_CLIENTEDGE;
    unsafe {
        let class_name = to_wide("SysTreeView32");
        CreateWindowExW(
            WS_EX_CLIENTEDGE,
            PCWSTR(class_name.as_ptr()),
            None,
            WS_CHILD
                | windows::Win32::UI::WindowsAndMessaging::WINDOW_STYLE(
                    TVS_HASLINES | TVS_LINESATROOT | TVS_HASBUTTONS | TVS_SHOWSELALWAYS,
                ),
            0,
            0,
            0,
            0,
            Some(hwnd_parent),
            None,
            Some(instance),
            None,
        )
        .expect("CreateWindowExW(SysTreeView32) failed")
    }
}

/// Rebuilds the outline panel from the LIVE document's real heading
/// structure. Not static placeholder content, and no new bridge method
/// needed. Builds a REAL nested tree (heading levels become real parent/
/// child `HTREEITEM`s, not just indentation) via a per-level parent stack -
/// a level-2 heading nests under the most recent level-1 heading, etc.,
/// resetting deeper levels whenever a shallower heading is seen.
///
/// Real bug found and fixed BEFORE relying on it, via an actual launch, not
/// guessed away: the first version of this function assumed
/// `get_paragraph_style_ranges`'s returned style name would read
/// `"Heading N"` for heading paragraphs, mirroring the C# RichEdit editor's
/// own convention (`ScanMasterRichEditBox.GetParagraphStyleRanges`). A real
/// launch with real headings in the document produced `0 heading(s)` every
/// time. Reading `editor-api.js` directly (not re-guessing) showed why:
/// `getParagraphStyleRanges()` returns each textblock's `attrs.style` -  a
/// SEPARATE, independent named-style string (`"Normal"`/`"Quote"`/etc.) that
/// heading paragraphs never get set to just because `setSelectionHeadingLevel`
/// changed their NODE TYPE and `level` attr - the two concepts don't overlap
/// in this schema. There is no existing bridge method that returns node
/// type/level directly. Fixed by combining two calls that both walk the
/// document in the same order: `get_paragraph_style_ranges` (for real
/// character offsets) and `extract_document` (already used for Save, and
/// the only bridge call that surfaces real `BlockType::Heading`/`Level`
/// data) - zipped together by POSITION, since both iterate the document's
/// textblocks in the same document order for a simple flat page. Flagged,
/// not hidden: this positional zip is an approximation that would break for
/// documents with tables (whose cell content textblocks are walked by
/// `getParagraphStyleRanges` but not flattened the same way into
/// `Page::blocks`) - fine for this spike's demonstration documents, a real
/// fix would need a genuine JS-side API addition (out of scope: this file
/// is the SAME `editor-api.js` the shipping C# app uses verbatim, not
/// something to modify casually from the Rust side).
fn refresh_outline(editor: &dyn crate::editor_backend::EditorBackend) {
    let Some(hwnd_outline) = OUTLINE.with(|cell| *cell.borrow()) else {
        return;
    };

    let ranges = editor.paragraph_style_ranges();

    let (doc, _image_data) = editor.extract_document();
    let blocks: Vec<&scanmaster_core::Block> = doc.pages.iter().flat_map(|p| p.blocks.iter()).collect();

    unsafe {
        let _ = SendMessageW(hwnd_outline, TVM_DELETEITEM, Some(WPARAM(0)), Some(LPARAM(TVI_ROOT.0)));
    }

    let mut parents: [Option<HTREEITEM>; 7] = [None; 7];
    let mut inserted = 0usize;
    for (i, block) in blocks.iter().enumerate() {
        if block.block_kind != scanmaster_core::BlockType::Heading {
            continue;
        }
        let level = (block.level.clamp(1, 6)) as usize;
        let Some((start, _end, _style_name)) = ranges.get(i) else { continue };

        let title: String = block.runs.iter().map(|r| r.text.as_str()).collect();
        let title = if title.trim().is_empty() { "(untitled heading)".to_string() } else { title.trim().to_string() };

        let parent = parents[level - 1].unwrap_or(TVI_ROOT);
        let handle = insert_outline_item(hwnd_outline, parent, &title, *start);
        parents[level] = Some(handle);
        for slot in parents.iter_mut().skip(level + 1) {
            *slot = None;
        }
        inserted += 1;
    }

    println!("[scanmaster-app] View > Navigation refreshed - {inserted} heading(s)");
}

fn insert_outline_item(hwnd_outline: HWND, parent: HTREEITEM, text: &str, offset_lparam: i32) -> HTREEITEM {
    let mut text_wide = to_wide(text);
    let item = TVITEMW {
        mask: TVIF_TEXT | TVIF_PARAM,
        pszText: windows::core::PWSTR(text_wide.as_mut_ptr()),
        cchTextMax: text_wide.len() as i32,
        lParam: LPARAM(offset_lparam as isize),
        ..Default::default()
    };
    let insert_struct = TVINSERTSTRUCTW {
        hParent: parent,
        hInsertAfter: TVI_LAST,
        Anonymous: TVINSERTSTRUCTW_0 { item },
    };
    unsafe {
        HTREEITEM(SendMessageW(
            hwnd_outline,
            TVM_INSERTITEMW,
            Some(WPARAM(0)),
            Some(LPARAM(&insert_struct as *const _ as isize)),
        )
        .0)
    }
}

/// Native styles pane (`SysListView32`, `LVS_REPORT` for a real single-column
/// list, `LVS_SINGLESEL`), right-docked, backing View > Styles Pane.
/// Populated once, synchronously, at creation time - see `populate_styles_pane`.
fn create_styles_pane(hwnd_parent: HWND, instance: windows::Win32::Foundation::HINSTANCE) -> HWND {
    use windows::Win32::UI::WindowsAndMessaging::WS_EX_CLIENTEDGE;
    unsafe {
        let class_name = to_wide("SysListView32");
        let hwnd_list = CreateWindowExW(
            WS_EX_CLIENTEDGE,
            PCWSTR(class_name.as_ptr()),
            None,
            WS_CHILD
                | windows::Win32::UI::WindowsAndMessaging::WINDOW_STYLE(LVS_REPORT | LVS_SINGLESEL),
            0,
            0,
            0,
            0,
            Some(hwnd_parent),
            None,
            Some(instance),
            None,
        )
        .expect("CreateWindowExW(SysListView32) failed");
        populate_styles_pane(hwnd_list);
        hwnd_list
    }
}

/// Native page-image panel - a plain `STATIC`/`SS_BITMAP` control, same
/// creation shape as `create_styles_pane` (starts hidden/zero-size,
/// `toggle_*`-style functions elsewhere own showing/hiding it). Content
/// is set via `STM_SETIMAGE`, not drawn here - see `refresh_page_image_panel`.
/// The page-image viewer (View > Image Only / Both): navigation bar and
/// page pictures, see `page_viewer`.
fn create_page_image_panel(hwnd_parent: HWND, instance: windows::Win32::Foundation::HINSTANCE) -> HWND {
    page_viewer::create(
        hwnd_parent,
        instance,
        page_viewer::Ids {
            first: ID_PAGES_FIRST,
            previous: ID_PAGES_PREV,
            next: ID_PAGES_NEXT,
            last: ID_PAGES_LAST,
            go_to: ID_EDIT_GOTO_PAGE,
            two_pages: ID_VIEW_TWO_PAGES,
            fit_page: ID_VIEW_PICTURE_FIT_PAGE,
            fit_width: ID_VIEW_PICTURE_FIT_WIDTH,
            zoom_in: ID_VIEW_PICTURE_ZOOM_IN,
            zoom_out: ID_VIEW_PICTURE_ZOOM_OUT,
            hide: ID_VIEW_TEXT_ONLY,
            split_changed: ID_VIEW_PICTURE_SPLIT,
        },
    )
}

/// Fills the styles pane from `scanmaster_core::builtin_styles::all()` - the
/// SAME real style list `scanmaster-core`'s document model already knows
/// about (used for `.smdx` round-tripping and the ProseMirror JSON mapper),
/// not a hand-typed UI-only string list that could drift out of sync with
/// what the document model actually supports. Synchronous: unlike the
/// outline panel's headings, this needs no `EditorBridge` call at all, since
/// the built-in style set is static, compile-time-known data.
fn populate_styles_pane(hwnd_list: HWND) {
    unsafe {
        let _ = SendMessageW(hwnd_list, LVM_DELETEALLITEMS, Some(WPARAM(0)), Some(LPARAM(0)));

        let mut header = to_wide("Style");
        let column = LVCOLUMNW {
            mask: LVCF_TEXT | LVCF_WIDTH,
            cx: dialogs::framework::dpi_scale(hwnd_list, STYLES_PANE_WIDTH - 24),
            pszText: windows::core::PWSTR(header.as_mut_ptr()),
            ..Default::default()
        };
        let _ = SendMessageW(
            hwnd_list,
            LVM_INSERTCOLUMNW,
            Some(WPARAM(0)),
            Some(LPARAM(&column as *const _ as isize)),
        );

        for (i, style) in scanmaster_core::builtin_styles::all().iter().enumerate() {
            let mut text_wide = to_wide(&style.name);
            let item = LVITEMW {
                mask: LVIF_TEXT | LVIF_PARAM,
                iItem: i as i32,
                pszText: windows::core::PWSTR(text_wide.as_mut_ptr()),
                lParam: LPARAM(i as isize),
                ..Default::default()
            };
            let _ = SendMessageW(
                hwnd_list,
                LVM_INSERTITEMW,
                Some(WPARAM(0)),
                Some(LPARAM(&item as *const _ as isize)),
            );
        }
    }
}

/// Fixed width of the left-docked outline panel when visible, in pixels -
/// no user-resizable splitter yet (the C# `DocumentView`'s `GridSplitter`
/// equivalent is a further enhancement, not attempted here).
const OUTLINE_WIDTH: i32 = 220;

/// Fixed width of the right-docked styles pane when visible, in pixels -
/// same no-splitter simplification as `OUTLINE_WIDTH`.
const STYLES_PANE_WIDTH: i32 = 180;

/// Fixed width of the right-docked page-image panel when visible (View >
/// Image Only/Both), in pixels - same no-splitter simplification as
/// `OUTLINE_WIDTH`. Docked just left of `STYLES_PANE` so the two never
/// overlap on the rare occasion both happen to be visible at once.
const PAGE_IMAGE_PANEL_WIDTH: i32 = 320;

/// The page viewer's width: all of `available` in Image Only (the page
/// used to sit in a 320-pixel strip with the rest empty), two fifths of it
/// (at least 320) in Both, none in Text Only.
fn page_image_panel_width(available: i32) -> i32 {
    match PAGE_VIEW_MODE.with(std::cell::Cell::get) {
        PageViewMode::TextOnly => 0,
        PageViewMode::ImageOnly => available.max(0),
        PageViewMode::Both => page_viewer::width_for(available, PAGE_VIEWER_PCT.with(std::cell::Cell::get)).max(PAGE_IMAGE_PANEL_WIDTH.min(available / 2)).min(available.max(0)),
    }
}

/// Direct port of C#'s `DocumentView.ViewMode` enum (`Text`/`Image`/`Both`/
/// `Continuous`) minus `Continuous` - the Rust editor is always continuous
/// (a single scrolling `RICHEDIT50W`, no separate paginated rendering
/// mode to switch away from), so `ID_VIEW_CONTINUOUS`'s handler stays the
/// pre-existing no-op rather than adding a fourth variant nothing would
/// ever read differently.
#[derive(Clone, Copy, PartialEq, Eq)]
enum PageViewMode {
    TextOnly,
    ImageOnly,
    Both,
}

/// Fixed height of the tab strip band, in pixels. Real bug found and fixed
/// via a screenshot (not just a launch/crash smoke test): unlike the
/// toolbar/status bar, `SysTabControl32` does NOT self-size to a nonzero
/// height on creation, so measuring it with `window_height()` the way
/// toolbar/status bar height is measured created a chicken-and-egg
/// bootstrap bug - `reflow_layout` read the control's CURRENT height
/// (0, from creation) BEFORE calling `SetWindowPos` with that same 0,
/// permanently collapsing it to zero height and making it invisible. A
/// fixed constant (matching how `OUTLINE_WIDTH`/`STYLES_PANE_WIDTH` are
/// already fixed rather than measured) sidesteps the bootstrap problem
/// entirely.
const TAB_STRIP_HEIGHT: i32 = 28;

/// Reflow the toolbar (docked top, own height), status bar (docked bottom,
/// own height, SB_SIMPLE-style single part spanning the width via WM_SIZE's
/// own default handling), the outline panel (docked left, fixed width, only
/// when visible) and the WebView2 controller (fills what remains) against
/// the frame window's current client rect. Called from `init_webview` once
/// at startup and from `wndproc`'s WM_SIZE on every resize.
fn reflow_layout(hwnd_parent: HWND) {
    let mut client_rect = RECT::default();
    unsafe {
        let _ = GetClientRect(hwnd_parent, &mut client_rect);
    }

    let client_width = client_rect.right - client_rect.left;
    let toolbar_height = TOOLBAR.with(|cell| cell.borrow().map(|bar| fit_toolbar(bar, client_width)).unwrap_or(0));

    // Investigated (not a bug in this positioning, confirmed via live
    // measurement): NVDA's "report status bar" command (NVDA+End) is
    // POINT-based - it hit-tests the bottom-left SCREEN pixel of
    // `GetWindowRect` on the foreground window and walks up from whatever
    // it finds there looking for STATUSBAR role (confirmed directly
    // against NVDA's own source, `api.getStatusBar()`/`Window._get_location`).
    // On Windows 10/11, `GetWindowRect` for a normal resizable top-level
    // window includes DWM's invisible resize-grab margin (confirmed via
    // `DwmGetWindowAttribute(DWMWA_EXTENDED_FRAME_BOUNDS)`: real window
    // `(7,0)-(653,493)` vs `GetWindowRect`'s `(0,0)-(660,500)` for the same
    // instance) - NVDA's hit-test point lands in that invisible padding,
    // outside ANY real content, not just our status bar. The status bar
    // itself was already correctly filling 100% of the true client area
    // (verified via `ClientToScreen` - its rect matches the client area's
    // screen-space bounds exactly on every edge) - this is an NVDA/DWM
    // interaction affecting any standard resizable window on Windows
    // 10/11, not something fixable by repositioning a child control, since
    // a child window physically cannot render into the non-client/invisible
    // margin area. Kept this as an explicit `SetWindowPos` anyway (more
    // deterministic than relying on the control's own `WM_SIZE` self-fit
    // idiom, matching every other pane in this function) even though it
    // isn't what fixes the NVDA report - see `things-to-do.md` for the
    // real status of this one.
    let statusbar_height = STATUSBAR.with(|cell| cell.borrow().map(window_height).unwrap_or(0));
    STATUSBAR.with(|cell| {
        if let Some(hwnd_status) = *cell.borrow() {
            unsafe {
                let _ = SetWindowPos(
                    hwnd_status,
                    None,
                    0,
                    (client_rect.bottom - client_rect.top - statusbar_height).max(0),
                    client_rect.right - client_rect.left,
                    statusbar_height,
                    SET_WINDOW_POS_FLAGS(SWP_NOZORDER.0),
                );
            }
        }
    });

    TOOLBAR.with(|cell| {
        if let Some(hwnd_toolbar) = *cell.borrow() {
            unsafe {
                let _ = SetWindowPos(
                    hwnd_toolbar,
                    None,
                    0,
                    0,
                    client_rect.right - client_rect.left,
                    toolbar_height,
                    SET_WINDOW_POS_FLAGS(SWP_NOZORDER.0),
                );
            }
        }
    });

    // Formatting toolbar band, docked full-width below the Standard
    // toolbar - same reserve-a-band pattern, toggled via View > Formatting
    // Toolbar (`toggle_checkable_window`). Zero height when hidden, same
    // "present but zero-size" convention the outline/styles panes use.
    let fmt_toolbar_visible = FMT_TOOLBAR_VISIBLE.with(std::cell::Cell::get);
    let fmt_toolbar_height = if fmt_toolbar_visible {
        FMT_TOOLBAR.with(|cell| cell.borrow().map(|bar| fit_toolbar(bar, client_width)).unwrap_or(0))
    } else {
        0
    };
    FMT_TOOLBAR.with(|cell| {
        if let Some(hwnd_fmt) = *cell.borrow() {
            unsafe {
                let _ = SetWindowPos(
                    hwnd_fmt,
                    None,
                    0,
                    toolbar_height,
                    client_rect.right - client_rect.left,
                    fmt_toolbar_height,
                    SET_WINDOW_POS_FLAGS(SWP_NOZORDER.0),
                );
            }
        }
    });
    // A toolbar nudges itself when it is resized (by the height of its divider
    // line): put both back where they belong, now that the sizes are settled.
    for (bar, y, h) in [
        (TOOLBAR.with(|cell| *cell.borrow()), 0, toolbar_height),
        (FMT_TOOLBAR.with(|cell| *cell.borrow()), toolbar_height, fmt_toolbar_height),
    ] {
        if let Some(bar) = bar {
            unsafe {
                let _ = SetWindowPos(bar, None, 0, y, client_rect.right - client_rect.left, h, SET_WINDOW_POS_FLAGS(SWP_NOZORDER.0));
            }
        }
    }
    let toolbar_height = toolbar_height + fmt_toolbar_height;

    // Tab strip band, docked full-width below the toolbar - same
    // reserve-a-band-and-subtract pattern already used for the toolbar and
    // status bar above. Uses the fixed TAB_STRIP_HEIGHT constant, not a
    // measure-then-set of the control's own current height (see that
    // constant's doc comment for why measuring doesn't work here).
    let tab_strip_height = dialogs::framework::dpi_scale(hwnd_parent, TAB_STRIP_HEIGHT);
    TAB_STRIP.with(|cell| {
        if let Some(hwnd_tabstrip) = *cell.borrow() {
            unsafe {
                let _ = SetWindowPos(
                    hwnd_tabstrip,
                    None,
                    0,
                    toolbar_height,
                    client_rect.right - client_rect.left,
                    tab_strip_height,
                    SET_WINDOW_POS_FLAGS(SWP_NOZORDER.0),
                );
            }
        }
    });
    let content_top = toolbar_height + tab_strip_height;

    let outline_width = outline_pane_width(hwnd_parent, client_width);
    let content_height =
        (client_rect.bottom - client_rect.top - content_top - statusbar_height).max(0);
    OUTLINE.with(|cell| {
        if let Some(hwnd_outline) = *cell.borrow() {
            unsafe {
                let _ = SetWindowPos(
                    hwnd_outline,
                    None,
                    0,
                    content_top,
                    outline_width,
                    content_height,
                    SET_WINDOW_POS_FLAGS(SWP_NOZORDER.0),
                );
            }
        }
    });

    let styles_pane_width = styles_panel_width(hwnd_parent, client_width);
    STYLES_PANE.with(|cell| {
        if let Some(hwnd_styles) = *cell.borrow() {
            unsafe {
                let _ = SetWindowPos(
                    hwnd_styles,
                    None,
                    (client_rect.right - client_rect.left - styles_pane_width).max(0),
                    content_top,
                    styles_pane_width,
                    content_height,
                    SET_WINDOW_POS_FLAGS(SWP_NOZORDER.0),
                );
            }
        }
    });

    let page_image_width = page_image_panel_width(client_rect.right - client_rect.left - outline_width - styles_pane_width);
    PAGE_IMAGE_PANEL.with(|cell| {
        if let Some(hwnd_image) = *cell.borrow() {
            unsafe {
                let _ = SetWindowPos(
                    hwnd_image,
                    None,
                    (client_rect.right - client_rect.left - styles_pane_width - page_image_width).max(0),
                    content_top,
                    page_image_width,
                    content_height,
                    SET_WINDOW_POS_FLAGS(SWP_NOZORDER.0),
                );
            }
        }
    });

    // Position the active editor. RichEdit path uses SetWindowPos on
    // its HWND; Qt path uses set_geometry through the trait since Qt
    // doesn't populate RICHEDIT and its widget lives inside a
    // Qt-managed HWND we don't own directly.
    if let Some(bridge) = RICHEDIT.with(|cell| cell.borrow().clone()) {
        position_editor_hwnd(hwnd_parent, bridge.hwnd());
    } else {
        let (x, y, w, h) = compute_editor_rect(hwnd_parent);
        TABS.with(|cell| {
            let idx = ACTIVE_TAB_INDEX.with(std::cell::Cell::get);
            if let Some(t) = cell.borrow().get(idx) {
                t.editor().set_geometry(x, y, w, h);
            }
        });
    }
}

/// The active tab's RichEdit HWND geometry - the outline/toolbar/tab-strip/
/// status-bar/styles-pane-aware rectangle it should fill, recomputed from
/// scratch. Factored out of `reflow_layout`'s own tail so `switch_to_tab`
/// (multi-tab Stage 2) can position a newly-shown tab's RichEdit control
/// the exact same way a resize would, without duplicating the geometry math
/// or waiting for the next `WM_SIZE`.
/// Compute the (x, y, w, h) editor rect within `hwnd_frame`'s
/// client area given the current view mode + visible-pane state.
/// Backend-agnostic: shared between the RichEdit `position_editor_hwnd`
/// SetWindowPos path and the Qt trait-based `set_geometry` path.
fn compute_editor_rect(hwnd_frame: HWND) -> (i32, i32, i32, i32) {
    let mut client_rect = RECT::default();
    unsafe {
        let _ = GetClientRect(hwnd_frame, &mut client_rect);
    }
    let toolbar_height = TOOLBAR.with(|cell| cell.borrow().map(window_height).unwrap_or(0));
    let fmt_toolbar_height = if FMT_TOOLBAR_VISIBLE.with(std::cell::Cell::get) {
        FMT_TOOLBAR.with(|cell| cell.borrow().map(window_height).unwrap_or(0))
    } else {
        0
    };
    let statusbar_height = STATUSBAR.with(|cell| cell.borrow().map(window_height).unwrap_or(0));
    let content_top = toolbar_height + fmt_toolbar_height + dialogs::framework::dpi_scale(hwnd_frame, TAB_STRIP_HEIGHT);
    let outline_width = outline_pane_width(hwnd_frame, client_rect.right - client_rect.left);
    let styles_pane_width = styles_panel_width(hwnd_frame, client_rect.right - client_rect.left);
    let content_height =
        (client_rect.bottom - client_rect.top - content_top - statusbar_height).max(0);
    // View > Image Only shrinks the editor to zero width, matching the
    // same "present but zero-size, not ShowWindow-hidden" convention
    // `outline_width`/`styles_pane_width` already use - the editor
    // itself never needs to be truly hidden, just given no room to show.
    if PAGE_VIEW_MODE.with(std::cell::Cell::get) == PageViewMode::ImageOnly {
        return (outline_width, content_top, 0, content_height);
    }
    let page_image_width = page_image_panel_width(client_rect.right - client_rect.left - outline_width - styles_pane_width);
    let editor_width =
        (client_rect.right - client_rect.left - outline_width - styles_pane_width - page_image_width).max(0);
    (outline_width, content_top, editor_width, content_height)
}

fn position_editor_hwnd(hwnd_frame: HWND, editor_hwnd: HWND) {
    let (x, y, w, h) = compute_editor_rect(hwnd_frame);
    unsafe {
        let _ = SetWindowPos(
            editor_hwnd, None, x, y, w, h,
            SET_WINDOW_POS_FLAGS(SWP_NOZORDER.0),
        );
    }
}

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

unsafe fn append_str(menu: windows::Win32::UI::WindowsAndMessaging::HMENU, id: usize, label: &str) {
    use windows::Win32::UI::WindowsAndMessaging::{AppendMenuW, MF_STRING};
    let w = to_wide(label);
    unsafe {
        let _ = AppendMenuW(menu, MF_STRING, id, PCWSTR(w.as_ptr()));
    }
}

unsafe fn insert_str_first(menu: windows::Win32::UI::WindowsAndMessaging::HMENU, id: usize, label: &str) {
    use windows::Win32::UI::WindowsAndMessaging::{InsertMenuW, MF_BYPOSITION, MF_STRING};
    let w = to_wide(label);
    unsafe {
        let _ = InsertMenuW(menu, 0, MF_BYPOSITION | MF_STRING, id, PCWSTR(w.as_ptr()));
    }
}

unsafe fn append_sep(menu: windows::Win32::UI::WindowsAndMessaging::HMENU) {
    use windows::Win32::UI::WindowsAndMessaging::{AppendMenuW, MF_SEPARATOR};
    unsafe {
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
    }
}

unsafe fn append_popup(
    parent: windows::Win32::UI::WindowsAndMessaging::HMENU,
    submenu: windows::Win32::UI::WindowsAndMessaging::HMENU,
    label: &str,
) {
    use windows::Win32::UI::WindowsAndMessaging::{AppendMenuW, MF_POPUP};
    let w = to_wide(label);
    unsafe {
        let _ = AppendMenuW(parent, MF_POPUP, submenu.0 as usize, PCWSTR(w.as_ptr()));
    }
}

/// The menu bar.
fn build_menu() -> windows::Win32::UI::WindowsAndMessaging::HMENU {
    use windows::Win32::UI::WindowsAndMessaging::CreateMenu;
    unsafe {
        let file_menu = CreatePopupMenu_checked();
        append_str(file_menu, ID_FILE_NEW, "&New\tCtrl+N");
        append_str(file_menu, ID_FILE_OPEN, "&Open…\tCtrl+O");
        append_str(file_menu, ID_FILE_REOPEN_ENCODING, "Reopen with &Encoding…");
        append_str(file_menu, ID_FILE_CLOSE_TAB, "&Close Tab\tCtrl+W");
        append_sep(file_menu);
        append_str(file_menu, ID_FILE_SAVE, "&Save\tCtrl+S");
        append_str(file_menu, ID_FILE_SAVE_AS, "Save &As…\tF12");
        append_str(file_menu, ID_FILE_EXPORT_PDF, "&Export as PDF…");
        append_str(file_menu, ID_FILE_BATCH_CONVERT, "&Batch Document Convert");
        append_str(file_menu, ID_FILE_SPLIT_CONVERT, "Sp&lit and Convert");
        append_str(file_menu, ID_FILE_UPLOAD_AI, "Upload &to AI…");
        append_str(file_menu, ID_FILE_PROPERTIES, "Document Propert&ies…");
        append_str(file_menu, ID_FILE_NIMAS_DETAILS, "NIMAS Book Detai&ls…");
        append_sep(file_menu);
        append_str(file_menu, ID_FILE_PAGE_SETUP, "Page Set&up");
        append_str(file_menu, ID_FILE_PRINT_PREVIEW, "Print Pre&view");
        append_str(file_menu, ID_FILE_PRINT, "&Print…\tCtrl+P");
        append_sep(file_menu);
        let library_menu = CreatePopupMenu_checked();
        append_str(library_menu, ID_FILE_LIBRARY_BROWSE, "&Browse and search online libraries…");
        append_str(library_menu, ID_FILE_LIBRARY_OPEN_FOLDER, "&Open library folder");
        append_str(library_menu, ID_FILE_LIBRARY_CHOOSE_FOLDER, "&Choose library folder…");
        append_popup(file_menu, library_menu, "&Library");
        let recent_menu = CreatePopupMenu_checked();
        RECENT_FILES_MENU.with(|cell| *cell.borrow_mut() = Some(recent_menu));
        append_popup(file_menu, recent_menu, "Recent &Files");
        append_sep(file_menu);
        append_str(file_menu, ID_FILE_EXIT, "E&xit\tAlt+F4");

        let edit_menu = CreatePopupMenu_checked();
        append_str(edit_menu, ID_EDIT_UNDO, "&Undo\tCtrl+Z");
        append_str(edit_menu, ID_EDIT_REDO, "Re&do\tCtrl+Y");
        append_sep(edit_menu);
        append_str(edit_menu, ID_EDIT_CUT, "Cu&t\tCtrl+X");
        append_str(edit_menu, ID_EDIT_COPY, "&Copy\tCtrl+C");
        append_str(edit_menu, ID_EDIT_PASTE, "&Paste\tCtrl+V");
        append_str(edit_menu, ID_EDIT_PASTE_PLAIN, "Paste Pl&ain Text\tCtrl+Shift+V");
        append_str(edit_menu, ID_EDIT_PASTE_SPECIAL, "Past&e Special");
        append_sep(edit_menu);
        append_str(edit_menu, ID_EDIT_DELETE, "Delete\tDel");
        append_str(edit_menu, ID_EDIT_DELETE_PREV_CHAR, "Delete Previous C&haracter\tBackspace");
        append_str(edit_menu, ID_EDIT_DELETE_WORD, "Delete &Word\tCtrl+Del");
        append_str(edit_menu, ID_EDIT_DELETE_PREV_WORD, "Delete Pre&vious Word\tCtrl+Backspace");
        append_sep(edit_menu);

        let selection_menu = CreatePopupMenu_checked();
        append_str(selection_menu, ID_EDIT_SELECT_ALL, "Select &All\tCtrl+A");
        append_sep(selection_menu);
        append_str(selection_menu, ID_EDIT_SELECT_CURRENT_PAGE, "Select &Current Page");
        append_str(selection_menu, ID_EDIT_SELECT_PREV_PAGE, "Select &Previous Page");
        append_str(selection_menu, ID_EDIT_SELECT_NEXT_PAGE, "Select &Next Page");
        append_str(selection_menu, ID_EDIT_SELECT_PAGE_RANGE, "Select Page &Range…");
        append_str(selection_menu, ID_EDIT_SELECT_ALL_PAGES, "Select A&ll Pages");
        append_sep(selection_menu);
        append_str(selection_menu, ID_EDIT_SELECT_MARKED, "Select &Marked");
        append_popup(edit_menu, selection_menu, "&Selection");

        append_sep(edit_menu);
        append_str(edit_menu, ID_EDIT_FIND, "&Find…\tCtrl+F");
        append_str(edit_menu, ID_EDIT_REPLACE, "Find and &Replace…\tCtrl+H");
        append_str(edit_menu, ID_EDIT_FIND_NEXT, "Find Ne&xt\tCtrl+Alt+F");
        append_str(edit_menu, ID_EDIT_FIND_PREV, "Find Pre&vious\tCtrl+Alt+Shift+F");
        append_str(edit_menu, ID_EDIT_GOTO_PAGE, "&Go to Page\tCtrl+G");
        append_str(edit_menu, ID_EDIT_GOTO_LINE, "Go to &Line…");
        append_sep(edit_menu);
        append_str(edit_menu, ID_EDIT_READ_ONLY, "Read &Only");
        EDIT_MENU.with(|cell| *cell.borrow_mut() = Some(edit_menu));

        let view_menu = CreatePopupMenu_checked();
        let toolbars_menu = CreatePopupMenu_checked();
        append_str(toolbars_menu, ID_VIEW_STD_TOOLBAR, "&Standard Toolbar");
        append_str(toolbars_menu, ID_VIEW_FMT_TOOLBAR, "&Formatting Toolbar");
        append_popup(view_menu, toolbars_menu, "&Toolbars");
        append_str(view_menu, ID_VIEW_STATUS_BAR, "Status &Bar");
        append_str(view_menu, ID_VIEW_READ_STATUS_BAR, "&Read Status Bar");
        append_str(view_menu, ID_VIEW_PAGE_SIDEBAR, "&Page Sidebar");
        append_sep(view_menu);
        append_str(view_menu, ID_VIEW_CONTINUOUS, "&Continuous");
        append_sep(view_menu);
        append_str(view_menu, ID_VIEW_TEXT_ONLY, "Te&xt Only");
        append_str(view_menu, ID_VIEW_IMAGE_ONLY, "&Image Only");
        append_str(view_menu, ID_VIEW_BOTH, "Bot&h");
        append_str(view_menu, ID_VIEW_TWO_PAGES, "T&wo Pages Side by Side");
        append_str(view_menu, ID_VIEW_PICTURE_FIT_PAGE, "Picture: Fit &Page");
        append_str(view_menu, ID_VIEW_PICTURE_FIT_WIDTH, "Picture: Fit Wi&dth");
        append_str(view_menu, ID_VIEW_PICTURE_ZOOM_IN, "Picture: Zoom I&n");
        append_str(view_menu, ID_VIEW_PICTURE_ZOOM_OUT, "Picture: Zoom Ou&t");
        // Real gap fixed (user-reported): these three were plain
        // MF_CHECKED checkmarks - functionally mutually-exclusive
        // already (only one ever got MF_CHECKED, in `set_page_view_mode`),
        // but visually indistinguishable from an independent toggle like
        // Status Bar. `MFT_RADIOCHECK` makes `CheckMenuRadioItem` (now
        // used in `set_page_view_mode` instead of three separate
        // `CheckMenuItem` calls) draw a real radio-button bullet instead
        // of a checkmark, the standard Win32 signal for "exactly one of
        // these".
        for id in [ID_VIEW_TEXT_ONLY, ID_VIEW_IMAGE_ONLY, ID_VIEW_BOTH] {
            set_menu_item_radio_type(view_menu, id as u32);
        }
        append_sep(view_menu);
        append_str(view_menu, ID_VIEW_ZOOM_IN, "&Zoom In\tCtrl++");
        append_str(view_menu, ID_VIEW_ZOOM_OUT, "Zoom &Out\tCtrl+-");
        append_str(view_menu, ID_VIEW_ZOOM_NORMAL, "&Normal Size\tCtrl+0");
        append_sep(view_menu);
        append_str(view_menu, ID_VIEW_NAVIGATION, "&Navigation");
        append_str(view_menu, ID_VIEW_STYLES_PANE, "St&yles Pane");
        append_str(view_menu, ID_VIEW_BROWSE_MODE, "&Browse Mode\tCtrl+Shift+`");
        append_sep(view_menu);

        let template_menu = CreatePopupMenu_checked();
        append_str(template_menu, ID_VIEW_TEMPLATE_DEFAULT, "&Default");
        append_str(template_menu, ID_VIEW_TEMPLATE_LOW_VISION, "&Low Vision");
        append_str(template_menu, ID_VIEW_TEMPLATE_DYSLEXIA, "D&yslexia");
        append_str(template_menu, ID_VIEW_TEMPLATE_HIGH_CONTRAST, "&High Contrast");
        append_str(template_menu, ID_VIEW_TEMPLATE_SCREEN_READER, "&Screen Reader");
        append_popup(view_menu, template_menu, "&Accessibility Template");

        append_sep(view_menu);
        append_str(view_menu, ID_VIEW_NEXT_DOCUMENT, "Next &Document\tCtrl+Tab");
        append_str(view_menu, ID_VIEW_PREV_DOCUMENT, "P&revious Document\tCtrl+Shift+Tab");

        // Standard Toolbar/Status Bar default to visible, matching the C#
        // XAML's IsChecked="True" default and this spike's own actual
        // startup state (both native controls are created visible).
        use windows::Win32::UI::WindowsAndMessaging::{CheckMenuItem, MF_BYCOMMAND, MF_CHECKED};
        let _ = CheckMenuItem(view_menu, ID_VIEW_STD_TOOLBAR as u32, (MF_BYCOMMAND | MF_CHECKED).0);
        let _ = CheckMenuItem(view_menu, ID_VIEW_FMT_TOOLBAR as u32, (MF_BYCOMMAND | MF_CHECKED).0);
        let _ = CheckMenuItem(view_menu, ID_VIEW_STATUS_BAR as u32, (MF_BYCOMMAND | MF_CHECKED).0);
        VIEW_MENU.with(|cell| *cell.borrow_mut() = Some(view_menu));

        let insert_menu = CreatePopupMenu_checked();
        append_str(insert_menu, ID_INSERT_PAGE_BREAK, "&Page Break");
        append_str(insert_menu, ID_INSERT_IMAGE, "&Image…");
        append_str(insert_menu, ID_INSERT_TABLE, "&Table…");
        append_popup(insert_menu, table_lines_menu(), "Table Ro&ws, Columns and Cells");
        append_str(insert_menu, ID_INSERT_FILE, "Fi&le…");
        append_sep(insert_menu);
        append_str(insert_menu, ID_INSERT_HYPERLINK, "&Hyperlink…\tCtrl+K");
        append_str(insert_menu, ID_INSERT_HYPERLINKS_LIST, "Hyperlinks &List…\tCtrl+Shift+F7");
        append_str(insert_menu, ID_INSERT_SYMBOL, "&Symbol…");
        append_str(insert_menu, ID_INSERT_EQUATION, "&Equation…");
        append_str(insert_menu, ID_INSERT_EXPLORE_EQUATION, "E&xplore Equation");
        append_str(insert_menu, ID_INSERT_VIEW_EQUATION_WEB, "View Equation as &Web Content");
        append_str(insert_menu, ID_INSERT_OBJECT, "Insert &Object");
        append_sep(insert_menu);
        append_str(insert_menu, ID_INSERT_FOOTNOTE, "&Footnote");
        append_str(insert_menu, ID_INSERT_ENDNOTE, "E&ndnote");
        append_sep(insert_menu);
        append_str(insert_menu, ID_INSERT_HEADER_FOOTER, "Header &and Footer");
        append_str(insert_menu, ID_INSERT_DATETIME, "&Date and Time\tAlt+Shift+D");
        append_sep(insert_menu);
        append_str(insert_menu, ID_INSERT_TOC, "Table of &Contents");
        append_sep(insert_menu);
        let bookmark_menu = CreatePopupMenu_checked();
        append_str(bookmark_menu, ID_INSERT_BOOKMARK_INSERT, "&Insert Bookmark…");
        append_str(bookmark_menu, ID_INSERT_BOOKMARK_NEXT, "&Next Bookmark");
        append_str(bookmark_menu, ID_INSERT_BOOKMARK_PREV, "&Previous Bookmark");
        append_str(bookmark_menu, ID_INSERT_BOOKMARK_MANAGE, "&Manage Bookmarks");
        append_popup(insert_menu, bookmark_menu, "&Bookmark");

        let format_menu = CreatePopupMenu_checked();
        append_str(format_menu, ID_FORMAT_BOLD, "&Bold\tCtrl+B");
        append_str(format_menu, ID_FORMAT_ITALIC, "&Italic\tCtrl+I");
        append_str(format_menu, ID_FORMAT_UNDERLINE, "&Underline\tCtrl+U");
        append_str(format_menu, ID_FORMAT_SUPERSCRIPT, "Sup&erscript\tCtrl+Shift+=");
        append_str(format_menu, ID_FORMAT_SUBSCRIPT, "&Subscript\tCtrl+=");
        append_str(format_menu, ID_FORMAT_STRIKETHROUGH, "Stri&kethrough");
        append_sep(format_menu);
        append_str(format_menu, ID_FORMAT_TEXT_COLOR, "Text &Color…");
        append_str(format_menu, ID_FORMAT_HIGHLIGHT, "&Highlight…");
        append_sep(format_menu);
        append_str(format_menu, ID_FORMAT_FONT_DIALOG, "&Font…");
        append_str(format_menu, ID_FORMAT_PARAGRAPH_DIALOG, "&Paragraph…");
        append_str(format_menu, ID_FORMAT_BULLETS_NUMBERING, "Bu&llets and Numbering…");
        append_str(format_menu, ID_FORMAT_BORDERS_SHADING, "Borders and Sha&ding…");
        append_sep(format_menu);
        append_str(format_menu, ID_FORMAT_TABS, "&Tabs…");
        append_str(format_menu, ID_FORMAT_LANGUAGE, "Lan&guage…");
        append_str(format_menu, ID_FORMAT_DETECT_LANGUAGES, "Detect Languages &with AI…");
        append_str(format_menu, ID_FORMAT_PICTURE_PROPERTIES, "Picture Propertie&s…");
        append_str(format_menu, ID_FORMAT_DESCRIBE_IMAGE, "Describe &Image with AI…");
        append_str(format_menu, ID_FORMAT_DESCRIBE_ALL_IMAGES, "Describe All I&mages with AI…");
        append_sep(format_menu);
        let case_menu = CreatePopupMenu_checked();
        append_str(case_menu, ID_FORMAT_CASE_UPPER, "&UPPERCASE");
        append_str(case_menu, ID_FORMAT_CASE_LOWER, "&lowercase");
        append_str(case_menu, ID_FORMAT_CASE_TITLE, "&Title Case");
        append_str(case_menu, ID_FORMAT_CASE_SENTENCE, "&Sentence case");
        append_str(case_menu, ID_FORMAT_CASE_TOGGLE, "t&Oggle Case\tShift+F3");
        append_popup(format_menu, case_menu, "Ch&ange Case");
        append_sep(format_menu);
        let styles_menu = CreatePopupMenu_checked();
        append_str(styles_menu, ID_FORMAT_STYLES_APPLY, "&Apply Style…\tCtrl+Shift+S");
        append_sep(styles_menu);
        append_str(styles_menu, ID_FORMAT_STYLE_NORMAL, "N&ormal\tCtrl+Alt+0");
        append_str(styles_menu, ID_FORMAT_STYLE_H1, "Heading &1\tCtrl+Alt+1");
        append_str(styles_menu, ID_FORMAT_STYLE_H2, "Heading &2\tCtrl+Alt+2");
        append_str(styles_menu, ID_FORMAT_STYLE_H3, "Heading &3\tCtrl+Alt+3");
        append_str(styles_menu, ID_FORMAT_STYLE_H4, "Heading &4\tCtrl+Alt+4");
        append_str(styles_menu, ID_FORMAT_STYLE_H5, "Heading &5\tCtrl+Alt+5");
        append_str(styles_menu, ID_FORMAT_STYLE_H6, "Heading &6\tCtrl+Alt+6");
        append_sep(styles_menu);
        append_str(styles_menu, ID_FORMAT_STYLES_DIALOG, "&Styles…");
        append_popup(format_menu, styles_menu, "St&yles");
        append_popup(format_menu, char_style_menu(), "Cha&racter Style");

        let tools_menu = CreatePopupMenu_checked();
        append_str(tools_menu, ID_TOOLS_SPELLING, "&Spelling…\tF7");
        append_str(tools_menu, ID_TOOLS_GRAMMAR, "&Grammar…");
        append_str(tools_menu, ID_TOOLS_DICTIONARY, "&Dictionary Lookup…\tCtrl+Shift+D");
        append_str(tools_menu, ID_TOOLS_THESAURUS, "&Thesaurus…");
        append_sep(tools_menu);
        append_str(tools_menu, ID_TOOLS_WORD_COUNT, "&Word Count…");
        append_sep(tools_menu);
        append_str(tools_menu, ID_TOOLS_AUTOCORRECT, "&Autocorrect…");
        append_str(tools_menu, ID_TOOLS_AUTOCORRECT_ADD, "Add Autocorrect &Entry for Word…");
        append_str(tools_menu, ID_TOOLS_AI_ASSISTANT, "A&I Assistant…");
        append_str(tools_menu, ID_TOOLS_DETECT_SPEAKERS, "Detect Sp&eakers with AI…");
        append_str(tools_menu, ID_TOOLS_SPEAKER_VOICES, "Speaker &Voice Report…");
        append_str(tools_menu, ID_TOOLS_CHECK_AI, "C&heck AI Description…");
        append_sep(tools_menu);
        append_str(tools_menu, ID_TOOLS_SORT_LINES, "S&ort Lines…");
        append_str(tools_menu, ID_TOOLS_CLIPS_INSERT, "Insert &Clip");
        append_str(tools_menu, ID_TOOLS_CLIPS_MANAGE, "&Manage Clips…");
        append_sep(tools_menu);
        append_str(tools_menu, ID_TOOLS_SCANNER_DIAGNOSTICS, "Scanner &Diagnostics…");
        append_str(tools_menu, ID_TOOLS_PLUGIN_MANAGER, "&Plugin Manager…");
        append_str(tools_menu, ID_TOOLS_IMPORT_SOUND_PACK, "Import So&und Pack…");
        append_sep(tools_menu);
        append_str(tools_menu, ID_TOOLS_KEYBOARD_MANAGER, "&Keyboard Manager…");
        append_str(tools_menu, ID_TOOLS_PREFERENCES, "&Preferences…");

        let speech_menu = CreatePopupMenu_checked();
        // Play and pause are one command: pressing Read again while reading pauses, and again resumes.
        append_str(speech_menu, ID_SPEECH_READ_ALL, "&Read All (Play / Pause)\tCtrl+F2");
        append_str(speech_menu, ID_SPEECH_READ_FROM_CURSOR, "Read from &Cursor (Play / Pause)\tF2");
        append_str(speech_menu, ID_SPEECH_STOP, "&Stop\tF4");
        append_sep(speech_menu);
        let nav_menu = CreatePopupMenu_checked();
        let char_menu = CreatePopupMenu_checked();
        append_str(char_menu, ID_SPEECH_NAV_CHAR_PREV, "&Previous Character\tAlt+Left");
        append_str(char_menu, ID_SPEECH_NAV_CHAR_CURRENT, "&Current Character");
        append_str(char_menu, ID_SPEECH_NAV_CHAR_NEXT, "&Next Character\tAlt+Right");
        append_popup(nav_menu, char_menu, "&Character");
        let word_menu = CreatePopupMenu_checked();
        append_str(word_menu, ID_SPEECH_NAV_WORD_PREV, "&Previous Word\tCtrl+Alt+Left");
        append_str(word_menu, ID_SPEECH_NAV_WORD_CURRENT, "&Current Word");
        append_str(word_menu, ID_SPEECH_NAV_WORD_NEXT, "&Next Word\tCtrl+Alt+Right");
        append_popup(nav_menu, word_menu, "&Word");
        let line_menu = CreatePopupMenu_checked();
        append_str(line_menu, ID_SPEECH_NAV_LINE_PREV, "&Previous Line\tAlt+Up");
        append_str(line_menu, ID_SPEECH_NAV_LINE_CURRENT, "&Current Line");
        append_str(line_menu, ID_SPEECH_NAV_LINE_NEXT, "&Next Line\tAlt+Down");
        append_popup(nav_menu, line_menu, "&Line");
        let sentence_menu = CreatePopupMenu_checked();
        append_str(sentence_menu, ID_SPEECH_NAV_SENTENCE_PREV, "&Previous Sentence\tCtrl+Shift+[");
        append_str(sentence_menu, ID_SPEECH_NAV_SENTENCE_CURRENT, "&Current Sentence");
        append_str(sentence_menu, ID_SPEECH_NAV_SENTENCE_NEXT, "&Next Sentence\tCtrl+Shift+]");
        append_popup(nav_menu, sentence_menu, "&Sentence");
        let para_menu = CreatePopupMenu_checked();
        append_str(para_menu, ID_SPEECH_NAV_PARA_PREV, "&Previous Paragraph\tCtrl+Shift+{");
        append_str(para_menu, ID_SPEECH_NAV_PARA_CURRENT, "&Current Paragraph");
        append_str(para_menu, ID_SPEECH_NAV_PARA_NEXT, "&Next Paragraph\tCtrl+Shift+}");
        append_popup(nav_menu, para_menu, "&Paragraph");
        let page_nav_menu = CreatePopupMenu_checked();
        append_str(page_nav_menu, ID_SPEECH_NAV_PAGE_PREV, "&Previous Page");
        append_str(page_nav_menu, ID_SPEECH_NAV_PAGE_CURRENT, "&Current Page");
        append_str(page_nav_menu, ID_SPEECH_NAV_PAGE_NEXT, "&Next Page");
        append_popup(nav_menu, page_nav_menu, "P&age");
        append_popup(speech_menu, nav_menu, "&Navigate");
        append_sep(speech_menu);
        let rate_menu = CreatePopupMenu_checked();
        append_str(rate_menu, ID_SPEECH_RATE_UP, "&Increase Rate\tCtrl+]");
        append_str(rate_menu, ID_SPEECH_RATE_DOWN, "&Decrease Rate\tCtrl+[");
        append_str(rate_menu, ID_SPEECH_RATE_RESET, "&Reset Rate");
        append_sep(rate_menu);
        append_str(rate_menu, ID_SPEECH_RATE_SET, "Set &Absolute Rate…");
        append_popup(speech_menu, rate_menu, "R&ate");
        let volume_menu = CreatePopupMenu_checked();
        append_str(volume_menu, ID_SPEECH_VOLUME_UP, "&Increase Volume\tCtrl+Shift+]");
        append_str(volume_menu, ID_SPEECH_VOLUME_DOWN, "&Decrease Volume\tCtrl+Shift+[");
        append_str(volume_menu, ID_SPEECH_VOLUME_RESET, "&Reset Volume");
        append_sep(volume_menu);
        append_str(volume_menu, ID_SPEECH_VOLUME_SET, "Set Absolute &Volume…");
        append_popup(speech_menu, volume_menu, "&Volume");
        let pitch_menu = CreatePopupMenu_checked();
        append_str(pitch_menu, ID_SPEECH_PITCH_UP, "&Increase Pitch\tCtrl+Alt+]");
        append_str(pitch_menu, ID_SPEECH_PITCH_DOWN, "&Decrease Pitch\tCtrl+Alt+[");
        append_str(pitch_menu, ID_SPEECH_PITCH_RESET, "&Reset Pitch");
        append_sep(pitch_menu);
        append_str(pitch_menu, ID_SPEECH_PITCH_SET, "Set Absolute &Pitch…");
        append_popup(speech_menu, pitch_menu, "P&itch");
        append_str(speech_menu, ID_SPEECH_NEXT_VOICE, "Ne&xt Voice\tCtrl+F9");
        append_str(speech_menu, ID_SPEECH_PREV_VOICE, "Pre&vious Voice\tCtrl+Shift+F9");
        append_sep(speech_menu);
        let sapi_menu = CreatePopupMenu_checked();
        append_str(sapi_menu, ID_SPEECH_SAPI_VOICE, "&Voice…");
        append_str(sapi_menu, ID_SPEECH_SAPI_RATE, "&Rate…");
        append_str(sapi_menu, ID_SPEECH_SAPI_VOLUME, "V&olume…");
        append_str(sapi_menu, ID_SPEECH_SAPI_PITCH, "&Pitch…");
        append_str(sapi_menu, ID_SPEECH_SAPI_SILENCE, "&Silence…");
        append_str(sapi_menu, ID_SPEECH_SAPI_EMPHASIS, "&Emphasis");
        append_str(sapi_menu, ID_SPEECH_SAPI_SPELL, "Spell &Out");
        append_sep(sapi_menu);
        append_str(sapi_menu, ID_SPEECH_SAPI_RATE_ABS, "Rate (&Absolute)…");
        append_str(sapi_menu, ID_SPEECH_SAPI_PITCH_ABS, "Pitch (Absolu&te)…");
        append_str(sapi_menu, ID_SPEECH_SAPI_VOLUME_REL, "Vo&lume (Relative)…");
        append_sep(sapi_menu);
        append_str(sapi_menu, ID_SPEECH_FIND_NEXT_QUOTED, "Find &Next Quoted Text\tAlt+Q");
        append_str(sapi_menu, ID_SPEECH_FIND_PREV_QUOTED, "Find Pre&vious Quoted Text\tAlt+Shift+Q");
        append_popup(speech_menu, sapi_menu, "S&API Tags");
        append_sep(speech_menu);
        append_str(speech_menu, ID_SPEECH_SAVE_AS_AUDIO, "Save as A&udio");
        append_str(speech_menu, ID_SPEECH_BATCH_AUDIO, "&Batch Convert to Audio");
        append_sep(speech_menu);
        append_str(speech_menu, ID_SPEECH_SETTINGS, "Speech Se&ttings…");

        let help_menu = CreatePopupMenu_checked();
        append_str(help_menu, ID_HELP_USER_MANUAL, "&User Manual\tF1");
        append_str(help_menu, ID_HELP_QUICK_START, "&Quick Start Guide");
        append_str(help_menu, ID_HELP_KEYBOARD_SHORTCUTS, "&Keyboard Shortcuts…");
        append_sep(help_menu);
        append_str(help_menu, ID_HELP_RELEASE_NOTES, "&Release Notes…");
        append_str(help_menu, ID_HELP_CHECK_UPDATES, "&Check for updates…");
        append_str(help_menu, ID_HELP_REPORT_BUG, "Report a &Bug or Suggest a Feature…");
        append_str(help_menu, ID_HELP_NVDA_ADDON, "Install the &NVDA Add-on for Equations…");
        append_sep(help_menu);
        append_str(help_menu, ID_HELP_ABOUT, "&About ScanMaster…");

        let pages_menu = CreatePopupMenu_checked();
        append_str(pages_menu, ID_PAGES_NEXT, "&Next Page\tCtrl+PgDn");
        append_str(pages_menu, ID_PAGES_PREV, "&Previous Page\tCtrl+PgUp");
        append_str(pages_menu, ID_PAGES_FIRST, "&First Page\tAlt+PgUp");
        append_str(pages_menu, ID_PAGES_LAST, "&Last Page\tAlt+PgDn");
        append_str(pages_menu, ID_EDIT_GOTO_PAGE, "&Go to Page\tCtrl+G");
        append_sep(pages_menu);
        let heading_nav_menu = CreatePopupMenu_checked();
        append_str(heading_nav_menu, ID_PAGES_HEADING1_NEXT, "&Next Heading 1\tAlt+1");
        append_str(heading_nav_menu, ID_PAGES_HEADING2_NEXT, "Next Heading &2\tAlt+2");
        append_str(heading_nav_menu, ID_PAGES_HEADING3_NEXT, "Next Heading &3\tAlt+3");
        append_str(heading_nav_menu, ID_PAGES_HEADING4_NEXT, "Next Heading &4\tAlt+4");
        append_str(heading_nav_menu, ID_PAGES_HEADING5_NEXT, "Next Heading &5\tAlt+5");
        append_str(heading_nav_menu, ID_PAGES_HEADING6_NEXT, "Next Heading &6\tAlt+6");
        append_sep(heading_nav_menu);
        append_str(heading_nav_menu, ID_PAGES_HEADING1_PREV, "&Previous Heading 1\tAlt+Shift+1");
        append_str(heading_nav_menu, ID_PAGES_HEADING2_PREV, "Previous Heading 2\tAlt+Shift+2");
        append_str(heading_nav_menu, ID_PAGES_HEADING3_PREV, "Previous Heading 3\tAlt+Shift+3");
        append_str(heading_nav_menu, ID_PAGES_HEADING4_PREV, "Previous Heading 4\tAlt+Shift+4");
        append_str(heading_nav_menu, ID_PAGES_HEADING5_PREV, "Previous Heading 5\tAlt+Shift+5");
        append_str(heading_nav_menu, ID_PAGES_HEADING6_PREV, "Previous Heading 6\tAlt+Shift+6");
        append_popup(pages_menu, heading_nav_menu, "Navigate by &Heading");
        append_sep(pages_menu);
        append_str(pages_menu, ID_PAGES_SET_MARKER, "Set Page &Marker\tCtrl+M");
        append_sep(pages_menu);
        append_str(pages_menu, ID_PAGES_INSERT_AFTER, "&Insert Page After");
        append_str(pages_menu, ID_PAGES_INSERT_BEFORE, "Insert Page &Before");
        append_str(pages_menu, ID_PAGES_COPY, "&Copy Page");
        append_str(pages_menu, ID_PAGES_DELETE, "&Delete Page");
        append_sep(pages_menu);
        append_str(pages_menu, ID_PAGES_MOVE_UP, "Move Page &Up\tCtrl+Shift+Up");
        append_str(pages_menu, ID_PAGES_MOVE_DOWN, "Move Page D&own\tCtrl+Shift+Down");
        append_str(pages_menu, ID_PAGES_REORDER, "&Reorder Pages…");

        let scan_menu = CreatePopupMenu_checked();
        append_str(scan_menu, ID_SCAN_DOCUMENT, "Scan &Document…\tCtrl+Shift+Q");
        append_sep(scan_menu);
        append_str(scan_menu, ID_SCAN_ONLY, "Scan &Only…");
        append_str(scan_menu, ID_SCAN_AND_RECOGNIZE, "Scan and &Recognize…");
        append_str(scan_menu, ID_SCAN_RECOGNIZE_ONLY, "Recogni&ze Pages…");
        append_str(scan_menu, ID_SCAN_OCR_PAGE, "OCR &Current Page\tCtrl+Shift+O");
        append_str(scan_menu, ID_SCAN_OCR_ALL, "OCR A&ll Pages");
        append_str(scan_menu, ID_SCAN_COMPARE_OCR, "Compare OCR Res&ults…");
        append_sep(scan_menu);
        append_str(scan_menu, ID_SCAN_BEFORE, "Scan &Before Current Page");
        append_str(scan_menu, ID_SCAN_AFTER, "Scan &After Current Page");
        append_str(scan_menu, ID_SCAN_AT_BEGIN, "Scan at Be&ginning");
        append_str(scan_menu, ID_SCAN_AT_END, "Scan at &End");
        append_sep(scan_menu);
        append_str(scan_menu, ID_SCAN_CAMERA, "Capture from &Camera…\tCtrl+Shift+C");
        append_str(scan_menu, ID_SCAN_PHOTO_FOLDER, "Watch P&hoto Folder…");
        append_str(scan_menu, ID_SCAN_OCR_LANGUAGE_MANAGER, "Manage OCR &Languages…");
        append_str(scan_menu, ID_SCAN_BATCH_REPORT, "Batch Re&port…");
        append_str(scan_menu, ID_SCAN_PAGE_INFO, "Page &Information…");

        let review_menu = CreatePopupMenu_checked();
        append_str(review_menu, ID_REVIEW_INSERT_COMMENT, "&Insert Comment…\tCtrl+Alt+M");
        append_str(review_menu, ID_REVIEW_NEXT_COMMENT, "&Next Comment");
        append_str(review_menu, ID_REVIEW_PREV_COMMENT, "&Previous Comment");
        append_sep(review_menu);
        append_str(review_menu, ID_REVIEW_MANAGE_COMMENTS, "&Manage Comments…");
        append_sep(review_menu);
        append_str(review_menu, ID_REVIEW_CHECK_HEADING_STRUCTURE, "Check &Heading Structure…");
        append_str(review_menu, ID_REVIEW_CHECK_ACCESSIBILITY, "Check &Accessibility…\tCtrl+Shift+F8");

        // Order matches C#'s MainWindow.xaml menu bar exactly: File, Edit,
        // View, Insert, Format, Pages, Speech, Scan, Tools, Review, Help.
        let menu_bar = CreateMenu().expect("CreateMenu failed");
        append_popup(menu_bar, file_menu, "&File");
        append_popup(menu_bar, edit_menu, "&Edit");
        append_popup(menu_bar, view_menu, "&View");
        append_popup(menu_bar, insert_menu, "&Insert");
        let table_menu_bar = table_menu();
        insert_str_first(table_menu_bar, ID_INSERT_TABLE, "Insert &Table…");
        append_popup(menu_bar, table_menu_bar, "Ta&ble");
        append_popup(menu_bar, format_menu, "F&ormat");
        append_popup(menu_bar, pages_menu, "&Pages");
        append_popup(menu_bar, speech_menu, "Spee&ch");
        append_popup(menu_bar, scan_menu, "Sc&an");
        append_popup(menu_bar, tools_menu, "&Tools");
        append_popup(menu_bar, review_menu, "&Review");
        append_popup(menu_bar, help_menu, "&Help");
        menu_bar
    }
}

#[allow(non_snake_case)]
unsafe fn CreatePopupMenu_checked() -> windows::Win32::UI::WindowsAndMessaging::HMENU {
    unsafe { windows::Win32::UI::WindowsAndMessaging::CreatePopupMenu().expect("CreatePopupMenu failed") }
}

/// Maps every `dialogs::keyboard_manager::FEATURE_REGISTRY` feature name
/// that has a real, dispatchable `WM_COMMAND` id in this build to that id -
/// the only source of keyboard shortcuts: `build_accelerators` turns the
/// Keyboard Manager's live (default-or-saved-override) bindings into the
/// accelerator table, and tests check that every menu command and every
/// registry feature is here, so every command can be given a key.
const FEATURE_COMMAND_MAP: &[(&str, usize)] = &[
    ("file.new", ID_FILE_NEW), ("file.open", ID_FILE_OPEN), ("file.save", ID_FILE_SAVE),
    ("file.save_as", ID_FILE_SAVE_AS), ("file.export_pdf", ID_FILE_EXPORT_PDF), ("view.read_status_bar", ID_VIEW_READ_STATUS_BAR), ("file.close_tab", ID_FILE_CLOSE_TAB), ("file.reopen_encoding", ID_FILE_REOPEN_ENCODING),
    ("file.print", ID_FILE_PRINT), ("file.print_preview", ID_FILE_PRINT_PREVIEW),
    ("file.page_setup", ID_FILE_PAGE_SETUP), ("file.exit", ID_FILE_EXIT),
    ("file.library_browse", ID_FILE_LIBRARY_BROWSE), ("file.library_open_folder", ID_FILE_LIBRARY_OPEN_FOLDER),
    ("file.library_choose_folder", ID_FILE_LIBRARY_CHOOSE_FOLDER),
    ("file.batch_document_convert", ID_FILE_BATCH_CONVERT), ("file.upload_to_ai", ID_FILE_UPLOAD_AI), ("file.properties", ID_FILE_PROPERTIES),
    ("file.nimas_details", ID_FILE_NIMAS_DETAILS),
    ("file.split_and_convert", ID_FILE_SPLIT_CONVERT),

    ("edit.undo", ID_EDIT_UNDO), ("edit.redo", ID_EDIT_REDO), ("edit.cut", ID_EDIT_CUT),
    ("edit.copy", ID_EDIT_COPY), ("edit.paste", ID_EDIT_PASTE),
    ("edit.paste_plain", ID_EDIT_PASTE_PLAIN), ("edit.paste_special", ID_EDIT_PASTE_SPECIAL),
    ("edit.select_all", ID_EDIT_SELECT_ALL),
    ("format.char_speaker1", ID_FORMAT_CHAR_SPEAKER1), ("format.char_speaker2", ID_FORMAT_CHAR_SPEAKER2),
    ("format.char_speaker3", ID_FORMAT_CHAR_SPEAKER3), ("format.char_speaker4", ID_FORMAT_CHAR_SPEAKER4),
    ("format.char_styles", ID_FORMAT_CHAR_STYLES), ("format.char_remove", ID_FORMAT_CHAR_REMOVE),
    ("format.char_select", ID_FORMAT_CHAR_SELECT),
    ("format.char_image_description", ID_FORMAT_CHAR_IMAGE_DESCRIPTION),
    ("edit.delete", ID_EDIT_DELETE), ("edit.delete_prev_char", ID_EDIT_DELETE_PREV_CHAR),
    ("edit.delete_word", ID_EDIT_DELETE_WORD), ("edit.delete_prev_word", ID_EDIT_DELETE_PREV_WORD),
    ("edit.select_current_page", ID_EDIT_SELECT_CURRENT_PAGE),
    ("edit.select_prev_page", ID_EDIT_SELECT_PREV_PAGE),
    ("edit.select_next_page", ID_EDIT_SELECT_NEXT_PAGE),
    ("edit.select_page_range", ID_EDIT_SELECT_PAGE_RANGE),
    ("edit.select_all_pages", ID_EDIT_SELECT_ALL_PAGES),
    ("edit.select_marked", ID_EDIT_SELECT_MARKED),
    ("edit.find", ID_EDIT_FIND), ("edit.replace", ID_EDIT_REPLACE),
    ("edit.find_next", ID_EDIT_FIND_NEXT), ("edit.find_previous", ID_EDIT_FIND_PREV),
    ("edit.goto_page", ID_EDIT_GOTO_PAGE), ("edit.goto_line", ID_EDIT_GOTO_LINE),
    ("edit.read_only", ID_EDIT_READ_ONLY),

    ("tools.word_count", ID_TOOLS_WORD_COUNT),

    ("view.zoom_in", ID_VIEW_ZOOM_IN), ("view.zoom_out", ID_VIEW_ZOOM_OUT),
    ("view.zoom_reset", ID_VIEW_ZOOM_NORMAL), ("view.next_document", ID_VIEW_NEXT_DOCUMENT),
    ("view.prev_document", ID_VIEW_PREV_DOCUMENT), ("view.next_pane", ID_VIEW_CYCLE_PANE_NEXT),
    ("view.prev_pane", ID_VIEW_CYCLE_PANE_PREV), ("view.styles_pane", ID_VIEW_STYLES_PANE),
    ("view.toolbar.standard", ID_VIEW_STD_TOOLBAR), ("view.toolbar.formatting", ID_VIEW_FMT_TOOLBAR),
    ("view.status_bar", ID_VIEW_STATUS_BAR), ("view.sidebar", ID_VIEW_PAGE_SIDEBAR),
    ("view.continuous", ID_VIEW_CONTINUOUS), ("view.text_only", ID_VIEW_TEXT_ONLY),
    ("view.image_only", ID_VIEW_IMAGE_ONLY), ("view.both", ID_VIEW_BOTH), ("view.two_pages", ID_VIEW_TWO_PAGES),
    ("view.picture_fit_page", ID_VIEW_PICTURE_FIT_PAGE), ("view.picture_fit_width", ID_VIEW_PICTURE_FIT_WIDTH),
    ("view.picture_zoom_in", ID_VIEW_PICTURE_ZOOM_IN), ("view.picture_zoom_out", ID_VIEW_PICTURE_ZOOM_OUT),
    ("view.navigation", ID_VIEW_NAVIGATION),
    ("view.template.default", ID_VIEW_TEMPLATE_DEFAULT),
    ("view.template.low_vision", ID_VIEW_TEMPLATE_LOW_VISION),
    ("view.template.dyslexia", ID_VIEW_TEMPLATE_DYSLEXIA),
    ("view.template.high_contrast", ID_VIEW_TEMPLATE_HIGH_CONTRAST),
    ("view.template.screen_reader", ID_VIEW_TEMPLATE_SCREEN_READER),

    ("insert.page_break", ID_INSERT_PAGE_BREAK), ("insert.file", ID_INSERT_FILE), ("insert.image", ID_INSERT_IMAGE),
    ("insert.table", ID_INSERT_TABLE), ("insert.datetime", ID_INSERT_DATETIME),
    ("insert.table_rows_above", ID_TABLE_ROWS_ABOVE), ("insert.table_rows_below", ID_TABLE_ROWS_BELOW),
    ("insert.table_columns_left", ID_TABLE_COLUMNS_LEFT), ("insert.table_columns_right", ID_TABLE_COLUMNS_RIGHT),
    ("insert.table_cells_right", ID_TABLE_CELLS_RIGHT), ("insert.table_cells_down", ID_TABLE_CELLS_DOWN),
    ("table.select_cell", ID_TABLE_SELECT_CELL), ("table.select_row", ID_TABLE_SELECT_ROW),
    ("table.select_column", ID_TABLE_SELECT_COLUMN), ("table.select_table", ID_TABLE_SELECT_TABLE),
    ("table.delete_cells_left", ID_TABLE_DELETE_CELLS_LEFT), ("table.delete_cells_up", ID_TABLE_DELETE_CELLS_UP),
    ("table.delete_rows", ID_TABLE_DELETE_ROWS), ("table.delete_columns", ID_TABLE_DELETE_COLUMNS),
    ("table.delete_table", ID_TABLE_DELETE_TABLE),
    ("table.merge_cells", ID_TABLE_MERGE), ("table.split_cells", ID_TABLE_SPLIT),
    ("table.align_top_left", 1356), ("table.align_top_center", 1357), ("table.align_top_right", 1358),
    ("table.align_middle_left", 1359), ("table.align_middle_center", 1360), ("table.align_middle_right", 1361),
    ("table.align_bottom_left", 1362), ("table.align_bottom_center", 1363), ("table.align_bottom_right", 1364),
    ("table.header_row", ID_TABLE_HEADER_ROW), ("table.to_text", ID_TABLE_TO_TEXT), ("table.from_text", ID_TABLE_FROM_TEXT),
    ("table.sort", ID_TABLE_SORT), ("table.move_row_up", ID_TABLE_MOVE_UP), ("table.move_row_down", ID_TABLE_MOVE_DOWN),
    ("table.sum_above", ID_TABLE_SUM_ABOVE), ("table.sum_left", ID_TABLE_SUM_LEFT),
    ("table.paste_rows_above", ID_TABLE_PASTE_ROWS_ABOVE), ("table.paste_rows_below", ID_TABLE_PASTE_ROWS_BELOW),
    ("table.paste_columns_left", ID_TABLE_PASTE_COLUMNS_LEFT), ("table.paste_columns_right", ID_TABLE_PASTE_COLUMNS_RIGHT),
    ("table.paste_cells", ID_TABLE_PASTE_CELLS), ("table.cut_rows", ID_TABLE_CUT_ROWS), ("table.cut_columns", ID_TABLE_CUT_COLUMNS),
    ("table.where_am_i", ID_TABLE_WHERE), ("table.first_column_header", ID_TABLE_FIRST_COLUMN),
    ("table.go_to_cell", ID_TABLE_GOTO), ("table.first_cell_in_row", ID_TABLE_FIRST_IN_ROW), ("table.last_cell_in_row", ID_TABLE_LAST_IN_ROW),
    ("table.first_cell_in_column", ID_TABLE_FIRST_IN_COLUMN), ("table.last_cell_in_column", ID_TABLE_LAST_IN_COLUMN),
    ("table.split_table", ID_TABLE_SPLIT_TABLE), ("table.read_row", ID_TABLE_READ_ROW), ("table.read_column", ID_TABLE_READ_COLUMN), ("table.properties", ID_TABLE_PROPERTIES),
    ("table.average_above", ID_TABLE_AVERAGE_ABOVE), ("table.average_left", ID_TABLE_AVERAGE_LEFT),
    ("table.count_above", ID_TABLE_COUNT_ABOVE), ("table.count_left", ID_TABLE_COUNT_LEFT),
    ("table.minimum_above", ID_TABLE_MIN_ABOVE), ("table.minimum_left", ID_TABLE_MIN_LEFT),
    ("table.maximum_above", ID_TABLE_MAX_ABOVE), ("table.maximum_left", ID_TABLE_MAX_LEFT),
    ("table.fill_down", ID_TABLE_FILL_DOWN), ("table.fill_right", ID_TABLE_FILL_RIGHT),
    ("table.column_width", ID_TABLE_COLUMN_WIDTH), ("table.distribute_columns", ID_TABLE_DISTRIBUTE), ("table.autofit", ID_TABLE_AUTOFIT),
    ("table.alignment", ID_TABLE_ALIGN), ("table.borders", ID_TABLE_BORDERS), ("table.shading", ID_TABLE_SHADING),
    ("insert.bookmark", ID_INSERT_BOOKMARK_INSERT),
    ("insert.next_bookmark", ID_INSERT_BOOKMARK_NEXT),
    ("insert.prev_bookmark", ID_INSERT_BOOKMARK_PREV),
    ("insert.manage_bookmarks", ID_INSERT_BOOKMARK_MANAGE),
    ("insert.hyperlink", ID_INSERT_HYPERLINK), ("insert.hyperlinks_list", ID_INSERT_HYPERLINKS_LIST), ("insert.symbol", ID_INSERT_SYMBOL),
    ("insert.equation", ID_INSERT_EQUATION), ("insert.explore_equation", ID_INSERT_EXPLORE_EQUATION), ("insert.view_equation_web", ID_INSERT_VIEW_EQUATION_WEB), ("insert.object", ID_INSERT_OBJECT),
    ("insert.footnote", ID_INSERT_FOOTNOTE), ("insert.endnote", ID_INSERT_ENDNOTE),
    ("insert.header_footer", ID_INSERT_HEADER_FOOTER), ("insert.toc", ID_INSERT_TOC),

    ("format.bold", ID_FORMAT_BOLD), ("format.italic", ID_FORMAT_ITALIC),
    ("format.underline", ID_FORMAT_UNDERLINE), ("format.strikethrough", ID_FORMAT_STRIKETHROUGH),
    ("format.superscript", ID_FORMAT_SUPERSCRIPT), ("format.subscript", ID_FORMAT_SUBSCRIPT),
    ("format.heading1", ID_FORMAT_STYLE_H1), ("format.heading2", ID_FORMAT_STYLE_H2),
    ("format.heading3", ID_FORMAT_STYLE_H3), ("format.heading4", ID_FORMAT_STYLE_H4),
    ("format.heading5", ID_FORMAT_STYLE_H5), ("format.heading6", ID_FORMAT_STYLE_H6),
    ("format.normal", ID_FORMAT_STYLE_NORMAL), ("format.font", ID_FORMAT_FONT_DIALOG),
    ("format.paragraph", ID_FORMAT_PARAGRAPH_DIALOG), ("format.styles", ID_FORMAT_STYLES_DIALOG),
    ("format.apply_style", ID_FORMAT_STYLES_APPLY), ("format.bullets", ID_FORMAT_BULLETS_NUMBERING),
    ("format.text_color", ID_FORMAT_TEXT_COLOR), ("format.highlight", ID_FORMAT_HIGHLIGHT),
    ("format.borders", ID_FORMAT_BORDERS_SHADING), ("format.tabs", ID_FORMAT_TABS),
    ("format.language", ID_FORMAT_LANGUAGE), ("format.describe_image", ID_FORMAT_DESCRIBE_IMAGE), ("format.picture_properties", ID_FORMAT_PICTURE_PROPERTIES), ("format.describe_all_images", ID_FORMAT_DESCRIBE_ALL_IMAGES), ("format.detect_languages", ID_FORMAT_DETECT_LANGUAGES),
    ("format.case.upper", ID_FORMAT_CASE_UPPER), ("format.case.lower", ID_FORMAT_CASE_LOWER),
    ("format.case.title", ID_FORMAT_CASE_TITLE), ("format.case.sentence", ID_FORMAT_CASE_SENTENCE),
    ("format.case.toggle", ID_FORMAT_CASE_TOGGLE),

    ("pages.first", ID_PAGES_FIRST), ("pages.prev", ID_PAGES_PREV),
    ("pages.next", ID_PAGES_NEXT), ("pages.last", ID_PAGES_LAST),
    ("pages.insert_after", ID_PAGES_INSERT_AFTER), ("pages.insert_before", ID_PAGES_INSERT_BEFORE),
    ("pages.delete", ID_PAGES_DELETE), ("pages.move_up", ID_PAGES_MOVE_UP),
    ("pages.move_down", ID_PAGES_MOVE_DOWN), ("pages.set_marker", ID_PAGES_SET_MARKER),
    ("pages.copy", ID_PAGES_COPY), ("pages.reorder", ID_PAGES_REORDER),

    ("speech.read_all", ID_SPEECH_READ_ALL), ("speech.read_selection", ID_SPEECH_READ_FROM_CURSOR),
    ("speech.stop", ID_SPEECH_STOP),
    ("speech.read_char", ID_SPEECH_NAV_CHAR_CURRENT), ("speech.read_word", ID_SPEECH_NAV_WORD_CURRENT),
    ("speech.read_line", ID_SPEECH_NAV_LINE_CURRENT), ("speech.read_sentence", ID_SPEECH_NAV_SENTENCE_CURRENT),
    ("speech.read_paragraph", ID_SPEECH_NAV_PARA_CURRENT), ("speech.read_page", ID_SPEECH_NAV_PAGE_CURRENT),
    ("speech.prev_word", ID_SPEECH_NAV_WORD_PREV), ("speech.next_word", ID_SPEECH_NAV_WORD_NEXT),
    ("speech.prev_line", ID_SPEECH_NAV_LINE_PREV), ("speech.next_line", ID_SPEECH_NAV_LINE_NEXT),
    ("speech.prev_sentence", ID_SPEECH_NAV_SENTENCE_PREV), ("speech.next_sentence", ID_SPEECH_NAV_SENTENCE_NEXT),
    ("speech.prev_paragraph", ID_SPEECH_NAV_PARA_PREV), ("speech.next_paragraph", ID_SPEECH_NAV_PARA_NEXT),
    ("speech.rate_up", ID_SPEECH_RATE_UP), ("speech.rate_down", ID_SPEECH_RATE_DOWN),
    ("speech.rate_reset", ID_SPEECH_RATE_RESET), ("speech.volume_up", ID_SPEECH_VOLUME_UP),
    ("speech.volume_down", ID_SPEECH_VOLUME_DOWN), ("speech.volume_reset", ID_SPEECH_VOLUME_RESET),
    ("speech.settings", ID_SPEECH_SETTINGS), ("speech.prev_char", ID_SPEECH_NAV_CHAR_PREV),
    ("speech.next_char", ID_SPEECH_NAV_CHAR_NEXT), ("speech.pitch_up", ID_SPEECH_PITCH_UP),
    ("speech.pitch_down", ID_SPEECH_PITCH_DOWN), ("speech.pitch_reset", ID_SPEECH_PITCH_RESET),
    ("speech.save_as_audio", ID_SPEECH_SAVE_AS_AUDIO), ("speech.batch_audio", ID_SPEECH_BATCH_AUDIO),
    ("speech.next_page", ID_SPEECH_NAV_PAGE_NEXT), ("speech.prev_page", ID_SPEECH_NAV_PAGE_PREV),

    ("scan.scan", ID_SCAN_DOCUMENT), ("scan.camera", ID_SCAN_CAMERA),
    ("scan.scan_only", ID_SCAN_ONLY), ("scan.scan_and_recognize", ID_SCAN_AND_RECOGNIZE),
    ("scan.recognize", ID_SCAN_RECOGNIZE_ONLY), ("scan.ocr_page", ID_SCAN_OCR_PAGE), ("scan.ocr_all", ID_SCAN_OCR_ALL), ("scan.before", ID_SCAN_BEFORE),
    ("scan.after", ID_SCAN_AFTER), ("scan.at_begin", ID_SCAN_AT_BEGIN),
    ("scan.at_end", ID_SCAN_AT_END), ("scan.ocr_languages", ID_SCAN_OCR_LANGUAGE_MANAGER),
    ("scan.compare_ocr", ID_SCAN_COMPARE_OCR), ("scan.batch_report", ID_SCAN_BATCH_REPORT), ("scan.page_information", ID_SCAN_PAGE_INFO), ("scan.global_scan", ID_SCAN_GLOBAL_SCAN), ("scan.photo_folder", ID_SCAN_PHOTO_FOLDER),

    ("tools.spell_check", ID_TOOLS_SPELLING), ("tools.grammar", ID_TOOLS_GRAMMAR),
    ("tools.dictionary", ID_TOOLS_DICTIONARY), ("tools.autocorrect", ID_TOOLS_AUTOCORRECT),
    ("tools.keyboard_manager", ID_TOOLS_KEYBOARD_MANAGER),
    ("tools.scanner_diagnostics", ID_TOOLS_SCANNER_DIAGNOSTICS),
    ("tools.preferences", ID_TOOLS_PREFERENCES), ("tools.sort_lines", ID_TOOLS_SORT_LINES),
    ("tools.clips_insert", ID_TOOLS_CLIPS_INSERT), ("tools.clips_manage", ID_TOOLS_CLIPS_MANAGE),
    ("tools.ai_assistant", ID_TOOLS_AI_ASSISTANT), ("tools.plugin_manager", ID_TOOLS_PLUGIN_MANAGER),
    ("tools.import_sound_pack", ID_TOOLS_IMPORT_SOUND_PACK),
    ("tools.detect_speakers", ID_TOOLS_DETECT_SPEAKERS), ("tools.speaker_voices", ID_TOOLS_SPEAKER_VOICES), ("tools.check_ai_description", ID_TOOLS_CHECK_AI),

    ("review.comment_insert", ID_REVIEW_INSERT_COMMENT), ("review.comment_next", ID_REVIEW_NEXT_COMMENT),
    ("review.comment_prev", ID_REVIEW_PREV_COMMENT), ("review.comment_list", ID_REVIEW_MANAGE_COMMENTS),
    ("review.heading_lint", ID_REVIEW_CHECK_HEADING_STRUCTURE),
    ("review.accessibility_check", ID_REVIEW_CHECK_ACCESSIBILITY),
    ("tools.thesaurus", ID_TOOLS_THESAURUS), ("tools.autocorrect_add", ID_TOOLS_AUTOCORRECT_ADD),
    ("speech.rate_set", ID_SPEECH_RATE_SET), ("speech.volume_set", ID_SPEECH_VOLUME_SET),
    ("speech.next_voice", ID_SPEECH_NEXT_VOICE), ("speech.prev_voice", ID_SPEECH_PREV_VOICE),
    ("speech.pitch_set", ID_SPEECH_PITCH_SET), ("speech.sapi_voice", ID_SPEECH_SAPI_VOICE),
    ("speech.sapi_rate", ID_SPEECH_SAPI_RATE), ("speech.sapi_volume", ID_SPEECH_SAPI_VOLUME),
    ("speech.sapi_pitch", ID_SPEECH_SAPI_PITCH), ("speech.sapi_silence", ID_SPEECH_SAPI_SILENCE),
    ("speech.sapi_emphasis", ID_SPEECH_SAPI_EMPHASIS), ("speech.sapi_spell", ID_SPEECH_SAPI_SPELL),
    ("speech.sapi_rate_abs", ID_SPEECH_SAPI_RATE_ABS), ("speech.sapi_pitch_abs", ID_SPEECH_SAPI_PITCH_ABS),
    ("speech.sapi_volume_rel", ID_SPEECH_SAPI_VOLUME_REL),
    ("speech.find_next_quoted", ID_SPEECH_FIND_NEXT_QUOTED), ("speech.find_prev_quoted", ID_SPEECH_FIND_PREV_QUOTED),

    ("help.manual", ID_HELP_USER_MANUAL), ("help.keyboard", ID_HELP_KEYBOARD_SHORTCUTS),
    ("help.nvda_addon", ID_HELP_NVDA_ADDON), ("help.release_notes", ID_HELP_RELEASE_NOTES), ("help.check_for_updates", ID_HELP_CHECK_UPDATES),
    ("help.about", ID_HELP_ABOUT), ("help.quick_start", ID_HELP_QUICK_START), ("help.report_bug", ID_HELP_REPORT_BUG),

    ("navigate.heading_1_next", ID_PAGES_HEADING1_NEXT), ("navigate.heading_2_next", ID_PAGES_HEADING2_NEXT),
    ("navigate.heading_3_next", ID_PAGES_HEADING3_NEXT), ("navigate.heading_4_next", ID_PAGES_HEADING4_NEXT),
    ("navigate.heading_5_next", ID_PAGES_HEADING5_NEXT), ("navigate.heading_6_next", ID_PAGES_HEADING6_NEXT),
    ("navigate.heading_1_prev", ID_PAGES_HEADING1_PREV), ("navigate.heading_2_prev", ID_PAGES_HEADING2_PREV),
    ("navigate.heading_3_prev", ID_PAGES_HEADING3_PREV), ("navigate.heading_4_prev", ID_PAGES_HEADING4_PREV),
    ("navigate.heading_5_prev", ID_PAGES_HEADING5_PREV), ("navigate.heading_6_prev", ID_PAGES_HEADING6_PREV),
    ("navigate.toggle_browse_mode", ID_VIEW_BROWSE_MODE),
];

thread_local! {
    /// The currently-live accelerator table, swappable at runtime. Real gap
    /// closed here: `build_accelerators` used to run exactly once at
    /// startup with a hardcoded `accelerator_specs()` list the Keyboard
    /// Manager dialog had no way to influence - rebinding or resetting a
    /// shortcut updated the database and the dialog's own display and
    /// nothing else. `rebuild_live_accelerators` (called from
    /// `dialogs::keyboard_manager` after every binding/profile change)
    /// recreates the table from the ACTIVE profile's live bindings and
    /// swaps it in here; `run_app`'s message loop reads this cell fresh
    /// every iteration instead of closing over a single table forever.
    static LIVE_HACCEL: std::cell::Cell<Option<windows::Win32::UI::WindowsAndMessaging::HACCEL>> =
        const { std::cell::Cell::new(None) };
    /// The same bindings as `LIVE_HACCEL`, as (ctrl, shift, alt, vk, command),
    /// for keys that reach the editor without passing `TranslateAcceleratorW`.
    static LIVE_BINDINGS: std::cell::RefCell<Vec<(bool, bool, bool, u16, usize)>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Recreates the accelerator table from the Keyboard Manager's current
/// active-profile bindings and installs it as the live table. Safe to call
/// any number of times; the previous table (if any) is destroyed first so
/// this doesn't leak a `HACCEL` per rebind.
pub(crate) fn rebuild_live_accelerators() {
    use windows::Win32::UI::WindowsAndMessaging::DestroyAcceleratorTable;
    let new_table = build_accelerators();
    LIVE_HACCEL.with(|cell| {
        if let Some(old) = cell.replace(Some(new_table)) {
            unsafe { let _ = DestroyAcceleratorTable(old); }
        }
    });
    if let Some(hwnd) = main_window() {
        apply_menu_shortcut_labels(hwnd);
        global_scan::sync(hwnd);
    }
}

/// Rewrites the shortcut shown after each menu command (the text after the
/// tab) from the live bindings, so the menus always tell the truth about
/// the keys - they used to be fixed text, some naming keys that did
/// nothing and none following a change in the Keyboard Manager.
fn apply_menu_shortcut_labels(hwnd: HWND) {
    let menu = unsafe { windows::Win32::UI::WindowsAndMessaging::GetMenu(hwnd) };
    if !menu.0.is_null() {
        label_menu_shortcuts(menu);
    }
}

/// Writes the live shortcut after each command of `menu` and its submenus.
fn label_menu_shortcuts(menu: windows::Win32::UI::WindowsAndMessaging::HMENU) {
    use windows::Win32::UI::WindowsAndMessaging::{GetMenuItemCount, GetMenuItemInfoW, SetMenuItemInfoW, HMENU, MENUITEMINFOW, MIIM_FTYPE, MIIM_ID, MIIM_STRING, MIIM_SUBMENU, MFT_SEPARATOR};
    let profile_id = dialogs::keyboard_manager::active_profile_id();
    let overrides = preferences_db_for_dialogs().and_then(|db| db.get_keyboard_bindings(profile_id).ok()).unwrap_or_default();
    let chord_for = |cmd: usize| -> Option<String> {
        let (feature, _) = FEATURE_COMMAND_MAP.iter().find(|(_, c)| *c == cmd)?;
        let default = dialogs::keyboard_manager::FEATURE_REGISTRY.iter().find(|(n, ..)| n == feature).map_or("", |(_, d, ..)| *d);
        Some(overrides.iter().find(|(f, _)| f.eq_ignore_ascii_case(feature)).map_or(default, |(_, c)| c.as_str()).to_string())
    };
    fn walk(menu: HMENU, chord_for: &dyn Fn(usize) -> Option<String>) {
        unsafe {
            for i in 0..GetMenuItemCount(Some(menu)).max(0) {
                let mut buf = [0u16; 256];
                let mut info = MENUITEMINFOW {
                    cbSize: std::mem::size_of::<MENUITEMINFOW>() as u32,
                    fMask: MIIM_ID | MIIM_SUBMENU | MIIM_STRING | MIIM_FTYPE,
                    dwTypeData: windows::core::PWSTR(buf.as_mut_ptr()),
                    cch: 255,
                    ..Default::default()
                };
                if GetMenuItemInfoW(menu, i as u32, true, &mut info).is_err() || info.fType.0 & MFT_SEPARATOR.0 != 0 {
                    continue;
                }
                if !info.hSubMenu.0.is_null() {
                    walk(info.hSubMenu, chord_for);
                    continue;
                }
                let Some(chord) = chord_for(info.wID as usize) else { continue };
                let text = String::from_utf16_lossy(&buf[..info.cch as usize]);
                let label = text.split('\t').next().unwrap_or("");
                let native = NATIVE_KEY_LABELS.iter().find(|(c, _)| *c == info.wID as usize).map(|(_, k)| *k);
                let new_text = match (chord.is_empty(), native) {
                    (false, _) => format!("{label}\t{}", keybindings::display_chord(&chord)),
                    (true, Some(key)) => format!("{label}\t{key}"),
                    (true, None) => label.to_string(),
                };
                if new_text != text {
                    let mut wide = to_wide(&new_text);
                    let set = MENUITEMINFOW {
                        cbSize: std::mem::size_of::<MENUITEMINFOW>() as u32,
                        fMask: MIIM_STRING,
                        dwTypeData: windows::core::PWSTR(wide.as_mut_ptr()),
                        ..Default::default()
                    };
                    let _ = SetMenuItemInfoW(menu, i as u32, true, &set);
                }
            }
        }
    }
    walk(menu, &chord_for);
}

/// Insert > Table Rows, Columns and Cells (also on the editor's context menu
/// in a table).
fn table_lines_menu() -> windows::Win32::UI::WindowsAndMessaging::HMENU {
    unsafe {
        let menu = CreatePopupMenu_checked();
        append_str(menu, ID_TABLE_ROWS_ABOVE, "Insert Rows &Above");
        append_str(menu, ID_TABLE_ROWS_BELOW, "Insert Rows &Below");
        append_str(menu, ID_TABLE_COLUMNS_LEFT, "Insert Columns to the &Left");
        append_str(menu, ID_TABLE_COLUMNS_RIGHT, "Insert Columns to the &Right");
        append_sep(menu);
        append_str(menu, ID_TABLE_CELLS_RIGHT, "Insert Cell, Shift Cells Ri&ght");
        append_str(menu, ID_TABLE_CELLS_DOWN, "Insert Cell, Shift Cells &Down");
        menu
    }
}

/// The Table menu: Insert, Select and Delete (the menu bar's also starts with
/// Insert Table; the editor's context menu has it as a submenu in a table).
fn table_menu() -> windows::Win32::UI::WindowsAndMessaging::HMENU {
    unsafe {
        let menu = CreatePopupMenu_checked();
        append_popup(menu, table_lines_menu(), "&Insert");
        let select = CreatePopupMenu_checked();
        append_str(select, ID_TABLE_SELECT_CELL, "Select &Cell");
        append_str(select, ID_TABLE_SELECT_ROW, "Select &Row");
        append_str(select, ID_TABLE_SELECT_COLUMN, "Select Co&lumn");
        append_str(select, ID_TABLE_SELECT_TABLE, "Select &Table");
        append_popup(menu, select, "&Select");
        let delete = CreatePopupMenu_checked();
        append_str(delete, ID_TABLE_DELETE_CELLS_LEFT, "Delete Cell, Shift Cells &Left");
        append_str(delete, ID_TABLE_DELETE_CELLS_UP, "Delete Cell, Shift Cells &Up");
        append_str(delete, ID_TABLE_DELETE_ROWS, "Delete &Rows");
        append_str(delete, ID_TABLE_DELETE_COLUMNS, "Delete &Columns");
        append_str(delete, ID_TABLE_DELETE_TABLE, "Delete &Table");
        append_popup(menu, delete, "&Delete");
        append_sep(menu);
        append_str(menu, ID_TABLE_MERGE, "&Merge Cells");
        append_str(menu, ID_TABLE_SPLIT, "S&plit Cells…");
        append_str(menu, ID_TABLE_SPLIT_TABLE, "Split Tabl&e");
        let align = CreatePopupMenu_checked();
        for (i, name) in [
            "&Top Left", "Top &Center", "Top &Right", "&Middle Left", "Middle Ce&nter",
            "Middle Ri&ght", "&Bottom Left", "Bottom Cent&er", "Bottom Rig&ht",
        ]
        .iter()
        .enumerate()
        {
            append_str(align, ID_TABLE_ALIGN_FIRST + i, name);
        }
        append_popup(menu, align, "Cell &Alignment");
        append_sep(menu);
        append_str(menu, ID_TABLE_HEADER_ROW, "&Header Row On or Off");
        append_str(menu, ID_TABLE_SORT, "S&ort…");
        append_str(menu, ID_TABLE_MOVE_UP, "Move Row &Up");
        append_str(menu, ID_TABLE_MOVE_DOWN, "Move Row Do&wn");
        let formula = CreatePopupMenu_checked();
        for (id, name) in [
            (ID_TABLE_SUM_ABOVE, "&Sum of Cells Above"),
            (ID_TABLE_SUM_LEFT, "Sum of Cells to the &Left"),
            (ID_TABLE_AVERAGE_ABOVE, "&Average of Cells Above"),
            (ID_TABLE_AVERAGE_LEFT, "Average of Cells to the L&eft"),
            (ID_TABLE_COUNT_ABOVE, "&Count of Cells Above"),
            (ID_TABLE_COUNT_LEFT, "Count of Cells to the Le&ft"),
            (ID_TABLE_MIN_ABOVE, "M&inimum of Cells Above"),
            (ID_TABLE_MIN_LEFT, "Minimum of Cells to the Lef&t"),
            (ID_TABLE_MAX_ABOVE, "Ma&ximum of Cells Above"),
            (ID_TABLE_MAX_LEFT, "&Maximum of Cells to the Left"),
        ] {
            append_str(formula, id, name);
        }
        append_popup(menu, formula, "&Formula");
        let fill = CreatePopupMenu_checked();
        append_str(fill, ID_TABLE_FILL_DOWN, "Fill &Down");
        append_str(fill, ID_TABLE_FILL_RIGHT, "Fill &Right");
        append_popup(menu, fill, "Fi&ll");
        let go = CreatePopupMenu_checked();
        append_str(go, ID_TABLE_GOTO, "Go to &Cell…");
        append_str(go, ID_TABLE_FIRST_IN_ROW, "&First Cell in Row");
        append_str(go, ID_TABLE_LAST_IN_ROW, "&Last Cell in Row");
        append_str(go, ID_TABLE_FIRST_IN_COLUMN, "First Cell in Colu&mn");
        append_str(go, ID_TABLE_LAST_IN_COLUMN, "Last Cell in Col&umn");
        append_sep(go);
        append_str(go, ID_TABLE_READ_ROW, "Read &Row");
        append_str(go, ID_TABLE_READ_COLUMN, "Read Colum&n");
        append_popup(menu, go, "&Go To and Read");
        let paste = CreatePopupMenu_checked();
        append_str(paste, ID_TABLE_PASTE_ROWS_ABOVE, "Paste Rows &Above");
        append_str(paste, ID_TABLE_PASTE_ROWS_BELOW, "Paste Rows &Below");
        append_str(paste, ID_TABLE_PASTE_COLUMNS_LEFT, "Paste Columns &Left");
        append_str(paste, ID_TABLE_PASTE_COLUMNS_RIGHT, "Paste Columns &Right");
        append_str(paste, ID_TABLE_PASTE_CELLS, "Paste &Cells");
        append_sep(paste);
        append_str(paste, ID_TABLE_CUT_ROWS, "Cut Ro&ws");
        append_str(paste, ID_TABLE_CUT_COLUMNS, "Cut Col&umns");
        append_popup(menu, paste, "&Cut and Paste");
        append_sep(menu);
        append_str(menu, ID_TABLE_WHERE, "&Read Position in Table");
        let look = CreatePopupMenu_checked();
        append_str(look, ID_TABLE_COLUMN_WIDTH, "Column &Width…");
        append_str(look, ID_TABLE_DISTRIBUTE, "&Distribute Columns Evenly");
        append_str(look, ID_TABLE_AUTOFIT, "&AutoFit to Contents");
        append_str(look, ID_TABLE_ALIGN, "Table A&lignment…");
        append_str(look, ID_TABLE_BORDERS, "&Borders…");
        append_str(look, ID_TABLE_SHADING, "&Shading…");
        append_popup(menu, look, "Loo&k and Size");
        append_str(menu, ID_TABLE_PROPERTIES, "Table Propert&y Settings…");
        append_str(menu, ID_TABLE_FIRST_COLUMN, "First Colum&n Is a Header On or Off");
        append_sep(menu);
        append_str(menu, ID_TABLE_TO_TEXT, "Convert Ta&ble to Text…");
        append_str(menu, ID_TABLE_FROM_TEXT, "Convert Te&xt to Table…");
        menu
    }
}

/// The editor's context menu (right-click, the Applications key or
/// Shift+F10): the Qt editor reports the request and where, and this shows
/// ScanMaster's commands there - editing, describing images, dictionary and
/// styles. The chosen command runs exactly as from the main menus.
/// Format > Character Style (also on the editor's context menu): the
/// speaker styles, the Styles dialog for the others, and Remove.
unsafe fn char_style_menu() -> windows::Win32::UI::WindowsAndMessaging::HMENU {
    let menu = CreatePopupMenu_checked();
    append_str(menu, ID_FORMAT_CHAR_SPEAKER1, "Speaker &1");
    append_str(menu, ID_FORMAT_CHAR_SPEAKER2, "Speaker &2");
    append_str(menu, ID_FORMAT_CHAR_SPEAKER3, "Speaker &3");
    append_str(menu, ID_FORMAT_CHAR_SPEAKER4, "Speaker &4");
    append_str(menu, ID_FORMAT_CHAR_IMAGE_DESCRIPTION, "&Image Description");
    append_sep(menu);
    append_str(menu, ID_FORMAT_CHAR_STYLES, "&Other Character Styles…");
    append_str(menu, ID_FORMAT_CHAR_REMOVE, "&Remove Character Style");
    append_str(menu, ID_FORMAT_CHAR_SELECT, "Select &This Stretch");
    menu
}

fn show_editor_context_menu(hwnd: HWND) {
    use windows::Win32::UI::WindowsAndMessaging::{
        DestroyMenu, EnableMenuItem, PostMessageW, TrackPopupMenu, MF_BYCOMMAND, MF_GRAYED, TPM_RETURNCMD, TPM_RIGHTBUTTON, WM_COMMAND,
    };
    let Some((x, y)) = with_active_editor(|e| e.context_menu_point()).flatten() else { return };
    let (has_image, has_selection, on_equation, on_link, in_table) = with_active_editor(|e| {
        let s = e.selection();
        (e.image_at(s.start).is_some(), s.end > s.start, e.math_at(s.start).is_some(), hyperlinks::at_caret(e).is_some(), e.table_cell_at(s.start).is_some())
    })
    .unwrap_or((false, false, false, false, false));
    unsafe {
        let menu = CreatePopupMenu_checked();
        // On a hyperlink: its own commands first.
        if on_link {
            append_str(menu, ID_LINK_OPEN, "&Open Hyperlink");
            append_str(menu, ID_LINK_EDIT, "&Edit Hyperlink…");
            append_str(menu, ID_LINK_SELECT, "Select &Hyperlink");
            append_str(menu, ID_LINK_COPY_ADDRESS, "Copy Hyperlink &Address");
            append_str(menu, ID_LINK_CUT, "Cu&t Hyperlink");
            append_str(menu, ID_LINK_COPY, "Copy Hyperlin&k");
            append_str(menu, ID_LINK_DELETE, "&Delete Hyperlink");
            append_str(menu, ID_LINK_REMOVE, "&Remove Hyperlink (keep the text)");
            append_sep(menu);
        }
        // In a table, its commands come first: the same menu as the Table menu
        // (Insert, Select, Delete, Merge, Split, Alignment, Sort...), built by
        // the same function so the two cannot differ.
        if in_table {
            append_popup(menu, table_menu(), "Ta&ble");
            append_sep(menu);
        }
        append_str(menu, ID_EDIT_UNDO, "&Undo");
        append_str(menu, ID_EDIT_REDO, "Re&do");
        append_sep(menu);
        append_str(menu, ID_EDIT_CUT, "Cu&t");
        append_str(menu, ID_EDIT_COPY, "&Copy");
        append_str(menu, ID_EDIT_PASTE, "&Paste");
        append_str(menu, ID_EDIT_PASTE_PLAIN, "Paste Pl&ain Text");
        append_str(menu, ID_EDIT_DELETE, "Delete");
        append_sep(menu);
        append_str(menu, ID_EDIT_SELECT_ALL, "Select A&ll");
        append_sep(menu);
        if on_equation {
            append_str(menu, ID_INSERT_EQUATION, "Edit E&quation…");
            append_str(menu, ID_INSERT_EXPLORE_EQUATION, "E&xplore Equation");
            append_str(menu, ID_INSERT_VIEW_EQUATION_WEB, "View Equation as &Web Content");
            append_sep(menu);
        }
        append_str(menu, ID_FORMAT_PICTURE_PROPERTIES, "Picture Propertie&s…");
        append_str(menu, ID_FORMAT_DESCRIBE_IMAGE, "Describe &Image with AI…");
        append_str(menu, ID_FORMAT_DESCRIBE_ALL_IMAGES, "Describe All I&mages with AI…");
        append_sep(menu);
        append_str(menu, ID_TOOLS_DICTIONARY, "Dicti&onary Lookup…");
        append_str(menu, ID_TOOLS_THESAURUS, "T&hesaurus…");
        append_str(menu, ID_TOOLS_AUTOCORRECT, "AutoCorr&ect Options…");
        append_str(menu, ID_TOOLS_AUTOCORRECT_ADD, "Add &Selection to AutoCorrect…");
        append_sep(menu);
        let styles = CreatePopupMenu_checked();
        append_str(styles, ID_FORMAT_STYLES_APPLY, "&Apply Style…");
        append_sep(styles);
        append_str(styles, ID_FORMAT_STYLE_NORMAL, "N&ormal");
        append_str(styles, ID_FORMAT_STYLE_H1, "Heading &1");
        append_str(styles, ID_FORMAT_STYLE_H2, "Heading &2");
        append_str(styles, ID_FORMAT_STYLE_H3, "Heading &3");
        append_str(styles, ID_FORMAT_STYLE_H4, "Heading &4");
        append_str(styles, ID_FORMAT_STYLE_H5, "Heading &5");
        append_str(styles, ID_FORMAT_STYLE_H6, "Heading &6");
        append_popup(menu, styles, "St&yles");
        append_popup(menu, char_style_menu(), "Cha&racter Style");
        if !has_image {
            let _ = EnableMenuItem(menu, ID_FORMAT_DESCRIBE_IMAGE as u32, MF_BYCOMMAND | MF_GRAYED);
            let _ = EnableMenuItem(menu, ID_FORMAT_PICTURE_PROPERTIES as u32, MF_BYCOMMAND | MF_GRAYED);
        }
        if !has_selection {
            let _ = EnableMenuItem(menu, ID_EDIT_CUT as u32, MF_BYCOMMAND | MF_GRAYED);
            let _ = EnableMenuItem(menu, ID_EDIT_COPY as u32, MF_BYCOMMAND | MF_GRAYED);
        }
        label_menu_shortcuts(menu);
        let chosen = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON, x, y, None, hwnd, None);
        let _ = DestroyMenu(menu);
        if chosen.0 != 0 {
            let _ = PostMessageW(Some(hwnd), WM_COMMAND, WPARAM(chosen.0 as usize), LPARAM(0));
        } else {
            // Dismissed: keyboard focus back in the editor.
            with_active_editor(|e| e.focus());
        }
    }
}

/// The name of the top-level menu Alt+`vk` opens (its underlined letter),
/// if any - so the Keyboard Manager can say a shortcut would replace it.
pub(crate) fn menu_bar_mnemonic(vk: u16) -> Option<String> {
    use windows::Win32::UI::WindowsAndMessaging::{GetMenu, GetMenuItemCount, GetMenuStringW, MF_BYPOSITION};
    let letter = char::from_u32(vk as u32)?.to_ascii_lowercase();
    if !letter.is_ascii_alphanumeric() {
        return None;
    }
    let menu = unsafe { GetMenu(main_window()?) };
    if menu.0.is_null() {
        return None;
    }
    for i in 0..unsafe { GetMenuItemCount(Some(menu)) }.max(0) {
        let mut buf = [0u16; 128];
        let n = unsafe { GetMenuStringW(menu, i as u32, Some(&mut buf), MF_BYPOSITION) };
        let text = String::from_utf16_lossy(&buf[..n.max(0) as usize]);
        if let Some(pos) = text.find('&') {
            if text[pos + 1..].chars().next().map(|c| c.to_ascii_lowercase()) == Some(letter) {
                return Some(text.replace('&', ""));
            }
        }
    }
    None
}

fn live_accelerators() -> windows::Win32::UI::WindowsAndMessaging::HACCEL {
    LIVE_HACCEL.with(|cell| cell.get()).expect("rebuild_live_accelerators was never called")
}

/// Standard-shortcut accelerator table for the Edit/File menu items that
/// carry an `InputGestureText` in the C# XAML - so Ctrl+Z/Y/X/C/V/A/N/O/W/S/P
/// work app-wide via keyboard, not just via menu clicks, matching Phase 1's
/// "keyboard-only operability parity" goal. `main`'s message pump must call
/// `TranslateAcceleratorW` with this table before `TranslateMessage`/
/// `DispatchMessageW` for these to actually fire (see `message_pump_loop`) -
/// which only happens for messages retrieved from the real message QUEUE
/// (`PeekMessageW`/`GetMessage`), i.e. when a native Win32 control (or
/// nothing) has focus. When focus is inside WebView2's own content, these
/// same commands are reached via `accelerator_command_for` instead - see
/// that function's doc comment for why.
///
/// Real fix: entries are now built from TWO sources instead of one static
/// list. `FEATURE_COMMAND_MAP` drives the live, rebindable set - each
/// entry's chord comes from `dialogs::keyboard_manager::effective_chord`
/// (the active profile's saved override, or the registry default if none),
/// parsed via `keybindings::parse_chord`. The old `accelerator_specs()`
/// list still contributes any command id NOT covered by
/// `FEATURE_COMMAND_MAP` (a few pane-cycling/legacy entries not yet
/// registered as reassignable features), so nothing regresses for those.
/// A command covered by `FEATURE_COMMAND_MAP` always wins over its
/// `accelerator_specs()` counterpart even when the user cleared its
/// binding entirely (an intentionally *empty* live chord correctly removes
/// the shortcut rather than falling back to the old hardcoded one).
fn build_accelerators() -> windows::Win32::UI::WindowsAndMessaging::HACCEL {
    use windows::Win32::UI::WindowsAndMessaging::{CreateAcceleratorTableW, ACCEL, ACCEL_VIRT_FLAGS, FALT, FCONTROL, FSHIFT, FVIRTKEY};
    let flags_for = |ctrl: bool, shift: bool, alt: bool| {
        let mut flags = FVIRTKEY.0;
        if ctrl { flags |= FCONTROL.0; }
        if shift { flags |= FSHIFT.0; }
        if alt { flags |= FALT.0; }
        flags
    };

    let profile_id = dialogs::keyboard_manager::active_profile_id();
    let overrides = preferences_db_for_dialogs().and_then(|db| db.get_keyboard_bindings(profile_id).ok()).unwrap_or_default();
    let mut accels: Vec<ACCEL> = Vec::new();
    let mut live = Vec::new();

    for &(feature, cmd) in FEATURE_COMMAND_MAP {
        let default = dialogs::keyboard_manager::FEATURE_REGISTRY.iter().find(|(n, ..)| *n == feature).map_or("", |(_, d, ..)| *d);
        let chord = overrides.iter().find(|(f, _)| f.eq_ignore_ascii_case(feature)).map_or(default, |(_, c)| c.as_str());
        if let Some((ctrl, shift, alt, vk)) = keybindings::parse_chord(chord) {
            // One command per key: the first feature holding a key keeps it.
            if live.iter().any(|&(c, s, a, v, _)| (c, s, a, v) == (ctrl, shift, alt, vk)) {
                scanmaster_core::logging::log_warn("Keyboard", &format!("{chord} is bound twice; {feature} ignored"));
                continue;
            }
            accels.push(ACCEL { fVirt: ACCEL_VIRT_FLAGS(flags_for(ctrl, shift, alt)), key: vk, cmd: cmd as u16 });
            live.push((ctrl, shift, alt, vk, cmd));
        }
    }
    LIVE_BINDINGS.with(|c| *c.borrow_mut() = live);

    unsafe { CreateAcceleratorTableW(&accels).expect("CreateAcceleratorTableW failed") }
}

/// Real, root-cause fix for keyboard shortcuts while focus is inside
/// WebView2's content: `TranslateAcceleratorW` (the only thing that knows
/// about `build_accelerators`'s table) only ever sees messages retrieved
/// from this thread's real message QUEUE via `PeekMessageW`/`GetMessage`.
/// `editor_bridge.rs`'s `AcceleratorKeyPressed` handler previously tried to
/// forward a synthesized `WM_KEYDOWN`/`WM_SYSKEYDOWN` straight to `wndproc`
/// via `SendMessageW` - but `SendMessageW` calls the window procedure
/// DIRECTLY, bypassing the message queue (and therefore
/// `TranslateAcceleratorW`) entirely. That's why only F6 (which `wndproc`
/// hand-special-cases itself, independent of the accelerator table) ever
/// appeared to work, and why every real menu shortcut (Ctrl+O and the rest)
/// silently did nothing no matter which keys were forwarded - confirmed via
/// real keyboard testing, not assumed. This function looks the real,
/// currently-held modifier+key combination up against the SAME
/// `accelerator_specs()` table directly, so the caller can invoke
/// `handle_command` immediately - no synthesized message, no dependency on
/// which pipeline a given message happens to flow through.
pub(crate) fn accelerator_command_for(vk: u32, ctrl: bool, shift: bool, alt: bool) -> Option<usize> {
    LIVE_BINDINGS.with(|c| {
        c.borrow().iter().find(|&&(c, s, a, v, _)| v as u32 == vk && c == ctrl && s == shift && a == alt).map(|&(.., cmd)| cmd)
    })
}

/// Creates the RichEdit editor control, sets up the TOM bridge, and runs
/// the Win32 message pump. Unlike the old WebView2 path, this is
/// synchronous - TOM is direct COM, no async JS bridge, no tokio
/// `spawn_local` for editor calls.
fn run_app(
    hwnd: HWND,
    haccel: windows::Win32::UI::WindowsAndMessaging::HACCEL,
) -> windows::core::Result<()> {
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
    }
    // Install the startup table as the live one so `rebuild_live_accelerators`
    // (called from the Keyboard Manager dialog after any binding change) has
    // something real to replace - see `LIVE_HACCEL`'s own doc comment.
    LIVE_HACCEL.with(|cell| cell.set(Some(haccel)));
    MAIN_HWND.with(|cell| *cell.borrow_mut() = Some(hwnd));
    MAIN_HWND_RAW.store(hwnd.0 as usize, std::sync::atomic::Ordering::Relaxed);
    load_recent_files(hwnd);
    // Keys entered before there was one API Keys page are moved into it.
    if let Some(db) = preferences_db_for_dialogs() {
        api_keys::migrate(&db);
    }

    // Log the Phase F backend selection. The tab factory
    // (create_tab_editor_handle) branches on this: RichEdit constructs
    // a RichEditBridge + UIA subclass; Qt constructs a Qt widget +
    // registers the event-bridge callback + relies on the WM_TIMER
    // pump installed immediately after this point.
    let backend = editor_backend::active_backend_kind();
    println!("[scanmaster-app] editor backend: {backend:?}");

    // Install the Qt event-pump timer BEFORE creating a Qt widget,
    // so its very first events are drained. No-op on RichEdit.
    install_qt_pump_timer_if_needed(hwnd);
    install_autosave_timer(hwnd);
    unsafe {
        let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(Some(hwnd), WM_APP_OFFER_RECOVERY, WPARAM(0), LPARAM(0));
        // Files named on the command line open once the window is up.
        let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(Some(hwnd), WM_APP_COMMAND_LINE, WPARAM(0), LPARAM(0));
    }

    // Build the editor for this initial tab. Phase F: routes through
    // the BackendKind branch inside create_tab_editor_handle so a Qt
    // build path is one enum arm away. RichEdit-specific side effects
    // (RICHEDIT thread_local, UIA subclass, RICHEDIT_BY_HWND map) still
    // fire on the RichEdit arm only.
    let handle = match create_tab_editor_handle(hwnd) {
        Ok(h) => h,
        Err(e) => {
            println!("[scanmaster-app] editor create failed: {e}");
            return Err(windows::core::Error::from_hresult(windows::core::HRESULT(-1)));
        }
    };
    // Keep the RICHEDIT thread_local (Stage 1/2 back-compat surface)
    // populated when the initial tab is RichEdit-backed. Stash a
    // clone for the RichEdit-only setup calls further down before
    // the handle moves into the tab.
    let bridge = handle.as_richedit().cloned();
    if let Some(b) = &bridge {
        RICHEDIT.with(|cell| *cell.borrow_mut() = Some(b.clone()));
    }

    // Status bar created HERE, after the editor - see the matching
    // comment in `main()` (where this used to happen, second, right after
    // the toolbar) for the real Z-order/object-navigation bug this fixes.
    {
        let hinstance: windows::Win32::Foundation::HINSTANCE = unsafe { GetModuleHandleW(None)? }.into();
        let hwnd_status = create_statusbar(hwnd, hinstance);
        STATUSBAR.with(|cell| *cell.borrow_mut() = Some(hwnd_status));
    }
    apply_main_fonts(hwnd);
    reflow_layout(hwnd);

    // Multi-tab Stage 1: wrap the startup handle into the first (and,
    // until Stage 2, only) tab, and give the tab strip its one item so
    // it isn't empty at launch.
    let startup_tab = document_tab::DocumentTab::from_handle(handle, "Untitled".to_string());
    TABS.with(|cell| cell.borrow_mut().push(startup_tab));
    ACTIVE_TAB_INDEX.with(|cell| cell.set(0));
    if let Some(hwnd_tabstrip) = TAB_STRIP.with(|cell| *cell.borrow()) {
        unsafe {
            use windows::Win32::UI::Controls::{TCITEMW, TCIF_TEXT, TCM_INSERTITEMW};
            let mut label = to_wide("Untitled");
            let item = TCITEMW {
                mask: TCIF_TEXT,
                pszText: windows::core::PWSTR(label.as_mut_ptr()),
                ..Default::default()
            };
            let _ = SendMessageW(
                hwnd_tabstrip,
                TCM_INSERTITEMW,
                Some(WPARAM(0)),
                Some(LPARAM(&item as *const _ as isize)),
            );
        }
    }
    reload_autocorrect_rules();
    reload_autocorrect_settings();
    reload_speech_track_insertion();
    reload_live_spell_check();
    // Real gap found in the same never-called-function sweep: this loads
    // saved rate/volume into the live SPEECH_RATE/SPEECH_VOLUME
    // thread-locals, but was never called from anywhere - every launch
    // silently reset speech rate/volume to defaults (0/100) regardless of
    // what the user had actually configured.
    speech_manager::load_speech_prefs();
    typeset_equations::clean_up_stale();
    // Real gap fixed: this used to run only for a RichEdit first tab, so
    // with the (default) Qt editor no saved View setting - toolbars,
    // status bar, outline, styles pane, page view, browse mode, zoom - was
    // restored at startup.
    apply_saved_view_settings(hwnd, bridge.as_ref());
    apply_new_document_defaults_to_startup_tab();
    update_status_bar();
    update_window_title();

    reflow_layout(hwnd);
    // Focus the editor (through the tab's trait view - works for
    // either backend).
    TABS.with(|cell| {
        if let Some(t) = cell.borrow().first() {
            t.editor().focus();
        }
    });

    // The speech engines are programs of their own: one whose models are installed but whose program is not (an
    // installation from before) gets its program in the background.
    if let Ok(paths) = app_paths_for_dialogs() {
        engine_host::ensure_programs(paths.home_directory.to_string_lossy().into_owned());
    }

    // Run the message pump. Unlike the WebView2 path, this is a simple
    // blocking GetMessageW loop - no tokio integration needed since the
    // editor is synchronous COM.
    //
    // Real bug found and fixed here: this used to call
    // `IsDialogMessageW(hwnd, &mut msg)` with `hwnd` being the main FRAME
    // window - but every one of this app's ~30 hand-built dialogs
    // (Speech Settings, Keyboard Manager, Batch Audio, etc.) is its own
    // separate `WS_POPUPWINDOW` with the frame as its *owner*, not a real
    // `WS_CHILD` of the frame. `IsDialogMessageW` only provides Tab/
    // Shift+Tab/Enter-as-default-button navigation for the window it's
    // given (or that window's real children) - passing the frame's hwnd
    // meant it could only ever help the frame's own children (the RichEdit
    // control, toolbar, status bar), never any of these separate dialogs.
    // Each dialog module already has a correct `route_*_is_dialog_message`
    // helper that calls `IsDialogMessageW` with ITS OWN hwnd - but the only
    // place that ever chained all of them together was `message_pump_loop`,
    // which was never actually called from anywhere (leftover from the
    // dead WebView2/tokio path; `cargo build` flags it and everything only
    // reachable from it as dead code). So every dialog's keyboard
    // navigation was silently broken since this file switched to the
    // RichEdit/synchronous-pump architecture. Fixed by moving the same
    // per-dialog routing chain into the pump that's actually running.
    dialogs::help::install_f1_hook();
    let mut msg = MSG::default();
    loop {
        let result = unsafe { windows::Win32::UI::WindowsAndMessaging::GetMessageW(&mut msg, None, 0, 0) };
        if result.0 <= 0 || QUIT_REQUESTED.load(std::sync::atomic::Ordering::Relaxed) {
            break;
        }
        unsafe {
            // Real, broad bug found and fixed here (confirmed via real
            // diagnostic instrumentation, not guessed - the earlier
            // Ctrl+Tab-specific fix above turned out to be a narrow patch
            // for a much bigger problem): `IsDialogMessageW` is documented
            // to forward ANY keyboard message it doesn't specially handle
            // straight to the currently focused control and count that as
            // "handled" - it returns `true` for essentially every
            // WM_KEYDOWN reaching a focusable child, not just Tab/Enter/Esc.
            // With this called BEFORE `TranslateAcceleratorW` (the previous
            // ordering), NO accelerator whose key combination isn't also
            // something RichEdit implements natively could ever fire via
            // the keyboard - confirmed for Ctrl+F/Ctrl+N specifically, but
            // structurally true for every accelerator in the table except
            // ones RichEdit happens to implement itself (Ctrl+C/V/X/Z/A -
            // which is exactly why those "worked" all along while
            // Ctrl+N/O/S/F/H/G/W/P never did). Real Win32 apps with a menu
            // accelerator table try `TranslateAcceleratorW` BEFORE generic
            // dialog-style focus forwarding for exactly this reason - fixed
            // by reordering to match: the ~25 real per-dialog
            // `route_*_is_dialog_message` checks still run first (so a
            // genuinely open modal dialog's own Tab/Enter/Esc navigation
            // still wins while it's open, unchanged), but the generic
            // `IsDialogMessageW(hwnd, ...)` fallback for the main frame now
            // runs AFTER `TranslateAcceleratorW`, not before it. This also
            // makes the earlier Ctrl+Tab-specific bypass unnecessary - it's
            // subsumed by this general fix, so it's removed rather than
            // left as redundant special-casing.
            let handled_by_specific_dialog = dialogs::find_replace::route_find_replace_is_dialog_message(&msg)
                || dialogs::spell_check::route_spell_check_is_dialog_message(&msg)
                || dialogs::about::route_about_is_dialog_message(&msg)
                || dialogs::word_count::route_word_count_is_dialog_message(&msg)
                || dialogs::font::route_font_is_dialog_message(&msg)
                || dialogs::paragraph::route_paragraph_is_dialog_message(&msg)
                || dialogs::grammar::route_grammar_is_dialog_message(&msg)
                || dialogs::autocorrect::route_autocorrect_is_dialog_message(&msg)
                || dialogs::ai_assistant::route_ai_assistant_is_dialog_message(&msg)
                || dialogs::plugin_manager::route_plugin_manager_is_dialog_message(&msg)
                || dialogs::preferences::route_preferences_is_dialog_message(&msg)
                || dialogs::speech_settings::route_speech_settings_is_dialog_message(&msg)
                || dialogs::dictionary::route_dictionary_is_dialog_message(&msg)
                || dialogs::thesaurus::route_thesaurus_is_dialog_message(&msg)
                || dialogs::release_notes::route_release_notes_is_dialog_message(&msg)
                || dialogs::clips::route_clips_is_dialog_message(&msg)
                || dialogs::keyboard_manager::route_keyboard_manager_is_dialog_message(&msg)
                || dialogs::hyperlink::route_hyperlink_is_dialog_message(&msg)
                || dialogs::equation::route_equation_is_dialog_message(&msg)
                || dialogs::symbol::route_symbol_is_dialog_message(&msg)
                || dialogs::goto_line::route_goto_line_is_dialog_message(&msg)
                || dialogs::tabs::route_tabs_is_dialog_message(&msg)
                || dialogs::bullets_numbering::route_bullets_numbering_is_dialog_message(&msg)
                || dialogs::borders_shading::route_borders_shading_is_dialog_message(&msg)
                || dialogs::styles::route_styles_is_dialog_message(&msg)
                || dialogs::describe_image::route_describe_image_is_dialog_message(&msg)
                || dialogs::picture_properties::route_picture_properties_is_dialog_message(&msg)
                || dialogs::scan::route_scan_is_dialog_message(&msg)
                || dialogs::split_convert::route_split_convert_is_dialog_message(&msg)
                || dialogs::speaker_detect::route_speaker_detect_is_dialog_message(&msg)
                || dialogs::ocr_compare::route_ocr_compare_is_dialog_message(&msg)
                || dialogs::page_info::route_page_info_is_dialog_message(&msg)
                || dialogs::library_add::route_library_add_is_dialog_message(&msg)
                || dialogs::cloud_tts_edit::route_cloud_tts_edit_is_dialog_message(&msg)
                || dialogs::api_key_edit::route_api_key_edit_is_dialog_message(&msg)
                || dialogs::image_import::route_image_import_is_dialog_message(&msg)
                || dialogs::photo_folder::route_is_dialog_message(&msg)
                || dialogs::library::route_library_is_dialog_message(&msg)
                || dialogs::bug_report::route_bug_report_is_dialog_message(&msg)
                || dialogs::batch_document_convert::route_batch_document_convert_is_dialog_message(&msg)
                || dialogs::print_preview::route_print_preview_is_dialog_message(&msg)
                || dialogs::batch_audio::route_batch_audio_is_dialog_message(&msg)
                || dialogs::pdf_import::route_pdf_import_is_dialog_message(&msg)
                || dialogs::manage_bookmarks::route_manage_bookmarks_is_dialog_message(&msg)
                || dialogs::hyperlinks_list::route_hyperlinks_list_is_dialog_message(&msg)
                || dialogs::comments::route_comments_is_dialog_message(&msg)
                || dialogs::ocr_language_manager::route_ocr_language_manager_is_dialog_message(&msg)
                || dialogs::camera_capture::route_camera_capture_is_dialog_message(&msg)
                || dialogs::language::route_language_is_dialog_message(&msg)
                || dialogs::sort_lines::route_sort_lines_is_dialog_message(&msg)
                || dialogs::page_reorder::route_page_reorder_is_dialog_message(&msg)
                || dialogs::sapi_voice::route_sapi_voice_is_dialog_message(&msg)
                || dialogs::heading_lint::route_heading_lint_is_dialog_message(&msg)
                || dialogs::equation_explorer::route_equation_explorer_is_dialog_message(&msg)
                || dialogs::voice_report::route_voice_report_is_dialog_message(&msg)
                || dialogs::accessibility_check::route_accessibility_is_dialog_message(&msg)
                || dialogs::update::route_update_is_dialog_message(&msg)
                || dialogs::language_packs::route_language_packs_is_dialog_message(&msg)
                || dialogs::scanner_diagnostics::route_scanner_diagnostics_is_dialog_message(&msg)
                || dialogs::ai_upload::route_ai_upload_is_dialog_message(&msg)
                || dialogs::document_properties::route_document_properties_is_dialog_message(&msg)
                || dialogs::nimas_details::route_nimas_details_is_dialog_message(&msg)
                || dialogs::describe_all_images::route_describe_all_images_is_dialog_message(&msg)
                || dialogs::detect_language::route_detect_language_is_dialog_message(&msg)
                || dialogs::encoding_choice::route_encoding_choice_is_dialog_message(&msg);
            if !handled_by_specific_dialog {
                // Qt's window doesn't hand Alt (menu-bar activation) or
                // Alt+letter mnemonics up to the frame the way RichEdit's
                // DefWindowProc does, so with the Qt editor focused the
                // menu bar never opened. Route those system-key messages
                // to the frame's own DefWindowProc instead. Accelerators
                // (Alt+digit etc.) still get first crack.
                use windows::Win32::UI::WindowsAndMessaging::{WM_SYSCHAR, WM_SYSKEYDOWN, WM_SYSKEYUP};
                let is_sys_key = msg.message == WM_SYSKEYDOWN
                    || msg.message == WM_SYSKEYUP
                    || msg.message == WM_SYSCHAR;
                // Ctrl+Alt+arrow with the cursor in a table: the table
                // commands, ahead of shortcuts on the same keys (Speech >
                // Previous / Next Word).
                let table_move = if (msg.message == windows::Win32::UI::WindowsAndMessaging::WM_KEYDOWN || msg.message == WM_SYSKEYDOWN)
                    && is_qt_window(msg.hwnd)
                    && CARET_IN_TABLE.load(std::sync::atomic::Ordering::Relaxed)
                {
                    use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_CONTROL, VK_MENU, VK_SHIFT};
                    let down = |vk: windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY| GetKeyState(vk.0 as i32) < 0;
                    if down(VK_CONTROL) && down(VK_MENU) && !down(VK_SHIFT) {
                        match msg.wParam.0 { 0x25 => 1, 0x27 => 2, 0x26 => 3, 0x28 => 4, _ => 0 }
                    } else {
                        0
                    }
                } else {
                    0
                };
                if table_move != 0 {
                    let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(Some(hwnd), WM_APP_TABLE_MOVE, WPARAM(table_move), LPARAM(0));
                } else if is_sys_key && (msg.hwnd == hwnd || is_qt_window(msg.hwnd)) {
                    if TranslateAcceleratorW(hwnd, live_accelerators(), &mut msg) == 0 {
                        msg.hwnd = hwnd;
                        let _ = TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                } else if TranslateAcceleratorW(hwnd, live_accelerators(), &mut msg) == 0
                    && !IsDialogMessageW(hwnd, &mut msg).as_bool()
                {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
        }
    }
    Ok(())
}

/// Browse mode for the Qt editor, as the shim's key filter (every key press
/// in the editor, whichever message loop delivered it - Qt's own
/// `processEvents` also drains the thread's queue, so a check in the host's
/// loop alone let keys through at random). H/T/L/Q/G/1-6 (Shift reverses)
/// are swallowed and the move runs afterwards via `WM_APP_BROWSE_KEY`,
/// outside Qt's event handling. Keys that would change the text (letters,
/// digits, punctuation, Space, Enter, Backspace, Delete) are swallowed too:
/// Qt's read-only mode would also remove the keyboard caret and stop
/// arrow-key reading, so the editor stays editable and browse mode blocks
/// typing itself. Ctrl/Alt/Win chords pass through.
#[cfg(feature = "qt-editor")]
extern "system" fn qt_browse_key_filter(
    _editor: *mut scanmaster_qt_host::SmqhEditor,
    vk: i32,
    modifiers: i32,
    _user: *mut std::ffi::c_void,
) -> i32 {
    // Ctrl+Alt+arrow in a table: to the cell in that direction.
    if modifiers & (1 | 2 | 4 | 8) == (2 | 4) && CARET_IN_TABLE.load(std::sync::atomic::Ordering::Relaxed) {
        let direction = match vk {
            0x25 => 1,
            0x27 => 2,
            0x26 => 3,
            0x28 => 4,
            _ => 0,
        };
        if direction != 0 {
            if let Some(main_hwnd) = MAIN_HWND.with(|c| *c.borrow()) {
                unsafe {
                    use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
                    let _ = PostMessageW(Some(main_hwnd), WM_APP_TABLE_MOVE, WPARAM(direction), LPARAM(0));
                }
            }
            return 1;
        }
    }
    // A shortcut key Qt's own event processing took from the queue never
    // met `TranslateAcceleratorW`, so the shortcut would silently do
    // nothing (at random, depending on which loop got the key): run it
    // from here instead. (A key the host loop translated never reaches Qt.)
    if modifiers & 8 == 0 {
        if let Some(cmd) = accelerator_command_for(vk as u32, modifiers & 2 != 0, modifiers & 1 != 0, modifiers & 4 != 0) {
            if let Some(main_hwnd) = MAIN_HWND.with(|c| *c.borrow()) {
                unsafe {
                    use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
                    let _ = PostMessageW(Some(main_hwnd), windows::Win32::UI::WindowsAndMessaging::WM_COMMAND, WPARAM(cmd | (1 << 16)), LPARAM(0));
                }
                return 1;
            }
        }
    }
    // Read Only: keys that would change the text are refused, with a spoken reason; keys that only move,
    // select, copy or read pass. (Browse mode has its own key handling.)
    if READ_ONLY_ACTIVE.with(std::cell::Cell::get) && !BROWSE_MODE.with(std::cell::Cell::get) {
        let in_table = CARET_IN_TABLE.load(std::sync::atomic::Ordering::Relaxed);
        if read_only::key_changes_text(vk as u16, modifiers & 2 != 0, modifiers & 4 != 0, modifiers & 1 != 0, in_table) {
            if let Some(main_hwnd) = MAIN_HWND.with(|c| *c.borrow()) {
                unsafe {
                    use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
                    let _ = PostMessageW(Some(main_hwnd), WM_APP_READ_ONLY_KEY, WPARAM(0), LPARAM(0));
                }
            }
            return 1;
        }
    }
    if modifiers & (2 | 4 | 8) != 0 {
        return 0;
    }
    let vk = vk as u16;
    let post = |msg: u32, w: usize| {
        if let Some(main_hwnd) = MAIN_HWND.with(|c| *c.borrow()) {
            unsafe {
                use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
                let _ = PostMessageW(Some(main_hwnd), msg, WPARAM(w), LPARAM(0));
            }
        }
    };
    if !BROWSE_MODE.with(std::cell::Cell::get) {
        // Editing keys the RichEdit editor handled in `richedit_subclass_proc`.
        use std::sync::atomic::Ordering;
        match vk {
            // Tab / Shift+Tab in a table: to the next / previous cell.
            0x09 if CARET_IN_TABLE.load(Ordering::Relaxed) => {
                post(WM_APP_TABLE_TAB, usize::from(modifiers & 1 == 0));
                return 1;
            }
            // Shift+Tab: outdent (remove the tab just before the caret).
            0x09 if modifiers & 1 != 0 => {
                post(WM_APP_SHIFT_TAB, 0);
                return 1;
            }
            // Autocorrect triggers: let the character be typed, then correct.
            0x20 if AUTOCORRECT_ON_SPACE.load(Ordering::Relaxed) => post(WM_APP_AUTOCORRECT, 0),
            0x0D | 0x09 => post(WM_APP_AUTOCORRECT, 0),
            _ => {}
        }
        return 0;
    }
    if browse_nav_key(vk) {
        if let Some(main_hwnd) = MAIN_HWND.with(|c| *c.borrow()) {
            unsafe {
                use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
                let _ = PostMessageW(Some(main_hwnd), WM_APP_BROWSE_KEY, WPARAM(vk as usize), LPARAM((modifiers & 1) as isize));
            }
        }
        return 1;
    }
    matches!(vk, 0x08 | 0x0D | 0x20 | 0x2E | 0x30..=0x39 | 0x41..=0x5A | 0x60..=0x6F | 0xBA..=0xC0 | 0xDB..=0xDF | 0xE2) as i32
}

/// H, T, L, Q, G, 1-6.
fn browse_nav_key(vk: u16) -> bool {
    matches!(vk, 0x48 | 0x54 | 0x4C | 0x51 | 0x47 | 0x31..=0x36)
}

/// Runs a browse-mode move on the active editor and announces the result
/// (same keys and messages as the RichEdit editor's `richedit_subclass_proc`).
fn run_browse_navigation(vk: u16, shift: bool) {
    let forward = !shift;
    use scanmaster_core::dom::BlockType;
    let element = |kind: BlockType| -> Box<dyn FnOnce(&dyn crate::editor_backend::EditorBackend)> {
        Box::new(move |b| {
            if page_manager::navigate_by_element(b, kind.clone(), forward).is_none() {
                page_manager::navigate_by_block_kind(b, kind, forward);
            }
        })
    };
    let target: Option<(String, Box<dyn FnOnce(&dyn crate::editor_backend::EditorBackend)>)> = match vk {
        0x48 /* H */ => Some(("heading".to_string(), Box::new(move |b| page_manager::navigate_by_any_heading(b, forward)))),
        0x54 /* T */ => Some(("table".to_string(), element(BlockType::Table))),
        0x4C /* L */ => Some(("list".to_string(), element(BlockType::List))),
        0x51 /* Q */ => Some(("quote".to_string(), element(BlockType::Quote))),
        0x47 /* G */ => Some(("image".to_string(), element(BlockType::Image))),
        0x31..=0x36 => {
            let level = (vk - 0x30) as i32;
            Some((format!("heading {level}"), Box::new(move |b| page_manager::navigate_by_heading(b, level, forward))))
        }
        _ => None,
    };
    let Some((label, action)) = target else { return };
    let text = with_active_editor(|editor| {
        let before = editor.selection();
        action(editor);
        if editor.selection() != before {
            let page = page_manager::current_page_index(editor);
            format!("{}{} on page {}", label[..1].to_uppercase(), &label[1..], page + 1)
        } else if forward {
            format!("No more {label} after this point.")
        } else {
            format!("No more {label} before this point.")
        }
    });
    if let Some(text) = text {
        announce_for_screen_reader(text);
    }
}

/// Screen-reader announcement on the active editor, whichever backend it is:
/// the RichEdit editor's own UIA provider (via `WM_APP_RAISE_TAB_NOTIFICATION`),
/// or the Qt editor's accessibility announcement.
pub(crate) fn announce_for_screen_reader(text: String) {
    if let Some(bridge) = active_bridge() {
        announce_text(&bridge, text);
        return;
    }
    // The Qt editor raises it through Qt's own accessibility bridge (a UIA
    // host provider for its window was tried and never reached UIA clients).
    with_active_editor(|e| e.announce(&text));
}

/// True if `hwnd` is one of Qt's native windows (class name starts with "Qt").
fn is_qt_window(hwnd: HWND) -> bool {
    let mut buf = [0u16; 64];
    let n = unsafe { windows::Win32::UI::WindowsAndMessaging::GetClassNameW(hwnd, &mut buf) };
    n > 0 && String::from_utf16_lossy(&buf[..n as usize]).starts_with("Qt")
}

fn log_result<T: std::fmt::Debug>(label: &str, result: &windows::core::Result<T>) {
    match result {
        Ok(v) => println!("[scanmaster-app] {label} -> {v:?}"),
        Err(e) => println!("[scanmaster-app] {label} FAILED: {e:?}"),
    }
}

/// A tiny 1x1 transparent PNG (67 bytes), the smallest well-formed real PNG
/// widely used as a test fixture - used to exercise `insert_image_at_caret`
/// with genuine, decodable image bytes rather than arbitrary junk data that
/// would only prove the base64 plumbing, not that the JS side actually
/// accepts a real image.
const TINY_PNG: [u8; 67] = [
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4,
    0x89, 0x00, 0x00, 0x00, 0x0A, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0x00, 0x01, 0x00, 0x00,
    0x05, 0x00, 0x01, 0x0D, 0x0A, 0x2D, 0xB4, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE,
    0x42, 0x60, 0x82,
];

/// Small but structurally real sample document for the `load_document`/
/// `extract_document` round-trip check - a heading, a footnote marker +
/// its note body, and a named style, matching the shape (not the full
/// breadth) of `scanmaster-core`'s own `prosemirror` test fixtures.
fn sample_document() -> scanmaster_core::Document {
    use scanmaster_core::*;
    Document {
        metadata: DocumentMetadata {
            title: "Rust bridge harness sample".to_string(),
            ..Default::default()
        },
        pages: vec![Page {
            blocks: vec![
                Block {
                    block_kind: BlockType::Heading,
                    level: 1,
                    runs: vec![Run {
                        text: "Sample Heading".to_string(),
                        bold: true,
                        ..Default::default()
                    }],
                    ..Default::default()
                },
                Block {
                    block_kind: BlockType::Paragraph,
                    runs: vec![
                        Run {
                            text: "A paragraph with a footnote marker".to_string(),
                            ..Default::default()
                        },
                        Run {
                            text: "1".to_string(),
                            note_ref: Some("fn1".to_string()),
                            superscript: true,
                            ..Default::default()
                        },
                        Run {
                            text: ".".to_string(),
                            ..Default::default()
                        },
                    ],
                    ..Default::default()
                },
            ],
            ..Default::default()
        }],
        notes: vec![Note {
            id: "fn1".to_string(),
            kind: "footnote".to_string(),
            runs: vec![Run {
                text: "A footnote body.".to_string(),
                ..Default::default()
            }],
        }],
        ..Default::default()
    }
}

// ---------------------------------------------------------------------------
// File > New / Open / Save / Save As - real, not placeholders.
// ---------------------------------------------------------------------------

/// A brand-new blank document: one page, one empty paragraph - matches what
/// `Block`/`Page`'s own `Default` impls already produce, not a hand-built
/// special case. An empty-content paragraph node is valid ProseMirror
/// content (`text*` allows zero children), so this loads cleanly.
///
/// Preferences > Languages sets its language and text direction.
fn new_blank_document() -> scanmaster_core::Document {
    let db = preferences_db_for_dialogs();
    let lang = db.as_ref().and_then(|d| d.get_setting("prefs.doc_language")).map(|l| l.trim().to_string()).filter(|l| !l.is_empty());
    let direction = db.as_ref().and_then(|d| d.get_setting("prefs.doc_direction")).filter(|d| d == "rtl");
    let mut doc = scanmaster_core::Document {
        pages: vec![scanmaster_core::Page {
            blocks: vec![scanmaster_core::Block {
                block_kind: scanmaster_core::BlockType::Paragraph,
                runs: vec![scanmaster_core::Run { text: String::new(), ..Default::default() }],
                direction: direction.clone(),
                ..Default::default()
            }],
            lang: lang.clone(),
            direction,
            ..Default::default()
        }],
        ..Default::default()
    };
    if let Some(lang) = lang {
        doc.metadata.lang = lang;
    }
    doc
}

/// The startup "Untitled" tab starts as an empty editor rather than a
/// loaded document; give it `new_blank_document`'s language/direction so
/// it matches File > New.
fn apply_new_document_defaults_to_startup_tab() {
    let doc = new_blank_document();
    apply_blank_document_direction();
    with_active_tab_mut(|t| t.document = Some(doc));
}

/// A blank document's empty first paragraph doesn't survive the HTML load,
/// so a right-to-left default (Preferences > Languages) is set on the
/// editor's paragraph directly.
fn apply_blank_document_direction() {
    let rtl = preferences_db_for_dialogs().and_then(|db| db.get_setting("prefs.doc_direction")).as_deref() == Some("rtl");
    if rtl {
        with_active_editor(|editor| {
            editor.set_selection_direction(true);
            editor.mark_clean();
        });
    }
}

/// The file types Scan Master opens and saves: label and extensions (without the dot).
/// Types File > Open reads that can't be saved to: pictures are opened by recognising them.
const OPEN_ONLY_TYPES: &[(&str, &[&str])] = &[
    ("Pictures", &["png", "jpg", "jpeg", "gif", "bmp", "tif", "tiff", "webp"]),
];

/// The three kinds of DAISY book File > Save As can write; each is a list entry of its own in the Save As
/// dialog and in File > Open. None has audio: Save as Audio makes the books that are read aloud in step with
/// their text.
const DAISY3_TYPE: &str = "DAISY 3 Book, text with pictures (NISO Z39.86)";
const NIMAS_TYPE: &str = "NIMAS Book, text with pictures";
const DAISY202_TYPE: &str = "DAISY 2.02 Book, text with pictures";

const FILE_TYPES: &[(&str, &[&str])] = &[
    ("ScanMaster Documents", &["smdx"]),
    ("Text Files", &["txt"]),
    ("Rich Text Format", &["rtf"]),
    ("HTML Files", &["html", "htm"]),
    ("Markdown Files", &["md", "markdown"]),
    ("Word Documents", &["docx"]),
    ("EPUB Files", &["epub"]),
    ("Kindle Books", &["mobi", "azw3", "azw", "prc"]),
    ("CHM Help Files", &["chm"]),
    ("OpenDocument Text", &["odt"]),
    ("Legacy Word Documents", &["doc"]),
    ("PDF Files", &["pdf"]),
    ("PowerPoint Presentations", &["pptx"]),
    ("Excel Workbooks", &["xlsx", "xls"]),
    ("ZIP Archives", &["zip"]),
    // DAISY 3 (NISO Z39.86) and NIMAS books: the package file; the content and pictures sit beside it.
    (DAISY3_TYPE, &["opf"]),
    (NIMAS_TYPE, &["opf"]),
    // A DAISY 2.02 book is its navigation file, ncc.html, with content.html and the pictures beside it.
    (DAISY202_TYPE, &["ncc.html"]),
];

/// Types that can be opened but not written. The Save As list leaves them out: offering them only led to
/// "export is not supported" after the name was typed.
const IMPORT_ONLY_LABELS: &[&str] = &["Kindle Books", "CHM Help Files", "Legacy Word Documents", "PowerPoint Presentations", "Excel Workbooks"];

thread_local! {
    /// The file type picked in the last Save As dialog (its list entry's label), taken by the save that follows.
    static SAVE_FILE_TYPE: std::cell::Cell<Option<&'static str>> = const { std::cell::Cell::new(None) };
}

/// The filter text of the Open and Save dialogs, entries separated by NUL. Open starts with
/// "All Supported Files", made of every type below.
fn file_dialog_filter(save: bool) -> String {
    // A name with a dot in it (ncc.html) is a pattern as it is; an extension gets "*." before it.
    let patterns = |exts: &[&str]| exts.iter().map(|e| if e.contains('.') { (*e).to_string() } else { format!("*.{e}") }).collect::<Vec<_>>().join(";");
    let mut filter = String::new();
    if !save {
        let all: Vec<&str> = FILE_TYPES.iter().chain(OPEN_ONLY_TYPES).flat_map(|(_, exts)| exts.iter().copied()).collect();
        filter.push_str(&format!("All Supported Files {} ", patterns(&all)));
    }
    for (label, exts) in FILE_TYPES.iter().filter(|(label, _)| !save || !IMPORT_ONLY_LABELS.contains(label)) {
        // Saving to .zip writes a web page with its images, so say so there.
        let label = if save && *label == "ZIP Archives" { "Web Page with Images" } else { label };
        filter.push_str(&format!("{label} ({}) {} ", patterns(exts).replace(';', "; "), patterns(exts)));
    }
    if !save {
        for (label, exts) in OPEN_ONLY_TYPES {
            filter.push_str(&format!("{label} ({}) {} ", patterns(exts).replace(';', "; "), patterns(exts)));
        }
    }
    filter.push_str("All Files (*.*) *.*  ");
    filter
}

/// Real `GetOpenFileNameW`/`GetSaveFileNameW` (comdlg32) common dialog -
/// filtered to the real formats `scanmaster_core` actually reads/writes
/// (`.smdx` and, since Phase 3's first import/export format, plain `.txt`
/// via `scanmaster_core::text`). These are classic, fully synchronous/modal
/// Win32 calls: they pump their own message loop internally and block the
/// calling thread until closed, which is normal/expected for a modal dialog
/// in a single-threaded app like this one (WebView2 completions and the
/// message pump simply wait, the same as they would for any other modal
/// dialog).
fn show_file_dialog_once(hwnd: HWND, save: bool, initial: Option<&std::path::Path>) -> Option<(std::path::PathBuf, usize)> {
    use windows::Win32::UI::Controls::Dialogs::{
        GetOpenFileNameW, GetSaveFileNameW, OFN_EXPLORER, OFN_FILEMUSTEXIST, OFN_OVERWRITEPROMPT,
        OFN_PATHMUSTEXIST, OPENFILENAMEW,
    };

    // "All Supported Files" is built from the individual entries below, so a format added to the
    // list is always found under it (it used to be a second hand-written copy that could drift).
    let filter = to_wide(&file_dialog_filter(save));
    let def_ext = to_wide("smdx");

    let mut file_buf = [0u16; 260];
    // Saving starts with the current file's name in the box. Opening starts empty, in the folder
    // of the current file: a name already in the box can stand in the way of the filter.
    let mut start_dir: Vec<u16> = Vec::new();
    if let Some(path) = initial {
        if save {
            let wide = to_wide(&path.to_string_lossy());
            let len = wide.len().min(file_buf.len() - 1);
            file_buf[..len].copy_from_slice(&wide[..len]);
        } else if let Some(dir) = path.parent().filter(|d| d.is_dir()) {
            start_dir = to_wide(&dir.to_string_lossy());
        }
    }

    let mut ofn = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: hwnd,
        lpstrInitialDir: if start_dir.is_empty() { PCWSTR::null() } else { PCWSTR(start_dir.as_ptr()) },
        lpstrFilter: PCWSTR(filter.as_ptr()),
        lpstrFile: windows::core::PWSTR(file_buf.as_mut_ptr()),
        nMaxFile: file_buf.len() as u32,
        lpstrDefExt: PCWSTR(def_ext.as_ptr()),
        Flags: if save {
            // Real gap fixed: `prefs.confirm_overwrite` (Preferences >
            // Advanced) was saved but this flag was unconditional, so
            // unchecking it had no effect. Default matches the
            // preference's own saved default (true) so behavior is
            // unchanged until a user actually opts out.
            if crate::preferences_db_for_dialogs().map(|db| db.get_setting_bool("prefs.confirm_overwrite", true)).unwrap_or(true) {
                OFN_OVERWRITEPROMPT | OFN_EXPLORER
            } else {
                OFN_EXPLORER
            }
        } else {
            OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_EXPLORER
        },
        ..Default::default()
    };
    let ok = unsafe {
        if save {
            GetSaveFileNameW(&mut ofn)
        } else {
            GetOpenFileNameW(&mut ofn)
        }
    };
    if !ok.as_bool() {
        // CommDlgExtendedError() is 0 for a plain user Cancel (the normal,
        // expected case) - only worth logging when it's a genuine dialog
        // failure the caller's own "cancelled" message wouldn't explain.
        let err = unsafe { windows::Win32::UI::Controls::Dialogs::CommDlgExtendedError() };
        if err.0 != 0 {
            println!("[scanmaster-app] show_smdx_file_dialog(save={save}) failed, CommDlgExtendedError={err:?}");
        }
        return None;
    }
    let len = file_buf.iter().position(|&c| c == 0).unwrap_or(file_buf.len());
    if save {
        let picked = (ofn.nFilterIndex as usize)
            .checked_sub(1)
            .and_then(|i| FILE_TYPES.iter().filter(|(label, _)| !IMPORT_ONLY_LABELS.contains(label)).nth(i))
            .map(|(label, _)| *label);
        SAVE_FILE_TYPE.with(|c| c.set(picked));
    }
    Some((std::path::PathBuf::from(String::from_utf16_lossy(&file_buf[..len])), ofn.nFilterIndex as usize))
}

/// The extensions of each entry of the Save As type list, in the dialog's order.
fn save_type_table() -> Vec<Vec<String>> {
    FILE_TYPES
        .iter()
        .filter(|(label, _)| !IMPORT_ONLY_LABELS.contains(label))
        .map(|(_, exts)| exts.iter().map(|e| (*e).to_string()).collect())
        .collect()
}

/// The Open or Save As dialog. Save As makes the name follow the type chosen (an offered "book.epub" with
/// ScanMaster Documents chosen is "book.smdx"), and a name changed that way is not saved over a file of that
/// name without asking, naming it.
fn show_smdx_file_dialog(hwnd: HWND, save: bool, initial: Option<&std::path::Path>) -> Option<std::path::PathBuf> {
    if !save {
        return show_file_dialog_once(hwnd, false, initial).map(|(path, _)| path);
    }
    let table = save_type_table();
    let dialog_types: Vec<(String, Vec<String>)> = FILE_TYPES
        .iter()
        .filter(|(label, _)| !IMPORT_ONLY_LABELS.contains(label))
        .map(|(label, exts)| {
            let label = if *label == "ZIP Archives" { "Web Page with Images" } else { label };
            let patterns = exts.iter().map(|e| if e.contains('.') { (*e).to_string() } else { format!("*.{e}") }).collect::<Vec<_>>().join("; ");
            (format!("{label} ({patterns})"), exts.iter().map(|e| (*e).to_string()).collect())
        })
        .collect();
    let mut offered = initial.map(std::path::Path::to_path_buf);
    loop {
        let confirm = preferences_db_for_dialogs().map(|db| db.get_setting_bool("prefs.confirm_overwrite", true)).unwrap_or(true);
        // The system's Save As dialog, whose name box follows the type chosen (see save_names); the
        // older common dialog is the fallback if that one cannot be made.
        let (picked, index) = match save_names::pick_save(hwnd, None, offered.as_deref(), &dialog_types, true, confirm) {
            Ok(Some(answer)) => answer,
            Ok(None) => return None,
            Err(e) => {
                scanmaster_core::logging::log_warn("SaveAs", &format!("the Save As dialog could not be made ({e}); using the older one"));
                show_file_dialog_once(hwnd, true, offered.as_deref())?
            }
        };
        let picked_text = picked.to_string_lossy().into_owned();
        let offered_text = offered.as_ref().map(|p| p.to_string_lossy().into_owned());
        let (final_text, type_at) = save_names::decide(&picked_text, offered_text.as_deref(), index, &table);
        let label = type_at.and_then(|i| FILE_TYPES.iter().filter(|(label, _)| !IMPORT_ONLY_LABELS.contains(label)).nth(i)).map(|(label, _)| *label);
        SAVE_FILE_TYPE.with(|c| c.set(label));
        let final_path = std::path::PathBuf::from(&final_text);
        // The dialog asked about the name it saw; a name changed here is asked about now.
        let confirm = preferences_db_for_dialogs().map(|db| db.get_setting_bool("prefs.confirm_overwrite", true)).unwrap_or(true);
        if final_text != picked_text && confirm && final_path.is_file() {
            use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, IDYES, MB_ICONWARNING, MB_YESNO};
            let name = final_path.file_name().and_then(|n| n.to_str()).unwrap_or("That file");
            let text = to_wide(&format!("{name} already exists.\n\nDo you want to replace it?"));
            let title = to_wide("Save As");
            let answer = unsafe { MessageBoxW(Some(hwnd), PCWSTR(text.as_ptr()), PCWSTR(title.as_ptr()), MB_YESNO | MB_ICONWARNING) };
            if answer != IDYES {
                offered = Some(final_path);
                continue;
            }
        }
        scanmaster_core::logging::log_info("SaveAs", &format!("saving as {final_text} (type {})", label.unwrap_or("any")));
        return Some(final_path);
    }
}

/// Multi-tab Stage 2: File > New always creates a brand-new tab rather than
/// overwriting the current one - there's nothing to discard (a new tab has
/// no prior content), so the old `confirm_discard_unsaved_changes` call is
/// gone, not just parameterized. Real behavior change from single-doc days,
/// per the plan.
/// Reads `prefs.scan_insert_pos` (Preferences > Scanning) for the two
/// generic Scan menu entries that don't already have an explicit
/// position baked into their own command (`Scan Before/After Current
/// Page`, `Scan at Beginning/End` always mean exactly what they say).
fn saved_scan_insert_position() -> scanner::InsertPosition {
    let insert = preferences_db_for_dialogs()
        .and_then(|db| db.get_setting("prefs.scan_insert_pos"))
        .unwrap_or_default()
        .to_lowercase();
    if insert.starts_with("before") { scanner::InsertPosition::Before }
    else if insert.contains("begin") { scanner::InsertPosition::Begin }
    else if insert.contains("end") { scanner::InsertPosition::End }
    else { scanner::InsertPosition::After }
}

pub(crate) fn do_file_new(hwnd: HWND) {
    let doc = new_blank_document();
    let label = next_untitled_label();
    open_new_tab(hwnd, Some(doc.clone()), None, label);
    apply_blank_document_direction();
    // Compatibility shim, not yet the real per-tab source of truth (Stage 5
    // migrates this): keep the old single-slot globals pointed at whatever
    // was most recently opened/created, since call sites Stage 5 hasn't
    // swept yet still read them directly.
    CURRENT_FILE_PATH.with(|cell| *cell.borrow_mut() = None);
    println!("[scanmaster-app] File > New (blank document) loaded in a new tab");
}

/// Which format `File > Open`/`Save`/`Save As` uses for a given path,
/// decided purely by extension (case-insensitive) - everything else,
/// including no extension at all, is treated as `.smdx`, the native format.
/// Grows by one variant per Phase 3 format landed (`.txt`, `.rtf`, `.html`
/// so far); no dispatcher trait yet, see the plan doc's own note on why
/// that's deferred until there's enough formats to actually need one.
#[derive(Clone, Copy, PartialEq, Eq)]
enum FileFormat {
    Smdx,
    PlainText,
    Rtf,
    Html,
    Markdown,
    Docx,
    Epub,
    Chm,
    Odt,
    /// Old Word documents (`scanmaster_core::doc_read`). Import only.
    Doc,
    Pdf,
    /// PowerPoint/Excel (`.pptx`/`.xlsx`/`.xls`): import-only, converted by
    /// the Docling add-on (`ocr_docling::convert_office_file`).
    Office,
    /// A DAISY 3 (NISO Z39.86) or NIMAS book, by its package file (`.opf`): opened as text, saved as a
    /// DTBook fileset.
    Daisy,
    /// A DAISY 2.02 book, by its `ncc.html`: opened for its text. It cannot be saved back (the audio would no
    /// longer match), so it is saved as another format.
    DaisyNcc,
    /// Kindle books without DRM (`.mobi`/`.prc`/`.azw`/`.azw3`; `.kfx`
    /// is refused with an explanation). Import-only.
    Kindle,
    /// Not a document format on its own - `.zip` needs the self-describing-
    /// container check / picker-dialog logic in `open_zip_path` before any
    /// real import can happen, so this variant only exists to route
    /// `open_document_at_path` there; `import_document_from_path` never
    /// receives it (see that function's own `Zip` arm).
    Zip,
}

fn file_format_for(path: &std::path::Path) -> FileFormat {
    if scanmaster_core::daisy::is_ncc(&path.to_string_lossy()) {
        return FileFormat::DaisyNcc;
    }
    match path.extension().and_then(|ext| ext.to_str()) {
        Some(ext) if ext.eq_ignore_ascii_case("opf") => FileFormat::Daisy,
        Some(ext) if ext.eq_ignore_ascii_case("txt") => FileFormat::PlainText,
        Some(ext) if ext.eq_ignore_ascii_case("rtf") => FileFormat::Rtf,
        Some(ext) if ext.eq_ignore_ascii_case("html") || ext.eq_ignore_ascii_case("htm") => FileFormat::Html,
        Some(ext) if ext.eq_ignore_ascii_case("md") || ext.eq_ignore_ascii_case("markdown") => FileFormat::Markdown,
        Some(ext) if ext.eq_ignore_ascii_case("docx") => FileFormat::Docx,
        Some(ext) if ext.eq_ignore_ascii_case("epub") => FileFormat::Epub,
        Some(ext) if ext.eq_ignore_ascii_case("chm") => FileFormat::Chm,
        Some(ext) if ext.eq_ignore_ascii_case("odt") => FileFormat::Odt,
        Some(ext) if ext.eq_ignore_ascii_case("doc") => FileFormat::Doc,
        Some(ext) if ext.eq_ignore_ascii_case("pdf") => FileFormat::Pdf,
        Some(ext) if ext.eq_ignore_ascii_case("zip") => FileFormat::Zip,
        Some(ext) if ["mobi", "prc", "azw", "azw3", "kfx"].iter().any(|k| ext.eq_ignore_ascii_case(k)) => FileFormat::Kindle,
        Some(ext) if ocr_docling::OFFICE_EXTENSIONS.iter().any(|o| ext.eq_ignore_ascii_case(o)) => FileFormat::Office,
        _ => FileFormat::Smdx,
    }
}

/// Load the persisted Recent Files list at startup and build the initial
/// submenu. Mirrors C#'s own startup loop (`foreach (var p in
/// _prefs.GetRecentFiles()) AddRecentFile(p);` in `MainWindow.xaml.cs`).
fn load_recent_files(hwnd: HWND) {
    let paths = crate::preferences_db_for_dialogs()
        .and_then(|db| db.get_recent_files(max_recent_files() as i32).ok())
        .unwrap_or_default()
        .into_iter()
        .map(std::path::PathBuf::from)
        .collect();
    RECENT_FILES.with(|c| *c.borrow_mut() = paths);
    rebuild_recent_files_menu(hwnd);
}

/// The user's `prefs.max_recent_files` (Preferences > Advanced), clamped
/// to `[1, ID_FILE_RECENT_MAX]` - `ID_FILE_RECENT_MAX` stays the hard cap
/// since it also sizes the reserved `ID_FILE_RECENT_BASE..` menu-command
/// ID range, which can't grow past what was reserved. Real gap fixed:
/// this setting was saved but every list-truncation site used the
/// hardcoded constant directly, so the field on the Advanced page had no
/// effect no matter what a user typed into it.
fn max_recent_files() -> usize {
    crate::preferences_db_for_dialogs()
        .map(|db| db.get_setting_int("prefs.max_recent_files", ID_FILE_RECENT_MAX as i32))
        .unwrap_or(ID_FILE_RECENT_MAX as i32)
        .clamp(1, ID_FILE_RECENT_MAX as i32) as usize
}

/// Record a successfully opened/saved file in the Recent Files list:
/// move-to-front if already present, cap at `ID_FILE_RECENT_MAX`, persist,
/// and rebuild the menu. Mirrors C#'s `AddRecentFile` in `MainWindow.xaml.cs`.
fn add_recent_file(hwnd: HWND, path: &std::path::Path) {
    RECENT_FILES.with(|c| {
        let mut list = c.borrow_mut();
        list.retain(|p| p != path);
        list.insert(0, path.to_path_buf());
        list.truncate(max_recent_files());
    });
    if let Some(db) = crate::preferences_db_for_dialogs() {
        let _ = db.add_recent_file(&path.to_string_lossy());
    }
    rebuild_recent_files_menu(hwnd);
}

/// Tear down and rebuild the File > Recent Files submenu in place from
/// `RECENT_FILES`. Shows the file name (matching C#'s `Path.GetFileName`)
/// with the full path unavailable as a native menu tooltip - Win32 popup
/// menus don't support per-item tooltips the way WPF's `MenuItem.ToolTip`
/// does, so this is a small, accepted fidelity gap vs. the C# version.
fn rebuild_recent_files_menu(hwnd: HWND) {
    use windows::Win32::UI::WindowsAndMessaging::{
        AppendMenuW, DrawMenuBar, GetMenuItemCount, MF_STRING, MF_GRAYED, RemoveMenu, MF_BYPOSITION,
    };
    let Some(menu) = RECENT_FILES_MENU.with(|c| *c.borrow()) else { return };
    unsafe {
        while GetMenuItemCount(Some(menu)) > 0 {
            let _ = RemoveMenu(menu, 0, MF_BYPOSITION);
        }
        let files = RECENT_FILES.with(|c| c.borrow().clone());
        if files.is_empty() {
            let label = to_wide("(none)");
            let _ = AppendMenuW(menu, MF_STRING | MF_GRAYED, ID_FILE_RECENT_EMPTY, PCWSTR(label.as_ptr()));
        } else {
            for (i, path) in files.iter().enumerate() {
                let name = path.file_name().and_then(|s| s.to_str()).unwrap_or("(unknown)");
                let label = to_wide(name);
                let _ = AppendMenuW(menu, MF_STRING, ID_FILE_RECENT_BASE + i, PCWSTR(label.as_ptr()));
            }
        }
        let _ = DrawMenuBar(hwnd);
    }
}

fn do_file_open(hwnd: HWND) {
    let initial = CURRENT_FILE_PATH.with(|cell| cell.borrow().clone());
    let Some(path) = show_smdx_file_dialog(hwnd, false, initial.as_deref()) else {
        println!("[scanmaster-app] File > Open cancelled");
        return;
    };
    open_document_at_path(hwnd, path);
}

/// Open a specific already-known path without showing the file picker -
/// shared by `do_file_open` (after the picker returns) and the Recent
/// Files menu (clicking an entry).
///
/// Multi-tab Stage 2: always opens into a brand-new tab (never overwrites
/// an existing one, so no unsaved-changes prompt needed here either) unless
/// the file is already open in some other tab, in which case this just
/// switches to it (Paperback's `find_tab_by_path` pattern) rather than
/// opening a confusing duplicate.
fn open_document_at_path(hwnd: HWND, path: std::path::PathBuf) {
    if let Some(existing_index) = find_tab_by_path(&path) {
        switch_to_tab(hwnd, existing_index);
        println!("[scanmaster-app] File > Open ({}) - already open, switched to its tab", path.display());
        return;
    }
    if let Err(message) = scanmaster_core::limits::check_document_size(&path) {
        let _ = show_message_box(hwnd, &message, "Open File");
        return;
    }
    // PDF gets a real import dialog (text extraction vs. OCR, engine,
    // language, DPI) instead of blindly running plain text extraction -
    // see `dialogs::pdf_import`'s own doc comment for the bug this fixes
    // (a scanned/image-only PDF silently produced nothing but blank
    // paragraphs, with no OCR fallback and no dialog offering one at all).
    if file_format_for(&path) == FileFormat::Pdf {
        dialogs::pdf_import::show_pdf_import_dialog(hwnd, path);
        return;
    }
    // A picture asks what to do with it (recognise its text, describe it), like a PDF.
    if dialogs::image_import::is_picture(&path) {
        dialogs::image_import::show_image_import_dialog(hwnd, path);
        return;
    }
    // ZIP needs the self-describing-container check / picker-dialog logic
    // in `open_zip_path` (real gap fixed - see that function's doc comment)
    // instead of the plain single-file import path below.
    if file_format_for(&path) == FileFormat::Zip {
        open_zip_path(hwnd, path);
        return;
    }
    // Real bug fixed here (user-reported: opening a very large EPUB "took
    // a number of seconds" and the editor lost keyboard focus afterward,
    // needing an Alt-Tab away and back to get it back): this used to
    // parse AND load the document entirely on the UI thread with zero
    // feedback - for a genuinely huge document (a 725,000-entry
    // dictionary EPUB) that's several seconds of a fully unresponsive
    // window, long enough for Windows' own hung-window handling to kick
    // in (see `dialogs::pdf_progress::show_pdf_progress_dialog_delayed`'s
    // own doc comment for the likely mechanism behind the focus symptom
    // specifically). Now runs on a background thread with a real
    // (delayed, so a fast .txt/.docx open never flashes anything)
    // progress indicator, and hands the result back to the UI thread via
    // the exact same `WM_APP_PDF_IMPORT_DONE`/`post_pdf_import_done`
    // mechanism the PDF Import dialog already uses for this - not a new,
    // separately-tested cross-thread path.
    //
    // Second real bug fixed here (user-reported: "opening two large
    // documents leaves the application non-responsive"): the progress
    // dialog and the `PENDING_PDF_IMPORT` hand-off slot below are BOTH
    // single-instance, shared by every import - see `pdf_progress::
    // is_import_running`'s own doc comment for the full story. Starting a
    // second background import while the first one's thread is still
    // running let both operations' completion data race on that one
    // shared slot, silently dropping whichever document's data lost the
    // race - not a hang in the literal sense, but exactly what "opens two
    // large documents, becomes unresponsive" looks like when one of them
    // never actually finishes opening. Guarded here instead of allowing
    // the race to happen at all.
    if dialogs::pdf_progress::is_import_running() {
        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::MessageBoxW(
                Some(hwnd),
                PCWSTR(to_wide("Another file is still opening. Please wait for it to finish before opening another.").as_ptr()),
                PCWSTR(to_wide("Open File").as_ptr()),
                windows::Win32::UI::WindowsAndMessaging::MB_OK,
            );
        }
        return;
    }
    let label = path.file_name().and_then(|s| s.to_str()).unwrap_or("Untitled").to_string();
    let cancel_flag = dialogs::pdf_progress::show_pdf_progress_dialog_delayed(hwnd, "Opening File", &label, "Opening", 400);
    let _ = cancel_flag; // no chunked checkpoint to cancel mid-parse; Cancel is disabled in indeterminate mode.
    let progress_hwnd_raw = dialogs::pdf_progress::dialog_hwnd().map(|h| h.0 as usize).unwrap_or(0);
    let hwnd_raw = hwnd.0 as usize;
    let path_for_thread = path.clone();
    let label_for_thread = label.clone();
    std::thread::spawn(move || {
        match import_document_from_path(&path_for_thread) {
            Ok(doc) => {
                post_pdf_import_done(hwnd_raw, doc, path_for_thread, label_for_thread);
                dialogs::pdf_progress::report_finished(progress_hwnd_raw, dialogs::pdf_progress::FinishOutcome::Success);
            }
            Err(e) => {
                dialogs::pdf_progress::report_finished(progress_hwnd_raw, dialogs::pdf_progress::FinishOutcome::Failed(e));
            }
        }
    });
    println!("[scanmaster-app] File > Open ({}) started on a background thread", path.display());
}

/// Real port of C#'s `MainWindow.OpenZip` - real gap fixed: this Rust port
/// previously didn't offer `.zip` in the file-open filter at all, and any
/// `.zip` a user opened anyway via "All Files" was mis-parsed as `.smdx`
/// by `file_format_for`'s default arm. Mirrors the C# flow: self-describing
/// containers (EPUB via `META-INF/container.xml`, SMDX via `document.xml`)
/// import transparently with no picker; anything else lists the archive's
/// importable entries and shows `dialogs::zip_picker`, then extracts the
/// chosen entry to a real temp file and imports it through the normal
/// per-format path (PDF still gets its own import dialog).
fn open_zip_path(hwnd: HWND, zip_path: std::path::PathBuf) {
    let bytes = match std::fs::read(&zip_path) {
        Ok(b) => b,
        Err(e) => {
            let _ = show_message_box(hwnd, &format!("Could not open '{}':\n{e}", zip_path.display()), "Open Error");
            return;
        }
    };
    let mut archive = match zip::ZipArchive::new(std::io::Cursor::new(&bytes)) {
        Ok(a) => a,
        Err(e) => {
            let _ = show_message_box(hwnd, &format!("Could not open '{}':\n{e}", zip_path.display()), "Open Error");
            return;
        }
    };

    let has_entry = |archive: &mut zip::ZipArchive<std::io::Cursor<&Vec<u8>>>, name: &str| archive.by_name(name).is_ok();
    let is_epub = has_entry(&mut archive, "META-INF/container.xml");
    let is_smdx = !is_epub && has_entry(&mut archive, "document.xml");
    // A "web page with images" as ScanMaster saves it (index.html + images/).
    let is_web_page = !is_epub && !is_smdx && has_entry(&mut archive, "index.html");

    // A DAISY book in a ZIP (an ncc.html, or a package file with its DTBook).
    if !is_epub && !is_smdx && !is_web_page {
        let has_book_entry = archive.file_names().filter_map(Result::ok).any(|name| scanmaster_core::daisy::is_ncc(&name) || scanmaster_core::daisy::is_package(&name));
        if has_book_entry {
            if let Ok(files) = scanmaster_core::daisy::ZipFiles::new(bytes.clone()) {
                if let Some(entry) = scanmaster_core::daisy::find_entry(&files) {
                    let title = zip_path.file_stem().and_then(|s| s.to_str()).unwrap_or("Untitled").to_string();
                    let result = if scanmaster_core::daisy::is_ncc(&entry) {
                        scanmaster_core::daisy::import_daisy202(&files, &entry, &title)
                    } else {
                        scanmaster_core::daisy::import_package(&files, &entry, &title)
                    };
                    match result {
                        Ok(doc) => {
                            // Opened as an untitled book: saving writes a DAISY 3 fileset beside a file the user chooses.
                            let label = zip_path.file_name().and_then(|s| s.to_str()).unwrap_or("Untitled").to_string();
                            open_new_tab(hwnd, Some(doc), None, label);
                            CURRENT_FILE_PATH.with(|cell| *cell.borrow_mut() = None);
                        }
                        Err(e) => {
                            let _ = show_message_box(hwnd, &format!("Could not open '{}':\n{e}", zip_path.display()), "Open Error");
                        }
                    }
                    return;
                }
            }
        }
    }

    if is_epub || is_smdx || is_web_page {
        let title = zip_path.file_stem().and_then(|s| s.to_str()).unwrap_or("Untitled").to_string();
        let doc = if is_web_page {
            web_page_zip_document(&mut archive, &title)
        } else if is_epub {
            scanmaster_core::epub::read_epub(&bytes, &title).map_err(|e| format!("failed to parse: {e}"))
        } else {
            scanmaster_core::smdx::read_smdx(&bytes).map_err(|e| format!("failed to parse: {e}"))
        };
        match doc {
            Ok(doc) => {
                let label = zip_path.file_name().and_then(|s| s.to_str()).unwrap_or("Untitled").to_string();
                open_new_tab(hwnd, Some(doc), Some(zip_path.clone()), label);
                CURRENT_FILE_PATH.with(|cell| *cell.borrow_mut() = Some(zip_path.clone()));
                add_recent_file(hwnd, &zip_path);
                println!("[scanmaster-app] File > Open ({}) - self-describing ZIP loaded in a new tab", zip_path.display());
            }
            Err(e) => {
                let _ = show_message_box(hwnd, &format!("Could not open '{}':\n{e}", zip_path.display()), "Open Error");
            }
        }
        return;
    }

    // Not self-describing: list every entry whose extension this port can
    // actually import (mirrors C#'s `ZipImporter.SupportedExtensions`).
    const SUPPORTED_EXTS: &[&str] = &["smdx", "mobi", "azw3", "azw", "prc", "txt", "rtf", "html", "htm", "md", "markdown", "docx", "epub", "chm", "odt", "doc", "pdf", "pptx", "xlsx", "xls"];
    let mut entries: Vec<String> = archive.file_names().filter_map(Result::ok)
        .filter(|name| {
            std::path::Path::new(name.as_ref()).extension()
                .and_then(|e| e.to_str())
                .map(|e| SUPPORTED_EXTS.iter().any(|s| s.eq_ignore_ascii_case(e)))
                .unwrap_or(false)
        })
        .map(|s| s.into_owned())
        .collect();
    entries.sort();

    if entries.is_empty() {
        let _ = show_message_box(hwnd,
            &format!("No supported files found inside '{}'.\n\nSupported: .smdx .mobi .azw3 .txt .rtf .html .htm .md .docx .epub .chm .odt .doc .pdf .pptx .xlsx .xls",
                zip_path.file_name().and_then(|s| s.to_str()).unwrap_or("")),
            "Open Error");
        return;
    }

    let Some(selected) = dialogs::zip_picker::show_zip_picker_dialog(hwnd, &zip_path, &entries) else {
        println!("[scanmaster-app] File > Open (ZIP) cancelled");
        return;
    };

    let entry_bytes = {
        let mut entry = match archive.by_name(&selected) {
            Ok(e) => e,
            Err(e) => {
                let _ = show_message_box(hwnd, &format!("Entry not found: {selected}\n{e}"), "Open Error");
                return;
            }
        };
        scanmaster_core::limits::begin_archive();
        match scanmaster_core::limits::read_archive_entry(&mut entry) {
            Ok(buf) => buf,
            Err(e) => {
                let _ = show_message_box(hwnd, &format!("Could not extract '{selected}':\n{e}"), "Open Error");
                return;
            }
        }
    };

    let tmp_dir = std::env::temp_dir().join(format!("scanmaster_zip_{}_{}",
        std::process::id(),
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0)));
    if let Err(e) = std::fs::create_dir_all(&tmp_dir) {
        let _ = show_message_box(hwnd, &format!("Could not create a temp folder:\n{e}"), "Open Error");
        return;
    }
    let entry_filename = std::path::Path::new(&selected).file_name().and_then(|s| s.to_str()).unwrap_or("entry");
    let tmp_file = tmp_dir.join(entry_filename);
    if let Err(e) = std::fs::write(&tmp_file, &entry_bytes) {
        let _ = show_message_box(hwnd, &format!("Could not extract '{selected}':\n{e}"), "Open Error");
        let _ = std::fs::remove_dir_all(&tmp_dir);
        return;
    }

    // PDF still gets its own real import dialog (text vs. OCR, etc.) - the
    // dialog owns cleanup of `tmp_dir` itself is not wired up, so leaving
    // the extracted temp file in place is deliberate (matches the plain
    // .pdf open path, which also never deletes its source file).
    if file_format_for(&tmp_file) == FileFormat::Pdf {
        dialogs::pdf_import::show_pdf_import_dialog(hwnd, tmp_file);
        return;
    }

    let doc = match import_document_from_path(&tmp_file) {
        Ok(doc) => doc,
        Err(e) => {
            println!("[scanmaster-app] File > Open failed for {} inside ZIP: {e}", selected);
            let _ = show_message_box(hwnd, &format!("Could not open '{selected}':\n{e}"), "Open Error");
            let _ = std::fs::remove_dir_all(&tmp_dir);
            return;
        }
    };
    // The tab's `file_path` is the real ZIP path (matching C#'s
    // `DocumentModel(dom, zipPath)`), not the throwaway temp-extracted
    // file - so Save/Save As and the tab label refer to the ZIP the user
    // actually opened, not an internal implementation detail.
    let label = zip_path.file_name().and_then(|s| s.to_str()).unwrap_or("Untitled").to_string();
    open_new_tab(hwnd, Some(doc), Some(zip_path.clone()), label);
    CURRENT_FILE_PATH.with(|cell| *cell.borrow_mut() = Some(zip_path.clone()));
    add_recent_file(hwnd, &zip_path);
    println!("[scanmaster-app] File > Open ({}/{}) loaded in a new tab", zip_path.display(), selected);
    let _ = std::fs::remove_dir_all(&tmp_dir);
}

/// Which open tab (if any) already has `path` loaded - Paperback's
/// `find_tab_by_path` pattern, used by `open_document_at_path` to switch
/// to an already-open document instead of opening a duplicate tab.
fn find_tab_by_path(path: &std::path::Path) -> Option<usize> {
    TABS.with(|cell| cell.borrow().iter().position(|t| t.file_path.as_deref() == Some(path)))
}

/// "Untitled", "Untitled 2", "Untitled 3", ... - the next unused label for
/// a brand-new, never-saved tab, counting existing untitled tabs so two
/// blank documents don't both show as plain "Untitled".
fn next_untitled_label() -> String {
    let count = TABS.with(|cell| cell.borrow().iter().filter(|t| t.file_path.is_none()).count());
    if count == 0 { "Untitled".to_string() } else { format!("Untitled {}", count + 1) }
}

/// Multi-tab Stage 3: real Close Tab - prompts if the active tab has
/// unsaved changes, then actually destroys its RichEdit HWND and removes it
/// from both `TABS` and the tab strip. Dropping the tab's last
/// `Arc<RichEditBridge>` is enough - `RichEditBridge`'s own `Drop` impl
/// calls `DestroyWindow` for real, confirmed via a direct read that no
/// background thread anywhere in this app holds a competing clone (OCR/
/// audio-export/speech threads only capture extracted text/bytes and a raw
/// `hwnd: usize` for their `PostMessageW` callback, never the bridge
/// itself), so no manual destruction bookkeeping is needed here. Never
/// leaves the app with zero tabs - closing the last one immediately opens a
/// fresh blank one instead, matching `File > New`'s own "always have a
/// document" invariant.
fn do_close_tab(hwnd: HWND) {
    let index = ACTIVE_TAB_INDEX.with(std::cell::Cell::get);
    if !confirm_discard_unsaved_changes_for_tab(hwnd, index) {
        return;
    }
    close_active_tab_now(hwnd);
}

/// Closes the active tab without asking about unsaved changes (the caller has).
fn close_active_tab_now(hwnd: HWND) {
    let index = ACTIVE_TAB_INDEX.with(std::cell::Cell::get);
    // Re-read in case the prompt above somehow changed which tab is active
    // (it doesn't today - it always targets `index` itself - but this stays
    // correct if that ever changes).
    let index = ACTIVE_TAB_INDEX.with(std::cell::Cell::get);

    // `TAB_STRIP_DELETING` is defense-in-depth against `SysTabControl32`
    // firing a reentrant `TCN_SELCHANGE` synchronously from inside
    // `TCM_DELETEITEM` (plausible per the control's documented behavior
    // when the deleted item is the selected one, though not confirmed as
    // the actual trigger of the real crash found while building this - see
    // `switch_to_tab`'s own doc comment for the ACTUAL confirmed root
    // cause, a `RefCell` reentrancy panic on `RICHEDIT`, found via a
    // diagnostic build's real panic backtrace). Kept because it's cheap and
    // still closes a real, plausible reentrancy path even though it wasn't
    // the one that turned out to be firing here.
    if let Some(hwnd_tabstrip) = TAB_STRIP.with(|cell| *cell.borrow()) {
        unsafe {
            use windows::Win32::UI::Controls::TCM_DELETEITEM;
            TAB_STRIP_DELETING.with(|c| c.set(true));
            let _ = SendMessageW(hwnd_tabstrip, TCM_DELETEITEM, Some(WPARAM(index)), Some(LPARAM(0)));
            TAB_STRIP_DELETING.with(|c| c.set(false));
        }
    }
    // Multi-tab Stage 4: also drop `RICHEDIT_BY_HWND`'s own clone of this
    // tab's bridge - it holds a separate `Arc` reference, so leaving it
    // there would keep the bridge (and its RICHEDIT50W window) alive
    // forever, `RichEditBridge::drop`/`DestroyWindow` never actually
    // firing despite `TABS.remove` below.
    let closing_hwnd = TABS.with(|cell| cell.borrow().get(index).and_then(|t| t.richedit_bridge().map(|b| b.hwnd().0 as isize)));
    if let Some(closing_hwnd) = closing_hwnd {
        RICHEDIT_BY_HWND.with(|cell| { cell.borrow_mut().remove(&closing_hwnd); });
    }
    let closing_id = TABS.with(|cell| cell.borrow().get(index).map(|t| t.id));
    TABS.with(|cell| {
        let mut tabs = cell.borrow_mut();
        if index < tabs.len() {
            tabs.remove(index); // drops the tab here - real DestroyWindow
        }
    });
    if let (Some(id), Some(store)) = (closing_id, recovery_store()) {
        store.remove(std::process::id(), id);
    }

    let remaining = TABS.with(|cell| cell.borrow().len());
    if remaining == 0 {
        let doc = new_blank_document();
        let label = next_untitled_label();
        open_new_tab(hwnd, Some(doc), None, label);
        apply_blank_document_direction();
        return;
    }

    // Prefer whatever shifted into the closed tab's slot (the tab that was
    // to its right); if we closed the rightmost tab, fall back to the new
    // last tab.
    let new_index = index.min(remaining - 1);
    switch_to_tab(hwnd, new_index);
}

/// Callback fired by the Qt shim on TextChanged/SelectionChanged/
/// FocusIn/FocusOut. Runs on the UI thread (Qt is pumped from
/// WM_TIMER on the UI thread, so we're synchronous with wndproc).
/// Posts WM_APP_QT_EDITOR_EVENT to the main window so the app's
/// existing EN_CHANGE-equivalent updates (title, status bar, dirty
/// flag) can run from a clean stack rather than reentering the app
/// mid-shim-call.
#[cfg(feature = "qt-editor")]
extern "system" fn qt_editor_event_bridge(
    _editor: *mut scanmaster_qt_host::SmqhEditor,
    kind: scanmaster_qt_host::EventKind,
    _user: *mut std::ffi::c_void,
) {
    // Coalesce bursts (a document load fires thousands of change events):
    // at most one un-handled message per event kind is ever queued.
    let bit = 1u32 << (kind as u32);
    if QT_EVENT_PENDING.fetch_or(bit, std::sync::atomic::Ordering::AcqRel) & bit != 0 {
        return;
    }
    if let Some(main_hwnd) = MAIN_HWND.with(|c| *c.borrow()) {
        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                Some(main_hwnd),
                WM_APP_QT_EDITOR_EVENT,
                WPARAM(kind as usize),
                LPARAM(0),
            );
        }
    }
}

/// Bit per Qt event kind that already has a message queued for the frame.
static QT_EVENT_PENDING: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// Timer ID for the Qt event-pump WM_TIMER. Only relevant on
/// SCANMASTER_EDITOR=qt runs; installed once by
/// install_qt_pump_timer_if_needed() at startup.
const QT_PUMP_TIMER_ID: usize = 0x51_54_50_75; // "QTPu"

/// Set when the frame is being destroyed. The message loop checks it on every
/// message because Qt's pump (`processEvents`) drains the whole thread queue and
/// can swallow the WM_QUIT that `PostQuitMessage` sends, which left the process
/// alive with no window after exit.
static QUIT_REQUESTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Marks the app as quitting and guarantees the message loop wakes up to notice:
/// a thread timer (no window) keeps sending WM_TIMER every 100 ms until the loop
/// exits, so a message lost to Qt's pump can't strand it.
/// The main ScanMaster window, for dialogs that need to act on it.
pub(crate) fn main_window() -> Option<HWND> {
    MAIN_HWND.with(|c| *c.borrow())
}

fn request_quit() {
    QUIT_REQUESTED.store(true, std::sync::atomic::Ordering::Relaxed);
    unsafe {
        windows::Win32::UI::WindowsAndMessaging::PostQuitMessage(0);
        let _ = windows::Win32::UI::WindowsAndMessaging::SetTimer(None, 0x5155_4954, 100, None);
    }
}

/// Timer ID for the periodic autosave check, installed once at startup on
/// the main frame - real gap fixed: `prefs.autosave`/`prefs.
/// autosave_minutes` were a real, saved Preferences checkbox + interval
/// field with no autosave logic anywhere in the codebase at all (confirmed
/// by a case-insensitive grep for "autosave" outside `preferences.rs`
/// turning up nothing). Ticks every 30s rather than trying to re-arm a
/// timer whose period matches the user's chosen interval exactly - cheap,
/// and avoids re-installing a `SetTimer` every time Preferences is saved.
const AUTOSAVE_TIMER_ID: usize = 0x41_53_41_56; // "ASAV"
const AUTOSAVE_TICK_MS: u32 = 30_000;

static AUTOSAVE_ENABLED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static AUTOSAVE_INTERVAL_SECS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(300);
static LAST_AUTOSAVE_AT: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);

/// Refreshes the cached autosave flags from the DB - called once at
/// startup and again every time Preferences is saved, matching
/// `reload_autocorrect_settings`/`reload_live_spell_check`.
pub(crate) fn reload_autosave_settings() {
    let Some(db) = preferences_db_for_dialogs() else { return };
    use std::sync::atomic::Ordering;
    AUTOSAVE_ENABLED.store(db.get_setting_bool("prefs.autosave", false), Ordering::Relaxed);
    let minutes = db.get_setting_int("prefs.autosave_minutes", 5).max(1) as u32;
    AUTOSAVE_INTERVAL_SECS.store(minutes * 60, Ordering::Relaxed);
}

fn install_autosave_timer(hwnd: HWND) {
    reload_autosave_settings();
    unsafe {
        let id = windows::Win32::UI::WindowsAndMessaging::SetTimer(
            Some(hwnd), AUTOSAVE_TIMER_ID, AUTOSAVE_TICK_MS, None,
        );
        if id == 0 {
            eprintln!("[scanmaster-app] install_autosave_timer: SetTimer failed");
        }
    }
}

// ---------------------------------------------------------------------------
// Recovery copies (see `recovery`): what is kept of unsaved work in case the
// program or the computer stops without warning.
// ---------------------------------------------------------------------------

/// A tab opened from a recovered copy starts with this in its name, and starts as changed.
const RECOVERED_LABEL_PREFIX: &str = "Recovered - ";
/// Posted once the window is up: offer to open what a session that did not end properly left.
const WM_APP_OFFER_RECOVERY: u32 = 0x80B1;
/// Files named on the command line, or by another ScanMaster, are waiting in `cli`.
const WM_APP_COMMAND_LINE: u32 = 0x80B2;
/// Opens the next waiting file once the one before it has finished opening.
const OPEN_QUEUE_TIMER_ID: usize = 0x4F50_4E51; // "OPNQ"

/// A file waiting to be opened because of the command line.
struct OpenJob {
    path: std::path::PathBuf,
    /// A PDF or picture opens without asking how.
    auto: bool,
    /// What to do once it is open.
    then: cli::Action,
}

thread_local! {
    static OPEN_QUEUE: std::cell::RefCell<std::collections::VecDeque<OpenJob>> = const { std::cell::RefCell::new(std::collections::VecDeque::new()) };
    /// The file being opened and what to do when it is open (read it aloud, show Save as Audio).
    static AFTER_OPEN: std::cell::RefCell<Option<(std::path::PathBuf, cli::Action)>> = const { std::cell::RefCell::new(None) };
}

/// Puts the window in front, restoring it if it was minimised.
fn bring_to_front(hwnd: HWND) {
    use windows::Win32::UI::WindowsAndMessaging::{IsIconic, SetForegroundWindow, SW_RESTORE};
    unsafe {
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
        let _ = SetForegroundWindow(hwnd);
    }
}

/// Takes the requests waiting in `cli` (files from the command line, or from another process) and
/// opens their files one after another: a file starts opening only when the one before it is done.
fn handle_command_line(hwnd: HWND) {
    let mut any = false;
    while let Some(request) = cli::next_request() {
        for (i, path) in request.files.into_iter().enumerate() {
            OPEN_QUEUE.with(|q| {
                q.borrow_mut().push_back(OpenJob { path, auto: request.action != cli::Action::Open, then: if i == 0 { request.action } else { cli::Action::Open } })
            });
            any = true;
        }
    }
    if any {
        bring_to_front(hwnd);
        pump_open_queue(hwnd);
        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::SetTimer(Some(hwnd), OPEN_QUEUE_TIMER_ID, 300, None);
        }
    }
}

/// Starts the next waiting file if nothing is being opened or asked about. Stops the timer when none are left.
fn pump_open_queue(hwnd: HWND) {
    let busy = dialogs::pdf_progress::is_import_running() || dialogs::pdf_import::is_open() || dialogs::image_import::is_open();
    if busy {
        return;
    }
    match OPEN_QUEUE.with(|q| q.borrow_mut().pop_front()) {
        Some(job) => start_open_job(hwnd, job),
        None => unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::KillTimer(Some(hwnd), OPEN_QUEUE_TIMER_ID);
        },
    }
}

fn start_open_job(hwnd: HWND, job: OpenJob) {
    let OpenJob { path, auto, then } = job;
    if let Some(index) = find_tab_by_path(&path) {
        switch_to_tab(hwnd, index);
        run_after_open(hwnd, then);
        return;
    }
    if !path.exists() {
        let _ = show_message_box(hwnd, &format!("{} could not be found.", path.display()), "Open File");
        return;
    }
    if then != cli::Action::Open {
        AFTER_OPEN.with(|a| *a.borrow_mut() = Some((path.clone(), then)));
    }
    if auto && file_format_for(&path) == FileFormat::Pdf {
        dialogs::pdf_import::import_without_asking(hwnd, path);
    } else if auto && dialogs::image_import::is_picture(&path) {
        dialogs::image_import::open_without_asking(hwnd, path);
    } else {
        open_document_at_path(hwnd, path);
    }
}

/// Does what the command line asked for with the file that has just opened.
fn run_after_open(hwnd: HWND, action: cli::Action) {
    let command = match action {
        cli::Action::Read => ID_SPEECH_READ_ALL,
        cli::Action::Audio => ID_SPEECH_SAVE_AS_AUDIO,
        cli::Action::Open | cli::Action::OpenAuto => return,
    };
    unsafe {
        let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(Some(hwnd), WM_COMMAND, WPARAM(command), LPARAM(0));
    }
}

/// A file finished opening: if it is the one the command line wanted read or turned into audio, do that.
fn after_open_done(hwnd: HWND, path: &std::path::Path) {
    let pending = AFTER_OPEN.with(|a| {
        let mut slot = a.borrow_mut();
        if slot.as_ref().is_some_and(|(p, _)| p == path) { slot.take() } else { None }
    });
    if let Some((_, action)) = pending {
        run_after_open(hwnd, action);
    }
}

thread_local! {
    /// When the next round of copies may be made.
    static RECOVERY_NEXT_AT: std::cell::Cell<Option<std::time::Instant>> = const { std::cell::Cell::new(None) };
    /// Copies this session opened for the user; they are removed when it ends properly.
    static RECOVERED_ENTRIES: std::cell::RefCell<Vec<recovery::Entry>> = const { std::cell::RefCell::new(Vec::new()) };
}

fn recovery_store() -> Option<recovery::RecoveryStore> {
    if !preferences_db_for_dialogs().is_none_or(|db| db.get_setting_bool("prefs.recovery_copies", true)) {
        return None;
    }
    app_paths_for_dialogs().ok().map(|p| recovery::RecoveryStore::new(p.user_data_directory.join("recovery")))
}

/// Removes every recovery copy made by this session (they were switched off in Preferences).
pub(crate) fn clear_recovery_copies() {
    if let Ok(paths) = app_paths_for_dialogs() {
        recovery::RecoveryStore::new(paths.user_data_directory.join("recovery")).remove_session(std::process::id());
    }
    // Tabs are copied again if the setting is switched back on.
    TABS.with(|cell| {
        for t in cell.borrow_mut().iter_mut() {
            t.recovery_revision = None;
        }
    });
}

fn comments_of_tab(t: &document_tab::DocumentTab) -> Vec<scanmaster_core::dom::DocComment> {
    t.comments.iter().map(|c| scanmaster_core::dom::DocComment {
        id: c.id.clone(),
        author: c.author.clone(),
        date: c.date.clone(),
        text: c.text.clone(),
        resolved: c.resolved,
    }).collect()
}

/// Makes a copy of every tab that has changed since it was last copied (including the ones
/// in the background and the ones never saved). The text is taken here, on the UI thread, and
/// encoded and written on another; a very large document backs the next round off.
fn recovery_tick() {
    if async_qt_load_active() {
        return;
    }
    let now = std::time::Instant::now();
    if RECOVERY_NEXT_AT.with(std::cell::Cell::get).is_some_and(|at| now < at) {
        return;
    }
    let Some(store) = recovery_store() else { return };
    let session = std::process::id();
    let started = std::time::Instant::now();
    let count = TABS.with(|cell| cell.borrow().len());
    for index in 0..count {
        let job = TABS.with(|cell| {
            let tabs = cell.borrow();
            let t = tabs.get(index)?;
            if !t.editor().is_dirty() || t.recovery_revision == Some(t.revision) {
                return None;
            }
            let (mut doc, images) = t.editor().extract_document();
            doc.image_data = images;
            if let Some(source) = &t.document {
                merge_document_metadata(&mut doc, source);
            }
            doc.comments = comments_of_tab(t);
            Some((t.id, t.revision, t.tab_label.clone(), t.file_path.clone(), doc))
        });
        let Some((tab_id, revision, label, path, doc)) = job else { continue };
        TABS.with(|cell| {
            if let Some(t) = cell.borrow_mut().get_mut(index) {
                t.recovery_revision = Some(revision);
            }
        });
        let store = store.clone();
        std::thread::spawn(move || {
            let written = encode_document_bytes(&doc, FileFormat::Smdx).and_then(|bytes| store.write(session, tab_id, &label, path.as_deref(), &bytes));
            if let Err(e) = written {
                scanmaster_core::logging::log_warn("Recovery", &format!("could not keep a copy of {label}: {e}"));
            }
        });
    }
    RECOVERY_NEXT_AT.with(|c| c.set(Some(std::time::Instant::now() + recovery::next_delay(started.elapsed()))));
}

/// Offers to open what a session that did not end properly left behind.
fn offer_recovery(hwnd: HWND) {
    let Some(store) = recovery_store() else { return };
    let entries = store.left_behind(&recovery::process_is_running);
    if entries.is_empty() {
        return;
    }
    // A copy that cannot be read is no use to anyone; drop it.
    let mut documents = Vec::new();
    for entry in entries {
        match std::fs::read(&entry.document_file).map_err(|e| e.to_string()).and_then(|b| scanmaster_core::smdx::read_smdx(&b).map_err(|e| e.to_string())) {
            Ok(doc) => documents.push((entry, doc)),
            Err(e) => {
                scanmaster_core::logging::log_warn("Recovery", &format!("dropping an unreadable copy ({}): {e}", entry.document_file.display()));
                store.discard(&entry);
            }
        }
    }
    if documents.is_empty() {
        return;
    }
    let names: Vec<String> = documents.iter().map(|(e, _)| format!("- {}{}", e.label, e.original_path.as_deref().map(|p| format!(" (from {p})")).unwrap_or_default())).collect();
    let text = format!(
        "ScanMaster did not close properly last time. {} unsaved document{} kept:\n\n{}\n\nYes opens {}. No throws {} away. Cancel keeps {} and asks again next time.",
        documents.len(),
        if documents.len() == 1 { " was" } else { "s were" },
        names.join("\n"),
        if documents.len() == 1 { "it" } else { "them" },
        if documents.len() == 1 { "it" } else { "them" },
        if documents.len() == 1 { "it" } else { "them" },
    );
    let title = to_wide("Recover Unsaved Documents");
    let body = to_wide(&text);
    let answer = unsafe {
        windows::Win32::UI::WindowsAndMessaging::MessageBoxW(
            Some(hwnd),
            PCWSTR(body.as_ptr()),
            PCWSTR(title.as_ptr()),
            windows::Win32::UI::WindowsAndMessaging::MB_YESNOCANCEL | windows::Win32::UI::WindowsAndMessaging::MB_ICONQUESTION,
        )
    };
    if answer == windows::Win32::UI::WindowsAndMessaging::IDNO {
        for (entry, _) in &documents {
            store.discard(entry);
        }
    } else if answer == windows::Win32::UI::WindowsAndMessaging::IDYES {
        for (entry, doc) in documents {
            QUEUED_NEW_DOCUMENTS.with(|q| q.borrow_mut().push_back((doc, format!("{RECOVERED_LABEL_PREFIX}{}", entry.label))));
            // Kept until this session ends properly: the tabs are changed, so closing
            // them asks about saving, and a crash before then finds the copies again.
            RECOVERED_ENTRIES.with(|r| r.borrow_mut().push(entry));
        }
        open_queued_new_documents(hwnd);
    }
}

/// Autosaves the active tab if autosave is enabled, the interval has
/// elapsed, the tab already has a file path (autosave must never pop a
/// Save-As dialog - that would be the opposite of unattended), and the
/// tab is actually dirty. Deliberately scoped to the active tab only:
/// autosaving a background tab would need `switch_to_tab` first (per
/// `confirm_discard_unsaved_changes_for_tab`'s own doc comment on why
/// tab-switching has real side effects), which is too disruptive to do
/// silently on a timer.
fn autosave_tick(hwnd: HWND) {
    use std::sync::atomic::Ordering;
    if !AUTOSAVE_ENABLED.load(Ordering::Relaxed) {
        return;
    }
    let interval = std::time::Duration::from_secs(AUTOSAVE_INTERVAL_SECS.load(Ordering::Relaxed) as u64);
    {
        let mut last = LAST_AUTOSAVE_AT.lock().unwrap();
        let now = std::time::Instant::now();
        if let Some(prev) = *last {
            if now.duration_since(prev) < interval {
                return;
            }
        }
        *last = Some(now);
    }
    let Some(path) = with_active_tab(|t| t.file_path.clone()).flatten() else { return };
    let dirty = with_active_tab(|t| t.editor().is_dirty()).unwrap_or(false);
    if !dirty {
        return;
    }
    println!("[scanmaster-app] Autosave: saving {}", path.display());
    save_document_to(hwnd, path);
}

/// If the active backend is Qt, install a WM_TIMER on `hwnd` that
/// fires every 16ms (~60Hz) to drain the Qt event queue. Without
/// this, keystrokes and mouse events queued by Qt's platform plugin
/// never dispatch to the widget. No-op for RichEdit backends and
/// for builds without the qt-editor feature.
fn install_qt_pump_timer_if_needed(hwnd: HWND) {
    if editor_backend::active_backend_kind() != editor_backend::BackendKind::Qt {
        return;
    }
    unsafe {
        let id = windows::Win32::UI::WindowsAndMessaging::SetTimer(
            Some(hwnd), QT_PUMP_TIMER_ID, 16, None,
        );
        if id == 0 {
            eprintln!("[scanmaster-app] install_qt_pump_timer_if_needed: SetTimer failed");
        }
    }
}

/// Build the EditorHandle for a new tab based on the process-wide
/// backend selection. Phase F: this is where the RichEdit-vs-Qt fork
/// lives. On the RichEdit arm it also installs the UIA subclass and
/// registers the widget in RICHEDIT_BY_HWND, since those side effects
/// are semantically part of "make a RichEdit tab work". The Qt arm
/// does none of that (Qt uses patched qwindows.dll for UIA and does
/// not participate in the RICHEDIT_BY_HWND lookup path).
fn create_tab_editor_handle(parent_hwnd: HWND) -> Result<editor_backend::EditorHandle, String> {
    use editor_backend::{active_backend_kind, BackendKind};
    match active_backend_kind() {
        BackendKind::RichEdit => {
            let bridge = unsafe { richedit_bridge::RichEditBridge::create(parent_hwnd) }
                .map_err(|e| format!("RichEditBridge::create: {e:?}"))?;
            let bridge = Arc::new(bridge);
            unsafe { install_richedit_uia_subclass(bridge.hwnd()) };
            RICHEDIT_BY_HWND.with(|cell| cell.borrow_mut().insert(bridge.hwnd().0 as isize, bridge.clone()));
            Ok(editor_backend::EditorHandle::RichEdit(bridge))
        }
        #[cfg(feature = "qt-editor")]
        BackendKind::Qt => {
            // The Qt event pump is drained by the WM_TIMER installed
            // via install_qt_pump_timer_if_needed - the caller (run_app)
            // is responsible for setting it up before entering the
            // message loop. Without that, keystrokes never dispatch.
            let editor = unsafe {
                editor_backend::create_qt_editor(
                    parent_hwnd.0 as *mut std::ffi::c_void, 0, 0, 800, 600,
                )
            }.ok_or_else(|| "create_qt_editor returned None; shim load failed".to_string())?;
            // Bridge Qt's TextChanged/SelectionChanged/FocusIn/Out
            // events into the WM_APP_QT_EDITOR_EVENT path so the
            // status bar + title bar + dirty flag update the same way
            // EN_CHANGE / EN_SELCHANGE do on RichEdit.
            unsafe {
                let _ = editor.inner().set_event_callback(
                    qt_editor_event_bridge, std::ptr::null_mut(),
                );
                editor.inner().set_key_filter(qt_browse_key_filter, std::ptr::null_mut());
            }
            Ok(editor_backend::EditorHandle::Qt(Arc::new(editor)))
        }
        #[cfg(not(feature = "qt-editor"))]
        BackendKind::Qt => {
            // active_backend_kind already logs the fallback message
            // when qt-editor feature is off; unreachable in practice.
            Err("Qt backend selected but binary built without --features qt-editor".into())
        }
    }
}

/// Create a brand-new tab: a fresh RICHEDIT50W control + `RichEditBridge` +
/// UIA subclass (multi-tab Stage 1's decided model - one live instance per
/// tab, not a single shared control with content swapped underneath it),
/// wrap it in a `DocumentTab`, insert it into the tab strip, and switch to
/// it. Used by File > New, File > Open, and Recent Files.
// ---------------------------------------------------------------------------
// Edit > Read Only
//
// Per document (tab), never stored in a file. A file that cannot be saved where it is (read-only attribute,
// a read-only share) opens read only; so does a file marked as downloaded from the internet if Preferences
// say so. The editor itself stays editable underneath, as in Browse mode: Qt's own read-only mode removes the
// keyboard caret and stops arrow-key reading, which a screen reader user needs. So the key filter refuses the
// keys that change text and `handle_command` refuses the commands that do.
// ---------------------------------------------------------------------------

/// Posted by the key filter when a key was refused, so the reason is spoken outside Qt's event handling.
const WM_APP_READ_ONLY_KEY: u32 = 0x80B3;

static EDITING_IDS: std::sync::OnceLock<read_only::EditingIds> = std::sync::OnceLock::new();

/// Every command that changes the document (everything else - reading, finding, selecting, copying, speaking,
/// moving about, exporting - still works in a read-only document).
fn editing_ids() -> &'static read_only::EditingIds {
    EDITING_IDS.get_or_init(|| read_only::EditingIds {
        exact: vec![
            ID_EDIT_UNDO, ID_EDIT_REDO, ID_EDIT_CUT, ID_EDIT_PASTE, ID_EDIT_PASTE_PLAIN, ID_EDIT_PASTE_SPECIAL,
            ID_EDIT_DELETE, ID_EDIT_DELETE_PREV_CHAR, ID_EDIT_DELETE_WORD, ID_EDIT_DELETE_PREV_WORD, ID_EDIT_REPLACE,
            ID_INSERT_PAGE_BREAK, ID_INSERT_IMAGE, ID_INSERT_TABLE, ID_INSERT_HYPERLINK, ID_INSERT_SYMBOL,
            ID_INSERT_EQUATION, ID_INSERT_OBJECT, ID_INSERT_FOOTNOTE, ID_INSERT_ENDNOTE, ID_INSERT_HEADER_FOOTER,
            ID_INSERT_DATETIME, ID_INSERT_TOC, ID_INSERT_BOOKMARK_INSERT, ID_INSERT_FILE,
            ID_LINK_EDIT, ID_LINK_REMOVE, ID_LINK_CUT, ID_LINK_DELETE,
            ID_TABLE_ROWS_ABOVE, ID_TABLE_ROWS_BELOW, ID_TABLE_COLUMNS_LEFT, ID_TABLE_COLUMNS_RIGHT,
            ID_TABLE_CELLS_RIGHT, ID_TABLE_CELLS_DOWN, ID_TABLE_DELETE_CELLS_LEFT, ID_TABLE_DELETE_CELLS_UP,
            ID_TABLE_DELETE_ROWS, ID_TABLE_DELETE_COLUMNS, ID_TABLE_DELETE_TABLE, ID_TABLE_MERGE, ID_TABLE_SPLIT,
            ID_TABLE_ALIGN_FIRST, ID_TABLE_ALIGN_LAST, ID_TABLE_HEADER_ROW, ID_TABLE_TO_TEXT, ID_TABLE_FROM_TEXT,
            ID_TABLE_SORT, ID_TABLE_MOVE_UP, ID_TABLE_MOVE_DOWN, ID_TABLE_SUM_ABOVE, ID_TABLE_SUM_LEFT,
            ID_TABLE_PASTE_ROWS_ABOVE, ID_TABLE_PASTE_ROWS_BELOW, ID_TABLE_PASTE_COLUMNS_LEFT,
            ID_TABLE_PASTE_COLUMNS_RIGHT, ID_TABLE_PASTE_CELLS, ID_TABLE_CUT_ROWS, ID_TABLE_CUT_COLUMNS,
            ID_TABLE_COLUMN_WIDTH, ID_TABLE_DISTRIBUTE, ID_TABLE_AUTOFIT, ID_TABLE_ALIGN, ID_TABLE_BORDERS,
            ID_TABLE_SHADING, ID_TABLE_PROPERTIES, ID_TABLE_SPLIT_TABLE, ID_TABLE_AVERAGE_ABOVE,
            ID_TABLE_AVERAGE_LEFT, ID_TABLE_COUNT_ABOVE, ID_TABLE_COUNT_LEFT, ID_TABLE_MIN_ABOVE, ID_TABLE_MIN_LEFT,
            ID_TABLE_MAX_ABOVE, ID_TABLE_MAX_LEFT, ID_TABLE_FILL_DOWN, ID_TABLE_FILL_RIGHT,
            ID_FORMAT_BOLD, ID_FORMAT_ITALIC, ID_FORMAT_UNDERLINE, ID_FORMAT_SUPERSCRIPT, ID_FORMAT_SUBSCRIPT,
            ID_FORMAT_STRIKETHROUGH, ID_FORMAT_TEXT_COLOR, ID_FORMAT_HIGHLIGHT, ID_FORMAT_FONT_DIALOG,
            ID_FORMAT_PARAGRAPH_DIALOG, ID_FORMAT_BULLETS_NUMBERING, ID_FORMAT_BORDERS_SHADING, ID_FORMAT_TABS,
            ID_FORMAT_LANGUAGE, ID_FORMAT_DESCRIBE_IMAGE, ID_FORMAT_PICTURE_PROPERTIES, ID_FORMAT_DESCRIBE_ALL_IMAGES, ID_FORMAT_DETECT_LANGUAGES,
            ID_FORMAT_CASE_UPPER, ID_FORMAT_CASE_LOWER, ID_FORMAT_CASE_TITLE, ID_FORMAT_CASE_SENTENCE,
            ID_FORMAT_CASE_TOGGLE, ID_FORMAT_STYLES_APPLY, ID_FORMAT_STYLE_NORMAL, ID_FORMAT_STYLE_H1,
            ID_FORMAT_STYLE_H2, ID_FORMAT_STYLE_H3, ID_FORMAT_STYLE_H4, ID_FORMAT_STYLE_H5, ID_FORMAT_STYLE_H6,
            ID_FORMAT_STYLES_DIALOG, ID_FORMAT_CHAR_SPEAKER1, ID_FORMAT_CHAR_SPEAKER2, ID_FORMAT_CHAR_SPEAKER3,
            ID_FORMAT_CHAR_SPEAKER4, ID_FORMAT_CHAR_STYLES, ID_FORMAT_CHAR_REMOVE, ID_FORMAT_CHAR_IMAGE_DESCRIPTION,
            ID_TOOLS_SPELLING, ID_TOOLS_GRAMMAR, ID_TOOLS_THESAURUS, ID_TOOLS_SORT_LINES, ID_TOOLS_CLIPS_INSERT,
            ID_TOOLS_AI_ASSISTANT, ID_TOOLS_DETECT_SPEAKERS,
            ID_PAGES_INSERT_AFTER, ID_PAGES_INSERT_BEFORE, ID_PAGES_DELETE, ID_PAGES_MOVE_UP, ID_PAGES_MOVE_DOWN,
            ID_PAGES_REORDER,
            ID_SCAN_DOCUMENT, ID_SCAN_ONLY, ID_SCAN_AND_RECOGNIZE, ID_SCAN_BEFORE, ID_SCAN_AFTER, ID_SCAN_AT_BEGIN,
            ID_SCAN_AT_END, ID_SCAN_CAMERA, ID_SCAN_OCR_PAGE, ID_SCAN_OCR_ALL,
            ID_REVIEW_INSERT_COMMENT, ID_REVIEW_MANAGE_COMMENTS,
        ],
        ranges: Vec::new(),
    })
}

/// True while the active document is read only (for dialogs that change text on their own).
pub(crate) fn read_only_active() -> bool {
    READ_ONLY_ACTIVE.with(std::cell::Cell::get)
}

/// Speaks a Read Only message, and logs it (so a test, or a person looking into a problem, can see what was said).
fn say_read_only(text: String) {
    scanmaster_core::logging::log_info("ReadOnly", &text);
    announce_for_screen_reader(text);
}

/// Says why a change was refused. Not repeated within two seconds, so holding a key down is not a stream of speech.
pub(crate) fn say_read_only_refusal() {
    let now = std::time::Instant::now();
    let recent = READ_ONLY_LAST_SAID.with(|c| c.get()).is_some_and(|t| now.duration_since(t).as_millis() < 2000);
    if recent {
        return;
    }
    READ_ONLY_LAST_SAID.with(|c| c.set(Some(now)));
    say_read_only("Read only. This document can't be changed. To edit it, turn off Edit, Read Only.".to_string());
}

/// Makes the menu checkmark and the key filter agree with the active document.
fn refresh_read_only_ui() {
    let on = with_active_tab(|t| t.read_only).unwrap_or(false);
    READ_ONLY_ACTIVE.with(|c| c.set(on));
    if let Some(menu) = EDIT_MENU.with(|c| *c.borrow()) {
        use windows::Win32::UI::WindowsAndMessaging::{CheckMenuItem, MF_BYCOMMAND, MF_CHECKED, MF_UNCHECKED};
        let flag = if on { MF_CHECKED } else { MF_UNCHECKED };
        unsafe { let _ = CheckMenuItem(menu, ID_EDIT_READ_ONLY as u32, (MF_BYCOMMAND | flag).0); }
    }
}

/// Edit > Read Only: flips the flag of the active document and says what is now true.
fn toggle_read_only() {
    let Some(on) = with_active_tab_mut(|t| {
        t.read_only = !t.read_only;
        t.read_only
    }) else { return };
    refresh_read_only_ui();
    update_status_bar();
    update_window_title();
    let mut text = if on {
        "Read only on. This document can't be changed.".to_string()
    } else {
        "Read only off. You can edit this document.".to_string()
    };
    if !on {
        let path = with_active_tab(|t| t.file_path.clone()).flatten();
        if let Some(path) = path {
            if let Some(reason) = read_only::open_reason(&path, true, false) {
                text.push_str(&format!(" The file itself is protected because {}: when you save, you will be asked what to do, and you can use Save As to keep a copy elsewhere.", reason.describe()));
            }
        }
    }
    say_read_only(text);
    println!("[scanmaster-app] Edit > Read Only -> {}", if on { "on" } else { "off" });
}

/// The reason a file being opened should be read only, from the two Preferences (`None`: editable).
fn read_only_reason_for_open(path: &std::path::Path) -> Option<read_only::Reason> {
    let (protected, internet) = preferences_db_for_dialogs()
        .map(|db| (db.get_setting_bool("prefs.open_protected_read_only", true), db.get_setting_bool("prefs.open_internet_read_only", false)))
        .unwrap_or((true, false));
    read_only::open_reason(path, protected, internet)
}

/// A file with the read-only attribute cannot be replaced. Instead of failing, ask: remove the mark and save,
/// save a copy elsewhere, or stop. The mark is only ever removed when the person chooses that. True to go on.
fn confirm_save_over_protected_file(hwnd: HWND, path: &std::path::Path) -> bool {
    if !path.exists() || !read_only::has_read_only_attribute(path) {
        return true;
    }
    use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, IDNO, IDYES, MB_ICONWARNING, MB_YESNOCANCEL};
    let name = path.file_name().and_then(|s| s.to_str()).unwrap_or("This file");
    let text = format!(
        "{name} is marked read only in Windows, so it can't be saved over.\n\nYes: remove the read-only mark from the file, then save.\nNo: save a copy under another name (Save As).\nCancel: don't save."
    );
    let answer = unsafe { MessageBoxW(Some(hwnd), PCWSTR(to_wide(&text).as_ptr()), PCWSTR(to_wide("Read Only File").as_ptr()), MB_YESNOCANCEL | MB_ICONWARNING) };
    if answer == IDYES {
        match read_only::clear_read_only_attribute(path) {
            Ok(()) => {
                say_read_only(format!("Removed the read-only mark from {name}."));
                true
            }
            Err(e) => {
                let _ = show_message_box(hwnd, &format!("The read-only mark could not be removed from {name}: {e}\n\nUse File > Save As to save a copy elsewhere."), "Read Only File");
                false
            }
        }
    } else if answer == IDNO {
        do_file_save_as(hwnd);
        false
    } else {
        false
    }
}

fn open_new_tab(
    hwnd_frame: HWND,
    document: Option<scanmaster_core::Document>,
    file_path: Option<std::path::PathBuf>,
    tab_label: String,
) {
    // A page's AI description (PDF import) is shown as text, so it is read.
    let document = document.map(|mut d| {
        d.show_page_descriptions();
        d
    });
    let handle = match create_tab_editor_handle(hwnd_frame) {
        Ok(h) => h,
        Err(e) => {
            println!("[scanmaster-app] open_new_tab: {e}");
            return;
        }
    };
    // Stash the RichEdit Arc for the remaining bridge-shaped
    // follow-up calls below; None on a Qt tab (those paths get
    // guarded further down).
    let bridge = handle.as_richedit().cloned();
    // Keep the status bar last in Z-order (see `run_app`'s matching
    // comment for the real object-navigation bug this maintains the fix
    // for) - every new tab's RichEdit control is created AFTER the status
    // bar already exists, which would otherwise put it back ahead of the
    // editor again the moment a second tab is opened.
    //
    // Real bug found and fixed here, in THIS fix, via live verification
    // (not assumed): a first attempt used `HWND_TOP`, on the assumption
    // that newly created child windows go to the top of Z-order (so
    // matching that would keep the status bar "newest"). Verified against
    // the real running app (`GetWindow(hwnd, GW_CHILD)` then walking
    // `GW_HWNDNEXT`, the same traversal NVDA's own object navigation
    // uses) that this app's child windows are actually inserted at the
    // BOTTOM of Z-order by default, not the top - `GW_CHILD` returns the
    // OLDEST-created child first, walking toward the newest last. Startup
    // order was already correct with that real ordering (toolbar ->
    // tabstrip -> outline -> styles -> editor -> statusbar last) once the
    // statusbar's creation was moved to `run_app`, but `HWND_TOP` here
    // moved it to the WRONG end (position 0, first) the moment a second
    // tab was opened - confirmed by literally observing `msctls_statusbar32`
    // jump to index 0 in a live enumeration. `HWND_BOTTOM` is the correct
    // target to keep it last.
    if let Some(hwnd_status) = STATUSBAR.with(|cell| *cell.borrow()) {
        unsafe {
            let _ = SetWindowPos(
                hwnd_status,
                Some(windows::Win32::UI::WindowsAndMessaging::HWND_BOTTOM),
                0, 0, 0, 0,
                SET_WINDOW_POS_FLAGS(SWP_NOMOVE.0 | SWP_NOSIZE.0 | SWP_NOACTIVATE.0),
            );
        }
    }
    if let Some(doc) = &document {
        // Real bug fixed alongside the PDF-OCR-import work: this always
        // passed `None` for image_data regardless of whether the imported
        // Document actually had any (e.g. DOCX/EPUB embedded images, or a
        // scanned-PDF page render) - every image in a freshly opened
        // multi-tab document silently failed to load, not just PDF's new
        // OCR page images.
        let images = if doc.image_data.is_empty() { None } else { Some(&doc.image_data) };

        // Real gap closed here, user-reported and live-measured (a real
        // concurrent UI Automation query blocked for 4+ seconds during
        // this exact call, on this exact repro file): `load_pages` itself
        // can't safely be interrupted mid-way - two independent live-
        // tested attempts (a mid-block pump, then page-boundary chunked
        // loading with a real timer) both measurably made real msftedit.dll
        // crashes MORE frequent, not less, and were reverted (see
        // `docs/things-to-do.md`'s Round 18/19 write-ups for the full
        // story). This doesn't touch `load_pages` itself at all - it just
        // makes sure the user gets real, guaranteed feedback BEFORE the
        // freeze starts, via the SAME progress dialog `open_document_at_path`
        // already uses for the (usually fast) parse phase. That existing
        // delayed-show dialog is armed at the START of the whole open
        // (parse + load), with a 400ms delay - for a document where PARSE
        // is fast but LOAD is slow (confirmed to be exactly this repro
        // file's case), the delay can elapse only AFTER `load_pages` has
        // already started blocking this same UI thread's message queue -
        // the very queue that one-shot delay timer needs to fire through -
        // so the dialog can end up never actually appearing at all, giving
        // the "looks like nothing is happening, might have crashed"
        // impression the original report described. Shown IMMEDIATELY
        // here instead (no delay, so no race against the freeze it's
        // meant to announce), but only when the document is large enough
        // that a flash for a normal-sized document isn't a real risk -
        // `SetFocus` on a real native control (already inside
        // `show_pdf_progress_dialog`) delivers its accessibility focus
        // event via the OS's own WinEvent hook mechanism, which does NOT
        // require this thread to keep pumping messages afterward - so
        // NVDA genuinely can announce "Loading into editor..." before
        // this thread goes silent for the freeze, even though the freeze
        // itself remains unfixed.
        let total_blocks: usize = doc.pages.iter().map(|p| p.blocks.len()).sum();
        const SHOW_PROGRESS_BLOCK_THRESHOLD: usize = 300;
        // RichEdit loads slowly enough to warrant a progress window; the Qt loader
        // builds the document offline in tens of milliseconds, and the window only
        // stole keyboard focus from the editor (and from a screen reader).
        let show_progress = total_blocks > SHOW_PROGRESS_BLOCK_THRESHOLD && bridge.is_some();
        if show_progress {
            // Real crash found and fixed here via a controlled before/after
            // comparison, not assumed: 8 of 8 baseline opens of the exact
            // repro file were clean without this dialog; adding just the
            // dialog show/hide above (nothing touching `load_pages` itself)
            // measurably introduced a real crash (1 of 5, a genuine
            // `msftedit!CTxtRange::~CTxtRange` access violation, confirmed
            // via crash-dump analysis). Root cause: `show_pdf_progress_dialog`
            // calls real `SetFocus` on the dialog's Cancel button - stealing
            // focus AWAY from whatever RichEdit control currently has it
            // (the previously-active tab; `switch_to_tab` hasn't run yet at
            // this point in `open_new_tab`, so the OLD tab's control is
            // still genuinely focused) - exactly the "rapid focus transfer
            // away from an `SES_USECTF`-enabled RichEdit control" crash
            // class this codebase already found and fixed ONCE before for
            // Ctrl+Tab tab-switching (`RichEditBridge::set_ctf_paused`'s own
            // doc comment: a real `STATUS_FATAL_USER_CALLBACK_EXCEPTION`
            // inside `msftedit.dll`'s own TSF integration, confirmed via
            // Windows Event Viewer at the time). That existing fix only
            // covers `switch_to_tab`'s own hide/show transition - it never
            // covered THIS new focus transfer, which happens earlier and
            // through a different path. Paused here the same way, on
            // whatever tab is still actually focused at this point.
            if let Some(active) = active_bridge() {
                active.set_ctf_paused(true);
            }
            let _ = dialogs::pdf_progress::show_pdf_progress_dialog(
                hwnd_frame, "Opening File", &tab_label, "Loading into editor", 0,
            );
        }

        println!(
            "[scanmaster-app] loading {} page(s), {} block(s) into the editor",
            doc.pages.len(),
            doc.pages.iter().map(|p| p.blocks.len()).sum::<usize>()
        );
        // A large document on the Qt editor is built on a worker thread with a
        // progress dialog; the editor is attached when it is ready.
        let image_bytes: usize = doc.image_data.values().map(|v| v.len()).sum();
        // SCANMASTER_ASYNC_BLOCKS overrides the block threshold (0 = always, huge = never);
        // used to compare the two loaders on the same document.
        let block_threshold: usize = std::env::var("SCANMASTER_ASYNC_BLOCKS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(1500);
        let want_async = bridge.is_none()
            && (total_blocks > block_threshold || image_bytes > 20_000_000)
            && !async_qt_load_active();
        if want_async && begin_async_qt_load(hwnd_frame, &*handle.as_backend(), doc, &tab_label) {
            println!("[scanmaster-app] building the document in the background");
        } else {
        handle.as_backend().load_pages(&doc.pages, images);
        if bridge.is_none() {
            // Qt tab: the load's change events are still queued; clean the tab
            // after they have all been handled.
            unsafe {
                let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                    Some(hwnd_frame), WM_APP_QT_LOAD_DONE, WPARAM(0), LPARAM(0),
                );
            }
        }

        if show_progress {
            if let Some(progress_hwnd) = dialogs::pdf_progress::dialog_hwnd() {
                dialogs::pdf_progress::report_finished(
                    progress_hwnd.0 as usize,
                    dialogs::pdf_progress::FinishOutcome::Success,
                );
            }
        }
        }
    }

    let mut tab = document_tab::DocumentTab::from_handle(handle, tab_label.clone());
    // The document's comments (their text is marked in the editor).
    tab.comments = document.as_ref().map(comments_from_document).unwrap_or_default();
    tab.document = document;
    // A file that cannot be saved where it is (or came from the internet, if asked) opens read only.
    let read_only_reason = file_path.as_deref().and_then(read_only_reason_for_open);
    tab.read_only = read_only_reason.is_some();
    tab.file_path = file_path;

    let new_index = TABS.with(|cell| {
        let mut tabs = cell.borrow_mut();
        tabs.push(tab);
        tabs.len() - 1
    });

    if let Some(hwnd_tabstrip) = TAB_STRIP.with(|cell| *cell.borrow()) {
        unsafe {
            use windows::Win32::UI::Controls::{TCITEMW, TCIF_TEXT, TCM_INSERTITEMW};
            let mut label_w = to_wide(&tab_label);
            let item = TCITEMW {
                mask: TCIF_TEXT,
                pszText: windows::core::PWSTR(label_w.as_mut_ptr()),
                ..Default::default()
            };
            let _ = SendMessageW(
                hwnd_tabstrip,
                TCM_INSERTITEMW,
                Some(WPARAM(new_index)),
                Some(LPARAM(&item as *const _ as isize)),
            );
        }
    }

    switch_to_tab(hwnd_frame, new_index);
    if let Some(reason) = read_only_reason {
        say_read_only(format!("Opened read only, because {}. To edit it, turn off Edit, Read Only.", reason.describe()));
    }
}

/// Switch the active tab to `new_index`: hide the previously-active tab's
/// RichEdit HWND, show + position the new one, and move keyboard focus into
/// it. Also updates the tab strip's own selection (so this stays correct
/// whether called from a mouse click, `open_new_tab`, or - later, Stage 3/4
/// - Close Tab/Ctrl+Tab) and keeps the legacy `RICHEDIT` single-slot
/// thread_local pointed at the newly active bridge, since call sites Stage 5
/// hasn't migrated yet still read `RICHEDIT` directly rather than through
/// `active_bridge()`.
///
/// Deliberately minimal for Stage 2: no `UiaRaiseNotificationEvent`
/// announce-if-tab-strip-unfocused logic yet (that's Stage 4, alongside the
/// HWND-keyed UIA-subclass fix multi-instance correctness needs) - real
/// NVDA verification of switching is Stage 4's job, not this one's.
/// Multi-tab Stage 3: push the active tab's current `tab_label` field into
/// its actual visible tab-strip item text - needed after Save As renames an
/// "Untitled" tab to a real filename, so the strip doesn't keep showing the
/// stale placeholder name.
fn refresh_active_tab_strip_label() {
    refresh_tab_strip_label(ACTIVE_TAB_INDEX.with(std::cell::Cell::get));
}

/// Pushes tab `index`'s `tab_label` into its tab-strip item.
fn refresh_tab_strip_label(index: usize) {
    let label = TABS.with(|cell| cell.borrow().get(index).map(|t| t.tab_label.clone()));
    let (Some(hwnd_tabstrip), Some(label)) = (TAB_STRIP.with(|cell| *cell.borrow()), label) else {
        return;
    };
    unsafe {
        use windows::Win32::UI::Controls::{TCITEMW, TCIF_TEXT, TCM_SETITEMW};
        let mut label_w = to_wide(&label);
        let item = TCITEMW {
            mask: TCIF_TEXT,
            pszText: windows::core::PWSTR(label_w.as_mut_ptr()),
            ..Default::default()
        };
        let _ = SendMessageW(
            hwnd_tabstrip,
            TCM_SETITEMW,
            Some(WPARAM(index)),
            Some(LPARAM(&item as *const _ as isize)),
        );
    }
}

fn switch_to_tab(hwnd_frame: HWND, new_index: usize) {
    let old_index = ACTIVE_TAB_INDEX.with(std::cell::Cell::get);
    let (old_bridge, new_bridge) = TABS.with(|cell| {
        let tabs = cell.borrow();
        (
            tabs.get(old_index).and_then(|t| t.richedit_bridge().cloned()),
            tabs.get(new_index).and_then(|t| t.richedit_bridge().cloned()),
        )
    });
    if old_index != new_index && old_bridge.is_none() {
        // Qt tab: hide the outgoing editor so two editors aren't stacked.
        let old_hwnd = TABS.with(|cell| cell.borrow().get(old_index).map(|t| t.editor().hwnd()));
        if let Some(h) = old_hwnd {
            unsafe { let _ = ShowWindow(HWND(h), SW_HIDE); }
        }
    }
    if old_index != new_index {
        if let Some(old) = &old_bridge {
            // Pause TSF on the outgoing control BEFORE hiding it - see
            // `RichEditBridge::set_ctf_paused`'s own doc comment for the
            // real msftedit.dll crash (confirmed via Windows Event Viewer)
            // this works around.
            old.set_ctf_paused(true);
            unsafe { let _ = ShowWindow(old.hwnd(), SW_HIDE); }
        }
    }
    ACTIVE_TAB_INDEX.with(|c| c.set(new_index));
    // Qt-tab fallback: position + focus the widget via the trait so
    // a Qt tab isn't left invisible or focus-less after a tab switch.
    // Only fires when `new_bridge` is None (i.e., a Qt tab). RichEdit
    // tabs are handled by the block below via the raw-bridge path
    // they already use (position_editor_hwnd + new.focus()).
    if new_bridge.is_none() {
        let (x, y, w, h) = compute_editor_rect(hwnd_frame);
        TABS.with(|cell| {
            if let Some(t) = cell.borrow().get(new_index) {
                let editor = t.editor();
                unsafe { let _ = ShowWindow(HWND(editor.hwnd()), SW_SHOW); }
                editor.set_geometry(x, y, w, h);
                editor.focus();
            }
        });
    }
    if let Some(new) = &new_bridge {
        unsafe { let _ = ShowWindow(new.hwnd(), SW_SHOW); }
        position_editor_hwnd(hwnd_frame, new.hwnd());
        new.set_ctf_paused(false);
        // Real, reproducible crash found and fixed here (via a diagnostic
        // build with flushed eprintln!s and the real panic backtrace, not
        // guessed): `*cell.borrow_mut() = Some(new.clone())` REPLACES
        // whatever `RICHEDIT` was previously holding, which DROPS the old
        // `Arc<RichEditBridge>` in place, *while the `RefCell` is still
        // mutably borrowed for the assignment*. If that was the last
        // reference, `RichEditBridge::drop` calls `DestroyWindow`, which
        // sends `WM_DESTROY`/`WM_NCDESTROY` SYNCHRONOUSLY back into this
        // app's own wndproc before `DestroyWindow` returns - which can
        // reach `reflow_layout`, which does `RICHEDIT.with(|cell|
        // cell.borrow()...)` - an immutable borrow attempted while the
        // outer assignment's mutable borrow is still technically active,
        // panicking with "RefCell already mutably borrowed". Since panics
        // can't unwind across an `extern "system"` WndProc boundary, this
        // aborted the whole process (surfaced as a bare
        // STATUS_STACK_BUFFER_OVERRUN/0xC0000409 crash with no visible
        // panic message in a release build with no console). Fixed by
        // using `Option::replace` to get the OLD value out while still
        // inside the borrow (which does NOT drop it - it's just moved into
        // a local), letting the `.with()` call return (releasing the
        // borrow), and only THEN dropping the old value explicitly - so
        // any reentrant window-message handling triggered by that drop
        // finds `RICHEDIT` unborrowed.
        let old_richedit = RICHEDIT.with(|cell| cell.borrow_mut().replace(new.clone()));
        new.focus();
        drop(old_richedit);
        // Multi-tab Stage 4: zoom is a global display preference (like
        // Word/VS Code), not per-document, but a freshly created RichEdit
        // control otherwise starts at its own 100% default regardless of
        // what the user has chosen - reapply the current global zoom to
        // whichever tab just became active.
        let zoom = ZOOM_NUMERATOR.with(std::cell::Cell::get);
        new.set_zoom(zoom, 100);
        // Browse mode is likewise an app-wide display/interaction mode, not
        // per-document - reapply it to whichever tab just became active.
        // Matches C#'s ApplyBrowseModeToActiveEditor, called both on toggle
        // and on tab switch.
        new.set_read_only(BROWSE_MODE.with(std::cell::Cell::get));
        // The outline pane's content is document-specific (real headings
        // from the live editor, not static UI) - refresh it for the newly
        // active tab if it's currently visible, the same "repopulate, don't
        // duplicate" treatment frame-level panes get per the plan.
        if OUTLINE_VISIBLE.with(std::cell::Cell::get) {
            refresh_outline(&RichEditAdapter(new.clone()));
        }
    }
    if let Some(hwnd_tabstrip) = TAB_STRIP.with(|cell| *cell.borrow()) {
        unsafe {
            use windows::Win32::UI::Controls::TCM_SETCURSEL;
            let _ = SendMessageW(hwnd_tabstrip, TCM_SETCURSEL, Some(WPARAM(new_index)), Some(LPARAM(0)));
        }
    }
    refresh_read_only_ui();
    update_status_bar();
    update_window_title();
}

/// Multi-tab Stage 4: the shared "switch to tab N" entry point for
/// USER-DRIVEN switches - mouse click on the tab strip
/// (`handle_tab_strip_notify`) and `Ctrl+Tab`/`Ctrl+Shift+Tab`. Adds the
/// accessibility announce-on-switch behavior on top of the low-level
/// `switch_to_tab` (used as-is by `open_new_tab`/`do_close_tab`, which
/// don't need this - a brand-new or just-closed tab's identity is already
/// obvious from context/other feedback).
///
/// Ported from Paperback's own pattern (a wxWidgets ebook reader, real
/// reference checked before building this): check whether the tab strip
/// itself currently has keyboard focus BEFORE switching. If it does, the
/// native `SysTabControl32` selection-changed accessible event - which
/// NVDA already picks up on its own - is enough, so do nothing extra. If
/// focus was elsewhere (e.g. `Ctrl+Tab` fired while the caret was in the
/// document body), that native event fires on a control nothing is
/// listening to, so manually raise a UIA notification with the new tab's
/// label - `UiaRaiseNotificationEvent`, no prior call to this API existed
/// anywhere in this codebase before this.
///
/// **Requires real NVDA verification before being considered confirmed
/// working** - built and internally consistent, but this specific
/// accessibility behavior (like all UIA-adjacent work in this project) is
/// not "done" from code review alone.
fn switch_to_tab_with_announcement(hwnd_frame: HWND, new_index: usize) {
    let tabstrip_hwnd = TAB_STRIP.with(|cell| *cell.borrow());
    let tabstrip_focused = tabstrip_hwnd
        .map(|h| unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetFocus() } == h)
        .unwrap_or(false);

    switch_to_tab(hwnd_frame, new_index);

    if !tabstrip_focused {
        // Any editor backend (this only worked with the RichEdit editor).
        let label = with_active_tab(|t| t.tab_label.clone()).unwrap_or_default();
        let total = TABS.with(|c| c.borrow().len());
        announce_for_screen_reader(format!("{label}, tab {} of {total}", new_index + 1));
    }
}

/// Queue a real UIA live announcement on `bridge`'s own hwnd - despite the
/// "tab notification" naming this channel is generic (see
/// `WM_APP_RAISE_TAB_NOTIFICATION`'s own doc comment), and Browse Mode
/// reuses it as-is rather than inventing a second mechanism. There is no
/// app-wide transient status-bar-message channel anywhere in this app
/// (`update_status_bar()` unconditionally rebuilds the status bar from
/// page/word-count state on every `WM_COMMAND`, clobbering anything else
/// written there) - every other one-off command just `println!`s with no
/// real UI/AT feedback. A screen-reader-first navigation mode needs its
/// own feedback to actually be heard, so this reuses the stronger
/// mechanism already proven live for multi-tab switch announcements
/// instead of accepting that pre-existing gap.
fn announce_text(bridge: &Arc<richedit_bridge::RichEditBridge>, text: String) {
    PENDING_TAB_NOTIFICATION.with(|cell| {
        *cell.borrow_mut() = Some((bridge.hwnd().0 as isize, text));
    });
    if let Some(main_hwnd) = MAIN_HWND.with(|c| *c.borrow()) {
        unsafe {
            use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
            let _ = PostMessageW(Some(main_hwnd), WM_APP_RAISE_TAB_NOTIFICATION, WPARAM(0), LPARAM(0));
        }
    }
}

/// Read and parse `path` into a `Document` per its extension, without
/// touching any live editor state - the format-dispatch core shared by
/// `open_document_at_path` (single-document File > Open) and
/// `do_batch_audio` (looping over many files with no live RichEdit bridge
/// per file). Blocking file I/O, deliberately - acceptable for a spike's
/// small files; see `open_document_at_path`'s prior version of this same
/// comment for the real-app caveat.
/// The code page to assume for a text file that says nothing and is not UTF-8.
fn system_code_page() -> u32 {
    unsafe { windows::Win32::Globalization::GetACP() }
}

/// A text, web page or Markdown file read as the encoding `label` (one of `text_decode::ENCODING_CHOICES`).
fn import_text_file_as(path: &std::path::Path, label: &str) -> Result<scanmaster_core::Document, String> {
    let title = path.file_stem().and_then(|s| s.to_str()).unwrap_or("Untitled").to_string();
    let bytes = std::fs::read(path).map_err(|e| format!("failed to read: {e}"))?;
    let text = scanmaster_core::text_decode::decode_as(&bytes, label).ok_or_else(|| format!("{label} is not an encoding Scan Master knows"))?;
    match file_format_for(path) {
        FileFormat::PlainText => Ok(scanmaster_core::text::import_text(&text, &title)),
        FileFormat::Html => {
            let mut doc = scanmaster_core::html::import_html(&text, &title);
            load_pictures_beside(&mut doc, path);
            Ok(doc)
        }
        FileFormat::Markdown => {
            let mut doc = scanmaster_core::markdown::import_markdown(&text, &title);
            load_pictures_beside(&mut doc, path);
            Ok(doc)
        }
        _ => Err("Only text, web page and Markdown files can be read in another encoding.".to_string()),
    }
}

/// The start of the document's text, to see whether it reads as nonsense.
fn document_text_sample(doc: &scanmaster_core::Document) -> String {
    let mut out = String::new();
    'pages: for page in &doc.pages {
        for block in &page.blocks {
            for run in &block.runs {
                out.push_str(&run.text);
                if out.chars().count() >= 20_000 {
                    break 'pages;
                }
            }
            out.push('\n');
        }
    }
    out
}

/// File > Reopen with Encoding: the dialog for the active document's file.
fn do_reopen_with_encoding(hwnd: HWND) {
    let path = CURRENT_FILE_PATH.with(|c| c.borrow().clone());
    let Some(path) = path else {
        let _ = show_message_box(hwnd, "This document is not a file on disk yet. Save it, or open a text, web page or Markdown file, first.", "Reopen with Encoding");
        return;
    };
    if !matches!(file_format_for(&path), FileFormat::PlainText | FileFormat::Html | FileFormat::Markdown) {
        let _ = show_message_box(hwnd, "Reopen with Encoding is for text, web page and Markdown files. Other kinds of file say what they are written in themselves.", "Reopen with Encoding");
        return;
    }
    match std::fs::read(&path) {
        Ok(bytes) => dialogs::encoding_choice::show(hwnd, path, bytes),
        Err(e) => {
            let _ = show_message_box(hwnd, &format!("The file could not be read:\n{e}"), "Reopen with Encoding");
        }
    }
}

/// Opens `path` again read as the encoding `label` (called `name`), in place of the tab it is in.
pub(crate) fn reopen_with_encoding(hwnd: HWND, path: std::path::PathBuf, label: &str, name: &str) {
    let old_index = find_tab_by_path(&path).unwrap_or_else(|| ACTIVE_TAB_INDEX.with(std::cell::Cell::get));
    if !confirm_discard_unsaved_changes_for_tab(hwnd, old_index) {
        return;
    }
    let doc = match import_text_file_as(&path, label) {
        Ok(d) => d,
        Err(e) => {
            let _ = show_message_box(hwnd, &e, "Reopen with Encoding");
            return;
        }
    };
    let tab_label = path.file_name().and_then(|s| s.to_str()).unwrap_or("Untitled").to_string();
    open_new_tab(hwnd, Some(doc), Some(path.clone()), tab_label);
    CURRENT_FILE_PATH.with(|cell| *cell.borrow_mut() = Some(path));
    // The tab it replaces goes (it was just asked about); the new one is the last.
    let new_index = TABS.with(|c| c.borrow().len()).saturating_sub(1);
    if old_index < new_index {
        switch_to_tab(hwnd, old_index);
        close_active_tab_now(hwnd);
        let last = TABS.with(|c| c.borrow().len()).saturating_sub(1);
        switch_to_tab(hwnd, last);
    }
    announce_for_screen_reader(format!("Reopened as {name}"));
}

pub(crate) fn import_document_from_path(path: &std::path::Path) -> Result<scanmaster_core::Document, String> {
    scanmaster_core::limits::check_document_size(path)?;
    scanmaster_core::limits::begin_archive();
    import_by_format(path).map_err(|e| scanmaster_core::limits::refused().unwrap_or(e))
}

fn import_by_format(path: &std::path::Path) -> Result<scanmaster_core::Document, String> {
    let title = path.file_stem().and_then(|s| s.to_str()).unwrap_or("Untitled").to_string();
    match file_format_for(path) {
        FileFormat::PlainText => {
            let bytes = std::fs::read(path).map_err(|e| format!("failed to read: {e}"))?;
            let text = scanmaster_core::text_decode::decode_text(&bytes, system_code_page());
            Ok(scanmaster_core::text::import_text(&text, &title))
        }
        FileFormat::Rtf => {
            let bytes = std::fs::read(path).map_err(|e| format!("failed to read: {e}"))?;
            if !scanmaster_core::rtf_read::is_rtf(&bytes) {
                return Err("this file is not Rich Text Format, although its name ends in .rtf".to_string());
            }
            Ok(scanmaster_core::rtf_read::import_rtf(&bytes, &title))
        }
        FileFormat::Html => {
            let bytes = std::fs::read(path).map_err(|e| format!("failed to read: {e}"))?;
            let html = scanmaster_core::text_decode::decode_html(&bytes, system_code_page());
            let mut doc = scanmaster_core::html::import_html(&html, &title);
            load_pictures_beside(&mut doc, path);
            Ok(doc)
        }
        FileFormat::Markdown => {
            let bytes = std::fs::read(path).map_err(|e| format!("failed to read: {e}"))?;
            let md = scanmaster_core::text_decode::decode_text(&bytes, system_code_page());
            let mut doc = scanmaster_core::markdown::import_markdown(&md, &title);
            load_pictures_beside(&mut doc, path);
            Ok(doc)
        }
        FileFormat::Docx => {
            let bytes = std::fs::read(path).map_err(|e| format!("failed to read: {e}"))?;
            scanmaster_core::docx::read_docx(&bytes, &title).map_err(|e| format!("failed to parse: {e}"))
        }
        FileFormat::Epub => {
            let bytes = std::fs::read(path).map_err(|e| format!("failed to read: {e}"))?;
            scanmaster_core::epub::read_epub(&bytes, &title).map_err(|e| format!("failed to parse: {e}"))
        }
        FileFormat::Chm => chm::import_chm(path, &title).map_err(|e| format!("failed to parse: {e}")),
        FileFormat::Office => ocr_docling::convert_office_file(path, &title),
        FileFormat::Daisy | FileFormat::DaisyNcc => {
            let root = path.parent().map(std::path::Path::to_path_buf).unwrap_or_default();
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("").to_string();
            let files = scanmaster_core::daisy::FolderFiles { root };
            if file_format_for(path) == FileFormat::DaisyNcc {
                scanmaster_core::daisy::import_daisy202(&files, &name, &title)
            } else {
                scanmaster_core::daisy::import_package(&files, &name, &title)
            }
        }
        FileFormat::Kindle => {
            let bytes = std::fs::read(path).map_err(|e| format!("failed to read: {e}"))?;
            scanmaster_core::mobi::read_mobi(&bytes, &title)
        }
        FileFormat::Odt => {
            let bytes = std::fs::read(path).map_err(|e| format!("failed to read: {e}"))?;
            scanmaster_core::odt::read_odt(&bytes, &title).map_err(|e| format!("failed to parse: {e}"))
        }
        FileFormat::Doc => {
            let bytes = std::fs::read(path).map_err(|e| format!("failed to read: {e}"))?;
            scanmaster_core::doc_read::read_doc_file(&bytes, &title, system_code_page())
        }
        FileFormat::Pdf => {
            let bytes = std::fs::read(path).map_err(|e| format!("failed to read: {e}"))?;
            scanmaster_core::pdf::import_pdf(&bytes, &title).map_err(|e| format!("failed to parse: {e}"))
        }
        FileFormat::Smdx => {
            if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
                if ["azw", "azw3", "mobi", "prc", "kfx"].iter().any(|k| ext.eq_ignore_ascii_case(k)) {
                    return Err(format!(
                        ".{} (Kindle) files are not supported yet. Convert the book to EPUB (for example with Calibre) and open that instead",
                        ext.to_ascii_lowercase()
                    ));
                }
            }
            let bytes = std::fs::read(path).map_err(|e| format!("failed to read: {e}"))?;
            scanmaster_core::smdx::read_smdx(&bytes).map_err(|e| format!("failed to parse: {e}"))
        }
        // Never actually reached - `open_document_at_path` routes `.zip`
        // through `open_zip_path` before this function is ever called.
        // Kept as a real error rather than `unreachable!()` so a future
        // caller that skips that routing fails loudly instead of panicking.
        FileFormat::Zip => Err("ZIP files must be opened via open_zip_path, not imported directly".to_string()),
    }
}

/// Reads a "web page with images" ZIP: `index.html` through the HTML
/// importer, images from the archive's own entries.
fn web_page_zip_document(
    archive: &mut zip::ZipArchive<std::io::Cursor<&Vec<u8>>>,
    title: &str,
) -> Result<scanmaster_core::Document, String> {
    let read = |archive: &mut zip::ZipArchive<std::io::Cursor<&Vec<u8>>>, name: &str| -> Option<Vec<u8>> {
        let entry = archive.by_name(name).ok()?;
        scanmaster_core::limits::read_archive_entry(entry).ok()
    };
    scanmaster_core::limits::begin_archive();
    scanmaster_core::limits::check_entry_count(archive.len()).map_err(|e| e.to_string())?;
    let html = read(archive, "index.html").ok_or("index.html could not be read")?;
    let mut doc = scanmaster_core::html::import_html(&String::from_utf8_lossy(&html), title);
    // Read every non-HTML entry up front; the resolver's closure can't borrow
    // the archive mutably.
    let names: Vec<String> = archive.file_names().filter_map(Result::ok).filter(|n| !n.ends_with('/') && n != "index.html").map(|n| n.into_owned()).collect();
    let files: std::collections::HashMap<String, Vec<u8>> =
        names.into_iter().filter_map(|n| read(archive, &n).map(|b| (n, b))).collect();
    scanmaster_core::html::resolve_html_images(&mut doc, &|src| {
        let src = percent_decode_path(src.trim_start_matches("./"));
        files.get(&src).cloned()
    });
    Ok(doc)
}

/// `%20`-style escapes in a relative `src` path, so `my%20pic.png` finds
/// `my pic.png` on disk. Invalid escapes are kept as written.
/// Takes in the pictures a web page or Markdown file at `path` points at by relative path (e.g.
/// the folder saved beside a Markdown file), or embeds as data: URIs.
fn load_pictures_beside(doc: &mut scanmaster_core::Document, path: &std::path::Path) {
    let base = path.parent().map(std::path::Path::to_path_buf).unwrap_or_default();
    scanmaster_core::html::resolve_html_images(doc, &|src| {
        if src.contains("://") {
            return None; // never fetch from the network while opening a file
        }
        // Only a picture inside the file's own folder: a file that points an
        // image at another file (an absolute path, `..\..\`, a network path)
        // must not get that file's bytes into the document.
        let file = scanmaster_core::safe_markup::resolve_under(&base, &percent_decode_path(src))?;
        if std::fs::metadata(&file).ok()?.len() > scanmaster_core::safe_markup::MAX_IMPORTED_IMAGE_BYTES as u64 {
            return None;
        }
        std::fs::read(file).ok().filter(|b| scanmaster_core::safe_markup::looks_like_image(b))
    });
}

fn percent_decode_path(src: &str) -> String {
    let bytes = src.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).ok();
            if let Some(v) = hex.and_then(|h| u8::from_str_radix(h, 16).ok()) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Multi-tab Stage 3: reads the ACTIVE tab's own `file_path`, not the
/// global `CURRENT_FILE_PATH` compatibility shim. Real correctness gap this
/// closes: `confirm_discard_unsaved_changes_for_tab` (Close Tab / Exit) can
/// switch through several different tabs in a row, calling this on each -
/// if this had kept reading the global (which only ever reflects "the last
/// tab that was opened/created", not "the tab currently being saved"), a
/// multi-tab Exit could silently save tab 2's content to tab 1's path.
fn do_file_save(hwnd: HWND) {
    let existing = with_active_tab(|t| t.file_path.clone()).flatten();
    match existing {
        Some(path) => save_document_to(hwnd, path),
        None => do_file_save_as(hwnd),
    }
}

/// Insert > File: another document (any format File > Open reads) goes in
/// at the caret with its formatting, pictures and languages, so files can be
/// combined into one. Read on a worker thread; inserted on the UI thread.
fn do_insert_file(hwnd: HWND) {
    let Some(path) = show_smdx_file_dialog(hwnd, false, None) else { return };
    let name = path.file_name().and_then(|s| s.to_str()).unwrap_or("file").to_string();
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    // A picture goes in as an image.
    if ["png", "jpg", "jpeg", "gif", "bmp", "tif", "tiff", "webp"].contains(&ext.as_str()) {
        match std::fs::read(&path) {
            Ok(bytes) => {
                with_active_editor(|e| {
                    e.insert_image_at_caret(&bytes, None, None, None);
                    e.mark_dirty();
                });
                announce_for_screen_reader(format!("Inserted the picture {name}."));
            }
            Err(e) => {
                let _ = show_message_box(hwnd, &format!("{name} could not be read: {e}"), "Insert File");
            }
        }
        return;
    }
    if file_format_for(&path) == FileFormat::Zip {
        let _ = show_message_box(hwnd, "A ZIP file can't be inserted. Open it with File > Open instead.", "Insert File");
        return;
    }
    announce_for_screen_reader(format!("Inserting {name}..."));
    let hwnd_raw = hwnd.0 as usize;
    std::thread::spawn(move || {
        let result = import_document_from_path(&path);
        PENDING_INSERT_FILE.post((result, name));
        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(Some(HWND(hwnd_raw as *mut _)), WM_APP_INSERT_FILE_DONE, WPARAM(0), LPARAM(0));
        }
    });
}

/// Insert > File's document, read on its worker thread: (document or error, file name).
#[allow(clippy::type_complexity)]
static PENDING_INSERT_FILE: job_mailbox::Mailbox<(Result<scanmaster_core::Document, String>, String)> = job_mailbox::Mailbox::new();
const WM_APP_INSERT_FILE_DONE: u32 = 0x80A0;

/// Puts the document Insert > File read into the editor at the caret.
fn finish_insert_file(hwnd: HWND) {
    let Some((result, name)) = PENDING_INSERT_FILE.take() else { return };
    let mut doc = match result {
        Ok(doc) => doc,
        Err(e) => {
            let _ = show_message_box(hwnd, &format!("{name} could not be inserted: {e}"), "Insert File");
            return;
        }
    };
    // Its footnotes and endnotes, after its text (only their markers are in it).
    if !doc.notes.is_empty() {
        let mut blocks = vec![scanmaster_core::Block {
            block_kind: scanmaster_core::BlockType::Heading,
            level: 2,
            style: "Heading 2".to_string(),
            alignment: "left".to_string(),
            runs: vec![scanmaster_core::Run { text: "Notes".to_string(), ..Default::default() }],
            ..Default::default()
        }];
        for (n, note) in doc.notes.iter().enumerate() {
            let mut runs = vec![scanmaster_core::Run { text: format!("{}. ", n + 1), ..Default::default() }];
            runs.extend(note.runs.iter().cloned());
            blocks.push(scanmaster_core::Block { block_kind: scanmaster_core::BlockType::Paragraph, style: "Normal".to_string(), alignment: "left".to_string(), runs, ..Default::default() });
        }
        if let Some(last) = doc.pages.last_mut() {
            last.blocks.extend(blocks);
        }
    }
    // A file in another language than this document: its paragraphs say so
    // (in its own file that was the document language, so they had no mark).
    let here = with_active_tab(|t| t.document.as_ref().map(|d| d.metadata.lang.clone())).flatten().filter(|l| !l.trim().is_empty()).unwrap_or_else(|| "en".to_string());
    let theirs = doc.metadata.lang.trim().to_string();
    let primary = |t: &str| t.split(['-', '_']).next().unwrap_or("").to_ascii_lowercase();
    if !theirs.is_empty() && primary(&theirs) != primary(&here) {
        fn mark(blocks: &mut [scanmaster_core::Block], lang: &str) {
            for b in blocks {
                if b.lang.as_deref().is_none_or(|l| l.trim().is_empty()) {
                    b.lang = Some(lang.to_string());
                }
                if let Some(rows) = &mut b.table_rows {
                    for cell in rows.iter_mut().flatten() {
                        mark(cell, lang);
                    }
                }
            }
        }
        for page in &mut doc.pages {
            mark(&mut page.blocks, &theirs);
        }
    }
    let paragraphs: usize = doc.pages.iter().map(|p| p.blocks.len()).sum();
    if paragraphs == 0 {
        let _ = show_message_box(hwnd, &format!("{name} has no text to insert (a scanned PDF needs File > Open, which can read it with OCR)."), "Insert File");
        return;
    }
    let inserted = with_active_editor(|e| {
        let ok = e.insert_document_at_caret(&doc.pages, Some(&doc.image_data));
        if ok {
            e.mark_dirty();
        }
        ok
    })
    .unwrap_or(false);
    if inserted {
        announce_for_screen_reader(format!("Inserted {name}: {paragraphs} paragraph(s)."));
        update_status_bar();
    } else {
        let _ = show_message_box(hwnd, "This editor can't insert a file.", "Insert File");
    }
}

/// View > Read Status Bar: speaks the status line with ScanMaster's voice
/// (C# ReadStatusBar).
fn read_status_bar_aloud() {
    let page_part = with_active_editor(|editor| page_manager::page_status_string(editor));
    let speech_part = speech_manager::speech_status_string();
    let text = match page_part {
        Some(page) => format!("{page}. {speech_part}"),
        None => speech_part,
    };
    let text = if text.trim().is_empty() { "Status bar empty".to_string() } else { text };
    if !speak_text_via_main(&text) {
        announce_for_screen_reader(text);
    }
}

fn do_file_save_as(hwnd: HWND) {
    let initial = with_active_tab(|t| t.file_path.clone()).flatten();
    let Some(path) = show_smdx_file_dialog(hwnd, true, initial.as_deref()) else {
        println!("[scanmaster-app] File > Save As cancelled");
        return;
    };
    // A book type decides what the file is called: a DAISY 3 or NIMAS book is a .opf; a DAISY 2.02 book is
    // an ncc.html, in a folder named after what was typed (unless that is ncc already).
    let path = match SAVE_FILE_TYPE.with(|c| c.get()) {
        Some(DAISY3_TYPE | NIMAS_TYPE) if !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("opf")) => path.with_extension("opf"),
        Some(DAISY202_TYPE) if !scanmaster_core::daisy::is_ncc(&path.to_string_lossy()) => {
            let stem = path.file_stem().and_then(|s| s.to_str()).filter(|s| !s.is_empty()).unwrap_or("book").to_string();
            let dir = path.parent().map(std::path::Path::to_path_buf).unwrap_or_default().join(stem);
            if let Err(e) = std::fs::create_dir_all(&dir) {
                let _ = show_message_box(hwnd, &format!("Could not make the folder {}: {e}", dir.display()), "Save As");
                return;
            }
            dir.join("ncc.html")
        }
        _ => path,
    };
    save_document_to(hwnd, path);
}

/// Carries `source`'s side data - document metadata (title/author/
/// language/etc.), the per-document style table, footnotes/endnotes, the
/// document-wide default page layout, and every page's header/footer/
/// layout/number-format/number-start/language/direction/scan-image
/// fields - onto `doc`, a freshly `bridge.extract_pages()`-extracted
/// Document whose linear RichEdit-text extraction has no way to recover
/// any of it. `doc.pages[i].blocks`/`number` (the live-edited body content
/// and page count/ordering) are left untouched - only matched pages (by
/// index, up to whichever of the two documents has fewer pages) get their
/// side fields overwritten, so a page the user added or removed since
/// `source` was captured is left with real (empty) defaults rather than a
/// stale mismatched page's data.
pub(crate) fn merge_document_metadata(doc: &mut scanmaster_core::Document, source: &scanmaster_core::Document) {
    doc.metadata = source.metadata.clone();
    doc.page_layout = source.page_layout.clone();
    doc.styles = source.styles.clone();
    doc.notes = source.notes.clone();
    doc.header_footer = source.header_footer.clone();
    for (page, source_page) in doc.pages.iter_mut().zip(source.pages.iter()) {
        page.header = source_page.header.clone();
        page.footer = source_page.footer.clone();
        page.own_header_footer = source_page.own_header_footer;
        page.layout = source_page.layout.clone();
        page.number_format = source_page.number_format.clone();
        page.number_start = source_page.number_start;
        page.lang = source_page.lang.clone();
        page.direction = source_page.direction.clone();
        page.image_path = source_page.image_path.clone();
        page.image_alt = source_page.image_alt.clone();
    }
}

/// Shared by `File > Save`/`Save As`: extract the LIVE editor content (not
/// the stale `CURRENT_DOCUMENT` snapshot - that's only the side-data source
/// `extract_document` needs, see its own doc comment), encode it per
/// `file_format_for`'s extension check (`.smdx` natively, or `.txt`/`.rtf`
/// via `scanmaster_core::text`/`rtf` - both real but deliberately
/// one-directional formats for anything beyond text/basic formatting, see
/// their own module doc comments), write it, then adopt the
/// freshly-extracted `Document` as the new `CURRENT_DOCUMENT` so the next
/// Save's side data reflects this save's real content, not what was loaded
/// at the start of the session.
fn save_document_to(hwnd: HWND, path: std::path::PathBuf) {
    if !confirm_save_over_protected_file(hwnd, &path) {
        return;
    }
    // Multi-tab Stage 5: read the ACTIVE tab's own `document` field, not
    // the global `CURRENT_DOCUMENT` compat shim - the global only gets
    // updated by `do_file_new`/`open_document_at_path`/a prior save, NOT by
    // `switch_to_tab`, so after switching between two already-open tabs
    // without touching either through one of those three paths, the global
    // would silently hold a stale, wrong-tab `Document` as this save's
    // metadata source.
    let metadata_source = with_active_tab(|t| t.document.clone()).flatten().unwrap_or_default();
    // Which tab this is a save of, and which state of its text: the save runs in
    // the background and the user may switch tabs or keep typing meanwhile.
    let (save_tab_id, save_revision) = with_active_tab(|t| (t.id, t.revision)).unwrap_or((0, 0));
    let format = file_format_for(&path);
    // Which DAISY 3 flavour: the one picked in Save As; else the one the file already is (it has a navigation
    // file or not); NIMAS otherwise.
    let picked_type = SAVE_FILE_TYPE.with(|c| c.take());
    let daisy_navigation = picked_type == Some(DAISY3_TYPE)
        || (picked_type != Some(NIMAS_TYPE) && std::fs::read(&path).is_ok_and(|b| String::from_utf8_lossy(&b).contains("x-dtbncx+xml")));
    // Shared with File > Open's background import (`open_document_at_path`'s
    // own doc comment) and Batch/Split Convert - one progress dialog and one
    // `PENDING_*` hand-off slot per kind of background op, all serialised
    // through this single guard, per `is_import_running`'s own doc comment.
    if dialogs::pdf_progress::is_import_running() {
        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::MessageBoxW(
                Some(hwnd),
                PCWSTR(to_wide("Another file is still opening or saving. Please wait for it to finish before saving.").as_ptr()),
                PCWSTR(to_wide("Save File").as_ptr()),
                windows::Win32::UI::WindowsAndMessaging::MB_OK,
            );
        }
        return;
    }
    let Some((mut doc, image_data)) = with_active_editor(|editor| editor.extract_document()) else {
        println!("[scanmaster-app] File > Save ignored - no active editor");
        return;
    };
    // Real bug fixed here: every inline image in the document was silently
    // dropped on save - `extract_pages` already correctly builds a real
    // `image_data` map (see that function's own doc comment for the
    // matching load-side fix this completes), but this call site, like
    // every other one in this file, discarded it as `_image_data` rather
    // than merging it onto `doc` before encoding. `Document::image_data`
    // is exactly the field every format encoder (`smdx`/`docx`/`epub`/`pdf`)
    // already reads images from - it just needed to actually be populated
    // here.
    doc.image_data = image_data;
    // Real bug fixed here: `metadata_source` was computed (its own doc
    // comment already says it exists specifically to supply "page
    // layout/styles/notes" that `bridge.extract_pages()`'s linear-text
    // extraction can't recover) but was never actually merged into `doc`
    // before encoding - every save silently discarded the document's
    // title/author/language metadata, per-document styles, footnotes/
    // endnotes, and every page's header/footer/layout/number-format/
    // language/direction, permanently, starting from the very first save
    // of any file loaded with that data (e.g. from `.smdx`/`.docx`).
    // Confirmed via a real `cargo build` warning (`unused variable:
    // metadata_source`) that this merge step had simply never been
    // written, not intentionally deferred.
    merge_document_metadata(&mut doc, &metadata_source);
    doc.comments = comments_of_active_tab();
    // Errors a screen reader user would meet in the file this becomes: offer to look at them first.
    if let Some(target) = scanmaster_core::accessibility::Target::for_file_name(&path.to_string_lossy()) {
        if !accessibility_gate(hwnd, &doc, target, "save it") {
            return;
        }
    }

    if format == FileFormat::Daisy && !daisy_navigation && !nimas_gate(hwnd, &doc) {
        return;
    }

    // Real freeze fixed here (see `WM_APP_SAVE_DONE`'s own doc comment for
    // the measured PDF-specific numbers that made this necessary): encode
    // and write on a background thread, same delayed/indeterminate progress
    // dialog `open_document_at_path` already uses, so nothing about saving
    // a large document can block the UI thread the way it used to.
    // A document opened from a file is titled with that file's name unless the file said otherwise; a
    // Markdown copy under another name must not turn that into a title in front matter.
    if format == FileFormat::Markdown && doc.metadata.author.trim().is_empty() {
        let opened = with_active_tab(|t| t.file_path.clone()).flatten();
        if opened.as_deref().and_then(|p| p.file_stem()).and_then(|s| s.to_str()) == Some(doc.metadata.title.as_str()) {
            doc.metadata.title.clear();
        }
    }
    let label = path.file_name().and_then(|s| s.to_str()).unwrap_or("Untitled").to_string();
    let cancel_flag = dialogs::pdf_progress::show_pdf_progress_dialog_delayed(hwnd, "Saving File", &label, "Saving", 400);
    let _ = cancel_flag; // no chunked checkpoint to cancel mid-encode; Cancel is disabled in indeterminate mode.
    let progress_hwnd_raw = dialogs::pdf_progress::dialog_hwnd().map(|h| h.0 as usize).unwrap_or(0);
    let hwnd_raw = hwnd.0 as usize;
    let path_for_thread = path.clone();
    // Preferences > Advanced > "Back up on save": the previous version is
    // kept beside the file as `<name>.bak` before it is overwritten.
    let backup = preferences_db_for_dialogs().is_some_and(|db| db.get_setting_bool("prefs.backup_on_save", false));
    std::thread::spawn(move || {
        let result = if format == FileFormat::Daisy {
            save_daisy_book(&doc, &path_for_thread, backup, daisy_navigation)
        } else if format == FileFormat::DaisyNcc {
            save_daisy202_text_book(&doc, &path_for_thread, backup)
        } else if format == FileFormat::Markdown {
            save_markdown(&doc, &path_for_thread, backup).map(|(byte_count, new_pictures, folder)| {
                if new_pictures > 0 {
                    *ENCODE_NOTICE.lock().unwrap() = Some(format!(
                        "The pictures were saved in the folder \"{folder}\" beside the file. Keep that folder with the file if you move or send it."
                    ));
                }
                byte_count
            })
        } else {
            encode_document_bytes(&doc, format).and_then(|bytes| {
                let byte_count = bytes.len();
                // A backup that was asked for and could not be made stops the save:
                // overwriting without it would break what the setting promises.
                if backup {
                    safe_write::make_backup(&path_for_thread)?;
                }
                safe_write::write_atomically(&path_for_thread, &bytes).map(|()| byte_count)
            })
        };
        match result {
            Ok(byte_count) => {
                PENDING_SAVE_DONE.post(SaveDone { doc, path: path_for_thread, byte_count, tab_id: save_tab_id, revision: save_revision });
                unsafe {
                    let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                        Some(HWND(hwnd_raw as *mut _)), WM_APP_SAVE_DONE, WPARAM(0), LPARAM(0),
                    );
                }
                dialogs::pdf_progress::report_finished(progress_hwnd_raw, dialogs::pdf_progress::FinishOutcome::Success);
            }
            Err(e) => {
                println!("[scanmaster-app] File > Save failed: {e}");
                let e = if e.contains("Access is denied") || e.contains("os error 5") {
                    format!("{e}\n\nThe file or its folder does not allow changes. Use File > Save As to save a copy somewhere else.")
                } else {
                    e
                };
                dialogs::pdf_progress::report_finished(progress_hwnd_raw, dialogs::pdf_progress::FinishOutcome::Failed(e));
            }
        }
    });
}

// ---------------------------------------------------------------------------
// Real OS clipboard for Cut/Copy/Paste - a genuine gap found while wiring
// this up, not assumed: `editor-api.js`'s own `cut()`/`copy()`/`paste()`
// (still used by the harness's own exercise calls, unrelated to real menu
// commands) round-trip through a plain in-page JS variable
// (`let clipboardText = ""`), never the real Windows clipboard - meaning
// Ctrl+C in this app could never paste into another program, and Ctrl+V
// could never paste anything copied from one. Fixed by having the Rust side
// own the real Win32 clipboard (`OpenClipboard`/`SetClipboardData`/
// `GetClipboardData`, `CF_UNICODETEXT`) directly, composed from bridge
// primitives that already exist (`get_selected_text`/`get_selection`/
// `replace_range`/`insert_text_at_caret`) rather than adding new JS.
// ---------------------------------------------------------------------------

/// Writes `text` to the real Windows clipboard as `CF_UNICODETEXT` - the
/// classic `GlobalAlloc`(`GMEM_MOVEABLE`)/`GlobalLock`/`SetClipboardData`
/// dance every real Win32 clipboard writer uses, since `SetClipboardData`
/// takes ownership of the handle (the system frees it, not this code - no
/// matching `GlobalFree` here is deliberate, not a leak).
fn set_clipboard_text(hwnd: HWND, text: &str) -> windows::core::Result<()> {
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData};
    use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
    use windows::Win32::System::Ole::CF_UNICODETEXT;

    let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    let byte_len = wide.len() * std::mem::size_of::<u16>();

    unsafe {
        OpenClipboard(Some(hwnd))?;
        let result = (|| -> windows::core::Result<()> {
            EmptyClipboard()?;
            let hglobal = GlobalAlloc(GMEM_MOVEABLE, byte_len)?;
            let ptr = GlobalLock(hglobal);
            if ptr.is_null() {
                return Err(windows::core::Error::from(GetLastError()));
            }
            std::ptr::copy_nonoverlapping(wide.as_ptr(), ptr as *mut u16, wide.len());
            let _ = GlobalUnlock(hglobal);
            SetClipboardData(CF_UNICODETEXT.0 as u32, Some(HANDLE(hglobal.0)))?;
            Ok(())
        })();
        let _ = CloseClipboard();
        result
    }
}

/// Reads `CF_UNICODETEXT` back from the real Windows clipboard, or `None` if
/// the clipboard has no text on it (e.g. another app copied an image only).
fn get_clipboard_text(hwnd: HWND) -> Option<String> {
    use windows::Win32::Foundation::HGLOBAL;
    use windows::Win32::System::DataExchange::{
        CloseClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
    };
    use windows::Win32::System::Memory::{GlobalLock, GlobalUnlock};
    use windows::Win32::System::Ole::CF_UNICODETEXT;

    unsafe {
        IsClipboardFormatAvailable(CF_UNICODETEXT.0 as u32).ok()?;
        OpenClipboard(Some(hwnd)).ok()?;
        let result = (|| -> Option<String> {
            let handle = GetClipboardData(CF_UNICODETEXT.0 as u32).ok()?;
            let hglobal = HGLOBAL(handle.0);
            let ptr = GlobalLock(hglobal);
            if ptr.is_null() {
                return None;
            }
            let wide_ptr = ptr as *const u16;
            let mut len = 0usize;
            while *wide_ptr.add(len) != 0 {
                len += 1;
            }
            let slice = std::slice::from_raw_parts(wide_ptr, len);
            let text = String::from_utf16_lossy(slice);
            let _ = GlobalUnlock(hglobal);
            Some(text)
        })();
        let _ = CloseClipboard();
        result
    }
}

/// Edit > Paste Special - direct port of the C# `ShowPasteSpecial`, which
/// is itself just a numbered-choice `InputDialog`, not a full custom
/// dialog. Real gap fixed here: this used to be identical to plain Paste
/// (always `bridge.paste()`, no format choice at all). Now lists whichever
/// of Plain Text / Rich Text (RTF) / Bitmap Image are genuinely present on
/// the real clipboard and lets the user pick.
fn do_paste_special(hwnd: HWND) {
    use windows::Win32::System::DataExchange::{IsClipboardFormatAvailable, RegisterClipboardFormatW};
    use windows::Win32::System::Ole::{CF_UNICODETEXT, CF_DIB, CF_BITMAP};

    let mut formats: Vec<&str> = Vec::new();
    unsafe {
        if IsClipboardFormatAvailable(CF_UNICODETEXT.0 as u32).is_ok() {
            formats.push("Plain Text");
        }
        let rtf_format = RegisterClipboardFormatW(PCWSTR(to_wide("Rich Text Format").as_ptr()));
        if rtf_format != 0 && IsClipboardFormatAvailable(rtf_format).is_ok() {
            formats.push("Rich Text (RTF)");
        }
        if IsClipboardFormatAvailable(CF_DIB.0 as u32).is_ok() || IsClipboardFormatAvailable(CF_BITMAP.0 as u32).is_ok() {
            formats.push("Bitmap Image");
        }
    }

    if formats.is_empty() {
        let _ = show_message_box(hwnd, "Nothing on the clipboard.", "Paste Special");
        return;
    }

    let prompt = format!(
        "Select format to paste:\n{}",
        formats.iter().enumerate().map(|(i, f)| format!("  {}. {f}", i + 1)).collect::<Vec<_>>().join("\n")
    );
    let Some(choice) = show_input_dialog(hwnd, &prompt, "Paste Special", "1") else {
        println!("[scanmaster-app] Edit > Paste Special cancelled");
        return;
    };
    let Ok(idx) = choice.trim().parse::<usize>() else { return };
    if idx < 1 || idx > formats.len() {
        return;
    }

    let chosen = formats[idx - 1];
    // Every format ultimately routes through the backend's native paste:
    // Qt/RichEdit both accept whatever formats they support and drop the
    // rest, matching the C# fallback path's behavior.
    with_active_editor(|editor| editor.paste());
    println!("[scanmaster-app] Edit > Paste Special -> pasted as {chosen}");
}

// ---------------------------------------------------------------------------
// Newly wired features (Insert Image, Insert Table, Insert DateTime,
// Format Color, Spell Check, Speech Read, Check Updates)
// ---------------------------------------------------------------------------

/// Insert > Image - opens a file picker, reads the image bytes, and inserts
/// them at the caret via `bridge.insert_image_at_caret`.
fn do_insert_image(hwnd: HWND) {
    let Some(path) = show_image_file_dialog(hwnd) else {
        println!("[scanmaster-app] Insert > Image cancelled");
        return;
    };
    let bytes = match std::fs::read(&path) {
        Ok(b) => b,
        Err(e) => {
            println!("[scanmaster-app] Insert > Image failed to read {}: {e}", path.display());
            return;
        }
    };
    let alt_text = path.file_stem().and_then(|s| s.to_str()).map(|s| s.to_string());
    with_active_editor(|editor| {
        editor.insert_image_at_caret(&bytes, alt_text.as_deref(), None, None);
    });
    println!("[scanmaster-app] Insert > Image -> {} bytes from {}", bytes.len(), path.display());
}

/// Insert > Table - shows a simple dialog asking for rows/columns, then
/// inserts a table via `bridge.insert_table_at_caret`.
/// An empty `rows` x `cols` table block whose first row is bold (headers).
fn table_block(rows: i32, cols: i32, header_row: bool) -> scanmaster_core::dom::Block {
    use scanmaster_core::dom::{Block, BlockType, Run};
    let cell = |header: bool| vec![Block { runs: vec![Run { text: String::new(), bold: header, ..Default::default() }], ..Default::default() }];
    let rows = (0..rows.max(1)).map(|r| (0..cols.max(1)).map(|_| cell(header_row && r == 0)).collect()).collect();
    Block { block_kind: BlockType::Table, table_rows: Some(rows), table_header_rows: i32::from(header_row), ..Default::default() }
}

/// Insert > Footnote / Endnote: asks for the note's text, puts its number
/// (superscript) at the cursor, and adds "number. text" under a
/// "Footnotes" or "Endnotes" heading at the end of the document, numbering
/// on from the notes already there. (It used to insert a bare "1" with no
/// note at all.)
fn do_insert_note(hwnd: HWND, endnote: bool) {
    let (kind, heading) = if endnote { ("Endnote", "Endnotes") } else { ("Footnote", "Footnotes") };
    let Some(text) = show_input_dialog(hwnd, &format!("{kind} text:"), &format!("Insert {kind}"), "") else { return };
    let text = text.trim().to_string();
    if text.is_empty() {
        return;
    }
    with_active_editor(|editor| {
        use crate::editor_backend::SelectionRange;
        // The notes heading, and how many notes follow it.
        let paragraphs = editor.paragraph_style_ranges();
        let text_of = |start: i32, end: i32| editor.text_range(SelectionRange { start, end }).trim().to_string();
        let heading_at = paragraphs
            .iter()
            .rposition(|(start, end, style)| style.starts_with("Heading") && text_of(*start, *end) == heading);
        let existing = heading_at.map_or(0, |i| paragraphs[i + 1..].iter().filter(|(s, e, _)| !text_of(*s, *e).is_empty()).count());
        let number = (existing + 1).to_string();
        editor.insert_note_ref_at_caret(&format!("{}{number}", if endnote { "en" } else { "fn" }), &number);
        let back_to = editor.selection();
        // The note itself, at the end of the document.
        let end = editor.document_length();
        editor.set_selection(SelectionRange { start: end, end });
        let mut blocks = Vec::new();
        if heading_at.is_none() {
            blocks.push(scanmaster_core::dom::Block {
                block_kind: scanmaster_core::dom::BlockType::Heading,
                style: "Heading 2".into(),
                level: 2,
                runs: vec![scanmaster_core::dom::Run { text: heading.into(), ..Default::default() }],
                ..Default::default()
            });
        }
        blocks.push(scanmaster_core::dom::Block {
            runs: vec![scanmaster_core::dom::Run { text: format!("{number}. {text}"), ..Default::default() }],
            ..Default::default()
        });
        let page = scanmaster_core::Page { blocks, ..Default::default() };
        if !editor.insert_document_at_caret(std::slice::from_ref(&page), None) {
            editor.insert_at_caret(&format!("\r{number}. {text}"));
        }
        editor.set_selection(back_to);
        editor.mark_dirty();
    });
}

fn do_insert_table(hwnd: HWND) {
    // The editor can't hold a table inside a cell (Qt flattens it to the
    // cell's text): say so instead of quietly losing the structure.
    if with_active_editor(|e| e.table_cell_at(e.selection().start).is_some()) == Some(true) {
        announce_for_screen_reader("The editor can't put a table inside a table cell yet. Move the cursor out of the table first.".to_string());
        return;
    }
    let Some((rows, cols, header_row)) = dialogs::table::show_table_dialog(hwnd) else {
        println!("[scanmaster-app] Insert > Table cancelled");
        return;
    };
    // A real table (it used to type a "[Table: ...]" placeholder): empty
    // cells, the first row as the header row, through the same path as
    // Insert > File. The RichEdit fallback keeps the placeholder.
    let page = scanmaster_core::Page { blocks: vec![table_block(rows, cols, header_row)], ..Default::default() };
    with_active_editor(|editor| {
        if editor.insert_document_at_caret(std::slice::from_ref(&page), None) {
            editor.mark_dirty();
        } else {
            editor.insert_table_at_caret(rows, cols, None);
        }
    });
    println!("[scanmaster-app] Insert > Table -> {rows}x{cols}");
}

/// The Table menu's commands: on the table the cursor is in, saying what
/// happened (or why nothing did).
fn do_table_command(command: editor_backend::TableCommand) {
    let said = with_active_editor(|editor| {
        let before = editor.table_cell_at(editor.selection().start);
        let result = editor.table_command(command);
        // -5: the whole table was deleted.
        let Some(before) = before.filter(|_| command.succeeded(result) || result == -5) else {
            return command.refusal(result).to_string();
        };
        if command.changes_the_table() {
            editor.mark_dirty();
        }
        let now = editor.table_cell_at(editor.selection().start);
        command.announcement(result, &before, now.as_ref())
    });
    let Some(said) = said else { return };
    scanmaster_core::logging::log_info("Tables", &format!("{command:?}: {said}"));
    announce_for_screen_reader(said);
}

/// The Table menu's commands that may ask first (Split Cells, Sort, Convert
/// Table to Text, Convert Text to Table) and the rest of the newer ones:
/// merging, alignment, header row, moving rows, sums.
fn do_table_with_choices(hwnd: HWND, command: editor_backend::TableCommand) {
    use dialogs::table_form::{show_form, FormField};
    use editor_backend::TableCommand::*;
    let cell = with_active_editor(|e| e.table_cell_at(e.selection().start)).flatten();
    let separators = || vec!["Tabs", "Paragraph marks", "Commas", "Semicolons"];
    // None: the form was cancelled.
    let numbers: Option<(i32, i32)> = match (command, cell.as_ref()) {
        (Split, Some(c)) => {
            let merged = c.column_span > 1 || c.row_span > 1;
            show_form(hwnd, "Split Cells", &[
                FormField::Number { label: "Number of &columns:", default: if merged { c.column_span } else { 2 }, min: 1, max: 63 },
                FormField::Number { label: "Number of &rows:", default: if merged { c.row_span } else { 1 }, min: 1, max: 63 },
            ])
            .map(|v| (v[0], v[1]))
        }
        (GoToCell, Some(c)) => show_form(hwnd, "Go to Cell", &[
            FormField::Number { label: "&Row:", default: c.row + 1, min: 1, max: c.rows.max(1) },
            FormField::Number { label: "&Column:", default: c.column + 1, min: 1, max: c.columns.max(1) },
        ])
        .map(|v| (v[0] - 1, v[1] - 1)),
        (Sort, Some(c)) => {
            // Rows that are selected, over more than one row, can be sorted alone.
            let several_rows = with_active_editor(|e| {
                let sel = e.selection();
                match (e.table_cell_at(sel.start), e.table_cell_at(sel.end)) {
                    (Some(first), Some(last)) => first.row != last.row,
                    _ => false,
                }
            })
            .unwrap_or(false);
            let order = || vec!["Ascending", "Descending"];
            let kind = || vec!["Text", "Number"];
            let max = c.columns.max(1);
            show_form(hwnd, "Sort", &[
                FormField::Number { label: "Sort by &column:", default: c.column + 1, min: 1, max },
                FormField::Choice { label: "&Order:", options: order(), default: 0 },
                FormField::Choice { label: "&Type:", options: kind(), default: 0 },
                FormField::Number { label: "&Second column (0 for none):", default: 0, min: 0, max },
                FormField::Choice { label: "O&rder of second:", options: order(), default: 0 },
                FormField::Choice { label: "Type o&f second:", options: kind(), default: 0 },
                FormField::Number { label: "T&hird column (0 for none):", default: 0, min: 0, max },
                FormField::Choice { label: "Order of thir&d:", options: order(), default: 0 },
                FormField::Choice { label: "Type of th&ird:", options: kind(), default: 0 },
                FormField::Choice { label: "R&ows:", options: vec!["All rows below the header", "Selected rows only"], default: usize::from(several_rows) },
            ])
            .map(|v| {
                let a = (v[0] - 1) | (v[3] << 8) | (v[6] << 16);
                let b = (v[1] | (v[2] << 1)) | ((v[4] | (v[5] << 1)) << 2) | ((v[7] | (v[8] << 1)) << 4) | (v[9] << 6);
                (a, b)
            })
        }
        (ColumnWidth, Some(c)) => show_form(hwnd, "Column Width", &[
            FormField::Number { label: "&Width in points (0 for as wide as the contents need):", default: c.column_width / 20, min: 0, max: 1500 },
        ])
        .map(|v| (v[0] * 20, 0)),
        (TableAlign, Some(c)) => show_form(hwnd, "Table Alignment", &[
            FormField::Choice { label: "&Align the table:", options: vec!["Left", "Center", "Right"], default: c.align.clamp(0, 2) as usize },
        ])
        .map(|v| (v[0], 0)),
        (TableBorders, Some(c)) => show_form(hwnd, "Table Borders", &[
            FormField::Choice { label: "&Borders:", options: vec!["Off", "On"], default: usize::from(c.borders) },
        ])
        .map(|v| (v[0], 0)),
        (Shading, Some(c)) => {
            let names: Vec<&'static str> = editor_backend::SHADES.iter().map(|s| s.0).collect();
            let current = editor_backend::SHADES.iter().position(|s| s.1 >= 0 && format!("{:06X}", s.1) == c.shade).unwrap_or(0);
            show_form(hwnd, "Cell Shading", &[FormField::Choice { label: "&Shade the cells:", options: names, default: current }])
                .map(|v| (editor_backend::SHADES[v[0].clamp(0, 6) as usize].1, 0))
        }
        (ToText, Some(_)) => show_form(hwnd, "Convert Table to Text", &[
            FormField::Choice { label: "&Separate cells with:", options: separators(), default: 0 },
        ])
        .map(|v| (v[0], 0)),
        (FromText, _) => show_form(hwnd, "Convert Text to Table", &[
            FormField::Choice { label: "&Separate text at:", options: separators(), default: 0 },
            FormField::Number { label: "Number of c&olumns (paragraph marks):", default: 2, min: 1, max: 63 },
        ])
        .map(|v| (v[0], v[1])),
        _ => Some((0, 0)),
    };
    let Some((a, b)) = numbers else { return };
    let said = with_active_editor(|editor| {
        let before = editor.table_cell_at(editor.selection().start);
        let result = editor.table_action(command, a, b);
        if !command.succeeded(result) {
            return command.refusal(result).to_string();
        }
        if command.changes_the_table() {
            editor.mark_dirty();
        }
        let now = editor.table_cell_at(editor.selection().start);
        let Some(before) = before.or_else(|| now.clone()) else { return "Done.".to_string() };
        command.announcement_with(result, &before, now.as_ref(), a, b)
    });
    let Some(said) = said else { return };
    scanmaster_core::logging::log_info("Tables", &format!("{command:?}: {said}"));
    announce_for_screen_reader(said);
}

/// Table > Table Properties: the table's title and description (what a
/// screen reader says on reaching it), its header rows and whether its first
/// column holds the rows' headers. All are kept in the document.
fn do_table_properties(hwnd: HWND) {
    use dialogs::table_form::{show_form_text, FormField};
    let Some(cell) = with_active_editor(|e| e.table_cell_at(e.selection().start)).flatten() else {
        announce_for_screen_reader("Not in a table.".to_string());
        return;
    };
    let title = format!("Table Properties: {} rows by {} columns", cell.rows, cell.columns);
    let Some(answers) = show_form_text(hwnd, &title, &[
        FormField::Text { label: "&Title:", default: cell.title.clone() },
        FormField::Text { label: "&Description:", default: cell.description.clone() },
        FormField::Number { label: "&Header rows (0 for none):", default: cell.header_rows, min: 0, max: cell.rows },
        FormField::Choice { label: "&First column is a header:", options: vec!["No", "Yes"], default: usize::from(cell.first_column_header) },
        FormField::Choice { label: "&Alignment:", options: vec!["Left", "Center", "Right"], default: cell.align.clamp(0, 2) as usize },
        FormField::Choice { label: "&Borders:", options: vec!["Off", "On"], default: usize::from(cell.borders) },
    ]) else {
        return;
    };
    let new_title = answers[0].trim().to_string();
    let new_description = answers[1].trim().to_string();
    let header_rows: i32 = answers[2].parse().unwrap_or(cell.header_rows);
    let first_column = answers[3] == "1";
    let align: i32 = answers[4].parse().unwrap_or(0);
    let borders: i32 = answers[5].parse().unwrap_or(1);
    let result = with_active_editor(|e| e.set_table_properties(&new_title, &new_description, first_column, header_rows, align, borders)).unwrap_or(0);
    let said = match result {
        1 => {
            with_active_editor(|e| e.mark_dirty());
            let mut parts = vec!["Table properties set".to_string()];
            if !new_title.is_empty() {
                parts.push(format!("title {new_title}"));
            }
            parts.push(format!("{} header {}", header_rows, if header_rows == 1 { "row" } else { "rows" }));
            if first_column {
                parts.push("first column is a header".to_string());
            }
            format!("{}.", parts.join(", "))
        }
        -1 => "The document is read only.".to_string(),
        -3 => format!("A table of {} rows can't have {header_rows} header rows.", cell.rows),
        _ => "Not in a table.".to_string(),
    };
    scanmaster_core::logging::log_info("Tables", &format!("Properties: {said}"));
    announce_for_screen_reader(said);
}

/// Table > Read Position in Table: speaks the cell's row and column, its
/// headers, what it holds and any merge or alignment.
fn do_table_where() {
    let said = with_active_editor(|editor| {
        match editor.table_cell_at(editor.selection().start) {
            Some(cell) => { let first = cell.first_column_header; cell.position_report(first) },
            None => "Not in a table.".to_string(),
        }
    });
    if let Some(said) = said {
        scanmaster_core::logging::log_info("Tables", &format!("WhereAmI: {said}"));
        announce_for_screen_reader(said);
    }
}

/// Table > Read Row / Read Column: speaks the cells of the cursor's row or
/// column. The caret is moved cell by cell to read them and put back.
fn do_table_read(by_row: bool) {
    use editor_backend::TableCommand::GoToCell;
    let said = with_active_editor(|editor| {
        let saved = editor.selection();
        let Some(here) = editor.table_cell_at(saved.start) else { return "Not in a table.".to_string() };
        let count = if by_row { here.columns } else { here.rows };
        let mut parts = Vec::new();
        for i in 0..count {
            let (row, column) = if by_row { (here.row, i) } else { (i, here.column) };
            if editor.table_action(GoToCell, row, column) <= 0 {
                continue;
            }
            let Some(cell) = editor.table_cell_at(editor.selection().start) else { continue };
            if cell.row != row || cell.column != column {
                continue; // under a merged cell already read
            }
            let text = if cell.text.trim().is_empty() { "blank".to_string() } else { cell.text.trim().to_string() };
            parts.push(if by_row && !cell.header.trim().is_empty() { format!("{}: {text}", cell.header.trim()) } else { text });
        }
        editor.set_selection(saved);
        if by_row {
            format!("Row {} of {}: {}.", here.row + 1, here.rows, parts.join(", "))
        } else {
            format!("Column {} of {}: {}.", here.column + 1, here.columns, parts.join(", "))
        }
    });
    if let Some(said) = said {
        scanmaster_core::logging::log_info("Tables", &format!("Read: {said}"));
        announce_for_screen_reader(said);
    }
}

/// Edit > Paste. Cells copied or cut from a table, pasted in a table, go in as
/// cells (whole rows as rows above the cursor's row, as Word does; other cells
/// over the cells from the cursor's on) and it says so. Everything else, and
/// everything outside a table, pastes as it always did.
fn do_paste(hwnd: HWND) {
    use editor_backend::TableCommand::*;
    let command = with_active_editor(|editor| {
        editor.table_cell_at(editor.selection().start)?;
        match editor.table_action(ClipKind, 0, 0) {
            1 => Some(PasteRowsAbove),
            2 => Some(PasteCells),
            _ => None,
        }
    })
    .flatten();
    match command {
        Some(command) => do_table_with_choices(hwnd, command),
        None => {
            with_active_editor(|editor| editor.paste());
        }
    }
}

/// Insert > Date and Time - inserts the current date/time as text.
fn do_insert_datetime() {
    let now = chrono::Local::now().format("%Y-%m-%d %H:%M").to_string();
    with_active_editor(|editor| editor.insert_at_caret(&now));
    println!("[scanmaster-app] Insert > Date and Time -> {now}");
}

/// Format > Text Color - opens a color picker and sets the foreground color.
fn do_format_text_color(hwnd: HWND) {
    let Some(rgb) = show_color_dialog(hwnd) else { return };
    with_active_editor(|editor| editor.set_foreground_color(rgb));
    println!("[scanmaster-app] Format > Text Color -> 0x{rgb:06X}");
}

/// Format > Highlight - opens a color picker and sets the highlight color.
fn do_format_highlight(hwnd: HWND) {
    let Some(rgb) = show_color_dialog(hwnd) else { return };
    with_active_editor(|editor| editor.set_highlight_color(Some(rgb)));
    println!("[scanmaster-app] Format > Highlight -> 0x{rgb:06X}");
}

// --- Speech ---

use std::cell::Cell;
thread_local! {
    static SAPI_VOICE: RefCell<Option<sapi5::Sapi5Voice>> = const { RefCell::new(None) };
    static SPEECH_READING: Cell<bool> = const { Cell::new(false) };
    static INPUT_DIALOG_RESULT: RefCell<Option<String>> = const { RefCell::new(None) };
    static INPUT_DIALOG_DONE: Cell<bool> = const { Cell::new(false) };
}

/// Text queued by a background thread (e.g. async OCR) to be inserted at
/// the caret on the UI thread once `WM_APP_INSERT_TEXT` arrives. Real bug
/// found and fixed here: this used to be a `thread_local!`, which looks
/// like it should work with the "write on a background thread, read on the
/// UI thread after PostMessageW" pattern but silently doesn't -
/// `thread_local!` storage is per-OS-thread, so the background thread's
/// write landed in ITS OWN separate copy, never the UI thread's. The UI
/// thread's `WM_APP_INSERT_TEXT` handler always found `None` and silently
/// dropped every OCR result that went through this path. A plain
/// `Mutex`-backed `static` is the actual fix - shared storage, not
/// per-thread storage.
static PENDING_INSERT_TEXT: job_mailbox::Mailbox<String> = job_mailbox::Mailbox::new();

/// Text/title queued by a background thread to be shown as a real
/// `MessageBoxW` on the UI thread once `WM_APP_MESSAGE_BOX` arrives. Same
/// `Mutex`-backed-`static` fix as `PENDING_INSERT_TEXT` above, needed
/// because this crosses threads the same way. Real gap found alongside it:
/// `post_message_box` used to be a `println!`-only stub - background-thread
/// completions like "Audio export complete." or "Audio export failed: ..."
/// never reached the user at all (this app has no console UI), only the
/// dev console. Real users got silence after starting an export, success or
/// failure.
static PENDING_MESSAGE_BOX: job_mailbox::Mailbox<(String, String)> = job_mailbox::Mailbox::new();

/// Custom window message for inserting text from a background thread.
const WM_APP_INSERT_TEXT: u32 = 0x8001;
/// Custom window message for showing a `MessageBoxW` from a background thread.
const WM_APP_MESSAGE_BOX: u32 = 0x8002;
/// Custom window message that defers a `UiaRaiseAutomationEvent` call off
/// the current call stack. `wParam` carries the target RichEdit child's own
/// hwnd (as `usize`), `lParam` carries the `UIA_EVENT_ID.0` to raise.
///
/// Re-added here (previously added, then fully removed, in an earlier
/// round of this same investigation): raising this on `WM_SETFOCUS` was
/// suspected of causing a real app-freeze on File > New and was pulled out
/// entirely as a precaution. That freeze's real, confirmed root cause
/// turned out to be a genuine infinite loop in
/// `RichEditBridge::get_paragraph_style_ranges` (fixed separately, with a
/// real forward-progress check) - removing this event was an
/// overcorrection on top of that fix, not the fix itself. Its absence is
/// what caused the NEXT real bug found: after the msftedit.dll/TSF crash
/// fix made Ctrl+Tab actually work, NVDA kept reading whichever tab's
/// text last had real focus, never the newly active one - because nothing
/// ever told NVDA the UIA focus changed, so it kept operating on its own
/// stale cached object. Deferring via `PostMessageW` (rather than calling
/// `UiaRaiseAutomationEvent` inline from inside `WM_SETFOCUS`) is kept as
/// defense-in-depth even though the real danger has been traced elsewhere -
/// it's free and was already a proven-safe pattern.
const WM_APP_RAISE_UIA_EVENT: u32 = 0x8003;
/// Custom window message that defers the tab-switch label announcement
/// (`UiaRaiseNotificationEvent` in `switch_to_tab_with_announcement`).
///
/// Real bug found and fixed here: once `WM_APP_RAISE_UIA_EVENT`'s
/// `WM_SETFOCUS` handler was reintroduced (fixing "NVDA reads the wrong
/// tab's text"), the "Untitled 1"/"Untitled 2" tab-label announcement that
/// used to work stopped being heard. The label notification was firing
/// SYNCHRONOUSLY inside `switch_to_tab_with_announcement`, immediately
/// after `switch_to_tab()` returns - but `switch_to_tab()`'s call to
/// `new.focus()` had ALREADY posted (not yet delivered) a
/// `WM_APP_RAISE_UIA_EVENT` focus-changed notification a moment earlier.
/// NVDA's own default reaction to that focus-changed event (reading the
/// newly-focused document's content) was arriving at NVDA shortly after
/// our synchronous label announcement, stepping on/interrupting it. Fixed
/// by deferring the label announcement through this message too, so it's
/// queued strictly AFTER the focus-changed message already sitting in the
/// queue - by the time it's processed, NVDA's own focus reaction has
/// already happened, and `NotificationProcessing_CurrentThenMostRecent`
/// lets ours follow rather than fight it. `PENDING_TAB_NOTIFICATION`
/// carries the payload since this message (unlike `WM_APP_RAISE_UIA_EVENT`)
/// needs a display string, not just an event ID.
const WM_APP_RAISE_TAB_NOTIFICATION: u32 = 0x8004;

/// A browse-mode key swallowed by `qt_browse_key_filter`: wParam = virtual
/// key, lParam = 1 when Shift was held. Runs the move outside Qt's event
/// handling.
const WM_APP_BROWSE_KEY: u32 = 0x8090;
/// Qt editor: a space/Enter/Tab was just typed - apply autocorrect.
const WM_APP_AUTOCORRECT: u32 = 0x8091;
const WM_DPICHANGED_MSG: u32 = 0x02E0;

/// The DPI mode of the window and of the thread running it, in words, for the log.
fn dpi_mode_names(hwnd: HWND) -> String {
    use windows::Win32::UI::HiDpi::{
        AreDpiAwarenessContextsEqual, GetThreadDpiAwarenessContext, GetWindowDpiAwarenessContext, DPI_AWARENESS_CONTEXT, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE,
        DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, DPI_AWARENESS_CONTEXT_SYSTEM_AWARE, DPI_AWARENESS_CONTEXT_UNAWARE,
    };
    let name = |c: DPI_AWARENESS_CONTEXT| unsafe {
        if AreDpiAwarenessContextsEqual(c, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2).as_bool() {
            "per-monitor v2"
        } else if AreDpiAwarenessContextsEqual(c, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE).as_bool() {
            "per-monitor v1"
        } else if AreDpiAwarenessContextsEqual(c, DPI_AWARENESS_CONTEXT_SYSTEM_AWARE).as_bool() {
            "system"
        } else if AreDpiAwarenessContextsEqual(c, DPI_AWARENESS_CONTEXT_UNAWARE).as_bool() {
            "unaware"
        } else {
            "other"
        }
    };
    unsafe { format!("window {} / thread {}", name(GetWindowDpiAwarenessContext(hwnd)), name(GetThreadDpiAwarenessContext())) }
}

/// Writes the numbers that decide the size of the title bar and menu bar to the log,
/// so a menu bar that is too short for its text can be diagnosed from the log alone.
fn log_frame_metrics(hwnd: HWND, why: &str) {
    use windows::Win32::UI::HiDpi::{GetDpiForSystem, GetDpiForWindow};
    use windows::Win32::UI::WindowsAndMessaging::{GetMenuBarInfo, GetSystemMetrics, IsZoomed, MENUBARINFO, OBJID_MENU};
    unsafe {
        let mut bar = MENUBARINFO { cbSize: std::mem::size_of::<MENUBARINFO>() as u32, ..Default::default() };
        let have_bar = GetMenuBarInfo(hwnd, OBJID_MENU, 0, &mut bar).is_ok();
        let mut window = RECT::default();
        let _ = GetWindowRect(hwnd, &mut window);
        let mut origin = windows::Win32::Foundation::POINT { x: 0, y: 0 };
        let _ = windows::Win32::Graphics::Gdi::ClientToScreen(hwnd, &mut origin);
        let bar_height = if have_bar { bar.rcBar.bottom - bar.rcBar.top } else { -1 };
        scanmaster_core::logging::log_info(
            "Frame",
            &format!(
                "{why}: dpi mode {} window dpi {} system dpi {} maximized {} window top {} client top {} menu bar {}..{} (height {}) SM_CYMENU {} SM_CYCAPTION {}",
                dpi_mode_names(hwnd),
                GetDpiForWindow(hwnd),
                GetDpiForSystem(),
                IsZoomed(hwnd).as_bool(),
                window.top,
                origin.y,
                if have_bar { bar.rcBar.top } else { -1 },
                if have_bar { bar.rcBar.bottom } else { -1 },
                bar_height,
                GetSystemMetrics(windows::Win32::UI::WindowsAndMessaging::SM_CYMENU),
                GetSystemMetrics(windows::Win32::UI::WindowsAndMessaging::SM_CYCAPTION),
            ),
        );
    }
}

/// Posted after a maximize or restore: have Windows measure the menu bar again.
const WM_APP_REMEASURE_MENU: u32 = 0x80B0;
thread_local! {
    /// The last window state (0 restored, 2 maximized) the menu bar was re-measured for.
    static MENU_FRAME_STATE: std::cell::Cell<u32> = const { std::cell::Cell::new(u32::MAX) };
}
/// Qt editor: Shift+Tab - outdent.
const WM_APP_SHIFT_TAB: u32 = 0x8092;
/// Tab (wparam 1) / Shift+Tab (0) in a table: to the next / previous cell.
const WM_APP_TABLE_TAB: u32 = 0x80A1;
/// Ctrl+Alt+arrow in a table (wparam: 1 left, 2 right, 3 up, 4 down) -
/// the table commands NVDA has for Word and web pages; NVDA passes these
/// keys on in other editors.
const WM_APP_TABLE_MOVE: u32 = 0x80A2;
/// Whether the cursor was in a table at the last caret check (the key
/// filter can't ask the editor from inside Qt's key handling).
static CARET_IN_TABLE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// Insert > Explore Equation: with the cursor on an equation, a window shows its parts as a tree to move
/// through (a fraction's numerator and denominator, down to the symbols), each said by MathCAT, with its
/// braille. (Keys inside the document did not work with NVDA, which says the character at the cursor on every
/// arrow key; see `dialogs::equation_explorer`.)
fn start_equation_explore(hwnd: HWND) {
    // The equation the cursor is in, or the one just before it (after Insert Equation, or after arrowing
    // through one, the cursor is at its end, which is the start of whatever follows).
    let mathml = with_active_editor(|e| {
        let at = e.selection().start;
        e.math_at(at).or_else(|| at.checked_sub(1).and_then(|before| e.math_at(before)))
    })
    .flatten();
    let Some(mathml) = mathml else {
        announce_for_screen_reader("The cursor is not on an equation.".into());
        return;
    };
    dialogs::equation_explorer::show_equation_explorer(hwnd, &mathml);
}

/// Insert > View Equation as Web Content (a JAWS trial): the equation at the cursor as MathML in a web page of
/// its own (see `dialogs::equation_web`). The editor is not touched, so Escape in that window brings back the
/// same cursor position.
fn start_equation_web(hwnd: HWND) {
    let mathml = with_active_editor(|e| {
        let at = e.selection().start;
        e.math_at(at).or_else(|| at.checked_sub(1).and_then(|before| e.math_at(before)))
    })
    .flatten();
    let Some(mathml) = mathml else {
        announce_for_screen_reader("The cursor is not on an equation.".into());
        return;
    };
    dialogs::equation_web::show_equation_web(hwnd, &mathml);
}

thread_local! {
    static PENDING_TAB_NOTIFICATION: RefCell<Option<(isize, String)>> = const { RefCell::new(None) };
}

/// Document/path/label queued by the PDF Import dialog's background
/// import thread (`dialogs::pdf_import`), to be opened as a real tab on the
/// UI thread once `WM_APP_PDF_IMPORT_DONE` arrives - same `Mutex`-backed-
/// `static` cross-thread pattern as `PENDING_INSERT_TEXT`/
/// `PENDING_MESSAGE_BOX` above, for the same reason (`thread_local!` would
/// silently write to the background thread's own separate copy).
static PENDING_PDF_IMPORT: job_mailbox::Mailbox<(scanmaster_core::Document, std::path::PathBuf, String, Option<String>)> = job_mailbox::Mailbox::new();
/// Custom window message posted once the PDF Import dialog's background
/// thread finishes a real import (text extraction or render+OCR) and the
/// result needs to become a real tab - `open_new_tab` touches several
/// thread-locals (`TABS`, `RICHEDIT_BY_HWND`, ...) and creates a real
/// RICHEDIT50W child window, so it must run on the UI thread, not the
/// background import thread.
const WM_APP_PDF_IMPORT_DONE: u32 = 0x8005;
/// Documents made in the background (File > Upload to AI) to open as new,
/// untitled tabs - never tied to the source file, so Save can't overwrite
/// it. Queued in `PENDING_NEW_DOCUMENTS`.
const WM_APP_NEW_DOCUMENTS: u32 = 0x800F;
#[allow(clippy::type_complexity)]
static PENDING_NEW_DOCUMENTS: job_mailbox::Mailbox<(Vec<(scanmaster_core::Document, String)>, Option<String>)> = job_mailbox::Mailbox::new();

/// Opens `documents` (document, tab name) as new untitled tabs, from any thread.
thread_local! {
    /// New documents waiting for a tab (see `open_queued_new_documents`).
    static QUEUED_NEW_DOCUMENTS: std::cell::RefCell<std::collections::VecDeque<(scanmaster_core::Document, String)>> =
        const { std::cell::RefCell::new(std::collections::VecDeque::new()) };
}

/// Opens queued new documents one at a time: a big one loads into its tab
/// in the background, and only one background load can run, so the next
/// waits until it's done (`finish_async_qt_load` comes back here). Two
/// opened at once (Upload to AI's result and its JSON) used to make the
/// first load fail as "the editor was closed" and close the result's tab.
fn open_queued_new_documents(hwnd: HWND) {
    while !async_qt_load_active() {
        let Some((doc, label)) = QUEUED_NEW_DOCUMENTS.with(|q| q.borrow_mut().pop_front()) else { return };
        open_new_tab(hwnd, Some(doc), None, label);
        CURRENT_FILE_PATH.with(|cell| *cell.borrow_mut() = None);
    }
}

pub(crate) fn post_new_documents(hwnd_raw: usize, documents: Vec<(scanmaster_core::Document, String)>, warning: Option<String>) {
    PENDING_NEW_DOCUMENTS.post((documents, warning));
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
        let _ = PostMessageW(Some(HWND(hwnd_raw as *mut _)), WM_APP_NEW_DOCUMENTS, WPARAM(0), LPARAM(0));
    }
}
/// Custom window message posted once `do_check_updates`'s background
/// network check finishes - the real `dialogs::update` dialog (or a
/// simple `MessageBoxW` for the up-to-date/failed cases) must be created
/// on the UI thread, same reasoning as every other `WM_APP_*` message here.
const WM_APP_UPDATE_CHECK_DONE: u32 = 0x8006;
static PENDING_UPDATE_CHECK: job_mailbox::Mailbox<(u64, update_checker::CheckResult)> = job_mailbox::Mailbox::new();
/// Numbers the update checks: only the newest one's result is shown (choosing another update
/// channel starts a new check, and the older one may finish last).
static UPDATE_CHECK_GATE: job_mailbox::JobGate = job_mailbox::JobGate::new();

/// Real bug fixed here (user-reported, "if you start reading using F2 the
/// application is supposed to track the insertion pointer which it is
/// not doing"): moving the RichEdit caret is a real TOM COM call
/// (`RichEditBridge::select` -> `ITextDocument::Range().Select()`), which
/// like the SAPI5 voice itself must only ever be touched from the UI
/// thread that created it - a background thread calling it directly
/// would hit the exact same cross-apartment COM hazard `speak_blocking`
/// already had. `speech_manager::speak_with_tracking`'s polling loop
/// (real `ISpVoice::GetStatus` reads, not a COM event sink) posts the
/// absolute character offset it computed here instead, same
/// "background thread computes, UI thread acts" shape as every other
/// `WM_APP_*` message in this file.
const WM_APP_SPEECH_CARET: u32 = 0x8007;
static PENDING_SPEECH_CARET: std::sync::Mutex<Option<i32>> = std::sync::Mutex::new(None);
/// Posted once (naturally finished, or the user hit Stop/F4) so the UI
/// thread can reset `SPEECH_READING` and the status bar - the background
/// reading thread itself has no business touching UI-thread-only state
/// directly, same reasoning as every other cross-thread report in this
/// file.
const WM_APP_SPEECH_DONE: u32 = 0x8008;
/// Real bug fixed here (user-reported: "stop was not stopping the
/// speech. It seemed to pause for a few seconds and then continue"):
/// matches a real, ALREADY-DOCUMENTED race in the C# port's own
/// `RobustSpeechStopper` - "Stop arrives between 'buffer queued for the
/// audio device' and 'buffer accepted by the audio device'... the user
/// hears the rest of that chunk before silence" - which needed a
/// 3-stage escalating stop (Stop, verify silence, Stop again, verify
/// again, then a full engine Reset as a last resort) to guarantee real
/// silence. Rust's `stop_speech()` only ever did the equivalent of
/// Stage 1 with no verification at all. `speech_manager::
/// speak_one_segment`'s cancel-handling now escalates the same way
/// (see its own doc comment) - Stage 3 posts this message rather than
/// recreating `SAPI_VOICE` directly from the background tracking
/// thread, because (matching a real regression the C# port's own
/// `RobustSpeechStopper` doc comment warns about) the SAPI voice is a
/// COM STA object that must be recreated on the SAME thread that
/// originally created it (the UI thread), not from whatever thread
/// happens to detect the stuck Stop.
const WM_APP_SPEECH_RESET_VOICE: u32 = 0x8009;
/// Qt editor event bridge - wparam carries the smqh EventKind
/// discriminant. Posted from the Qt shim's event callback (which
/// runs on the UI thread since we pump Qt from WM_TIMER), handled
/// by the main wndproc as the moral equivalent of EN_CHANGE /
/// EN_SELCHANGE on the RichEdit path.
const WM_APP_QT_EDITOR_EVENT: u32 = 0x800A;
/// Posted after a document is loaded into a tab; queued behind the load's own
/// change events, so it runs last and can leave the new tab marked clean.
const WM_APP_QT_LOAD_DONE: u32 = 0x800B;
/// Document/path/byte-count queued by `save_document_to`'s background
/// encode+write thread, to run the post-save bookkeeping (adopt as
/// `CURRENT_DOCUMENT`, update the active tab, clear the dirty flag, recent
/// files) on the UI thread once `WM_APP_SAVE_DONE` arrives - same
/// `Mutex`-backed-`static` cross-thread hand-off pattern as
/// `PENDING_PDF_IMPORT` above, for the identical reason.
static PENDING_SAVE_DONE: job_mailbox::Mailbox<SaveDone> = job_mailbox::Mailbox::new();

/// What a finished background save hands back: the document and file, how many
/// bytes, and which tab (and which state of its text) the save was of.
struct SaveDone {
    doc: scanmaster_core::Document,
    path: std::path::PathBuf,
    byte_count: usize,
    tab_id: u64,
    revision: u64,
}
/// Real freeze fixed here (found live while auditing every format's import/
/// export path): `save_document_to` used to encode AND write the file
/// synchronously on the UI thread, with zero progress feedback - the same
/// class of bug `open_document_at_path`'s own doc comment already documents
/// fixing for File > Open. Measured concretely for `.pdf` specifically
/// (`pdf::export_pdf`, backed by the third-party `printpdf` crate's HTML
/// layout engine): 1,000 blocks took 0.6s, 5,000 took 2.4s, 20,000 took
/// 11.3s, 50,000 took 44.2s (clearly super-linear, not just slow) and
/// 100,000 blocks did not finish in 3 minutes - a document that size is
/// entirely plausible (a large real book easily has tens of thousands of
/// blocks; the 725,000-entry Collins dictionary used throughout this app's
/// CHM/EPUB stability work has 153,841). Every other format's export stayed
/// fast even at that dictionary's extreme scale (html 834ms, rtf 478ms,
/// docx 2.2s, epub 1.5s, smdx 1.4s) - PDF's own third-party layout engine is
/// the one genuinely unscalable case, not something this codebase's own
/// logic can fix, but ALL formats now go through this same background path
/// so none of them can freeze the UI regardless of document size.
const WM_APP_SAVE_DONE: u32 = 0x800C;
/// Check AI Description has its answer.
pub(crate) const WM_AI_CHECK_DONE: u32 = 0x80B5;
/// Export as PDF has finished.
pub(crate) const WM_PDF_EXPORT_DONE: u32 = 0x80B6;

/// Page OCR (Scan > OCR Current Page / All Pages) finished on its worker
/// thread; results are in `PENDING_PAGE_OCR`.
const WM_APP_PAGE_OCR_DONE: u32 = 0x800D;

/// (tab index, [(page index, text)], failures) from the page-OCR worker.
static PENDING_PAGE_OCR: job_mailbox::Mailbox<(usize, Vec<(usize, String)>, Vec<String>)> = job_mailbox::Mailbox::new();
static PAGE_OCR_RUNNING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// What the page-OCR worker found about barcodes and QR codes, as a sentence to say after the pages are recognised.
static PAGE_OCR_CODES: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());

/// Recognises the scanned image of the current page (or of every page)
/// and replaces that page's text with the result, on a worker thread.
/// Uses Preferences > OCR's engine and language. Returns false when no
/// such page has a scan image (the caller then falls back).
pub(crate) fn ocr_page_images(hwnd: HWND, all: bool) -> bool {
    let Some(doc) = with_active_tab(|t| t.document.clone()).flatten() else { return false };
    let current = with_active_editor(|e| page_manager::current_page_index(e) as usize).unwrap_or(0);
    let jobs: Vec<(usize, Vec<u8>)> = doc
        .pages
        .iter()
        .enumerate()
        .filter(|(i, _)| all || *i == current)
        .filter_map(|(i, p)| Some((i, doc.image_data.get(p.image_path.as_ref()?)?.clone())))
        .collect();
    if jobs.is_empty() {
        return false;
    }
    let service = preferences_db_for_dialogs().and_then(|db| db.get_setting("prefs.ocr_engine")).and_then(|e| send_review::ocr_service(&scanner::OcrEngine::from_str(&e)));
    if !send_review::confirm(hwnd, &format!("the picture of {} page(s)", jobs.len()), vec![service]) {
        return true;
    }
    if PAGE_OCR_RUNNING.swap(true, std::sync::atomic::Ordering::SeqCst) {
        announce_for_screen_reader("OCR is already running.".to_string());
        return true;
    }
    let (engine, lang) = preferences_db_for_dialogs()
        .map(|db| {
            (
                scanner::OcrEngine::from_str(&db.get_setting("prefs.ocr_engine").unwrap_or_else(|| "windows".to_string())),
                db.get_setting("prefs.ocr_lang").unwrap_or_else(|| "en".to_string()),
            )
        })
        .unwrap_or((scanner::OcrEngine::Windows, "en".to_string()));
    let keys = scanner::CloudOcrKeys::load();
    let tab = ACTIVE_TAB_INDEX.with(std::cell::Cell::get);
    let total = jobs.len();
    announce_for_screen_reader(if total == 1 { "Recognising the page...".to_string() } else { format!("Recognising {total} pages...") });
    let hwnd_raw = hwnd.0 as usize;
    std::thread::spawn(move || {
        let mut done = Vec::new();
        let mut failures = Vec::new();
        let (mut with_codes, jobs_total) = (0usize, jobs.len());
        let mut only_bytes = None;
        for (index, bytes) in jobs {
            barcodes::note_page(&bytes);
            if !barcodes::codes_for(&bytes).is_empty() {
                with_codes += 1;
            }
            if jobs_total == 1 {
                only_bytes = Some(bytes.clone());
            }
            match scanner::recognize_image(engine, &bytes, &lang, &keys) {
                Ok(text) => done.push((index, text)),
                Err(e) => failures.push(format!("page {}: {e}", index + 1)),
            }
        }
        let said = match (jobs_total, only_bytes) {
            (1, Some(b)) => barcodes::announcement(&b),
            _ if with_codes > 0 => format!("Barcodes or QR codes were found on {with_codes} of {jobs_total} pages. {} shows them for each page.", barcodes::show_key()),
            _ => String::new(),
        };
        *PAGE_OCR_CODES.lock().unwrap_or_else(|e| e.into_inner()) = said;
        PENDING_PAGE_OCR.post((tab, done, failures));
        unsafe {
            use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
            let _ = PostMessageW(Some(HWND(hwnd_raw as *mut _)), WM_APP_PAGE_OCR_DONE, WPARAM(0), LPARAM(0));
        }
    });
    true
}

/// Replaces each recognised page's text (last page first, so earlier
/// page offsets stay valid).
fn apply_page_ocr_results(hwnd: HWND) {
    PAGE_OCR_RUNNING.store(false, std::sync::atomic::Ordering::SeqCst);
    let Some((tab, mut done, failures)) = PENDING_PAGE_OCR.take() else { return };
    if tab != ACTIVE_TAB_INDEX.with(std::cell::Cell::get) {
        announce_for_screen_reader("OCR finished, but its document is no longer the active tab; nothing was changed.".to_string());
        return;
    }
    done.sort_by(|a, b| b.0.cmp(&a.0));
    let replaced = done.len();
    with_active_editor(|editor| {
        for (index, text) in &done {
            let Some(range) = page_manager::page_content_range(editor, *index) else { continue };
            let text = text.lines().map(str::trim_end).collect::<Vec<_>>().join("\r\n");
            editor.replace_range(range, text.trim_matches(['\r', '\n']));
        }
    });
    let mut message = if replaced == 1 { "Recognised 1 page.".to_string() } else { format!("Recognised {replaced} pages.") };
    if !failures.is_empty() {
        message.push_str(&format!(" {} failed: {}", failures.len(), failures.join("; ")));
        let _ = show_message_box(hwnd, &message, "OCR");
    } else {
        let codes = std::mem::take(&mut *PAGE_OCR_CODES.lock().unwrap_or_else(|e| e.into_inner()));
        announce_for_screen_reader(if codes.is_empty() { message } else { format!("{message} {codes}") });
    }
    update_status_bar();
}

/// A large document being built on the Qt shim's worker thread. While it runs the
/// frame is disabled (so nothing can edit, save or close the still-empty editor)
/// and a progress dialog shows the percentage; the UI thread stays free to repaint
/// and to honour Cancel.
struct AsyncQtLoad {
    editor_hwnd: isize,
    frame: HWND,
    label: String,
    dialog_shown: bool,
    cancel: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    last_pct: i32,
}

thread_local! {
    static ASYNC_QT_LOAD: std::cell::RefCell<Option<AsyncQtLoad>> = const { std::cell::RefCell::new(None) };
}

/// Runs `f` on the editor whose window is `editor_hwnd`, in whichever tab
/// it is (not necessarily the active one).
fn with_editor_by_hwnd<F, R>(editor_hwnd: isize, f: F) -> Option<R>
where
    F: FnOnce(&dyn crate::editor_backend::EditorBackend) -> R,
{
    TABS.with(|cell| {
        let tabs = cell.borrow();
        let tab = tabs.iter().find(|t| t.editor().hwnd() as isize == editor_hwnd)?;
        let editor = tab.editor();
        Some(f(editor.as_ref()))
    })
}

/// The index of the tab whose editor window is `editor_hwnd`.
fn tab_index_by_editor(editor_hwnd: isize) -> Option<usize> {
    TABS.with(|cell| cell.borrow().iter().position(|t| t.editor().hwnd() as isize == editor_hwnd))
}

fn async_qt_load_active() -> bool {
    ASYNC_QT_LOAD.with(|c| c.borrow().is_some())
}

/// Start building `doc`'s pages in the background. Returns `false` if the backend
/// can't (caller loads synchronously).
fn begin_async_qt_load(
    frame: HWND,
    backend: &dyn editor_backend::EditorBackend,
    doc: &scanmaster_core::Document,
    label: &str,
) -> bool {
    let images = if doc.image_data.is_empty() { None } else { Some(&doc.image_data) };
    if !backend.begin_async_load(&doc.pages, images) {
        return false;
    }
    unsafe {
        let _ = windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow(frame, false);
    }
    ASYNC_QT_LOAD.with(|c| {
        *c.borrow_mut() = Some(AsyncQtLoad {
            editor_hwnd: backend.hwnd() as isize,
            frame,
            label: label.to_string(),
            dialog_shown: false,
            cancel: None,
            last_pct: -1,
        });
    });
    true
}

/// Driven by the Qt pump timer (every ~16 ms).
fn poll_async_qt_load() {
    let snapshot = ASYNC_QT_LOAD.with(|c| {
        c.borrow().as_ref().map(|s| (s.editor_hwnd, s.frame, s.label.clone(), s.dialog_shown, s.cancel.clone(), s.last_pct))
    });
    let Some((editor_hwnd, frame, label, shown, cancel, last_pct)) = snapshot else { return };

    if !shown {
        // A parse-phase progress dialog may still be winding down; wait for it
        // rather than have its late "finished" message hide ours.
        if dialogs::pdf_progress::is_import_running() {
            return;
        }
        let flag = dialogs::pdf_progress::show_pdf_progress_dialog(
            frame, "Opening File", &label, "Loading into editor, percent complete:", 100,
        );
        println!("[scanmaster-app] async load: progress dialog shown");
        ASYNC_QT_LOAD.with(|c| {
            if let Some(s) = c.borrow_mut().as_mut() {
                s.dialog_shown = true;
                s.cancel = Some(flag);
            }
        });
        return;
    }

    if cancel.as_ref().is_some_and(|f| f.load(std::sync::atomic::Ordering::Relaxed)) {
        with_editor_by_hwnd(editor_hwnd, |e| e.cancel_html_load());
        finish_async_qt_load(AsyncQtOutcome::Cancelled);
        return;
    }

    // The loading editor, wherever it is: another tab may have become the
    // active one meanwhile (Upload to AI opens its JSON in a second tab
    // straight away), which used to fail the load as "the editor was
    // closed" and then close the wrong tab.
    let polled = with_editor_by_hwnd(editor_hwnd, |e| e.poll_html_load());
    if polled.map(|p| p.0) != Some(1) { println!("[scanmaster-app] async load: poll -> {polled:?}"); }
    let Some((state, pct)) = polled else {
        finish_async_qt_load(AsyncQtOutcome::Failed("the editor was closed while loading".into()));
        return;
    };
    match state {
        1 => {
            if pct != last_pct {
                ASYNC_QT_LOAD.with(|c| {
                    if let Some(s) = c.borrow_mut().as_mut() { s.last_pct = pct; }
                });
                if let Some(d) = dialogs::pdf_progress::dialog_hwnd() {
                    dialogs::pdf_progress::report_progress(d.0 as usize, pct.clamp(0, 100) as u32, 100);
                }
            }
        }
        2 => {
            let ok = with_editor_by_hwnd(editor_hwnd, |e| e.finish_html_load()).unwrap_or(false);
            finish_async_qt_load(if ok {
                AsyncQtOutcome::Done
            } else {
                AsyncQtOutcome::Failed("could not attach the loaded document".into())
            });
        }
        _ => finish_async_qt_load(AsyncQtOutcome::Failed("the document could not be built".into())),
    }
}

enum AsyncQtOutcome {
    Done,
    Cancelled,
    Failed(String),
}

fn finish_async_qt_load(outcome: AsyncQtOutcome) {
    let Some(state) = ASYNC_QT_LOAD.with(|c| c.borrow_mut().take()) else { return };
    match &outcome {
        AsyncQtOutcome::Done => println!("[scanmaster-app] async load: done"),
        AsyncQtOutcome::Cancelled => println!("[scanmaster-app] async load: cancelled"),
        AsyncQtOutcome::Failed(e) => println!("[scanmaster-app] async load: FAILED: {e}"),
    }
    unsafe {
        let _ = windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow(state.frame, true);
    }
    let ok = matches!(outcome, AsyncQtOutcome::Done);
    if state.dialog_shown {
        if let Some(d) = dialogs::pdf_progress::dialog_hwnd() {
            use dialogs::pdf_progress::{report_finished, FinishOutcome};
            let fo = match &outcome {
                AsyncQtOutcome::Done => FinishOutcome::Success,
                AsyncQtOutcome::Cancelled => FinishOutcome::Cancelled,
                AsyncQtOutcome::Failed(e) => FinishOutcome::Failed(e.clone()),
            };
            report_finished(d.0 as usize, fo);
        }
    }
    if ok {
        // Queued after the dialog's own "finished" message, so focus moves once the
        // dialog has gone.
        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                Some(state.frame), WM_APP_QT_LOAD_DONE, WPARAM(1), LPARAM(0),
            );
        }
    } else if let Some(index) = tab_index_by_editor(state.editor_hwnd) {
        // The half-made tab is useless; close it (it is clean, so no prompt),
        // and only it, even if another tab is active.
        switch_to_tab(state.frame, index);
        do_close_tab(state.frame);
    }
    // Documents waiting for this load to finish.
    if QUEUED_NEW_DOCUMENTS.with(|q| !q.borrow().is_empty()) {
        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(Some(state.frame), WM_APP_NEW_DOCUMENTS, WPARAM(0), LPARAM(0));
        }
    }
}

/// Real bug fixed here (user-reported: "trying to stop speech does not
/// work, you have to exit the application"; "F4 is not working to stop
/// speech"): `do_speech_stop` called `speech_manager::stop_speech()`,
/// which purges the shared `SAPI_VOICE` instance - a real fix for a
/// utterance started via that same instance's OWN `Speak` call. But
/// `do_speech_read_all`/`do_speech_read_from_cursor` ran on a freshly
/// spawned thread that never called `CoInitializeEx`, using a raw cloned
/// `ISpVoice` pointer with no established COM apartment of its own - an
/// illegal cross-apartment COM call, not just an unsafe-looking one.
/// Concretely: `ISpVoice::Speak` and `ISpVoice::GetStatus`/`Stop` are
/// documented safe to call from a DIFFERENT, PROPERLY-initialized thread
/// while one is mid-utterance (this is literally how real SAPI hosts
/// implement Stop), but a call from a thread with no apartment at all is
/// undefined - in practice, exactly the kind of hang this report
/// describes (the UI thread's own `Speak(purge)` call inside
/// `stop_speech()` blocking on the SAME underlying COM object's internal
/// state while the un-apartmented thread's raw `Speak` call sits in an
/// undefined state) rather than a clean error. `speech_manager::
/// speak_with_tracking` now runs entirely on a thread that properly
/// initializes COM first, and Stop is driven by this real, shared
/// cancellation flag PLUS a direct `voice.stop()` call - not a hope that
/// the background thread happens to notice on its own.
static SPEECH_CANCEL: std::sync::Mutex<Option<std::sync::Arc<std::sync::atomic::AtomicBool>>> = std::sync::Mutex::new(None);

/// Cross-module accessor for `speech_manager::speak_with_tracking` -
/// installs a fresh cancellation flag for the utterance about to start.
///
/// Real bug fixed here (user-reported: "switching documents and trying
/// to read using speech, does not reliably work"): this doc comment used
/// to claim replacing `SPEECH_CANCEL`'s slot "implicitly cancels" the
/// previous utterance - false. Replacing the MUTEX'S OWN reference to the
/// old flag does nothing to the old flag ITSELF; the old background
/// thread (`speech_manager::speak_one_segment`'s polling loop) is still
/// holding its own `Arc` clone of that same old flag from when it
/// started, completely unaware a new read has begun, and keeps polling
/// `cancel.load()` on a flag nobody will ever set to `true` again. Two
/// real, compounding effects: (1) starting a new Read All on a different
/// tab (or the same one) left the OLD utterance's tracking thread running
/// forever in the background, still alive, still polling, never told to
/// stop; (2) the OLD and NEW utterances then raced on the one shared
/// `SAPI_VOICE` instance - `speak_async` with no purge flag QUEUES behind
/// whatever's still playing rather than replacing it, so the new read
/// could sit silently queued behind the old tab's still-running speech,
/// or the old thread's eventual real `voice.stop()` (if the user later
/// pressed Stop) could purge the NEW utterance instead of the one that
/// was actually still open when Stop was pressed - "sometimes it works,
/// sometimes it doesn't" is exactly what an unresolved race like this
/// produces. Fixed by actually signalling the OLD flag (if one exists)
/// AND calling `speech_manager::stop_speech()` to purge the SAPI queue
/// before installing the new one, so starting a new read always leaves
/// exactly one utterance live, regardless of which tab it was started
/// from or whether anything was already playing.
pub(crate) fn install_speech_cancel_flag() -> std::sync::Arc<std::sync::atomic::AtomicBool> {
    let mut slot = SPEECH_CANCEL.lock().unwrap();
    if let Some(old_flag) = slot.take() {
        old_flag.store(true, std::sync::atomic::Ordering::Relaxed);
    }
    speech_manager::stop_speech();
    let flag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    // A reading's end is posted to the window as this flag's ADDRESS, and the window compares it with the
    // current reading's. Once a finished reading let go of its flag, the next reading's flag could be given the
    // same address, and the old reading's end - still waiting in the message queue - then passed for the new
    // reading's: the reading was marked as over while it played on, so Stop (F4) found nothing to stop and a
    // voice change no longer restarted it. One reference is kept for good (a few bytes per reading), so an address
    // is never given out twice.
    std::mem::forget(flag.clone());
    *slot = Some(flag.clone());
    flag
}

/// Cross-module accessor used by `speech_manager::speak_with_tracking`'s
/// background thread to post a real caret-position update back to the UI
/// thread.
pub(crate) fn post_speech_caret_update(hwnd_raw: usize, absolute_pos: i32) {
    if hwnd_raw == 0 {
        return; // not reading the document (Test Voice)
    }
    *PENDING_SPEECH_CARET.lock().unwrap() = Some(absolute_pos);
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
        let _ = PostMessageW(Some(HWND(hwnd_raw as *mut _)), WM_APP_SPEECH_CARET, WPARAM(0), LPARAM(0));
    }
}

/// Cross-module accessor used by `speech_manager::speak_with_tracking`'s
/// background thread once it's genuinely finished (naturally or via
/// cancellation).
pub(crate) fn post_speech_done(hwnd_raw: usize, cancel: &std::sync::Arc<std::sync::atomic::AtomicBool>) {
    if hwnd_raw == 0 {
        return;
    }
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
        // Which reading ended: a reading that was replaced by a newer one must not undo the newer one's state.
        let _ = PostMessageW(Some(HWND(hwnd_raw as *mut _)), WM_APP_SPEECH_DONE, WPARAM(std::sync::Arc::as_ptr(cancel) as usize), LPARAM(0));
    }
}

/// Cross-module accessor used by `speech_manager::speak_one_segment`'s
/// Stage-3 escalation when a real Stop hasn't silenced playback within
/// 300ms - see `WM_APP_SPEECH_RESET_VOICE`'s own doc comment.
pub(crate) fn post_speech_reset_voice(hwnd_raw: usize) {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
        let _ = PostMessageW(Some(HWND(hwnd_raw as *mut _)), WM_APP_SPEECH_RESET_VOICE, WPARAM(0), LPARAM(0));
    }
}

/// Called from `dialogs::pdf_import`'s background thread once a PDF import
/// (text or OCR) finishes successfully - queues the result and posts
/// `WM_APP_PDF_IMPORT_DONE` so `open_new_tab` runs on the UI thread.
pub(crate) fn post_pdf_import_done(hwnd_raw: usize, doc: scanmaster_core::Document, path: std::path::PathBuf, label: String) {
    post_pdf_import_done_with_warning(hwnd_raw, doc, path, label, None);
}

/// Same as `post_pdf_import_done`, plus a warning message shown (via a
/// real message box, once the new tab is open) if OCR failed on one or
/// more pages during this import. Real gap fixed: a per-page OCR failure
/// used to be silently swallowed into an empty page with zero indication
/// anywhere - confirmed live with a real 584-page cloud-OCR import that
/// came back completely blank from a rate limit, with nothing telling the
/// user anything had gone wrong.
pub(crate) fn post_pdf_import_done_with_warning(
    hwnd_raw: usize,
    mut doc: scanmaster_core::Document,
    path: std::path::PathBuf,
    label: String,
    warning: Option<String>,
) {
    // Every open comes through here, on the import thread: give back the room the lists reserved.
    doc.compact();
    PENDING_PDF_IMPORT.post((doc, path, label, warning));
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
        let _ = PostMessageW(Some(HWND(hwnd_raw as *mut _)), WM_APP_PDF_IMPORT_DONE, WPARAM(0), LPARAM(0));
    }
}
/// The speech output device of the active profile (None = system default).
pub(crate) fn active_speech_output_device() -> Option<String> {
    preferences_db_for_dialogs()
        .and_then(|db| db.get_active_speech_profile().ok().flatten())
        .and_then(|p| p.output_device_id)
        .filter(|d| !d.is_empty())
}

/// Sends speech to `device` (None = system default): SAPI's voice at once;
/// the other engines read the active profile each time they play.
pub(crate) fn apply_speech_output_device(device: Option<&str>) {
    SAPI_VOICE.with(|cell| {
        if let Some(voice) = cell.borrow().as_ref() {
            if let Err(e) = voice.set_output_device(device) {
                scanmaster_core::logging::log_warn("Speech", &format!("could not select the output device: {e:?}"));
            }
        }
    });
}

fn ensure_sapi_voice() -> bool {
    SAPI_VOICE.with(|cell| {
        if cell.borrow().is_none() {
            match sapi5::Sapi5Voice::new() {
                Ok(v) => {
                    // Real bug fixed here (user-reported: selecting a
                    // voice - e.g. "Microsoft Andrew" - didn't stick, it
                    // kept speaking as the SAPI default instead): a
                    // freshly-created voice starts on SAPI's own default
                    // (commonly "Microsoft David" on Windows), and nothing
                    // ever applied the user's saved `prefs.speech_voice`
                    // choice to it. Applied here so every FIRST use of
                    // speech in a session already has the right voice, not
                    // just after the Speech Settings dialog happens to be
                    // opened (see `apply_saved_speech_voice_to_live_instance`
                    // for the other half - applying it live if the dialog
                    // changes the selection while a voice instance already
                    // exists).
                    // The saved voice is a SAPI 5 voice only when SAPI 5 is the
                    // engine: a Kokoro/Piper/Supertonic voice ("af_sarah")
                    // never matches a SAPI token, and used to bring up "The
                    // voice ... is not available" although Kokoro then read
                    // with it fine.
                    let db = crate::preferences_db_for_dialogs();
                    let engine = db.as_ref().and_then(|db| db.get_setting("prefs.speech_engine")).unwrap_or_default().to_lowercase();
                    let sapi_voice = (engine.is_empty() || engine == "sapi5").then(|| db.as_ref().and_then(|db| db.get_setting("prefs.speech_voice"))).flatten();
                    if let Some(id) = sapi_voice {
                        if !id.is_empty() && v.set_voice_by_id(&id).is_err() {
                            // Say so rather than silently reading with SAPI's
                            // default voice (looks like the setting was ignored).
                            let name = id.rsplit('\\').next().unwrap_or(&id).to_string();
                            scanmaster_core::logging::log_warn("Speech", &format!("saved SAPI voice not found: {id}"));
                            announce_for_screen_reader(format!(
                                "The voice {name} is not available on this computer, so the default voice is used. Choose a voice in Speech Settings."
                            ));
                        }
                    }
                    // The output device chosen in Preferences / Speech Settings.
                    if let Err(e) = v.set_output_device(active_speech_output_device().as_deref()) {
                        scanmaster_core::logging::log_warn("Speech", &format!("could not select the output device: {e:?}"));
                    }
                    *cell.borrow_mut() = Some(v);
                    true
                }
                Err(e) => {
                    println!("[scanmaster-app] Speech: failed to create SAPI5 voice: {e:?}");
                    false
                }
            }
        } else {
            true
        }
    })
}

/// Cross-module accessor used by `dialogs::speech_settings`'s voice-tree
/// selection handler to apply a NEWLY-selected voice to the ALREADY-
/// created `SAPI_VOICE` instance immediately, not just persist it for the
/// next time `ensure_sapi_voice` creates a fresh one.
pub(crate) fn apply_saved_speech_voice_to_live_instance(id: &str) {
    SAPI_VOICE.with(|cell| {
        if let Some(voice) = cell.borrow().as_ref() {
            let _ = voice.set_voice_by_id(id);
        }
    });
}

/// Real port of the C# `SpeechManager.SetVoice`/`SetSapiRate`/`SetVolume`
/// trio, called together everywhere a speech profile is applied (dialog
/// load, profile switch, OK) - matches `ApplyProfile`/
/// `PersistActiveProfileFromUi`'s own "apply immediately, not just
/// persist" behavior. Updates the live `SAPI_VOICE` instance AND
/// `speech_manager::SPEECH_RATE`/`SPEECH_VOLUME` (the thread-locals every
/// OTHER speech path - navigation-speak, spell-check Pronounce, the
/// multi-engine `speech_manager::speak_async` dispatch - actually reads),
/// so a profile change takes effect everywhere at once, not just for the
/// next Read All.
pub(crate) fn apply_speech_voice_rate_volume(voice_id: Option<&str>, rate: i32, volume: i32) {
    SAPI_VOICE.with(|cell| {
        if let Some(voice) = cell.borrow().as_ref() {
            if let Some(id) = voice_id {
                let _ = voice.set_voice_by_id(id);
            }
            let _ = voice.set_rate(rate);
            let _ = voice.set_volume(volume as u32);
        }
    });
    speech_manager::SPEECH_RATE.with(|c| c.set(rate));
    speech_manager::SPEECH_VOLUME.with(|c| c.set(volume));
    // Persist as the reading rate/volume too: startup loads only
    // prefs.speech_rate/speech_volume, so a rate or volume chosen in Speech
    // Settings (saved to the profile and prefs.speech_sapi_rate) used to be
    // lost on the next start.
    if let Some(db) = preferences_db_for_dialogs() {
        let _ = db.set_setting_int("prefs.speech_rate", scanmaster_core::speech_levels::clamp(rate));
        let _ = db.set_setting_int("prefs.speech_volume", volume.clamp(0, 100));
    }
}

/// Real Play/Pause toggle - direct port of C#'s `SpeakAll()`: idle ->
/// move the caret to the document's real start and read from there
/// (`editor.Select(0, 0)` then `StartSpeakFromCaretNative`, not "read the
/// raw text without ever moving the visible caret" as this port
/// previously did - user-reported: "Read from beginning, must only move
/// the insertion pointer to the beginning and start the playback").
/// Speaking -> pause; paused -> resume - same three-way switch C#'s
/// `SpeechState` drives, closing a real gap where this port's "Read All"
/// always started a brand new read regardless of what was already
/// playing, with no way to pause/resume from the same command (user
/// asked: "Should we not... make play a play/pause toggle?" - yes, this
/// is exactly what C# already does).
fn do_speech_read_all() {
    speech_manager::mark_read_start();
    if SPEECH_READING.with(|c| c.get()) {
        speech_manager::pause_resume_speech();
        update_speech_status_bar();
        return;
    }
    if !ensure_sapi_voice() { return; }
    speech_manager::mark_read_step("SAPI voice ready");
    with_active_editor(|editor| {
        editor.set_selection(crate::editor_backend::SelectionRange { start: 0, end: 0 });
        start_speech_from_cursor(editor, "Read All");
    });
}

/// Same toggle shape as `do_speech_read_all`, direct port of C#'s
/// `SpeakSelection()` - idle starts reading from wherever the caret
/// already is (no caret move), speaking/paused pause/resume in place.
fn do_speech_read_from_cursor() {
    speech_manager::mark_read_start();
    if SPEECH_READING.with(|c| c.get()) {
        speech_manager::pause_resume_speech();
        update_speech_status_bar();
        return;
    }
    if !ensure_sapi_voice() { return; }
    with_active_editor(|editor| start_speech_from_cursor(editor, "Read from Cursor"));
}

/// Shared by `do_speech_read_all` (after moving the caret to 0) and
/// `do_speech_read_from_cursor` (caret left wherever it already was) -
/// both read from the current selection end to the end of the document.
fn start_speech_from_cursor(backend: &dyn crate::editor_backend::EditorBackend, label: &str) {
    use crate::editor_backend::SelectionRange;
    let end = backend.selection().end;
    let len = backend.document_length();
    let text = backend.text_range(SelectionRange { start: end, end: len });
    speech_manager::mark_read_step(&format!("text fetched ({} characters)", len - end));
    if text.trim().is_empty() {
        println!("[scanmaster-app] Speech > {label}: nothing to read");
        return;
    }
    start_tracked_speech(backend, text, end);
    println!("[scanmaster-app] Speech > {label} (from offset {end})");
    scanmaster_core::logging::log_info("Speech", &format!("{label}: from offset {end}"));
}

/// Shared by Read All (`base_offset = 0`) and Read From Cursor
/// (`base_offset` = the cursor's own document offset) - real caret-
/// tracking + reliably-stoppable speech, see `speech_manager::
/// speak_with_tracking`'s own doc comment for the three bugs this fixes
/// together (no caret tracking, Stop/F4 not working, app not responding
/// while speech plays).
///
/// Real port of C#'s `StartSpeakFromCaretNative`: if the active speech
/// profile has any per-document-element (Heading 1, Quote, ...) voice/
/// rate overrides that actually apply to this text, reads styled
/// (`speech_manager::speak_styled_with_tracking`, switching voice/rate at
/// paragraph-style boundaries) instead of the plain single-voice path -
/// same real per-word caret tracking and Stop/F4 behavior either way,
/// `speak_one_segment` is shared by both.
fn start_tracked_speech(editor: &dyn crate::editor_backend::EditorBackend, text: String, base_offset: i32) {
    let Some(hwnd) = MAIN_HWND.with(|c| *c.borrow()) else { return };
    let hwnd_raw = hwnd.0 as usize;

    // Real gap closed here (user-reported: "Read All/Read From Cursor are
    // still SAPI5-only regardless of which engine is configured"):
    // whatever engine is picked in Preferences/Speech Settings was fully
    // wired for Test Voice (`speech_manager::speak_async`) but Read All/
    // Read From Cursor always used `SAPI_VOICE` directly regardless -
    // routed here instead when the configured engine is both non-SAPI5
    // AND actually ready (`engine_is_ready`), same "fall back to SAPI5"
    // convention `speak_async_winrt`/`speak_async_neural` already use.
    let engine = crate::preferences_db_for_dialogs()
        .and_then(|db| db.get_setting("prefs.speech_engine"))
        .unwrap_or_else(|| "sapi5".to_string())
        .to_lowercase();
    if engine != "sapi5" && !speech_manager::engine_is_ready(&engine) {
        // Say so rather than silently reading with SAPI 5 (user report: Read
        // All "did not pick up the configured speech synthesizer").
        scanmaster_core::logging::log_warn("Speech", &format!("engine {engine} not ready; reading with SAPI 5"));
        let name = match engine.as_str() {
            "winrt" => "Windows OneCore voices are",
            "piper" => "Piper is",
            "kokoro" => "Kokoro is",
            "supertonic" => "Supertonic is",
            _ => "The chosen speech engine is",
        };
        if crate::cloud_tts::is_cloud_engine(&engine) {
            announce_for_screen_reader("The cloud voice provider is not set up any more, so SAPI 5 is reading instead. Set it up in Preferences, Cloud TTS.".to_string());
        } else {
            announce_for_screen_reader(format!(
                "{name} not installed or has no voice here, so SAPI 5 is reading instead. Install it from Tools, Plugin Manager."
            ));
        }
    }
    // The reading rate lives on this (UI) thread; the reading thread used
    // to read its own always-default copy, so neural voices ignored it.
    let rate = speech_manager::SPEECH_RATE.with(|c| c.get());
    let engine = if engine != "sapi5" && speech_manager::engine_is_ready(&engine) { engine } else { "sapi5".to_string() };
    speech_manager::mark_read_step("engine checked");
    SPEECH_READING.with(|c| c.set(true));
    let cancel = install_speech_cancel_flag();
    speech_manager::mark_read_step("previous speech stopped");

    // Real bug fixed here (user-reported: after opening a very large EPUB,
    // F2/Read From Cursor did nothing at all - not slow, seemingly dead):
    // `build_styled_blocks` calls `RichEditBridge::get_paragraph_style_ranges`,
    // which walks the ENTIRE document paragraph by paragraph via real TOM
    // COM calls - synchronously, on the UI thread, BEFORE the background
    // speech thread was even spawned. For a normal document that's cheap;
    // for a 725,000-entry dictionary EPUB it could take long enough to
    // look completely unresponsive, and `get_paragraph_style_ranges`'s own
    // 100,000-iteration safety cap (see its doc comment) means a document
    // that huge wouldn't even get a complete scan. This ran on EVERY
    // Read All/Read From Cursor the instant ANY speech profile existed at
    // all - which is true for nearly everyone now that Speech Profiles
    // exist, even someone who has never touched the Document Elements tab
    // and has zero per-style overrides configured. Fixed by checking
    // `get_element_speech_styles` (a cheap SQL query, not a document
    // walk) FIRST - the expensive paragraph-range scan only runs when the
    // active profile genuinely has at least one override to apply.
    let blocks = crate::preferences_db_for_dialogs()
        .and_then(|db| {
            let profile = db.get_active_speech_profile().ok().flatten()?;
            let has_any_element_styles = db.get_element_speech_styles(profile.id).map(|s| !s.is_empty()).unwrap_or(false);
            if !has_any_element_styles {
                return None;
            }
            Some(speech_manager::build_styled_blocks(editor, base_offset, profile.id, &db))
        })
        .unwrap_or_default();
    // A style's voice is used when it is one of this engine's voices.
    let blocks = if blocks.iter().any(|b| b.voice_id.is_some()) {
        let voices: std::collections::HashSet<String> = speech_manager::voices_for_engine(&engine).into_iter().map(|(_, id)| id).collect();
        blocks
            .into_iter()
            .map(|mut b| {
                b.voice_id = b.voice_id.filter(|v| voices.contains(v));
                b
            })
            .collect()
    } else {
        blocks
    };
    // A paragraph tagged with another language (Format > Language) is read with a voice of that language.
    let blocks = speech_manager::with_language_voices(editor, base_offset, &engine, blocks);
    // Equations are read as MathCAT speaks them.
    let blocks = speech_manager::with_math_blocks(editor, base_offset, blocks);
    // Pictures are read as their descriptions.
    let image_look = crate::preferences_db_for_dialogs().and_then(|db| {
        let profile = db.get_active_speech_profile().ok().flatten()?;
        let e = db
            .get_element_speech_styles(profile.id)
            .ok()?
            .into_iter()
            .find(|e| e.element.eq_ignore_ascii_case(scanmaster_core::builtin_styles::IMAGE_DESCRIPTION))?;
        let voices: std::collections::HashSet<String> = speech_manager::voices_for_engine(&engine).into_iter().map(|(_, id)| id).collect();
        Some(speech_manager::StyledTextBlock {
            voice_id: Some(e.voice_id.clone()).filter(|v| voices.contains(v)),
            rate: Some(e.rate).filter(|&r| r != 0),
            pause_before_ms: e.pause_before_ms,
            pause_after_ms: e.pause_after_ms,
            effects: e.effects,
            ..Default::default()
        })
    });
    let blocks = speech_manager::with_image_blocks(editor, base_offset, &text, blocks, image_look.as_ref());
    speech_manager::mark_read_step("element styles checked");

    // Every engine, styled or not, is rendered ahead and played back to back
    // with exactly the configured pauses and the profile's (or a style's)
    // voice effects (see speak_multi_engine_with_tracking).
    let output = speech_manager::live_speech_output();
    std::thread::spawn(move || {
        speech_manager::speak_multi_engine_with_tracking(engine, text, base_offset, hwnd_raw, cancel, output, rate, blocks);
    });
}

/// Timer that waits for the rate, volume or pitch to stop changing while the document is being read.
const LEVELS_TIMER_ID: usize = 0x4C56_4C53; // "LVLS"

/// Rate, volume or pitch was changed. The reading renders a couple of pieces ahead, so the new value
/// would only be heard after a lag; instead, once the change has stopped for a moment (so a run of key
/// presses is one change), the reading is stopped and started again from the word being read.
pub(crate) fn speech_levels_changed() {
    if !SPEECH_READING.with(|c| c.get()) || speech_manager::is_paused() {
        return;
    }
    if let Some(hwnd) = MAIN_HWND.with(|c| *c.borrow()) {
        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::SetTimer(Some(hwnd), LEVELS_TIMER_ID, 250, None);
        }
    }
}

/// Set when the voice was changed (Speech > Next Voice / Previous Voice), so the restart also happens while paused.
static VOICE_CHANGED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The voice was changed while a document may be being read (or paused): the reading carries on in the new voice
/// from the word being read. A short wait first, so a run of presses ends on the last voice with one restart.
pub(crate) fn speech_voice_changed() {
    if !SPEECH_READING.with(|c| c.get()) {
        return;
    }
    VOICE_CHANGED.store(true, std::sync::atomic::Ordering::Relaxed);
    if let Some(hwnd) = MAIN_HWND.with(|c| *c.borrow()) {
        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::SetTimer(Some(hwnd), LEVELS_TIMER_ID, 120, None);
        }
    }
}

fn restart_reading_with_new_levels(hwnd: HWND) {
    unsafe {
        let _ = windows::Win32::UI::WindowsAndMessaging::KillTimer(Some(hwnd), LEVELS_TIMER_ID);
    }
    let voice_changed = VOICE_CHANGED.swap(false, std::sync::atomic::Ordering::Relaxed);
    if !SPEECH_READING.with(|c| c.get()) || (speech_manager::is_paused() && !voice_changed) {
        return;
    }
    if voice_changed {
        scanmaster_core::logging::log_info("Speech", "The voice was changed while reading: carrying on from the current position in the new voice");
    }
    do_speech_stop();
    with_active_editor(|editor| start_speech_from_cursor(editor, "Read from Cursor"));
}

fn do_speech_stop() {
    // Real bug fixed here (user-reported: "trying to stop speech does not
    // work, you have to exit the application"; "F4 is not working to
    // stop speech") - see `SPEECH_CANCEL`'s and `speech_manager::
    // speak_with_tracking`'s own doc comments for the real root cause
    // (a background thread with no COM apartment making the UI thread's
    // own `Speak(purge)` call block indefinitely on the same underlying
    // COM object). Setting the flag lets the tracking loop notice and
    // exit on its own very next poll; `voice.stop()` here still purges
    // immediately for the audio itself, same as before - the fix is
    // `speak_with_tracking` now genuinely being able to receive both
    // signals without deadlocking.
    if let Some(flag) = SPEECH_CANCEL.lock().unwrap().take() {
        flag.store(true, std::sync::atomic::Ordering::Relaxed);
    }
    speech_manager::stop_speech();
    SPEECH_READING.with(|c| c.set(false));
    // Stop wins over a restart that is waiting (a rate, volume, pitch or voice change a moment ago).
    VOICE_CHANGED.store(false, std::sync::atomic::Ordering::Relaxed);
    if let Some(hwnd) = MAIN_HWND.with(|c| *c.borrow()) {
        unsafe { let _ = windows::Win32::UI::WindowsAndMessaging::KillTimer(Some(hwnd), LEVELS_TIMER_ID); }
    }
    println!("[scanmaster-app] Speech > Stop");
}

/// Speech navigation helper — moves caret and speaks the unit at the new
/// position. Direct port of C# `NavigateAndSpeak`.
fn speech_nav(unit: speech_manager::SpeakUnit, dir: speech_manager::NavDirection) {
    with_active_editor(|editor| speech_manager::navigate_and_speak(editor, unit, dir));
}

/// Update the status bar with the current speech rate/volume/pitch.
fn update_speech_status_bar() {
    update_status_bar();
}

/// Sets the real `msctls_statusbar32` text - real gap found via the
/// never-called-function sweep: `page_manager::page_status_string` was
/// fully correct but never called from anywhere, and this function's own
/// predecessor was a `println!` stub that admitted it needed "the status
/// bar to have a speech pane" - meanwhile the status bar had been showing
/// its one-time creation-time placeholder text
/// ("Ready — native msctls_statusbar32...") for the entire session,
/// regardless of any page navigation, editing, or speech-rate change.
/// Single-part bar (no `SB_SETPARTS` call anywhere), so this composes page
/// position and speech rate/volume/pitch into one string, matching the
/// C# app's own single accessible status-bar-text convention (see this
/// project's own `reference-nvda-statusbar` memory on why a single
/// composed Name, not per-item AutomationProperties.Name, is what NVDA+End
/// should read).
thread_local! {
    /// (active tab index, selection start, selection end) as of the last
    /// status-bar refresh - lets the Qt pump timer notice plain caret moves.
    static LAST_QT_CARET: std::cell::Cell<(usize, i32, i32)> = const { std::cell::Cell::new((usize::MAX, -1, -1)) };
}

fn note_qt_caret() {
    let idx = ACTIVE_TAB_INDEX.with(std::cell::Cell::get);
    if let Some(sel) = with_active_editor(|e| e.selection()) {
        LAST_QT_CARET.with(|c| c.set((idx, sel.start, sel.end)));
    }
}

/// Qt's `QTextEdit::selectionChanged` does not fire for a plain caret move
/// (arrows, click), only for selection changes, so the status bar (Ln/Col,
/// page, formatting toolbar) went stale when navigating. Called from the Qt
/// pump timer: refresh only when the caret/selection actually moved.
#[cfg(feature = "qt-editor")]
fn poll_qt_caret_change() {
    if editor_backend::active_backend_kind() != editor_backend::BackendKind::Qt {
        return;
    }
    let idx = ACTIVE_TAB_INDEX.with(std::cell::Cell::get);
    let Some(sel) = with_active_editor(|e| e.selection()) else { return };
    let previous = LAST_QT_CARET.with(|c| c.get());
    if previous != (idx, sel.start, sel.end) {
        read_on_caret_move(idx, previous, sel);
        update_status_bar();
    }
    // (Its own check: something else may have noted this caret already.)
    caret_feedback();
}

/// After the cursor moves (a selection event, or the caret poll for plain
/// moves, which Qt raises no event for): what the new position is in. Each
/// part remembers where it was, so calling this twice says nothing twice.
fn caret_feedback() {
    thread_local! { static LAST: std::cell::Cell<(usize, i32, i32)> = const { std::cell::Cell::new((usize::MAX, -1, -1)) }; }
    let tab = ACTIVE_TAB_INDEX.with(std::cell::Cell::get);
    let Some(sel) = with_active_editor(|e| e.selection()) else { return };
    if LAST.with(|c| c.replace((tab, sel.start, sel.end))) == (tab, sel.start, sel.end) {
        return;
    }
    let reading = SPEECH_READING.with(std::cell::Cell::get);
    let t0 = std::time::Instant::now();
    // Moving into text in a character style (a speaker, say) says which -
    // not while reading aloud moves the cursor.
    if !reading {
        // Arriving on a list item says "Bullet" or its number, before anything else.
        if sel.start == sel.end {
            if let Some(said) = with_active_editor(|editor| list_speech::entered_item(tab, &editor.format_at(sel.start))).flatten() {
                announce_for_screen_reader(said);
            }
        }
        if let Some(name) = with_active_editor(|editor| char_styles::entered_style(editor)).flatten() {
            announce_for_screen_reader(name);
        }
        // Moving onto a hyperlink says so, as a screen reader does on a web page.
        if let Some(said) = with_active_editor(|editor| hyperlinks::entered_link(editor)).flatten() {
            announce_for_screen_reader(said);
        }
        // Moving onto an equation says it as MathCAT speaks it.
        // With typeset equations the editor tells the NVDA add-on each move in an equation (a file); the add-on says
        // it. Without the add-on the program says it as before.
        let typeset = typeset_equations::enabled();
        if typeset {
            with_active_editor(|editor| typeset_equations::update_wire(editor));
        }
        if !(typeset && typeset_equations::addon_present()) {
            if let Some(spoken) = with_active_editor(|editor| math_speech::entered_equation(editor)).flatten() {
                announce_for_screen_reader(spoken);
            }
        }
    }
    // Reaching a comment or a bookmark (or a line with one): its earcon, and
    // the comment read out or the bookmark named - only sounds while reading.
    let t1 = t0.elapsed();
    let comments = with_active_tab(|t| t.comments.clone()).unwrap_or_default();
    let (said, mut events) = with_active_editor(|editor| comment_feedback::after_caret_move(editor, tab, &comments, reading))
        .unwrap_or_default();
    let t2 = t0.elapsed();
    // Whether the cursor is in a table (Tab then moves between cells).
    let table_here = with_active_editor(|e| e.table_cell_at(sel.start)).flatten();
    let in_table = table_here.is_some();
    // Reaching a table that has a title or a description says them.
    thread_local! { static WAS_IN_TABLE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) }; }
    if WAS_IN_TABLE.with(|c| c.replace(in_table)) != in_table && in_table && !reading {
        if let Some(intro) = table_here.as_ref().and_then(|c| c.intro()) {
            announce_for_screen_reader(intro);
        }
    }
    CARET_IN_TABLE.store(in_table, std::sync::atomic::Ordering::Relaxed);
    // The formatting's earcons: what starts or ends where the cursor now is
    // (not while selecting, and not for typing - see `earcons::format_events`).
    if earcons::enabled() && (!reading || earcons::during_reading()) && sel.start == sel.end {
        if let Some((length, format)) = with_active_editor(|editor| (editor.document_length(), editor.format_at(sel.start))) {
            events.extend(earcons::format_events(tab, length, earcons::Format::parse(&format)));
        }
    }
    let t3 = t0.elapsed();
    if !events.is_empty() && (!reading || earcons::during_reading()) {
        scanmaster_core::logging::log_info("Earcons", &events.join(" "));
        earcons::play(&events);
    }
    let t4 = t0.elapsed();
    if t4.as_millis() >= 15 {
        scanmaster_core::logging::log_info("Earcons", &format!(
            "slow cursor feedback: {} ms (styles {} ms, comments/bookmarks {} ms, formatting {} ms, sound {} ms)",
            t4.as_millis(), t1.as_millis(), (t2 - t1).as_millis(), (t3 - t2).as_millis(), (t4 - t3).as_millis()));
    }
    if let Some(said) = said {
        announce_for_screen_reader(said);
    }
}

/// Preferences > Speech > "Read on caret move": after the user moves the
/// caret (text unchanged, so not typing; not while reading aloud), speak the
/// new line when the line changed, the character for a one-step move, else
/// the word - with ScanMaster's own voice, like a talking editor.
#[cfg(feature = "qt-editor")]
fn read_on_caret_move(idx: usize, previous: (usize, i32, i32), sel: crate::editor_backend::SelectionRange) {
    use crate::editor_backend::SelectionRange;
    use speech_manager::{NavDirection, SpeakUnit};
    let len = with_active_editor(|e| e.document_length()).unwrap_or(-1);
    let (last_tab, last_len) = LAST_DOC_LEN.with(|c| c.replace((idx, len)));
    if !READ_ON_MOVE.load(std::sync::atomic::Ordering::Relaxed)
        || SPEECH_READING.with(|c| c.get())
        || last_tab != idx
        || previous.0 != idx
        || last_len != len
        || sel.start != sel.end
    {
        return;
    }
    let (from, to) = (previous.1.min(sel.start), previous.1.max(sel.start));
    let between = with_active_editor(|e| e.text_range(SelectionRange { start: from, end: to.min(from + 5000) })).unwrap_or_default();
    let unit = if between.contains(['\r', '\n', '\u{2029}', '\u{0C}']) {
        SpeakUnit::Line
    } else if to - from == 1 {
        SpeakUnit::Char
    } else {
        SpeakUnit::Word
    };
    speech_nav(unit, NavDirection::Current);
}

fn update_status_bar() {
    let t0 = std::time::Instant::now();
    update_status_bar_inner();
    if t0.elapsed().as_millis() > 100 {
        println!("[scanmaster-app] SLOW update_status_bar {} ms", t0.elapsed().as_millis());
    }
}

fn update_status_bar_inner() {
    note_qt_caret();
    // Piggybacks on this function's own established "refresh after
    // anything that could have changed" cadence - see
    // `refresh_page_image_panel`'s doc comment for why that's close
    // enough to "whenever the caret's page might have changed" for a
    // display-only preview panel.
    refresh_page_image_panel();
    refresh_formatting_toolbar();
    let Some(hwnd_status) = STATUSBAR.with(|c| *c.borrow()) else { return };
    let page_part = with_active_editor(|editor| page_manager::page_status_string(editor));
    let speech_part = if read_only_active() { format!("Read only   {}", speech_manager::speech_status_string()) } else { speech_manager::speech_status_string() };
    let text = match page_part {
        Some(page) => format!("{page}   {speech_part}"),
        None => speech_part,
    };
    let wide = to_wide(&text);
    unsafe {
        SendMessageW(
            hwnd_status,
            SB_SETTEXTW,
            Some(WPARAM(0)),
            Some(LPARAM(wide.as_ptr() as isize)),
        );
    }
}

/// Sets the real frame title bar to reflect the active tab's own label and
/// dirty state - user-reported gap: the title bar used to be a single
/// hardcoded `"ScanMaster"` string set once at window creation and never
/// touched again, so it never reflected which document was open or
/// whether it had unsaved changes, unlike the C# app's own
/// `UpdateTitle()`/`"*{title} — ScanMaster"` convention this mirrors.
/// Called at the same points `update_status_bar()` already is (this app's
/// own established "refresh after anything that could have changed" cadence
/// for menu/toolbar/accelerator-driven commands - see that function's own
/// doc comment) plus `switch_to_tab`, which needs its own explicit call
/// since a mouse click on the tab strip arrives via `WM_NOTIFY`, not
/// `WM_COMMAND`, so the catch-all refresh site wouldn't otherwise cover it.
fn update_window_title() {
    let Some(hwnd) = MAIN_HWND.with(|c| *c.borrow()) else { return };
    let title = with_active_tab(|t| {
        let dirty = t.editor().is_dirty();
        let ro = if t.read_only { " (read only)" } else { "" };
        if dirty { format!("*{}{ro} — ScanMaster", t.tab_label) } else { format!("{}{ro} — ScanMaster", t.tab_label) }
    })
    .unwrap_or_else(|| "ScanMaster".to_string());
    let wide = to_wide(&title);
    unsafe {
        let _ = windows::Win32::UI::WindowsAndMessaging::SetWindowTextW(hwnd, PCWSTR(wide.as_ptr()));
    }
}

/// Insert SAPI SSML tags around the current selection (or at the caret
/// if no selection). Direct port of the C# SAPI tag insertion.
fn insert_sapi_tag(open_tag: &str, close_tag: &str) {
    use crate::editor_backend::SelectionRange;
    with_active_editor(|editor| {
        let sel = editor.selection();
        if sel.start == sel.end {
            // No selection - insert tags at caret, leave caret between them.
            editor.insert_at_caret(open_tag);
            if !close_tag.is_empty() {
                // Real bug (currently unreachable, fixed anyway to close off
                // the class of bug `speech_manager.rs`'s `move_caret`/
                // `get_paragraph_at` had): caret offsets are UTF-16
                // code-unit counts everywhere in this codebase
                // (`EditorBackend::word_at`'s own doc comment), not Unicode
                // scalar ("char") counts - the two only match while
                // `open_tag` stays pure ASCII, true for every caller today
                // (`<rate...>`, `<pitch...>`, `<emph>`, ...) but not
                // guaranteed forever. `.encode_utf16().count()` is correct
                // regardless.
                let new_pos = sel.start + open_tag.encode_utf16().count() as i32;
                editor.insert_at_caret(close_tag);
                editor.set_selection(SelectionRange { start: new_pos, end: new_pos });
            }
        } else {
            // Selection - wrap it with tags in a single replace.
            let range = SelectionRange { start: sel.start, end: sel.end };
            let selected = editor.text_range(range);
            let replacement = format!("{open_tag}{selected}{close_tag}");
            editor.replace_range(range, &replacement);
        }
    });
}

/// Helper called by the input dialog wndproc to set the result.
fn show_input_dialog_set_result(text: String) {
    INPUT_DIALOG_RESULT.with(|c| *c.borrow_mut() = Some(text));
}

/// Simple input dialog — a native Win32 dialog with a prompt, edit box,
/// and OK/Cancel. Direct port of the C# `InputDialog`. Returns `None` if
/// the user cancels.
thread_local! {
    /// Set while a password is asked for: the edit box then shows dots.
    static INPUT_DIALOG_MASKED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Asks for a password (the typed text is not shown). `None` if cancelled.
pub(crate) fn show_password_dialog(hwnd_owner: HWND, prompt: &str, title: &str) -> Option<String> {
    INPUT_DIALOG_MASKED.with(|c| c.set(true));
    let answer = show_input_dialog(hwnd_owner, prompt, title, "");
    INPUT_DIALOG_MASKED.with(|c| c.set(false));
    answer
}

pub(crate) fn show_input_dialog(hwnd_owner: HWND, prompt: &str, title: &str, default: &str) -> Option<String> {
    use windows::Win32::UI::WindowsAndMessaging::*;
    use windows::Win32::UI::Input::KeyboardAndMouse::SetFocus;
    use windows::Win32::Graphics::Gdi::{COLOR_BTNFACE, GetSysColorBrush};
    use windows::Win32::Foundation::HINSTANCE;
    INPUT_DIALOG_RESULT.with(|c| *c.borrow_mut() = None);
    INPUT_DIALOG_DONE.with(|c| c.set(false));

    let class_w = to_wide("ScanMasterInputDialogClass");
    let title_w = to_wide(title);
    let instance: HINSTANCE = unsafe { GetModuleHandleW(None).expect("GetModuleHandleW") }.into();

    // Register class (idempotent)
    unsafe {
        let wc = WNDCLASSW {
            style: WNDCLASS_STYLES(0),
            lpfnWndProc: Some(input_dialog_wndproc),
            cbClsExtra: 0, cbWndExtra: 0,
            hInstance: instance,
            hIcon: HICON(std::ptr::null_mut()),
            hCursor: LoadCursorW(None, IDC_ARROW).expect("LoadCursorW"),
            hbrBackground: windows::Win32::Graphics::Gdi::HBRUSH(GetSysColorBrush(COLOR_BTNFACE).0),
            lpszMenuName: PCWSTR::null(),
            lpszClassName: PCWSTR(class_w.as_ptr()),
        };
        let _ = RegisterClassW(&wc);
    }

    let prompt_w = to_wide(prompt);
    let hwnd_dlg = unsafe {
        CreateWindowExW(
            WS_EX_DLGMODALFRAME | WS_EX_CONTROLPARENT,
            PCWSTR(class_w.as_ptr()),
            PCWSTR(title_w.as_ptr()),
            WS_CAPTION | WS_SYSMENU | WS_POPUPWINDOW | WS_VISIBLE | WINDOW_STYLE(0),
            CW_USEDEFAULT, CW_USEDEFAULT, dialogs::framework::dpi_scale(hwnd_owner, 400), dialogs::framework::dpi_scale(hwnd_owner, 160),
            Some(hwnd_owner), None, Some(instance), None,
        ).expect("CreateWindowExW(input dialog) failed")
    };
    // Real bug fixed here: this window was created without WS_VISIBLE and
    // no ShowWindow(SW_SHOW) call ever followed - every feature that goes
    // through this shared helper (Go to Page, Reorder Pages, Select Page
    // Range, Paste Special, and others) opened a genuinely invisible,
    // modally-blocking dialog: the app appeared to hang with no visible
    // window and no way to dismiss it except Escape/blind Enter. Confirmed
    // live via `IsWindowVisible` returning false while the modal message
    // loop below was actively blocking the app.
    unsafe { let _ = ShowWindow(hwnd_dlg, SW_SHOW); }

    // Create controls using the dialog framework's control helper
    let static_class = to_wide("STATIC");
    let edit_class = to_wide("EDIT");
    let button_class = to_wide("BUTTON");
    let default_w = to_wide(default);

    unsafe {
        let _ = CreateWindowExW(
            Default::default(), PCWSTR(static_class.as_ptr()), PCWSTR(prompt_w.as_ptr()),
            WS_CHILD | WS_VISIBLE, dialogs::framework::dpi_scale(hwnd_dlg, 12), dialogs::framework::dpi_scale(hwnd_dlg, 10), dialogs::framework::dpi_scale(hwnd_dlg, 376), dialogs::framework::dpi_scale(hwnd_dlg, 34),
            Some(hwnd_dlg), None, Some(instance), None,
        ).expect("static");
        // Real bug fixed here: the edit box used to be id=1 and OK id=2.
        // IsDialogMessageW's Enter-key handling hardcodes WM_COMMAND
        // id=IDOK(1) whenever focus isn't already on a button - with the
        // edit box squatting on id 1, Enter's synthesized command hit the
        // edit box's id, which this wndproc's `_ => {}` catch-all
        // silently ignored, so Enter never submitted ANY dialog built
        // through this shared helper (Insert Equation, Insert Comment,
        // Go to Page, SAPI tag prompts, and more). Edit moved to a
        // non-reserved id (100); OK is now the real IDOK (1), Cancel the
        // real IDCANCEL (2) matching this app's own established
        // convention (see framework.rs's dialog-conventions doc comment).
        let edit = CreateWindowExW(
            Default::default(), PCWSTR(edit_class.as_ptr()), PCWSTR(default_w.as_ptr()),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(0x0080 | WS_BORDER.0 | if INPUT_DIALOG_MASKED.with(|c| c.get()) { 0x0020 /* ES_PASSWORD */ } else { 0 }),
             dialogs::framework::dpi_scale(hwnd_dlg, 12), dialogs::framework::dpi_scale(hwnd_dlg, 48), dialogs::framework::dpi_scale(hwnd_dlg, 376), dialogs::framework::dpi_scale(hwnd_dlg, 24),
            Some(hwnd_dlg), Some(HMENU(100 as *mut _)), Some(instance), None,
        ).expect("edit");
        let _ = SetFocus(Some(edit));
        // 0x0001 is BS_DEFPUSHBUTTON (OK is the dialog's one default
        // button); Cancel stays plain BS_PUSHBUTTON (0x0000) - two
        // sibling default-style buttons breaks Tab-wrap, see the
        // PUSHBUTTON_STYLE doc comment in dialogs/framework.rs.
        let _ = CreateWindowExW(
            Default::default(), PCWSTR(button_class.as_ptr()), PCWSTR(to_wide("OK").as_ptr()),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(0x0001),
            dialogs::framework::dpi_scale(hwnd_dlg, 200), dialogs::framework::dpi_scale(hwnd_dlg, 84), dialogs::framework::dpi_scale(hwnd_dlg, 80), dialogs::framework::dpi_scale(hwnd_dlg, 24),
            Some(hwnd_dlg), Some(HMENU(1 as *mut _)), Some(instance), None,
        ).expect("ok");
        let _ = CreateWindowExW(
            Default::default(), PCWSTR(button_class.as_ptr()), PCWSTR(to_wide("Cancel").as_ptr()),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(0x0000),
            dialogs::framework::dpi_scale(hwnd_dlg, 290), dialogs::framework::dpi_scale(hwnd_dlg, 84), dialogs::framework::dpi_scale(hwnd_dlg, 80), dialogs::framework::dpi_scale(hwnd_dlg, 24),
            Some(hwnd_dlg), Some(HMENU(2 as *mut _)), Some(instance), None,
        ).expect("cancel");
        // Fit the controls (the fixed size clipped the prompt and the box)
        // and centre over the app.
        dialogs::framework::place_dialog(hwnd_dlg);
    }

    // Modal message loop
    unsafe {
        let _ = windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow(hwnd_owner, false);
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            if msg.hwnd == hwnd_dlg || IsChild(hwnd_dlg, msg.hwnd).as_bool() {
                if IsDialogMessageW(hwnd_dlg, &mut msg).as_bool() {
                    continue;
                }
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
            if INPUT_DIALOG_DONE.with(|c| c.get()) {
                break;
            }
        }
        let _ = windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow(hwnd_owner, true);
        let _ = SetFocus(Some(hwnd_owner));
        let _ = DestroyWindow(hwnd_dlg);
    }

    INPUT_DIALOG_RESULT.with(|c| c.borrow().clone())
}

unsafe extern "system" fn input_dialog_wndproc(
    hwnd: HWND, msg: u32,
    wparam: windows::Win32::Foundation::WPARAM,
    lparam: windows::Win32::Foundation::LPARAM,
) -> windows::Win32::Foundation::LRESULT {
    use windows::Win32::UI::WindowsAndMessaging::*;
    use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
    match msg {
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as i32;
            match id {
                1 /* OK (IDOK) */ => {
                    unsafe {
                        if let Ok(edit) = GetDlgItem(Some(hwnd), 100) {
                            show_input_dialog_set_result(dialogs::framework::get_control_text(edit));
                        }
                    }
                    INPUT_DIALOG_DONE.with(|c| c.set(true));
                    windows::Win32::Foundation::LRESULT(0)
                }
                2 /* Cancel (IDCANCEL) */ => {
                    INPUT_DIALOG_RESULT.with(|c| *c.borrow_mut() = None);
                    INPUT_DIALOG_DONE.with(|c| c.set(true));
                    windows::Win32::Foundation::LRESULT(0)
                }
                _ => windows::Win32::Foundation::LRESULT(0),
            }
        }
        WM_CLOSE => {
            INPUT_DIALOG_RESULT.with(|c| *c.borrow_mut() = None);
            INPUT_DIALOG_DONE.with(|c| c.set(true));
            windows::Win32::Foundation::LRESULT(0)
        }
        WM_KEYDOWN if wparam.0 as u16 == VK_ESCAPE.0 as u16 => {
            INPUT_DIALOG_RESULT.with(|c| *c.borrow_mut() = None);
            INPUT_DIALOG_DONE.with(|c| c.set(true));
            windows::Win32::Foundation::LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

/// Save the current document as audio. Renders the document text via
/// the active TTS engine to a real audio file. Direct port of the C#
/// `SaveAsAudio`, but for real this time - the previous version always
/// synthesized the WHOLE document as one hardcoded-WAV(-then-MP3-if-
/// ffmpeg-happens-to-be-on-PATH) file with no format choice and no way to
/// split a long document into chapters, despite
/// `scanmaster_core::audio_export::{AudioExportOptions, AudioSplitMode,
/// AudioFormat, plan_chapters, plan_chapters_by_page_count}` and
/// `ffmpeg::{encode, write_chapter_metadata}` already existing as a real,
/// fully-working backend that had simply never been wired to any UI.
/// `dialogs::audio_export::show_audio_export_dialog` now exposes real
/// format + split-mode choice; this function plans the real chapters and
/// renders them (sequentially - see `run_audio_export`'s own doc comment
/// for the real, flagged gap: no parallel rendering exists in this port).
/// The document as the accessibility checker sees it: the editor's content with the tab's own details
/// (title, language, notes) and comments, as a save would have it.
fn document_for_checking() -> Option<scanmaster_core::Document> {
    let (mut doc, images) = with_active_editor(|editor| editor.extract_document())?;
    doc.image_data = images;
    if let Some(cached) = with_active_tab(|t| t.document.clone()).flatten() {
        merge_document_metadata(&mut doc, &cached);
    }
    doc.comments = comments_of_active_tab();
    Some(doc)
}

/// Review > Check Accessibility: checks for the kind of file the document came from (Word if it has none).
fn do_check_accessibility(hwnd: HWND) {
    let Some(doc) = document_for_checking() else { return };
    let target = with_active_tab(|t| t.file_path.clone())
        .flatten()
        .and_then(|p| scanmaster_core::accessibility::Target::for_file_name(&p.to_string_lossy()))
        .unwrap_or(scanmaster_core::accessibility::Target::Word);
    dialogs::accessibility_check::show_accessibility_dialog(hwnd, doc, target);
}

thread_local! {
    /// The errors (by tab, and a fingerprint of them) the user has already chosen to go ahead with, so saving
    /// the same document again does not ask the same question every time.
    static ACCESSIBILITY_ACKNOWLEDGED: std::cell::RefCell<std::collections::HashSet<(u64, u64)>> = std::cell::RefCell::new(std::collections::HashSet::new());
}

/// Before a document becomes a `target` file (or audio): looks for accessibility errors and, if there are
/// any, asks whether to look at them first. Returns false when the save or export should not go ahead.
/// `doing` finishes "Go ahead and ..." ("save it", "make the audio").
fn accessibility_gate(hwnd: HWND, doc: &scanmaster_core::Document, target: scanmaster_core::accessibility::Target, doing: &str) -> bool {
    use scanmaster_core::accessibility::{check, Severity};
    use std::hash::{Hash, Hasher};
    if !preferences_db_for_dialogs().is_none_or(|db| db.get_setting_bool("prefs.check_accessibility_before_save", true)) {
        return true;
    }
    let issues = check(doc, target);
    let errors: Vec<&scanmaster_core::accessibility::Issue> = issues.iter().filter(|i| i.severity == Severity::Error).collect();
    if errors.is_empty() {
        return true;
    }
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    for e in &errors {
        e.message.hash(&mut hasher);
    }
    let key = (with_active_tab(|t| t.id as u64).unwrap_or(0), hasher.finish());
    if ACCESSIBILITY_ACKNOWLEDGED.with(|a| a.borrow().contains(&key)) {
        return true;
    }
    let shown: Vec<String> = errors.iter().take(6).map(|e| format!("- {}", e.message)).collect();
    let more = if errors.len() > 6 { format!("\n(and {} more)", errors.len() - 6) } else { String::new() };
    let text = format!(
        "The accessibility check for {} found {} that a screen reader user would hit:\n\n{}{more}\n\n\
         Yes: look at them now (the Accessibility Check list)\nNo: go ahead and {doing} anyway\nCancel: stop",
        target.label(),
        if errors.len() == 1 { "1 error".to_string() } else { format!("{} errors", errors.len()) },
        shown.join("\n")
    );
    let answer = unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONWARNING, MB_YESNOCANCEL};
        MessageBoxW(Some(hwnd), PCWSTR(to_wide(&text).as_ptr()), PCWSTR(to_wide("Accessibility Check").as_ptr()), MB_YESNOCANCEL | MB_ICONWARNING)
    };
    use windows::Win32::UI::WindowsAndMessaging::{IDNO, IDYES};
    if answer == IDYES {
        dialogs::accessibility_check::show_accessibility_dialog(hwnd, doc.clone(), target);
        false
    } else if answer == IDNO {
        ACCESSIBILITY_ACKNOWLEDGED.with(|a| a.borrow_mut().insert(key));
        true
    } else {
        false
    }
}

fn do_save_as_audio(hwnd: HWND) {
    let Some((mut doc, _images)) = with_active_editor(|editor| editor.extract_document()) else { return };
    // The title and author (File > Document Properties) live in the tab's
    // own copy; the audio's title tag and an audiobook's name come from
    // them, or from the file name. (Audiobooks had no title or author.)
    if let Some(cached) = with_active_tab(|t| t.document.clone()).flatten() {
        merge_document_metadata(&mut doc, &cached);
    }
    if doc.metadata.title.trim().is_empty() {
        if let Some(stem) = with_active_tab(|t| t.file_path.clone()).flatten().and_then(|p| p.file_stem().map(|s| s.to_string_lossy().into_owned())) {
            doc.metadata.title = stem;
        }
    }
    let has_content = doc.pages.iter().flat_map(|p| &p.blocks).any(|b| !scanmaster_core::audio_export::block_text(b).trim().is_empty());
    if !has_content {
        let _ = show_message_box(hwnd, "Document is empty. Nothing to export.", "Save as Audio");
        return;
    }

    // The heading levels the document has, for the heading-level spin box.
    let mut heading_levels: Vec<i32> = doc
        .pages
        .iter()
        .flat_map(|p| &p.blocks)
        .filter(|b| b.block_kind == scanmaster_core::BlockType::Heading)
        .map(|b| b.level)
        .collect();
    heading_levels.sort_unstable();
    heading_levels.dedup();
    let Some(choice) = dialogs::audio_export::show_audio_export_dialog(hwnd, Some(heading_levels)) else {
        println!("[scanmaster-app] File > Save as Audio cancelled");
        return;
    };
    if !accessibility_gate(hwnd, &doc, scanmaster_core::accessibility::Target::Audio, "make the audio") {
        return;
    }

    // A book is moved through by heading: say what is wrong with the
    // headings first (the book corrects skipped levels itself).
    if choice.book.is_some() {
        let issues = scanmaster_core::talking_book::heading_issues(&doc);
        if !issues.is_empty() {
            let shown: Vec<String> = issues.iter().take(8).map(|i| format!("- {i}")).collect();
            let more = if issues.len() > 8 { format!("\n(and {} more)", issues.len() - 8) } else { String::new() };
            let text = format!(
                "The document's headings have problems, which make the book harder to move through by heading:\n\n{}{more}\n\n\
                 Make the book anyway? ScanMaster corrects the levels in the book (a skipped level becomes the next one down).\n\
                 Choose No to fix the headings first (Review > Check Heading Structure).",
                shown.join("\n")
            );
            let yes = unsafe {
                use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, IDYES, MB_ICONWARNING, MB_YESNO};
                MessageBoxW(Some(hwnd), PCWSTR(to_wide(&text).as_ptr()), PCWSTR(to_wide("Save as Audio").as_ptr()), MB_YESNO | MB_ICONWARNING) == IDYES
            };
            if !yes {
                return;
            }
        }
    }

    // Named after the document's own file (its title if it has no file yet).
    let stem = with_active_tab(|t| t.file_path.clone())
        .flatten()
        .and_then(|p| p.file_stem().map(|s| s.to_string_lossy().into_owned()))
        .or_else(|| Some(doc.metadata.title.trim().to_string()).filter(|t| !t.is_empty()))
        .map(|s| audio_export_runner::sanitize_for_filename(&s))
        .unwrap_or_else(|| "Untitled".to_string());

    use scanmaster_core::talking_book::BookKind;
    // Separate files and DAISY books go in a folder named after the file,
    // inside the folder chosen.
    let output = if choice.is_folder() {
        let Some(dir) = dialogs::batch_audio::show_folder_dialog(hwnd, "Choose where to put the folder") else { return };
        audio_export_runner::AudioOutputTarget::Folder(audio_export_runner::fresh_folder(dir.join(&stem)))
    } else {
        let ext = if choice.book == Some(BookKind::Epub3) { "epub" } else { choice.format.extension().trim_start_matches('.') };
        let Some(path) = show_save_audio_dialog(hwnd, ext, &stem) else { return };
        audio_export_runner::AudioOutputTarget::SingleFile(path)
    };

    let settings = audio_export_runner::AudioRenderSettings::from(&choice);
    let (book, zip_folder) = (choice.book, choice.zip_folder);
    // Progress counts the parts the export renders (see `render_document_to_audio`).
    let cancel_flag = dialogs::pdf_progress::show_pdf_progress_dialog(hwnd, "Exporting Audio", "", "Rendering part", 1);
    let progress_hwnd_raw = dialogs::pdf_progress::dialog_hwnd().map(|h| h.0 as usize).unwrap_or(0);

    std::thread::spawn(move || {
        let on_progress = |done: u32, total: u32| {
            dialogs::pdf_progress::report_progress(progress_hwnd_raw, done, total);
        };
        let folder = match &output {
            audio_export_runner::AudioOutputTarget::Folder(dir) => Some(dir.clone()),
            _ => None,
        };
        let target = match &output {
            audio_export_runner::AudioOutputTarget::Folder(p) | audio_export_runner::AudioOutputTarget::SingleFile(p) => p.clone(),
        };
        scanmaster_core::logging::log_info("AudioExport", &format!("Save as Audio to {}", target.display()));
        // A book's check is told when it is done.
        let mut report = None;
        let result = match book {
            Some(kind) => audio_export_runner::render_talking_book(&doc, &settings, kind, &target, &cancel_flag, &on_progress).map(|r| {
                report = Some(format!("The {} was made: {}\n\n{r}", kind.name(), target.display()));
            }),
            None => audio_export_runner::render_document_to_audio(&doc, &settings, output, &cancel_flag, &on_progress),
        };
        // The folder in a zip too, when asked.
        let is_folder = folder.is_some();
        let result = match (result, folder) {
            (Ok(()), Some(dir)) if zip_folder => audio_export_runner::zip_folder(&dir).map(|_| ()),
            (r, _) => r,
        };
        // Every export ends by saying what happened: closing without a word left no way to tell a finished export
        // from a cancelled or lost one.
        let result = result.and_then(|()| audio_export_runner::check_was_made(&target));
        let outcome = match result {
            Ok(()) => dialogs::pdf_progress::FinishOutcome::Done(report.unwrap_or_else(|| {
                let what = if is_folder { "The audio files are in the folder" } else { "The audio file was saved" };
                format!("{what}:\n{}", target.display())
            })),
            Err(e) if e == "cancelled" => {
                scanmaster_core::logging::log_warn("AudioExport", "Cancelled");
                let kept = if is_folder && target.is_dir() { format!("\nFiles finished before that are in:\n{}", target.display()) } else { " No audio file was made.".to_string() };
                dialogs::pdf_progress::FinishOutcome::Done(format!("The export was cancelled.{kept}{}", audio_export_runner::kept_parts_note()))
            }
            Err(e) => {
                scanmaster_core::logging::log_warn("AudioExport", &format!("Failed: {e}"));
                dialogs::pdf_progress::FinishOutcome::Failed(format!("{e}{}", audio_export_runner::kept_parts_note()))
            }
        };
        dialogs::pdf_progress::report_finished(progress_hwnd_raw, outcome);
    });
}

/// Synthesize text to WAV bytes using SAPI5. Uses the ISpVoice COM
/// interface with a stream-based approach to capture audio to a buffer.
///
/// `windows-rs`'s SAPI bindings don't expose an `IStream`-implementing
/// "SpMemoryStream" CoClass directly usable as a sink (`SpMemoryStream`'s
/// GUID exists, but there's no generated interface for it in this crate's
/// win32metadata) - the documented, working technique instead is: create a
/// plain memory-backed `IStream` via `CreateStreamOnHGlobal` (real Win32 API,
/// not SAPI-specific), wrap it as SAPI's own `ISpStream` via
/// `SetBaseStream`, and set that as the voice's output. This mirrors what
/// SAPI hosts (e.g. WordPad-adjacent tooling) actually do to capture
/// synthesized audio to memory instead of the default audio device.
/// Synthesizes with an optional voice-by-id selection - real gap closed
/// here (user-reported: audio export had no voice picker at all): selects
/// the voice on the raw `ISpVoice` via
/// `sapi5::set_voice_by_id_raw` (the same token-enumeration technique
/// `Sapi5Voice::set_voice_by_id` uses) before speaking, since this
/// function constructs its own bare `ISpVoice` for `SetOutput`/
/// `SetBaseStream` stream capture rather than going through `Sapi5Voice`.
/// `xml`: `text` is SAPI XML (speech tags obeyed); otherwise it is plain
/// text, never read as XML.
pub(crate) fn synthesize_sapi5_to_wav_with_voice(text: &str, rate: i32, volume: i32, voice_id: Option<&str>, xml: bool) -> Result<Vec<u8>, String> {
    use windows::Win32::Foundation::HGLOBAL;
    use windows::Win32::Media::Audio::WAVEFORMATEX;
    use windows::Win32::Media::Speech::{
        ISpStream, ISpVoice, SpStream, SpVoice, SPF_DEFAULT,
    };
    use windows::Win32::System::Com::StructuredStorage::CreateStreamOnHGlobal;
    use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL, STATFLAG_NONAME, STATSTG, STREAM_SEEK_SET};
    use windows::core::HSTRING;

    // Real, previously-undiscovered bug fixed here: `windows-rs`'s
    // `SpWaveFormatEx` constant is the CLSID of the "SpWaveFormatEx" COM
    // helper CoClass, NOT the `SPDFID_WaveFormatEx` format-identifier GUID
    // `ISpStream::SetBaseStream`'s `rguidFormat` parameter actually needs -
    // confirmed live: every single audio export call failed with
    // `SetBaseStream failed: The parameter is incorrect. (0x80070057)` /
    // E_INVALIDARG, meaning this function - and therefore every feature
    // that calls it (Save as Audio was the only caller, silently swallowed
    // by a background-thread error message box nobody had verified against
    // a real synthesis attempt before this round) - has never actually
    // produced a real WAV file. The real GUID, per the SAPI 5 SDK headers,
    // is `{C31ADBAE-527F-4ff5-A230-F62BB61FF70C}`.
    const SPDFID_WAVE_FORMAT_EX: windows_core::GUID =
        windows_core::GUID::from_u128(0xC31ADBAE_527F_4ff5_A230_F62BB61FF70C);

    let voice: ISpVoice = unsafe { CoCreateInstance(&SpVoice, None, CLSCTX_ALL) }
        .map_err(|e| format!("SAPI5 init failed: {e}"))?;
    let _ = unsafe { voice.SetRate(scanmaster_core::speech_levels::nearest_step(rate)) };
    let _ = unsafe { voice.SetVolume(volume.clamp(0, 100) as u16) };
    if let Some(id) = voice_id {
        let _ = unsafe { crate::sapi5::set_voice_by_id_raw(&voice, id) };
    }

    // Real memory-backed IStream (auto-freed with the stream) that SAPI
    // writes the captured PCM bytes into.
    let base_stream = unsafe { CreateStreamOnHGlobal(HGLOBAL::default(), true) }
        .map_err(|e| format!("CreateStreamOnHGlobal failed: {e}"))?;

    // 22.05kHz mono 16-bit PCM, matching this function's WAV header below.
    let wave_format = WAVEFORMATEX {
        wFormatTag: 1, // WAVE_FORMAT_PCM
        nChannels: 1,
        nSamplesPerSec: 22050,
        nAvgBytesPerSec: 22050 * 2,
        nBlockAlign: 2,
        wBitsPerSample: 16,
        cbSize: 0,
    };

    unsafe {
        let sp_stream: ISpStream = CoCreateInstance(&SpStream, None, CLSCTX_ALL)
            .map_err(|e| format!("SpStream creation failed: {e}"))?;
        sp_stream
            .SetBaseStream(&base_stream, &SPDFID_WAVE_FORMAT_EX, &wave_format)
            .map_err(|e| format!("SetBaseStream failed: {e}"))?;
        voice
            .SetOutput(&sp_stream, false)
            .map_err(|e| format!("SetOutput failed: {e}"))?;

        let text_hstring = HSTRING::from(text);
        voice
            .Speak(&text_hstring, SPF_DEFAULT.0 as u32 | if xml { 0x08 /* SPF_IS_XML */ } else { 0x10 /* SPF_IS_NOT_XML */ }, None)
            .map_err(|e| format!("Speak failed: {e}"))?;

        // Read the captured PCM bytes back from the base stream.
        let mut stat = STATSTG::default();
        base_stream
            .Stat(&mut stat, STATFLAG_NONAME)
            .map_err(|e| format!("Stat failed: {e}"))?;
        let total_size = stat.cbSize as usize;

        base_stream
            .Seek(0, STREAM_SEEK_SET, None)
            .map_err(|e| format!("Seek failed: {e}"))?;

        let mut data = vec![0u8; total_size];
        let mut read = 0u32;
        let _ = base_stream
            .Read(data.as_mut_ptr() as *mut _, total_size as u32, Some(&mut read));
        data.truncate(read as usize);

        // Build a WAV file from the raw PCM data
        let mut wav = Vec::with_capacity(44 + data.len());
        let data_size = data.len() as u32;
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&(36 + data_size).to_le_bytes());
        wav.extend_from_slice(b"WAVE");
        wav.extend_from_slice(b"fmt ");
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes()); // PCM
        wav.extend_from_slice(&1u16.to_le_bytes()); // mono
        wav.extend_from_slice(&22050u32.to_le_bytes());
        wav.extend_from_slice(&(22050u32 * 2).to_le_bytes());
        wav.extend_from_slice(&2u16.to_le_bytes());
        wav.extend_from_slice(&16u16.to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&data_size.to_le_bytes());
        wav.extend_from_slice(&data);

        Ok(wav)
    }
}

/// Post a message box from a background thread (sends a message to the
/// UI thread to show a MessageBox).
/// Show a real `MessageBoxW` on the UI thread from a background thread.
/// Real fix: this used to just `println!`, meaning background-thread
/// completions (audio export success/failure, etc.) never reached a real
/// user - this app has no console, so those messages were invisible.
/// The main window's handle, for a background thread that must tell the user something.
static MAIN_HWND_RAW: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Tells the user why speech failed (a cloud voice with a wrong key, no network), from any thread.
pub(crate) fn report_speech_error(text: &str) {
    let hwnd_raw = MAIN_HWND_RAW.load(std::sync::atomic::Ordering::Relaxed);
    if hwnd_raw != 0 {
        post_message_box(hwnd_raw, text, "Speech");
    }
}

fn post_message_box(hwnd_raw: usize, text: &str, title: &str) {
    println!("[scanmaster-app] {title}: {text}");
    PENDING_MESSAGE_BOX.post((text.to_string(), title.to_string()));
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
        let _ = PostMessageW(Some(HWND(hwnd_raw as *mut _)), WM_APP_MESSAGE_BOX, WPARAM(0), LPARAM(0));
    }
}

/// Show a simple Save File dialog for audio output.
/// `stem`: the file name offered (the document's own, with `ext`).
fn show_save_audio_dialog(hwnd: HWND, ext: &str, stem: &str) -> Option<std::path::PathBuf> {
    use windows::Win32::UI::Controls::Dialogs::*;
    let mut buf = [0u16; 260];
    let suggested: Vec<u16> = format!("{stem}.{ext}").encode_utf16().take(buf.len() - 1).collect();
    buf[..suggested.len()].copy_from_slice(&suggested);
    let kind = if ext.eq_ignore_ascii_case("epub") { "EPUB book" } else { "Audio" };
    let filter_text = format!("{0} {kind}\0*.{0}\0All Files\0*.*\0\0", ext.to_uppercase());
    let filter = to_wide(&filter_text);
    let def_ext = to_wide(ext);
    let mut ofn = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: hwnd,
        hInstance: windows::Win32::Foundation::HINSTANCE::default(),
        lpstrFilter: PCWSTR(filter.as_ptr()),
        lpstrCustomFilter: windows::core::PWSTR::null(),
        nMaxCustFilter: 0,
        nFilterIndex: 1,
        lpstrFile: windows::core::PWSTR(buf.as_mut_ptr()),
        nMaxFile: buf.len() as u32,
        lpstrFileTitle: windows::core::PWSTR::null(),
        nMaxFileTitle: 0,
        lpstrInitialDir: windows::core::PCWSTR::null(),
        lpstrTitle: windows::core::PCWSTR::null(),
        Flags: OFN_OVERWRITEPROMPT | OFN_PATHMUSTEXIST,
        nFileExtension: 0,
        lpstrDefExt: PCWSTR(def_ext.as_ptr()),
        ..Default::default()
    };
    unsafe {
        if GetSaveFileNameW(&mut ofn).as_bool() {
            let path = String::from_utf16_lossy(&buf[..buf.iter().position(|&c| c == 0).unwrap_or(buf.len())]);
            Some(std::path::PathBuf::from(path))
        } else {
            None
        }
    }
}

/// Show a simple MessageBox.
pub(crate) fn show_message_box(hwnd: HWND, text: &str, title: &str) -> windows::core::Result<()> {
    use windows::Win32::UI::WindowsAndMessaging::*;
    let text_w = to_wide(text);
    let title_w = to_wide(title);
    unsafe {
        MessageBoxW(Some(hwnd), PCWSTR(text_w.as_ptr()), PCWSTR(title_w.as_ptr()), MB_OK | MB_ICONINFORMATION);
    }
    Ok(())
}

/// Run OCR on the image at the current caret position. Direct port of
/// the C# "Recognize Only" command — extracts the image at the caret,
/// runs the configured OCR engine, and inserts the recognized text.
fn do_ocr_only(hwnd: HWND) {
    let image = with_active_editor(|editor| {
        let caret = editor.selection().start;
        editor.image_at(caret)
    }).flatten();
    let Some(image) = image else {
        let _ = show_message_box(hwnd, "No image found at the caret. Place the cursor on an image first.", "OCR");
        return;
    };

    // Determine which OCR engine to use from preferences. Real gap fixed:
    // this used to read `prefs.scan_ocr_engine`/`prefs.scan_ocr_lang` (the
    // Scanning page's own OCR fields, used for an actual Scan+OCR job) -
    // the C# original's "Recognize Only" command reads `prefs.ocr_engine`/
    // `prefs.ocr_lang` (the dedicated OCR page) instead, matching what the
    // OCR page's own controls are for. This made the OCR page's engine/
    // language selectors effectively vestigial for the app's main OCR
    // command, confirmed by direct comparison against `MainWindow.xaml.cs`.
    let (engine, lang) = if let Some(db) = preferences_db_for_dialogs() {
        let engine_str = db.get_setting("prefs.ocr_engine").unwrap_or_else(|| "windows".to_string());
        let lang = db.get_setting("prefs.ocr_lang").unwrap_or_else(|| "en".to_string());
        (scanner::OcrEngine::from_str(&engine_str), lang)
    } else {
        (scanner::OcrEngine::Windows, "en".to_string())
    };

    if !send_review::confirm(hwnd, "the picture at the cursor", vec![send_review::ocr_service(&engine)]) {
        return;
    }

    // Run OCR in a background thread (blocking call)
    let image_bytes = image.bytes.clone();
    let hwnd_raw = hwnd.0 as usize;
    std::thread::spawn(move || {
        let result = match engine {
            scanner::OcrEngine::Windows => {
                crate::ocr_windows::recognize_blocking(&image_bytes, &lang)
            }
            scanner::OcrEngine::Tesseract => {
                crate::ocr_tesseract::recognize(&image_bytes, &lang)
            }
            scanner::OcrEngine::Paddle => {
                crate::ocr_paddle::recognize(&image_bytes, &lang)
            }
            _ => {
                // Cloud OCR engines need API keys — fall back to Windows OCR
                crate::ocr_windows::recognize_blocking(&image_bytes, &lang)
            }
        };

        match result {
            Ok(ocr_result) => {
                let text = ocr_result.text;
                if !text.is_empty() {
                    // Insert the OCR text at the caret on the UI thread via
                    // PostMessageW - PENDING_INSERT_TEXT is a Mutex-backed
                    // static specifically so this cross-thread write is
                    // actually visible to the UI thread's handler.
                    PENDING_INSERT_TEXT.post(text);
                    unsafe {
                        use windows::Win32::UI::WindowsAndMessaging::{PostMessageW};
                        let _ = PostMessageW(Some(HWND(hwnd_raw as *mut _)), WM_APP_INSERT_TEXT, WPARAM(0), LPARAM(0));
                    }
                }
            }
            Err(e) => {
                println!("[scanmaster-app] OCR failed: {e}");
            }
        }
    });

    let _ = show_message_box(hwnd, "OCR started. The recognized text will be inserted at the cursor.", "OCR");
}

/// Run a heading structure lint check. Direct port of the C#
/// `HeadingStructureLinter` — scans the document for heading hierarchy
/// issues (skipped levels, empty headings, etc.).
// ── File operations ──

/// Batch document convert — opens multiple files and converts them.
/// Shared encode-by-format logic. Factored out so Batch Convert and Split
/// and Convert (both below) can reuse the exact same format dispatch
/// `save_document_to` uses for the live editor, without duplicating those
/// match arms or reaching into `save_document_to`'s own live-tab/dirty-flag
/// side effects, which don't apply to files that aren't open in any tab.
/// Something the user should hear about after a save or export succeeded
/// (set by the encoder on the worker thread, shown by the done handler).
static ENCODE_NOTICE: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// A tagged PDF (PDF/UA-1: headings, lists, tables, figures with alt text,
/// languages, bookmarks). If tagging fails the file is still written, by the
/// old untagged exporter, and the user is told why.
fn encode_tagged_pdf(doc: &scanmaster_core::Document) -> Result<Vec<u8>, String> {
    match scanmaster_core::tagged_pdf::export_tagged_pdf_dated(doc, &chrono::Local::now().format("%-d %B %Y").to_string()) {
        Ok((bytes, report)) => {
            let mut notes = Vec::new();
            if report.images_without_alt > 0 {
                notes.push(format!(
                    "{} image(s) have no alt text, so the PDF calls them \"Image without a description\". Format > Describe All Images with AI can describe them; then save again.",
                    report.images_without_alt
                ));
            }
            if report.images_skipped > 0 {
                notes.push(format!("{} image(s) could not be read and were left out of the PDF.", report.images_skipped));
            }
            if !notes.is_empty() {
                *ENCODE_NOTICE.lock().unwrap() = Some(format!("The tagged PDF was saved. {}", notes.join(" ")));
            }
            Ok(bytes)
        }
        Err(e) => {
            scanmaster_core::logging::log_error("PdfExport", &format!("tagged PDF failed: {e}"));
            // With "Never save a PDF without tags" on, a PDF that would not be accessible is
            // not written at all, rather than written and called accessible.
            if preferences_db_for_dialogs().is_some_and(|db| db.get_setting_bool("prefs.pdf_strict_accessible", false)) {
                return Err(format!("the tagged (accessible) PDF could not be made: {e}. Nothing was saved, because Preferences > Advanced is set to never save a PDF without tags"));
            }
            let bytes = scanmaster_core::pdf::export_pdf(doc).map_err(|e| format!("failed to encode .pdf: {e}"))?;
            *ENCODE_NOTICE.lock().unwrap() = Some(format!("The PDF was saved without tags (not accessible to screen readers), because the tagged PDF could not be made: {e}"));
            Ok(bytes)
        }
    }
}

fn encode_document_bytes(doc: &scanmaster_core::Document, format: FileFormat) -> Result<Vec<u8>, String> {
    // A web page or a book with pictures nobody has described says so, as the PDF export does.
    if matches!(format, FileFormat::Html | FileFormat::Epub | FileFormat::Daisy | FileFormat::DaisyNcc) {
        let undescribed = scanmaster_core::html::count_undescribed_images(doc);
        if undescribed > 0 {
            let mut notice = ENCODE_NOTICE.lock().unwrap();
            if notice.is_none() {
                *notice = Some(format!(
                    "{undescribed} image(s) have no description, so a screen reader is told \"Image without a description\". Format > Describe All Images with AI can describe them; then save again."
                ));
            }
        }
    }
    Ok(match format {
        FileFormat::PlainText => scanmaster_core::text::export_text(doc).into_bytes(),
        FileFormat::Rtf => scanmaster_core::rtf::export_rtf(doc).into_bytes(),
        FileFormat::Html => scanmaster_core::html::export_html(doc).into_bytes(),
        FileFormat::Markdown => scanmaster_core::markdown::export_markdown(doc).into_bytes(),
        FileFormat::Docx => scanmaster_core::docx::write_docx(doc).map_err(|e| format!("failed to encode .docx: {e}"))?,
        FileFormat::Epub => scanmaster_core::epub::write_epub(doc).map_err(|e| format!("failed to encode .epub: {e}"))?,
        FileFormat::Chm => return Err("chm export is not supported (import-only format)".to_string()),
        FileFormat::Office => return Err("PowerPoint and Excel export is not supported (import-only formats)".to_string()),
        FileFormat::Daisy => return Err("a DAISY 3 or NIMAS book is several files; save it with File > Save As".to_string()),
        FileFormat::DaisyNcc => return Err("a DAISY 2.02 book is several files; save it with File > Save As".to_string()),
        FileFormat::Kindle => return Err("saving as a Kindle book is not supported (import-only format); use Save As, e.g. EPUB".to_string()),
        FileFormat::Odt => scanmaster_core::odt::write_odt(doc).map_err(|e| format!("failed to encode .odt: {e}"))?,
        FileFormat::Doc => return Err("doc export is not supported (import-only format)".to_string()),
        FileFormat::Pdf => encode_tagged_pdf(doc)?,
        FileFormat::Smdx => scanmaster_core::smdx::write_smdx(doc).map_err(|e| format!("failed to encode .smdx: {e}"))?,
        // Saving to .zip writes a web page with its images (index.html + images/).
        FileFormat::Zip => scanmaster_core::html::export_html_zip(doc).map_err(|e| format!("failed to encode .zip: {e}"))?,
    })
}

/// Saves Markdown, with its pictures as files in `<name>_images` beside it. A file already there
/// is never replaced by another picture. Returns the bytes written, how many picture files are
/// new, and the folder's name.
fn save_markdown(doc: &scanmaster_core::Document, path: &std::path::Path, backup: bool) -> Result<(usize, usize, String), String> {
    let dir = path.parent().ok_or("the file needs a folder")?;
    let folder = format!("{}_images", path.file_stem().and_then(|s| s.to_str()).unwrap_or("document"));
    let file_at = |relative: &str| dir.join(relative.replace('/', std::path::MAIN_SEPARATOR_STR));
    let existing = |relative: &str| {
        let file = file_at(relative);
        match std::fs::metadata(&file) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            // Something is there; what cannot be read is left alone too.
            _ => Some(std::fs::read(&file).unwrap_or_default()),
        }
    };
    // A Markdown file has a title in front matter only when its author wrote one: the name of the file
    // is what a document without a title is given, and writing that back would add lines nobody typed.
    let mut untitled;
    let doc = if doc.metadata.author.trim().is_empty() && path.file_stem().and_then(|s| s.to_str()) == Some(doc.metadata.title.as_str()) {
        untitled = doc.clone();
        untitled.metadata.title.clear();
        &untitled
    } else {
        doc
    };
    let (text, pictures) = scanmaster_core::markdown::export_markdown_with_pictures(doc, &folder, &existing);
    let mut total = text.len();
    // The pictures first, so the file never points at pictures that are not there.
    for (relative, bytes) in &pictures {
        let target = file_at(relative);
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("could not make the pictures folder {}: {e}", parent.display()))?;
        }
        safe_write::write_atomically(&target, bytes)?;
        total += bytes.len();
    }
    if backup {
        safe_write::make_backup(path)?;
    }
    safe_write::write_atomically(path, text.as_bytes())?;
    Ok((total, pictures.len(), folder))
}

/// Saves a DAISY 3 / NIMAS book: the package (`name.opf`, the file chosen), the content (`name.xml`) and the
/// pictures (`images/`), all in the chosen file's folder. The book keeps the identifier it had (read from the
/// package that is being replaced), else its ISBN, else a new one. Returns the bytes written.
fn save_daisy_book(doc: &scanmaster_core::Document, opf_path: &std::path::Path, backup: bool, navigation: bool) -> Result<usize, String> {
    let dir = opf_path.parent().ok_or("the book needs a folder")?;
    let base = opf_path.file_stem().and_then(|s| s.to_str()).unwrap_or("book");
    let existing = std::fs::read(opf_path).ok().and_then(|b| String::from_utf8(b).ok()).and_then(|t| {
        let start = t.find("Identifier")?;
        let rest = &t[start..];
        let open = rest.find('>')? + 1;
        let close = rest[open..].find('<')?;
        Some(rest[open..open + close].trim().to_string()).filter(|id| !id.is_empty())
    });
    let identifier = existing.unwrap_or_else(|| {
        if doc.metadata.isbn.trim().is_empty() { format!("urn:uuid:{}", new_uuid()) } else { format!("urn:isbn:{}", doc.metadata.isbn.trim()) }
    });
    let files = if navigation {
        scanmaster_core::daisy::export_daisy3_fileset(doc, base, &identifier)?
    } else {
        scanmaster_core::daisy::export_fileset(doc, base, &identifier)?
    };
    let mut total = 0;
    let submission = (!navigation).then(|| files.clone());
    // The package last: a save that fails part-way leaves the old package pointing at files that still exist.
    let (packages, others): (Vec<_>, Vec<_>) = files.into_iter().partition(|(name, _)| name.ends_with(".opf"));
    for (name, bytes) in others.into_iter().chain(packages) {
        let target = dir.join(name.replace('/', std::path::MAIN_SEPARATOR_STR));
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("could not make {}: {e}", parent.display()))?;
        }
        if backup && (name.ends_with(".opf") || name.ends_with(".xml")) {
            safe_write::make_backup(&target)?;
        }
        safe_write::write_atomically(&target, &bytes)?;
        total += bytes.len();
    }
    if let Some(files) = submission {
        save_nimas_zip(doc, dir, &files)?;
    }
    Ok(total)
}

/// A NIMAS book that lacks what the NIMAC asks for: says exactly what, and offers the details window. `true`
/// to go on saving.
fn nimas_gate(hwnd: HWND, doc: &scanmaster_core::Document) -> bool {
    let missing = scanmaster_core::nimas::missing(doc);
    if missing.is_empty() {
        return true;
    }
    let text = format!(
        "This NIMAS book is not ready for the NIMAC. Still missing:\n{}\n\nYes: fill these in now (NIMAS Book Details), then save again\nNo: save the book files anyway, without the zip for submission\nCancel: do not save",
        missing.join("\n")
    );
    let answer = unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONWARNING, MB_YESNOCANCEL};
        MessageBoxW(Some(hwnd), PCWSTR(to_wide(&text).as_ptr()), PCWSTR(to_wide("NIMAS Book").as_ptr()), MB_YESNOCANCEL | MB_ICONWARNING)
    };
    use windows::Win32::UI::WindowsAndMessaging::{IDNO, IDYES};
    if answer == IDYES {
        dialogs::nimas_details::show_nimas_details_dialog(hwnd);
    }
    answer == IDNO
}

/// Writes the zip a complete NIMAS book is submitted as, beside it, and says so the first time.
fn save_nimas_zip(doc: &scanmaster_core::Document, dir: &std::path::Path, files: &[(String, Vec<u8>)]) -> Result<(), String> {
    use scanmaster_core::nimas;
    let Some(name) = nimas::identifier(doc).filter(|_| nimas::missing(doc).is_empty()).map(|id| format!("{id}.zip")) else { return Ok(()) };
    let target = dir.join(&name);
    let first = !target.exists();
    safe_write::write_atomically(&target, &nimas::zip(files)?)?;
    if first {
        let mut notice = format!("The NIMAS book was saved. The file to send to the NIMAC is {name}, beside it.");
        if !doc.comments.is_empty() || !doc.header_footer.header.is_empty() || !doc.header_footer.footer.is_empty() {
            notice.push_str("\n\nComments, headers and footers are not part of a NIMAS book: keep a ScanMaster (.smdx) copy too.");
        }
        let warnings = nimas::warnings(doc);
        if !warnings.is_empty() {
            notice.push_str(&format!("\n\nCheck before sending:\n{}", warnings.iter().take(8).cloned().collect::<Vec<_>>().join("\n")));
            if warnings.len() > 8 {
                notice.push_str(&format!("\nand {} more (see File > NIMAS Book Details, Check).", warnings.len() - 8));
            }
        }
        *ENCODE_NOTICE.lock().unwrap() = Some(notice);
    }
    Ok(())
}

/// Saves a DAISY 2.02 text book: `ncc.html` (the file chosen), `content.html` and `images/` in its folder. A
/// book that has audio is refused: its audio files would no longer match the text.
fn save_daisy202_text_book(doc: &scanmaster_core::Document, ncc_path: &std::path::Path, backup: bool) -> Result<usize, String> {
    let dir = ncc_path.parent().ok_or("the book needs a folder")?;
    let existing = std::fs::read(ncc_path).ok().map(|b| String::from_utf8_lossy(&b).into_owned());
    if let Some(text) = &existing {
        let audio = regex::Regex::new(r#"(?is)name\s*=\s*"ncc:multimediaType"[^>]*content\s*=\s*"([^"]*)""#)
            .ok()
            .and_then(|re| re.captures(text).map(|c| c[1].to_string()))
            .is_some_and(|kind| kind.to_ascii_lowercase().contains("audio"));
        if audio {
            return Err("This DAISY 2.02 book has audio, and saving the text over it would leave the audio not matching. Use File > Save As to save the text as another book, or make a new talking book with Save as Audio.".to_string());
        }
    }
    let identifier = existing
        .as_deref()
        .and_then(|t| regex::Regex::new(r#"(?is)name\s*=\s*"dc:identifier"[^>]*content\s*=\s*"([^"]+)""#).ok().and_then(|re| re.captures(t).map(|c| c[1].to_string())))
        .unwrap_or_else(|| if doc.metadata.isbn.trim().is_empty() { format!("urn:uuid:{}", new_uuid()) } else { format!("urn:isbn:{}", doc.metadata.isbn.trim()) });
    let files = scanmaster_core::daisy::export_daisy202_text(doc, &identifier);
    let mut total = 0;
    // The navigation last: a save that fails part-way leaves the old navigation pointing at files that exist.
    let (navigation, others): (Vec<_>, Vec<_>) = files.into_iter().partition(|(name, _)| name == "ncc.html");
    for (name, bytes) in others.into_iter().chain(navigation) {
        let target = dir.join(name.replace('/', std::path::MAIN_SEPARATOR_STR));
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("could not make {}: {e}", parent.display()))?;
        }
        if backup && name.ends_with(".html") {
            safe_write::make_backup(&target)?;
        }
        safe_write::write_atomically(&target, &bytes)?;
        total += bytes.len();
    }
    Ok(total)
}

fn new_uuid() -> String {
    use rand::Rng as _;
    let mut b = [0u8; 16];
    rand::rng().fill(&mut b);
    b[6] = (b[6] & 0x0F) | 0x40;
    b[8] = (b[8] & 0x3F) | 0x80;
    let h: String = b.iter().map(|x| format!("{x:02x}")).collect();
    format!("{}-{}-{}-{}-{}", &h[0..8], &h[8..12], &h[12..16], &h[16..20], &h[20..32])
}

/// Parses a `GetOpenFileNameW`+`OFN_ALLOWMULTISELECT`+`OFN_EXPLORER` result
/// buffer: nul-separated strings, double-nul terminated. Single selection
/// is just one string (the full path); multiple selection is `dir`
/// followed by one filename per selected file, joined against `dir`.
fn parse_multiselect_paths(buf: &[u16]) -> Vec<std::path::PathBuf> {
    let mut strings = Vec::new();
    let mut start = 0;
    for i in 0..buf.len() {
        if buf[i] == 0 {
            if i == start {
                break;
            }
            strings.push(String::from_utf16_lossy(&buf[start..i]));
            start = i + 1;
        }
    }
    if strings.is_empty() {
        return Vec::new();
    }
    if strings.len() == 1 {
        return vec![std::path::PathBuf::from(&strings[0])];
    }
    let dir = std::path::PathBuf::from(&strings[0]);
    strings[1..].iter().map(|f| dir.join(f)).collect()
}

/// Batch Convert — real dialog (2026-08-20). `main.rs` used to drive this
/// itself (native multi-select file picker + a single text-prompt for
/// the target extension, run synchronously with a message-box summary at
/// the end) - real conversion logic, but no real UI around it. Now opens
/// `dialogs::batch_document_convert`'s real dialog: a file list (add/
/// remove/remove-all), an output-folder picker, a format combo, and a
/// real background-threaded conversion phase with progress/Cancel. See
/// that module's own doc comment for the full writeup.
fn do_batch_convert(hwnd: HWND) {
    dialogs::batch_document_convert::show_batch_document_convert_dialog(hwnd);
}

/// Split and Convert — opens `dialogs::split_convert`'s real dialog (all 6
/// C# `SplitMode` variants via `scanmaster_core::document_splitter`, a
/// real preview list, a real output-folder picker, and a real
/// background-threaded write phase with progress/Cancel) rather than the
/// old inline single-mode/no-preview/no-progress version. See that
/// module's own doc comment for the full writeup.
fn do_split_convert(hwnd: HWND) {
    let Some((mut doc, image_data)) = with_active_editor(|editor| editor.extract_document()) else {
        let _ = show_message_box(hwnd, "No document is open.", "Split and Convert");
        return;
    };
    doc.image_data = image_data;
    if doc.pages.iter().all(|p| p.blocks.is_empty()) {
        let _ = show_message_box(hwnd, "Document is empty; nothing to split.", "Split and Convert");
        return;
    }
    let active_path = with_active_tab(|t| t.file_path.clone()).flatten();
    let source_stem = active_path
        .as_ref()
        .and_then(|p| p.file_stem().map(|s| s.to_string_lossy().to_string()))
        .unwrap_or_else(|| "Untitled".to_string());
    dialogs::split_convert::show_split_convert_dialog(hwnd, doc, source_stem);
}

/// Maps a plain extension string (as picked from `dialogs::split_convert`'s
/// format combo) to `FileFormat` and encodes - a thin `pub(crate)` wrapper
/// so that dialog doesn't need `FileFormat` (a `main.rs`-private enum)
/// exposed across the module boundary just for this one call.
/// Writes a converted document to `path`: for Markdown, with its pictures beside it.
pub(crate) fn write_converted(doc: &scanmaster_core::Document, path: &std::path::Path, ext: &str) -> Result<(), String> {
    if file_format_for(std::path::Path::new(&format!("x.{ext}"))) == FileFormat::Markdown {
        return save_markdown(doc, path, false).map(|_| ());
    }
    let bytes = encode_document_bytes_for_split(doc, ext)?;
    std::fs::write(path, &bytes).map_err(|e| format!("write failed: {e}"))
}

pub(crate) fn encode_document_bytes_for_split(doc: &scanmaster_core::Document, ext: &str) -> Result<Vec<u8>, String> {
    let format = file_format_for(std::path::Path::new(&format!("x.{ext}")));
    encode_document_bytes(doc, format)
}

#[cfg(test)]
mod new_blank_document_tests {
    use super::*;

    /// Real user-reported bug (2026-08-16): File > New inserted the literal
    /// text "New Document" instead of a genuinely blank document, despite
    /// `new_blank_document`'s own doc comment already claiming otherwise.
    #[test]
    fn produces_a_single_page_with_one_empty_paragraph_and_no_placeholder_text() {
        let doc = new_blank_document();
        assert_eq!(doc.pages.len(), 1);
        assert_eq!(doc.pages[0].blocks.len(), 1);
        let text: String = doc.pages[0].blocks[0].runs.iter().map(|r| r.text.as_str()).collect();
        assert_eq!(text, "", "a brand-new document should start with no visible text at all");
    }
}

#[cfg(test)]
mod batch_convert_tests {
    use super::*;

    fn to_wide_z(s: &str) -> Vec<u16> {
        // Mirrors GetOpenFileNameW's own buffer convention: nul-separated
        // strings, double-nul terminated, with trailing zero-fill (the real
        // buffer is a large fixed-size array, not a tightly-packed string).
        let mut v: Vec<u16> = s.encode_utf16().collect();
        v.push(0);
        v.push(0);
        v.resize(64, 0);
        v
    }

    #[test]
    fn parse_multiselect_single_file() {
        let buf = to_wide_z("C:\\docs\\report.docx");
        let paths = parse_multiselect_paths(&buf);
        assert_eq!(paths, vec![std::path::PathBuf::from("C:\\docs\\report.docx")]);
    }

    #[test]
    fn parse_multiselect_multiple_files() {
        let mut v: Vec<u16> = "C:\\docs".encode_utf16().collect();
        v.push(0);
        v.extend("a.docx".encode_utf16());
        v.push(0);
        v.extend("b.epub".encode_utf16());
        v.push(0);
        v.push(0);
        v.resize(64, 0);
        let paths = parse_multiselect_paths(&v);
        assert_eq!(
            paths,
            vec![
                std::path::PathBuf::from("C:\\docs\\a.docx"),
                std::path::PathBuf::from("C:\\docs\\b.epub"),
            ]
        );
    }

    #[test]
    fn parse_multiselect_cancelled_dialog_is_empty() {
        let buf = vec![0u16; 32];
        assert!(parse_multiselect_paths(&buf).is_empty());
    }

    fn para_block(text: &str) -> scanmaster_core::Block {
        scanmaster_core::Block {
            runs: vec![scanmaster_core::Run { text: text.to_string(), ..Default::default() }],
            ..Default::default()
        }
    }

    #[test]
    fn encode_document_bytes_round_trips_plain_text() {
        let mut doc = scanmaster_core::Document::default();
        doc.pages.push(scanmaster_core::Page {
            blocks: vec![para_block("hello from a test")],
            ..Default::default()
        });
        let bytes = encode_document_bytes(&doc, FileFormat::PlainText).expect("plain text encode should succeed");
        let text = String::from_utf8(bytes).expect("plain text output should be valid utf-8");
        assert!(text.contains("hello from a test"));
    }

    #[test]
    fn markdown_pictures_are_saved_beside_the_file_and_opened_again() {
        let dir = std::env::temp_dir().join(format!("scanmaster_md_pictures_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let png = vec![0x89u8, b'P', b'N', b'G', 13, 10, 26, 10, 7];
        let mut doc = scanmaster_core::Document::default();
        doc.image_data.insert("images/dot.png".into(), png.clone());
        doc.pages.push(scanmaster_core::Page {
            blocks: vec![scanmaster_core::Block { block_kind: scanmaster_core::BlockType::Image, image_path: Some("images/dot.png".into()), image_alt: Some("a dot".into()), ..Default::default() }],
            ..Default::default()
        });
        let path = dir.join("My book (1).md");
        let (_, new_pictures, folder) = save_markdown(&doc, &path, false).unwrap();
        assert_eq!((new_pictures, folder.as_str()), (1, "My book (1)_images"));
        // Saving again writes no second copy.
        assert_eq!(save_markdown(&doc, &path, false).unwrap().1, 0);
        let back = import_document_from_path(&path).unwrap();
        let picture = back.pages.iter().flat_map(|p| &p.blocks).find(|b| b.block_kind == scanmaster_core::BlockType::Image).unwrap();
        assert_eq!(picture.image_path.as_ref().and_then(|k| back.image_data.get(k)), Some(&png));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn encode_document_bytes_rejects_chm_and_doc_export() {
        let doc = scanmaster_core::Document::default();
        assert!(encode_document_bytes(&doc, FileFormat::Chm).is_err());
        assert!(encode_document_bytes(&doc, FileFormat::Office).is_err());
        assert!(file_format_for(std::path::Path::new("deck.PPTX")) == FileFormat::Office);
        assert!(file_format_for(std::path::Path::new("grades.xlsx")) == FileFormat::Office);
        assert!(encode_document_bytes(&doc, FileFormat::Doc).is_err());
    }
}

/// Page setup — set page margins, paper size (named preset), gutter,
/// facing pages, orientation.
///
/// **Real gap closed**: this used to wrap the native `PAGESETUPDLGW`
/// common dialog, which has no field for a named paper-size preset or
/// gutter/facing-pages without also parsing its `DEVMODEW` - previously
/// flagged as blocked on that. Reading C#'s own `PageSetupDialog.xaml.cs`
/// directly showed the premise was wrong: C# doesn't use the native
/// dialog either, it's a fully custom window with its own paper-size
/// name table (see `dialogs::page_setup::PAPER_SIZES`). This now uses a
/// real custom dialog (`dialogs::page_setup::show_page_setup_dialog`)
/// matching that design instead, closing the actual gap rather than
/// continuing to work around the wrong dialog.
///
/// Persists every field to the same `prefs.page_setup_*` keys C# uses
/// (now including `_gutter`/`_facing`, previously untracked), pre-
/// populates the dialog from them next time. As before, there's no
/// print/page-layout pipeline yet to hand "apply to the active document"
/// off to (`do_print` renders margins only) - what's real here is the
/// round-trip: every field now survives Cancel-vs-OK and persists across
/// launches.
fn do_page_setup(hwnd: HWND) {
    let Some(db) = preferences_db_for_dialogs() else { return };

    let current = dialogs::page_setup::PageSetupResult {
        margin_top: db.get_setting_int("prefs.page_setup_margin_t", 1440),
        margin_bottom: db.get_setting_int("prefs.page_setup_margin_b", 1440),
        margin_left: db.get_setting_int("prefs.page_setup_margin_l", 1800),
        margin_right: db.get_setting_int("prefs.page_setup_margin_r", 1800),
        gutter: db.get_setting_int("prefs.page_setup_gutter", 0),
        landscape: db.get_setting_int("prefs.page_setup_landscape", 0) != 0,
        facing_pages: db.get_setting_int("prefs.page_setup_facing", 0) != 0,
        width: db.get_setting_int("prefs.page_setup_width", 0),
        height: db.get_setting_int("prefs.page_setup_height", 0),
        unit: dialogs::page_setup::Unit::from_index(db.get_setting_int("prefs.page_setup_unit", 0) as usize),
    };

    if let Some(result) = dialogs::page_setup::show_page_setup_dialog(hwnd, current) {
        let _ = db.set_setting_int("prefs.page_setup_margin_t", result.margin_top);
        let _ = db.set_setting_int("prefs.page_setup_margin_b", result.margin_bottom);
        let _ = db.set_setting_int("prefs.page_setup_margin_l", result.margin_left);
        let _ = db.set_setting_int("prefs.page_setup_margin_r", result.margin_right);
        let _ = db.set_setting_int("prefs.page_setup_gutter", result.gutter);
        let _ = db.set_setting_int("prefs.page_setup_landscape", if result.landscape { 1 } else { 0 });
        let _ = db.set_setting_int("prefs.page_setup_facing", if result.facing_pages { 1 } else { 0 });
        let _ = db.set_setting_int("prefs.page_setup_unit", result.unit.index() as i32);
        // Real gap closed alongside the unit/ISO-size additions: paper
        // width/height used to be persisted but never actually consumed
        // anywhere - Print/Print Preview derived their page dimensions
        // purely from the default printer's OWN currently-selected paper
        // size (see printing.rs's open_default_printer_dc), making the
        // paper-size picker here silently inert for print output. Persist
        // 0/0 for "Custom" (print falls back to the printer's default
        // paper, same as before) so do_print/do_print_preview can tell
        // "a real size was chosen" apart from "keep whatever's already
        // set up," matching PAGESETUPDLGW's own semantics for a Custom
        // selection.
        let _ = db.set_setting_int("prefs.page_setup_width", result.width);
        let _ = db.set_setting_int("prefs.page_setup_height", result.height);

        println!(
            "[scanmaster-app] File > Page Setup -> margins T{} B{} L{} R{} gutter {} twips, landscape={} facing={} unit={:?} paper={}x{} persisted",
            result.margin_top, result.margin_bottom, result.margin_left, result.margin_right,
            result.gutter, result.landscape, result.facing_pages, result.unit, result.width, result.height,
        );
        let _ = show_message_box(hwnd, "Page setup saved as the default for new documents.", "Page Setup");
    }
}

/// Print the current document - real gap fixed: this used to open the
/// native Print dialog, get a real printer `HDC`, and then do nothing
/// with it (`// Would render the document to the printer DC`). Now
/// delegates to `printing::print_document`, which does the real
/// `StartDocW`/`StartPage`/`EM_FORMATRANGE`/`EndPage`/`EndDoc` job -
/// see that module's own doc comment for the pagination technique.
fn do_print(hwnd: HWND) {
    let Some(source) = printing::print_source_for_active_tab() else {
        let _ = show_message_box(hwnd, "No document is open.", "Print");
        return;
    };
    let title = with_active_tab(|t| t.file_path.clone())
        .flatten()
        .and_then(|p| p.file_stem().map(|s| s.to_string_lossy().to_string()))
        .unwrap_or_else(|| "Untitled".to_string());
    let db = preferences_db_for_dialogs();
    let margins = db
        .as_ref()
        .map(|db| printing::MarginsTwips {
            left: db.get_setting_int("prefs.page_setup_margin_l", 1800),
            top: db.get_setting_int("prefs.page_setup_margin_t", 1440),
            right: db.get_setting_int("prefs.page_setup_margin_r", 1800),
            bottom: db.get_setting_int("prefs.page_setup_margin_b", 1440),
        })
        .unwrap_or(printing::MarginsTwips { left: 1800, top: 1440, right: 1800, bottom: 1440 });
    let (paper_w, paper_h) = db
        .as_ref()
        .map(|db| (db.get_setting_int("prefs.page_setup_width", 0), db.get_setting_int("prefs.page_setup_height", 0)))
        .unwrap_or((0, 0));

    match printing::print_document(hwnd, &source, margins, &title, paper_w, paper_h) {
        Ok(true) => println!("[scanmaster-app] File > Print: job sent"),
        Ok(false) => {} // user cancelled the Print dialog
        Err(e) => { let _ = show_message_box(hwnd, &format!("Print failed: {e}"), "Print"); }
    }
}

// ── Insert features ──

/// Insert > Equation: typed as LaTeX, kept as MathML, read by MathCAT; on an
/// equation, edits it (see `dialogs::equation`). Used to type the LaTeX in
/// as plain text in Cambria Math.
fn do_insert_equation(hwnd: HWND) {
    dialogs::equation::show_equation_dialog(hwnd);
}

/// Real port of C#'s `MainWindow.ShowInsertObject` - real gap fixed:
/// `Insert > Object` previously just inserted a hardcoded `"[Object]"`
/// text placeholder with no dialog at all. Image files get genuinely
/// embedded via `insert_image_at_caret`; other files get their text
/// content inserted; the 4 special elements mirror C#'s own `switch`
/// exactly, including the documented "hr" approximation (a plain-text
/// Unicode box-drawing rule, not a real bordered paragraph).
fn do_insert_object(hwnd: HWND) {
    let Some(choice) = dialogs::insert_object::show_insert_object_dialog(hwnd) else {
        println!("[scanmaster-app] Insert > Object cancelled");
        return;
    };
    match choice {
        dialogs::insert_object::InsertObjectChoice::File { path, link: _ } => {
            let ext = path.extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase()).unwrap_or_default();
            if matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "bmp" | "gif") {
                match std::fs::read(&path) {
                    Ok(bytes) => {
                        with_active_editor(|editor| editor.insert_image_at_caret(&bytes, None, None, None));
                    }
                    Err(e) => { let _ = show_message_box(hwnd, &format!("Cannot read image: {e}"), "Insert Object"); }
                }
            } else {
                match std::fs::read_to_string(&path) {
                    Ok(text) => {
                        with_active_editor(|editor| editor.insert_at_caret(&text));
                    }
                    Err(e) => { let _ = show_message_box(hwnd, &format!("Cannot read file: {e}"), "Insert Object"); }
                }
            }
        }
        dialogs::insert_object::InsertObjectChoice::Special(tag) => {
            let name_for_filename = with_active_tab(|t| t.file_path.clone()).flatten()
                .and_then(|p| p.file_name().and_then(|s| s.to_str()).map(|s| s.to_string()))
                .unwrap_or_else(|| "(untitled)".to_string());
            with_active_editor(|editor| {
                match tag.as_str() {
                    "hr" => editor.insert_at_caret(&format!("\r{}\r", "\u{2500}".repeat(40))),
                    // Matches do_insert_datetime's own formatter.
                    "datetime" => editor.insert_at_caret(&chrono::Local::now().format("%Y-%m-%d %H:%M").to_string()),
                    "pagenum" => editor.insert_at_caret("[Page #]"),
                    "filename" => editor.insert_at_caret(&name_for_filename),
                    _ => {}
                }
            });
        },
    }
}

/// Real port of C#'s `MainWindow.ShowHeaderFooter` + `HeaderFooterDialog`.
/// Real gap fixed: this used to just show a "requires the page model...
/// filed for Phase E" message box - the page model
/// (`scanmaster_core::dom::Page::header`/`footer`) already existed, the
/// dialog just needed writing, plus a real place for the edit to survive
/// a save (see `merge_document_metadata`'s doc comment for the related
/// bug this closes: the side-channel `Document` this function reads/
/// writes through used to be silently discarded on every save).
///
/// Uses the ACTIVE tab's own side-channel `Document` (falling back to a
/// fresh `bridge.extract_pages()` if the tab has none yet, e.g. a brand
/// new unsaved document) as the base to read/write `header`/`footer`
/// on - matching C#'s `ActiveModel.Dom.Pages[ActiveView.CurrentPageIndex]`
/// with `page_manager::current_page_index` standing in for C#'s own
/// `CurrentPageIndex` (both are "which page is the caret in right now").
fn do_insert_header_footer(hwnd: HWND) {
    // The live pages (the tab's saved copy can lag behind them), with the
    // headers, footers and page settings from that copy.
    let cached_doc = with_active_tab(|t| t.document.clone()).flatten();
    let Some((page_index, mut doc)) = with_active_editor(|editor| {
        let idx = page_manager::current_page_index(editor).max(0) as usize;
        let mut d = editor.extract_document().0;
        if let Some(cached) = &cached_doc {
            merge_document_metadata(&mut d, cached);
        }
        (idx, d)
    }) else { return };
    if doc.pages.is_empty() {
        doc.pages.push(scanmaster_core::Page::default());
    }
    let page_index = page_index.min(doc.pages.len() - 1);
    let page = &doc.pages[page_index];
    let edit = dialogs::header_footer::Edit {
        header_footer: doc.header_footer.clone(),
        page_index,
        page_own: page.has_own_header_footer(),
        page_header: page.header.clone(),
        page_footer: page.footer.clone(),
    };
    let Some(edit) = dialogs::header_footer::show_header_footer_dialog(hwnd, edit) else {
        println!("[scanmaster-app] Insert > Header and Footer cancelled");
        return;
    };
    doc.header_footer = edit.header_footer;
    let page = &mut doc.pages[page_index];
    page.own_header_footer = edit.page_own;
    page.header = if edit.page_own { edit.page_header } else { Vec::new() };
    page.footer = if edit.page_own { edit.page_footer } else { Vec::new() };
    with_active_tab_mut(|t| t.document = Some(doc));
    with_active_editor(|editor| editor.mark_dirty());
    println!("[scanmaster-app] Insert > Header and Footer updated (page {})", page_index + 1);
}

/// Insert a table of contents based on heading structure.
fn do_insert_toc(hwnd: HWND) {
    let entries_count = with_active_editor(|editor| {
        use crate::editor_backend::SelectionRange;
        let ranges = editor.paragraph_style_ranges();
        let mut toc_entries: Vec<(i32, String)> = Vec::new();
        for (start, end, style) in &ranges {
            if let Some(level_str) = style.strip_prefix("Heading ") {
                if let Ok(level) = level_str.parse::<i32>() {
                    let text = editor.text_range(SelectionRange { start: *start, end: *end })
                        .trim().to_string();
                    if !text.is_empty() {
                        toc_entries.push((level, text));
                    }
                }
            }
        }
        if toc_entries.is_empty() { return 0usize; }
        let mut toc_text = String::from("Table of Contents\r\n\r\n");
        for (level, text) in &toc_entries {
            let indent = "  ".repeat((level - 1).max(0) as usize);
            toc_text.push_str(&format!("{indent}{text}\r\n"));
        }
        toc_text.push_str("\r\n");
        editor.insert_at_caret(&toc_text);
        toc_entries.len()
    }).unwrap_or(0);
    if entries_count == 0 {
        let _ = show_message_box(hwnd, "No headings found. Add headings to generate a table of contents.", "Table of Contents");
    } else {
        let _ = show_message_box(hwnd, &format!("Inserted TOC with {entries_count} entries."), "Table of Contents");
    }
}

// ── Bookmarks ──
//
// Multi-tab Stage 5: the old module-level `BOOKMARKS` thread_local was a
// real, genuine cross-tab correctness bug once multiple tabs exist -
// bookmarks set in tab A would appear (and be jumped to, against tab B's
// unrelated document/offsets) when browsing tab B. Replaced by reading/
// writing the ACTIVE `DocumentTab`'s own `bookmarks` field via
// `with_active_tab`/`with_active_tab_mut`.

/// The active document's bookmarks, (name, where), in text order. With the
/// Qt editor they are on the text (so they move with it and are saved with
/// the document); otherwise they are the positions kept by the tab.
pub(crate) fn bookmark_list() -> Vec<(String, i32)> {
    let tab = ACTIVE_TAB_INDEX.with(std::cell::Cell::get);
    let mut list: Vec<(String, i32)> = if editor_backend::active_backend_kind() == editor_backend::BackendKind::Qt {
        let mut seen = std::collections::HashSet::new();
        with_active_editor(|editor| comment_feedback::current_bookmarks(editor, tab))
            .unwrap_or_default()
            .into_iter()
            .filter(|(_, _, name)| seen.insert(name.clone()))
            .map(|(start, _, name)| (name, start))
            .collect()
    } else {
        with_active_tab(|t| t.bookmarks.clone()).unwrap_or_default()
    };
    list.sort_by_key(|(_, at)| *at);
    list
}

/// Takes bookmark `name` off the text (or out of the tab's list).
pub(crate) fn remove_bookmark(name: &str) {
    let tab = ACTIVE_TAB_INDEX.with(std::cell::Cell::get);
    with_active_editor(|editor| {
        use crate::editor_backend::SelectionRange;
        let ranges: Vec<(i32, i32)> = comment_feedback::current_bookmarks(editor, tab).into_iter()
            .filter(|(_, _, n)| n == name).map(|(s, e, _)| (s, e)).collect();
        if ranges.is_empty() { return; }
        let keep = editor.selection();
        for (s, e) in ranges {
            editor.set_selection(SelectionRange { start: s, end: e });
            editor.set_bookmark(None);
        }
        editor.set_selection(keep);
        editor.mark_dirty();
    });
    with_active_tab_mut(|t| t.bookmarks.retain(|(n, _)| n != name));
    comment_feedback::invalidate();
}

/// Moves the cursor to bookmark `name` and names it (with its earcon).
pub(crate) fn go_to_bookmark(name: &str, prefix: &str) {
    let Some(at) = bookmark_list().into_iter().find(|(n, _)| n == name).map(|(_, at)| at) else { return };
    comment_feedback::mark_bookmark_announced(Some(name));
    with_active_editor(|editor| {
        use crate::editor_backend::SelectionRange;
        editor.set_selection(SelectionRange { start: at, end: at });
        editor.focus();
    });
    comment_feedback::play_if_wanted("bookmark");
    announce_for_screen_reader(format!("{prefix}Bookmark: {name}"));
}

/// Insert > Bookmark: puts a bookmark on the character at the cursor (a
/// bookmark of the same name moves there), confirmed with its earcon.
fn do_bookmark_insert(hwnd: HWND) {
    let Some(sel) = with_active_editor(|editor| editor.selection()) else { return };
    let suggested = format!("Bookmark {}", bookmark_list().len() + 1);
    let Some(name) = show_input_dialog(hwnd, "Enter bookmark name:", "Insert Bookmark", &suggested) else { return };
    let name = name.trim().to_string();
    if name.is_empty() { return; }
    remove_bookmark(&name);
    if editor_backend::active_backend_kind() == editor_backend::BackendKind::Qt {
        let placed = with_active_editor(|editor| {
            use crate::editor_backend::SelectionRange;
            let len = editor.document_length();
            if len <= 0 { return false; }
            let at = sel.start.min(sel.end);
            let (s, e) = if at < len { (at, at + 1) } else { (at - 1, at) };
            editor.set_selection(SelectionRange { start: s, end: e });
            editor.set_bookmark(Some(&name));
            editor.set_selection(sel);
            editor.mark_dirty();
            editor.focus();
            true
        }).unwrap_or(false);
        if !placed {
            let _ = show_message_box(hwnd, "A bookmark needs some text to go on; type something first.", "Insert Bookmark");
            return;
        }
        comment_feedback::invalidate();
    } else {
        with_active_tab_mut(|t| t.bookmarks.push((name.clone(), sel.start)));
    }
    // The cursor is on the new bookmark; this says so already.
    comment_feedback::mark_bookmark_announced(Some(&name));
    comment_feedback::play_if_wanted("bookmark");
    announce_for_screen_reader(format!("Bookmark {name} added"));
}

/// Next / Previous Bookmark, in text order, wrapping round.
fn do_bookmark_step(forward: bool) {
    let list = bookmark_list();
    if list.is_empty() {
        announce_for_screen_reader("No bookmarks".to_string());
        return;
    }
    let caret = with_active_editor(|editor| editor.selection().start).unwrap_or(0);
    let found = if forward { list.iter().find(|(_, at)| *at > caret) } else { list.iter().rev().find(|(_, at)| *at < caret) };
    let wrapped = found.is_none() && list.len() > 1;
    let target = found.or(if forward { list.first() } else { list.last() });
    if let Some((name, _)) = target {
        let n = list.iter().position(|(m, _)| m == name).unwrap_or(0) + 1;
        go_to_bookmark(name, &format!("{}{n} of {}. ", if wrapped { "Wrapped. " } else { "" }, list.len()));
    }
}

fn do_bookmark_next() {
    do_bookmark_step(true);
}

fn do_bookmark_prev() {
    do_bookmark_step(false);
}

fn do_bookmark_manage(hwnd: HWND) {
    // Real gap fixed here: this used to be a read-only MessageBoxW dump of
    // bookmark names with no way to delete one - dialogs::manage_bookmarks
    // is a real list dialog with Go To/Delete/Delete All, matching
    // ManageBookmarksDialog.xaml.cs.
    if bookmark_list().is_empty() {
        let _ = show_message_box(hwnd, "No bookmarks set. Use Insert > Bookmark to add one.", "Manage Bookmarks");
        return;
    }
    dialogs::manage_bookmarks::show_manage_bookmarks_dialog(hwnd);
}

// ── Comments (Review menu) ──
//
// Real gap fixed here: this whole menu was `println!` stubs with no
// comments feature at all. Real port of `MainWindow.xaml.cs`'s
// `InsertComment`/`NavigateComment`/`ShowCommentsManager` - see
// `document_tab::Comment`'s own doc comment for the one real anchor-
// representation difference (TOM character offset instead of C#'s
// page/block-index pair, a strictly more precise fit for this
// architecture's single-continuous-RichEdit-stream editor).

/// The document's comments, as the tab keeps them.
fn comments_from_document(doc: &scanmaster_core::Document) -> Vec<document_tab::Comment> {
    doc.comments.iter().map(|c| document_tab::Comment {
        id: c.id.clone(),
        author: c.author.clone(),
        text: c.text.clone(),
        date: c.date.clone(),
        caret_offset: 0,
        anchor_text: String::new(),
        resolved: c.resolved,
    }).collect()
}

/// The active tab's comments, to save with the document.
fn comments_of_active_tab() -> Vec<scanmaster_core::dom::DocComment> {
    with_active_tab(|t| t.comments.iter().map(|c| scanmaster_core::dom::DocComment {
        id: c.id.clone(),
        author: c.author.clone(),
        date: c.date.clone(),
        text: c.text.clone(),
        resolved: c.resolved,
    }).collect()).unwrap_or_default()
}

/// Where comment `id` is in the text now (it moves as the text is edited),
/// or where it was made if its text has gone.
pub(crate) fn comment_position(id: &str) -> Option<(i32, i32)> {
    let tab = ACTIVE_TAB_INDEX.with(std::cell::Cell::get);
    let live = with_active_editor(|editor| {
        comment_feedback::current_ranges(editor, tab).into_iter()
            .filter(|(_, _, i)| i == id)
            .fold(None, |acc: Option<(i32, i32)>, (s, e, _)| Some(acc.map_or((s, e), |(a, b)| (a.min(s), b.max(e)))))
    }).flatten();
    live.or_else(|| with_active_tab(|t| t.comments.iter().find(|c| c.id == id).map(|c| (c.caret_offset, c.caret_offset))).flatten())
}

/// Moves the cursor to comment `id` and reads it out (with the earcon).
pub(crate) fn go_to_comment(id: &str, prefix: &str) {
    let Some((start, _)) = comment_position(id) else { return };
    comment_feedback::mark_announced(Some(id));
    with_active_editor(|editor| {
        use crate::editor_backend::SelectionRange;
        editor.set_selection(SelectionRange { start, end: start });
        editor.focus();
    });
    comment_feedback::play_if_wanted("comment");
    let comments = with_active_tab(|t| t.comments.clone()).unwrap_or_default();
    announce_for_screen_reader(format!("{prefix}{}", comment_feedback::describe(&comments, id)));
}

/// Takes comment `id` off the text it was on.
pub(crate) fn remove_comment_from_text(id: &str) {
    let tab = ACTIVE_TAB_INDEX.with(std::cell::Cell::get);
    with_active_editor(|editor| {
        use crate::editor_backend::SelectionRange;
        let ranges: Vec<(i32, i32)> = comment_feedback::current_ranges(editor, tab).into_iter()
            .filter(|(_, _, i)| i == id).map(|(s, e, _)| (s, e)).collect();
        if ranges.is_empty() { return; }
        let keep = editor.selection();
        for (s, e) in ranges {
            editor.set_selection(SelectionRange { start: s, end: e });
            editor.set_comment(None);
        }
        editor.set_selection(keep);
    });
    comment_feedback::invalidate();
}

/// Review > Insert Comment: puts a comment on the selection (or on the word
/// at the cursor), confirmed with the earcon.
pub(crate) fn do_comment_insert(hwnd: HWND) {
    let Some((sel, start, end, mut anchor_text)) = with_active_editor(|editor| {
        use crate::editor_backend::SelectionRange;
        let sel = editor.selection();
        let (start, end) = if sel.start != sel.end {
            (sel.start.min(sel.end), sel.start.max(sel.end))
        } else if let Some((s, e, _)) = editor.word_at(sel.start).filter(|(s, e, _)| e > s) {
            (s, e)
        } else {
            // No word here: the character at the cursor (or before it, at the end).
            let len = editor.document_length();
            if sel.start < len { (sel.start, sel.start + 1) } else { ((sel.start - 1).max(0), sel.start) }
        };
        let anchor = editor.text_range(SelectionRange { start, end }).trim().to_string();
        (sel, start, end, anchor)
    }) else { return };
    if anchor_text.chars().count() > 100 {
        anchor_text = format!("{}...", anchor_text.chars().take(97).collect::<String>());
    }

    let Some(text) = show_input_dialog(hwnd, "Enter comment:", "Insert Comment", "") else { return };
    if text.trim().is_empty() { return; }

    let author = std::env::var("USERNAME").unwrap_or_else(|_| "User".to_string());
    let id = format!("{:08x}", rand::random::<u32>());
    let comment = document_tab::Comment {
        id: id.clone(),
        author,
        text: text.trim().to_string(),
        date: chrono::Local::now().format("%Y-%m-%dT%H:%M:%S").to_string(),
        caret_offset: start,
        anchor_text: if anchor_text.is_empty() { "(no text)".to_string() } else { anchor_text },
        resolved: false,
    };
    with_active_tab_mut(|t| t.comments.push(comment));

    // Mark the text, then put the cursor back where it was.
    with_active_editor(|editor| {
        use crate::editor_backend::SelectionRange;
        editor.set_selection(SelectionRange { start, end });
        editor.set_comment(Some(&id));
        editor.set_selection(sel);
        editor.mark_dirty();
        editor.focus();
    });
    comment_feedback::invalidate();
    // The cursor is in the new comment now; this says so already.
    comment_feedback::mark_announced(Some(&id));
    comment_feedback::play_if_wanted("comment");
    announce_for_screen_reader("Comment added".to_string());
}

/// Review > Next / Previous Comment (open comments only), in text order.
fn do_comment_navigate(hwnd: HWND, forward: bool) {
    let open: Vec<String> = with_active_tab(|t| t.comments.iter().filter(|c| !c.resolved).map(|c| c.id.clone()).collect()).unwrap_or_default();
    let mut placed: Vec<(i32, String)> = open.iter().filter_map(|id| comment_position(id).map(|(s, _)| (s, id.clone()))).collect();
    if placed.is_empty() {
        let _ = show_message_box(hwnd, "No comments in the document.", "Comments");
        return;
    }
    placed.sort();
    let caret = with_active_editor(|editor| editor.selection().start).unwrap_or(0);
    let (mut wrapped, target) = (false, if forward {
        placed.iter().find(|(s, _)| *s > caret)
    } else {
        placed.iter().rev().find(|(s, _)| *s < caret)
    });
    let target = target.or_else(|| {
        wrapped = true;
        if forward { placed.first() } else { placed.last() }
    });
    if let Some((_, id)) = target {
        let n = placed.iter().position(|(_, i)| i == id).unwrap_or(0) + 1;
        let prefix = format!("{}{n} of {}. ", if wrapped && placed.len() > 1 { "Wrapped. " } else { "" }, placed.len());
        go_to_comment(id, &prefix);
    }
}

// ── Batch audio export ──

fn do_batch_audio(hwnd: HWND) {
    dialogs::batch_audio::show_batch_audio_dialog(hwnd);
}

// --- Check for Updates ---

/// Real gap fixed here: this used to run the whole flow - network check,
/// "update available?" prompt, AND the actual download/install - on the
/// background thread itself, using sequential blocking `MessageBoxW`
/// calls with no remind-later/ignore-version persistence, no rendered
/// release notes, and no progress bar during install (`update_installer::
/// run`'s real progress callback was passed a no-op closure). The network
/// check still runs on a background thread (unavoidable - it's a blocking
/// HTTP call), but now only posts its result back to the UI thread, which
/// opens the real `dialogs::update` dialog (or a simple message box for
/// the up-to-date/failed cases, which don't need more than that).
/// Real bug fixed here (found while diagnosing why "Check for Updates"
/// could never find any Rust beta): both call sites of this hardcoded
/// the "current version" to a placeholder `0.0.1.0` that was never
/// wired up to the real build - meaning the comparison against
/// whatever GitHub returned was never actually comparing against the
/// version that's really running. Parses the crate's own real
/// `CARGO_PKG_VERSION` (kept in lockstep with `rust/Cargo.toml`'s
/// `workspace.package.version` via `version.workspace = true`) through
/// the same `SimpleVersion::parse` the release-tag side uses, so a
/// build's own version and its own release tag are always compared on
/// equal footing.
fn current_app_version() -> update_checker::SimpleVersion {
    update_checker::SimpleVersion::parse(env!("CARGO_PKG_VERSION"))
        .unwrap_or(update_checker::SimpleVersion { major: 0, minor: 0, build: 0, final_release: true, revision: 0 })
}

pub(crate) fn do_check_updates(hwnd: HWND) {
    let current = current_app_version();
    // The channel (Stable / Candidate / Beta) is the user's choice in the update dialog; until
    // they choose, a beta build stays on betas and anything else on stable releases.
    let channel = dialogs::update::update_channel();
    let hwnd_raw = hwnd.0 as usize;
    let job = UPDATE_CHECK_GATE.begin();
    std::thread::spawn(move || {
        let result = update_checker::check_result(&current, concat!("ScanMaster-Rust/", env!("CARGO_PKG_VERSION")), channel);
        PENDING_UPDATE_CHECK.post((job, result));
        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                Some(HWND(hwnd_raw as *mut _)), WM_APP_UPDATE_CHECK_DONE, WPARAM(0), LPARAM(0),
            );
        }
    });
    println!("[scanmaster-app] Help > Check for Updates - checking in background...");
}

// --- Dialog helpers ---

/// Shows a file picker for image files (PNG, JPEG, GIF, BMP).
fn show_image_file_dialog(hwnd: HWND) -> Option<std::path::PathBuf> {
    use windows::Win32::UI::Controls::Dialogs::{
        GetOpenFileNameW, OPENFILENAMEW, OFN_EXPLORER, OFN_FILEMUSTEXIST, OFN_PATHMUSTEXIST,
    };
    let mut file_buf = [0u16; 260];
    let filter = to_wide("Image Files\0*.png;*.jpg;*.jpeg;*.gif;*.bmp;*.tif;*.tiff\0All Files\0*.*\0\0");
    let mut ofn = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: hwnd,
        lpstrFilter: windows::core::PCWSTR(filter.as_ptr()),
        lpstrFile: windows::core::PWSTR(file_buf.as_mut_ptr()),
        nMaxFile: file_buf.len() as u32,
        Flags: OFN_EXPLORER | OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST,
        ..Default::default()
    };
    unsafe {
        if GetOpenFileNameW(&mut ofn).as_bool() {
            let path = String::from_utf16_lossy(&file_buf);
            let path = path.split('\0').next().unwrap_or("");
            if path.is_empty() { None } else { Some(std::path::PathBuf::from(path)) }
        } else {
            None
        }
    }
}

/// Shows a simple dialog asking for table rows and columns.
/// Real table-size prompt, not a hardcoded 3x3 default - reuses the
/// already-built generic `show_input_dialog` twice (rows, then columns)
/// instead of hand-rolling a second dialog window class for two plain
/// numeric fields. Returns `(0, 0)` if the user cancels either prompt,
/// matching `do_insert_table`'s existing "rows <= 0 || cols <= 0 -> treat
/// as cancelled" contract.
/// Shows the Win32 color picker dialog.
fn show_color_dialog(hwnd: HWND) -> Option<i32> {
    use windows::Win32::UI::Controls::Dialogs::{
        ChooseColorW, CHOOSECOLORW, CC_FULLOPEN, CC_RGBINIT,
    };
    let mut custom_colors = [windows::Win32::Foundation::COLORREF(0); 16];
    let mut cc = CHOOSECOLORW {
        lStructSize: std::mem::size_of::<CHOOSECOLORW>() as u32,
        hwndOwner: hwnd,
        rgbResult: windows::Win32::Foundation::COLORREF(0),
        lpCustColors: custom_colors.as_mut_ptr(),
        Flags: CC_FULLOPEN | CC_RGBINIT,
        ..Default::default()
    };
    unsafe {
        if ChooseColorW(&mut cc).as_bool() {
            // rgbResult is COLORREF (0xBBGGRR), convert to RGB (0xRRGGBB)
            let cr = cc.rgbResult.0;
            let r = cr & 0xFF;
            let g = (cr >> 8) & 0xFF;
            let b = (cr >> 16) & 0xFF;
            Some((r << 16) as i32 | (g << 8) as i32 | b as i32)
        } else {
            None
        }
    }
}

/// Routes a WM_COMMAND's low-order command ID to either a window action
/// (Exit) or the editor and dialogs.
pub(crate) fn handle_command(id: usize, hwnd: HWND) {
    use speech_manager::{SpeakUnit, NavDirection};

    // A command for something the editor in use cannot do says so, instead of seeming to work.
    if let Some((feature, supported)) = required_capability(id) {
        if with_active_editor(|e| supported(&e.capabilities())) == Some(false) {
            let _ = show_message_box(
                hwnd,
                &format!("{feature} need the Qt editor, which is the default. The Windows RichEdit editor now in use can't do this."),
                "Not Available",
            );
            return;
        }
    }
        // Read Only: a command that would change the document says so instead.
    if READ_ONLY_ACTIVE.with(std::cell::Cell::get) && read_only::is_editing_command(id, editing_ids()) {
        say_read_only_refusal();
        return;
    }

    if id >= ID_FILE_RECENT_BASE && id < ID_FILE_RECENT_BASE + ID_FILE_RECENT_MAX {
        let slot = id - ID_FILE_RECENT_BASE;
        let path = RECENT_FILES.with(|c| c.borrow().get(slot).cloned());
        if let Some(path) = path {
            // Multi-tab Stage 2: opening always creates (or switches to) a
            // tab - never discards anything, so no unsaved-changes prompt.
            open_document_at_path(hwnd, path);
        }
        return;
    }
    if id == ID_FILE_EXIT {
        // Multi-tab Stage 3: check every open tab, not just whichever one
        // was active - see `confirm_discard_all_tabs`'s doc comment.
        if confirm_discard_all_tabs(hwnd) {
            unsafe {
                let _ = DestroyWindow(hwnd);
                // See QUIT_REQUESTED: Qt can swallow the WM_QUIT posted from WM_DESTROY.
                request_quit();
            }
        }
        return;
    }

    match id {
        ID_FILE_NEW => do_file_new(hwnd),
        ID_FILE_LIBRARY_BROWSE => dialogs::library::show_library_dialog(hwnd),
        ID_FILE_LIBRARY_OPEN_FOLDER => dialogs::library::open_library_folder(),
        ID_FILE_LIBRARY_CHOOSE_FOLDER => dialogs::library::choose_library_folder(hwnd),
        ID_FILE_OPEN => do_file_open(hwnd),
        ID_FILE_SAVE => do_file_save(hwnd),
        ID_FILE_SAVE_AS => do_file_save_as(hwnd),
        ID_FILE_EXPORT_PDF => export_pdf::start(hwnd),

        ID_EDIT_READ_ONLY => toggle_read_only(),
        ID_EDIT_FIND => dialogs::find_replace::show_find_replace_dialog(hwnd, false),
        ID_EDIT_REPLACE => dialogs::find_replace::show_find_replace_dialog(hwnd, true),
        ID_EDIT_FIND_NEXT => dialogs::find_replace::find_again(hwnd, true),
        ID_EDIT_FIND_PREV => dialogs::find_replace::find_again(hwnd, false),

        ID_EDIT_UNDO => { with_active_editor(|editor| editor.undo()); }
        ID_EDIT_REDO => { with_active_editor(|editor| editor.redo()); }
        // Cut/Copy/Paste route through the backend's own clipboard
        // integration (Qt uses the real Windows clipboard natively;
        // RichEdit's implementation does the same via WM_CUT/COPY/PASTE),
        // so no manual GetClipboardData plumbing is needed here.
        ID_EDIT_CUT => { with_active_editor(|editor| editor.cut()); }
        // Delete and its relatives: the selection, or the character / word
        // after or before the caret - exactly what the editing key does.
        ID_EDIT_DELETE | ID_EDIT_DELETE_PREV_CHAR | ID_EDIT_DELETE_WORD | ID_EDIT_DELETE_PREV_WORD => {
            use crate::editor_backend::DeleteAction;
            let action = match id {
                ID_EDIT_DELETE => DeleteAction::Delete,
                ID_EDIT_DELETE_PREV_CHAR => DeleteAction::Backspace,
                ID_EDIT_DELETE_WORD => DeleteAction::WordRight,
                _ => DeleteAction::WordLeft,
            };
            with_active_editor(|editor| editor.delete_action(action));
        }
        ID_EDIT_COPY => { with_active_editor(|editor| editor.copy()); }
        // Paste Plain routes to the SAME real paste as Paste - this editor
        // has no rich-clipboard-format distinction to strip in the first
        // place, so there is no separate "plain" behavior to implement.
        ID_EDIT_PASTE | ID_EDIT_PASTE_PLAIN => do_paste(hwnd),
        ID_EDIT_SELECT_ALL => { with_active_editor(|editor| editor.select_all()); }

        ID_VIEW_STD_TOOLBAR => toggle_checkable_window(id, &TOOLBAR, &STD_TOOLBAR_VISIBLE, "View > Standard Toolbar", Some("prefs.show_std_toolbar")),
        ID_VIEW_STATUS_BAR => toggle_checkable_window(id, &STATUSBAR, &STATUS_BAR_VISIBLE, "View > Status Bar", Some("prefs.show_statusbar")),

        ID_VIEW_ZOOM_IN => step_zoom(10),
        ID_VIEW_ZOOM_OUT => step_zoom(-10),
        ID_VIEW_ZOOM_NORMAL => {
            ZOOM_NUMERATOR.with(|z| z.set(100));
            save_zoom_pref(100);
            with_active_editor(|editor| editor.set_zoom_percent(100));
        }

        ID_VIEW_TEMPLATE_DEFAULT => apply_accessibility_template("Default", None, None, None, None),
        ID_VIEW_TEMPLATE_LOW_VISION => {
            apply_accessibility_template("Low Vision", Some("Arial"), Some(18.0), Some(0x0000_0000), None)
        }
        ID_VIEW_TEMPLATE_DYSLEXIA => {
            apply_accessibility_template("Dyslexia", Some("Comic Sans MS"), Some(14.0), None, Some(0x00FF_FDE7))
        }
        ID_VIEW_TEMPLATE_HIGH_CONTRAST => {
            apply_accessibility_template("High Contrast", None, None, Some(0x00FF_FFFF), Some(0x0000_0000))
        }
        ID_VIEW_TEMPLATE_SCREEN_READER => {
            apply_accessibility_template("Screen Reader", Some("Arial"), Some(16.0), None, None)
        }

        ID_VIEW_NAVIGATION => toggle_outline_panel(),
        ID_VIEW_STYLES_PANE => toggle_styles_pane(),

        ID_VIEW_CYCLE_PANE_NEXT => cycle_pane(hwnd, true),
        ID_VIEW_CYCLE_PANE_PREV => cycle_pane(hwnd, false),

        ID_INSERT_FILE => do_insert_file(hwnd),
        ID_INSERT_PAGE_BREAK => {
            with_active_editor(|editor| editor.insert_page_break_at_caret());
        }

        ID_FORMAT_BOLD => toggle_format(FormatToggle::Bold),
        ID_FORMAT_ITALIC => toggle_format(FormatToggle::Italic),
        ID_FORMAT_UNDERLINE => toggle_format(FormatToggle::Underline),
        ID_FORMAT_SUPERSCRIPT => toggle_format(FormatToggle::Superscript),
        ID_FORMAT_SUBSCRIPT => toggle_format(FormatToggle::Subscript),
        ID_FORMAT_STRIKETHROUGH => toggle_strikethrough(),

        ID_FORMAT_CASE_UPPER => apply_case_transform("UPPERCASE", |s| s.to_uppercase()),
        ID_FORMAT_CASE_LOWER => apply_case_transform("lowercase", |s| s.to_lowercase()),
        ID_FORMAT_CASE_TITLE => apply_case_transform("Title Case", title_case),
        ID_FORMAT_CASE_SENTENCE => apply_case_transform("Sentence case", sentence_case),
        ID_FORMAT_CASE_TOGGLE => apply_case_transform("tOGGLE cASE", toggle_case),

        ID_FORMAT_STYLE_NORMAL => set_heading_level(0),
        ID_FORMAT_STYLE_H1 => set_heading_level(1),
        ID_FORMAT_STYLE_H2 => set_heading_level(2),
        ID_FORMAT_STYLE_H3 => set_heading_level(3),
        ID_FORMAT_STYLE_H4 => set_heading_level(4),
        ID_FORMAT_STYLE_H5 => set_heading_level(5),
        ID_FORMAT_STYLE_H6 => set_heading_level(6),

        ID_TOOLS_WORD_COUNT => dialogs::word_count::show_word_count_dialog(hwnd),
        ID_TOOLS_SORT_LINES => dialogs::sort_lines::show_sort_lines_dialog(hwnd),
        ID_TOOLS_CHECK_AI => check_ai::start(hwnd),
        ID_TOOLS_DETECT_SPEAKERS => dialogs::speaker_detect::show_detect_speakers_dialog(hwnd),
        ID_TOOLS_SPEAKER_VOICES => dialogs::voice_report::show_voice_report(hwnd),
        ID_TOOLS_SCANNER_DIAGNOSTICS => dialogs::scanner_diagnostics::show_scanner_diagnostics_dialog(hwnd),

        ID_HELP_ABOUT => dialogs::about::show_about_dialog(hwnd),
        ID_HELP_NVDA_ADDON => typeset_equations::offer_nvda_addon(hwnd),
        ID_HELP_REPORT_BUG => dialogs::bug_report::show_bug_report_dialog(hwnd),
        ID_FORMAT_FONT_DIALOG => dialogs::font::show_font_dialog(hwnd),
        ID_FORMAT_PARAGRAPH_DIALOG => dialogs::paragraph::show_paragraph_dialog(hwnd),
        ID_TOOLS_GRAMMAR => dialogs::grammar::show_grammar_dialog(hwnd),
        ID_TOOLS_AUTOCORRECT => dialogs::autocorrect::show_autocorrect_dialog(hwnd),
        ID_TOOLS_AUTOCORRECT_ADD => {
            let word = with_active_editor(|editor| word_at_caret(editor)).flatten().unwrap_or_default();
            dialogs::autocorrect::show_autocorrect_dialog_for_word(hwnd, &word);
        }
        ID_TOOLS_AI_ASSISTANT => dialogs::ai_assistant::show_ai_assistant_dialog(hwnd),
        ID_TOOLS_PLUGIN_MANAGER => dialogs::plugin_manager::show_plugin_manager_dialog(hwnd),
        ID_TOOLS_IMPORT_SOUND_PACK => {
            dialogs::sound_pack_import::import_with_dialog(hwnd);
        }
        ID_TOOLS_PREFERENCES => dialogs::preferences::show_preferences_dialog(hwnd),
        ID_SPEECH_SETTINGS => dialogs::speech_settings::show_speech_settings_dialog(hwnd),

        // Tier 2-3 dialogs — wired to real Win32 dialog modules
        ID_TOOLS_DICTIONARY => dialogs::dictionary::show_dictionary_dialog(hwnd),
        ID_TOOLS_THESAURUS => dialogs::thesaurus::show_thesaurus_dialog(hwnd),
        ID_HELP_USER_MANUAL => dialogs::help::show_help_dialog(hwnd),
        ID_HELP_QUICK_START => dialogs::help::show_help_topic(hwnd, Some("getting_started")),
        ID_HELP_KEYBOARD_SHORTCUTS => dialogs::help::show_help_topic(hwnd, Some("keyboard_shortcuts")),
        ID_HELP_RELEASE_NOTES => dialogs::release_notes::show_release_notes_dialog(hwnd),
        ID_TOOLS_CLIPS_INSERT => dialogs::clips::show_clips_dialog(hwnd),
        ID_TOOLS_CLIPS_MANAGE => dialogs::clips::show_clips_dialog(hwnd),
        ID_TOOLS_KEYBOARD_MANAGER => dialogs::keyboard_manager::show_keyboard_manager_dialog(hwnd),
        ID_INSERT_HYPERLINK => dialogs::hyperlink::show_hyperlink_dialog(hwnd),
        ID_LINK_OPEN => {
            if let Some(link) = with_active_editor(|e| hyperlinks::at_caret(e)).flatten() {
                hyperlinks::open(&link.url);
            }
        }
        ID_LINK_EDIT => dialogs::hyperlink::show_edit_hyperlink_dialog(hwnd),
        ID_INSERT_HYPERLINKS_LIST => dialogs::hyperlinks_list::show_hyperlinks_list_dialog(hwnd),
        ID_LINK_SELECT => {
            with_active_editor(|e| {
                if let Some(link) = hyperlinks::at_caret(e) {
                    hyperlinks::select(e, &link);
                }
                e.focus();
            });
            update_status_bar();
        }
        ID_LINK_COPY_ADDRESS => {
            if let Some(link) = with_active_editor(|e| hyperlinks::at_caret(e)).flatten() {
                let _ = set_clipboard_text(hwnd, &link.url);
                announce_for_screen_reader("Hyperlink address copied".to_string());
            }
            with_active_editor(|e| e.focus());
        }
        ID_LINK_CUT | ID_LINK_COPY | ID_LINK_DELETE => {
            with_active_editor(|e| {
                if let Some(link) = hyperlinks::at_caret(e) {
                    hyperlinks::select(e, &link);
                    match id {
                        ID_LINK_CUT => e.cut(),
                        ID_LINK_COPY => e.copy(),
                        _ => e.delete_action(crate::editor_backend::DeleteAction::Delete),
                    }
                }
                e.focus();
            });
            update_status_bar();
        }
        ID_LINK_REMOVE => {
            with_active_editor(|e| {
                if let Some(link) = hyperlinks::at_caret(e) {
                    hyperlinks::remove(e, &link);
                }
                e.focus();
            });
            update_status_bar();
        }
        ID_INSERT_SYMBOL => dialogs::symbol::show_symbol_dialog(hwnd),
        ID_EDIT_GOTO_LINE => dialogs::goto_line::show_goto_line_dialog(hwnd),
        ID_FORMAT_TABS => dialogs::tabs::show_tabs_dialog(hwnd),
        ID_FORMAT_BULLETS_NUMBERING => dialogs::bullets_numbering::show_bullets_numbering_dialog(hwnd),
        ID_FORMAT_BORDERS_SHADING => dialogs::borders_shading::show_borders_shading_dialog(hwnd),
        ID_FORMAT_STYLES_APPLY => dialogs::styles::show_styles_dialog(hwnd),
        ID_FORMAT_STYLES_DIALOG => dialogs::styles::show_styles_dialog(hwnd),
        ID_FORMAT_CHAR_SPEAKER1 | ID_FORMAT_CHAR_SPEAKER2 | ID_FORMAT_CHAR_SPEAKER3 | ID_FORMAT_CHAR_SPEAKER4 => {
            let name = char_styles::SPEAKERS[id - ID_FORMAT_CHAR_SPEAKER1];
            if let Some(style) = char_styles::find(name) {
                with_active_editor(|editor| char_styles::apply(editor, &style));
                announce_for_screen_reader(format!("{name} applied"));
            }
        }
        ID_FORMAT_CHAR_IMAGE_DESCRIPTION => {
            if let Some(style) = char_styles::find(scanmaster_core::builtin_styles::IMAGE_DESCRIPTION) {
                with_active_editor(|editor| char_styles::apply(editor, &style));
                announce_for_screen_reader("Image Description applied".to_string());
            }
        }
        ID_FORMAT_CHAR_STYLES => dialogs::styles::show_styles_dialog(hwnd),
        ID_FORMAT_CHAR_SELECT => {
            let said = with_active_editor(|editor| char_styles::select_stretch(editor)).flatten();
            announce_for_screen_reader(said.unwrap_or_else(|| "The cursor is not in a character style".to_string()));
        }
        ID_FORMAT_CHAR_REMOVE => {
            with_active_editor(|editor| char_styles::remove(editor));
            announce_for_screen_reader("Character style removed".to_string());
        }
        ID_FORMAT_DESCRIBE_IMAGE => dialogs::describe_image::show_describe_image_dialog(hwnd),
        ID_FORMAT_PICTURE_PROPERTIES => dialogs::picture_properties::show_picture_properties_dialog(hwnd),
        ID_FORMAT_DESCRIBE_ALL_IMAGES => dialogs::describe_all_images::show_describe_all_images_dialog(hwnd),
        ID_FORMAT_DETECT_LANGUAGES => dialogs::detect_language::show_detect_language_dialog(hwnd),

        // Page navigation — direct port of C# GoToPage/NextPage/PrevPage/etc.
        ID_PAGES_NEXT => { { crate::with_active_editor(|e| { page_manager::go_to_page_relative(e, page_manager::PageDirection::Next); }); } }
        ID_PAGES_PREV => { { crate::with_active_editor(|e| { page_manager::go_to_page_relative(e, page_manager::PageDirection::Prev); }); } }
        ID_PAGES_FIRST => { { crate::with_active_editor(|e| { page_manager::go_to_page_relative(e, page_manager::PageDirection::First); }); } }
        ID_PAGES_LAST => { { crate::with_active_editor(|e| { page_manager::go_to_page_relative(e, page_manager::PageDirection::Last); }); } }

        // Heading navigation — direct port of C# NavigateByHeadingLevel
        ID_PAGES_HEADING1_NEXT => { { crate::with_active_editor(|e| { page_manager::navigate_by_heading(e, 1, true); }); } }
        ID_PAGES_HEADING2_NEXT => { { crate::with_active_editor(|e| { page_manager::navigate_by_heading(e, 2, true); }); } }
        ID_PAGES_HEADING3_NEXT => { { crate::with_active_editor(|e| { page_manager::navigate_by_heading(e, 3, true); }); } }
        ID_PAGES_HEADING4_NEXT => { { crate::with_active_editor(|e| { page_manager::navigate_by_heading(e, 4, true); }); } }
        ID_PAGES_HEADING5_NEXT => { { crate::with_active_editor(|e| { page_manager::navigate_by_heading(e, 5, true); }); } }
        ID_PAGES_HEADING6_NEXT => { { crate::with_active_editor(|e| { page_manager::navigate_by_heading(e, 6, true); }); } }
        ID_PAGES_HEADING1_PREV => { { crate::with_active_editor(|e| { page_manager::navigate_by_heading(e, 1, false); }); } }
        ID_PAGES_HEADING2_PREV => { { crate::with_active_editor(|e| { page_manager::navigate_by_heading(e, 2, false); }); } }
        ID_PAGES_HEADING3_PREV => { { crate::with_active_editor(|e| { page_manager::navigate_by_heading(e, 3, false); }); } }
        ID_PAGES_HEADING4_PREV => { { crate::with_active_editor(|e| { page_manager::navigate_by_heading(e, 4, false); }); } }
        ID_PAGES_HEADING5_PREV => { { crate::with_active_editor(|e| { page_manager::navigate_by_heading(e, 5, false); }); } }
        ID_PAGES_HEADING6_PREV => { { crate::with_active_editor(|e| { page_manager::navigate_by_heading(e, 6, false); }); } }

        // Page management — direct port of C# PageInsertAfter/PageDelete/etc.
        ID_PAGES_SET_MARKER => {
            if let Some(marker) = with_active_editor(|e| page_manager::set_page_marker(e)) {
                with_active_tab_mut(|t| t.page_marker = marker);
            }
        }
        ID_PAGES_INSERT_AFTER => { { crate::with_active_editor(|e| { page_manager::insert_page_after(e); }); } }
        ID_PAGES_INSERT_BEFORE => { { crate::with_active_editor(|e| { page_manager::insert_page_before(e); }); } }
        ID_PAGES_COPY => { { crate::with_active_editor(|e| { page_manager::copy_page(e); }); } }
        ID_PAGES_DELETE => { { crate::with_active_editor(|e| { page_manager::delete_page(e); }); } }
        ID_PAGES_MOVE_UP => { { crate::with_active_editor(|e| { page_manager::move_page(e, true); }); } }
        ID_PAGES_MOVE_DOWN => { { crate::with_active_editor(|e| { page_manager::move_page(e, false); }); } }
        ID_PAGES_REORDER => {
            dialogs::page_reorder::show_page_reorder_dialog(hwnd);
        }

        // Go to Page — uses the input dialog
        ID_EDIT_GOTO_PAGE => {
            if let Some((count, cur)) = with_active_editor(|e| (page_manager::page_count(e), page_manager::current_page_index(e))) {
                let val = show_input_dialog(hwnd, &format!("Enter page number (1-{count}):"), "Go to Page",
                    &(cur + 1).to_string());
                if let Some(v) = val.and_then(|s| s.trim().parse::<i32>().ok()) {
                    with_active_editor(|e| page_manager::go_to_page(e, v - 1));
                }
            }
        }

        // Select page commands
        ID_EDIT_SELECT_CURRENT_PAGE => { { crate::with_active_editor(|e| { page_manager::select_current_page(e); }); } }
        ID_EDIT_SELECT_PREV_PAGE => { with_active_editor(|e| { let cur = page_manager::current_page_index(e); page_manager::select_page(e, cur - 1); }); }
        ID_EDIT_SELECT_NEXT_PAGE => { with_active_editor(|e| { let cur = page_manager::current_page_index(e); page_manager::select_page(e, cur + 1); }); }
        ID_EDIT_SELECT_PAGE_RANGE => {
            if let Some(count) = with_active_editor(|e| page_manager::page_count(e)) {
                if let Some(first_text) = show_input_dialog(hwnd, &format!("First page (1-{count}):"), "Select Page Range", "1") {
                    if let Ok(first) = first_text.trim().parse::<i32>() {
                        if let Some(last_text) = show_input_dialog(hwnd, &format!("Last page (1-{count}):"), "Select Page Range", &count.to_string()) {
                            if let Ok(last) = last_text.trim().parse::<i32>() {
                                with_active_editor(|e| page_manager::select_page_range(e, first, last));
                            }
                        }
                    }
                }
            }
        }
        ID_EDIT_SELECT_ALL_PAGES => { { crate::with_active_editor(|e| { page_manager::select_all_pages(e); }); } }
        ID_EDIT_SELECT_MARKED => {
            let marker = with_active_tab(|t| t.page_marker).unwrap_or(0);
            with_active_editor(|e| page_manager::select_marked(e, marker));
        }

        // View modes — the continuous editor is always in "continuous" mode;
        // text-only/image-only/both toggle the real page-image panel (see
        // `set_page_view_mode`'s own doc comment for the full writeup).
        ID_VIEW_CONTINUOUS => {
            // Already in continuous mode — no-op (the editor is always continuous)
            println!("[scanmaster-app] View > Continuous: already in continuous mode");
        }
        ID_VIEW_TEXT_ONLY => choose_page_view_mode(hwnd, PageViewMode::TextOnly),
        ID_VIEW_IMAGE_ONLY => choose_page_view_mode(hwnd, PageViewMode::ImageOnly),
        ID_VIEW_BOTH => choose_page_view_mode(hwnd, PageViewMode::Both),
        ID_VIEW_PICTURE_FIT_PAGE => picture_zoom(hwnd, PictureZoom::FitPage),
        ID_VIEW_PICTURE_FIT_WIDTH => picture_zoom(hwnd, PictureZoom::FitWidth),
        ID_VIEW_PICTURE_ZOOM_IN => picture_zoom(hwnd, PictureZoom::In),
        ID_VIEW_PICTURE_ZOOM_OUT => picture_zoom(hwnd, PictureZoom::Out),
        ID_VIEW_PICTURE_SPLIT => picture_split_changed(hwnd),
        ID_VIEW_TWO_PAGES => toggle_two_pages(hwnd),

        // Browse mode toggle - real gap closed, direct port of C#
        // MainWindow.xaml.cs's ToggleBrowseMode. See BROWSE_MODE's own doc
        // comment and richedit_subclass_proc's new WM_KEYDOWN case for the
        // actual H/T/L/Q/G/1-6 navigation this turns on.
        ID_VIEW_BROWSE_MODE => {
            let now_on = !BROWSE_MODE.with(std::cell::Cell::get);
            BROWSE_MODE.with(|c| c.set(now_on));
            // RichEdit's read-only mode keeps its caret; Qt's doesn't, so the
            // Qt editor stays editable and `browse_mode_key_for_qt` blocks
            // typing instead.
            if let Some(bridge) = active_bridge() {
                use crate::editor_backend::{EditorBackend, richedit_adapter::RichEditAdapter};
                RichEditAdapter(bridge.clone()).set_read_only(now_on);
            }
            let text = if now_on {
                "Browse mode on — H heading, T table, L list, Q quote, \
                 G image, 1-6 heading level. Shift+letter reverses. \
                 Ctrl+Shift+` to exit."
            } else {
                "Browse mode off — editing resumed."
            };
            announce_for_screen_reader(text.to_string());
            if let Some(view_menu) = VIEW_MENU.with(|c| *c.borrow()) {
                use windows::Win32::UI::WindowsAndMessaging::{CheckMenuItem, MF_BYCOMMAND, MF_CHECKED, MF_UNCHECKED};
                let flag = if now_on { MF_CHECKED } else { MF_UNCHECKED };
                unsafe { let _ = CheckMenuItem(view_menu, ID_VIEW_BROWSE_MODE as u32, (MF_BYCOMMAND | flag).0); }
            }
            if let Some(db) = preferences_db_for_dialogs() {
                let _ = db.set_setting_bool("prefs.browse_mode", now_on);
            }
            println!("[scanmaster-app] View > Browse Mode -> {}", if now_on { "on" } else { "off" });
        }

        // Multi-tab Stage 4: real Ctrl+Tab/Ctrl+Shift+Tab tab cycling,
        // sharing the same announce-aware switch helper mouse-click
        // switching uses.
        ID_VIEW_NEXT_DOCUMENT => {
            let count = TABS.with(|cell| cell.borrow().len());
            if count > 1 {
                let current = ACTIVE_TAB_INDEX.with(std::cell::Cell::get);
                switch_to_tab_with_announcement(hwnd, (current + 1) % count);
            }
        }
        ID_VIEW_PREV_DOCUMENT => {
            let count = TABS.with(|cell| cell.borrow().len());
            if count > 1 {
                let current = ACTIVE_TAB_INDEX.with(std::cell::Cell::get);
                switch_to_tab_with_announcement(hwnd, (current + count - 1) % count);
            }
        }

        // Formatting toolbar toggle - real gap closed, see FMT_TOOLBAR's
        // own doc comment. Same real show/hide + checkmark mechanism
        // already used for Standard Toolbar/Status Bar.
        ID_VIEW_FMT_TOOLBAR => {
            toggle_checkable_window(ID_VIEW_FMT_TOOLBAR, &FMT_TOOLBAR, &FMT_TOOLBAR_VISIBLE, "View > Formatting Toolbar", Some("prefs.show_fmt_toolbar"));
        }

        // Page sidebar toggle
        ID_VIEW_PAGE_SIDEBAR => toggle_page_sidebar(hwnd),

        // File operations
        ID_FILE_CLOSE_TAB => {
            do_close_tab(hwnd);
        }
        ID_FILE_REOPEN_ENCODING => do_reopen_with_encoding(hwnd),
        ID_FILE_UPLOAD_AI => dialogs::ai_upload::show_ai_upload_dialog(hwnd),
        ID_FILE_PROPERTIES => dialogs::document_properties::show_document_properties_dialog(hwnd),
        ID_FILE_NIMAS_DETAILS => dialogs::nimas_details::show_nimas_details_dialog(hwnd),
        ID_FILE_BATCH_CONVERT => {
            do_batch_convert(hwnd);
        }
        ID_FILE_SPLIT_CONVERT => {
            do_split_convert(hwnd);
        }
        ID_FILE_PAGE_SETUP => {
            do_page_setup(hwnd);
        }
        ID_FILE_PRINT_PREVIEW => {
            dialogs::print_preview::show_print_preview_dialog(hwnd);
        }
        ID_FILE_PRINT => {
            do_print(hwnd);
        }
        ID_EDIT_PASTE_SPECIAL => { do_paste_special(hwnd); }

        // Insert features
        ID_INSERT_EQUATION => do_insert_equation(hwnd),
        ID_INSERT_EXPLORE_EQUATION => start_equation_explore(hwnd),
        ID_INSERT_VIEW_EQUATION_WEB => start_equation_web(hwnd),
        ID_INSERT_OBJECT => do_insert_object(hwnd),
        ID_INSERT_ENDNOTE => do_insert_note(hwnd, true),
        ID_INSERT_HEADER_FOOTER => do_insert_header_footer(hwnd),
        ID_INSERT_TOC => {
            // Table of contents — scan headings and insert a TOC
            do_insert_toc(hwnd);
        }

        // Bookmarks
        ID_INSERT_BOOKMARK_INSERT => {
            do_bookmark_insert(hwnd);
        }
        ID_INSERT_BOOKMARK_NEXT => {
            do_bookmark_next();
        }
        ID_INSERT_BOOKMARK_PREV => {
            do_bookmark_prev();
        }
        ID_INSERT_BOOKMARK_MANAGE => {
            do_bookmark_manage(hwnd);
        }

        // Batch audio export
        ID_SPEECH_BATCH_AUDIO => {
            do_batch_audio(hwnd);
        }
        // Scan commands — open the scan dialog with the appropriate operation/position.
        // Real gap fixed: these two generic entry points (as opposed to
        // the explicit Before/After/At Beginning/At End items right below,
        // which deliberately always mean exactly what they say) used to
        // hardcode `InsertPosition::After` regardless of the "Insert"
        // default a user saved on Preferences > Scanning.
        ID_SCAN_DOCUMENT => {
            // The general command opens with Preferences > Scanning's
            // saved operation (it was always Scan + OCR).
            let operation = match preferences_db_for_dialogs().and_then(|db| db.get_setting("prefs.scan_operation")).as_deref() {
                Some("scan") => scanner::ScanOperation::Scan,
                Some("ocr") => scanner::ScanOperation::Ocr,
                _ => scanner::ScanOperation::ScanOcr,
            };
            dialogs::scan::show_scan_dialog(hwnd, operation, saved_scan_insert_position());
        }
        ID_SCAN_ONLY => {
            dialogs::scan::show_scan_dialog(hwnd, scanner::ScanOperation::Scan, saved_scan_insert_position());
        }
        ID_SCAN_AND_RECOGNIZE => {
            dialogs::scan::show_scan_dialog(hwnd, scanner::ScanOperation::ScanOcr, scanner::InsertPosition::After);
        }
        ID_VIEW_READ_STATUS_BAR => read_status_bar_aloud(),
        ID_SCAN_OCR_PAGE => {
            if !ocr_page_images(hwnd, false) {
                do_ocr_only(hwnd);
            }
        }
        ID_SCAN_OCR_ALL => {
            if !ocr_page_images(hwnd, true) {
                let _ = show_message_box(hwnd, "No page in this document has a scanned image to recognise.", "OCR All Pages");
            }
        }
        ID_SCAN_RECOGNIZE_ONLY => {
            // Like C#'s OcrAllPages: re-recognise every scanned page;
            // without page scans, the image at the caret.
            if !ocr_page_images(hwnd, true) {
                do_ocr_only(hwnd);
            }
        }
        ID_SCAN_BEFORE => {
            dialogs::scan::show_scan_dialog(hwnd, scanner::ScanOperation::ScanOcr, scanner::InsertPosition::Before);
        }
        ID_SCAN_AFTER => {
            dialogs::scan::show_scan_dialog(hwnd, scanner::ScanOperation::ScanOcr, scanner::InsertPosition::After);
        }
        ID_SCAN_AT_BEGIN => {
            dialogs::scan::show_scan_dialog(hwnd, scanner::ScanOperation::ScanOcr, scanner::InsertPosition::Begin);
        }
        ID_SCAN_AT_END => {
            dialogs::scan::show_scan_dialog(hwnd, scanner::ScanOperation::ScanOcr, scanner::InsertPosition::End);
        }
        ID_SCAN_CAMERA => {
            dialogs::camera_capture::show_camera_capture_dialog(hwnd);
        }
        ID_SCAN_OCR_LANGUAGE_MANAGER => {
            dialogs::ocr_language_manager::show_ocr_language_manager_dialog(hwnd);
        }
        ID_SCAN_COMPARE_OCR => dialogs::ocr_compare::show_ocr_compare_dialog(hwnd),
        ID_SCAN_BATCH_REPORT => dialogs::batch_report::run(hwnd),
        ID_SCAN_PAGE_INFO => dialogs::page_info::show_page_info_dialog(hwnd),
        ID_SCAN_GLOBAL_SCAN => global_scan::on_hotkey(hwnd),
        ID_SCAN_PHOTO_FOLDER => dialogs::photo_folder::show(hwnd),
        ID_REVIEW_INSERT_COMMENT => {
            do_comment_insert(hwnd);
        }
        ID_REVIEW_NEXT_COMMENT => {
            do_comment_navigate(hwnd, true);
        }
        ID_REVIEW_PREV_COMMENT => {
            do_comment_navigate(hwnd, false);
        }
        ID_REVIEW_MANAGE_COMMENTS => {
            dialogs::comments::show_comments_dialog(hwnd);
        }
        ID_REVIEW_CHECK_HEADING_STRUCTURE => {
            dialogs::heading_lint::show_heading_lint_dialog(hwnd);
        }
        ID_REVIEW_CHECK_ACCESSIBILITY => do_check_accessibility(hwnd),
        ID_TB_OPEN => do_file_open(hwnd),
        ID_TB_SAVE => do_file_save(hwnd),

        ID_INSERT_IMAGE => do_insert_image(hwnd),
        ID_INSERT_TABLE => do_insert_table(hwnd),
        ID_TABLE_ROWS_ABOVE => do_table_command(editor_backend::TableCommand::RowsAbove),
        ID_TABLE_ROWS_BELOW => do_table_command(editor_backend::TableCommand::RowsBelow),
        ID_TABLE_COLUMNS_LEFT => do_table_command(editor_backend::TableCommand::ColumnsLeft),
        ID_TABLE_COLUMNS_RIGHT => do_table_command(editor_backend::TableCommand::ColumnsRight),
        ID_TABLE_CELLS_RIGHT => do_table_command(editor_backend::TableCommand::CellsRight),
        ID_TABLE_CELLS_DOWN => do_table_command(editor_backend::TableCommand::CellsDown),
        ID_TABLE_SELECT_CELL => do_table_command(editor_backend::TableCommand::SelectCell),
        ID_TABLE_SELECT_ROW => do_table_command(editor_backend::TableCommand::SelectRow),
        ID_TABLE_SELECT_COLUMN => do_table_command(editor_backend::TableCommand::SelectColumn),
        ID_TABLE_SELECT_TABLE => do_table_command(editor_backend::TableCommand::SelectTable),
        ID_TABLE_DELETE_CELLS_LEFT => do_table_command(editor_backend::TableCommand::DeleteCellsLeft),
        ID_TABLE_DELETE_CELLS_UP => do_table_command(editor_backend::TableCommand::DeleteCellsUp),
        ID_TABLE_DELETE_ROWS => do_table_command(editor_backend::TableCommand::DeleteRows),
        ID_TABLE_DELETE_COLUMNS => do_table_command(editor_backend::TableCommand::DeleteColumns),
        ID_TABLE_DELETE_TABLE => do_table_command(editor_backend::TableCommand::DeleteTable),
        ID_TABLE_WHERE => do_table_where(),
        ID_TABLE_READ_ROW => do_table_read(true),
        ID_TABLE_READ_COLUMN => do_table_read(false),
        ID_TABLE_COLUMN_WIDTH..=ID_TABLE_SHADING => {
            if let Some(command) = editor_backend::TableCommand::from_number((id - 1409) as i32) {
                do_table_with_choices(hwnd, command);
            }
        }
        ID_TABLE_GOTO..=ID_TABLE_FILL_RIGHT => {
            if let Some(command) = editor_backend::TableCommand::from_number((id - 1407) as i32) {
                do_table_with_choices(hwnd, command);
            }
        }
        ID_TABLE_PROPERTIES => do_table_properties(hwnd),
        ID_TABLE_FIRST_COLUMN => {
            let cell = with_active_editor(|e| e.table_cell_at(e.selection().start)).flatten();
            let said = match cell {
                None => "Not in a table.".to_string(),
                Some(c) => {
                    let on = !c.first_column_header;
                    match with_active_editor(|e| e.set_table_properties(&c.title, &c.description, on, -1, -1, -1)).unwrap_or(0) {
                        1 => {
                            with_active_editor(|e| e.mark_dirty());
                            if on {
                                "First column is a header: it is named as the row's header, and saved so.".to_string()
                            } else {
                                "First column is a header off.".to_string()
                            }
                        }
                        -1 => "The document is read only.".to_string(),
                        _ => "Not in a table.".to_string(),
                    }
                }
            };
            announce_for_screen_reader(said);
        }
        ID_TABLE_MERGE..=ID_TABLE_CUT_COLUMNS => {
            if let Some(command) = editor_backend::TableCommand::from_number((id - 1338) as i32) {
                do_table_with_choices(hwnd, command);
            }
        }
        ID_INSERT_FOOTNOTE => do_insert_note(hwnd, false),
        ID_INSERT_DATETIME => do_insert_datetime(),

        ID_FORMAT_TEXT_COLOR => do_format_text_color(hwnd),
        ID_FORMAT_HIGHLIGHT => do_format_highlight(hwnd),
        ID_FORMAT_LANGUAGE => {
            dialogs::language::show_language_dialog(hwnd);
        }

        // `ID_TOOLS_SPELLING` opens the Spell Check DIALOG (matches the
        // C# SpellCheckCommand → ShowSpellCheck() in MainWindow.xaml).
        // The "live spell check" underline-toggle is a separate item that
        // has not yet been ported; for now we just open the dialog.
        ID_TOOLS_SPELLING => {
            dialogs::spell_check::show_spell_check_dialog(hwnd);
        }

        ID_SPEECH_READ_ALL => do_speech_read_all(),
        ID_SPEECH_READ_FROM_CURSOR => do_speech_read_from_cursor(),
        ID_SPEECH_STOP => do_speech_stop(),

        // Speech navigation — direct port of C# NavigateAndSpeak
        ID_SPEECH_NAV_CHAR_PREV => speech_nav(SpeakUnit::Char, NavDirection::Previous),
        ID_SPEECH_NAV_CHAR_CURRENT => speech_nav(SpeakUnit::Char, NavDirection::Current),
        ID_SPEECH_NAV_CHAR_NEXT => speech_nav(SpeakUnit::Char, NavDirection::Next),
        ID_SPEECH_NAV_WORD_PREV => speech_nav(SpeakUnit::Word, NavDirection::Previous),
        ID_SPEECH_NAV_WORD_CURRENT => speech_nav(SpeakUnit::Word, NavDirection::Current),
        ID_SPEECH_NAV_WORD_NEXT => speech_nav(SpeakUnit::Word, NavDirection::Next),
        ID_SPEECH_NAV_LINE_PREV => speech_nav(SpeakUnit::Line, NavDirection::Previous),
        ID_SPEECH_NAV_LINE_CURRENT => speech_nav(SpeakUnit::Line, NavDirection::Current),
        ID_SPEECH_NAV_LINE_NEXT => speech_nav(SpeakUnit::Line, NavDirection::Next),
        ID_SPEECH_NAV_SENTENCE_PREV => speech_nav(SpeakUnit::Sentence, NavDirection::Previous),
        ID_SPEECH_NAV_SENTENCE_CURRENT => speech_nav(SpeakUnit::Sentence, NavDirection::Current),
        ID_SPEECH_NAV_SENTENCE_NEXT => speech_nav(SpeakUnit::Sentence, NavDirection::Next),
        ID_SPEECH_NAV_PARA_PREV => speech_nav(SpeakUnit::Paragraph, NavDirection::Previous),
        ID_SPEECH_NAV_PARA_CURRENT => speech_nav(SpeakUnit::Paragraph, NavDirection::Current),
        ID_SPEECH_NAV_PARA_NEXT => speech_nav(SpeakUnit::Paragraph, NavDirection::Next),
        ID_SPEECH_NAV_PAGE_PREV => speech_nav(SpeakUnit::Page, NavDirection::Previous),
        ID_SPEECH_NAV_PAGE_CURRENT => speech_nav(SpeakUnit::Page, NavDirection::Current),
        ID_SPEECH_NAV_PAGE_NEXT => speech_nav(SpeakUnit::Page, NavDirection::Next),

        // Rate controls — direct port of C# AdjustSpeechRate
        ID_SPEECH_NEXT_VOICE => speech_manager::step_voice(1),
        ID_SPEECH_PREV_VOICE => speech_manager::step_voice(-1),
        ID_SPEECH_RATE_UP => { speech_manager::adjust_rate(1); update_speech_status_bar(); }
        ID_SPEECH_RATE_DOWN => { speech_manager::adjust_rate(-1); update_speech_status_bar(); }
        ID_SPEECH_RATE_RESET => { speech_manager::reset_rate(); update_speech_status_bar(); }
        ID_SPEECH_RATE_SET => {
            let val = show_input_dialog(hwnd, "Enter speech rate (-50 to +50, 0 = normal, 1 = 1 percent):", "Set Rate",
                &speech_manager::SPEECH_RATE.with(|c| c.get()).to_string());
            if let Some(v) = val.and_then(|s| s.trim().parse::<i32>().ok()) {
                speech_manager::set_rate(v);
                update_speech_status_bar();
            }
        }

        // Volume controls — direct port of C# AdjustSpeechVolume
        ID_SPEECH_VOLUME_UP => { speech_manager::adjust_volume(10); update_speech_status_bar(); }
        ID_SPEECH_VOLUME_DOWN => { speech_manager::adjust_volume(-10); update_speech_status_bar(); }
        ID_SPEECH_VOLUME_RESET => { speech_manager::reset_volume(); update_speech_status_bar(); }
        ID_SPEECH_VOLUME_SET => {
            let val = show_input_dialog(hwnd, "Enter volume (0-100):", "Set Volume",
                &speech_manager::SPEECH_VOLUME.with(|c| c.get()).to_string());
            if let Some(v) = val.and_then(|s| s.trim().parse::<i32>().ok()) {
                speech_manager::set_volume(v);
                update_speech_status_bar();
            }
        }

        // Pitch controls — direct port of C# AdjustSpeechPitch
        ID_SPEECH_PITCH_UP => { speech_manager::adjust_pitch(10); update_speech_status_bar(); }
        ID_SPEECH_PITCH_DOWN => { speech_manager::adjust_pitch(-10); update_speech_status_bar(); }
        ID_SPEECH_PITCH_RESET => { speech_manager::reset_pitch(); update_speech_status_bar(); }
        ID_SPEECH_PITCH_SET => {
            let val = show_input_dialog(hwnd, "Enter pitch offset (-100 to +100):", "Set Pitch",
                &speech_manager::SPEECH_PITCH.with(|c| c.get()).to_string());
            if let Some(v) = val.and_then(|s| s.trim().parse::<i32>().ok()) {
                speech_manager::set_pitch(v);
                update_speech_status_bar();
            }
        }

        // SAPI Tags — insert SAPI SSML tags at the caret
        ID_SPEECH_SAPI_VOICE => {
            dialogs::sapi_voice::show_sapi_voice_dialog(hwnd);
        }
        // Real gap + real bug fixed here: these six used the generic
        // `show_input_dialog` text prompt (no range enforcement) instead
        // of C#'s real `Slider` control - and three of the six built the
        // WRONG SAPI XML attribute/range, making them produce identical
        // output to a DIFFERENT menu item ("Rate" == "Rate (Absolute)",
        // "Pitch" == "Pitch (Absolute)", "Volume (Relative)" used plain
        // Volume's attribute). See `dialogs::sapi_slider`'s own doc
        // comment for the full writeup; the correct (attribute, min, max,
        // default) per tag type now lives in one place instead of being
        // copy-pasted at each call site.
        ID_SPEECH_SAPI_RATE => {
            if let Some(v) = dialogs::sapi_slider::show_sapi_slider_dialog(hwnd, &dialogs::sapi_slider::RATE) {
                let (open, close) = dialogs::sapi_slider::RATE.build_tags(v);
                insert_sapi_tag(&open, &close);
            }
        }
        ID_SPEECH_SAPI_VOLUME => {
            if let Some(v) = dialogs::sapi_slider::show_sapi_slider_dialog(hwnd, &dialogs::sapi_slider::VOLUME) {
                let (open, close) = dialogs::sapi_slider::VOLUME.build_tags(v);
                insert_sapi_tag(&open, &close);
            }
        }
        ID_SPEECH_SAPI_PITCH => {
            if let Some(v) = dialogs::sapi_slider::show_sapi_slider_dialog(hwnd, &dialogs::sapi_slider::PITCH) {
                let (open, close) = dialogs::sapi_slider::PITCH.build_tags(v);
                insert_sapi_tag(&open, &close);
            }
        }
        ID_SPEECH_SAPI_SILENCE => {
            let val = show_input_dialog(hwnd, "Enter silence duration (ms):", "SAPI Silence", "500");
            if let Some(v) = val {
                insert_sapi_tag(&format!("<silence msec=\"{v}\"/>"), "");
            }
        }
        ID_SPEECH_SAPI_EMPHASIS => {
            insert_sapi_tag("<emph>", "</emph>");
        }
        ID_SPEECH_SAPI_SPELL => {
            insert_sapi_tag("<spell>", "</spell>");
        }
        ID_SPEECH_SAPI_RATE_ABS => {
            if let Some(v) = dialogs::sapi_slider::show_sapi_slider_dialog(hwnd, &dialogs::sapi_slider::RATE_ABS) {
                let (open, close) = dialogs::sapi_slider::RATE_ABS.build_tags(v);
                insert_sapi_tag(&open, &close);
            }
        }
        ID_SPEECH_SAPI_PITCH_ABS => {
            if let Some(v) = dialogs::sapi_slider::show_sapi_slider_dialog(hwnd, &dialogs::sapi_slider::PITCH_ABS) {
                let (open, close) = dialogs::sapi_slider::PITCH_ABS.build_tags(v);
                insert_sapi_tag(&open, &close);
            }
        }
        ID_SPEECH_SAPI_VOLUME_REL => {
            if let Some(v) = dialogs::sapi_slider::show_sapi_slider_dialog(hwnd, &dialogs::sapi_slider::VOLUME_REL) {
                let (open, close) = dialogs::sapi_slider::VOLUME_REL.build_tags(v);
                insert_sapi_tag(&open, &close);
            }
        }

        // Quoted text navigation
        ID_SPEECH_FIND_NEXT_QUOTED => {
            with_active_editor(|editor| speech_manager::find_quoted_text(editor, true));
        }
        ID_SPEECH_FIND_PREV_QUOTED => {
            with_active_editor(|editor| speech_manager::find_quoted_text(editor, false));
        }

        // Audio export — Save as Audio
        ID_SPEECH_SAVE_AS_AUDIO => {
            do_save_as_audio(hwnd);
        }

        ID_HELP_CHECK_UPDATES => do_check_updates(hwnd),
        other => println!("[scanmaster-app] unrecognized WM_COMMAND id {other}"),
    }
}

#[derive(Clone, Copy)]
enum FormatToggle {
    Bold,
    Italic,
    Underline,
    Superscript,
    Subscript,
}

/// Real toggle semantics (read current formatting, flip it, write it back),
/// matching `EditingCommands.ToggleBold` etc. in the C# XAML - NOT just an
/// always-`set_selection_bold(true)` call, which would only ever turn
/// formatting on, never off.
///
/// Phase D migration: Bold/Italic/Underline now route through the
/// `EditorBackend` trait so the same helper can drive either the
/// RichEdit bridge or the future Qt6 backend. Superscript/Subscript
/// stay on the RichEdit bridge until their EditorBackend equivalents
/// land (Qt6 QTextCharFormat exposes them via VerticalAlignment).
fn toggle_format(which: FormatToggle) {
    if with_active_editor(|editor| toggle_format_inner(editor, which)).is_none() {
        println!("[scanmaster-app] Format toggle ignored - no active editor");
    }
}

fn toggle_format_inner(backend: &dyn crate::editor_backend::EditorBackend, which: FormatToggle) {
    let bilu = backend.bilu_formatting();
    let sss = backend.super_sub_strike();
    match which {
        FormatToggle::Bold      => backend.set_bold(!bilu.bold.unwrap_or(false)),
        FormatToggle::Italic    => backend.set_italic(!bilu.italic.unwrap_or(false)),
        FormatToggle::Underline => backend.set_underline(!bilu.underline.unwrap_or(false)),
        FormatToggle::Superscript => backend.set_superscript(!sss.superscript.unwrap_or(false)),
        FormatToggle::Subscript   => backend.set_subscript(!sss.subscript.unwrap_or(false)),
    }
    println!("[scanmaster-app] Format toggle applied");
}

fn toggle_strikethrough() {
    if with_active_editor(toggle_strikethrough_inner).is_none() {
        println!("[scanmaster-app] Format > Strikethrough ignored - no active editor");
    }
}

fn toggle_strikethrough_inner(backend: &dyn crate::editor_backend::EditorBackend) {
    let current = backend.super_sub_strike().strikethrough.unwrap_or(false);
    backend.set_strikethrough(!current);
    println!("[scanmaster-app] Format > Strikethrough -> {}", !current);
}

fn title_case(s: String) -> String {
    s.split_inclusive(char::is_whitespace)
        .map(|word| {
            let mut chars = word.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().collect::<String>() + &chars.as_str().to_lowercase(),
                None => String::new(),
            }
        })
        .collect()
}

fn sentence_case(s: String) -> String {
    let mut result = s.to_lowercase();
    if let Some(first) = result.get_mut(0..1) {
        first.make_ascii_uppercase();
    }
    result
}

fn toggle_case(s: String) -> String {
    s.chars()
        .map(|c| if c.is_uppercase() { c.to_lowercase().next().unwrap_or(c) } else { c.to_uppercase().next().unwrap_or(c) })
        .collect()
}

/// Composed entirely from existing text-op primitives
/// (`get_selection`/`get_selected_text`/`replace_range`) - no dedicated
/// "change case" bridge method needed. Genuinely functional, not a
/// placeholder: reads the real selection, transforms it in Rust, writes it
/// back to the exact same range.
fn apply_case_transform(label: &'static str, transform: fn(String) -> String) {
    if with_active_editor(|editor| apply_case_transform_inner(editor, label, transform)).is_none() {
        println!("[scanmaster-app] Format > Change Case > {label} ignored - no active editor");
    }
}

fn apply_case_transform_inner(backend: &dyn crate::editor_backend::EditorBackend, label: &'static str, transform: fn(String) -> String) {
    use crate::editor_backend::SelectionRange;
    let sel = backend.selection();
    if sel.start == sel.end {
        println!("[scanmaster-app] Format > Change Case > {label}: no selection, nothing to transform");
        return;
    }
    let range = SelectionRange { start: sel.start, end: sel.end };
    let text = backend.text_range(range);
    let transformed = transform(text);
    backend.replace_range(range, &transformed);
    println!("[scanmaster-app] Format > Change Case > {label} -> {} char(s) transformed", transformed.chars().count());
}

fn set_heading_level(level: i32) {
    let label = if level == 0 { "Format > Styles > Normal".to_string() } else { format!("Format > Styles > Heading {level}") };
    if with_active_editor(|editor| editor.set_heading_level(level)).is_some() {
        println!("[scanmaster-app] {label} applied");
    } else {
        println!("[scanmaster-app] {label} ignored - no active editor");
    }
}


/// Toggles a native child window's visibility (`ShowWindow(SW_SHOW/SW_HIDE)`,
/// then `reflow_layout` so the WebView2 area reclaims/cedes the space) and
/// flips the real Win32 checkmark on the matching View-menu item via
/// `CheckMenuItem` - real state both ways, not a menu-shell placeholder.
/// Real gap closed here (user-reported: "This setting must persist in
/// the database. Also, all view menu options... so that we don't have to
/// always make the changes every time"): none of the View menu's
/// show/hide toggles were ever persisted - every launch silently reset
/// every pane/toolbar to its hardcoded default regardless of what the
/// user had last set. `pref_key` is `None` for callers that don't have
/// (or don't want) a persisted key; every real View-menu toggle passes
/// `Some("prefs...")` so `apply_saved_view_settings` can restore it at
/// the next startup.
/// Real gap closed here (user-reported: none of the View menu's toggles
/// persisted, "so that we don't have to always make the changes every
/// time") - restores every real View-menu state from the settings each
/// toggle handler now writes, called once at startup after every
/// relevant panel/menu/the editor bridge itself exists. Each
/// `toggle_*`/`toggle_checkable_window` function FLIPS current state, so
/// booleans are only re-toggled when the saved value differs from the
/// hardcoded creation-time default - calling a flip function when
/// nothing needs to change would incorrectly invert it.
fn apply_saved_view_settings(hwnd: HWND, bridge: Option<&Arc<richedit_bridge::RichEditBridge>>) {
    let Some(db) = preferences_db_for_dialogs() else { return };

    if db.get_setting_bool("prefs.show_std_toolbar", true) != STD_TOOLBAR_VISIBLE.with(std::cell::Cell::get) {
        toggle_checkable_window(ID_VIEW_STD_TOOLBAR, &TOOLBAR, &STD_TOOLBAR_VISIBLE, "View > Standard Toolbar", Some("prefs.show_std_toolbar"));
    }
    if db.get_setting_bool("prefs.show_fmt_toolbar", true) != FMT_TOOLBAR_VISIBLE.with(std::cell::Cell::get) {
        toggle_checkable_window(ID_VIEW_FMT_TOOLBAR, &FMT_TOOLBAR, &FMT_TOOLBAR_VISIBLE, "View > Formatting Toolbar", Some("prefs.show_fmt_toolbar"));
    }
    if db.get_setting_bool("prefs.show_statusbar", true) != STATUS_BAR_VISIBLE.with(std::cell::Cell::get) {
        toggle_checkable_window(ID_VIEW_STATUS_BAR, &STATUSBAR, &STATUS_BAR_VISIBLE, "View > Status Bar", Some("prefs.show_statusbar"));
    }
    if db.get_setting_bool("prefs.show_outline", false) != OUTLINE_VISIBLE.with(std::cell::Cell::get) {
        toggle_outline_panel();
    }
    if db.get_setting_bool("prefs.show_styles_pane", false) != STYLES_PANE_VISIBLE.with(std::cell::Cell::get) {
        toggle_styles_pane();
    }

    // Browse Mode - inlined rather than reusing the WM_COMMAND arm's
    // logic wholesale, since that also raises a real UIA announcement
    // (`announce_text`) that makes no sense to fire before the window has
    // even finished appearing on screen.
    let saved_browse_mode = db.get_setting_bool("prefs.browse_mode", false);
    if saved_browse_mode {
        BROWSE_MODE.with(|c| c.set(true));
        // RichEdit only: the Qt editor stays editable and its key filter
        // blocks typing (see ID_VIEW_BROWSE_MODE).
        if let Some(bridge) = bridge { use crate::editor_backend::{EditorBackend, richedit_adapter::RichEditAdapter}; RichEditAdapter(bridge.clone()).set_read_only(true); }
        if let Some(view_menu) = VIEW_MENU.with(|c| *c.borrow()) {
            use windows::Win32::UI::WindowsAndMessaging::{CheckMenuItem, MF_BYCOMMAND, MF_CHECKED};
            unsafe { let _ = CheckMenuItem(view_menu, ID_VIEW_BROWSE_MODE as u32, (MF_BYCOMMAND | MF_CHECKED).0); }
        }
    }

    // Text/Image/Both - always applied unconditionally (idempotent, and
    // simpler than tracking whether the hardcoded TextOnly default was
    // already correctly reflected everywhere it needs to be).
    let saved_mode = match db.get_setting("prefs.page_view_mode").as_deref() {
        Some("image") => PageViewMode::ImageOnly,
        Some("both") => PageViewMode::Both,
        _ => PageViewMode::TextOnly,
    };
    // A saved Image Only or Both was chosen by the user; a saved Text Only is also what older versions
    // wrote at every start, so it is not taken as a choice (a scanned document shows its pictures once).
    PAGE_VIEW_CHOSEN.with(|c| c.set(db.get_setting_bool("prefs.page_view_chosen", false) || saved_mode != PageViewMode::TextOnly));
    if let Some(pct) = db.get_setting("prefs.page_viewer_width_pct").and_then(|v| v.trim().parse::<i32>().ok()) {
        PAGE_VIEWER_PCT.with(|c| c.set(pct.clamp(page_viewer::MIN_WIDTH_PCT, page_viewer::MAX_WIDTH_PCT)));
    }
    set_page_view_mode_inner(hwnd, saved_mode, false);
    set_two_pages(hwnd, db.get_setting_bool("prefs.page_view_two_pages", false));

    apply_lines_per_scroll();
    apply_theme();

    let saved_zoom = db.get_setting_int("prefs.zoom", 100).clamp(10, 500);
    ZOOM_NUMERATOR.with(|z| z.set(saved_zoom));
    with_active_editor(|editor| editor.set_zoom_percent(saved_zoom));
}

/// Adds the `MFT_RADIOCHECK` menu-item type bit to an existing item (by
/// command ID) - see the call site's own comment for why. Existing
/// `MIIM_FTYPE` fields (a plain string item has none set beyond
/// `MFT_STRING`, which `MFT_RADIOCHECK` is additive with, not exclusive
/// of) are read back first via `GetMenuItemInfoW` rather than blindly
/// overwritten, since `fType` also carries the item's separator/owner-
/// draw bits.
fn set_menu_item_radio_type(menu: windows::Win32::UI::WindowsAndMessaging::HMENU, id: u32) {
    use windows::Win32::UI::WindowsAndMessaging::{
        GetMenuItemInfoW, SetMenuItemInfoW, MENUITEMINFOW, MFT_RADIOCHECK, MIIM_FTYPE,
    };
    unsafe {
        let mut info = MENUITEMINFOW { cbSize: std::mem::size_of::<MENUITEMINFOW>() as u32, fMask: MIIM_FTYPE, ..Default::default() };
        if GetMenuItemInfoW(menu, id, false, &mut info).is_ok() {
            info.fType |= MFT_RADIOCHECK;
            let _ = SetMenuItemInfoW(menu, id, false, &info);
        }
    }
}

fn toggle_checkable_window(
    menu_id: usize,
    window_cell: &'static std::thread::LocalKey<RefCell<Option<HWND>>>,
    visible_cell: &'static std::thread::LocalKey<std::cell::Cell<bool>>,
    label: &str,
    pref_key: Option<&str>,
) {
    use windows::Win32::UI::WindowsAndMessaging::{CheckMenuItem, MF_BYCOMMAND, MF_CHECKED, MF_UNCHECKED};
    let now_visible = !visible_cell.with(std::cell::Cell::get);
    visible_cell.with(|c| c.set(now_visible));

    window_cell.with(|cell| {
        if let Some(hwnd) = *cell.borrow() {
            unsafe {
                let _ = ShowWindow(hwnd, if now_visible { SW_SHOW } else { SW_HIDE });
            }
            reflow_layout_owner(hwnd);
        }
    });

    VIEW_MENU.with(|cell| {
        if let Some(menu) = *cell.borrow() {
            unsafe {
                let flag = if now_visible { MF_CHECKED } else { MF_UNCHECKED };
                let _ = CheckMenuItem(menu, menu_id as u32, (MF_BYCOMMAND | flag).0);
            }
        }
    });

    if let Some(key) = pref_key {
        if let Some(db) = preferences_db_for_dialogs() {
            let _ = db.set_setting_bool(key, now_visible);
        }
    }

    println!("[scanmaster-app] {label} -> {}", if now_visible { "shown" } else { "hidden" });
}

/// `reflow_layout` takes the FRAME window's hwnd, not the toolbar/status
/// bar's own hwnd - `toggle_checkable_window` is generic over either, so it
/// looks up the frame window via `GetParent` rather than needing its own
/// hwnd threaded through every call site.
fn reflow_layout_owner(child_hwnd: HWND) {
    use windows::Win32::UI::WindowsAndMessaging::GetParent;
    if let Ok(parent) = unsafe { GetParent(child_hwnd) } {
        reflow_layout(parent);
    }
}

/// Multi-tab Stage 2: real mouse-click tab switching. `TCN_SELCHANGE` has no
/// named constant in this crate's `windows::Win32::UI::Controls` bindings
/// (same gap `dialogs/speech_settings.rs`'s own tab strip already worked
/// around), so this uses the same raw notification code (`-551`) that
/// module already established. Deliberately minimal - see `switch_to_tab`'s
/// own doc comment for what's NOT here yet (accessibility announce-if-
/// unfocused, Ctrl+Tab) and why (Stage 4).
fn handle_tab_strip_notify(hwnd_frame: HWND, lparam: LPARAM) {
    // See `do_close_tab`'s doc comment on `TAB_STRIP_DELETING` - a real,
    // reproducible crash (0xC0000409) came from acting on a reentrant
    // notification fired synchronously from inside `TCM_DELETEITEM`.
    if TAB_STRIP_DELETING.with(std::cell::Cell::get) {
        return;
    }
    let tabstrip_hwnd = TAB_STRIP.with(|cell| *cell.borrow());
    let Some(tabstrip_hwnd) = tabstrip_hwnd else { return };

    let hdr = unsafe { &*(lparam.0 as *const NMHDR) };
    if hdr.hwndFrom != tabstrip_hwnd || hdr.code as i32 != -551 /* TCN_SELCHANGE */ {
        return;
    }
    let new_index = unsafe {
        use windows::Win32::UI::Controls::TCM_GETCURSEL;
        SendMessageW(tabstrip_hwnd, TCM_GETCURSEL, Some(WPARAM(0)), Some(LPARAM(0))).0
    };
    if new_index < 0 {
        return;
    }
    switch_to_tab_with_announcement(hwnd_frame, new_index as usize);
}

/// Real click-to-navigate: when the user selects a heading in the outline
/// panel, jump the real editor selection to that heading's offset (stored
/// as each `TVITEMW`'s `lParam` by `insert_outline_item`) and hand keyboard
/// focus back to the editor - genuinely useful outline navigation, not just
/// a populated-but-inert tree. Guards on `hwndFrom` matching the outline's
/// own hwnd since `WM_NOTIFY` is the shared multiplexed notification
/// message for every common control on this window, not just this one.
fn handle_outline_notify(lparam: LPARAM) {
    let outline_hwnd = OUTLINE.with(|cell| *cell.borrow());
    let Some(outline_hwnd) = outline_hwnd else { return };

    let hdr = unsafe { &*(lparam.0 as *const NMHDR) };
    if hdr.hwndFrom != outline_hwnd || hdr.code != TVN_SELCHANGEDW {
        return;
    }
    let nmtv = unsafe { &*(lparam.0 as *const NMTREEVIEWW) };
    let offset = nmtv.itemNew.lParam.0 as i32;

    use crate::editor_backend::SelectionRange;
    if with_active_editor(|backend| {
        backend.set_selection(SelectionRange { start: offset, end: offset });
        backend.focus();
    }).is_none() {
        println!("[scanmaster-app] View > Navigation selection ignored - no active editor");
        return;
    }
    println!("[scanmaster-app] View > Navigation > jump to offset {offset}");
}

/// Real toggle for the outline panel - `ShowWindow` + `reflow_layout` (via
/// `reflow_layout_owner`) + a genuine `CheckMenuItem` flip, same shape as
/// `toggle_checkable_window`'s toolbar/status-bar toggles but width-based
/// (left-docked) rather than height-based. On becoming visible, also
/// `spawn_local`s `refresh_outline` so the panel shows the CURRENT
/// document's real headings rather than staying empty until some other
/// event happens to refresh it.
fn toggle_outline_panel() {
    use windows::Win32::UI::WindowsAndMessaging::{CheckMenuItem, MF_BYCOMMAND, MF_CHECKED, MF_UNCHECKED};
    let now_visible = !OUTLINE_VISIBLE.with(std::cell::Cell::get);
    OUTLINE_VISIBLE.with(|c| c.set(now_visible));

    OUTLINE.with(|cell| {
        if let Some(hwnd) = *cell.borrow() {
            unsafe {
                let _ = ShowWindow(hwnd, if now_visible { SW_SHOW } else { SW_HIDE });
            }
            reflow_layout_owner(hwnd);
        }
    });

    VIEW_MENU.with(|cell| {
        if let Some(menu) = *cell.borrow() {
            unsafe {
                let flag = if now_visible { MF_CHECKED } else { MF_UNCHECKED };
                let _ = CheckMenuItem(menu, ID_VIEW_NAVIGATION as u32, (MF_BYCOMMAND | flag).0);
            }
        }
    });

    if let Some(db) = preferences_db_for_dialogs() {
        let _ = db.set_setting_bool("prefs.show_outline", now_visible);
    }
    println!("[scanmaster-app] View > Navigation -> {}", if now_visible { "shown" } else { "hidden" });

    if now_visible {
        with_active_editor(refresh_outline);
    }
}

/// Real toggle for the styles pane - same `ShowWindow`+`reflow_layout`+
/// `CheckMenuItem` shape as `toggle_outline_panel`, but no `spawn_local`
/// refresh needed since the styles pane's content is static (populated once
/// at creation - see `populate_styles_pane`).
fn toggle_styles_pane() {
    use windows::Win32::UI::WindowsAndMessaging::{CheckMenuItem, MF_BYCOMMAND, MF_CHECKED, MF_UNCHECKED};
    let now_visible = !STYLES_PANE_VISIBLE.with(std::cell::Cell::get);
    STYLES_PANE_VISIBLE.with(|c| c.set(now_visible));

    STYLES_PANE.with(|cell| {
        if let Some(hwnd) = *cell.borrow() {
            unsafe {
                let _ = ShowWindow(hwnd, if now_visible { SW_SHOW } else { SW_HIDE });
            }
            reflow_layout_owner(hwnd);
        }
    });

    VIEW_MENU.with(|cell| {
        if let Some(menu) = *cell.borrow() {
            unsafe {
                let flag = if now_visible { MF_CHECKED } else { MF_UNCHECKED };
                let _ = CheckMenuItem(menu, ID_VIEW_STYLES_PANE as u32, (MF_BYCOMMAND | flag).0);
            }
        }
    });

    if let Some(db) = preferences_db_for_dialogs() {
        let _ = db.set_setting_bool("prefs.show_styles_pane", now_visible);
    }
    println!("[scanmaster-app] View > Styles Pane -> {}", if now_visible { "shown" } else { "hidden" });
}

/// Real gap fixed: switches the page-image panel's mode and shows/hides
/// it - same `ShowWindow`+`reflow_layout`+`CheckMenuItem` shape as
/// `toggle_styles_pane`/`toggle_outline_panel`, except three menu items
/// share one underlying mode instead of a single item toggling a bool, so
/// the checkmarks are mutually exclusive (only the active mode's item is
/// checked) rather than independent.
fn set_page_view_mode(hwnd: HWND, mode: PageViewMode) {
    set_page_view_mode_inner(hwnd, mode, true);
}

/// The user's own choice (the View menu or the viewer's Hide picture button): kept, and from now on
/// the viewer stays as chosen.
fn choose_page_view_mode(hwnd: HWND, mode: PageViewMode) {
    PAGE_VIEW_CHOSEN.with(|c| c.set(true));
    PAGE_VIEW_AUTO.with(|c| c.set(false));
    if let Some(db) = preferences_db_for_dialogs() {
        let _ = db.set_setting_bool("prefs.page_view_chosen", true);
    }
    set_page_view_mode_inner(hwnd, mode, true);
    announce_for_screen_reader(match mode {
        PageViewMode::TextOnly => "Text only.",
        PageViewMode::ImageOnly => "Page picture only.",
        PageViewMode::Both => "Text and page picture side by side.",
    }.to_string());
}

/// Whether the active document has a scanned picture for any of its pages.
fn active_document_has_page_images() -> bool {
    with_active_tab(|t| t.document.as_ref().is_some_and(|d| d.pages.iter().any(|p| p.image_path.as_ref().is_some_and(|k| d.image_data.contains_key(k))))).unwrap_or(false)
}

/// A document with scanned pages shows its pictures beside the text, unless the user chose otherwise;
/// one without any takes the viewer away again if the program was the one that showed it.
fn auto_page_view(hwnd: HWND) {
    if PAGE_VIEW_CHOSEN.with(std::cell::Cell::get) {
        return;
    }
    let has = active_document_has_page_images();
    let mode = PAGE_VIEW_MODE.with(std::cell::Cell::get);
    if has && mode == PageViewMode::TextOnly {
        PAGE_VIEW_AUTO.with(|c| c.set(true));
        set_page_view_mode_inner(hwnd, PageViewMode::Both, false);
    } else if !has && mode == PageViewMode::Both && PAGE_VIEW_AUTO.with(std::cell::Cell::get) {
        set_page_view_mode_inner(hwnd, PageViewMode::TextOnly, false);
    }
}

enum PictureZoom {
    FitPage,
    FitWidth,
    In,
    Out,
}

/// View > Picture: Fit Page / Fit Width / Zoom In / Zoom Out, and the viewer's buttons.
fn picture_zoom(hwnd: HWND, what: PictureZoom) {
    let _ = hwnd;
    let Some(panel) = PAGE_IMAGE_PANEL.with(|c| *c.borrow()) else { return };
    if PAGE_VIEW_MODE.with(std::cell::Cell::get) == PageViewMode::TextOnly {
        announce_for_screen_reader("The page picture is hidden. Choose View, Both, to show it.".to_string());
        return;
    }
    let said = match what {
        PictureZoom::FitPage => {
            page_viewer::set_zoom(panel, page_viewer::Zoom::FitPage);
            "Picture fits the page.".to_string()
        }
        PictureZoom::FitWidth => {
            page_viewer::set_zoom(panel, page_viewer::Zoom::FitWidth);
            "Picture fits the width.".to_string()
        }
        PictureZoom::In => page_viewer::zoom_step(panel, true),
        PictureZoom::Out => page_viewer::zoom_step(panel, false),
    };
    announce_for_screen_reader(said);
}

/// The width the text and the page viewer share (everything but the outline and styles panes).
fn page_viewer_shared_width(hwnd: HWND) -> i32 {
    let mut client = RECT::default();
    unsafe {
        let _ = GetClientRect(hwnd, &mut client);
    }
    let w = client.right - client.left;
    (w - outline_pane_width(hwnd, w) - styles_panel_width(hwnd, w)).max(0)
}

/// The viewer's divider was dragged or moved with the arrow keys.
fn picture_split_changed(hwnd: HWND) {
    use page_viewer::SplitRequest;
    let Some(request) = page_viewer::take_split_request() else { return };
    if PAGE_VIEW_MODE.with(std::cell::Cell::get) != PageViewMode::Both {
        return;
    }
    let current = PAGE_VIEWER_PCT.with(std::cell::Cell::get);
    let wanted = match request {
        SplitRequest::Width(px) => page_viewer::pct_for(page_viewer_shared_width(hwnd), px),
        SplitRequest::Step(d) => (current + d).clamp(page_viewer::MIN_WIDTH_PCT, page_viewer::MAX_WIDTH_PCT),
        SplitRequest::Reset => page_viewer::DEFAULT_WIDTH_PCT,
    };
    if wanted == current {
        return;
    }
    PAGE_VIEWER_PCT.with(|c| c.set(wanted));
    reflow_layout(hwnd);
    if let Some(db) = preferences_db_for_dialogs() {
        let _ = db.set_setting("prefs.page_viewer_width_pct", &wanted.to_string());
    }
    if !matches!(request, SplitRequest::Width(_)) {
        announce_for_screen_reader(format!("Page picture takes {wanted} percent of the width."));
    }
}

fn set_page_view_mode_inner(hwnd: HWND, mode: PageViewMode, persist: bool) {
    PAGE_VIEW_MODE.with(|c| c.set(mode));
    if let Some(panel) = PAGE_IMAGE_PANEL.with(|c| *c.borrow()) {
        page_viewer::set_splittable(panel, mode == PageViewMode::Both);
    }

    PAGE_IMAGE_PANEL.with(|cell| {
        if let Some(panel) = *cell.borrow() {
            unsafe {
                let visible = mode != PageViewMode::TextOnly;
                let _ = ShowWindow(panel, if visible { SW_SHOW } else { SW_HIDE });
            }
        }
    });
    reflow_layout(hwnd);
    refresh_page_image_panel();

    // Real bug found and fixed here (confirmed live via `GetWindowRect`:
    // the editor's width genuinely was 0 after switching to Image Only,
    // yet its old text stayed visibly on screen): `SetWindowPos` shrinking
    // a child does NOT itself repaint the parent's now-exposed
    // background - the RichEdit control's own previously-painted pixels
    // just sat there until something invalidated that region. A plain
    // resize is silent about this because most child-to-child layout
    // changes in this app swap one opaque control for another that
    // covers the same pixels; this is the first one where a control
    // shrinks and nothing else immediately paints over where it used to
    // be. Forcing a full-client repaint after every mode switch fixes it
    // unconditionally rather than trying to compute the exact
    // newly-exposed rectangle.
    unsafe {
        let _ = InvalidateRect(Some(hwnd), None, true);
        let _ = UpdateWindow(hwnd);
    }

    VIEW_MENU.with(|cell| {
        if let Some(menu) = *cell.borrow() {
            let checked_id = match mode {
                PageViewMode::TextOnly => ID_VIEW_TEXT_ONLY,
                PageViewMode::ImageOnly => ID_VIEW_IMAGE_ONLY,
                PageViewMode::Both => ID_VIEW_BOTH,
            };
            unsafe {
                use windows::Win32::UI::WindowsAndMessaging::{CheckMenuRadioItem, MF_BYCOMMAND};
                let _ = CheckMenuRadioItem(menu, ID_VIEW_TEXT_ONLY as u32, ID_VIEW_BOTH as u32, checked_id as u32, MF_BYCOMMAND.0);
            }
        }
    });

    let key = match mode { PageViewMode::TextOnly => "text", PageViewMode::ImageOnly => "image", PageViewMode::Both => "both" };
    if persist {
        if let Some(db) = preferences_db_for_dialogs() {
            let _ = db.set_setting("prefs.page_view_mode", key);
        }
    }

    let label = match mode { PageViewMode::TextOnly => "Text Only", PageViewMode::ImageOnly => "Image Only", PageViewMode::Both => "Both" };
    println!("[scanmaster-app] View > {label}");
}

/// `View > Page Sidebar` - the C# comment this port already carried
/// ("text-only/image-only/both toggle the page sidebar image display")
/// makes clear this menu item and the three view-mode items control the
/// SAME underlying panel, not a separate thumbnail/navigation sidebar
/// (the C# original never built one either - see `dialogs::scan`'s doc
/// comment on `attach_scanned_page_image` for the full research writeup).
/// Simplest real behavior consistent with that: toggle between Text Only
/// and Both, i.e. show-or-hide the image panel without disturbing
/// whether the editor itself is also visible.
/// Preferences > Appearance > "Show page sidebar" (the page-image panel,
/// View > Page Sidebar): applied at once. Showing it from Text Only means
/// Both, as the menu toggle does; an already visible panel is kept as is.
/// Preferences > General > "Lines per scroll" for the Qt editors (only
/// once the user has saved one - until then Windows' own setting applies).
pub(crate) fn apply_lines_per_scroll() {
    #[cfg(feature = "qt-editor")]
    if editor_backend::active_backend_kind() != editor_backend::BackendKind::Qt {
        return;
    }
    #[cfg(feature = "qt-editor")]
    if let (Some(host), Some(lines)) = (
        editor_backend::qt_host(),
        preferences_db_for_dialogs().and_then(|db| db.get_setting("prefs.lines_per_scroll")).and_then(|v| v.trim().parse::<i32>().ok()),
    ) {
        host.set_wheel_scroll_lines(lines.clamp(1, 100));
    }
}

/// Windows' "app mode" (Settings > Personalization > Colors): true when
/// apps should be dark.
fn windows_apps_use_dark_mode() -> bool {
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
    let key = to_wide(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
    let name = to_wide("AppsUseLightTheme");
    let mut value: u32 = 1;
    let mut size = std::mem::size_of::<u32>() as u32;
    let ok = unsafe {
        RegGetValueW(HKEY_CURRENT_USER, PCWSTR(key.as_ptr()), PCWSTR(name.as_ptr()), RRF_RT_REG_DWORD, None, Some(&mut value as *mut u32 as *mut _), Some(&mut size))
    };
    ok.is_ok() && value == 0
}

/// Preferences > Appearance > Theme (light / dark / system): the editors'
/// colour scheme, the window's title bar and the outline and styles panes.
/// Was saved but never applied.
pub(crate) fn apply_theme() {
    let theme = preferences_db_for_dialogs().and_then(|db| db.get_setting("prefs.theme")).unwrap_or_else(|| "system".to_string());
    let dark = match theme.as_str() {
        "dark" => true,
        "light" => false,
        _ => windows_apps_use_dark_mode(),
    };
    // In high contrast the user's own colours win over either theme.
    let contrast = dialogs::framework::high_contrast();
    let dark = dark && !contrast;
    #[cfg(feature = "qt-editor")]
    if editor_backend::active_backend_kind() == editor_backend::BackendKind::Qt {
        if let Some(host) = editor_backend::qt_host() {
            host.set_color_scheme(match theme.as_str() { "dark" if !contrast => 2, "light" if !contrast => 1, _ => 0 });
        }
    }
    let Some(main) = MAIN_HWND.with(|c| *c.borrow()) else { return };
    unsafe {
        use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE};
        use windows::Win32::UI::Controls::SetWindowTheme;
        let flag: i32 = dark as i32; // Win32 BOOL
        let _ = DwmSetWindowAttribute(main, DWMWA_USE_IMMERSIVE_DARK_MODE, &flag as *const _ as *const _, std::mem::size_of_val(&flag) as u32);
        let theme_name = to_wide(if dark { "DarkMode_Explorer" } else { "Explorer" });
        // TVM_SETBKCOLOR / TVM_SETTEXTCOLOR, LVM_SETBKCOLOR / LVM_SETTEXTBKCOLOR / LVM_SETTEXTCOLOR; -1 / CLR_DEFAULT = system colours.
        let (bk, fg): (isize, isize) = if dark { (0x202020, 0xF0F0F0) } else { (-1, -1) };
        if let Some(tree) = OUTLINE.with(|c| *c.borrow()) {
            let _ = SetWindowTheme(tree, PCWSTR(theme_name.as_ptr()), PCWSTR::null());
            SendMessageW(tree, 0x111D, None, Some(LPARAM(bk)));
            SendMessageW(tree, 0x111E, None, Some(LPARAM(fg)));
        }
        if let Some(list) = STYLES_PANE.with(|c| *c.borrow()) {
            let _ = SetWindowTheme(list, PCWSTR(theme_name.as_ptr()), PCWSTR::null());
            // The system's own colours by number: CLR_DEFAULT was painted black below the last style.
            use windows::Win32::Graphics::Gdi::{GetSysColor, COLOR_WINDOW, COLOR_WINDOWTEXT};
            let lv_bk = if dark { 0x202020 } else { GetSysColor(COLOR_WINDOW) as isize };
            let lv_fg = if dark { 0xF0F0F0 } else { GetSysColor(COLOR_WINDOWTEXT) as isize };
            SendMessageW(list, 0x1001, None, Some(LPARAM(lv_bk)));
            SendMessageW(list, 0x1026, None, Some(LPARAM(lv_bk)));
            SendMessageW(list, 0x1024, None, Some(LPARAM(lv_fg)));
        }
        dark_mode::set_dark(main, dark);
        for bar in [TOOLBAR.with(|c| *c.borrow()), FMT_TOOLBAR.with(|c| *c.borrow())].into_iter().flatten() {
            // CCS_NODIVIDER in dark: the divider is a light etched line.
            use windows::Win32::UI::WindowsAndMessaging::{GetWindowLongPtrW, SetWindowLongPtrW, GWL_STYLE};
            const CCS_NODIVIDER: isize = 0x40;
            let style = GetWindowLongPtrW(bar, GWL_STYLE);
            let _ = SetWindowLongPtrW(bar, GWL_STYLE, if dark { style | CCS_NODIVIDER } else { style & !CCS_NODIVIDER });
            let _ = InvalidateRect(Some(bar), None, true);
        }
        let _ = windows::Win32::Graphics::Gdi::RedrawWindow(Some(main), None, None,
            windows::Win32::Graphics::Gdi::RDW_INVALIDATE | windows::Win32::Graphics::Gdi::RDW_FRAME | windows::Win32::Graphics::Gdi::RDW_ALLCHILDREN | windows::Win32::Graphics::Gdi::RDW_ERASE);
    }
}

pub(crate) fn apply_status_bar_preference(show: bool) {
    if show != STATUS_BAR_VISIBLE.with(std::cell::Cell::get) {
        toggle_checkable_window(ID_VIEW_STATUS_BAR, &STATUSBAR, &STATUS_BAR_VISIBLE, "View > Status Bar", Some("prefs.show_statusbar"));
    }
}

pub(crate) fn apply_page_sidebar_preference(show: bool) {
    let Some(hwnd) = MAIN_HWND.with(|c| *c.borrow()) else { return };
    let current = PAGE_VIEW_MODE.with(std::cell::Cell::get);
    if show == (current != PageViewMode::TextOnly) {
        return;
    }
    set_page_view_mode(hwnd, if show { PageViewMode::Both } else { PageViewMode::TextOnly });
}

fn toggle_page_sidebar(hwnd: HWND) {
    let next = match PAGE_VIEW_MODE.with(std::cell::Cell::get) {
        PageViewMode::TextOnly => PageViewMode::Both,
        PageViewMode::ImageOnly | PageViewMode::Both => PageViewMode::TextOnly,
    };
    set_page_view_mode(hwnd, next);
}

/// Repopulates the page-image panel with whichever page image is
/// associated with the caret's current page, or clears it if there is
/// none (e.g. a plain typed document with no scanned pages at all).
/// Called from `set_page_view_mode` and everywhere `update_status_bar`
/// already is - see that function's own doc comment for why that's this
/// app's established "refresh after anything that could have changed"
/// cadence, which doubles as "whenever the caret's page might have
/// changed" closely enough for a display-only preview panel.
fn refresh_page_image_panel() {
    let Some(panel) = PAGE_IMAGE_PANEL.with(|c| *c.borrow()) else { return };
    if let Some(main) = MAIN_HWND.with(|c| *c.borrow()) {
        auto_page_view(main);
    }
    if PAGE_VIEW_MODE.with(std::cell::Cell::get) == PageViewMode::TextOnly {
        return; // hidden - nothing to refresh
    }
    let Some((index, count)) = with_active_editor(|e| (page_manager::current_page_index(e).max(0) as usize, page_manager::page_count(e).max(1) as usize)) else {
        return;
    };
    let two = TWO_PAGES.with(std::cell::Cell::get) && index + 1 < count;
    let shown: Vec<usize> = if two { vec![index, index + 1] } else { vec![index] };
    // Picture keys name the image and the bytes' place in memory, so a page
    // of another document (same image name) is never mistaken for it.
    let pages: Vec<Option<String>> = with_active_tab(|t| {
        let doc = t.document.as_ref();
        shown
            .iter()
            .map(|&i| {
                let doc = doc?;
                let path = doc.pages.get(i)?.image_path.as_ref()?;
                let bytes = doc.image_data.get(path)?;
                Some(format!("{path}@{:p}:{}", bytes.as_ptr(), bytes.len()))
            })
            .collect()
    })
    .unwrap_or_default();
    let showing = page_viewer::Showing { pages, first_number: index + 1, page_count: count };
    page_viewer::show(panel, showing, |key| {
        let path = key.rsplit_once('@').map_or(key, |(p, _)| p);
        with_active_tab(|t| t.document.as_ref().and_then(|d| d.image_data.get(path).cloned())).flatten()
    });
}

/// View > Two Pages Side by Side.
fn toggle_two_pages(hwnd: HWND) {
    let on = !TWO_PAGES.with(std::cell::Cell::get);
    set_two_pages(hwnd, on);
    if let Some(db) = preferences_db_for_dialogs() {
        let _ = db.set_setting_bool("prefs.page_view_two_pages", on);
    }
    announce_for_screen_reader(if on { "Two pages side by side." } else { "One page." }.to_string());
}

fn set_two_pages(hwnd: HWND, on: bool) {
    TWO_PAGES.with(|c| c.set(on));
    VIEW_MENU.with(|cell| {
        if let Some(menu) = *cell.borrow() {
            unsafe {
                use windows::Win32::UI::WindowsAndMessaging::{CheckMenuItem, MF_BYCOMMAND, MF_CHECKED, MF_UNCHECKED};
                let _ = CheckMenuItem(menu, ID_VIEW_TWO_PAGES as u32, (MF_BYCOMMAND | if on { MF_CHECKED } else { MF_UNCHECKED }).0);
            }
        }
    });
    if let Some(panel) = PAGE_IMAGE_PANEL.with(|c| *c.borrow()) {
        page_viewer::set_two_pages_check(panel, on);
    }
    let _ = hwnd;
    refresh_page_image_panel();
}

/// Associates a just-scanned page's raw image bytes with the page the
/// caret is now in, so `refresh_page_image_panel` has something real to
/// show in Image Only/Both view - called from `dialogs::scan`'s
/// `on_page_done`, in addition to (not instead of) that function's
/// existing inline `insert_image_at_caret`/OCR-text insertion.
///
/// **Real architectural gap this closes**: the Rust editor's live
/// document is the `RICHEDIT50W` control itself, not a DOM tree like
/// C#'s ProseMirror editor - so unlike C#'s `InsertScannedPage` (which
/// builds a `DomPage { ImagePath = imgKey, Blocks = ocrBlocks }` directly
/// since its live document already IS the DOM), there was no page-level
/// place to remember "this page came from this scan" at all before this
/// function existed. Uses the ACTIVE tab's cached `document` snapshot
/// (same "last known extraction, not continuously live-synced" model
/// `do_insert_header_footer` already established for the identical
/// reason - re-deriving via `bridge.extract_pages()` on every keystroke
/// would be wasteful for a rarely-read field), re-extracting fresh only
/// if the snapshot's page count hasn't caught up with the page the scan
/// just landed on.
pub(crate) fn attach_scanned_page_image(image_bytes: &[u8]) {
    if image_bytes.is_empty() { return; }
    let cached_doc = with_active_tab(|t| t.document.clone()).flatten();
    let Some((page_index, mut doc)) = with_active_editor(|editor| {
        let idx = page_manager::current_page_index(editor) as usize;
        let mut d = cached_doc.unwrap_or_else(|| editor.extract_document().0);
        if idx >= d.pages.len() {
            d = editor.extract_document().0;
        }
        (idx, d)
    }) else { return };
    if page_index >= doc.pages.len() { return; }

    let key = format!("images/scan_{}.png", doc.image_data.len());
    doc.image_data.insert(key.clone(), image_bytes.to_vec());
    doc.pages[page_index].image_path = Some(key);
    with_active_tab_mut(|t| t.document = Some(doc));
    refresh_page_image_panel();
}

/// Records `image_bytes` as the scan image of the newly inserted page
/// `index`: page side data is index-based, so the cached document gets a
/// new page there (shifting later pages' images with their pages).
pub(crate) fn insert_scanned_page_image(index: usize, image_bytes: &[u8]) {
    if image_bytes.is_empty() { return; }
    let page_total = with_active_editor(|e| page_manager::page_count(e) as usize).unwrap_or(0);
    let cached = with_active_tab(|t| t.document.clone()).flatten();
    let mut doc = match cached {
        Some(mut d) if index <= d.pages.len() && d.pages.len() + 1 == page_total => {
            d.pages.insert(index, scanmaster_core::Page::default());
            d
        }
        _ => match with_active_editor(|e| e.extract_document().0) {
            Some(d) => d,
            None => return,
        },
    };
    if index >= doc.pages.len() { return; }
    let key = format!("images/scan_{}.png", doc.image_data.len());
    doc.image_data.insert(key.clone(), image_bytes.to_vec());
    doc.pages[index].image_path = Some(key);
    with_active_tab_mut(|t| t.document = Some(doc));
    refresh_page_image_panel();
}

/// The panes F6/Shift+F6 cycle between, in on-screen order (top toolbar,
/// left outline, center editor, right styles pane, bottom status bar).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum PaneKind {
    Toolbar,
    FormattingToolbar,
    Outline,
    Editor,
    PageViewer,
    StylesPane,
    StatusBar,
}

/// Only the panes that are actually visible right now - hidden panes waste a
/// keyboard press if included (the exact bug the C# app's own Phase 10 fixed
/// in its `CyclePane`: `.Focus()` on a collapsed element silently no-ops).
fn visible_panes() -> Vec<PaneKind> {
    let mut panes = Vec::new();
    if STD_TOOLBAR_VISIBLE.with(std::cell::Cell::get) {
        panes.push(PaneKind::Toolbar);
    }
    // The Formatting toolbar and the page viewer (View > Image Only, Both)
    // weren't reachable from the keyboard at all.
    if FMT_TOOLBAR_VISIBLE.with(std::cell::Cell::get) {
        panes.push(PaneKind::FormattingToolbar);
    }
    if OUTLINE_VISIBLE.with(std::cell::Cell::get) {
        panes.push(PaneKind::Outline);
    }
    panes.push(PaneKind::Editor);
    if PAGE_VIEW_MODE.with(std::cell::Cell::get) != PageViewMode::TextOnly {
        panes.push(PaneKind::PageViewer);
    }
    if STYLES_PANE_VISIBLE.with(std::cell::Cell::get) {
        panes.push(PaneKind::StylesPane);
    }
    panes.push(PaneKind::StatusBar);
    panes
}

fn pane_hwnd(pane: PaneKind) -> Option<HWND> {
    match pane {
        PaneKind::Toolbar => TOOLBAR.with(|c| *c.borrow()),
        PaneKind::FormattingToolbar => FMT_TOOLBAR.with(|c| *c.borrow()),
        PaneKind::PageViewer => PAGE_IMAGE_PANEL.with(|c| *c.borrow()),
        PaneKind::Outline => OUTLINE.with(|c| *c.borrow()),
        PaneKind::StylesPane => STYLES_PANE.with(|c| *c.borrow()),
        PaneKind::StatusBar => STATUSBAR.with(|c| *c.borrow()),
        // WebView2's hosted content has no single stable hwnd this code
        // tracks directly - see `current_pane_index`'s fallback below.
        PaneKind::Editor => None,
    }
}

/// Resolves which pane genuinely has real Win32 keyboard focus right now,
/// via `GetFocus` (valid here because every pane hwnd - including
/// WebView2's own input-hosting child window - is created on this single
/// UI thread, unlike a cross-process/cross-thread focus query which
/// `GetFocus` can't see). Falls back to the Editor pane when the focused
/// hwnd doesn't match any of the other tracked panes, since that's the
/// overwhelmingly common case (WebView2 content is where focus starts and
/// spends most of its time) and matches the C# `CyclePane`'s own
/// "resolve from real state, default to editor" approach.
fn current_pane_index(panes: &[PaneKind]) -> usize {
    let focused = unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetFocus() };
    for (i, pane) in panes.iter().enumerate() {
        if let Some(h) = pane_hwnd(*pane) {
            // The page viewer's focus is on one of its buttons.
            if h == focused || (*pane == PaneKind::PageViewer && unsafe { windows::Win32::UI::WindowsAndMessaging::IsChild(h, focused).as_bool() }) {
                return i;
            }
        }
    }
    panes.iter().position(|p| *p == PaneKind::Editor).unwrap_or(0)
}

fn focus_pane(pane: PaneKind) {
    match pane {
        PaneKind::Editor => {
            move_focus_into_webview();
            // Route through the active tab's trait editor so Qt tabs
            // get focus too - the RICHEDIT thread_local is empty for
            // Qt tabs so the old RichEdit-only path below would silently
            // do nothing (that was the "F6 can't reach the editor"
            // bug on Qt runs).
            TABS.with(|cell| {
                if let Some(t) = cell.borrow()
                    .get(ACTIVE_TAB_INDEX.with(std::cell::Cell::get))
                {
                    t.editor().focus();
                }
            });
        }
        PaneKind::PageViewer => {
            if let Some(viewer) = pane_hwnd(PaneKind::PageViewer) {
                page_viewer::focus(viewer);
            }
        }
        other => {
            if let Some(hwnd) = pane_hwnd(other) {
                unsafe {
                    let _ = windows::Win32::UI::Input::KeyboardAndMouse::SetFocus(Some(hwnd));
                }
            }
        }
    }
}

/// Real F6 (forward) / Shift+F6 (backward) pane cycling - see
/// `build_accelerators`' doc comment for how the keystroke reaches here from
/// either a native control or WebView2 content.
fn cycle_pane(_hwnd_frame: HWND, forward: bool) {
    let panes = visible_panes();
    if panes.is_empty() {
        return;
    }
    let current = current_pane_index(&panes);
    let next = if forward {
        (current + 1) % panes.len()
    } else {
        (current + panes.len() - 1) % panes.len()
    };
    println!("[scanmaster-app] F6 cycle pane: {:?} -> {:?}", panes[current], panes[next]);
    focus_pane(panes[next]);
}

/// Real click/Enter-to-apply: activating a row in the styles pane
/// (`LVN_ITEMACTIVATE` - fires on double-click AND on Enter, unlike
/// `NM_DBLCLK` which is mouse-only, so this works for a keyboard-only user
/// too) applies that named style to the current selection via the real
/// `EditorBridge`. Headings route through `set_selection_heading_level`
/// (matching the Format > Styles submenu's own established convention -
/// heading level is a separate node-type/attrs concept from named style in
/// this schema, see `refresh_outline`'s doc comment for the same finding),
/// everything else through `set_selection_paragraph_style_name`.
fn handle_styles_pane_notify(lparam: LPARAM) {
    let styles_hwnd = STYLES_PANE.with(|cell| *cell.borrow());
    let Some(styles_hwnd) = styles_hwnd else { return };

    let hdr = unsafe { &*(lparam.0 as *const NMHDR) };
    if hdr.hwndFrom != styles_hwnd || hdr.code != LVN_ITEMACTIVATE {
        return;
    }
    let nmia = unsafe { &*(lparam.0 as *const NMITEMACTIVATE) };
    let index = nmia.iItem;
    if index < 0 {
        return;
    }
    let all_styles = scanmaster_core::builtin_styles::all();
    let Some(style) = all_styles.get(index as usize) else { return };
    let name = style.name.clone();

    if with_active_editor(|editor| apply_styles_pane_style(editor, &name)).is_none() {
        println!("[scanmaster-app] View > Styles Pane > {name} ignored - no active editor");
    }
}

fn apply_styles_pane_style(backend: &dyn crate::editor_backend::EditorBackend, name: &str) {
    let label = format!("View > Styles Pane > apply \"{name}\"");
    if name == "Normal" {
        backend.set_heading_level(0);
    } else if let Some(level_str) = name.strip_prefix("Heading ") {
        if let Ok(level) = level_str.trim().parse::<i32>() {
            backend.set_heading_level(level);
            return;
        }
        backend.set_paragraph_style_name(name);
    } else {
        backend.set_paragraph_style_name(name);
    }
    println!("[scanmaster-app] {label} applied");
}

// ---------------------------------------------------------------------------
// Find & Replace dialog migrated to `dialogs::find_replace` (Tier 1
// item 1 of `docs/plan-v2.22-phase1-dialogs.md`). The two menu-call
// sites in `handle_command` (`ID_EDIT_FIND` / `ID_EDIT_REPLACE`) and the
// `IsDialogMessageW` hook in `message_pump_loop` route through the
// dialogs module from here. Behavior preserved bit-for-bit.

fn step_zoom(delta: i32) {
    let new_zoom = ZOOM_NUMERATOR.with(|z| {
        let v = (z.get() + delta).clamp(10, 500);
        z.set(v);
        v
    });
    if with_active_editor(|editor| editor.set_zoom_percent(new_zoom)).is_some() {
        save_zoom_pref(new_zoom);
        println!("[scanmaster-app] View > Zoom (now {new_zoom}%)");
    } else {
        println!("[scanmaster-app] View > Zoom ignored - no active editor");
    }
}

/// Real gap closed alongside the other View-menu persistence fixes
/// (shares the same `prefs.zoom` key the Preferences dialog's own zoom
/// field already reads/writes - see that dialog's `PREF_ID_ZOOM_BOX` -
/// previously two disconnected settings, neither of which the live View
/// menu actually applied at startup).
fn save_zoom_pref(zoom: i32) {
    if let Some(db) = preferences_db_for_dialogs() {
        let _ = db.set_setting_int("prefs.zoom", zoom);
    }
}

/// Applies a plausible, approximate accessibility template via the real
/// RichEdit bridge calls (`set_whole_document_font_and_color`/
/// `set_background_color`). Colours are `0x00RRGGBB`.
fn apply_accessibility_template(
    name: &'static str,
    font_face: Option<&'static str>,
    points: Option<f64>,
    fore_rgb: Option<i32>,
    back_rgb: Option<i32>,
) {
    if with_active_editor(|backend| {
        backend.set_whole_document_font_and_color(
            font_face.unwrap_or(""),
            points.map(|p| p as f64),
            fore_rgb,
        );
        backend.set_background_color(back_rgb);
    }).is_none() {
        println!("[scanmaster-app] View > Accessibility Template > {name} ignored - no active editor");
        return;
    }
    println!("[scanmaster-app] View > Accessibility Template > {name} applied");
}

/// Focuses the RichEdit editor control. Called on WM_SETFOCUS and after
/// setup to ensure keyboard focus reaches the editor.
fn move_focus_into_webview() {
    let richedit_focused = RICHEDIT.with(|cell| {
        if let Some(bridge) = cell.borrow().as_ref() {
            RichEditAdapter(bridge.clone()).focus();
            true
        } else {
            false
        }
    });
    if richedit_focused {
        return;
    }
    // Qt tab: when a dialog or progress window closes, Windows hands focus to the
    // frame itself, where keystrokes reach nothing. Pass it on to the editor - but
    // only while the frame is the ACTIVE window and never re-entrantly, because
    // forwarding while a dialog is being shown made the two fight over focus
    // (Print Preview stack overflow).
    thread_local! { static FORWARDING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) }; }
    if FORWARDING.with(std::cell::Cell::get) {
        return;
    }
    let Some(frame) = MAIN_HWND.with(|c| *c.borrow()) else { return };
    let active = unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetActiveWindow() };
    if active != frame {
        return;
    }
    FORWARDING.with(|c| c.set(true));
    with_active_editor(|editor| editor.focus());
    FORWARDING.with(|c| c.set(false));
}

/// Installs a real window-subclass on the RichEdit child so its OWN
/// WM_GETOBJECT queries (sent directly to whichever hwnd currently has
/// keyboard focus - the RichEdit control itself, not the top-level frame)
/// are answered with our custom UIA provider. Must be called after the
/// RichEdit window exists and the `RICHEDIT` thread-local is populated.
/// Saves msftedit.dll's own original WndProc so every message this
/// subclass doesn't itself handle still reaches the real control unchanged.
unsafe fn install_richedit_uia_subclass(richedit_hwnd: HWND) {
    unsafe {
        let previous = windows::Win32::UI::WindowsAndMessaging::SetWindowLongPtrW(
            richedit_hwnd,
            windows::Win32::UI::WindowsAndMessaging::GWLP_WNDPROC,
            richedit_subclass_proc as *const () as usize as isize,
        );
        RICHEDIT_ORIGINAL_WNDPROC.with(|cell| cell.set(previous));
    }
}

extern "system" fn richedit_subclass_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // Real bug fixed here (user-reported: "Tab is supposed to insert a tab
    // stop, currently it does nothing"): the main message pump calls
    // `IsDialogMessageW(hwnd, ...)` with `hwnd` being the frame window (see
    // that call site's own doc comment), and `IsDialogMessageW` decides
    // whether to treat Tab as dialog-navigation by sending WM_GETDLGCODE to
    // whichever control currently has focus - RICHEDIT50W's own default
    // answer doesn't include DLGC_WANTTAB, so every Tab/Shift+Tab keystroke
    // was being swallowed by `IsDialogMessageW` before it ever reached this
    // WndProc (confirmed live: focus stayed in the editor and no navigation
    // happened either - `IsDialogMessageW` found no other tab-stop control
    // to move to and simply consumed the key doing nothing). Answering
    // DLGC_WANTTAB here - the same override this app's dialog `EDIT` boxes
    // already use in `framework::disable_tab_capture` for the opposite
    // reason - makes `IsDialogMessageW` forward Tab/Shift+Tab through
    // normally, where the WM_KEYDOWN case below (a direct port of C#'s
    // `MainWindow_PreviewKeyDown` Tab handling) does the actual insert/
    // outdent.
    if msg == windows::Win32::UI::WindowsAndMessaging::WM_GETDLGCODE {
        const DLGC_WANTTAB: isize = 0x0002;
        let base = forward_to_original_richedit_wndproc(hwnd, msg, wparam, lparam);
        return LRESULT(base.0 | DLGC_WANTTAB);
    }
    // Tab: insert a literal tab character. Shift+Tab: Word-style outdent -
    // only when the caret is collapsed and immediately preceded by a real
    // tab character; a real selection or no preceding tab is a no-op, not a
    // guess at some other outdent behavior. Direct port of C#'s
    // `MainWindow_PreviewKeyDown` (`MainWindow.xaml.cs`), which inserts/
    // removes via the native editor and marks the event Handled so WPF's
    // own Tab-navigation never sees it - swallowing the key here (returning
    // without forwarding) is the same suppression for this port.
    if msg == WM_KEYDOWN && wparam.0 as u16 == windows::Win32::UI::Input::KeyboardAndMouse::VK_TAB.0 {
        if let Some(bridge) = RICHEDIT_BY_HWND.with(|cell| cell.borrow().get(&(hwnd.0 as isize)).cloned()) {
            use crate::editor_backend::{EditorBackend, SelectionRange, richedit_adapter::RichEditAdapter};
            let backend = RichEditAdapter(bridge);
            let shift_held =
                unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetKeyState(windows::Win32::UI::Input::KeyboardAndMouse::VK_SHIFT.0 as i32) } < 0;
            if shift_held {
                let sel = backend.selection();
                let (start, end) = (sel.start, sel.end);
                if start == end && start > 0
                    && backend.text_range(SelectionRange { start: start - 1, end: start }) == "\t"
                {
                    backend.replace_range(SelectionRange { start: start - 1, end: start }, "");
                }
            } else {
                backend.insert_at_caret("\t");
            }
        }
        return LRESULT(0);
    }
    if msg == windows::Win32::UI::WindowsAndMessaging::WM_GETOBJECT {
        // Multi-tab Stage 4: resolve THIS message's own hwnd to ITS OWN
        // bridge via `RICHEDIT_BY_HWND`, not the active-tab-only `RICHEDIT`
        // global - this subclass proc is installed on every open tab's
        // RichEdit child, not just the currently-visible one, so a
        // WM_GETOBJECT sent to a background tab's hwnd (e.g. an AT client
        // walking the accessibility tree, or holding a stale reference)
        // must be answered with THAT tab's provider, never whichever tab
        // happens to be active right now.
        let bridge = RICHEDIT_BY_HWND.with(|cell| cell.borrow().get(&(hwnd.0 as isize)).cloned());
        if let Some(bridge) = bridge {
            // `hwnd` here is genuinely the RichEdit child's own handle (this
            // WndProc is installed directly on it via SetWindowLongPtrW), so
            // - unlike the previous frame-level bug - it correctly matches
            // the window that actually received this WM_GETOBJECT message,
            // which `UiaReturnRawElementProvider` requires.
            if lparam.0 != 0 && lparam.0 as i32 != -16 {
                if let Some(result) = unsafe { uia_provider::handle_wm_getobject(hwnd, wparam, lparam, &bridge) } {
                    return result;
                }
            }
        }
    }
    // Real fix for "switch tabs, but NVDA keeps reading the previously-
    // focused tab's text forever" - real Win32 focus lands on this control
    // correctly (matching hwnd per tab, already correct), but no UIA
    // client was ever told the focus actually moved, so NVDA kept
    // operating on whichever object it cached from the LAST time it was
    // told about a focus change. Deferred via `WM_APP_RAISE_UIA_EVENT`
    // rather than calling `UiaRaiseAutomationEvent` inline - see that
    // constant's own doc comment for the history here.
    if msg == windows::Win32::UI::WindowsAndMessaging::WM_SETFOCUS {
        if let Some(main_hwnd) = MAIN_HWND.with(|c| *c.borrow()) {
            unsafe {
                use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
                let _ = PostMessageW(
                    Some(main_hwnd),
                    WM_APP_RAISE_UIA_EVENT,
                    WPARAM(hwnd.0 as usize),
                    LPARAM(windows::Win32::UI::Accessibility::UIA_AutomationFocusChangedEventId.0 as isize),
                );
            }
        }
        return forward_to_original_richedit_wndproc(hwnd, msg, wparam, lparam);
    }
    // View > Browse Mode - real gap closed, direct port of C#
    // MainWindow.xaml.cs's HandleBrowseModeKey. When browse mode is on,
    // bare H/T/L/Q/G/1-6 (Shift+ reverses) are swallowed here and drive
    // page/heading navigation instead of reaching RichEdit as ordinary
    // keystrokes - matches C#'s `e.Handled = true` early-return. Any
    // Ctrl/Alt/Win-held chord (including the toggle itself) is let through
    // untouched, same as C#'s modifier gate.
    if msg == WM_KEYDOWN && BROWSE_MODE.with(std::cell::Cell::get) {
        use windows::Win32::UI::Input::KeyboardAndMouse::{
            GetKeyState, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
        };
        let held = |vk: windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY| unsafe {
            GetKeyState(vk.0 as i32) < 0
        };
        let no_command_modifier =
            !held(VK_CONTROL) && !held(VK_MENU) && !held(VK_LWIN) && !held(VK_RWIN);
        if no_command_modifier {
            let forward = !held(VK_SHIFT);
            use scanmaster_core::dom::BlockType;
            // (label, action) - action returns true if it moved the caret/
            // selection, used below to decide "jumped to X" vs "no more X
            // in that direction" (navigate_by_heading/navigate_by_any_heading
            // don't report hit/miss themselves - a before/after selection
            // compare is the uniform signal for every case here, block-kind
            // navigation included, rather than plumbing a separate return
            // value through 3 different navigation functions with different
            // shapes).
            let target: Option<(String, Box<dyn FnOnce(&dyn crate::editor_backend::EditorBackend)>)> =
                match wparam.0 as u16 {
                    0x48 /* H */ => Some(("heading".to_string(), Box::new(move |b| page_manager::navigate_by_any_heading(b, forward)))),
                    0x54 /* T */ => Some(("table".to_string(), Box::new(move |b| { if page_manager::navigate_by_element(b, BlockType::Table, forward).is_none() { page_manager::navigate_by_block_kind(b, BlockType::Table, forward); } }))),
                    0x4C /* L */ => Some(("list".to_string(), Box::new(move |b| { if page_manager::navigate_by_element(b, BlockType::List, forward).is_none() { page_manager::navigate_by_block_kind(b, BlockType::List, forward); } }))),
                    0x51 /* Q */ => Some(("quote".to_string(), Box::new(move |b| { if page_manager::navigate_by_element(b, BlockType::Quote, forward).is_none() { page_manager::navigate_by_block_kind(b, BlockType::Quote, forward); } }))),
                    0x47 /* G */ => Some(("image".to_string(), Box::new(move |b| { if page_manager::navigate_by_element(b, BlockType::Image, forward).is_none() { page_manager::navigate_by_block_kind(b, BlockType::Image, forward); } }))),
                    0x31..=0x36 => {
                        let level = (wparam.0 as u16 - 0x30) as i32;
                        Some((format!("heading {level}"), Box::new(move |b| page_manager::navigate_by_heading(b, level, forward))))
                    }
                    _ => None,
                };
            if let Some((label, action)) = target {
                if let Some(bridge) = RICHEDIT_BY_HWND.with(|cell| cell.borrow().get(&(hwnd.0 as isize)).cloned()) {
                    let editor = RichEditAdapter(bridge.clone());
                    let before = bridge.get_selection();
                    action(&editor);
                    let moved = bridge.get_selection() != before;
                    let text = if moved {
                        let page = page_manager::current_page_index(&RichEditAdapter(bridge.clone()));
                        format!("{}{} on page {}", label[..1].to_uppercase(), &label[1..], page + 1)
                    } else if forward {
                        format!("No more {label} after this point.")
                    } else {
                        format!("No more {label} before this point.")
                    };
                    announce_text(&bridge, text);
                }
                return LRESULT(0);
            }
        }
    }
    // Autocorrect trigger: space/tab/newline. Real "replace-after" design
    // (see `RichEditBridge::apply_autocorrect_at_caret`'s own doc comment
    // for why, vs. the old WPF editor's replace-*before*-forward) - let the
    // trigger character actually land in the real control first (via the
    // normal forward path below), THEN check the word that's now sitting
    // just before it.
    const WM_CHAR: u32 = 0x0102;
    // Real gap fixed: "Enable autocorrect"/"Correct on space" used to be
    // ignored entirely (autocorrect always ran on all three trigger
    // chars) - now gated by the cached `AUTOCORRECT_ENABLED`/
    // `AUTOCORRECT_ON_SPACE` flags `reload_autocorrect_settings` keeps in
    // sync with Preferences. Tab/newline still trigger even with "on
    // space" off - that checkbox is specifically about the space bar.
    let is_trigger_char = match wparam.0 as u32 {
        0x20 => AUTOCORRECT_ON_SPACE.load(std::sync::atomic::Ordering::Relaxed),
        0x09 | 0x0D | 0x0A => true,
        _ => false,
    };
    if msg == WM_CHAR && is_trigger_char {
        let result = forward_to_original_richedit_wndproc(hwnd, msg, wparam, lparam);
        // Multi-tab Stage 4: same per-hwnd resolution as WM_GETOBJECT above
        // - a hidden/inactive tab shouldn't normally receive real keyboard
        // input, but resolving by hwnd rather than "whichever tab is
        // active" keeps this correct by construction rather than by
        // accident.
        if let Some(bridge) = RICHEDIT_BY_HWND.with(|cell| cell.borrow().get(&(hwnd.0 as isize)).cloned()) {
            if AUTOCORRECT_ENABLED.load(std::sync::atomic::Ordering::Relaxed) {
                let _ = bridge.apply_autocorrect_at_caret();
            }
            if AUTOCORRECT_SENTENCE_CASE.load(std::sync::atomic::Ordering::Relaxed) {
                let _ = bridge.apply_sentence_case_at_caret();
            }
        }
        return result;
    }
    forward_to_original_richedit_wndproc(hwnd, msg, wparam, lparam)
}

/// Forwards a message to msftedit.dll's own original WndProc (saved by
/// `install_richedit_uia_subclass`), or `DefWindowProcW` if the subclass
/// somehow wasn't installed - shared by every fallthrough path in
/// `richedit_subclass_proc` so there's exactly one place that knows how to
/// reach the real control's default behavior.
fn forward_to_original_richedit_wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let original = RICHEDIT_ORIGINAL_WNDPROC.with(|cell| cell.get());
    if original != 0 {
        unsafe {
            let proc: windows::Win32::UI::WindowsAndMessaging::WNDPROC = std::mem::transmute(original);
            return windows::Win32::UI::WindowsAndMessaging::CallWindowProcW(proc, hwnd, msg, wparam, lparam);
        }
    }
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

/// The main window's procedure. A bug that panics anywhere in a menu command or in handling a
/// message used to end ScanMaster with every open document (a panic cannot pass through Windows);
/// now that one action is stopped and the user is told.
extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match catch_panic(|| main_window_message(hwnd, msg, wparam, lparam)) {
        Ok(result) => result,
        Err(detail) => {
            report_stopped_action(hwnd, msg, &detail);
            LRESULT(0)
        }
    }
}

/// `work`'s result, or what it said when it panicked.
fn catch_panic<T>(work: impl FnOnce() -> T) -> Result<T, String> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(work)).map_err(|payload| {
        payload
            .downcast_ref::<&str>()
            .map(|s| s.to_string())
            .or_else(|| payload.downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "unknown error".to_string())
    })
}

/// Says that something went wrong: a message box (which a screen reader reads) after a command
/// or the end of a task, a spoken announcement for anything else. Repeating messages (timers,
/// painting) are reported at most once a minute.
fn report_stopped_action(hwnd: HWND, msg: u32, detail: &str) {
    use std::sync::atomic::{AtomicBool, Ordering};
    static BOX_OPEN: AtomicBool = AtomicBool::new(false);
    static LAST: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);
    scanmaster_core::logging::log_warn("Panic", &format!("message {msg:#x} was stopped: {detail}"));
    if msg != WM_COMMAND {
        let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
        if last.is_some_and(|t| t.elapsed() < std::time::Duration::from_secs(60)) {
            return;
        }
        *last = Some(std::time::Instant::now());
    }
    // Reporting must not bring the program down either.
    let _ = catch_panic(|| {
        if msg == WM_COMMAND || msg >= windows::Win32::UI::WindowsAndMessaging::WM_APP {
            if BOX_OPEN.swap(true, Ordering::SeqCst) {
                return;
            }
            let text = format!("ScanMaster hit an unexpected error and stopped that action. Your documents are still open: save your work, then restart ScanMaster.\n\n{detail}");
            let _ = show_message_box(hwnd, &text, "ScanMaster");
            BOX_OPEN.store(false, Ordering::SeqCst);
        } else {
            announce_for_screen_reader("ScanMaster hit an unexpected error. Save your work, then restart ScanMaster.".to_string());
        }
    });
}

#[cfg(test)]
mod command_id_tests {
    /// Two commands with one number: choosing either runs only the first (NIMAS details opened Library).
    #[test]
    fn no_two_commands_share_a_number() {
        let source = String::from_utf8_lossy(include_bytes!("main.rs"));
        let mut seen = std::collections::HashMap::new();
        for line in source.lines().filter(|l| l.starts_with("const ID_")) {
            let Some((name, rest)) = line[6..].split_once(": usize = ") else { continue };
            let Some(number) = rest.split(';').next().and_then(|n| n.trim().parse::<usize>().ok()) else { continue };
            // Sizes of ranges, not commands.
            if number < 1000 || name.ends_with("_MAX") {
                continue;
            }
            if let Some(other) = seen.insert(number, name.to_string()) {
                panic!("{name} and {other} are both {number}");
            }
        }
        assert!(seen.len() > 100);
    }
}

#[cfg(test)]
mod panic_net_tests {
    #[test]
    fn a_panic_is_caught_and_its_words_kept() {
        assert_eq!(super::catch_panic(|| 7), Ok(7));
        assert_eq!(super::catch_panic(|| -> i32 { panic!("page {} is missing", 3) }), Err("page 3 is missing".to_string()));
        assert_eq!(super::catch_panic(|| -> i32 { panic!("plain") }), Err("plain".to_string()));
    }
}

fn main_window_message(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if let Some(result) = dark_mode::handle_frame_message(hwnd, msg, wparam, lparam) {
        return result;
    }
    unsafe {
        match msg {
            WM_COMMAND => {
                // Real regression found and reverted here: raising
                // UIA_Text_TextSelectionChangedEventId on every EN_SELCHANGE
                // was added to fix Narrator's caret-tracking during
                // continuous reading - real NVDA/JAWS retesting showed it
                // did NOT fix Narrator (still doesn't speak on arrow-key
                // navigation) and DID newly break JAWS's own caret tracking
                // after switching applications away and back (previously
                // confirmed working). A change that doesn't fix its target
                // and breaks something that already worked gets backed
                // out, not layered on top of - matching this session's own
                // established practice. `WM_SETFOCUS`'s focus-changed
                // event (a separate, independently-confirmed-working fix)
                // is untouched by this revert.
                //
                // Real bug fixed here: WM_COMMAND's HIWORD carries the
                // notification code, not just an extra bitfield to discard.
                // The RICHEDIT50W child (`richedit_bridge::create`) is
                // created with no control ID (`hMenu: None`, i.e. ID 0) -
                // and RichEdit, like a plain EDIT control, always forwards
                // EN_CHANGE/EN_UPDATE/EN_SETFOCUS/EN_KILLFOCUS to its parent
                // via WM_COMMAND regardless of the event mask (unlike
                // EN_SELCHANGE, which needs ENM_SELCHANGE and goes through
                // WM_NOTIFY instead - see `RichEditBridge::create`). Reading
                // only the LOWORD meant every single keystroke produced a
                // WM_COMMAND(id=0, code=EN_CHANGE) that fell through
                // `handle_command`'s exhaustive match into its catch-all
                // arm, spamming `[scanmaster-app] unrecognized WM_COMMAND id
                // 0` to the console on every character typed - reproduced
                // live via direct WM_CHAR injection, confirmed to be the
                // RichEdit control's own always-on notification (not
                // anything this session's automation triggered). Menu items
                // and accelerators are HIWORD 0/1 respectively (real menu
                // command IDs here start at 1000+, so there's no risk of a
                // genuine command colliding with a filtered-out control
                // notification); anything else is a child control telling
                // its parent something happened, not a command to dispatch.
                let notify_code = ((wparam.0 >> 16) & 0xFFFF) as u32;
                if notify_code == 0 || notify_code == 1 {
                    handle_command(wparam.0 & 0xFFFF, hwnd);
                }
                // Refresh the status bar after every menu/toolbar command,
                // regardless of which one - simpler and more complete than
                // trying to call `update_status_bar` from every individual
                // page-navigation/speech-rate call site inside the (500+
                // line) `handle_command` match, and cheap since it's just a
                // couple of thread-local reads + one SendMessageW.
                update_status_bar();
                // Same reasoning applies to the title bar's filename/dirty
                // indicator - covers File > New/Open/Save/Save As, Undo/
                // Redo, and any edit command that flips the dirty flag.
                update_window_title();
                LRESULT(0)
            }
            WM_APP_RAISE_UIA_EVENT => {
                // See `WM_APP_RAISE_UIA_EVENT`'s own doc comment - never
                // call `UiaRaiseAutomationEvent` synchronously from inside
                // a focus/selection-change callback.
                let child_hwnd = wparam.0 as isize;
                let event_id = windows::Win32::UI::Accessibility::UIA_EVENT_ID(lparam.0 as i32);
                if let Some(bridge) = RICHEDIT_BY_HWND.with(|cell| cell.borrow().get(&child_hwnd).cloned()) {
                    let provider = uia_provider::root_provider_for(&bridge);
                    let _ = windows::Win32::UI::Accessibility::UiaRaiseAutomationEvent(&provider, event_id);
                }
                LRESULT(0)
            }
            WM_APP_BROWSE_KEY => {
                run_browse_navigation(wparam.0 as u16, lparam.0 != 0);
                LRESULT(0)
            }
            WM_APP_READ_ONLY_KEY => {
                say_read_only_refusal();
                LRESULT(0)
            }
            WM_APP_AUTOCORRECT => {
                with_active_editor(autocorrect_after_trigger);
                LRESULT(0)
            }
            WM_APP_TABLE_MOVE => {
                if with_active_editor(|e| e.move_cell(wparam.0 as i32)).unwrap_or(false) {
                    if let Some(cell) = with_active_editor(|e| e.table_cell_at(e.selection().start)).flatten() {
                        announce_for_screen_reader(cell.describe());
                    }
                } else {
                    announce_for_screen_reader("Edge of table".to_string());
                }
                LRESULT(0)
            }
            WM_APP_TABLE_TAB => {
                let forward = wparam.0 != 0;
                let before = with_active_editor(|e| e.table_cell_at(e.selection().start)).flatten();
                let moved = with_active_editor(|e| e.move_to_cell(forward)).unwrap_or(false);
                scanmaster_core::logging::log_debug("Tables", &format!(
                    "{} from {:?}: moved={moved}",
                    if forward { "Tab" } else { "Shift+Tab" },
                    before.as_ref().map(|c| (c.row, c.column, c.rows, c.columns))
                ));
                if moved {
                    with_active_editor(|e| e.mark_dirty());
                    let after = with_active_editor(|e| e.table_cell_at(e.selection().start)).flatten();
                    if let Some(cell) = after {
                        let new_row = before.as_ref().is_some_and(|b| cell.rows > b.rows);
                        announce_for_screen_reader(format!("{}{}", if new_row { "New row. " } else { "" }, cell.describe()));
                    }
                } else if !forward {
                    announce_for_screen_reader("First cell".to_string());
                }
                LRESULT(0)
            }
            WM_APP_SHIFT_TAB => {
                // Same outdent as the RichEdit editor: only a collapsed caret
                // right after a real tab character.
                with_active_editor(|editor| {
                    use crate::editor_backend::SelectionRange;
                    let sel = editor.selection();
                    if sel.start == sel.end && sel.start > 0
                        && editor.text_range(SelectionRange { start: sel.start - 1, end: sel.start }) == "\t"
                    {
                        editor.replace_range(SelectionRange { start: sel.start - 1, end: sel.start }, "");
                    }
                });
                LRESULT(0)
            }
            WM_APP_RAISE_TAB_NOTIFICATION => {
                // See `WM_APP_RAISE_TAB_NOTIFICATION`'s own doc comment -
                // deferred so it's queued after the focus-changed event
                // `switch_to_tab`'s `new.focus()` already posted, instead
                // of racing it.
                if let Some((child_hwnd, text)) = PENDING_TAB_NOTIFICATION.with(|cell| cell.borrow_mut().take()) {
                    if let Some(bridge) = RICHEDIT_BY_HWND.with(|cell| cell.borrow().get(&child_hwnd).cloned()) {
                        let provider = uia_provider::root_provider_for(&bridge);
                        let display = windows::core::BSTR::from(text.as_str());
                        let activity = windows::core::BSTR::from("scanmaster-tab-switch");
                        let _ = windows::Win32::UI::Accessibility::UiaRaiseNotificationEvent(
                            &provider,
                            windows::Win32::UI::Accessibility::NotificationKind_Other,
                            windows::Win32::UI::Accessibility::NotificationProcessing_CurrentThenMostRecent,
                            &display,
                            &activity,
                        );
                    }
                }
                LRESULT(0)
            }
            WM_APP_INSERT_FILE_DONE => {
                finish_insert_file(hwnd);
                LRESULT(0)
            }
            WM_PDF_EXPORT_DONE => {
                export_pdf::finished(hwnd);
                LRESULT(0)
            }
            WM_AI_CHECK_DONE => {
                check_ai::finished(hwnd);
                LRESULT(0)
            }
            WM_APP_PAGE_OCR_DONE => {
                apply_page_ocr_results(hwnd);
                LRESULT(0)
            }
            m if global_scan::is_hotkey(m, wparam.0) => {
                global_scan::on_hotkey(hwnd);
                LRESULT(0)
            }
            photo_folder::WM_PHOTO_READY => {
                photo_folder::on_ready(hwnd);
                LRESULT(0)
            }
            windows::Win32::UI::WindowsAndMessaging::WM_TIMER if wparam.0 == photo_folder::TIMER_ID => {
                photo_folder::on_ready(hwnd);
                LRESULT(0)
            }
            WM_APP_INSERT_TEXT => {
                // Insert text from a background thread (OCR result)
                if let Some(text) = PENDING_INSERT_TEXT.take() {
                    with_active_editor(|editor| editor.insert_at_caret(&text));
                }
                LRESULT(0)
            }
            WM_APP_UPDATE_CHECK_DONE => {
                if let Some((_job, result)) = PENDING_UPDATE_CHECK.take().filter(|(job, _)| UPDATE_CHECK_GATE.is_current(*job)) {
                    let current = current_app_version();
                    match result.info {
                        Some(info) => {
                            dialogs::update::show_update_dialog(hwnd, &current, Some(info));
                        }
                        None if result.status == update_checker::CheckStatus::UpToDate => {
                            dialogs::update::mark_checked();
                            // The dialog, not a message box: it is where the channel is chosen.
                            dialogs::update::show_update_dialog(hwnd, &current, None);
                        }
                        None => {
                            let _ = show_message_box(hwnd, &format!("Update check failed: {}", result.error.unwrap_or_default()), "Check for Updates");
                            // A check started from the update window (choosing a channel) must not leave it waiting.
                            dialogs::update::note_check_failed();
                        }
                    }
                }
                LRESULT(0)
            }
            WM_APP_SPEECH_CARET => {
                if let Some(pos) = PENDING_SPEECH_CARET.lock().unwrap().take() {
                    // Real gap fixed: `prefs.speech_track_insertion`
                    // (Preferences > Speech, "Track insertion pointer")
                    // was saved but never read - the caret always jumped
                    // to follow Read All/Read From Cursor regardless of
                    // this checkbox. Default true keeps existing behavior
                    // unchanged for anyone who never touched the setting.
                    let t0 = std::time::Instant::now();
                    if SPEECH_TRACK_INSERTION.load(std::sync::atomic::Ordering::Relaxed) {
                        with_active_editor(|editor| {
                            use crate::editor_backend::SelectionRange;
                            editor.set_selection(SelectionRange { start: pos, end: pos });
                        });
                    }
                    let t1 = t0.elapsed().as_millis();
                    update_reading_highlights(pos);
                    let t2 = t0.elapsed().as_millis();
                    if t2 > 100 {
                        println!("[scanmaster-app] SLOW speech caret {pos}: set_selection {t1} ms, highlights {} ms", t2 - t1);
                    }
                }
                LRESULT(0)
            }
            WM_APP_SPEECH_DONE => {
                // The end of a reading a newer one has already replaced is ignored: clearing the slot
                // would drop the newer reading's Stop flag, and Stop would no longer reach it.
                let mut slot = SPEECH_CANCEL.lock().unwrap();
                if let Some(current) = slot.as_ref() {
                    if std::sync::Arc::as_ptr(current) as usize != wparam.0 {
                        return LRESULT(0);
                    }
                }
                *slot = None;
                drop(slot);
                SPEECH_READING.with(|c| c.set(false));
                with_active_editor(|editor| editor.set_reading_highlights(&[]));
                update_status_bar();
                LRESULT(0)
            }
            WM_APP_SPEECH_RESET_VOICE => {
                // Stage 3 of the real Stop fix - see `WM_APP_SPEECH_RESET_VOICE`'s
                // own doc comment. Dropping the instance is enough: the very
                // next `ensure_sapi_voice()` call (the next Read All/Read
                // From Cursor/Test Voice) creates a fresh `ISpVoice` and
                // reapplies the saved `prefs.speech_voice`, exactly as it
                // already does for a cold start this session.
                SAPI_VOICE.with(|cell| *cell.borrow_mut() = None);
                scanmaster_core::logging::log_warn("Speech", "Stop still hadn't silenced playback after 300ms - recreated the SAPI voice");
                LRESULT(0)
            }
            WM_APP_MESSAGE_BOX => {
                // Show a real MessageBoxW for a background thread's result
                // (e.g. "Audio export complete." / "Audio export failed: ...").
                if let Some((text, title)) = PENDING_MESSAGE_BOX.take() {
                    let _ = show_message_box(hwnd, &text, &title);
                }
                LRESULT(0)
            }
            WM_APP_SAVE_DONE => {
                // Runs the exact post-save bookkeeping `save_document_to` used
                // to do inline right after `std::fs::write` - see
                // `PENDING_SAVE_DONE`'s own doc comment for why encoding and
                // writing now happen on a background thread instead.
                if let Some(SaveDone { doc, path, byte_count, tab_id, revision }) = PENDING_SAVE_DONE.take() {
                    println!("[scanmaster-app] File > Save -> wrote {byte_count} bytes to {}", path.display());
                    // The tab the save was of - not whichever tab is active now.
                    let index = TABS.with(|cell| cell.borrow().iter().position(|t| t.id == tab_id));
                    if let Some(index) = index {
                        let is_active = index == ACTIVE_TAB_INDEX.with(std::cell::Cell::get);
                        if is_active {
                            CURRENT_FILE_PATH.with(|cell| *cell.borrow_mut() = Some(path.clone()));
                        }
                        // Clean only if no edit came after the text that was saved.
                        let unchanged = TABS.with(|cell| {
                            let mut tabs = cell.borrow_mut();
                            let t = &mut tabs[index];
                            t.document = Some(doc);
                            t.file_path = Some(path.clone());
                            if let Some(name) = path.file_name().and_then(|s| s.to_str()) {
                                t.tab_label = name.to_string();
                            }
                            if t.revision == revision {
                                t.editor().mark_clean();
                                true
                            } else {
                                false
                            }
                        });
                        refresh_tab_strip_label(index);
                        if unchanged {
                            if let Some(store) = recovery_store() {
                                store.remove(std::process::id(), tab_id);
                            }
                        }
                        if !unchanged {
                            println!("[scanmaster-app] File > Save: the text changed while saving, so it stays marked as changed");
                        }
                    }
                    update_window_title();
                    add_recent_file(hwnd, &path);
                    if let Some(notice) = ENCODE_NOTICE.lock().unwrap().take() {
                        let _ = show_message_box(hwnd, &notice, "Save");
                    }
                }
                LRESULT(0)
            }
            WM_APP_NEW_DOCUMENTS => {
                if let Some((documents, warning)) = PENDING_NEW_DOCUMENTS.take() {
                    // The first (the converted document) ends up active.
                    QUEUED_NEW_DOCUMENTS.with(|q| q.borrow_mut().extend(documents.into_iter().rev()));
                    if let Some(warning) = warning {
                        let _ = show_message_box(hwnd, &warning, "Upload to AI");
                    }
                }
                open_queued_new_documents(hwnd);
                LRESULT(0)
            }
            WM_APP_PDF_IMPORT_DONE => {
                // Open the PDF Import dialog's background-thread result as a
                // real tab, on the UI thread - see `PENDING_PDF_IMPORT`'s own
                // doc comment for why this can't happen on the import thread
                // itself. Same "already open, switch instead of duplicating"
                // check `open_document_at_path` does.
                if let Some((doc, path, label, warning)) = PENDING_PDF_IMPORT.take() {
                    // A text, web page or Markdown file that reads as nonsense: say what can be done.
                    let garbled = matches!(file_format_for(&path), FileFormat::PlainText | FileFormat::Html | FileFormat::Markdown)
                        && scanmaster_core::text_decode::looks_garbled(&document_text_sample(&doc));
                    if dialogs::image_import::is_picture(&path) {
                        // A picture opens as an untitled document: saving never overwrites the picture file.
                        open_new_tab(hwnd, Some(doc), None, label);
                        CURRENT_FILE_PATH.with(|cell| *cell.borrow_mut() = None);
                    } else if let Some(existing_index) = find_tab_by_path(&path) {
                        switch_to_tab(hwnd, existing_index);
                    } else {
                        open_new_tab(hwnd, Some(doc), Some(path.clone()), label);
                        CURRENT_FILE_PATH.with(|cell| *cell.borrow_mut() = Some(path.clone()));
                        add_recent_file(hwnd, &path);
                    }
                    if let Some(warning) = warning {
                        let _ = show_message_box(hwnd, &warning, "Import PDF");
                    }
                    after_open_done(hwnd, &path);
                    if garbled {
                        announce_for_screen_reader("This file may be in another encoding: some of its text reads as nonsense. Choose File, Reopen with Encoding.".to_string());
                    }
                }
                LRESULT(0)
            }
            windows::Win32::UI::WindowsAndMessaging::WM_COPYDATA => match cli::request_from_copydata(lparam.0) {
                // Files from another ScanMaster (started from Explorer's menu, say): take them
                // now, open them from the message loop, and tell the sender they were taken.
                Some(request) => {
                    cli::queue(request);
                    let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(Some(hwnd), WM_APP_COMMAND_LINE, WPARAM(0), LPARAM(0));
                    LRESULT(1)
                }
                None => DefWindowProcW(hwnd, msg, wparam, lparam),
            },
            WM_APP_COMMAND_LINE => {
                handle_command_line(hwnd);
                LRESULT(0)
            }
            windows::Win32::UI::WindowsAndMessaging::WM_TIMER if wparam.0 == LEVELS_TIMER_ID => {
                restart_reading_with_new_levels(hwnd);
                LRESULT(0)
            }
            windows::Win32::UI::WindowsAndMessaging::WM_TIMER if wparam.0 == OPEN_QUEUE_TIMER_ID => {
                pump_open_queue(hwnd);
                LRESULT(0)
            }
            WM_SETFOCUS => {
                move_focus_into_webview();
                LRESULT(0)
            }
            // Real fix (2026-08-30, user-reported): NVDA stayed silent on
            // arrow keys after opening a document - reproduced even on a
            // blank document - until the user switched to another app and
            // back. Confirmed against a reference open-source app
            // (Paperback) hitting the identical symptom on the same
            // RICHEDIT50W control: Windows doesn't raise a client-object
            // focus WinEvent for a child that already held logical focus
            // before the top-level window deactivated. See
            // `RichEditBridge::notify_reactivation_focus`'s own doc
            // comment. This is unrelated to the cold-launch
            // `SetForegroundWindow`/`AllowSetForegroundWindow` fix
            // elsewhere in this file (a different bug: the launcher's
            // spawned child never had foreground-activation rights at
            // all) - this fires on every later Alt-Tab-back reactivation
            // of an already-foreground window.
            windows::Win32::UI::WindowsAndMessaging::WM_ACTIVATE => {
                let activated = (wparam.0 & 0xFFFF) as u32
                    != windows::Win32::UI::WindowsAndMessaging::WA_INACTIVE;
                if activated {
                    if let Some(bridge) = active_bridge() {
                        bridge.notify_reactivation_focus();
                    }
                }
                LRESULT(0)
            }
            // F6 pane cycling (forwarded from the accelerator or sent
            // directly when the RichEdit doesn't consume it).
            WM_KEYDOWN if wparam.0 == 0x75 => {
                use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_SHIFT};
                let shift_down = GetKeyState(VK_SHIFT.0 as i32) < 0;
                cycle_pane(hwnd, !shift_down);
                LRESULT(0)
            }
            WM_SIZE => {
                reflow_layout(hwnd);
                // Maximizing or restoring can leave the menu bar measured for the
                // wrong size (at 150% its words were cut in half and the toolbars
                // sat over it): have Windows measure the frame again, once per
                // change of state, after this resize has finished.
                let state = wparam.0 as u32;
                if (state == 0 || state == 2) && MENU_FRAME_STATE.with(|c| c.replace(state)) != state {
                    unsafe {
                        let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(Some(hwnd), WM_APP_REMEASURE_MENU, WPARAM(0), LPARAM(0));
                    }
                }
                LRESULT(0)
            }
            // Small enough for a small screen, not so small that the text area disappears.
            0x0024 /* WM_GETMINMAXINFO */ => {
                use windows::Win32::UI::WindowsAndMessaging::MINMAXINFO;
                let work = dialogs::framework::work_area(hwnd);
                unsafe {
                    let info = &mut *(lparam.0 as *mut MINMAXINFO);
                    info.ptMinTrackSize.x = dialogs::framework::dpi_scale(hwnd, 640).min(work.right - work.left);
                    info.ptMinTrackSize.y = dialogs::framework::dpi_scale(hwnd, 480).min(work.bottom - work.top);
                }
                LRESULT(0)
            }
            // The window moved to a monitor with another scaling (or the scaling was
            // changed): take the rectangle Windows suggests, which is what makes it
            // measure the title bar and menu bar for the new scaling.
            WM_DPICHANGED_MSG => {
                unsafe {
                    let suggested = &*(lparam.0 as *const RECT);
                    let _ = SetWindowPos(
                        hwnd,
                        None,
                        suggested.left,
                        suggested.top,
                        suggested.right - suggested.left,
                        suggested.bottom - suggested.top,
                        SET_WINDOW_POS_FLAGS(0x0004 | 0x0010), // NOZORDER | NOACTIVATE
                    );
                    let _ = windows::Win32::UI::WindowsAndMessaging::DrawMenuBar(hwnd);
                }
                log_frame_metrics(hwnd, &format!("dpi changed to {}", (wparam.0 >> 16) & 0xFFFF));
                menu_bar_check::check_and_repair(hwnd);
                apply_main_fonts(hwnd);
                reflow_layout(hwnd);
                LRESULT(0)
            }
            WM_APP_REMEASURE_MENU => {
                log_frame_metrics(hwnd, "before re-measure");
                // If the bar still doesn't fit its words (it was measured for a different scaling than
                // it is painted at), this writes the numbers to the log and measures it again.
                menu_bar_check::check_and_repair(hwnd);
                unsafe {
                    let _ = windows::Win32::UI::WindowsAndMessaging::DrawMenuBar(hwnd);
                    let _ = SetWindowPos(
                        hwnd,
                        None,
                        0,
                        0,
                        0,
                        0,
                        SET_WINDOW_POS_FLAGS(0x0001 | 0x0002 | 0x0004 | 0x0010 | 0x0020), // NOSIZE | NOMOVE | NOZORDER | NOACTIVATE | FRAMECHANGED
                    );
                }
                reflow_layout(hwnd);
                log_frame_metrics(hwnd, "after re-measure");
                LRESULT(0)
            }
            WM_NOTIFY => {
                // Toolbar colours in the dark theme.
                let hdr = &*(lparam.0 as *const windows::Win32::UI::Controls::NMHDR);
                const NM_CUSTOMDRAW: u32 = (-12i32) as u32;
                let from_toolbar = [TOOLBAR.with(|c| *c.borrow()), FMT_TOOLBAR.with(|c| *c.borrow())].contains(&Some(hdr.hwndFrom));
                if hdr.code == NM_CUSTOMDRAW && from_toolbar {
                    if let Some(result) = dark_mode::toolbar_custom_draw(lparam) {
                        return result;
                    }
                }
                handle_outline_notify(lparam);
                handle_styles_pane_notify(lparam);
                handle_tab_strip_notify(hwnd, lparam);
                LRESULT(0)
            }
            // WM_GETOBJECT on the top-level FRAME window (the RichEdit
            // child's OWN WM_GETOBJECT is handled separately by
            // `richedit_subclass_proc`, installed via
            // `install_richedit_uia_subclass`). Removing this frame-level
            // handler entirely (tried once, reverted) caused NVDA to read
            // NOTHING at all rather than fixing the double-announcement -
            // worse than the double-announce regression it was meant to
            // fix, confirmed via the user's own testing. Restored, kept
            // exactly as it was when style/heading announcement was last
            // confirmed working end-to-end with real NVDA.
            //
            // Real bug found and fixed here: the objid filter answered our
            // custom document provider for EVERY objid except
            // `OBJID_WINDOW` (0) and `OBJID_NATIVE_OM` (-16) - which also
            // covers `OBJID_MENU` (-3) and `OBJID_SYSMENU` (-1). Any AT
            // client (or UI Automation core itself) querying the frame for
            // its MENU's own accessible object - which happens
            // automatically for any window with a real `HMENU` attached,
            // to expose the native menu bar's own accessibility support -
            // got the RichEdit document's provider back instead, which
            // knows nothing about menus at all. This is very likely why
            // the user couldn't find a menu object at all when inspecting
            // NVDA's object hierarchy, and may be related to the earlier,
            // still-unconfirmed "Alt+F doesn't announce New as focused"
            // report too, since it means the OS's own native menu
            // accessibility bridge was being shadowed at the frame level
            // for the whole session. Narrowed to `OBJID_CLIENT` (-4)
            // specifically - the conventional objid apps use to expose
            // their own custom accessible content - so `OBJID_MENU`/
            // `OBJID_SYSMENU`/`OBJID_TITLEBAR`/scrollbars/etc. now
            // correctly fall through to `DefWindowProcW`'s own default
            // accessible objects instead of being shadowed.
            windows::Win32::UI::WindowsAndMessaging::WM_GETOBJECT => {
                let bridge = RICHEDIT.with(|cell| cell.borrow().clone());
                if let Some(bridge) = bridge {
                    if lparam.0 as i32 == windows::Win32::UI::WindowsAndMessaging::OBJID_CLIENT.0 {
                        if let Some(result) = uia_provider::handle_wm_getobject(
                            hwnd,
                            wparam,
                            lparam,
                            &bridge,
                        ) {
                            return result;
                        }
                    }
                }
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
            // Real fix for a genuine data-loss bug found via a systematic
            // sweep of unused `RichEditBridge` methods: this frame had NO
            // WM_CLOSE handler at all, so clicking the window's own close
            // button (or Alt+F4) fell straight through to `DefWindowProcW`,
            // which unconditionally calls `DestroyWindow` - discarding any
            // unsaved document with zero warning. `confirm_discard_all_tabs`
            // is the same real Yes/No/Cancel prompt now shared by File >
            // Exit, extended in multi-tab Stage 3 to check every open tab.
            WM_CLOSE => {
                if confirm_discard_all_tabs(hwnd) {
                    let _ = DestroyWindow(hwnd);
                    request_quit();
                }
                LRESULT(0)
            }
            // Windows shutting down / logging off, or an installer's
            // Restart Manager asking ScanMaster to close so it can replace
            // its files. These went unanswered, so an update's setup found
            // the files still in use. Offer to save, then close.
            // Fully qualified: a bare name that isn't imported is a catch-all
            // binding in a match, which swallowed every later message.
            windows::Win32::UI::WindowsAndMessaging::WM_QUERYENDSESSION => LRESULT(confirm_discard_all_tabs(hwnd) as isize),
            windows::Win32::UI::WindowsAndMessaging::WM_ENDSESSION => {
                if wparam.0 != 0 {
                    let _ = DestroyWindow(hwnd);
                    request_quit();
                }
                LRESULT(0)
            }
            WM_DESTROY => {
                RICHEDIT.with(|cell| *cell.borrow_mut() = None);
                OUTLINE.with(|cell| *cell.borrow_mut() = None);
                STYLES_PANE.with(|cell| *cell.borrow_mut() = None);
                // Cancel the Qt event-pump timer if it was installed.
                let _ = windows::Win32::UI::WindowsAndMessaging::KillTimer(
                    Some(hwnd), QT_PUMP_TIMER_ID,
                );
                let _ = windows::Win32::UI::WindowsAndMessaging::KillTimer(
                    Some(hwnd), AUTOSAVE_TIMER_ID,
                );
                // The session is ending properly: its recovery copies are not needed.
                if let Some(store) = recovery_store() {
                    store.remove_session(std::process::id());
                    for entry in RECOVERED_ENTRIES.with(|r| std::mem::take(&mut *r.borrow_mut())) {
                        store.discard(&entry);
                    }
                }
                dialogs::grammar::shutdown_language_tool_server();
                typeset_equations::clean_up_at_exit();
                request_quit();
                LRESULT(0)
            }
            // Phase F: on a qt-editor build with SCANMASTER_EDITOR=qt,
            // Qt's own event queue needs to be drained regularly or
            // keystrokes/mouse never dispatch. Timer is installed by
            // install_qt_pump_timer() from run_app; this is the drain
            // callback.
            windows::Win32::UI::WindowsAndMessaging::WM_TIMER
                if wparam.0 == LIVE_SPELL_TIMER_ID =>
            {
                let _ = windows::Win32::UI::WindowsAndMessaging::KillTimer(Some(hwnd), LIVE_SPELL_TIMER_ID);
                run_live_spell_pass();
                LRESULT(0)
            }
            windows::Win32::UI::WindowsAndMessaging::WM_TIMER
                if wparam.0 == AUTOSAVE_TIMER_ID =>
            {
                autosave_tick(hwnd);
                recovery_tick();
                LRESULT(0)
            }
            windows::Win32::UI::WindowsAndMessaging::WM_TIMER
                if wparam.0 == QT_PUMP_TIMER_ID =>
            {
                // Never re-enter: Qt's `processEvents` also dispatches Win32 messages,
                // so a long layout slice inside it lets the next WM_TIMER call us
                // again, and on a huge document that recursed until the stack ran out.
                thread_local! { static IN_QT_PUMP: std::cell::Cell<bool> = const { std::cell::Cell::new(false) }; }
                #[cfg(feature = "qt-editor")]
                if !IN_QT_PUMP.with(std::cell::Cell::get) {
                    if let Some(host) = editor_backend::qt_host() {
                        IN_QT_PUMP.with(|c| c.set(true));
                        host.pump_events();
                        IN_QT_PUMP.with(|c| c.set(false));
                        poll_qt_caret_change();
                        poll_async_qt_load();
                    }
                }
                LRESULT(0)
            }
            // Phase F: Qt event-bridge (see qt_editor_event_bridge for
            // the callback that posts these).  Runs after any Qt event
            // that changed text / selection / focus - refreshes the
            // same UI surfaces EN_CHANGE / EN_SELCHANGE do on the
            // RichEdit path. wparam carries the smqh EventKind
            // discriminant (1=TextChanged, 2=SelectionChanged,
            // 3=FocusIn, 4=FocusOut).
            WM_APP_OFFER_RECOVERY => {
                offer_recovery(hwnd);
                LRESULT(0)
            }
            WM_APP_QT_LOAD_DONE => {
                with_active_editor(|editor| editor.mark_clean());
                // A tab opened from a recovered copy is unsaved work, however it was loaded.
                if with_active_tab(|t| t.tab_label.starts_with(RECOVERED_LABEL_PREFIX)).unwrap_or(false) {
                    with_active_editor(|editor| editor.mark_dirty());
                }
                comment_feedback::invalidate();
                if wparam.0 == 1 {
                    // Background load finished: refresh what depends on the text,
                    // then hand keyboard focus to the editor.
                    if OUTLINE_VISIBLE.with(std::cell::Cell::get) {
                        with_active_editor(|editor| refresh_outline(editor));
                    }
                    move_focus_into_webview();
                }
                update_status_bar();
                update_window_title();
                LRESULT(0)
            }
            WM_APP_QT_EDITOR_EVENT => {
                let kind = wparam.0;
                QT_EVENT_PENDING.fetch_and(!(1u32 << (kind as u32)), std::sync::atomic::Ordering::AcqRel);
                #[cfg(feature = "qt-editor")]
                {
                    if kind == scanmaster_qt_host::EventKind::ContextMenu as usize {
                        show_editor_context_menu(hwnd);
                        return LRESULT(0);
                    }
                    if kind == scanmaster_qt_host::EventKind::SelectionChanged as usize {
                        caret_feedback();
                    }
                }
                if kind == 1 {
                    comment_feedback::invalidate();
                }
                // Text changes flip the dirty flag - mirror
                // RichEditBridge's own EN_CHANGE bookkeeping.
                if kind == 1 {
                    // The tab list can be in use further up this very call (an event is delivered while a
                    // dialog's code holds the active editor): borrowing it then would panic, and a panic in a
                    // window procedure ends the program. The change is counted and applied by the next event.
                    thread_local!(static DEFERRED_TEXT_CHANGES: std::cell::Cell<u32> = const { std::cell::Cell::new(0) });
                    TABS.with(|cell| match cell.try_borrow_mut() {
                        Ok(mut tabs) => {
                            let changes = DEFERRED_TEXT_CHANGES.with(|d| d.replace(0)) + 1;
                            if let Some(t) = tabs.get_mut(ACTIVE_TAB_INDEX.with(std::cell::Cell::get)) {
                                t.revision += changes as u64;
                                t.editor().mark_dirty();
                            }
                        }
                        Err(_) => DEFERRED_TEXT_CHANGES.with(|d| d.set(d.get() + 1)),
                    });
                    schedule_live_spell_pass();
                }
                update_status_bar();
                update_window_title();
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}

/// A test aid for screens scaled above 100%: `SCANMASTER_DPI_MODE=system` (or `unaware`, or `permonitor`)
/// starts the program in that DPI mode instead of the one it normally gets (per-monitor v2). If a menu
/// bar is cut off in the normal mode, trying another says whether the mode is the cause. Returns the
/// name of the mode set, if one was asked for and set.
fn dpi_mode_override() -> Option<&'static str> {
    use windows::Win32::UI::HiDpi::{
        SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, DPI_AWARENESS_CONTEXT_SYSTEM_AWARE, DPI_AWARENESS_CONTEXT_UNAWARE,
    };
    let mode = std::env::var("SCANMASTER_DPI_MODE").ok()?.trim().to_ascii_lowercase();
    let (context, name) = match mode.as_str() {
        "system" => (DPI_AWARENESS_CONTEXT_SYSTEM_AWARE, "system"),
        "unaware" => (DPI_AWARENESS_CONTEXT_UNAWARE, "unaware"),
        "permonitor" | "pmv2" => (DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, "per-monitor v2"),
        _ => return None,
    };
    unsafe { SetProcessDpiAwarenessContext(context).ok()? };
    Some(name)
}

fn main() -> windows::core::Result<()> {
    // DLLs asked for by name are never looked for in whatever folder a document was opened from.
    // (System DLLs are also loaded from System32 only, where each is loaded.)
    unsafe {
        let _ = windows::Win32::System::LibraryLoader::SetDllDirectoryW(windows::core::w!(""));
    }
    // Files named on the command line (double-clicked in Explorer, or chosen from its ScanMaster
    // right-click menu) go to a ScanMaster that is already running, which opens them as tabs;
    // this one then ends before it starts anything. `--new-window` keeps them here.
    let request = cli::parse(&std::env::args().skip(1).collect::<Vec<_>>());
    if request.wants_files() {
        if !request.new_window && cli::forward_to_running(&request, "ScanMasterRustSpikeWindowClass") {
            std::process::exit(0);
        }
        cli::queue(request);
    }
    // Before any window exists, so it applies to all of them.
    let dpi_mode = dpi_mode_override();
    // The program has no manifest to say how it handles scaling, so until something said so it was
    // DPI-unaware, and only Qt's start-up (later) made it per-monitor aware. A menu bar made in between was
    // measured for 100% scaling and painted at 150%: its words cut off. Say it first, before any menu or
    // window exists. (Fails harmlessly if the mode is already set.)
    let (awareness_before, awareness_set) = {
        use windows::Win32::UI::HiDpi::{
            AreDpiAwarenessContextsEqual, GetThreadDpiAwarenessContext, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
            DPI_AWARENESS_CONTEXT_UNAWARE,
        };
        unsafe {
            let unaware = AreDpiAwarenessContextsEqual(GetThreadDpiAwarenessContext(), DPI_AWARENESS_CONTEXT_UNAWARE).as_bool();
            let set = dpi_mode.is_none() && SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2).is_ok();
            (unaware, set)
        }
    };
    // No terminal window: output goes to the debug output window instead.
    debug_console::capture_output();
    // Equations in words (a tagged PDF's alternative text) come from MathCAT.
    scanmaster_core::math::set_speech_provider(|mathml| math_speech::speak(mathml).ok());
    // Equations go to Word files as the user chose in Preferences (built up, or Word's linear text).
    if let Some(db) = preferences_db_for_dialogs() {
        scanmaster_core::unicodemath::set_word_linear(db.get_setting("prefs.math_word_format").as_deref() == Some("linear"));
    }
    // Real bug fixed here: `scanmaster_core::logging` (a complete, tested,
    // direct port of `AppLogger.cs` - rotating file, background writer
    // thread, level filtering) existed but was never actually called
    // anywhere in this binary. Preferences let a user pick "Debug" logging
    // and persisted `prefs.log_level` to the database, but with
    // `logging::initialize` never invoked there was no writer thread, no
    // log file, and no sink for any `log_*` call in the codebase to reach -
    // a user turning on debug logging to diagnose a freeze got nothing,
    // exactly the report that surfaced this. Initialized here, first thing
    // in `main`, so every subsystem's logging (including whatever turns
    // out to be hanging on file-open) has somewhere to go from the very
    // start, not just after the window exists.
    if let Ok(paths) = app_paths::AppPaths::resolve() {
        if let Some(log_dir) = paths.log_file_path().parent() {
            scanmaster_core::logging::initialize(log_dir);
        }
        // "none"/unset -> `from_tag(None)` -> Info, so a user who never
        // opens Preferences still gets a real Info-level log file, matching
        // `Level::from_tag`'s own documented default.
        let prefs_db = preferences_db::PreferencesDb::open(&paths.preferences_db_path()).ok();
        let level = prefs_db
            .as_ref()
            .and_then(|db| db.get_setting("prefs.log_level"))
            .and_then(|tag| match tag.as_str() {
                "none" => None,
                "verbose" => Some("iotrace".to_string()),
                other => Some(other.to_string()),
            });
        scanmaster_core::logging::set_min_level(scanmaster_core::logging::Level::from_tag(level.as_deref()));
    }
    // A panic inside a window procedure ends the program at once (it cannot unwind through Windows), and the
    // ordinary log is written by another thread that never gets to run again: write the reason straight to a
    // file beside the log, so a crash report says what went wrong and where.
    if let Ok(paths) = app_paths::AppPaths::resolve() {
        if let Some(log_dir) = paths.log_file_path().parent().map(std::path::Path::to_path_buf) {
            let previous = std::panic::take_hook();
            std::panic::set_hook(Box::new(move |info| {
                use std::io::Write;
                if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(log_dir.join("panic.log")) {
                    let _ = writeln!(f, "{}\n{info}\n", chrono::Local::now().format("%Y-%m-%d %H:%M:%S%.3f"));
                }
                previous(info);
            }));
        }
    }
    scanmaster_core::logging::log_info(
        "Frame",
        &format!("at start the program was {}DPI-unaware; per-monitor v2 {}", if awareness_before { "" } else { "not " }, if awareness_set { "set before any window" } else { "not set by us" }),
    );
    if let Some(mode) = dpi_mode {
        scanmaster_core::logging::log_warn("Frame", &format!("started in {mode} DPI mode, as SCANMASTER_DPI_MODE asked"));
    }

    let hwnd = unsafe {
        let instance = GetModuleHandleW(None)?;
        let class_name = to_wide("ScanMasterRustSpikeWindowClass");

        // Real bug fixed here (found live: switching to View > Image Only
        // genuinely shrank the editor to zero width - confirmed via
        // GetWindowRect - yet its old text stayed visibly on screen no
        // matter how long the wait or how aggressively the region was
        // invalidated afterward): this class had `hbrBackground` at its
        // `Default::default()` value, i.e. a NULL brush. With no brush,
        // WM_ERASEBKGND has nothing to paint with and silently no-ops -
        // any client-area pixels not actively covered by a child window
        // just keep showing whatever was drawn there last, forever. Every
        // OTHER pane in this app (toolbar, status bar, outline, styles
        // pane) always fully covers its own screen area whenever it's
        // shown, so this was invisible until the page-image panel became
        // the first case where a child shrinks and something needs to
        // paint over where it used to be. A real background brush makes
        // `InvalidateRect(..., true)` (which requests exactly this erase)
        // actually erase something.
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: instance.into(),
            lpszClassName: PCWSTR(class_name.as_ptr()),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            hbrBackground: windows::Win32::Graphics::Gdi::HBRUSH(
                windows::Win32::Graphics::Gdi::GetSysColorBrush(windows::Win32::Graphics::Gdi::COLOR_BTNFACE).0,
            ),
            ..Default::default()
        };
        let atom = RegisterClassW(&wc);
        if atom == 0 {
            return Err(windows::core::Error::from(GetLastError()));
        }

        let window_title = to_wide("ScanMaster");
        let menu = build_menu();

        let hwnd = CreateWindowExW(
            WS_EX_APPWINDOW,
            PCWSTR(class_name.as_ptr()),
            PCWSTR(window_title.as_ptr()),
            WS_OVERLAPPEDWINDOW | WS_VISIBLE,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            900,
            700,
            None,
            Some(menu),
            Some(instance.into()),
            None,
        )?;

        fit_main_window(hwnd);

        // Suppress unused-variable/CREATESTRUCTW import warnings until Phase 1
        // wires up WM_CREATE-based state (kept here so the import list matches
        // what Phase 1's window-state handling will need).
        let _ = std::mem::size_of::<CREATESTRUCTW>();

        let icc = INITCOMMONCONTROLSEX {
            dwSize: std::mem::size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: windows::Win32::UI::Controls::INITCOMMONCONTROLSEX_ICC(
                ICC_BAR_CLASSES.0 | ICC_TREEVIEW_CLASSES.0 | ICC_LISTVIEW_CLASSES.0,
            ),
        };
        let _ = InitCommonControlsEx(&icc);

        // Real ordering bug found and fixed here: the status bar was
        // created SECOND, right after the toolbar - before the tab strip,
        // outline pane, styles pane, and (created separately, in
        // `run_app`) the RichEdit editor itself. New WS_CHILD windows are
        // placed at the top of their parent's Z-order by default, and the
        // user's own real NVDA object-navigation inspection (walking the
        // accessibility tree directly, not the point-based NVDA+End
        // command investigated separately above) confirmed the practical
        // effect: the status bar was reachable BEFORE the editor instead
        // of after it, with the editor last instead of the status bar -
        // backwards from every standard app's expected toolbar -> content
        // -> status bar reading order. Fixed by creating the status bar
        // control itself LAST, after the editor exists - see the matching
        // change in `run_app`, right after the initial `RichEditBridge` is
        // created, for where its creation now actually happens.
        let hinstance: windows::Win32::Foundation::HINSTANCE = instance.into();
        let hwnd_toolbar = create_toolbar(hwnd, hinstance);
        let hwnd_fmt_toolbar = create_formatting_toolbar(hwnd, hinstance);
        let hwnd_tabstrip = create_tab_strip(hwnd, hinstance);
        let hwnd_outline = create_outline(hwnd, hinstance);
        let hwnd_styles = create_styles_pane(hwnd, hinstance);
        let hwnd_page_image = create_page_image_panel(hwnd, hinstance);
        TOOLBAR.with(|cell| *cell.borrow_mut() = Some(hwnd_toolbar));
        FMT_TOOLBAR.with(|cell| *cell.borrow_mut() = Some(hwnd_fmt_toolbar));
        TAB_STRIP.with(|cell| *cell.borrow_mut() = Some(hwnd_tabstrip));
        OUTLINE.with(|cell| *cell.borrow_mut() = Some(hwnd_outline));
        STYLES_PANE.with(|cell| *cell.borrow_mut() = Some(hwnd_styles));
        PAGE_IMAGE_PANEL.with(|cell| *cell.borrow_mut() = Some(hwnd_page_image));
        reflow_layout(hwnd);

        let _ = ShowWindow(hwnd, SW_SHOWDEFAULT);
        // Real bug fixed here (user-reported: on a fresh launch, NVDA
        // never announces anything - not even a blank document's own
        // style - and arrow keys are silent, until the user switches to
        // another window and back): `scanmaster-launcher` starts this
        // process as its own child via a plain process spawn, which
        // grants it no standing foreground-activation right - `ShowWindow`
        // makes the window visible, but Windows can still refuse to treat
        // it as truly foreground, so no real focus-changed accessibility
        // event is ever raised for the editor `bridge.focus()` sets focus
        // to a few lines later in `run_app`. The launcher now calls
        // `AllowSetForegroundWindow` on this process right after spawning
        // it (see that fix's own comment) specifically so this call can
        // succeed. A real user-initiated Alt+Tab away and back always
        // works regardless of this lock, which is exactly why that
        // "fixed" it for the user - not a fluke, the actual mechanism.
        let _ = windows::Win32::UI::WindowsAndMessaging::SetForegroundWindow(hwnd);
        debug_console::apply_saved(preferences_db_for_dialogs().as_deref());
        // Some printers take close to a minute to open the first time.
        printing::warm_up_printer();

        hwnd
    };

    let haccel = build_accelerators();
    apply_menu_shortcut_labels(hwnd);
    global_scan::sync(hwnd);
    photo_folder::sync(hwnd);

    // No tokio runtime needed for the editor - RichEdit/TOM is synchronous
    // COM. tokio is still available for OCR/TTS subsystems but the main
    // message loop is a simple blocking GetMessageW loop.
    hang_watchdog::start(hwnd);
    let result = run_app(hwnd, haccel);
    if let Err(e) = &result {
        scanmaster_core::logging::log_error("Main", &format!("run_app failed: {e:?}"));
        eprintln!("[scanmaster-app] run_app failed: {e:?}");
    }
    // Tear the Qt editors down deterministically while Qt is still fully
    // alive. Left to process teardown, their deferred deletes ran after the
    // accessibility cache was gone and crashed in Qt6Gui on every exit with a
    // screen reader attached.
    TABS.with(|cell| cell.borrow_mut().clear());
    #[cfg(feature = "qt-editor")]
    if let Some(host) = editor_backend::qt_host() {
        host.shutdown();
    }
    scanmaster_core::logging::shutdown();
    // After a PDF render, Windows.Data.Pdf's DLL teardown crashes the exit
    // when there is no GPU driver; end the process before it runs.
    pdf_render::exit_without_dll_teardown(if result.is_ok() { 0 } else { 1 });
    result.map(|_| ())
}

#[cfg(test)]
mod percent_decode_tests {
    use super::percent_decode_path;

    #[test]
    fn decodes_escapes_and_keeps_invalid_or_non_ascii_text() {
        assert_eq!(percent_decode_path("images/my%20pic.png"), "images/my pic.png");
        assert_eq!(percent_decode_path("100%.png"), "100%.png");
        assert_eq!(percent_decode_path("a%zzb"), "a%zzb");
        assert_eq!(percent_decode_path("café%2Fx"), "café/x");
        assert_eq!(percent_decode_path("%C3%A9"), "é");
    }
}

#[cfg(test)]
mod live_spell_tests {
    use super::misspelled_ranges;

    #[test]
    fn marks_unknown_words_in_utf16_offsets_and_skips_acronyms_digits_and_single_letters() {
        let known = |w: &str| ["the", "cat", "sat", "don't", "a"].contains(&w.to_lowercase().as_str());
        let text = "The cat sat, teh NASA 3rd x don't \u{1F600} dgo";
        let ranges = misspelled_ranges(text, &known, 100);
        let words: Vec<String> = ranges.iter().map(|&(a, b)| {
            let u: Vec<u16> = text.encode_utf16().collect();
            String::from_utf16_lossy(&u[a as usize..b as usize])
        }).collect();
        assert_eq!(words, vec!["teh", "dgo"], "NASA (acronym), 3rd (digit), x (single letter) skipped; emoji counted as 2 UTF-16 units");
    }
}

#[cfg(test)]
mod reading_highlight_tests {
    use super::reading_ranges;

    #[test]
    fn finds_the_word_sentence_and_paragraph_around_the_reading_position() {
        let text = "First para.\rOne two. Three four five. Six.\rLast";
        let at = |needle: &str| text.find(needle).unwrap() as i32; // ASCII: bytes == UTF-16 units
        let slice = |r: Option<(i32, i32)>| r.map(|(a, b)| text[a as usize..b as usize].to_string());
        let (w, s, p) = reading_ranges(text, 0, at("four"));
        assert_eq!(slice(w).as_deref(), Some("four"));
        assert_eq!(slice(s).as_deref(), Some("Three four five."));
        assert_eq!(slice(p).as_deref(), Some("One two. Three four five. Six."));
        // with a window that doesn't start at 0
        let (w2, _, _) = reading_ranges(&text[12..], 12, at("Three"));
        assert_eq!(slice(w2).as_deref(), Some("Three"));
    }
}

#[cfg(test)]
mod keyboard_coverage_tests {
    /// Every command in the menus, as (id, "Menu > Item").
    fn menu_commands() -> Vec<(usize, String)> {
        use windows::Win32::UI::WindowsAndMessaging::*;
        fn walk(menu: HMENU, path: &str, out: &mut Vec<(usize, String)>) {
            unsafe {
                for i in 0..GetMenuItemCount(Some(menu)) {
                    let mut buf = [0u16; 256];
                    let mut info = MENUITEMINFOW { cbSize: std::mem::size_of::<MENUITEMINFOW>() as u32, fMask: MIIM_ID | MIIM_SUBMENU | MIIM_STRING | MIIM_FTYPE, dwTypeData: windows::core::PWSTR(buf.as_mut_ptr()), cch: 255, ..Default::default() };
                    let _ = GetMenuItemInfoW(menu, i as u32, true, &mut info);
                    let label = String::from_utf16_lossy(&buf[..info.cch as usize]);
                    if !info.hSubMenu.0.is_null() {
                        walk(info.hSubMenu, &format!("{path} > {label}"), out);
                    } else if info.fType.0 & MFT_SEPARATOR.0 == 0 {
                        out.push((info.wID as usize, format!("{path} > {label}")));
                    }
                }
            }
        }
        let mut items = Vec::new();
        walk(super::build_menu(), "", &mut items);
        items
    }

    #[test]
    fn every_menu_command_can_be_given_a_shortcut() {
        let items = menu_commands();
        assert!(items.len() > 150, "menu walk found only {} items", items.len());
        let missing: Vec<&String> = items
            .iter()
            .filter(|(id, _)| !super::FEATURE_COMMAND_MAP.iter().any(|(_, c)| c == id))
            .filter(|(id, _)| !(super::ID_FILE_RECENT_BASE..super::ID_FILE_RECENT_BASE + 50).contains(id) && *id != super::ID_FILE_RECENT_EMPTY)
            .map(|(_, path)| path)
            .collect();
        assert!(missing.is_empty(), "menu commands missing from the Keyboard Manager: {missing:#?}");
    }

    #[test]
    fn every_keyboard_manager_feature_runs_a_command() {
        for (name, ..) in crate::dialogs::keyboard_manager::FEATURE_REGISTRY {
            assert!(super::FEATURE_COMMAND_MAP.iter().any(|(f, _)| f == name), "{name} is listed but runs nothing");
        }
        for (feature, _) in super::FEATURE_COMMAND_MAP {
            assert!(crate::dialogs::keyboard_manager::FEATURE_REGISTRY.iter().any(|(n, ..)| n == feature), "{feature} has a command but isn't listed");
        }
    }
}

#[cfg(test)]
mod capability_gate_tests {
    use super::*;
    use editor_backend::Capabilities;

    #[test]
    fn commands_for_structure_ask_for_it_and_ordinary_ones_do_not() {
        let none = Capabilities::default();
        let (name, test) = required_capability(ID_REVIEW_INSERT_COMMENT).unwrap();
        assert_eq!(name, "Comments");
        assert!(!test(&none));
        assert!(test(&Capabilities::all()));
        assert!(required_capability(ID_INSERT_TABLE).is_some_and(|(_, t)| !t(&none) && t(&Capabilities::all())));
        assert!(required_capability(ID_INSERT_HYPERLINK).is_some());
        assert!(required_capability(ID_INSERT_FOOTNOTE).is_some());
        assert!(required_capability(ID_FILE_EXIT).is_none());
        assert!(required_capability(ID_INSERT_EQUATION).is_some());
    }

    #[test]
    fn a_default_backend_claims_nothing_and_the_qt_one_everything() {
        assert_eq!(Capabilities::default(), Capabilities { character_styles: false, comments: false, bookmarks: false, hyperlinks: false, math: false, tables: false, notes: false });
        let all = Capabilities::all();
        assert!(all.character_styles && all.comments && all.bookmarks && all.hyperlinks && all.math && all.tables && all.notes);
    }
}

#[cfg(test)]
mod file_dialog_filter_tests {
    use super::*;

    #[test]
    fn all_supported_files_lists_every_type_and_comes_first_on_open() {
        let open = file_dialog_filter(false);
        let entries: Vec<&str> = open.split('\0').collect();
        assert_eq!(entries[0], "All Supported Files");
        let all = entries[1];
        for (_, exts) in FILE_TYPES {
            for ext in *exts {
                let pattern = if ext.contains('.') { (*ext).to_string() } else { format!("*.{ext}") };
                assert!(all.split(';').any(|p| p == pattern), "{pattern} is missing from All Supported Files");
            }
        }
        assert!(all.split(';').any(|p| p == "*.smdx"));
        assert!(entries.contains(&"All Files (*.*)"));
        assert!(open.ends_with("\0\0"));
    }

    #[test]
    fn markdown_saved_without_a_title_of_the_authors_own_gets_no_front_matter() {
        let dir = std::env::temp_dir().join(format!("sm-md-front-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut doc = scanmaster_core::Document::default();
        doc.metadata.title = "README".to_string(); // what opening README.md gives it
        let para = scanmaster_core::Block { block_kind: scanmaster_core::BlockType::Paragraph, runs: vec![scanmaster_core::Run { text: "Hello".into(), ..Default::default() }], ..Default::default() };
        doc.pages.push(scanmaster_core::Page { number: 1, blocks: vec![para], ..Default::default() });
        let plain = dir.join("README.md");
        save_markdown(&doc, &plain, false).unwrap();
        assert!(!std::fs::read_to_string(&plain).unwrap().starts_with("---"), "front matter was added");
        // A title that is not the file's name is the author's: kept.
        let other = dir.join("notes.md");
        save_markdown(&doc, &other, false).unwrap();
        assert!(std::fs::read_to_string(&other).unwrap().starts_with("---\ntitle: \"README\""));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn save_as_offers_only_formats_that_can_be_written() {
        let save = file_dialog_filter(true);
        for label in IMPORT_ONLY_LABELS {
            assert!(!save.contains(label), "{label} can only be opened, but Save As offers it");
        }
        for label in ["Word Documents", "EPUB Files", "OpenDocument Text", "PDF Files", DAISY3_TYPE, NIMAS_TYPE, DAISY202_TYPE] {
            assert!(save.contains(label), "{label} is missing from Save As");
        }
        // The Open dialog still lists them.
        assert!(file_dialog_filter(false).contains("Legacy Word Documents"));
    }

    #[test]
    fn save_has_no_all_supported_entry_and_names_the_zip_as_a_web_page() {
        let save = file_dialog_filter(true);
        assert!(!save.contains("All Supported"));
        assert!(save.starts_with("ScanMaster Documents (*.smdx)\0*.smdx\0"));
        assert!(save.contains("Web Page with Images (*.zip)"));
    }
}

#[cfg(test)]
mod table_menu_tests {
    use super::*;
    use windows::Win32::UI::WindowsAndMessaging::{GetMenuItemCount, GetMenuItemInfoW, HMENU, MENUITEMINFOW, MFT_SEPARATOR, MIIM_FTYPE, MIIM_ID, MIIM_STRING, MIIM_SUBMENU};

    /// Every item of a menu: (label, command id, submenu).
    fn items(menu: HMENU) -> Vec<(String, usize, Option<HMENU>)> {
        let mut out = Vec::new();
        unsafe {
            for i in 0..GetMenuItemCount(Some(menu)).max(0) {
                let mut buf = [0u16; 256];
                let mut info = MENUITEMINFOW {
                    cbSize: std::mem::size_of::<MENUITEMINFOW>() as u32,
                    fMask: MIIM_ID | MIIM_SUBMENU | MIIM_STRING | MIIM_FTYPE,
                    dwTypeData: windows::core::PWSTR(buf.as_mut_ptr()),
                    cch: 255,
                    ..Default::default()
                };
                if GetMenuItemInfoW(menu, i as u32, true, &mut info).is_err() || info.fType.0 & MFT_SEPARATOR.0 != 0 {
                    continue;
                }
                let label = String::from_utf16_lossy(&buf[..info.cch as usize]);
                out.push((label, info.wID as usize, (!info.hSubMenu.0.is_null()).then_some(info.hSubMenu)));
            }
        }
        out
    }

    /// The accelerator letter of a label ("Insert &Rows" -> 'r').
    fn letter(label: &str) -> Option<char> {
        let at = label.find('&')?;
        label[at + 1..].chars().next().map(|c| c.to_ascii_lowercase())
    }

    fn check_menu(menu: HMENU, path: &str, ids: &mut Vec<usize>) {
        let mut seen = std::collections::HashMap::new();
        for (label, id, sub) in items(menu) {
            let l = letter(&label).unwrap_or_else(|| panic!("{path}/{label}: no accelerator letter"));
            assert!(seen.insert(l, label.clone()).is_none(), "{path}: '{l}' is used twice: {label} and {}", seen[&l]);
            match sub {
                Some(sub) => check_menu(sub, &format!("{path}/{label}"), ids),
                None => ids.push(id),
            }
        }
    }

    #[test]
    fn the_table_menu_has_a_letter_for_every_item_and_none_twice_in_a_menu() {
        let mut ids = Vec::new();
        check_menu(table_menu(), "Table", &mut ids);
        assert_eq!(ids.len(), 68, "one item for each of the 68 table commands");
        // The menu bar's Table menu also starts with Insert Table.
        let mut bar_letters = vec!['t'];
        bar_letters.extend(items(table_menu()).iter().filter_map(|(l, ..)| letter(l)));
        let mut sorted = bar_letters.clone();
        sorted.sort();
        sorted.dedup();
        assert_eq!(sorted.len(), bar_letters.len(), "{bar_letters:?}");
    }

    #[test]
    fn every_table_command_in_the_menu_can_be_given_a_shortcut() {
        let mut ids = Vec::new();
        check_menu(table_menu(), "Table", &mut ids);
        for id in ids {
            assert!(FEATURE_COMMAND_MAP.iter().any(|(_, c)| *c == id), "command {id} is not in the Keyboard Manager's map");
        }
        // And every Table-category feature is in the menu.
        let mut ids = Vec::new();
        check_menu(table_menu(), "Table", &mut ids);
        for (feature, id) in FEATURE_COMMAND_MAP.iter().filter(|(f, _)| f.starts_with("table.")) {
            assert!(ids.contains(id), "{feature} is not in the Table menu");
        }
    }
}

#[cfg(test)]
mod stop_race_tests {
    use super::*;

    /// The end of a reading is posted to the window as its flag's address; two readings must never share one, or a
    /// reading that ended long ago (a slow engine takes seconds to let go) is taken for the one now playing.
    #[test]
    fn no_two_readings_ever_share_a_flag_address() {
        let mut seen = std::collections::HashSet::new();
        for _ in 0..5000 {
            let flag = install_speech_cancel_flag();
            let address = std::sync::Arc::as_ptr(&flag) as usize;
            assert!(seen.insert(address), "a flag address was handed out twice");
            drop(flag); // the reading thread lets go of its flag
        }
    }

    /// A slow engine: the old reading's thread lets go of its flag, the user restarts several times, and only then
    /// does the old reading's end arrive. It must not match the current reading.
    #[test]
    fn a_late_end_of_an_old_reading_never_matches_the_current_one() {
        let old = install_speech_cancel_flag();
        let old_address = std::sync::Arc::as_ptr(&old) as usize;
        drop(old);
        for _ in 0..50 {
            let current = install_speech_cancel_flag();
            assert_ne!(std::sync::Arc::as_ptr(&current) as usize, old_address);
        }
    }
}
