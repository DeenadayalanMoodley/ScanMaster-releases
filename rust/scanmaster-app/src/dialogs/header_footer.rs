//! Header and Footer dialog (Insert > Header and Footer): the headers and
//! footers printed on every page, on even and odd pages separately, on the
//! first page, or on one page only - with their formatting (fonts, sizes,
//! bold, italic, colour, alignment) and the fields {PAGE}, {PAGES}, {DATE}
//! and {TITLE}, which are filled in when printing.
//!
//! The header and footer boxes are rich-edit controls, so formatting is
//! typed the usual way (Ctrl+B, Ctrl+I, Ctrl+U; Ctrl+L, Ctrl+E, Ctrl+R to
//! align) or set with Font… and Align; what's in them is read back run by
//! run (`RichEditBridge::formatted_blocks`), and printing lays it out with
//! the same control (`printing::Headers`), so it prints as it looks here.

use std::cell::{Cell, RefCell};
use std::sync::Arc;

use scanmaster_core::{Block, HeaderFooter, Page};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{GetSysColorBrush, COLOR_BTNFACE};
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, IsDialogMessageW, LoadCursorW, RegisterClassW, SendMessageW, SetWindowLongPtrW, SetWindowPos, ShowWindow,
    CW_USEDEFAULT, GWLP_ID, GWL_EXSTYLE, GWL_STYLE, IDC_ARROW, MSG, SWP_FRAMECHANGED, SWP_NOZORDER, SW_SHOW, WINDOW_STYLE, WM_CLOSE, WM_COMMAND,
    WM_KEYDOWN, WNDCLASSW, WS_BORDER, WS_CAPTION, WS_EX_CLIENTEDGE, WS_EX_CONTROLPARENT, WS_EX_DLGMODALFRAME, WS_POPUPWINDOW, WS_SYSMENU,
    WS_TABSTOP,
};

use super::framework;
use crate::richedit_bridge::RichEditBridge;

pub(crate) const WINDOW_CLASS_NAME: &str = "ScanMasterHeaderFooterDialogClass";
pub(crate) const WINDOW_TITLE: &str = "Header and Footer";

const ID_SHOW_FOR: i32 = 6710;
const ID_DIFFERENT_EVEN: i32 = 6711;
const ID_DIFFERENT_FIRST: i32 = 6712;
const ID_OWN: i32 = 6713;
const ID_HEADER: i32 = 6714;
const ID_FOOTER: i32 = 6715;
const ID_PAGE_NUMBER: i32 = 6716;
const ID_PAGE_COUNT: i32 = 6717;
const ID_DATE: i32 = 6718;
const ID_TITLE: i32 = 6719;
const ID_FONT: i32 = 6720;
const ID_ALIGN: i32 = 6721;
const ID_HEADER_DISTANCE: i32 = 6722;
const ID_FOOTER_DISTANCE: i32 = 6723;
const ID_OK: i32 = 1;
const ID_CANCEL: i32 = 2;

/// Which header and footer the boxes show.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Target {
    All,
    Even,
    First,
    Page,
}

/// The dialog's working copy.
#[derive(Clone)]
pub(crate) struct Edit {
    pub header_footer: HeaderFooter,
    /// The page the cursor is on (0-based) and its own header and footer.
    pub page_index: usize,
    pub page_own: bool,
    pub page_header: Vec<Block>,
    pub page_footer: Vec<Block>,
}

thread_local! {
    static DIALOG: RefCell<Option<HWND>> = const { RefCell::new(None) };
    static WORK: RefCell<Option<Edit>> = const { RefCell::new(None) };
    static TARGET: Cell<Target> = const { Cell::new(Target::All) };
    /// The combo's items, in order.
    static TARGETS: RefCell<Vec<Target>> = const { RefCell::new(Vec::new()) };
    static EDITORS: RefCell<Option<(Arc<RichEditBridge>, Arc<RichEditBridge>)>> = const { RefCell::new(None) };
    /// The box Font…, Align and the Insert buttons work on (ID_HEADER or ID_FOOTER).
    static LAST_BOX: Cell<i32> = const { Cell::new(ID_HEADER) };
    static RESULT: RefCell<Option<Edit>> = const { RefCell::new(None) };
    static DONE: Cell<bool> = const { Cell::new(false) };
}

