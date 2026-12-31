//! The "Neural Voices" speech engine: Microsoft's neural voices (the ones from the NVDA add-ons)
//! run by the NeuralVoices speech host (`nv-host.exe`), which ScanMaster starts itself and talks to
//! over a private named pipe. Nothing is installed or registered, so it works from a portable
//! ScanMaster folder.
//!
//! Layout (everything under `<home>/speech/neuralvoices/`):
//!   nv-host.exe                 the host (one worker process per voice package, crash isolated)
//!   sdk/                        the Speech SDK files (the add-on's `speechapi` folder)
//!   voices/<package>/...        the voice packages (unpacked voice add-ons)
//! The host keeps its own settings beside `voices/` (pronunciation dictionaries and speed
//! matching are ScanMaster's job, so only `voice-speed.ini` is used, if present).
//!
//! If the folder has no `sdk`/`voices`, the data of an installed NeuralVoices SAPI
//! (`%LOCALAPPDATA%\NeuralVoices`) is used instead, so voices are not copied twice.
//!
//! Wire protocol (see the NeuralVoices host): one tab-separated request line, then frames of
//! `u8 tag, u32 length (little endian), payload`; audio is 24 kHz 16-bit mono.

use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub const ENGINE: &str = "neuralvoices";
pub const SAMPLE_RATE: u32 = 24_000;

pub(crate) const TAG_VOICE: u8 = 1;
pub(crate) const TAG_AUDIO: u8 = 2;
pub(crate) const TAG_DONE: u8 = 3;
pub(crate) const TAG_ERROR: u8 = 4;
pub(crate) const TAG_WORDS: u8 = 6;
pub(crate) const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// One voice the host offers.
#[derive(Debug, Clone)]
pub struct NvVoice {
    /// The id to speak with, e.g. `en-US-AriaNeural`.
    pub id: String,
    /// BCP-47 locale, e.g. `en-US`.
    pub locale: String,
    pub gender: String,
}

/// Where the host, the SDK and the voices are.
#[derive(Debug, Clone)]
struct Layout {
    exe: PathBuf,
    sdk: PathBuf,
    voices: PathBuf,
}

fn engine_dir(home_dir: &str) -> PathBuf {
    scanmaster_core::app_paths::addon_path(Path::new(home_dir), "speech/neuralvoices")
}

fn installed_data_dir() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA").map(|p| PathBuf::from(p).join("NeuralVoices"))
}

fn locate(home_dir: &str) -> Option<Layout> {
    let dir = engine_dir(home_dir);
    let installed = installed_data_dir();
    let exe = [Some(dir.join("nv-host.exe")), std::env::var_os("ProgramFiles").map(|p| PathBuf::from(p).join("NeuralVoices").join("nv-host.exe"))]
        .into_iter()
        .flatten()
        .find(|p| p.is_file())?;
    let pick = |name: &str| -> Option<PathBuf> {
        let own = dir.join(name);
        if own.is_dir() {
            return Some(own);
        }
        installed.as_ref().map(|i| i.join(name)).filter(|p| p.is_dir())
    };
    Some(Layout { exe, sdk: pick("sdk")?, voices: pick("voices")? })
}

/// Whether the engine can be used now: the host program, the SDK and at least one voice package.
pub fn is_ready(home_dir: &str) -> bool {
    locate(home_dir).is_some_and(|l| std::fs::read_dir(&l.voices).map(|mut d| d.next().is_some()).unwrap_or(false))
}

/// The running host, shared by everything in this process.
struct Host {
    child: Child,
    pipe: String,
    home_dir: String,
    voices: Vec<NvVoice>,
    /// Keeps the host from outliving ScanMaster (closing the job kills it).
    _job: Option<JobGuard>,
}

impl Drop for Host {
    fn drop(&mut self) {
        // Closing the job ends the workers too (they run the same exe, which would stay locked).
        drop(self._job.take());
        let _ = self.child.kill();
        let _ = self.child.wait();
        std::thread::sleep(Duration::from_millis(400));
    }
}

