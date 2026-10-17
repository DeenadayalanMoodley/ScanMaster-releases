//! Making sure the menu bar fits its words on a scaled screen.
//!
//! On a screen scaled to 150% the menu bar was sometimes measured by Windows for smaller text than it
//! then painted, most often after the window was maximized: the words were cut off at the right and
//! the toolbars sat over their lower half. Windows does not say when this has happened, so this looks:
//! it compares the bar's real height with what the menu font needs at the window's scaling, and each
//! top-level item's width with its own text. When they disagree it writes the numbers to the log (at
//! warning level, so they are there whatever the log setting) and has Windows measure the menu again by
//! taking it off the window and putting it back.

use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Gdi::{CreateFontIndirectW, DeleteObject, DrawTextW, GetDC, ReleaseDC, SelectObject, DT_CALCRECT, DT_SINGLELINE};
use windows::Win32::UI::HiDpi::{GetDpiForSystem, GetDpiForWindow, GetSystemMetricsForDpi, SystemParametersInfoForDpi};
use windows::Win32::UI::WindowsAndMessaging::{
    DrawMenuBar, GetMenu, GetMenuBarInfo, GetMenuItemCount, GetMenuItemRect, GetMenuStringW, SetMenu, SetWindowPos, MENUBARINFO, MF_BYPOSITION,
    NONCLIENTMETRICSW, OBJID_MENU, SET_WINDOW_POS_FLAGS, SM_CYMENU, SPI_GETNONCLIENTMETRICS, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
};

/// What the menu bar is like, and what it should be like for the window's scaling.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Measure {
    pub dpi: u32,
    pub system_dpi: u32,
    pub bar_height: i32,
    /// The height the menu font needs at `dpi` (Windows' own menu height for that scaling, less its border).
    pub expected_height: i32,
    /// Items narrower than their own text: (position, item width, text width, label).
    pub narrow_items: Vec<(usize, i32, i32, String)>,
    pub item_count: usize,
}

/// Whether the bar is too short for its text, or an item too narrow for its words. A pixel or two of
/// difference is rounding, not a fault.
pub(crate) fn is_wrong(m: &Measure) -> bool {
    m.bar_height + 2 < m.expected_height || !m.narrow_items.is_empty()
}

/// The numbers, for the log.
pub(crate) fn describe(m: &Measure) -> String {
    let mut s = format!(
        "window dpi {}, system dpi {}, bar height {} (the menu font needs {}), {} item(s)",
        m.dpi, m.system_dpi, m.bar_height, m.expected_height, m.item_count
    );
    for (i, width, text, label) in &m.narrow_items {
        s.push_str(&format!("; item {i} \"{label}\" is {width} wide for {text} of text"));
    }
    s
}

/// The menu font of the user's settings at `dpi`.
fn menu_font(dpi: u32) -> Option<windows::Win32::Graphics::Gdi::HFONT> {
    unsafe {
        let mut metrics = NONCLIENTMETRICSW { cbSize: std::mem::size_of::<NONCLIENTMETRICSW>() as u32, ..Default::default() };
        SystemParametersInfoForDpi(
            SPI_GETNONCLIENTMETRICS.0,
            metrics.cbSize,
            Some(&mut metrics as *mut _ as *mut _),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0).0,
            dpi,
        )
        .ok()?;
        let font = CreateFontIndirectW(&metrics.lfMenuFont);
        (!font.is_invalid()).then_some(font)
    }
}

