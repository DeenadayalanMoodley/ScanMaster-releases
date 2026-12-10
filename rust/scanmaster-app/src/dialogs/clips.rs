//! Clips dialog (Tier 3 item 26 of `docs/plan-v2.22-phase1-dialogs.md`).
//!
//! Mirrors `legacy/ScanMaster.App/Dialogs/ClipsDialog.xaml.cs` — a clip
//! manager with search, category combo, clip list, name/category/
//! content edit fields, New/Save/Delete/Insert buttons. Uses
//! `clip_store::ClipStore` for the back end.

use std::cell::RefCell;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{COLOR_BTNFACE, GetSysColorBrush};
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, IsDialogMessageW, MSG, RegisterClassW, ShowWindow,
    CW_USEDEFAULT, IDC_ARROW, LoadCursorW, SW_SHOW, WINDOW_STYLE, WNDCLASSW, WM_CLOSE,
    WM_COMMAND, WM_KEYDOWN, WS_CAPTION, WS_EX_CONTROLPARENT, WS_EX_DLGMODALFRAME,
    WS_POPUPWINDOW, WS_SYSMENU,
};

use super::framework;
use crate::clip_store::{Clip, ClipStore};

pub(crate) const WINDOW_CLASS_NAME: &str = "ScanMasterClipsDialogClass";
pub(crate) const WINDOW_TITLE: &str = "Manage Clips";

pub(crate) const CL_ID_SEARCH_BOX: i32 = 5601;
pub(crate) const CL_ID_CATEGORY_COMBO: i32 = 5602;
pub(crate) const CL_ID_CLIP_LIST: i32 = 5603;
pub(crate) const CL_ID_NAME_BOX: i32 = 5604;
pub(crate) const CL_ID_CONTENT_BOX: i32 = 5605;
pub(crate) const CL_ID_NEW_BTN: i32 = 5606;
pub(crate) const CL_ID_SAVE_BTN: i32 = 5607;
pub(crate) const CL_ID_DELETE_BTN: i32 = 5608;
pub(crate) const CL_ID_INSERT_BTN: i32 = 5609;
pub(crate) const CL_ID_CLOSE_BTN: i32 = 2;

thread_local! {
    static DIALOG: RefCell<Option<HWND>> = const { RefCell::new(None) };
    static OWNER_HWND: RefCell<Option<HWND>> = const { RefCell::new(None) };
    static STORE: RefCell<Option<ClipStore>> = const { RefCell::new(None) };
    static SELECTED_ID: RefCell<Option<String>> = const { RefCell::new(None) };
}

pub(crate) fn show_clips_dialog(hwnd_owner: HWND) {
    OWNER_HWND.with(|cell| *cell.borrow_mut() = Some(hwnd_owner));
    let hwnd = ensure_dialog();
    init_store();
    refresh_list(hwnd);
    framework::place_dialog(hwnd);
    unsafe { let _ = ShowWindow(hwnd, SW_SHOW); }
    framework::focus_first_control(hwnd);
}

pub(crate) fn route_clips_is_dialog_message(msg: &MSG) -> bool {
    DIALOG.with(|cell| {
        cell.borrow().map(|hwnd| unsafe { IsDialogMessageW(hwnd, msg).as_bool() }).unwrap_or(false)
    })
}

fn init_store() {
    let data_dir = crate::app_paths_for_dialogs()
        .ok()
        .map(|p| std::path::PathBuf::from(&p.user_data_directory))
        .unwrap_or_else(|| std::env::temp_dir().join("scanmaster"));
    let _ = std::fs::create_dir_all(&data_dir);
    let store = ClipStore::new(&data_dir);
    STORE.with(|cell| *cell.borrow_mut() = Some(store));
}

