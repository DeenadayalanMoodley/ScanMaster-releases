//! The Kokoro speech engine as its own program, for the Plugin Manager's catalog (engine-host, protocol 1,
//! see `catalog/ENGINE-HOSTS.md`). It shares its speaking code with ScanMaster itself: the files below are
//! the application's own, so the two cannot drift apart.
//!
//!   kokoro-host --pipe <name> --models <folder with kokoro-v1.0.onnx and voices-v1.0.bin>
//!               [--espeak <folder with libespeak-ng.dll and espeak-ng-data (the Piper add-on)>]
//!
//! One request per connection, served one after the other (the model is not shared between threads).

#![allow(dead_code)]

#[path = "../../scanmaster-app/src/kokoro_espeak.rs"]
mod kokoro_espeak;
#[path = "../../scanmaster-app/src/kokoro_inference.rs"]
mod kokoro_inference;
#[path = "../../scanmaster-app/src/kokoro_japanese.rs"]
mod kokoro_japanese;
#[path = "../../scanmaster-app/src/kokoro_synth.rs"]
mod kokoro_synth;
#[path = "../../scanmaster-app/src/piper_espeak.rs"]
mod piper_espeak;

use scanmaster_core::kokoro::language::Lang;
use scanmaster_core::kokoro::KokoroPhonemizer;
use std::fs::File;
use std::io::{BufRead, BufReader, Write};
use std::os::windows::io::{AsRawHandle, FromRawHandle};
use std::path::{Path, PathBuf};
use windows::core::PCWSTR;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Storage::FileSystem::{FlushFileBuffers, PIPE_ACCESS_DUPLEX};
use windows::Win32::System::Pipes::{ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES, PIPE_WAIT};

const TAG_VOICE: u8 = 1;
const TAG_AUDIO: u8 = 2;
const TAG_DONE: u8 = 3;
const TAG_ERROR: u8 = 4;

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

struct Engine {
    inference: kokoro_inference::KokoroInference,
    espeak_dir: Option<PathBuf>,
    phonemizers: Vec<KokoroPhonemizer>,
}

impl Engine {
    fn load(models: &Path, espeak_dir: Option<PathBuf>) -> Result<Self, String> {
        let model = models.join("kokoro-v1.0.onnx");
        if !model.is_file() {
            return Err(format!("{} is missing.", model.display()));
        }
        let inference = kokoro_inference::KokoroInference::load(&model, &models.join("voices-v1.0.bin"))?;
        Ok(Self { inference, espeak_dir, phonemizers: Vec::new() })
    }

    /// Every voice ScanMaster can speak: those of the pack whose language it can phonemise, and the
    /// isiZulu, isiXhosa and Setswana readings of the Spanish, Italian and Portuguese ones.
    fn voices(&self) -> Vec<String> {
        let mut ids: Vec<String> = self
            .inference
            .voice_ids()
            .into_iter()
            .filter(|id| Lang::of_voice(id).is_some_and(|l| l.is_supported()))
            .map(str::to_string)
            .collect();
        let bantu: Vec<String> = ids
            .iter()
            .filter(|id| Lang::BANTU_BASE_VOICES.contains(&id.as_str()))
            .flat_map(|id| ["zu", "xh", "tn"].map(|code| format!("{id}@{code}")))
            .collect();
        ids.extend(bantu);
        ids.sort_unstable();
        ids
    }

    fn phonemizer(&mut self, lang: Lang) -> Result<&KokoroPhonemizer, String> {
        if !self.phonemizers.iter().any(|p| p.lang() == lang) {
            let espeak: Option<std::sync::Arc<dyn scanmaster_core::kokoro::espeak_map::Espeak>> =
                self.espeak_dir.as_deref().and_then(kokoro_espeak::KokoroEspeak::in_dir).map(|e| std::sync::Arc::new(e) as _);
            let reader = if lang == Lang::Ja { Some(kokoro_japanese::shared()?) } else { None };
            self.phonemizers.push(KokoroPhonemizer::new_with_reader(lang, espeak, reader)?);
        }
        Ok(self.phonemizers.iter().find(|p| p.lang() == lang).expect("just added"))
    }

    fn speak(&mut self, voice: &str, rate_percent: i32, text: &str) -> Result<(Vec<f32>, u32), String> {
        let lang = Lang::of_voice(voice).ok_or_else(|| format!("{voice} is not a Kokoro voice."))?;
        if !self.voices().iter().any(|v| v == voice) {
            return Err(format!("{voice} is not one of the Kokoro voices."));
        }
        // The protocol's rate is 50 + 15 * (-10..10); ScanMaster's own Kokoro speed is 1 + 0.1 * that rate.
        let speed = 1.0 + (rate_percent - 50) as f32 / 150.0;
        self.phonemizer(lang)?;
        let phonemizer = self.phonemizers.iter().find(|p| p.lang() == lang).expect("just added");
        kokoro_synth::speak(&mut self.inference, phonemizer, voice, text, speed)
    }
}

fn describe(voice: &str) -> String {
    let lang = Lang::of_voice(voice).map_or("", |l| l.display_name());
    let gender = match voice.chars().nth(1) {
        Some('f') => "Female",
        Some('m') => "Male",
        _ => "",
    };
    format!("{voice}\t{voice}\t{lang}\t{gender}")
}

fn serve(engine: &mut Engine, file: &mut File) {
    let mut line = String::new();
    if BufReader::new(&*file).read_line(&mut line).is_err() {
        return;
    }
    let fields: Vec<&str> = line.trim_end_matches(['\r', '\n']).split('\t').collect();
    match fields[0] {
        "LIST" => {
            for v in engine.voices() {
                let _ = frame(file, TAG_VOICE, describe(&v).as_bytes());
            }
            let _ = frame(file, TAG_DONE, b"");
        }
        "SPEAK" if fields.len() >= 6 => {
            let rate = fields[2].parse::<i32>().unwrap_or(50);
            match engine.speak(fields[1], rate, &unescape(&fields[5..].join("\t"))) {
                Ok((pcm, _rate)) => {
                    let bytes: Vec<u8> = pcm.iter().flat_map(|s| ((s.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes()).collect();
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

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let Some(pipe) = arg(&args, "--pipe") else {
        eprintln!("usage: kokoro-host --pipe <name> --models <folder> [--espeak <folder>]");
        std::process::exit(2);
    };
    let models = PathBuf::from(arg(&args, "--models").unwrap_or_else(|| ".".into()));
    let espeak_dir = arg(&args, "--espeak").map(PathBuf::from);
    let path: Vec<u16> = format!(r"\\.\pipe\{pipe}").encode_utf16().chain(std::iter::once(0)).collect();
    // The pipe exists before the model is loaded, so ScanMaster's first connection waits instead of failing.
    let mut engine: Option<Result<Engine, String>> = None;
    loop {
        let handle = unsafe { CreateNamedPipeW(PCWSTR(path.as_ptr()), PIPE_ACCESS_DUPLEX, PIPE_TYPE_BYTE | PIPE_WAIT, PIPE_UNLIMITED_INSTANCES, 1 << 20, 1 << 20, 0, None) };
        if handle.is_invalid() {
            return;
        }
        let _ = unsafe { ConnectNamedPipe(handle, None) };
        let mut file = unsafe { File::from_raw_handle(handle.0 as *mut _) };
        match engine.get_or_insert_with(|| Engine::load(&models, espeak_dir.clone())) {
            Ok(engine) => serve(engine, &mut file),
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
