//! The "LFM3 Audio" speech engine: Liquid AI's LFM3 Audio 2B model, run by the native helper
//! (`LFM3Host.exe`, with its llama.cpp runtime) from the "LFM3 Audio" NVDA add-on. ScanMaster starts
//! the helper itself and talks to it over its standard input and output, so it works from a portable
//! ScanMaster folder and nothing is installed or registered.
//!
//! Everything is under `<home>/speech/lfm3audio/`:
//!   models/<revision>/*.gguf    the model and its audio projector (Plugin Manager downloads them)
//!   LFM3Host.exe, runtime/      the helper and its DLLs (Plugin Manager > Import engine, from the
//!                               user's own lfm3Audio-*.nvda-addon; they are not redistributed)
//!   licenses/                   the licences that came with the add-on
//!
//! Speaking is the add-on's: the language and gender pick one of 38 voices (the model is prompted with
//! them), text goes to the helper in pieces of at most 300 characters, and audio comes back as 24 kHz
//! mono floats. Rate is the add-on's scale (its 0..100 slider is a speed of 2^((slider-50)/50), 1.0 at
//! the middle); ScanMaster's -10..10 maps onto that slider, so 0 is the add-on's default of 50.
//!
//! Wire protocol (little endian): a request is `magic, operation, request id, length, voice` (five u32)
//! and the UTF-8 text; a reply frame is `magic, event, request id, length` (four u32) and the payload.
//! Operations: 1 speak, 2 cancel, 3 shut down. Events: 1 ready (payload: the backend's name), 2 audio
//! (float32 samples), 3 done, 4 cancelled, 5 error (payload: the message).

use std::io::{Read, Write};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError};
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub const ENGINE: &str = "lfm3audio";
pub const SAMPLE_RATE: u32 = 24_000;

const MAGIC: u32 = 0x334D_464C;
const MAX_INPUT: usize = 300;
const MAX_FRAME_BYTES: usize = 4 * 1024 * 1024;
const START_TIMEOUT: Duration = Duration::from_secs(120);
const FRAME_TIMEOUT: Duration = Duration::from_secs(60);
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// The model revision and files the add-on pins (name, size, sha256).
pub const REVISION: &str = "02355c1a141e464a064f2ab2c276638dbcb7f38a";
pub const MODEL_FILES: [(&str, u64, &str); 2] = [
    ("LFM3-Audio-2B-Q4_K_M.gguf", 1_099_626_016, "9a773289bd321ed879cd3a76545f6aca506e403851a45fb315420aee45625be2"),
    ("mmproj-LFM3-Audio-2B-Q8_0.gguf", 303_811_840, "2b6648b1fd48af16aa0877b0592b144d15070783673e038a379fdbc51d40e365"),
];

/// The languages the model speaks, in the add-on's order: each has a female voice (index * 2) and a male one (+ 1).
pub const LANGUAGES: [(&str, &str); 19] = [
    ("en_GB", "English (United Kingdom)"),
    ("en_US", "English (United States)"),
    ("ar", "Arabic"),
    ("da", "Danish"),
    ("de", "German"),
    ("el", "Greek"),
    ("fi", "Finnish"),
    ("fr", "French"),
    ("he", "Hebrew"),
    ("it", "Italian"),
    ("ja", "Japanese"),
    ("ko", "Korean"),
    ("nl", "Dutch"),
    ("pl", "Polish"),
    ("pt", "Portuguese"),
    ("es", "Spanish"),
    ("sv", "Swedish"),
    ("tr", "Turkish"),
    ("zh", "Chinese"),
];

/// One of the 38 voices.
#[derive(Debug, Clone, PartialEq)]
pub struct Lfm3Voice {
    /// The id ScanMaster stores: `en_US-female`.
    pub id: String,
    /// The number the helper is given.
    pub index: u32,
    pub language_code: &'static str,
    pub language_label: &'static str,
    /// `Female` or `Male`.
    pub gender: &'static str,
}

