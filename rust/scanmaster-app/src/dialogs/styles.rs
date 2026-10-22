//! Styles dialog (Tier 3 item 19 of `docs/plan-v2.22-phase1-dialogs.md`).
//!
//! Mirrors `legacy/ScanMaster.App/Dialogs/StylesDialog.xaml` — style list on
//! the left, style editor on the right (name, based-on, font, size,
//! colour, bold/italic/underline, alignment, spacing, preview).

use windows::core::PCWSTR;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Gdi::{COLOR_BTNFACE, GetSysColorBrush};
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, IsDialogMessageW, MSG, RegisterClassW, ShowWindow,
    CW_USEDEFAULT, IDC_ARROW, LoadCursorW, SW_SHOW, WINDOW_STYLE, WNDCLASSW, WM_CLOSE,
    WM_COMMAND, WM_KEYDOWN, WS_CAPTION, WS_EX_CONTROLPARENT, WS_EX_DLGMODALFRAME,
    WS_POPUPWINDOW, WS_SYSMENU,
};

use super::framework;

pub(crate) const WINDOW_CLASS_NAME: &str = "ScanMasterStylesDialogClass";
pub(crate) const WINDOW_TITLE: &str = "Styles Manager";

pub(crate) const ST_ID_STYLE_LIST: i32 = 5001;
pub(crate) const ST_ID_NEW_BTN: i32 = 5002;
pub(crate) const ST_ID_DELETE_BTN: i32 = 5003;
pub(crate) const ST_ID_NAME_BOX: i32 = 5011;
pub(crate) const ST_ID_BASED_ON_COMBO: i32 = 5012;
pub(crate) const ST_ID_FONT_COMBO: i32 = 5013;
pub(crate) const ST_ID_SIZE_BOX: i32 = 5014;
pub(crate) const ST_ID_COLOUR_BOX: i32 = 5015;
pub(crate) const ST_ID_BOLD: i32 = 5016;
pub(crate) const ST_ID_ITALIC: i32 = 5017;
pub(crate) const ST_ID_UNDERLINE: i32 = 5018;
pub(crate) const ST_ID_ALIGN_COMBO: i32 = 5019;
pub(crate) const ST_ID_SPACE_BEFORE_BOX: i32 = 5020;
pub(crate) const ST_ID_SPACE_AFTER_BOX: i32 = 5021;
pub(crate) const ST_ID_PREVIEW: i32 = 5022;
pub(crate) const ST_ID_APPLY_BTN: i32 = 5031;
/// Paragraph or Character (inline: a speaker in a dialogue, say).
pub(crate) const ST_ID_TYPE_COMBO: i32 = 5032;
pub(crate) const ST_ID_OK_BTN: i32 = 1;
pub(crate) const ST_ID_CLOSE_BTN: i32 = 2;

