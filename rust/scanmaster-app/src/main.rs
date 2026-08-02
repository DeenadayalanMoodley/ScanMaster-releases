// Phase 0 of the Rust rewrite feasibility spike (see
// docs/plan-rust-rewrite-feasibility.md):
//   step 1 - a minimal Win32 window, menu, and message loop using windows-rs,
//            equivalent to what ScanMaster.RichEditSpike proved for C#.
//   step 2 - host a WebView2 control in that window and load the *unmodified*
//            ProseMirror editor assets from ScanMaster.App/Editor/ProseMirror/web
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
//            (ScanMaster.Accessibility/StatusBarAutomationPeer.cs).
//
// Phase 2 step 4 of docs/plan-rust-rewrite-feasibility.md: the WebView2 setup
// and ExecuteScript round-trip now go through `editor_bridge`'s real async
// API (tokio `current_thread` runtime + `LocalSet`, since WebView2's COM
// objects are STA/!Send - see editor_bridge.rs's module doc comment for the
// full threading-model reasoning) instead of the earlier steps' blocking
// `wait_for_async_operation`/`mpsc::recv()` calls.

mod addon_manager;
mod ai_providers;
mod app_paths;
mod changelog_fetcher;
mod chm;
mod clip_store;
mod editor_bridge;
mod ffmpeg;
mod ocr_paddle;
mod ocr_tesseract;
mod ocr_windows;
mod kokoro_inference;
mod language_tool_server;
mod pandoc;
mod piper_espeak;
mod piper_inference;
mod preferences_db;
mod sapi5;
mod scan_escl;
mod scan_image;
mod scan_wia;
mod spell_checker;
mod supertonic_inference;
mod update_checker;
mod update_installer;
mod wasapi_output;
mod winrt_tts;

use std::cell::RefCell;
use std::time::Duration;

use webview2_com::Microsoft::Web::WebView2::Win32::{
    ICoreWebView2, ICoreWebView2Controller, COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC,
};
use webview2_com::WebMessageReceivedEventHandler;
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
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetClientRect,
    GetWindowRect, GetWindowTextW, IsDialogMessageW, LoadCursorW, PeekMessageW, PostQuitMessage,
    RegisterClassW, SendMessageW, SetWindowPos, ShowWindow, TranslateMessage, BM_GETCHECK,
    BS_AUTOCHECKBOX, BS_PUSHBUTTON, CREATESTRUCTW, CW_USEDEFAULT, ES_AUTOHSCROLL, IDC_ARROW, MSG,
    PM_REMOVE, SET_WINDOW_POS_FLAGS, SW_HIDE, SW_SHOW, SW_SHOWDEFAULT, SWP_NOZORDER, WM_CLOSE,
    WM_COMMAND, WM_DESTROY, WM_KEYDOWN, WM_NOTIFY, WM_QUIT, WM_SETFOCUS, WM_SIZE, WNDCLASSW,
    WS_CHILD, WS_EX_APPWINDOW, WS_EX_CONTROLPARENT, WS_EX_DLGMODALFRAME, WS_OVERLAPPEDWINDOW,
    WS_POPUPWINDOW, WS_TABSTOP, WS_VISIBLE,
};

const ID_FILE_EXIT: usize = 1001;
const ID_TB_OPEN: usize = 2001;
const ID_TB_SAVE: usize = 2002;

// File menu (matches ScanMaster.App/MainWindow.xaml's File menu, structural
// items only - most have no handler yet since they need document I/O
// (SmdxReader/Writer, dialogs) this spike doesn't have. Exit is the one
// already-working exception, wired since Phase 0 step 1.
const ID_FILE_NEW: usize = 1010;
const ID_FILE_OPEN: usize = 1011;
const ID_FILE_CLOSE_TAB: usize = 1012;
const ID_FILE_SAVE: usize = 1013;
const ID_FILE_SAVE_AS: usize = 1014;
const ID_FILE_BATCH_CONVERT: usize = 1015;
const ID_FILE_SPLIT_CONVERT: usize = 1016;
const ID_FILE_PAGE_SETUP: usize = 1017;
const ID_FILE_PRINT_PREVIEW: usize = 1018;
const ID_FILE_PRINT: usize = 1019;

// Edit menu. Undo/Redo/Cut/Copy/Paste/Select All are REAL - wired to
// `EditorBridge` async calls via the `BRIDGE` thread_local in `wndproc`
// (see there), not just menu-shell placeholders. The rest are structural
// only (Find/Replace/Go To need dialogs; Paste Plain/Paste Special/the
// page-range Selection submenu items need document-model plumbing this
// spike doesn't have yet).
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

// Find & Replace dialog's own child controls - a separate top-level window
// with its own WM_COMMAND dispatch (find_replace_wndproc), so this ID
// namespace doesn't need to avoid the menu IDs above; kept in a clearly
// distinct block (3000s) for readability anyway.
const FR_ID_FIND_EDIT: i32 = 3001;
const FR_ID_REPLACE_EDIT: i32 = 3002;
const FR_ID_MATCH_CASE: i32 = 3003;
const FR_ID_WHOLE_WORD: i32 = 3004;
const FR_ID_FIND_NEXT_BTN: i32 = 3005;
const FR_ID_REPLACE_BTN: i32 = 3006;
const FR_ID_REPLACE_ALL_BTN: i32 = 3007;
/// Real, deliberate value: Win32's predefined `IDCANCEL` (2), NOT an
/// arbitrary ID in the 3000s block above. `IsDialogMessageW` (used for this
/// dialog's Tab/Enter navigation - see `message_pump_loop`) has its own
/// built-in Escape handling that looks specifically for a control with this
/// exact ID and posts `WM_COMMAND(IDCANCEL)` to it - found via real testing,
/// not assumed: a first version used an arbitrary ID here, and Escape
/// silently did nothing because `IsDialogMessageW` intercepts and "handles"
/// Escape internally (consuming it before this window's own WM_KEYDOWN case
/// ever saw it) whenever there's no real `IDCANCEL` control to route it to.
const FR_ID_CLOSE_BTN: i32 = 2;

// View menu. Standard Toolbar/Status Bar are REAL toggles (this spike
// genuinely owns those two native controls, via ShowWindow + reflow_layout +
// a real menu-checkmark flip through the CheckMenuItem/VIEW_MENU
// plumbing below). Zoom In/Out/Normal Size are REAL, backed by
// `EditorBridge::set_zoom`. The 5 Accessibility Template items are REAL,
// each applying a plausible-but-approximate font/size/color combination via
// `set_whole_document_font_and_color`/`set_background_color` - not a byte-
// for-byte port of `MainWindow.xaml.cs`'s `ApplyTemplate`, which this spike
// doesn't have the document-model/style-lookup machinery to replicate yet.
// Everything else (Formatting Toolbar as a SEPARATE toggle, Page Sidebar,
// Continuous/Text Only/Image Only/Both, Navigation/Styles Pane panels,
// Browse Mode, Next/Previous Document) is a structural placeholder - none
// of those have a real backing feature in this spike yet.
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
const ID_VIEW_TEMPLATE_HIGH_CONTRAST: usize = 1218;
const ID_VIEW_TEMPLATE_SCREEN_READER: usize = 1219;
const ID_VIEW_NEXT_DOCUMENT: usize = 1220;
const ID_VIEW_PREV_DOCUMENT: usize = 1221;
// F6/Shift+F6 pane cycling - keyboard-only, no menu entry (matches the C#
// app's own MainWindow.xaml.cs CyclePane, which is likewise F6-only with no
// View menu item). See `cycle_pane`.
const ID_VIEW_CYCLE_PANE_NEXT: usize = 1222;
const ID_VIEW_CYCLE_PANE_PREV: usize = 1223;

// Insert menu. Only Page Break is real (an unambiguous, dialog-free action
// with a direct 1:1 EditorBridge method - `MainWindow.xaml`'s own item has
// no "…" either, confirming it's not meant to open a dialog). Everything
// else needs a file picker, an ID-generation scheme, or a dialog this spike
// doesn't have - honest placeholders, not guessed-at defaults.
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

// Format menu. Bold/Italic/Underline/Superscript/Subscript/Strikethrough are
// REAL toggles (read current formatting via `get_selection_formatting`/
// `get_selection_strikethrough`, flip it, write it back - genuine toggle
// semantics, matching `EditingCommands.ToggleBold` etc. in the C# XAML, not
// just an always-true `set_selection_bold(true)`). Change Case (5 items) is
// REAL, built from `get_selection`/`get_selected_text`/`replace_range` - no
// dedicated bridge method needed, just composing existing primitives. The
// Styles submenu's Normal/Heading 1-6 are REAL via
// `set_selection_heading_level`. Everything else needs a dialog (Font,
// Paragraph, Bullets, Borders, Tabs, Language, color pickers, Apply Style,
// Styles manager) or an AI integration (Describe Image) this spike doesn't
// have - honest placeholders.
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

// Tools menu. Word Count and Sort Lines are REAL, both composed from
// existing text-op primitives (`get_text_range`/`replace_range`) with no
// dedicated bridge method needed - Word Count logs the count (no results
// dialog exists yet to show it in), Sort Lines sorts the WHOLE document's
// lines (a deliberate simplification - the C# feature operates on the
// current selection, which needs selection-aware line-boundary logic this
// pass doesn't build). Spelling/Grammar/Dictionary/Autocorrect/AI Assistant/
// Clips/Scanner Diagnostics/Plugin Manager/Keyboard Manager/Preferences all
// need real subsystems (Phase 4/6 territory) - honest placeholders.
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

// Speech menu. No TTS integration exists in this spike yet at all (Phase 5
// territory) - every item here is a structural placeholder, none are real.
// Built anyway (not skipped) because the user asked for this menu
// specifically; matches this spike's "flag the gap, don't hide it"
// discipline rather than silently omitting a whole menu.
const ID_SPEECH_READ_ALL: usize = 1600;
const ID_SPEECH_READ_FROM_CURSOR: usize = 1601;
const ID_SPEECH_PAUSE_RESUME: usize = 1602;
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

// Help menu. About ScanMaster is REAL (a native MessageBoxW - no
// EditorBridge/document-model dependency at all, so it's real regardless of
// what else this spike has). The rest need real files/HTTP this spike
// doesn't have - honest placeholders.
const ID_HELP_USER_MANUAL: usize = 1700;
const ID_HELP_QUICK_START: usize = 1701;
const ID_HELP_KEYBOARD_SHORTCUTS: usize = 1702;
const ID_HELP_RELEASE_NOTES: usize = 1703;
const ID_HELP_CHECK_UPDATES: usize = 1704;
const ID_HELP_ABOUT: usize = 1705;

// Pages menu. All placeholders - this spike has no multi-page document
// model (`Document::pages` exists in `scanmaster-core`, but nothing here
// loads a real multi-page document or tracks "current page"). Go to Page…
// deliberately reuses `ID_EDIT_GOTO_PAGE`, not a new ID - the C# XAML binds
// both Edit > Go to Page… and Pages > Go to Page… to the exact same
// `GoToPageCommand`/accelerator, so this is a faithful port of that reuse,
// not a corner cut.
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

// Scan menu. All placeholders - real scanning needs WIA/TWAIN/ESCL device
// access (Phase 4 territory, needs real hardware to even spike, per
// docs/plan-rust-rewrite-feasibility.md's own Phase 0 step 7 gate).
const ID_SCAN_DOCUMENT: usize = 1900;
const ID_SCAN_ONLY: usize = 1901;
const ID_SCAN_AND_RECOGNIZE: usize = 1902;
const ID_SCAN_RECOGNIZE_ONLY: usize = 1903;
const ID_SCAN_BEFORE: usize = 1904;
const ID_SCAN_AFTER: usize = 1905;
const ID_SCAN_AT_BEGIN: usize = 1906;
const ID_SCAN_AT_END: usize = 1907;
const ID_SCAN_CAMERA: usize = 1908;
const ID_SCAN_OCR_LANGUAGE_MANAGER: usize = 1909;

// Review menu. All placeholders - comments/heading-lint are real subsystems
// (`ScanMaster.Core.Accessibility.HeadingStructureLinter` on the C# side)
// this spike hasn't ported.
// 2000s deliberately skipped here - ID_TB_OPEN/ID_TB_SAVE (near the top of
// this file, 2001/2002) already live there from the Phase 0 toolbar demo;
// Review gets its own clear block instead of colliding with them.
const ID_REVIEW_INSERT_COMMENT: usize = 2100;
const ID_REVIEW_NEXT_COMMENT: usize = 2101;
const ID_REVIEW_PREV_COMMENT: usize = 2102;
const ID_REVIEW_MANAGE_COMMENTS: usize = 2103;
const ID_REVIEW_CHECK_HEADING_STRUCTURE: usize = 2104;

const VIRTUAL_HOST: &str = "scanmaster-editor.local";
const START_PAGE: &str = "https://scanmaster-editor.local/editor-host.html";

