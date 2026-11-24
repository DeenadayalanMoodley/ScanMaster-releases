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
//! A frame is `u8 tag, u32 length (little endian), payload`. The host is started on first use, stays
//! running, and is killed with ScanMaster (job object).

use crate::neural_voices::{connect, escape, kill_on_close_job, rate_percent, read_frame, JobGuard, CREATE_NO_WINDOW, TAG_AUDIO, TAG_DONE, TAG_ERROR, TAG_VOICE, TAG_WORDS};
use scanmaster_core::addon_remote::{EngineHost, ENGINE_PROTOCOL};
use std::collections::HashMap;
use std::io::Write;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::time::Duration;

pub const PREFIX: &str = "host:";
pub const SAMPLE_RATE: u32 = 24_000;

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
    let addon = crate::addon_catalog_live::find(addon_id).ok_or_else(|| format!("{addon_id} is not in the add-on catalog."))?;
    let host = crate::addon_catalog_live::extras(addon_id).and_then(|e| e.engine).ok_or_else(|| format!("{addon_id} is not a speech engine program."))?;
    spec_from(Path::new(home_dir), &addon.root_dir, &host)
}

fn spec_from(home_dir: &Path, root_dir: &str, host: &EngineHost) -> Result<Spec, String> {
    if host.protocol != ENGINE_PROTOCOL {
        return Err(format!("this engine needs a newer ScanMaster (it speaks protocol {}).", host.protocol));
    }
    let dir = home_dir.join(root_dir);
    let exe = dir.join(&host.exe);
    if !exe.is_file() {
        return Err(format!("{} is not installed. Install it in the Plugin Manager.", host.exe));
    }
    let dir_text = dir.to_string_lossy().into_owned();
    Ok(Spec { exe, args: host.args.iter().map(|a| a.replace("{dir}", &dir_text)).collect(), dir })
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

/// Starts the host of `engine` if it is not running (or has died) and runs `f` with it.
fn with_host<T>(home_dir: &str, engine: &str, f: impl FnOnce(&Running) -> Result<T, String>) -> Result<T, String> {
    let addon = addon_of(engine).ok_or("not a hosted engine")?;
    let mut guard = HOSTS.lock().unwrap_or_else(|e| e.into_inner());
    let map = guard.get_or_insert_with(HashMap::new);
    let dead = map.get_mut(engine).is_none_or(|h| h.child.try_wait().map(|s| s.is_some()).unwrap_or(true));
    if dead {
        map.remove(engine);
        let spec = spec_for(home_dir, addon)?;
        let pipe = format!("ScanMasterHost-{}-{}", std::process::id(), addon);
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
        let mut running = Running { child, pipe: pipe.clone(), voices: Vec::new(), _job: job };
        running.voices = list(&pipe)?;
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

/// Speaks `text`: the audio (mono), its rate, and the words as `(sample, UTF-16 offset)`; the words are
/// estimated from the audio when the host does not report them.
pub fn synthesize_timed(home_dir: &str, engine: &str, voice: &str, text: &str, sapi_rate: i32) -> Result<(Vec<f32>, u32, Vec<(usize, u32)>), String> {
    if text.trim().is_empty() {
        return Ok((Vec::new(), SAMPLE_RATE, Vec::new()));
    }
    let pipe = with_host(home_dir, engine, |h| {
        if !h.voices.iter().any(|v| v.id == voice) {
            return Err(format!("{voice} is not one of this engine's voices."));
        }
        Ok(h.pipe.clone())
    })?;
    let mut f = connect(&pipe, Duration::from_secs(10))?;
    let request = format!("SPEAK\t{voice}\t{}\t0\t100\t{}\n", rate_percent(sapi_rate), escape(text));
    f.write_all(request.as_bytes()).map_err(|e| e.to_string())?;
    let mut pcm: Vec<f32> = Vec::new();
    let mut words: Vec<(usize, u32)> = Vec::new();
    loop {
        let (tag, payload) = read_frame(&mut f).map_err(|e| format!("the engine program stopped: {e}"))?;
        match tag {
            TAG_AUDIO => pcm.extend(payload.chunks_exact(2).map(|c| i16::from_le_bytes([c[0], c[1]]) as f32 / 32768.0)),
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

    /// The Kokoro engine program (`cargo build -p scanmaster-kokoro-host` first) against the in-process
    /// Kokoro, on the model in `target\release\speech\kokoro`: the same voices, and the same audio.
    ///   cargo test -p scanmaster-app live_kokoro_host -- --ignored --nocapture
    #[test]
    #[ignore]
    fn live_kokoro_host() {
        let target = mock_exe().parent().unwrap().parent().unwrap().to_path_buf();
        let exe = target.join("kokoro-host.exe");
        let home = target.parent().unwrap().join("release");
        let speech = home.join("speech");
        assert!(exe.is_file() && speech.join("kokoro").join("kokoro-v1.0.onnx").is_file(), "{} / {}", exe.display(), speech.display());
        let args = vec!["--models".into(), speech.join("kokoro").to_string_lossy().into_owned(), "--espeak".into(), speech.join("piper").to_string_lossy().into_owned()];
        TEST_SPECS.lock().unwrap().push(("kokoro-live".into(), Spec { exe, args, dir: speech.clone() }));
        let engine = engine_id("kokoro-live");
        let home_s = home.to_string_lossy().into_owned();
        let started = std::time::Instant::now();
        let voices = voices(&home_s, &engine);
        println!("{} voices after {:?}", voices.len(), started.elapsed());
        let expected = crate::speech_manager::kokoro_voice_ids(&speech);
        assert_eq!(voices.iter().map(|v| v.id.clone()).collect::<Vec<_>>(), expected);
        let text = "Hello there. This is a test of the Kokoro engine program.";
        let started = std::time::Instant::now();
        let (pcm, rate, _) = synthesize_timed(&home_s, &engine, "af_heart", text, 0).unwrap();
        println!("first speech {:?}, {} samples at {rate}", started.elapsed(), pcm.len());
        let mut direct = crate::speech_manager::LoadedNeural::load(crate::speech_manager::NeuralEngine::Kokoro, &home_s, Some("af_heart")).unwrap();
        let (want, want_rate) = direct.synthesize(text, 0).unwrap();
        assert_eq!(rate, want_rate);
        assert_eq!(pcm.len(), want.len());
        let worst = pcm.iter().zip(&want).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
        println!("largest difference {worst}");
        assert!(worst < 0.001, "the program's audio differs from the in-process audio");
        // A faster rate is a shorter utterance; an unknown voice is refused.
        let (fast, _, _) = synthesize_timed(&home_s, &engine, "af_heart", text, 5).unwrap();
        assert!(fast.len() < pcm.len());
        assert!(synthesize_timed(&home_s, &engine, "xx_nobody", text, 0).is_err());
        stop_all();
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
