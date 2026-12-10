//! File > NIMAS Book Details: what the NIMAC has to be told about a NIMAS book and only the person making it
//! knows (see `scanmaster_core::nimas`). The values are kept with the document. "Check" lists what is still
//! missing.

use std::cell::Cell;

use scanmaster_core::{nimas, Document, NimasDetails};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{COLOR_BTNFACE, GetSysColorBrush};
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetDlgItem, IsDialogMessageW, LoadCursorW, RegisterClassW, SendMessageW, ShowWindow, CB_ADDSTRING,
    CB_GETCURSEL, CB_SETCURSEL, CW_USEDEFAULT, IDC_ARROW, MSG, SW_SHOW, WM_CLOSE, WM_COMMAND, WM_KEYDOWN, WNDCLASSW, WS_CAPTION,
    WS_EX_CONTROLPARENT, WS_EX_DLGMODALFRAME, WS_POPUPWINDOW, WS_SYSMENU, WS_TABSTOP, WS_VSCROLL,
};

use super::framework;

pub(crate) const WINDOW_CLASS_NAME: &str = "ScanMasterNimasDetailsDialogClass";
const WINDOW_TITLE: &str = "NIMAS Book Details";

const ID_TITLE: i32 = 7301;
const ID_AUTHORS: i32 = 7302;
const ID_EDITORS: i32 = 7303;
const ID_ILLUSTRATORS: i32 = 7304;
const ID_PUBLISHER: i32 = 7305;
const ID_ISBN: i32 = 7306;
const ID_OTHER_ISBNS: i32 = 7307;
const ID_LANGUAGE: i32 = 7308;
const ID_SUBJECT: i32 = 7309; // and the two after it
const ID_PUBLICATION_YEAR: i32 = 7312;
const ID_COPYRIGHT_YEAR: i32 = 7313;
const ID_EDITION: i32 = 7314;
const ID_STATE: i32 = 7315;
const ID_SERIES: i32 = 7316;
const ID_CONTENT_TYPE: i32 = 7317;
const ID_INCOMPLETE: i32 = 7318;
const ID_TITLE_PAGES: i32 = 7319;
const ID_FRONT_PAGES: i32 = 7320;
const ID_FIRST_NUMBER: i32 = 7321;
const ID_BACK_PAGE: i32 = 7322;
const ID_PAGINATION: i32 = 7323;
const ID_NOTE: i32 = 7324;
const ID_SUPPLEMENT: i32 = 7325;
const ID_RIGHTS: i32 = 7326;
const ID_CHECK: i32 = 7327;
const ID_GRADE: i32 = 7340; // and the thirteen after it
const ID_OK: i32 = 1;
const ID_CANCEL: i32 = 2;

thread_local! {
    static DIALOG: Cell<Option<HWND>> = const { Cell::new(None) };
    static OWNER: Cell<Option<HWND>> = const { Cell::new(None) };
}

pub(crate) fn show_nimas_details_dialog(owner: HWND) {
    OWNER.with(|c| c.set(Some(owner)));
    let hwnd = ensure_dialog();
    load(hwnd);
    framework::place_dialog(hwnd);
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
    }
    framework::focus_first_control(hwnd);
}

pub(crate) fn route_nimas_details_is_dialog_message(msg: &MSG) -> bool {
    DIALOG.with(|c| c.get().map(|h| unsafe { IsDialogMessageW(h, msg).as_bool() }).unwrap_or(false))
}