thread_local! {
    /// Single-window spike: no need for the Rc<RefCell<..>>-per-HWND song and
    /// dance the upstream webview2-com sample uses for multi-window support.
    static WEBVIEW: RefCell<Option<(ICoreWebView2Controller, ICoreWebView2)>> = const { RefCell::new(None) };
    /// Native common-control child windows created in `main` after the frame
    /// window exists. Read from `wndproc`'s WM_SIZE handler to reflow the
    /// WebView2 controller's bounds around them.
    static TOOLBAR: RefCell<Option<HWND>> = const { RefCell::new(None) };
    static STATUSBAR: RefCell<Option<HWND>> = const { RefCell::new(None) };
    /// Set once in `run_app` right after the bridge is created. Read from
    /// `wndproc`'s WM_COMMAND handler so real menu clicks/accelerators
    /// (Undo/Redo/Cut/Copy/Paste/Select All) can `spawn_local` a genuine
    /// `EditorBridge` call, the same synchronous-callback-into-async
    /// bridging pattern already proven for `WebMessageReceived`'s "ready"
    /// handler - see editor_bridge.rs's module doc comment for why
    /// `spawn_local` (not `tokio::spawn`) is required here.
    static BRIDGE: RefCell<Option<editor_bridge::EditorBridge>> = const { RefCell::new(None) };
    /// The View menu's own HMENU, set once in `build_menu`. Read from
    /// `handle_command` to flip the real Win32 checkmark
    /// (`CheckMenuItem`/MF_BYCOMMAND) on Standard Toolbar/Status Bar when
    /// their visibility is genuinely toggled - a checkable menu item whose
    /// checkmark never changes would be a worse placeholder than a plain
    /// item, so this one gets real state.
    static VIEW_MENU: RefCell<Option<windows::Win32::UI::WindowsAndMessaging::HMENU>> = const { RefCell::new(None) };
    static STD_TOOLBAR_VISIBLE: std::cell::Cell<bool> = const { std::cell::Cell::new(true) };
    static STATUS_BAR_VISIBLE: std::cell::Cell<bool> = const { std::cell::Cell::new(true) };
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
    /// The document last loaded into or extracted from the editor - the
    /// `metadata_source` `EditorBridge::extract_document` needs (page
    /// layout/styles/notes aren't carried by the ProseMirror doc tree
    /// itself, see that method's own doc comment), and what `File > Save`
    /// re-encodes to .smdx. `None` only before the very first `File > New`/
    /// `Open` of this run.
    static CURRENT_DOCUMENT: RefCell<Option<scanmaster_core::Document>> = const { RefCell::new(None) };
    /// Set by `File > Open`/`Save As`, read by `File > Save` to decide
    /// whether it can write in place or must fall back to `Save As`'s file
    /// picker. `None` for a brand-new, never-saved document.
    static CURRENT_FILE_PATH: RefCell<Option<std::path::PathBuf>> = const { RefCell::new(None) };
    /// The Find & Replace dialog's own top-level hwnd - lazily created on
    /// first `Edit > Find`/`Replace`, then hidden (never destroyed) on
    /// Close/Escape so reopening it remembers the last search text, matching
    /// how every real editor's Find dialog behaves.
    static FIND_DIALOG: RefCell<Option<HWND>> = const { RefCell::new(None) };
    /// The dialog's own child control hwnds, populated once at creation time
    /// by `create_find_replace_dialog` - read by the button handlers to pull
    /// live field values, never recomputed via a hwnd search.
    static FIND_CONTROLS: RefCell<Option<FindReplaceControls>> = const { RefCell::new(None) };
}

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
fn create_toolbar(hwnd_parent: HWND, instance: windows::Win32::Foundation::HINSTANCE) -> HWND {
    unsafe {
        let class_name = to_wide("ToolbarWindow32");
        let hwnd_toolbar = CreateWindowExW(
            Default::default(),
            PCWSTR(class_name.as_ptr()),
            None,
            WS_CHILD | WS_VISIBLE | windows::Win32::UI::WindowsAndMessaging::WINDOW_STYLE(TBSTYLE_FLAT | TBSTYLE_TOOLTIPS),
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

        let open_label = to_wide("Open");
        let save_label = to_wide("Save");
        let buttons = [
            TBBUTTON {
                iBitmap: -2, // I_IMAGENONE: text-only button, no bitmap staged for this spike
                idCommand: ID_TB_OPEN as i32,
                fsState: TBSTATE_ENABLED as u8,
                fsStyle: TBSTYLE_BUTTON as u8,
                bReserved: [0; 6],
                dwData: 0,
                iString: open_label.as_ptr() as isize,
            },
            TBBUTTON {
                iBitmap: -2,
                idCommand: ID_TB_SAVE as i32,
                fsState: TBSTATE_ENABLED as u8,
                fsStyle: TBSTYLE_BUTTON as u8,
                bReserved: [0; 6],
                dwData: 0,
                iString: save_label.as_ptr() as isize,
            },
        ];
        SendMessageW(
            hwnd_toolbar,
            TB_ADDBUTTONSW,
            Some(WPARAM(buttons.len())),
            Some(LPARAM(buttons.as_ptr() as isize)),
        );
        SendMessageW(hwnd_toolbar, TB_AUTOSIZE, Some(WPARAM(0)), Some(LPARAM(0)));

        hwnd_toolbar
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
async fn refresh_outline(bridge: editor_bridge::EditorBridge) {
    let Some(hwnd_outline) = OUTLINE.with(|cell| *cell.borrow()) else {
        return;
    };

    let ranges = match bridge.get_paragraph_style_ranges().await {
        Ok(v) => v,
        Err(e) => {
            println!("[scanmaster-app] refresh_outline: get_paragraph_style_ranges FAILED: {e:?}");
            return;
        }
    };

    let metadata_source = scanmaster_core::Document::default();
    let doc = match bridge.extract_document(&metadata_source).await {
        Ok(v) => v,
        Err(e) => {
            println!("[scanmaster-app] refresh_outline: extract_document FAILED: {e:?}");
            return;
        }
    };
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
            cx: STYLES_PANE_WIDTH - 24,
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

    let toolbar_height = TOOLBAR.with(|cell| cell.borrow().map(window_height).unwrap_or(0));

    STATUSBAR.with(|cell| {
        if let Some(hwnd_status) = *cell.borrow() {
            // msctls_statusbar32's own WM_SIZE handling re-fits it to its
            // parent's width and re-docks it to the bottom - the standard
            // Win32 idiom, no manual SetWindowPos math needed for it.
            unsafe {
                let _ = SendMessageW(hwnd_status, WM_SIZE, Some(WPARAM(0)), Some(LPARAM(0)));
            }
        }
    });
    let statusbar_height = STATUSBAR.with(|cell| cell.borrow().map(window_height).unwrap_or(0));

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

    let outline_visible = OUTLINE_VISIBLE.with(std::cell::Cell::get);
    let outline_width = if outline_visible { OUTLINE_WIDTH } else { 0 };
    let content_height =
        (client_rect.bottom - client_rect.top - toolbar_height - statusbar_height).max(0);
    OUTLINE.with(|cell| {
        if let Some(hwnd_outline) = *cell.borrow() {
            unsafe {
                let _ = SetWindowPos(
                    hwnd_outline,
                    None,
                    0,
                    toolbar_height,
                    outline_width,
                    content_height,
                    SET_WINDOW_POS_FLAGS(SWP_NOZORDER.0),
                );
            }
        }
    });

    let styles_pane_visible = STYLES_PANE_VISIBLE.with(std::cell::Cell::get);
    let styles_pane_width = if styles_pane_visible { STYLES_PANE_WIDTH } else { 0 };
    STYLES_PANE.with(|cell| {
        if let Some(hwnd_styles) = *cell.borrow() {
            unsafe {
                let _ = SetWindowPos(
                    hwnd_styles,
                    None,
                    (client_rect.right - client_rect.left - styles_pane_width).max(0),
                    toolbar_height,
                    styles_pane_width,
                    content_height,
                    SET_WINDOW_POS_FLAGS(SWP_NOZORDER.0),
                );
            }
        }
    });

    let webview_left = outline_width;
    let webview_top = toolbar_height;
    let webview_width =
        (client_rect.right - client_rect.left - outline_width - styles_pane_width).max(0);
    WEBVIEW.with(|cell| {
        if let Some((controller, _)) = cell.borrow().as_ref() {
            let bounds = RECT {
                left: webview_left,
                top: webview_top,
                right: webview_left + webview_width,
                bottom: webview_top + content_height,
            };
            unsafe {
                let _ = controller.SetBounds(bounds);
            }
        }
    });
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

/// Builds the Win32 menu bar. File and Edit are now real, structural ports of
/// `ScanMaster.App/MainWindow.xaml`'s own File/Edit menus (same items, same
/// mnemonics, same accelerator text) - Undo/Redo/Cut/Copy/Paste/Select All
/// are wired to genuine `EditorBridge` calls via `handle_command`, the rest
/// are honest placeholders (see that function's doc comment). View/Insert/
/// Format/Tools/Speech/Help are NOT built yet - deliberately not stubbed as
/// empty popups, which would look broken (an empty Win32 dropdown) rather
/// than honestly "not started".
fn build_menu() -> windows::Win32::UI::WindowsAndMessaging::HMENU {
    use windows::Win32::UI::WindowsAndMessaging::CreateMenu;
    unsafe {
        let file_menu = CreatePopupMenu_checked();
        append_str(file_menu, ID_FILE_NEW, "&New\tCtrl+N");
        append_str(file_menu, ID_FILE_OPEN, "&Open…\tCtrl+O");
        append_str(file_menu, ID_FILE_CLOSE_TAB, "&Close Tab\tCtrl+W");
        append_sep(file_menu);
        append_str(file_menu, ID_FILE_SAVE, "&Save\tCtrl+S");
        append_str(file_menu, ID_FILE_SAVE_AS, "Save &As…\tF12");
        append_str(file_menu, ID_FILE_BATCH_CONVERT, "&Batch Document Convert…");
        append_str(file_menu, ID_FILE_SPLIT_CONVERT, "Sp&lit and Convert…");
        append_sep(file_menu);
        append_str(file_menu, ID_FILE_PAGE_SETUP, "Page Set&up…");
        append_str(file_menu, ID_FILE_PRINT_PREVIEW, "Print Pre&view…");
        append_str(file_menu, ID_FILE_PRINT, "&Print…\tCtrl+P");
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
        append_str(edit_menu, ID_EDIT_PASTE_SPECIAL, "Past&e Special…");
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
        append_str(edit_menu, ID_EDIT_GOTO_PAGE, "&Go to Page…\tCtrl+G");
        append_str(edit_menu, ID_EDIT_GOTO_LINE, "Go to &Line…");

        let view_menu = CreatePopupMenu_checked();
        let toolbars_menu = CreatePopupMenu_checked();
        append_str(toolbars_menu, ID_VIEW_STD_TOOLBAR, "&Standard Toolbar");
        append_str(toolbars_menu, ID_VIEW_FMT_TOOLBAR, "&Formatting Toolbar");
        append_popup(view_menu, toolbars_menu, "&Toolbars");
        append_str(view_menu, ID_VIEW_STATUS_BAR, "Status &Bar");
        append_str(view_menu, ID_VIEW_PAGE_SIDEBAR, "&Page Sidebar");
        append_sep(view_menu);
        append_str(view_menu, ID_VIEW_CONTINUOUS, "&Continuous");
        append_sep(view_menu);
        append_str(view_menu, ID_VIEW_TEXT_ONLY, "Te&xt Only");
        append_str(view_menu, ID_VIEW_IMAGE_ONLY, "&Image Only");
        append_str(view_menu, ID_VIEW_BOTH, "Bot&h");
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
        let _ = CheckMenuItem(view_menu, ID_VIEW_STATUS_BAR as u32, (MF_BYCOMMAND | MF_CHECKED).0);
        VIEW_MENU.with(|cell| *cell.borrow_mut() = Some(view_menu));

        let insert_menu = CreatePopupMenu_checked();
        append_str(insert_menu, ID_INSERT_PAGE_BREAK, "&Page Break");
        append_str(insert_menu, ID_INSERT_IMAGE, "&Image…");
        append_str(insert_menu, ID_INSERT_TABLE, "&Table…");
        append_sep(insert_menu);
        append_str(insert_menu, ID_INSERT_HYPERLINK, "&Hyperlink…\tCtrl+K");
        append_str(insert_menu, ID_INSERT_SYMBOL, "&Symbol…");
        append_str(insert_menu, ID_INSERT_EQUATION, "&Equation…");
        append_str(insert_menu, ID_INSERT_OBJECT, "Insert &Object…");
        append_sep(insert_menu);
        append_str(insert_menu, ID_INSERT_FOOTNOTE, "&Footnote");
        append_str(insert_menu, ID_INSERT_ENDNOTE, "E&ndnote");
        append_sep(insert_menu);
        append_str(insert_menu, ID_INSERT_HEADER_FOOTER, "Header &and Footer…");
        append_str(insert_menu, ID_INSERT_DATETIME, "&Date and Time…\tAlt+Shift+D");
        append_sep(insert_menu);
        append_str(insert_menu, ID_INSERT_TOC, "Table of &Contents…");
        append_sep(insert_menu);
        let bookmark_menu = CreatePopupMenu_checked();
        append_str(bookmark_menu, ID_INSERT_BOOKMARK_INSERT, "&Insert Bookmark…");
        append_str(bookmark_menu, ID_INSERT_BOOKMARK_NEXT, "&Next Bookmark");
        append_str(bookmark_menu, ID_INSERT_BOOKMARK_PREV, "&Previous Bookmark");
        append_str(bookmark_menu, ID_INSERT_BOOKMARK_MANAGE, "&Manage Bookmarks…");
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
        append_str(format_menu, ID_FORMAT_DESCRIBE_IMAGE, "Describe &Image with AI…");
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

        let tools_menu = CreatePopupMenu_checked();
        append_str(tools_menu, ID_TOOLS_SPELLING, "&Spelling…");
        append_str(tools_menu, ID_TOOLS_GRAMMAR, "&Grammar…");
        append_str(tools_menu, ID_TOOLS_DICTIONARY, "&Dictionary Lookup…\tCtrl+Shift+D");
        append_str(tools_menu, ID_TOOLS_THESAURUS, "&Thesaurus…");
        append_sep(tools_menu);
        append_str(tools_menu, ID_TOOLS_WORD_COUNT, "&Word Count…");
        append_sep(tools_menu);
        append_str(tools_menu, ID_TOOLS_AUTOCORRECT, "&Autocorrect…");
        append_str(tools_menu, ID_TOOLS_AI_ASSISTANT, "A&I Assistant…");
        append_sep(tools_menu);
        append_str(tools_menu, ID_TOOLS_SORT_LINES, "S&ort Lines…");
        append_str(tools_menu, ID_TOOLS_CLIPS_INSERT, "Insert &Clip");
        append_str(tools_menu, ID_TOOLS_CLIPS_MANAGE, "&Manage Clips…");
        append_sep(tools_menu);
        append_str(tools_menu, ID_TOOLS_SCANNER_DIAGNOSTICS, "Scanner &Diagnostics…");
        append_str(tools_menu, ID_TOOLS_PLUGIN_MANAGER, "&Plugin Manager…");
        append_sep(tools_menu);
        append_str(tools_menu, ID_TOOLS_KEYBOARD_MANAGER, "&Keyboard Manager…");
        append_str(tools_menu, ID_TOOLS_PREFERENCES, "&Preferences…");

        let speech_menu = CreatePopupMenu_checked();
        append_str(speech_menu, ID_SPEECH_READ_ALL, "&Read All\tCtrl+F2");
        append_str(speech_menu, ID_SPEECH_READ_FROM_CURSOR, "Read from &Cursor\tF2");
        append_str(speech_menu, ID_SPEECH_PAUSE_RESUME, "&Pause / Resume\tF3");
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
        append_sep(speech_menu);
        let sapi_menu = CreatePopupMenu_checked();
        append_str(sapi_menu, ID_SPEECH_SAPI_VOICE, "&Voice…");
        append_str(sapi_menu, ID_SPEECH_SAPI_RATE, "&Rate…");
        append_str(sapi_menu, ID_SPEECH_SAPI_VOLUME, "V&olume…");
        append_str(sapi_menu, ID_SPEECH_SAPI_PITCH, "&Pitch…");
        append_str(sapi_menu, ID_SPEECH_SAPI_SILENCE, "&Silence…");
        append_str(sapi_menu, ID_SPEECH_SAPI_EMPHASIS, "&Emphasis…");
        append_str(sapi_menu, ID_SPEECH_SAPI_SPELL, "Spell &Out…");
        append_sep(sapi_menu);
        append_str(sapi_menu, ID_SPEECH_SAPI_RATE_ABS, "Rate (&Absolute)…");
        append_str(sapi_menu, ID_SPEECH_SAPI_PITCH_ABS, "Pitch (Absolu&te)…");
        append_str(sapi_menu, ID_SPEECH_SAPI_VOLUME_REL, "Vo&lume (Relative)…");
        append_sep(sapi_menu);
        append_str(sapi_menu, ID_SPEECH_FIND_NEXT_QUOTED, "Find &Next Quoted Text\tAlt+Q");
        append_str(sapi_menu, ID_SPEECH_FIND_PREV_QUOTED, "Find Pre&vious Quoted Text\tAlt+Shift+Q");
        append_popup(speech_menu, sapi_menu, "S&API Tags");
        append_sep(speech_menu);
        append_str(speech_menu, ID_SPEECH_SAVE_AS_AUDIO, "Save as A&udio…");
        append_str(speech_menu, ID_SPEECH_BATCH_AUDIO, "&Batch Convert to Audio…");
        append_sep(speech_menu);
        append_str(speech_menu, ID_SPEECH_SETTINGS, "Speech Se&ttings…");

        let help_menu = CreatePopupMenu_checked();
        append_str(help_menu, ID_HELP_USER_MANUAL, "&User Manual\tF1");
        append_str(help_menu, ID_HELP_QUICK_START, "&Quick Start Guide");
        append_str(help_menu, ID_HELP_KEYBOARD_SHORTCUTS, "&Keyboard Shortcuts…");
        append_sep(help_menu);
        append_str(help_menu, ID_HELP_RELEASE_NOTES, "&Release Notes…");
        append_str(help_menu, ID_HELP_CHECK_UPDATES, "&Check for updates…");
        append_sep(help_menu);
        append_str(help_menu, ID_HELP_ABOUT, "&About ScanMaster…");

        let pages_menu = CreatePopupMenu_checked();
        append_str(pages_menu, ID_PAGES_NEXT, "&Next Page\tCtrl+PgDn");
        append_str(pages_menu, ID_PAGES_PREV, "&Previous Page\tCtrl+PgUp");
        append_str(pages_menu, ID_PAGES_FIRST, "&First Page\tAlt+PgUp");
        append_str(pages_menu, ID_PAGES_LAST, "&Last Page\tAlt+PgDn");
        append_str(pages_menu, ID_EDIT_GOTO_PAGE, "&Go to Page…\tCtrl+G");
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
        append_sep(scan_menu);
        append_str(scan_menu, ID_SCAN_BEFORE, "Scan &Before Current Page");
        append_str(scan_menu, ID_SCAN_AFTER, "Scan &After Current Page");
        append_str(scan_menu, ID_SCAN_AT_BEGIN, "Scan at Be&ginning");
        append_str(scan_menu, ID_SCAN_AT_END, "Scan at &End");
        append_sep(scan_menu);
        append_str(scan_menu, ID_SCAN_CAMERA, "Capture from &Camera…\tCtrl+Shift+C");
        append_str(scan_menu, ID_SCAN_OCR_LANGUAGE_MANAGER, "Manage OCR &Languages…");

        let review_menu = CreatePopupMenu_checked();
        append_str(review_menu, ID_REVIEW_INSERT_COMMENT, "&Insert Comment…\tCtrl+Alt+M");
        append_str(review_menu, ID_REVIEW_NEXT_COMMENT, "&Next Comment");
        append_str(review_menu, ID_REVIEW_PREV_COMMENT, "&Previous Comment");
        append_sep(review_menu);
        append_str(review_menu, ID_REVIEW_MANAGE_COMMENTS, "&Manage Comments…");
        append_sep(review_menu);
        append_str(review_menu, ID_REVIEW_CHECK_HEADING_STRUCTURE, "Check &Heading Structure…");

        let menu_bar = CreateMenu().expect("CreateMenu failed");
        append_popup(menu_bar, file_menu, "&File");
        append_popup(menu_bar, edit_menu, "&Edit");
        append_popup(menu_bar, view_menu, "&View");
        append_popup(menu_bar, pages_menu, "&Pages");
        append_popup(menu_bar, insert_menu, "&Insert");
        append_popup(menu_bar, format_menu, "F&ormat");
        append_popup(menu_bar, tools_menu, "&Tools");
        append_popup(menu_bar, speech_menu, "Spee&ch");
        append_popup(menu_bar, scan_menu, "Sc&an");
        append_popup(menu_bar, review_menu, "&Review");
        append_popup(menu_bar, help_menu, "&Help");
        menu_bar
    }
}

#[allow(non_snake_case)]
unsafe fn CreatePopupMenu_checked() -> windows::Win32::UI::WindowsAndMessaging::HMENU {
    unsafe { windows::Win32::UI::WindowsAndMessaging::CreatePopupMenu().expect("CreatePopupMenu failed") }
}

/// Standard-shortcut accelerator table for the Edit/File menu items that
/// carry an `InputGestureText` in the C# XAML - so Ctrl+Z/Y/X/C/V/A/N/O/W/S/P
/// work app-wide via keyboard, not just via menu clicks, matching Phase 1's
/// "keyboard-only operability parity" goal. `main`'s message pump must call
/// `TranslateAcceleratorW` with this table before `TranslateMessage`/
/// `DispatchMessageW` for these to actually fire (see `message_pump_loop`).
fn build_accelerators() -> windows::Win32::UI::WindowsAndMessaging::HACCEL {
    use windows::Win32::UI::Input::KeyboardAndMouse::{VK_DOWN, VK_F6, VK_NEXT, VK_PRIOR, VK_UP};
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateAcceleratorTableW, ACCEL, FALT, FCONTROL, FSHIFT, FVIRTKEY,
    };
    use windows::Win32::UI::WindowsAndMessaging::ACCEL_VIRT_FLAGS;
    let plain = ACCEL_VIRT_FLAGS(FVIRTKEY.0);
    let shift = ACCEL_VIRT_FLAGS(FVIRTKEY.0 | FSHIFT.0);
    let ctrl = ACCEL_VIRT_FLAGS(FVIRTKEY.0 | FCONTROL.0);
    let ctrl_shift = ACCEL_VIRT_FLAGS(FVIRTKEY.0 | FCONTROL.0 | FSHIFT.0);
    let alt = ACCEL_VIRT_FLAGS(FVIRTKEY.0 | FALT.0);
    let alt_shift = ACCEL_VIRT_FLAGS(FVIRTKEY.0 | FALT.0 | FSHIFT.0);
    let ctrl_alt = ACCEL_VIRT_FLAGS(FVIRTKEY.0 | FCONTROL.0 | FALT.0);
    let mut accels = vec![
        // Pane cycling - no menu entry, keyboard-only (matches the C# app's
        // MainWindow.xaml.cs CyclePane). TranslateAcceleratorW fires
        // regardless of which child window (native control or WebView2)
        // actually owns real keyboard focus, as long as the WM_KEYDOWN
        // message reaches this thread's own queue - see `cycle_pane`'s doc
        // comment for the one case (WebView2 swallowing F6 internally as its
        // own browser-chrome accelerator) this table alone can't cover, and
        // editor_bridge.rs's `AcceleratorKeyPressed` handler for the fallback.
        ACCEL { fVirt: plain, key: VK_F6.0, cmd: ID_VIEW_CYCLE_PANE_NEXT as u16 },
        ACCEL { fVirt: shift, key: VK_F6.0, cmd: ID_VIEW_CYCLE_PANE_PREV as u16 },
        ACCEL { fVirt: ctrl, key: b'Z' as u16, cmd: ID_EDIT_UNDO as u16 },
        ACCEL { fVirt: ctrl, key: b'Y' as u16, cmd: ID_EDIT_REDO as u16 },
        ACCEL { fVirt: ctrl, key: b'X' as u16, cmd: ID_EDIT_CUT as u16 },
        ACCEL { fVirt: ctrl, key: b'C' as u16, cmd: ID_EDIT_COPY as u16 },
        ACCEL { fVirt: ctrl, key: b'V' as u16, cmd: ID_EDIT_PASTE as u16 },
        ACCEL { fVirt: ctrl_shift, key: b'V' as u16, cmd: ID_EDIT_PASTE_PLAIN as u16 },
        ACCEL { fVirt: ctrl, key: b'A' as u16, cmd: ID_EDIT_SELECT_ALL as u16 },
        ACCEL { fVirt: ctrl, key: b'F' as u16, cmd: ID_EDIT_FIND as u16 },
        ACCEL { fVirt: ctrl, key: b'H' as u16, cmd: ID_EDIT_REPLACE as u16 },
        ACCEL { fVirt: ctrl, key: b'G' as u16, cmd: ID_EDIT_GOTO_PAGE as u16 },
        ACCEL { fVirt: ctrl, key: b'N' as u16, cmd: ID_FILE_NEW as u16 },
        ACCEL { fVirt: ctrl, key: b'O' as u16, cmd: ID_FILE_OPEN as u16 },
        ACCEL { fVirt: ctrl, key: b'W' as u16, cmd: ID_FILE_CLOSE_TAB as u16 },
        ACCEL { fVirt: ctrl, key: b'S' as u16, cmd: ID_FILE_SAVE as u16 },
        ACCEL { fVirt: ctrl, key: b'P' as u16, cmd: ID_FILE_PRINT as u16 },
        // Pages menu.
        ACCEL { fVirt: ctrl, key: VK_NEXT.0, cmd: ID_PAGES_NEXT as u16 },
        ACCEL { fVirt: ctrl, key: VK_PRIOR.0, cmd: ID_PAGES_PREV as u16 },
        ACCEL { fVirt: alt, key: VK_PRIOR.0, cmd: ID_PAGES_FIRST as u16 },
        ACCEL { fVirt: alt, key: VK_NEXT.0, cmd: ID_PAGES_LAST as u16 },
        ACCEL { fVirt: ctrl, key: b'M' as u16, cmd: ID_PAGES_SET_MARKER as u16 },
        ACCEL { fVirt: ctrl_shift, key: VK_UP.0, cmd: ID_PAGES_MOVE_UP as u16 },
        ACCEL { fVirt: ctrl_shift, key: VK_DOWN.0, cmd: ID_PAGES_MOVE_DOWN as u16 },
        // Scan menu.
        ACCEL { fVirt: ctrl_shift, key: b'Q' as u16, cmd: ID_SCAN_DOCUMENT as u16 },
        ACCEL { fVirt: ctrl_shift, key: b'C' as u16, cmd: ID_SCAN_CAMERA as u16 },
        // Review menu.
        ACCEL { fVirt: ctrl_alt, key: b'M' as u16, cmd: ID_REVIEW_INSERT_COMMENT as u16 },
    ];
    for (i, id) in [
        ID_PAGES_HEADING1_NEXT, ID_PAGES_HEADING2_NEXT, ID_PAGES_HEADING3_NEXT,
        ID_PAGES_HEADING4_NEXT, ID_PAGES_HEADING5_NEXT, ID_PAGES_HEADING6_NEXT,
    ]
    .into_iter()
    .enumerate()
    {
        accels.push(ACCEL { fVirt: alt, key: b'1' as u16 + i as u16, cmd: id as u16 });
    }
    for (i, id) in [
        ID_PAGES_HEADING1_PREV, ID_PAGES_HEADING2_PREV, ID_PAGES_HEADING3_PREV,
        ID_PAGES_HEADING4_PREV, ID_PAGES_HEADING5_PREV, ID_PAGES_HEADING6_PREV,
    ]
    .into_iter()
    .enumerate()
    {
        accels.push(ACCEL { fVirt: alt_shift, key: b'1' as u16 + i as u16, cmd: id as u16 });
    }
    unsafe { CreateAcceleratorTableW(&accels).expect("CreateAcceleratorTableW failed") }
}

/// Folder containing the existing, unmodified ProseMirror web assets that the
/// C# ScanMasterProseMirrorEditor control already serves. Resolved relative to
/// this crate's manifest dir at compile time -- this is a Phase 0 spike, not a
/// packaged app, so there is no install-time asset staging yet (that is a
/// Phase 1+ concern, mirroring how the C# app resolves it under
/// AppContext.BaseDirectory).
fn prose_mirror_web_root() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("ScanMaster.App")
        .join("Editor")
        .join("ProseMirror")
        .join("web")
}

/// Async replacement for the old blocking `init_webview`: builds the
/// WebView2 controller/webview via `editor_bridge::create_webview` (real
/// `.await`, no nested message pump), wires `WebMessageReceived` so
/// `editor-api.js`'s `{kind:"ready"}` postMessage triggers a real
/// `EditorBridge::is_mounted().await` call (via `spawn_local` - see
/// `editor_bridge.rs`'s module doc comment for why this must be
/// `spawn_local`, not `tokio::spawn`), then runs the app's Win32 message
/// pump for the rest of the process lifetime, integrated with the tokio/
/// `LocalSet` executor so both the message pump and any pending async
/// editor-bridge calls make progress on this one thread.
async fn run_app(
    hwnd: HWND,
    haccel: windows::Win32::UI::WindowsAndMessaging::HACCEL,
) -> windows::core::Result<()> {
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
    }

    // Real bug, found via an actual launch (not just a clean build): the
    // message pump MUST already be running before awaiting ANY WebView2
    // completion, including environment/controller creation - those
    // completions are delivered as a side effect of this thread's message
    // queue being pumped, not via any I/O the tokio reactor could observe on
    // its own. Awaiting `create_webview` before spawning the pump loop
    // deadlocked (surfaced as a 15s editor-bridge-call timeout on first real
    // run) because nothing was pumping messages yet to ever deliver the
    // completion callback. Fixed by spawning the pump loop first and letting
    // it run concurrently, via `spawn_local` (same !Send/STA reasoning as
    // the `is_mounted()` spawn below - see editor_bridge.rs).
    let pump_task = tokio::task::spawn_local(message_pump_loop(hwnd, haccel));

    let web_root = prose_mirror_web_root();
    let (controller, webview) = editor_bridge::create_webview(hwnd, &web_root, VIRTUAL_HOST).await?;

    let bridge = editor_bridge::EditorBridge::new(webview.clone());
    BRIDGE.with(|cell| *cell.borrow_mut() = Some(bridge.clone()));
    let mut _token = Default::default();
    unsafe {
        webview.add_WebMessageReceived(
            &WebMessageReceivedEventHandler::create(Box::new(move |_sender, args| {
                if let Some(args) = args {
                    let mut message = windows::core::PWSTR::null();
                    if args.WebMessageAsJson(&mut message).is_ok() {
                        let json = webview2_com::take_pwstr(message);
                        println!("[scanmaster-app] WebMessageReceived: {json}");
                        if let Ok(value) = serde_json::from_str::<serde_json::Value>(&json) {
                            if value.get("kind").and_then(|k| k.as_str()) == Some("ready") {
                                // Real async round-trip, host->JS leg: editor-api.js has
                                // signalled readiness, so `.await` a genuine `EditorBridge`
                                // call. `spawn_local` (not `tokio::spawn`) because this
                                // future captures a !Send COM interface (via `bridge`) and
                                // must stay on this STA thread - see editor_bridge.rs.
                                // `spawn_local` requires an active LocalSet context, which
                                // `main`'s `local.block_on(...)` provides for the whole
                                // lifetime of `run_app`, including synchronous callbacks
                                // like this one that fire during `DispatchMessageW`.
                                let bridge = bridge.clone();
                                println!("[scanmaster-app] spawning bridge harness...");
                                tokio::task::spawn_local(run_bridge_harness(bridge));
                            }
                        }
                    }
                }
                Ok(())
            })),
            &mut _token,
        )?;

        webview.Navigate(&windows::core::HSTRING::from(START_PAGE))?;
    }

    WEBVIEW.with(|cell| *cell.borrow_mut() = Some((controller, webview)));
    reflow_layout(hwnd);
    // Belt-and-braces: see move_focus_into_webview's doc comment. The window
    // may already have OS focus (it was created and shown before this async
    // setup finished) with no further WM_SETFOCUS ever going to arrive.
    move_focus_into_webview();

    // Run until the pump loop sees WM_QUIT (window closed) - that's the
    // real "app lifetime" signal, not `create_webview` returning.
    pump_task.await.expect("message pump task panicked")
}

/// Win32 message pump, integrated with the tokio/LocalSet executor:
/// PeekMessageW (non-blocking) instead of GetMessageW (blocking), so this
/// async fn yields back to the executor between messages and lets any other
/// locally-spawned task (WebView2 completion awaits, the `is_mounted()`
/// call) make progress. The short sleep when idle avoids busy-spinning the
/// CPU when there's nothing to pump and nothing pending - a known,
/// deliberate simplification for this spike; a production app would use
/// `MsgWaitForMultipleObjects` for a zero-busy-wait wakeup instead. Spawned
/// as its own task by `run_app` so it starts running BEFORE anything awaits
/// a WebView2 completion (see that function's comment for why order here is
/// load-bearing, not stylistic).
async fn message_pump_loop(
    hwnd: HWND,
    haccel: windows::Win32::UI::WindowsAndMessaging::HACCEL,
) -> windows::core::Result<()> {
    use windows::Win32::UI::WindowsAndMessaging::TranslateAcceleratorW;
    let mut msg = MSG::default();
    loop {
        let has_message = unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() };
        if has_message {
            if msg.message == WM_QUIT {
                break;
            }
            unsafe {
                // Give the Find & Replace dialog (a hand-built window, not a
                // real DialogBox template) real Tab/Shift+Tab control
                // cycling and Enter-invokes-default-button behavior for
                // free, the same as any genuine Win32 dialog box -
                // `IsDialogMessageW` is safe to call unconditionally here
                // even when the dialog doesn't currently have focus (it
                // checks that internally via `GetFocus`), and only consumes
                // dialog-navigation keys, never ordinary typing.
                let handled_by_dialog = FIND_DIALOG
                    .with(|cell| *cell.borrow())
                    .is_some_and(|find_hwnd| IsDialogMessageW(find_hwnd, &msg).as_bool());
                if !handled_by_dialog {
                    // TranslateAcceleratorW consumes the message (dispatching
                    // it as WM_COMMAND itself) and returns nonzero when it
                    // does - in that case the message must NOT also go
                    // through TranslateMessage/DispatchMessageW, or the
                    // accelerator's effect would fire twice.
                    if TranslateAcceleratorW(hwnd, haccel, &msg) == 0 {
                        let _ = TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                }
            }
        } else {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    }
    Ok(())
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
fn new_blank_document() -> scanmaster_core::Document {
    scanmaster_core::Document {
        pages: vec![scanmaster_core::Page {
            blocks: vec![scanmaster_core::Block::default()],
            ..Default::default()
        }],
        ..Default::default()
    }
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
fn show_smdx_file_dialog(hwnd: HWND, save: bool, initial: Option<&std::path::Path>) -> Option<std::path::PathBuf> {
    use windows::Win32::UI::Controls::Dialogs::{
        GetOpenFileNameW, GetSaveFileNameW, OFN_EXPLORER, OFN_FILEMUSTEXIST, OFN_OVERWRITEPROMPT,
        OFN_PATHMUSTEXIST, OPENFILENAMEW,
    };

    let filter = to_wide(
        "ScanMaster Documents (*.smdx)\0*.smdx\0Text Files (*.txt)\0*.txt\0Rich Text Format (*.rtf)\0*.rtf\0HTML Files (*.html;*.htm)\0*.html;*.htm\0Markdown Files (*.md;*.markdown)\0*.md;*.markdown\0Word Documents (*.docx)\0*.docx\0EPUB Files (*.epub)\0*.epub\0CHM Help Files (*.chm)\0*.chm\0OpenDocument Text (*.odt)\0*.odt\0Legacy Word Documents (*.doc)\0*.doc\0PDF Files (*.pdf)\0*.pdf\0All Files (*.*)\0*.*\0\0",
    );
    let def_ext = to_wide("smdx");

    let mut file_buf = [0u16; 260];
    if let Some(path) = initial {
        let wide = to_wide(&path.to_string_lossy());
        let len = wide.len().min(file_buf.len() - 1);
        file_buf[..len].copy_from_slice(&wide[..len]);
    }

    let mut ofn = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: hwnd,
        lpstrFilter: PCWSTR(filter.as_ptr()),
        lpstrFile: windows::core::PWSTR(file_buf.as_mut_ptr()),
        nMaxFile: file_buf.len() as u32,
        lpstrDefExt: PCWSTR(def_ext.as_ptr()),
        Flags: if save {
            OFN_OVERWRITEPROMPT | OFN_EXPLORER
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
    Some(std::path::PathBuf::from(String::from_utf16_lossy(&file_buf[..len])))
}

fn do_file_new() {
    let doc = new_blank_document();
    let bridge = BRIDGE.with(|cell| cell.borrow().clone());
    let Some(bridge) = bridge else {
        println!("[scanmaster-app] File > New ignored - editor bridge not ready yet");
        return;
    };
    CURRENT_DOCUMENT.with(|cell| *cell.borrow_mut() = Some(doc.clone()));
    CURRENT_FILE_PATH.with(|cell| *cell.borrow_mut() = None);
    tokio::task::spawn_local(async move {
        log_result("File > New (blank document)", &bridge.load_document(&doc).await);
    });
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
    /// Import-only, matching `ImportDispatcher.cs`'s own `".doc" =>
    /// new PandocImporter("doc")` case - there is no `.doc` case in
    /// `ExportDispatcher.cs` at all.
    Doc,
    Pdf,
}

fn file_format_for(path: &std::path::Path) -> FileFormat {
    match path.extension().and_then(|ext| ext.to_str()) {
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
        _ => FileFormat::Smdx,
    }
}

/// State the `EDITSTREAM` callback below reads/mutates through the raw
/// `dwCookie` pointer - the classic pattern this exact Win32 streaming API
/// requires (it has no closure-capture mechanism of its own).
struct RtfStreamInState<'a> {
    data: &'a [u8],
    pos: usize,
}

/// Called repeatedly by `EM_STREAMIN` to pull the next chunk of RTF bytes -
/// `pb_buff`/`cb` name the destination buffer and its size; writing `0` to
/// `*pcb` (or returning non-zero) tells RichEdit the stream is done.
unsafe extern "system" fn rtf_stream_in_callback(
    dw_cookie: usize,
    pb_buff: *mut u8,
    cb: i32,
    pcb: *mut i32,
) -> u32 {
    unsafe {
        let state = &mut *(dw_cookie as *mut RtfStreamInState);
        let remaining = state.data.len() - state.pos;
        let to_copy = remaining.min(cb.max(0) as usize);
        if to_copy > 0 {
            std::ptr::copy_nonoverlapping(state.data[state.pos..].as_ptr(), pb_buff, to_copy);
            state.pos += to_copy;
        }
        *pcb = to_copy as i32;
        0
    }
}

/// Real port of `RtfImporter.cs`'s own actual scope, not an idealized one:
/// the C# importer streams RTF into an off-screen `RICHEDIT50W` control
/// (`EM_STREAMIN`) and reads back PLAIN TEXT ONLY - full character-formatting
/// extraction via `EM_GETCHARFORMAT` is real work the C# class's own comment
/// explicitly defers ("complex; plain-text fallback is sufficient"). This
/// mirrors that exactly: real Windows RTF parsing (battle-tested, not a
/// hand-rolled tokenizer), but only the resulting plain text feeds the DOM -
/// one paragraph block per non-empty line, a single page, matching the C#
/// version's own shape (no `LinesPerPage` pagination, unlike
/// `scanmaster_core::text::import_text` - a real, deliberate difference from
/// that module, not an oversight).
///
/// **A real bug found and fixed here, not carried over from the C# original:**
/// the off-screen control needs `ES_MULTILINE` - without it, RichEdit
/// silently behaves as single-line and truncates at the FIRST paragraph
/// break, no matter how the text is read back. Confirmed via real testing
/// with a minimal 3-paragraph RTF file: `EM_STREAMIN` itself reported full,
/// error-free consumption of every byte (proving the RTF and the streaming
/// I/O were both fine), yet only the first paragraph's text was ever
/// retrievable - a large-fixed-buffer `WM_GETTEXT` confirmed the CONTROL
/// itself only had that much stored, not a read-back bug. The C# importer
/// this is ported from has this exact same gap (its own `CreateWindowEx`
/// call also omits `ES_MULTILINE`) - not reproduced here, a real fix over
/// the C# original.
///
/// **A second, narrower gap found via the same real testing, left unfixed
/// and flagged rather than silently hidden:** any content AFTER a table in
/// the source RTF is lost - confirmed in isolation with a minimal
/// `"Before Table" + real \trowd/\cellx/\intbl/\row table + "After Table"`
/// RTF file, where "After Table" never appears in the extracted text at
/// all, while an equivalent test with a `\page` break (no table) round-trips
/// every character correctly. This points at `msftedit.dll`'s own RTF
/// table-parsing behavior in an off-screen, never-shown/never-sized-for-real
/// control, not at this function's streaming/read-back code (already
/// isolated and fixed above) - a real, narrow limitation of the
/// already-deliberately-scoped-down "plain text fallback" approach, not
/// something to chase further within that scope.
fn import_rtf_via_richedit(rtf_bytes: &[u8], title: &str) -> scanmaster_core::Document {
    use windows::Win32::UI::Controls::RichEdit::{EDITSTREAM, EM_STREAMIN, SF_RTF};
    use windows::Win32::UI::WindowsAndMessaging::{ES_MULTILINE, WM_GETTEXT, WS_POPUP};

    let empty_doc = || scanmaster_core::Document {
        metadata: scanmaster_core::DocumentMetadata { title: title.to_string(), ..Default::default() },
        ..Default::default()
    };

    unsafe {
        let lib_name = to_wide("msftedit.dll");
        if windows::Win32::System::LibraryLoader::LoadLibraryW(PCWSTR(lib_name.as_ptr())).is_err() {
            println!("[scanmaster-app] RTF import: failed to load msftedit.dll");
            return empty_doc();
        }

        let class_name = to_wide("RICHEDIT50W");
        // ES_MULTILINE is REQUIRED - without it the control silently
        // behaves as single-line and truncates at the first paragraph
        // break, found via real testing (a minimal 3-paragraph RTF only
        // ever returned the first paragraph's text no matter how the
        // read-back was done - EM_STREAMIN itself reported full, error-free
        // consumption of every byte, proving the truncation was RichEdit's
        // own single-line behavior, not a stream/read bug). The C# RTF
        // importer this is ported from has this exact same gap (its own
        // `CreateWindowEx` call also omits `ES_MULTILINE`) - not carried
        // forward here, a real fix over the C# original, not just a port.
        let style = WS_POPUP | windows::Win32::UI::WindowsAndMessaging::WINDOW_STYLE(ES_MULTILINE as u32);
        let hwnd = match CreateWindowExW(
            Default::default(),
            PCWSTR(class_name.as_ptr()),
            PCWSTR::null(),
            style,
            0,
            0,
            800,
            600,
            None,
            None,
            None,
            None,
        ) {
            Ok(hwnd) => hwnd,
            Err(e) => {
                println!("[scanmaster-app] RTF import: failed to create an off-screen RICHEDIT50W control: {e:?}");
                return empty_doc();
            }
        };

        let mut state = RtfStreamInState { data: rtf_bytes, pos: 0 };
        let mut stream = EDITSTREAM {
            dwCookie: &mut state as *mut RtfStreamInState as usize,
            dwError: 0,
            pfnCallback: Some(rtf_stream_in_callback),
        };
        SendMessageW(
            hwnd,
            EM_STREAMIN,
            Some(WPARAM(SF_RTF as usize)),
            Some(LPARAM(&mut stream as *mut EDITSTREAM as isize)),
        );

        // A generously-sized fixed buffer, trusting `WM_GETTEXT`'s own
        // return value (the real copied character count) as authoritative -
        // NOT `WM_GETTEXTLENGTH` first. Found via real testing: on this
        // control, `WM_GETTEXTLENGTH` can over-report versus what
        // `WM_GETTEXT` actually copies back (e.g. 47 vs. 37 real characters
        // on one real test document), which would otherwise leave stray
        // trailing NUL characters baked into the last extracted line.
        let mut buf = vec![0u16; 65536];
        let copied = SendMessageW(
            hwnd,
            WM_GETTEXT,
            Some(WPARAM(buf.len())),
            Some(LPARAM(buf.as_mut_ptr() as isize)),
        )
        .0;
        let doc = if copied <= 0 {
            empty_doc()
        } else {
            let full_text = String::from_utf16_lossy(&buf[..copied as usize]);
            let blocks: Vec<scanmaster_core::Block> = full_text
                .split(['\r', '\n'])
                .filter(|line| !line.is_empty())
                .map(|line| scanmaster_core::Block {
                    block_kind: scanmaster_core::BlockType::Paragraph,
                    style: "Normal".to_string(),
                    runs: vec![scanmaster_core::Run { text: line.to_string(), ..Default::default() }],
                    ..Default::default()
                })
                .collect();
            scanmaster_core::Document {
                metadata: scanmaster_core::DocumentMetadata { title: title.to_string(), ..Default::default() },
                pages: vec![scanmaster_core::Page { number: 1, blocks, ..Default::default() }],
                ..Default::default()
            }
        };

        let _ = DestroyWindow(hwnd);
        doc
    }
}

fn do_file_open(hwnd: HWND) {
    let initial = CURRENT_FILE_PATH.with(|cell| cell.borrow().clone());
    let Some(path) = show_smdx_file_dialog(hwnd, false, initial.as_deref()) else {
        println!("[scanmaster-app] File > Open cancelled");
        return;
    };
    let bridge = BRIDGE.with(|cell| cell.borrow().clone());
    let Some(bridge) = bridge else {
        println!("[scanmaster-app] File > Open ignored - editor bridge not ready yet");
        return;
    };

    // Blocking file I/O on this single OS thread, deliberately - acceptable
    // for a spike's small files; a real app would move this off the UI
    // thread (tokio::fs or a background thread) so a large file doesn't
    // stall the message pump/WebView2 completions for the read's duration.
    let title = path.file_stem().and_then(|s| s.to_str()).unwrap_or("Untitled").to_string();
    let doc = match file_format_for(&path) {
        FileFormat::PlainText => {
            let text = match std::fs::read_to_string(&path) {
                Ok(text) => text,
                Err(e) => {
                    println!("[scanmaster-app] File > Open failed to read {}: {e}", path.display());
                    return;
                }
            };
            scanmaster_core::text::import_text(&text, &title)
        }
        FileFormat::Rtf => {
            let bytes = match std::fs::read(&path) {
                Ok(bytes) => bytes,
                Err(e) => {
                    println!("[scanmaster-app] File > Open failed to read {}: {e}", path.display());
                    return;
                }
            };
            import_rtf_via_richedit(&bytes, &title)
        }
        FileFormat::Html => {
            let html = match std::fs::read_to_string(&path) {
                Ok(html) => html,
                Err(e) => {
                    println!("[scanmaster-app] File > Open failed to read {}: {e}", path.display());
                    return;
                }
            };
            scanmaster_core::html::import_html(&html, &title)
        }
        FileFormat::Markdown => {
            let md = match std::fs::read_to_string(&path) {
                Ok(md) => md,
                Err(e) => {
                    println!("[scanmaster-app] File > Open failed to read {}: {e}", path.display());
                    return;
                }
            };
            scanmaster_core::markdown::import_markdown(&md, &title)
        }
        FileFormat::Docx => {
            let bytes = match std::fs::read(&path) {
                Ok(bytes) => bytes,
                Err(e) => {
                    println!("[scanmaster-app] File > Open failed to read {}: {e}", path.display());
                    return;
                }
            };
            match scanmaster_core::docx::read_docx(&bytes, &title) {
                Ok(doc) => doc,
                Err(e) => {
                    println!("[scanmaster-app] File > Open failed to parse {}: {e}", path.display());
                    return;
                }
            }
        }
        FileFormat::Epub => {
            let bytes = match std::fs::read(&path) {
                Ok(bytes) => bytes,
                Err(e) => {
                    println!("[scanmaster-app] File > Open failed to read {}: {e}", path.display());
                    return;
                }
            };
            match scanmaster_core::epub::read_epub(&bytes, &title) {
                Ok(doc) => doc,
                Err(e) => {
                    println!("[scanmaster-app] File > Open failed to parse {}: {e}", path.display());
                    return;
                }
            }
        }
        FileFormat::Chm => match chm::import_chm(&path, &title) {
            Ok(doc) => doc,
            Err(e) => {
                println!("[scanmaster-app] File > Open failed to parse {}: {e}", path.display());
                return;
            }
        },
        FileFormat::Odt | FileFormat::Doc => match pandoc::import_via_pandoc(&path, &title) {
            Ok(doc) => doc,
            Err(e) => {
                println!("[scanmaster-app] File > Open failed to parse {}: {e}", path.display());
                return;
            }
        },
        FileFormat::Pdf => {
            let bytes = match std::fs::read(&path) {
                Ok(bytes) => bytes,
                Err(e) => {
                    println!("[scanmaster-app] File > Open failed to read {}: {e}", path.display());
                    return;
                }
            };
            match scanmaster_core::pdf::import_pdf(&bytes, &title) {
                Ok(doc) => doc,
                Err(e) => {
                    println!("[scanmaster-app] File > Open failed to parse {}: {e}", path.display());
                    return;
                }
            }
        }
        FileFormat::Smdx => {
            let bytes = match std::fs::read(&path) {
                Ok(bytes) => bytes,
                Err(e) => {
                    println!("[scanmaster-app] File > Open failed to read {}: {e}", path.display());
                    return;
                }
            };
            match scanmaster_core::smdx::read_smdx(&bytes) {
                Ok(doc) => doc,
                Err(e) => {
                    println!("[scanmaster-app] File > Open failed to parse {}: {e}", path.display());
                    return;
                }
            }
        }
    };

    CURRENT_DOCUMENT.with(|cell| *cell.borrow_mut() = Some(doc.clone()));
    CURRENT_FILE_PATH.with(|cell| *cell.borrow_mut() = Some(path.clone()));
    tokio::task::spawn_local(async move {
        log_result(&format!("File > Open ({})", path.display()), &bridge.load_document(&doc).await);
    });
}

fn do_file_save(hwnd: HWND) {
    let existing = CURRENT_FILE_PATH.with(|cell| cell.borrow().clone());
    match existing {
        Some(path) => save_document_to(path),
        None => do_file_save_as(hwnd),
    }
}

fn do_file_save_as(hwnd: HWND) {
    let initial = CURRENT_FILE_PATH.with(|cell| cell.borrow().clone());
    let Some(path) = show_smdx_file_dialog(hwnd, true, initial.as_deref()) else {
        println!("[scanmaster-app] File > Save As cancelled");
        return;
    };
    save_document_to(path);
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
fn save_document_to(path: std::path::PathBuf) {
    let bridge = BRIDGE.with(|cell| cell.borrow().clone());
    let Some(bridge) = bridge else {
        println!("[scanmaster-app] File > Save ignored - editor bridge not ready yet");
        return;
    };
    let metadata_source = CURRENT_DOCUMENT.with(|cell| cell.borrow().clone()).unwrap_or_default();
    let format = file_format_for(&path);
    tokio::task::spawn_local(async move {
        let doc = match bridge.extract_document(&metadata_source).await {
            Ok(doc) => doc,
            Err(e) => {
                println!("[scanmaster-app] File > Save failed to extract live document: {e:?}");
                return;
            }
        };
        let bytes: Vec<u8> = match format {
            FileFormat::PlainText => scanmaster_core::text::export_text(&doc).into_bytes(),
            FileFormat::Rtf => scanmaster_core::rtf::export_rtf(&doc).into_bytes(),
            FileFormat::Html => scanmaster_core::html::export_html(&doc).into_bytes(),
            FileFormat::Markdown => scanmaster_core::markdown::export_markdown(&doc).into_bytes(),
            FileFormat::Docx => match scanmaster_core::docx::write_docx(&doc) {
                Ok(bytes) => bytes,
                Err(e) => {
                    println!("[scanmaster-app] File > Save failed to encode .docx: {e}");
                    return;
                }
            },
            FileFormat::Epub => match scanmaster_core::epub::write_epub(&doc) {
                Ok(bytes) => bytes,
                Err(e) => {
                    println!("[scanmaster-app] File > Save failed to encode .epub: {e}");
                    return;
                }
            },
            // CHM is import-only, matching `ChmImporter.cs`'s own scope -
            // there is no `ChmExporter.cs` in the C# original either (CHM
            // compilation needs the HTML Help Workshop compiler, not
            // something this app has ever written).
            FileFormat::Chm => {
                println!("[scanmaster-app] File > Save failed: .chm export is not supported (import-only format)");
                return;
            }
            FileFormat::Odt => match pandoc::export_odt_via_pandoc(&doc) {
                Ok(bytes) => bytes,
                Err(e) => {
                    println!("[scanmaster-app] File > Save failed to encode .odt: {e}");
                    return;
                }
            },
            // `.doc` is import-only, matching `ExportDispatcher.cs` having
            // no `.doc` case at all (only `.odt` routes through
            // `OdtExporter`).
            FileFormat::Doc => {
                println!("[scanmaster-app] File > Save failed: .doc export is not supported (import-only format)");
                return;
            }
            FileFormat::Pdf => match scanmaster_core::pdf::export_pdf(&doc) {
                Ok(bytes) => bytes,
                Err(e) => {
                    println!("[scanmaster-app] File > Save failed to encode .pdf: {e}");
                    return;
                }
            },
            FileFormat::Smdx => match scanmaster_core::smdx::write_smdx(&doc) {
                Ok(bytes) => bytes,
                Err(e) => {
                    println!("[scanmaster-app] File > Save failed to encode .smdx: {e}");
                    return;
                }
            }
        };
        let byte_count = bytes.len();
        match std::fs::write(&path, &bytes) {
            Ok(()) => {
                println!("[scanmaster-app] File > Save -> wrote {byte_count} bytes to {}", path.display());
                CURRENT_DOCUMENT.with(|cell| *cell.borrow_mut() = Some(doc));
                CURRENT_FILE_PATH.with(|cell| *cell.borrow_mut() = Some(path));
            }
            Err(e) => println!("[scanmaster-app] File > Save failed to write {}: {e}", path.display()),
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

/// Real Cut: read the current selection's text, put it on the real
/// clipboard, THEN delete it (`replace_range(start, end, "")` - there's no
/// dedicated "delete selection" bridge primitive, but an empty-string
/// replace over the selection's own range is exactly that). Order matters:
/// the clipboard write happens before the delete so a failed clipboard write
/// doesn't silently lose the user's selection.
async fn do_cut(bridge: editor_bridge::EditorBridge, hwnd: HWND) {
    let text = bridge.get_selected_text().await.unwrap_or_default();
    if text.is_empty() {
        println!("[scanmaster-app] Edit > Cut: nothing selected");
        return;
    }
    if let Err(e) = set_clipboard_text(hwnd, &text) {
        println!("[scanmaster-app] Edit > Cut: failed to write clipboard: {e:?}");
        return;
    }
    match bridge.get_selection().await {
        Ok((start, end)) => log_result("Edit > Cut", &bridge.replace_range(start, end, "").await),
        Err(e) => println!("[scanmaster-app] Edit > Cut: failed to read selection to delete: {e:?}"),
    }
}

async fn do_copy(bridge: editor_bridge::EditorBridge, hwnd: HWND) {
    let text = bridge.get_selected_text().await.unwrap_or_default();
    if text.is_empty() {
        println!("[scanmaster-app] Edit > Copy: nothing selected");
        return;
    }
    match set_clipboard_text(hwnd, &text) {
        Ok(()) => println!(
            "[scanmaster-app] Edit > Copy -> {} char(s) to the real Windows clipboard",
            text.chars().count()
        ),
        Err(e) => println!("[scanmaster-app] Edit > Copy: failed to write clipboard: {e:?}"),
    }
}

/// Real Paste: `insert_text_at_caret` replaces the current selection with
/// the pasted text (ProseMirror's own `insertText` transaction behavior),
/// matching normal paste-over-selection semantics for free - no separate
/// "delete selection first" step needed here, unlike Cut.
async fn do_paste(bridge: editor_bridge::EditorBridge, hwnd: HWND) {
    match get_clipboard_text(hwnd) {
        Some(text) if !text.is_empty() => {
            log_result("Edit > Paste", &bridge.insert_text_at_caret(&text).await);
        }
        _ => println!("[scanmaster-app] Edit > Paste: clipboard has no text"),
    }
}

/// Phase 2 step 4 bridge harness: exercises `editor_bridge::EditorBridge`'s
/// ~55-member API surface through a real running WebView2 instance, the same
/// discipline the C# side's `EditorApiHarness.cs` used (which found 3 real
/// bugs a clean build alone never would have) - a clean `cargo build` only
/// proves this compiles, not that any individual method actually works
/// against the real JS. Grouped into sections mirroring
/// `ScanMasterProseMirrorEditor.cs`'s own section comments, in the same
/// order, for easy cross-reference.
async fn run_bridge_harness(bridge: editor_bridge::EditorBridge) {
    log_result("is_mounted()", &bridge.is_mounted().await);

    log_result(
        "insert_text_at_caret(...)",
        &bridge.insert_text_at_caret("Hello from the Rust editor bridge.").await,
    );

    let len = bridge.get_document_length().await;
    log_result("get_document_length()", &len);

    if let Ok(len) = len {
        log_result("get_text_range(0, len)", &bridge.get_text_range(0, len).await);
    }

    log_result("select(0, 5)", &bridge.select(0, 5).await);
    log_result("get_selected_text()", &bridge.get_selected_text().await);
    log_result("get_selection()", &bridge.get_selection().await);

    log_result("set_selection_bold(true)", &bridge.set_selection_bold(true).await);
    log_result("get_selection_formatting()", &bridge.get_selection_formatting().await);

    log_result("is_dirty() before undo", &bridge.is_dirty().await);
    log_result("undo()", &bridge.undo().await);
    log_result("clear_dirty()", &bridge.clear_dirty().await);
    log_result("is_dirty() after clear_dirty", &bridge.is_dirty().await);

    log_result("has_native_focus()", &bridge.has_native_focus().await);
    log_result("focus_native()", &bridge.focus_native().await);
    log_result("get_word_at(2)", &bridge.get_word_at(2).await);
    log_result(
        "replace_range(0, 5, \"Howdy\")",
        &bridge.replace_range(0, 5, "Howdy").await,
    );

    println!("[scanmaster-app] --- document load/extract round trip ---");
    let sample = sample_document();
    log_result("load_document(sample)", &bridge.load_document(&sample).await);
    // So File > Save works sensibly even before an explicit File > New/Open
    // in this run - Save's `metadata_source` should be this harness's own
    // demo content, not an empty `Document::default()`.
    CURRENT_DOCUMENT.with(|cell| *cell.borrow_mut() = Some(sample.clone()));
    match bridge.extract_document(&sample).await {
        Ok(doc) => println!(
            "[scanmaster-app] extract_document(sample) -> title={:?} pages={} blocks_on_page_0={} notes={}",
            doc.metadata.title,
            doc.pages.len(),
            doc.pages.first().map(|p| p.blocks.len()).unwrap_or(0),
            doc.notes.len()
        ),
        Err(e) => println!("[scanmaster-app] extract_document(sample) FAILED: {e:?}"),
    }

    println!("[scanmaster-app] --- character formatting ---");
    log_result("select(0, 6)", &bridge.select(0, 6).await);
    log_result("set_selection_italic(true)", &bridge.set_selection_italic(true).await);
    log_result("set_selection_underline(true)", &bridge.set_selection_underline(true).await);
    log_result(
        "set_selection_strikethrough(true)",
        &bridge.set_selection_strikethrough(true).await,
    );
    log_result("get_selection_strikethrough()", &bridge.get_selection_strikethrough().await);
    log_result("set_selection_superscript(true)", &bridge.set_selection_superscript(true).await);
    log_result("set_selection_subscript(false)", &bridge.set_selection_subscript(false).await);
    log_result(
        "set_selection_foreground_color(0xFF0000)",
        &bridge.set_selection_foreground_color(0x00FF_0000).await,
    );
    log_result(
        "set_selection_highlight_color(Some(0xFFFF00))",
        &bridge.set_selection_highlight_color(Some(0x00FF_FF00)).await,
    );
    log_result(
        "set_selection_font_family(\"Courier New\")",
        &bridge.set_selection_font_family("Courier New").await,
    );
    log_result("set_selection_font_size(14.0)", &bridge.set_selection_font_size(14.0).await);
    log_result("set_selection_language(1033)", &bridge.set_selection_language(1033).await);
    log_result("get_selection_language()", &bridge.get_selection_language().await);
    log_result("get_selection_formatting() after all sets", &bridge.get_selection_formatting().await);

    println!("[scanmaster-app] --- paragraph formatting ---");
    log_result("set_selection_alignment(\"center\")", &bridge.set_selection_alignment("center").await);
    log_result("set_selection_left_indent(720)", &bridge.set_selection_left_indent(720).await);
    log_result("set_selection_space_before(240)", &bridge.set_selection_space_before(240).await);
    log_result("set_selection_space_after(240)", &bridge.set_selection_space_after(240).await);
    log_result("set_selection_heading_level(2)", &bridge.set_selection_heading_level(2).await);
    log_result(
        "set_selection_paragraph_style_name(\"Quote\")",
        &bridge.set_selection_paragraph_style_name("Quote").await,
    );
    log_result("get_style_name_at_caret()", &bridge.get_style_name_at_caret().await);
    log_result("get_paragraph_style_ranges()", &bridge.get_paragraph_style_ranges().await);

    println!("[scanmaster-app] --- document-level formatting / view ---");
    log_result(
        "set_whole_document_font_and_color(Some(\"Georgia\"), Some(12.0), None)",
        &bridge.set_whole_document_font_and_color(Some("Georgia"), Some(12.0), None).await,
    );
    log_result("set_zoom(150, 100)", &bridge.set_zoom(150, 100).await);
    log_result("set_background_color(Some(0xF0F0F0))", &bridge.set_background_color(Some(0x00F0_F0F0)).await);

    println!("[scanmaster-app] --- edit commands ---");
    log_result("redo()", &bridge.redo().await);
    log_result("copy()", &bridge.copy().await);
    log_result("cut()", &bridge.cut().await);
    log_result("paste()", &bridge.paste().await);

    println!("[scanmaster-app] --- images ---");
    log_result(
        "insert_image_at_caret(tiny png)",
        &bridge
            .insert_image_at_caret(&TINY_PNG, "image/png", Some("a tiny test image"), Some(1), Some(1))
            .await,
    );
    match bridge.get_image_at_caret().await {
        Ok(Some((index, alt, bytes))) => println!(
            "[scanmaster-app] get_image_at_caret() -> index={index} alt={alt:?} bytes.len()={} (matches TINY_PNG: {})",
            bytes.len(),
            bytes == TINY_PNG
        ),
        Ok(None) => println!("[scanmaster-app] get_image_at_caret() -> None"),
        Err(e) => println!("[scanmaster-app] get_image_at_caret() FAILED: {e:?}"),
    }
    log_result(
        "set_image_alt_text_at(0, \"updated alt text\")",
        &bridge.set_image_alt_text_at(0, "updated alt text").await,
    );

    println!("[scanmaster-app] --- notes / tables / breaks ---");
    log_result(
        "insert_note_ref_at_caret(\"fn2\", \"2\")",
        &bridge.insert_note_ref_at_caret("fn2", "2").await,
    );
    log_result(
        "insert_table_at_caret(2, 2, Some([[R1C1,R1C2],[R2C1,R2C2]]))",
        &bridge
            .insert_table_at_caret(
                2,
                2,
                Some(&vec![
                    vec!["R1C1".to_string(), "R1C2".to_string()],
                    vec!["R2C1".to_string(), "R2C2".to_string()],
                ]),
            )
            .await,
    );
    log_result("insert_page_break_at_caret()", &bridge.insert_page_break_at_caret().await);

    println!("[scanmaster-app] --- spell check ---");
    log_result("set_live_spell_check(true)", &bridge.set_live_spell_check(true).await);
    log_result("is_live_spell_check_enabled()", &bridge.is_live_spell_check_enabled().await);

    println!("[scanmaster-app] --- find / replace ---");
    log_result(
        "find_next(\"Sample\", false, false, false, 0, true)",
        &bridge.find_next("Sample", false, false, false, 0, true).await,
    );
    log_result(
        "replace_all(\"Sample\", \"Example\", false, false, false)",
        &bridge.replace_all("Sample", "Example", false, false, false).await,
    );
    log_result("select(0, 7)", &bridge.select(0, 7).await);
    log_result(
        "replace_selection_if_matches(\"Example\", \"Demo\", false, false, false)",
        &bridge.replace_selection_if_matches("Example", "Demo", false, false, false).await,
    );

    println!("[scanmaster-app] --- autocorrect ---");
    let mut rules = std::collections::HashMap::new();
    rules.insert("teh".to_string(), "the".to_string());
    log_result("set_autocorrect_rules({\"teh\":\"the\"})", &bridge.set_autocorrect_rules(&rules).await);

    println!("[scanmaster-app] bridge harness complete");
}

/// Routes a WM_COMMAND's low-order command ID to either a window action
/// (Exit) or a real `EditorBridge` call via `spawn_local` - see the `BRIDGE`
/// thread_local's doc comment for why a synchronous callback can safely do
/// this. Menu items with no handler yet (most of File, and the
/// document-model-dependent parts of Edit) print an honest "not yet
/// implemented" instead of silently doing nothing, so a keyboard/menu user
/// testing this spike gets a real signal rather than a dead command.
fn handle_command(id: usize, hwnd: HWND) {
    if id == ID_FILE_EXIT {
        unsafe {
            let _ = DestroyWindow(hwnd);
        }
        return;
    }

    macro_rules! bridge_call {
        ($label:expr, $call:expr) => {{
            let bridge = BRIDGE.with(|cell| cell.borrow().clone());
            if let Some(bridge) = bridge {
                tokio::task::spawn_local(async move {
                    log_result($label, &$call(bridge).await);
                });
            } else {
                println!("[scanmaster-app] {} ignored - editor bridge not ready yet", $label);
            }
        }};
    }

    match id {
        ID_FILE_NEW => do_file_new(),
        ID_FILE_OPEN => do_file_open(hwnd),
        ID_FILE_SAVE => do_file_save(hwnd),
        ID_FILE_SAVE_AS => do_file_save_as(hwnd),

        ID_EDIT_FIND => show_find_replace_dialog(hwnd, false),
        ID_EDIT_REPLACE => show_find_replace_dialog(hwnd, true),

        ID_EDIT_UNDO => bridge_call!("Edit > Undo", |b: editor_bridge::EditorBridge| async move { b.undo().await }),
        ID_EDIT_REDO => bridge_call!("Edit > Redo", |b: editor_bridge::EditorBridge| async move { b.redo().await }),
        ID_EDIT_CUT => {
            let bridge = BRIDGE.with(|cell| cell.borrow().clone());
            if let Some(bridge) = bridge {
                tokio::task::spawn_local(do_cut(bridge, hwnd));
            } else {
                println!("[scanmaster-app] Edit > Cut ignored - editor bridge not ready yet");
            }
        }
        ID_EDIT_COPY => {
            let bridge = BRIDGE.with(|cell| cell.borrow().clone());
            if let Some(bridge) = bridge {
                tokio::task::spawn_local(do_copy(bridge, hwnd));
            } else {
                println!("[scanmaster-app] Edit > Copy ignored - editor bridge not ready yet");
            }
        }
        // Paste Plain routes to the SAME real paste as Paste - this editor
        // has no rich-clipboard-format distinction to strip in the first
        // place (see `do_paste`'s doc comment: only `CF_UNICODETEXT` is ever
        // read), so there is no separate "plain" behavior to implement.
        ID_EDIT_PASTE | ID_EDIT_PASTE_PLAIN => {
            let bridge = BRIDGE.with(|cell| cell.borrow().clone());
            if let Some(bridge) = bridge {
                tokio::task::spawn_local(do_paste(bridge, hwnd));
            } else {
                println!("[scanmaster-app] Edit > Paste ignored - editor bridge not ready yet");
            }
        }
        ID_EDIT_SELECT_ALL => {
            bridge_call!("Edit > Selection > Select All", |b: editor_bridge::EditorBridge| async move {
                b.select_all().await
            })
        }

        ID_VIEW_STD_TOOLBAR => toggle_checkable_window(id, &TOOLBAR, &STD_TOOLBAR_VISIBLE, "View > Standard Toolbar"),
        ID_VIEW_STATUS_BAR => toggle_checkable_window(id, &STATUSBAR, &STATUS_BAR_VISIBLE, "View > Status Bar"),

        ID_VIEW_ZOOM_IN => step_zoom(10),
        ID_VIEW_ZOOM_OUT => step_zoom(-10),
        ID_VIEW_ZOOM_NORMAL => {
            ZOOM_NUMERATOR.with(|z| z.set(100));
            bridge_call!("View > Normal Size (zoom 100%)", |b: editor_bridge::EditorBridge| async move {
                b.set_zoom(100, 100).await
            });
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

        ID_INSERT_PAGE_BREAK => {
            bridge_call!("Insert > Page Break", |b: editor_bridge::EditorBridge| async move {
                b.insert_page_break_at_caret().await
            })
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

        ID_TOOLS_WORD_COUNT => run_word_count(),
        ID_TOOLS_SORT_LINES => run_sort_lines(),

        ID_HELP_ABOUT => show_about_box(hwnd),

        ID_FILE_CLOSE_TAB
        | ID_FILE_BATCH_CONVERT | ID_FILE_SPLIT_CONVERT | ID_FILE_PAGE_SETUP
        | ID_FILE_PRINT_PREVIEW | ID_FILE_PRINT | ID_EDIT_PASTE_SPECIAL
        | ID_EDIT_SELECT_CURRENT_PAGE | ID_EDIT_SELECT_PREV_PAGE | ID_EDIT_SELECT_NEXT_PAGE
        | ID_EDIT_SELECT_PAGE_RANGE | ID_EDIT_SELECT_ALL_PAGES | ID_EDIT_SELECT_MARKED
        | ID_EDIT_GOTO_PAGE | ID_EDIT_GOTO_LINE
        | ID_VIEW_FMT_TOOLBAR | ID_VIEW_PAGE_SIDEBAR | ID_VIEW_CONTINUOUS | ID_VIEW_TEXT_ONLY
        | ID_VIEW_IMAGE_ONLY | ID_VIEW_BOTH
        | ID_VIEW_BROWSE_MODE | ID_VIEW_NEXT_DOCUMENT | ID_VIEW_PREV_DOCUMENT
        | ID_INSERT_IMAGE | ID_INSERT_TABLE | ID_INSERT_HYPERLINK | ID_INSERT_SYMBOL
        | ID_INSERT_EQUATION | ID_INSERT_OBJECT | ID_INSERT_FOOTNOTE | ID_INSERT_ENDNOTE
        | ID_INSERT_HEADER_FOOTER | ID_INSERT_DATETIME | ID_INSERT_TOC
        | ID_INSERT_BOOKMARK_INSERT | ID_INSERT_BOOKMARK_NEXT | ID_INSERT_BOOKMARK_PREV
        | ID_INSERT_BOOKMARK_MANAGE | ID_FORMAT_TEXT_COLOR | ID_FORMAT_HIGHLIGHT
        | ID_FORMAT_FONT_DIALOG | ID_FORMAT_PARAGRAPH_DIALOG | ID_FORMAT_BULLETS_NUMBERING
        | ID_FORMAT_BORDERS_SHADING | ID_FORMAT_TABS | ID_FORMAT_LANGUAGE
        | ID_FORMAT_DESCRIBE_IMAGE | ID_FORMAT_STYLES_APPLY | ID_FORMAT_STYLES_DIALOG
        | ID_TOOLS_SPELLING | ID_TOOLS_GRAMMAR | ID_TOOLS_DICTIONARY | ID_TOOLS_THESAURUS
        | ID_TOOLS_AUTOCORRECT | ID_TOOLS_AI_ASSISTANT | ID_TOOLS_CLIPS_INSERT
        | ID_TOOLS_CLIPS_MANAGE | ID_TOOLS_SCANNER_DIAGNOSTICS | ID_TOOLS_PLUGIN_MANAGER
        | ID_TOOLS_KEYBOARD_MANAGER | ID_TOOLS_PREFERENCES | ID_SPEECH_READ_ALL
        | ID_SPEECH_READ_FROM_CURSOR | ID_SPEECH_PAUSE_RESUME | ID_SPEECH_STOP
        | ID_SPEECH_NAV_CHAR_PREV | ID_SPEECH_NAV_CHAR_CURRENT | ID_SPEECH_NAV_CHAR_NEXT
        | ID_SPEECH_NAV_WORD_PREV | ID_SPEECH_NAV_WORD_CURRENT | ID_SPEECH_NAV_WORD_NEXT
        | ID_SPEECH_NAV_LINE_PREV | ID_SPEECH_NAV_LINE_CURRENT | ID_SPEECH_NAV_LINE_NEXT
        | ID_SPEECH_NAV_SENTENCE_PREV | ID_SPEECH_NAV_SENTENCE_CURRENT
        | ID_SPEECH_NAV_SENTENCE_NEXT | ID_SPEECH_NAV_PARA_PREV | ID_SPEECH_NAV_PARA_CURRENT
        | ID_SPEECH_NAV_PARA_NEXT | ID_SPEECH_NAV_PAGE_PREV | ID_SPEECH_NAV_PAGE_CURRENT
        | ID_SPEECH_NAV_PAGE_NEXT | ID_SPEECH_RATE_UP | ID_SPEECH_RATE_DOWN
        | ID_SPEECH_RATE_RESET | ID_SPEECH_RATE_SET | ID_SPEECH_VOLUME_UP
        | ID_SPEECH_VOLUME_DOWN | ID_SPEECH_VOLUME_RESET | ID_SPEECH_VOLUME_SET
        | ID_SPEECH_PITCH_UP | ID_SPEECH_PITCH_DOWN | ID_SPEECH_PITCH_RESET
        | ID_SPEECH_PITCH_SET | ID_SPEECH_SAPI_VOICE | ID_SPEECH_SAPI_RATE
        | ID_SPEECH_SAPI_VOLUME | ID_SPEECH_SAPI_PITCH | ID_SPEECH_SAPI_SILENCE
        | ID_SPEECH_SAPI_EMPHASIS | ID_SPEECH_SAPI_SPELL | ID_SPEECH_SAPI_RATE_ABS
        | ID_SPEECH_SAPI_PITCH_ABS | ID_SPEECH_SAPI_VOLUME_REL | ID_SPEECH_FIND_NEXT_QUOTED
        | ID_SPEECH_FIND_PREV_QUOTED | ID_SPEECH_SAVE_AS_AUDIO | ID_SPEECH_BATCH_AUDIO
        | ID_SPEECH_SETTINGS | ID_HELP_USER_MANUAL | ID_HELP_QUICK_START
        | ID_HELP_KEYBOARD_SHORTCUTS | ID_HELP_RELEASE_NOTES | ID_HELP_CHECK_UPDATES => {
            println!("[scanmaster-app] menu command {id} not yet implemented (needs document I/O/dialogs/multi-tab/TTS/AI/HTTP support not built in this spike yet)");
        }
        ID_PAGES_NEXT | ID_PAGES_PREV | ID_PAGES_FIRST | ID_PAGES_LAST
        | ID_PAGES_HEADING1_NEXT | ID_PAGES_HEADING2_NEXT | ID_PAGES_HEADING3_NEXT
        | ID_PAGES_HEADING4_NEXT | ID_PAGES_HEADING5_NEXT | ID_PAGES_HEADING6_NEXT
        | ID_PAGES_HEADING1_PREV | ID_PAGES_HEADING2_PREV | ID_PAGES_HEADING3_PREV
        | ID_PAGES_HEADING4_PREV | ID_PAGES_HEADING5_PREV | ID_PAGES_HEADING6_PREV
        | ID_PAGES_SET_MARKER | ID_PAGES_INSERT_AFTER | ID_PAGES_INSERT_BEFORE
        | ID_PAGES_COPY | ID_PAGES_DELETE | ID_PAGES_MOVE_UP | ID_PAGES_MOVE_DOWN
        | ID_PAGES_REORDER | ID_SCAN_DOCUMENT | ID_SCAN_ONLY | ID_SCAN_AND_RECOGNIZE
        | ID_SCAN_RECOGNIZE_ONLY | ID_SCAN_BEFORE | ID_SCAN_AFTER | ID_SCAN_AT_BEGIN
        | ID_SCAN_AT_END | ID_SCAN_CAMERA | ID_SCAN_OCR_LANGUAGE_MANAGER
        | ID_REVIEW_INSERT_COMMENT | ID_REVIEW_NEXT_COMMENT | ID_REVIEW_PREV_COMMENT
        | ID_REVIEW_MANAGE_COMMENTS | ID_REVIEW_CHECK_HEADING_STRUCTURE => {
            println!("[scanmaster-app] menu command {id} not yet implemented (needs a multi-page document model / real WIA-TWAIN-ESCL scanner access / a comments-and-heading-lint subsystem not built in this spike yet)");
        }
        ID_TB_OPEN | ID_TB_SAVE => {
            println!("[scanmaster-app] toolbar command {id} not yet implemented");
        }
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
fn toggle_format(which: FormatToggle) {
    let bridge = BRIDGE.with(|cell| cell.borrow().clone());
    let Some(bridge) = bridge else {
        println!("[scanmaster-app] Format toggle ignored - editor bridge not ready yet");
        return;
    };
    tokio::task::spawn_local(async move {
        let fmt = match bridge.get_selection_formatting().await {
            Ok(f) => f,
            Err(e) => {
                println!("[scanmaster-app] Format toggle: get_selection_formatting FAILED: {e:?}");
                return;
            }
        };
        let (label, result) = match which {
            FormatToggle::Bold => ("Format > Bold", bridge.set_selection_bold(!fmt.bold).await),
            FormatToggle::Italic => ("Format > Italic", bridge.set_selection_italic(!fmt.italic).await),
            FormatToggle::Underline => ("Format > Underline", bridge.set_selection_underline(!fmt.underline).await),
            FormatToggle::Superscript => {
                ("Format > Superscript", bridge.set_selection_superscript(!fmt.superscript).await)
            }
            FormatToggle::Subscript => ("Format > Subscript", bridge.set_selection_subscript(!fmt.subscript).await),
        };
        log_result(label, &result);
    });
}

fn toggle_strikethrough() {
    let bridge = BRIDGE.with(|cell| cell.borrow().clone());
    let Some(bridge) = bridge else {
        println!("[scanmaster-app] Format > Strikethrough ignored - editor bridge not ready yet");
        return;
    };
    tokio::task::spawn_local(async move {
        let current = match bridge.get_selection_strikethrough().await {
            Ok(v) => v,
            Err(e) => {
                println!("[scanmaster-app] Format > Strikethrough: get FAILED: {e:?}");
                return;
            }
        };
        log_result(
            "Format > Strikethrough",
            &bridge.set_selection_strikethrough(!current).await,
        );
    });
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
    let bridge = BRIDGE.with(|cell| cell.borrow().clone());
    let Some(bridge) = bridge else {
        println!("[scanmaster-app] Format > Change Case > {label} ignored - editor bridge not ready yet");
        return;
    };
    tokio::task::spawn_local(async move {
        let (start, end) = match bridge.get_selection().await {
            Ok(v) => v,
            Err(e) => {
                println!("[scanmaster-app] Format > Change Case > {label}: get_selection FAILED: {e:?}");
                return;
            }
        };
        if start == end {
            println!("[scanmaster-app] Format > Change Case > {label}: no selection, nothing to transform");
            return;
        }
        let text = match bridge.get_text_range(start, end).await {
            Ok(v) => v,
            Err(e) => {
                println!("[scanmaster-app] Format > Change Case > {label}: get_text_range FAILED: {e:?}");
                return;
            }
        };
        let transformed = transform(text);
        log_result(
            &format!("Format > Change Case > {label}"),
            &bridge.replace_range(start, end, &transformed).await,
        );
    });
}

fn set_heading_level(level: i32) {
    let label = if level == 0 { "Format > Styles > Normal".to_string() } else { format!("Format > Styles > Heading {level}") };
    let bridge = BRIDGE.with(|cell| cell.borrow().clone());
    if let Some(bridge) = bridge {
        tokio::task::spawn_local(async move {
            log_result(&label, &bridge.set_selection_heading_level(level).await);
        });
    } else {
        println!("[scanmaster-app] {label} ignored - editor bridge not ready yet");
    }
}

/// Composed from `get_document_length`/`get_text_range` - no dedicated
/// bridge method needed. Logs the count rather than showing a dialog, since
/// this spike has no results-dialog infrastructure yet; a genuinely correct
/// count against the real document, not a placeholder.
fn run_word_count() {
    let bridge = BRIDGE.with(|cell| cell.borrow().clone());
    let Some(bridge) = bridge else {
        println!("[scanmaster-app] Tools > Word Count ignored - editor bridge not ready yet");
        return;
    };
    tokio::task::spawn_local(async move {
        let len = match bridge.get_document_length().await {
            Ok(v) => v,
            Err(e) => {
                println!("[scanmaster-app] Tools > Word Count: get_document_length FAILED: {e:?}");
                return;
            }
        };
        let text = match bridge.get_text_range(0, len).await {
            Ok(v) => v,
            Err(e) => {
                println!("[scanmaster-app] Tools > Word Count: get_text_range FAILED: {e:?}");
                return;
            }
        };
        let words = text.split_whitespace().count();
        let chars = text.chars().count();
        println!("[scanmaster-app] Tools > Word Count -> {words} words, {chars} characters");
    });
}

/// Sorts the WHOLE document's lines - a deliberate simplification flagged in
/// the ID_TOOLS_SORT_LINES constant's own doc comment; the real C# feature
/// is selection-aware, which needs selection-relative line-boundary logic
/// this pass doesn't build. Still genuinely functional against the real
/// document via `get_text_range`/`replace_range`, not a placeholder.
fn run_sort_lines() {
    let bridge = BRIDGE.with(|cell| cell.borrow().clone());
    let Some(bridge) = bridge else {
        println!("[scanmaster-app] Tools > Sort Lines ignored - editor bridge not ready yet");
        return;
    };
    tokio::task::spawn_local(async move {
        let len = match bridge.get_document_length().await {
            Ok(v) => v,
            Err(e) => {
                println!("[scanmaster-app] Tools > Sort Lines: get_document_length FAILED: {e:?}");
                return;
            }
        };
        let text = match bridge.get_text_range(0, len).await {
            Ok(v) => v,
            Err(e) => {
                println!("[scanmaster-app] Tools > Sort Lines: get_text_range FAILED: {e:?}");
                return;
            }
        };
        let mut lines: Vec<&str> = text.lines().collect();
        lines.sort_unstable();
        let sorted = lines.join("\n");
        log_result("Tools > Sort Lines", &bridge.replace_range(0, len, &sorted).await);
    });
}

/// Real, native `MessageBoxW` - no `EditorBridge`/document-model dependency
/// at all, so this one is genuinely done regardless of what else this spike
/// has, unlike everything else in Help.
fn show_about_box(hwnd: HWND) {
    use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONINFORMATION, MB_OK};
    let title = to_wide("About ScanMaster");
    let text = to_wide(
        "ScanMaster (Rust rewrite spike)\r\n\r\nSee docs/plan-rust-rewrite-feasibility.md for the full feasibility plan and current status.",
    );
    unsafe {
        MessageBoxW(
            Some(hwnd),
            PCWSTR(text.as_ptr()),
            PCWSTR(title.as_ptr()),
            MB_OK | MB_ICONINFORMATION,
        );
    }
}

/// Toggles a native child window's visibility (`ShowWindow(SW_SHOW/SW_HIDE)`,
/// then `reflow_layout` so the WebView2 area reclaims/cedes the space) and
/// flips the real Win32 checkmark on the matching View-menu item via
/// `CheckMenuItem` - real state both ways, not a menu-shell placeholder.
fn toggle_checkable_window(
    menu_id: usize,
    window_cell: &'static std::thread::LocalKey<RefCell<Option<HWND>>>,
    visible_cell: &'static std::thread::LocalKey<std::cell::Cell<bool>>,
    label: &str,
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

    let bridge = BRIDGE.with(|cell| cell.borrow().clone());
    let Some(bridge) = bridge else {
        println!("[scanmaster-app] View > Navigation selection ignored - editor bridge not ready yet");
        return;
    };
    tokio::task::spawn_local(async move {
        log_result(
            &format!("View > Navigation > jump to offset {offset}"),
            &bridge.select(offset, offset).await,
        );
        let _ = bridge.focus_native().await;
    });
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

    println!("[scanmaster-app] View > Navigation -> {}", if now_visible { "shown" } else { "hidden" });

    if now_visible {
        let bridge = BRIDGE.with(|cell| cell.borrow().clone());
        if let Some(bridge) = bridge {
            tokio::task::spawn_local(refresh_outline(bridge));
        }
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

    println!("[scanmaster-app] View > Styles Pane -> {}", if now_visible { "shown" } else { "hidden" });
}

/// The panes F6/Shift+F6 cycle between, in on-screen order (top toolbar,
/// left outline, center editor, right styles pane, bottom status bar).
/// Mirrors the C# app's `MainWindow.xaml.cs` `CyclePane` pane array, minus
/// the page sidebar/formatting toolbar this spike hasn't built yet.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum PaneKind {
    Toolbar,
    Outline,
    Editor,
    StylesPane,
    StatusBar,
}

/// Only the panes that are actually visible right now - hidden panes waste a
/// keyboard press if included (the exact bug the C# app's own Phase 10 fixed
/// in its `CyclePane`: `.Focus()` on a collapsed element silently no-ops).
fn visible_panes() -> Vec<PaneKind> {
    let mut panes = vec![PaneKind::Toolbar];
    if OUTLINE_VISIBLE.with(std::cell::Cell::get) {
        panes.push(PaneKind::Outline);
    }
    panes.push(PaneKind::Editor);
    if STYLES_PANE_VISIBLE.with(std::cell::Cell::get) {
        panes.push(PaneKind::StylesPane);
    }
    panes.push(PaneKind::StatusBar);
    panes
}

fn pane_hwnd(pane: PaneKind) -> Option<HWND> {
    match pane {
        PaneKind::Toolbar => TOOLBAR.with(|c| *c.borrow()),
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
            if h == focused {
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
            let bridge = BRIDGE.with(|cell| cell.borrow().clone());
            if let Some(bridge) = bridge {
                tokio::task::spawn_local(async move {
                    let _ = bridge.focus_native().await;
                });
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

    let bridge = BRIDGE.with(|cell| cell.borrow().clone());
    let Some(bridge) = bridge else {
        println!("[scanmaster-app] View > Styles Pane > {name} ignored - editor bridge not ready yet");
        return;
    };
    tokio::task::spawn_local(async move {
        let label = format!("View > Styles Pane > apply \"{name}\"");
        if name == "Normal" {
            log_result(&label, &bridge.set_selection_heading_level(0).await);
        } else if let Some(level_str) = name.strip_prefix("Heading ") {
            if let Ok(level) = level_str.trim().parse::<i32>() {
                log_result(&label, &bridge.set_selection_heading_level(level).await);
                return;
            }
            log_result(&label, &bridge.set_selection_paragraph_style_name(&name).await);
        } else {
            log_result(&label, &bridge.set_selection_paragraph_style_name(&name).await);
        }
    });
}

// ---------------------------------------------------------------------------
// Find & Replace dialog - a real, separate top-level Win32 window (not a
// resource-script DialogBox, this project has none), wired to the real
// `EditorBridge::find_next`/`replace_all`/`replace_selection_if_matches`
// calls already exercised by the harness. Lazily created on first
// `Edit > Find`/`Replace`, then hidden (never destroyed) on Close/Escape so
// reopening it keeps the last search text - matching every real editor's
// Find dialog convention.
// ---------------------------------------------------------------------------

struct FindReplaceControls {
    find_edit: HWND,
    replace_edit: HWND,
    match_case: HWND,
    whole_word: HWND,
    status: HWND,
}

fn register_find_replace_class(instance: windows::Win32::Foundation::HINSTANCE) {
    unsafe {
        let class_name = to_wide("ScanMasterFindReplaceDialogClass");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(find_replace_wndproc),
            hInstance: instance,
            lpszClassName: PCWSTR(class_name.as_ptr()),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            // A hand-built "dialog" window needs its own background brush or
            // its client area renders as unpainted/black - unlike the main
            // frame window, which never shows a background because WebView2
            // covers its entire client area.
            hbrBackground: windows::Win32::Graphics::Gdi::GetSysColorBrush(
                windows::Win32::Graphics::Gdi::COLOR_BTNFACE,
            ),
            ..Default::default()
        };
        let _ = RegisterClassW(&wc);
    }
}

#[allow(clippy::too_many_arguments)]
unsafe fn create_fr_control(
    parent: HWND,
    instance: windows::Win32::Foundation::HINSTANCE,
    class_name: &[u16],
    text: &str,
    style_bits: u32,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    id: i32,
) -> HWND {
    let text_wide = to_wide(text);
    unsafe {
        CreateWindowExW(
            Default::default(),
            PCWSTR(class_name.as_ptr()),
            PCWSTR(text_wide.as_ptr()),
            WS_CHILD | WS_VISIBLE | windows::Win32::UI::WindowsAndMessaging::WINDOW_STYLE(style_bits),
            x,
            y,
            w,
            h,
            Some(parent),
            Some(windows::Win32::UI::WindowsAndMessaging::HMENU(id as usize as *mut core::ffi::c_void)),
            Some(instance),
            None,
        )
        .expect("CreateWindowExW(find/replace control) failed")
    }
}

fn create_find_replace_dialog(hwnd_owner: HWND, instance: windows::Win32::Foundation::HINSTANCE) -> HWND {
    unsafe {
        let class_name = to_wide("ScanMasterFindReplaceDialogClass");
        let title = to_wide("Find and Replace");
        let hwnd = CreateWindowExW(
            WS_EX_DLGMODALFRAME | WS_EX_CONTROLPARENT,
            PCWSTR(class_name.as_ptr()),
            PCWSTR(title.as_ptr()),
            WS_POPUPWINDOW | windows::Win32::UI::WindowsAndMessaging::WS_CAPTION,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            430,
            250,
            Some(hwnd_owner),
            None,
            Some(instance),
            None,
        )
        .expect("CreateWindowExW(find/replace dialog) failed");

        let edit_class = to_wide("EDIT");
        let button_class = to_wide("BUTTON");
        let static_class = to_wide("STATIC");
        let edit_style = WS_TABSTOP.0 | (ES_AUTOHSCROLL as u32) | windows::Win32::UI::WindowsAndMessaging::WS_BORDER.0;
        let check_style = WS_TABSTOP.0 | (BS_AUTOCHECKBOX as u32);
        let button_style = WS_TABSTOP.0 | (BS_PUSHBUTTON as u32);

        create_fr_control(hwnd, instance, &static_class, "Find what:", 0, 10, 14, 90, 18, 0);
        let find_edit = create_fr_control(hwnd, instance, &edit_class, "", edit_style, 110, 10, 300, 22, FR_ID_FIND_EDIT);
        create_fr_control(hwnd, instance, &static_class, "Replace with:", 0, 10, 46, 90, 18, 0);
        let replace_edit =
            create_fr_control(hwnd, instance, &edit_class, "", edit_style, 110, 42, 300, 22, FR_ID_REPLACE_EDIT);
        let match_case =
            create_fr_control(hwnd, instance, &button_class, "Match case", check_style, 110, 74, 130, 20, FR_ID_MATCH_CASE);
        let whole_word =
            create_fr_control(hwnd, instance, &button_class, "Whole word", check_style, 250, 74, 130, 20, FR_ID_WHOLE_WORD);
        create_fr_control(hwnd, instance, &button_class, "&Find Next", button_style, 110, 104, 90, 26, FR_ID_FIND_NEXT_BTN);
        create_fr_control(hwnd, instance, &button_class, "&Replace", button_style, 210, 104, 90, 26, FR_ID_REPLACE_BTN);
        create_fr_control(hwnd, instance, &button_class, "Replace &All", button_style, 310, 104, 90, 26, FR_ID_REPLACE_ALL_BTN);
        let status = create_fr_control(hwnd, instance, &static_class, "", 0, 10, 140, 390, 20, 0);
        create_fr_control(hwnd, instance, &button_class, "Close", button_style, 310, 170, 90, 26, FR_ID_CLOSE_BTN);

        FIND_CONTROLS.with(|cell| {
            *cell.borrow_mut() =
                Some(FindReplaceControls { find_edit, replace_edit, match_case, whole_word, status });
        });

        hwnd
    }
}

fn get_control_text(hwnd: HWND) -> String {
    let mut buf = [0u16; 512];
    let len = unsafe { GetWindowTextW(hwnd, &mut buf) };
    String::from_utf16_lossy(&buf[..len.max(0) as usize])
}

fn is_checked(hwnd: HWND) -> bool {
    let state = unsafe { SendMessageW(hwnd, BM_GETCHECK, Some(WPARAM(0)), Some(LPARAM(0))) };
    state.0 as u32 == windows::Win32::UI::Controls::BST_CHECKED.0
}

fn set_status_text(text: &str) {
    let status = FIND_CONTROLS.with(|cell| cell.borrow().as_ref().map(|c| c.status));
    if let Some(status) = status {
        let wide = to_wide(text);
        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::SetWindowTextW(status, PCWSTR(wide.as_ptr()));
        }
    }
    println!("[scanmaster-app] Find/Replace: {text}");
}

/// Opens the dialog, creating it on first use. `initial_focus` picks which
/// field gets real keyboard focus - `Edit > Find` (Ctrl+F) focuses the
/// search field, `Edit > Replace` (Ctrl+H) focuses the replacement field,
/// matching the two menu commands' distinct intents even though both open
/// the SAME combined dialog (built combined, not as two separate dialogs,
/// to avoid duplicating the Find-field/checkbox layout twice for no real
/// behavioral difference).
fn show_find_replace_dialog(hwnd_owner: HWND, focus_replace: bool) {
    let existing = FIND_DIALOG.with(|cell| *cell.borrow());
    let hwnd = if let Some(hwnd) = existing {
        hwnd
    } else {
        let instance: windows::Win32::Foundation::HINSTANCE =
            unsafe { GetModuleHandleW(None).expect("GetModuleHandleW failed").into() };
        register_find_replace_class(instance);
        let hwnd = create_find_replace_dialog(hwnd_owner, instance);
        FIND_DIALOG.with(|cell| *cell.borrow_mut() = Some(hwnd));
        hwnd
    };

    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
    }
    let target = FIND_CONTROLS.with(|cell| {
        cell.borrow().as_ref().map(|c| if focus_replace { c.replace_edit } else { c.find_edit })
    });
    if let Some(target) = target {
        unsafe {
            let _ = windows::Win32::UI::Input::KeyboardAndMouse::SetFocus(Some(target));
        }
    }
}

/// Real Find Next: continues from the current selection's end (so repeated
/// presses advance through the document, matching every real editor's Find
/// behavior) rather than always restarting from offset 0. A match moves the
/// real editor selection via `select` so the user sees it highlighted, but
/// deliberately does NOT call `focus_native` afterward - keeping keyboard
/// focus in the dialog is what lets repeated Find Next presses work without
/// re-clicking the button each time.
async fn do_find_next(bridge: editor_bridge::EditorBridge, pattern: String, match_case: bool, whole_word: bool) {
    if pattern.is_empty() {
        set_status_text("Type something to find.");
        return;
    }
    let from = bridge.get_selection().await.map(|(_, end)| end).unwrap_or(0);
    match bridge.find_next(&pattern, match_case, whole_word, false, from, true).await {
        Ok(Some((start, end))) => {
            let _ = bridge.select(start, end).await;
            set_status_text(&format!("Found at {start}-{end}."));
        }
        Ok(None) => set_status_text(&format!("\"{pattern}\" not found.")),
        Err(e) => set_status_text(&format!("Find failed: {e:?}")),
    }
}

async fn do_replace(bridge: editor_bridge::EditorBridge, pattern: String, replacement: String, match_case: bool, whole_word: bool) {
    if pattern.is_empty() {
        set_status_text("Type something to find.");
        return;
    }
    match bridge.replace_selection_if_matches(&pattern, &replacement, match_case, whole_word, false).await {
        Ok(true) => set_status_text("Replaced current selection."),
        Ok(false) => set_status_text("Current selection doesn't match - use Find Next first."),
        Err(e) => set_status_text(&format!("Replace failed: {e:?}")),
    }
}

async fn do_replace_all(bridge: editor_bridge::EditorBridge, pattern: String, replacement: String, match_case: bool, whole_word: bool) {
    if pattern.is_empty() {
        set_status_text("Type something to find.");
        return;
    }
    match bridge.replace_all(&pattern, &replacement, match_case, whole_word, false).await {
        Ok(count) => set_status_text(&format!("Replaced {count} occurrence(s).")),
        Err(e) => set_status_text(&format!("Replace All failed: {e:?}")),
    }
}

extern "system" fn find_replace_wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_COMMAND => {
                let id = (wparam.0 & 0xFFFF) as i32;
                let Some(controls) =
                    FIND_CONTROLS.with(|cell| cell.borrow().as_ref().map(|c| (c.find_edit, c.replace_edit, c.match_case, c.whole_word)))
                else {
                    return LRESULT(0);
                };
                let (find_edit, replace_edit, match_case_hwnd, whole_word_hwnd) = controls;

                if id == FR_ID_CLOSE_BTN {
                    let _ = ShowWindow(hwnd, SW_HIDE);
                    return LRESULT(0);
                }
                if id != FR_ID_FIND_NEXT_BTN && id != FR_ID_REPLACE_BTN && id != FR_ID_REPLACE_ALL_BTN {
                    return LRESULT(0);
                }

                let bridge = BRIDGE.with(|cell| cell.borrow().clone());
                let Some(bridge) = bridge else {
                    set_status_text("Editor bridge not ready yet.");
                    return LRESULT(0);
                };
                let pattern = get_control_text(find_edit);
                let replacement = get_control_text(replace_edit);
                let match_case = is_checked(match_case_hwnd);
                let whole_word = is_checked(whole_word_hwnd);

                match id {
                    FR_ID_FIND_NEXT_BTN => {
                        tokio::task::spawn_local(do_find_next(bridge, pattern, match_case, whole_word));
                    }
                    FR_ID_REPLACE_BTN => {
                        tokio::task::spawn_local(do_replace(bridge, pattern, replacement, match_case, whole_word));
                    }
                    FR_ID_REPLACE_ALL_BTN => {
                        tokio::task::spawn_local(do_replace_all(bridge, pattern, replacement, match_case, whole_word));
                    }
                    _ => {}
                }
                LRESULT(0)
            }
            WM_CLOSE => {
                let _ = ShowWindow(hwnd, SW_HIDE);
                LRESULT(0)
            }
            // Defensive fallback only - in the normal case `IsDialogMessageW`
            // (see `message_pump_loop`) intercepts Escape before it ever
            // reaches here and posts `WM_COMMAND(IDCANCEL)` instead (handled
            // above, since `FR_ID_CLOSE_BTN == IDCANCEL`). Kept in case this
            // window ever receives a raw WM_KEYDOWN through some other path.
            WM_KEYDOWN if wparam.0 == windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE.0 as usize => {
                let _ = ShowWindow(hwnd, SW_HIDE);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}

fn step_zoom(delta: i32) {
    let new_zoom = ZOOM_NUMERATOR.with(|z| {
        let v = (z.get() + delta).clamp(10, 500);
        z.set(v);
        v
    });
    let bridge = BRIDGE.with(|cell| cell.borrow().clone());
    if let Some(bridge) = bridge {
        tokio::task::spawn_local(async move {
            log_result(
                &format!("View > Zoom (now {new_zoom}%)"),
                &bridge.set_zoom(new_zoom, 100).await,
            );
        });
    } else {
        println!("[scanmaster-app] View > Zoom ignored - editor bridge not ready yet");
    }
}

/// Applies a plausible, approximate accessibility template via the real
/// `EditorBridge` calls already built for this purpose
/// (`set_whole_document_font_and_color`/`set_background_color`) - NOT a
/// byte-for-byte port of `MainWindow.xaml.cs`'s `ApplyTemplate`, which reads
/// per-template values this spike's document model doesn't have a home for
/// yet. Colours are `0x00RRGGBB` to match `set_background_color`'s existing
/// convention (see `editor_bridge.rs`).
fn apply_accessibility_template(
    name: &'static str,
    font_face: Option<&'static str>,
    points: Option<f64>,
    fore_rgb: Option<i32>,
    back_rgb: Option<i32>,
) {
    let bridge = BRIDGE.with(|cell| cell.borrow().clone());
    let Some(bridge) = bridge else {
        println!("[scanmaster-app] View > Accessibility Template > {name} ignored - editor bridge not ready yet");
        return;
    };
    tokio::task::spawn_local(async move {
        log_result(
            &format!("View > Accessibility Template > {name} (font/color)"),
            &bridge.set_whole_document_font_and_color(font_face, points, fore_rgb).await,
        );
        log_result(
            &format!("View > Accessibility Template > {name} (background)"),
            &bridge.set_background_color(back_rgb).await,
        );
    });
}

/// Real accessibility bug, reported by the user and reproduced: NVDA
/// announced "pane" on this window but never "edit" - meaning keyboard
/// focus never actually reached the WebView2 content, only its outer
/// container. Root cause, confirmed by grepping this file: nothing anywhere
/// called `ICoreWebView2Controller::MoveFocus`. Unlike WPF's `WebView2`
/// control (which handles keyboard-focus routing into its hosted content
/// automatically as part of its own `HwndHost`-style plumbing - the same
/// class of native-child-focus gap this whole project's C# history has hit
/// repeatedly, see the RichEdit spike's own `TabIntoCore`/
/// `TranslateAcceleratorCore` fixes), a raw Win32 host gets NOTHING for
/// free: WebView2's own documentation is explicit that the host app must
/// forward `WM_SETFOCUS` to `MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_
/// PROGRAMMATIC)` itself. Also called once right after setup in `run_app`
/// (see there) as a belt-and-braces fix for the narrower race where the
/// window already has OS focus before WebView2 finishes initializing, so no
/// further WM_SETFOCUS would ever arrive to trigger this.
fn move_focus_into_webview() {
    WEBVIEW.with(|cell| {
        if let Some((controller, _)) = cell.borrow().as_ref() {
            unsafe {
                let _ = controller.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC);
            }
        }
    });
}

extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_COMMAND => {
                handle_command(wparam.0 & 0xFFFF, hwnd);
                LRESULT(0)
            }
            WM_SETFOCUS => {
                move_focus_into_webview();
                LRESULT(0)
            }
            // Fallback path for when WebView2 swallows F6 internally (as its
            // own browser-chrome "cycle panes" accelerator) rather than
            // letting it reach this thread's message queue naturally -
            // `editor_bridge.rs`'s `AcceleratorKeyPressed` handler forwards
            // it here as a real WM_KEYDOWN via `SendMessageW`, which calls
            // straight into this `wndproc` (same thread) rather than going
            // through `TranslateAcceleratorW`'s normal queue-based path -
            // see `build_accelerators`' doc comment for the other half of
            // this (the case where the accelerator table's own F6 entry
            // handles it directly, no forwarding needed).
            WM_KEYDOWN if wparam.0 == 0x75 => {
                use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_SHIFT};
                let shift_down = GetKeyState(VK_SHIFT.0 as i32) < 0;
                cycle_pane(hwnd, !shift_down);
                LRESULT(0)
            }
            WM_SIZE => {
                reflow_layout(hwnd);
                LRESULT(0)
            }
            WM_NOTIFY => {
                handle_outline_notify(lparam);
                handle_styles_pane_notify(lparam);
                LRESULT(0)
            }
            WM_DESTROY => {
                WEBVIEW.with(|cell| *cell.borrow_mut() = None);
                BRIDGE.with(|cell| *cell.borrow_mut() = None);
                OUTLINE.with(|cell| *cell.borrow_mut() = None);
                STYLES_PANE.with(|cell| *cell.borrow_mut() = None);
                PostQuitMessage(0);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}

fn main() -> windows::core::Result<()> {
    let hwnd = unsafe {
        let instance = GetModuleHandleW(None)?;
        let class_name = to_wide("ScanMasterRustSpikeWindowClass");

        let wc = WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: instance.into(),
            lpszClassName: PCWSTR(class_name.as_ptr()),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            ..Default::default()
        };
        let atom = RegisterClassW(&wc);
        if atom == 0 {
            return Err(windows::core::Error::from(GetLastError()));
        }

        let window_title = to_wide("ScanMaster (Rust spike) - Phase 0 steps 1, 2, 3, 5");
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

        let hinstance: windows::Win32::Foundation::HINSTANCE = instance.into();
        let hwnd_toolbar = create_toolbar(hwnd, hinstance);
        let hwnd_status = create_statusbar(hwnd, hinstance);
        let hwnd_outline = create_outline(hwnd, hinstance);
        let hwnd_styles = create_styles_pane(hwnd, hinstance);
        TOOLBAR.with(|cell| *cell.borrow_mut() = Some(hwnd_toolbar));
        STATUSBAR.with(|cell| *cell.borrow_mut() = Some(hwnd_status));
        OUTLINE.with(|cell| *cell.borrow_mut() = Some(hwnd_outline));
        STYLES_PANE.with(|cell| *cell.borrow_mut() = Some(hwnd_styles));
        reflow_layout(hwnd);

        let _ = ShowWindow(hwnd, SW_SHOWDEFAULT);

        hwnd
    };

    let haccel = build_accelerators();

    // Single-threaded runtime + LocalSet, both driven from this exact
    // thread: WebView2's COM objects are STA-affine (not Send), so the
    // async editor bridge must never hop to a tokio worker thread. See
    // editor_bridge.rs's module doc comment for the full reasoning.
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .expect("build tokio current-thread runtime");
    let local = tokio::task::LocalSet::new();

    if let Err(e) = local.block_on(&rt, run_app(hwnd, haccel)) {
        eprintln!("[scanmaster-app] run_app failed: {e:?}");
        return Err(e);
    }

    Ok(())
}

