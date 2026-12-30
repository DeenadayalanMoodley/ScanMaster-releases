//! Insert > Explore Equation: the parts of an equation as a tree you move through.
//!
//! The equation is shown as a standard Windows tree: the whole equation at the top, and under it its parts
//! (for a fraction, the numerator and the denominator; for a sum, its terms), and under each part the
//! parts inside it, down to the symbols. Up and Down move between the parts that are showing, Right goes
//! into a part (and Left comes back out), Home and End go to the first and last. Each part is read the way
//! MathCAT says it (the speech style and verbosity of Preferences > Speech > Mathematics), and the braille of
//! the part under the cursor is in the box below.
//!
//! It is a tree, and not keys inside the document, because a screen reader speaks the character at the
//! cursor every time an arrow key is pressed in the document, and the cursor does not move while an equation
//! is explored, so NVDA said the same symbol again and again whatever part you had moved to. A tree is a
//! control a screen reader already knows how to read: it says each part, which level it is on, and how many
//! parts there are at that level.

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{COLOR_BTNFACE, GetSysColorBrush};
use windows::Win32::UI::Controls::{
    HTREEITEM, NMHDR, NMTREEVIEWW, TVE_EXPAND, TVGN_CARET, TVIF_PARAM, TVIF_TEXT, TVINSERTSTRUCTW, TVINSERTSTRUCTW_0, TVITEMW, TVI_LAST, TVM_EXPAND,
    TVM_INSERTITEMW, TVM_SELECTITEM, TVN_SELCHANGEDW,
};
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetDlgItem, IsDialogMessageW, LoadCursorW, RegisterClassW, SendMessageW, SetWindowTextW, ShowWindow, CW_USEDEFAULT,
    IDC_ARROW, MSG, SW_SHOW, WINDOW_STYLE, WM_CLOSE, WM_COMMAND, WM_KEYDOWN, WM_NOTIFY, WNDCLASSW, WS_BORDER, WS_CAPTION, WS_EX_CONTROLPARENT,
    WS_EX_DLGMODALFRAME, WS_POPUPWINDOW, WS_SYSMENU, WS_TABSTOP,
};

use super::framework;
use crate::math_speech::ExploreNode;

const WINDOW_CLASS_NAME: &str = "ScanMasterEquationExplorerClass";
const WINDOW_TITLE: &str = "Explore Equation";

const ID_TREE_LABEL: i32 = 6300;
const ID_TREE: i32 = 6301;
const ID_BRAILLE_LABEL: i32 = 6302;
const ID_BRAILLE: i32 = 6303;
const ID_HELP: i32 = 6304;
const ID_CLOSE: i32 = 2;

thread_local! {
    static DIALOG: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
    static OWNER: std::cell::RefCell<Option<HWND>> = const { std::cell::RefCell::new(None) };
    /// The braille of each item, by the number kept in the item.
    static BRAILLE: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Shows the parts of `mathml` to explore.
pub(crate) fn show_equation_explorer(owner: HWND, mathml: &str) {
    let tree = match crate::math_speech::explore_tree(mathml) {
        Ok(t) => t,
        Err(e) => {
            crate::announce_for_screen_reader(format!("The equation can't be explored: {e}"));
            return;
        }
    };
    OWNER.with(|c| *c.borrow_mut() = Some(owner));
    let hwnd = ensure_dialog();
    fill_tree(hwnd, &tree);
    framework::place_dialog(hwnd);
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
    }
    framework::focus_control(hwnd, ID_TREE);
}

pub(crate) fn route_equation_explorer_is_dialog_message(msg: &MSG) -> bool {
    DIALOG.with(|c| c.borrow().map(|h| unsafe { IsDialogMessageW(h, msg).as_bool() }).unwrap_or(false))
}