/// Every voice, grouped as the add-on lists them (by language, female then male).
pub fn all_voices() -> Vec<Lfm3Voice> {
    LANGUAGES
        .iter()
        .enumerate()
        .flat_map(|(i, (code, label))| {
            [("female", "Female"), ("male", "Male")].into_iter().enumerate().map(move |(g, (key, gender))| Lfm3Voice {
                id: format!("{code}-{key}"),
                index: (i * 2 + g) as u32,
                language_code: code,
                language_label: label,
                gender,
            })
        })
        .collect()
}

pub fn voice_by_id(id: &str) -> Option<Lfm3Voice> {
    all_voices().into_iter().find(|v| v.id == id)
}

/// The voice to use when none (or an unknown one) is chosen: the add-on's first, British English female.
pub fn default_voice_id() -> String {
    all_voices()[0].id.clone()
}

/// The add-on's rate scale: its 0..100 slider is a speed of 2^((slider - 50) / 50), 1.0 in the middle.
/// ScanMaster's rate (-50..50 units) is that slider moved by the same number, 0 being the add-on's default (50).
/// With the add-on's "Rate boost" on, twice that (its 100 is then four times as fast).
pub fn speed_for_rate(sapi_rate: i32, boost: bool) -> f32 {
    let slider = (50 + scanmaster_core::speech_levels::clamp(sapi_rate)) as f32;
    2f32.powf((slider - 50.0) / 50.0) * if boost { 2.0 } else { 1.0 }
}

/// The add-on's pitch scale: its 0..100 slider is a pitch factor of 2^((slider - 50) / 100), 1.0 in the middle
/// (half an octave either way at the ends). ScanMaster's pitch (-50..50 units) is that slider moved by the same number, so this
/// gives the shift in semitones: 0.12 per unit.
pub fn semitones_for_pitch(pitch_setting: i32) -> f32 {
    let slider = (50 + scanmaster_core::speech_levels::clamp(pitch_setting)) as f32;
    12.0 * (slider - 50.0) / 100.0
}

/// The pitch (ScanMaster's -50..50 units, from the speech slider and the style) the next speech is made with. It is
/// made here, with the add-on's scale, so ScanMaster's own pitch shift is not applied to this engine.
static PITCH: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);

pub fn set_pitch(pitch_setting: i32) {
    PITCH.store(scanmaster_core::speech_levels::clamp(pitch_setting), std::sync::atomic::Ordering::Relaxed);
}

fn setting_bool(key: &str, default: bool) -> bool {
    crate::preferences_db_for_dialogs().map_or(default, |db| db.get_setting_bool(key, default))
}

/// Preferences > Speech: speak on the graphics card when there is one (the add-on's "use GPU", on to start with).
pub fn use_gpu() -> bool {
    setting_bool("prefs.lfm3_use_gpu", true)
}

/// Preferences > Speech: the add-on's "Rate boost" (twice as fast, off to start with).
pub fn rate_boost() -> bool {
    setting_bool("prefs.lfm3_rate_boost", false)
}

/// The NVIDIA accelerator the add-on can download (llama.cpp's CUDA build); the Plugin Manager entry
/// "LFM3 Audio NVIDIA accelerator" unpacks it here.
pub const ACCELERATOR_REVISION: &str = "llama-b12014-cuda13.4-x64";
const ACCELERATOR_REQUIRED: [&str; 10] =
    ["llama.dll", "mtmd.dll", "ggml.dll", "ggml-base.dll", "ggml-cuda.dll", "ggml-cpu-x64.dll", "libomp.dll", "cublas64_13.dll", "cublasLt64_13.dll", "cudart64_13.dll"];

fn accelerator_dir(home_dir: &str) -> PathBuf {
    engine_dir(home_dir).join("accelerators").join(ACCELERATOR_REVISION)
}

/// Whether the NVIDIA accelerator is installed whole.
pub fn accelerator_present(home_dir: &str) -> bool {
    let d = accelerator_dir(home_dir);
    ACCELERATOR_REQUIRED.iter().all(|f| d.join(f).is_file())
}

fn engine_dir(home_dir: &str) -> PathBuf {
    scanmaster_core::app_paths::addon_path(Path::new(home_dir), "speech/lfm3audio")
}