thread_local! {
    static DIALOG: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
    static OWNER_HWND: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
    /// Backs `ST_ID_STYLE_LIST` (index-for-index): built-ins first, then
    /// custom styles from the DB - real gap closed here (user-reported:
    /// "let's do the custom styles now"), see `preferences_db::
    /// get_custom_styles`'s own doc comment for why custom styles are
    /// stored globally rather than per-document. A "New" style not yet
    /// saved lives here too (added to the list, not yet in the DB) so
    /// Apply has something to read and persist.
    static CURRENT_STYLES: std::cell::RefCell<Vec<scanmaster_core::dom::Style>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// `CB_SELECTSTRING` - missing from the `windows` 0.62 crate's own
/// bindings (same class of gap as `speech_settings.rs`'s `TBM_GETPOS`).
const CB_SELECTSTRING: u32 = 0x014D;

/// The style of the text at the caret, so the list can open on it: the character style the caret is in (whose
/// whole stretch is then selected, so what Apply changes is exactly that stretch, and said aloud), else the
/// paragraph's style.
fn style_at_caret() -> Option<String> {
    crate::with_active_editor(|editor| {
        if let Some(said) = crate::char_styles::select_stretch(editor) {
            crate::announce_for_screen_reader(said);
            let pos = editor.selection().start.min(editor.selection().end);
            return crate::char_styles::stretch_in(&editor.char_style_ranges(), pos).map(|(_, _, name)| name);
        }
        let pos = editor.selection().start;
        editor
            .paragraph_style_ranges()
            .into_iter()
            .find(|(s, e, _)| *s <= pos && pos <= *e)
            .map(|(_, _, name)| name)
    })
    .flatten()
}

pub(crate) fn show_styles_dialog(hwnd_owner: HWND) {
    OWNER_HWND.with(|cell| *cell.borrow_mut() = Some(hwnd_owner));
    let current = style_at_caret();
    let hwnd = ensure_dialog();
    populate_styles(hwnd);
    if let Some(name) = current {
        select_style_in_list(hwnd, &name);
    }
    framework::place_dialog(hwnd);
    unsafe { let _ = ShowWindow(hwnd, SW_SHOW); }
    framework::focus_first_control(hwnd);
}

pub(crate) fn route_styles_is_dialog_message(msg: &MSG) -> bool {
    DIALOG.with(|cell| {
        cell.borrow().map(|hwnd| unsafe { IsDialogMessageW(hwnd, msg).as_bool() }).unwrap_or(false)
    })
}

fn ensure_dialog() -> HWND {
    DIALOG.with(|cell| {
        if let Some(hwnd) = *cell.borrow() { return hwnd; }
        let instance = framework::module_handle();
        register_styles_class(instance);
        let class_w = framework::to_wide(WINDOW_CLASS_NAME);
        let title_w = framework::to_wide(WINDOW_TITLE);
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_DLGMODALFRAME | WS_EX_CONTROLPARENT,
                PCWSTR(class_w.as_ptr()), PCWSTR(title_w.as_ptr()),
                WS_CAPTION | WS_SYSMENU | WS_POPUPWINDOW | WINDOW_STYLE(0),
                CW_USEDEFAULT, CW_USEDEFAULT, 560, 500,
                OWNER_HWND.with(|c| c.borrow().clone()),
                None, Some(instance), None,
            ).expect("CreateWindowExW(styles) failed")
        };
        create_styles_controls(hwnd, instance);
        *cell.borrow_mut() = Some(hwnd);
        hwnd
    })
}

fn register_styles_class(instance: windows::Win32::Foundation::HINSTANCE) {
    let class_w = framework::to_wide(WINDOW_CLASS_NAME);
    unsafe {
        let wc = WNDCLASSW {
            style: windows::Win32::UI::WindowsAndMessaging::WNDCLASS_STYLES(0),
            lpfnWndProc: Some(styles_wndproc),
            cbClsExtra: 0, cbWndExtra: 0, hInstance: instance.into(),
            hIcon: windows::Win32::UI::WindowsAndMessaging::HICON(std::ptr::null_mut()),
            hCursor: LoadCursorW(None, IDC_ARROW).expect("LoadCursorW"),
            hbrBackground: windows::Win32::Graphics::Gdi::HBRUSH(GetSysColorBrush(COLOR_BTNFACE).0),
            lpszMenuName: PCWSTR::null(), lpszClassName: PCWSTR(class_w.as_ptr()),
        };
        let _ = RegisterClassW(&wc);
    }
}