fn ensure_dialog() -> HWND {
    DIALOG.with(|cell| {
        if let Some(hwnd) = *cell.borrow() {
            return hwnd;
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
                WS_CAPTION | WS_SYSMENU | WS_POPUPWINDOW | WINDOW_STYLE(0),
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                600,
                470,
                OWNER.with(|c| *c.borrow()),
                None,
                Some(instance),
                None,
            )
            .expect("CreateWindowExW(equation explorer) failed")
        };
        let static_class = framework::to_wide("STATIC");
        let tree_class = framework::to_wide("SysTreeView32");
        let edit_class = framework::to_wide("EDIT");
        let button_class = framework::to_wide("BUTTON");
        // Created in tab order, each label just before what it names.
        framework::control(hwnd, instance, &static_class, "&Parts of the equation:", 0, 12, 10, 560, 18, ID_TREE_LABEL);
        framework::control(
            hwnd,
            instance,
            &tree_class,
            "",
            WS_TABSTOP.0 | WS_BORDER.0 | 0x0001 /* TVS_HASBUTTONS */ | 0x0002 /* TVS_HASLINES */ | 0x0004 /* TVS_LINESATROOT */ | 0x0020 /* TVS_SHOWSELALWAYS */,
            12,
            30,
            560,
            250,
            ID_TREE,
        );
        framework::control(hwnd, instance, &static_class, "B&raille of the part:", 0, 12, 292, 560, 18, ID_BRAILLE_LABEL);
        framework::control(hwnd, instance, &edit_class, "", framework::EDIT_STYLE | 0x0800 /* ES_READONLY */, 12, 312, 560, 24, ID_BRAILLE);
        framework::control(
            hwnd,
            instance,
            &static_class,
            "Up and Down move between the parts, Right goes into a part and Left comes back out. Home and End go to the first and last. Escape closes.",
            0,
            12,
            346,
            560,
            36,
            ID_HELP,
        );
        framework::control(hwnd, instance, &button_class, "Close", framework::DEFAULT_PUSHBUTTON_STYLE, 482, 392, 90, 26, ID_CLOSE);
        *cell.borrow_mut() = Some(hwnd);
        hwnd
    })
}

/// Puts `node` (and its parts) into the tree, under `parent`.
fn insert(tree: HWND, parent: HTREEITEM, node: &ExploreNode) -> HTREEITEM {
    let index = BRAILLE.with(|b| {
        let mut b = b.borrow_mut();
        b.push(node.braille.clone());
        b.len() - 1
    });
    let mut text = framework::to_wide(&node.label());
    let item = TVINSERTSTRUCTW {
        hParent: parent,
        hInsertAfter: TVI_LAST,
        Anonymous: TVINSERTSTRUCTW_0 {
            item: TVITEMW { mask: TVIF_TEXT | TVIF_PARAM, pszText: windows::core::PWSTR(text.as_mut_ptr()), lParam: LPARAM(index as isize), ..Default::default() },
        },
    };
    let handle = HTREEITEM(unsafe { SendMessageW(tree, TVM_INSERTITEMW, Some(WPARAM(0)), Some(LPARAM(&item as *const _ as isize))).0 });
    for child in &node.children {
        insert(tree, handle, child);
    }
    handle
}

fn fill_tree(hwnd: HWND, root: &ExploreNode) {
    let Ok(tree) = (unsafe { GetDlgItem(Some(hwnd), ID_TREE) }) else { return };
    unsafe {
        let _ = SendMessageW(tree, windows::Win32::UI::Controls::TVM_DELETEITEM, Some(WPARAM(0)), Some(LPARAM(0)));
    }
    BRAILLE.with(|b| b.borrow_mut().clear());
    // The whole equation, as the first item, labelled as such.
    let top = ExploreNode { role: Some("Equation"), ..root.clone() };
    let handle = insert(tree, HTREEITEM(0), &top);
    unsafe {
        // The equation's own parts are showing; the parts inside them are one Right away.
        let _ = SendMessageW(tree, TVM_EXPAND, Some(WPARAM(TVE_EXPAND.0 as usize)), Some(LPARAM(handle.0)));
        let _ = SendMessageW(tree, TVM_SELECTITEM, Some(WPARAM(TVGN_CARET as usize)), Some(LPARAM(handle.0)));
    }
    show_braille(hwnd, 0);
}