fn model_dir(home_dir: &str) -> PathBuf {
    engine_dir(home_dir).join("models").join(REVISION)
}

/// Whether the helper and its runtime were imported from the add-on.
pub fn runtime_present(home_dir: &str) -> bool {
    let d = engine_dir(home_dir);
    d.join("LFM3Host.exe").is_file() && d.join("runtime").join("llama.dll").is_file()
}

/// Whether the model files are all there, whole.
pub fn model_present(home_dir: &str) -> bool {
    let d = model_dir(home_dir);
    MODEL_FILES.iter().all(|(name, size, _)| d.join(name).metadata().is_ok_and(|m| m.is_file() && m.len() == *size))
}

/// Whether the engine can be used: the helper, its runtime and the model.
pub fn is_ready(home_dir: &str) -> bool {
    runtime_present(home_dir) && model_present(home_dir)
}

/// What is missing, in words (for the Plugin Manager and error messages).
pub fn missing(home_dir: &str) -> Option<&'static str> {
    if !model_present(home_dir) {
        Some("The LFM3 Audio model is not installed. Install the LFM3 Audio add-on in the Plugin Manager.")
    } else if !runtime_present(home_dir) {
        Some("The LFM3 Audio engine is not imported. In the Plugin Manager choose Import engine and pick lfm3Audio-*.nvda-addon.")
    } else {
        None
    }
}

/// Unpacks the helper, its DLLs and the licences from the NVDA add-on (`lfm3Audio-*.nvda-addon`, a zip).
/// Returns how many files were written.
pub fn import_addon(home_dir: &str, addon: &Path, mut progress: impl FnMut(&str)) -> Result<usize, String> {
    stop_host();
    let dir = engine_dir(home_dir);
    let file = std::fs::File::open(addon).map_err(|e| format!("cannot open {}: {e}", addon.display()))?;
    let mut zip = zip::ZipArchive::new(file).map_err(|e| format!("{} is not an NVDA add-on: {e}", addon.display()))?;
    let mut count = 0;
    let mut found_host = false;
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(|e| e.to_string())?;
        if entry.is_dir() {
            continue;
        }
        let Some(relative) = entry.enclosed_name() else { continue };
        let name = relative.to_string_lossy().replace('\\', "/");
        let target = if name == "synthDrivers/lfm3Audio/LFM3Host.exe" {
            found_host = true;
            dir.join("LFM3Host.exe")
        } else if let Some(dll) = name.strip_prefix("synthDrivers/lfm3Audio/runtime/").filter(|n| !n.contains('/') && !n.is_empty()) {
            dir.join("runtime").join(dll)
        } else if let Some(doc) = name.strip_prefix("licenses/").filter(|n| !n.contains('/') && !n.is_empty()) {
            dir.join("licenses").join(doc)
        } else {
            continue;
        };
        progress(relative.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default().as_str());
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("cannot create {}: {e}", parent.display()))?;
        }
        let mut out = std::fs::File::create(&target).map_err(|e| format!("cannot write {}: {e}", target.display()))?;
        std::io::copy(&mut entry, &mut out).map_err(|e| format!("cannot write {}: {e}", target.display()))?;
        count += 1;
    }
    if !found_host {
        return Err(format!("{} has no LFM3Host.exe (is it the LFM3 Audio add-on?)", addon.display()));
    }
    if !runtime_present(home_dir) {
        return Err("the add-on has no runtime folder with llama.dll".into());
    }
    Ok(count)
}

/// One reply frame from the helper.
type Frame = (u32, u32, Vec<u8>);

struct Host {
    child: Child,
    stdin: ChildStdin,
    frames: Receiver<Frame>,
    home_dir: String,
    next_request: u32,
    backend: String,
    /// Whether it was started to use the graphics card (a change of the setting restarts it).
    gpu_wanted: bool,
    _job: Option<crate::neural_voices::JobGuard>,
}

impl Drop for Host {
    fn drop(&mut self) {
        // Ask it to stop, then make sure (closing the job also ends anything it started).
        let _ = self.stdin.write_all(&request_bytes(3, 0, "", 0));
        drop(self._job.take());
        let _ = self.child.kill();
        let _ = self.child.wait();
        std::thread::sleep(Duration::from_millis(300));
    }
}