fn ensure_dialog() -> HWND {
    DIALOG.with(|cell| {
        if let Some(hwnd) = *cell.borrow() { return hwnd; }
        let instance = framework::module_handle();
        register_clips_class(instance);
        let class_w = framework::to_wide(WINDOW_CLASS_NAME);
        let title_w = framework::to_wide(WINDOW_TITLE);
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_DLGMODALFRAME | WS_EX_CONTROLPARENT,
                PCWSTR(class_w.as_ptr()), PCWSTR(title_w.as_ptr()),
                WS_CAPTION | WS_SYSMENU | WS_POPUPWINDOW | WINDOW_STYLE(0),
                // Widened from 560 - a live screenshot showed the Category
                // combo's dropdown arrow (and the list/content boxes'
                // right edges) clipped against the window's real client
                // boundary, which sits a bit inside the outer window rect.
                CW_USEDEFAULT, CW_USEDEFAULT, 580, 500,
                OWNER_HWND.with(|c| c.borrow().clone()),
                None, Some(instance), None,
            ).expect("CreateWindowExW(clips) failed")
        };
        create_clips_controls(hwnd, instance);
        *cell.borrow_mut() = Some(hwnd);
        hwnd
    })
}

fn register_clips_class(instance: windows::Win32::Foundation::HINSTANCE) {
    let class_w = framework::to_wide(WINDOW_CLASS_NAME);
    unsafe {
        let wc = WNDCLASSW {
            style: windows::Win32::UI::WindowsAndMessaging::WNDCLASS_STYLES(0),
            lpfnWndProc: Some(clips_wndproc),
            cbClsExtra: 0, cbWndExtra: 0, hInstance: instance.into(),
            hIcon: windows::Win32::UI::WindowsAndMessaging::HICON(std::ptr::null_mut()),
            hCursor: LoadCursorW(None, IDC_ARROW).expect("LoadCursorW"),
            hbrBackground: windows::Win32::Graphics::Gdi::HBRUSH(GetSysColorBrush(COLOR_BTNFACE).0),
            lpszMenuName: PCWSTR::null(), lpszClassName: PCWSTR(class_w.as_ptr()),
        };
        let _ = RegisterClassW(&wc);
    }
}

fn create_clips_controls(hwnd: HWND, instance: windows::Win32::Foundation::HINSTANCE) {
    let static_class = framework::to_wide("STATIC");
    let edit_class = framework::to_wide("EDIT");
    let button_class = framework::to_wide("BUTTON");
    let listbox_class = framework::to_wide("LISTBOX");
    let combobox_class = framework::to_wide("COMBOBOX");

    // Search
    framework::control(hwnd, instance, &static_class, "&Search:", 0, 12, 10, 50, 18, 0);
    framework::control(hwnd, instance, &edit_class, "", framework::EDIT_STYLE, 66, 8, 200, 22, CL_ID_SEARCH_BOX);

    // Category
    framework::control(hwnd, instance, &static_class, "&Category:", 0, 280, 10, 60, 18, 0);
    framework::control(hwnd, instance, &combobox_class, "",
        windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0 | 0x0002 /* CBS_DROPDOWN */,
        346, 8, 200, 200, CL_ID_CATEGORY_COMBO);

    // Clip list
    framework::control(hwnd, instance, &static_class, "Clips:", 0, 12, 40, 200, 18, 0);
    // Real bug fixed: missing LBS_NOTIFY (0x0001) meant this listbox never
    // sent LBN_SELCHANGE, so the selchange handler below never ran - same
    // class of bug as preferences.rs's category list.
    framework::control(hwnd, instance, &listbox_class, "",
        windows::Win32::UI::WindowsAndMessaging::WS_TABSTOP.0 | 0x0001 | 0x0080 | windows::Win32::UI::WindowsAndMessaging::WS_BORDER.0 | 0x200000,
        12, 60, 534, 200, CL_ID_CLIP_LIST);

    // Name
    framework::control(hwnd, instance, &static_class, "&Name:", 0, 12, 270, 50, 18, 0);
    framework::control(hwnd, instance, &edit_class, "", framework::EDIT_STYLE, 66, 268, 480, 22, CL_ID_NAME_BOX);

    // Content
    framework::control(hwnd, instance, &static_class, "Con&tent:", 0, 12, 300, 60, 18, 0);
    framework::control(hwnd, instance, &edit_class, "",
        framework::MULTILINE_STYLE,
        12, 320, 534, 120, CL_ID_CONTENT_BOX);

    // Buttons
    framework::control(hwnd, instance, &button_class, "Ne&w", framework::PUSHBUTTON_STYLE, 12, 450, 70, 24, CL_ID_NEW_BTN);
    framework::control(hwnd, instance, &button_class, "Sa&ve", framework::PUSHBUTTON_STYLE, 90, 450, 70, 24, CL_ID_SAVE_BTN);
    framework::control(hwnd, instance, &button_class, "&Delete", framework::PUSHBUTTON_STYLE, 168, 450, 70, 24, CL_ID_DELETE_BTN);
    framework::control(hwnd, instance, &button_class, "&Insert", framework::PUSHBUTTON_STYLE, 246, 450, 70, 24, CL_ID_INSERT_BTN);
    framework::control(hwnd, instance, &button_class, "Close", framework::PUSHBUTTON_STYLE, 446, 450, 100, 24, CL_ID_CLOSE_BTN);
}