static HOST: Mutex<Option<Host>> = Mutex::new(None);

pub(crate) struct JobGuard(isize);
unsafe impl Send for JobGuard {}
impl Drop for JobGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = windows::Win32::Foundation::CloseHandle(windows::Win32::Foundation::HANDLE(self.0 as *mut _));
        }
    }
}

/// A job object that kills its processes when ScanMaster ends, so a crashed ScanMaster leaves no host behind.
pub(crate) fn kill_on_close_job(child: &Child) -> Option<JobGuard> {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation, SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };
    unsafe {
        let job = CreateJobObjectW(None, None).ok()?;
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let set = SetInformationJobObject(job, JobObjectExtendedLimitInformation, &info as *const _ as *const _, std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32);
        let assigned = set.is_ok() && AssignProcessToJobObject(job, HANDLE(child.as_raw_handle())).is_ok();
        if !assigned {
            let _ = windows::Win32::Foundation::CloseHandle(job);
            return None;
        }
        Some(JobGuard(job.0 as isize))
    }
}

fn pipe_path(name: &str) -> String {
    format!(r"\\.\pipe\{name}")
}

/// A pipe name nobody can guess: `<stem>-<our process>-<128 random bits>`.
pub(crate) fn new_pipe_name(stem: &str) -> String {
    format!("{stem}-{}-{:032x}", std::process::id(), rand::random::<u128>())
}

/// The host program started for each pipe: its process, and the job holding it and its workers.
static PIPE_OWNERS: Mutex<Vec<(String, u32, isize)>> = Mutex::new(Vec::new());

/// Remembers which program should be answering on `pipe`; `connect` then refuses any other.
pub(crate) fn expect_server(pipe: &str, child: &Child, job: Option<&JobGuard>) {
    PIPE_OWNERS.lock().unwrap_or_else(|e| e.into_inner()).push((pipe.to_string(), child.id(), job.map_or(0, |j| j.0)));
}

/// Whether the program at the other end of `f` is the one started for `pipe`. A pipe name
/// nothing was registered for is not checked.
fn served_by_our_host(pipe: &str, f: &File) -> bool {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::System::JobObjects::IsProcessInJob;
    use windows::Win32::System::Pipes::GetNamedPipeServerProcessId;
    use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
    let owner = PIPE_OWNERS.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|(p, _, _)| p == pipe).map(|(_, pid, job)| (*pid, *job));
    let Some((pid, job)) = owner else { return true };
    let mut server = 0u32;
    if unsafe { GetNamedPipeServerProcessId(HANDLE(f.as_raw_handle()), &mut server) }.is_err() {
        return false;
    }
    if server == pid {
        return true;
    }
    // A worker of the host is in the host's job.
    if job == 0 {
        return false;
    }
    unsafe {
        let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, server) else { return false };
        let mut inside = windows::core::BOOL(0);
        let asked = IsProcessInJob(process, Some(HANDLE(job as *mut _)), &mut inside).is_ok();
        let _ = CloseHandle(process);
        asked && inside.as_bool()
    }
}

pub(crate) fn connect(pipe: &str, within: Duration) -> Result<File, String> {
    let path = pipe_path(pipe);
    let deadline = Instant::now() + within;
    loop {
        match OpenOptions::new().read(true).write(true).open(&path) {
            Ok(f) if served_by_our_host(pipe, &f) => return Ok(f),
            Ok(_) => {
                scanmaster_core::logging::log_warn("Speech", "another program answered on the speech engine's pipe; nothing was sent to it");
                return Err("another program answered in place of the speech engine, so nothing was sent to it".to_string());
            }
            Err(e) => {
                // 2 = not created yet, 231 = all instances busy: both mean "try again shortly".
                let code = e.raw_os_error();
                if (code != Some(2) && code != Some(231)) || Instant::now() > deadline {
                    return Err(format!("cannot reach the Neural Voices host: {e}"));
                }
                std::thread::sleep(Duration::from_millis(80));
            }
        }
    }
}