static HOST: Mutex<Option<Host>> = Mutex::new(None);

/// Stops the helper, so its files can be changed or removed.
pub fn stop_host() {
    *HOST.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

fn request_bytes(operation: u32, request: u32, text: &str, voice: u32) -> Vec<u8> {
    let payload = text.as_bytes();
    let mut out = Vec::with_capacity(20 + payload.len());
    for v in [MAGIC, operation, request, payload.len() as u32, voice] {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out.extend_from_slice(payload);
    out
}

fn read_frame(r: &mut impl Read) -> std::io::Result<Frame> {
    let mut head = [0u8; 16];
    r.read_exact(&mut head)?;
    let word = |i: usize| u32::from_le_bytes([head[i * 4], head[i * 4 + 1], head[i * 4 + 2], head[i * 4 + 3]]);
    let (magic, event, request, size) = (word(0), word(1), word(2), word(3) as usize);
    if magic != MAGIC || !(1..=5).contains(&event) || size > MAX_FRAME_BYTES {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "invalid reply from the LFM3 helper"));
    }
    let mut payload = vec![0u8; size];
    r.read_exact(&mut payload)?;
    Ok((event, request, payload))
}

/// Starts the helper and waits until the model is loaded. `gpu` asks for the graphics card (Vulkan).
fn start(home_dir: &str, runtime: &Path, gpu: bool) -> Result<Host, String> {
    let dir = engine_dir(home_dir);
    let models = model_dir(home_dir);
    // The DLLs are found through PATH (the helper's own folder has none): the runtime's, then ScanMaster's
    // own (the Visual C++ runtime), then NVDA's if it is installed, which the add-on relies on too.
    let mut path = vec![runtime.to_path_buf().into_os_string()];
    if let Some(exe_dir) = std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf)) {
        path.push(exe_dir.into_os_string());
    }
    for var in ["ProgramFiles(x86)", "ProgramFiles"] {
        if let Some(nvda) = std::env::var_os(var).map(|p| PathBuf::from(p).join("NVDA")).filter(|p| p.is_dir()) {
            path.push(nvda.into_os_string());
        }
    }
    if let Some(existing) = std::env::var_os("PATH") {
        path.push(existing);
    }
    let path = std::env::join_paths(path).map_err(|e| e.to_string())?;
    let mut child = Command::new(dir.join("LFM3Host.exe"))
        .arg(models.join(MODEL_FILES[0].0))
        .arg(models.join(MODEL_FILES[1].0))
        .arg(if gpu { "1" } else { "0" })
        .arg(runtime)
        .current_dir(runtime)
        .env("PATH", path)
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("cannot start the LFM3 helper: {e}"))?;
    let job = crate::neural_voices::kill_on_close_job(&child);
    let stdin = child.stdin.take().ok_or("no input pipe to the LFM3 helper")?;
    let mut stdout = child.stdout.take().ok_or("no output pipe from the LFM3 helper")?;
    let (tx, frames) = channel::<Frame>();
    std::thread::spawn(move || {
        while let Ok(frame) = read_frame(&mut stdout) {
            if tx.send(frame).is_err() {
                break;
            }
        }
    });
    let mut host = Host { child, stdin, frames, home_dir: home_dir.to_string(), gpu_wanted: gpu, next_request: 0, backend: String::new(), _job: job };
    let deadline = Instant::now() + START_TIMEOUT;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match host.frames.recv_timeout(left.min(Duration::from_millis(500))) {
            Ok((1, _, data)) => {
                host.backend = String::from_utf8_lossy(&data).into_owned();
                return Ok(host);
            }
            Ok((5, 0, data)) => return Err(String::from_utf8_lossy(&data).into_owned()),
            Ok(_) => {}
            Err(RecvTimeoutError::Timeout) => {
                if Instant::now() >= deadline {
                    return Err("Loading the LFM3 Audio model took too long.".into());
                }
                if host.child.try_wait().map(|s| s.is_some()).unwrap_or(true) {
                    return Err("The LFM3 helper stopped while loading the model.".into());
                }
            }
            Err(RecvTimeoutError::Disconnected) => return Err("The LFM3 helper stopped while loading the model.".into()),
        }
    }
}

