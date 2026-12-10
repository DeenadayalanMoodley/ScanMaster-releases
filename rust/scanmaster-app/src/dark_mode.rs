//! Dark theme for the parts of the main window Windows won't darken by
//! itself: popup menus (via uxtheme's app dark mode), the menu bar (painted
//! here from the menu bar's own draw messages), the toolbars (custom-draw
//! colours) and the window background. Painting only - menus, toolbar
//! buttons and their accessible names are untouched.
//!
//! The status bar and tab strip keep the system colours: darkening their
//! text needs owner-drawing, and an owner-drawn status bar loses the text
//! screen readers read from it.

use std::sync::atomic::{AtomicBool, Ordering};

use windows::core::{PCSTR, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CreateFontIndirectW, CreateSolidBrush, DeleteObject, DrawTextW, FillRect, GetWindowDC, ReleaseDC, SelectObject, SetBkMode, SetTextColor, DT_CENTER,
    DT_CALCRECT, DT_HIDEPREFIX, DT_SINGLELINE, DT_VCENTER, HDC, TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};
use windows::Win32::UI::Controls::{DRAWITEMSTRUCT, MEASUREITEMSTRUCT, NMTBCUSTOMDRAW};
use windows::Win32::UI::WindowsAndMessaging::{
    DefWindowProcW, DrawMenuBar, GetClientRect, GetMenuBarInfo, GetMenuStringW, GetWindowRect, HMENU, MENUBARINFO,
    MF_BYPOSITION, OBJID_MENU, WM_ERASEBKGND, WM_NCACTIVATE, WM_NCPAINT,
};

static DARK: AtomicBool = AtomicBool::new(false);

const BG: u32 = 0x00202020;
const BG_HOT: u32 = 0x003C3C3C;
const BG_SELECTED: u32 = 0x00505050;
const FG: u32 = 0x00F0F0F0;
const FG_DISABLED: u32 = 0x00808080;

const WM_UAHDRAWMENU: u32 = 0x0091;
const WM_UAHDRAWMENUITEM: u32 = 0x0092;
const WM_UAHMEASUREMENUITEM: u32 = 0x0094;

#[repr(C)]
struct UahMenu {
    hmenu: HMENU,
    hdc: HDC,
    flags: u32,
}

#[repr(C)]
struct UahMenuItem {
    position: i32,
    // UAHMENUITEMMETRICS (a union of SIZE[2] / SIZE[4]) and
    // UAHMENUPOPUPMETRICS (DWORD[4] + a bitfield DWORD).
    metrics: [SIZE; 4],
    popup_metrics: [u32; 5],
}

#[repr(C)]
struct UahDrawMenuItem {
    dis: DRAWITEMSTRUCT,
    um: UahMenu,
    umi: UahMenuItem,
}

/// `WM_UAHMEASUREMENUITEM`'s parameter: the menu, the item, and the size Windows measured for it.
#[repr(C)]
struct UahMeasureMenuItem {
    um: UahMenu,
    umi: UahMenuItem,
    mis: MEASUREITEMSTRUCT,
}

pub(crate) fn is_dark() -> bool {
    DARK.load(Ordering::Relaxed)
}

/// Switches the dark frame on or off for the main window `main`.
pub(crate) fn set_dark(main: HWND, dark: bool) {
    let dark = dark && !crate::dialogs::framework::high_contrast();
    if DARK.swap(dark, Ordering::Relaxed) == dark && !dark {
        return; // light and staying light: leave Windows' defaults alone
    }
    unsafe {
        // uxtheme ordinals (undocumented, stable since Windows 10 1903):
        // 135 SetPreferredAppMode(ForceDark 2 / ForceLight 3),
        // 133 AllowDarkModeForWindow, 136 FlushMenuThemes.
        let name: Vec<u16> = "uxtheme.dll".encode_utf16().chain(std::iter::once(0)).collect();
        if let Ok(ux) = LoadLibraryExW(PCWSTR(name.as_ptr()), None, LOAD_LIBRARY_SEARCH_SYSTEM32) {
            if let Some(f) = GetProcAddress(ux, PCSTR(135 as *const u8)) {
                let set_mode: extern "system" fn(i32) -> i32 = std::mem::transmute(f);
                set_mode(if dark { 2 } else { 3 });
            }
            if let Some(f) = GetProcAddress(ux, PCSTR(133 as *const u8)) {
                let allow: extern "system" fn(HWND, i32) -> i32 = std::mem::transmute(f);
                allow(main, dark as i32);
            }
            if let Some(f) = GetProcAddress(ux, PCSTR(136 as *const u8)) {
                let flush: extern "system" fn() = std::mem::transmute(f);
                flush();
            }
        }
        let _ = DrawMenuBar(main);
    }
}