/// Shows the dialog (modal). Returns the edited copy on OK.
pub(crate) fn show_header_footer_dialog(hwnd_owner: HWND, edit: Edit) -> Option<Edit> {
    let hwnd = ensure_dialog(hwnd_owner);
    RESULT.with(|c| *c.borrow_mut() = None);
    DONE.with(|c| c.set(false));
    framework::set_checked(item(hwnd, ID_DIFFERENT_EVEN), edit.header_footer.different_even);
    framework::set_checked(item(hwnd, ID_DIFFERENT_FIRST), edit.header_footer.different_first);
    framework::set_control_text(item(hwnd, ID_HEADER_DISTANCE), &cm(edit.header_footer.header_distance));
    framework::set_control_text(item(hwnd, ID_FOOTER_DISTANCE), &cm(edit.header_footer.footer_distance));
    let start = if edit.page_own { Target::Page } else { Target::All };
    WORK.with(|w| *w.borrow_mut() = Some(edit));
    TARGET.with(|t| t.set(start));
    rebuild_targets(hwnd);
    LAST_BOX.with(|c| c.set(ID_HEADER));
    framework::place_dialog(hwnd);
    // After placing: that sets the dialog font on every control, which a
    // rich-edit box applies to all its text, wiping its formatting.
    load_target(hwnd);
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
    }
    framework::focus_first_control(hwnd);
    unsafe {
        use windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
        use windows::Win32::UI::WindowsAndMessaging::{DispatchMessageW, GetMessageW, IsChild, TranslateMessage};
        let _ = EnableWindow(hwnd_owner, false);
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            if (msg.hwnd == hwnd || IsChild(hwnd, msg.hwnd).as_bool()) && IsDialogMessageW(hwnd, &mut msg).as_bool() {
                if DONE.with(Cell::get) {
                    break;
                }
                continue;
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
            if DONE.with(Cell::get) {
                break;
            }
        }
        let _ = EnableWindow(hwnd_owner, true);
        framework::hide_dialog(hwnd);
    }
    RESULT.with(|c| c.borrow_mut().take())
}

fn cm(twips: i32) -> String {
    format!("{:.2}", twips as f64 / 566.93)
}

fn twips_from_cm(text: &str, fallback: i32) -> i32 {
    text.trim().replace(',', ".").parse::<f64>().ok().filter(|v| (0.0..=10.0).contains(v)).map_or(fallback, |v| (v * 566.93).round() as i32)
}

fn item(hwnd: HWND, id: i32) -> HWND {
    unsafe { windows::Win32::UI::WindowsAndMessaging::GetDlgItem(Some(hwnd), id).unwrap_or_default() }
}

fn editors() -> Option<(Arc<RichEditBridge>, Arc<RichEditBridge>)> {
    EDITORS.with(|e| e.borrow().clone())
}

fn ensure_dialog(owner: HWND) -> HWND {
    DIALOG.with(|cell| {
        if let Some(hwnd) = *cell.borrow() {
            return hwnd;
        }
        let instance = framework::module_handle();
        let class_w = framework::to_wide(WINDOW_CLASS_NAME);
        let title_w = framework::to_wide(WINDOW_TITLE);
        unsafe {
            let wc = WNDCLASSW {
                lpfnWndProc: Some(wndproc),
                hInstance: instance,
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                hbrBackground: GetSysColorBrush(COLOR_BTNFACE),
                lpszClassName: PCWSTR(class_w.as_ptr()),
                ..Default::default()
            };
            let _ = RegisterClassW(&wc);
        }
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_DLGMODALFRAME | WS_EX_CONTROLPARENT,
                PCWSTR(class_w.as_ptr()),
                PCWSTR(title_w.as_ptr()),
                WS_CAPTION | WS_SYSMENU | WS_POPUPWINDOW | WINDOW_STYLE(0),
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                600,
                560,
                Some(owner),
                None,
                Some(instance),
                None,
            )
            .expect("CreateWindowExW(header footer) failed")
        };
        create_controls(hwnd, instance);
        *cell.borrow_mut() = Some(hwnd);
        hwnd
    })
}