pub(crate) fn read_frame(r: &mut impl Read) -> std::io::Result<(u8, Vec<u8>)> {
    let mut head = [0u8; 5];
    r.read_exact(&mut head)?;
    let len = u32::from_le_bytes([head[1], head[2], head[3], head[4]]) as usize;
    if len > 64 * 1024 * 1024 {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "frame too large"));
    }
    let mut payload = vec![0u8; len];
    r.read_exact(&mut payload)?;
    Ok((head[0], payload))
}

pub(crate) fn escape(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\\' => o.push_str("\\\\"),
            '\t' => o.push_str("\\t"),
            '\n' => o.push_str("\\n"),
            '\r' => o.push_str("\\r"),
            c => o.push(c),
        }
    }
    o
}

fn list_over(pipe: &mut File) -> Result<Vec<NvVoice>, String> {
    pipe.write_all(b"LIST\n").map_err(|e| e.to_string())?;
    let mut voices = Vec::new();
    loop {
        let (tag, payload) = read_frame(pipe).map_err(|e| format!("reading the voice list: {e}"))?;
        match tag {
            TAG_VOICE => {
                let text = String::from_utf8_lossy(&payload);
                let f: Vec<&str> = text.split('\t').collect();
                if f.len() >= 3 {
                    voices.push(NvVoice { id: f[0].to_string(), locale: f[2].to_string(), gender: f.get(3).copied().unwrap_or("").to_string() });
                }
            }
            TAG_DONE => break,
            TAG_ERROR => return Err(String::from_utf8_lossy(&payload).into_owned()),
            _ => {}
        }
    }
    voices.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(voices)
}

/// Starts the host if it is not running (or was started for another data folder) and runs `f` on it.
fn with_host<T>(home_dir: &str, f: impl FnOnce(&mut Host) -> Result<T, String>) -> Result<T, String> {
    let mut guard = HOST.lock().unwrap_or_else(|e| e.into_inner());
    let stale = match guard.as_mut() {
        Some(h) => h.home_dir != home_dir || h.child.try_wait().map(|s| s.is_some()).unwrap_or(true),
        None => true,
    };
    if stale {
        *guard = None;
        let layout = locate(home_dir).ok_or("Neural Voices is not set up. Put nv-host.exe, the sdk folder and the voices folder in speech\\neuralvoices.")?;
        let pipe = new_pipe_name("ScanMasterNV");
        let log = engine_dir(home_dir).join("host.log");
        let mut cmd = Command::new(&layout.exe);
        cmd.arg("--sdk").arg(&layout.sdk).arg("--voices").arg(&layout.voices).arg("--pipe").arg(&pipe);
        if engine_dir(home_dir).is_dir() {
            cmd.arg("--log").arg(&log);
        }
        let child = cmd
            .creation_flags(CREATE_NO_WINDOW)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("cannot start {}: {e}", layout.exe.display()))?;
        let job = kill_on_close_job(&child);
        expect_server(&pipe, &child, job.as_ref());
        let mut host = Host { child, pipe: pipe.clone(), home_dir: home_dir.to_string(), voices: Vec::new(), _job: job };
        let mut p = connect(&pipe, Duration::from_secs(45))?;
        host.voices = list_over(&mut p)?;
        *guard = Some(host);
    }
    f(guard.as_mut().expect("host was just started"))
}