fn fill(hdc: HDC, rc: &RECT, colour: u32) {
    unsafe {
        let brush = CreateSolidBrush(COLORREF(colour));
        FillRect(hdc, rc, brush);
        let _ = DeleteObject(brush.into());
    }
}

/// The menu bar's rectangle in window coordinates.
fn menu_bar_rect(hwnd: HWND) -> Option<RECT> {
    unsafe {
        let mut info = MENUBARINFO { cbSize: std::mem::size_of::<MENUBARINFO>() as u32, ..Default::default() };
        GetMenuBarInfo(hwnd, OBJID_MENU, 0, &mut info).ok()?;
        let mut window = RECT::default();
        GetWindowRect(hwnd, &mut window).ok()?;
        let mut rc = info.rcBar;
        rc.left -= window.left;
        rc.right -= window.left;
        rc.top -= window.top;
        rc.bottom -= window.top;
        Some(rc)
    }
}

/// A font like the one Windows measures the menu bar with: the menu font of the user's
/// settings, scaled for the window's DPI, and never taller than the bar can hold (`bar_height`,
/// when known). On a screen scaled to 150% the bar was measured smaller than the text asked for,
/// and the words were cut off at the top and bottom. The caller deletes it.
///
/// `SCANMASTER_MENU_FONT_PERCENT` (a test aid) scales the font, to check that items and bar still fit.
fn menu_font(hwnd: HWND, bar_height: Option<i32>) -> Option<windows::Win32::Graphics::Gdi::HFONT> {
    use windows::Win32::UI::HiDpi::{GetDpiForWindow, SystemParametersInfoForDpi};
    use windows::Win32::UI::WindowsAndMessaging::{NONCLIENTMETRICSW, SPI_GETNONCLIENTMETRICS, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS};
    unsafe {
        let mut metrics = NONCLIENTMETRICSW { cbSize: std::mem::size_of::<NONCLIENTMETRICSW>() as u32, ..Default::default() };
        SystemParametersInfoForDpi(
            SPI_GETNONCLIENTMETRICS.0,
            metrics.cbSize,
            Some(&mut metrics as *mut _ as *mut _),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0).0,
            GetDpiForWindow(hwnd).max(96),
        )
        .ok()?;
        let mut face = metrics.lfMenuFont;
        if let Some(percent) = std::env::var("SCANMASTER_MENU_FONT_PERCENT").ok().and_then(|v| v.trim().parse::<i32>().ok()) {
            face.lfHeight = face.lfHeight * percent / 100;
        }
        if let Some(bar) = bar_height {
            // Leave a couple of pixels above and below the text.
            let most = (bar - 4).max(8);
            if face.lfHeight.abs() > most {
                face.lfHeight = -most;
            }
        }
        let font = CreateFontIndirectW(&face);
        (!font.is_invalid()).then_some(font)
    }
}

/// The bar's height, if it can be read.
fn menu_bar_height(hwnd: HWND) -> Option<i32> {
    menu_bar_rect(hwnd).map(|rc| rc.bottom - rc.top).filter(|h| *h > 0)
}