fn create_styles_controls(hwnd: HWND, instance: windows::Win32::Foundation::HINSTANCE) {
    let static_class = framework::to_wide("STATIC");
    let edit_class = framework::to_wide("EDIT");
    let button_class = framework::to_wide("BUTTON");
    let listbox_class = framework::to_wide("LISTBOX");
    let combobox_class = framework::to_wide("COMBOBOX");

    // Style list (left)
    framework::control(hwnd, instance, &static_class, "&Styles:", 0, 12, 10, 160, 18, 0);
    // Real bug fixed: missing LBS_NOTIFY (0x0001) meant this listbox never
    // sent LBN_SELCHANGE, so the selchange handler below never ran - same
    // class of bug as preferences.rs's category list.
    framework::control(hwnd, instance, &listbox_class, "",
        windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0 | 0x0001 | 0x0080 | windows::Win32::UI::WindowsAndMessaging::WS_BORDER.0 | 0x200000,
        12, 30, 160, 380, ST_ID_STYLE_LIST);
    framework::control(hwnd, instance, &button_class, "&New", framework::PUSHBUTTON_STYLE, 12, 418, 50, 24, ST_ID_NEW_BTN);
    framework::control(hwnd, instance, &button_class, "&Delete", framework::PUSHBUTTON_STYLE, 68, 418, 50, 24, ST_ID_DELETE_BTN);

    // Style editor (right)
    let x = 184;
    framework::control(hwnd, instance, &static_class, "Style na&me:", 0, x, 10, 80, 18, 0);
    framework::control(hwnd, instance, &edit_class, "", framework::EDIT_STYLE, x, 30, 200, 22, ST_ID_NAME_BOX);
    framework::control(hwnd, instance, &static_class, "T&ype:", 0, x + 210, 10, 80, 18, 0);
    let type_combo = framework::control(hwnd, instance, &combobox_class, "",
        windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0 | 0x0003 /* CBS_DROPDOWNLIST */,
        x + 210, 30, 120, 200, ST_ID_TYPE_COMBO);
    populate_combo(type_combo, &["Paragraph", "Character"]);

    framework::control(hwnd, instance, &static_class, "Bas&ed on:", 0, x, 60, 80, 18, 0);
    framework::control(hwnd, instance, &combobox_class, "",
        windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0 | 0x0003 /* CBS_DROPDOWNLIST */,
        x, 80, 200, 200, ST_ID_BASED_ON_COMBO);

    framework::control(hwnd, instance, &static_class, "&Font:", 0, x, 110, 80, 18, 0);
    framework::control(hwnd, instance, &combobox_class, "",
        windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0 | 0x0002 /* CBS_DROPDOWN */,
        x, 130, 200, 200, ST_ID_FONT_COMBO);

    framework::control(hwnd, instance, &static_class, "Si&ze (pt):", 0, x, 160, 60, 18, 0);
    framework::control(hwnd, instance, &edit_class, "", framework::EDIT_STYLE, x, 180, 60, 22, ST_ID_SIZE_BOX);
    framework::control(hwnd, instance, &static_class, "&Colour:", 0, x + 80, 160, 60, 18, 0);
    framework::control(hwnd, instance, &edit_class, "", framework::EDIT_STYLE, x + 80, 180, 80, 22, ST_ID_COLOUR_BOX);

    framework::control(hwnd, instance, &button_class, "&Bold", framework::CHECKBOX_STYLE, x, 210, 60, 20, ST_ID_BOLD);
    framework::control(hwnd, instance, &button_class, "&Italic", framework::CHECKBOX_STYLE, x + 70, 210, 60, 20, ST_ID_ITALIC);
    framework::control(hwnd, instance, &button_class, "&Underline", framework::CHECKBOX_STYLE, x + 140, 210, 80, 20, ST_ID_UNDERLINE);

    framework::control(hwnd, instance, &static_class, "Ali&gnment:", 0, x, 240, 80, 18, 0);
    framework::control(hwnd, instance, &combobox_class, "",
        windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0 | 0x0003,
        x, 260, 200, 200, ST_ID_ALIGN_COMBO);
    populate_combo(get_dlg(hwnd, ST_ID_ALIGN_COMBO), &["(inherited)", "Left", "Center", "Right", "Justify"]);

    framework::control(hwnd, instance, &static_class, "Space bef&ore (twips):", 0, x, 290, 125, 18, 0);
    framework::control(hwnd, instance, &edit_class, "", framework::EDIT_STYLE, x, 310, 80, 22, ST_ID_SPACE_BEFORE_BOX);
    framework::control(hwnd, instance, &static_class, "Space af&ter (twips):", 0, x + 130, 290, 125, 18, 0);
    framework::control(hwnd, instance, &edit_class, "", framework::EDIT_STYLE, x + 130, 310, 80, 22, ST_ID_SPACE_AFTER_BOX);

    // Preview
    framework::control(hwnd, instance, &button_class, "Preview", framework::GROUPBOX_STYLE, x, 340, 340, 60, 0);
    framework::control(hwnd, instance, &static_class, "AaBbCcDdEeFf 123", 0, x + 8, 358, 320, 36, ST_ID_PREVIEW);

    // Bottom buttons
    framework::control(hwnd, instance, &button_class, "&Apply", framework::PUSHBUTTON_STYLE, 300, 418, 70, 24, ST_ID_APPLY_BTN);
    framework::control(hwnd, instance, &button_class, "OK", framework::PUSHBUTTON_STYLE, 378, 418, 60, 24, ST_ID_OK_BTN);
    framework::control(hwnd, instance, &button_class, "Cancel", framework::PUSHBUTTON_STYLE, 446, 418, 60, 24, ST_ID_CLOSE_BTN);
}

