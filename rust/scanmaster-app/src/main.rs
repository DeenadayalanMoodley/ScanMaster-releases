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

use std::cell::RefCell;
use std::io::Write;
use std::sync::mpsc;

use webview2_com::Microsoft::Web::WebView2::Win32::{
    ICoreWebView2, ICoreWebView2Controller, ICoreWebView2_3,
};
use webview2_com::{
    CreateCoreWebView2EnvironmentCompletedHandler,
    CreateCoreWebView2ControllerCompletedHandler, ExecuteScriptCompletedHandler,
    WebMessageReceivedEventHandler,
};
use windows::core::{Interface, PCWSTR};
use windows::Win32::Foundation::{E_POINTER, GetLastError, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetClientRect,
    GetMessageW, LoadCursorW, PostQuitMessage, RegisterClassW, ShowWindow, TranslateMessage,
    CREATESTRUCTW, CW_USEDEFAULT, IDC_ARROW, MSG, SW_SHOWDEFAULT, WM_COMMAND, WM_DESTROY,
    WM_SIZE, WNDCLASSW, WS_EX_APPWINDOW, WS_OVERLAPPEDWINDOW, WS_VISIBLE,
};

/// webview2_com::Error only implements `From<windows::core::Error>`, not the
/// reverse, so async-operation failures need an explicit unwrap back to the
/// windows::core::Result this module otherwise uses throughout.
fn to_windows_error(e: webview2_com::Error) -> windows::core::Error {
    match e {
        webview2_com::Error::WindowsError(err) => err,
        other => windows::core::Error::new(windows::Win32::Foundation::E_FAIL, other.to_string()),
    }
}

const ID_FILE_EXIT: usize = 1001;
const VIRTUAL_HOST: &str = "scanmaster-editor.local";
const START_PAGE: &str = "https://scanmaster-editor.local/editor-host.html";

thread_local! {
    /// Single-window spike: no need for the Rc<RefCell<..>>-per-HWND song and
    /// dance the upstream webview2-com sample uses for multi-window support.
    static WEBVIEW: RefCell<Option<(ICoreWebView2Controller, ICoreWebView2)>> = const { RefCell::new(None) };
}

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