fn ensure_dialog() -> HWND {
    if let Some(h) = DIALOG.with(Cell::get) {
        return h;
    }
    let instance = framework::module_handle();
    let class = framework::to_wide(WINDOW_CLASS_NAME);
    unsafe {
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: instance.into(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            hbrBackground: windows::Win32::Graphics::Gdi::HBRUSH(GetSysColorBrush(COLOR_BTNFACE).0),
            lpszClassName: PCWSTR(class.as_ptr()),
            ..Default::default()
        };
        let _ = RegisterClassW(&wc);
    }
    let title = framework::to_wide(WINDOW_TITLE);
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_DLGMODALFRAME | WS_EX_CONTROLPARENT,
            PCWSTR(class.as_ptr()),
            PCWSTR(title.as_ptr()),
            WS_CAPTION | WS_SYSMENU | WS_POPUPWINDOW,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            870,
            612,
            OWNER.with(Cell::get),
            None,
            Some(instance),
            None,
        )
        .expect("CreateWindowExW(NIMAS details)")
    };
    let static_class = framework::to_wide("STATIC");
    let edit_class = framework::to_wide("EDIT");
    let button_class = framework::to_wide("BUTTON");
    let combo_class = framework::to_wide("COMBOBOX");
    let combo_style = WS_TABSTOP.0 | WS_VSCROLL.0 | 0x0003; // CBS_DROPDOWNLIST
    // Each box straight after its label (screen readers name it from that).
    let label = |text: &str, x: i32, y: i32| {
        framework::control(hwnd, instance, &static_class, text, 0, x, y + 3, 168, 18, 0);
    };
    let edit = |id: i32, x: i32, y: i32| {
        framework::control(hwnd, instance, &edit_class, "", framework::EDIT_STYLE, x + 172, y, 246, 22, id);
    };
    let combo = |id: i32, x: i32, y: i32, items: &[&str]| {
        let box_ = framework::control(hwnd, instance, &combo_class, "", combo_style, x + 172, y, 246, 260, id);
        for text in items {
            let wide = framework::to_wide(text);
            unsafe {
                let _ = SendMessageW(box_, CB_ADDSTRING, Some(WPARAM(0)), Some(LPARAM(wide.as_ptr() as isize)));
            }
        }
    };

    let left = 12;
    let mut y = 10;
    for (text, id) in [
        ("&Title:", ID_TITLE),
        ("&Authors:", ID_AUTHORS),
        ("&Editors:", ID_EDITORS),
        ("I&llustrators:", ID_ILLUSTRATORS),
        ("&Publisher (imprint):", ID_PUBLISHER),
        ("&ISBN, 13 digits:", ID_ISBN),
        ("Ot&her ISBNs:", ID_OTHER_ISBNS),
        ("Lan&guage (such as en):", ID_LANGUAGE),
    ] {
        label(text, left, y);
        edit(id, left, y);
        y += 29;
    }
    let subjects: Vec<&str> = std::iter::once("(none)").chain(nimas::SUBJECTS.iter().copied()).collect();
    for (i, text) in ["&Subject:", "Second subject:", "Third subject:"].into_iter().enumerate() {
        label(text, left, y);
        combo(ID_SUBJECT + i as i32, left, y, &subjects);
        y += 29;
    }
    for (text, id) in [
        ("Publication &year:", ID_PUBLICATION_YEAR),
        ("&Copyright year:", ID_COPYRIGHT_YEAR),
        ("Edition (such as 2nd ed.):", ID_EDITION),
        ("State edition:", ID_STATE),
        ("Series (up to two):", ID_SERIES),
    ] {
        label(text, left, y);
        edit(id, left, y);
        y += 29;
    }

    let right = 440;
    let mut y = 10;
    label("Conte&nt type:", right, y);
    let types: Vec<&str> = std::iter::once("(choose)").chain(nimas::CONTENT_TYPES).collect();
    combo(ID_CONTENT_TYPE, right, y, &types);
    y += 29;
    framework::control(hwnd, instance, &button_class, "Only the pages given to st&udents (incomplete)", framework::CHECKBOX_STYLE, right, y, 418, 20, ID_INCOMPLETE);
    y += 25;
    framework::control(hwnd, instance, &static_class, "Grade levels (up to seven):", 0, right, y, 418, 18, 0);
    y += 20;
    for (i, grade) in nimas::GRADES.iter().enumerate() {
        // Named in full, so each is clear on its own.
        let (column, row) = ((i / 7) as i32, (i % 7) as i32);
        framework::control(hwnd, instance, &button_class, grade, framework::CHECKBOX_STYLE, right + 8 + column * 200, y + row * 20, 190, 20, ID_GRADE + i as i32);
    }
    y += 7 * 20 + 6;
    for (text, id) in [
        ("Title and copy&right pages:", ID_TITLE_PAGES),
        ("&Front matter pages (i, ii):", ID_FRONT_PAGES),
        ("First page nu&mber after:", ID_FIRST_NUMBER),
        ("&Back matter starts on page:", ID_BACK_PAGE),
        ("Printe&d pagination:", ID_PAGINATION),
        ("Publisher's n&ote:", ID_NOTE),
        ("Added to the rights:", ID_SUPPLEMENT),
    ] {
        label(text, right, y);
        edit(id, right, y);
        y += 29;
    }

    framework::control(hwnd, instance, &static_class, "Rights statement the NIMAC requires:", 0, left, 478, 168, 36, 0);
    // A read-only box lets Tab pass already (`control` sees to it).
    framework::control(hwnd, instance, &edit_class, "", framework::MULTILINE_READONLY_STYLE, left + 172, 478, 674, 62, ID_RIGHTS);
    framework::control(hwnd, instance, &button_class, "Chec&k what is missing", framework::PUSHBUTTON_STYLE, left, 550, 180, 26, ID_CHECK);
    framework::control(hwnd, instance, &button_class, "OK", framework::DEFAULT_PUSHBUTTON_STYLE, 658, 550, 90, 26, ID_OK);
    framework::control(hwnd, instance, &button_class, "Cancel", framework::PUSHBUTTON_STYLE, 756, 550, 100, 26, ID_CANCEL);
    DIALOG.with(|c| c.set(Some(hwnd)));
    hwnd
}

