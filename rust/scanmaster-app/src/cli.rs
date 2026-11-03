//! Opening files from the command line, and from Explorer's right-click menu
//! (the installer adds a ScanMaster submenu to each supported file type).
//!
//! `ScanMaster.exe [switches] file...`
//!
//! - `--auto`        open a PDF or picture with the automatic settings, without asking
//! - `--read`        open the file and read it aloud (Speech > Read All)
//! - `--audio`       open the file and show Speech > Save as Audio
//! - `--new-window`  open in a window of its own, even if ScanMaster is already running
//!
//! When ScanMaster is already running (the same program, started by the same
//! user), the files are handed to it and open as new tabs there; the new
//! process ends at once. Otherwise they open when the window has started.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Mutex;

/// What to do with the files once they are open.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(crate) enum Action {
    /// Just open them (a PDF or picture asks how, as File > Open does).
    #[default]
    Open,
    /// Open a PDF or picture without asking.
    OpenAuto,
    /// Open, then read aloud.
    Read,
    /// Open, then show Save as Audio.
    Audio,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Request {
    pub action: Action,
    pub files: Vec<PathBuf>,
    pub new_window: bool,
}

impl Request {
    pub(crate) fn wants_files(&self) -> bool {
        !self.files.is_empty()
    }
}

/// Reads the arguments after the program name. A file name is made absolute
/// (it may be handed to a program started somewhere else); unknown switches
/// are ignored.
pub(crate) fn parse(args: &[String]) -> Request {
    let mut request = Request::default();
    for arg in args {
        match arg.to_ascii_lowercase().as_str() {
            "--auto" => request.action = Action::OpenAuto,
            "--read" => request.action = Action::Read,
            "--audio" => request.action = Action::Audio,
            "--new-window" => request.new_window = true,
            other if other.starts_with("--") => {}
            _ if arg.trim().is_empty() => {}
            _ => request.files.push(std::path::absolute(arg).unwrap_or_else(|_| PathBuf::from(arg))),
        }
    }
    request
}

const SWITCHES: [(Action, &str); 3] = [(Action::OpenAuto, "auto"), (Action::Read, "read"), (Action::Audio, "audio")];

/// A request as one text (the action, then a path on each line) for sending to a running ScanMaster.
pub(crate) fn encode(request: &Request) -> String {
    let action = SWITCHES.iter().find(|(a, _)| *a == request.action).map_or("open", |(_, s)| s);
    let mut text = action.to_string();
    for file in &request.files {
        text.push('\n');
        text.push_str(&file.to_string_lossy());
    }
    text
}

pub(crate) fn decode(text: &str) -> Request {
    let mut lines = text.lines();
    let action = lines.next().and_then(|a| SWITCHES.iter().find(|(_, s)| *s == a)).map_or(Action::Open, |(a, _)| *a);
    Request { action, files: lines.filter(|l| !l.is_empty()).map(PathBuf::from).collect(), new_window: false }
}

/// Requests waiting for the window to take them (from the command line at start, or from another process).
static PENDING: Mutex<VecDeque<Request>> = Mutex::new(VecDeque::new());

pub(crate) fn queue(request: Request) {
    PENDING.lock().unwrap_or_else(|e| e.into_inner()).push_back(request);
}

pub(crate) fn next_request() -> Option<Request> {
    PENDING.lock().unwrap_or_else(|e| e.into_inner()).pop_front()
}

/// Marks a COPYDATA message as ours.
pub(crate) const COPYDATA_ID: usize = 0x534D_4F31;

/// The path of the program a window belongs to, if it can be found.
fn image_path_of_window(hwnd: windows::Win32::Foundation::HWND) -> Option<PathBuf> {
    use windows::core::PWSTR;
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION};
    use windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId;
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    if pid == 0 {
        return None;
    }
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len).is_ok();
        let _ = CloseHandle(process);
        ok.then(|| PathBuf::from(String::from_utf16_lossy(&buf[..len as usize])))
    }
}

fn same_file(a: &std::path::Path, b: &std::path::Path) -> bool {
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => a.to_string_lossy().eq_ignore_ascii_case(&b.to_string_lossy()),
    }
}