/// Handles the main window's paint-related messages while dark; `None`
/// means "not handled, carry on as usual".
pub(crate) fn handle_frame_message(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
    if !is_dark() {
        return None;
    }
    unsafe {
        match msg {
            WM_UAHDRAWMENU => {
                let um = &*(lparam.0 as *const UahMenu);
                if let Some(rc) = menu_bar_rect(hwnd) {
                    fill(um.hdc, &rc, BG);
                }
                Some(LRESULT(1))
            }
            WM_UAHDRAWMENUITEM => {
                let item = &*(lparam.0 as *const UahDrawMenuItem);
                let state = item.dis.itemState.0;
                const ODS_SELECTED: u32 = 0x1;
                const ODS_GRAYED: u32 = 0x2;
                const ODS_DISABLED: u32 = 0x4;
                const ODS_HOTLIGHT: u32 = 0x40;
                const ODS_INACTIVE: u32 = 0x80;
                const ODS_NOACCEL: u32 = 0x100;
                let bg = if state & ODS_SELECTED != 0 { BG_SELECTED } else if state & ODS_HOTLIGHT != 0 { BG_HOT } else { BG };
                let fg = if state & (ODS_GRAYED | ODS_DISABLED | ODS_INACTIVE) != 0 { FG_DISABLED } else { FG };
                fill(item.um.hdc, &item.dis.rcItem, bg);
                let mut buf = [0u16; 256];
                let len = GetMenuStringW(item.um.hmenu, item.umi.position as u32, Some(&mut buf), MF_BYPOSITION).max(0) as usize;
                let mut rc = item.dis.rcItem;
                SetBkMode(item.um.hdc, TRANSPARENT);
                SetTextColor(item.um.hdc, COLORREF(fg));
                // The menu's own font at this window's DPI. The device context arrives with the
                // plain system font, which is larger than the one the bar was measured with, so
                // the words ran into each other.
                let font = menu_font(hwnd, menu_bar_height(hwnd));
                let old_font = font.map(|f| SelectObject(item.um.hdc, f.into()));
                let mut flags = DT_CENTER | DT_SINGLELINE | DT_VCENTER;
                if state & ODS_NOACCEL != 0 {
                    flags |= DT_HIDEPREFIX;
                }
                DrawTextW(item.um.hdc, &mut buf[..len], &mut rc, flags);
                if let (Some(old), Some(f)) = (old_font, font) {
                    SelectObject(item.um.hdc, old);
                    let _ = DeleteObject(f.into());
                }
                Some(LRESULT(1))
            }
            WM_UAHMEASUREMENUITEM => {
                // Let Windows measure the item, then make it at least as wide as its own text in
                // the font it is drawn with (plus half a line of space each side). Windows measures
                // with its idea of the menu font, which on a scaled screen can be smaller than
                // the font drawn, so neighbouring words ran into each other.
                let result = DefWindowProcW(hwnd, msg, wparam, lparam);
                let measure = &mut *(lparam.0 as *mut UahMeasureMenuItem);
                if let Some(font) = menu_font(hwnd, menu_bar_height(hwnd)) {
                    let old = SelectObject(measure.um.hdc, font.into());
                    let mut buf = [0u16; 256];
                    let len = GetMenuStringW(measure.um.hmenu, measure.umi.position as u32, Some(&mut buf), MF_BYPOSITION).max(0) as usize;
                    let mut rc = RECT::default();
                    DrawTextW(measure.um.hdc, &mut buf[..len], &mut rc, DT_CALCRECT | DT_SINGLELINE);
                    let text_width = rc.right - rc.left;
                    let text_height = (rc.bottom - rc.top).max(1);
                    let wanted = text_width + 2 * (text_height / 2).max(6);
                    if wanted > 0 && wanted as u32 > measure.mis.itemWidth {
                        measure.mis.itemWidth = wanted as u32;
                    }
                    SelectObject(measure.um.hdc, old);
                    let _ = DeleteObject(font.into());
                }
                Some(result)
            }
            WM_NCPAINT | WM_NCACTIVATE => {
                // The system draws a light line under the menu bar; paint
                // over it after the default frame painting.
                let result = DefWindowProcW(hwnd, msg, wparam, lparam);
                if let Some(bar) = menu_bar_rect(hwnd) {
                    let line = RECT { left: bar.left, top: bar.bottom, right: bar.right, bottom: bar.bottom + 1 };
                    let hdc = GetWindowDC(Some(hwnd));
                    fill(hdc, &line, BG);
                    ReleaseDC(Some(hwnd), hdc);
                }
                Some(result)
            }
            WM_ERASEBKGND => {
                let mut rc = RECT::default();
                let _ = GetClientRect(hwnd, &mut rc);
                fill(HDC(wparam.0 as *mut _), &rc, BG);
                Some(LRESULT(1))
            }
            _ => None,
        }
    }
}

/// `NM_CUSTOMDRAW` from one of the toolbars: dark background, light text.
pub(crate) fn toolbar_custom_draw(lparam: LPARAM) -> Option<LRESULT> {
    if !is_dark() {
        return None;
    }
    const CDDS_PREPAINT: u32 = 0x1;
    const CDDS_ITEMPREPAINT: u32 = 0x10001;
    const CDRF_NOTIFYITEMDRAW: isize = 0x20;
    const TBCDRF_USECDCOLORS: isize = 0x0080_0000;
    const TBCDRF_HILITEHOTTRACK: isize = 0x0002_0000;
    unsafe {
        let cd = &mut *(lparam.0 as *mut NMTBCUSTOMDRAW);
        match cd.nmcd.dwDrawStage.0 {
            CDDS_PREPAINT => {
                fill(cd.nmcd.hdc, &cd.nmcd.rc, BG);
                Some(LRESULT(CDRF_NOTIFYITEMDRAW))
            }
            CDDS_ITEMPREPAINT => {
                cd.clrText = COLORREF(FG);
                cd.clrTextHighlight = COLORREF(FG);
                cd.clrBtnFace = COLORREF(BG);
                cd.clrBtnHighlight = COLORREF(BG_SELECTED);
                cd.clrHighlightHotTrack = COLORREF(BG_HOT);
                Some(LRESULT(TBCDRF_USECDCOLORS | TBCDRF_HILITEHOTTRACK))
            }
            _ => None,
        }
    }
}