fn populate_styles(hwnd: HWND) {
    // Built-ins, then real custom styles from the DB - previously only
    // ever the built-in list, so nothing created via "New" could ever
    // show up again after the dialog was reopened.
    let mut styles = scanmaster_core::builtin_styles::all();
    if let Some(db) = crate::preferences_db_for_dialogs() {
        if let Ok(custom) = db.get_custom_styles() {
            styles.extend(custom);
        }
    }
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, LB_RESETCONTENT, LB_ADDSTRING};
        if let Ok(list) = GetDlgItem(Some(hwnd), ST_ID_STYLE_LIST) {
            let _ = SendMessageW(list, LB_RESETCONTENT, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(0)));
            for s in &styles {
                let wide = framework::to_wide(&s.name);
                let _ = SendMessageW(list, LB_ADDSTRING, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(wide.as_ptr() as isize)));
            }
        }
        // Populate Based On combo with the same list
        if let Ok(combo) = GetDlgItem(Some(hwnd), ST_ID_BASED_ON_COMBO) {
            let _ = SendMessageW(combo, windows::Win32::UI::WindowsAndMessaging::CB_RESETCONTENT, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(0)));
            let wide = framework::to_wide("(none)");
            let _ = SendMessageW(combo, windows::Win32::UI::WindowsAndMessaging::CB_ADDSTRING, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(wide.as_ptr() as isize)));
            for s in &styles {
                let wide = framework::to_wide(&s.name);
                let _ = SendMessageW(combo, windows::Win32::UI::WindowsAndMessaging::CB_ADDSTRING, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(wide.as_ptr() as isize)));
            }
        }
    }
    CURRENT_STYLES.with(|c| *c.borrow_mut() = styles);
}

fn is_builtin_style_name(name: &str) -> bool {
    scanmaster_core::builtin_styles::all().iter().any(|s| s.name.eq_ignore_ascii_case(name))
}

fn select_style_in_list(hwnd: HWND, name: &str) {
    let index = CURRENT_STYLES.with(|c| c.borrow().iter().position(|s| s.name.eq_ignore_ascii_case(name)));
    if let Some(index) = index {
        unsafe {
            use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, LB_SETCURSEL};
            if let Ok(list) = GetDlgItem(Some(hwnd), ST_ID_STYLE_LIST) {
                let _ = SendMessageW(list, LB_SETCURSEL, Some(windows::Win32::Foundation::WPARAM(index)), Some(windows::Win32::Foundation::LPARAM(0)));
            }
        }
        load_style_into_editor(hwnd, index);
    }
}

/// Loads a style's full properties into every editor field - real gap
/// closed here (previously selecting a style only ever set the Name box;
/// every other field - font, size, colour, bold/italic/underline,
/// alignment, spacing - stayed whatever was last typed, so the dialog
/// never actually showed what a style WAS).
fn load_style_into_editor(hwnd: HWND, index: usize) {
    let Some(style) = CURRENT_STYLES.with(|c| c.borrow().get(index).cloned()) else { return };
    set_text(hwnd, ST_ID_NAME_BOX, &style.name);
    let character = crate::char_styles::is_character(&style);
    select_combo_text(get_dlg(hwnd, ST_ID_TYPE_COMBO), if character { "Character" } else { "Paragraph" });
    // A built-in style keeps its type.
    framework::set_enabled(hwnd, ST_ID_TYPE_COMBO, !is_builtin_style_name(&style.name));
    update_type_enablement(hwnd);
    select_combo_text(get_dlg(hwnd, ST_ID_BASED_ON_COMBO), style.based_on.as_deref().unwrap_or("(none)"));
    framework::set_control_text(get_dlg(hwnd, ST_ID_FONT_COMBO), style.font_face.as_deref().unwrap_or(""));
    set_text(hwnd, ST_ID_SIZE_BOX, &style.font_size.map(|hp| format!("{:.1}", hp as f32 / 2.0)).unwrap_or_default());
    set_text(hwnd, ST_ID_COLOUR_BOX, style.colour.as_deref().unwrap_or(""));
    framework::set_checked(get_dlg(hwnd, ST_ID_BOLD), style.bold.unwrap_or(false));
    framework::set_checked(get_dlg(hwnd, ST_ID_ITALIC), style.italic.unwrap_or(false));
    framework::set_checked(get_dlg(hwnd, ST_ID_UNDERLINE), style.underline.unwrap_or(false));
    let align_label = match style.alignment.as_deref() {
        Some("left") => "Left", Some("center") => "Center", Some("right") => "Right", Some("justify") => "Justify",
        _ => "(inherited)",
    };
    select_combo_text(get_dlg(hwnd, ST_ID_ALIGN_COMBO), align_label);
    set_text(hwnd, ST_ID_SPACE_BEFORE_BOX, &style.space_before.map(|v| v.to_string()).unwrap_or_default());
    set_text(hwnd, ST_ID_SPACE_AFTER_BOX, &style.space_after.map(|v| v.to_string()).unwrap_or_default());
}