fn item(hwnd: HWND, id: i32) -> HWND {
    unsafe { GetDlgItem(Some(hwnd), id).unwrap_or_default() }
}

fn set(hwnd: HWND, id: i32, text: &str) {
    framework::set_control_text(item(hwnd, id), text);
}

fn get(hwnd: HWND, id: i32) -> String {
    framework::get_control_text(item(hwnd, id)).trim().to_string()
}

fn select(hwnd: HWND, id: i32, index: usize) {
    unsafe {
        let _ = SendMessageW(item(hwnd, id), CB_SETCURSEL, Some(WPARAM(index)), Some(LPARAM(0)));
    }
}

fn selected(hwnd: HWND, id: i32) -> usize {
    unsafe { SendMessageW(item(hwnd, id), CB_GETCURSEL, Some(WPARAM(0)), Some(LPARAM(0))).0.max(0) as usize }
}

/// The document as the details window sees it: its pages from the editor, the rest as kept with the tab.
fn current_document() -> Document {
    let mut doc = crate::with_active_editor(|e| e.extract_document()).map(|(d, images)| Document { image_data: images, ..d }).unwrap_or_default();
    if let Some(kept) = crate::with_active_tab(|t| t.document.clone()).flatten() {
        crate::merge_document_metadata(&mut doc, &kept);
    }
    doc
}

fn number(v: u32) -> String {
    if v == 0 { String::new() } else { v.to_string() }
}

fn load(hwnd: HWND) {
    let doc = crate::with_active_tab(|t| t.document.clone()).flatten().unwrap_or_default();
    let m = &doc.metadata;
    let d = nimas::prefill(&doc);
    for (id, value) in [
        (ID_TITLE, &m.title),
        (ID_AUTHORS, &m.author),
        (ID_EDITORS, &d.editors),
        (ID_ILLUSTRATORS, &d.illustrators),
        (ID_PUBLISHER, &m.publisher),
        (ID_ISBN, &m.isbn),
        (ID_OTHER_ISBNS, &d.other_isbns),
        (ID_LANGUAGE, &m.lang),
        (ID_PUBLICATION_YEAR, &d.publication_year),
        (ID_COPYRIGHT_YEAR, &d.copyright_year),
        (ID_EDITION, &d.edition),
        (ID_STATE, &d.state_edition),
        (ID_SERIES, &d.series),
        (ID_TITLE_PAGES, &d.title_pages),
        (ID_PAGINATION, &d.pagination),
        (ID_NOTE, &d.publisher_note),
        (ID_SUPPLEMENT, &d.rights_supplement),
    ] {
        set(hwnd, id, value);
    }
    set(hwnd, ID_FRONT_PAGES, &d.front_pages.to_string());
    set(hwnd, ID_FIRST_NUMBER, &number(d.first_page_number));
    set(hwnd, ID_BACK_PAGE, &number(d.back_matter_page));
    let subjects = nimas::list(&d.subjects);
    for i in 0..3 {
        let index = subjects.get(i).and_then(|s| nimas::SUBJECTS.iter().position(|x| x == s)).map_or(0, |p| p + 1);
        select(hwnd, ID_SUBJECT + i as i32, index);
    }
    select(hwnd, ID_CONTENT_TYPE, nimas::CONTENT_TYPES.iter().position(|t| *t == d.content_type).map_or(0, |p| p + 1));
    framework::set_checked(item(hwnd, ID_INCOMPLETE), d.incomplete);
    let grades = nimas::list(&d.grades);
    for (i, grade) in nimas::GRADES.iter().enumerate() {
        framework::set_checked(item(hwnd, ID_GRADE + i as i32), grades.iter().any(|g| g == grade));
    }
    set(hwnd, ID_RIGHTS, nimas::RIGHTS);
}