/// Stops the host (and its workers), so its files can be changed or removed.
pub fn stop_host() {
    *HOST.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

/// Imports the NVDA add-ons in `folder` (the driver add-on for the Speech SDK, and the voice add-ons) into
/// the engine folder, using nv-manage.exe from the plug-in. `progress` gets each line it prints.
pub fn import_voices(home_dir: &str, folder: &Path, mut progress: impl FnMut(&str)) -> Result<String, String> {
    use std::io::{BufRead, BufReader};
    stop_host();
    let dir = engine_dir(home_dir);
    let exe = dir.join("nv-manage.exe");
    if !exe.is_file() {
        return Err("Install the Neural Voices add-on first.".into());
    }
    let mut child = Command::new(&exe)
        .arg("--root")
        .arg(&dir)
        .arg("import-folder")
        .arg(folder)
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("cannot start nv-manage: {e}"))?;
    let stderr = child.stderr.take();
    let errors = std::thread::spawn(move || {
        let mut text = String::new();
        if let Some(mut s) = stderr {
            let _ = s.read_to_string(&mut text);
        }
        text
    });
    let mut last = String::new();
    if let Some(out) = child.stdout.take() {
        for line in BufReader::new(out).lines().map_while(Result::ok) {
            progress(&line);
            last = line;
        }
    }
    let status = child.wait().map_err(|e| e.to_string())?;
    let errors = errors.join().unwrap_or_default();
    if status.success() {
        Ok(last)
    } else {
        Err(errors.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("the import failed").trim().to_string())
    }
}

/// Every voice the host offers (starts the host the first time).
pub fn voices(home_dir: &str) -> Vec<NvVoice> {
    with_host(home_dir, |h| Ok(h.voices.clone())).unwrap_or_default()
}

/// Maps ScanMaster's rate (-50..50 units, 5 to the old step of 15 percent) onto the host's percent scale, the same as the NVDA add-on
/// (slider 0..100 = -100%..+200%, with the middle, 0, at +50%).
pub(crate) fn rate_percent(sapi_rate: i32) -> i32 {
    (50 + 3 * scanmaster_core::speech_levels::clamp(sapi_rate)).clamp(-100, 200)
}

/// The rate for the Neural Voices host: the same steps, but the middle (ScanMaster rate 0) is +40 %, not +50 %.
/// At +50 % the voices were found too fast; +40 % is how they should sound at the normal rate.
pub(crate) fn neural_rate_percent(sapi_rate: i32) -> i32 {
    (40 + 3 * scanmaster_core::speech_levels::clamp(sapi_rate)).clamp(-100, 200)
}

/// Speaks `text` with `voice` and returns the audio (mono, 24 kHz).
pub fn synthesize(home_dir: &str, voice: &str, text: &str, sapi_rate: i32) -> Result<(Vec<f32>, u32), String> {
    synthesize_timed(home_dir, voice, text, sapi_rate).map(|(pcm, rate, _)| (pcm, rate))
}

/// Like `synthesize`, and where each word of `text` is in the audio: `(sample, UTF-16 offset in text)`. The
/// engine reports the words itself; when it does not (or a pronunciation dictionary of the host changed the
/// text), they are estimated from the audio.
pub fn synthesize_timed(home_dir: &str, voice: &str, text: &str, sapi_rate: i32) -> Result<(Vec<f32>, u32, Vec<(usize, u32)>), String> {
    if text.trim().is_empty() {
        return Ok((Vec::new(), SAMPLE_RATE, Vec::new()));
    }
    let pipe = with_host(home_dir, |h| {
        if !h.voices.iter().any(|v| v.id == voice) {
            return Err(format!("{voice} is not one of the Neural Voices installed."));
        }
        Ok(h.pipe.clone())
    })?;
    let mut f = connect(&pipe, Duration::from_secs(10))?;
    let request = format!("SPEAK\t{voice}\t{}\t0\t100\t{}\n", neural_rate_percent(sapi_rate), escape(text));
    f.write_all(request.as_bytes()).map_err(|e| e.to_string())?;
    let mut pcm: Vec<f32> = Vec::new();
    let mut words: Vec<(usize, u32)> = Vec::new();
    loop {
        let (tag, payload) = read_frame(&mut f).map_err(|e| format!("the Neural Voices host stopped: {e}"))?;
        match tag {
            TAG_AUDIO => pcm.extend(payload.chunks_exact(2).map(|c| i16::from_le_bytes([c[0], c[1]]) as f32 / 32768.0)),
            // "audio ms TAB offset TAB length" per word: 24 samples to the millisecond.
            TAG_WORDS => {
                for line in String::from_utf8_lossy(&payload).lines() {
                    let mut fields = line.split('\t');
                    if let (Some(ms), Some(at)) = (fields.next().and_then(|v| v.parse::<f64>().ok()), fields.next().and_then(|v| v.parse::<u32>().ok())) {
                        words.push(((ms * (SAMPLE_RATE as f64 / 1000.0)) as usize, at));
                    }
                }
            }
            TAG_DONE => break,
            TAG_ERROR => return Err(String::from_utf8_lossy(&payload).into_owned()),
            _ => {}
        }
    }
    if words.is_empty() {
        words = scanmaster_core::word_timing::estimate(text, &pcm, SAMPLE_RATE);
    }
    Ok((pcm, SAMPLE_RATE, words))
}

