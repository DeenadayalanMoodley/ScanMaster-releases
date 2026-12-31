//! Speech engines that run as their own program, described by the signed add-on catalog
//! (`addon_catalog_live`), so a new engine or a new version of one needs no ScanMaster release.
//!
//! An add-on with an `engine` entry in the catalog (`EngineHost`: protocol, exe, args) is a *hosted
//! engine*. Its id for speech settings is `host:<add-on id>`. ScanMaster starts the exe from the
//! add-on's folder, passes `--pipe <name>` after the catalog's own arguments (`{dir}` in them is the
//! add-on's folder), connects to that named pipe and speaks protocol 1, the one the Neural Voices host
//! already speaks:
//!
//!   request  `LIST\n`
//!   answer   frames `VOICE` (payload `id TAB name TAB locale TAB gender`), then `DONE`
//!   request  `SPEAK TAB voice TAB rate% TAB pitch TAB volume TAB text\n` (text escaped as `\\ \t \n \r`;
//!            rate% is 50 + 15 * ScanMaster's -10..10 rate, pitch 0, volume 100)
//!   answer   frames `AUDIO` (16-bit little-endian mono, 24 kHz), optionally `WORDS`
//!            (lines `audio-ms TAB utf16-offset`), then `DONE`; or `ERROR` (payload: the message)
//!
//! A program may also answer `OPTIONS` (frames `OPTION`, then `DONE`) and take `SET TAB id TAB value`; one that
//! offers the `native-pitch` capability is sent the speech pitch (-50..50) instead of 0.
//!
//! A frame is `u8 tag, u32 length (little endian), payload`. The host is started on first use, stays
//! running, and is killed with ScanMaster (job object).

use crate::neural_voices::{connect, escape, expect_server, kill_on_close_job, new_pipe_name, rate_percent, read_frame, JobGuard, CREATE_NO_WINDOW, TAG_AUDIO, TAG_DONE, TAG_ERROR, TAG_VOICE, TAG_WORDS};
use scanmaster_core::addon_models::AddonDescriptor;
use scanmaster_core::engine_options::{EngineOption, OptionKind, NATIVE_PITCH};
use scanmaster_core::addon_remote::{EngineHost, ENGINE_PROTOCOL};
use std::collections::HashMap;
use std::io::Write;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub const PREFIX: &str = "host:";
pub const SAMPLE_RATE: u32 = 24_000;
/// The sample rate of the audio that follows, as decimal text (without it: `SAMPLE_RATE`).
const TAG_FORMAT: u8 = 7;
/// One setting or capability, in the answer to `OPTIONS`.
const TAG_OPTION: u8 = 8;

/// One voice a host offers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostVoice {
    pub id: String,
    pub name: String,
    pub locale: String,
    pub gender: String,
}

pub fn is_host_engine(engine: &str) -> bool {
    engine.starts_with(PREFIX)
}

pub fn engine_id(addon_id: &str) -> String {
    format!("{PREFIX}{addon_id}")
}

fn addon_of(engine: &str) -> Option<&str> {
    engine.strip_prefix(PREFIX).filter(|a| !a.is_empty())
}

/// What is needed to start one host.
#[derive(Debug, Clone)]
struct Spec {
    exe: PathBuf,
    args: Vec<String>,
    dir: PathBuf,
}

/// Tests start a program of their own instead of one from the catalog.
#[cfg(test)]
static TEST_SPECS: Mutex<Vec<(String, Spec)>> = Mutex::new(Vec::new());

fn spec_for(home_dir: &str, addon_id: &str) -> Result<Spec, String> {
    #[cfg(test)]
    if let Some((_, s)) = TEST_SPECS.lock().unwrap().iter().find(|(id, _)| id == addon_id) {
        return Ok(s.clone());
    }
    let addon = crate::addon_catalog_live::find(addon_id).ok_or_else(|| format!("{addon_id} is not in the add-on list. ScanMaster could not load the list from the internet; connect and open the Plugin Manager once, and it will be back."))?;
    let host = crate::addon_catalog_live::extras(addon_id).and_then(|e| e.engine).ok_or_else(|| format!("{addon_id} is not a speech engine program."))?;
    spec_from(Path::new(home_dir), &addon.root_dir, &host)
}

fn spec_from(home_dir: &Path, root_dir: &str, host: &EngineHost) -> Result<Spec, String> {
    if host.protocol != ENGINE_PROTOCOL {
        return Err(format!("this engine needs a newer ScanMaster (it speaks protocol {}).", host.protocol));
    }
    let dir = scanmaster_core::app_paths::addon_path(home_dir, root_dir);
    let exe = dir.join(&host.exe);
    if !exe.is_file() {
        return Err(format!("{} is not installed. Install it in the Plugin Manager.", host.exe));
    }
    let dir_text = dir.to_string_lossy().into_owned();
    Ok(Spec { exe, args: host.args.iter().map(|a| a.replace("{dir}", &dir_text)).collect(), dir })
}

