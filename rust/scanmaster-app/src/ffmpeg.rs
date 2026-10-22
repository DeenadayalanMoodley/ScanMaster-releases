//! ffmpeg-backed audio encoding - Rust port of `FfmpegLocator.cs`/
//! `FfmpegEncoder.cs`. Shells out to an external `ffmpeg` binary rather
//! than hand-rolling MP3/AAC/FLAC/Vorbis encoders - the same "delegate to
//! a real external tool" strategy as `pandoc.rs`'s pandoc use, so this
//! module lives in `scanmaster-app` alongside it, not in the OS/process-
//! independent `scanmaster-core`.
//!
//! `find_ffmpeg`'s search order mirrors `pandoc.rs`'s own already-
//! established simplification of `AppPaths.FindTool`'s three-tier lookup:
//! `tools/ffmpeg/ffmpeg.exe`, `tools/ffmpeg.exe`, then bare `ffmpeg` on
//! `PATH`, rooted at the running executable's own directory.

// Not wired into any menu/command yet - same staging as the other
// speech/scanning/OCR modules.
#![allow(dead_code)]

use scanmaster_core::audio_export::AudioFormat;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// How long the encoder may go without making the output file any bigger before it is taken to be stuck. A long
/// book takes a long time to encode (a fixed limit of five minutes stopped Save as Audio on long ones), so the
/// time is not limited as long as the file keeps growing.
const STALL_TIMEOUT: Duration = Duration::from_secs(600);
/// The most any one encode may take, however it goes.
const MAX_ENCODE: Duration = Duration::from_secs(24 * 3600);
/// For runs with no output file to watch.
const UNWATCHED_TIMEOUT: Duration = Duration::from_secs(1800);
const VERSION_CHECK_TIMEOUT: Duration = Duration::from_secs(5);

/// Real bug fixed here: same class of bug as `ocr_tesseract.rs::
/// find_tesseract` and `pandoc.rs::find_pandoc` (see the former's doc
/// comment for the full story) - looked for `tools/ffmpeg*` next to
/// `current_exe()` directly, wrong once the running binary lives in the
/// real shipped `app\` subfolder with `tools\` as a sibling, not a child.
/// `AppPaths::resolve()` walks up to the real install root correctly;
/// tried first, falling back to the old flat-layout guess for a dev/
/// cargo-run build.
/// Starts console tools without a console window: since ScanMaster itself
/// runs without one, Windows otherwise opened a new console window for
/// every run (one per ffmpeg encode, OCR page, ...), each taking focus.
pub(crate) trait NoWindow {
    fn no_window(&mut self) -> &mut Self;
}

impl NoWindow for std::process::Command {
    fn no_window(&mut self) -> &mut Self {
        use std::os::windows::process::CommandExt as _;
        self.creation_flags(0x0800_0000) // CREATE_NO_WINDOW
    }
}

pub fn find_ffmpeg() -> PathBuf {
    if let Ok(paths) = crate::app_paths::AppPaths::resolve() {
        let bundled = paths.find_tool("ffmpeg");
        if bundled.exists() {
            return bundled;
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(exe_dir) = exe.parent() {
            let sub_folder = exe_dir.join("tools").join("ffmpeg").join("ffmpeg.exe");
            if sub_folder.exists() {
                return sub_folder;
            }
            let flat = exe_dir.join("tools").join("ffmpeg.exe");
            if flat.exists() {
                return flat;
            }
        }
    }
    PathBuf::from("ffmpeg")
}

pub fn is_ffmpeg_available(ffmpeg: &Path) -> bool {
    let Ok(mut child) = Command::new(ffmpeg).arg("-version").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).no_window().spawn() else {
        return false;
    };
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return status.success(),
            Ok(None) => {
                if start.elapsed() > VERSION_CHECK_TIMEOUT {
                    let _ = child.kill();
                    let _ = child.wait();
                    return false;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(_) => return false,
        }
    }
}

fn vorbis_quality(bitrate: &str) -> &'static str {
    match bitrate {
        "64k" => "1",
        "96k" => "2",
        "128k" => "4",
        "192k" => "6",
        "256k" => "8",
        "320k" => "9",
        _ => "4",
    }
}

fn escape_ffmetadata(s: &str) -> String {
    s.replace('\\', "\\\\").replace('=', "\\=").replace(';', "\\;").replace('#', "\\#").replace(['\n', '\r'], " ")
}