fn show_braille(hwnd: HWND, index: usize) {
    let text = BRAILLE.with(|b| b.borrow().get(index).cloned()).unwrap_or_default();
    unsafe {
        if let Ok(edit) = GetDlgItem(Some(hwnd), ID_BRAILLE) {
            let wide = framework::to_wide(&text);
            let _ = SetWindowTextW(edit, PCWSTR(wide.as_ptr()));
        }
    }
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
            // Escape (IDCANCEL), Enter (the Close button) and Close.
            if matches!((wparam.0 & 0xFFFF) as i32, ID_CLOSE | 1) {
                framework::hide_dialog(hwnd);
            }
            LRESULT(0)
        }
        WM_NOTIFY => {
            let header = lparam.0 as *const NMHDR;
            if !header.is_null() {
                let h = unsafe { &*header };
                if h.code == TVN_SELCHANGEDW && h.idFrom == ID_TREE as usize {
                    let nm = unsafe { &*(lparam.0 as *const NMTREEVIEWW) };
                    if nm.itemNew.lParam.0 >= 0 {
                        show_braille(hwnd, nm.itemNew.lParam.0 as usize);
                    }
                }
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn control_ids_are_all_different() {
        let ids = [ID_TREE_LABEL, ID_TREE, ID_BRAILLE_LABEL, ID_BRAILLE, ID_HELP, ID_CLOSE];
        let mut s = ids.to_vec();
        s.sort_unstable();
        s.dedup();
        assert_eq!(s.len(), ids.len());
    }

    #[test]
    fn a_part_is_labelled_with_its_place_where_it_has_one() {
        let part = ExploreNode { role: Some("Numerator"), spoken: "negative b".into(), ..Default::default() };
        assert_eq!(part.label(), "Numerator: negative b");
        assert_eq!(ExploreNode { spoken: "x".into(), ..Default::default() }.label(), "x");
    }
}

#[cfg(test)]
mod window_tests {
    use super::*;
    use windows::Win32::UI::Controls::{TVGN_CHILD, TVGN_NEXT, TVM_GETCOUNT, TVM_GETITEMW, TVM_GETNEXTITEM};

    fn part(role: Option<&'static str>, spoken: &str, braille: &str, children: Vec<ExploreNode>) -> ExploreNode {
        ExploreNode { role, spoken: spoken.into(), braille: braille.into(), children }
    }

    fn text_of(tree: HWND, item: isize) -> String {
        let mut buf = [0u16; 256];
        let mut tv = TVITEMW { mask: TVIF_TEXT, hItem: HTREEITEM(item), pszText: windows::core::PWSTR(buf.as_mut_ptr()), cchTextMax: 256, ..Default::default() };
        unsafe { SendMessageW(tree, TVM_GETITEMW, Some(WPARAM(0)), Some(LPARAM(&mut tv as *mut _ as isize))) };
        let len = buf.iter().position(|&c| c == 0).unwrap_or(0);
        String::from_utf16_lossy(&buf[..len])
    }

    /// The tree window really holds the parts, nested, with their labels, and starts on the whole equation.
    #[test]
    fn the_tree_holds_the_parts_nested_and_starts_on_the_equation() {
        let root = part(
            None,
            "x equals one half",
            "xb",
            vec![
                part(None, "x", "x", vec![]),
                part(None, "equals", "=", vec![]),
                part(None, "one half", "1/2", vec![part(Some("Numerator"), "1", "1", vec![]), part(Some("Denominator"), "2", "2", vec![])]),
            ],
        );
        let hwnd = ensure_dialog();
        fill_tree(hwnd, &root);
        let tree = unsafe { GetDlgItem(Some(hwnd), ID_TREE).unwrap() };
        assert_eq!(unsafe { SendMessageW(tree, TVM_GETCOUNT, None, None).0 }, 6, "the equation, three parts, and the fraction's two");
        let caret = unsafe { SendMessageW(tree, TVM_GETNEXTITEM, Some(WPARAM(TVGN_CARET as usize)), Some(LPARAM(0))).0 };
        assert_eq!(text_of(tree, caret), "Equation: x equals one half");
        let first = unsafe { SendMessageW(tree, TVM_GETNEXTITEM, Some(WPARAM(TVGN_CHILD as usize)), Some(LPARAM(caret))).0 };
        assert_eq!(text_of(tree, first), "x");
        let second = unsafe { SendMessageW(tree, TVM_GETNEXTITEM, Some(WPARAM(TVGN_NEXT as usize)), Some(LPARAM(first))).0 };
        let third = unsafe { SendMessageW(tree, TVM_GETNEXTITEM, Some(WPARAM(TVGN_NEXT as usize)), Some(LPARAM(second))).0 };
        assert_eq!(text_of(tree, third), "one half");
        let numerator = unsafe { SendMessageW(tree, TVM_GETNEXTITEM, Some(WPARAM(TVGN_CHILD as usize)), Some(LPARAM(third))).0 };
        assert_eq!(text_of(tree, numerator), "Numerator: 1");
        // The braille box shows the equation's own braille to start with.
        let braille = framework::get_control_text(unsafe { GetDlgItem(Some(hwnd), ID_BRAILLE).unwrap() });
        assert_eq!(braille, "xb");
        // Filling again replaces what was there.
        fill_tree(hwnd, &part(None, "y", "y", vec![]));
        assert_eq!(unsafe { SendMessageW(tree, TVM_GETCOUNT, None, None).0 }, 1);
    }
}