/// Alignment and spacing belong to paragraphs: off for a character style.
fn update_type_enablement(hwnd: HWND) {
    let paragraph = framework::get_control_text(get_dlg(hwnd, ST_ID_TYPE_COMBO)) != "Character";
    for id in [ST_ID_ALIGN_COMBO, ST_ID_SPACE_BEFORE_BOX, ST_ID_SPACE_AFTER_BOX] {
        framework::set_enabled(hwnd, id, paragraph);
    }
}

fn select_combo_text(combo: HWND, text: &str) {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::SendMessageW;
        let wide = framework::to_wide(text);
        let _ = SendMessageW(combo, CB_SELECTSTRING, Some(windows::Win32::Foundation::WPARAM(usize::MAX)), Some(windows::Win32::Foundation::LPARAM(wide.as_ptr() as isize)));
    }
}

fn populate_combo(combo: HWND, items: &[&str]) {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{SendMessageW, CB_ADDSTRING};
        for item in items {
            let wide = framework::to_wide(item);
            let _ = SendMessageW(combo, CB_ADDSTRING, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(wide.as_ptr() as isize)));
        }
    }
}

fn get_dlg(hwnd: HWND, id: i32) -> HWND {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::GetDlgItem;
        GetDlgItem(Some(hwnd), id).unwrap_or(HWND(std::ptr::null_mut()))
    }
}

unsafe extern "system" fn styles_wndproc(
    hwnd: HWND, msg: u32,
    wparam: windows::Win32::Foundation::WPARAM,
    lparam: windows::Win32::Foundation::LPARAM,
) -> windows::Win32::Foundation::LRESULT {
    match msg {
        WM_CLOSE => { framework::hide_dialog(hwnd); windows::Win32::Foundation::LRESULT(0) }
        WM_KEYDOWN if wparam.0 as u16 == VK_ESCAPE.0 as u16 => { framework::hide_dialog(hwnd); windows::Win32::Foundation::LRESULT(0) }
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as i32;
            let code = ((wparam.0 >> 16) & 0xFFFF) as u16;
            match id {
                ST_ID_CLOSE_BTN => framework::hide_dialog(hwnd),
                ST_ID_OK_BTN => { apply_style(hwnd); framework::hide_dialog(hwnd); }
                ST_ID_APPLY_BTN => { apply_style(hwnd); }
                ST_ID_NEW_BTN => do_new_style(hwnd),
                ST_ID_DELETE_BTN => do_delete_style(hwnd),
                ST_ID_TYPE_COMBO if code == 1 /* CBN_SELCHANGE */ => update_type_enablement(hwnd),
                ST_ID_STYLE_LIST if code == 1 /* LBN_SELCHANGE */ => {
                    // Real gap closed here (previously only the Name box
                    // was populated on selection) - load every field.
                    unsafe {
                        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, LB_GETCURSEL};
                        if let Ok(list) = GetDlgItem(Some(hwnd), ST_ID_STYLE_LIST) {
                            let sel = SendMessageW(list, LB_GETCURSEL, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(0))).0;
                            if sel >= 0 {
                                load_style_into_editor(hwnd, sel as usize);
                            }
                        }
                    }
                }
                _ => {}
            }
            windows::Win32::Foundation::LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