/// Step 2: create the WebView2 environment + controller anchored to `hwnd`,
/// map the ProseMirror web root to a virtual host (same technique as
/// ScanMasterProseMirrorEditor.InitializeAsync), and navigate to
/// editor-host.html. Step 3: wire WebMessageReceived so editor-api.js's
/// `{kind:"ready"}` postMessage proves the JS->host leg, then immediately
/// exercise the host->JS leg with an ExecuteScript round-trip.
fn init_webview(hwnd: HWND) -> windows::core::Result<()> {
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
    }

    let environment = {
        let (tx, rx) = mpsc::channel();
        CreateCoreWebView2EnvironmentCompletedHandler::wait_for_async_operation(
            Box::new(|handler| unsafe {
                webview2_com::Microsoft::Web::WebView2::Win32::CreateCoreWebView2Environment(
                    &handler,
                )
                .map_err(webview2_com::Error::WindowsError)
            }),
            Box::new(move |error_code, environment| {
                error_code?;
                tx.send(environment.ok_or_else(|| windows::core::Error::from(E_POINTER)))
                    .expect("send environment over mpsc channel");
                Ok(())
            }),
        )
        .map_err(to_windows_error)?;
        rx.recv().expect("recv environment")?
    };

    let controller = {
        let (tx, rx) = mpsc::channel();
        CreateCoreWebView2ControllerCompletedHandler::wait_for_async_operation(
            Box::new(move |handler| unsafe {
                environment
                    .CreateCoreWebView2Controller(hwnd, &handler)
                    .map_err(webview2_com::Error::WindowsError)
            }),
            Box::new(move |error_code, controller| {
                error_code?;
                tx.send(controller.ok_or_else(|| windows::core::Error::from(E_POINTER)))
                    .expect("send controller over mpsc channel");
                Ok(())
            }),
        )
        .map_err(to_windows_error)?;
        rx.recv().expect("recv controller")?
    };

    let mut client_rect = RECT::default();
    unsafe {
        let _ = GetClientRect(hwnd, &mut client_rect);
        controller.SetBounds(client_rect)?;
        controller.SetIsVisible(true)?;
    }

    let webview: ICoreWebView2 = unsafe { controller.CoreWebView2()? };

    let web_root = prose_mirror_web_root();
    let web_root_str = web_root.to_string_lossy().to_string();
    unsafe {
        webview
            .cast::<ICoreWebView2_3>()?
            .SetVirtualHostNameToFolderMapping(
                &windows::core::HSTRING::from(VIRTUAL_HOST),
                &windows::core::HSTRING::from(web_root_str.as_str()),
                webview2_com::Microsoft::Web::WebView2::Win32::COREWEBVIEW2_HOST_RESOURCE_ACCESS_KIND_ALLOW,
            )?;
    }

    let mut _token = Default::default();
    unsafe {
        webview.add_WebMessageReceived(
            &WebMessageReceivedEventHandler::create(Box::new(move |_sender, args| {
                if let Some(args) = args {
                    let mut message = windows::core::PWSTR::null();
                    if args.WebMessageAsJson(&mut message).is_ok() {
                        let json = webview2_com::take_pwstr(message);
                        println!("[scanmaster-app] WebMessageReceived: {json}");
                        let _ = std::io::stdout().flush();
                        if let Ok(value) = serde_json::from_str::<serde_json::Value>(&json) {
                            if value.get("kind").and_then(|k| k.as_str()) == Some("ready") {
                                // Step 3, host->JS leg: round-trip a JSON call now that
                                // editor-api.js has signalled readiness. window.editorApi
                                // is the same object the C# bridge (ScanMasterProseMirrorEditor)
                                // calls into via ExecuteScriptAsync.
                                let webview = _sender.clone();
                                if let Some(webview) = webview {
                                    println!("[scanmaster-app] issuing ExecuteScript round-trip...");
                                    let _ = std::io::stdout().flush();
                                    // NOTE: `wait_for_async_operation` pumps a *nested*
                                    // message loop (webview2-com's `wait_with_pump`)
                                    // until the completion arrives. Calling that from
                                    // inside this WebMessageReceived handler deadlocks:
                                    // the completion can't be delivered until this very
                                    // callback returns. Use the non-blocking `create`
                                    // handler instead and let the outer message loop
                                    // (already running in `main`) deliver the callback.
                                    let handler = ExecuteScriptCompletedHandler::create(Box::new(
                                        |error_code, result| {
                                            error_code?;
                                            println!(
                                                "[scanmaster-app] ExecuteScript round-trip result: {result:?}"
                                            );
                                            let _ = std::io::stdout().flush();
                                            Ok(())
                                        },
                                    ));
                                    let script_result = unsafe {
                                        webview.ExecuteScript(
                                            &windows::core::HSTRING::from(
                                                "JSON.stringify({ mounted: !!window.editorApi })",
                                            ),
                                            &handler,
                                        )
                                    };
                                    if let Err(e) = script_result {
                                        println!("[scanmaster-app] ExecuteScript round-trip setup failed: {e:?}");
                                    }
                                } else {
                                    println!("[scanmaster-app] WebMessageReceived had no sender webview");
                                }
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
    Ok(())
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
            WM_SIZE => {
                WEBVIEW.with(|cell| {
                    if let Some((controller, _)) = cell.borrow().as_ref() {
                        let mut client_rect = RECT::default();
                        let _ = GetClientRect(hwnd, &mut client_rect);
                        let _ = controller.SetBounds(client_rect);
                    }
                });
                LRESULT(0)
            }
            WM_DESTROY => {
                WEBVIEW.with(|cell| *cell.borrow_mut() = None);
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
            return Err(windows::core::Error::from(GetLastError()));
        }

        let window_title = to_wide("ScanMaster (Rust spike) - Phase 0 steps 1-3");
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

        let _ = ShowWindow(hwnd, SW_SHOWDEFAULT);

        if let Err(e) = init_webview(hwnd) {
            eprintln!("[scanmaster-app] WebView2 init failed: {e:?}");
        }

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).into() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        Ok(())
    }
}