/// A rich-edit box for header or footer text, placed and given its ID.
fn rich_box(hwnd: HWND, id: i32, x: i32, y: i32, w: i32, h: i32) -> Option<Arc<RichEditBridge>> {
    let bridge = Arc::new(unsafe { RichEditBridge::create(hwnd) }.ok()?);
    let edit = bridge.hwnd();
    unsafe {
        let style = windows::Win32::UI::WindowsAndMessaging::GetWindowLongPtrW(edit, GWL_STYLE);
        SetWindowLongPtrW(edit, GWL_STYLE, style | (WS_TABSTOP.0 | WS_BORDER.0) as isize);
        SetWindowLongPtrW(edit, GWL_EXSTYLE, WS_EX_CLIENTEDGE.0 as isize);
        SetWindowLongPtrW(edit, GWLP_ID, id as isize);
        let _ = SetWindowPos(
            edit,
            None,
            framework::dpi_scale(hwnd, x),
            framework::dpi_scale(hwnd, y),
            framework::dpi_scale(hwnd, w),
            framework::dpi_scale(hwnd, h),
            SWP_NOZORDER | SWP_FRAMECHANGED,
        );
    }
    // Tab moves on; Enter still starts a new line.
    framework::release_tab_keep_enter(edit);
    Some(bridge)
}

fn create_controls(hwnd: HWND, instance: windows::Win32::Foundation::HINSTANCE) {
    let static_class = framework::to_wide("STATIC");
    let edit_class = framework::to_wide("EDIT");
    let button_class = framework::to_wide("BUTTON");
    let combo_class = framework::to_wide("COMBOBOX");
    let combo_style = WS_TABSTOP.0 | 0x0003 /* CBS_DROPDOWNLIST */;
    framework::control(hwnd, instance, &static_class, "&Show for:", 0, 12, 15, 70, 18, 0);
    framework::control(hwnd, instance, &combo_class, "", combo_style, 86, 12, 250, 200, ID_SHOW_FOR);
    framework::control(hwnd, instance, &button_class, "Different &even and odd pages", framework::CHECKBOX_STYLE, 12, 44, 260, 20, ID_DIFFERENT_EVEN);
    framework::control(hwnd, instance, &button_class, "Different &first page", framework::CHECKBOX_STYLE, 290, 44, 200, 20, ID_DIFFERENT_FIRST);
    framework::control(hwnd, instance, &button_class, "This page has its &own header and footer", framework::CHECKBOX_STYLE, 12, 68, 400, 20, ID_OWN);

    framework::control(hwnd, instance, &static_class, "&Header:", 0, 12, 98, 200, 18, 0);
    let header = rich_box(hwnd, ID_HEADER, 12, 118, 560, 80);
    framework::control(hwnd, instance, &static_class, "Foo&ter:", 0, 12, 208, 200, 18, 0);
    let footer = rich_box(hwnd, ID_FOOTER, 12, 228, 560, 80);
    if let (Some(h), Some(f)) = (header, footer) {
        EDITORS.with(|e| *e.borrow_mut() = Some((h, f)));
    }

    framework::control(hwnd, instance, &button_class, "Insert page &number", framework::PUSHBUTTON_STYLE, 12, 318, 135, 24, ID_PAGE_NUMBER);
    framework::control(hwnd, instance, &button_class, "Insert page &count", framework::PUSHBUTTON_STYLE, 153, 318, 125, 24, ID_PAGE_COUNT);
    framework::control(hwnd, instance, &button_class, "Insert &date", framework::PUSHBUTTON_STYLE, 284, 318, 95, 24, ID_DATE);
    framework::control(hwnd, instance, &button_class, "Insert t&itle", framework::PUSHBUTTON_STYLE, 385, 318, 95, 24, ID_TITLE);
    framework::control(hwnd, instance, &button_class, "Fo&nt…", framework::PUSHBUTTON_STYLE, 12, 350, 80, 24, ID_FONT);
    framework::control(hwnd, instance, &static_class, "A&lign:", 0, 104, 354, 45, 18, 0);
    let align = framework::control(hwnd, instance, &combo_class, "", combo_style, 152, 350, 110, 200, ID_ALIGN);
    for text in ["Left", "Centre", "Right"] {
        let w = framework::to_wide(text);
        unsafe {
            SendMessageW(align, 0x0143 /* CB_ADDSTRING */, Some(WPARAM(0)), Some(LPARAM(w.as_ptr() as isize)));
        }
    }

    framework::control(hwnd, instance, &static_class, "Header from top of page (c&m):", 0, 12, 392, 210, 18, 0);
    framework::control(hwnd, instance, &edit_class, "", framework::EDIT_STYLE, 226, 389, 60, 22, ID_HEADER_DISTANCE);
    framework::control(hwnd, instance, &static_class, "Footer from &bottom of page (cm):", 0, 300, 392, 210, 18, 0);
    framework::control(hwnd, instance, &edit_class, "", framework::EDIT_STYLE, 512, 389, 60, 22, ID_FOOTER_DISTANCE);
    framework::control(
        hwnd,
        instance,
        &static_class,
        "Bold Ctrl+B, italic Ctrl+I, underline Ctrl+U; align left, centre or right with Ctrl+L, Ctrl+E, Ctrl+R. Fields are filled in when printing.",
        0,
        12,
        420,
        560,
        36,
        0,
    );
    framework::control(hwnd, instance, &button_class, "OK", framework::DEFAULT_PUSHBUTTON_STYLE, 412, 464, 75, 26, ID_OK);
    framework::control(hwnd, instance, &button_class, "Cancel", framework::PUSHBUTTON_STYLE, 497, 464, 75, 26, ID_CANCEL);
}