fn host_ui_of(engine: &str) -> Option<scanmaster_core::addon_remote::HostUi> {
    addon_of(engine).and_then(crate::addon_catalog_live::extras).and_then(|e| e.host_ui)
}

/// The voice a program's catalog entry says it starts with.
pub fn default_voice(engine: &str) -> Option<String> {
    host_ui_of(engine).and_then(|u| u.default_voice)
}

/// The name its catalog entry gives the voices of one locale (`None`: the usual language name).
pub fn voice_group_name(engine: &str, locale: &str) -> Option<String> {
    host_ui_of(engine).and_then(|u| u.voice_groups.get(locale).cloned())
}

/// The engine id to speak through for a built-in engine (`"kokoro"`) whose catalog entry has an engine
/// program that is installed; `None` when the built-in code should speak.
pub fn hosted_for(builtin_engine: &str, home_dir: &str) -> Option<String> {
    crate::addon_catalog_live::extras(builtin_engine).and_then(|e| e.engine)?;
    let id = engine_id(builtin_engine);
    is_ready(home_dir, &id).then_some(id)
}

/// Whether a hosted engine's program is installed (and speaks a protocol this ScanMaster knows).
pub fn is_ready(home_dir: &str, engine: &str) -> bool {
    addon_of(engine).is_some_and(|a| spec_for(home_dir, a).is_ok())
}

struct Running {
    child: Child,
    pipe: String,
    voices: Vec<HostVoice>,
    /// What the program says can be set (empty for one without `OPTIONS`).
    options: Vec<EngineOption>,
    _job: Option<JobGuard>,
}