/// Real gap closed here (user-reported: "let's do the custom styles
/// now"): previously this only ever called `set_selection_paragraph_
/// style_name`, which is a silent no-op for anything but Normal/
/// Heading 1-9 (RichEdit's TOM has no real named-style API - see
/// `RichEditBridge::apply_style_formatting`'s own doc comment). Now
/// reads every editor field (not just the list selection - a user may
/// have just edited them) into a real `Style`, applies it as direct
/// formatting via `apply_style_formatting`, and - unless the name
/// matches a built-in, which stays read-only - persists it to the DB so
/// it survives closing this dialog and reopening the document later.
fn apply_style(hwnd: HWND) {
    let name = framework::get_control_text(get_dlg(hwnd, ST_ID_NAME_BOX)).trim().to_string();
    if name.is_empty() { return; }
    let style = read_style_from_editor(hwnd, &name);

    // A character style goes on the selected text, a paragraph style on the
    // paragraph.
    if crate::char_styles::is_character(&style) {
        crate::with_active_editor(|editor| crate::char_styles::apply(editor, &style));
    } else {
        crate::with_active_editor(|editor| editor.apply_style_formatting(&style));
    }

    if !is_builtin_style_name(&name) {
        if let Some(db) = crate::preferences_db_for_dialogs() {
            let _ = db.upsert_custom_style(&style);
        }
        populate_styles(hwnd);
        select_style_in_list(hwnd, &name);
    }
}

fn read_style_from_editor(hwnd: HWND, name: &str) -> scanmaster_core::dom::Style {
    let based_on_text = framework::get_control_text(get_dlg(hwnd, ST_ID_BASED_ON_COMBO));
    let based_on = if based_on_text.is_empty() || based_on_text == "(none)" { None } else { Some(based_on_text) };
    let font_face = {
        let t = framework::get_control_text(get_dlg(hwnd, ST_ID_FONT_COMBO));
        if t.is_empty() { None } else { Some(t) }
    };
    let font_size = framework::get_control_text(get_dlg(hwnd, ST_ID_SIZE_BOX))
        .trim().parse::<f32>().ok().map(|pts| (pts * 2.0).round() as i32);
    let colour = {
        let t = framework::get_control_text(get_dlg(hwnd, ST_ID_COLOUR_BOX));
        if t.is_empty() { None } else { Some(t) }
    };
    let alignment = match framework::get_control_text(get_dlg(hwnd, ST_ID_ALIGN_COMBO)).to_lowercase().as_str() {
        "left" => Some("left".to_string()),
        "center" => Some("center".to_string()),
        "right" => Some("right".to_string()),
        "justify" => Some("justify".to_string()),
        _ => None,
    };
    let space_before = framework::get_control_text(get_dlg(hwnd, ST_ID_SPACE_BEFORE_BOX)).trim().parse::<i32>().ok();
    let space_after = framework::get_control_text(get_dlg(hwnd, ST_ID_SPACE_AFTER_BOX)).trim().parse::<i32>().ok();

    let character = framework::get_control_text(get_dlg(hwnd, ST_ID_TYPE_COMBO)) == "Character";
    let (alignment, space_before, space_after) = if character { (None, None, None) } else { (alignment, space_before, space_after) };
    scanmaster_core::dom::Style {
        name: name.to_string(),
        style_type: if character { "character".to_string() } else { "paragraph".to_string() },
        based_on,
        font_face,
        font_size,
        colour,
        bold: Some(framework::is_checked(get_dlg(hwnd, ST_ID_BOLD))),
        italic: Some(framework::is_checked(get_dlg(hwnd, ST_ID_ITALIC))),
        underline: Some(framework::is_checked(get_dlg(hwnd, ST_ID_UNDERLINE))),
        alignment,
        space_before,
        space_after,
        ..Default::default()
    }
}