fn target_label(t: Target, edit: &Edit) -> String {
    match t {
        Target::All if edit.header_footer.different_even => "Odd pages".into(),
        Target::All => "All pages".into(),
        Target::Even => "Even pages".into(),
        Target::First => "First page".into(),
        Target::Page => format!("This page only (page {})", edit.page_index + 1),
    }
}

/// Refills the "Show for" list from the check boxes, keeping the choice.
fn rebuild_targets(hwnd: HWND) {
    let Some(edit) = WORK.with(|w| w.borrow().clone()) else { return };
    let mut targets = vec![Target::All];
    if edit.header_footer.different_even {
        targets.push(Target::Even);
    }
    if edit.header_footer.different_first {
        targets.push(Target::First);
    }
    targets.push(Target::Page);
    let combo = item(hwnd, ID_SHOW_FOR);
    unsafe {
        SendMessageW(combo, 0x014B /* CB_RESETCONTENT */, None, None);
        for t in &targets {
            let w = framework::to_wide(&target_label(*t, &edit));
            SendMessageW(combo, 0x0143, Some(WPARAM(0)), Some(LPARAM(w.as_ptr() as isize)));
        }
    }
    let mut current = TARGET.with(Cell::get);
    if !targets.contains(&current) {
        current = Target::All;
        TARGET.with(|t| t.set(current));
    }
    let index = targets.iter().position(|t| *t == current).unwrap_or(0);
    unsafe {
        SendMessageW(combo, 0x014E /* CB_SETCURSEL */, Some(WPARAM(index)), None);
    }
    TARGETS.with(|t| *t.borrow_mut() = targets);
}

fn blocks_for(edit: &Edit, t: Target) -> (Vec<Block>, Vec<Block>) {
    let hf = &edit.header_footer;
    match t {
        Target::All => (hf.header.clone(), hf.footer.clone()),
        Target::Even => (hf.even_header.clone(), hf.even_footer.clone()),
        Target::First => (hf.first_header.clone(), hf.first_footer.clone()),
        Target::Page => (edit.page_header.clone(), edit.page_footer.clone()),
    }
}

fn load_box(bridge: &RichEditBridge, blocks: Vec<Block>) {
    bridge.load_pages(&[Page { blocks, ..Default::default() }], None);
}

/// Shows the chosen target's header and footer in the boxes.
fn load_target(hwnd: HWND) {
    let Some(edit) = WORK.with(|w| w.borrow().clone()) else { return };
    let target = TARGET.with(Cell::get);
    let Some((header, footer)) = editors() else { return };
    // A page without its own shows what it gets from the document, greyed.
    let own = edit.page_own;
    let (h, f) = if target == Target::Page && !own { blocks_for(&edit, Target::All) } else { blocks_for(&edit, target) };
    load_box(&header, h);
    load_box(&footer, f);
    let editable = target != Target::Page || own;
    framework::set_checked(item(hwnd, ID_OWN), own);
    framework::enable_control(item(hwnd, ID_OWN), target == Target::Page);
    for id in [ID_HEADER, ID_FOOTER, ID_PAGE_NUMBER, ID_PAGE_COUNT, ID_DATE, ID_TITLE, ID_FONT, ID_ALIGN] {
        framework::enable_control(item(hwnd, id), editable);
    }
}

/// Keeps what's in the boxes for the target they show.
fn stash() {
    let target = TARGET.with(Cell::get);
    let Some((header, footer)) = editors() else { return };
    WORK.with(|w| {
        let mut w = w.borrow_mut();
        let Some(edit) = w.as_mut() else { return };
        if target == Target::Page && !edit.page_own {
            return;
        }
        let (h, f) = (header.formatted_blocks(), footer.formatted_blocks());
        let hf = &mut edit.header_footer;
        match target {
            Target::All => (hf.header, hf.footer) = (h, f),
            Target::Even => (hf.even_header, hf.even_footer) = (h, f),
            Target::First => (hf.first_header, hf.first_footer) = (h, f),
            Target::Page => (edit.page_header, edit.page_footer) = (h, f),
        }
    });
}