fn refresh_list(hwnd: HWND) {
    let filter = get_text(hwnd, CL_ID_SEARCH_BOX);
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, LB_RESETCONTENT, LB_ADDSTRING};
        if let Ok(list) = GetDlgItem(Some(hwnd), CL_ID_CLIP_LIST) {
            let _ = SendMessageW(list, LB_RESETCONTENT, Some(WPARAM(0)), Some(LPARAM(0)));
            STORE.with(|cell| {
                if let Some(store) = cell.borrow().as_ref() {
                    let clips: Vec<&Clip> = if filter.trim().is_empty() {
                        store.all().iter().collect()
                    } else {
                        store.search(filter.trim())
                    };
                    for clip in clips {
                        let display = format!("{}  [{}]", clip.name, clip.category);
                        let wide = framework::to_wide(&display);
                        let _ = SendMessageW(list, LB_ADDSTRING, Some(WPARAM(0)), Some(LPARAM(wide.as_ptr() as isize)));
                    }
                }
            });
        }
    }
}

/// Says so when a change could not be written to disk (it would be gone after a restart).
fn report_save_error(hwnd: HWND) {
    let error = STORE.with(|cell| cell.borrow_mut().as_mut().and_then(|s| s.take_save_error()));
    if let Some(error) = error {
        let _ = crate::show_message_box(hwnd, &format!("The clips could not be saved: {error}"), "Clips");
    }
}