/// Starts the helper the way the add-on does: with the setting for the graphics card on, the NVIDIA accelerator
/// first when it is installed (kept only if it really runs on CUDA), then the bundled runtime on the graphics
/// card (Vulkan), then on the processor; with it off, on the processor only.
fn start_best(home_dir: &str, gpu: bool) -> Result<Host, String> {
    let bundled = engine_dir(home_dir).join("runtime");
    let mut failures: Vec<String> = Vec::new();
    if gpu && accelerator_present(home_dir) {
        match start(home_dir, &accelerator_dir(home_dir), true) {
            Ok(host) if host.backend == "GPU (CUDA)" => return Ok(host),
            Ok(host) => failures.push(format!("the NVIDIA accelerator ran on {}", host.backend)),
            Err(e) => failures.push(format!("the NVIDIA accelerator: {e}")),
        }
    }
    if gpu {
        match start(home_dir, &bundled, true) {
            Ok(host) => return Ok(host),
            Err(e) => failures.push(format!("graphics card: {e}")),
        }
    }
    start(home_dir, &bundled, false).map_err(|e| {
        failures.push(format!("processor: {e}"));
        failures.join("; ")
    })
}

/// The running helper for `home_dir`, started if needed (and again when the graphics card setting changed).
fn with_host<T>(home_dir: &str, f: impl FnOnce(&mut Host) -> Result<T, String>) -> Result<T, String> {
    let mut guard = HOST.lock().unwrap_or_else(|e| e.into_inner());
    let gpu = use_gpu();
    let stale = match guard.as_mut() {
        Some(h) => h.home_dir != home_dir || h.gpu_wanted != gpu || h.child.try_wait().map(|s| s.is_some()).unwrap_or(true),
        None => true,
    };
    if stale {
        *guard = None;
        if let Some(why) = missing(home_dir) {
            return Err(why.to_string());
        }
        *guard = Some(start_best(home_dir, gpu)?);
    }
    f(guard.as_mut().expect("helper was just started"))
}

/// The helper's backend (`GPU (Vulkan)`, `CPU`, ...), starting it if needed.
pub fn backend(home_dir: &str) -> Result<String, String> {
    with_host(home_dir, |h| Ok(h.backend.clone()))
}

/// Cuts `text` into pieces of at most `limit` characters, at spaces where it can (the add-on's rule).
pub fn chunks(text: &str, limit: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest: Vec<char> = text.replace('\0', " ").trim().chars().collect();
    while rest.len() > limit {
        let cut = rest[..=limit].iter().rposition(|c| *c == ' ').filter(|&i| i >= limit / 2).unwrap_or(limit);
        out.push(rest[..cut].iter().collect::<String>());
        let after: String = rest[cut..].iter().collect();
        rest = after.trim_start().chars().collect();
    }
    if !rest.is_empty() {
        out.push(rest.iter().collect());
    }
    out.into_iter().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect()
}

fn speak_piece(host: &mut Host, voice: u32, text: &str, pcm: &mut Vec<f32>) -> Result<(), String> {
    host.next_request = host.next_request % 0xFFFF_FFFF + 1;
    let id = host.next_request;
    // Anything left from an earlier, cancelled request is not wanted.
    while host.frames.try_recv().is_ok() {}
    host.stdin.write_all(&request_bytes(1, id, text, voice)).and_then(|_| host.stdin.flush()).map_err(|e| format!("the LFM3 helper stopped accepting requests: {e}"))?;
    let mut deadline = Instant::now() + FRAME_TIMEOUT;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        let (event, owner, data) = host.frames.recv_timeout(left).map_err(|e| match e {
            RecvTimeoutError::Timeout => "The LFM3 helper did not return audio.".to_string(),
            RecvTimeoutError::Disconnected => "The LFM3 helper stopped unexpectedly.".to_string(),
        })?;
        if owner != id {
            continue;
        }
        deadline = Instant::now() + FRAME_TIMEOUT;
        match event {
            2 => {
                if data.len() % 4 != 0 {
                    return Err("invalid audio from the LFM3 helper".into());
                }
                pcm.extend(data.chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])));
            }
            3 | 4 => return Ok(()),
            5 => return Err(String::from_utf8_lossy(&data).into_owned()),
            _ => {}
        }
    }
}

