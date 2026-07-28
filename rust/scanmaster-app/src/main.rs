// Phase 0, step 1 of the Rust rewrite feasibility spike (see
// docs/plan-rust-rewrite-feasibility.md): a minimal Win32 window, menu, and
// message loop using windows-rs, equivalent to what ScanMaster.RichEditSpike
// proved for the C# app. No WebView2 yet - that is step 2.

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW, LoadCursorW,
    PostQuitMessage, RegisterClassW, ShowWindow, TranslateMessage, CREATESTRUCTW, CW_USEDEFAULT,
    IDC_ARROW, MSG, SW_SHOWDEFAULT, WM_COMMAND, WM_DESTROY, WNDCLASSW, WS_EX_APPWINDOW,
    WS_OVERLAPPEDWINDOW, WS_VISIBLE,
};

const ID_FILE_EXIT: usize = 1001;

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Builds the Win32 menu bar: currently just File > Exit. Real menu content
/// (matching the C# MainWindow.xaml menu structure, with mnemonics/
/// accelerators per docs/QA.md) will be filled in during Phase 1.
fn build_menu() -> windows::Win32::UI::WindowsAndMessaging::HMENU {
    use windows::Win32::UI::WindowsAndMessaging::{
        AppendMenuW, CreateMenu, CreatePopupMenu, MF_POPUP, MF_STRING,
    };
    unsafe {
        let file_menu = CreatePopupMenu().expect("CreatePopupMenu failed");
        let exit_label = to_wide("E&xit\tAlt+F4");
        AppendMenuW(file_menu, MF_STRING, ID_FILE_EXIT, PCWSTR(exit_label.as_ptr()))
            .expect("AppendMenuW failed");

        let menu_bar = CreateMenu().expect("CreateMenu failed");
        let file_label = to_wide("&File");
        AppendMenuW(
            menu_bar,
            MF_POPUP,
            file_menu.0 as usize,
            PCWSTR(file_label.as_ptr()),
        )
        .expect("AppendMenuW failed");
        menu_bar
    }
}

extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_COMMAND => {
                if (wparam.0 & 0xFFFF) == ID_FILE_EXIT {
                    let _ = DestroyWindow(hwnd);
                }
                LRESULT(0)
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}

fn main() -> windows::core::Result<()> {
    unsafe {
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
            return Err(windows::core::Error::from_win32());
        }

        let window_title = to_wide("ScanMaster (Rust spike) - Phase 0 step 1");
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
            menu,
            instance,
            None,
        )?;

        // Suppress unused-variable/CREATESTRUCTW import warnings until Phase 1
        // wires up WM_CREATE-based state (kept here so the import list matches
        // what Phase 1's window-state handling will need).
        let _ = std::mem::size_of::<CREATESTRUCTW>();

        let _ = ShowWindow(hwnd, SW_SHOWDEFAULT);

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).into() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        Ok(())
    }
}
