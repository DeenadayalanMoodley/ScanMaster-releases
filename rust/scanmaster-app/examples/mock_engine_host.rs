//! A tiny engine program speaking protocol 1 (see `engine_host.rs`), for testing the hosted-engine runtime:
//! two voices, and a tone as long as the text is for SPEAK.
//!   mock_engine_host --pipe <name> [--fail]
//! With --fail every SPEAK answers with an ERROR frame.

use std::fs::File;
use std::io::{BufRead, BufReader, Write};
use std::os::windows::io::FromRawHandle;
use windows::core::PCWSTR;
use windows::Win32::Storage::FileSystem::PIPE_ACCESS_DUPLEX;
use windows::Win32::System::Pipes::{ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES, PIPE_WAIT};

const VOICE: u8 = 1;
const AUDIO: u8 = 2;
const DONE: u8 = 3;
const ERROR: u8 = 4;

fn frame(out: &mut impl Write, tag: u8, payload: &[u8]) -> std::io::Result<()> {
    out.write_all(&[tag])?;
    out.write_all(&(payload.len() as u32).to_le_bytes())?;
    out.write_all(payload)
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let pipe = args.iter().position(|a| a == "--pipe").and_then(|i| args.get(i + 1)).expect("--pipe <name>");
    let fail = args.iter().any(|a| a == "--fail");
    let path: Vec<u16> = format!(r"\\.\pipe\{pipe}").encode_utf16().chain(std::iter::once(0)).collect();
    loop {
        let handle = unsafe { CreateNamedPipeW(PCWSTR(path.as_ptr()), PIPE_ACCESS_DUPLEX, PIPE_TYPE_BYTE | PIPE_WAIT, PIPE_UNLIMITED_INSTANCES, 65536, 65536, 0, None) };
        if handle.is_invalid() {
            return;
        }
        let _ = unsafe { ConnectNamedPipe(handle, None) };
        let mut file = unsafe { File::from_raw_handle(handle.0 as *mut _) };
        let mut line = String::new();
        if BufReader::new(&file).read_line(&mut line).is_ok() {
            let fields: Vec<&str> = line.trim_end_matches(['\r', '\n']).split('\t').collect();
            match fields[0] {
                "LIST" => {
                    let _ = frame(&mut file, VOICE, b"mock-a\tMock A\ten-US\tFemale");
                    let _ = frame(&mut file, VOICE, b"mock-b\tMock B\tfr-FR\tMale");
                    let _ = frame(&mut file, DONE, b"");
                }
                "SPEAK" if fail => {
                    let _ = frame(&mut file, ERROR, b"the mock engine was told to fail");
                }
                "SPEAK" => {
                    let text = fields.get(5).copied().unwrap_or("");
                    let samples = 2400 * text.chars().count().max(1);
                    let pcm: Vec<u8> = (0..samples).flat_map(|i| (((i as f32 * 0.05).sin() * 8000.0) as i16).to_le_bytes()).collect();
                    let _ = frame(&mut file, AUDIO, &pcm);
                    let _ = frame(&mut file, DONE, b"");
                }
                _ => {
                    let _ = frame(&mut file, ERROR, b"unknown request");
                }
            }
            let _ = file.flush();
            unsafe {
                let _ = windows::Win32::Storage::FileSystem::FlushFileBuffers(windows::Win32::Foundation::HANDLE(std::os::windows::io::AsRawHandle::as_raw_handle(&file) as *mut _));
            }
        }
        unsafe {
            let _ = DisconnectNamedPipe(windows::Win32::Foundation::HANDLE(std::os::windows::io::AsRawHandle::as_raw_handle(&file) as *mut _));
        }
        drop(file);
    }
}