/// Speaks `text` with the voice `voice_id` and returns the audio (mono, 24 kHz), sped up or slowed down by
/// the add-on's rate scale (`sapi_rate` is ScanMaster's -10..10).
pub fn synthesize(home_dir: &str, voice_id: &str, text: &str, sapi_rate: i32) -> Result<(Vec<f32>, u32), String> {
    synthesize_timed(home_dir, voice_id, text, sapi_rate).map(|(pcm, rate, _)| (pcm, rate))
}

/// Like `synthesize`, and where each word of `text` is in the audio: `(sample, UTF-16 offset in text)`. The model
/// gives no word timing, so the words are placed from the audio itself (`scanmaster_core::word_timing`), before
/// the speed and pitch change, and moved with them.
pub fn synthesize_timed(home_dir: &str, voice_id: &str, text: &str, sapi_rate: i32) -> Result<(Vec<f32>, u32, Vec<(usize, u32)>), String> {
    let voice = voice_by_id(voice_id).ok_or_else(|| format!("{voice_id} is not one of the LFM3 Audio voices."))?;
    // The model reads plain text and guesses at numbers and addresses, so they are written the way they are said
    // first (see `spoken_text`). The word positions below are still found in the text as it was.
    let pieces = chunks(&scanmaster_core::spoken_text::spoken_form(text, voice.language_code), MAX_INPUT);
    if pieces.is_empty() {
        return Ok((Vec::new(), SAMPLE_RATE, Vec::new()));
    }
    let mut pcm = Vec::new();
    for piece in &pieces {
        let before = pcm.len();
        // A helper that died since the last request is replaced once.
        let first = with_host(home_dir, |h| speak_piece(h, voice.index, piece, &mut pcm));
        if let Err(e) = first {
            let dead = HOST.lock().unwrap_or_else(|e| e.into_inner()).as_mut().is_some_and(|h| h.child.try_wait().map(|s| s.is_some()).unwrap_or(true));
            if !dead {
                return Err(e);
            }
            stop_host();
            pcm.truncate(before);
            with_host(home_dir, |h| speak_piece(h, voice.index, piece, &mut pcm))?;
        }
    }
    // Speed and pitch in one pass, on the add-on's scales (what its Sonic stream does to the whole text).
    let speed = speed_for_rate(sapi_rate, rate_boost());
    let semitones = semitones_for_pitch(PITCH.load(std::sync::atomic::Ordering::Relaxed));
    let words = scanmaster_core::word_timing::estimate(text, &pcm, SAMPLE_RATE)
        .into_iter()
        .map(|(sample, at)| (((sample as f32) / speed) as usize, at))
        .collect();
    Ok((scanmaster_core::pitch::speed_and_pitch(&pcm, SAMPLE_RATE, speed, semitones), SAMPLE_RATE, words))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_voices_follow_the_addons_numbering() {
        let v = all_voices();
        assert_eq!(v.len(), 38);
        assert_eq!((v[0].id.as_str(), v[0].index), ("en_GB-female", 0));
        assert_eq!((v[1].id.as_str(), v[1].index), ("en_GB-male", 1));
        assert_eq!((v[2].id.as_str(), v[2].index, v[2].language_label), ("en_US-female", 2, "English (United States)"));
        assert_eq!(voice_by_id("zh-male").map(|x| x.index), Some(37));
        assert!(voice_by_id("xx-female").is_none());
    }

    #[test]
    fn the_rate_is_the_addons_scale() {
        // The add-on: speed = 2 ** ((slider - 50) / 50); ScanMaster 0 is its default slider, 50.
        assert!((speed_for_rate(0, false) - 1.0).abs() < 1e-6);
        assert!((speed_for_rate(50, false) - 2.0).abs() < 1e-6, "slider 100 is twice as fast");
        assert!((speed_for_rate(-50, false) - 0.5).abs() < 1e-6, "slider 0 is half as fast");
        assert!((speed_for_rate(25, false) - 2f32.powf(0.5)).abs() < 1e-6);
        assert_eq!(speed_for_rate(999, false), speed_for_rate(50, false));
        // Rate boost doubles it: the add-on's 100 is then four times as fast.
        assert!((speed_for_rate(0, true) - 2.0).abs() < 1e-6);
        assert!((speed_for_rate(50, true) - 4.0).abs() < 1e-6);
    }

    #[test]
    fn the_pitch_is_the_addons_scale() {
        // The add-on: factor = 2 ** ((slider - 50) / 100): half an octave (6 semitones) at either end.
        assert_eq!(semitones_for_pitch(0), 0.0);
        assert!((semitones_for_pitch(50) - 6.0).abs() < 1e-5);
        assert!((semitones_for_pitch(-50) + 6.0).abs() < 1e-5);
        assert!((semitones_for_pitch(25) - 3.0).abs() < 1e-5);
        assert_eq!(semitones_for_pitch(400), semitones_for_pitch(50));
    }

    #[test]
    fn long_text_is_cut_at_spaces_in_pieces_of_at_most_300() {
        let text = "word ".repeat(200);
        let pieces = chunks(&text, MAX_INPUT);
        assert!(pieces.len() >= 4);
        assert!(pieces.iter().all(|p| p.chars().count() <= MAX_INPUT && !p.starts_with(' ') && !p.ends_with(' ')));
        assert_eq!(pieces.join(" "), text.trim());
        assert_eq!(chunks("short", MAX_INPUT), vec!["short"]);
        assert!(chunks("  \0 ", MAX_INPUT).is_empty());
        let unbroken = "x".repeat(700);
        assert_eq!(chunks(&unbroken, MAX_INPUT).iter().map(|p| p.len()).collect::<Vec<_>>(), vec![300, 300, 100]);
    }

    #[test]
    fn requests_are_framed_as_the_helper_expects() {
        let r = request_bytes(1, 7, "hi", 5);
        assert_eq!(r.len(), 22);
        assert_eq!(u32::from_le_bytes(r[0..4].try_into().unwrap()), 0x334D_464C);
        assert_eq!(u32::from_le_bytes(r[4..8].try_into().unwrap()), 1);
        assert_eq!(u32::from_le_bytes(r[8..12].try_into().unwrap()), 7);
        assert_eq!(u32::from_le_bytes(r[12..16].try_into().unwrap()), 2);
        assert_eq!(u32::from_le_bytes(r[16..20].try_into().unwrap()), 5);
        assert_eq!(&r[20..], b"hi");
    }

    #[test]
    fn reply_frames_are_read_and_checked() {
        let mut ok = Vec::new();
        for v in [MAGIC, 2, 9, 4] {
            ok.extend_from_slice(&v.to_le_bytes());
        }
        ok.extend_from_slice(&1.0f32.to_le_bytes());
        let (event, owner, data) = read_frame(&mut ok.as_slice()).unwrap();
        assert_eq!((event, owner, data.len()), (2, 9, 4));
        let mut bad = Vec::new();
        for v in [0u32, 2, 9, 0] {
            bad.extend_from_slice(&v.to_le_bytes());
        }
        assert!(read_frame(&mut bad.as_slice()).is_err());
    }
}