unsafe extern "system" fn clips_wndproc(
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
                CL_ID_CLOSE_BTN => framework::hide_dialog(hwnd),
                CL_ID_NEW_BTN => {
                    // Create a new clip
                    STORE.with(|cell| {
                        if let Some(store) = cell.borrow_mut().as_mut() {
                            let clip = Clip {
                                id: uuid_like(),
                                name: "New Clip".to_string(),
                                category: "General".to_string(),
                                content: String::new(),
                                created: now_iso(),
                            };
                            store.add(clip);
                        }
                    });
                    refresh_list(hwnd);
                    report_save_error(hwnd);
                }
                CL_ID_SAVE_BTN => {
                    let name = get_text(hwnd, CL_ID_NAME_BOX);
                    let content = get_text(hwnd, CL_ID_CONTENT_BOX);
                    let category = get_combo_text(hwnd, CL_ID_CATEGORY_COMBO);
                    let category = if category.trim().is_empty() { "General".to_string() } else { category };
                    let id = SELECTED_ID.with(|c| c.borrow().clone());
                    if let Some(id) = id {
                        STORE.with(|cell| {
                            if let Some(store) = cell.borrow_mut().as_mut() {
                                if let Some(clip) = store.find_by_id(&id).cloned() {
                                    let updated = Clip {
                                        id: clip.id,
                                        name: if name.is_empty() { clip.name.clone() } else { name },
                                        category,
                                        content,
                                        created: clip.created,
                                    };
                                    store.update(updated);
                                }
                            }
                        });
                        refresh_list(hwnd);
                        report_save_error(hwnd);
                    }
                }
                CL_ID_DELETE_BTN => {
                    let id = SELECTED_ID.with(|c| c.borrow().clone());
                    if let Some(id) = id {
                        STORE.with(|cell| {
                            if let Some(store) = cell.borrow_mut().as_mut() {
                                store.remove(&id);
                            }
                        });
                        SELECTED_ID.with(|c| *c.borrow_mut() = None);
                        refresh_list(hwnd);
                        set_text(hwnd, CL_ID_NAME_BOX, "");
                        set_text(hwnd, CL_ID_CONTENT_BOX, "");
                        report_save_error(hwnd);
                    }
                }
                CL_ID_INSERT_BTN => {
                    let id = SELECTED_ID.with(|c| c.borrow().clone());
                    if let Some(id) = id {
                        let content = STORE.with(|cell| {
                            cell.borrow().as_ref().and_then(|s| s.find_by_id(&id).map(|c| c.content.clone()))
                        });
                        if let Some(content) = content {
                            crate::with_active_editor(|editor| {
                                editor.insert_at_caret(&content);
                            });
                        }
                    }
                }
                CL_ID_CLIP_LIST if code == 1 /* LBN_SELCHANGE */ => {
                    let sel_idx = get_list_sel(hwnd, CL_ID_CLIP_LIST);
                    if sel_idx >= 0 {
                        STORE.with(|cell| {
                            if let Some(store) = cell.borrow().as_ref() {
                                let filter = get_text(hwnd, CL_ID_SEARCH_BOX);
                                let clips: Vec<&Clip> = if filter.trim().is_empty() {
                                    store.all().iter().collect()
                                } else {
                                    store.search(filter.trim())
                                };
                                if let Some(clip) = clips.get(sel_idx as usize) {
                                    let id = clip.id.clone();
                                    set_text(hwnd, CL_ID_NAME_BOX, &clip.name);
                                    set_text(hwnd, CL_ID_CONTENT_BOX, &clip.content);
                                    set_combo_text(hwnd, CL_ID_CATEGORY_COMBO, &clip.category);
                                    SELECTED_ID.with(|c| *c.borrow_mut() = Some(id));
                                }
                            }
                        });
                    }
                }
                _ => {}
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn uuid_like() -> String {
    format!("clip-{}", std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0))
}

fn now_iso() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let secs = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    format!("{secs}")
}

fn get_list_sel(hwnd: HWND, id: i32) -> i32 {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, LB_GETCURSEL};
        if let Ok(list) = GetDlgItem(Some(hwnd), id) {
            return SendMessageW(list, LB_GETCURSEL, Some(WPARAM(0)), Some(LPARAM(0))).0 as i32;
        }
    }
    -1
}

fn get_text(hwnd: HWND, id: i32) -> String {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::GetDlgItem;
        if let Ok(child) = GetDlgItem(Some(hwnd), id) {
            return framework::get_control_text(child);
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

fn get_combo_text(hwnd: HWND, id: i32) -> String {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{GetDlgItem, SendMessageW, WM_GETTEXT};
        if let Ok(combo) = GetDlgItem(Some(hwnd), id) {
            let mut buf = [0u16; 256];
            let len = SendMessageW(combo, WM_GETTEXT, Some(WPARAM(buf.len())), Some(LPARAM(buf.as_mut_ptr() as isize))).0 as i32;
            return String::from_utf16_lossy(&buf[..len as usize]);
        }
    }
    String::new()
}

fn set_combo_text(hwnd: HWND, id: i32, text: &str) {
    set_text(hwnd, id, text);
}