fn last_box() -> Option<Arc<RichEditBridge>> {
    let (header, footer) = editors()?;
    Some(if LAST_BOX.with(Cell::get) == ID_FOOTER { footer } else { header })
}

/// Puts a field at the cursor in the last box used, and goes back there.
fn insert_field(hwnd: HWND, field: &str) {
    let Some(bridge) = last_box() else { return };
    bridge.insert_text_at_caret(field);
    framework::focus_control(hwnd, LAST_BOX.with(Cell::get));
}

fn choose_font(hwnd: HWND) {
    use windows::Win32::Graphics::Gdi::LOGFONTW;
    use windows::Win32::UI::Controls::Dialogs::{ChooseFontW, CF_EFFECTS, CF_INITTOLOGFONTSTRUCT, CF_SCREENFONTS, CHOOSEFONTW};
    let Some(bridge) = last_box() else { return };
    let (face, size) = bridge.get_selection_font_name_and_size();
    let fmt = bridge.get_selection_formatting();
    let mut lf = LOGFONTW::default();
    for (i, c) in face.encode_utf16().take(31).enumerate() {
        lf.lfFaceName[i] = c;
    }
    let dpi = 96;
    lf.lfHeight = -((size * dpi as f32 / 72.0).round() as i32);
    lf.lfWeight = if fmt.bold == Some(true) { 700 } else { 400 };
    lf.lfItalic = u8::from(fmt.italic == Some(true));
    lf.lfUnderline = u8::from(fmt.underline == Some(true));
    lf.lfStrikeOut = u8::from(fmt.strikethrough == Some(true));
    let mut cf = CHOOSEFONTW {
        lStructSize: std::mem::size_of::<CHOOSEFONTW>() as u32,
        hwndOwner: hwnd,
        lpLogFont: &mut lf,
        Flags: CF_SCREENFONTS | CF_EFFECTS | CF_INITTOLOGFONTSTRUCT,
        ..Default::default()
    };
    if !unsafe { ChooseFontW(&mut cf) }.as_bool() {
        framework::focus_control(hwnd, LAST_BOX.with(Cell::get));
        return;
    }
    let name = String::from_utf16_lossy(&lf.lfFaceName[..lf.lfFaceName.iter().position(|&c| c == 0).unwrap_or(32)]);
    bridge.set_selection_font_family(&name);
    bridge.set_selection_font_size(cf.iPointSize as f32 / 10.0);
    bridge.set_selection_bold(lf.lfWeight >= 600);
    bridge.set_selection_italic(lf.lfItalic != 0);
    bridge.set_selection_underline(lf.lfUnderline != 0);
    bridge.set_selection_strikethrough(lf.lfStrikeOut != 0);
    // COLORREF 0x00BBGGRR -> 0xRRGGBB.
    let c = cf.rgbColors.0 as i32;
    bridge.set_selection_foreground_color(((c & 0xFF) << 16) | (c & 0xFF00) | ((c >> 16) & 0xFF));
    framework::focus_control(hwnd, LAST_BOX.with(Cell::get));
}