/// Builds an ffmetadata file containing global tags and chapter markers -
/// direct port of `FfmpegEncoder.WriteChapterMetadata`.
pub fn write_chapter_metadata(
    path: &Path,
    title: Option<&str>,
    author: Option<&str>,
    chapters: &[(String, f64, f64)],
) -> Result<(), String> {
    let mut out = String::from(";FFMETADATA1\n");
    if let Some(t) = title.filter(|s| !s.trim().is_empty()) {
        out.push_str(&format!("title={}\n", escape_ffmetadata(t)));
    }
    if let Some(a) = author.filter(|s| !s.trim().is_empty()) {
        out.push_str(&format!("artist={}\n", escape_ffmetadata(a)));
    }
    for (ch_title, start, end) in chapters {
        out.push_str("[CHAPTER]\n");
        out.push_str("TIMEBASE=1/1000\n");
        out.push_str(&format!("START={}\n", (start * 1000.0) as i64));
        out.push_str(&format!("END={}\n", (end * 1000.0) as i64));
        out.push_str(&format!("title={}\n", escape_ffmetadata(ch_title)));
    }
    std::fs::write(path, out).map_err(|e| format!("failed to write chapter metadata: {e}"))
}

#[derive(Default)]
pub struct EncodeOptions<'a> {
    pub title: Option<&'a str>,
    pub author: Option<&'a str>,
    pub track: Option<i32>,
    pub chapters_metadata_path: Option<&'a Path>,
    pub input_is_concat_list: bool,
    pub max_threads: Option<u32>,
}

/// Encodes a WAV file (or an ffconcat demuxer list) to the target format -
/// direct port of `FfmpegEncoder.Encode`.
pub fn encode(
    ffmpeg: &Path,
    input: &Path,
    output_path: &Path,
    format: AudioFormat,
    bitrate: &str,
    opts: &EncodeOptions,
) -> Result<(), String> {
    let mut args: Vec<String> = vec!["-y".into(), "-nostdin".into(), "-hide_banner".into(), "-loglevel".into(), "error".into()];

    if let Some(n) = opts.max_threads.filter(|&n| n > 0) {
        args.push("-threads".into());
        args.push(n.to_string());
    }

    if opts.input_is_concat_list {
        args.push("-f".into());
        args.push("concat".into());
        args.push("-safe".into());
        args.push("0".into());
        args.push("-i".into());
        args.push(input.to_string_lossy().into_owned());
    } else {
        args.push("-i".into());
        args.push(input.to_string_lossy().into_owned());
    }

    if let Some(chapters_path) = opts.chapters_metadata_path {
        args.push("-i".into());
        args.push(chapters_path.to_string_lossy().into_owned());
        args.push("-map_metadata".into());
        args.push("1".into());
        args.push("-map_chapters".into());
        args.push("1".into());
    }

    args.push("-map".into());
    args.push("0:a".into());

    match format {
        AudioFormat::Mp3 => {
            args.extend(["-c:a".into(), "libmp3lame".into(), "-b:a".into(), bitrate.into()]);
        }
        AudioFormat::M4a | AudioFormat::M4b => {
            // The ipod muxer writes MP4 audio (.m4a/.m4b) and supports chapters.
            args.extend(["-c:a".into(), "aac".into(), "-b:a".into(), bitrate.into(), "-f".into(), "ipod".into()]);
        }
        AudioFormat::Flac => {
            args.extend(["-c:a".into(), "flac".into()]);
        }
        AudioFormat::Ogg => {
            // libvorbis is unreliable in CBR (-b:a) mode; use VBR quality instead.
            args.extend(["-c:a".into(), "libvorbis".into(), "-q:a".into(), vorbis_quality(bitrate).into()]);
        }
        AudioFormat::Wav => {
            args.extend(["-c:a".into(), "pcm_s16le".into()]);
        }
    }

    if let Some(t) = opts.title.filter(|s| !s.trim().is_empty()) {
        args.push("-metadata".into());
        args.push(format!("title={t}"));
    }
    if let Some(a) = opts.author.filter(|s| !s.trim().is_empty()) {
        args.push("-metadata".into());
        args.push(format!("artist={a}"));
        args.push("-metadata".into());
        args.push(format!("album_artist={a}"));
    }
    if let Some(track) = opts.track {
        args.push("-metadata".into());
        args.push(format!("track={track}"));
    }

    args.push(output_path.to_string_lossy().into_owned());
    run_ffmpeg(ffmpeg, &args, Some(output_path))
}