/// The voices grouped by language: `(language name, voices)`, languages sorted by name, voices by id.
/// `name_of` turns a BCP-47 tag into a display name.
pub fn by_language(voices: &[NvVoice], name_of: impl Fn(&str) -> String) -> Vec<(String, Vec<NvVoice>)> {
    let mut map: std::collections::BTreeMap<String, Vec<NvVoice>> = Default::default();
    for v in voices {
        map.entry(name_of(&v.locale)).or_default().push(v.clone());
    }
    map.into_iter().collect()
}

/// A readable name for a voice: `en-US-AriaNeural` -> `Aria`; the locale is already the group.
pub fn short_name(id: &str) -> String {
    let parts: Vec<&str> = id.split('-').collect();
    let tail = if parts.len() >= 3 { parts[2..].join("-") } else { id.to_string() };
    tail.strip_suffix("Neural").unwrap_or(&tail).to_string()
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_pipe_answered_by_another_program_is_not_used() {
        use windows::core::PCWSTR;
        use windows::Win32::Storage::FileSystem::PIPE_ACCESS_DUPLEX;
        use windows::Win32::System::Pipes::{CreateNamedPipeW, PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES, PIPE_WAIT};
        let name = super::new_pipe_name("ScanMasterSquatTest");
        assert_ne!(name, super::new_pipe_name("ScanMasterSquatTest"));
        let path: Vec<u16> = super::pipe_path(&name).encode_utf16().chain(std::iter::once(0)).collect();
        // This test process plays the part of whoever holds the pipe.
        let handle = unsafe { CreateNamedPipeW(PCWSTR(path.as_ptr()), PIPE_ACCESS_DUPLEX, PIPE_TYPE_BYTE | PIPE_WAIT, PIPE_UNLIMITED_INSTANCES, 4096, 4096, 0, None) };
        assert!(!handle.is_invalid());
        super::PIPE_OWNERS.lock().unwrap().push((name.clone(), std::process::id().wrapping_add(4), 0));
        let refused = super::connect(&name, std::time::Duration::from_millis(200));
        assert!(refused.is_err_and(|e| e.contains("another program")));
        super::PIPE_OWNERS.lock().unwrap().retain(|(p, _, _)| p != &name);
        super::PIPE_OWNERS.lock().unwrap().push((name.clone(), std::process::id(), 0));
        let second = unsafe { CreateNamedPipeW(PCWSTR(path.as_ptr()), PIPE_ACCESS_DUPLEX, PIPE_TYPE_BYTE | PIPE_WAIT, PIPE_UNLIMITED_INSTANCES, 4096, 4096, 0, None) };
        assert!(!second.is_invalid());
        assert!(super::connect(&name, std::time::Duration::from_secs(2)).is_ok());
        unsafe {
            let _ = windows::Win32::Foundation::CloseHandle(handle);
            let _ = windows::Win32::Foundation::CloseHandle(second);
        }
    }

    use super::*;

    #[test]
    fn rate_scale_matches_the_nvda_add_on() {
        assert_eq!(rate_percent(0), 50);
        assert_eq!(rate_percent(-50), -100);
        assert_eq!(rate_percent(50), 200);
        assert_eq!(rate_percent(999), 200);
        assert_eq!(neural_rate_percent(0), 40);
        assert_eq!(neural_rate_percent(-50), -100);
        assert_eq!(neural_rate_percent(5), 55);
    }

    #[test]
    fn names_and_escaping() {
        assert_eq!(short_name("en-US-AriaNeural"), "Aria");
        assert_eq!(short_name("zh-CN-liaoning-XiaobeiNeural"), "liaoning-Xiaobei");
        assert_eq!(escape("a\tb\nc\\"), "a\\tb\\nc\\\\");
    }

    #[test]
    fn groups_by_language() {
        let v = |id: &str, l: &str| NvVoice { id: id.into(), locale: l.into(), gender: String::new() };
        let g = by_language(&[v("en-US-B", "en-US"), v("en-GB-A", "en-GB"), v("en-US-A", "en-US")], |l| l.to_string());
        assert_eq!(g.len(), 2);
        assert_eq!(g[1].1.len(), 2);
    }
}