/// What the window now says, put into `doc`.
fn apply(hwnd: HWND, doc: &mut Document) {
    let m = &mut doc.metadata;
    m.title = get(hwnd, ID_TITLE);
    m.author = get(hwnd, ID_AUTHORS);
    m.publisher = get(hwnd, ID_PUBLISHER);
    m.isbn = get(hwnd, ID_ISBN);
    let lang = get(hwnd, ID_LANGUAGE);
    if !lang.is_empty() {
        m.lang = lang;
    }
    let subjects: Vec<&str> = (0..3).filter_map(|i| selected(hwnd, ID_SUBJECT + i).checked_sub(1).and_then(|n| nimas::SUBJECTS.get(n)).copied()).collect();
    let grades: Vec<&str> = nimas::GRADES.iter().enumerate().filter(|(i, _)| framework::is_checked(item(hwnd, ID_GRADE + *i as i32))).map(|(_, g)| *g).collect();
    let numeric = |id: i32| get(hwnd, id).parse::<u32>().unwrap_or(0);
    m.nimas = NimasDetails {
        editors: get(hwnd, ID_EDITORS),
        illustrators: get(hwnd, ID_ILLUSTRATORS),
        other_isbns: get(hwnd, ID_OTHER_ISBNS),
        subjects: subjects.join("; "),
        publication_year: get(hwnd, ID_PUBLICATION_YEAR),
        copyright_year: get(hwnd, ID_COPYRIGHT_YEAR),
        edition: get(hwnd, ID_EDITION),
        grades: grades.join("; "),
        state_edition: get(hwnd, ID_STATE),
        content_type: selected(hwnd, ID_CONTENT_TYPE).checked_sub(1).and_then(|n| nimas::CONTENT_TYPES.get(n)).copied().unwrap_or_default().to_string(),
        incomplete: framework::is_checked(item(hwnd, ID_INCOMPLETE)),
        publisher_note: get(hwnd, ID_NOTE),
        series: get(hwnd, ID_SERIES),
        pagination: get(hwnd, ID_PAGINATION),
        rights_supplement: get(hwnd, ID_SUPPLEMENT),
        title_pages: get(hwnd, ID_TITLE_PAGES),
        front_pages: numeric(ID_FRONT_PAGES),
        back_matter_page: numeric(ID_BACK_PAGE),
        first_page_number: numeric(ID_FIRST_NUMBER),
    };
}

fn check(hwnd: HWND) {
    let mut doc = current_document();
    apply(hwnd, &mut doc);
    let missing = nimas::missing(&doc);
    let warnings = nimas::warnings(&doc);
    let mut text = if missing.is_empty() {
        "Nothing is missing. Save as a NIMAS book to make the submission file.".to_string()
    } else {
        format!("Still missing:\n{}", missing.join("\n"))
    };
    if !warnings.is_empty() {
        text.push_str(&format!("\n\nCheck before submitting:\n{}", warnings.iter().take(10).cloned().collect::<Vec<_>>().join("\n")));
        if warnings.len() > 10 {
            text.push_str(&format!("\nand {} more.", warnings.len() - 10));
        }
    }
    let _ = crate::show_message_box(hwnd, &text, WINDOW_TITLE);
}

fn do_ok(hwnd: HWND) {
    let changed = crate::with_active_tab_mut(|t| {
        let doc = t.document.get_or_insert_with(Default::default);
        let before = doc.metadata.clone();
        apply(hwnd, doc);
        doc.metadata != before
    })
    .unwrap_or(false);
    if changed {
        crate::with_active_editor(|e| e.mark_dirty());
    }
    framework::hide_dialog(hwnd);
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_CLOSE => {
            framework::hide_dialog(hwnd);
            LRESULT(0)
        }
        WM_KEYDOWN if wparam.0 as u16 == VK_ESCAPE.0 => {
            framework::hide_dialog(hwnd);
            LRESULT(0)
        }
        WM_COMMAND => {
            match (wparam.0 & 0xFFFF) as i32 {
                ID_OK => do_ok(hwnd),
                ID_CANCEL => framework::hide_dialog(hwnd),
                ID_CHECK => check(hwnd),
                _ => {}
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}