fn run_ffmpeg(ffmpeg: &Path, args: &[String], expected_output: Option<&Path>) -> Result<(), String> {
    let mut child = Command::new(ffmpeg)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .no_window()
        .spawn()
        .map_err(|e| format!("failed to start ffmpeg: {e}"))?;

    // Read what ffmpeg says as it says it: a full pipe would stop it.
    let stderr_reader = child.stderr.take().map(|mut stderr| {
        std::thread::spawn(move || {
            use std::io::Read;
            let mut text = String::new();
            let _ = stderr.read_to_string(&mut text);
            text
        })
    });
    let start = Instant::now();
    let mut last_size = 0u64;
    let mut last_growth = Instant::now();
    let mut last_check = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let stderr_text = stderr_reader.and_then(|h| h.join().ok()).unwrap_or_default();
                if !status.success() {
                    return Err(format!("ffmpeg exited with code {}: {}", status.code().unwrap_or(-1), stderr_text.trim()));
                }
                if let Some(out) = expected_output {
                    if !out.exists() {
                        return Err("ffmpeg did not produce output file.".to_string());
                    }
                }
                return Ok(());
            }
            Ok(None) => {
                // Stuck is when the file has stopped growing, not when the encode is long.
                if expected_output.is_some() && last_check.elapsed() >= Duration::from_secs(1) {
                    last_check = Instant::now();
                    let size = expected_output.and_then(|p| std::fs::metadata(p).ok()).map_or(0, |m| m.len());
                    if size != last_size {
                        last_size = size;
                        last_growth = Instant::now();
                    }
                }
                let stalled = expected_output.is_some() && last_growth.elapsed() > STALL_TIMEOUT;
                let too_long = start.elapsed() > if expected_output.is_some() { MAX_ENCODE } else { UNWATCHED_TIMEOUT };
                if stalled || too_long {
                    scanmaster_core::logging::log_error(
                        "AudioExport",
                        &format!("ffmpeg given up on after {} s ({}); output {} bytes; arguments: {}", start.elapsed().as_secs(), if stalled { "no growth" } else { "too long" }, last_size, args.join(" ")),
                    );
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(if stalled {
                        format!(
                            "ffmpeg stopped making progress (the audio file did not grow for {} minutes, after {} minutes in all).",
                            STALL_TIMEOUT.as_secs() / 60,
                            start.elapsed().as_secs() / 60
                        )
                    } else {
                        "ffmpeg did not complete within the time allowed.".to_string()
                    });
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(e) => return Err(format!("failed to wait on ffmpeg: {e}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn is_ffmpeg_available_returns_false_for_a_nonexistent_binary() {
        assert!(!is_ffmpeg_available(Path::new("this-binary-does-not-exist-anywhere.exe")));
    }

    #[test]
    fn vorbis_quality_maps_known_bitrates() {
        assert_eq!(vorbis_quality("128k"), "4");
        assert_eq!(vorbis_quality("320k"), "9");
        assert_eq!(vorbis_quality("unknown"), "4");
    }

    #[test]
    fn escape_ffmetadata_escapes_special_characters() {
        assert_eq!(escape_ffmetadata("a=b;c#d\\e"), "a\\=b\\;c\\#d\\\\e");
    }
}

#[cfg(test)]
mod encode_tests {
    use super::*;

    /// Encodes two hours of tone to MP3 with the real ffmpeg: a long encode must be allowed to finish.
    #[test]
    #[ignore = "needs ffmpeg and takes a while"]
    fn a_long_encode_is_not_cut_off_while_it_makes_progress() {
        // The bundled copy in the distribution folder (the test program has no tools folder of its own).
        let ffmpeg = PathBuf::from(r"D:\Projects\ScanMaster\dist\ScanMaster-rust\tools\ffmpeg\ffmpeg.exe");
        if !ffmpeg.exists() {
            return;
        }
        let dir = std::env::temp_dir().join(format!("sm_ffmpeg_long_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let rate = 24000u32;
        let seconds = 2 * 3600;
        let samples: Vec<f32> = (0..rate as usize * seconds).map(|i| ((i as f32) * 0.05).sin() * 0.3).collect();
        let wav = dir.join("in.wav");
        std::fs::write(&wav, scanmaster_core::audio_export::write_wav(&samples, rate)).unwrap();
        let out = dir.join("out.mp3");
        let started = Instant::now();
        encode(&ffmpeg, &wav, &out, AudioFormat::Mp3, "64k", &EncodeOptions::default()).unwrap();
        eprintln!("encoded {seconds} s in {:.1} s", started.elapsed().as_secs_f32());
        assert!(std::fs::metadata(&out).unwrap().len() > 1_000_000);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