/// Reads the menu bar of `hwnd`; `None` if the window has no menu.
pub(crate) fn measure(hwnd: HWND) -> Option<Measure> {
    unsafe {
        let menu = GetMenu(hwnd);
        if menu.is_invalid() {
            return None;
        }
        let dpi = GetDpiForWindow(hwnd).max(96);
        let mut bar = MENUBARINFO { cbSize: std::mem::size_of::<MENUBARINFO>() as u32, ..Default::default() };
        GetMenuBarInfo(hwnd, OBJID_MENU, 0, &mut bar).ok()?;
        let bar_height = bar.rcBar.bottom - bar.rcBar.top;
        let expected_height = GetSystemMetricsForDpi(SM_CYMENU, dpi) - 1;

        let count = GetMenuItemCount(Some(menu)).max(0) as usize;
        let mut narrow_items = Vec::new();
        let font = menu_font(dpi);
        let dc = GetDC(None);
        let old = font.map(|f| SelectObject(dc, f.into()));
        for i in 0..count {
            let mut item = RECT::default();
            if GetMenuItemRect(Some(hwnd), menu, i as u32, &mut item).is_err() {
                continue;
            }
            let mut label = [0u16; 128];
            let len = GetMenuStringW(menu, i as u32, Some(&mut label), MF_BYPOSITION).max(0) as usize;
            let mut text = RECT::default();
            DrawTextW(dc, &mut label[..len], &mut text, DT_CALCRECT | DT_SINGLELINE);
            let (item_width, text_width) = (item.right - item.left, text.right - text.left);
            if item_width < text_width {
                narrow_items.push((i, item_width, text_width, String::from_utf16_lossy(&label[..len]).replace('&', "")));
            }
        }
        if let Some(old) = old {
            SelectObject(dc, old);
        }
        ReleaseDC(None, dc);
        if let Some(font) = font {
            let _ = DeleteObject(font.into());
        }
        Some(Measure { dpi, system_dpi: GetDpiForSystem(), bar_height, expected_height, narrow_items, item_count: count })
    }
}

/// Has Windows measure the menu bar again: the menu comes off the window and goes back on.
fn repair(hwnd: HWND) {
    use windows::Win32::UI::HiDpi::{GetWindowDpiAwarenessContext, SetThreadDpiAwarenessContext};
    unsafe {
        let menu = GetMenu(hwnd);
        if menu.is_invalid() {
            return;
        }
        // Measure in the window's own DPI mode, whatever mode this thread happens to be in.
        let previous = SetThreadDpiAwarenessContext(GetWindowDpiAwarenessContext(hwnd));
        let _ = SetMenu(hwnd, None);
        let _ = SetMenu(hwnd, Some(menu));
        let _ = DrawMenuBar(hwnd);
        // Frame changed: measure the title bar and client area again too.
        let _ = SetWindowPos(hwnd, None, 0, 0, 0, 0, SET_WINDOW_POS_FLAGS(0x0001 | 0x0002 | 0x0004 | 0x0010 | 0x0020));
        SetThreadDpiAwarenessContext(previous);
    }
}

/// Looks at the menu bar and, if it doesn't fit its words, writes what it found to the log and measures it
/// again. Returns whether it did. `SCANMASTER_FORCE_MENU_REPAIR=1` does it every time (a test aid).
pub(crate) fn check_and_repair(hwnd: HWND) -> bool {
    let Some(before) = measure(hwnd) else { return false };
    let forced = std::env::var("SCANMASTER_FORCE_MENU_REPAIR").is_ok_and(|v| v == "1");
    if !is_wrong(&before) && !forced {
        return false;
    }
    scanmaster_core::logging::log_warn("Frame", &format!("the menu bar does not fit its words ({}); measuring it again", describe(&before)));
    repair(hwnd);
    match measure(hwnd) {
        Some(after) if is_wrong(&after) && !forced => {
            scanmaster_core::logging::log_warn("Frame", &format!("still wrong after measuring again ({})", describe(&after)));
        }
        Some(after) => {
            scanmaster_core::logging::log_info("Frame", &format!("the menu bar fits now ({})", describe(&after)));
        }
        None => {}
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fine() -> Measure {
        Measure { dpi: 144, system_dpi: 144, bar_height: 29, expected_height: 29, narrow_items: Vec::new(), item_count: 11 }
    }

    #[test]
    fn a_bar_of_the_right_height_with_roomy_items_is_fine() {
        assert!(!is_wrong(&fine()));
        // A pixel or two is rounding.
        assert!(!is_wrong(&Measure { bar_height: 28, ..fine() }));
        assert!(!is_wrong(&Measure { bar_height: 27, ..fine() }));
    }

    #[test]
    fn a_bar_measured_for_smaller_text_is_wrong() {
        // At 150% the bar was about 19 high for text that needs 29.
        assert!(is_wrong(&Measure { bar_height: 19, ..fine() }));
    }

    #[test]
    fn an_item_narrower_than_its_words_is_wrong() {
        let m = Measure { narrow_items: vec![(0, 20, 30, "File".to_string())], ..fine() };
        assert!(is_wrong(&m));
        let text = describe(&m);
        assert!(text.contains("item 0 \"File\" is 20 wide for 30 of text") && text.contains("window dpi 144"), "{text}");
    }
}