fn on_ok(hwnd: HWND) {
    stash();
    let header_distance = framework::get_control_text(item(hwnd, ID_HEADER_DISTANCE));
    let footer_distance = framework::get_control_text(item(hwnd, ID_FOOTER_DISTANCE));
    WORK.with(|w| {
        if let Some(edit) = w.borrow_mut().as_mut() {
            let hf = &mut edit.header_footer;
            hf.header_distance = twips_from_cm(&header_distance, hf.header_distance);
            hf.footer_distance = twips_from_cm(&footer_distance, hf.footer_distance);
        }
    });
    RESULT.with(|r| *r.borrow_mut() = WORK.with(|w| w.borrow().clone()));
    DONE.with(|c| c.set(true));
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_CLOSE => {
            DONE.with(|c| c.set(true));
            LRESULT(0)
        }
        WM_KEYDOWN if wparam.0 as u16 == VK_ESCAPE.0 => {
            DONE.with(|c| c.set(true));
            LRESULT(0)
        }
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as i32;
            let code = ((wparam.0 >> 16) & 0xFFFF) as u32;
            match id {
                ID_CANCEL => DONE.with(|c| c.set(true)),
                ID_OK => on_ok(hwnd),
                // EN_SETFOCUS: remember which box the tools work on.
                ID_HEADER | ID_FOOTER if code == 0x0100 => LAST_BOX.with(|c| c.set(id)),
                ID_SHOW_FOR if code == 1 /* CBN_SELCHANGE */ => {
                    stash();
                    let index = unsafe { SendMessageW(item(hwnd, ID_SHOW_FOR), 0x0147 /* CB_GETCURSEL */, None, None).0 };
                    if let Some(t) = TARGETS.with(|t| t.borrow().get(index.max(0) as usize).copied()) {
                        TARGET.with(|c| c.set(t));
                    }
                    load_target(hwnd);
                }
                ID_DIFFERENT_EVEN | ID_DIFFERENT_FIRST => {
                    stash();
                    let on = framework::is_checked(item(hwnd, id));
                    WORK.with(|w| {
                        if let Some(edit) = w.borrow_mut().as_mut() {
                            if id == ID_DIFFERENT_EVEN {
                                edit.header_footer.different_even = on;
                            } else {
                                edit.header_footer.different_first = on;
                            }
                        }
                    });
                    rebuild_targets(hwnd);
                    load_target(hwnd);
                }
                ID_OWN => {
                    let on = framework::is_checked(item(hwnd, ID_OWN));
                    if !on {
                        stash();
                    }
                    WORK.with(|w| {
                        if let Some(edit) = w.borrow_mut().as_mut() {
                            if on && !edit.page_own && edit.page_header.is_empty() && edit.page_footer.is_empty() {
                                // Start from what the page had.
                                let (h, f) = blocks_for(edit, Target::All);
                                edit.page_header = h;
                                edit.page_footer = f;
                            }
                            edit.page_own = on;
                            if !on {
                                edit.page_header.clear();
                                edit.page_footer.clear();
                            }
                        }
                    });
                    load_target(hwnd);
                }
                ID_PAGE_NUMBER => insert_field(hwnd, "{PAGE}"),
                ID_PAGE_COUNT => insert_field(hwnd, "{PAGES}"),
                ID_DATE => insert_field(hwnd, "{DATE}"),
                ID_TITLE => insert_field(hwnd, "{TITLE}"),
                ID_FONT => choose_font(hwnd),
                ID_ALIGN if code == 1 => {
                    let index = unsafe { SendMessageW(item(hwnd, ID_ALIGN), 0x0147, None, None).0 };
                    if let Some(bridge) = last_box() {
                        bridge.set_selection_alignment(match index {
                            1 => "center",
                            2 => "right",
                            _ => "left",
                        });
                    }
                }
                _ => {}
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use scanmaster_core::Run;

    fn bridge() -> (HWND, Arc<RichEditBridge>) {
        use windows::core::w;
        use windows::Win32::UI::WindowsAndMessaging::WS_POPUP;
        let holder = unsafe { CreateWindowExW(Default::default(), w!("STATIC"), w!(""), WS_POPUP, 0, 0, 600, 200, None, None, Some(framework::module_handle()), None) }.unwrap();
        (holder, Arc::new(unsafe { RichEditBridge::create(holder) }.unwrap()))
    }

    #[test]
    fn boxes_keep_each_contents_formatting_when_switched() {
        let (_holder, b) = bridge();
        let odd = vec![Block { runs: vec![Run { text: "Odd header".into(), bold: true, font_face: Some("Georgia".into()), font_size: Some(32), ..Default::default() }], alignment: "center".into(), ..Default::default() }];
        let even = vec![Block { runs: vec![Run { text: "Even".into(), italic: true, font_size: Some(28), colour: Some("#0000C0".into()), ..Default::default() }], alignment: "right".into(), ..Default::default() }];
        for round in 0..2 {
            load_box(&b, odd.clone());
            let got = b.formatted_blocks();
            let r = &got[0].runs[0];
            assert!(r.bold && !r.italic && r.font_face.as_deref() == Some("Georgia") && r.font_size == Some(32) && r.colour.is_none() && got[0].alignment == "center", "round {round}: {got:?}");
            load_box(&b, even.clone());
            let got = b.formatted_blocks();
            let r = &got[0].runs[0];
            assert!(!r.bold && r.italic && r.font_size == Some(28) && r.colour.as_deref() == Some("#0000C0") && got[0].alignment == "right", "round {round}: {got:?}");
        }
    }
}