impl Drop for Running {
    fn drop(&mut self) {
        drop(self._job.take());
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

static HOSTS: Mutex<Option<HashMap<String, Running>>> = Mutex::new(None);

fn list(pipe: &str) -> Result<Vec<HostVoice>, String> {
    let mut f = connect(pipe, Duration::from_secs(45))?;
    f.write_all(b"LIST\n").map_err(|e| e.to_string())?;
    let mut voices = Vec::new();
    loop {
        let (tag, payload) = read_frame(&mut f).map_err(|e| format!("reading the voice list: {e}"))?;
        match tag {
            TAG_VOICE => {
                let text = String::from_utf8_lossy(&payload);
                let p: Vec<&str> = text.split('\t').collect();
                if let Some(id) = p.first().filter(|i| !i.is_empty()) {
                    voices.push(HostVoice {
                        id: id.to_string(),
                        name: p.get(1).filter(|n| !n.is_empty()).unwrap_or(id).to_string(),
                        locale: p.get(2).copied().unwrap_or("").to_string(),
                        gender: p.get(3).copied().unwrap_or("").to_string(),
                    });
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

/// The program's settings; empty when it has none (an older program answers `OPTIONS` with an error).
fn ask_options(pipe: &str) -> Vec<EngineOption> {
    let Ok(mut f) = connect(pipe, Duration::from_secs(10)) else { return Vec::new() };
    if f.write_all(b"OPTIONS\n").is_err() {
        return Vec::new();
    }
    let mut options = Vec::new();
    while let Ok((tag, payload)) = read_frame(&mut f) {
        match tag {
            TAG_OPTION => options.extend(EngineOption::from_line(&String::from_utf8_lossy(&payload))),
            TAG_DONE => return options,
            TAG_ERROR => break,
            _ => {}
        }
    }
    Vec::new()
}

fn send_option(pipe: &str, id: &str, value: &str) -> Result<(), String> {
    let mut f = connect(pipe, Duration::from_secs(10))?;
    f.write_all(format!("SET\t{id}\t{}\n", escape(value)).as_bytes()).map_err(|e| e.to_string())?;
    loop {
        let (tag, payload) = read_frame(&mut f).map_err(|e| format!("setting {id}: {e}"))?;
        match tag {
            TAG_DONE => return Ok(()),
            TAG_ERROR => return Err(String::from_utf8_lossy(&payload).into_owned()),
            _ => {}
        }
    }
}

/// Where a choice is kept in the settings.
fn setting_key(engine: &str, id: &str) -> String {
    format!("engine_option:{engine}:{id}")
}

fn saved_value(engine: &str, id: &str) -> Option<String> {
    crate::preferences_db_for_dialogs().and_then(|db| db.get_setting(&setting_key(engine, id)))
}

/// What `engine`'s program offers to set, each with the value in use (the saved one, else its default).
/// Starts the program the first time; an empty list for a program without settings.
pub fn options(home_dir: &str, engine: &str) -> Result<Vec<(EngineOption, String)>, String> {
    let offered = with_host(home_dir, engine, |h| Ok(h.options.clone()))?;
    Ok(offered
        .into_iter()
        .filter(|o| o.kind != OptionKind::Capability)
        .map(|o| {
            let value = saved_value(engine, &o.id).filter(|v| o.allows(v)).unwrap_or_else(|| o.default.clone());
            (o, value)
        })
        .collect())
}

/// Saves a choice and tells the running program; it applies from the next thing spoken.
pub fn set_option(home_dir: &str, engine: &str, id: &str, value: &str) -> Result<(), String> {
    let pipe = with_host(home_dir, engine, |h| {
        let option = h.options.iter().find(|o| o.id == id).ok_or_else(|| format!("this engine has no setting called {id}"))?;
        if !option.allows(value) {
            return Err(format!("{value} cannot be chosen for {id}"));
        }
        Ok(h.pipe.clone())
    })?;
    send_option(&pipe, id, value)?;
    match crate::preferences_db_for_dialogs() {
        Some(db) => db.set_setting(&setting_key(engine, id), value),
        None => Err("the settings could not be opened".into()),
    }
}

/// Whether the program makes the speech pitch itself (so ScanMaster must not shift its audio as well). Only
/// answers for a program that is already running or can be started.
pub fn handles_pitch(home_dir: &str, engine: &str) -> bool {
    with_host(home_dir, engine, |h| Ok(h.options.iter().any(|o| o.kind == OptionKind::Capability && o.id == NATIVE_PITCH))).unwrap_or(false)
}

/// The pitch (ScanMaster's -50..50, slider and style together) for the next speech by a program with native pitch.
static PITCH: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);

pub fn set_pitch(pitch: i32) {
    PITCH.store(scanmaster_core::speech_levels::clamp(pitch), std::sync::atomic::Ordering::Relaxed);
}

/// Starts the host of `engine` if it is not running (or has died) and runs `f` with it.
fn with_host<T>(home_dir: &str, engine: &str, f: impl FnOnce(&Running) -> Result<T, String>) -> Result<T, String> {
    let addon = addon_of(engine).ok_or("not a hosted engine")?;
    let mut guard = HOSTS.lock().unwrap_or_else(|e| e.into_inner());
    let map = guard.get_or_insert_with(HashMap::new);
    let dead = map.get_mut(engine).is_none_or(|h| h.child.try_wait().map(|s| s.is_some()).unwrap_or(true));
    if dead {
        map.remove(engine);
        let spec = spec_for(home_dir, addon)?;
        let pipe = new_pipe_name(&format!("ScanMasterHost-{addon}"));
        let child = Command::new(&spec.exe)
            .args(&spec.args)
            .arg("--pipe")
            .arg(&pipe)
            .current_dir(&spec.dir)
            .creation_flags(CREATE_NO_WINDOW)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("cannot start {}: {e}", spec.exe.display()))?;
        let job = kill_on_close_job(&child);
        expect_server(&pipe, &child, job.as_ref());
        let mut running = Running { child, pipe: pipe.clone(), voices: Vec::new(), options: Vec::new(), _job: job };
        running.voices = list(&pipe)?;
        running.options = ask_options(&pipe);
        // The user's saved choices; the program starts with its own defaults.
        for option in &running.options {
            if let Some(value) = saved_value(engine, &option.id).filter(|v| option.allows(v) && *v != option.default) {
                if let Err(e) = send_option(&pipe, &option.id, &value) {
                    scanmaster_core::logging::log_warn("Speech", &format!("{engine}: {e}"));
                }
            }
        }
        map.insert(engine.to_string(), running);
    }
    f(map.get(engine).expect("host was just started"))
}

/// Stops every hosted engine, so their files can be changed or removed.
pub fn stop_all() {
    *HOSTS.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

/// The voices a hosted engine offers (starts it the first time).
pub fn voices(home_dir: &str, engine: &str) -> Vec<HostVoice> {
    with_host(home_dir, engine, |h| Ok(h.voices.clone())).unwrap_or_default()
}

/// Connects to `pipe` and runs `talk` on it, one caller at a time for each pipe. An engine program
/// answers one request at a time, so callers (an export renders several parts at once) wait here for
/// their turn, however long that takes, instead of giving up on a busy pipe after `within`.
fn in_turn<T>(pipe: &str, within: Duration, talk: impl FnOnce(&mut std::fs::File) -> Result<T, String>) -> Result<T, String> {
    static TURNS: Mutex<Option<HashMap<String, Arc<Mutex<()>>>>> = Mutex::new(None);
    let turn = TURNS.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).entry(pipe.to_string()).or_default().clone();
    let _turn = turn.lock().unwrap_or_else(|e| e.into_inner());
    talk(&mut connect(pipe, within)?)
}

/// Speaks `text`: the audio (mono), its rate, and the words as `(sample, UTF-16 offset)`; the words are
/// estimated from the audio when the host does not report them.
pub fn synthesize_timed(home_dir: &str, engine: &str, voice: &str, text: &str, sapi_rate: i32) -> Result<(Vec<f32>, u32, Vec<(usize, u32)>), String> {
    if text.trim().is_empty() {
        return Ok((Vec::new(), SAMPLE_RATE, Vec::new()));
    }
    let (pipe, native_pitch) = with_host(home_dir, engine, |h| {
        if !h.voices.iter().any(|v| v.id == voice) {
            return Err(format!("{voice} is not one of this engine's voices."));
        }
        Ok((h.pipe.clone(), h.options.iter().any(|o| o.kind == OptionKind::Capability && o.id == NATIVE_PITCH)))
    })?;
    let pitch = if native_pitch { PITCH.load(std::sync::atomic::Ordering::Relaxed) } else { 0 };
    let request = format!("SPEAK\t{voice}\t{}\t{pitch}\t100\t{}\n", rate_percent(sapi_rate), escape(text));
    let mut pcm: Vec<f32> = Vec::new();
    let mut rate = SAMPLE_RATE;
    let mut words: Vec<(usize, u32)> = Vec::new();
    in_turn(&pipe, Duration::from_secs(10), |f| {
        f.write_all(request.as_bytes()).map_err(|e| e.to_string())?;
        loop {
            let (tag, payload) = read_frame(f).map_err(|e| format!("the engine program stopped: {e}"))?;
            match tag {
                TAG_FORMAT => rate = String::from_utf8_lossy(&payload).trim().parse().ok().filter(|r: &u32| (4_000..=192_000).contains(r)).unwrap_or(SAMPLE_RATE),
                TAG_AUDIO => pcm.extend(payload.chunks_exact(2).map(|c| i16::from_le_bytes([c[0], c[1]]) as f32 / 32768.0)),
                TAG_WORDS => {
                    for line in String::from_utf8_lossy(&payload).lines() {
                        let mut fields = line.split('\t');
                        if let (Some(ms), Some(at)) = (fields.next().and_then(|v| v.parse::<f64>().ok()), fields.next().and_then(|v| v.parse::<u32>().ok())) {
                            words.push(((ms * (rate as f64 / 1000.0)) as usize, at));
                        }
                    }
                }
                TAG_DONE => break,
                TAG_ERROR => return Err(String::from_utf8_lossy(&payload).into_owned()),
                _ => {}
            }
        }
        Ok(())
    })?;
    if words.is_empty() {
        words = scanmaster_core::word_timing::estimate(text, &pcm, rate);
    }
    Ok((pcm, rate, words))
}

/// Gives a built-in speech engine (Kokoro, Piper, Supertonic) whose files are installed but whose program is not
/// - an installation from before the engines became programs - its program, on a background thread. Only the
/// program is fetched, never the rest of the add-on. A failure (no network) leaves it for the Plugin Manager.
pub fn ensure_programs(home_dir: String) {
    std::thread::spawn(move || ensure_programs_now(&home_dir));
}

/// `ensure_programs`, on this thread.
fn ensure_programs_now(home_dir: &str) {
    {
        let home_dir = home_dir.to_string();
        crate::addon_catalog_live::load_cached(Path::new(&home_dir));
        for id in ["kokoro", "piper", "supertonic"] {
            let Some(mut addon) = crate::addon_catalog_live::find(id) else { continue };
            let Some(host) = crate::addon_catalog_live::extras(id).and_then(|e| e.engine) else { continue };
            let root = scanmaster_core::app_paths::addon_path(Path::new(&home_dir), &addon.root_dir);
            let others_present = addon.files.iter().filter(|f| f.relative_path != host.exe).any(|f| root.join(&f.relative_path).is_file());
            let Some(program) = addon.files.iter().find(|f| f.relative_path == host.exe).cloned() else { continue };
            if !others_present || crate::addon_manager::get_status(Path::new(&home_dir), &AddonDescriptor { files: vec![program.clone()], ..addon.clone() }) == scanmaster_core::addon_models::AddonStatus::Installed {
                continue;
            }
            addon.files = vec![program];
            addon.estimated_bytes = 0;
            let result = crate::addon_manager::install(Path::new(&home_dir), &addon, "ScanMaster-Rust", None, |_| {});
            scanmaster_core::logging::log_info("Speech", &format!("{id}: engine program {}", result.map_or_else(|e| format!("could not be installed: {e}"), |_| "installed".to_string())));
        }
    }
}

/// `ready_engines` without the three engines ScanMaster lists under their own names (Kokoro, Piper,
/// Supertonic): the ones only the catalog knows.
pub fn catalog_only_engines(home_dir: &str) -> Vec<(String, String)> {
    ready_engines(home_dir).into_iter().filter(|(e, _)| !matches!(addon_of(e), Some("kokoro" | "piper" | "supertonic"))).collect()
}

/// The catalog's name for a hosted engine (its id when the catalog no longer lists it).
pub fn display_name(engine: &str) -> String {
    addon_of(engine).and_then(crate::addon_catalog_live::find).map(|a| a.display_name).unwrap_or_else(|| engine.to_string())
}

/// The hosted engines of the catalog whose program is installed: `(engine id, display name)`.
pub fn ready_engines(home_dir: &str) -> Vec<(String, String)> {
    crate::addon_catalog_live::catalog()
        .into_iter()
        .filter(|d| crate::addon_catalog_live::extras(&d.id).is_some_and(|e| e.engine.is_some()))
        .map(|d| (engine_id(&d.id), d.display_name))
        .filter(|(e, _)| is_ready(home_dir, e))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn host(protocol: u32) -> EngineHost {
        EngineHost { protocol, exe: "h.exe".into(), args: vec!["--data".into(), "{dir}\\data".into()] }
    }

    /// A program that answers one request at a time, slower than a caller would wait for a busy pipe.
    #[test]
    fn callers_take_turns_instead_of_giving_up_on_a_busy_pipe() {
        use std::io::Read;
        use std::os::windows::io::{AsRawHandle, FromRawHandle};
        use windows::core::PCWSTR;
        use windows::Win32::Foundation::HANDLE;
        use windows::Win32::Storage::FileSystem::PIPE_ACCESS_DUPLEX;
        use windows::Win32::System::Pipes::{ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES, PIPE_WAIT};
        let pipe = new_pipe_name("ScanMasterTurnTest");
        let path: Vec<u16> = format!(r"\\.\pipe\{pipe}").encode_utf16().chain(std::iter::once(0)).collect();
        let instance = move || {
            let h = unsafe { CreateNamedPipeW(PCWSTR(path.as_ptr()), PIPE_ACCESS_DUPLEX, PIPE_TYPE_BYTE | PIPE_WAIT, PIPE_UNLIMITED_INSTANCES, 64, 64, 0, None) };
            assert!(!h.is_invalid());
            unsafe { std::fs::File::from_raw_handle(h.0 as *mut _) }
        };
        const CALLERS: usize = 4;
        let first = instance();
        let server = std::thread::spawn(move || {
            let mut next = first;
            for _ in 0..CALLERS {
                let mut file = next;
                let handle = HANDLE(file.as_raw_handle() as *mut _);
                let _ = unsafe { ConnectNamedPipe(handle, None) };
                next = instance();
                std::thread::sleep(Duration::from_millis(300));
                file.write_all(b"k").unwrap();
                file.flush().unwrap();
                let _ = unsafe { DisconnectNamedPipe(handle) };
            }
        });
        std::thread::scope(|scope| {
            for _ in 0..CALLERS {
                scope.spawn(|| {
                    in_turn(&pipe, Duration::from_millis(100), |f| {
                        let mut answer = [0u8; 1];
                        f.read_exact(&mut answer).map_err(|e| e.to_string())
                    })
                    .expect("every caller gets its turn")
                });
            }
        });
        server.join().unwrap();
    }

    #[test]
    fn ids_round_trip() {
        assert!(is_host_engine(&engine_id("abc")));
        assert_eq!(addon_of(&engine_id("abc")), Some("abc"));
        assert_eq!(addon_of("host:"), None);
        assert!(!is_host_engine("kokoro"));
    }

    fn mock_exe() -> PathBuf {
        let mut p = std::env::current_exe().unwrap();
        p.pop(); // deps
        p.pop();
        p.join("examples").join("mock_engine_host.exe")
    }

    #[test]
    fn a_program_speaking_protocol_1_lists_voices_and_speaks() {
        let exe = mock_exe();
        assert!(exe.is_file(), "build the example first: {}", exe.display());
        let dir = exe.parent().unwrap().to_path_buf();
        TEST_SPECS.lock().unwrap().push(("mock-ok".into(), Spec { exe: exe.clone(), args: vec![], dir: dir.clone() }));
        TEST_SPECS.lock().unwrap().push(("mock-fail".into(), Spec { exe, args: vec!["--fail".into()], dir }));
        let ok = engine_id("mock-ok");
        let voices = voices("", &ok);
        assert_eq!(voices.iter().map(|v| v.id.as_str()).collect::<Vec<_>>(), ["mock-a", "mock-b"]);
        assert_eq!(voices[1].locale, "fr-FR");
        let (pcm, rate, words) = synthesize_timed("", &ok, "mock-a", "Hello there", 0).unwrap();
        assert_eq!(rate, 24_000);
        assert_eq!(pcm.len(), 2400 * 11);
        assert!(!words.is_empty(), "words are estimated when the program does not report them");
        // The same running program answers again, and a voice it does not have is refused.
        assert!(synthesize_timed("", &ok, "mock-b", "again", 3).is_ok());
        assert!(synthesize_timed("", &ok, "nope", "x", 0).unwrap_err().contains("not one of"));
        // An error frame becomes the error message.
        let fail = engine_id("mock-fail");
        assert!(synthesize_timed("", &fail, "mock-a", "x", 0).unwrap_err().contains("told to fail"));
        stop_all();
    }

    /// The three engine programs (`cargo build -p scanmaster-speech-hosts` first) on the models in
    /// `target\release\speech\{kokoro,piper,supertonic}` (whichever are there): each lists voices and speaks
    /// audible audio, Supertonic in five languages.
    ///   cargo test -p scanmaster-app live_speech_hosts -- --ignored --nocapture
    #[test]
    #[ignore]
    fn live_speech_hosts() {
        let target = mock_exe().parent().unwrap().parent().unwrap().to_path_buf();
        let speech = target.parent().unwrap().join("release").join("speech");
        let home_s = target.parent().unwrap().join("release").to_string_lossy().into_owned();
        let piper_dir = speech.join("piper");
        let mut tried = 0;
        for (name, exe, samples) in [
            ("kokoro", "kokoro-host.exe", vec![("af_heart", "Hello there. This is a test of the Kokoro engine program.")]),
            ("piper", "piper-host.exe", vec![("en_US-lessac-high", "Hello there. This is a test of the Piper engine program.")]),
            (
                "supertonic",
                "supertonic-host.exe",
                vec![
                    ("F1", "The quick brown fox jumps over the lazy dog, and then it goes home."),
                    ("F1", "Der schnelle braune Fuchs springt über den faulen Hund und geht dann nach Hause."),
                    ("F1", "Le renard brun rapide saute par-dessus le chien paresseux et rentre ensuite à la maison."),
                    ("F1", "안녕하세요, 만나서 반갑습니다. 오늘은 날씨가 정말 좋네요."),
                    ("F1", "Быстрая коричневая лиса прыгает через ленивую собаку и идёт домой."),
                ],
            ),
        ] {
            let exe_path = target.parent().unwrap().join("release").join(exe);
            let models = speech.join(name);
            if !exe_path.is_file() || !models.is_dir() {
                println!("{name}: skipped (no {} or {})", exe_path.display(), models.display());
                continue;
            }
            tried += 1;
            let mut args = vec!["--models".to_string(), models.to_string_lossy().into_owned()];
            if piper_dir.join("libespeak-ng.dll").is_file() {
                args.extend(["--espeak".to_string(), piper_dir.to_string_lossy().into_owned()]);
            }
            let id = format!("live-{name}");
            TEST_SPECS.lock().unwrap().push((id.clone(), Spec { exe: exe_path, args, dir: speech.clone() }));
            let engine = engine_id(&id);
            let started = std::time::Instant::now();
            let voices = voices(&home_s, &engine);
            println!("{name}: {} voices after {:?}", voices.len(), started.elapsed());
            assert!(!voices.is_empty(), "{name} lists no voices");
            for (voice, text) in samples {
                if !voices.iter().any(|v| v.id == voice) {
                    println!("{name}: no voice {voice}, skipped");
                    continue;
                }
                let started = std::time::Instant::now();
                let (pcm, rate, _) = synthesize_timed(&home_s, &engine, voice, text, 0).unwrap();
                let peak = pcm.iter().fold(0.0f32, |m, s| m.max(s.abs()));
                println!("{name} {voice}: {:.1} s of audio at {rate} Hz in {:?}, peak {peak:.2}", pcm.len() as f32 / rate as f32, started.elapsed());
                assert!(pcm.len() as f32 / rate as f32 > 1.5 && peak > 0.05, "{name} is silent or too short");
            }
            let (normal, r, _) = synthesize_timed(&home_s, &engine, &voices[0].id, "Hello there, this is a longer test sentence for the speed.", 0).unwrap();
            let (fast, _, _) = synthesize_timed(&home_s, &engine, &voices[0].id, "Hello there, this is a longer test sentence for the speed.", 25).unwrap();
            println!("{name}: speed 0 {:.1} s, speed 5 {:.1} s", normal.len() as f32 / r as f32, fast.len() as f32 / r as f32);
            assert!(fast.len() < normal.len(), "{name}: a faster rate is not shorter");
            assert!(synthesize_timed(&home_s, &engine, "xx_nobody", "x", 0).is_err());
        }
        stop_all();
        assert!(tried > 0, "no engine program and model found to try");
    }

    #[test]
    fn a_newer_protocol_or_a_missing_program_is_refused() {
        let dir = std::env::temp_dir().join(format!("sm-eh-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("speech").join("x")).unwrap();
        assert!(spec_from(&dir, "speech/x", &host(ENGINE_PROTOCOL)).unwrap_err().contains("not installed"));
        std::fs::write(dir.join("speech").join("x").join("h.exe"), b"x").unwrap();
        let spec = spec_from(&dir, "speech/x", &host(ENGINE_PROTOCOL)).unwrap();
        assert!(spec.args[1].ends_with("data"));
        assert!(!spec.args[1].contains("{dir}"));
        assert!(spec_from(&dir, "speech/x", &host(ENGINE_PROTOCOL + 1)).unwrap_err().contains("newer ScanMaster"));
    }
}

#[cfg(test)]
mod ensure_tests {
    use super::*;

    /// A home with the models of the three engines but no programs gets the programs, and only those (downloaded
    /// from the release; needs the network).
    ///   cargo test -p scanmaster-app live_ensure_programs -- --ignored --nocapture
    #[test]
    #[ignore]
    fn live_ensure_programs() {
        let home = std::env::temp_dir().join(format!("sm-ensure-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        for (dir, file) in [("kokoro", "voices-v1.0.bin"), ("piper", "libespeak-ng.dll"), ("supertonic", "onnx/tts.json")] {
            let path = home.join("speech").join(dir).join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, b"x").unwrap();
        }
        ensure_programs_now(&home.to_string_lossy());
        for (dir, exe, sha) in [("kokoro", "kokoro-host.exe", "cfaf67b93363f5d0a91dc77432f2d4144506850fd304ddc471f97f9f39d8a50f"), ("piper", "piper-host.exe", "053dc7f774c4069998539313fcde02dfa33cf993f5b855b820cb5e62915cdaae"), ("supertonic", "supertonic-host.exe", "76d3dba8d5c2e43f33acd40776e337724d630fa955053ec2ef21b16db08daecc")] {
            let bytes = std::fs::read(home.join("speech").join(dir).join(exe)).unwrap_or_else(|_| panic!("{exe} was not fetched"));
            assert_eq!(scanmaster_core::addon_remote::sha256_hex(&bytes), sha, "{exe}");
        }
        // Nothing else of the add-ons was fetched.
        assert!(!home.join("speech").join("piper").join("voices").exists());
        // An empty home gets nothing.
        let empty = std::env::temp_dir().join(format!("sm-ensure-empty-{}", std::process::id()));
        std::fs::create_dir_all(&empty).unwrap();
        ensure_programs_now(&empty.to_string_lossy());
        assert!(!empty.join("speech").exists());
    }
}

#[cfg(test)]
mod phonon_tests {
    use super::*;

    /// The whole chain on the real thing: import the user's add-on, run the real `phonon-host` as ScanMaster does,
    /// list its voices and settings, speak with them, get word positions:
    ///   cargo build --release -p scanmaster-speech-hosts --bin phonon-host
    ///   PHONON_ADDON=<phonon-*.nvda-addon> cargo test -p scanmaster-app engine_host::phonon_tests -- --ignored --nocapture
    #[test]
    #[ignore]
    fn live_phonon_from_the_addon_to_the_spoken_words() {
        let addon = PathBuf::from(std::env::var("PHONON_ADDON").expect("PHONON_ADDON"));
        let home = std::env::temp_dir().join(format!("sm-phonon-live-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        let home_s = home.to_string_lossy().into_owned();
        // The program takes the user's add-on in by itself: ScanMaster only puts the file in its import folder.
        let dir = home.join("speech").join("phonon");
        std::fs::create_dir_all(dir.join("import")).unwrap();
        std::fs::copy(&addon, dir.join("import").join("phonon-addon.nvda-addon")).unwrap();
        let mut exe = std::env::current_exe().unwrap();
        exe.pop();
        exe.pop();
        let exe = exe.parent().unwrap().join("release").join("phonon-host.exe");
        std::fs::copy(&exe, dir.join("phonon-host.exe")).expect("build phonon-host first");
        let host = EngineHost { protocol: ENGINE_PROTOCOL, exe: "phonon-host.exe".into(), args: vec!["--models".into(), "{dir}".into()] };
        let spec = spec_from(&home, "speech/phonon", &host).unwrap();
        TEST_SPECS.lock().unwrap().push(("phonon-live".into(), spec));
        let engine = engine_id("phonon-live");
        let started = std::time::Instant::now();
        let offered = voices(&home_s, &engine);
        println!("{} voices after {:.1?}", offered.len(), started.elapsed());
        println!("import log: {}", std::fs::read_to_string(dir.join("import").join("import-log.txt")).unwrap_or_default());
        assert!(!dir.join("import").join("phonon-addon.nvda-addon").exists(), "the file is taken in");
        assert!(offered.len() >= 107, "{} voices", offered.len());
        for new in ["Reuben", "Tilly", "Sterling", "Marlowe", "Brooklyn"] {
            assert!(offered.iter().any(|v| v.id == new), "{new} is a voice of add-on 2.0");
        }
        assert!(offered.iter().any(|v| v.id == "H\u{e9}l\u{e8}ne" && v.locale == "fr-FR"), "accented names survive the import");
        let listed = options(&home_s, &engine).expect("options");
        for (o, value) in &listed {
            println!("option {} = {value:?}", o.id);
        }
        assert!(["rate_boost", "volume_boost", "treble", "pause_length", "voice_variation", "gpu"].iter().all(|id| listed.iter().any(|(o, _)| o.id == *id)));
        assert!(handles_pitch(&home_s, &engine), "Phonon makes the pitch itself");
        let text = "Hello there. This is Phonon speaking from inside ScanMaster.";
        let mut seconds = Vec::new();
        for (rate, pitch) in [(0, 0), (50, 0), (-50, 0), (0, 30)] {
            set_pitch(pitch);
            let started = std::time::Instant::now();
            let (pcm, sample_rate, words) = synthesize_timed(&home_s, &engine, "Freya", text, rate).expect("speak");
            let s = pcm.len() as f32 / sample_rate as f32;
            println!("rate {rate} pitch {pitch}: {s:.2} s, {} words, {:.1?}", words.len(), started.elapsed());
            assert_eq!(words.len(), 9);
            assert!(words.windows(2).all(|w| w[0].0 <= w[1].0 && w[0].1 < w[1].1) && words.last().unwrap().0 < pcm.len());
            seconds.push(s);
        }
        set_pitch(0);
        // The new voices and (PHONON_PACK: a language pack, e.g. phonon-it.zip) a voice of a pack: audible, not silent.
        let out_dir = std::env::var_os("PHONON_OUT").map(PathBuf::from);
        let measure = |label: &str, voice: &str, text: &str| -> (f32, f32) {
            let (pcm, sample_rate, _) = synthesize_timed(&home_s, &engine, voice, text, 0).expect(label);
            let peak = pcm.iter().fold(0.0f32, |m, v| m.max(v.abs()));
            let rms = (pcm.iter().map(|v| v * v).sum::<f32>() / pcm.len().max(1) as f32).sqrt();
            println!("{label}: {voice}: {:.2} s, peak {peak:.3}, rms {rms:.4}", pcm.len() as f32 / sample_rate as f32);
            assert!(pcm.len() as f32 / sample_rate as f32 > 0.5 && peak > 0.05 && rms > 0.005, "{label} is silent or nearly");
            if let Some(dir) = &out_dir {
                let mut wav = Vec::new();
                let data: Vec<u8> = pcm.iter().flat_map(|v| ((v.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes()).collect();
                wav.extend(b"RIFF");
                wav.extend((36 + data.len() as u32).to_le_bytes());
                wav.extend(b"WAVEfmt ");
                wav.extend(16u32.to_le_bytes());
                wav.extend([1u8, 0, 1, 0]);
                wav.extend(sample_rate.to_le_bytes());
                wav.extend((sample_rate * 2).to_le_bytes());
                wav.extend([2u8, 0, 16, 0]);
                wav.extend(b"data");
                wav.extend((data.len() as u32).to_le_bytes());
                wav.extend(data);
                let _ = std::fs::create_dir_all(dir);
                std::fs::write(dir.join(format!("{label}.wav")), wav).unwrap();
            }
            (peak, rms)
        };
        let (_, plain_rms) = measure("new-voice-brooklyn", "Brooklyn", "This is Brooklyn, one of the new American voices.");
        measure("new-voice-reuben", "Reuben", "This is Reuben, one of the new British voices.");
        let pipe = with_host(&home_s, &engine, |h| Ok(h.pipe.clone())).unwrap();
        send_option(&pipe, "volume_boost", "1").expect("SET volume_boost");
        let (_, boosted_rms) = measure("volume-boost-brooklyn", "Brooklyn", "This is Brooklyn, one of the new American voices.");
        assert!(boosted_rms > plain_rms * 1.1, "volume boost is louder: {plain_rms} -> {boosted_rms}");
        send_option(&pipe, "volume_boost", "0").expect("SET volume_boost");
        send_option(&pipe, "treble", "6").expect("SET treble");
        let (_, treble_rms) = measure("treble-brooklyn", "Brooklyn", "This is Brooklyn, one of the new American voices.");
        assert!(treble_rms > plain_rms * 1.002, "treble gain adds energy (the filter itself is tested on tones): {plain_rms} -> {treble_rms}");
        send_option(&pipe, "treble", "0").expect("SET treble");
        if let Some(pack) = std::env::var_os("PHONON_PACK").map(PathBuf::from) {
            // The engine program unpacks a published pack file put in its language-packs folder by itself (no ScanMaster
            // code involved), so Phonon updates need no new ScanMaster.
            let drop = dir.join("language-packs");
            std::fs::create_dir_all(&drop).unwrap();
            std::fs::copy(&pack, drop.join(pack.file_name().unwrap())).unwrap();
            stop_all();
            let offered = voices(&home_s, &engine);
            assert!(offered.len() > 107 && offered.iter().any(|v| v.id == "Giulia" && v.locale == "it-IT"), "the pack's voices are offered");
            measure("pack-italian-giulia", "Giulia", "Buongiorno, questa \u{e8} una prova della voce italiana di Phonon.");
            measure("pack-then-main-freya", "Freya", "And back to the main model again.");
        }
        assert!(seconds[1] < seconds[0] * 0.6 && seconds[2] > seconds[0] * 1.5, "rate: {seconds:?}");
        // A choice sent to the running program is accepted; a bad one is refused before it is sent.
        let pipe = with_host(&home_s, &engine, |h| Ok(h.pipe.clone())).unwrap();
        send_option(&pipe, "pause_length", "shorter").expect("SET");
        send_option(&pipe, "gpu", "0").expect("SET");
        assert!(send_option(&pipe, "pause_length", "huge").is_err());
        assert!(synthesize_timed(&home_s, &engine, "Zoey", "On the processor now.", 0).is_ok());
        stop_all();
        std::thread::sleep(Duration::from_millis(500));
        let _ = std::fs::remove_dir_all(&home);
    }
}