/// Hands the request to a ScanMaster that is already running (this same program),
/// returning `true` when it took it.
pub(crate) fn forward_to_running(request: &Request, window_class: &str) -> bool {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::System::DataExchange::COPYDATASTRUCT;
    use windows::Win32::UI::WindowsAndMessaging::{
        AllowSetForegroundWindow, FindWindowExW, GetWindowThreadProcessId, SendMessageTimeoutW, ASFW_ANY, SMTO_ABORTIFHUNG, WM_COPYDATA,
    };
    let Ok(me) = std::env::current_exe() else { return false };
    let class: Vec<u16> = window_class.encode_utf16().chain(std::iter::once(0)).collect();
    let text = encode(request);
    let bytes: Vec<u16> = text.encode_utf16().collect();
    let mut after = None;
    loop {
        let Ok(hwnd) = (unsafe { FindWindowExW(None, after, PCWSTR(class.as_ptr()), PCWSTR::null()) }) else { return false };
        after = Some(hwnd);
        if hwnd.0.is_null() {
            return false;
        }
        let mut pid = 0u32;
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
        if pid == std::process::id() || !image_path_of_window(hwnd).is_some_and(|p| same_file(&p, &me)) {
            continue;
        }
        let data = COPYDATASTRUCT { dwData: COPYDATA_ID, cbData: (bytes.len() * 2) as u32, lpData: bytes.as_ptr() as *mut _ };
        let mut result = 0usize;
        unsafe {
            // This process was just started by the user (Explorer), so it may let the running one come to the front.
            let _ = AllowSetForegroundWindow(ASFW_ANY);
            let sent = SendMessageTimeoutW(hwnd, WM_COPYDATA, WPARAM(0), LPARAM(&data as *const _ as isize), SMTO_ABORTIFHUNG, 5000, Some(&mut result));
            if sent.0 != 0 && result != 0 {
                return true;
            }
        }
    }
}

/// Reads the text of a COPYDATA message that is ours.
pub(crate) fn request_from_copydata(lparam: isize) -> Option<Request> {
    use windows::Win32::System::DataExchange::COPYDATASTRUCT;
    let data = unsafe { (lparam as *const COPYDATASTRUCT).as_ref()? };
    if data.dwData != COPYDATA_ID || data.lpData.is_null() || data.cbData == 0 {
        return None;
    }
    let units = unsafe { std::slice::from_raw_parts(data.lpData as *const u16, data.cbData as usize / 2) };
    Some(decode(&String::from_utf16_lossy(units)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn files_and_switches_are_told_apart() {
        let r = parse(&args(&["--auto", "C:\\docs\\a.pdf", "C:\\docs\\b.png"]));
        assert_eq!(r.action, Action::OpenAuto);
        assert_eq!(r.files, vec![PathBuf::from("C:\\docs\\a.pdf"), PathBuf::from("C:\\docs\\b.png")]);
        assert!(!r.new_window);
        let r = parse(&args(&["--READ", "--new-window", "C:\\x.docx"]));
        assert_eq!((r.action, r.new_window), (Action::Read, true));
        assert_eq!(parse(&args(&["--audio", "C:\\x.epub"])).action, Action::Audio);
        let r = parse(&args(&["--unknown", "", "C:\\x.txt"]));
        assert_eq!((r.action, r.files.len()), (Action::Open, 1));
        assert!(!parse(&[]).wants_files());
    }

    #[test]
    fn a_relative_name_is_made_absolute() {
        let r = parse(&args(&["notes.txt"]));
        assert!(r.files[0].is_absolute());
        assert!(r.files[0].ends_with("notes.txt"));
    }

    #[test]
    fn a_request_survives_being_sent_to_another_process() {
        for action in [Action::Open, Action::OpenAuto, Action::Read, Action::Audio] {
            let request = Request { action, files: vec![PathBuf::from("C:\\a b\\ü.pdf"), PathBuf::from("D:\\c.png")], new_window: false };
            assert_eq!(decode(&encode(&request)), request);
        }
    }

    #[test]
    fn requests_are_taken_in_the_order_they_came() {
        while next_request().is_some() {}
        queue(Request { action: Action::Read, files: vec![PathBuf::from("a")], new_window: false });
        queue(Request { action: Action::Open, files: vec![PathBuf::from("b")], new_window: false });
        assert_eq!(next_request().unwrap().files, vec![PathBuf::from("a")]);
        assert_eq!(next_request().unwrap().files, vec![PathBuf::from("b")]);
        assert!(next_request().is_none());
    }
}
