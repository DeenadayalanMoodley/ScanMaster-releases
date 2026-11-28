//! The pipe server every engine program shares: one request per connection, answered with frames
//! `u8 tag, u32 length (little endian), payload` (see `catalog/ENGINE-HOSTS.md`). Requests are served one
//! after the other: the models are not shared between threads.

use std::fs::File;
use std::io::{BufRead, BufReader, Write};
use std::os::windows::io::{AsRawHandle, FromRawHandle};
use std::path::PathBuf;
use windows::core::PCWSTR;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Storage::FileSystem::{FlushFileBuffers, PIPE_ACCESS_DUPLEX};
use windows::Win32::System::Pipes::{ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES, PIPE_WAIT};

pub const TAG_VOICE: u8 = 1;
pub const TAG_AUDIO: u8 = 2;
pub const TAG_DONE: u8 = 3;
pub const TAG_ERROR: u8 = 4;
/// The sample rate of the audio that follows, as decimal text; without it the audio is 24 000 Hz.
pub const TAG_FORMAT: u8 = 7;
/// One setting or capability of the engine (payload: `scanmaster_core::engine_options` line), after `OPTIONS`.
pub const TAG_OPTION: u8 = 8;

/// One voice an engine offers.
#[derive(Debug, Clone)]
pub struct VoiceInfo {
    pub id: String,
    pub name: String,
    pub locale: String,
    pub gender: String,
}

/// What an engine program does.
pub trait Engine {
    fn voices(&mut self) -> Vec<VoiceInfo>;
    /// Speaks `text`; `rate_percent` is the protocol's 50 + 15 * (-10..10). Returns mono audio and its rate.
    fn speak(&mut self, voice: &str, rate_percent: i32, text: &str) -> Result<(Vec<f32>, u32), String>;
    /// Like `speak`, with the speech pitch (ScanMaster's -50..50). Only an engine that offers the `native-pitch`
    /// capability is sent one; the others make no use of it.
    fn speak_pitched(&mut self, voice: &str, rate_percent: i32, pitch: i32, text: &str) -> Result<(Vec<f32>, u32), String> {
        let _ = pitch;
        self.speak(voice, rate_percent, text)
    }
    /// What the user can set, and what the program can do (`OPTIONS`); none by default.
    fn options(&mut self) -> Vec<scanmaster_core::engine_options::EngineOption> {
        Vec::new()
    }
    /// Sets an option (`SET`); it applies from the next `SPEAK`.
    fn set_option(&mut self, id: &str, _value: &str) -> Result<(), String> {
        Err(format!("this engine has no setting called {id}"))
    }
}

/// The command line: `--pipe <name> --models <folder> [--espeak <folder>]`.
pub struct Args {
    pub pipe: String,
    pub models: PathBuf,
    pub espeak: Option<PathBuf>,
}

/// The speed the engines use for a protocol rate: ScanMaster's own `1 + 0.1 * rate`.
pub fn speed_of(rate_percent: i32) -> f32 {
    1.0 + (rate_percent - 50) as f32 / 150.0
}

fn frame(out: &mut impl Write, tag: u8, payload: &[u8]) -> std::io::Result<()> {
    out.write_all(&[tag])?;
    out.write_all(&(payload.len() as u32).to_le_bytes())?;
    out.write_all(payload)
}

fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('t') => out.push('\t'),
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some('\\') => out.push('\\'),
            Some(other) => {
                out.push('\\');
                out.push(other);
            }
            None => out.push('\\'),
        }
    }
    out
}

fn serve(engine: &mut dyn Engine, file: &mut File) {
    let mut line = String::new();
    if BufReader::new(&*file).read_line(&mut line).is_err() {
        return;
    }
    let fields: Vec<&str> = line.trim_end_matches(['\r', '\n']).split('\t').collect();
    match fields[0] {
        "LIST" => {
            for v in engine.voices() {
                let _ = frame(file, TAG_VOICE, format!("{}\t{}\t{}\t{}", v.id, v.name, v.locale, v.gender).as_bytes());
            }
            let _ = frame(file, TAG_DONE, b"");
        }
        "OPTIONS" => {
            for option in engine.options() {
                let _ = frame(file, TAG_OPTION, option.to_line().as_bytes());
            }
            let _ = frame(file, TAG_DONE, b"");
        }
        "SET" if fields.len() >= 3 => match engine.set_option(fields[1], &unescape(fields[2])) {
            Ok(()) => {
                let _ = frame(file, TAG_DONE, b"");
            }
            Err(e) => {
                let _ = frame(file, TAG_ERROR, e.as_bytes());
            }
        },
        "SPEAK" if fields.len() >= 6 => {
            let rate = fields[2].parse::<i32>().unwrap_or(50);
            let pitch = fields[3].parse::<i32>().unwrap_or(0);
            match engine.speak_pitched(fields[1], rate, pitch, &unescape(&fields[5..].join("\t"))) {
                Ok((pcm, sample_rate)) => {
                    let bytes: Vec<u8> = pcm.iter().flat_map(|s| ((s.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes()).collect();
                    let _ = frame(file, TAG_FORMAT, sample_rate.to_string().as_bytes());
                    let _ = frame(file, TAG_AUDIO, &bytes);
                    let _ = frame(file, TAG_DONE, b"");
                }
                Err(e) => {
                    let _ = frame(file, TAG_ERROR, e.as_bytes());
                }
            }
        }
        _ => {
            let _ = frame(file, TAG_ERROR, b"unknown request");
        }
    }
}

fn arg(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned()
}

/// Runs an engine program: creates the pipe at once (so ScanMaster's first connection waits instead of
/// failing), loads the engine on the first request, and serves until it is killed.
pub fn run(open: fn(&Args) -> Result<Box<dyn Engine>, String>) {
    let argv: Vec<String> = std::env::args().collect();
    let Some(pipe) = arg(&argv, "--pipe") else {
        eprintln!("usage: <engine>-host --pipe <name> --models <folder> [--espeak <folder>]");
        std::process::exit(2);
    };
    let args = Args { pipe, models: PathBuf::from(arg(&argv, "--models").unwrap_or_else(|| ".".into())), espeak: arg(&argv, "--espeak").map(PathBuf::from) };
    let path: Vec<u16> = format!(r"\\.\pipe\{}", args.pipe).encode_utf16().chain(std::iter::once(0)).collect();
    let mut engine: Option<Result<Box<dyn Engine>, String>> = None;
    loop {
        let handle = unsafe { CreateNamedPipeW(PCWSTR(path.as_ptr()), PIPE_ACCESS_DUPLEX, PIPE_TYPE_BYTE | PIPE_WAIT, PIPE_UNLIMITED_INSTANCES, 1 << 20, 1 << 20, 0, None) };
        if handle.is_invalid() {
            return;
        }
        let _ = unsafe { ConnectNamedPipe(handle, None) };
        let mut file = unsafe { File::from_raw_handle(handle.0 as *mut _) };
        match engine.get_or_insert_with(|| open(&args)) {
            Ok(engine) => serve(engine.as_mut(), &mut file),
            Err(e) => {
                let _ = frame(&mut file, TAG_ERROR, e.as_bytes());
            }
        }
        let _ = file.flush();
        unsafe {
            let h = HANDLE(file.as_raw_handle() as *mut _);
            let _ = FlushFileBuffers(h);
            let _ = DisconnectNamedPipe(h);
        }
    }
}