#[cfg(test)]
mod live_tests {
    /// Needs a folder with nv-host.exe (and sdk/voices, or an installed NeuralVoices):
    /// NV_TEST_HOME=<folder holding speech\neuralvoices> cargo test -p scanmaster-app live_ -- --ignored
    /// How long an engine host takes: cold start to its voice list, then the first and later sentences.
    /// NV_TEST_HOME=<folder holding speech\neuralvoices> cargo test -p scanmaster-app live_timing -- --ignored --nocapture
    #[test]
    #[ignore]
    fn live_timing() {
        let home = std::env::var("NV_TEST_HOME").expect("NV_TEST_HOME");
        super::stop_host();
        let t = std::time::Instant::now();
        let voices = super::voices(&home);
        println!("TIMING cold start to voice list ({} voices): {:?}", voices.len(), t.elapsed());
        for (i, text) in ["Hello from ScanMaster.", "This is the second sentence, a little longer than the first one was.", "And a third."].iter().enumerate() {
            let t = std::time::Instant::now();
            let (pcm, rate) = super::synthesize(&home, "en-US-AriaNeural", text, 0).unwrap();
            println!("TIMING sentence {} ({} chars, {:.1}s of audio): {:?}", i + 1, text.len(), pcm.len() as f32 / rate as f32, t.elapsed());
        }
        super::stop_host();
    }

    #[test]
    #[ignore]
    fn live_lists_and_speaks() {
        let home = std::env::var("NV_TEST_HOME").expect("NV_TEST_HOME");
        assert!(super::is_ready(&home));
        let voices = super::voices(&home);
        assert!(voices.len() > 100, "{} voices", voices.len());
        let (pcm, rate) = super::synthesize(&home, "en-US-AriaNeural", "Hello from ScanMaster.", 0).unwrap();
        assert_eq!(rate, 24000);
        assert!(pcm.len() > 12000, "{} samples", pcm.len());
    }
}