#[cfg(test)]
mod live_tests {
    /// Downloads the model through the Plugin Manager's code, imports the helper from the add-on and speaks:
    /// LFM3_ADDON=<lfm3Audio-*.nvda-addon> cargo test -p scanmaster-app lfm3_audio::live -- --ignored --nocapture
    #[test]
    #[ignore]
    fn live_installs_imports_and_speaks() {
        let addon_file = std::path::PathBuf::from(std::env::var("LFM3_ADDON").expect("LFM3_ADDON"));
        let home = std::env::temp_dir().join("sm-lfm3-live-test");
        std::fs::create_dir_all(&home).unwrap();
        let home_s = home.to_string_lossy().into_owned();
        let addon = scanmaster_core::addon_catalog::find("lfm3audio").unwrap();
        if crate::addon_manager::get_status(&home, &addon) != scanmaster_core::addon_models::AddonStatus::Installed {
            let started = std::time::Instant::now();
            crate::addon_manager::install(&home, &addon, "ScanMaster-test", None, |_| {}).expect("download the model");
            println!("model downloaded and verified in {:.0?}", started.elapsed());
        }
        assert!(super::model_present(&home_s));
        let count = super::import_addon(&home_s, &addon_file, |_| {}).expect("import");
        println!("imported {count} files");
        assert!(super::is_ready(&home_s));
        let started = std::time::Instant::now();
        let backend = super::backend(&home_s).expect("start the helper");
        println!("helper ready on {backend} in {:.1?}", started.elapsed());
        let text = "The quick brown fox jumps over the lazy dog. Speech should sound natural.";
        let mut seconds = Vec::new();
        for (voice, rate) in [("en_US-female", 0), ("en_US-female", 10), ("en_US-female", -10), ("de-male", 0)] {
            let t = std::time::Instant::now();
            let (pcm, sr) = super::synthesize(&home_s, voice, if voice.starts_with("de") { "Guten Tag, wie geht es Ihnen heute?" } else { text }, rate).expect("speak");
            let rms = (pcm.iter().map(|s| s * s).sum::<f32>() / pcm.len().max(1) as f32).sqrt();
            println!("{voice} rate {rate}: {:.2} s of audio, rms {rms:.3}, took {:.1?}", pcm.len() as f32 / sr as f32, t.elapsed());
            assert!(rms > 0.005, "not silent");
            seconds.push(pcm.len() as f32 / sr as f32);
        }
        assert!(seconds[1] < seconds[0] && seconds[0] < seconds[2], "faster is shorter: {seconds:?}");
        // The add-on's pitch scale: the length does not change, the sound is not silent.
        super::set_pitch(10);
        let (high, sr) = super::synthesize(&home_s, "en_US-female", text, 0).expect("speak high");
        super::set_pitch(-10);
        let (low, _) = super::synthesize(&home_s, "en_US-female", text, 0).expect("speak low");
        super::set_pitch(0);
        println!("pitch +10: {:.2} s, pitch -10: {:.2} s", high.len() as f32 / sr as f32, low.len() as f32 / sr as f32);
        assert!(high.len() > 24000 && low.len() > 24000);
        super::stop_host();
    }
}

