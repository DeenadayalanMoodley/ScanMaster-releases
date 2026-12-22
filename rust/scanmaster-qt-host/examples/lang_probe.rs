//! Loads HTML lists into the real Qt editor and prints what it saves back.
use std::ffi::c_void;
use scanmaster_qt_host::QtHost;
use windows::core::w;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;

fn pump(host: &QtHost, ticks: usize) {
    unsafe {
        let mut msg = MSG::default();
        for _ in 0..ticks {
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).into() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            host.pump_events();
        }
    }
}
unsafe extern "system" fn wnd_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT { DefWindowProcW(h, m, w, l) }

fn main() {
    let host = QtHost::load_default().expect("shim");
    let arg = std::env::args().nth(1).expect("html file");
    let html = std::fs::read_to_string(arg).unwrap();
    unsafe {
        let hi = GetModuleHandleW(None).unwrap();
        let class = w!("LangProbe");
        let wc = WNDCLASSW { lpfnWndProc: Some(wnd_proc), hInstance: hi.into(), lpszClassName: class, ..Default::default() };
        RegisterClassW(&wc);
        let hw = CreateWindowExW(WINDOW_EX_STYLE(0), class, w!("p"), WS_OVERLAPPEDWINDOW, 0, 0, 800, 600, None, None, Some(hi.into()), None).unwrap();
        let ed = host.create_editor(hw.0 as *mut c_void, 0, 0, 800, 600).unwrap();
        pump(&host, 5);
        ed.load_html_document(&html, &[]).ok();
        pump(&host, 5);
        println!("PLAIN: {:?}", ed.plain_text());
        ed.set_selection(30, 32); ed.set_block_language("fr-CA"); ed.set_selection(60, 62); ed.set_block_language("de"); pump(&host, 3); println!("LANGS: {:?}", ed.paragraph_languages()); println!("HAS: {}", ed.has_paragraph_languages());
        let _ = DestroyWindow(hw);
    }
}