#[cfg(test)]
mod plugin_tests {
    /// Installs the plug-in from the real download, imports voices from the add-ons in NV_TEST_ADDONS
    /// (a folder with the driver add-on and at least one voice add-on) and speaks:
    /// NV_TEST_ADDONS=<folder> cargo test -p scanmaster-app plugin_ -- --ignored
    #[test]
    #[ignore]
    fn plugin_installs_imports_and_speaks() {
        let addons = std::path::PathBuf::from(std::env::var("NV_TEST_ADDONS").expect("NV_TEST_ADDONS"));
        let home = std::env::temp_dir().join("sm-nv-plugin-test");
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).unwrap();
        let addon = scanmaster_core::addon_catalog::find("neuralvoices").unwrap();
        crate::addon_manager::install(&home, &addon, "ScanMaster-test", None, |_| {}).expect("install");
        assert_eq!(crate::addon_manager::get_status(&home, &addon), scanmaster_core::addon_models::AddonStatus::Installed);
        let home_s = home.to_string_lossy().into_owned();
        assert!(!super::is_ready(&home_s) || std::env::var_os("LOCALAPPDATA").is_some());
        let mut lines = Vec::new();
        let last = super::import_voices(&home_s, &addons, |l| lines.push(l.to_string())).expect("import");
        assert!(last.contains("imported"), "{last}");
        let voices = super::voices(&home_s);
        assert!(!voices.is_empty());
        let (pcm, _) = super::synthesize(&home_s, &voices[0].id, "Testing the plug-in.", 0).unwrap();
        assert!(pcm.len() > 8000);
        crate::addon_manager::remove(&home, &addon).expect("remove");
        assert!(home.join("speech/neuralvoices/voices").is_dir(), "voices must survive removal");
        assert!(!home.join("speech/neuralvoices/nv-host.exe").exists());
        let _ = std::fs::remove_dir_all(&home);
    }
}

#[cfg(test)]
mod word_tests {
    /// Needs NV_TEST_HOME=<folder holding speech\neuralvoices\nv-host.exe, the NEW host> (sdk and voices come from the
    /// installed NeuralVoices): cargo test -p scanmaster-app neural_voices::word_tests -- --ignored --nocapture
    #[test]
    #[ignore]
    fn live_words_come_from_the_engine_and_the_estimate_is_close() {
        let home = std::env::var("NV_TEST_HOME").expect("NV_TEST_HOME");
        let text = "The quick brown fox, jumps over the lazy dog. Then it rests & sleeps; it dreams of Tom's <big> supper, 42 times.";
        let (pcm, rate, words) = super::synthesize_timed(&home, "en-US-JaneNeural", text, 0).expect("speak");
        let expected = text.split(|c: char| !(c.is_alphanumeric() || c == '\'')).filter(|w| !w.is_empty()).count();
        println!("{} words reported for {expected} in the text, audio {:.2} s", words.len(), pcm.len() as f32 / rate as f32);
        assert!(words.len() >= expected && words.len() <= expected + 2, "one event per word (the engine also reports a symbol such as '&')");
        let units: Vec<u16> = text.encode_utf16().collect();
        for (sample, at) in &words {
            let word: String = String::from_utf16_lossy(&units[*at as usize..(*at as usize + 3).min(units.len())]);
            println!("{:6.0} ms  at {:3}  {word:?}", *sample as f32 / 24.0, at);
        }
        assert!(words.windows(2).all(|w| w[0].0 <= w[1].0 && w[0].1 < w[1].1), "in order");
        assert!(words.last().unwrap().0 < pcm.len());
        // How far off the estimate (what LFM3 Audio uses) is from what the engine says, on this very audio.
        let estimate = scanmaster_core::word_timing::estimate(text, &pcm, rate);
        // Compared word by word at the same place in the text.
        let diffs: Vec<f32> = estimate.iter().filter_map(|e| words.iter().find(|w| w.1 == e.1).map(|w| (w.0 as f32 - e.0 as f32).abs() / 24.0)).collect();
        assert!(diffs.len() + 2 >= estimate.len(), "the same words are found: {} of {}", diffs.len(), estimate.len());
        let mean = diffs.iter().sum::<f32>() / diffs.len() as f32;
        let worst = diffs.iter().cloned().fold(0.0, f32::max);
        println!("estimate vs engine: mean {mean:.0} ms, worst {worst:.0} ms");
        assert!(mean < 150.0, "the estimate follows the words (mean {mean:.0} ms off)");
    }
}