#[cfg(test)]
mod accelerator_tests {
    /// Downloads the NVIDIA accelerator through the Plugin Manager's code and checks what lands on disk
    /// (it cannot be run without an NVIDIA card): cargo test -p scanmaster-app lfm3_audio::accelerator -- --ignored --nocapture
    #[test]
    #[ignore]
    fn accelerator_installs_and_removes_without_touching_the_model() {
        let home = std::env::temp_dir().join("sm-lfm3-cuda-test");
        std::fs::create_dir_all(home.join("speech/lfm3audio/models")).unwrap();
        std::fs::write(home.join("speech/lfm3audio/models/keep.txt"), "model").unwrap();
        let home_s = home.to_string_lossy().into_owned();
        let addon = scanmaster_core::addon_catalog::find("lfm3audio-cuda").unwrap();
        let started = std::time::Instant::now();
        crate::addon_manager::install(&home, &addon, "ScanMaster-test", None, |_| {}).expect("download the accelerator");
        println!("downloaded, verified and unpacked in {:.0?}", started.elapsed());
        assert!(super::accelerator_present(&home_s), "every file the engine needs is there");
        assert_eq!(crate::addon_manager::get_status(&home, &addon), scanmaster_core::addon_models::AddonStatus::Installed);
        crate::addon_manager::remove(&home, &addon).expect("remove");
        assert!(!super::accelerator_present(&home_s));
        assert!(home.join("speech/lfm3audio/models/keep.txt").is_file(), "the model stays");
        let _ = std::fs::remove_dir_all(&home);
    }
}