/// Real gap closed here: the "New" button had NO handler at all - it
/// created nothing, since a `WM_COMMAND` for `ST_ID_NEW_BTN` fell
/// through the wndproc's `_ => {}` arm unnoticed.
fn do_new_style(hwnd: HWND) {
    let Some(name) = crate::show_input_dialog(hwnd, "Style name:", "New Style", "") else { return };
    let name = name.trim().to_string();
    if name.is_empty() { return; }
    let exists = CURRENT_STYLES.with(|c| c.borrow().iter().any(|s| s.name.eq_ignore_ascii_case(&name)));
    if exists {
        message_box_ok(hwnd, &format!("A style named \"{name}\" already exists."), "New Style");
        return;
    }
    let new_style = scanmaster_core::dom::Style { name: name.clone(), ..Default::default() };
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, LB_ADDSTRING, LB_SETCURSEL};
        if let Ok(list) = GetDlgItem(Some(hwnd), ST_ID_STYLE_LIST) {
            let wide = framework::to_wide(&name);
            let idx = SendMessageW(list, LB_ADDSTRING, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(wide.as_ptr() as isize))).0;
            if idx >= 0 {
                let _ = SendMessageW(list, LB_SETCURSEL, Some(windows::Win32::Foundation::WPARAM(idx as usize)), Some(windows::Win32::Foundation::LPARAM(0)));
            }
        }
    }
    CURRENT_STYLES.with(|c| c.borrow_mut().push(new_style));
    // Reset the editor to plain defaults for the new (as-yet-unsaved)
    // style rather than showing whatever the last-selected style left
    // behind, then focus the name box so it's immediately editable.
    set_text(hwnd, ST_ID_NAME_BOX, &name);
    select_combo_text(get_dlg(hwnd, ST_ID_TYPE_COMBO), "Paragraph");
    framework::set_enabled(hwnd, ST_ID_TYPE_COMBO, true);
    update_type_enablement(hwnd);
    select_combo_text(get_dlg(hwnd, ST_ID_BASED_ON_COMBO), "(none)");
    framework::set_control_text(get_dlg(hwnd, ST_ID_FONT_COMBO), "");
    set_text(hwnd, ST_ID_SIZE_BOX, "");
    set_text(hwnd, ST_ID_COLOUR_BOX, "");
    framework::set_checked(get_dlg(hwnd, ST_ID_BOLD), false);
    framework::set_checked(get_dlg(hwnd, ST_ID_ITALIC), false);
    framework::set_checked(get_dlg(hwnd, ST_ID_UNDERLINE), false);
    select_combo_text(get_dlg(hwnd, ST_ID_ALIGN_COMBO), "(inherited)");
    set_text(hwnd, ST_ID_SPACE_BEFORE_BOX, "");
    set_text(hwnd, ST_ID_SPACE_AFTER_BOX, "");
    unsafe { let _ = windows::Win32::UI::Input::KeyboardAndMouse::SetFocus(Some(get_dlg(hwnd, ST_ID_NAME_BOX))); }
}

/// Real gap closed here: the "Delete" button also had no handler at
/// all. Built-in styles stay protected, matching the same rule C#'s own
/// `DeleteStyleFromPane` enforces.
fn do_delete_style(hwnd: HWND) {
    let name = get_selected_list_text(hwnd, ST_ID_STYLE_LIST);
    if name.is_empty() { return; }
    if is_builtin_style_name(&name) {
        message_box_ok(hwnd, &format!("The built-in style \"{name}\" cannot be deleted."), "Delete Style");
        return;
    }
    if !confirm_yes_no(hwnd, &format!("Delete the style \"{name}\"?"), "Delete Style") {
        return;
    }
    if let Some(db) = crate::preferences_db_for_dialogs() {
        let _ = db.delete_custom_style(&name);
    }
    populate_styles(hwnd);
}

fn message_box_ok(hwnd: HWND, text: &str, title: &str) {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_OK};
        let text_w = framework::to_wide(text);
        let title_w = framework::to_wide(title);
        let _ = MessageBoxW(Some(hwnd), PCWSTR(text_w.as_ptr()), PCWSTR(title_w.as_ptr()), MB_OK);
    }
}

fn confirm_yes_no(hwnd: HWND, text: &str, title: &str) -> bool {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_YESNO, MB_ICONQUESTION, IDYES};
        let text_w = framework::to_wide(text);
        let title_w = framework::to_wide(title);
        MessageBoxW(Some(hwnd), PCWSTR(text_w.as_ptr()), PCWSTR(title_w.as_ptr()), MB_YESNO | MB_ICONQUESTION) == IDYES
    }
}

fn get_selected_list_text(hwnd: HWND, id: i32) -> String {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, LB_GETCURSEL, LB_GETTEXT};
        if let Ok(list) = GetDlgItem(Some(hwnd), id) {
            let sel = SendMessageW(list, LB_GETCURSEL, Some(windows::Win32::Foundation::WPARAM(0)), Some(windows::Win32::Foundation::LPARAM(0))).0 as i32;
            if sel >= 0 {
                let mut buf = [0u16; 256];
                let len = SendMessageW(list, LB_GETTEXT, Some(windows::Win32::Foundation::WPARAM(sel as usize)), Some(windows::Win32::Foundation::LPARAM(buf.as_mut_ptr() as isize))).0 as usize;
                return String::from_utf16_lossy(&buf[..len]);
            }
        }
    }
    String::new()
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